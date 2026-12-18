pub mod package;
use crate::{
    model::{Account, Unit},
    proxy::{Endpoint, Lease, Route},
    upstream::{build_codex_windows_profile_args, InstanceLaunchMode},
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows::Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*};

pub(crate) fn birth(h: HANDLE) -> Result<u64> {
    let mut t = [FILETIME::default(); 4];
    unsafe {
        GetProcessTimes(h, &mut t[0], &mut t[1], &mut t[2], &mut t[3])?;
    }
    Ok((t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64)
}
mod recovery;
pub(crate) use recovery::{reconcile, track, ProcessDenied};

// A denied lookup must go through reconciliation before a binding can change.
pub fn running(u: &Unit) -> Result<bool> {
    let Some(pid) = u.profile.last_pid else {
        return Ok(false);
    };
    process_running(pid, u.birth).map_err(recovery::process_error)
}

fn process_running(pid: u32, expected: u64) -> Result<bool> {
    unsafe {
        let handle = match OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        ) {
            Ok(h) => h,
            Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        let same = birth(handle);
        let wait = WaitForSingleObject(handle, 0);
        let _ = CloseHandle(handle);
        ensure!(wait != WAIT_FAILED, "无法核对运行状态");
        Ok(same? == expected && wait == WAIT_TIMEOUT)
    }
}
mod bridge;
mod control;
pub(crate) use bridge::connected;
pub(crate) mod batch;
#[cfg(test)]
mod bridge_test;
mod session;
mod state;
pub(crate) mod threads;
#[cfg(test)]
use control::stop;
pub use control::{background, close_instance, focus};
pub(crate) use session::{Session, SessionPreview};
pub use state::old_profiles;
fn clean_command(exe: &Path, home: &Path, dir: &Path, proxy: Option<Endpoint>) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir).env("CODEX_HOME", home);
    for name in [
        "CODEX_CLI_PATH",
        "CODEX_ELECTRON_USER_DATA_PATH",
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "ELECTRON_RUN_AS_NODE",
        "CODEX_APP_TOOLS_PIPE_PATH",
        "DOCK_ARGS",
        "DOCK_APP",
        "DOCK_FAMILY",
        "DOCK_HELPER",
    ] {
        cmd.env_remove(name);
    }
    if let Some(endpoint) = proxy {
        endpoint.environment(&mut cmd);
    }
    cmd
}

fn desktop_command(exe: &Path, home: &Path, dir: &Path, proxy: Option<Endpoint>) -> Command {
    let data = home.join("desktop");
    let mut cmd = clean_command(exe, home, dir, proxy);
    if let Some(endpoint) = proxy {
        cmd.args(endpoint.browser_args());
    }
    cmd.args(build_codex_windows_profile_args(&[], Some(&data)))
        .env("CODEX_ELECTRON_USER_DATA_PATH", data)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

enum Desktop {
    Store(package::Entry),
    Direct(PathBuf),
}
fn store_path(p: &Path) -> bool {
    p.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("WindowsApps"))
}
fn store_desktop_entry(path: &Path) -> bool {
    path.is_absolute()
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|dir| dir.eq_ignore_ascii_case("app"))
        && path.file_name().is_some_and(|name| {
            name.eq_ignore_ascii_case("ChatGPT.exe") || name.eq_ignore_ascii_case("Codex.exe")
        })
}
fn resolve(cli: &Path) -> Result<Desktop> {
    let custom = std::env::var_os("CODEXDOCK_DESKTOP").map(PathBuf::from);
    if let Some(exe) = &custom {
        ensure!(
            exe.is_absolute() && exe != cli,
            "请将 CODEXDOCK_DESKTOP 指向桌面程序"
        );
    }
    let root = package::installed_root()?;
    if let Some(exe) = &custom {
        if !store_path(exe) && !root.as_ref().is_some_and(|r| exe.starts_with(r)) {
            ensure!(exe.is_file(), "指定的 Codex 桌面程序不存在");
            return Ok(Desktop::Direct(exe.clone()));
        }
        ensure!(
            exe.components().any(|part| {
                let part = part.as_os_str().to_string_lossy().to_ascii_lowercase();
                part.starts_with("openai.codex_") && part.ends_with("__2p2nqsd0c76g0")
            }) || root.as_ref().is_some_and(|r| exe.starts_with(r)),
            "商店程序与 Codex 包身份不匹配"
        );
    }
    if let Some(root) = root {
        return Ok(Desktop::Store(package::registered(&root)?));
    }
    ensure!(
        custom.is_none() && !store_path(cli),
        "找不到已注册的 Codex 商店包，请检查安装"
    );
    if let Some(resources) = cli.parent().filter(|p| p.ends_with("resources")) {
        if let Some(app) = resources.parent() {
            for name in ["ChatGPT.exe", "Codex.exe"] {
                let exe = app.join(name);
                if exe.is_file() {
                    return Ok(Desktop::Direct(exe));
                }
            }
        }
    }
    bail!("找不到桌面版，请设置 CODEXDOCK_DESKTOP 或选择 CLI")
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Started {
    pub pid: u32,
    pub birth: u64,
}
fn child_identity(child: &std::process::Child) -> Result<Started> {
    Ok(Started {
        pid: child.id(),
        birth: birth(HANDLE(child.as_raw_handle()))?,
    })
}
fn identify(pid: u32, packaged: bool) -> Result<Started> {
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )?;
        let result = (|| {
            if packaged {
                package::check_family(handle)?;
            }
            let birth = birth(handle)?;
            ensure!(
                WaitForSingleObject(handle, 0) == WAIT_TIMEOUT,
                "桌面进程已退出"
            );
            Ok(Started { pid, birth })
        })();
        let _ = CloseHandle(handle);
        result
    }
}

