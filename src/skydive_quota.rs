//! Read the separate Plus trial from the same origin as Skydive. Only the
//! normalized trial leaves this module. Ordinary Codex limits drive recovery.
use crate::portable::decode_jwt_payload_value;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io::Read, path::Path, time::Duration};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use zeroize::Zeroizing;

const URL: &str = "https://chatgpt.com/backend-api/wham/usage?source=skydive";
const WEEK: i64 = 7 * 24 * 60 * 60;
// https://help.openai.com/en/articles/20001753-skydive-holiday-promo
// 2027-01-02 10:00 PT. The 60-minute estimate only applies to this offer.
pub(crate) const ENDS_AT: i64 = 1_798_912_800;
const MINUTES: f64 = 60.;
const MAX_BYTES: u64 = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Trial {
    pub remaining: f64,
    // A rounded 100% used can still leave a fraction of a minute.
    pub exhausted: bool,
    pub minutes: u8,
    pub reset_at: Option<i64>,
    // True with no fixed timestamp denotes the rolling pre-use window.
    pub will_reset: Option<bool>,
}

fn parse(raw: &Value, user: &str, account: &str, now: i64) -> Option<Trial> {
    if raw["user_id"] != user
        || raw["account_id"] != account
        || raw["plan_type"] != "plus"
        || now >= ENDS_AT
    {
        return None;
    }
    let rate = &raw["rate_limit"];
    let mut trials = [&rate["primary_window"], &rate["secondary_window"]]
        .into_iter()
        .filter(|w| w["is_trial"] == true);
    let window = trials.next()?;
    if trials.next().is_some() || window["limit_window_seconds"] != WEEK {
        return None;
    }
    let used = window["used_percent"]
        .as_f64()
        .filter(|v| (0.0..=100.0).contains(v))?;
    let exhausted = rate["limit_reached"] == true || (used == 100. && rate["allowed"] != true);
    if !exhausted && rate["allowed"] == false {
        return None;
    }
    let remaining = if exhausted { 0. } else { 100. - used };
    let after = window["reset_after_seconds"]
        .as_i64()
        .filter(|s| (0..=WEEK).contains(s));
    let at = window["reset_at"]
        .as_i64()
        .filter(|t| *t > 0)
        .or_else(|| now.checked_add(after?));
    // Before first use, each read can return a new "now + 7 days" timestamp.
    let pending = remaining == 100.
        && (after == Some(WEEK)
            || (after.is_none() && at.is_some_and(|t| (t - now - WEEK).abs() <= 60)));
    let (reset_at, will_reset) =
        if window["will_reset"] == false || at.is_some_and(|t| t >= ENDS_AT) {
            (None, Some(false))
        } else if pending {
            (None, Some(true))
        } else {
            (at, at.map(|_| true))
        };
    Some(Trial {
        remaining,
        exhausted,
        minutes: (remaining * MINUTES / 100.).round() as u8,
        reset_at,
        will_reset,
    })
}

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
fn access_token<'a>(data: &'a [u8], user: &str, account: &str) -> Option<&'a str> {
    let login: Login = serde_json::from_slice(data).ok()?;
    if login.auth_mode.is_some_and(|m| m != "chatgpt")
        || login.api_key.is_some()
        || login.tokens.account_id != account
    {
        return None;
    }
    let token = login.tokens.access_token;
    let claims = decode_jwt_payload_value(token)?;
    let auth = &claims["https://api.openai.com/auth"];
    if auth["chatgpt_account_id"] != account
        || auth["chatgpt_user_id"]
            .as_str()
            .or_else(|| auth["user_id"].as_str())
            != Some(user)
    {
        return None;
    }
    Some(token)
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

pub(crate) async fn read(
    home: &Path,
    plan: &str,
    user: Option<&str>,
    account: Option<&str>,
    proxy: Option<String>,
) -> Option<Trial> {
    if !plan.eq_ignore_ascii_case("plus") || Utc::now().timestamp() >= ENDS_AT {
        return None;
    }
    let user = user.filter(|s| !s.is_empty())?.to_owned();
    let account = account.filter(|s| !s.is_empty())?.to_owned();
    let home = home.to_owned();
    let job = tokio::task::spawn_blocking(move || {
        let bytes = login_bytes(&home)?;
        let token = access_token(&bytes, &user, &account)?;
        let response = fetch(token, &account, proxy.as_deref())?;
        parse(&response, &user, &account, Utc::now().timestamp())
    });
    tokio::time::timeout(Duration::from_secs(7), job)
        .await
        .ok()?
        .ok()?
}

#[cfg(test)]
mod tests;
