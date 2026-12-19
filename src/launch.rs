use crate::{
    model::{now, Account, Unit},
    upstream::{build_codex_windows_profile_args, InstanceLaunchMode},
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::Command,
};
use windows::Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*};

fn birth(h: HANDLE) -> Result<u64> {
    let mut t = [FILETIME::default(); 4];
    unsafe {
        GetProcessTimes(h, &mut t[0], &mut t[1], &mut t[2], &mut t[3])?;
    }
    Ok((t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64)
}
// Do not release a binding if Windows denies access to its process.
pub fn running(u: &Unit) -> Result<bool> {
    let Some(pid) = u.profile.last_pid else {
        return Ok(false);
    };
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
        Ok(same? == u.birth && wait == WAIT_TIMEOUT)
    }
}
struct Search {
    pid: u32,
    windows: Vec<HWND>,
}
unsafe extern "system" fn callback(hwnd: HWND, param: LPARAM) -> BOOL {
    let s = &mut *(param.0 as *mut Search);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == s.pid && IsWindowVisible(hwnd).as_bool() {
        s.windows.push(hwnd)
    }
    true.into()
}
fn windows(u: &Unit) -> Result<Vec<HWND>> {
    ensure!(running(u)?, "实例已停止");
    let mut s = Search {
        pid: u.profile.last_pid.unwrap(),
        windows: vec![],
    };
    unsafe {
        EnumWindows(Some(callback), LPARAM(&mut s as *mut Search as isize))?;
    }
    ensure!(
        !s.windows.is_empty(),
        "未找到可见窗口，请在 Codex 中检查是否已退出"
    );
    Ok(s.windows)
}
pub fn focus(u: &Unit) -> Result<()> {
    let hwnd = windows(u)?[0];
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}
pub fn request_close(u: &Unit) -> Result<()> {
    for hwnd in windows(u)? {
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0))?;
        }
    }
    Ok(())
}
pub fn start(u: &mut Unit, a: &Account, root: &Path, cli: &Path) -> Result<()> {
    ensure!(u.bound() == Some(&a.id) && a.active(), "请验证并绑定账号");
    ensure!(!running(u)?, "实例已启动");
    let home = a.home(root);
    let dir = u
        .profile
        .working_dir
        .as_ref()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("workspaces").join(&u.profile.id));
    if u.profile.working_dir.is_none() {
        std::fs::create_dir_all(&dir)?
    }
    ensure!(dir.is_dir(), "项目目录不存在，请先编辑实例");
    let appdata = home.join("desktop");
    std::fs::create_dir_all(&appdata)?;
    let mut cmd = match u.profile.launch_mode {
        InstanceLaunchMode::App => {
            let exe = std::env::var_os("CODEXDOCK_DESKTOP")
                .map(std::path::PathBuf::from)
                .or_else(|| cli.parent()?.parent().map(|p| p.join("Codex.exe")))
                .context("请设置 Codex 桌面程序路径")?;
            ensure!(
                exe.is_absolute() && exe.is_file() && exe != cli,
                "未找到 Codex 桌面版，可在实例编辑中选择 CLI"
            );
            let mut c = Command::new(exe);
            c.args(build_codex_windows_profile_args(&[], Some(&appdata)))
                .env("CODEX_ELECTRON_USER_DATA_PATH", &appdata);
            c
        }
        InstanceLaunchMode::Cli => {
            let mut c = Command::new(cli);
            c.creation_flags(CREATE_NEW_CONSOLE.0);
            c
        }
    };
    let mut child = cmd
        .current_dir(dir)
        .env("CODEX_HOME", home)
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .spawn()
        .context("无法启动 Codex 进程")?;
    if child.try_wait()?.is_some() {
        bail!("启动进程提前退出，请检查安装状态")
    }
    u.birth = birth(HANDLE(child.as_raw_handle()))?;
    u.profile.last_pid = Some(child.id());
    u.profile.last_launched_at = Some(now());
    Ok(())
}
