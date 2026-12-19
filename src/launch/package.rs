//! Managed Store launches adapted from Cockpit Tools. See NOTICE.md.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use quick_xml::{events::Event, Reader};
use serde::{Deserialize, Serialize};
use std::{env, fs, io::Write, path::PathBuf, process::Stdio, time::Duration};
use windows::{
    core::{HSTRING, PWSTR},
    Win32::Storage::Packaging::Appx::*,
};

const FAMILY: &str = "OpenAI.Codex_2p2nqsd0c76g0";
pub const HELPER: &str = "--codexdock-package-launch";

fn package_string(query: impl FnOnce(&mut u32, PWSTR) -> WIN32_ERROR) -> Result<String> {
    let mut data = vec![0u16; 32768];
    let mut len = data.len() as u32;
    let code = query(&mut len, PWSTR(data.as_mut_ptr()));
    ensure!(
        code == ERROR_SUCCESS && len > 1,
        "无法确认商店包身份（{}）",
        code.0
    );
    Ok(String::from_utf16(&data[..len as usize - 1])?)
}

// The current user's registration is authoritative, including after a Store
// update. Never guess a version directory or run the compatibility stub.
pub fn installed_root() -> Result<Option<PathBuf>> {
    let family = HSTRING::from(FAMILY);
    let (mut count, mut size) = (0, 0);
    unsafe {
        let result =
            GetPackagesByPackageFamily(&family, &mut count, None, &mut size, PWSTR::null());
        if result == ERROR_SUCCESS && count == 0 {
            return Ok(None);
        }
        ensure!(
            result == ERROR_INSUFFICIENT_BUFFER
                && (1..=128).contains(&count)
                && (1..=65536).contains(&size),
            "无法查询 Codex 商店包"
        );
        let mut names = vec![PWSTR::null(); count as usize];
        let mut buf = vec![0u16; size as usize];
        let result = GetPackagesByPackageFamily(
            &family,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut size,
            PWSTR(buf.as_mut_ptr()),
        );
        ensure!(result == ERROR_SUCCESS, "Codex 商店包注册已变化，请重试");
        let mut roots = Vec::new();
        for name in names.iter().take(count as usize) {
            let full = name.to_string()?;
            let version = full
                .split('_')
                .nth(1)
                .unwrap_or_default()
                .split('.')
                .filter_map(|s| s.parse::<u32>().ok())
                .collect::<Vec<_>>();
            let root = PathBuf::from(package_string(|n, p| {
                GetPackagePathByFullName(*name, n, p)
            })?);
            if root.join("app").is_dir() {
                roots.push((version, root));
            }
        }
        Ok(roots
            .into_iter()
            .max_by_key(|(v, _)| v.clone())
            .map(|(_, r)| r))
    }
}

pub fn check_family(handle: HANDLE) -> Result<()> {
    let actual = package_string(|n, p| unsafe { GetPackageFamilyName(handle, n, p) })?;
    ensure!(
        actual.eq_ignore_ascii_case(FAMILY),
        "桌面进程的包身份不匹配"
    );
    Ok(())
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub exe: PathBuf,
    pub app_id: String,
}

fn entry(root: &Path, xml: &str) -> Result<Entry> {
    let mut reader = Reader::from_str(xml);
    let mut found = None;
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Application" => {
                let (mut id, mut relative) = (String::new(), String::new());
                let mut has_parameters = false;
                for attr in e.attributes() {
                    let attr = attr?;
                    let val = attr
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )?
                        .into_owned();
                    match attr.key.as_ref() {
                        b"Id" => id = val,
                        b"Executable" => relative = val.replace('/', "\\"),
                        // Skydive shares ChatGPT.exe with the main app. Only
                        // Application-level parameters select a special launch
                        // mode, unlike parameters on nested protocol handlers.
                        _ if attr.key.local_name().as_ref() == b"Parameters" => {
                            has_parameters |= !val.trim().is_empty();
                        }
                        _ => {}
                    }
                }
                if has_parameters
                    || !matches!(
                        relative.to_ascii_lowercase().as_str(),
                        "app\\chatgpt.exe" | "app\\codex.exe"
                    )
                {
                    continue;
                }
                ensure!(
                    found.is_none() && !id.trim().is_empty(),
                    "无法唯一确定 Codex 商店包的默认桌面入口"
                );
                found = Some(Entry {
                    exe: root.join(relative),
                    app_id: id,
                });
            }
            Event::Eof => break,
            _ => {}
        }
    }
    found.context("商店包缺少可识别的 Codex 桌面入口")
}

