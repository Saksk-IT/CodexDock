#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod cli_transport;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(all(test, windows))]
mod macos {
    mod automatic;
    mod catalog;
    mod desktop_state;
    mod records;
    mod recovery;
    mod settings;
}

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    macos::run()
}

#[cfg(not(any(windows, target_os = "macos")))]
compile_error!("CodexDock supports Windows and macOS.");

#[cfg(windows)]
#[macro_use]
mod diagnostics;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod auth;
#[cfg(windows)]
mod codex;
#[cfg(windows)]
use codexdock_core::credits;
use codexdock_core::{nodes, portable};
#[cfg(windows)]
mod desktop;
#[path = "launch/desktop_rpc.rs"]
mod desktop_rpc;
#[cfg(windows)]
mod forms;
#[cfg(windows)]
mod frame;
#[cfg(windows)]
mod launch;
#[cfg(windows)]
mod model;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod preview;
#[cfg(windows)]
mod protected;
#[cfg(windows)]
mod proxy;
mod skydive_quota;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
mod tasks;
#[cfg(all(windows, test))]
mod tests;
#[cfg(windows)]
mod transfer;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod update;
mod upstream;
#[cfg(windows)]
mod view;
#[cfg(windows)]
mod webview;
#[cfg(windows)]
use std::{cell::RefCell, path::PathBuf};
#[cfg(windows)]
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{Controls::WM_MOUSELEAVE, HiDpi::*, WindowsAndMessaging::*},
    },
};
#[cfg(windows)]
thread_local! {static APP:RefCell<Option<app::App>>= const {RefCell::new(None)};}

#[cfg(windows)]
fn size(hwnd: HWND) -> windows::core::Result<(u32, u32)> {
    let mut rect = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rect)? }
    Ok((rect.right.max(1) as u32, rect.bottom.max(1) as u32))
}
#[cfg(windows)]
unsafe fn show_window(hwnd: HWND) {
    let how = if IsIconic(hwnd).as_bool() {
        SW_RESTORE
    } else {
        SW_SHOW
    };
    let _ = ShowWindow(hwnd, how);
    let _ = SetForegroundWindow(hwnd);
    let _ = InvalidateRect(hwnd, None, false);
}