// sysinfo reports an unreadable Windows command line as an empty slice. Reopen
// the processes on a fresh snapshot instead of reusing a failed query handle.
fn process_details(ids: &[Pid]) -> System {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(ids),
        true,
        ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::Always)
            .with_cmd(UpdateKind::Always),
    );
    system
}

// The pre-launch check can run on the UI thread. Retry the batch once without
// sleeping if a candidate was still initializing or disappearing during the scan.
fn desktop_details(ids: &[Pid]) -> System {
    let system = process_details(ids);
    if system.processes().values().any(|p| p.cmd().is_empty()) {
        process_details(ids)
    } else {
        system
    }
}

fn main_directory(args: &[std::ffi::OsString]) -> Option<PathBuf> {
    let mut target = None;
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy();
        if arg.starts_with("--type=") || arg == "--type" || arg == "app-server" {
            return None;
        }
        let value = if arg == "--user-data-dir" {
            Some(PathBuf::from(args.next()?))
        } else {
            arg.strip_prefix("--user-data-dir=").map(PathBuf::from)
        };
        if let Some(path) = value {
            if path.as_os_str().is_empty() || target.replace(path).is_some() {
                return None;
            }
        }
    }
    target
}

fn same_directory(path: &Path, data: &Path) -> bool {
    // QueryFullProcessImageName and Store registration can disagree on
    // the Win32 extended drive prefix. Never strip arbitrary device prefixes.
    fn normalized(path: &Path) -> String {
        let path = path.to_string_lossy().replace('/', "\\");
        if let Some(drive) = path.strip_prefix(r"\\?\") {
            if drive.as_bytes().get(1..3) == Some(b":\\")
                && drive.as_bytes()[0].is_ascii_alphabetic()
            {
                return drive.to_owned();
            }
        }
        path
    }
    normalized(path).eq_ignore_ascii_case(&normalized(data))
}

fn main_profile(args: &[std::ffi::OsString], data: &Path) -> bool {
    main_directory(args).is_some_and(|path| same_directory(&path, data))
}

struct Snapshot {
    pids: Vec<u32>,
    matches: Vec<Started>,
    scan: Scan,
}

// Record the outcome of comparisons, never paths or raw process arguments.
#[derive(Default, Copy, Clone, PartialEq, Eq)]
struct Scan {
    unreadable: usize,
    matching_dir: usize,
    receipt_image: &'static str,
    receipt_args: &'static str,
    proxy_arg: &'static str,
}

fn proxy_arg(args: &[std::ffi::OsString], proxy: Option<Endpoint>) -> &'static str {
    let Some(proxy) = proxy else { return "default" };
    let expected = proxy.browser_args();
    let mut flags = args
        .iter()
        .filter(|arg| arg.to_string_lossy().starts_with("--proxy-server="));
    match flags.next() {
        None => "missing",
        Some(flag) if flag == expected[0].as_str() && flags.next().is_none() => "match",
        _ => "different",
    }
}

impl Snapshot {
    fn candidate(&self, before: &[u32], receipt: Option<u32>) -> Result<Option<Started>> {
        ensure!(
            self.matches.len() <= 1,
            "同一独立目录出现多个桌面主进程，请关闭重复窗口"
        );
        let Some(&p) = self.matches.first() else {
            return Ok(None);
        };
        // A successful launcher may hand off to a different PID. Accept that
        // handoff only after the launcher exited and only for a new main process.
        if before.contains(&p.pid)
            || receipt.is_some_and(|id| id != p.pid && self.pids.contains(&id))
        {
            return Ok(None);
        }
        Ok(Some(p))
    }
}

