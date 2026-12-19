use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const TARGET: &str = "CodexDock-windows-x86_64";
pub const MAX_EXE: u64 = 64 * 1024 * 1024;
pub const MAX_MANIFEST: u64 = 16 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub target: String,
    pub version: String,
    pub size: u64,
    pub sha256: String,
    pub signature: String,
}

impl Manifest {
    // Sign a stable encoding, independent of JSON whitespace and key order.
    pub fn message(&self) -> String {
        format!(
            "{}\n{}\n{}\n{}\n",
            self.target, self.version, self.size, self.sha256
        )
    }
    pub fn file_name(&self) -> String {
        format!("{TARGET}-{}.exe", self.version)
    }
    pub fn verify(&self, key: &str) -> Result<Version> {
        let version = Version::parse(&self.version).context("更新版本号无效")?;
        ensure!(
            self.target == TARGET && version.pre.is_empty() && version.build.is_empty(),
            "仅支持 Windows x64 的 CodexDock 正式版"
        );
        ensure!(
            (1..=MAX_EXE).contains(&self.size)
                && self.sha256.len() == 64
                && self.sha256.bytes().all(|c| c.is_ascii_hexdigit()),
            "更新清单不完整"
        );
        let bytes = STANDARD.decode(key.trim())?;
        let key = VerifyingKey::try_from(bytes.as_slice())?;
        let invalid = || anyhow::anyhow!("更新签名无效，已拒绝安装");
        let sig = STANDARD.decode(&self.signature).map_err(|_| invalid())?;
        key.verify_strict(
            self.message().as_bytes(),
            &Signature::from_slice(&sig).map_err(|_| invalid())?,
        )
        .map_err(|_| invalid())?;
        Ok(version)
    }
    pub fn verify_exe(&self, data: &[u8]) -> Result<()> {
        ensure!(
            data.len() as u64 == self.size
                && data.starts_with(b"MZ")
                && self.sha256 == format!("{:x}", Sha256::digest(data)),
            "更新文件校验失败，已保留当前版本"
        );
        Ok(())
    }
}
