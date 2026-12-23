use super::*;
pub(crate) mod review;
use crate::transfer::parse_backup;
use crate::{model::*, store::Store, upstream::quota_from_protocol};
use serde_json::json;

pub(crate) struct Sandbox(pub(crate) PathBuf);
impl Sandbox {
    pub(crate) fn new() -> Self {
        Self(std::env::temp_dir().join(new_id()))
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub(crate) fn fixture_cli(root: &std::path::Path) -> PathBuf {
    let exe = root.join("fixture.exe");
    assert!(std::process::Command::new("rustc")
        .args(["--edition=2021", "tests/fixtures/cli.rs", "-o"])
        .arg(&exe)
        .status()
        .unwrap()
        .success());
    exe
}
pub(crate) fn account(i: usize) -> Account {
    let mut a = Account::new(Contact {
        email: format!(
            "{}@example.com",
            [
                "lin.dev", "remy.lab", "mika.dev", "alex.lab", "nova.dev", "kai.lab", "noah.dev",
                "sage.dev", "iris.lab"
            ][i]
        ),
        plan: "Plus".into(),
        ..Default::default()
    })
    .unwrap();
    a.updated = now();
    a.access = Access::Verified;
    a.quota=Some(quota_from_protocol(&json!({"primary":{"usedPercent":([24,0,58,9,22,14,3,0,0][i]),"windowDurationMins":300,"resetsAt":now()+7300},"secondary":{"usedPercent":34,"windowDurationMins":10080,"resetsAt":now()+195000}})).unwrap());
    a
}
#[test]
fn skydive_is_optional_in_saved_accounts_and_cannot_trigger_recovery() {
    let original = serde_json::to_value(account(0)).unwrap();
    assert!(original.get("skydive").is_none());
    let mut loaded: Account = serde_json::from_value(original.clone()).unwrap();
    let rule = Rule {
        auto_resume: true,
        hourly: 15,
        weekly: 2,
        ..Default::default()
    };
    assert!(loaded.skydive.is_none() && loaded.eligible(&rule));
    loaded.skydive = Some(codexdock_core::skydive::Trial {
        remaining: 0.,
        exhausted: true,
        minutes: 0,
        reset_at: Some(now() + 60),
        will_reset: Some(true),
    });
    let mut saved = serde_json::to_value(&loaded).unwrap();
    let restored: Account = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(restored.skydive, loaded.skydive);
    assert!(restored.eligible(&rule) && !rule.should_switch(&restored));
    saved.as_object_mut().unwrap().remove("skydive");
    assert_eq!(saved, original);
}

#[test]
fn recovery_uses_valid_unrounded_windows_only() {
    let rule = Rule {
        auto_resume: true,
        hourly: 15,
        weekly: 2,
        ..Default::default()
    };
    let mut a = account(0);
    let check = |h: f64, w: f64| {
        quota_from_protocol(&json!({"primary":{"usedPercent":h,"windowDurationMins":300},"secondary":{"usedPercent":w,"windowDurationMins":10080}})).unwrap()
    };
    a.quota = Some(check(84.1, 97.1));
    assert!(a.eligible(&rule));
    assert!(!rule.should_switch(&a));
    let restored: Account = serde_json::from_value(serde_json::to_value(&a).unwrap()).unwrap();
    assert!(!rule.should_switch(&restored));
    a.quota = Some(check(85., 50.));
    assert!(rule.should_switch(&a));
    a.quota = Some(check(30., 98.));
    assert!(rule.should_switch(&a));
    let zero = Rule {
        hourly: 0,
        weekly: 0,
        ..rule.clone()
    };
    let mut b = account(1);
    a.quota = Some(check(30., 99.9));
    b.quota = Some(check(50., 99.4));
    assert!(a.eligible(&zero) && !zero.should_switch(&a));
    assert_eq!(
        crate::view::fit(&a, a.eligible(&zero)),
        crate::view::Fit::Ready
    );
    assert!(b.recommendation_order(&a).is_lt());
    let mut reset = check(30., 100.);
    reset.weekly_reset_time = Some(now() - 1);
    a.quota = Some(reset);
    assert!(
        !rule.should_switch(&a),
        "expired weekly zero must not create a false hourly zero"
    );
    for value in [
        json!({}),
        json!({"primary":{}}),
        json!({"primary":{"usedPercent":101}}),
        json!({"primary":{"usedPercent":-1}}),
        json!({"primary":{"usedPercent":"100"}}),
        json!({"primary":{"usedPercent":100,"resetsAt":"invalid"}}),
        json!({"primary":{"usedPercent":100,"windowDurationMins":300},"secondary":{"usedPercent":5,"windowDurationMins":300}}),
    ] {
        assert!(quota_from_protocol(&value).is_err());
    }
}

#[test]
fn old_quota_alerts_never_authorize_recovery_and_stale_windows_do_not_switch() {
    let mut rule: Rule = serde_json::from_value(json!({
        "enabled":true, "hourly":5, "weekly":10, "prompt":"原有提示词"
    }))
    .unwrap();
    let mut a = account(0);
    a.quota.as_mut().unwrap().weekly_percentage = 10;
    assert!(rule.hit(&a));
    assert_eq!(rule.prompt, "原有提示词");
    assert!(!rule.should_switch(&a) && !Rule::default().auto_resume);
    rule.auto_resume = true;
    assert!(rule.should_switch(&a));
    a.updated = now() - 601;
    assert!(!rule.should_switch(&a));
    a.updated = now();
    a.quota.as_mut().unwrap().weekly_reset_time = Some(now() - 10);
    assert!(!rule.should_switch(&a));
    a.quota.as_mut().unwrap().hourly_percentage = 5;
    assert!(rule.should_switch(&a));
    rule.prompt.clear();
    assert!(!rule.should_switch(&a));
}

#[test]
fn automatic_verification_respects_access_settings_and_backoff() {
    let mut m = Model::fresh();
    let mut a = account(0);
    let mut t = 10_000;
    assert_eq!(m.auto_refresh_group(&a), Some(RefreshGroup::Pool));
    assert!(!a.refresh_due(false, t));
    assert!(a.refresh_due(true, t));
    for (i, delay) in [60, 300, 900, 1800, 1800].into_iter().enumerate() {
        a.refresh_failed(t);
        assert_eq!(a.access, Access::Offline);
        assert_eq!(a.retry.unwrap().failures as usize, i + 1);
        t += delay;
        assert_eq!(a.retry.unwrap().at, t);
        assert_eq!(m.auto_refresh_group(&a), Some(RefreshGroup::Pool));
        assert!(!a.refresh_due(true, t - 1));
        assert!(a.refresh_due(false, t));
    }
    m.auto_verify.retry_failed = false;
    assert_eq!(m.auto_refresh_group(&a), None);
    a.access = Access::Imported;
    assert_eq!(m.auto_refresh_group(&a), Some(RefreshGroup::Pool));
    assert!(!a.refresh_due(false, t));
    assert!(a.refresh_due(true, t));
    m.auto_verify.verify_imported = false;
    assert_eq!(m.auto_refresh_group(&a), None);
    m.auto_verify = AutoVerify::default();
    for access in [Access::Pending, Access::Reauthorize] {
        a.access = access;
        assert_eq!(m.auto_refresh_group(&a), None);
    }
    m.refresh = 0;
    for access in [Access::Verified, Access::Offline, Access::Imported] {
        a.access = access;
        assert_eq!(m.auto_refresh_group(&a), None);
    }
}

#[test]
fn running_refresh_preserves_legacy_manual_mode_and_short_intervals() {
    for (old, running) in [(0, 0), (30, 30), (42, 42), (120, 60), (300, 60)] {
        let m: Model = serde_json::from_value(json!({"refresh": old})).unwrap();
        assert_eq!((m.refresh, m.running_interval()), (old, running));
    }
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let mut m = db.read().unwrap();
    assert_eq!((m.refresh, m.running_interval()), (120, 60));
    for (pool, running) in [(120, 30), (0, 60), (300, 0), (0, 0)] {
        m.refresh = pool;
        m.running_refresh = Some(running);
        db.save(&m).unwrap();
        let saved = db.read().unwrap();
        assert_eq!((saved.refresh, saved.running_interval()), (pool, running));
    }
}

#[test]
fn exclusive_binding_and_reopen() {
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let mut m = db.read().unwrap();
    m.accounts.push(account(0));
    m.assign(0, Some(0)).unwrap();
    m.units[0].stopped();
    assert!(m.assign(1, Some(0)).is_err());
    db.save(&m).unwrap();
    m.units[1].profile.bind_account_id = Some(m.accounts[0].id.clone());
    assert!(db.save(&m).is_err());
    drop(db);
    let mut m = Store::open(&t.0).unwrap().read().unwrap();
    assert_eq!(m.owner(0), Some(0));
    m.assign(0, None).unwrap();
    m.assign(1, Some(0)).unwrap();
}
#[test]
fn wake_requires_full_quota_and_no_future_reset() {
    let mut a = account(1);
    let future = now() + 3600;
    a.quota.as_mut().unwrap().hourly_reset_time = Some(future);
    assert_eq!(a.limit(false), Some((100, Some(future))));
    assert_eq!(a.wake_blocker(), Some(("5 小时重置时间未到", Some(future))));
    assert!(!a.can_wake());
    a.quota.as_mut().unwrap().weekly_percentage = 0;
    assert_eq!(
        a.wake_blocker(),
        Some(("周额度已用完", a.limit(true).unwrap().1))
    );
    // With the weekly window exhausted the 5-hour window is unusable too and
    // only comes back with the weekly reset.
    assert_eq!(a.limit(false), Some((0, a.limit(true).unwrap().1)));
    assert_eq!(crate::view::fit(&a, false), crate::view::Fit::Spent);
    a.contact.tags.push("降智".into());
    assert_eq!(a.wake_blocker(), Some(("已标记降智", None)));
    a.contact.tags.clear();
    a.quota.as_mut().unwrap().weekly_percentage = 37;
    assert_eq!(a.limit(false), Some((100, Some(future))));
    assert_eq!(crate::view::fit(&a, true), crate::view::Fit::Ready);
    assert_eq!(crate::view::fit(&a, false), crate::view::Fit::Manual);
    a.quota.as_mut().unwrap().hourly_reset_time = Some(now() - 1);
    assert!(a.can_wake());
    a.quota.as_mut().unwrap().hourly_reset_time = None;
    assert!(a.can_wake());
    a.allowed = Some(false);
    assert_eq!(a.wake_blocker(), Some(("普通请求不可用", None)));
    a.allowed = Some(true);
    a.quota.as_mut().unwrap().hourly_percentage = 99;
    assert_eq!(a.wake_blocker(), Some(("5 小时额度未满", None)));
    a.quota.as_mut().unwrap().hourly_percentage = 0;
    assert_eq!(a.wake_blocker(), Some(("5 小时额度已用完", None)));
    a.quota = None;
    assert!(!a.can_wake());
}
#[test]
fn blocked_candidates() {
    let mut m = Model::fresh();
    m.accounts = (0..6).map(account).collect();
    m.assign(0, Some(0)).unwrap();
    m.accounts[1].contact.tags.push("降智".into());
    m.accounts[2].access = Access::Offline;
    m.accounts[3].updated -= 800;
    m.accounts[4].allowed = Some(false);
    assert_eq!(m.available(0), vec![5]);
    m.accounts[5].quota.as_mut().unwrap().weekly_percentage = 10;
    assert!(m.available(0).is_empty());
}
#[test]
fn pending_and_legacy_backups() {
    let t = Sandbox::new();
    let mut m = Model::fresh();
    let pending = Account::new(account(1).contact).unwrap();
    let bytes = transfer::export(&[&pending, &pending], &t.0, false).unwrap();
    let raw = std::str::from_utf8(&bytes).unwrap();
    assert!(!raw.contains("uid") && !raw.contains("access"));
    assert_eq!(
        transfer::import(&mut m, parse_backup(raw).unwrap(), &t.0).unwrap(),
        (1, 0)
    );
    assert!(!m.accounts[0].active());
    assert_eq!(
        transfer::import(&mut m, parse_backup(raw).unwrap(), &t.0).unwrap(),
        (0, 0)
    );
    assert!(parse_backup(
        r#"{"version":1,"accounts":[{"email":"a@example.com","password":"fake"}]}"#
    )
    .is_err());
    let bad = Contact {
        email: "a@example.com----invalid".into(),
        ..Default::default()
    };
    assert!(m.import(vec![account(0).contact, bad]).is_err());
    assert_eq!(m.accounts.len(), 1);
}
#[test]
fn windows_profile_flag_once() {
    let args = upstream::build_codex_windows_profile_args(
        &[
            "--user-data-dir".into(),
            "old".into(),
            "--user-data-dir=x".into(),
        ],
        Some(std::path::Path::new("new")),
    );
    assert_eq!(args, vec!["--user-data-dir=new"]);
}
#[test]
fn store_history_and_deletion() {
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let mut m = db.read().unwrap();
    m.accounts.push(account(0));
    let id = m.accounts[0].id.clone();
    db.save(&m).unwrap();
    db.record(&id, "测试", "内容").unwrap();
    m.units.clear();
    db.save(&m).unwrap();
    db.record(&id, "提前唤醒", "唤醒回复").unwrap();
    assert_eq!(db.last(&id, false).unwrap().unwrap().2, "内容");
    assert_eq!(db.last(&id, true).unwrap().unwrap().2, "唤醒回复");
    assert!(db.tested_accounts().unwrap().contains(&id));
    m.accounts.clear();
    db.save(&m).unwrap();
    assert!(db.last(&id, false).unwrap().is_none());
    assert!(db.tested_accounts().unwrap().is_empty());
    assert!(db.read().unwrap().units.is_empty());
}
#[test]
fn native_window_and_controls() {
    use std::collections::HashSet;

    let t = Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = create_window().unwrap();
        taskbar::verify(hwnd);
        let mut a = app::App::open(
            hwnd,
            paint::Canvas::create(hwnd, 1280, 800).unwrap(),
            t.0.clone(),
        )
        .unwrap();
        let dc = CreateCompatibleDC(None);
        let mut data = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            dc,
            &BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: 1280,
                    biHeight: -800,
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
        a.canvas.bind_test_dc(dc, 1280, 800).unwrap();
        let snapshot = |a: &mut app::App, name: &str| {
            if name != "authorization" {
                a.draw().unwrap();
                if let Some(form) = &a.form {
                    form.print_review(dc, &a.canvas);
                }
            }
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(data.cast::<u8>(), 1280 * 800 * 4);
            assert!(pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|c| c[2] < 60 && c[0] > 160));
            if let Ok(path) = std::env::var("CODEXDOCK_TEST_IMAGES") {
                let output = PathBuf::from(path).join(format!("{name}.bgra"));
                if name == "authorization" {
                    let (w, h) = forms::AUTH_SIZE;
                    let panel: Vec<_> = pixels
                        .as_chunks::<{ 1280 * 4 }>()
                        .0
                        .iter()
                        .take(h as usize)
                        .flat_map(|row| row[..w as usize * 4].iter().copied())
                        .collect();
                    std::fs::write(output, panel).unwrap();
                } else {
                    std::fs::write(output, pixels).unwrap();
                }
            }
        };
        snapshot(&mut a, "empty");
        let initial_data = serde_json::to_vec(&a.data).unwrap();
        a.act(("tour", 0));
        for step in 0..6 {
            snapshot(&mut a, &format!("tour-{}", step + 1));
            assert_eq!(a.ui.tour, Some(step));
            assert!(!a.canvas.hits.iter().any(|(_, key)| key.0 == "nav"));
            if step == 5 {
                a.click_visible(("rail", 0));
                assert!(a.ui.collapsed && !t.0.join("sidebar-collapsed").exists());
                snapshot(&mut a, "tour-folded");
                a.click_visible(("rail", 0));
                assert!(!a.ui.collapsed);
                a.draw().unwrap();
            }
            assert_eq!(serde_json::to_vec(&a.data).unwrap(), initial_data);
            a.click_visible(("tour", step + 1));
        }
        assert!(a.ui.tour.is_none() && t.0.join("tour-complete").is_file());
        a.draw().unwrap();
        a.click_visible(("nav", app::workbench::SETTINGS));
        for j in [1, 2, 3, 0] {
            a.draw().unwrap();
            a.click_visible(("settingsTab", j));
            assert_eq!(a.ui.settings_tab, j);
            snapshot(&mut a, &format!("settings-{j}"));
            if j == 3 {
                assert!(a.canvas.hits.iter().any(|(_, k)| *k == ("openManual", 0)));
                assert!(a.canvas.hits.iter().any(|(_, k)| *k == ("releaseNotes", 0)));
                a.click_visible(("aboutCheck", 0));
                assert!(a.updater.status.contains("正在"));
                // This build uses the updater's offline no-update fixture.
                a.updater.reset();
            }
            if j == 0 || j == 2 {
                let key = if j == 0 {
                    "closeToTray"
                } else {
                    "sessionPrivacy"
                };
                for expected in [true, false] {
                    a.click_visible((key, 0));
                    a.draw().unwrap();
                    let loaded = app::workbench::Workbench::load(&t.0);
                    assert_eq!(
                        if j == 0 {
                            loaded.exit_on_close
                        } else {
                            loaded.session_hidden
                        },
                        expected
                    );
                }
            }
        }
        a.click_visible(("rail", 0));
        a.draw().unwrap();
        a.ui.search = "保留搜索".into();
        a.ui.filter = 3;
        a.click_visible(("tour", 0));
        assert!(!a.ui.collapsed);
        a.draw().unwrap();
        a.click_visible(("tour", 6));
        assert!(a.ui.collapsed && a.page == app::workbench::SETTINGS);
        assert_eq!(a.ui.search, "保留搜索");
        assert_eq!(a.ui.filter, 3);
        a.ui.search.clear();
        a.ui.filter = 0;
        a.draw().unwrap();
        a.click_visible(("rail", 0));
        a.draw().unwrap();
        a.click_visible(("desktopUpdates", 0));
        a.draw().unwrap();
        let auto = a.data.check_desktop_updates();
        a.click_visible(("desktopAuto", 0));
        assert_ne!(
            Store::open(&t.0)
                .unwrap()
                .read()
                .unwrap()
                .check_desktop_updates(),
            auto
        );
        a.click_visible(("desktopAuto", 0));
        assert_eq!(a.data.check_desktop_updates(), auto);
        a.click_visible(("back", 0));
        a.draw().unwrap();
        a.click_visible(("nav", 0));
        a.draw().unwrap();
        let right = paint::WIDTH + a.canvas.left;
        for (x, act) in [
            (43., "caption"),
            (101., "rail"),
            (300., "caption"),
            (right - 115., "minimize"),
            (right - 69., "maximize"),
            (right - 23., "close"),
        ] {
            assert_eq!(a.canvas.which(x, 20.).map(|v| v.0), Some(act));
        }
        for (i, x) in [370., 710., 1050.].into_iter().enumerate() {
            assert_eq!(a.canvas.which(x, 578.), Some(("pick", i)));
            assert_eq!(a.canvas.which(x, 213.), Some(("detail", i)));
        }
        a.click_visible(("rail", 0));
        snapshot(&mut a, "compact");
        assert!(a.ui.collapsed);
        assert_eq!(a.canvas.which(-40., 151.), Some(("nav", 0)));
        a.click_visible(("overviewList", 1));
        snapshot(&mut a, "compact-instance-list");
        for i in 0..3 {
            let y = 282. + i as f32 * 123.;
            assert_eq!(a.canvas.which(142., y), Some(("detail", i)));
            assert_eq!(a.canvas.which(1056., y), Some(("run", i)));
            assert_eq!(a.canvas.which(1131., y), Some(("options", i)));
        }
        a.click_visible(("overviewList", 0));
        a.draw().unwrap();
        a.click_visible(("rail", 0));
        a.draw().unwrap();
        assert!(GetClassLongPtrW(hwnd, GCLP_HICON) != 0);
        assert!(GetClassLongPtrW(hwnd, GCLP_HICONSM) != 0);
        let restart = ("restartUpdate", 0);
        assert_eq!(a.canvas.which(right - 217., 20.), Some(("caption", 0)));
        a.updater = update::Updater::with_test_update(&t.0);
        snapshot(&mut a, "update-ready");
        assert_eq!(a.canvas.which(right - 217., 20.), Some(restart));
        assert_eq!(a.canvas.which(right - 40., 767.), Some(("preferences", 1)));
        a.tasks.push("test".into(), codex::Job::Refresh);
        a.act(restart);
        assert!(!a.updater.restart);
        a.tasks = Default::default();
        a.act(restart);
        assert!(a.updater.restart);
        let mut msg = MSG::default();
        assert!(PeekMessageW(&mut msg, hwnd, WM_CLOSE, WM_CLOSE, PM_REMOVE).as_bool());
        a.updater.restart = false;
        a.act(("preferences", 1));
        let quota = ("taskbarQuota", 0);
        let sessions = ("taskbarSessions", 0);
        let retry = ("retryFailed", 0);
        let imported = ("verifyImported", 0);
        let tap = |a: &mut app::App, action| {
            a.draw().unwrap();
            a.click_visible(action)
        };
        assert!(a.form.is_none() && a.page == app::workbench::SETTINGS && a.ui.settings_tab == 1);
        assert!(!a.data.taskbar_quota && !a.data.taskbar_sessions && a.data.updates.automatic);
        assert!(a.data.auto_verify.retry_failed && a.data.auto_verify.verify_imported);
        tap(&mut a, ("rateMenu", 0));
        snapshot(&mut a, "running-interval-menu");
        tap(&mut a, ("setRate", 30));
        assert_eq!((a.data.refresh, a.data.running_interval()), (120, 30));
        tap(&mut a, ("rateMenu", 1));
        tap(&mut a, ("setRate", 300));
        assert_eq!((a.data.refresh, a.data.running_interval()), (300, 30));
        tap(&mut a, ("rateMenu", 1));
        tap(&mut a, ("setRate", 120));
        tap(&mut a, ("rateMenu", 0));
        tap(&mut a, ("setRate", 60));
        tap(&mut a, retry);
        tap(&mut a, ("settingsTab", 0));
        tap(&mut a, sessions);
        assert!(a.data.taskbar_quota && a.data.taskbar_sessions);
        snapshot(&mut a, "taskbar-quota-enabled");
        tap(&mut a, ("saveSettings", 0));
        let saved = Store::open(&t.0).unwrap().read().unwrap();
        assert!(saved.taskbar_quota && saved.updates.automatic && a.updater.ready());
        assert!(saved.monitor_sessions() && saved.needs_desktop_link(0));
        assert!(!saved.rule(0).auto_resume && !saved.rule(0).multi);
        assert!(!saved.auto_verify.retry_failed && saved.auto_verify.verify_imported);
        tap(&mut a, ("settingsTab", 1));
        tap(&mut a, imported);
        tap(&mut a, ("settingsTab", 3));
        snapshot(&mut a, "update-settings-ready");
        assert!(a.canvas.hits.iter().any(|(_, k)| *k == restart));
        tap(&mut a, ("autoUpdate", 0));
        a.act(restart);
        assert!(!a.updater.ready() && !a.updater.restart);
        assert!(!PeekMessageW(&mut msg, hwnd, WM_CLOSE, WM_CLOSE, PM_REMOVE).as_bool());
        assert!(!a.data.updates.automatic && a.data.taskbar_quota);
        assert!(!a.data.auto_verify.retry_failed && !a.data.auto_verify.verify_imported);
        tap(&mut a, ("autoUpdate", 0));
        tap(&mut a, ("installOnExit", 0));
        assert!(!a.data.updates.install_on_exit);
        snapshot(&mut a, "update-settings");
        for key in ["aboutCheck", "releaseNotes"] {
            assert!(a.canvas.hits.iter().any(|(_, k)| k.0 == key));
        }
        assert!(!a.canvas.hits.iter().any(|(_, k)| k.0 == "updateFile"));
        tap(&mut a, ("settingsTab", 2));
        a.draw().unwrap();
        assert!(a.canvas.hits.iter().any(|(_, k)| k.0 == "exportLog"));
        tap(&mut a, ("settingsTab", 0));
        tap(&mut a, quota);
        tap(&mut a, ("settingsTab", 1));
        tap(&mut a, retry);
        tap(&mut a, imported);
        tap(&mut a, ("rateMenu", 0));
        tap(&mut a, ("interval", 0));
        assert_eq!(a.form.as_ref().unwrap().values().unwrap(), ["120", "60"]);
        snapshot(&mut a, "custom-intervals");
        let pool = FindWindowExW(hwnd, None, w!("Edit"), None).unwrap();
        let running = FindWindowExW(hwnd, pool, w!("Edit"), None).unwrap();
        SetWindowTextW(pool, w!("86401")).unwrap();
        a.act(("submit", 0));
        assert!(a.form.as_ref().unwrap().error.contains("账号池"));
        SetWindowTextW(pool, w!("180")).unwrap();
        SetWindowTextW(running, w!("29")).unwrap();
        a.act(("submit", 0));
        assert!(a.form.as_ref().unwrap().error.contains("运行中"));
        assert_eq!((a.data.refresh, a.data.running_interval()), (120, 60));
        SetWindowTextW(running, w!("30")).unwrap();
        a.act(("submit", 0));
        let saved = Store::open(&t.0).unwrap().read().unwrap();
        assert!(!saved.taskbar_quota && saved.updates.automatic);
        assert!(!saved.taskbar_sessions && !saved.needs_desktop_link(0));
        assert_eq!((saved.refresh, saved.running_interval()), (180, 30));
        assert!(!saved.updates.install_on_exit);
        a.act(("addSheet", 0));
        snapshot(&mut a, "add");
        a.dismiss();
        a.act(("importSheet", 0));
        snapshot(&mut a, "files");
        a.dismiss();
        let import_files =
            |a: &mut crate::app::App, paths: &[std::path::PathBuf]| -> anyhow::Result<()> {
                a.act(("importSheet", 0));
                if let Err(e) = a.inspector.load_sources(paths) {
                    a.dismiss();
                    return Err(e);
                }
                assert!(!a.inspector.update_existing);
                a.act(("updateExisting", 0));
                a.act(("reviewImport", 0));
                assert!(a.inspector.page == crate::app::inspector::Page::CheckImport);
                a.act(("applyImport", 0));
                Ok(())
            };
        let fixture = t.0.join("fixture.json");
        let raw = r#"[{"email":"First@example.com","tags":["B","A"],"group_name":"demo","account_structure":"personal"},{"email":"Second@example.com","account_note":"note"}]"#;
        std::fs::write(&fixture, raw).unwrap();
        let files = std::slice::from_ref(&fixture);
        import_files(&mut a, files).unwrap();
        assert!(a.form.is_none() && a.popup.is_none() && a.idle() && a.operations.is_empty());
        assert_eq!(a.page, 1);
        assert_eq!(a.data.accounts.len(), 2);
        assert!(!t.0.join("profiles").exists());
        assert_eq!(std::fs::read_to_string(&fixture).unwrap(), raw);
        let stored = Store::open(&t.0).unwrap().read().unwrap();
        let first = &stored.accounts[0].contact;
        assert_eq!(first.email, "First@example.com");
        assert_eq!(first.tags, ["B", "A"]);
        assert_eq!(first.structure, "personal");
        assert_eq!(first.group, "demo");
        import_files(&mut a, files).unwrap();
        assert_eq!(a.data.accounts.len(), 2);
        std::fs::write(
            &fixture,
            r#"[{"email":"first@example.com","account_name":"Updated name","tags":["A","B"]}]"#,
        )
        .unwrap();
        import_files(&mut a, files).unwrap();
        assert_eq!(a.data.accounts[0].contact.alias, "Updated name");
        assert_eq!(a.data.accounts[0].contact.tags, ["A", "B"]);
        assert_eq!(a.data.accounts[0].id, stored.accounts[0].id);
        std::fs::write(&fixture, r#"[{"email":"other@example.com"},{}]"#).unwrap();
        assert!(import_files(&mut a, files).is_err());
        assert_eq!(a.data.accounts.len(), 2);
        assert!(a.idle() && a.operations.is_empty());
        std::fs::write(&fixture,r#"[{"type":"codex","email":"third@example.com","id_token":"demo","access_token":"fake","account_id":"workspace","refresh_token":"fixture"}]"#).unwrap();
        import_files(&mut a, files).unwrap();
        assert_eq!(a.data.accounts[2].access, Access::Imported);
        assert!(a.form.is_none() && a.popup.is_none() && a.idle() && a.operations.is_empty());
        assert!(!t.0.join("profiles").exists());
        snapshot(&mut a, "imported");
        a.act(("exportSheet", 0));
        assert!(!a.inspector.complete_export);
        assert_eq!(a.inspector.export, [true, false, false]);
        a.act(("fullExport", 0));
        assert!(a.inspector.complete_export);
        snapshot(&mut a, "backup");
        a.act(("includeField", 1));
        assert!(!a.inspector.complete_export);
        assert_eq!(a.inspector.export, [true, false, true]);
        a.dismiss();
        a.act(("nav", 0));
        a.act(("pick", 0));
        snapshot(&mut a, "import-switch");
        assert!(a
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("candidate", 2)));
        a.dismiss();
        a.act(("importSheet", 0));
        a.act(("importMode", 1));
        a.act(("pickSource", 0));
        assert!(a.form.is_some());
        snapshot(&mut a, "text");
        let input = FindWindowExW(hwnd, None, w!("Edit"), None).unwrap();
        SetWindowTextW(
            input,
            w!("alpha@example.com\r\nbeta@example.com----private"),
        )
        .unwrap();
        a.act(("submit", 0));
        assert_eq!(a.data.accounts.len(), 3);
        assert!(a
            .form
            .as_ref()
            .is_some_and(|form| form.error.contains("第 2 行") && !form.error.contains("private")));
        SetWindowTextW(
            input,
            w!("alpha@example.com\r\nbeta@example.com----pass@#----EXAMPLE2345"),
        )
        .unwrap();
        a.act(("submit", 0));
        assert!(a.form.is_none());
        assert_eq!(a.data.accounts.len(), 3);
        a.act(("reviewImport", 0));
        a.act(("applyImport", 0));
        let saved = Store::open(&t.0).unwrap().read().unwrap();
        assert_eq!(saved.accounts.len(), 5);
        assert!(saved.accounts[4].portable.is_some());
        assert!(saved.accounts.iter().all(|a| !a.active()));
        let another = t.0.join("另一份 导出.json");
        let invalid = t.0.join("bad.json");
        std::fs::write(&another, r#"{"email":"fourth@example.com"}"#).unwrap();
        std::fs::write(&invalid, "invalid-json").unwrap();
        import_files(&mut a, &[fixture, another, invalid]).unwrap();
        assert_eq!(a.form.as_ref().unwrap().key.0, "view");
        assert!(a.form.as_ref().unwrap().values().unwrap()[0].contains("bad.json"));
        assert_eq!(a.data.accounts.len(), 6);
        assert!(!t.0.join("profiles").exists());
        assert_eq!(Store::open(&t.0).unwrap().read().unwrap().accounts.len(), 6);
        a.dismiss();
        a.act(("nav", 0));
        a.data.accounts = (0..9).map(account).collect();
        for i in 0..3 {
            a.data.assign(i, Some(i)).unwrap()
        }
        a.data.accounts[4].access = Access::Pending;
        a.data.accounts[5].contact.tags.push("降智".into());
        a.data.accounts[2].cards = Some(2);
        a.data.accounts[7].quota.as_mut().unwrap().hourly_reset_time = None;
        let today = chrono::Local::now().date_naive();
        for (i, a) in a.data.accounts.iter_mut().enumerate() {
            for j in 0..7 {
                a.daily.insert(
                    (today - chrono::Duration::days(j)).to_string(),
                    [7600, 6800, 3300, 7400, 5200, 4300, 5500][j as usize] * (i as u64 + 1),
                );
            }
        }
        a.verify_proxies(snapshot);
        a.verify_skydive(snapshot);
        snapshot(&mut a, "work");
        a.act(("options", 0));
        snapshot(&mut a, "instance-options");
        a.click_visible(("release", 0));
        snapshot(&mut a, "instance-release");
        a.act(("back", 0));
        a.act(("unitTools", 0));
        a.draw().unwrap();
        a.click_visible(("forceRestart", 0));
        snapshot(&mut a, "instance-force-restart");
        a.act(("back", 0));
        a.data.units[0].profile.last_pid = Some(12345);
        a.data.units[1].profile.last_pid = Some(12346);
        a.data.units[0].birth = 100;
        a.data.units[1].birth = 100;
        a.desktop = desktop::Versions::fixture();
        a.data.units[1].background = true;
        snapshot(&mut a, "active-controls");
        a.click_visible(("nav", app::workbench::SETTINGS));
        a.draw().unwrap();
        let updates = ("desktopUpdates", 0);
        assert_eq!(
            a.canvas.hits.iter().filter(|(_, k)| *k == updates).count(),
            1
        );
        a.click_visible(updates);
        snapshot(&mut a, "desktop-updates");
        for key in ["checkDesktop", "desktopStore", "desktopAuto"] {
            assert!(a.canvas.hits.iter().any(|(_, k)| *k == (key, 0)));
        }
        assert!(!a
            .canvas
            .hits
            .iter()
            .any(|(_, k)| k.0 == "stop" || k.0 == "restartUpdate"));
        a.click_visible(("back", 0));
        a.desktop = Default::default();
        a.draw().unwrap();
        a.click_visible(("nav", 0));
        for index in [0, 1] {
            a.draw().unwrap();
            assert!(a.canvas.hits.iter().any(|(_, k)| *k == ("focus", index)));
            a.click_visible(("options", index));
            a.draw().unwrap();
            for key in ["restart", "stop"] {
                assert!(a.canvas.hits.iter().any(|(_, k)| *k == (key, index)));
            }
            a.dismiss();
        }
        for key in ["restart", "stop"] {
            a.act((key, 1));
            assert_eq!(a.form.as_ref().unwrap().key, (key, 1));
            a.dismiss();
        }
        a.data.units[0].stopped();
        a.data.units[1].stopped();
        let accounts = a.data.accounts.clone();
        a.data.accounts[0].refresh_failed(now());
        a.data.accounts[0].refresh_failed(now() - 28);
        a.data.accounts[1].access = Access::Imported;
        a.data.accounts[2].access = Access::Reauthorize;
        snapshot(&mut a, "verification-workspace");
        a.act(("nav", 1));
        a.act(("layout", 0));
        snapshot(&mut a, "verification-cards");
        assert!(a.canvas.hits.iter().any(|(_, k)| *k == ("refreshOne", 0)));
        a.act(("layout", 1));
        snapshot(&mut a, "verification-list");
        a.act(("layout", 0));
        a.act(("nav", 0));
        a.data.accounts = accounts.clone();
        a.data.accounts[6].quota.as_mut().unwrap().weekly_percentage = 0;
        a.data.accounts[8].quota.as_mut().unwrap().hourly_percentage = 30;
        a.act(("pick", 1));
        snapshot(&mut a, "switch");
        // The best account under the rule is preselected, so a single click
        // confirms it; the exhausted account is listed but never recommended.
        assert!(a
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("choose", 100007)));
        assert!(a
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("candidate", 6)));
        a.act(("candidate", 8));
        a.draw().unwrap();
        assert!(a
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("choose", 100008)));
        a.dismiss();
        a.data.accounts = accounts;
        a.verify_library_filters(snapshot);
        for i in 1..6 {
            a.act(("nav", i));
            if i == 4 {
                a.act(("flag", 0));
                assert!(a.data.accounts[0].low_quality_at.is_some());
                assert!(a.data.accounts[5].low_quality_at.is_none());
            }
            snapshot(&mut a, &format!("page{i}"));
            if i == 4 {
                assert!(a.selected.is_empty());
                // Include both a bound account and a legacy mark without a date.
                a.click_visible(("selectFlagged", 0));
                assert_eq!(a.selected, HashSet::from([0, 5]));
                a.click_visible(("selectUnflagged", 0));
                assert_eq!(a.selected, HashSet::from([1, 2, 3, 6, 7, 8]));
                snapshot(&mut a, "test-unflagged");
                a.click_visible(("send", 0));
                let form = a.form.as_ref().unwrap();
                assert_eq!(form.values().unwrap(), [DEFAULT_TEST_PROMPT]);
                assert_eq!(form.test_accounts.len(), 6);
                a.dismiss();
                a.act(("flag", 0));
                a.draw().unwrap();
                a.click_visible(("selectFlagged", 0));
                assert_eq!(a.selected, HashSet::from([5]));
                a.click_visible(("all", 0));
                assert_eq!(a.selected.len(), 8);
                a.click_visible(("all", 0));
                assert!(a.selected.is_empty());
            }
            if i == 2 {
                a.verify_rules(snapshot);
            } else if i == 3 || i == 4 {
                assert!(a
                    .canvas
                    .hits
                    .iter()
                    .any(|(_, action)| action.0 == "history"));
                a.act(("history", 0));
                if i == 3 {
                    assert_eq!(a.form.as_ref().unwrap().key.0, "view");
                } else {
                    assert!(matches!(a.popup, Some(app::Popup::TestHistory)));
                    snapshot(&mut a, "history-empty");
                }
                a.dismiss();
                a.act((if i == 3 { "all" } else { "reserve" }, 0));
                if i == 3 {
                    assert_eq!(a.selected.iter().copied().collect::<Vec<_>>(), [7]);
                    snapshot(&mut a, "wake-selected");
                    assert!(a.canvas.hits.iter().any(|(_, key)| *key == ("send", 0)));
                } else {
                    assert_eq!(a.selected.len(), 5);
                }
                a.act(("send", 0));
                assert_eq!(a.form.as_ref().unwrap().key.0, "send");
                if i == 3 {
                    assert_eq!(a.form.as_ref().unwrap().values().unwrap(), ["ciallo"]);
                    // A refresh while the dialog is open must never silently
                    // change the set of recipients that the user confirmed.
                    a.data.accounts[7].quota.as_mut().unwrap().hourly_reset_time = Some(now() + 60);
                    a.draw().unwrap();
                    a.act(("submit", 0));
                    assert!(!a.form.as_ref().unwrap().error.is_empty() && a.idle());
                    a.dismiss();
                    snapshot(&mut a, "wake-blocked");
                    assert!(a.selected.is_empty());
                    assert!(!a
                        .canvas
                        .hits
                        .iter()
                        .any(|(_, (key, _))| { matches!(*key, "all" | "send" | "select") }));
                    a.data.accounts[7].quota.as_mut().unwrap().hourly_reset_time = None;
                }
                a.dismiss();
                assert!(a.idle());
            } else if i == 5 {
                assert!(a
                    .canvas
                    .hits
                    .iter()
                    .any(|(_, action)| action.0 == "usageDetail"));
                a.act(("usageDetail", 0));
                assert_eq!(a.form.as_ref().unwrap().key.0, "view");
                a.dismiss();
            }
        }
        a.act(("nav", 1));
        a.act(("layout", 1));
        snapshot(&mut a, "list");
        a.act(("layout", 0));
        a.act(("all", 0));
        assert_eq!(a.selected.len(), 9);
        a.draw().unwrap();
        a.scroll_by(10000.);
        assert!(a.scroll > 0.);
        snapshot(&mut a, "library-scrolled");
        for key in ["editBatch", "libraryTest", "history", "unselect"] {
            let (r, act) = a.canvas.hits.iter().find(|(_, a)| a.0 == key).unwrap();
            assert_eq!(a.canvas.which(r.0 + r.2 / 2., r.1 + r.3 / 2.), Some(*act));
        }
        a.scroll_by(-10000.);
        a.act(("remove", 0));
        a.act(("submit", 0));
        assert_eq!(a.data.accounts.len(), 3);
        a.act(("credit", 2));
        a.act(("submit", 0));
        assert_eq!(a.form.as_ref().unwrap().key.0, "redeem");
        assert!(a.idle());
        a.dismiss();
        a.verify_parallel_tasks(snapshot);
        a.act(("nav", 0));
        let old_home = a.data.accounts[1].home(&t.0);
        std::fs::create_dir_all(old_home.join("desktop")).unwrap();
        a.act(("unitTools", 0));
        a.draw().unwrap();
        assert!(a.canvas.hits.iter().any(|(_, k)| *k == ("recover", 0)));
        a.act(("recover", 0));
        snapshot(&mut a, "recover");
        assert_eq!(a.old_profiles.len(), 1);
        a.act(("chooseRestore", 0));
        assert_eq!(a.form.as_ref().unwrap().key, ("queueRestore", 0));
        a.act(("submit", 0));
        let saved = Store::open(&t.0).unwrap().read().unwrap();
        assert_eq!(
            saved.units[0].restore_from.unwrap().to_string(),
            saved.accounts[1].id
        );
        assert_ne!(saved.units[0].home(&t.0), old_home);
        a.act(("cancelRestore", 0));
        assert!(Store::open(&t.0).unwrap().read().unwrap().units[0]
            .restore_from
            .is_none());
        a.act(("unitSheet", 0));
        a.act(("applyUnit", 0));
        assert!(a.form.is_none());
        // Exercise real non-client layout and command dispatch on the hidden test HWND.
        SetWindowPos(hwnd, None, 60, 60, 1120, 768, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
        // Windows caps a resizable HWND on small displays (including hosted CI).
        // The fixture above renders at design size, but hit tests use client pixels.
        let (width, height) = size(hwnd).unwrap();
        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem() as f32 / 96.;
        assert!(
            (940..=(1280. * dpi) as u32).contains(&width)
                && (615..=(800. * dpi) as u32).contains(&height)
        );
        snapshot(&mut a, "frame");
        a.canvas = paint::Canvas::create(hwnd, width, height).unwrap();
        a.draw().unwrap();
        let scale = a.canvas.scale;
        let left = a.canvas.left;
        let client = |x: i32, y: i32| {
            (
                ((x as f32 + left) * scale).round() as i32,
                (y as f32 * scale).round() as i32,
            )
        };
        APP.with(|cell| *cell.borrow_mut() = Some(a));
        let screen = |x: i32, y: i32| {
            let (x, y) = client(x, y);
            let mut p = POINT { x, y };
            assert!(ClientToScreen(hwnd, &mut p).as_bool());
            LPARAM(((p.y as isize) << 16) | (p.x as u16 as isize))
        };
        let edge = left.round() as i32;
        let right = paint::WIDTH as i32 + edge;
        for (x, y, part) in [
            (30 - edge, 25, HTCAPTION),
            (420, 32, HTCAPTION),
            (181 - edge, 22, HTCLIENT),
            (right - 69, 29, HTMAXBUTTON),
            (right - 115, 29, HTCLIENT),
            (right - 23, 29, HTCLIENT),
            (2 - edge, 2, HTTOPLEFT),
        ] {
            let actual = SendMessageW(hwnd, WM_NCHITTEST, WPARAM(0), screen(x, y));
            assert_eq!(actual.0 as u32, part, "point {x}, {y}");
        }
        for (x, cmd) in [
            (right - 115, SC_MINIMIZE),
            (right - 69, SC_MAXIMIZE),
            (right - 23, SC_CLOSE),
        ] {
            let (px, py) = client(x, 29);
            let lp = LPARAM(((py as isize) << 16) | px as isize);
            if cmd == SC_MAXIMIZE {
                SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTMAXBUTTON as usize),
                    screen(x, 29),
                );
            } else {
                SendMessageW(hwnd, WM_LBUTTONDOWN, WPARAM(1), lp);
            }
            SendMessageW(hwnd, WM_LBUTTONUP, WPARAM(0), lp);
            let mut msg = MSG::default();
            assert!(
                PeekMessageW(&mut msg, hwnd, WM_SYSCOMMAND, WM_SYSCOMMAND, PM_REMOVE).as_bool()
            );
            assert_eq!(msg.wParam.0 as u32, cmd);
        }
        APP.with(|cell| *cell.borrow_mut() = None);
        SelectObject(dc, previous);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(dc);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

