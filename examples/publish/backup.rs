//! Password-protected publisher backup. Only encrypted bytes reach disk.
use super::*;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{aead::AeadInPlace, KeyInit, XChaCha20Poly1305};

// Fixed layout and fixed KDF parameters. A file cannot request additional resources.
const HEADER: &[u8] = b"CodexDock-Key-v1";
const LENGTH: usize = HEADER.len() + 16 + 24 + 32 + 16;

fn cipher(password: &str, salt: &[u8]) -> Result<XChaCha20Poly1305> {
    let mut key = Zeroizing::new([0u8; 32]);
    let params = Params::new(65536, 3, 4, Some(32)).expect("fixed Argon2 parameters");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|_| anyhow::anyhow!("无法保护密钥"))?;
    Ok(XChaCha20Poly1305::new((&*key).into()))
}

#[cfg(windows)]
pub(super) fn load(private: &Path, public: &str) -> Result<Zeroizing<[u8; 32]>> {
    let key: Protected = serde_json::from_slice(
        &read_file(private, 8192).context("本机尚未配置签名，请使用 import-key.ps1")?,
    )?;
    let seed = Zeroizing::new(key.open::<[u8; 32]>(TARGET)?);
    check(&seed, public)?;
    Ok(seed)
}

// A Mac signs directly from the encrypted Windows export. Never pass the
// passphrase through argv, the environment, a file, or a release record.
#[cfg(target_os = "macos")]
pub(super) fn load(private: &Path, public: &str) -> Result<Zeroizing<[u8; 32]>> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let mut file = fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(private)
        .context("请将原电脑导出的 CodexDock.dockkey 放在 Mac 个人主目录")?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file()
            && meta.nlink() == 1
            && meta.len() == LENGTH as u64
            && !private
                .canonicalize()?
                .starts_with(Path::new(".").canonicalize()?),
        "请在仓库外使用原始的加密备份文件"
    );
    let mut data = [0; LENGTH];
    file.read_exact(&mut data)?;
    ensure!(data.starts_with(HEADER), "密钥备份格式不符");
    let password = Zeroizing::new(rpassword::prompt_password(
        "请输入备份密码（输入时不显示） ",
    )?);
    decrypt(&data, &password, public)
}

fn check(seed: &[u8; 32], public: &str) -> Result<()> {
    ensure!(
        STANDARD.encode(SigningKey::from_bytes(seed).verifying_key().as_bytes()) == public.trim(),
        "签名密钥与项目公钥不符"
    );
    Ok(())
}

#[cfg(any(windows, test))]
fn encrypt(seed: &[u8; 32], password: &str) -> Result<Vec<u8>> {
    ensure!(
        password.trim().chars().count() >= 12,
        "备份密码至少 12 个字符"
    );
    let mut random = [0u8; 40];
    getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!("无法生成随机数"))?;
    let (salt, nonce) = random.split_at(16);
    let mut body = Zeroizing::new(*seed);
    let tag = cipher(password, salt)?
        .encrypt_in_place_detached(nonce.into(), HEADER, &mut *body)
        .map_err(|_| anyhow::anyhow!("加密失败"))?;
    Ok([HEADER, &random, &*body, &tag].concat())
}

fn decrypt(data: &[u8], password: &str, public: &str) -> Result<Zeroizing<[u8; 32]>> {
    ensure!(
        data.len() == LENGTH && data.starts_with(HEADER),
        "密钥备份格式不符"
    );
    let (salt, rest) = data[HEADER.len()..].split_at(16);
    let (nonce, rest) = rest.split_at(24);
    let (body, tag) = rest.split_at(32);
    let mut seed = Zeroizing::new([0u8; 32]);
    seed.copy_from_slice(body);
    cipher(password, salt)?
        .decrypt_in_place_detached(nonce.into(), HEADER, &mut *seed, tag.into())
        .map_err(|_| anyhow::anyhow!("备份密码错误或文件已损坏"))?;
    check(&seed, public)?;
    Ok(seed)
}

