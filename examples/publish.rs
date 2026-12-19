//! Offline release signer. The desktop binary contains only the public key.
#[path = "../src/update/manifest.rs"]
mod manifest;
#[path = "../src/protected.rs"]
mod protected;

use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use manifest::{Manifest, TARGET};
use protected::Protected;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const PUBLIC: &str = "assets/update.pub";

fn save_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = fs::File::create_new(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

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

fn publish(private: &Path, directory: &Path) -> Result<()> {
    let key: Protected =
        serde_json::from_slice(&fs::read(private).context("请使用生成发布密钥的 Windows 用户")?)?;
    let seed = Zeroizing::new(key.open::<[u8; 32]>(TARGET)?);
    let signing = SigningKey::from_bytes(&seed);
    let exe = fs::read("target/release/codexdock.exe")?;
    let mut m = Manifest {
        target: TARGET.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        size: exe.len() as u64,
        sha256: format!("{:x}", Sha256::digest(&exe)),
        signature: String::new(),
    };
    m.signature = STANDARD.encode(signing.sign(m.message().as_bytes()).to_bytes());
    let public = fs::read_to_string(PUBLIC)?;
    let version = m.verify(&public)?;
    m.verify_exe(&exe)?;
    fs::create_dir_all(directory)?;
    let latest = directory.join("latest.json");
    if latest.try_exists()? {
        let old: Manifest = serde_json::from_slice(&fs::read(&latest)?)?;
        let published = old.verify(&public)?;
        ensure!(
            version > published || (version == published && m.sha256 == old.sha256),
            "此版本已发布，请先增加 Cargo.toml 版本号"
        );
    }
    let dest = directory.join(m.file_name());
    if dest.try_exists()? {
        m.verify_exe(&fs::read(&dest)?)?;
    } else {
        atomic(&dest, &exe)?;
    }
    m.verify_exe(&fs::read(&dest)?)?;
    atomic(&latest, &serde_json::to_vec_pretty(&m)?)?;
    println!("已签名并发布 {} 至 {}", version, directory.display());
    Ok(())
}

fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_file_name(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = save_new(&tmp, data).and_then(|_| Ok(fs::rename(&tmp, path)?));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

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
        Some("publish") => publish(
            &key,
            &args
                .next()
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("CodexDock/releases")),
        ),
        _ => bail!("用法：publish init 或 publish publish [发布目录]"),
    }
}
