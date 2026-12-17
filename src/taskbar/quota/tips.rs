use super::{Entry, Layout};
use windows::{
    core::{Result, PWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::{Controls::*, WindowsAndMessaging::*},
    },
};

/// Keep the instance names and mouse hints that used to be on tray icons.
/// Own the UTF-16 buffers for the full lifetime of the native tooltip.
pub(super) struct Tips {
    hwnd: HWND,
    texts: Vec<Vec<u16>>,
}

impl Tips {
    pub(super) unsafe fn new(owner: HWND, layout: Layout, page: &[Entry]) -> Result<Self> {
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            TOOLTIPS_CLASSW,
            None,
            WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
            0,
            0,
            0,
            0,
            owner,
            None,
            None,
            None,
        )?;
        let mut tips = Self {
            hwnd,
            texts: Vec::new(),
        };
        for (i, entry) in page.iter().enumerate() {
            let text = format!(
                "{:02} {} · 左键打开实例，右键管理\0",
                entry.number, entry.name
            );
            let mut text: Vec<_> = text.encode_utf16().collect();
            let tool = TTTOOLINFOW {
                // TTTOOLINFOW_V2_SIZE is also accepted by the default
                // common controls when there is no v6 side-by-side manifest.
                cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as _,
                uFlags: TTF_SUBCLASS | TTF_TRANSPARENT,
                hwnd: owner,
                uId: entry.number as _,
                rect: RECT {
                    left: layout.cell * i as i32,
                    right: layout.cell * (i as i32 + 1),
                    top: 0,
                    bottom: layout.rect.bottom - layout.rect.top,
                },
                lpszText: PWSTR(text.as_mut_ptr()),
                ..Default::default()
            };
            let added = SendMessageW(
                hwnd,
                TTM_ADDTOOLW,
                WPARAM(0),
                LPARAM(&tool as *const _ as _),
            );
            if added.0 == 0 {
                return Err(windows::core::Error::from_win32());
            }
            tips.texts.push(text);
        }
        Ok(tips)
    }
}

impl Drop for Tips {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
