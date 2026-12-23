//! A tooltip cannot receive clicks. This non-activating window lives only
//! on the taskbar UI thread, and owns no recovery or account operations.
use super::{
    draw,
    monitor::{Feed, Monitor, Slot, Target},
    Entry, Layout, *,
};
use crate::{
    launch::threads::Thread,
    paint::{tone, Canvas, Rect},
};
use windows::Win32::Graphics::Dwm::*;
#[cfg(test)]
mod tests;

const OPEN: Duration = Duration::from_millis(240);
const GRACE: Duration = Duration::from_millis(420);
const WIDTH: i32 = 396;
const HEADER: i32 = 78;
const FOOT: i32 = 44;
const GAP: i32 = 12;

#[derive(Default)]
struct Hover {
    number: Option<i32>,
    entered: Option<Instant>,
    last: Option<Instant>,
}
impl Hover {
    fn update(&mut self, cell: Option<i32>, inside: bool, now: Instant) {
        if let Some(n) = cell {
            if self.number != cell {
                self.entered = Some(now);
                self.number = Some(n);
            }
            self.last = Some(now);
        } else if inside {
            self.last = Some(now);
        } else if !self.ready(now)
            || self
                .last
                .is_none_or(|last| now.duration_since(last) >= GRACE)
        {
            *self = Self::default();
        }
    }
    fn ready(&self, now: Instant) -> bool {
        self.entered.is_some_and(|t| now.duration_since(t) >= OPEN)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Click {
    Open(Target),
    Unit(monitor::Source, bool),
    Quota(monitor::Source, bool),
    Scope,
    Privacy,
    Prev,
    Next,
}

#[derive(Default)]
pub(super) struct Flyout {
    hwnd: HWND,
    canvas: Option<Canvas>,
    hover: Hover,
    all: bool,
    mask: bool,
    page: usize,
    pages: usize,
    targets: Vec<Target>,
    source: Option<monitor::Source>,
    pressed: Option<Click>,
    last_draw: Option<Instant>,
    rect: Option<RECT>,
}
impl Drop for Flyout {
    fn drop(&mut self) {
        self.canvas = None;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

impl Flyout {
    pub fn close(&mut self) {
        if self.rect.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.hover = Hover::default();
        self.pressed = None;
        self.targets.clear();
        self.source = None;
        self.page = 0;
        self.all = false;
        self.last_draw = None;
    }

    pub unsafe fn track(
        &mut self,
        page: &[Entry],
        hit: Option<usize>,
        pt: POINT,
        now: Instant,
    ) -> Option<usize> {
        let number = hit.map(|i| page[i].number);
        // The gap grace period is for an already visible panel only.
        if number.is_none() && self.rect.is_none() {
            self.hover = Hover::default();
            return None;
        }
        let inside = self.rect.is_some() && WindowFromPoint(pt) == self.hwnd;
        if number.is_some() && number != self.hover.number {
            self.close()
        }
        self.hover.update(number, inside, now);
        let slot = page
            .iter()
            .position(|e| Some(e.number) == self.hover.number);
        if slot.is_none() {
            self.close()
        }
        slot
    }

    fn at(&self, lp: LPARAM) -> Option<Click> {
        let c = self.canvas.as_ref()?;
        let x = lp.0 as i16 as f32 / c.scale - c.left;
        let y = (lp.0 >> 16) as i16 as f32 / c.scale;
        match c.which(x, y)? {
            ("open", i) => Some(Click::Open(self.targets.get(i)?.clone())),
            ("recent", _) => Some(Click::Quota(self.source.clone()?, false)),
            ("refreshQuota", _) => Some(Click::Quota(self.source.clone()?, true)),
            ("viewUnit", _) => Some(Click::Unit(self.source.clone()?, false)),
            ("restartUnit", _) => Some(Click::Unit(self.source.clone()?, true)),
            ("scope", _) => Some(Click::Scope),
            ("privacy", _) => Some(Click::Privacy),
            ("prev", _) => Some(Click::Prev),
            ("next", _) => Some(Click::Next),
            _ => None,
        }
    }

    fn activate(&mut self, click: Click) -> Option<Target> {
        match click {
            Click::Open(target) => {
                self.close();
                return Some(target);
            }
            Click::Scope => {
                self.all = !self.all;
                self.page = 0
            }
            Click::Unit(..) | Click::Quota(..) => self.close(),
            Click::Privacy => self.mask = !self.mask,
            Click::Prev => self.page = self.page.saturating_sub(1),
            Click::Next => self.page = (self.page + 1).min(self.pages.saturating_sub(1)),
        }
        self.last_draw = None;
        None
    }

    pub unsafe fn update(
        &mut self,
        layout: Layout,
        index: usize,
        entry: &Entry,
        monitor: &Monitor,
        dirty: bool,
        now: Instant,
    ) -> Result<()> {
        if !self.hover.ready(now) {
            return Ok(());
        }
        let Some(slot) = monitor.slots.get(&entry.number) else {
            self.close();
            return Ok(());
        };
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        if !dirty
            && self
                .last_draw
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(15))
        {
            if let (Some(c), Some(r)) = (&self.canvas, self.rect) {
                let point = (
                    (cursor.x - r.left) as f32 / c.scale - c.left,
                    (cursor.y - r.top) as f32 / c.scale,
                );
                if c.which(point.0, point.1) == c.which(c.mouse.0, c.mouse.1) {
                    return Ok(());
                }
            }
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        if !GetMonitorInfoW(
            MonitorFromRect(&layout.rect, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
        .as_bool()
        {
            self.close();
            return Ok(());
        }
        let rows = rows_for(monitor, slot, self.all);
        let mut geo = geometry(layout, index, info.rcWork, rows.len(), self.all, self.page);
        let waiting = waiting_for_limits(entry, slot, self.all, rows.len());
        if waiting {
            geo.height = 178;
            geo.rect = position(layout, index, info.rcWork, 388, geo.height);
        }
        self.pages = rows.len().div_ceil(geo.limit).max(1);
        self.page = self.page.min(self.pages - 1);
        let visible = &rows[self.page * geo.limit..];
        let visible = &visible[..visible.len().min(geo.limit)];
        let r = geo.rect;
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        if self.hwnd.is_invalid() {
            self.hwnd = create_popup(false)?;
        }
        let moved = self.rect != Some(r);
        if moved {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                r.left,
                r.top,
                w as i32,
                h as i32,
                SWP_NOACTIVATE,
            )?;
        }
        if self.canvas.is_none() {
            self.canvas = Some(Canvas::create(self.hwnd, w, h)?);
        }
        let c = self.canvas.as_mut().unwrap();
        if moved || dirty {
            c.dpi(layout.dpi as f32 / 96.);
            c.resize_for(
                w,
                h,
                if waiting { 388. } else { WIDTH as f32 },
                geo.height as f32,
            )?;
        }
        c.mouse = (
            (cursor.x - r.left) as f32 / c.scale - c.left,
            (cursor.y - r.top) as f32 / c.scale,
        );
        let view = View {
            entry,
            slot,
            visible,
            all: self.all,
            mask: self.mask,
            instances: monitor.slots.len(),
            connected: monitor
                .slots
                .values()
                .filter(|s| matches!(s.feed, Feed::Ready(_)))
                .count(),
            total: rows.len(),
            page: self.page,
            pages: self.pages,
            start: self.page * geo.limit,
            pitch: geo.pitch as f32,
        };
        if moved {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        view.draw(c)?;
        self.source = Some(slot.source.clone());
        self.targets = visible
            .iter()
            .map(|(s, t)| Target {
                source: s.source.clone(),
                thread: t.id,
            })
            .collect();
        self.last_draw = Some(now);
        self.rect = Some(r);
        Ok(())
    }
}

fn rows_for<'a>(monitor: &'a Monitor, slot: &'a Slot, all: bool) -> Vec<(&'a Slot, &'a Thread)> {
    if !all {
        return slot.feed.rows().iter().map(|r| (slot, r)).collect();
    }
    let mut rows: Vec<_> = monitor
        .slots
        .values()
        .flat_map(|s| s.feed.rows().iter().map(move |r| (s, r)))
        .collect();
    rows.sort_by_key(|(s, r)| {
        (
            r.status,
            std::cmp::Reverse(r.updated),
            s.source.number,
            r.id,
        )
    });
    rows
}

struct Geometry {
    rect: RECT,
    height: i32,
    pitch: i32,
    limit: usize,
}
fn geometry(
    layout: Layout,
    index: usize,
    work: RECT,
    total: usize,
    all: bool,
    page: usize,
) -> Geometry {
    let free = room_for(layout, work);
    let pitch = 59;
    let available = free * 96 / layout.dpi as i32 - HEADER - FOOT - 18;
    let room = (available
        - if total > 4 || total as i32 * pitch > available {
            46
        } else {
            0
        })
        / pitch;
    let limit = room.clamp(1, 4) as usize;
    // Keep navigation anchored to the taskbar while collapsing unused rows.
    // A monitor refresh can also invalidate the page before the next draw.
    let page = page.min(total.saturating_sub(1) / limit);
    let visible = (total - page * limit).clamp(1, limit);
    let height = if total == 0 && !all {
        200
    } else {
        HEADER + FOOT + visible as i32 * pitch + 4 + if total > limit { 46 } else { 0 }
    };
    Geometry {
        rect: position(layout, index, work, WIDTH, height),
        height,
        pitch,
        limit,
    }
}

fn room_for(layout: Layout, work: RECT) -> i32 {
    let bar = layout.rect;
    if bar.top - work.top >= work.bottom - bar.bottom {
        bar.top.min(work.bottom) - work.top
    } else {
        work.bottom - bar.bottom.max(work.top)
    }
}

pub(super) fn position(layout: Layout, index: usize, work: RECT, width: i32, height: i32) -> RECT {
    let px = |v: i32| (v * layout.dpi as i32 + 95) / 96;
    let bar = layout.rect;
    let center = bar.left + index as i32 * layout.cell + layout.cell / 2;
    let above = bar.top - work.top >= work.bottom - bar.bottom;
    let free = room_for(layout, work);
    let width = px(width).min((work.right - work.left - 8).max(1));
    let h = px(height).min((free - px(GAP + 2)).max(1));
    let left =
        (center - width / 2).clamp(work.left + 4, (work.right - width - 4).max(work.left + 4));
    let top = if above {
        bar.top.min(work.bottom) - px(GAP) - h
    } else {
        bar.bottom.max(work.top) + px(GAP)
    };
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + h,
    }
}

pub(super) unsafe fn create_popup(menu: bool) -> Result<HWND> {
    let class = if menu {
        w!("CodexDock.TaskbarContext")
    } else {
        w!("CodexDock.TaskbarSessions")
    };
    let module = GetModuleHandleW(None)?;
    RegisterClassW(&WNDCLASSW {
        style: CS_DROPSHADOW,
        lpfnWndProc: Some(if menu { context::proc } else { popup_proc }),
        hInstance: module.into(),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        lpszClassName: class,
        ..Default::default()
    });
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST
            | if menu {
                WINDOW_EX_STYLE(0)
            } else {
                WS_EX_NOACTIVATE
            },
        class,
        w!("CodexDock 会话状态"),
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
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        std::ptr::from_ref(&round).cast(),
        size_of_val(&round) as u32,
    );
    Ok(hwnd)
}

unsafe extern "system" fn popup_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as _),
        WM_CLOSE => return LRESULT(0),
        WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CANCELMODE => {}
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    crate::APP.with(|cell| {
        let Ok(mut ctx) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = ctx.as_mut() else { return };
        let f = &mut app.quotas.flyout;
        if f.hwnd != hwnd || f.rect.is_none() {
            return;
        }
        let click = match msg {
            WM_MOUSEMOVE => {
                if f.at(lp).is_some() {
                    if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(cursor);
                    }
                }
                return;
            }
            WM_MOUSEWHEEL => {
                if (wp.0 >> 16) as i16 > 0 {
                    Click::Prev
                } else {
                    Click::Next
                }
            }
            WM_LBUTTONDOWN => {
                f.pressed = f.at(lp);
                return;
            }
            WM_LBUTTONUP => {
                let Some(pressed) = f.pressed.take() else {
                    return;
                };
                if f.at(lp).as_ref() != Some(&pressed) {
                    return;
                }
                pressed
            }
            _ => {
                f.pressed = None;
                return;
            }
        };
        if let Click::Quota(source, refresh) = click {
            f.close();
            if let Some(i) = app.data.units.iter().position(|u| source.matches(u)) {
                if app.form.is_none() && app.popup.is_none() && app.ui.tour.is_none() {
                    if refresh {
                        if let Some(k) = app.data.account(i) {
                            app.act(("refreshOne", k));
                        }
                    } else {
                        app.act(("detailRecent", i));
                    }
                }
                crate::show_window(app.hwnd);
                let _ = InvalidateRect(app.hwnd, None, false);
            }
        } else if let Click::Unit(source, restart) = click {
            f.close();
            if let Some(i) = app.data.units.iter().position(|u| source.matches(u)) {
                if app.form.is_none() && app.popup.is_none() && app.ui.tour.is_none() {
                    app.act(("detail", i));
                    if restart {
                        app.act(("restart", i));
                    }
                }
                crate::show_window(app.hwnd);
                let _ = InvalidateRect(app.hwnd, None, false);
            }
        } else if let Some(target) = f.activate(click) {
            app.quotas
                .monitor
                .jump(target, &app.data, &app.root, &app.runtime);
        } else {
            app.quotas.position();
        }
    });
    LRESULT(0)
}

