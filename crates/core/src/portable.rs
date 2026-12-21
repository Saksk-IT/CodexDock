//! Extracted from jlcodes99/cockpit-tools d62beb4, CC BY-NC-SA 4.0.
//! models/codex.rs, codex_account_storage_locks.rs, codex_account_index.rs and codex_account_import.rs.
//! Visibility and the destination record type are adapted for CodexDock.

use serde_json::Value;

pub const EMAIL: &[&str] = &["email", "account_email", "accountEmail"];

fn normalize_optional_ref(value: Option<&str>) -> Option<String> {
    value.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

pub fn read_json_string(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    let raw = keys
        .iter()
        .find_map(|key| value.get(*key).and_then(|item| item.as_str()))?;
    normalize_optional_ref(Some(raw))
}

fn read_json_string_array(value: &serde_json::Value, keys: &[&str]) -> Option<Vec<String>> {
    let items = keys
        .iter()
        .find_map(|key| value.get(*key).and_then(|item| item.as_array()))?;
    let normalized = items
        .iter()
        .filter_map(|item| item.as_str())
        .filter_map(|item| normalize_optional_ref(Some(item)))
        .collect::<Vec<_>>();
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct CodexPortableAccountMetadata {
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub account_name: Option<String>,
    #[serde(default)]
    pub account_structure: Option<String>,
    #[serde(default)]
    pub group_name: Option<String>,
}

impl CodexPortableAccountMetadata {
    pub fn from_value(value: &serde_json::Value) -> Self {
        Self {
            tags: read_json_string_array(value, &["tags"]),
            account_name: read_json_string(value, &["account_name", "accountName"]),
            account_structure: read_json_string(value, &["account_structure", "accountStructure"]),
            group_name: read_json_string(
                value,
                &[
                    "group",
                    "group_name",
                    "groupName",
                    "folder",
                    "folder_name",
                    "folderName",
                ],
            ),
        }
    }
}

/// Keep a single object intact. The adapter must still check its own
/// envelope version and record limit before accepting any accounts.
pub enum Document {
    Rows(Vec<Value>),
    Single(Value),
}

pub fn decode(raw: &str) -> Option<Document> {
    let text = raw.trim_start_matches('\u{feff}').trim_start();
    match serde_json::from_str(text) {
        Ok(Value::Array(items)) => Some(Document::Rows(items)),
        Ok(value) => Some(Document::Single(value)),
        Err(_) => parse_line_delimited_json_values(text)
            .ok()
            .flatten()
            .map(Document::Rows),
    }
}

pub fn parse_line_delimited_json_values(
    json_content: &str,
) -> Result<Option<Vec<serde_json::Value>>, String> {
    let lines: Vec<(usize, &str)> = json_content
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some((index + 1, trimmed))
            }
        })
        .collect();

    if lines.len() <= 1 {
        return Ok(None);
    }

    let mut values = Vec::with_capacity(lines.len());
    for (line_number, line) in lines {
        let parsed = serde_json::from_str::<serde_json::Value>(line)
            .map_err(|e| format!("第 {} 行不是有效 JSON: {}", line_number, e))?;
        if !parsed.is_object() {
            return Err(format!("第 {} 行不是 JSON 对象", line_number));
        }
        values.push(parsed);
    }

    Ok(Some(values))
}

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CodexTokens {
    pub id_token: String,
    pub access_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
}

pub fn decode_jwt_payload_value(token: &str) -> Option<serde_json::Value> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return None;
    }

    let payload_bytes = URL_SAFE_NO_PAD.decode(parts[1]).ok()?;
    let payload_str = String::from_utf8(payload_bytes).ok()?;
    serde_json::from_str(&payload_str).ok()
}

fn first_json_string(value: &serde_json::Value, paths: &[&[&str]]) -> Option<String> {
    paths.iter().find_map(|path| {
        let mut current = value;
        for key in *path {
            current = current.get(*key)?;
        }
        current
            .as_str()
            .and_then(|raw| normalize_optional_ref(Some(raw)))
    })
}

pub fn extract_codex_tokens_from_value(
    value: &serde_json::Value,
) -> Option<(CodexTokens, Option<String>)> {
    let obj = value.as_object()?;

    // 格式1: 顶层 access_token + id_token（用户导出格式）
    if let (Some(id_token), Some(access_token)) = (
        first_json_string(value, &[&["id_token"], &["idToken"]]),
        first_json_string(value, &[&["access_token"], &["accessToken"]]),
    ) {
        let refresh_token = first_json_string(value, &[&["refresh_token"], &["refreshToken"]]);
        let account_id_hint = first_json_string(value, &[&["account_id"], &["accountId"]]);
        return Some((
            CodexTokens {
                id_token,
                access_token,
                refresh_token,
            },
            account_id_hint,
        ));
    }

    // 格式2: 嵌套 tokens 对象（CodexAuthFile 或 CodexAccount 格式）
    if obj.get("tokens").and_then(|v| v.as_object()).is_some() {
        if let (Some(id_token), Some(access_token)) = (
            first_json_string(value, &[&["tokens", "id_token"], &["tokens", "idToken"]]),
            first_json_string(
                value,
                &[&["tokens", "access_token"], &["tokens", "accessToken"]],
            ),
        ) {
            let refresh_token = first_json_string(
                value,
                &[&["tokens", "refresh_token"], &["tokens", "refreshToken"]],
            );
            let account_id_hint = first_json_string(
                value,
                &[
                    &["tokens", "account_id"],
                    &["tokens", "accountId"],
                    &["account_id"],
                    &["accountId"],
                ],
            );
            return Some((
                CodexTokens {
                    id_token,
                    access_token,
                    refresh_token,
                },
                account_id_hint,
            ));
        }
    }

    None
}

#[test]
fn decodes_arrays_objects_and_jsonl_without_flattening_versioned_backups() {
    let rows = [
        "{\"email\":\"a@example.invalid\"}",
        "{\"accountEmail\":\"b@example.invalid\"}",
    ];
    for source in [format!("[{}]", rows.join(",")), rows.join("\r\n\r\n")] {
        let Some(Document::Rows(list)) = decode(&format!("\u{feff} {source} ")) else {
            panic!()
        };
        assert_eq!(list.len(), 2);
        assert_eq!(
            read_json_string(&list[1], EMAIL).as_deref(),
            Some("b@example.invalid")
        );
    }
    let Some(Document::Single(obj)) = decode(r#"{"version":9,"accounts":[]}"#) else {
        panic!()
    };
    assert_eq!(obj["version"], 9);
    for suffix in ["false", "{", "[]"] {
        assert!(decode(&format!("{}\n{suffix}", rows[0])).is_none());
    }
}
