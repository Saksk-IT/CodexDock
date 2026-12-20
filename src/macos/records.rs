//! Portable record parsing is also exercised by local Windows tests.
//! Identity hints only help identify duplicates. The CLI verifies sign-in.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

use crate::portable::{
    self, apply_portable_account_metadata, decode_jwt_payload_value,
    extract_codex_tokens_from_value, read_json_string, CodexPortableAccountMetadata,
    PortableRecord,
};

// Keep credentials out of Debug, the instances database and application logs.
#[derive(Default)]
pub(super) struct Entry {
    pub name: String,
    // The Windows regression target also compiles the portable parser to
    // exercise cross-platform fixtures.  The merge policy is only used by
    // the native macOS installer, so keep the field quiet in that build.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub name_explicit: bool,
    pub email: Option<String>,
    pub tags: Vec<String>,
    pub group: String,
    pub note: String,
    pub flagged: bool,
    pub auth: Option<Value>,
    // Imported private fields are returned once to the Swift keychain bridge.
    // They are never written into the catalog or auth.json by the Mac helper.
    pub password: Option<String>,
    pub two_factor_secret: Option<String>,
}

pub(super) fn parse(raw: &str) -> Result<Vec<Entry>> {
    let raw = raw.trim_start_matches('\u{feff}').trim();
    let values = match serde_json::from_str(raw) {
        Ok(Value::Array(list)) => list,
        Ok(mut obj @ Value::Object(_)) if obj["accounts"].is_array() => {
            obj["accounts"].as_array_mut().map(std::mem::take).unwrap()
        }
        Ok(obj @ Value::Object(_)) => vec![obj],
        _ => portable::parse_line_delimited_json_values(raw)
            .ok()
            .flatten()
            .context("请选择有效的账号 JSON 或 JSONL 文件")?,
    };
    ensure!(
        (1..=500).contains(&values.len()),
        "每次请选择 1 至 500 个账号"
    );
    values
        .iter()
        .enumerate()
        .map(|(n, row)| info(row).with_context(|| format!("第 {} 个账号格式无效", n + 1)))
        .collect()
}

pub(super) fn contacts(text: &str) -> Result<Vec<Entry>> {
    let mut rows = Vec::new();
    for (line, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if raw.trim().is_empty() {
            continue;
        }
        ensure!(rows.len() < 500, "每次最多输入 500 个邮箱");
        let name = email_address(raw).with_context(|| format!("第 {} 行无效", line + 1))?;
        rows.push(Entry {
            email: Some(name.clone()),
            name,
            ..Entry::default()
        });
    }
    ensure!(!rows.is_empty(), "请填写邮箱地址");
    Ok(rows)
}

pub(super) fn email_address(raw: &str) -> Result<String> {
    let email = raw.trim().to_lowercase();
    ensure!(
        email.chars().count() <= 64
            && !email.contains("----")
            && email.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty()
                    && !local.starts_with('.')
                    && !local.ends_with('.')
                    && !local.contains("..")
                    && local
                        .chars()
                        .all(|c| c.is_alphanumeric() || ".!#$%&'*+/=?^_~{}|-".contains(c))
                    && domain.contains('.')
                    && domain.split('.').all(|part| {
                        !part.is_empty()
                            && !part.starts_with('-')
                            && !part.ends_with('-')
                            && part.chars().all(|c| c.is_alphanumeric() || c == '-')
                    })
            }),
        "请输入有效的邮箱地址，每行一个，最多 64 个字符。请勿包含密码或验证码。"
    );
    Ok(email)
}