pub(super) fn registered(root: &Path) -> Result<Entry> {
    let manifest =
        fs::read_to_string(root.join("AppxManifest.xml")).context("无法读取 Codex 商店包清单")?;
    let gui = entry(root, &manifest)?;
    ensure!(gui.exe.is_file(), "商店登记的 Codex 桌面程序不存在");
    Ok(gui)
}

#[derive(Serialize, Deserialize)]
struct Request {
    #[serde(default)]
    with_link: bool,
    entry: Entry,
    proxy: Option<Endpoint>,
    home: PathBuf,
    dir: PathBuf,
    nonce: uuid::Uuid,
}
impl Request {
    fn receipt(&self) -> PathBuf {
        self.home.join(format!(".dock-launch-{}.json", self.nonce))
    }
}

#[derive(Serialize, Deserialize)]
pub(super) enum Reply {
    Started(Started),
    Stale,
    Failed,
}

fn spawn(req: &Request) -> Result<Reply> {
    let root = PathBuf::from(package_string(|n, p| unsafe {
        GetCurrentPackagePath(n, p)
    })?);
    let actual = registered(&root)?;
    if req.entry != actual {
        return Ok(Reply::Stale);
    }
    let child = bridge::spawn(
        desktop_command(&actual.exe, &req.home, &req.dir, req.proxy),
        &req.home,
        req.with_link,
    )?;
    Ok(Reply::Started(child_identity(&child)?))
}

// Activation rebuilds the environment. Pass the loopback port, never a node
// secret, and recreate the child environment inside the package.
pub fn run_helper(payload: &str) -> Result<()> {
    let family = package_string(|n, p| unsafe { GetCurrentPackageFamilyName(n, p) })?;
    ensure!(family.eq_ignore_ascii_case(FAMILY), "商店包身份不匹配");
    ensure!(payload.len() <= 30000, "启动参数过长");
    let req: Request = serde_json::from_slice(&STANDARD.decode(payload)?)?;
    ensure!(
        req.home.is_absolute() && req.dir.is_absolute(),
        "实例目录无效"
    );
    let reply = spawn(&req)
        .inspect_err(|e| {
            diagnostic!(
                "desktop.spawn_error",
                error = crate::diagnostics::failure(e)
            )
        })
        .unwrap_or(Reply::Failed);
    let mut file = fs::File::create_new(req.receipt())?;
    file.write_all(&serde_json::to_vec(&(req.nonce, reply))?)?;
    Ok(())
}

