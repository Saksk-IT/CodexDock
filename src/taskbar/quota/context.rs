//! The quota strip does not take focus. A deliberate right click opens a
//! keyboard-navigable window owned by this UI thread, independent of the dashboard.
use super::*;
use crate::model::Model;
use crate::paint::{tone, Canvas, Rect, PALES};

const ITEMS: [(&str, &str, &str); 6] = [
    ("user", "查看账号与额度", "detail"),
    ("reply", "最近会话", "detailRecent"),
    ("focus", "定位窗口", "focus"),
    ("terminal", "启动 CLI", "unitCli"),
    ("refresh", "刷新额度", "refreshUnit"),
    ("more", "更多操作", "unitMenu"),
];

#[derive(PartialEq, Eq)]
struct Selection {
    id: String,
    birth: u64,
    pid: Option<u32>,
    binding: Option<String>,
}

impl Selection {
    fn read(unit: &crate::model::Unit) -> Self {
        Self {
            id: unit.profile.id.clone(),
            birth: unit.birth,
            pid: unit.profile.last_pid,
            binding: unit.bound().map(str::to_owned),
        }
    }
    fn resolve(&self, data: &Model) -> Option<usize> {
        data.units
            .iter()
            .position(|u| u.profile.last_pid.is_some() && *self == Self::read(u))
    }
}

#[derive(Default)]
pub(super) struct Menu {
    pub(super) hwnd: HWND,
    canvas: Option<Canvas>,
    selected: Option<Selection>,
    highlighted: Option<usize>,
    pressed: Option<usize>,
}

impl Drop for Menu {
    fn drop(&mut self) {
        self.canvas = None;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

impl QuotaBar {
    pub fn menu(&mut self, data: &Model, i: usize) -> Result<()> {
        let Some(layout) = self.layout else {
            return Ok(());
        };
        let Some(unit) = data.units.get(i) else {
            return Ok(());
        };
        let Some(index) = self
            .items
            .iter()
            .skip(self.first)
            .take(layout.count)
            .position(|e| e.number == unit.number)
        else {
            return Ok(());
        };
        self.flyout.close();
        self.tips = None;
        unsafe {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromRect(&layout.rect, MONITOR_DEFAULTTONEAREST),
                &mut info,
            )
            .ok()?;
            let rect = flyout::position(layout, index, info.rcWork, 264, 284);
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            let menu = &mut self.context;
            if menu.hwnd.is_invalid() {
                menu.hwnd = flyout::create_popup(true)?;
            }
            let mut canvas = Canvas::create(menu.hwnd, w as u32, h as u32)?;
            canvas.dpi(layout.dpi as f32 / 96.);
            canvas.resize_for(w as u32, h as u32, 264., 284.)?;
            SetWindowPos(
                menu.hwnd,
                HWND_TOPMOST,
                rect.left,
                rect.top,
                w,
                h,
                SWP_NOACTIVATE,
            )?;
            menu.canvas = Some(canvas);
            menu.selected = Some(Selection::read(unit));
            menu.highlighted = None;
            menu.pressed = None;
            let _ = ShowWindow(menu.hwnd, SW_SHOW);
            if let Err(err) = menu.draw(data, i) {
                menu.close();
                return Err(err);
            }
            let _ = SetForegroundWindow(menu.hwnd);
        }
        Ok(())
    }
}

impl Menu {
    pub fn visible(&self) -> bool {
        self.selected.is_some()
    }
    pub fn close(&mut self) {
        if self.selected.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.canvas = None;
        }
    }
    fn draw(&mut self, data: &Model, i: usize) -> Result<()> {
        let Some(c) = &mut self.canvas else {
            return Ok(());
        };
        paint_menu(c, data, i, self.highlighted, draw::light_theme())
    }
}
pub(super) fn paint_menu(
    c: &mut Canvas,
    data: &Model,
    i: usize,
    highlighted: Option<usize>,
    light: bool,
) -> Result<()> {
    let (paper, ink, sub, line, hot) = if light {
        (0xf7f9fd, 0x192337, 0x60718c, 0xdde4ef, 0xe7efff)
    } else {
        (0x202b3b, 0xeff3fb, 0xa6b6cf, 0x344155, 0x304667)
    };
    let u = &data.units[i];
    let n = u.number;
    c.start();
    c.fill(Rect(-c.left, 0., 264. + 2. * c.left, c.height), paper, 0.);
    let badge = Rect(16., 14., 26., 26.);
    c.fill(badge, if light { PALES[tone(n)] } else { hot }, 6.);
    c.center(
        badge,
        &format!("{n:02}"),
        12,
        draw::accents(light)[tone(n)],
        true,
    );
    c.t(52., 14., 197., &u.profile.name, 14, ink, true);
    let email = data.account(i).map_or("未绑定账号", |k| {
        data.accounts[k].contact.email.as_str()
    });
    c.t(16., 41., 233., email, 12, sub, false);
    for y in [72., 238.] {
        c.fill(Rect(15., y, 234., 1.), line, 0.);
    }
    for (k, (icon, label, key)) in ITEMS.iter().enumerate() {
        let y = if k == 5 { 244. } else { 75. + 32. * k as f32 };
        let r = Rect(7., y, 250., 32.);
        if highlighted == Some(k) {
            c.fill(r, hot, 6.);
        }
        c.glyph(icon, 16., y + 8., 16., sub);
        c.t(43., y + 5., 191., label, 13, ink, true);
        if k == 5 {
            c.glyph("right", 237., y + 9., 14., sub);
        }
        c.hit(r, (*key, k));
    }
    c.outline(Rect(0.5, 0.5, 263., 283.), line, 10.);
    c.finish()
}