fn private_string(row: &Value, keys: &[&str], max: usize, label: &str) -> Result<Option<String>> {
    let mut result: Option<String> = None;
    for key in keys {
        let Some(value) = row.get(*key) else { continue };
        if value.is_null() {
            continue;
        }
        let Some(text) = value.as_str() else {
            anyhow::bail!("{label}必须是字符串");
        };
        ensure!(
            text.chars().count() <= max && !text.contains('\0'),
            "{label}过长或包含无效字符"
        );
        if text.is_empty() {
            continue;
        }
        if let Some(current) = &result {
            ensure!(
                current == text,
                "同一账号的{label}不一致，请保留一份资料后重试"
            );
        } else {
            result = Some(text.to_owned());
        }
    }
    Ok(result)
}

pub(super) fn info(row: &Value) -> Result<Entry> {
    let password = private_string(row, &["account_password", "accountPassword"], 4096, "密码")?;
    let two_factor_secret = private_string(
        row,
        &[
            "two_factor_secret",
            "twoFactorSecret",
            "totp_secret",
            "totpSecret",
            "otp_secret",
        ],
        1024,
        "2FA 密钥",
    )?;
    let name_explicit = ["account_name", "accountName", "name"]
        .iter()
        .any(|key| read_json_string(row, &[*key]).is_some());
    let metadata = CodexPortableAccountMetadata::from_value(row);
    let mut details = PortableRecord::default();
    apply_portable_account_metadata(&mut details, &metadata);
    let mut entry = Entry {
        group: metadata
            .group_name
            .unwrap_or_default()
            .chars()
            .take(48)
            .collect(),
        note: read_json_string(row, &["account_note", "accountNote", "note", "remark"])
            .unwrap_or_default()
            .chars()
            .take(500)
            .collect(),
        flagged: details
            .tags
            .as_ref()
            .is_some_and(|tags| tags.iter().any(|t| t == "降智")),
        tags: super::settings::normalize_tags(details.tags.unwrap_or_default())?,
        password,
        two_factor_secret,
        name_explicit,
        ..Entry::default()
    };
    let supplied = read_json_string(row, &["email", "account_email", "accountEmail"]);
    if [
        "tokens",
        "access_token",
        "accessToken",
        "id_token",
        "idToken",
        "refresh_token",
        "refreshToken",
        "OPENAI_API_KEY",
        "api_key",
        "apiKey",
        "personal_access_token",
    ]
    .iter()
    .all(|k| row[k].is_null())
    {
        entry.name = email_address(&supplied.context("缺少邮箱或完整的 ChatGPT 授权")?)?;
        entry.email = Some(entry.name.clone());
        return Ok(entry);
    }
    let (tokens, account) = extract_codex_tokens_from_value(row)
        .context("缺少完整的 ChatGPT 授权，请导出带登录态的文件")?;
    let claims = decode_jwt_payload_value(&tokens.id_token).unwrap_or_default();
    let claimed = read_json_string(&claims, &["email"]);
    if let (Some(label), Some(actual)) = (&supplied, &claimed) {
        ensure!(
            label.eq_ignore_ascii_case(actual),
            "文件中的邮箱与登录资料不一致"
        );
    }
    let account = account.or_else(|| {
        read_json_string(
            &claims["https://api.openai.com/auth"],
            &["chatgpt_account_id"],
        )
    });
    entry.email = claimed
        .as_ref()
        .or(supplied.as_ref())
        .map(|s| s.trim().to_lowercase());
    let name = details
        .account_name
        .or_else(|| read_json_string(row, &["name"]))
        .or(supplied)
        .or(claimed)
        .unwrap_or_else(|| "导入账号".into());
    entry.name = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(55)
        .collect();
    ensure!(!entry.name.is_empty(), "账号名称无效");
    let mut auth = json!({"auth_mode":"chatgpt","OPENAI_API_KEY":null,"tokens":tokens});
    if let Some(id) = account {
        auth["tokens"]["account_id"] = json!(id);
    }
    if let Some(time) = read_json_string(row, &["last_refresh", "lastRefresh"])
        .filter(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
    {
        auth["last_refresh"] = json!(time);
    }
    entry.auth = Some(auth);
    Ok(entry)
}

pub(super) fn has_tokens(row: &Value) -> bool {
    extract_codex_tokens_from_value(row).is_some()
}

pub(super) fn identity(auth: &Value) -> Option<(String, String)> {
    let tokens = &auth["tokens"];
    let claims = decode_jwt_payload_value(tokens["id_token"].as_str()?)?;
    let email = read_json_string(&claims, &["email"])?.to_lowercase();
    let account = read_json_string(tokens, &["account_id"]).or_else(|| {
        read_json_string(
            &claims["https://api.openai.com/auth"],
            &["chatgpt_account_id"],
        )
    })?;
    Some((email, account))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_rows_keep_original_line_numbers_and_reject_secrets() -> Result<()> {
        let rows = contacts("\u{feff} First+dev@example.invalid \r\n\nSECOND@example.invalid")?;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "first+dev@example.invalid");
        assert!(rows[0].auth.is_none());
        assert!(rows[0].password.is_none() && rows[0].two_factor_secret.is_none());
        for s in [
            "\n",
            "bad@@name.invalid",
            "bad----secret@example.invalid",
            "user@example.invalid----secret",
            "user@example.invalid:123",
            "a@a..invalid",
            "a@.invalid",
        ] {
            assert!(contacts(s).is_err());
        }
        let err = contacts("a@example.invalid\n \nbroken")
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("3") && !err.contains("broken"));
        assert!(contacts(&"a@example.invalid\n".repeat(501)).is_err());
        Ok(())
    }

    #[test]
    fn pending_imports_have_no_login_and_partial_credentials_are_rejected() -> Result<()> {
        let rows = parse(
            r#"{"accounts":[{"email":"a@example.invalid","group":"开发","tags":["降智","项目 A","TEAM","team"],"note":"A"}]}"#,
        )?;
        assert_eq!(rows[0].group, "开发");
        assert_eq!(rows[0].tags, ["项目 A", "TEAM"]);
        assert_eq!(rows[0].note, "A");
        assert!(rows[0].flagged && rows[0].auth.is_none());
        let private = parse(
            r#"{"email":"a@example.invalid","account_password":"p@ss #1","twoFactorSecret":"ABCD2345"}"#,
        )?;
        assert_eq!(private[0].password.as_deref(), Some("p@ss #1"));
        assert_eq!(private[0].two_factor_secret.as_deref(), Some("ABCD2345"));
        for bad in [
            r#"{"email":"a@example.invalid","access_token":"incomplete"}"#,
            r#"[{"email":"a@example.invalid"},{}]"#,
            r#"{"email":"a@example.invalid","tokens":{}}"#,
        ] {
            assert!(parse(bad).is_err());
        }
        Ok(())
    }

    #[test]
    fn flat_and_nested_formats_round_trip_without_copying_other_secrets() -> Result<()> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let payload = URL_SAFE_NO_PAD.encode(json!({"email":"a@example.invalid"}).to_string());
        let mut flat = json!({"email":"A@example.invalid","idToken":format!("demo.{payload}.fixture"),
            "accountId":"test-account","accessToken":"test-only","account_name":"dev","account_password":"ignored"});
        let auth = info(&flat)?.auth.unwrap();
        assert!(has_tokens(&auth));
        assert!(auth.get("account_password").is_none());
        assert_eq!(
            identity(&auth),
            Some(("a@example.invalid".into(), "test-account".into()))
        );
        let rows = parse(&format!("{flat}\n{auth}"))?;
        assert_eq!(rows[0].name, "dev");
        assert_eq!(rows[0].auth, rows[1].auth);
        flat["email"] = json!("different@example.invalid");
        assert!(info(&flat).is_err());
        assert!(parse(&format!(
            r#"{{"email":"a@example.invalid","account_password":"{}"}}"#,
            "x".repeat(4097)
        ))
        .is_err());
        Ok(())
    }
}
