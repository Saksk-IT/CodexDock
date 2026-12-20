//! Offline release signer. The desktop binary contains only the public key.
#[cfg(windows)]
#[path = "publish/backup.rs"]
mod backup;
#[path = "../src/update/manifest.rs"]
mod manifest;
#[cfg(windows)]
#[path = "../src/protected.rs"]
mod protected;

#[cfg(windows)]
use anyhow::Context;
use anyhow::{bail, ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
#[cfg(windows)]
use ed25519_dalek::{Signer, SigningKey};
#[cfg(windows)]
use manifest::TARGET;
use manifest::{Manifest, MAX_MANIFEST};
#[cfg(windows)]
use protected::Protected;
#[cfg(windows)]
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::io::Write;
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};
#[cfg(windows)]
use zeroize::Zeroizing;

const PUBLIC: &str = "assets/update.pub";

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let f = fs::File::open(path)?;
    ensure!(f.metadata()?.is_file(), "发布文件无效");
    let mut bytes = Vec::new();
    f.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "发布文件过大");
    Ok(bytes)
}

#[cfg(windows)]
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
    let m: Manifest =
        serde_json::from_slice(&read_file(&directory.join("latest.json"), MAX_MANIFEST)?)?;
    m.verify(public)?;
    ensure!(m.version == version, "清单版本不匹配");
    if let Some(sha) = commit {
        let key = VerifyingKey::try_from(STANDARD.decode(public.trim())?.as_slice())?;
        let sig = Signature::from_slice(&read_file(&directory.join("source.sig"), 64)?)?;
        key.verify_strict(&source_message(&m, sha)?, &sig)?;
    }
    let exe = read_file(&directory.join(m.file_name()), m.size)?;
    m.verify_exe(&exe)?;
    println!(
        "Ed25519 / SHA-256 OK  v{}  {} bytes  {}",
        m.version, m.size, m.sha256
    );
    Ok((m, exe))
}

#[cfg(windows)]
fn deploy(directory: &Path, m: &Manifest, exe: &[u8], public: &str) -> Result<()> {
    let version = m.verify(public)?;
    m.verify_exe(exe)?;
    fs::create_dir_all(directory)?;
    let latest = directory.join("latest.json");
    if latest.try_exists()? {
        let old: Manifest = serde_json::from_slice(&read_file(&latest, MAX_MANIFEST)?)?;
        let published = old.verify(public)?;
        ensure!(
            version > published || (version == published && m.sha256 == old.sha256),
            "此版本已发布，请先增加 Cargo.toml 版本号"
        );
    }
    let dest = directory.join(m.file_name());
    if !dest.try_exists()? {
        atomic(&dest, exe)?;
    }
    m.verify_exe(&read_file(&dest, m.size)?)?;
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
            ("publish", Some(path), [sha]) => return publish(&key, &path, sha),
            ("promote", Some(path), [version, sha]) => {
                let public = fs::read_to_string(PUBLIC)?;
                let (m, exe) = verify(&path, version, Some(sha), &public)?;
                return deploy(&root.join("CodexDock/releases"), &m, &exe, &public);
            }
            _ => {}
        }
    }
    bail!("请使用 release.ps1 或密钥迁移脚本，签名需要 Windows")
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
    let staged = local.join(b.file_name());
    fs::write(&staged, b"MZ-bad")?;
    assert!(deploy(&local, &b, b"MZ-new", &public).is_err());
    assert_eq!(fs::read(&latest)?, prior);
    fs::remove_file(&staged)?;
    deploy(&local, &b, b"MZ-new", &public)?;
    deploy(&local, &b, b"MZ-new", &public)?;
    assert!(deploy(&local, &a, b"MZ-old", &public).is_err());
    assert_eq!(fs::read(&latest)?, serde_json::to_vec_pretty(&b)?);
    assert_eq!(fs::read(&staged)?, fs::read(local.join(b.file_name()))?);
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
