//! Fixed public endpoints. No GitHub login, account data or instance proxy.
use anyhow::{ensure, Context, Result};
use codexdock_core::release::{Manifest, Package::Windows};
use std::{io::Read, time::Duration};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub const RELEASES: &str = "https://github.com/Saksk-IT/CodexDock/releases";

pub fn latest_url() -> String {
    format!("{RELEASES}/latest/download/{}", Windows.feed_name())
}

// Called only after verifying the stable version. A newer release becoming
// Latest mid-download cannot silently change the selected executable.
pub fn exe_url(manifest: &Manifest) -> String {
    format!(
        "{RELEASES}/download/v{}/{}",
        manifest.version,
        Windows.file_name(&manifest.version)
    )
}

pub fn fetch(url: &str, limit: u64, report: impl FnMut(u64)) -> Result<Vec<u8>> {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(120)))
        .max_redirects(5)
        .user_agent(concat!("CodexDock/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent();
    let response = agent
        .get(url)
        .header("Cache-Control", "no-cache")
        .call()
        .context("无法从 GitHub 获取更新，请检查网络或稍后重试")?;
    ensure!(
        response.status().as_u16() == 200,
        "GitHub 没有返回完整文件，请稍后重试"
    );
    read_bounded(response.into_body().into_reader(), limit, report)
}

fn read_bounded(mut reader: impl Read, limit: u64, mut report: impl FnMut(u64)) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    let mut last = 0;
    loop {
        let n = reader
            .read(&mut buf)
            .context("从 GitHub 下载更新中断，请稍后重试")?;
        if n == 0 {
            return Ok(bytes);
        }
        bytes.extend_from_slice(&buf[..n]);
        let count = bytes.len() as u64;
        ensure!(count <= limit, "更新文件过大");
        let percent = count * 100 / limit;
        if percent > last {
            report(percent);
            last = percent;
        }
    }
}

#[test]
fn caps_responses_without_content_length() {
    let mut progress = Vec::new();
    assert_eq!(
        read_bounded(&b"1234"[..], 4, |n| progress.push(n)).unwrap(),
        b"1234"
    );
    assert_eq!(progress, [100]);
    assert!(read_bounded(&b"12345"[..], 4, |_| {}).is_err());
}
