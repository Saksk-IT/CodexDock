//! Single Direct2D title bar. Keep WS_OVERLAPPEDWINDOW for system commands,
//! keyboard shortcuts, snapping, dragging and resizing.
use super::*;
use paint::{Action, Canvas, Rect, BLUE, INK, LINE, PAPER, SUB, WIDTH};
use windows::Win32::{
    Graphics::Dwm::DwmExtendFrameIntoClientArea,
    UI::{Controls::MARGINS, Input::KeyboardAndMouse::*},
};

pub const HEIGHT: f32 = 58.;
pub const FOOT: f32 = 39.;
const TAB: u32 = 0x2853d8;
const BUTTONS: [(&str, &str); 4] = [
    ("interval", "settings"),
    ("minimize", "min"),
    ("maximize", "max"),
    ("close", "close"),
];

pub fn title(c: &mut Canvas, page: usize, zoomed: bool, update_ready: bool) {
    let l = -c.left;
    let right = WIDTH + c.left;
    let width = right - l;
    c.fill(Rect(l, 0., width, HEIGHT), PAPER, 0.);
    c.fill(Rect(l, 57., width, 1.), LINE, 0.);
    c.hit(Rect(l, 0., width, HEIGHT), ("caption", 0));
    c.logo(Rect(l + 20., 15.5, 27., 27.));
    c.t(l + 56., 16., 112., "CodexDock", 18, INK, true);
    let mut x = l + 147.1 + (width * 0.032).clamp(15., 42.);
    for (j, (glyph, title)) in [
        ("grid", "工作台"),
        ("users", "账号库"),
        ("history", "会话恢复"),
        ("alarm", "唤醒任务"),
        ("lab", "账号测智"),
        ("chart", "用量统计"),
        ("globe", "代理管理"),
    ]
    .iter()
    .enumerate()
    {
        let w = if j < 2 { 63. } else { 76. };
        let r = Rect(x, 1., w, 56.);
        let fg = if j == page || c.over(r) { TAB } else { SUB };
        c.hit(r, ("nav", j));
        c.glyph(glyph, x + 1., 21., 16., fg);
        c.t(x + 23., 16., w - 19., title, 13, fg, page == j);
        if page == j {
            c.fill(Rect(x + 1., 54., w - 2., 3.), BLUE, 1.5);
            c.fill(Rect(x + 1., 56., w - 2., 1.), BLUE, 0.);
        }
        x += w + (width * 0.016).clamp(12., 26.);
    }
    if update_ready {
        c.action(
            Rect(right - 310., 13., 124., 32.),
            "refresh",
            "重启并更新",
            ("restartUpdate", 0),
            true,
        );
    }
    c.fill(Rect(right - 131., 21., 1., 16.), LINE, 0.);
    for ((key, icon), offset) in BUTTONS.iter().zip([174., 119., 82., 45.]) {
        let r = Rect(right - offset, 13., 32., 32.);
        let action = (*key, 0);
        c.hit(r, action);
        let hot = c.over(r);
        if hot {
            c.fill(
                r,
                if c.pressed == Some(action) {
                    0xdfe6f0
                } else {
                    0xeef2f8
                },
                7.,
            );
        }
        let icon = if *key == "maximize" && zoomed {
            "restore"
        } else {
            icon
        };
        c.glyph(icon, r.0 + 8., r.1 + 8., 16., if hot { INK } else { SUB })
    }
}