pub(super) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if !matches!(
        msg,
        WM_KILLFOCUS
            | WM_CLOSE
            | WM_CANCELMODE
            | WM_MOUSEMOVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_KEYDOWN
    ) {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    crate::APP.with(|cell| {
        let Ok(mut ctx) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = ctx.as_mut() else { return };
        let menu = &mut app.quotas.context;
        if hwnd != menu.hwnd {
            return;
        }
        let Some(i) = menu.selected.as_ref().and_then(|s| s.resolve(&app.data)) else {
            menu.close();
            return;
        };
        let at = menu.canvas.as_ref().and_then(|c| {
            let x = lp.0 as i16 as f32 / c.scale - c.left;
            let y = (lp.0 >> 16) as i16 as f32 / c.scale;
            c.which(x, y).map(|a| a.1)
        });
        let old = menu.highlighted;
        let select = match msg {
            WM_MOUSEMOVE => {
                menu.highlighted = at;
                None
            }
            WM_LBUTTONDOWN => {
                menu.pressed = at;
                None
            }
            WM_LBUTTONUP => menu.pressed.take().filter(|k| Some(*k) == at),
            WM_KEYDOWN if wp.0 == 38 => {
                menu.highlighted = Some((old.unwrap_or(0) + ITEMS.len() - 1) % ITEMS.len());
                None
            }
            WM_KEYDOWN if wp.0 == 40 => {
                menu.highlighted = Some(old.map_or(0, |k| (k + 1) % ITEMS.len()));
                None
            }
            WM_KEYDOWN if wp.0 == 13 => old,
            WM_KEYDOWN if wp.0 != 27 => return,
            _ => {
                menu.close();
                return;
            }
        };
        if let Some(k) = select {
            menu.close();
            let key = ITEMS[k].2;
            if app.form.is_none() && app.popup.is_none() && app.ui.tour.is_none() {
                if !matches!(
                    key,
                    "detail" | "detailRecent" | "focus" | "refreshUnit" | "unitCli"
                ) {
                    app.act(("detail", i));
                }
                app.act((key, i));
                if matches!(key, "refreshUnit" | "focus" | "unitCli")
                    && app.form.is_none()
                    && app.notice.is_empty()
                {
                    return;
                }
            }
            crate::show_window(app.hwnd);
            let _ = InvalidateRect(app.hwnd, None, false);
        } else if old != menu.highlighted && menu.draw(&app.data, i).is_err() {
            menu.close();
        }
    });
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_tracks_the_selected_process_and_account_after_reordering() {
        let mut data = Model::fresh();
        data.units[0].profile.last_pid = Some(42);
        data.units[0].birth = 100;
        data.units[0].profile.bind_account_id = Some("original".into());
        let selection = Selection::read(&data.units[0]);
        data.units.swap(0, 1);
        assert_eq!(selection.resolve(&data), Some(1));
        data.units[1].profile.last_pid = Some(43);
        assert_eq!(selection.resolve(&data), None);
        data.units[1].profile.last_pid = Some(42);
        data.units[1].birth += 1;
        assert_eq!(selection.resolve(&data), None);
        data.units[1].birth = 100;
        data.units[1].profile.bind_account_id = Some("replacement".into());
        assert_eq!(selection.resolve(&data), None);
    }
}
