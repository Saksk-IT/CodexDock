//! Offline release signer. The desktop binary contains only the public key.
#[path = "publish/backup.rs"]
mod backup;
#[cfg(windows)]
#[path = "../src/protected.rs"]
mod protected;

use anyhow::Context;
use anyhow::{bail, ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use codexdock_core::release::{
    self, Manifest,
    Package::{Mac, Windows},
    MAX_MANIFEST,
};
use ed25519_dalek::{Signature, VerifyingKey};
use ed25519_dalek::{Signer, SigningKey};
#[cfg(windows)]
use protected::Protected;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[cfg(windows)]
const TARGET: &str = Windows.target();

const PUBLIC: &str = "assets/update.pub";

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let f = fs::File::open(path)?;
    ensure!(f.metadata()?.is_file(), "发布文件无效");
    let mut bytes = Vec::new();
    f.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "发布文件过大");
    Ok(bytes)
}

fn save_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = fs::File::create_new(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(windows)]
fn init(private: &Path) -> Result<()> {
    ensure!(
        !private.try_exists()? && !Path::new(PUBLIC).try_exists()?,
        "已有密钥，已取消初始化"
    );
    fs::create_dir_all(private.parent().unwrap())?;
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(seed.as_mut()).map_err(|_| anyhow::anyhow!("无法生成发布密钥"))?;
    let signing = SigningKey::from_bytes(&seed);
    let sealed = Protected::seal(TARGET, &*seed)?;
    save_new(private, &serde_json::to_vec(&sealed)?)?;
    save_new(
        Path::new(PUBLIC),
        STANDARD
            .encode(signing.verifying_key().as_bytes())
            .as_bytes(),
    )?;
    println!("已生成发布公钥，签名密钥仅保存在本机 Windows 用户目录。");
    Ok(())
}

#[cfg(windows)]
fn signed_manifest(signing: &SigningKey, version: &str, exe: &[u8]) -> Manifest {
    let mut m = Manifest {
        target: TARGET.into(),
        version: version.into(),
        size: exe.len() as u64,
        sha256: format!("{:x}", Sha256::digest(exe)),
        signature: String::new(),
    };
    m.signature = STANDARD.encode(signing.sign(m.message().as_bytes()).to_bytes());
    m
}

#[cfg(windows)]
fn publish(private: &Path, directory: &Path, commit: &str) -> Result<()> {
    let exe = fs::read("target/release/codexdock.exe")?;
    let public = fs::read_to_string(PUBLIC)?;
    let signing = SigningKey::from_bytes(&*backup::load(private, &public)?);
    let m = signed_manifest(&signing, env!("CARGO_PKG_VERSION"), &exe);
    fs::create_dir_all(directory)?;
    // A separate signature binds a portable archive to its exact source commit.
    // The two public GitHub assets remain compatible with older clients.
    let signature = signing.sign(&source_message(&m, commit)?).to_bytes();
    let file = directory.join("source.sig");
    if !file.try_exists()? {
        save_new(&file, &signature)?;
    }
    ensure!(read_file(&file, 64)? == signature, "已有其他构建的签名记录");
    deploy(directory, &m, &exe, &public)
}

fn source_message(m: &Manifest, commit: &str) -> Result<Vec<u8>> {
    ensure!(
        commit.len() == 40 && commit.bytes().all(|x| x.is_ascii_hexdigit()),
        "无效提交"
    );
    Ok(format!("CodexDock-source-v1\n{commit}\n{}", m.message()).into_bytes())
}

fn verify(
    directory: &Path,
    version: &str,
    commit: Option<&str>,
    public: &str,
) -> Result<(Manifest, Vec<u8>)> {
    let (m, _) = Manifest::read(
        Windows,
        &read_file(&directory.join(Windows.feed_name()), MAX_MANIFEST)?,
        public,
    )?;
    ensure!(m.version == version, "清单版本不匹配");
    if let Some(sha) = commit {
        let key = VerifyingKey::try_from(STANDARD.decode(public.trim())?.as_slice())?;
        let sig = Signature::from_slice(&read_file(&directory.join("source.sig"), 64)?)?;
        key.verify_strict(&source_message(&m, sha)?, &sig)?;
    }
    let exe = read_file(&directory.join(Windows.file_name(&m.version)), m.size)?;
    m.verify_file(Windows, &exe)?;
    println!(
        "Ed25519 / SHA-256 OK  v{}  {} bytes  {}",
        m.version, m.size, m.sha256
    );
    Ok((m, exe))
}