pub fn is_system(action: Option<Action>) -> bool {
    matches!(action, Some(("minimize" | "maximize" | "close", _)))
}
pub unsafe fn command(hwnd: HWND, key: &str) {
    let system = match key {
        "maximize" if IsZoomed(hwnd).as_bool() => SC_RESTORE,
        "maximize" => SC_MAXIMIZE,
        "minimize" => SC_MINIMIZE,
        "close" => SC_CLOSE,
        _ => return,
    };
    let _ = PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(system as usize), LPARAM(0));
}
pub unsafe fn shadow(hwnd: HWND) {
    let _ = DwmExtendFrameIntoClientArea(
        hwnd,
        &MARGINS {
            cyTopHeight: 1,
            ..Default::default()
        },
    );
}
pub unsafe fn track(hwnd: HWND, non_client: bool) {
    let mut event = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: if non_client {
            TME_LEAVE | TME_NONCLIENT
        } else {
            TME_LEAVE
        },
        hwndTrack: hwnd,
        ..Default::default()
    };
    let _ = TrackMouseEvent(&mut event);
}
pub unsafe fn client(hwnd: HWND, lp: LPARAM) -> POINT {
    let mut p = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let _ = ScreenToClient(hwnd, &mut p);
    p
}
fn edge(p: POINT, w: i32, h: i32, b: i32) -> Option<u32> {
    let x = if p.x < b {
        -1
    } else if p.x >= w - b {
        1
    } else {
        0
    };
    let y = if p.y < b {
        -1
    } else if p.y >= h - b {
        1
    } else {
        0
    };
    Some(match (x, y) {
        (-1, -1) => HTTOPLEFT,
        (0, -1) => HTTOP,
        (1, -1) => HTTOPRIGHT,
        (-1, 0) => HTLEFT,
        (1, 0) => HTRIGHT,
        (-1, 1) => HTBOTTOMLEFT,
        (0, 1) => HTBOTTOM,
        (1, 1) => HTBOTTOMRIGHT,
        _ => return None,
    })
}
unsafe fn hit(hwnd: HWND, lp: LPARAM) -> u32 {
    let p = client(hwnd, lp);
    if !IsZoomed(hwnd).as_bool() {
        let dpi = GetDpiForWindow(hwnd);
        let b = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi)
            + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        if let Ok((w, h)) = size(hwnd) {
            if let Some(zone) = edge(p, w as i32, h as i32, b.max(4)) {
                return zone;
            }
        }
    }
    APP.with(|cell| {
        let Ok(ctx) = cell.try_borrow() else {
            return HTCLIENT;
        };
        let Some(a) = ctx.as_ref() else {
            return HTCLIENT;
        };
        let c = &a.canvas;
        match c.which(p.x as f32 / c.scale - c.left, p.y as f32 / c.scale) {
            Some(("caption", _)) => HTCAPTION,
            Some(("maximize", _)) => HTMAXBUTTON,
            _ => HTCLIENT,
        }
    })
}
pub unsafe fn nonclient(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_NCCALCSIZE => {
            if wp.0 != 0 && IsZoomed(hwnd).as_bool() {
                // The proposed maximized rectangle includes the invisible resize
                // frame. Restrict the content to this monitor's work area.
                let proposed = &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as _,
                    ..Default::default()
                };
                if GetMonitorInfoW(MonitorFromRect(proposed, MONITOR_DEFAULTTONEAREST), &mut mi)
                    .as_bool()
                {
                    proposed.left = proposed.left.max(mi.rcWork.left);
                    proposed.top = proposed.top.max(mi.rcWork.top);
                    proposed.right = proposed.right.min(mi.rcWork.right);
                    proposed.bottom = proposed.bottom.min(mi.rcWork.bottom);
                }
            }
            Some(LRESULT(0))
        }
        WM_NCHITTEST => Some(LRESULT(hit(hwnd, lp) as isize)),
        WM_NCACTIVATE => Some(DefWindowProcW(hwnd, msg, wp, LPARAM(-1))),
        WM_DWMCOMPOSITIONCHANGED => {
            shadow(hwnd);
            Some(LRESULT(0))
        }
        WM_NCMOUSEMOVE if wp.0 as u32 == HTMAXBUTTON => {
            track(hwnd, true);
            let p = client(hwnd, lp);
            APP.with(|cell| {
                if let Ok(mut state) = cell.try_borrow_mut() {
                    if let Some(a) = state.as_mut() {
                        let c = &mut a.canvas;
                        c.mouse = (p.x as f32 / c.scale - c.left, p.y as f32 / c.scale);
                    }
                }
            });
            let _ = InvalidateRect(hwnd, None, false);
            // The window manager supplies the Windows 11 snap layout flyout.
            Some(DefWindowProcW(hwnd, msg, wp, lp))
        }
        WM_NCLBUTTONDOWN if wp.0 as u32 == HTMAXBUTTON => {
            APP.with(|cell| {
                if let Ok(mut state) = cell.try_borrow_mut() {
                    if let Some(a) = state.as_mut() {
                        a.canvas.pressed = Some(("maximize", 0));
                    }
                }
            });
            SetCapture(hwnd);
            let _ = InvalidateRect(hwnd, None, false);
            Some(LRESULT(0))
        }
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn borders_and_corners() {
        for (x, y, zone) in [
            (0, 0, HTTOPLEFT),
            (1119, 0, HTTOPRIGHT),
            (1, 735, HTBOTTOMLEFT),
            (1119, 735, HTBOTTOMRIGHT),
            (1, 50, HTLEFT),
            (550, 2, HTTOP),
            (550, 736, HTBOTTOM),
            (1119, 50, HTRIGHT),
        ] {
            assert_eq!(edge(POINT { x, y }, 1120, 737, 8), Some(zone))
        }
        assert_eq!(edge(POINT { x: 1054, y: 29 }, 1120, 737, 8), None);
    }
}