// Query arguments only for matching executables. A recycled PID, another
// user's profile, a renderer and the default Codex window must all be ignored.
fn snapshot(exe: &Path, data: &Path, packaged: bool) -> Result<Snapshot> {
    inspect_desktops(exe, data, packaged, None, None)
}
fn inspect_desktops(
    exe: &Path,
    data: &Path,
    packaged: bool,
    receipt: Option<Started>,
    proxy: Option<Endpoint>,
) -> Result<Snapshot> {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let name = exe.file_name().context("桌面程序路径无效")?;
    let pids: Vec<_> = system
        .processes()
        .iter()
        .filter_map(|(id, p)| p.name().eq_ignore_ascii_case(name).then_some(*id))
        .collect();
    let ids = pids.iter().map(|p| p.as_u32()).collect();
    let system = desktop_details(&pids);
    let mut found = vec![];
    let mut scan = Scan {
        receipt_image: "absent",
        receipt_args: "absent",
        proxy_arg: "unknown",
        ..Default::default()
    };
    for pid in pids {
        let Some(p) = system.process(pid) else {
            continue;
        };
        let launched = receipt.filter(|r| r.pid == pid.as_u32());
        let image = p.exe().map(|path| same_directory(path, exe));
        let profile = main_profile(p.cmd(), data);
        scan.unreadable += usize::from(p.cmd().is_empty() || image.is_none());
        scan.matching_dir += usize::from(profile);
        if launched.is_some() {
            scan.receipt_image = match image {
                Some(true) => "match",
                Some(false) => "different",
                None => "unreadable",
            };
            scan.receipt_args = if p.cmd().is_empty() {
                "unreadable"
            } else if profile {
                "match"
            } else if main_directory(p.cmd()).is_some() {
                "different_profile"
            } else {
                "no_main_profile"
            };
        }
        // The Store helper rechecks the registered manifest before spawning
        // this exact child. Windows can report a different installation path.
        // Only the original child can use this proof, never a handoff, a
        // pre-existing process, or a direct launch. Recheck its package,
        // creation time and liveness before counting it as a match.
        let store_receipt = packaged
            && launched.is_some()
            && image == Some(false)
            && p.exe()
                .is_some_and(|path| store_path(path) && store_desktop_entry(path));
        let candidate = profile && (image == Some(true) || store_receipt);
        if launched.is_some() && found.is_empty() || candidate {
            scan.proxy_arg = proxy_arg(p.cmd(), proxy);
        }
        if candidate {
            let identity = identify(pid.as_u32(), packaged).map_err(recovery::process_error)?;
            ensure!(launched.is_none_or(|r| r == identity), "桌面进程身份已变化");
            if store_receipt {
                scan.receipt_image = "store_receipt";
            }
            found.push(identity);
        }
    }
    Ok(Snapshot {
        pids: ids,
        matches: found,
        scan,
    })
}

// Even if Windows cannot expose the command line, the receipt identifies
// the process we started. Retaining its proxy grants no permission to kill it
// or overwrite its profile.
#[derive(Debug)]
pub(super) struct UnconfirmedDesktop(pub Started, &'static str);
impl std::fmt::Display for UnconfirmedDesktop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.1)
    }
}
impl std::error::Error for UnconfirmedDesktop {}

#[derive(Default)]
struct Stability(Option<(Started, Instant)>);

impl Stability {
    fn observed(&mut self, process: Started, now: Instant) -> bool {
        // A missing snapshot is not proof of exit. Still require two complete
        // matches for the exact same PID and process creation time.
        if let Some((last, since)) = self.0 {
            if last == process {
                return now.duration_since(since) >= Duration::from_millis(950);
            }
        }
        self.0 = Some((process, now));
        false
    }
}