#[cfg(windows)]
fn install(private: &Path, data: &[u8], password: &str, public: &str) -> Result<()> {
    ensure!(!private.try_exists()?, "本机已有签名密钥，拒绝覆盖");
    let seed = decrypt(data, password, public)?;
    let sealed = Protected::seal(TARGET, &*seed)?;
    fs::create_dir_all(private.parent().unwrap())?;
    save_new(private, &serde_json::to_vec(&sealed)?)?;
    load(private, public)?;
    Ok(())
}

#[cfg(windows)]
pub(super) fn transfer(private: &Path, file: &Path, export: bool) -> Result<()> {
    let public = fs::read_to_string(PUBLIC)?;
    ensure!(
        file.is_absolute() && file.extension().is_some_and(|ext| ext == "dockkey"),
        "请指定 .dockkey 备份的绝对路径"
    );
    let parent = file.parent().unwrap().canonicalize()?;
    ensure!(
        !parent.starts_with(Path::new(".").canonicalize()?),
        "请在仓库外操作密钥备份"
    );
    if export {
        ensure!(!file.try_exists()?, "目标文件已存在，拒绝覆盖");
        let seed = load(private, &public)?;
        let password = Zeroizing::new(rpassword::prompt_password(
            "设置独立的备份密码（至少 12 个字符）: ",
        )?);
        let confirm = Zeroizing::new(rpassword::prompt_password("重复密码: ")?);
        ensure!(password == confirm, "两次输入不一致");
        let data = encrypt(&seed, &password)?;
        save_new(file, &data)?;
        decrypt(&read_file(file, LENGTH as u64)?, &password, &public)?;
        println!("已核实加密备份。请离线保管，与密码分开存放。");
    } else {
        ensure!(!private.try_exists()?, "本机已有签名密钥，拒绝覆盖");
        let data = read_file(file, LENGTH as u64)?;
        let password = Zeroizing::new(rpassword::prompt_password("备份密码: ")?);
        install(private, &data, &password, &public)?;
        println!("已验证公钥，并为当前 Windows 用户保存签名密钥。");
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn protected_transfer_checks_password_integrity_identity_and_existing_key() -> Result<()> {
    let path = env::temp_dir().join(format!("dock-test-{}", uuid::Uuid::new_v4()));
    let source = path.join("source");
    let dest = path.join("dest");
    let seed = [97; 32];
    let public = STANDARD.encode(SigningKey::from_bytes(&seed).verifying_key().as_bytes());
    let password = "fixture passphrase";
    fs::create_dir(&path)?;
    save_new(
        &source,
        &serde_json::to_vec(&Protected::seal(TARGET, &seed)?)?,
    )?;
    assert!(encrypt(&seed, "short").is_err());
    let data = encrypt(&*load(&source, &public)?, password)?;
    assert!(!data.windows(32).any(|bytes| bytes == seed));
    assert!(install(&dest, &data, "incorrect passphrase", &public).is_err());
    let mut corrupt = data.clone();
    corrupt[LENGTH - 1] ^= 1;
    assert!(install(&dest, &corrupt, password, &public).is_err());
    assert!(install(&dest, &data, password, "unrelated").is_err());
    assert!(install(&dest, &data[1..], password, &public).is_err());
    assert!(!dest.try_exists()?);
    install(&dest, &data, password, &public)?;
    assert_eq!(*load(&dest, &public)?, seed);
    assert!(install(&dest, &data, password, &public).is_err());
    fs::remove_dir_all(path)?;
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn mac_accepts_only_the_matching_encrypted_windows_backup() -> Result<()> {
    let seed = [83; 32];
    let public = STANDARD.encode(SigningKey::from_bytes(&seed).verifying_key().as_bytes());
    let password = "synthetic passphrase";
    let mut bytes = encrypt(&seed, password)?;
    let opened = decrypt(&bytes, password, &public)?;
    let signer = SigningKey::from_bytes(&opened);
    let message = mac_message("1.0.1", b"PK\x03\x04fixture")?;
    signer
        .verifying_key()
        .verify_strict(message.as_bytes(), &signer.sign(message.as_bytes()))?;
    assert!(decrypt(&bytes, password, "other").is_err());
    assert!(decrypt(&bytes, "wrong", &public).is_err());
    bytes[LENGTH - 1] ^= 1;
    assert!(decrypt(&bytes, password, &public).is_err());
    Ok(())
}
