use super::*;
use crate::{
    model::{Access, Model},
    tests::account,
};

fn running() -> Model {
    let mut m = Model::fresh();
    m.accounts = (0..3).map(account).collect();
    for i in 0..3 {
        m.assign(i, Some(i)).unwrap();
        m.units[i].profile.last_pid = Some(42);
    }
    m
}

#[test]
fn shows_only_running_bound_units_and_effective_limits() {
    let mut m = running();
    m.accounts[1].quota.as_mut().unwrap().weekly_percentage = 0;
    m.accounts[2].access = Access::Offline;
    let rows = m.running_quotas();
    assert_eq!(rows[0].remaining, [Some(76), Some(66)]);
    assert_eq!(rows[1].remaining, [Some(0), Some(0)]);
    assert_eq!(rows[2].remaining, [None, None]);
    m.units[0].stopped();
    m.units[1].profile.bind_account_id = None;
    m.accounts[2].access = Access::Verified;
    m.accounts[2].quota.as_mut().unwrap().hourly_window_present = Some(false);
    assert_eq!(
        m.running_quotas(),
        [Entry {
            number: 3,
            name: m.units[2].profile.name.clone(),
            remaining: [None, Some(66)]
        }]
    );
}

#[test]
fn fits_between_apps_and_tray_in_physical_pixels() {
    let space = RECT {
        left: 2144,
        top: 2064,
        right: 3326,
        bottom: 2160,
    };
    let layout = Layout::fit(space, 192, 3).unwrap();
    assert_eq!(
        layout.rect,
        RECT {
            left: 2730,
            top: 2072,
            right: 3318,
            bottom: 2152
        }
    );
    assert_eq!(layout.count, 3);
    assert_eq!(layout.hit(-1), None);
    assert_eq!(layout.hit(195), Some(0));
    assert_eq!(layout.hit(196), Some(1));
    assert_eq!(layout.hit(588), None);
    let narrow = RECT {
        left: -325,
        top: 0,
        right: -60,
        bottom: 60,
    };
    let layout = Layout::fit(narrow, 120, 8).unwrap();
    assert_eq!(layout.count, 2);
    assert!(layout.rect.left > narrow.left && layout.rect.right < narrow.right);
    assert!(Layout::fit(narrow, 120, 0).is_none());
    assert!(Layout::fit(
        RECT {
            left: -140,
            ..narrow
        },
        120,
        3
    )
    .is_none());
    assert!(Layout::fit(
        RECT {
            bottom: 2,
            ..narrow
        },
        120,
        1
    )
    .is_none());
}

#[test]
fn crowded_bar_rotates_and_keeps_the_hovered_target_stable() {
    let now = Instant::now();
    // Two complete groups plus 6 DIP on the left and 4 DIP on the right.
    let mut space = RECT {
        left: 20,
        top: 0,
        right: 20 + 2 * CELL + 10,
        bottom: 48,
    };
    let layout = Layout::fit(space, 96, 3).unwrap();
    assert_eq!(layout.count, 2);
    space.right -= 1;
    let narrow = Layout::fit(space, 96, 3).unwrap();
    assert_eq!(narrow.count, 1);
    assert_eq!(narrow.hit(CELL), None);
    let mut bar = QuotaBar {
        tips: None,
        monitor: Default::default(),
        flyout: Default::default(),
        context: Default::default(),
        items: running().running_quotas(),
        layout: Some(layout),
        ..Default::default()
    };
    bar.page(2, now);
    assert_eq!(bar.number_at(CELL), Some(2));
    bar.page(2, now + PAGE_TIME);
    assert_eq!(bar.number_at(CELL), Some(3));
    bar.hover = Some(1);
    bar.page(2, now + PAGE_TIME * 2);
    assert_eq!(bar.number_at(CELL), Some(3));
    bar.hover = None;
    bar.page(2, now + PAGE_TIME * 3);
    assert_eq!(bar.number_at(CELL), Some(2));
}

