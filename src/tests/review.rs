//! Opt-in visual checks. The only store opened here belongs to Sandbox.
//! Do not start timers or pump account jobs for the tutorial's illustrative PIDs.
use super::*;
use crate::app::{workbench::*, App, Popup};
use crate::launch::threads::Thread;
use codexdock_core::sessions::Status;
use uuid::Uuid;

fn scene(a: &mut App) {
    let mut m = crate::view::workspace::tutorial_sample(3);
    m.updates.automatic = false;
    for i in 0..3 {
        let pid = m.units[i].profile.last_pid.take();
        m.units[i].profile.bind_account_id = None;
        m.accounts[i].id = new_id();
        m.assign(i, Some(i)).unwrap();
        m.units[i].profile.last_pid = pid;
    }
    for (i, name) in ["nora", "alex", "noah", "jo", "evan"]
        .into_iter()
        .enumerate()
    {
        let mut user = account(3 + i);
        user.contact.email = format!("{name}.studio@example.com");
        user.skydive = m.accounts[i % 3].skydive.clone();
        if i == 4 {
            user.access = Access::Reauthorize;
            user.quota = None;
            user.skydive = None;
        }
        m.accounts.push(user);
    }
    a.data = m;
    for (i, (title, project, status)) in [
        ("修复购物车数量更新", "web-client", Status::Running),
        ("补充下单流程测试", "web-client", Status::Done),
        ("检查接口兼容性", "order-service", Status::Waiting),
        ("修正日报汇总", "daily-report", Status::Unknown),
        ("核对退款逻辑", "order-service", Status::Done),
        ("检查请求超时策略", "gateway", Status::Failed),
        ("导出回归测试报告", "regression", Status::Stopped),
        ("整理组件文档", "web-client", Status::Done),
    ]
    .into_iter()
    .enumerate()
    {
        let owner = match i {
            5 => 1,
            6 => 2,
            _ => 0,
        };
        a.ui.recent.push(Recent::fixture(
            &a.data,
            owner,
            Thread {
                id: Uuid::new_v4(),
                turn: None,
                title: title.into(),
                project: project.into(),
                updated: now() - i as i64 * 89,
                status,
            },
        ));
    }
}

