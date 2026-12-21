//! Read the separate Plus trial from the same origin as Skydive. Only the
//! normalized trial leaves this module. Ordinary Codex limits drive recovery.
use crate::portable::decode_jwt_payload_value;
use chrono::Utc;
use codexdock_core::skydive::{Query, Trial};
use serde::Deserialize;
use serde_json::Value;
use std::{fs, io::Read, path::Path, time::Duration};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use zeroize::Zeroizing;

#[cfg(windows)]
mod windows_proxy;

const URL: &str = "https://chatgpt.com/backend-api/wham/usage?source=skydive";
const MAX_BYTES: u64 = 512 * 1024;

#[derive(Deserialize)]
struct Login<'a> {
    auth_mode: Option<&'a str>,
    #[serde(rename = "OPENAI_API_KEY")]
    api_key: Option<&'a str>,
    #[serde(borrow)]
    tokens: Tokens<'a>,
}

#[derive(Deserialize)]
struct Tokens<'a> {
    account_id: &'a str,
    access_token: &'a str,
}

// Only borrow the current access token. Never refresh or send a login file.
fn access_token<'a>(data: &'a [u8], query: &Query) -> Option<&'a str> {
    let login: Login = serde_json::from_slice(data).ok()?;
    if login.auth_mode.is_some_and(|m| m != "chatgpt")
        || login.api_key.is_some()
        || login.tokens.account_id != query.account()
    {
        return None;
    }
    let token = login.tokens.access_token;
    let claims = decode_jwt_payload_value(token)?;
    query.matches(&claims).then_some(token)
}

fn login_bytes(home: &Path) -> Option<Zeroizing<Vec<u8>>> {
    if !home.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let path = home.join("auth.json");
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return None;
        }
    }
    let mut bytes = Zeroizing::new(Vec::new());
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
}

fn fetch(token: &str, account: &str, proxy: Option<&str>) -> Option<Value> {
    let mut config = ureq::Agent::config_builder()
        .user_agent(concat!("CodexDock/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(6)))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        );
    if let Some(route) = proxy {
        config = config.proxy(if route == "direct" {
            None
        } else {
            Some(ureq::Proxy::new(route).ok()?)
        });
    }
    let auth = Zeroizing::new(format!("Bearer {token}"));
    let mut header = ureq::http::HeaderValue::from_str(&auth).ok()?;
    header.set_sensitive(true);
    let response = config
        .build()
        .new_agent()
        .get(URL)
        .header("Authorization", header)
        .header("ChatGPT-Account-ID", account)
        .header("Accept", "application/json")
        .header("Cache-Control", "no-cache")
        .call()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = Zeroizing::new(Vec::new());
    response
        .into_body()
        .into_reader()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn read_profile(
    home: &Path,
    query: &Query,
    request: impl FnOnce(&str, &str) -> Option<Value>,
    now: impl FnOnce() -> i64,
) -> Option<Trial> {
    let bytes = login_bytes(home)?;
    let token = access_token(&bytes, query)?;
    let response = request(token, query.account())?;
    query.parse(&response, now())
}

pub(crate) async fn read(
    home: &Path,
    plan: &str,
    user: Option<&str>,
    account: Option<&str>,
    proxy: Option<String>,
) -> Option<Trial> {
    let query = Query::new(plan, user, account, Utc::now().timestamp())?;
    let home = home.to_owned();
    let job = async move {
        // Include system proxy discovery in the same deadline. A slow lookup
        // must not start a new request after the account job has finished.
        #[cfg(windows)]
        let proxy = windows_proxy::resolve(proxy).await.ok()?;
        tokio::task::spawn_blocking(move || {
            read_profile(
                &home,
                &query,
                |token, account| fetch(token, account, proxy.as_deref()),
                || Utc::now().timestamp(),
            )
        })
        .await
        .ok()?
    };
    tokio::time::timeout(Duration::from_secs(7), job)
        .await
        .ok()?
}

#[cfg(test)]
mod tests;
