//! Wire format for the local CLI. Process ownership, deadlines, login flows
//! and how a diagnostic is displayed remain with the calling adapter.
use serde_json::{json, Value};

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