fn waiting_for_limits(entry: &Entry, slot: &Slot, all: bool, count: usize) -> bool {
    !all && count == 0
        && entry.remaining == [None, None]
        && matches!(slot.feed, Feed::Checking | Feed::Ready(_))
}
struct View<'a> {
    entry: &'a Entry,
    slot: &'a Slot,
    visible: &'a [(&'a Slot, &'a Thread)],
    all: bool,
    mask: bool,
    instances: usize,
    connected: usize,
    total: usize,
    page: usize,
    pages: usize,
    start: usize,
    pitch: f32,
}

impl View<'_> {
    fn draw(&self, c: &mut Canvas) -> Result<()> {
        self.draw_theme(c, draw::light_theme())
    }
    fn draw_theme(&self, c: &mut Canvas, light: bool) -> Result<()> {
        let (base, paper, ink, sub, line, hot, blue) = if light {
            (
                0xf7f9fd, 0xf7f9fd, 0x192337, 0x617089, 0xdde4ef, 0xe7efff, 0x2954db,
            )
        } else {
            (
                0x202b3b, 0x202b3c, 0xeff3fb, 0xa6b6cf, 0x303b4c, 0x304667, 0x8baaff,
            )
        };
        let primary_fill = if light { 0x2e54d5 } else { 0x355fe5 };
        let waiting = waiting_for_limits(self.entry, self.slot, self.all, self.total);
        let w = if waiting { 388. } else { WIDTH as f32 };
        let accent = draw::accents(light);
        let n = self.entry.number;
        let foot = c.height - FOOT as f32;
        c.start();
        c.fill(Rect(-c.left, 0., w + 2. * c.left, c.height), base, 0.);
        c.fill(Rect(0., HEADER as f32, w, foot - HEADER as f32), paper, 0.);
        let id = Rect(19., 18., 28., 28.);
        if self.all {
            c.logo(id);
        } else {
            let badge = accent[tone(n)];
            c.fill(
                id,
                if light {
                    crate::paint::PALES[tone(n)]
                } else {
                    0x323f4f
                },
                8.,
            );
            c.center(id, &format!("{n:02}"), 13, badge, true);
        }
        c.t(
            60.,
            18.,
            204.,
            if self.all {
                "全部实例"
            } else {
                &self.entry.name
            },
            15,
            ink,
            true,
        );
        if waiting {
            c.right(277., 18., 90., "待刷新", 12, sub, false);
            c.fill(Rect(18., 55., 352., 1.), line, 0.);
            c.t(20., 69., 351., "还没有收到这个账号的额度。", 14, ink, true);
            c.t(
                20.,
                94.,
                351.,
                "额度返回之前，仍可查看会话或定位窗口。",
                13,
                sub,
                false,
            );
            for (x, key, label) in [
                (126., "recent", "最近会话"),
                (244., "refreshQuota", "刷新额度"),
            ] {
                let primary = key == "refreshQuota";
                let r = Rect(x, 128., if primary { 124. } else { 108. }, 34.);
                c.hit(r, (key, 0));
                c.fill(
                    r,
                    if primary {
                        primary_fill
                    } else if c.over(r) {
                        hot
                    } else {
                        paper
                    },
                    8.,
                );
                if !primary {
                    c.outline(r, line, 8.);
                }
                if primary {
                    c.glyph("refresh", x + 15., 137., 15., 0xffffff);
                }
                c.center(
                    Rect(x + if primary { 9. } else { 0. }, r.1, r.2, r.3),
                    label,
                    13,
                    if primary { 0xffffff } else { ink },
                    true,
                );
            }
            return c.finish();
        }
        if !self.all && matches!(self.slot.feed, Feed::Disconnected | Feed::Unavailable) {
            c.badge(
                Rect(299., 15., 76., 25.),
                "未连接",
                if light { 0xae5109 } else { 0xffb768 },
                if light { 0xfff1dd } else { 0x432f21 },
            );
            c.fill(Rect(18., 55., 360., 1.), line, 0.);
            c.t(
                19.,
                66.,
                360.,
                "无法读取当前实例的会话状态。",
                14,
                ink,
                true,
            );
            c.t(
                19.,
                92.,
                360.,
                "请先保存工作，再重启这个实例以建立连接。",
                12,
                sub,
                false,
            );
            for (x, key, label, primary) in [
                (129., "viewUnit", "查看实例", false),
                (244., "restartUnit", "重启实例", true),
            ] {
                let rect = Rect(x, 145., if primary { 130. } else { 106. }, 34.);
                c.fill(
                    rect,
                    if primary {
                        primary_fill
                    } else if c.over(rect) {
                        hot
                    } else {
                        paper
                    },
                    8.,
                );
                if !primary {
                    c.outline(rect, line, 8.);
                }
                if primary {
                    c.glyph("refresh", x + 16., rect.1 + 9., 15., 0xffffff);
                }
                c.center(
                    Rect(x + if primary { 9. } else { 0. }, rect.1, rect.2, rect.3),
                    label,
                    13,
                    if primary { 0xffffff } else { ink },
                    true,
                );
                c.hit(rect, (key, 0));
            }
            return c.finish();
        }
        let subhead = if self.all && self.connected < self.instances {
            format!(
                "已读取 {}/{} 个实例 · {} 个会话",
                self.connected, self.instances, self.total
            )
        } else if self.all {
            format!("{} 个实例 · {} 个会话", self.instances, self.total)
        } else if self.total == 0 {
            "会话状态".to_owned()
        } else {
            {
                use crate::launch::threads::Status;
                [
                    Status::Waiting,
                    Status::Running,
                    Status::Unknown,
                    Status::Failed,
                    Status::Stopped,
                    Status::Done,
                ]
                .into_iter()
                .filter_map(|state| {
                    let count = self
                        .slot
                        .feed
                        .rows()
                        .iter()
                        .filter(|row| row.status == state)
                        .count();
                    (count > 0).then(|| format!("{} {count}", draw::mark(state, light).1))
                })
                .collect::<Vec<_>>()
                .join("    ")
            }
        };
        c.t(19., 49., 360., &subhead, 12, sub, false);
        let scope = Rect(w - 108., 15., 93., 30.);
        c.hit(scope, ("scope", 0));
        c.fill(scope, if c.over(scope) { hot } else { paper }, 6.);

        let title = if self.all {
            format!("‹  返回实例 {n:02}")
        } else {
            "全部实例  ›".to_owned()
        };
        c.center(scope, &title, 13, blue, true);
        if self.visible.is_empty() {
            let msg = if self.all {
                "暂无可显示的会话"
            } else {
                self.slot.feed.message()
            };
            c.center(
                Rect(12., HEADER as f32, w - 24., foot - HEADER as f32),
                msg,
                13,
                sub,
                false,
            );
        }
        for (i, (s, row)) in self.visible.iter().enumerate() {
            let y = HEADER as f32 + 2. + self.pitch * i as f32;
            let r = Rect(6., y, w - 12., self.pitch);
            c.hit(r, ("open", i));
            if c.over(r) {
                c.fill(r, hot, 6.)
            } else if i > 0 {
                c.fill(Rect(17., y, w - 34., 1.), line, 0.)
            }
            let (mark, label, rgb) = draw::mark(row.status, light);
            let label = match row.status {
                crate::launch::threads::Status::Running => "执行中",
                crate::launch::threads::Status::Waiting => "等待交互",
                _ => label,
            };
            let title = if self.mask {
                format!("会话 {:02}", self.start + i + 1)
            } else {
                row.title.clone()
            };
            if self.all {
                let number = s.source.number;
                let badge = Rect(17., y + 17., 24., 24.);
                c.fill(
                    badge,
                    if light {
                        crate::paint::PALES[tone(number)]
                    } else {
                        0x323f4f
                    },
                    6.,
                );
                c.center(
                    badge,
                    &format!("{number:02}"),
                    12,
                    accent[tone(number)],
                    true,
                );
            } else {
                c.center(Rect(12., y, 32., self.pitch), mark, 16, rgb, true);
            }
            let x = if self.all { 51. } else { 44. };
            c.t(x, y + 5., 240., &title, 14, ink, true);
            let when = chrono::DateTime::from_timestamp(row.updated, 0)
                .filter(|_| row.updated > 0)
                .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                .unwrap_or_default();
            c.t(
                x,
                y + 27.,
                220.,
                if self.mask {
                    "已隐藏标题与项目"
                } else {
                    &row.project
                },
                12,
                sub,
                false,
            );
            c.right(w - 114., y + 27., 93., &when, 12, sub, false);
            c.right(w - 96., y + 5., 75., label, 12, rgb, true);
        }
        c.fill(Rect(17., HEADER as f32 + 3., w - 34., 1.), line, 0.);
        c.fill(Rect(17., foot, w - 34., 1.), line, 0.);
        if self.pages > 1 {
            let foot = foot - 46.;
            c.fill(Rect(17., foot, w - 34., 1.), line, 0.);
            for (x, label, key, enabled) in [
                (16., "上一页", "prev", self.page > 0),
                (280., "下一页", "next", self.page + 1 < self.pages),
            ] {
                let r = Rect(x, foot + 8., 100., 30.);
                if enabled {
                    c.hit(r, (key, 0));
                    if c.over(r) {
                        c.fill(r, hot, 6.)
                    }
                }
                c.center(r, label, 12, if enabled { blue } else { sub }, false);
            }
            c.center(
                Rect(150., foot, 96., 46.),
                &format!("{} / {}", self.page + 1, self.pages),
                12,
                sub,
                false,
            );
        }
        {
            c.t(
                17.,
                foot + 8.,
                254.,
                "左键定位窗口   ·   右键管理实例",
                12,
                sub,
                false,
            );
        }
        let privacy = Rect(w - 96., foot + 6., 82., 30.);
        c.hit(privacy, ("privacy", 0));
        if c.over(privacy) {
            c.fill(privacy, hot, 6.)
        }
        c.center(
            privacy,
            if self.mask {
                "显示标题"
            } else {
                "隐藏标题"
            },
            13,
            blue,
            false,
        );
        c.outline(Rect(0.5, 0.5, w - 1., c.height - 1.), line, 8.);
        c.finish()
    }
}