#[test]
fn native_strip_stays_after_hide_and_routes_instance_clicks() {
    use crate::{app::App, paint::Canvas, tests::Sandbox, APP};
    use windows::Win32::{System::Com::*, UI::HiDpi::*};

    let sandbox = Sandbox::new();
    unsafe {
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if let Some((shell, layout)) = taskbar(3) {
            eprintln!(
                "Explorer taskbar {:?} dpi={} slots={} strip={:?}",
                bounds(shell),
                layout.dpi,
                layout.count,
                layout.rect
            );
        } else {
            eprintln!("Explorer taskbar has no verified free area");
            SetThreadDpiAwarenessContext(previous);
            return; // No visible horizontal Explorer taskbar on a headless desktop.
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let mut a = App::open(
            hwnd,
            Canvas::create(hwnd, 1120, 768).unwrap(),
            sandbox.0.clone(),
        )
        .unwrap();
        a.data = running();
        a.sync_quotas();
        assert!(a.quotas.hwnd.is_invalid());
        assert_eq!(a.tray.instances(), [1, 2, 3]);
        a.act(("preferences", 0));
        assert_eq!(a.tray.instances(), [1, 2, 3]);
        a.act(("taskbarQuota", 0));
        assert!(a.data.taskbar_quota);
        assert!(a.tray.instances().is_empty());
        let (_, layout) = taskbar(3).unwrap();
        let strip = a.quotas.hwnd;
        assert_ne!(GetForegroundWindow(), strip);
        assert!(a.quotas.tips.is_some());
        assert!(IsWindowVisible(strip).as_bool());
        assert_eq!(bounds(strip), Some(layout.rect));
        let styles = GetWindowLongW(strip, GWL_EXSTYLE) as u32;
        for flag in [WS_EX_TOOLWINDOW, WS_EX_NOACTIVATE, WS_EX_LAYERED] {
            assert_ne!(styles & flag.0, 0);
        }
        assert_eq!(styles & WS_EX_APPWINDOW.0, 0);
        let created = a.tray.taskbar_created;
        APP.with(|cell| *cell.borrow_mut() = Some(a));
        SendMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        SendMessageW(hwnd, created, WPARAM(0), LPARAM(0));
        assert!(!IsWindowVisible(hwnd).as_bool());
        assert!(IsWindowVisible(strip).as_bool());
        for button in [WM_LBUTTONUP, WM_RBUTTONUP] {
            let x = layout.cell * layout.count as i32 - 8;
            SendMessageW(strip, button, WPARAM(0), LPARAM(x as isize));
            let mut msg = MSG::default();
            assert!(PeekMessageW(&mut msg, hwnd, QUOTA_EVENT, QUOTA_EVENT, PM_REMOVE).as_bool());
            assert_eq!(
                (msg.wParam.0, msg.lParam.0),
                (layout.count, button as isize)
            );
        }
        let mut a = APP.with(|cell| cell.borrow_mut().take().unwrap());
        a.quotas.sync(Vec::new());
        assert!(!IsWindowVisible(strip).as_bool());
        a.sync_quotas();
        assert!(IsWindowVisible(strip).as_bool());
        a.data.accounts[0].quota.as_mut().unwrap().weekly_percentage = 0;
        a.sync_quotas();
        assert_eq!(a.quotas.items[0].remaining, [Some(0), Some(0)]);
        a.act(("preferences", 0));
        a.act(("taskbarQuota", 0));
        a.act(("saveSettings", 0));
        assert!(!IsWindow(strip).as_bool());
        assert_eq!(a.tray.instances(), [1, 2, 3]);
        a.data.units[0].stopped();
        a.sync_quotas();
        assert_eq!(a.tray.instances(), [2, 3]);
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
        SetThreadDpiAwarenessContext(previous);
    }
}

#[test]
fn tray_rounding_does_not_discard_the_entire_gap() {
    let area = RECT {
        left: 2100,
        top: 2064,
        right: 3262,
        bottom: 2160,
    };
    let button = |left, right| RECT {
        left,
        right,
        ..area
    };
    let buttons = [
        button(3261, 3325),
        button(2277, 2365),
        button(2013, 2101),
        button(2101, 2189),
        button(2189, 2277),
    ];
    let free = space::free(area, &buttons).unwrap();
    assert_eq!(free, button(2365, 3261));
    let fit = Layout::fit(free, 192, 2).unwrap();
    assert_eq!(fit.count, 2);
    assert_eq!((fit.rect.left, fit.rect.right), (2861, 3253));
    assert!(buttons
        .iter()
        .all(|b| fit.rect.right <= b.left || fit.rect.left >= b.right));
    assert_eq!(fit.hit(195), Some(0));
    assert_eq!(fit.hit(196), Some(1));
}

#[test]
fn overlapping_and_unsorted_shell_buttons_leave_only_contiguous_space() {
    let area = RECT {
        left: 0,
        right: 500,
        top: 0,
        bottom: 48,
    };
    let span = |left, right| RECT {
        left,
        right,
        ..area
    };
    assert_eq!(space::free(area, &[]), None);
    assert_eq!(space::free(area, &[span(-40, 230), span(200, 530)]), None);
    assert_eq!(
        space::free(
            area,
            &[
                span(390, 499),
                span(170, 220),
                span(-30, 10),
                span(160, 219)
            ]
        ),
        Some(span(220, 390))
    );
    assert_eq!(
        space::free(
            area,
            &[
                span(200, 300),
                RECT {
                    top: 48,
                    bottom: 96,
                    ..area
                }
            ]
        ),
        Some(span(300, 500))
    );
    for dpi in [96, 120, 144, 192] {
        let free = space::free(area, &[span(-100, 1), span(499, 520)]).unwrap();
        let layout = Layout::fit(
            RECT {
                bottom: 48 * dpi as i32 / 96,
                ..free
            },
            dpi,
            6,
        )
        .unwrap();
        assert!(layout.rect.left > 1 && layout.rect.right < 499);
    }
}

#[test]
fn headless_tray_boundary_shows_two_native_slots_without_activation() {
    if std::env::var_os("CODEXDOCK_HEADLESS").is_none() {
        return;
    }
    use windows::Win32::UI::HiDpi::*;
    unsafe {
        // Use our own inactive desktop and an owned stand-in for the shell.
        if FindWindowW(w!("Shell_TrayWnd"), None).is_ok() {
            return;
        }
        let prev = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let shell = create().unwrap();
        let area = RECT {
            left: 2100,
            top: 2064,
            right: 3262,
            bottom: 2160,
        };
        let gap = space::free(
            area,
            &[
                RECT {
                    right: 2365,
                    ..area
                },
                RECT {
                    left: 3261,
                    right: 3325,
                    ..area
                },
            ],
        )
        .unwrap();
        let layout = Layout::fit(gap, 192, 2).unwrap();
        let mut bar = QuotaBar::default();
        bar.items = running().running_quotas()[..2].to_vec();
        bar.show(shell, layout).unwrap();
        assert!(IsWindowVisible(bar.hwnd).as_bool());
        assert_ne!(GetForegroundWindow(), bar.hwnd);
        assert_eq!(bounds(bar.hwnd), Some(layout.rect));
        assert_eq!(bar.number_at(0), Some(1));
        assert_eq!(bar.number_at(391), Some(2));

        // The real Explorer is absent here. Losing all space briefly must
        // not cause the notification area to flicker.
        let rows = bar.items.clone();
        bar.position();
        assert!(bar.layout.is_none() && bar.unavailable_since.is_some());
        assert_eq!(bar.tray_update(false), None);
        bar.unavailable_since = Some(Instant::now() - TRAY_DELAY);
        bar.position();
        assert_eq!(bar.tray_update(false), Some(rows.as_slice()));
        assert_eq!(bar.tray_update(false), None);
        bar.items[0].remaining = [Some(12), None];
        assert_eq!(
            bar.tray_update(true).unwrap()[0].remaining,
            [Some(12), None]
        );
        let one = Layout::fit(
            RECT {
                left: gap.right - 220,
                ..gap
            },
            192,
            2,
        )
        .unwrap();
        assert_eq!(one.count, 1);
        bar.show(shell, one).unwrap();
        assert_eq!(bar.tray_update(false), Some([].as_slice()));
        assert_eq!(bar.tray_update(false), None);
        assert!(bar.unavailable_since.is_none());
        assert_eq!(bar.number_at(0), Some(1));

        bar.position();
        bar.unavailable_since = Some(Instant::now() - TRAY_DELAY);
        assert_eq!(bar.tray_update(false).unwrap().len(), 2);
        bar.sync(Vec::new());
        assert_eq!(bar.tray_update(false), Some([].as_slice()));
        assert!(bar.unavailable_since.is_none());
        assert!(!IsWindowVisible(bar.hwnd).as_bool());
        drop(bar);
        DestroyWindow(shell).unwrap();
        SetThreadDpiAwarenessContext(prev);
    }
}
