//! Wire format for the local CLI. Process ownership, deadlines, login flows
//! and how a diagnostic is displayed remain with the calling adapter.
use serde_json::{json, Value};

/// Borrow exactly the identity fields used by the two adapters, preserving
/// original spelling for native identity checks.
pub struct Identity<'a> {
    pub email: &'a str,
    pub user: Option<&'a str>,
    pub plan: Option<&'a str>,
    pub workspace: Option<&'a str>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum IdentityError {
    SignedOut,
    Unsupported,
    MissingEmail,
}

pub fn identity(response: &Value) -> Result<Identity<'_>, IdentityError> {
    let account = &response["account"];
    if account.is_null() {
        return Err(IdentityError::SignedOut);
    }
    if account["type"] != "chatgpt" {
        return Err(IdentityError::Unsupported);
    }
    let email = account["email"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(IdentityError::MissingEmail)?;
    Ok(Identity {
        email,
        user: response["userId"].as_str(),
        plan: account["planType"].as_str(),
        workspace: account["workspaceName"].as_str(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Login,
    InitializationTimeout,
    Timeout,
    Transport,
    Other,
}

/// Classify locally before crossing an adapter or logging boundary.
pub fn failure(method: &str, message: &str) -> Failure {
    let msg = message.to_ascii_lowercase();
    if msg.split(|c: char| !c.is_ascii_digit()).any(|s| s == "401")
        || [
            "unauthorized",
            "not authenticated",
            "login required",
            "invalid_grant",
            "refresh_token_expired",
            "refresh_token_reused",
            "refresh_token_invalidated",
            "invalid_refresh_token",
            "refresh token was revoked",
            "refresh token has expired",
        ]
        .iter()
        .any(|pattern| msg.contains(pattern))
    {
        return Failure::Login;
    }
    let category = crate::diagnostics::category(&msg);
    match (method, category) {
        ("initialize", "timeout") => Failure::InitializationTimeout,
        ("initialize", _) => Failure::Other,
        (_, "timeout") => Failure::Timeout,
        (_, "dns" | "refused" | "reset" | "tls" | "unreachable" | "proxy") => Failure::Transport,
        _ if msg.contains("error sending request") || msg.contains("connection failed") => {
            Failure::Transport
        }
        _ => Failure::Other,
    }
}

pub struct Request {
    pub method: &'static str,
    params: Value,
}

impl Request {
    pub fn new(method: &'static str, params: Value) -> Self {
        Self { method, params }
    }

    pub fn initialize(version: &str) -> Self {
        Self::new(
            "initialize",
            json!({
                "clientInfo":{"name":"codexdock","title":"CodexDock","version":version},
                "capabilities":{"experimentalApi":true,"requestAttestation":false}
            }),
        )
    }

    pub fn account(refresh: bool) -> Self {
        Self::new("account/read", json!({"refreshToken":refresh}))
    }

    pub fn limits() -> Self {
        Self::new("account/rateLimits/read", Value::Null)
    }

    pub fn usage() -> Self {
        Self::new("account/usage/read", json!({}))
    }

    pub fn redeem(key: &str) -> Self {
        Self::new(
            "account/rateLimitResetCredit/consume",
            json!({"idempotencyKey":key}),
        )
    }

    pub fn login() -> Self {
        Self::new("account/login/start", json!({"type":"chatgpt"}))
    }

    pub fn message(self, sequence: &mut u32) -> Value {
        *sequence += 1;
        json!({"id":*sequence, "method":self.method, "params":self.params})
    }
}

pub fn initialized() -> Value {
    json!({"method":"initialized"})
}

pub fn line(message: &Value) -> serde_json::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(message)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResponsePolicy {
    RequireResult,
    AllowMissingResult,
}

/// Notification and reply IDs can interleave. Raw errors are for in-process
/// categorization only. Do not serialize, display or log the error value.
pub fn response(
    mut msg: Value,
    sequence: u32,
    policy: ResponsePolicy,
) -> Option<Result<Value, Value>> {
    if msg["id"] != sequence
        || (policy == ResponsePolicy::RequireResult && msg.get("method").is_some())
    {
        return None;
    }
    if let Some(error) = msg.get_mut("error") {
        return Some(Err(error.take()));
    }
    match msg.get_mut("result") {
        Some(value) => Some(Ok(value.take())),
        None if policy == ResponsePolicy::AllowMissingResult => Some(Ok(Value::Null)),
        None => Some(Err(Value::Null)),
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum Redemption {
    Reset,
    NothingToReset,
    NoCredit,
    AlreadyRedeemed,
}

pub fn redemption(result: &Value) -> Option<Redemption> {
    match result["outcome"].as_str()? {
        "reset" => Some(Redemption::Reset),
        "nothingToReset" => Some(Redemption::NothingToReset),
        "noCredit" => Some(Redemption::NoCredit),
        "alreadyRedeemed" => Some(Redemption::AlreadyRedeemed),
        _ => None,
    }
}

/// Preserve the distinction between a missing series and a valid empty one.
/// Presentation layers choose a sorted map or a chronological list.
pub fn daily(usage: &Value) -> Option<impl Iterator<Item = (&str, u64)>> {
    Some(
        usage["dailyUsageBuckets"]
            .as_array()?
            .iter()
            .filter_map(|row| {
                Some((
                    row["startDate"].as_str()?.get(..10)?,
                    row["tokens"].as_u64()?,
                ))
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ResponsePolicy::*;

    #[test]
    fn replies_are_correlated_and_errors_are_not_results() {
        let mut id = 0;
        let first = Request::initialize("1.2.3").message(&mut id);
        assert_eq!(first["params"]["clientInfo"]["version"], "1.2.3");
        assert!(line(&first).unwrap().ends_with(b"\n"));
        let request = Request::account(false).message(&mut id);
        assert_eq!(request["id"], 2);
        assert_eq!(request["params"]["refreshToken"], false);
        for policy in [RequireResult, AllowMissingResult] {
            assert!(response(json!({"id":1,"result":true}), id, policy).is_none());
            assert!(
                response(json!({"id":2,"error":null,"result":true}), id, policy)
                    .unwrap()
                    .is_err()
            );
            assert_eq!(
                response(json!({"id":2,"result":12}), id, policy),
                Some(Ok(json!(12)))
            );
        }
        assert!(response(json!({"id":2,"method":"notify"}), id, RequireResult).is_none());
        assert_eq!(
            response(json!({"id":2}), id, AllowMissingResult),
            Some(Ok(Value::Null))
        );
        assert!(response(json!({"id":2}), id, RequireResult)
            .unwrap()
            .is_err());
    }

    #[test]
    fn credit_and_usage_do_not_guess_at_missing_data() {
        assert_eq!(
            redemption(&json!({"outcome":"alreadyRedeemed"})),
            Some(Redemption::AlreadyRedeemed)
        );
        assert_eq!(redemption(&json!({"outcome":"pending"})), None);
        assert!(daily(&json!({})).is_none());
        let usage = json!({"dailyUsageBuckets":[
            {"startDate":"2026-01-01T00:00:00Z","tokens":9},
            {"startDate":"bad","tokens":7},
            {"startDate":"2026-01-02","tokens":-1}
        ]});
        assert_eq!(
            daily(&usage).unwrap().collect::<Vec<_>>(),
            [("2026-01-01", 9)]
        );
    }
}

#[test]
fn chat_identity_requires_account_kind_and_keeps_native_spelling() {
    let result = json!({"userId":"user","account":{"type":"chatgpt","email":"Alias@Example.invalid","workspaceName":" Team "}});
    let who = identity(&result).unwrap();
    assert_eq!(who.email, "Alias@Example.invalid");
    assert_eq!(who.user, Some("user"));
    assert_eq!(who.workspace, Some(" Team "));
    assert!(who.plan.is_none());
    assert!(matches!(
        identity(&Value::Null),
        Err(IdentityError::SignedOut)
    ));
    assert!(matches!(
        identity(&json!({"account":{"type":"apiKey"}})),
        Err(IdentityError::Unsupported)
    ));
    assert!(matches!(
        identity(&json!({"account":{"type":"chatgpt","email":""}})),
        Err(IdentityError::MissingEmail)
    ));
}

#[test]
fn transport_diagnostics_use_fixed_categories_and_exact_http_status() {
    assert_eq!(failure("account/read", "error 401"), Failure::Login);
    assert_eq!(failure("account/read", "port 4010"), Failure::Other);
    assert_eq!(
        failure("account/read", "REFRESH_TOKEN_REUSED"),
        Failure::Login
    );
    assert_eq!(failure("account/read", "timeout"), Failure::Timeout);
    assert_eq!(
        failure("initialize", "timeout"),
        Failure::InitializationTimeout
    );
    assert_eq!(failure("initialize", "connection failed"), Failure::Other);
}
