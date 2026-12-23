pub(crate) mod cards;
use crate::{
    model::QuotaEntry,
    paint::{tone, TONES},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};
pub const TRAY_EVENT: u32 = WM_APP + 45;
// Instance numbers are strictly positive. The manager exists even with no instances.
pub const MANAGER_ID: u32 = 0;
pub const OPEN: usize = 0x1001;
pub const SETTINGS: usize = 0x1003;
pub const EXIT: usize = 0x1002;

pub unsafe fn menu(hwnd: HWND) -> windows::core::Result<()> {
    let mut at = POINT::default();
    GetCursorPos(&mut at)?;
    let menu = CreatePopupMenu()?;
    let result = (|| {
        AppendMenuW(menu, MF_STRING, OPEN, w!("显示主窗口"))?;
        AppendMenuW(menu, MF_STRING, SETTINGS, w!("任务栏设置"))?;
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
    shown: Vec<u32>,
    cards: cards::Cards,
    // Only the isolated timer test supplies an icon rect without Explorer.
    #[cfg(test)]
    pub fixture_anchor: Option<windows::Win32::Foundation::RECT>,
}
pub(crate) fn icon(n: i32, values: [Option<i32>; 2]) -> windows::core::Result<HICON> {
    let digits: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 1, 1, 1],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    let mut pixels = [0u32; 32 * 32];
    let c = 0xff000000 | TONES[tone(n)];
    for y in 0..32 {
        for x in 0..32 {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let radius = (dx.abs() - 9.).max(0.).hypot((dy.abs() - 9.).max(0.));
            let j = usize::from(dy > 0.);
            let progress = dx.atan2(dy.abs()) / std::f32::consts::PI + 0.5;
            let mut color = if radius < 7. { c } else { 0 };
            if (5.2..7.).contains(&radius) && dy.abs() > 1. {
                color = if progress * 100. < values[j].unwrap_or(0) as f32 {
                    c
                } else {
                    0xffb9c6d6
                };
            }
            if (9..24).contains(&y) && (6..27).contains(&x) {
                let col = (x - 6) / 3;
                let row = (y - 9) / 3;
                let d = if col < 3 { n / 10 } else { n % 10 } as usize;
                if col != 3 && digits[d % 10][row] & (4 >> (col % 4)) != 0 {
                    color = 0xffffffff
                }
            }
            pixels[(31 - y) * 32 + x] = color;
        }
    }
    unsafe {
        CreateIcon(
            None,
            32,
            32,
            1,
            32,
            [0u8; 128].as_ptr(),
            pixels.as_ptr().cast(),
        )
    }
}
impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        let tray = Self {
            hwnd,
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            shown: vec![],
            cards: Default::default(),
            #[cfg(test)]
            fixture_anchor: None,
        };
        tray.ensure_manager();
        tray
    }
    fn entry(&self, id: u32) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: id,
            ..Default::default()
        }
    }
    fn remove(&self, id: u32) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.entry(id));
        }
    }
    fn put(&self, id: u32, image: HICON, tip: &str) -> bool {
        let mut item = self.entry(id);
        item.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        item.hIcon = image;
        item.uCallbackMessage = TRAY_EVENT;
        for (p, ch) in item.szTip[..127].iter_mut().zip(tip.encode_utf16()) {
            *p = ch;
        }
        unsafe {
            ((id == MANAGER_ID || self.shown.contains(&id))
                && Shell_NotifyIconW(NIM_MODIFY, &item).as_bool())
                || Shell_NotifyIconW(NIM_ADD, &item).as_bool()
        }
    }
    pub fn ensure_manager(&self) -> bool {
        // Borrow the shared small icon from the window class, never destroy it.
        let icon = unsafe { GetClassLongPtrW(self.hwnd, GCLP_HICONSM) };
        #[cfg(test)]
        if self.fixture_anchor.is_some() {
            return icon != 0 && unsafe { IsWindow(self.hwnd).as_bool() };
        }
        icon != 0
            && self.put(
                MANAGER_ID,
                HICON(icon as _),
                if crate::UI_REVIEW {
                    "CodexDock · 隔离预览 · 左键显示主窗口，右键打开菜单"
                } else {
                    "CodexDock · 左键显示主窗口，右键打开菜单"
                },
            )
    }
    pub fn sync(&mut self, entries: &[QuotaEntry]) {
        let mut live = vec![];
        for entry in entries {
            let id = entry.number as u32;
            let Ok(image) = icon(entry.number, entry.remaining) else {
                continue;
            };
            let labels = entry
                .remaining
                .map(|v| v.map(|n| format!("{n}%")).unwrap_or("—".into()));
            let tip = format!(
                "{id:02} {} · 左键打开实例，右键管理\n5 小时 {}   周额度 {}",
                entry.name, labels[0], labels[1]
            );
            if self.put(id, image, &tip) {
                live.push(id)
            }
            unsafe {
                let _ = DestroyIcon(image);
            }
        }
        for id in &self.shown {
            if !live.contains(id) {
                self.remove(*id)
            }
        }
        self.shown = live;
    }

    #[cfg(test)]
    pub fn instances(&self) -> &[u32] {
        &self.shown
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        self.remove(MANAGER_ID);
        for &id in &self.shown {
            self.remove(id)
        }
    }
}
