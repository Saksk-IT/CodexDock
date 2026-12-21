use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;

#[cfg(windows)]
#[test]
fn reads_the_bound_profile_and_checks_the_returned_trial() {
    use codexdock_core::skydive::ENDS_AT;
    let at = ENDS_AT - 10 * 86400;
    let root = crate::tests::Sandbox::new();
    let mut account = crate::tests::account(0);
    account.login_dir = Some("instances/bound".into());
    let home = account.home(&root.0);
    fs::create_dir_all(&home).unwrap();
    let claims =
        json!({"https://api.openai.com/auth":{"user_id":"user","chatgpt_account_id":"team"}});
    let fake = format!("test.{}.fake", URL_SAFE_NO_PAD.encode(claims.to_string()));
    let login = json!({"auth_mode":"chatgpt","OPENAI_API_KEY":null,
        "tokens":{"account_id":"team","access_token":fake}});
    fs::write(home.join("auth.json"), login.to_string()).unwrap();
    let query = Query::new("Plus", Some("user"), Some("team"), at).unwrap();
    let response = json!({"account_id":"team","user_id":"user","plan_type":"plus",
        "rate_limit":{"allowed":true,"primary_window":{
            "is_trial":true,"limit_window_seconds":604800,"used_percent":18,"reset_after_seconds":3600}}});
    let trial = read_profile(
        &home,
        &query,
        |token, id| {
            assert!(token == fake && id == "team");
            Some(response.clone())
        },
        || at,
    )
    .unwrap();
    assert_eq!(
        (trial.remaining, trial.minutes, trial.reset_at),
        (82., 49, Some(at + 3600))
    );
    let mut wrong = response;
    wrong["account_id"] = json!("other");
    assert!(read_profile(&home, &query, |_, _| Some(wrong), || at).is_none());
    fs::remove_file(home.join("auth.json")).unwrap();
    assert!(read_profile(&home, &query, |_, _| panic!("missing login"), || at).is_none());
}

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
