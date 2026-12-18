//! Window visibility and process lifetime are independent on Windows.
use super::*;
use std::ffi::OsString;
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

fn identity(id: Pid) -> Option<(PathBuf, Vec<OsString>)> {
    let system = process_details(&[id]);
    let process = system.process(id)?;
    Some((process.exe()?.to_owned(), process.cmd().to_vec()))
}

// Only retry missing metadata. Wait on the original handle so a process that
// exits while closing is never replaced by a fresh lookup of a recycled PID.
fn read_identity(
    mut read: impl FnMut() -> Option<(PathBuf, Vec<OsString>)>,
    mut exited: impl FnMut(u32) -> Result<bool>,
) -> Result<(PathBuf, Vec<OsString>)> {
    let mut attempt = || {
        let (exe, args) = read().context("无法读取实例进程信息，请稍后重试")?;
        ensure!(exe.is_absolute(), "无法读取实例程序路径，请稍后重试");
        ensure!(!args.is_empty(), "无法读取实例启动参数，请稍后重试");
        Ok((exe, args))
    };
    let mut result = attempt();
    for delay in [50, 150] {
        if result.is_ok() || exited(delay)? {
            break;
        }
        result = attempt();
    }
    result
}

fn check_directory(args: &[OsString], data: &Path) -> Result<()> {
    let path = main_directory(args).context("无法确认桌面主进程的独立目录，已取消停止")?;
    ensure!(same_directory(&path, data), "实例目录不匹配，已取消停止");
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
    let id = Pid::from_u32(pid);
    let (exe, args) = read_identity(|| identity(id), |wait| exited(handle, wait))?;
    match unit.profile.launch_mode {
        InstanceLaunchMode::App => {
            let data = unit.home(root).join("desktop");
            check_directory(&args, &data)?;
            if store_path(&exe) {
                package::check_family(handle)?;
                ensure!(store_desktop_entry(&exe), "商店程序入口不匹配");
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

// Reuse the stop-time checks on a query-only handle. Discovery never
// requests termination rights or changes the candidate window.
pub(super) fn verified_desktop(unit: &Unit, root: &Path, pid: u32) -> Result<Started> {
    let handle = unsafe {
        OwnedHandle::from_raw_handle(
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )?
            .0,
        )
    };
    let h = HANDLE(handle.as_raw_handle());
    let mut candidate = unit.clone();
    candidate.profile.launch_mode = InstanceLaunchMode::App;
    candidate.profile.last_pid = Some(pid);
    candidate.birth = birth(h)?;
    verify(&candidate, root, h)?;
    ensure!(!exited(h, 0)?, "实例进程已退出，请重试");
    Ok(Started {
        pid,
        birth: candidate.birth,
    })
}

#[cfg(test)]
pub fn stop(unit: &Unit, root: &Path) -> Result<()> {
    close_process(unit, root, false)
}

// Re-enumerate after each close. A stale receipt may point to a dead launcher
// while a new PID still owns the same desktop. Never close by name alone.
pub fn close_instance(unit: &Unit, root: &Path, force: bool) -> Result<()> {
    let home = unit.home(root);
    let mut last_error = None;
    let mut tracked = unit.clone();
    for (pass, delay) in [0, 250, 750].into_iter().enumerate() {
        if delay != 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
        let result = (|| -> Result<()> {
            reconcile(&mut tracked, root)?;
            if tracked.profile.last_pid.is_some() {
                close_process(&tracked, root, force)?;
                tracked.stopped();
            }
            let matches = profile_processes(&home)?;
            ensure!(
                matches.len() <= 1,
                "同一实例有多个桌面窗口进程，请退出重复窗口后重试。"
            );
            for pid in matches {
                let identity = verified_desktop(unit, root, pid)?;
                let mut recovered = unit.clone();
                recovered.profile.launch_mode = InstanceLaunchMode::App;
                track(&mut recovered, identity);
                diagnostic!(
                    "instance.recovered",
                    unit = unit.number,
                    client = pid,
                    attempt = pass + 1
                );
                // close_process checks image, Store identity, directory and
                // creation time again on the actual handle before closing it.
                close_process(&recovered, root, force)?;
            }
            ensure_closed(&home)
        })();
        match result.map_err(recovery::process_error) {
            Ok(()) => {
                diagnostic!("instance.closed", unit = unit.number, attempt = pass + 1);
                return Ok(());
            }
            Err(e) => {
                diagnostic!(
                    "instance.close_error",
                    unit = unit.number,
                    attempt = pass + 1,
                    error = crate::diagnostics::failure(&e)
                );
                last_error = Some(e);
            }
        }
    }
    let error = last_error.unwrap();
    if error.is::<ProcessDenied>() {
        return Err(error);
    }
    Err(error.context("尝试关闭 3 次仍未成功，请完全退出该实例后重试"))
}

fn close_process(unit: &Unit, root: &Path, force: bool) -> Result<()> {
    if !running(unit)? {
        return Ok(());
    }
    let pid = unit.profile.last_pid.unwrap();
    let handle = unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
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
        ensure!(force || !state.dialog, "请先处理实例中的对话框，再重试");
        let mut requested = false;
        for hwnd in state.main.into_iter().filter(|&w| visible(w)) {
            if owner_pid(hwnd) == pid {
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0))?;
                }
                requested = true;
            }
        }
        if requested && exited(h, if force { 1200 } else { 1800 })? {
            return Ok(());
        }
        // A visible window needs explicit permission to discard unsaved work.
        verify(unit, root, h)?;
        let remaining = windows(unit)?;
        ensure!(
            force || (!remaining.dialog && !remaining.main.into_iter().any(visible)),
            "实例窗口仍在前台，请先处理未保存的工作或确认提示"
        );
        // Request termination rights only if graceful close did not work.
        // Hold the first handle while verifying the new handle's creation time.
        let terminate = unsafe {
            OwnedHandle::from_raw_handle(
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE,
                    false,
                    pid,
                )?
                .0,
            )
        };
        let target = HANDLE(terminate.as_raw_handle());
        ensure!(birth(target)? == unit.birth, "实例进程已变化，已取消停止");
        diagnostic!(
            "instance.terminate",
            unit = unit.number,
            client = pid,
            force = force
        );
        unsafe {
            TerminateProcess(target, 0).context("无法结束该实例的后台进程")?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop(args: &[&str]) -> (PathBuf, Vec<OsString>) {
        (
            PathBuf::from(r"C:\app\ChatGPT.exe"),
            args.iter().map(Into::into).collect(),
        )
    }

    #[test]
    fn transient_empty_command_line_is_retried_before_checking_the_profile() {
        let mut samples = [
            Some(desktop(&[])),
            None,
            Some(desktop(&[
                "ChatGPT",
                r"--user-data-dir=C:\profiles\02\desktop",
            ])),
        ]
        .into_iter();
        let mut waits = vec![];
        let (_, args) = read_identity(
            || samples.next().unwrap(),
            |ms| {
                waits.push(ms);
                Ok(false)
            },
        )
        .unwrap();
        assert_eq!(waits, [50, 150]);
        check_directory(&args, Path::new("c:/profiles/02/desktop")).unwrap();
    }

    #[test]
    fn unreadable_command_line_is_not_a_directory_mismatch_and_exit_ends_retry() {
        for (exited, expected) in [(false, 3), (true, 1)] {
            let mut reads = 0;
            let err = read_identity(
                || {
                    reads += 1;
                    Some(desktop(&[]))
                },
                |_| Ok(exited),
            )
            .unwrap_err();
            assert_eq!(reads, expected);
            assert!(err.to_string().contains("无法读取实例启动参数"));
        }
    }

    #[test]
    fn wrong_or_ambiguous_profile_never_retries_or_authorizes_a_stop() {
        let data = Path::new(r"C:\profiles\02\desktop");
        let expected = r"--user-data-dir=C:\profiles\02\desktop";
        for (args, mismatch) in [
            (
                vec!["ChatGPT", r"--user-data-dir=C:\profiles\01\desktop"],
                true,
            ),
            (vec!["ChatGPT", "--type=renderer", expected], false),
            (vec!["ChatGPT", "app-server", expected], false),
            (vec!["ChatGPT", expected, "--user-data-dir"], false),
            (vec!["ChatGPT", expected, expected], false),
            (vec!["ChatGPT"], false),
        ] {
            let (_, args) =
                read_identity(|| Some(desktop(&args)), |_| panic!("unexpected retry")).unwrap();
            let err = check_directory(&args, data).unwrap_err();
            assert_eq!(err.to_string().contains("目录不匹配"), mismatch);
        }
    }
}
