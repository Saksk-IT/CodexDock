use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};
pub const TRAY_EVENT: u32 = WM_APP + 45;
// Only the manager belongs in the notification area.
pub const MANAGER_ID: u32 = 0;
pub const OPEN: usize = 0x1001;
pub const EXIT: usize = 0x1002;

pub unsafe fn menu(hwnd: HWND) -> windows::core::Result<()> {
    let mut at = POINT::default();
    GetCursorPos(&mut at)?;
    let menu = CreatePopupMenu()?;
    let result = (|| {
        AppendMenuW(menu, MF_STRING, OPEN, w!("显示主窗口"))?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        AppendMenuW(menu, MF_STRING, EXIT, w!("彻底退出"))?;
        let _ = SetMenuDefaultItem(menu, OPEN as u32, 0);
        let _ = SetForegroundWindow(hwnd);
        // The shell needs a foreground owner and a queued message to dismiss
        // the menu on an outside click, including when the owner is hidden.
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, at.x, at.y, 0, hwnd, None);
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        Ok(())
    })();
    let _ = DestroyMenu(menu);
    result
}

pub struct Tray {
    hwnd: HWND,
    pub taskbar_created: u32,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        let tray = Self {
            hwnd,
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        };
        tray.ensure_manager();
        tray
    }
    fn entry(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: MANAGER_ID,
            ..Default::default()
        }
    }
    pub fn ensure_manager(&self) -> bool {
        // Borrow the shared small icon from the window class, never destroy it.
        let icon = unsafe { GetClassLongPtrW(self.hwnd, GCLP_HICONSM) };
        if icon == 0 {
            return false;
        }
        let mut item = self.entry();
        item.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        item.hIcon = HICON(icon as _);
        item.uCallbackMessage = TRAY_EVENT;
        let tip = "CodexDock · 左键显示主窗口，右键彻底退出";
        for (p, ch) in item.szTip[..127].iter_mut().zip(tip.encode_utf16()) {
            *p = ch;
        }
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &item).as_bool()
                || Shell_NotifyIconW(NIM_ADD, &item).as_bool()
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.entry());
        }
    }
}
