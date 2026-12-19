use super::*;

const FEED_SAMPLE: &str = r#"{"schemaVersion":1,"packageIdentity":"OpenAI.Codex","storeProductId":"9PLM9XGG6VKS","buildVersion":"26.1215.5372.0","releaseVersion":"26.1215.41732"}"#;
const OLD: Build = Build([26, 1215, 4371, 0]);
const NEW: Build = Build([26, 1215, 5372, 0]);

impl Versions {
    pub(crate) fn fixture() -> Self {
        let mut v = Self::default();
        v.local.installed = Some(OLD);
        v.latest = Some(NEW);
        for pid in [12345, 12346] {
            v.local
                .clients
                .insert((pid, 100), Some(Running::Store(OLD)));
        }
        v
    }
}

#[test]
fn disabled_or_recent_checks_stay_offline_and_a_failure_leaves_local_versions_visible() {
    let m = Model::default();
    let mut v = Versions::fixture();
    v.scanned = Some(Instant::now());
    assert!(!v.tick(&m, false));
    assert!(v.checked.is_none());
    v.checked = Some(Instant::now());
    assert!(!v.tick(&m, true));
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    v.check = Some(thread::spawn(move || {
        rx.recv().unwrap();
        anyhow::bail!("连接失败")
    }));
    assert!(v.check().is_err());
    assert!(v.checking());
    assert_eq!(v.state(&m), State::Checking);
    tx.send(()).unwrap();
    while !v.check.as_ref().unwrap().is_finished() {
        thread::yield_now();
    }
    assert!(v.tick(&m, false));
    assert_eq!(v.state(&m), State::Unknown);
    assert_eq!(v.latest_label(), "连接失败");
    assert_eq!(v.installed_label(), OLD.to_string());
    assert!(!v.checking());
}

#[test]
fn only_the_expected_product_and_store_build_are_comparable() {
    assert_eq!(parse_feed(FEED_SAMPLE.as_bytes()).unwrap(), NEW);
    for (before, after) in [
        ("OpenAI.Codex", "OpenAI.Other"),
        ("9PLM9XGG6VKS", "0000"),
        ("Version\":1", "Version\":2"),
        ("26.1215.5372.0", "26.1215.41732"),
        ("buildVersion", "other"),
    ] {
        assert!(parse_feed(FEED_SAMPLE.replace(before, after).as_bytes()).is_err());
    }
}

#[test]
fn one_shared_check_has_distinct_live_staged_and_registered_versions() {
    let mut m = Model::default();
    for (n, pid) in [(1, 111), (2, 222), (3, 333)] {
        let mut u = Unit::new(n, format!("实例{n}"), None);
        u.profile.last_pid = Some(pid);
        u.birth = 77;
        m.units.push(u);
    }
    let mut v = Versions::default();
    v.local.clients.insert((111, 77), Some(Running::Store(OLD)));
    v.local.clients.insert((222, 77), Some(Running::Store(NEW)));
    v.local
        .clients
        .insert((333, 77), Some(Running::File(Build([1, 0, 0, 0]))));
    v.local.installed = Some(OLD);
    v.latest = Some(NEW);
    assert_eq!(v.state(&m), State::Available);
    assert!(v.skydive_hint(&m));
    v.local.staged = Some(NEW);
    assert_eq!(v.state(&m), State::Staged);
    v.local.installed = Some(NEW);
    assert_eq!(v.state(&m), State::Restart);
    assert!(v.behind(&m.units[0]));
    assert!(!v.behind(&m.units[1]) && !v.behind(&m.units[2]));
    assert!(v.client_label(&m.units[0]).contains("4371"));
    assert!(v.client_label(&m.units[1]).contains("5372"));
    m.units[0].birth += 1;
    assert_eq!(v.running(&m.units[0]), None);
    assert_eq!(v.state(&m), State::Current);
    assert!(!v.skydive_hint(&m));
    m.units[0].birth = 77;
    m.units[0].process_issue = Some("待确认");
    assert_eq!(v.running(&m.units[0]), None);
    m.units[0].process_issue = None;
    m.units[0].profile.launch_mode = InstanceLaunchMode::Cli;
    assert_eq!(v.running(&m.units[0]), None);
    m.units[0].stopped();
    assert_eq!(v.state(&m), State::Current);
    v.latest = None;
    assert_eq!(v.state(&m), State::Unknown);
    assert!(v.client_label(&m.units[1]).contains("5372"));
}

#[test]
#[ignore = "queries OpenAI's public Store metadata only"]
fn official_desktop_feed() {
    let mut v = Versions::default();
    let model = Model::default();
    v.check().unwrap();
    let start = Instant::now();
    while v.checking() || v.scan.is_some() {
        assert!(start.elapsed() < Duration::from_secs(20));
        v.tick(&model, false);
        thread::sleep(Duration::from_millis(25));
    }
    assert!(v.latest.is_some(), "{}", v.latest_label());
    eprintln!(
        "registered={} published={} state={:?}",
        v.installed_label(),
        v.latest_label(),
        v.state(&model)
    );
}
