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
        a.act(("interval", 0));
        a.act(("taskbarSessions", 0));
        a.act(("submit", 0));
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
                    let geo = geometry(layout, i, work, 64, all);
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
                    assert!(r.top >= bar.bottom || r.bottom <= bar.top);
                }
            }
        }
    }
    assert_eq!(
        [0, 1, 2, 3, 4, 11, 12, 120].map(draw::mark_count),
        [0, 1, 2, 3, 2, 2, 1, 1]
    );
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
        for dpi in [96, 192] {
            let size = SIZE {
                cx: 3 * CELL * dpi / 96,
                cy: 40 * dpi / 96,
            };
            draw::paint(dc, size, dpi as u32, &entries, Some(1), &monitor).unwrap();
            snapshot(&format!("strip-{dpi}"));
        }
        c.bind_test_dc(dc, 1120, 768).unwrap();
        c.left = 0.;
        c.scale = 1.;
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
            );
            c.height = geo.height as f32;
            View {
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
            }
            .draw(&mut c)
            .unwrap();
            snapshot(if all { "all" } else { "unit" });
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
