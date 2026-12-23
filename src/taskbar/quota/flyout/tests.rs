use super::*;
use crate::model::now as timestamp;
use crate::{launch::threads::Status, model::Model, tests::account};
use uuid::Uuid;
use windows::Win32::{Foundation::SIZE, System::Com::*};

// Run through the normal UI launch path and the real private transport.
// Only the external Desktop and CLI are replaced with the offline fixture.
#[test]
fn monitor_only_launch_hover_and_click() {
    use crate::{app::App, tests, APP};
    use rusqlite::{params, Connection};
    use serde_json::json;
    use std::{fs, process::Command, thread};
    let temp = tests::Sandbox::new();
    if std::env::var_os("CODEXDOCK_FIXTURE_TASKBAR").is_none() {
        fs::create_dir_all(&temp.0).unwrap();
        let cli = tests::fixture_cli(&temp.0);
        let desktop = temp.0.join("ChatGPT.exe");
        fs::copy(&cli, &desktop).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .env("CODEXDOCK_CLI", cli)
            .env("CODEXDOCK_DESKTOP", desktop)
            .env("CODEXDOCK_FIXTURE_TASKBAR", "1")
            .args([
                "--exact",
                "taskbar::quota::flyout::tests::monitor_only_launch_hover_and_click",
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{} {}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        return;
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let mut a = App::open(
            hwnd,
            Canvas::create(hwnd, 1120, 768).unwrap(),
            temp.0.clone(),
        )
        .unwrap();
        a.data.updates.automatic = false;
        a.data.accounts.push(account(0));
        a.data.assign(0, Some(0)).unwrap();
        let home = a.data.units[0].home(&temp.0);
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("mock-email"), &a.data.accounts[0].contact.email).unwrap();
        fs::write(
            home.join("auth.json"),
            r#"{"tokens":{"access_token":"test.e30.test0"}}"#,
        )
        .unwrap();
        fs::write(home.join("mock-launch"), "").unwrap();
        let db = Connection::open(home.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT,archived INTEGER,cwd TEXT,rollout_path TEXT,source TEXT,originator TEXT,thread_source TEXT,attached_thread_parent_id TEXT,agent_nickname TEXT,agent_role TEXT,model_provider TEXT,approval_mode TEXT,sandbox_policy TEXT,model TEXT,title TEXT,updated_at INTEGER)").unwrap();
        let ids = [Uuid::new_v4(), Uuid::new_v4()];
        let mut content = String::new();
        for (i, id) in ids.iter().enumerate() {
            let dir = temp.0.join("project");
            let turn = Uuid::new_v4();
            let state = json!({"id":id,"active":true,"waiting":i==1,"local":true,"cwd":dir,
                "turn":turn,"state":"inProgress"});
            db.execute("INSERT INTO threads VALUES(?,0,?,'','vscode','Codex Desktop','user',NULL,NULL,NULL,'openai','on-request','{}','test',?,?)",
                params![id.to_string(),dir.to_str(),format!("会话 {i}"),timestamp()+5]).unwrap();
            content += &format!("{id}|{turn}|{turn}|{state}|{state}\n");
        }
        fs::write(home.join("mock-cdp"), content).unwrap();
        a.act(("preferences", 0));
        a.draw().unwrap();
        a.click_visible(("taskbarSessions", 0));
        a.act(("nav", 0));
        assert!(a.data.monitor_sessions() && !a.data.rule(0).auto_resume);
        a.act(("run", 0));
        let start = Instant::now();
        loop {
            a.tick();
            if a.quotas
                .monitor
                .slots
                .get(&1)
                .is_some_and(|s| s.feed.rows().len() == 2)
            {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "{} {:?}",
                a.notice,
                a.quotas.monitor.slots.get(&1).map(|s| &s.feed)
            );
            thread::sleep(Duration::from_millis(20));
        }
        let bar = &mut a.quotas;
        let layout = Layout::fit(
            RECT {
                left: 50,
                top: 700,
                right: 650,
                bottom: 748,
            },
            96,
            1,
        )
        .unwrap();
        let t = Instant::now();
        bar.flyout.hover.update(Some(1), false, t);
        bar.flyout
            .update(layout, 0, &bar.items[0], &bar.monitor, true, t + OPEN)
            .unwrap();
        let popup = bar.flyout.hwnd;
        assert_ne!(GetForegroundWindow(), popup);
        assert!(IsWindowVisible(popup).as_bool());
        assert_eq!(bar.flyout.targets[0].thread, ids[1]);
        APP.with(|cell| *cell.borrow_mut() = Some(a));
        for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            SendMessageW(popup, msg, WPARAM(0), LPARAM(82 + (88 << 16)));
        }
        let mut a = APP.with(|cell| cell.borrow_mut().take().unwrap());
        assert!(!IsWindowVisible(popup).as_bool());
        let clicked = Instant::now();
        let expected = ids[1].to_string();
        while fs::read_to_string(home.join("opened-thread")).ok().as_ref() != Some(&expected) {
            a.tick();
            assert!(clicked.elapsed() < Duration::from_secs(5), "{}", a.notice);
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!temp.0.join("recovery").exists());
        assert!(!home.join("submitted-0").exists() && !home.join("submitted-1").exists());
        assert!(a.data.units[0].last_recovery.is_none());
        crate::launch::close_instance(&a.data.units[0], &temp.0, true).unwrap();
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

#[test]
fn delayed_hover_holds_across_gap_and_resets_on_another_instance() {
    let mut h = Hover::default();
    let t = Instant::now();
    h.update(Some(1), false, t);
    assert!(!h.ready(t));
    h.update(None, false, t + OPEN / 2);
    assert!(h.number.is_none());
    h.update(Some(2), false, t);
    h.update(Some(2), false, t + OPEN);
    assert!(h.ready(t + OPEN));
    h.update(None, false, t + OPEN + GRACE / 2);
    assert_eq!(h.number, Some(2));
    h.update(None, true, t + OPEN + GRACE);
    assert_eq!(h.number, Some(2));
    h.update(None, false, t + OPEN + GRACE * 2);
    assert!(h.number.is_none());
}

#[test]
fn popup_fits_high_dpi_top_and_bottom_taskbars_and_negative_coordinates() {
    for dpi in [96, 120, 144, 192] {
        for y in [0, 960] {
            let height = 48 * dpi as i32 / 96;
            let bar = RECT {
                left: -1550,
                right: -30,
                top: y,
                bottom: y + height,
            };
            assert!(Layout::fit(
                RECT {
                    bottom: y + 31 * dpi as i32 / 96,
                    ..bar
                },
                dpi,
                12
            )
            .is_none());
            let layout = Layout::fit(bar, dpi, 12).unwrap();
            let work = RECT {
                left: -1600,
                right: 0,
                top: if y == 0 { height } else { 0 },
                bottom: if y == 0 { 960 + height } else { 960 },
            };
            for i in [0, layout.count - 1] {
                for all in [true, false] {
                    let geo = geometry(layout, i, work, 64, all, 0);
                    let r = geo.rect;
                    assert!(r.top >= work.top && r.bottom <= work.bottom);
                    assert!(r.left >= work.left && r.right <= work.right);
                    assert!((1..=4).contains(&geo.limit));
                    let menu = position(layout, i, work, 264, 284);
                    assert!(
                        menu.left >= work.left
                            && menu.right <= work.right
                            && menu.top >= work.top
                            && menu.bottom <= work.bottom
                    );
                    let gap = if y == 0 {
                        r.top - bar.bottom
                    } else {
                        bar.top - r.bottom
                    };
                    assert_eq!(gap, 12 * dpi as i32 / 96);
                    assert_eq!(r.right - r.left, 396 * dpi as i32 / 96);
                }
            }
        }
    }
    assert_eq!(
        [0, 1, 2, 3, 4, 11, 12, 120].map(draw::mark_count),
        [0, 1, 2, 3, 2, 2, 1, 1]
    );
}

#[test]
fn short_final_page_releases_unused_rows_and_keeps_bottom_navigation_still() {
    let bar = RECT {
        left: 0,
        top: 752,
        right: 1280,
        bottom: 800,
    };
    let work = RECT {
        left: 0,
        top: 0,
        right: 1280,
        bottom: 752,
    };
    let layout = Layout::fit(bar, 96, 3).unwrap();
    let first = geometry(layout, 0, work, 5, true, 0);
    let last = geometry(layout, 0, work, 5, true, 1);
    assert_eq!(first.limit, 4);
    assert_eq!(first.height - last.height, 3 * first.pitch);
    assert_eq!(last.rect.bottom, first.rect.bottom);
    assert_eq!(last.rect.bottom, 740);
    assert_eq!(
        geometry(layout, 0, work, 5, true, usize::MAX).rect,
        last.rect
    );
    assert_eq!(geometry(layout, 0, work, 0, false, 1).height, 200);
}

fn sample() -> (Monitor, Vec<Entry>) {
    let mut m = Model::fresh();
    let mut monitor = Monitor::default();
    for (i, sessions) in [
        vec![
            (Status::Running, "适配设置页深色模式"),
            (Status::Running, "修复侧栏滚动位置"),
        ],
        vec![
            (Status::Waiting, "确认订单退款规则"),
            (Status::Running, "补充鉴权接口测试"),
            (Status::Done, "更新接口变更说明"),
        ],
        vec![(Status::Failed, "登录流程回归测试")],
    ]
    .into_iter()
    .enumerate()
    {
        m.accounts.push(account(i));
        m.assign(i, Some(i)).unwrap();
        let u = &mut m.units[i];
        u.profile.last_pid = Some(500 + i as u32);
        let rows = sessions
            .into_iter()
            .enumerate()
            .map(|(j, (status, title))| Thread {
                id: Uuid::new_v4(),
                turn: Some(Uuid::new_v4()),
                title: title.into(),
                directory: Default::default(),
                project: ["order-api", "auth-service", "api-docs"][j].into(),
                status,
                updated: timestamp() - 120,
            })
            .collect();
        monitor.slots.insert(u.number, Slot::sample(u, rows));
    }
    (monitor, m.running_quotas())
}

#[test]
fn renders_to_native_strip_and_maps_rows_to_original_thread_even_in_all_view() {
    let (monitor, entries) = sample();
    let slot = &monitor.slots[&2];
    let expected = slot.feed.rows()[0].id;
    let layout = Layout::fit(
        RECT {
            left: 0,
            top: 960,
            right: 1430,
            bottom: 1020,
        },
        120,
        3,
    )
    .unwrap();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = create_popup(false).unwrap();
        let mut c = Canvas::create(hwnd, 1120, 768).unwrap();
        let dc = CreateCompatibleDC(None);
        let mut data = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            dc,
            &BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: 1120,
                    biHeight: -768,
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
        let snapshot = |name: &str| {
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(data.cast::<u8>(), 1120 * 768 * 4);
            if let Some(path) = std::env::var_os("CODEXDOCK_TEST_IMAGES") {
                std::fs::write(
                    std::path::PathBuf::from(path).join(format!("session-{name}.bgra")),
                    pixels,
                )
                .unwrap();
            }
        };
        for dpi in [96, 120, 144, 192] {
            let size = SIZE {
                cx: 3 * ((CELL * dpi + 48) / 96),
                cy: 40 * dpi / 96,
            };
            for (light, theme) in [(true, ""), (false, "-dark")] {
                draw::paint(dc, size, dpi as u32, &entries, Some(1), &monitor, light).unwrap();
                snapshot(&format!("strip-{dpi}{theme}"));
            }
        }
        for (light, theme) in [(true, ""), (false, "-dark")] {
            for (name, watch) in [("idle", &monitor), ("quota", &Monitor::default())] {
                draw::paint(
                    dc,
                    SIZE { cx: 196, cy: 40 },
                    96,
                    &entries[..2],
                    None,
                    watch,
                    light,
                )
                .unwrap();
                snapshot(&format!("strip-96-{name}{theme}"));
            }
        }
        // A reversed bitmap flips both the number and the two quota arcs.
        // Inspect the HICON after Windows draws it into the actual output DC.
        for side in [16, 20, 24, 32] {
            let image = crate::tray::icon(2, [Some(100), Some(0)], side).unwrap();
            DrawIconEx(dc, 0, 0, image, side, side, 0, None, DI_NORMAL).unwrap();
            DestroyIcon(image).unwrap();
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(data.cast::<u32>(), 1120 * 768);
            let w = side as usize;
            let pixel = |x: usize, y: usize| pixels[y * 1120 + x] & 0xffffff;
            assert_eq!(pixel(w / 2, 0), crate::paint::TONES[1]);
            assert_eq!(pixel(w / 2, w - 1), 0xb9c6d6);
            for start in [0, w / 2] {
                let strokes = (w / 4..3 * w / 4)
                    .map(|y| {
                        (start + 1..start + w / 2 - 1)
                            .filter(|&x| pixel(x, y) >> 16 > 200 && (pixel(x, y) >> 8) & 255 > 200)
                            .count()
                    })
                    .sum::<usize>();
                assert!(strokes > w / 3, "missing digit at {side}px");
            }
        }
        c.bind_test_dc(dc, 1120, 768).unwrap();
        c.left = 0.;
        c.scale = 1.;
        for (light, theme) in [(true, ""), (false, "-dark")] {
            use crate::tray::cards::Face;
            let tip = |number, name: &str, a, b| {
                Face::Tip(Entry {
                    number,
                    name: name.into(),
                    remaining: [Some(a), Some(b)],
                })
            };
            for (name, face) in [
                ("trayCard", Face::Menu),
                ("trayEmpty", Face::Empty),
                ("trayTip", tip(1, "前端开发", 76, 64)),
                ("trayTip1", tip(2, "接口服务", 8, 48)),
            ] {
                face.paint(&mut c, None, light).unwrap();
                if name == "trayCard" {
                    assert_eq!(c.which(75., 143.), Some(("trayAction", crate::tray::EXIT)));
                }
                if name == "trayEmpty" {
                    assert_eq!(c.which(275., 99.), Some(("trayAction", crate::tray::OPEN)));
                }
                snapshot(&format!("{name}{theme}"));
            }
            let icon = HICON(
                LoadImageW(
                    GetModuleHandleW(None).unwrap(),
                    windows::core::PCWSTR(std::ptr::without_provenance(1)),
                    IMAGE_ICON,
                    20,
                    20,
                    LR_SHARED,
                )
                .unwrap()
                .0,
            );
            for mini in [false, true] {
                c.start();
                c.fill(
                    Rect(0., 0., 130., 48.),
                    if light { 0xe4ecf6 } else { 0x202734 },
                    0.,
                );
                c.finish().unwrap();
                if mini {
                    for (i, e) in entries.iter().take(2).enumerate() {
                        let image = crate::tray::icon(e.number, e.remaining, 20).unwrap();
                        DrawIconEx(dc, 5 + i as i32 * 30, 14, image, 20, 20, 0, None, DI_NORMAL)
                            .unwrap();
                        DestroyIcon(image).unwrap();
                    }
                } else {
                    DrawIconEx(dc, 5, 14, icon, 20, 20, 0, None, DI_NORMAL).unwrap();
                }
                snapshot(&format!(
                    "{}{theme}",
                    if mini { "trayMini" } else { "trayIdle" }
                ));
            }
        }
        let (mut other, mut state) = sample();
        state[0].remaining = [None, None];
        state[1].remaining = [Some(0), Some(7)];
        state[2].remaining = [Some(100), Some(100)];
        for (name, feed) in [
            ("stale", Feed::Disconnected),
            ("loading", Feed::Checking),
            ("waiting", Feed::Checking),
            ("unavailable", Feed::Unavailable),
            ("idle", Feed::Ready(vec![])),
        ] {
            other.slots.get_mut(&1).unwrap().feed = feed;
            state[0].remaining = if matches!(name, "waiting" | "stale") {
                [None, None]
            } else {
                [Some(76), Some(64)]
            };
            if matches!(name, "waiting" | "stale") {
                state[0].name = "接口服务".into();
                state[0].number = 2;
            } else {
                state[0].name = "前端开发".into();
                state[0].number = 1;
            }
            c.height = if name == "waiting" { 178. } else { 200. };
            let view = View {
                entry: &state[0],
                slot: &other.slots[&1],
                visible: &[],
                all: false,
                mask: false,
                instances: 3,
                connected: 2,
                total: 0,
                page: 0,
                pages: 1,
                start: 0,
                pitch: 59.,
            };
            for (light, theme) in [(true, ""), (false, "-dark")] {
                view.draw_theme(&mut c, light).unwrap();
                snapshot(&format!("{name}{theme}"));
                if name == "waiting" {
                    assert_eq!(c.which(284., 144.), Some(("refreshQuota", 0)));
                    assert_eq!(c.which(170., 144.), Some(("recent", 0)));
                }
                if name == "stale" {
                    assert_eq!(c.which(279., 155.), Some(("restartUnit", 0)));
                    draw::paint(
                        dc,
                        SIZE { cx: 294, cy: 40 },
                        96,
                        &state,
                        None,
                        &other,
                        light,
                    )
                    .unwrap();
                    snapshot(&format!("strip-96-missing{theme}"));
                }
            }
        }
        let model = crate::view::workspace::tutorial_sample(3);
        let mut pair = sample().0;
        pair.slots.remove(&3);
        let mut cells = entries[..2].to_owned();
        for (i, e) in cells.iter_mut().enumerate() {
            e.name = model.units[i].profile.name.clone();
            e.remaining = if i == 0 {
                [Some(76), Some(64)]
            } else {
                [Some(8), Some(48)]
            };
            let slot = pair.slots.get_mut(&e.number).unwrap();
            if let Feed::Ready(rows) = &mut slot.feed {
                if i == 1 {
                    rows.retain(|t| t.status == Status::Done);
                } else {
                    rows[0].status = Status::Waiting;
                    rows[0].title = "检查接口兼容性".into();
                    rows[0].project = "order-service".into();
                    rows[1].title = "修复购物车数量更新".into();
                    rows[1].project = "web-client".into();
                    for (status, title, project, elapsed) in [
                        (Status::Unknown, "修正日报汇总", "daily-report", 150),
                        (Status::Done, "核对退款逻辑", "order-service", 181),
                    ] {
                        let mut t = rows[0].clone();
                        t.id = Uuid::new_v4();
                        t.title = title.into();
                        t.status = status;
                        t.project = project.into();
                        t.updated = timestamp() - elapsed;
                        rows.push(t);
                    }
                }
            }
        }
        for (light, theme) in [(true, ""), (false, "-dark")] {
            for i in 0..2 {
                c.height = 284.;
                super::super::context::paint_menu(&mut c, &model, i, None, light).unwrap();
                snapshot(&format!("menu{i}{theme}"));
                draw::paint(
                    dc,
                    SIZE { cx: CELL, cy: 40 },
                    96,
                    &cells[i..=i],
                    None,
                    &pair,
                    light,
                )
                .unwrap();
                snapshot(&format!("tight{i}{theme}"));
            }
            for (tag, mon) in [("active", &pair), ("quota", &Monitor::default())] {
                draw::paint(
                    dc,
                    SIZE {
                        cx: 2 * CELL,
                        cy: 40,
                    },
                    96,
                    &cells,
                    None,
                    mon,
                    light,
                )
                .unwrap();
                snapshot(&format!("pair-{tag}{theme}"));
            }
            for (name, i, all, page) in [
                ("main", 0, false, 0),
                ("other", 1, false, 0),
                ("both", 0, true, 0),
                ("next", 0, true, 1),
            ] {
                let slot = &pair.slots[&cells[i].number];
                let rows = rows_for(&pair, slot, all);
                let geo = geometry(
                    layout,
                    i,
                    RECT {
                        left: 0,
                        top: 0,
                        right: 1600,
                        bottom: 960,
                    },
                    rows.len(),
                    all,
                    page,
                );
                c.height = geo.height as f32;
                let start = geo.limit * page;
                let view = View {
                    entry: &cells[i],
                    slot,
                    visible: &rows[start..rows.len().min(start + geo.limit)],
                    all,
                    mask: false,
                    instances: 2,
                    connected: 2,
                    total: rows.len(),
                    page,
                    pages: rows.len().div_ceil(geo.limit),
                    start,
                    pitch: geo.pitch as f32,
                };
                for mask in [false, true] {
                    View { mask, ..view }.draw_theme(&mut c, light).unwrap();
                    snapshot(&format!(
                        "{name}-{}{}{theme}",
                        if mask { "private" } else { "open" },
                        geo.height
                    ));
                }
            }
        }
        let mut f = Flyout::default();
        for all in [false, true] {
            let rows = rows_for(&monitor, slot, all);
            assert_eq!(rows[0].1.id, expected);
            assert_eq!(rows.len(), if all { 6 } else { 3 });
            let geo = geometry(
                layout,
                1,
                RECT {
                    left: 0,
                    top: 0,
                    right: 1600,
                    bottom: 960,
                },
                rows.len(),
                all,
                0,
            );
            c.height = geo.height as f32;
            let view = View {
                entry: &entries[1],
                slot,
                visible: &rows[..rows.len().min(geo.limit)],
                all,
                mask: false,
                instances: 3,
                connected: 3,
                total: rows.len(),
                page: 0,
                pages: rows.len().div_ceil(geo.limit),
                start: 0,
                pitch: geo.pitch as f32,
            };
            for (light, theme) in [(true, ""), (false, "-dark")] {
                let name = if all { "all" } else { "unit" };
                view.draw_theme(&mut c, light).unwrap();
                snapshot(&format!("{name}{theme}"));
                let hidden = View { mask: true, ..view };
                hidden.draw_theme(&mut c, light).unwrap();
                snapshot(&format!("{name}-privacy{theme}"));
            }
            assert_eq!(c.which(328., 28.), Some(("scope", 0)));
            assert_eq!(c.which(340., c.height - 17.), Some(("privacy", 0)));
            assert_eq!(c.which(68., 99.), Some(("open", 0)));
            f.targets = rows
                .iter()
                .map(|(s, t)| Target {
                    source: s.source.clone(),
                    thread: t.id,
                })
                .collect();
        }
        f.canvas = Some(c);
        let first = f.at(LPARAM(68 + (99 << 16))).unwrap();
        let second = f.at(LPARAM(68 + (157 << 16))).unwrap();
        let Click::Open(ref target) = second else {
            panic!()
        };
        assert_eq!(target.source.number, 3);
        assert_eq!(target.thread, monitor.slots[&3].feed.rows()[0].id);
        let target = f.activate(first).unwrap();
        assert_eq!(target.thread, expected);
        assert_eq!(target.source.number, 2);
        assert!(f.targets.is_empty());
        drop(f);
        let _ = SelectObject(dc, previous);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

#[test]
#[ignore = "shows fixture quota strip and flyouts in Explorer's verified free area"]
fn review_explorer_strip() {
    use crate::tests::review::capture;
    use windows::Win32::{System::Com::*, UI::HiDpi::*};
    unsafe {
        let prev = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        // Keep the fixture thread responsive while timing full Explorer rotations.
        let pump = |ms| {
            let until = Instant::now() + Duration::from_millis(ms);
            let mut msg = MSG::default();
            while Instant::now() < until {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let (monitor, mut entries) = sample();
        entries[1].remaining = [Some(8), Some(48)];
        entries[2].remaining = [None, None];
        let mut bar = QuotaBar::default();
        bar.monitor = monitor;
        bar.sync(entries[..1].to_vec());
        let layout = bar.layout.expect("No free taskbar area");
        assert_eq!(layout.count, 1);
        capture(bar.hwnd, "strip-single");
        bar.sync(entries.clone());
        let layout = bar.layout.unwrap();
        eprintln!(
            "Explorer: {} slots, {} DPI, {} monitors, light={}",
            layout.count,
            layout.dpi,
            GetSystemMetrics(SM_CMONITORS),
            draw::light_theme()
        );
        eprintln!("Actual strip {:?}", layout.rect);
        capture(bar.hwnd, "strip-multi");
        let slot = 1.min(layout.count - 1);
        let start = Instant::now();
        let pt = POINT {
            x: layout.rect.left + slot as i32 * layout.cell + 20,
            y: layout.rect.top + 20,
        };
        while start.elapsed() < PAGE_TIME + Duration::from_millis(200) {
            let (shell, current) = taskbar(entries.len()).unwrap();
            assert_eq!(current, layout);
            // Feed the test slot through the production hover path without moving the user's mouse.
            bar.show_at(shell, layout, pt, Some(slot)).unwrap();
            assert_eq!(bar.first, 0);
            assert_eq!(bar.hover, Some(slot));
            pump(110);
        }
        assert!(IsWindowVisible(bar.flyout.hwnd).as_bool());
        eprintln!("Hovered slot held for {:?}", start.elapsed());
        capture(bar.hwnd, "strip-hover");
        let now = Instant::now();
        bar.flyout
            .hover
            .update(Some(entries[slot].number), false, now);
        for (key, click) in [
            ("unit", None),
            ("all", Some(Click::Scope)),
            ("all-private", Some(Click::Privacy)),
            ("unmasked", Some(Click::Privacy)),
            ("next", Some(Click::Next)),
            ("private", Some(Click::Privacy)),
            ("return", Some(Click::Scope)),
        ] {
            if let Some(click) = click {
                bar.flyout.activate(click);
            }
            bar.flyout
                .update(layout, slot, &entries[slot], &bar.monitor, true, now + OPEN)
                .unwrap();
            assert!(IsWindowVisible(bar.flyout.hwnd).as_bool());
            capture(bar.flyout.hwnd, key);
            assert_eq!(taskbar(entries.len()).unwrap().1, layout);
        }
        assert!(bar.flyout.mask && !bar.flyout.all && bar.flyout.page == 0);
        bar.flyout.close();
        let mut data = Model::fresh();
        data.accounts.push(account(slot));
        data.units[slot].profile.last_pid = None;
        data.assign(slot, Some(0)).unwrap();
        data.units[slot].profile.last_pid = Some(500 + slot as u32);
        bar.menu(&data, slot).unwrap();
        pump(180);
        capture(bar.context.hwnd, "menu");
        if layout.count < entries.len() {
            // The popup owns input even when the pointer has left the strip.
            bar.hover = None;
            let start = Instant::now();
            while start.elapsed() < PAGE_TIME + Duration::from_millis(150) {
                bar.position();
                assert_eq!(bar.first, 0);
                assert_eq!(bar.layout, Some(layout));
                pump(120);
            }
            bar.context.close();
            let start = Instant::now();
            while bar.first == 0 {
                bar.position();
                assert_eq!(bar.layout, Some(layout));
                assert!(start.elapsed() < PAGE_TIME + Duration::from_secs(2));
                pump(100);
            }
            assert!(start.elapsed() >= PAGE_TIME - Duration::from_millis(180));
            assert_eq!(bar.number_at(15), Some(entries[bar.first].number));
            eprintln!("First rotation after menu dismissal: {:?}", start.elapsed());
            capture(bar.hwnd, "strip-rotate");
            if layout.count == 1 {
                bar.first = 2;
                bar.redraw();
                capture(bar.hwnd, "strip-missing");
                bar.monitor.slots.get_mut(&3).unwrap().feed = Feed::Checking;
                let start = Instant::now();
                while start.elapsed() < Duration::from_millis(620) {
                    let (shell, current) = taskbar(entries.len()).unwrap();
                    assert_eq!(current, layout);
                    bar.show_at(shell, current, pt, Some(0)).unwrap();
                    pump(80);
                }
                assert!(bar
                    .flyout
                    .canvas
                    .as_ref()
                    .is_some_and(|c| c.which(288., 141.) == Some(("refreshQuota", 0))));
                capture(bar.flyout.hwnd, "waiting");
                bar.flyout.close();
                bar.first = 1;
                bar.redraw();
                data.accounts.push(account(1));
                data.assign(1, Some(1)).unwrap();
                data.units[1].profile.last_pid = Some(501);
                bar.menu(&data, 1).unwrap();
                pump(180);
                capture(bar.context.hwnd, "menu2");
                bar.context.close();
            }
        }
        bar.context.close();
        bar.sync(Vec::new());
        assert!(!IsWindowVisible(bar.hwnd).as_bool());
        drop(bar);
        CoUninitialize();
        SetThreadDpiAwarenessContext(prev);
    }
}
