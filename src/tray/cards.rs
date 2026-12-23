//! Windows retains ownership of icon locations. Cards never cover system buttons.
use super::*;
use crate::paint::{Canvas, Rect};
use std::time::{Duration, Instant};
use windows::{
    core::Result,
    Win32::{
        Foundation::{LRESULT, RECT},
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::HiDpi::GetDpiForWindow,
    },
};
#[derive(Clone, PartialEq)]
pub(crate) enum Face {
    Menu,
    Empty,
    Tip(QuotaEntry),
}
const ACTIONS: [usize; 3] = [OPEN, SETTINGS, EXIT];
impl Face {
    fn size(&self) -> (i32, i32) {
        match self {
            Self::Menu => (231, 175),
            Self::Empty => (366, 131),
            Self::Tip(_) => (252, 68),
        }
    }
    pub(crate) fn paint(
        &self,
        c: &mut Canvas,
        highlight: Option<usize>,
        light: bool,
    ) -> Result<()> {
        let (w, h) = self.size();
        c.dark = false;
        let (paper, ink, sub, hot, line, accent, danger) = if light {
            (
                0xf7f9fd, 0x192337, 0x617089, 0xe7efff, 0xdde4ef, 0x2954db, 0xb83943,
            )
        } else {
            (
                0x202b3b, 0xeff3fb, 0xa6b6cf, 0x304667, 0x303b4c, 0x8baaff, 0xff8a90,
            )
        };
        c.start();
        c.fill(Rect(0., 0., w as f32, h as f32), paper, 0.);
        if !matches!(self, Self::Tip(_)) {
            let x = if matches!(self, Self::Menu) { 16. } else { 20. };
            c.logo(Rect(x, 16., 22., 22.));
            c.t(x + 32., 13., 170., "CodexDock", 15, ink, true);
        }
        match self {
            Self::Tip(entry) => {
                let p = entry
                    .remaining
                    .map(|q| q.map_or_else(|| "—".into(), |v| format!("{v}%")));
                c.t(
                    16.,
                    7.,
                    220.,
                    &format!("{:02}   {}", entry.number, entry.name),
                    14,
                    ink,
                    true,
                );
                c.t(
                    16.,
                    34.,
                    224.,
                    &format!("5 小时剩余 {}     本周剩余 {}", p[0], p[1]),
                    13,
                    sub,
                    false,
                );
            }
            Self::Empty => {
                c.t(
                    20.,
                    46.,
                    332.,
                    "启动已绑定的实例后，任务栏会显示剩余额度。",
                    13,
                    sub,
                    false,
                );
                let r = Rect(226., 83., 119., 33.);
                c.fill(r, hot, 8.);
                c.glyph("focus", 238., 92., 15., accent);
                c.t(261., 86., 84., "显示工作台", 13, accent, true);
                c.hit(r, ("trayAction", OPEN));
            }
            Self::Menu => {
                for y in [47., 124.] {
                    c.fill(Rect(13., y, 205., 1.), line, 0.);
                }
                for (i, (y, icon, text)) in [
                    (52., "focus", "显示工作台"),
                    (84., "settings", "任务栏设置"),
                    (130., "exit", "彻底退出"),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect(8., y, 215., 32.);
                    c.hit(r, ("trayAction", ACTIONS[i]));
                    if highlight == Some(ACTIONS[i]) {
                        c.fill(r, hot, 8.);
                    }
                    c.glyph(icon, 17., y + 9., 15., if i == 2 { danger } else { sub });
                    c.t(
                        43.,
                        y + 3.,
                        167.,
                        text,
                        14,
                        if i == 2 { danger } else { ink },
                        false,
                    );
                }
            }
        }
        c.finish()
    }
}
#[derive(Default)]
pub(super) struct Cards {
    hwnd: HWND,
    canvas: Option<Canvas>,
    face: Option<Face>,
    waiting: Option<(u32, Instant, RECT)>,
    outside: Option<Instant>,
    bounds: RECT,
    chosen: Option<usize>,
    down: Option<usize>,
}
impl Drop for Cards {
    fn drop(&mut self) {
        self.canvas = None;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
fn inside(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
impl Cards {
    fn hide(&mut self) {
        if self.face.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.chosen = None;
        self.down = None;
        self.waiting = None;
        self.outside = None;
    }
    fn redraw(&mut self) -> Result<()> {
        if let (Some(f), Some(c)) = (&self.face, self.canvas.as_mut()) {
            f.paint(c, self.chosen, !Canvas::system_dark())?;
        }
        Ok(())
    }
    unsafe fn show(&mut self, face: Face, anchor: RECT, owner: HWND) -> Result<()> {
        if self.hwnd.is_invalid() {
            let module = GetModuleHandleW(None)?;
            let class = w!("CodexDock.NativeTrayCard");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: module.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: class,
                ..Default::default()
            });
            self.hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class,
                w!("CodexDock"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                module,
                None,
            )?;
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&round).cast(),
                size_of_val(&round) as _,
            );
        }
        let mut mon = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST), &mut mon).ok()?;
        let work = mon.rcWork;
        let dpi =
            GetDpiForWindow(FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or(owner)).max(96) as i32;
        let px = |n: i32| (n * dpi + 48) / 96;
        let (dw, dh) = face.size();
        let w = px(dw).min(work.right - work.left);
        let h = px(dh).min(work.bottom - work.top);
        let x = ((anchor.left + anchor.right - w) / 2).clamp(work.left, work.right - w);
        let y = if anchor.top >= work.top + h + px(12) {
            anchor.top.min(work.bottom) - h - px(12)
        } else {
            anchor.bottom.max(work.top) + px(12)
        };
        let y = y.clamp(work.top, work.bottom - h);
        let menu = face == Face::Menu;
        if self.canvas.is_none() {
            self.canvas = Some(Canvas::create(self.hwnd, w as u32, h as u32)?);
        }
        let c = self.canvas.as_mut().unwrap();
        c.dpi(dpi as f32 / 96.);
        c.resize_for(w as u32, h as u32, dw as f32, dh as f32)?;
        self.bounds = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        self.face = Some(face);
        self.outside = None;
        self.chosen = None;
        self.down = None;
        SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE)?;
        let _ = ShowWindow(self.hwnd, if menu { SW_SHOW } else { SW_SHOWNOACTIVATE });
        self.redraw()?;
        if menu {
            let _ = SetForegroundWindow(self.hwnd);
        }
        Ok(())
    }
}
impl Tray {
    unsafe fn anchor(&self, id: u32) -> Result<RECT> {
        #[cfg(test)]
        if let (MANAGER_ID, Some(anchor)) = (id, self.fixture_anchor) {
            return Ok(anchor);
        }
        Shell_NotifyIconGetRect(&NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as _,
            hWnd: self.hwnd,
            uID: id,
            ..Default::default()
        })
    }
    pub unsafe fn show_actions(&mut self) -> Result<()> {
        self.cards.hide();
        let rect = self.anchor(MANAGER_ID)?;
        self.cards.show(Face::Menu, rect, self.hwnd)
    }
    pub unsafe fn hover(&mut self, id: u32) {
        if self.cards.face == Some(Face::Menu)
            || self.cards.waiting.is_some_and(|(old, _, _)| old == id)
        {
            return;
        }
        self.cards.hide();
        if let Ok(icon) = self.anchor(id) {
            self.cards.waiting = Some((id, Instant::now(), icon));
        }
    }
    pub unsafe fn tick_card(&mut self, m: &crate::model::Model) {
        let Some((id, start, icon)) = self.cards.waiting else {
            return;
        };
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_err() {
            self.cards.hide();
            return;
        }
        if !inside(icon, p) && !(self.cards.face.is_some() && inside(self.cards.bounds, p)) {
            if self
                .cards
                .outside
                .get_or_insert_with(Instant::now)
                .elapsed()
                > Duration::from_millis(300)
            {
                self.cards.hide();
            }
            return;
        }
        self.cards.outside = None;
        if start.elapsed() < Duration::from_millis(220) {
            return;
        }
        let entries = m.running_quotas();
        let face = if id == MANAGER_ID && entries.is_empty() {
            Face::Empty
        } else if let Some(q) = entries
            .into_iter()
            .find(|q| q.number as u32 == id && self.shown.contains(&id))
        {
            Face::Tip(q)
        } else {
            self.cards.hide();
            return;
        };
        if self.cards.face.as_ref() != Some(&face)
            && self.cards.show(face, icon, self.hwnd).is_err()
        {
            self.cards.hide();
        }
    }
    pub fn close_card(&mut self) {
        self.cards.hide();
    }
    #[cfg(test)]
    pub(crate) fn menu_handle(&self) -> Option<HWND> {
        (self.cards.face == Some(Face::Menu)).then_some(self.cards.hwnd)
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if !matches!(
        msg,
        WM_KILLFOCUS
            | WM_CLOSE
            | WM_MOUSEACTIVATE
            | WM_CANCELMODE
            | WM_MOUSEMOVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_KEYDOWN
            | WM_THEMECHANGED
    ) {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as _);
    }
    crate::APP.with(|cell| {
        let Ok(mut ctx) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = ctx.as_mut() else { return };
        let card = &mut app.tray.cards;
        if card.hwnd != hwnd || card.face.is_none() {
            return;
        }
        let at = card.canvas.as_ref().and_then(|c| {
            c.which(
                lp.0 as i16 as f32 / c.scale - c.left,
                (lp.0 >> 16) as i16 as f32 / c.scale,
            )
            .map(|a| a.1)
        });
        let old = card.chosen;
        let select = match msg {
            WM_MOUSEMOVE => {
                card.chosen = at;
                None
            }
            WM_LBUTTONDOWN => {
                card.down = at;
                None
            }
            WM_LBUTTONUP => card.down.take().filter(|s| Some(*s) == at),
            WM_KEYDOWN if wp.0 == 38 || wp.0 == 40 => {
                let idx = old.and_then(|a| ACTIONS.iter().position(|&x| x == a));
                let next = if wp.0 == 38 {
                    (idx.unwrap_or(0) + 2) % 3
                } else {
                    idx.map_or(0, |i| (i + 1) % 3)
                };
                card.chosen = Some(ACTIONS[next]);
                None
            }
            WM_KEYDOWN if wp.0 == 13 => old,
            WM_KEYDOWN if wp.0 != 27 => return,
            WM_THEMECHANGED => {
                let _ = card.redraw();
                return;
            }
            _ => {
                card.hide();
                return;
            }
        };
        if let Some(key) = select {
            card.hide();
            let _ = PostMessageW(app.hwnd, WM_COMMAND, WPARAM(key), LPARAM(0));
        } else if old != card.chosen {
            let _ = card.redraw();
        }
    });
    LRESULT(0)
}
