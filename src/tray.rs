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
// Draw the number at the shell's actual small-icon size. Rescaling an old
// pixel font from 32px to 16/20px could drop an entire stroke.
pub(crate) fn icon(n: i32, values: [Option<i32>; 2], size: i32) -> windows::core::Result<HICON> {
    use windows::Win32::{
        Foundation::{COLORREF, RECT},
        Graphics::Gdi::*,
    };
    let side = size.clamp(16, 128);
    let width = side as usize;
    let color = TONES[tone(n)];
    unsafe {
        let mut data = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            None,
            &BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: side,
                    biHeight: -side,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            },
            DIB_RGB_COLORS,
            &mut data,
            None,
            0,
        )?;
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, bitmap);
        let number = format!("{n:02}");
        let height = (side * 12 / 20).min(side * 14 / (10 * number.len() as i32));
        let face = CreateFontW(
            -height,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            1,
            0,
            0,
            4,
            0,
            w!("Segoe UI"),
        );
        let previous = SelectObject(dc, face);
        std::slice::from_raw_parts_mut(data.cast::<u32>(), width * width).fill(color);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0xffffff));
        DrawTextW(
            dc,
            &mut number.encode_utf16().collect::<Vec<_>>(),
            &mut RECT {
                right: side,
                bottom: side,
                ..Default::default()
            },
            DT_SINGLELINE | DT_VCENTER | DT_CENTER,
        );
        let _ = GdiFlush();
        let _ = SelectObject(dc, previous);
        let _ = SelectObject(dc, old);
        let _ = DeleteObject(face);
        let _ = DeleteDC(dc);
        let pixels = std::slice::from_raw_parts_mut(data.cast::<u32>(), width * width);
        let half = side as f32 / 2.;
        let radius = half * 0.5;
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let dx = (i % width) as f32 + 0.5 - half;
            let dy = (i / width) as f32 + 0.5 - half;
            let distance = (dx.abs() - radius)
                .max(0.)
                .hypot((dy.abs() - radius).max(0.));
            // Keep separate hourly and weekly arcs. The center is entirely
            // reserved for the two-digit instance number.
            let progress = dx.atan2(dy.abs()) / std::f32::consts::PI + 0.5;
            if distance >= radius - side as f32 / 20.
                && dy.abs() > 1.
                && progress * 100. >= values[usize::from(dy > 0.)].unwrap_or(0) as f32
            {
                *pixel = 0xb9c6d6;
            }
            let alpha = ((radius + 0.5 - distance).clamp(0., 1.) * 255.).round() as u32;
            let component = |shift: u32| (((*pixel >> shift) & 255) * alpha / 255) << shift;
            *pixel = (alpha << 24) | component(16) | component(8) | component(0);
        }
        let mask = vec![0u8; width.div_ceil(32) * 4 * width];
        let result = CreateIcon(
            None,
            side,
            side,
            1,
            32,
            mask.as_ptr(),
            pixels.as_ptr().cast(),
        );
        let _ = DeleteObject(bitmap);
        result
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
            let Ok(image) = icon(entry.number, entry.remaining, unsafe {
                GetSystemMetrics(SM_CXSMICON)
            }) else {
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
