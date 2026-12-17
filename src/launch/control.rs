//! Window visibility and process lifetime are independent on Windows.
use super::*;
use std::os::windows::io::{FromRawHandle, OwnedHandle};

#[derive(Default)]
struct Windows {
    pid: u32,
    main: Vec<HWND>,
    dialog: bool,
}

fn owner_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> BOOL {
    let state = &mut *(param.0 as *mut Windows);
    if owner_pid(hwnd) != state.pid {
        return true.into();
    }
    let mut buf = [0; 128];
    let len = GetClassNameW(hwnd, &mut buf);
    let class = String::from_utf16_lossy(&buf[..len as usize]);
    let visible = IsWindowVisible(hwnd).as_bool();
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let owned = GetWindow(hwnd, GW_OWNER).is_ok();
    if visible && (class == "#32770" || (owned && style & WS_CAPTION.0 == WS_CAPTION.0)) {
        state.dialog = true;
    }
    // The Store client keeps its hidden main HWND after X. Never show its
    // tray, IME, splash, tooltip, power or Chromium utility windows.
    let main_class = class == "Chrome_WidgetWin_1" || class == "Chrome_WidgetWin_2";
    if !owned
        && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
        && (main_class
            || (visible
                && style & WS_CAPTION.0 == WS_CAPTION.0
                && !class.starts_with("Chrome_WidgetWin_")
                && class != "#32770"))
        && GetWindowTextLengthW(hwnd) > 0
    {
        state.main.push(hwnd);
    }
    true.into()
}

fn windows(unit: &Unit) -> Result<Windows> {
    ensure!(running(unit)?, "实例已停止");
    let mut state = Windows {
        pid: unit.profile.last_pid.unwrap(),
        ..Windows::default()
    };
    unsafe {
        EnumWindows(Some(collect), LPARAM(&mut state as *mut Windows as isize))?;
    }
    Ok(state)
}

fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

pub fn background(unit: &Unit) -> bool {
    unit.profile.launch_mode == InstanceLaunchMode::App
        && windows(unit).is_ok_and(|w| !w.main.into_iter().any(visible))
}

#[cfg(test)]
pub(super) fn visible_main(unit: &Unit) -> Option<HWND> {
    windows(unit)
        .ok()?
        .main
        .into_iter()
        .find(|&w| visible(w) && unsafe { !IsIconic(w).as_bool() })
}

pub fn focus(unit: &Unit) -> Result<()> {
    let state = windows(unit)?;
    let hwnd = state
        .main
        .into_iter()
        .min_by_key(|&hw| (!visible(hw), unsafe { IsIconic(hw).as_bool() }))
        .context("未找到实例主窗口，可在工作台点击「重启」恢复")?;
    ensure!(
        owner_pid(hwnd) == state.pid && running(unit)?,
        "实例窗口已变化，请重试"
    );
    unsafe {
        if !visible(hwnd) || IsIconic(hwnd).as_bool() {
            let show = if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindowAsync(hwnd, show);
            // Bound the wait for the other thread to process the show request.
            let _ = SendMessageTimeoutW(
                hwnd,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                150,
                None,
            );
        }
        let _ = SetForegroundWindow(hwnd);
        if !visible(hwnd) || IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        if owner_pid(GetForegroundWindow()) != state.pid {
            let _ = FlashWindowEx(&FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_TRAY,
                uCount: 3,
                dwTimeout: 0,
            });
        }
    }
    Ok(())
}

// A PID and creation timestamp alone are insufficient for force termination.
// Re-read only that PID's image, launch arguments and Store identity and keep
// a handle to that exact process throughout the close/wait sequence.
fn verify(unit: &Unit, root: &Path, handle: HANDLE) -> Result<()> {
    let pid = unit.profile.last_pid.context("实例已停止")?;
    ensure!(
        pid != std::process::id() && birth(handle)? == unit.birth,
        "实例进程已变化，已取消停止"
    );
    let id = sysinfo::Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[id]),
        true,
        ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::Always)
            .with_cmd(UpdateKind::Always),
    );
    let process = system.process(id).context("找不到目标实例进程")?;
    let exe = process.exe().context("无法核对实例程序路径")?;
    let args = process.cmd();
    match unit.profile.launch_mode {
        InstanceLaunchMode::App => {
            let data = unit.home(root).join("desktop");
            ensure!(main_profile(args, &data), "实例目录不匹配，已取消停止");
            if store_path(exe) {
                package::check_family(handle)?;
                ensure!(
                    exe.ends_with("app/ChatGPT.exe") || exe.ends_with("app/Codex.exe"),
                    "商店程序入口不匹配"
                );
            } else {
                let cli = crate::codex::cli().unwrap_or_default();
                let expected = match resolve(&cli)? {
                    Desktop::Direct(path) => path,
                    Desktop::Store(entry) => {
                        package::check_family(handle)?;
                        entry.exe
                    }
                };
                ensure!(
                    exe.to_string_lossy()
                        .eq_ignore_ascii_case(&expected.to_string_lossy()),
                    "桌面程序路径不匹配"
                );
            }
        }
        InstanceLaunchMode::Cli => {
            let cli = crate::codex::cli()?;
            ensure!(
                (args.len() == 1
                    || (args.len() == 3
                        && args[1] == "resume"
                        && uuid::Uuid::parse_str(&args[2].to_string_lossy()).is_ok()))
                    && exe
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&cli.to_string_lossy()),
                "无法确认此终端属于当前实例，已取消停止"
            );
        }
    }
    Ok(())
}

fn exited(handle: HANDLE, timeout: u32) -> Result<bool> {
    match unsafe { WaitForSingleObject(handle, timeout) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => bail!("无法核对实例退出状态"),
    }
}

// Called on a worker only after the user confirms stop, restart or switching.
pub fn stop(unit: &Unit, root: &Path) -> Result<()> {
    if !running(unit)? {
        return Ok(());
    }
    let pid = unit.profile.last_pid.unwrap();
    let handle = unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE,
            false,
            pid,
        )
        .context("没有权限停止此实例")?;
        OwnedHandle::from_raw_handle(h.0)
    };
    let h = HANDLE(handle.as_raw_handle());
    let outcome = (|| {
        verify(unit, root, h)?;
        let state = windows(unit)?;
        ensure!(!state.dialog, "请先处理实例中的对话框，再重试");
        let mut requested = false;
        for hwnd in state.main.into_iter().filter(|&w| visible(w)) {
            if owner_pid(hwnd) == pid {
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0))?;
                }
                requested = true;
            }
        }
        if requested && exited(h, 1800)? {
            return Ok(());
        }
        // With close-to-tray, WM_CLOSE hides the window but the app never
        // exits. Do not force past a visible save or confirmation dialog.
        verify(unit, root, h)?;
        let remaining = windows(unit)?;
        ensure!(
            !remaining.dialog && !remaining.main.into_iter().any(visible),
            "实例窗口仍在前台，请先处理未保存的工作或确认提示"
        );
        unsafe {
            TerminateProcess(h, 0).context("无法结束该实例的后台进程")?;
        }
        // Store processes can spend several seconds draining pending I/O.
        // The caller is a worker, so wait on the original handle, off the UI.
        ensure!(exited(h, 15000)?, "实例仍在退出，请稍后重试");
        Ok(())
    })();
    if exited(h, 0)? && birth(h)? == unit.birth {
        Ok(())
    } else {
        outcome
    }
}