#[test]
fn upgrade_keeps_prior_bindings_and_runs() {
    use rusqlite::{params, Connection};
    let t = Sandbox::new();
    std::fs::create_dir_all(&t.0).unwrap();
    let old = Connection::open(t.0.join("codexdock.sqlite3")).unwrap();
    old.execute_batch("PRAGMA foreign_keys=ON;
        CREATE TABLE settings (name TEXT PRIMARY KEY, data TEXT NOT NULL);
        CREATE TABLE accounts (id TEXT PRIMARY KEY, email TEXT COLLATE NOCASE UNIQUE NOT NULL, uid TEXT UNIQUE, data TEXT NOT NULL);
        CREATE TABLE units (id TEXT PRIMARY KEY, num INTEGER UNIQUE NOT NULL, account_id TEXT UNIQUE REFERENCES accounts(id) ON DELETE RESTRICT, data TEXT NOT NULL);
        CREATE TABLE runs (id INTEGER PRIMARY KEY, account_id TEXT, label TEXT NOT NULL, at INTEGER, result TEXT NOT NULL, FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE);").unwrap();
    let a = account(0);
    let mut data = json!(a);
    data.as_object_mut().unwrap().remove("workspace");
    let mut unit = Unit::new(2, "旧实例".into(), None);
    unit.profile.user_data_dir = unit.profile.id.clone();
    unit.profile.bind_account_id = Some(a.id.clone());
    old.execute(
        "INSERT INTO settings VALUES('prefs',?)",
        [r#"{"refresh":42}"#],
    )
    .unwrap();
    old.execute(
        "INSERT INTO accounts VALUES(?,?,NULL,?)",
        params![a.id, a.contact.email, data.to_string()],
    )
    .unwrap();
    old.execute(
        "INSERT INTO units VALUES(?,2,?,?)",
        params![unit.profile.id, a.id, json!(unit).to_string()],
    )
    .unwrap();
    old.execute("INSERT INTO runs VALUES(1,?,'test',1,'ok')", [&a.id])
        .unwrap();
    drop(old);
    let mut db = Store::open(&t.0).unwrap();
    let mut m = db.read().unwrap();
    assert_eq!(m.refresh, 42);
    assert_eq!(m.running_interval(), 42);
    assert!(m.auto_verify.retry_failed && m.auto_verify.verify_imported);
    assert!(!m.taskbar_quota);
    assert!(!m.taskbar_sessions);
    assert_eq!(m.owner(0), Some(0));
    assert_eq!(m.accounts[0].id, a.id);
    assert_eq!(m.units[0].profile.name, "旧实例");
    assert_eq!(m.units[0].home(&t.0), a.home(&t.0));
    db.save(&m).unwrap();
    drop(db);
    let mut db = Store::open(&t.0).unwrap();
    assert_eq!(db.last(&a.id, false).unwrap().unwrap().2, "ok");
    let history = db.test_history().unwrap();
    assert_eq!(history.len(), 1);
    assert!(history[0].prompt.is_none());
    let archived = db.load_test(&history[0]).unwrap();
    assert_eq!(archived.rows[0].text(), "ok");
    assert_eq!(archived.account_index(&m, 1), Some(0));
    m.assign(0, None).unwrap();
    m.accounts.clear();
    db.save(&m).unwrap();
    assert!(db.last(&a.id, false).unwrap().is_none());
}
