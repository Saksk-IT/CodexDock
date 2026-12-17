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

pub async fn probe(route: Route) -> Result<String> {
    let lease = Lease::open(Some(route)).await?;
    let proxy = ureq::Proxy::new(&lease.endpoint().context("未启动代理")?.url())?;
    tokio::task::spawn_blocking(move || {
        let _lease = lease;
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .tls_config(tls())
            .proxy(Some(proxy))
            .timeout_global(Some(Duration::from_secs(12)))
            .max_redirects(0)
            .build()
            .new_agent();
        let start = Instant::now();
        let mut text = String::new();
        agent
            .get("https://api.ipify.org")
            .call()
            .context("出口检测失败，请检查节点或稍后重试")?
            .into_body()
            .into_reader()
            .take(65)
            .read_to_string(&mut text)?;
        let ip: IpAddr = text.trim().parse().context("检测服务未返回有效 IP")?;
        Ok(format!("{}  ·  {} ms", ip, start.elapsed().as_millis()))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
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
