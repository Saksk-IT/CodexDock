//! User-initiated actions only. No account, token, YAML or client state is
//! supplied to GitHub or the optional egress check.
use super::{engine::CORE_HASH, Lease, Route};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read},
    net::IpAddr,
    path::Path,
    time::{Duration, Instant},
};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const DOWNLOAD: &str = "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.33/mihomo-windows-amd64-v1-v1.19.33.zip";
const ARCHIVE_HASH: &str = "fb0b960eff568459502d4ebe53e9cca203053d86ec9024fe935f19615d74d9aa";
const DOWNLOAD_SIZE: u64 = 22_543_530;

fn tls() -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build()
}

pub fn install(root: &Path, archive: Option<&Path>) -> Result<()> {
    ensure!(
        std::env::var_os("CODEXDOCK_MIHOMO").is_none(),
        "当前内核由 CODEXDOCK_MIHOMO 指定，请先取消覆盖"
    );
    let mut bytes = Vec::new();
    if let Some(path) = archive {
        fs::File::open(path)?
            .take(DOWNLOAD_SIZE + 1)
            .read_to_end(&mut bytes)?;
    } else {
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .tls_config(tls())
            .timeout_global(Some(Duration::from_secs(90)))
            .max_redirects(4)
            .build()
            .new_agent();
        agent
            .get(DOWNLOAD)
            .call()
            .context("下载失败，可改用本地官方 ZIP 安装")?
            .into_body()
            .into_reader()
            .take(DOWNLOAD_SIZE + 1)
            .read_to_end(&mut bytes)?;
    }
    install_verified(root, &bytes)
}

fn install_verified(root: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() as u64 == DOWNLOAD_SIZE
            && format!("{:x}", Sha256::digest(bytes)) == ARCHIVE_HASH,
        "压缩包校验失败，请选择 mihomo-windows-amd64-v1-v1.19.33.zip"
    );
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut contents = Vec::new();
    zip.by_name("mihomo-windows-amd64-v1.exe")?
        .take(64 * 1024 * 1024)
        .read_to_end(&mut contents)?;
    ensure!(
        format!("{:x}", Sha256::digest(&contents)) == CORE_HASH,
        "Mihomo 程序校验失败"
    );
    let dir = root.join("proxy-engine");
    fs::create_dir_all(&dir)?;
    crate::transfer::write_atomic(&dir.join("mihomo.exe"), &contents)
        .context("内核写入失败，请先停止使用代理的实例和任务")
}

// Only retry this read-only check. Both attempts use the very same proxy,
// TLS verification and lease, without retrying login or account operations.
fn probe_ip(mut get: impl FnMut() -> Result<String, ureq::Error>) -> Result<IpAddr> {
    use ureq::Error;
    let text = get()
        .or_else(|err| match err {
            Error::Io(_) | Error::Timeout(_) | Error::ConnectionFailed | Error::BodyStalled => {
                get()
            }
            Error::NativeTls(ref cause)
                if cause
                    .to_string()
                    .to_ascii_lowercase()
                    .contains("unexpected eof") =>
            {
                get()
            }
            other => Err(other),
        })
        .map_err(|err| match err {
            Error::Timeout(_) | Error::BodyStalled => {
                anyhow::anyhow!("出口检测超时，请检查节点连接和选路方式")
            }
            Error::NativeTls(_) | Error::Tls(_) => {
                anyhow::anyhow!("出口检测的 TLS 握手失败，请检查节点连接和选路方式")
            }
            Error::StatusCode(status) => anyhow::anyhow!("出口检测服务返回 HTTP {status}"),
            Error::BodyExceedsLimit(_) => anyhow::anyhow!("检测服务未返回有效 IP"),
            _ => anyhow::anyhow!("无法通过所选节点连接检测服务，请检查节点和选路方式"),
        })?;
    text.trim().parse().context("检测服务未返回有效 IP")
}

/// None is an explicit selection of the default network, never a fallback.
pub async fn probe(route: Option<Route>) -> Result<(IpAddr, u128)> {
    let selected = route.is_some();
    let lease = Lease::open(route).await?;
    let proxy = if selected {
        Some(ureq::Proxy::new(
            &lease.endpoint().context("未启动代理")?.url(),
        )?)
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        let _lease = lease;
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .tls_config(tls())
            .proxy(proxy)
            .timeout_global(Some(Duration::from_secs(12)))
            .max_redirects(0)
            .build()
            .new_agent();
        let start = Instant::now();
        let ip = probe_ip(|| {
            agent
                .get("https://api.ipify.org")
                .call()?
                .body_mut()
                .with_config()
                .limit(64)
                .read_to_string()
        })?;
        Ok((ip, start.elapsed().as_millis()))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probe_retries_only_transport_errors_once() {
        let mut replies = [
            Err(ureq::Error::ConnectionFailed),
            Ok(" 203.0.113.1\n".into()),
        ]
        .into_iter();
        assert_eq!(
            probe_ip(|| replies.next().unwrap()).unwrap().to_string(),
            "203.0.113.1"
        );
        for (transient, expected, message) in [(true, 2, "连接"), (false, 1, "HTTP 403")] {
            let mut calls = 0;
            let error = probe_ip(|| {
                calls += 1;
                Err(if transient {
                    ureq::Error::ConnectionFailed
                } else {
                    ureq::Error::StatusCode(403)
                })
            })
            .unwrap_err();
            assert_eq!(calls, expected);
            assert!(error.to_string().contains(message));
        }
        assert!(probe_ip(|| Ok("not-an-ip".to_owned())).is_err());
    }

    #[test]
    fn invalid_archive_cannot_replace_existing_engine() {
        let dir = crate::tests::Sandbox::new();
        fs::create_dir_all(dir.0.join("proxy-engine")).unwrap();
        let exe = dir.0.join("proxy-engine/mihomo.exe");
        fs::write(&exe, b"original").unwrap();
        assert!(install_verified(&dir.0, b"broken").is_err());
        assert_eq!(fs::read(exe).unwrap(), b"original");
    }

    #[test]
    #[ignore = "requires the pinned official Mihomo ZIP at CODEXDOCK_TEST_ZIP"]
    fn official_archive_install() {
        let dir = crate::tests::Sandbox::new();
        let bytes = fs::read(std::env::var_os("CODEXDOCK_TEST_ZIP").unwrap()).unwrap();
        install_verified(&dir.0, &bytes).unwrap();
        let exe = fs::read(dir.0.join("proxy-engine/mihomo.exe")).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(exe)), CORE_HASH);
    }
}
