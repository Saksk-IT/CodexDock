//! Stable update policy and the exact bytes signed by the offline publisher.
//! Native adapters retain their transport and application replacement.
use semver::Version;

mod manifest;
pub use manifest::{Manifest, MAX_MANIFEST};

#[derive(Clone, Copy)]
pub enum Package {
    Windows,
    Mac,
}

impl Package {
    pub const fn target(self) -> &'static str {
        match self {
            Self::Windows => "CodexDock-windows-x86_64",
            Self::Mac => "CodexDock-macos-arm64",
        }
    }

    // Both files are carried on Latest. Their signed versions advance independently.
    pub const fn feed_name(self) -> &'static str {
        match self {
            Self::Windows => "latest.json",
            Self::Mac => "latest-macos-arm64.json",
        }
    }

    pub fn file_name(self, version: &str) -> String {
        let ext = match self {
            Self::Windows => "exe",
            Self::Mac => "zip",
        };
        format!("{}-{version}.{ext}", self.target())
    }

    pub const fn max_bytes(self) -> u64 {
        match self {
            Self::Windows => 64 * 1024 * 1024,
            Self::Mac => 60 * 1024 * 1024,
        }
    }

    pub fn valid_metadata(self, size: u64, digest: &str) -> bool {
        (1..=self.max_bytes()).contains(&size) && valid_digest(digest)
    }

    pub fn valid_container(self, bytes: &[u8]) -> bool {
        let magic: &[u8] = match self {
            Self::Windows => b"MZ",
            Self::Mac => b"PK\x03\x04",
        };
        bytes.starts_with(magic) && bytes.len() as u64 <= self.max_bytes()
    }
}

pub fn stable(version: &Version) -> bool {
    version.pre.is_empty() && version.build.is_empty()
}

pub fn upgrade(next: &Version, current: &Version) -> bool {
    stable(next) && next > current
}

/// The existing Mac reader accepts leading zeroes and at most nine ASCII
/// digits per component. Only compare parsed numbers. Preserve the original
/// spelling in the filename and signature, including any leading zeroes.
pub fn mac_version(raw: &str) -> Option<Version> {
    let mut fields = raw.split('.');
    let mut component = || {
        let s = fields.next()?;
        if !(1..=9).contains(&s.len()) || !s.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        s.parse::<u64>().ok()
    };
    let v = Version::new(component()?, component()?, component()?);
    fields.next().is_none().then_some(v)
}

pub fn valid_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn message(target: &str, version: &str, size: u64, digest: &str) -> String {
    format!("{target}\n{version}\n{size}\n{digest}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_upgrade_and_legacy_numbers() {
        for invalid in [
            "",
            "01.",
            "1.2",
            "1.2.3\n",
            "+1.2.3",
            "1.2.3.4",
            "1.2.1234567890",
            "1.2.３",
        ] {
            assert!(mac_version(invalid).is_none(), "{invalid}");
        }
        let current = Version::new(1, 2, 3);
        assert!(!upgrade(&mac_version("01.002.3").unwrap(), &current));
        assert!(upgrade(&mac_version("1.2.10").unwrap(), &current));
        for v in ["1.2.2", "1.2.4-dev", "1.2.4+build"] {
            assert!(!upgrade(&Version::parse(v).unwrap(), &current));
        }
    }

    #[test]
    fn each_signed_target_retains_its_own_limits_and_encoding() {
        let digest = "ab".repeat(32);
        for target in [Package::Windows, Package::Mac] {
            assert!(target.valid_metadata(target.max_bytes(), &digest));
            assert!(!target.valid_metadata(target.max_bytes() + 1, &digest));
            assert!(!target.valid_metadata(0, &digest));
            assert!(!target.valid_metadata(1, &digest[..63]));
        }
        assert!(!Package::Windows.valid_container(b"PK\x03\x04"));
        assert!(!Package::Mac.valid_container(b"MZ"));
        assert_eq!(
            message(Package::Windows.target(), "1.2.3", 42, &digest),
            format!("CodexDock-windows-x86_64\n1.2.3\n42\n{digest}\n")
        );
        assert_eq!(
            message(Package::Mac.target(), "1.2.3", 43, &digest),
            format!("CodexDock-macos-arm64\n1.2.3\n43\n{digest}\n")
        );
    }
}
