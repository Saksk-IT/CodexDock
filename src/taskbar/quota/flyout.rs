//! A tooltip cannot receive clicks. This non-activating window lives only
//! on the taskbar UI thread, and owns no recovery or account operations.
use super::{
    draw,
    monitor::{Feed, Monitor, Slot, Target},
    Entry, Layout, *,
};
use crate::{
    launch::threads::Thread,
    model::now as timestamp,
    paint::{tone, Canvas, Rect},
};
use windows::Win32::Graphics::Dwm::*;
#[cfg(test)]
mod tests;

const OPEN: Duration = Duration::from_millis(240);
const GRACE: Duration = Duration::from_millis(420);
const WIDTH: i32 = 396;
const HEADER: i32 = 60;
const FOOT: i32 = 42;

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
        let geo = geometry(layout, index, info.rcWork, rows.len(), self.all);
        self.pages = rows.len().div_ceil(geo.limit).max(1);
        self.page = self.page.min(self.pages - 1);
        let visible = &rows[self.page * geo.limit..];
        let visible = &visible[..visible.len().min(geo.limit)];
        let r = geo.rect;
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        if self.hwnd.is_invalid() {
            self.hwnd = create_popup()?;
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
            c.resize_for(w, h, WIDTH as f32, geo.height as f32)?;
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
        view.draw(c)?;
        self.targets = visible
            .iter()
            .map(|(s, t)| Target {
                source: s.source.clone(),
                thread: t.id,
            })
            .collect();
        self.last_draw = Some(now);
        self.rect = Some(r);
        if moved {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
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
fn geometry(layout: Layout, index: usize, work: RECT, total: usize, all: bool) -> Geometry {
    let px = |v: i32| (v * layout.dpi as i32 + 95) / 96;
    let bar = layout.rect;
    let center = bar.left + index as i32 * layout.cell + layout.cell / 2;
    let above = bar.top - work.top >= work.bottom - bar.bottom;
    let free = if above {
        bar.top.min(work.bottom) - work.top
    } else {
        work.bottom - bar.bottom.max(work.top)
    };
    let pitch = if all { 38 } else { 55 };
    let room = (free * 96 / layout.dpi as i32 - HEADER - FOOT - 18) / pitch;
    let limit = room.clamp(1, if all { 9 } else { 6 }) as usize;
    let height = HEADER + FOOT + (total.clamp(1, limit) as i32) * pitch + 8;
    let width = px(WIDTH).min((work.right - work.left - 8).max(1));
    let h = px(height).min((free - px(8)).max(1));
    let left =
        (center - width / 2).clamp(work.left + 4, (work.right - width - 4).max(work.left + 4));
    let top = if above {
        bar.top.min(work.bottom) - px(6) - h
    } else {
        bar.bottom.max(work.top) + px(6)
    };
    Geometry {
        rect: RECT {
            left,
            top,
            right: left + width,
            bottom: top + h,
        },
        height,
        pitch,
        limit,
    }
}

unsafe fn create_popup() -> Result<HWND> {
    let class = w!("CodexDock.TaskbarSessions");
    let module = GetModuleHandleW(None)?;
    RegisterClassW(&WNDCLASSW {
        style: CS_DROPSHADOW,
        lpfnWndProc: Some(popup_proc),
        hInstance: module.into(),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        lpszClassName: class,
        ..Default::default()
    });
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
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
        if let Some(target) = f.activate(click) {
            app.quotas
                .monitor
                .jump(target, &app.data, &app.root, &app.runtime);
        } else {
            app.quotas.position();
        }
    });
    LRESULT(0)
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
        let light = draw::light_theme();
        let (base, paper, ink, sub, line, hot, blue) = if light {
            (
                0xf5f8fc, 0xffffff, 0x18212d, 0x596574, 0xdce2e9, 0xe9f1fa, 0x0067be,
            )
        } else {
            (
                0x242930, 0x2c323a, 0xf6f7fb, 0xb7c1cf, 0x444c58, 0x3b4651, 0x78bfff,
            )
        };
        let w = WIDTH as f32;
        let accent = draw::accents(light);
        let n = self.entry.number;
        let foot = c.height - FOOT as f32;
        c.start();
        c.fill(Rect(-c.left, 0., w + 2. * c.left, c.height), base, 0.);
        c.fill(Rect(0., HEADER as f32, w, foot - HEADER as f32), paper, 0.);
        let id = Rect(15., 12., 36., 36.);
        let badge = if self.all { blue } else { accent[tone(n)] };
        c.fill(id, if light { 0xe6eef8 } else { 0x353f4e }, 8.);
        if self.all {
            for (x, y) in [(24., 21.), (34., 21.), (24., 31.), (34., 31.)] {
                c.outline(Rect(x, y, 7., 7.), badge, 1.5);
            }
        } else {
            c.center(id, &format!("{n:02}"), 17, badge, true);
        }
        c.t(
            62.,
            7.,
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
            format!("{} 个会话 · 点击跳转", self.total)
        };
        c.t(62., 28., 216., &subhead, 12, sub, false);
        let scope = Rect(w - 108., 15., 93., 30.);
        c.hit(scope, ("scope", 0));
        c.fill(scope, if c.over(scope) { hot } else { paper }, 6.);
        c.outline(scope, line, 6.);
        let title = if self.all {
            format!("‹  返回 {n:02}")
        } else {
            "全部实例  ›".to_owned()
        };
        c.center(scope, &title, 12, ink, false);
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
            let y = HEADER as f32 + 4. + self.pitch * i as f32;
            let r = Rect(6., y, w - 12., self.pitch);
            c.hit(r, ("open", i));
            if c.over(r) {
                c.fill(r, hot, 6.)
            } else if i > 0 && !self.all {
                c.fill(Rect(46., y, w - 64., 1.), line, 0.)
            }
            let (mark, label, rgb) = draw::mark(row.status, light);
            let title = if self.mask {
                format!("会话 {:02}", self.start + i + 1)
            } else {
                row.title.clone()
            };
            if self.all {
                let number = s.source.number;
                c.center(
                    Rect(11., y, 34., self.pitch),
                    &format!("{number:02}"),
                    14,
                    accent[tone(number)],
                    true,
                );
                c.t(48., y + 6., 230., &title, 13, ink, false);
                c.center(Rect(w - 104., y, 20., self.pitch), mark, 14, rgb, true);
            } else {
                c.center(Rect(12., y, 32., self.pitch), mark, 16, rgb, true);
                c.t(46., y + 4., 242., &title, 14, ink, false);
                let age = timestamp().saturating_sub(row.updated).max(0);
                let when = match age {
                    _ if row.updated <= 0 => "".to_owned(),
                    0..60 => "刚刚".to_owned(),
                    60..3600 => format!("{} 分钟前", age / 60),
                    _ => format!("{} 小时前", age / 3600),
                };
                let detail = if self.mask || row.project.is_empty() {
                    when
                } else if when.is_empty() {
                    row.project.clone()
                } else {
                    format!("{}  ·  {when}", row.project)
                };
                c.t(46., y + 25., 242., &detail, 12, sub, false);
            }
            c.center(Rect(w - 84., y, 52., self.pitch), label, 12, rgb, true);
            c.center(Rect(w - 32., y, 20., self.pitch), "›", 17, sub, false);
        }
        c.fill(Rect(0., HEADER as f32 - 1., w, 1.), line, 0.);
        c.fill(Rect(0., foot, w, 1.), line, 0.);
        if self.pages > 1 {
            for (x, label, key, enabled) in [
                (12., "上一页", "prev", self.page > 0),
                (137., "下一页", "next", self.page + 1 < self.pages),
            ] {
                let r = Rect(x, foot + 6., 58., 30.);
                if enabled {
                    c.hit(r, (key, 0));
                    if c.over(r) {
                        c.fill(r, hot, 6.)
                    }
                }
                c.center(r, label, 12, if enabled { blue } else { sub }, false);
            }
            c.center(
                Rect(70., foot, 67., FOOT as f32),
                &format!("{} / {}", self.page + 1, self.pages),
                12,
                sub,
                false,
            );
        } else {
            c.t(
                17.,
                foot + 8.,
                254.,
                "左键打开实例  ·  右键管理",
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
            12,
            ink,
            false,
        );
        c.outline(Rect(0.5, 0.5, w - 1., c.height - 1.), line, 8.);
        c.finish()
    }
}
