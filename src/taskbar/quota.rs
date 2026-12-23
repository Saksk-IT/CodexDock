//! A non-activating, per-pixel transparent strip over the free part of the
//! primary taskbar. Never reparent Explorer windows or change their sizes.
mod context;
mod draw;
mod flyout;
mod monitor;
mod space;
pub(crate) use monitor::ProgressWatch;
#[cfg(test)]
mod tests;
mod tips;
use crate::model::QuotaEntry as Entry;
use std::time::{Duration, Instant};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

pub const QUOTA_EVENT: u32 = WM_APP + 46;
const CELL: i32 = 98;
const PAGE_TIME: Duration = Duration::from_secs(6);
// Explorer may expose a transient empty layout during reflow or DPI changes.
const TRAY_DELAY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    rect: RECT,
    dpi: u32,
    cell: i32,
    count: usize,
}

impl Layout {
    // All Explorer coordinates and mouse hits are physical pixels. Round
    // once per cell so text and hit targets stay aligned at fractional DPI.
    fn fit(space: RECT, dpi: u32, total: usize) -> Option<Self> {
        let px = |n: i32| (n * dpi as i32 + 48) / 96;
        let height = (space.bottom - space.top).min(px(40));
        let cell = px(CELL);
        let right = space.right - px(4);
        let available = right - space.left - px(6);
        if cell <= 0 || height < px(32) || available < cell || total == 0 {
            return None;
        }
        let count = total.min((available / cell) as usize);
        let top = space.top + (space.bottom - space.top - height) / 2;
        let rect = RECT {
            left: right - cell * count as i32,
            top,
            right,
            bottom: top + height,
        };
        Some(Self {
            rect,
            dpi,
            cell,
            count,
        })
    }

    fn hit(&self, x: i32) -> Option<usize> {
        (0..self.rect.right - self.rect.left)
            .contains(&x)
            .then(|| (x / self.cell) as usize)
    }
}

unsafe fn bounds(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).ok()?;
    Some(r)
}

unsafe fn taskbar(total: usize) -> Option<(HWND, Layout)> {
    let shell = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
    // Explorer lowers its taskbar for full-screen applications. A sliding
    // or hidden auto-hide taskbar must not leave a floating strip behind.
    if !IsWindowVisible(shell).as_bool()
        || GetWindowLongW(shell, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0
    {
        return None;
    }
    let bar = bounds(shell)?;
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    if !GetMonitorInfoW(
        MonitorFromWindow(shell, MONITOR_DEFAULTTONEAREST),
        &mut info,
    )
    .as_bool()
        || bar.top < info.rcMonitor.top
        || bar.bottom > info.rcMonitor.bottom
        || bar.right - bar.left <= bar.bottom - bar.top
    {
        return None;
    }
    let notify = FindWindowExW(shell, None, w!("TrayNotifyWnd"), None).ok()?;
    let apps = FindWindowExW(shell, None, w!("ReBarWindow32"), None).ok()?;
    let left = bounds(apps)?.right;
    let mut right = bounds(notify)?.left;
    if left <= bar.left || right >= bar.right {
        return None;
    }
    // A separately running build may already occupy the right edge. Layered
    // windows pass their transparent pixels through, so WindowFromPoint alone
    // cannot tell whether the full group would still be readable.
    let mut previous = HWND::default();
    while let Ok(other) = FindWindowExW(None, previous, w!("CodexDock.TaskbarQuota"), None) {
        previous = other;
        let mut pid = 0;
        GetWindowThreadProcessId(other, Some(&mut pid));
        if pid == std::process::id() || !IsWindowVisible(other).as_bool() {
            continue;
        }
        let r = bounds(other)?;
        if r.top < bar.bottom && r.bottom > bar.top && r.left < right && r.right > left {
            right = r.left;
        }
    }
    let area = space::measure(shell, RECT { left, right, ..bar })?;
    Some((shell, Layout::fit(area, GetDpiForWindow(shell), total)?))
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as _),
        WM_LBUTTONUP | WM_RBUTTONUP => {
            crate::APP.with(|cell| {
                let Ok(state) = cell.try_borrow() else { return };
                let Some(app) = state.as_ref() else { return };
                if let Some(number) = app.quotas.number_at(lp.0 as i16 as i32) {
                    let _ =
                        PostMessageW(app.hwnd, QUOTA_EVENT, WPARAM(number as _), LPARAM(msg as _));
                }
            });
            LRESULT(0)
        }
        // The strip's lifetime is controlled by the manager.
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn create() -> Result<HWND> {
    use windows::Win32::UI::Controls::{
        InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX,
    };
    let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as _,
        dwICC: ICC_BAR_CLASSES,
    });
    let class = w!("CodexDock.TaskbarQuota");
    let module = GetModuleHandleW(None)?;
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: module.into(),
        hCursor: LoadCursorW(None, IDC_HAND)?,
        lpszClassName: class,
        ..Default::default()
    });
    // Independent of the main window so closing it to the tray leaves the
    // readings visible. No task button, Alt+Tab entry, or focus on refresh.
    CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
        class,
        w!("CodexDock 额度"),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        module,
        None,
    )
}

#[derive(Default)]
pub struct QuotaBar {
    hwnd: HWND,
    tips: Option<tips::Tips>,
    items: Vec<Entry>,
    layout: Option<Layout>,
    unavailable_since: Option<Instant>,
    using_tray: bool,
    first: usize,
    page_since: Option<Instant>,
    hover: Option<usize>,
    monitor: monitor::Monitor,
    flyout: flyout::Flyout,
    context: context::Menu,
}