// One reusable native Direct2D target for all scenes at a given resolution.
unsafe fn render(a: &mut App, out: &std::path::Path, w: i32, h: i32, dpi: u32, suffix: &str) {
    let dc = CreateCompatibleDC(None);
    let mut data = std::ptr::null_mut();
    let bitmap = CreateDIBSection(
        dc,
        &BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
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
    )
    .unwrap();
    let previous = SelectObject(dc, bitmap);
    a.canvas.bind_test_dc(dc, w, h).unwrap();
    a.canvas.test_scale(w as u32, h as u32, dpi);
    let shot = |a: &mut App, key: &str| {
        for dark in [false, true] {
            a.draw_theme(dark).unwrap();
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(data.cast::<u8>(), (w * h * 4) as usize);
            let theme = if dark { "-dark" } else { "" };
            std::fs::write(
                out.join(format!("review-{key}{theme}{suffix}.bgra")),
                pixels,
            )
            .unwrap();
        }
    };
    a.ui.collapsed = false;
    a.page = 0;
    a.scope = None;
    if suffix.is_empty() {
        let model = std::mem::replace(&mut a.data, crate::view::workspace::tutorial_sample(0));
        shot(a, "first");
        a.data = model;
    }
    a.ui.list = false;
    a.week = false;
    a.ui.tab = 0;
    a.ui.settings_tab = 0;
    a.proxy_ui.tab = 2;
    a.cards_view = false;
    shot(a, "home");
    assert_eq!(
        a.canvas.which(310. - a.canvas.left, 208.),
        Some(("detail", 0))
    );
    if suffix.is_empty() {
        for (page, name) in [
            (0, "list"),
            (1, "gridacct"),
            (3, "wake"),
            (4, "compose"),
            (5, "week"),
            (6, "netacct"),
            (6, "nodes"),
            (SETTINGS, "pref"),
            (SETTINGS, "retention"),
            (SETTINGS, "about"),
        ] {
            a.page = page;
            match name {
                "list" => a.ui.list = true,
                "gridacct" => a.cards_view = true,
                "week" => a.week = true,
                "netacct" => a.proxy_ui.tab = 1,
                "nodes" => a.proxy_ui.tab = 0,
                "pref" => a.ui.settings_tab = 1,
                "retention" => a.ui.settings_tab = 2,
                "about" => a.ui.settings_tab = 3,
                _ => (),
            }
            shot(a, name);
        }
        a.week = false;
        a.proxy_ui.tab = 2;
        a.ui.settings_tab = 0;
        a.page = 1;
        a.selected.extend([0, 1]);
        shot(a, "selected");
        a.selected.clear();
    }
    a.cards_view = false;
    if suffix.is_empty() {
        a.page = TASKS;
        a.act(("expandTask", 0));
        assert!(a.ui.expanded_test.is_some());
        a.draw().unwrap();
        a.click_visible(("batchRecord", 0));
        shot(a, "compare");
        assert_eq!(a.previews.comparison, Some(0));
        a.click_visible(("compareResults", 2));
        shot(a, "compare-page2");
        a.click_visible(("back", 0));
        assert!(a.test_batches.is_empty());
    }
    for folded in [false, true] {
        a.ui.collapsed = folded;
        let rail = if folded { "rail_" } else { "" };
        for (page, name) in [
            (0, "home"),
            (0, "list"),
            (1, "accounts"),
            (TASKS, "tasks"),
            (SESSIONS, "sessions"),
            (2, "recover"),
            (5, "usage"),
            (6, "network"),
            (SETTINGS, "settings"),
            (DETAIL, "unit0"),
            (DETAIL, "unit0_recent"),
            (DETAIL, "unit0_recovery"),
            (DETAIL, "unit0_proxy"),
        ] {
            if !suffix.is_empty()
                && !matches!(name, "home" | "accounts" | "tasks" | "sessions" | "recover")
            {
                continue;
            }
            a.page = page;
            a.scope = (page == DETAIL).then_some(0);
            a.ui.list = name == "list";
            a.ui.tab = match name {
                "unit0_recent" => 1,
                "unit0_recovery" => 2,
                "unit0_proxy" => 3,
                _ => 0,
            };
            shot(a, &format!("{rail}{name}"));
        }
    }
    a.ui.collapsed = false;
    a.scope = None;
    a.page = 0;
    if suffix.is_empty() {
        for (page, key, pop) in [
            (0, "menu0", Popup::UnitMenu(0)),
            (0, "menu2", Popup::UnitMenu(2)),
            (DETAIL, "unit0_menu", Popup::UnitMenu(0)),
        ] {
            a.page = page;
            a.ui.tab = 0;
            a.scope = (page == DETAIL).then_some(0);
            a.popup = Some(pop);
            shot(a, key);
            a.dismiss();
        }
        a.scope = None;
        a.page = 0;
        for step in 0..6 {
            a.ui.tour = Some(step);
            shot(a, &format!("tour{}", step + 1));
        }
        a.ui.collapsed = true;
        shot(a, "tourRail");
        a.ui.collapsed = false;
        a.ui.tour = None;
    }
    let _ = SelectObject(dc, previous);
    let _ = DeleteObject(bitmap);
    let _ = DeleteDC(dc);
}

