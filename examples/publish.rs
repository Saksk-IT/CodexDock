//! Offline release signer. The desktop binary contains only the public key.
#[cfg(windows)]
#[path = "../src/update/manifest.rs"]
mod manifest;
#[cfg(windows)]
#[path = "../src/protected.rs"]
mod protected;

#[cfg(windows)]
use anyhow::{bail, ensure, Context, Result};
#[cfg(windows)]
use base64::{engine::general_purpose::STANDARD, Engine};
#[cfg(windows)]
use ed25519_dalek::{Signer, SigningKey};
#[cfg(windows)]
use manifest::{Manifest, MAX_MANIFEST, TARGET};
#[cfg(windows)]
use protected::Protected;
#[cfg(windows)]
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[cfg(windows)]
use zeroize::Zeroizing;

#[cfg(windows)]
const PUBLIC: &str = "assets/update.pub";

#[cfg(windows)]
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
fn publish(private: &Path, directory: &Path) -> Result<()> {
    let exe = fs::read("target/release/codexdock.exe")?;
    let m = {
        let key: Protected = serde_json::from_slice(
            &fs::read(private).context("请使用生成发布密钥的 Windows 用户")?,
        )?;
        let seed = Zeroizing::new(key.open::<[u8; 32]>(TARGET)?);
        signed_manifest(
            &SigningKey::from_bytes(&seed),
            env!("CARGO_PKG_VERSION"),
            &exe,
        )
    };
    let public = fs::read_to_string(PUBLIC)?;
    deploy(directory, &m, &exe, &public)
}

#[cfg(windows)]
fn verify(directory: &Path) -> Result<()> {
    let public = fs::read_to_string(PUBLIC)?;
    let m: Manifest =
        serde_json::from_slice(&read_file(&directory.join("latest.json"), MAX_MANIFEST)?)?;
    m.verify(&public)?;
    ensure!(m.version == env!("CARGO_PKG_VERSION"), "清单版本不匹配");
    m.verify_exe(&read_file(&directory.join(m.file_name()), m.size)?)?;
    m.verify_exe(&read_file(
        Path::new("target/release/codexdock.exe"),
        m.size,
    )?)?;
    println!(
        "Ed25519 / SHA-256 OK  v{}  {} bytes  {}",
        m.version, m.size, m.sha256
    );
    Ok(())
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

#[cfg(windows)]
fn main() -> Result<()> {
    let root = PathBuf::from(env::var_os("LOCALAPPDATA").context("缺少 LOCALAPPDATA")?);
    let key = root.join("CodexDockPublisher/signing-key.dpapi");
    let mut args = env::args_os().skip(1);
    match args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .as_deref()
    {
        Some("init") => init(&key),
        Some("publish") if args.next().is_none() => publish(&key, &root.join("CodexDock/releases")),
        Some("verify") => verify(&PathBuf::from(args.next().context("请指定本机验收目录")?)),
        _ => bail!("用法：publish init / publish publish / publish verify <本机验收目录>"),
    }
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

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("The Windows release signer requires Windows DPAPI.");
    std::process::ExitCode::FAILURE
}
