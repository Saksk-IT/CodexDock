use super::{mac_version, message, stable, Package};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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
        message(&self.target, &self.version, self.size, &self.sha256)
    }

    pub fn read(package: Package, bytes: &[u8], key: &str) -> Result<(Self, Version)> {
        ensure!(bytes.len() as u64 <= MAX_MANIFEST, "更新清单过大");
        let manifest: Self = serde_json::from_slice(bytes).context("无法解析 GitHub 更新清单")?;
        let version = manifest.verify(package, key)?;
        Ok((manifest, version))
    }

    pub fn verify(&self, package: Package, key: &str) -> Result<Version> {
        let version = Version::parse(&self.version).context("更新版本号无效")?;
        ensure!(
            self.target == package.target()
                && stable(&version)
                && (!matches!(package, Package::Mac) || mac_version(&self.version).is_some()),
            "更新清单的平台或正式版本不匹配"
        );
        ensure!(
            package.valid_metadata(self.size, &self.sha256),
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
    pub fn verify_file(&self, package: Package, data: &[u8]) -> Result<()> {
        ensure!(
            self.target == package.target()
                && data.len() as u64 == self.size
                && package.valid_container(data)
                && self.sha256 == format!("{:x}", Sha256::digest(data)),
            "更新文件校验失败，已保留当前版本"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use Package::{Mac, Windows};

    fn signed(platform: Package, version: &str, file: &[u8]) -> (Manifest, String) {
        let signer = SigningKey::from_bytes(&[37; 32]);
        let mut feed = Manifest {
            target: platform.target().into(),
            version: version.into(),
            size: file.len() as u64,
            sha256: format!("{:x}", Sha256::digest(file)),
            signature: String::new(),
        };
        feed.signature = STANDARD.encode(signer.sign(feed.message().as_bytes()).to_bytes());
        (feed, STANDARD.encode(signer.verifying_key().as_bytes()))
    }

    #[test]
    fn feeds_advance_separately_and_never_accept_the_other_platform() {
        assert_eq!(Mac.feed_name(), "latest-macos-arm64.json");
        assert_eq!(Windows.feed_name(), "latest.json");
        for (target, other, version, bytes) in [
            (Mac, Windows, "0.5.17", &b"PK\x03\x04demo"[..]),
            (Windows, Mac, "0.5.15", &b"MZdemo"[..]),
        ] {
            let (feed, key) = signed(target, version, bytes);
            let json = serde_json::to_vec_pretty(&feed).unwrap();
            assert!(Manifest::read(other, &json, &key).is_err());
            let (valid, v) = Manifest::read(target, &json, &key).unwrap();
            assert_eq!(v.to_string(), version);
            assert!(valid.verify_file(target, bytes).is_ok());
            assert!(valid.verify_file(other, bytes).is_err());
            let mut changed = bytes.to_vec();
            *changed.last_mut().unwrap() ^= 1;
            assert!(valid.verify_file(target, &changed).is_err());
        }
    }

    #[test]
    fn reject_invalid_or_edited_feeds_before_offering_an_update() {
        let (feed, key) = signed(Mac, "1.2.3", b"PK\x03\x04test");
        let json = serde_json::to_string(&feed).unwrap();
        for bad in [
            json.replace("1.2.3", "1.2.4"),
            json.replace("\"size\":8", "\"size\":10"),
            json.replace(&feed.sha256, &"0".repeat(64)),
            json.replace(&feed.signature, &STANDARD.encode([0u8; 64])),
            json.replace('{', "{\"url\":\"https://example.invalid/\","),
            json.replace('{', "{\"version\":\"0.0.1\","),
            format!("{json}{}", " ".repeat(MAX_MANIFEST as usize)),
        ] {
            assert!(Manifest::read(Mac, bad.as_bytes(), &key).is_err());
        }
        for bad in ["1.2.3-dev", "2.3.4+test", "1.2.1234567890", "1.2.3/other"] {
            assert!(signed(Mac, bad, b"PK\x03\x04test")
                .0
                .verify(Mac, &key)
                .is_err());
        }
    }
}