#[test]
#[ignore = "writes native BGRA to CODEXDOCK_TEST_IMAGES"]
fn review_workbench() {
    let out = PathBuf::from(std::env::var_os("CODEXDOCK_TEST_IMAGES").unwrap());
    let tmp = Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = create_window().unwrap();
        let mut a = App::open(
            hwnd,
            paint::Canvas::create(hwnd, 1280, 800).unwrap(),
            tmp.0.clone(),
        )
        .unwrap();
        scene(&mut a);
        let mut db = Store::open(&tmp.0).unwrap();
        db.save(&a.data).unwrap();
        let mut batch = db
            .start_test(
                &a.data,
                &[0, 1, 2],
                "自定义测智",
                "用一句话描述海边的灯塔。".into(),
                &TestSettings::new("test", "medium").unwrap(),
            )
            .unwrap();
        for (row, msg) in batch.rows.iter_mut().zip([
            "灯塔在暮色中为归航的船只指路。",
            "海浪拍打礁石，灯光穿过薄雾。",
            "海上的第一束光来自山崖上的灯塔。",
        ]) {
            row.outcome = Some(Ok(msg.into()));
            db.record_test(batch.id, row).unwrap();
        }
        a.ui.tests = db.test_history().unwrap();
        a.ui.records = Workbench::tutorial(4, false)
            .records
            .into_iter()
            .skip(1)
            .collect();
        render(&mut a, &out, 1280, 800, 96, "");
        if std::env::var_os("CODEXDOCK_TEST_SCALES").is_some() {
            for (w, h, dpi, key) in [
                (1600, 1000, 120, "-125"),
                (1920, 1200, 144, "-150"),
                (940, 615, 96, "-small"),
                (1920, 1080, 96, "-wide"),
            ] {
                render(&mut a, &out, w, h, dpi, key);
            }
        }
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

// Screen evidence is restricted to a visible window in this test process.
// Never record the desktop, other taskbar buttons or the notification area.
pub(crate) unsafe fn capture(hwnd: HWND, label: &str) {
    use std::thread::sleep;
    use std::time::Duration;
    let Some(dir) = std::env::var_os("CODEXDOCK_TEST_IMAGES") else {
        return;
    };
    sleep(Duration::from_millis(360));
    windows::Win32::Graphics::Dwm::DwmFlush().unwrap();
    assert!(IsWindowVisible(hwnd).as_bool());
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    assert_eq!(pid, std::process::id());
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).unwrap();
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    let main = label.starts_with("window-");
    let pad = if main && IsZoomed(hwnd).as_bool() {
        (GetDpiForWindow(hwnd) as i32 / 96) * 9
    } else if main {
        5
    } else if label.starts_with("strip") {
        0
    } else {
        12
    };
    let (w, h) = (w - pad * 2, h - pad * 2);
    assert!(w > 0 && h > 0);
    for y in (0..h).step_by(18) {
        for x in (0..w).step_by(18) {
            assert_eq!(
                WindowFromPoint(POINT {
                    x: r.left + x + pad,
                    y: r.top + y + pad
                }),
                hwnd,
                "test area occluded"
            );
        }
    }
    let screen = GetDC(None);
    let dc = CreateCompatibleDC(screen);
    let mut data = std::ptr::null_mut();
    let bitmap = CreateDIBSection(
        dc,
        &BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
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
    )
    .unwrap();
    let previous = SelectObject(dc, bitmap);
    BitBlt(
        dc,
        0,
        0,
        w,
        h,
        screen,
        r.left + pad,
        r.top + pad,
        SRCCOPY | CAPTUREBLT,
    )
    .unwrap();
    let _ = GdiFlush();
    let pixels = std::slice::from_raw_parts(data.cast::<u8>(), (w * h * 4) as usize);
    if main {
        assert!(
            pixels
                .chunks_exact(4)
                .filter(|p| p[0].abs_diff(p[2]) > 80)
                .count()
                > 500,
            "the native window has not presented"
        );
    } else if !label.starts_with("strip") {
        let covered = pixels
            .chunks_exact(4)
            .filter(|p| {
                matches!(
                    &p[..3],
                    [253, 249, 247] | [48, 41, 36] | [58, 50, 44] | [59, 43, 32]
                )
            })
            .count();
        assert!(
            covered > pixels.len() / 8,
            "unexpected popup surface {label}, not capturing"
        );
    }
    std::fs::write(
        PathBuf::from(dir).join(format!("screen-{label}-{w}x{h}.bgra")),
        pixels,
    )
    .unwrap();
    let _ = SelectObject(dc, previous);
    let _ = DeleteObject(bitmap);
    let _ = DeleteDC(dc);
    let _ = ReleaseDC(None, screen);
}

