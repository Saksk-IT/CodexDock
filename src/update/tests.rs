use super::*;
use crate::{store::Store, tests::Sandbox};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

fn fixture(dir: &Path, version: &str) -> (String, Manifest, Vec<u8>) {
    fs::create_dir_all(dir).unwrap();
    let signing = SigningKey::from_bytes(&[11; 32]);
    let data = b"MZ-Test payload".to_vec();
    let mut m = Manifest {
        target: manifest::TARGET.into(),
        version: version.into(),
        size: data.len() as u64,
        sha256: format!("{:x}", Sha256::digest(&data)),
        signature: String::new(),
    };
    m.signature = STANDARD.encode(signing.sign(m.message().as_bytes()).to_bytes());
    fs::write(dir.join(m.file_name()), &data).unwrap();
    fs::write(dir.join("latest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    (STANDARD.encode(signing.verifying_key().as_bytes()), m, data)
}

impl Updater {
    pub(crate) fn with_test_update(root: &Path) -> Self {
        let dir = root.join("test-releases");
        let mut next = Version::parse(VERSION).unwrap();
        next.patch += 1;
        let (key, _, _) = fixture(&dir, &next.to_string());
        let (tx, rx) = mpsc::channel();
        tx.send(check(Feed::Folder(dir), &key, VERSION)).unwrap();
        let mut updater = Self {
            job: Some(rx),
            ..Self::default()
        };
        assert_eq!(updater.tick(root, &Settings::default()), Some(true));
        assert!(updater.ready());
        updater
    }
}

#[test]
fn accepts_only_signed_increasing_versions_and_keeps_backup() {
    let t = Sandbox::new();
    let dir = t.0.join("releases");
    let (key, _, data) = fixture(&dir, "0.10.0");
    let probe = |v| check(Feed::parse(&t.0, "").unwrap(), &key, v);
    for current in ["0.11.0", "0.10.0"] {
        assert!(
            matches!(probe(current).unwrap(), Check::NoUpdate(v) if v == Version::new(0, 10, 0))
        );
    }
    let Check::Available(release) = probe("0.9.0").unwrap() else {
        panic!("expected an upgrade");
    };
    let exe = t.0.join("CodexDock.exe");
    fs::write(&exe, b"previous").unwrap();
    assert!(install(&exe, &release, &key, "0.10.0").is_err());
    let published = dir.join(format!("{}-0.9.0.exe", manifest::TARGET));
    fs::write(&published, b"published").unwrap();
    assert!(install(&published, &release, &key, "0.9.0").is_err());
    assert_eq!(fs::read(&published).unwrap(), b"published");
    let old = install(&exe, &release, &key, "0.9.0").unwrap();
    assert_eq!(fs::read(old).unwrap(), b"previous");
    assert_eq!(fs::read(&exe).unwrap(), data);
}

#[test]
#[ignore = "set CODEXDOCK_TEST_FROM_VERSION to an earlier version in the local release folder"]
fn local_release_upgrades_a_copy_and_keeps_the_original() {
    let from = std::env::var("CODEXDOCK_TEST_FROM_VERSION").unwrap();
    let version = Version::parse(&from).unwrap();
    let root = crate::root().unwrap();
    let source = std::env::var("CODEXDOCK_TEST_UPDATE_SOURCE").unwrap_or_default();
    let feed = || Feed::parse(&root, &source).unwrap();
    let Check::Available(release) = check(feed(), KEY, &from).unwrap() else {
        panic!("the selected update source has no upgrade for v{version}");
    };
    assert_eq!(release.manifest.version, VERSION);
    let file = format!("{}-{version}.exe", manifest::TARGET);
    let prior = Feed::parse(&root, "")
        .unwrap()
        .read(&file, manifest::MAX_EXE)
        .unwrap();
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.0).unwrap();
    let exe = sandbox.0.join("CodexDock.exe");
    fs::write(&exe, &prior).unwrap();
    let backup = install(&exe, &release, KEY, &from).unwrap();
    assert_eq!(fs::read(backup).unwrap(), prior);
    release
        .manifest
        .verify_exe(&fs::read(exe).unwrap())
        .unwrap();
    let settings = Settings {
        source,
        automatic: true,
    };
    let mut updater = Updater::default();
    assert_eq!(updater.tick(&root, &settings), Some(false));
    let start = Instant::now();
    while updater.tick(&root, &settings).is_none() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        updater.status,
        format!("更新源版本 v{VERSION}，没有更高版本")
    );
    assert!(!updater.ready());
    assert_eq!(updater.tick(&root, &settings), None);
}

#[test]
fn rejects_wrong_signature_corruption_and_dangerous_sources() {
    let t = Sandbox::new();
    let (key, mut m, mut bytes) = fixture(&t.0, "1.0.0");
    let probe = |k| check(Feed::Folder(t.0.clone()), k, "0.3.0");
    assert!(probe(KEY).is_err());
    bytes[3] ^= 1;
    fs::write(t.0.join(m.file_name()), &bytes).unwrap();
    assert!(probe(&key).is_err());
    m.version = "2.0.0".into();
    assert!(m.verify(&key).is_err());
    m.version = "../payload".into();
    assert!(m.verify(&key).is_err());
    fs::write(t.0.join("latest.json"), vec![0; 16 * 1024 + 1]).unwrap();
    assert!(probe(&key).is_err());
    for src in [
        "http://example.com",
        "relative/path",
        r"\\.\pipe\name",
        "https://user:pwd@host",
        "https://host/a?token=x",
    ] {
        assert!(validate_source(&t.0, src).is_err());
    }
    for src in [
        r"\\server\share\更新",
        r#""\\server\share\更新\latest.json""#,
        r"\\server\share\更新\LATEST.JSON",
    ] {
        assert!(matches!(Feed::parse(&t.0, src).unwrap(), Feed::Folder(dir)
            if dir == Path::new(r"\\server\share\更新")));
    }
    for src in [
        r"C:\local path\latest.json",
        "https://example.org/desktop/latest.json",
    ] {
        assert!(validate_source(&t.0, src).is_ok());
    }
}

#[test]
fn automatic_updates_are_independent_of_the_quota_timer() {
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let mut model = db.read().unwrap();
    assert!(model.updates.automatic);
    model.refresh = 0;
    let mut updater = Updater::default();
    assert_eq!(updater.tick(&t.0, &model.updates), Some(false));
    assert!(updater.job.is_some());
    updater.reset();
    model.updates.automatic = false;
    model.updates.source = r"\\server\share".into();
    db.save(&model).unwrap();
    assert_eq!(db.read().unwrap().updates, model.updates);
    assert_eq!(updater.tick(&t.0, &model.updates), None);
    assert!(updater.job.is_none());
}
