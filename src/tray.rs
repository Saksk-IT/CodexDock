use crate::{
    model::Model,
    paint::{tone, TONES},
};
use windows::Win32::{
    Foundation::HWND,
    UI::{Shell::*, WindowsAndMessaging::*},
};
pub const TRAY_EVENT: u32 = WM_APP + 45;

pub struct Tray {
    hwnd: HWND,
    shown: Vec<u32>,
}
fn icon(n: i32, values: [Option<i32>; 2]) -> windows::core::Result<HICON> {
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
            let radius = dx.hypot(dy);
            let j = usize::from(dy > 0.);
            let progress = dx.atan2(dy.abs()) / std::f32::consts::PI + 0.5;
            let mut color = if radius < 15.9 { 0xfff8fbff } else { 0 };
            if (12.1..15.95).contains(&radius) && dy.abs() > 1. {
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
                    color = c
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
        Self {
            hwnd,
            shown: vec![],
        }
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
    pub fn sync(&mut self, m: &Model) {
        let mut live = vec![];
        for (i, u) in m.units.iter().enumerate() {
            if u.profile.last_pid.is_none() {
                continue;
            }
            let Some(a) = m.account(i).map(|k| &m.accounts[k]) else {
                continue;
            };
            let values = [false, true].map(|w| {
                if a.active() {
                    a.limit(w).map(|p| p.0)
                } else {
                    None
                }
            });
            let id = u.number as u32;
            let Ok(image) = icon(u.number, values) else {
                continue;
            };
            let mut item = self.entry(id);
            item.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            item.hIcon = image;
            item.uCallbackMessage = TRAY_EVENT;
            let labels = values.map(|v| v.map(|n| format!("{n}%")).unwrap_or("—".into()));
            let tip = format!(
                "{id:02} {} · {}\n5 小时 {}   周额度 {}",
                u.profile.name, a.contact.email, labels[0], labels[1]
            );
            for (p, ch) in item.szTip[..127].iter_mut().zip(tip.encode_utf16()) {
                *p = ch;
            }
            unsafe {
                if (self.shown.contains(&id) && Shell_NotifyIconW(NIM_MODIFY, &item).as_bool())
                    || Shell_NotifyIconW(NIM_ADD, &item).as_bool()
                {
                    live.push(id)
                }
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
}
impl Drop for Tray {
    fn drop(&mut self) {
        for &id in &self.shown {
            self.remove(id)
        }
    }
}