impl QuotaBar {
    pub fn sync(&mut self, items: Vec<Entry>) {
        if self.items == items {
            // A monitor toggle can invalidate the strip even if all quota
            // values stayed the same. Keep click targets valid immediately.
            if self.layout.is_none() && !items.is_empty() {
                self.position();
            }
            return;
        }
        if !self
            .items
            .iter()
            .map(|e| e.number)
            .eq(items.iter().map(|e| e.number))
        {
            self.first = 0;
            self.page_since = None;
            self.flyout.close();
        }
        self.context.close();
        self.items = items;
        self.redraw();
    }

    pub fn redraw(&mut self) {
        self.layout = None;
        self.position();
    }

    fn number_at(&self, x: i32) -> Option<i32> {
        let slot = self.layout?.hit(x)?;
        Some(self.items.get(self.first + slot)?.number)
    }

    fn page(&mut self, count: usize, now: Instant) {
        if count >= self.items.len() {
            self.first = 0;
            self.page_since = None;
        } else if self.hover.is_some() || self.context.visible() {
            self.page_since = Some(now);
        } else if now.duration_since(*self.page_since.get_or_insert(now)) >= PAGE_TIME {
            self.first = if self.first + count >= self.items.len() {
                0
            } else {
                (self.first + count).min(self.items.len() - count)
            };
            self.page_since = Some(now);
        }
    }

    // Full refreshes also republish updated values and recover from Explorer
    // restarts. On timer ticks touch Shell_NotifyIcon only on a mode change.
    pub fn tray_update(&mut self, force: bool) -> Option<&[Entry]> {
        let fallback = self
            .unavailable_since
            .is_some_and(|t| t.elapsed() >= TRAY_DELAY)
            && self.layout.is_none()
            && !self.items.is_empty();
        if !force && self.using_tray == fallback {
            return None;
        }
        self.using_tray = fallback;
        Some(if fallback { &self.items } else { &[] })
    }

    // Called from the existing UI timer, including while the manager is
    // hidden. Don't allocate a surface or change z-order on idle ticks.
    pub fn position(&mut self) {
        unsafe {
            let target = (!self.items.is_empty())
                .then(|| taskbar(self.items.len()))
                .flatten();
            if let Some((shell, layout)) = target {
                if self.show(shell, layout).is_ok() {
                    return;
                }
            }
            if !self.hwnd.is_invalid() && IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.tips = None;
            self.flyout.close();
            self.context.close();
            self.hover = None;
            self.layout = None;
            if self.items.is_empty() {
                self.unavailable_since = None;
            } else {
                self.unavailable_since.get_or_insert_with(Instant::now);
            }
        }
    }

    unsafe fn show(&mut self, shell: HWND, layout: Layout) -> Result<()> {
        if self.hwnd.is_invalid() {
            self.hwnd = create()?;
        }
        let mut pt = POINT::default();
        let hover = if GetCursorPos(&mut pt).is_ok()
            && (layout.rect.top..layout.rect.bottom).contains(&pt.y)
            && WindowFromPoint(pt) == self.hwnd
        {
            layout.hit(pt.x - layout.rect.left)
        } else {
            None
        };
        self.show_at(shell, layout, pt, hover)
    }

    unsafe fn show_at(
        &mut self,
        shell: HWND,
        layout: Layout,
        pt: POINT,
        hover: Option<usize>,
    ) -> Result<()> {
        let old = (self.first, self.hover);
        let now = Instant::now();
        self.first = self.first.min(self.items.len() - layout.count);
        let monitoring = !self.monitor.slots.is_empty();
        self.hover = if self.context.visible() {
            self.hover
        } else if monitoring {
            let page = &self.items[self.first..self.first + layout.count];
            self.flyout.track(page, hover, pt, now)
        } else {
            self.flyout.close();
            hover
        };
        self.page(layout.count, now);
        let page_changed = self.layout != Some(layout) || old.0 != self.first;
        if page_changed || old.1 != self.hover {
            let page = &self.items[self.first..self.first + layout.count];
            draw::present(self.hwnd, layout, page, self.hover, &self.monitor)?;
            if page_changed {
                self.tips = None;
                if !monitoring {
                    self.tips = tips::Tips::new(self.hwnd, layout, page).ok();
                }
            }
            self.layout = Some(layout);
        }
        // Stay immediately above the taskbar, below flyouts and other
        // topmost windows, even after Explorer recreates or raises it.
        let above = GetWindow(shell, GW_HWNDPREV).unwrap_or(HWND_TOPMOST);
        if above != self.hwnd {
            SetWindowPos(
                self.hwnd,
                above,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
        } else if !IsWindowVisible(self.hwnd).as_bool() {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.unavailable_since = None;
        if let Some(slot) = self.hover.filter(|_| monitoring && !self.context.visible()) {
            if self
                .flyout
                .update(
                    layout,
                    slot,
                    &self.items[self.first + slot],
                    &self.monitor,
                    page_changed,
                    now,
                )
                .is_err()
            {
                self.flyout.close();
            }
        }
        Ok(())
    }
}

impl Drop for QuotaBar {
    fn drop(&mut self) {
        self.tips = None;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
