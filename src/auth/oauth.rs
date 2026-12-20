//! Authorization code flow for the Codex public client. The verifier never
//! leaves the worker except in the HTTPS request to the fixed token endpoint.
use super::Entry;
#[cfg(windows)]
use super::{Dialog, Endpoint, Progress, TIMEOUT};
use anyhow::{anyhow, ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{io::Read, time::Duration};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use zeroize::Zeroizing;

const CLIENT: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
const SCOPE: &str = "openid profile email offline_access api.connectors.read api.connectors.invoke";
const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";

#[cfg(all(test, windows))]
pub(crate) fn verify_cli_link(url: &str) {
    use std::collections::HashMap;
    let parse = |raw: &str| {
        form_urlencoded::parse(raw.split_once('?').unwrap().1.as_bytes())
            .into_owned()
            .collect::<HashMap<_, _>>()
    };
    let cli = parse(url);
    let ours = parse(
        &entry("http://127.0.0.1:1455/auth/callback", &random().unwrap())
            .unwrap()
            .url,
    );
    for key in [
        "response_type",
        "client_id",
        "redirect_uri",
        "code_challenge_method",
        "scope",
    ] {
        assert!(
            cli.get(key) == ours.get(key),
            "different authorization parameter {key}"
        );
    }
}

pub(super) fn random() -> Result<Zeroizing<String>> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut()).map_err(|_| anyhow!("无法创建随机授权凭据"))?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(bytes.as_slice())))
}

pub(super) fn entry(redirect: &str, verifier: &str) -> Result<Entry> {
    let state = random()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let query = form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("response_type", "code"),
            ("client_id", CLIENT),
            ("redirect_uri", redirect),
            ("scope", SCOPE),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("id_token_add_organizations", "true"),
            ("codex_cli_simplified_flow", "true"),
            ("originator", "codexdock"),
            ("state", &state),
        ])
        .finish();
    Entry::parse(&format!("https://auth.openai.com/oauth/authorize?{query}"))
}

#[cfg(windows)]
impl Dialog {
    pub async fn authorize(&mut self, proxy: Option<Endpoint>) -> Result<Value> {
        let verifier = random()?;
        let (redirect, callback) = {
            let server = self.callbacks.listen()?;
            let redirect = server.redirect();
            let entry = entry(&redirect, &verifier)?;
            let mut external = server.register(&entry);
            self.progress
                .send(Progress::Ready(entry, proxy))
                .map_err(|_| anyhow!("授权已取消"))?;
            let callback = tokio::time::timeout(TIMEOUT, async {
                tokio::select! {
                    value = self.callback.recv() => value,
                    value = &mut external.rx => value.ok(),
                }
            })
            .await
            .context("授权超时，请重试")?
            .context("已取消授权")?;
            (redirect, callback)
        }; // Unregister even while an exchange or account check is in flight.
        let code = callback.code.context("授权已取消或失败")?;
        self.progress
            .send(Progress::Checking)
            .map_err(|_| anyhow!("授权已取消"))?;
        #[cfg(test)]
        if let Some(exchange) = self.callbacks.mock_exchange {
            return Ok(exchange(&code));
        }
        tokio::task::spawn_blocking(move || {
            let proxy = proxy.map(|endpoint| endpoint.url());
            exchange(proxy.as_deref(), &redirect, &verifier, &code)
        })
        .await
        .context("授权请求已中断")?
    }
}

pub(super) fn exchange(
    proxy: Option<&str>,
    redirect: &str,
    verifier: &str,
    code: &str,
) -> Result<Value> {
    let mut config = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(30)))
        .max_redirects(0);
    if let Some(endpoint) = proxy {
        config = config.proxy(if endpoint == "direct" {
            None
        } else {
            Some(ureq::Proxy::new(endpoint)?)
        });
    }
    let body = Zeroizing::new(
        form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("grant_type", "authorization_code"),
                ("client_id", CLIENT),
                ("code", code),
                ("redirect_uri", redirect),
                ("code_verifier", verifier),
            ])
            .finish(),
    );
    let response = config
        .build()
        .new_agent()
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(body.as_bytes())
        .map_err(|_| anyhow!("授权请求未完成，请检查网络或重新授权"))?;
    ensure!(response.status().is_success(), "授权未完成，请重试");
    let mut bytes = Zeroizing::new(Vec::new());
    const MAX: u64 = 128 * 1024;
    response
        .into_body()
        .into_reader()
        .take(MAX + 1)
        .read_to_end(&mut bytes)
        .context("无法读取授权结果")?;
    ensure!(bytes.len() as u64 <= MAX, "授权响应过大");
    serde_json::from_slice(&bytes).map_err(|_| anyhow!("无法解析授权结果"))
}