pub(super) async fn activate(
    gui: Entry,
    home: &Path,
    dir: &Path,
    proxy: Option<Endpoint>,
    with_link: bool,
) -> Result<Option<Reply>> {
    let version = gui
        .exe
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .and_then(|s| s.split('_').nth(1))
        .unwrap_or_default();
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or_default());
    diagnostic!(
        "desktop.store_version",
        major = parts.next().unwrap_or_default(),
        minor = parts.next().unwrap_or_default(),
        build = parts.next().unwrap_or_default(),
        revision = parts.next().unwrap_or_default(),
        port = proxy.map_or(0, Endpoint::port)
    );
    let req = Request {
        with_link,
        entry: gui,
        proxy,
        home: home.into(),
        dir: dir.into(),
        nonce: uuid::Uuid::new_v4(),
    };
    let payload = STANDARD.encode(serde_json::to_vec(&req)?);
    ensure!(payload.len() <= 30000, "实例启动参数过长");
    let system = PathBuf::from(env::var_os("SystemRoot").context("找不到 Windows 目录")?);
    let mut ps =
        tokio::process::Command::new(system.join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    let helper = env::current_exe()?;
    #[cfg(test)]
    let helper = env::var_os("CODEXDOCK_TEST_HELPER")
        .map(PathBuf::from)
        .unwrap_or(helper);
    // Never expand user paths into script text.
    ps.args(["-NoProfile", "-NonInteractive", "-Command",
        r#"$ErrorActionPreference = 'Stop'
        Invoke-CommandInDesktopPackage -PackageFamilyName $env:DOCK_FAMILY -AppId $env:DOCK_APP -PreventBreakaway -Command $env:DOCK_HELPER -Args $env:DOCK_ARGS"#])
        .env("DOCK_APP", &req.entry.app_id).env("DOCK_FAMILY", FAMILY)
        .env("DOCK_HELPER", helper)
        .env("DOCK_ARGS", format!("{HELPER} {payload}"))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0).kill_on_drop(true);
    let mut child = ps.spawn().context("无法启动 Windows 商店包助手")?;
    let result = tokio::time::timeout(Duration::from_secs(15), child.wait()).await;
    diagnostic!(
        "desktop.activation",
        port = proxy.map_or(0, Endpoint::port),
        timed_out = result.is_err(),
        exit = result
            .as_ref()
            .ok()
            .and_then(|r| r.as_ref().ok())
            .and_then(|s| s.code())
            .unwrap_or(-1)
    );
    let receipt = req.receipt();
    let wait = if matches!(result, Ok(Ok(status)) if !status.success()) {
        2
    } else {
        50
    };
    for _ in 0..wait {
        if let Ok(data) = fs::read(&receipt) {
            if let Ok((id, reply)) = serde_json::from_slice::<(uuid::Uuid, Reply)>(&data) {
                if id == req.nonce {
                    let _ = fs::remove_file(&receipt);
                    return Ok(Some(reply));
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Activation can succeed despite a missing receipt. Look for the real
    // profile process once, without issuing another launch.
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_selects_main_app_when_skydive_shares_the_executable() {
        let root = Path::new(r"C:\Program Files\WindowsApps\Test");
        let app = r#"<Application Id="App" Executable="app/ChatGPT.exe" EntryPoint="Windows.FullTrustApplication"><Extensions><Protocol Parameters="--single-argument %1"/></Extensions></Application>"#;
        let shortcut = r#"<Application Id="Skydive" Executable="app/ChatGPT.exe" EntryPoint="Windows.FullTrustApplication" uap10:Parameters="--open-skydive"/>"#;
        for entries in [format!("{app}{shortcut}"), format!("{shortcut}{app}")] {
            let xml = format!(
                r#"<Applications xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10">{entries}</Applications>"#
            );
            let gui = entry(root, &xml).unwrap();
            assert_eq!(gui.app_id, "App");
            assert_eq!(gui.exe, root.join("app/ChatGPT.exe"));
        }
        assert!(entry(root, shortcut).is_err());
    }

    #[test]
    fn manifest_requires_one_unambiguous_desktop_without_launch_arguments() {
        let root = Path::new(r"C:\Test");
        let main = r#"<Application Id="App" Executable="app\Codex.exe"/>"#;
        let other = r#"<Application Id="Other" Executable="app/Codex.exe" Parameters="--other"/>"#;
        assert_eq!(entry(root, main).unwrap().app_id, "App");
        assert!(entry(root, other).is_err());
        let ambiguous = format!("{main}{}", other.replace("--other", " "));
        let error = entry(root, &ambiguous).unwrap_err();
        assert_eq!(crate::diagnostics::failure(&error).to_string(), "package");
        assert!(entry(root, &main.replace(r#"Id="App""#, "")).is_err());
    }

    #[test]
    fn manifest_skips_helpers_and_never_guesses_stub() {
        let root = Path::new(r"C:\Program Files\WindowsApps\Test");
        let xml = r#"<Applications><Application Id="Other" Executable="app/resources/codex.exe"/><Application Id="App" Executable="app/ChatGPT.exe"/></Applications>"#;
        let gui = entry(root, xml).unwrap();
        assert_eq!(gui.exe, root.join("app/ChatGPT.exe"));
        assert_eq!(gui.app_id, "App");
        assert!(entry(root, &xml.replace("app/ChatGPT.exe", "../ChatGPT.exe")).is_err());
        assert!(entry(root, &xml.repeat(2)).is_err());
    }
}