#[cfg(windows)]
unsafe fn close_main(hwnd: HWND, exit: bool) {
    enum Action {
        Hide,
        Exit,
        Show,
    }
    // Release the App borrow before ShowWindow/DestroyWindow dispatch more messages.
    let action = APP.with(|cell| {
        let Ok(mut ctx) = cell.try_borrow_mut() else {
            return Action::Show;
        };
        let Some(a) = ctx.as_mut() else {
            return Action::Exit;
        };
        // Never leave a hidden window without a way to bring it back.
        if !exit && !a.ui.exit_on_close && !a.updater.restart && a.tray.ensure_manager() {
            return Action::Hide;
        }
        if a.operating() {
            a.updater.restart = false;
            a.toast("操作正在进行，请稍候");
        } else if a.updater.restart && !a.idle() {
            a.updater.restart = false;
            a.toast("请等待当前任务完成后再重启");
        } else if let Err(e) = a.updater.on_exit(&a.root, &a.data.updates) {
            a.toast(format!("更新失败，{e}。可再次选择「彻底退出」。"));
        } else {
            return Action::Exit;
        }
        Action::Show
    });
    match action {
        Action::Hide => {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        Action::Exit => {
            let _ = DestroyWindow(hwnd);
        }
        Action::Show => show_window(hwnd),
    }
}

#[cfg(windows)]
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(result) = frame::nonclient(hwnd, msg, wp, lp) {
        return result;
    }
    if msg == WM_DESTROY {
        taskbar::clear(hwnd);
        PostQuitMessage(0);
        return LRESULT(0);
    }
    // TrackPopupMenu runs a nested message loop. Keep the App available to
    // WM_TIMER and to the menu's WM_COMMAND while it is open.
    match msg {
        tray::TRAY_EVENT if wp.0 == tray::MANAGER_ID as usize => {
            match lp.0 as u32 {
                WM_LBUTTONUP => {
                    APP.with(|c| {
                        if let Ok(mut state) = c.try_borrow_mut() {
                            if let Some(a) = state.as_mut() {
                                a.tray.close_card();
                            }
                        }
                    });
                    show_window(hwnd);
                }
                WM_MOUSEMOVE => APP.with(|c| {
                    if let Ok(mut state) = c.try_borrow_mut() {
                        if let Some(a) = state.as_mut() {
                            a.tray.hover(0);
                        }
                    }
                }),
                WM_RBUTTONUP => {
                    let shown = APP.with(|c| {
                        c.try_borrow_mut().ok().is_some_and(|mut state| {
                            state
                                .as_mut()
                                .is_some_and(|a| a.tray.show_actions().is_ok())
                        })
                    });
                    if !shown {
                        tray::menu(hwnd).unwrap_or_else(|_| show_window(hwnd));
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_COMMAND if lp.0 == 0 && wp.0 == tray::SETTINGS => {
            show_window(hwnd);
            APP.with(|cell| {
                if let Ok(mut slot) = cell.try_borrow_mut() {
                    if let Some(app) = slot
                        .as_mut()
                        .filter(|a| a.popup.is_none() && a.form.is_none() && a.ui.tour.is_none())
                    {
                        app.go(app::workbench::SETTINGS);
                        app.ui.settings_tab = 0;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_COMMAND if lp.0 == 0 && wp.0 == tray::OPEN => {
            show_window(hwnd);
            return LRESULT(0);
        }
        WM_COMMAND if lp.0 == 0 && wp.0 == tray::EXIT => {
            close_main(hwnd, true);
            return LRESULT(0);
        }
        WM_CLOSE => {
            close_main(hwnd, false);
            return LRESULT(0);
        }
        _ => {}
    }
    if msg == WM_COMMAND && lp.0 != 0 && (wp.0 >> 16) as u32 == EN_VSCROLL {
        let _ = InvalidateRect(hwnd, None, false);
    }
    if matches!(
        msg,
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX
    ) {
        if let Some(result) = crate::forms::edit_brush(wp, lp) {
            return result;
        }
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if msg == WM_GETMINMAXINFO {
        let info = &mut *(lp.0 as *mut MINMAXINFO);
        info.ptMinTrackSize = POINT { x: 940, y: 615 };
        return LRESULT(0);
    }
    if msg == WM_PAINT {
        let mut paint = PAINTSTRUCT::default();
        let _ = BeginPaint(hwnd, &mut paint);
        APP.with(|cell| {
            if let Ok(mut ctx) = cell.try_borrow_mut() {
                if let Some(state) = ctx.as_mut() {
                    if state.draw().is_err() {
                        if let Ok((w, h)) = size(hwnd) {
                            if let Ok(c) = paint::Canvas::create(hwnd, w, h) {
                                state.canvas = c;
                                let _ = state.draw();
                            }
                        }
                    }
                }
            }
        });
        let _ = EndPaint(hwnd, &paint);
        return LRESULT(0);
    }
    if msg == WM_DPICHANGED {
        APP.with(|cell| {
            if let Ok(mut state) = cell.try_borrow_mut() {
                if let Some(a) = state.as_mut() {
                    a.canvas.dpi((wp.0 as u16) as f32 / 96.);
                }
            }
        });
        let r = &*(lp.0 as *const RECT);
        let _ = SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        return LRESULT(0);
    }
    let handled = APP.with(|cell| {
        let Ok(mut ctx) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(a) = ctx.as_mut() else { return false };
        let mut repaint = true;
        match msg {
            WM_COMMAND if lp.0 != 0 && (wp.0 >> 16) as u32 == CBN_SELCHANGE => {
                if let Some(f) = &mut a.form {
                    f.model_selected(HWND(lp.0 as _));
                }
            }
            WM_SIZE => {
                if !IsIconic(hwnd).as_bool() {
                    if let Ok((w, h)) = size(hwnd) {
                        let _ = a.canvas.resize(w, h);
                    }
                    if let Some(f) = &mut a.form {
                        f.layout(&a.canvas)
                    }
                }
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                let c = &mut a.canvas;
                let max = matches!(c.which(c.mouse.0, c.mouse.1), Some(("maximize", _)));
                if (msg == WM_NCMOUSELEAVE) == max {
                    c.mouse = (-10000., -10000.);
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                a.canvas.pressed = None;
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                let scale = a.canvas.scale;
                let x = lp.0 as i16 as f32 / scale - a.canvas.left;
                let y = (lp.0 >> 16) as i16 as f32 / scale;
                let point = a.canvas.which(x, y);
                let prev = a.canvas.which(a.canvas.mouse.0, a.canvas.mouse.1);
                let keyboard = a.canvas.menu_focus.take().is_some();
                a.canvas.mouse = (x, y);
                if msg == WM_LBUTTONDOWN {
                    a.canvas.pressed = point;
                    if frame::is_system(point) {
                        windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
                    }
                } else if msg == WM_LBUTTONUP {
                    let pressed = a.canvas.pressed.take();
                    if frame::is_system(pressed) {
                        let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                        if pressed == point {
                            if let Some((key, _)) = point {
                                frame::command(hwnd, key)
                            }
                        }
                    } else if let Some(action) = point {
                        if !frame::is_system(point) && pressed.is_none_or(|s| s == action) {
                            a.act(action)
                        }
                    }
                } else {
                    frame::track(hwnd, false);
                    if point.is_some_and(|p| !matches!(p.0, "caption" | "none"))
                        && !frame::is_system(point)
                    {
                        if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                            SetCursor(cursor);
                        }
                    }
                    repaint = keyboard || point != prev;
                }
            }
            WM_MOUSEWHEEL => {
                a.scroll_by(-((wp.0 >> 16) as i16) as f32 * 0.78);
            }
            WM_ACTIVATE if wp.0 as u16 == 0 && !a.canvas.menu_actions.is_empty() => {
                // Dismiss only the flyout. The next window owns keyboard focus.
                if matches!(a.popup, Some(app::Popup::LibraryField(_))) {
                    a.ui.library_choices = Default::default();
                }
                a.popup = None;
                a.sheet = 0.;
                a.canvas.menu_focus = None;
                a.canvas.menu_actions.clear();
                a.canvas.pressed = None;
            }
            WM_KEYDOWN if a.menu_key(wp.0) => {}
            WM_KEYDOWN
                if {
                    use windows::Win32::UI::Input::KeyboardAndMouse::*;
                    GetKeyState(VK_CONTROL.0 as i32) < 0
                        && GetKeyState(VK_SHIFT.0 as i32) >= 0
                        && GetKeyState(VK_MENU.0 as i32) >= 0
                        && a.library_shortcut(wp.0, lp.0 & (1 << 30) != 0)
                } => {}
            WM_KEYDOWN => match wp.0 {
                13 | 27 | 37 | 39 | 219
                    if a.ui.tour.is_some() && a.form.is_none() && a.popup.is_none() =>
                {
                    let step = a.ui.tour.unwrap_or_default();
                    match wp.0 {
                        27 => a.act(("tour", 6)),
                        37 => a.act(("tour", step.saturating_sub(1))),
                        13 | 39 => a.act(("tour", step + 1)),
                        219 if step == 5 => a.act(("rail", 0)),
                        _ => return false,
                    }
                }
                27 => a.dismiss(),
                33 => a.scroll_by(-383.),
                34 => a.scroll_by(383.),
                36 => a.scroll_by(-100000.),
                35 => a.scroll_by(100000.),
                116 if a.form.is_none() && a.popup.is_none() && a.ui.tour.is_none() => {
                    if let Some(i) = a.scope.filter(|_| a.page == app::workbench::DETAIL) {
                        a.act(("refreshUnit", i))
                    } else {
                        a.act(("refresh", 0))
                    }
                }
                _ => return false,
            },
            WM_TIMER => {
                repaint = a.tick();
                a.tray.tick_card(&a.data);
                if a.data.taskbar_quota {
                    a.quotas.position();
                    if let Some(icons) = a.quotas.tray_update(false) {
                        a.tray.sync(icons);
                    }
                }
            }
            WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_THEMECHANGED => {
                if a.data.taskbar_quota {
                    a.quotas.redraw();
                }
                let _ = InvalidateRect(hwnd, None, false);
                return false;
            }
            m if m != 0 && m == a.tray.taskbar_created => {
                if a.data.taskbar_quota {
                    a.quotas.redraw();
                }
                a.sync_quotas();
                if !a.tray.ensure_manager() && !IsWindowVisible(hwnd).as_bool() {
                    show_window(hwnd);
                    a.toast("系统托盘暂不可用，已恢复主窗口");
                }
            }
            taskbar::QUOTA_EVENT | tray::TRAY_EVENT => {
                if msg == tray::TRAY_EVENT {
                    if lp.0 as u32 == WM_MOUSEMOVE {
                        a.tray.hover(wp.0 as u32);
                        return false;
                    }
                    a.tray.close_card();
                }
                if let Some(i) = a
                    .data
                    .units
                    .iter()
                    .position(|u| u.number == wp.0 as i32 && u.profile.last_pid.is_some())
                {
                    match lp.0 as u32 {
                        WM_LBUTTONUP => {
                            if let Err(e) = a.focus_unit(i) {
                                show_window(hwnd);
                                a.toast(e);
                            }
                        }
                        WM_RBUTTONUP if msg == taskbar::QUOTA_EVENT => {
                            if a.quotas.menu(&a.data, i).is_err() {
                                show_window(hwnd);
                                a.toast("未能打开任务栏菜单");
                            }
                        }
                        WM_RBUTTONUP => {
                            show_window(hwnd);
                            if a.form.is_none() && a.popup.is_none() {
                                a.act(("detail", i));
                                a.act(("unitMenu", i))
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => return false,
        }
        if repaint && IsWindowVisible(hwnd).as_bool() {
            let _ = InvalidateRect(hwnd, None, false);
        }
        true
    });
    if handled {
        LRESULT(0)
    } else {
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
// Only opt-in review binaries use a separate data and shell identity.
// A command line or environment variable cannot switch an installed build.
#[cfg(windows)]
const UI_REVIEW: bool = cfg!(all(feature = "windows-ui-review", not(test)));

#[cfg(windows)]
fn main_class() -> windows::core::PCWSTR {
    if UI_REVIEW {
        w!("CodexDock.Native.UIReview")
    } else {
        w!("CodexDock.Native")
    }
}

#[cfg(windows)]
fn root() -> anyhow::Result<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| anyhow::anyhow!("未找到本机应用数据目录"))?;
    Ok(PathBuf::from(dir).join(if UI_REVIEW {
        "CodexDock-UI-Review"
    } else {
        "CodexDock"
    }))
}
#[cfg(windows)]
unsafe fn create_window() -> anyhow::Result<HWND> {
    let module = GetModuleHandleW(None)?;
    let class = main_class();
    let resource = windows::core::PCWSTR(std::ptr::without_provenance(1));
    let app_icon = |metric| -> windows::core::Result<HICON> {
        let px = GetSystemMetrics(metric);
        Ok(HICON(
            LoadImageW(module, resource, IMAGE_ICON, px, px, LR_SHARED)?.0,
        ))
    };
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as _,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: module.into(),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        hIcon: app_icon(SM_CXICON)?,
        hIconSm: app_icon(SM_CXSMICON)?,
        lpszClassName: class,
        ..Default::default()
    };
    RegisterClassExW(&wc);
    let dpi = GetDpiForSystem() as f32 / 96.;
    let w = ((1280. * dpi) as i32)
        .min(GetSystemMetrics(SM_CXSCREEN) - 52)
        .max(940);
    let h = ((800. * dpi) as i32)
        .min(GetSystemMetrics(SM_CYSCREEN) - 94)
        .max(615);
    let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
    let y = ((GetSystemMetrics(SM_CYSCREEN) - h) / 2 - 18).max(0);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        if UI_REVIEW {
            w!("CodexDock · 隔离预览")
        } else {
            w!("CodexDock")
        },
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        x,
        y,
        w,
        h,
        None,
        None,
        module,
        None,
    )?;
    taskbar::identify(hwnd, wc.hIcon, wc.hIconSm)?;
    frame::shadow(hwnd);
    SetWindowPos(
        hwnd,
        None,
        0,
        0,
        0,
        0,
        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
    )?;
    Ok(hwnd)
}
// Route keys from a native EDIT only to the window containing that control.
// The WebView and unrelated top-level windows keep their own keyboard handling.
#[cfg(windows)]
unsafe fn route_form_key(main: HWND, msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN || !matches!(msg.wParam.0, 9 | 27) {
        return false;
    }
    let parent = GetAncestor(msg.hwnd, GA_ROOT);
    if parent != main
        && !APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|a| a.auth_id(parent).is_some())
        })
    {
        return false;
    }
    if msg.wParam.0 == 27 && msg.hwnd != parent {
        return PostMessageW(parent, WM_KEYDOWN, msg.wParam, msg.lParam).is_ok();
    }
    msg.wParam.0 == 9 && IsDialogMessageW(parent, msg).as_bool()
}

#[cfg(windows)]
unsafe fn run() -> anyhow::Result<()> {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    taskbar::identify_process();
    // A private-desktop smoke test uses its own temporary LOCALAPPDATA.
    // It must never wake a preview running on the user's desktop.
    let name = if UI_REVIEW
        && std::env::var_os("CODEXDOCK_HEADLESS").is_some()
        && root()?.starts_with(std::env::temp_dir())
    {
        w!("Local\\CodexDock.UIReview.Headless.0.1")
    } else if UI_REVIEW {
        w!("Local\\CodexDock.UIReview.0.1")
    } else {
        w!("Local\\CodexDock.0.1")
    };
    let guard = CreateMutexW(None, false, name)?;
    if GetLastError() == ERROR_ALREADY_EXISTS {
        if let Ok(hw) = FindWindowW(main_class(), None) {
            show_window(hw);
        }
        let _ = CloseHandle(guard);
        return Ok(());
    }
    let hwnd = create_window()?;
    let (w, h) = size(hwnd)?;
    diagnostic!(
        "app.start",
        windows_build = sysinfo::System::kernel_version()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        proxy_env = ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"]
            .iter()
            .any(|k| std::env::var_os(k).is_some()),
        core_installed = proxy::installed(),
    );
    let app = app::App::open(hwnd, paint::Canvas::create(hwnd, w, h)?, root()?)?;
    if !UI_REVIEW {
        update::archive_previous(&app.root);
    }
    diagnostic!(
        "app.ready",
        instances = app.data.units.len(),
        nodes = app.data.proxies.len()
    );
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    SetTimer(hwnd, 1, 200, None);
    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    let _ = UpdateWindow(hwnd);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        if route_form_key(hwnd, &msg) {
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let restart = APP.with(|cell| cell.borrow_mut().take().is_some_and(|a| a.updater.restart));
    diagnostic!("app.exit", restart = restart);
    let _ = CloseHandle(guard);
    CoUninitialize();
    if restart {
        std::process::Command::new(std::env::current_exe()?).spawn()?;
    }
    Ok(())
}
#[cfg(windows)]
fn main() {
    diagnostics::init();
    std::panic::set_hook(Box::new(|info| {
        diagnostic!("app.panic", line = info.location().map_or(0, |l| l.line()));
    }));
    let mut args = std::env::args_os().skip(1);
    let action = args.next();
    if action.as_deref() == Some(launch::LINK_HELPER.as_ref()) {
        let ok = args.next().is_none()
            && launch::run_link()
                .inspect_err(|e| diagnostic!("desktop.link_error", error = diagnostics::failure(e)))
                .is_ok();
        std::process::exit(if ok { 0 } else { 2 });
    }
    if action.as_deref() == Some(proxy::HELPER.as_ref()) {
        let ok = args.next().is_none()
            && proxy::helper()
                .inspect_err(|e| diagnostic!("proxy.helper_error", error = diagnostics::failure(e)))
                .is_ok();
        std::process::exit(if ok { 0 } else { 2 });
    }
    if action.as_deref() == Some(launch::package::HELPER.as_ref()) {
        let success = args.next().is_some_and(|s| {
            args.next().is_none()
                && s.to_str().is_some_and(|p| {
                    launch::package::run_helper(p)
                        .inspect_err(|e| {
                            diagnostic!("desktop.helper_error", error = diagnostics::failure(e))
                        })
                        .is_ok()
                })
        });
        std::process::exit(if success { 0 } else { 2 });
    }
    unsafe {
        if let Err(err) = run() {
            diagnostic!("app.start_error", error = diagnostics::failure(&err));
            MessageBoxW(
                None,
                &HSTRING::from(format!("启动失败\n{err:#}")),
                w!("CodexDock"),
                MB_ICONERROR,
            );
        }
    }
}
