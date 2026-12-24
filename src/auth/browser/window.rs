//! A separate non-modal window on the existing UI STA. Its title is set by
//! the host, never from a web page title or an OAuth URL's query string.
use super::{Event, Profile, Window};
use std::{
    cell::{Cell, OnceCell},
    rc::Rc,
};
use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
use windows::{
    core::{w, Result, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

impl Window {
    pub fn create(profile: Profile, number: usize, hidden: bool) -> Result<Rc<Self>> {
        unsafe {
            let module = GetModuleHandleW(None)?;
            let class = w!("CodexDock.AuthBrowser");
            let icon = PCWSTR(std::ptr::without_provenance(1));
            RegisterClassW(&WNDCLASSW {
                hInstance: module.into(),
                lpfnWndProc: Some(wndproc),
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: LoadIconW(module, icon).unwrap_or_default(),
                hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as _),
                ..Default::default()
            });
            let active = GetForegroundWindow();
            let scale = GetDpiForWindow(active).max(96) as f32 / 96.;
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromWindow(active, MONITOR_DEFAULTTOPRIMARY),
                &mut monitor,
            )
            .ok()?;
            let r = monitor.rcWork;
            let width = ((720. * scale) as i32).min(r.right - r.left);
            let height = ((820. * scale) as i32).min(r.bottom - r.top);
            let offset = ((number - 1) % 5) as i32 * (26. * scale) as i32;
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                &HSTRING::from(format!(
                    "账号授权 {number:02}  ·  正在启动内置浏览器…  ·  CodexDock"
                )),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                ((r.right + r.left - width) / 2 + offset).min(r.right - width),
                ((r.bottom + r.top - height) / 2 + offset).min(r.bottom - height),
                width,
                height,
                None,
                None,
                module,
                None,
            )?;
            let window = Rc::new(Self {
                hwnd,
                number,
                profile,
                controller: OnceCell::new(),
                closed: Cell::new(false),
                event: Default::default(),
                note: Cell::new(""),
                hidden: Cell::new(hidden),
            });
            // The HWND owns one reference until WM_NCDESTROY. The Browser
            // owner synchronously destroys it on cancel, replacement or drop.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(window.clone()) as isize);
            #[cfg(not(test))]
            if !hidden {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            }
            Ok(window)
        }
    }

    pub fn resize(&self) -> Result<()> {
        if let Some(controller) = self.controller.get() {
            unsafe {
                let mut bounds = RECT::default();
                GetClientRect(self.hwnd, &mut bounds)?;
                controller.SetBounds(bounds)?;
                controller.SetIsVisible(!IsIconic(self.hwnd).as_bool())?;
            }
        }
        Ok(())
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Window;
    if let Some(state) = ptr.as_ref() {
        match msg {
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Rc::from_raw(ptr));
            }
            WM_DESTROY => {
                state.closed.set(true);
                state.finish(Event::Closed);
                if let Some(controller) = state.controller.get() {
                    let _ = controller.Close();
                }
            }
            WM_SIZE => {
                let _ = state.resize();
            }
            WM_MOVE | WM_SETFOCUS => {
                if let Some(controller) = state.controller.get() {
                    if msg == WM_MOVE {
                        let _ = controller.NotifyParentWindowPositionChanged();
                    } else {
                        let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                    }
                }
            }
            WM_DPICHANGED => {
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
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
