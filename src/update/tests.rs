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

fn offline(dir: &Path, key: &str, current: &str) -> Result<Check> {
    check(
        key,
        current,
        |url, limit, _| {
            let file = url.rsplit('/').next().unwrap();
            let bytes = fs::read(dir.join(file))?;
            ensure!(bytes.len() as u64 <= limit, "oversize");
            Ok(bytes)
        },
        |_| {},
    )
}

impl Updater {
    pub(crate) fn with_test_update(root: &Path) -> Self {
        let dir = root.join("test-releases");
        let mut next = Version::parse(VERSION).unwrap();
        next.patch += 1;
        let (key, _, _) = fixture(&dir, &next.to_string());
        let (tx, rx) = mpsc::channel();
        tx.send(Event::Finished(offline(&dir, &key, VERSION)))
            .unwrap();
        let mut updater = Self {
            job: Some(rx),
            ..Self::default()
        };
        assert_eq!(updater.tick(&Settings::default()), Some(true));
        assert!(updater.ready());
        updater
    }
}

#[test]
fn accepts_only_signed_increasing_versions_and_keeps_backup() {
    let t = Sandbox::new();
    let dir = t.0.join("releases");
    let (key, _, data) = fixture(&dir, "0.10.0");
    let probe = |v| offline(&dir, &key, v);
    for current in ["0.11.0", "0.10.0"] {
        assert!(
            matches!(probe(current).unwrap(), Check::NoUpdate(v) if v == Version::new(0, 10, 0))
        );
    }
    let Check::Available(release) = probe("0.9.0").unwrap() else {
        panic!("expected an upgrade");
    };
    let exe = t.0.join("CodexDock.exe");
    let appdata = t.0.join("data");
    fs::write(&exe, b"previous").unwrap();
    assert!(install(&exe, &appdata, &release, &key, "0.10.0").is_err());
    let published = dir.join(format!("{}-0.9.0.exe", manifest::TARGET));
    fs::write(&published, b"published").unwrap();
    assert!(install(&published, &appdata, &release, &key, "0.9.0").is_err());
    assert_eq!(fs::read(&published).unwrap(), b"published");
    let blocked = t.0.join("blocked");
    fs::write(&blocked, b"exists").unwrap();
    assert!(install(&exe, &blocked, &release, &key, "0.9.0").is_err());
    assert_eq!(fs::read(&exe).unwrap(), b"previous");
    let old = install(&exe, &appdata, &release, &key, "0.9.0").unwrap();
    assert_eq!(old.parent().unwrap(), backups::directory(&appdata));
    assert!(!exe.with_file_name(old.file_name().unwrap()).exists());
    assert_eq!(fs::read(old).unwrap(), b"previous");
    assert_eq!(fs::read(&exe).unwrap(), data);
    let missing = t.0.join("missing.exe");
    assert!(install(&missing, &appdata, &release, &key, "0.9.0").is_err());
    assert_eq!(
        fs::read_dir(backups::directory(&appdata)).unwrap().count(),
        1
    );
}

#[test]
fn archives_only_identifiable_previous_executables_without_clobbering() -> Result<()> {
    let sandbox = Sandbox::new();
    let desktop = sandbox.0.join("desktop");
    let archive = backups::directory(&sandbox.0);
    fs::create_dir_all(&desktop)?;
    let mut next = Version::parse(VERSION)?;
    next.patch += 1;
    let unique = |version: &str| format!("CodexDock-{version}-{}.bak", uuid::Uuid::new_v4());
    let name = unique(VERSION);
    let legacy = desktop.join(&name);
    let archived = archive.join(&name);
    let exe = std::env::current_exe()?;
    fs::copy(&exe, &legacy)?;
    let other = desktop.join(unique(VERSION));
    fs::write(&other, b"personal backup")?;
    assert_eq!(
        backups::collect(&desktop, &archive, &Version::parse(VERSION)?)?,
        (0, 0)
    );
    for ignored in [unique("0.0.1"), format!("CodexDock-{VERSION}-notes.bak")] {
        let path = desktop.join(ignored);
        fs::rename(&legacy, &path)?;
        assert_eq!(backups::collect(&desktop, &archive, &next)?, (0, 0));
        fs::rename(path, &legacy)?;
    }
    fs::create_dir_all(&archive)?;
    fs::write(&archived, b"existing backup")?;
    assert_eq!(backups::collect(&desktop, &archive, &next)?, (0, 1));
    assert_eq!(fs::read(&archived)?, b"existing backup");
    fs::remove_file(&archived)?;
    assert_eq!(backups::collect(&desktop, &archive, &next)?, (1, 0));
    assert_eq!(backups::collect(&desktop, &archive, &next)?, (0, 0));
    assert!(!legacy.exists());
    assert_eq!(fs::metadata(archived)?.len(), fs::metadata(exe)?.len());
    assert_eq!(fs::read(other)?, b"personal backup");
    Ok(())
}

