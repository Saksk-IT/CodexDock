use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;

#[test]
fn rejects_replaced_logins_before_sending_a_request() {
    let claims = json!({"https://api.openai.com/auth":{"chatgpt_user_id":"user","chatgpt_account_id":"workspace"}});
    let fake = format!("test.{}.fake", URL_SAFE_NO_PAD.encode(claims.to_string()));
    let mut login =
        json!({"auth_mode":"chatgpt","tokens":{"access_token":fake,"account_id":"workspace"}});
    let valid = |data: &Value, user: &str, account: &str| {
        let query = Query::new("plus", Some(user), Some(account), 0).unwrap();
        access_token(data.to_string().as_bytes(), &query).is_some()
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