async fn start_desktop(
    home: &Path,
    dir: &Path,
    cli: &Path,
    lease: Lease,
    with_link: bool,
) -> Result<Started> {
    let proxy = lease.endpoint();
    let port = proxy.map_or(0, Endpoint::port);
    let start = Instant::now();
    let data = home.join("desktop");
    std::fs::create_dir_all(&data)?;
    let mut pipes = with_link.then(bridge::Pipes::new).transpose()?;
    let mut refreshed = false;
    let (exe, packaged, receipt, before) = loop {
        let desktop = resolve(cli)?;
        let (exe, packaged) = match &desktop {
            Desktop::Direct(path) => (path.clone(), false),
            Desktop::Store(gui) => (gui.exe.clone(), true),
        };
        let before = snapshot(&exe, &data, packaged)?;
        diagnostic!(
            "desktop.before",
            port = port,
            store = packaged,
            processes = before.pids.len(),
            existing = before.matches.len(),
            unreadable = before.scan.unreadable
        );
        ensure!(
            before.matches.is_empty(),
            "此实例的独立桌面已打开，请先退出该窗口"
        );
        let receipt = match desktop {
            Desktop::Store(gui) => {
                match package::activate(gui, home, dir, proxy, pipes.as_ref().map(|p| p.name))
                    .await?
                {
                    Some(package::Reply::Stale) if !refreshed => {
                        refreshed = true;
                        continue;
                    }
                    Some(package::Reply::Stale) => bail!("商店包已更换，请稍后重试"),
                    Some(package::Reply::Failed) => {
                        bail!("商店包未能创建桌面进程，请检查应用注册和项目目录")
                    }
                    Some(package::Reply::Started(created, helper)) => {
                        if let Some(p) = &mut pipes {
                            p.peer = helper;
                        }
                        Some(created)
                    }
                    None => None,
                }
            }
            Desktop::Direct(_) => Some(child_identity(
                &bridge::spawn(
                    desktop_command(&exe, home, dir, proxy),
                    pipes.as_ref().map(|p| p.name),
                )
                .context("无法启动 Codex 桌面版")?,
            )?),
        };
        break (exe, packaged, receipt, before.pids);
    };
    let pid = receipt.map(|p| p.pid);
    diagnostic!(
        "desktop.receipt",
        port = port,
        client = pid.unwrap_or_default(),
        ms = start.elapsed().as_millis()
    );
    let until = Instant::now() + Duration::from_secs(15);
    let mut stable = Stability::default();
    let mut last = None;
    let mut attempts = 0u32;
    while Instant::now() < until {
        let current = inspect_desktops(&exe, &data, packaged, receipt, proxy)?;
        attempts += 1;
        let scan = current.scan;
        let state = (scan, current.matches.len());
        if last != Some(state) {
            diagnostic!(
                "desktop.scan",
                port = port,
                client = pid.unwrap_or_default(),
                attempt = attempts,
                image = scan.receipt_image,
                args = scan.receipt_args,
                proxy_arg = scan.proxy_arg,
                unreadable = scan.unreadable,
                matching_dir = scan.matching_dir,
                matches = current.matches.len()
            );
            last = Some(state);
        }
        if let Some(p) = current.candidate(&before, pid)? {
            if stable.observed(p, Instant::now()) {
                diagnostic!(
                    "desktop.confirmed",
                    client = p.pid,
                    port = port,
                    proxy_arg = scan.proxy_arg,
                    attempts = attempts,
                    ms = start.elapsed().as_millis()
                );
                lease.attach(p).await?;
                if proxy.is_some() && scan.proxy_arg != "match" {
                    diagnostic!(
                        "desktop.proxy_mismatch",
                        client = p.pid,
                        port = port,
                        proxy_arg = scan.proxy_arg
                    );
                    let message = "窗口已打开，但代理设置与所选节点不一致。请先保存工作，再点「强制关闭并重启」。";
                    return Err(anyhow::Error::new(UnconfirmedDesktop(p, message))
                        .context(crate::proxy::ConnectionFailure(message)));
                }
                if let Some(link) = pipes.take().filter(|_| receipt == Some(p)) {
                    if link.attach(p).is_err() {
                        diagnostic!("desktop.pipe_unavailable", client = p.pid);
                    }
                }
                return Ok(p);
            }
        }
        tokio::time::sleep(Duration::from_millis(220)).await;
    }
    diagnostic!(
        "desktop.timeout",
        port = port,
        client = pid.unwrap_or_default(),
        attempts = attempts,
        ms = start.elapsed().as_millis()
    );
    let Some(created) = receipt else {
        bail!("商店激活未返回回执，未找到独立桌面。请检查 Windows 商店应用注册。")
    };
    if proxy.is_some()
        && !before.contains(&created.pid)
        && identify(created.pid, packaged).ok() == Some(created)
    {
        lease.attach(created).await?;
        diagnostic!("desktop.proxy_retained", client = created.pid, port = port);
        return Err(UnconfirmedDesktop(
            created,
            "Codex 进程仍在运行，但未确认窗口归属。已保留代理，请先导出日志，无需重复启动。",
        )
        .into());
    }
    bail!("未确认独立桌面主进程，请检查对应窗口是否正常打开。")
}

/// Reject a leftover Desktop even when the launch receipt/PID was never
/// committed. A switch must not write to an open profile.
pub(crate) fn ensure_closed(home: &Path) -> Result<()> {
    ensure!(
        !profile_busy(home)?,
        "检测到此实例的 Codex 窗口或后台进程仍在运行，请关闭后重试。"
    );
    Ok(())
}

pub(crate) fn profile_busy(home: &Path) -> Result<bool> {
    Ok(!profile_processes(home)?.is_empty())
}