#[test]
#[ignore = "requires a downloaded public release package"]
fn cloud_legacy_manifest() -> Result<()> {
    let dir = PathBuf::from(std::env::var_os("DOCK_TEST_PACKAGE").context("missing package")?);
    let Check::Available(release) = offline(&dir, KEY, "0.0.0")? else {
        bail!("expected a signed public package");
    };
    assert_eq!(
        release.manifest.version,
        std::env::var("DOCK_TEST_VERSION")?
    );
    Ok(())
}

#[test]
#[ignore = "requires a disposable CI package signed with a temporary key"]
fn cloud_candidate_rehearsal() -> Result<()> {
    let dir = PathBuf::from(std::env::var_os("DOCK_TEST_PACKAGE").context("missing package")?);
    let key = fs::read_to_string(dir.join("test.pub"))?;
    assert_ne!(key.trim(), KEY.trim());
    let current = "0.0.0";
    assert!(offline(&dir, KEY, current).is_err());
    let Check::Available(release) = offline(&dir, &key, current)? else {
        bail!("expected candidate");
    };
    assert_eq!(release.manifest.version, VERSION);
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.0)?;
    let exe = sandbox.0.join("CodexDock.exe");
    fs::write(&exe, b"MZ-prior")?;
    let backup = install(&exe, &sandbox.0, &release, &key, current)?;
    assert_eq!(fs::read(backup)?, b"MZ-prior");
    release.manifest.verify_exe(&fs::read(exe)?)?;
    Ok(())
}

#[test]
#[ignore = "set CODEXDOCK_TEST_FROM_VERSION to an earlier version in the local release folder"]
fn github_release_upgrades_a_copy_and_keeps_the_original() {
    let from = std::env::var("CODEXDOCK_TEST_FROM_VERSION").unwrap();
    let version = Version::parse(&from).unwrap();
    let root = crate::root().unwrap();
    let Check::Available(release) = check_github(&from, |_| {}).unwrap() else {
        panic!("GitHub has no upgrade for v{version}");
    };
    assert_eq!(release.manifest.version, VERSION);
    let file = format!("{}-{version}.exe", manifest::TARGET);
    let prior = fs::read(root.join("releases").join(file)).unwrap();
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.0).unwrap();
    let exe = sandbox.0.join("CodexDock.exe");
    fs::write(&exe, &prior).unwrap();
    let appdata = sandbox.0.join("data");
    let archive = backups::directory(&appdata);
    let legacy = format!("CodexDock-{from}-{}.bak", uuid::Uuid::new_v4());
    fs::write(sandbox.0.join(&legacy), &prior).unwrap();
    let backup = install(&exe, &appdata, &release, KEY, &from).unwrap();
    assert_eq!(backup.parent().unwrap(), archive);
    assert_eq!(fs::read(backup).unwrap(), prior);
    assert_eq!(
        backups::collect(&sandbox.0, &archive, &Version::parse(VERSION).unwrap()).unwrap(),
        (1, 0)
    );
    assert_eq!(fs::read(archive.join(&legacy)).unwrap(), prior);
    assert!(!sandbox.0.join(legacy).exists());
    release
        .manifest
        .verify_exe(&fs::read(exe).unwrap())
        .unwrap();
    let settings = Settings::default();
    let mut updater = Updater {
        live: true,
        ..Default::default()
    };
    assert_eq!(updater.tick(&settings), Some(false));
    let start = Instant::now();
    while updater.tick(&settings).is_none() {
        assert!(start.elapsed() < Duration::from_secs(130));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(updater.status, "当前已是最新正式版");
    assert!(!updater.ready());
    assert_eq!(updater.tick(&settings), None);
}

