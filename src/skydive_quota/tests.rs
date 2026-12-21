use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;

const AT: i64 = ENDS_AT - 2 * WEEK;

fn sample() -> Value {
    json!({
        "user_id": "test-user", "account_id": "test-workspace", "plan_type": "plus",
        "rate_limit": {
            "allowed": true, "limit_reached": false,
            "primary_window": {
                "is_trial": true, "used_percent": 18, "limit_window_seconds": WEEK,
                "reset_at": AT + 3600, "reset_after_seconds": 3600, "will_reset": true
            },
            "secondary_window": null
        }
    })
}

fn trial(data: &Value) -> Option<Trial> {
    parse(data, "test-user", "test-workspace", AT)
}

#[test]
fn trial_snapshot_excludes_identity_and_does_not_depend_on_codex() {
    let mut data = sample();
    let window = data["rate_limit"]["primary_window"].take();
    data["rate_limit"]["secondary_window"] = window;
    data["rate_limit"]["primary_window"] = json!({"used_percent":100,"limit_window_seconds":18000});
    let result = trial(&data).unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        json!({
            "remaining":82.0, "exhausted":false, "minutes":49, "resetAt":AT+3600, "willReset":true
        })
    );
}

#[test]
fn no_trial_cannot_look_like_an_unused_trial() {
    let mut data = sample();
    assert!(parse(&data, "different", "test-workspace", AT).is_none());
    assert!(parse(&data, "test-user", "other", AT).is_none());
    assert!(parse(&data, "test-user", "test-workspace", ENDS_AT).is_none());
    data["plan_type"] = json!("pro");
    assert!(trial(&data).is_none());
    data = sample();
    data["rate_limit"]["secondary_window"] = data["rate_limit"]["primary_window"].clone();
    assert!(trial(&data).is_none());
    for (key, invalid) in [
        ("used_percent", Value::Null),
        ("used_percent", json!("0")),
        ("used_percent", json!(-0.1)),
        ("used_percent", json!(100.1)),
        ("is_trial", json!(false)),
        ("is_trial", Value::Null),
        ("limit_window_seconds", json!(18000)),
    ] {
        let mut data = sample();
        data["rate_limit"]["primary_window"][key] = invalid;
        assert!(trial(&data).is_none());
    }
}

#[test]
fn distinguishes_floating_start_fixed_reset_and_last_week() {
    let mut data = sample();
    for delta in [0, 60] {
        let w = &mut data["rate_limit"]["primary_window"];
        w["used_percent"] = json!(0);
        w["reset_after_seconds"] = json!(WEEK);
        w["reset_at"] = json!(AT + delta + WEEK);
        let q = parse(&data, "test-user", "test-workspace", AT + delta).unwrap();
        assert_eq!(
            (q.remaining, q.minutes, q.reset_at, q.will_reset),
            (100., 60, None, Some(true))
        );
    }
    let w = &mut data["rate_limit"]["primary_window"];
    w["reset_after_seconds"] = json!(1200);
    w["reset_at"] = Value::Null;
    assert_eq!(trial(&data).unwrap().reset_at, Some(AT + 1200));
    data["rate_limit"]["primary_window"]["reset_after_seconds"] = Value::Null;
    assert_eq!(trial(&data).unwrap().will_reset, None);
    data["rate_limit"]["primary_window"]["reset_at"] = json!(ENDS_AT);
    assert_eq!(trial(&data).unwrap().will_reset, Some(false));
    data["rate_limit"]["primary_window"]["reset_at"] = json!(AT + 100);
    data["rate_limit"]["primary_window"]["will_reset"] = json!(false);
    let q = trial(&data).unwrap();
    assert_eq!((q.reset_at, q.will_reset), (None, Some(false)));
}

#[test]
fn distinguishes_restricted_and_rounded_usage_from_exhaustion() {
    let mut data = sample();
    data["rate_limit"]["allowed"] = json!(false);
    data["rate_limit"]["primary_window"]["used_percent"] = json!(0);
    assert!(trial(&data).is_none());
    data["rate_limit"]["allowed"] = json!(true);
    data["rate_limit"]["primary_window"]["used_percent"] = json!(100);
    let q = trial(&data).unwrap();
    assert_eq!((q.remaining, q.exhausted), (0., false));
    data["rate_limit"]["limit_reached"] = json!(true);
    assert!(trial(&data).unwrap().exhausted);
}

#[test]
fn rounds_estimates_and_honors_exhaustion() {
    let mut data = sample();
    data["rate_limit"]["primary_window"]["used_percent"] = json!(87.5);
    let q = trial(&data).unwrap();
    assert_eq!((q.remaining, q.minutes), (12.5, 8));
    data["rate_limit"]["limit_reached"] = json!(true);
    let q = trial(&data).unwrap();
    assert_eq!(
        (q.remaining, q.minutes, q.reset_at),
        (0., 0, Some(AT + 3600))
    );
}

#[test]
fn rejects_replaced_logins_before_sending_a_request() {
    let claims = json!({"https://api.openai.com/auth":{"chatgpt_user_id":"user","chatgpt_account_id":"workspace"}});
    let fake = format!("test.{}.fake", URL_SAFE_NO_PAD.encode(claims.to_string()));
    let mut login =
        json!({"auth_mode":"chatgpt","tokens":{"access_token":fake,"account_id":"workspace"}});
    let valid = |data: &Value, user: &str, account: &str| {
        access_token(data.to_string().as_bytes(), user, account).is_some()
    };
    assert!(valid(&login, "user", "workspace"));
    assert!(!valid(&login, "other", "workspace"));
    assert!(!valid(&login, "user", "other"));
    login["tokens"]["account_id"] = json!("other");
    assert!(!valid(&login, "user", "other"));
    assert!(!valid(&login, "user", "workspace"));
    login["tokens"]["account_id"] = json!("workspace");
    login["auth_mode"] = json!("apiKey");
    assert!(!valid(&login, "user", "workspace"));
}