fn profile_processes(home: &Path) -> Result<Vec<u32>> {
    let data = home.join("desktop");
    if !data.try_exists()? {
        return Ok(Vec::new());
    }
    Ok(desktop_inventory(&data, None)?.matches)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum TrackedPid {
    Absent,
    Other,
    PossibleOwner,
}
struct Inventory {
    matches: Vec<u32>,
    tracked: TrackedPid,
}

// Re-enumerate on every attempt. A name can rule out a stale PID, never
// prove ownership. Only an exact main profile can be a recovery candidate.
fn desktop_inventory(data: &Path, tracked: Option<u32>) -> Result<Inventory> {
    let custom = std::env::var_os("CODEXDOCK_DESKTOP").map(PathBuf::from);
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    ensure!(
        system.process(Pid::from_u32(std::process::id())).is_some(),
        "无法读取 Windows 进程列表，请稍后重试"
    );
    let mut observed = TrackedPid::Absent;
    let pids = system
        .processes()
        .iter()
        .filter_map(|(pid, p)| {
            let desktop = p.name().eq_ignore_ascii_case("ChatGPT.exe")
                || p.name().eq_ignore_ascii_case("Codex.exe")
                || custom
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .is_some_and(|n| p.name().eq_ignore_ascii_case(n));
            if tracked == Some(pid.as_u32()) {
                observed = if desktop || p.name().is_empty() {
                    TrackedPid::PossibleOwner
                } else {
                    TrackedPid::Other
                };
            }
            desktop.then_some(*pid)
        })
        .collect::<Vec<_>>();
    let system = desktop_details(&pids);
    let mut matches = Vec::new();
    for pid in pids {
        let Some(process) = system.process(pid) else {
            continue;
        };
        let Some(profile) = main_directory(process.cmd()) else {
            continue;
        };
        if same_directory(&profile, data) {
            matches.push(pid.as_u32());
        } else if tracked == Some(pid.as_u32()) {
            observed = TrackedPid::Other;
        }
    }
    Ok(Inventory {
        matches,
        tracked: observed,
    })
}

pub async fn start(
    u: &Unit,
    a: &Account,
    root: &Path,
    cli: &Path,
    route: Option<Route>,
    with_link: bool,
) -> Result<Started> {
    ensure!(u.bound() == Some(&a.id) && a.active(), "请验证并绑定账号");
    ensure!(!running(u)?, "实例已启动");
    let home = u.home(root);
    ensure!(a.home(root) == home, "登录目录与实例不一致");
    let dir = u.project_dir(root);
    if u.profile.working_dir.is_none() {
        std::fs::create_dir_all(&dir)?;
    }
    ensure!(dir.is_dir(), "项目目录不存在，请先编辑实例");
    ensure!(
        u.proxy == route.as_ref().map(|r| r.id),
        crate::proxy::ConnectionFailure("实例代理配置已变化，请重新启动")
    );
    let lease = match Lease::open_for(route.clone(), Some(u.number)).await {
        Ok(lease) => lease,
        Err(error) if route.is_some() && crate::proxy::installed() => {
            // Retry only before creating a client. A fresh lease uses a
            // different local listener but always the same selected node.
            diagnostic!(
                "proxy.retry",
                unit = u.number,
                error = crate::diagnostics::failure(&error)
            );
            tokio::time::sleep(Duration::from_millis(450)).await;
            Lease::open_for(route, Some(u.number)).await?
        }
        Err(error) => return Err(error),
    };
    let proxy = lease.endpoint();
    diagnostic!(
        "instance.launch",
        unit = u.number,
        desktop = u.profile.launch_mode == InstanceLaunchMode::App,
        port = proxy.map_or(0, Endpoint::port)
    );
    let started = match u.profile.launch_mode {
        InstanceLaunchMode::App => {
            ensure_closed(&home)?;
            state::prepare(&home)?;
            return start_desktop(&home, &dir, cli, lease, with_link).await;
        }
        InstanceLaunchMode::Cli => {
            std::fs::create_dir_all(&home)?;
            let mut cmd = clean_command(cli, &home, &dir, proxy);
            if let Some(id) = state::last_cli_thread(&home, &dir) {
                cmd.arg("resume").arg(id.to_string());
            }
            let mut child = cmd
                .creation_flags(CREATE_NEW_CONSOLE.0)
                .spawn()
                .context("无法启动 Codex CLI")?;
            let birth = birth(HANDLE(child.as_raw_handle()))?;
            tokio::time::sleep(Duration::from_millis(950)).await;
            ensure!(
                child.try_wait()?.is_none(),
                "Codex CLI 提前退出，请检查命令行安装"
            );
            Started {
                pid: child.id(),
                birth,
            }
        }
    };
    lease.attach(started).await?;
    Ok(started)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_and_cli_isolate_each_proxy_to_one_command() {
        let path = Path::new("fixture");
        let one = Endpoint::new(14871).unwrap();
        let two = Endpoint::new(14872).unwrap();
        let desktop = desktop_command(path, path, path, Some(one));
        let cli = clean_command(path, path, path, Some(two));
        for (cmd, target) in [(&desktop, one), (&cli, two)] {
            let vars: std::collections::HashMap<_, _> = cmd
                .get_envs()
                .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
                .collect();
            for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
                assert_eq!(vars[key], target.url());
            }
            assert_eq!(vars["NO_PROXY"], "localhost,127.0.0.1,::1,[::1]");
        }
        assert!(desktop
            .get_args()
            .any(|a| a == "--proxy-server=http://127.0.0.1:14871"));
        assert!(cli.get_args().next().is_none());
        let plain = desktop_command(path, path, path, None);
        assert!(!plain
            .get_args()
            .any(|a| a.to_string_lossy().starts_with("--proxy-server")));
        assert!(!plain
            .get_envs()
            .any(|(k, _)| k.to_string_lossy().contains("PROXY")));
    }

    #[test]
    fn desktop_proof_requires_the_same_identity_and_exact_proxy() {
        let mut stable = Stability::default();
        let now = Instant::now();
        let a = Started {
            pid: 123,
            birth: 777,
        };
        let b = Started {
            pid: 123,
            birth: 778,
        };
        assert!(!stable.observed(a, now));
        assert!(!stable.observed(a, now + Duration::from_millis(949)));
        assert!(!stable.observed(b, now + Duration::from_secs(1)));
        assert!(stable.observed(b, now + Duration::from_secs(3)));
        let proxy = Endpoint::new(14871).unwrap();
        let args: Vec<_> = proxy.browser_args().into_iter().map(Into::into).collect();
        assert_eq!(proxy_arg(&args, Some(proxy)), "match");
        assert_eq!(proxy_arg(&args, Endpoint::new(14872).ok()), "different");
        assert_eq!(proxy_arg(&[], Some(proxy)), "missing");
        assert!(same_directory(
            Path::new(r"\\?\C:\实例\desktop"),
            Path::new("c:/实例/desktop")
        ));
        assert!(!same_directory(
            Path::new(r"\\.\C:\实例\desktop"),
            Path::new("c:/实例/desktop")
        ));
    }

    #[test]
    fn store_entry_excludes_cli_and_unrelated_programs() {
        assert!(store_desktop_entry(Path::new(
            r"C:\WindowsApps\pkg\APP\ChatGPT.exe"
        )));
        assert!(store_desktop_entry(Path::new(
            r"D:\WindowsApps\pkg\app\CODEX.EXE"
        )));
        for other in [
            r"C:\WindowsApps\pkg\app\resources\codex.exe",
            r"C:\WindowsApps\pkg\app\other.exe",
            r"app\Codex.exe",
        ] {
            assert!(!store_desktop_entry(Path::new(other)));
        }
    }

    #[test]
    fn launch_handoff_excludes_previous_instances() {
        let candidate = Started { pid: 12, birth: 1 };
        let mut s = Snapshot {
            pids: vec![11, 12],
            matches: vec![candidate],
            scan: Scan::default(),
        };
        assert_eq!(s.candidate(&[], Some(12)).unwrap(), Some(candidate));
        assert_eq!(s.candidate(&[12], None).unwrap(), None);
        assert_eq!(s.candidate(&[], Some(11)).unwrap(), None);
        s.pids.remove(0);
        assert_eq!(s.candidate(&[], Some(11)).unwrap(), Some(candidate));
        s.matches.push(Started { pid: 13, birth: 2 });
        assert!(s.candidate(&[], None).is_err());
    }
    #[tokio::test]
    #[ignore = "set CODEXDOCK_TEST_HELPER to a built CodexDock.exe to open an empty Store profile"]
    async fn isolated_store_desktop() {
        if std::env::var_os("CODEXDOCK_TEST_HELPER").is_none() {
            return;
        }
        run_store(false).await;
    }

    #[tokio::test]
    #[ignore = "opens a blank Store profile with a verified core and loopback node"]
    async fn isolated_store_with_proxy() {
        run_store(true).await;
    }

    async fn run_store(proxied: bool) {
        if std::env::var_os("CODEXDOCK_TEST_DIAGNOSTICS").is_some() {
            crate::diagnostics::init();
        }
        let root = crate::tests::Sandbox::new();
        let base = root.0.join("isolated 测试");
        let mut account = Account::new(crate::model::Contact {
            email: "test@example.org".into(),
            ..Default::default()
        })
        .unwrap();
        account.access = crate::model::Access::Verified;
        let mut unit = Unit::new(1, "Test".into(), None);
        account.login_dir = Some(unit.profile.user_data_dir.clone());
        let home = unit.home(&base);
        let data = home.join("desktop");
        let exe = crate::codex::cli().unwrap();
        let Desktop::Store(gui) = resolve(&exe).unwrap() else {
            panic!("Store app required")
        };
        println!(
            "test root: {} / entry: {}",
            root.0.display(),
            gui.exe.display()
        );
        unit.profile.bind_account_id = Some(account.id.clone());
        async fn wait_for(unit: &Unit, shown: bool) -> bool {
            for _ in 0..80 {
                if control::visible_main(unit).is_some() == shown {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(125)).await;
            }
            false
        }
        // First launch, restart on the same account, then switch accounts
        // without changing the profile directory.
        for round in 0..if proxied { 1 } else { 3 } {
            if round == 2 {
                account.id = crate::model::new_id();
                unit.profile.bind_account_id = Some(account.id.clone());
            }
            let node = if proxied {
                Some(crate::proxy::tests::local_node().await)
            } else {
                None
            };
            let route = node.as_ref().map(|(route, _)| route.clone());
            unit.proxy = route.as_ref().map(|r| r.id);
            let started = start(&unit, &account, &base, &exe, route, false)
                .await
                .unwrap();
            unit.profile.last_pid = Some(started.pid);
            unit.birth = started.birth;
            println!("verified pid {} and package identity", started.pid);
            let result: Result<()> = async {
                ensure!(wait_for(&unit, true).await, "no visible main window");
                // An empty Store profile can re-show the same HWND when the
                // sign-in view replaces the startup view. Let that resize
                // finish before exercising close-to-tray. Some builds open
                // directly at their final size, so bound the wait.
                if !proxied {
                    let hwnd = control::visible_main(&unit).context("missing startup window")?;
                    let mut initial = RECT::default();
                    unsafe { GetWindowRect(hwnd, &mut initial)? };
                    for _ in 0..80 {
                        tokio::time::sleep(Duration::from_millis(125)).await;
                        let mut rect = RECT::default();
                        unsafe { GetWindowRect(hwnd, &mut rect)? };
                        if rect.right - rect.left != initial.right - initial.left {
                            break;
                        }
                    }
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                ensure!(snapshot(&gui.exe, &data, true)?.matches == vec![started]);
                // A Store registration can use a different path than Windows
                // reports for the running image. Exercise the real handle,
                // package and profile checks with only that path changed.
                let alias = base.join("alternate").join(gui.exe.file_name().unwrap());
                let scan =
                    |packaged, receipt| inspect_desktops(&alias, &data, packaged, receipt, None);
                let verified = scan(true, Some(started))?;
                ensure!(
                    verified.matches == vec![started],
                    "Store path mismatch rejected the launched desktop"
                );
                ensure!(verified.scan.receipt_image == "store_receipt");
                ensure!(scan(false, Some(started))?.matches.is_empty());
                ensure!(scan(true, None)?.matches.is_empty());
                let stale = Started {
                    birth: started.birth + 1,
                    ..started
                };
                ensure!(scan(true, Some(stale)).is_err());
                if let Some((_, listener)) = node {
                    // Inspect only the HTTP method. Never forward any traffic.
                    use tokio::io::AsyncReadExt;
                    let (mut connection, _) =
                        tokio::time::timeout(Duration::from_secs(12), listener.accept())
                            .await
                            .context("no traffic reached the assigned instance node")??;
                    let mut method = [0; 8];
                    tokio::time::timeout(
                        Duration::from_secs(5),
                        connection.read_exact(&mut method),
                    )
                    .await??;
                    ensure!(&method == b"CONNECT ", "expected a proxy tunnel");
                    drop(connection);
                    // Refuse any speculative connections still queued at our
                    // dummy upstream before waiting for the Store app to exit.
                    drop(listener);
                    let mut copy = unit.clone();
                    // A stale receipt must reconnect to this exact Store
                    // window without applying a queued proxy change.
                    copy.profile.last_pid = Some(std::process::id());
                    copy.birth = (11_644_473_600 + System::boot_time() - 60) * 10_000_000;
                    copy.boot_id = Some(uuid::Uuid::new_v4());
                    copy.configure_proxy(None);
                    ensure!(reconcile(&mut copy, &base)?);
                    ensure!(
                        copy.profile.last_pid == Some(started.pid) && copy.birth == started.birth
                    );
                    ensure!(copy.proxy == unit.proxy && copy.pending_proxy.is_some());
                    ensure!(running(&copy)?);
                    // Reproduce a live window that the manager shows as stopped.
                    copy.stopped();
                    let path = base.clone();
                    tokio::task::spawn_blocking(move || close_instance(&copy, &path, true))
                        .await??;
                    ensure!(!running(&unit)?, "test instance did not exit");
                    return Ok(());
                }
                ensure!(ensure_closed(&home).is_err());
                ensure!(std::fs::read_dir(&home)?.count() > 1);
                for folder in [&home, &data] {
                    let marker = folder.join("dock-continuity-test");
                    if round == 0 {
                        std::fs::write(marker, b"persist")?;
                    } else {
                        ensure!(std::fs::read(marker)? == b"persist");
                    }
                }
                ensure!(
                    start_desktop(&home, &base, &exe, Lease::open(None).await?, false)
                        .await
                        .is_err_and(|e| e.to_string().contains("已打开"))
                );
                let mut other = unit.clone();
                other.profile.user_data_dir = format!("instances/{}", crate::model::new_id());
                ensure!(
                    stop(&other, &base).is_err() && running(&unit)?,
                    "accepted mismatched profile"
                );
                // A startup transition can also leave the fixture minimized.
                // Verify that this same process can restore its own window.
                if control::visible_main(&unit).is_none() {
                    focus(&unit)?;
                    ensure!(wait_for(&unit, true).await, "failed to restore test window");
                }
                let window = control::visible_main(&unit).context("missing main HWND")?;
                if round != 0 {
                    unsafe {
                        PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0))?;
                    }
                    ensure!(
                        wait_for(&unit, false).await && background(&unit),
                        "X did not hide the window"
                    );
                    println!("X hid instance, mismatched profile was rejected");
                }
                if round == 1 {
                    focus(&unit)?;
                    ensure!(wait_for(&unit, true).await, "failed to show hidden window");
                    tokio::time::sleep(Duration::from_millis(700)).await;
                    ensure!(
                        control::visible_main(&unit) == Some(window),
                        "restored the wrong window"
                    );
                    unsafe {
                        let _ = ShowWindowAsync(window, SW_MINIMIZE);
                    }
                    ensure!(wait_for(&unit, false).await, "failed to minimize");
                    focus(&unit)?;
                    ensure!(
                        wait_for(&unit, true).await,
                        "failed to restore minimized window"
                    );
                    unsafe {
                        let _ = ShowWindowAsync(window, SW_MINIMIZE);
                    }
                    ensure!(wait_for(&unit, false).await, "failed to minimize again");
                    unsafe {
                        PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0))?;
                    }
                    for _ in 0..30 {
                        if background(&unit) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    ensure!(background(&unit), "failed to hide minimized window");
                    focus(&unit)?;
                    ensure!(
                        wait_for(&unit, true).await && control::visible_main(&unit) == Some(window),
                        "failed to restore hidden minimized window"
                    );
                    println!("restored same HWND after X, minimization and both together");
                }
                let started_close = Instant::now();
                let copy = unit.clone();
                let path = base.clone();
                tokio::task::spawn_blocking(move || stop(&copy, &path)).await??;
                ensure!(!running(&unit)?, "instance did not exit");
                ensure!(snapshot(&gui.exe, &data, true)?.matches.is_empty());
                ensure_closed(&home)?;
                println!(
                    "stopped verified {} instance in {:?}",
                    ["new", "restored", "hidden"][round],
                    started_close.elapsed()
                );
                Ok(())
            }
            .await;
            // A failed assertion must not leave the isolated fixture running.
            if running(&unit).unwrap()
                && snapshot(&gui.exe, &data, true).unwrap().matches == vec![started]
            {
                unsafe {
                    let handle = OpenProcess(
                        PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                        false,
                        started.pid,
                    )
                    .unwrap();
                    assert_eq!(birth(handle).unwrap(), started.birth);
                    TerminateProcess(handle, 0).unwrap();
                    let _ = WaitForSingleObject(handle, 5000);
                    let _ = CloseHandle(handle);
                }
            }
            unit.stopped();
            tokio::time::sleep(Duration::from_millis(900)).await;
            result.unwrap();
        }
    }
    #[test]
    fn main_process_requires_exact_and_unique_directory() {
        let target = Path::new(r"C:\a b\工作");
        let check =
            |args: &[&str]| main_profile(&args.iter().map(Into::into).collect::<Vec<_>>(), target);
        assert!(check(&["ChatGPT", "--user-data-dir=c:/A b/工作"]));
        assert!(check(&["ChatGPT", "--user-data-dir", r"C:\a b\工作"]));
        assert!(!check(&[
            "ChatGPT",
            "--type=renderer",
            r"--user-data-dir=C:\a b\工作"
        ]));
        assert!(!check(&["ChatGPT", r"--user-data-dir=C:\a b\工作2"]));
        assert!(!check(&[
            "ChatGPT",
            "--user-data-dir=other",
            r"--user-data-dir=C:\a b\工作"
        ]));
        assert!(!check(&["ChatGPT"]));
    }
}