#[test]
fn rejects_wrong_signature_corruption_and_oversized_manifest() {
    let t = Sandbox::new();
    let (key, mut m, mut bytes) = fixture(&t.0, "1.0.0");
    let probe = |k| offline(&t.0, k, "0.3.0");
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
}

#[test]
fn only_the_verified_tag_supplies_the_executable() {
    let dir = Sandbox::new();
    let (key, manifest, bytes) = fixture(&dir.0, "0.5.0");
    let mut urls = Vec::new();
    let mut download = |url: &str, limit, _: &mut dyn FnMut(u64)| {
        urls.push(url.to_owned());
        if url.ends_with(".json") {
            assert_eq!(limit, manifest::MAX_MANIFEST);
            return Ok(serde_json::to_vec(&manifest).unwrap());
        }
        assert_eq!(limit, manifest.size);
        Ok(bytes.clone())
    };
    assert!(check(KEY, "0.4.23", &mut download, |_| {}).is_err());
    assert!(matches!(
        check(&key, "0.5.0", &mut download, |_| {}).unwrap(),
        Check::NoUpdate(_)
    ));
    assert!(matches!(
        check(&key, "0.4.23", &mut download, |_| {}).unwrap(),
        Check::Available(_)
    ));
    assert_eq!(urls.len(), 4);
    assert!(
        urls[..3]
            .iter()
            .all(|u| u
                == "https://github.com/Saksk-IT/CodexDock/releases/latest/download/latest.json")
    );
    assert_eq!(urls[3],"https://github.com/Saksk-IT/CodexDock/releases/download/v0.5.0/CodexDock-windows-x86_64-0.5.0.exe");
}

#[test]
fn legacy_sources_are_discarded_and_update_preferences_survive() {
    for source in [r"\\server\share", "https://example.org/update", ""] {
        for automatic in [true, false] {
            let settings: Settings =
                serde_json::from_value(serde_json::json!({"automatic":automatic, "source":source}))
                    .unwrap();
            assert_eq!(settings.automatic, automatic);
            assert_eq!(settings.auto_install(), automatic);
            assert!(serde_json::to_value(settings)
                .unwrap()
                .get("source")
                .is_none());
        }
    }
    let settings = Settings {
        automatic: true,
        install_on_exit: false,
    };
    assert!(!settings.auto_install());
}

#[test]
fn errors_clear_progress_and_allow_an_immediate_manual_retry() {
    let (tx, rx) = mpsc::channel();
    let mut updater = Updater {
        job: Some(rx),
        ..Default::default()
    };
    let settings = Settings::default();
    tx.send(Event::Progress {
        version: "1.0.0".into(),
        percent: 41,
    })
    .unwrap();
    assert_eq!(updater.tick(&settings), Some(false));
    assert_eq!(updater.percent, Some(41));
    assert!(updater.begin(true).is_err());
    tx.send(Event::Finished(Err(anyhow::anyhow!("interrupted"))))
        .unwrap();
    assert_eq!(updater.tick(&settings), Some(false));
    assert!(!updater.ready() && updater.percent.is_none());
    updater.begin(true).unwrap();
}

#[test]
fn automatic_updates_are_independent_of_the_quota_timer() {
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let mut model = db.read().unwrap();
    assert!(model.updates.automatic);
    model.refresh = 0;
    let mut updater = Updater::default();
    assert_eq!(updater.tick(&model.updates), Some(false));
    assert!(updater.job.is_some());
    updater.reset();
    model.updates.automatic = false;
    db.save(&model).unwrap();
    assert_eq!(db.read().unwrap().updates, model.updates);
    assert_eq!(updater.tick(&model.updates), None);
    assert!(updater.job.is_none());
}