#[test]
#[ignore = "opens an interactive, isolated Win32 workbench for local inspection"]
fn review_desktop_window() {
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    let tmp = Sandbox::new();
    unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = create_window().unwrap();
        let (w, h) = size(hwnd).unwrap();
        let mut a = App::open(
            hwnd,
            paint::Canvas::create(hwnd, w, h).unwrap(),
            tmp.0.clone(),
        )
        .unwrap();
        // Use the same sandbox-only, noninteractive data as the first-run tour.
        a.data.updates.automatic = false;
        a.act(("tour", 0));
        SetWindowTextW(hwnd, w!("CodexDock · Native UI Review")).unwrap();
        APP.with(|cell| *cell.borrow_mut() = Some(a));
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = UpdateWindow(hwnd);
        let pump = || {
            let mut msg = MSG::default();
            for _ in 0..14 {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            let _ = UpdateWindow(hwnd);
        };
        let press = |key| {
            let lp = APP.with(|cell| {
                let a = cell.borrow();
                let c = &a.as_ref().unwrap().canvas;
                let r = c
                    .hits
                    .iter()
                    .rev()
                    .find(|(_, k)| *k == key)
                    .unwrap_or_else(|| panic!("missing {key:?}"))
                    .0;
                assert_eq!(c.which(r.0 + r.2 / 2., r.1 + r.3 / 2.), Some(key));
                let x = ((c.left + r.0 + r.2 / 2.) * c.scale) as isize;
                let y = ((r.1 + r.3 / 2.) * c.scale) as isize;
                LPARAM(x + (y << 16))
            });
            for msg in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                SendMessageW(hwnd, msg, WPARAM(0), lp);
            }
            pump();
        };
        pump();
        eprintln!(
            "Native window {:?} at {} DPI",
            size(hwnd).unwrap(),
            GetDpiForWindow(hwnd)
        );
        for step in 0..6 {
            assert_eq!(
                APP.with(|a| a.borrow().as_ref().unwrap().ui.tour),
                Some(step)
            );
            if step == 2 {
                press(("tour", 1));
                press(("tour", 2));
                capture(hwnd, "window-tour3");
            }
            if step == 5 {
                press(("rail", 0));
                capture(hwnd, "window-rail");
            }
            press(("tour", step + 1));
        }
        APP.with(|cell| {
            let mut state = cell.borrow_mut();
            let a = state.as_mut().unwrap();
            assert!(a.ui.tour.is_none() && a.data.accounts.is_empty() && a.tray.ensure_manager());
            scene(a);
        });
        let _ = InvalidateRect(hwnd, None, false);
        pump();
        capture(hwnd, "window-home");
        press(("maximize", 0));
        assert!(IsZoomed(hwnd).as_bool());
        capture(hwnd, "window-max");
        press(("maximize", 0));
        assert!(!IsZoomed(hwnd).as_bool());
        press(("nav", 1));
        press(("layout", 0));
        capture(hwnd, "window-cards");
        press(("layout", 1));
        capture(hwnd, "window-accounts");
        SendMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        assert!(!IsWindowVisible(hwnd).as_bool());
        SendMessageW(
            hwnd,
            tray::TRAY_EVENT,
            WPARAM(tray::MANAGER_ID as _),
            LPARAM(WM_LBUTTONUP as _),
        );
        assert!(IsWindowVisible(hwnd).as_bool());
        SendMessageW(hwnd, WM_COMMAND, WPARAM(tray::SETTINGS), LPARAM(0));
        pump();
        assert_eq!(
            APP.with(|cell| cell.borrow().as_ref().unwrap().page),
            SETTINGS
        );
        capture(hwnd, "window-settings");
        SendMessageW(hwnd, WM_COMMAND, WPARAM(tray::EXIT), LPARAM(0));
        assert!(!IsWindow(hwnd).as_bool());
        APP.with(|cell| cell.borrow_mut().take());
        CoUninitialize();
        SetThreadDpiAwarenessContext(old);
    }
}