#[cfg(windows)]
fn deploy(directory: &Path, m: &Manifest, exe: &[u8], public: &str) -> Result<()> {
    let version = m.verify(Windows, public)?;
    m.verify_file(Windows, exe)?;
    fs::create_dir_all(directory)?;
    let latest = directory.join("latest.json");
    if latest.try_exists()? {
        let old: Manifest = serde_json::from_slice(&read_file(&latest, MAX_MANIFEST)?)?;
        let published = old.verify(Windows, public)?;
        ensure!(
            version > published || (version == published && m.sha256 == old.sha256),
            "此版本已发布，请先增加 Cargo.toml 版本号"
        );
    }
    let dest = directory.join(Windows.file_name(&m.version));
    if !dest.try_exists()? {
        atomic(&dest, exe)?;
    }
    m.verify_file(Windows, &read_file(&dest, m.size)?)?;
    // Publish the pointer last, only once the binary is readable in this folder.
    let json = serde_json::to_vec_pretty(m)?;
    atomic(&latest, &json)?;
    ensure!(
        read_file(&latest, MAX_MANIFEST)? == json,
        "更新清单回读不一致"
    );
    println!("已签名并发布 {} 至 {}", version, directory.display());
    Ok(())
}

#[cfg(windows)]
fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_file_name(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = save_new(&tmp, data).and_then(|_| Ok(fs::rename(&tmp, path)?));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

// Same public identity as the Windows updater, a separate target and a
// detached 64-byte signature. The digest covers the exact uploaded ZIP.
fn mac_message(version: &str, archive: &[u8]) -> Result<String> {
    let parsed = semver::Version::parse(version)?;
    ensure!(release::stable(&parsed), "仅支持 Mac 正式版");
    ensure!(Mac.valid_container(archive), "Mac ZIP 无效");
    Ok(release::message(
        Mac.target(),
        version,
        archive.len() as u64,
        &format!("{:x}", Sha256::digest(archive)),
    ))
}

fn mac_signature(directory: &Path, version: &str, signer: Option<&Path>) -> Result<()> {
    // Validate the version before constructing any file name from it.
    semver::Version::parse(version)?;
    let name = format!("{}-{version}.zip", Mac.target());
    let archive = read_file(&directory.join(&name), Mac.max_bytes())?;
    let message = mac_message(version, &archive)?;
    let path = directory.join(format!("{name}.sig"));
    let public = fs::read_to_string(PUBLIC)?;
    if let Some(private) = signer {
        if !path.try_exists()? {
            let signing = SigningKey::from_bytes(&*backup::load(private, &public)?);
            save_new(&path, &signing.sign(message.as_bytes()).to_bytes())?;
        }
    }
    let key = VerifyingKey::try_from(STANDARD.decode(public.trim())?.as_slice())?;
    let sig = Signature::from_slice(&read_file(&path, 64)?)?;
    key.verify_strict(message.as_bytes(), &sig)?;
    println!("Mac ZIP Ed25519 / SHA-256 OK  v{version}");
    Ok(())
}

#[test]
fn mac_zip_binds_target_version_and_contents() -> Result<()> {
    let signer = SigningKey::from_bytes(&[7; 32]);
    let message = mac_message("1.2.3", b"PK\x03\x04example")?;
    let sig = signer.sign(message.as_bytes());
    let key = signer.verifying_key();
    key.verify_strict(message.as_bytes(), &sig)?;
    for other in [
        mac_message("1.2.4", b"PK\x03\x04example")?,
        mac_message("1.2.3", b"PK\x03\x04changed")?,
        message.replace("macos-arm64", "windows-x86_64"),
    ] {
        assert!(key.verify_strict(other.as_bytes(), &sig).is_err());
    }
    assert!(mac_message("1.2.3-rc.1", b"PK\x03\x04test").is_err());
    assert!(mac_message("1.2.3", b"not-a-zip").is_err());
    Ok(())
}

// The ZIP signature already covers all four fields. Publishing its base64
// representation needs no extra access to the signing key.
fn mac_index(dir: &Path, version: &str, create: bool) -> Result<()> {
    ensure!(release::mac_version(version).is_some(), "无效 Mac 版本");
    let public = fs::read_to_string(PUBLIC)?;
    let path = dir.join(Mac.feed_name());
    if create {
        let name = Mac.file_name(version);
        let zip = read_file(&dir.join(&name), Mac.max_bytes())?;
        let sig = read_file(&dir.join(format!("{name}.sig")), 64)?;
        let feed = Manifest {
            target: Mac.target().into(),
            version: version.into(),
            size: zip.len() as u64,
            sha256: format!("{:x}", Sha256::digest(&zip)),
            signature: STANDARD.encode(&sig),
        };
        feed.verify(Mac, &public)?;
        feed.verify_file(Mac, &zip)?;
        let json = serde_json::to_vec_pretty(&feed)?;
        if !path.try_exists()? {
            save_new(&path, &json)?;
        }
        ensure!(
            read_file(&path, MAX_MANIFEST)? == json,
            "已有其他 Mac 更新清单"
        );
    }
    let (feed, _) = Manifest::read(Mac, &read_file(&path, MAX_MANIFEST)?, &public)?;
    ensure!(feed.version == version, "Mac 更新清单版本不匹配");
    println!("Mac index Ed25519 OK  v{version}");
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let action = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .unwrap_or_default();
    let folder = args.next().map(PathBuf::from);
    let rest = args
        .map(|s| s.into_string().map_err(|_| anyhow::anyhow!("参数无效")))
        .collect::<Result<Vec<_>>>()?;
    #[cfg(target_os = "macos")]
    if action == "sign-mac" && rest.len() == 1 {
        let dir = folder.context("缺少 Mac 目录")?;
        let backup = env::home_dir()
            .context("无法定位用户目录")?
            .join("CodexDock.dockkey");
        return mac_signature(&dir, &rest[0], Some(&backup));
    }
    if matches!(action.as_str(), "mac-index" | "verify-mac-index") && rest.len() == 1 {
        return mac_index(
            &folder.context("缺少 Mac 清单目录")?,
            &rest[0],
            action == "mac-index",
        );
    }
    if action == "verify-mac" && rest.len() == 1 {
        let dir = folder.ok_or_else(|| anyhow::anyhow!("缺少 Mac 目录"))?;
        return mac_signature(&dir, &rest[0], None);
    }
    if action == "verify" && (1..=2).contains(&rest.len()) {
        let dir = folder.ok_or_else(|| anyhow::anyhow!("缺少目录"))?;
        verify(
            &dir,
            &rest[0],
            rest.get(1).map(String::as_str),
            &fs::read_to_string(PUBLIC)?,
        )?;
        return Ok(());
    }
    #[cfg(windows)]
    {
        let root = PathBuf::from(env::var_os("LOCALAPPDATA").context("缺少 LOCALAPPDATA")?);
        let key = root.join("CodexDockPublisher/signing-key.dpapi");
        match (action.as_str(), folder, rest.as_slice()) {
            ("init", None, []) => return init(&key),
            ("export" | "import", Some(path), []) => {
                return backup::transfer(&key, &path, action == "export")
            }
            ("check-key", None, []) => {
                backup::load(&key, &fs::read_to_string(PUBLIC)?)?;
                return Ok(());
            }
            ("sign-mac", Some(path), [version]) => {
                return mac_signature(&path, version, Some(&key))
            }
            ("publish", Some(path), [sha]) => return publish(&key, &path, sha),
            ("promote", Some(path), [version, sha]) => {
                let public = fs::read_to_string(PUBLIC)?;
                let (m, exe) = verify(&path, version, Some(sha), &public)?;
                return deploy(&root.join("CodexDock/releases"), &m, &exe, &public);
            }
            _ => {}
        }
    }
    bail!("请使用 release.ps1 或密钥迁移脚本")
}

#[cfg(windows)]
#[test]
fn local_feed_advances_only_after_the_binary_verifies() -> Result<()> {
    let temp = env::temp_dir().join(format!("codexdock-publish-{}", uuid::Uuid::new_v4()));
    let local = temp.join("local");
    let signing = SigningKey::from_bytes(&[7; 32]);
    let public = STANDARD.encode(signing.verifying_key().as_bytes());
    let a = signed_manifest(&signing, "1.0.0", b"MZ-old");
    let b = signed_manifest(&signing, "1.0.1", b"MZ-new");
    deploy(&local, &a, b"MZ-old", &public)?;
    let latest = local.join("latest.json");
    let prior = fs::read(&latest)?;
    let staged = local.join(Windows.file_name(&b.version));
    fs::write(&staged, b"MZ-bad")?;
    assert!(deploy(&local, &b, b"MZ-new", &public).is_err());
    assert_eq!(fs::read(&latest)?, prior);
    fs::remove_file(&staged)?;
    deploy(&local, &b, b"MZ-new", &public)?;
    deploy(&local, &b, b"MZ-new", &public)?;
    assert!(deploy(&local, &a, b"MZ-old", &public).is_err());
    assert_eq!(fs::read(&latest)?, serde_json::to_vec_pretty(&b)?);
    assert_eq!(
        fs::read(&staged)?,
        fs::read(local.join(Windows.file_name(&b.version)))?
    );
    fs::remove_dir_all(temp)?;
    Ok(())
}

#[cfg(windows)]
#[test]
fn portable_package_binds_source_and_version() -> Result<()> {
    let temp = env::temp_dir().join(format!("dock-source-{}", uuid::Uuid::new_v4()));
    let signing = SigningKey::from_bytes(&[8; 32]);
    let public = STANDARD.encode(signing.verifying_key().as_bytes());
    let sha = "a".repeat(40);
    let m = signed_manifest(&signing, "1.0.0", b"MZ-demo");
    deploy(&temp, &m, b"MZ-demo", &public)?;
    assert!(verify(&temp, "1.0.0", Some(&sha), &public).is_err());
    save_new(
        &temp.join("source.sig"),
        &signing.sign(&source_message(&m, &sha)?).to_bytes(),
    )?;
    verify(&temp, "1.0.0", Some(&sha), &public)?;
    assert!(verify(&temp, "1.0.1", Some(&sha), &public).is_err());
    assert!(verify(&temp, "1.0.0", Some(&"b".repeat(40)), &public).is_err());
    fs::remove_dir_all(temp)?;
    Ok(())
}
