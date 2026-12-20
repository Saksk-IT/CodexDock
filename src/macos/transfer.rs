//! Only explicitly selected files and private, per-instance Codex homes participate.
use super::storage::{check_file, write_private, Instance, Options, Store};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::Path,
};
use uuid::Uuid;

#[path = "../portable.rs"]
mod portable;
use portable::{
    apply_portable_account_metadata, decode_jwt_payload_value, extract_codex_tokens_from_value,
    read_json_string, CodexPortableAccountMetadata,
};

#[derive(Default)]
struct PortableRecord {
    tags: Option<Vec<String>>,
    account_name: Option<String>,
    account_structure: Option<String>,
}

fn read(path: &Path) -> Result<String> {
    ensure!(path.is_absolute(), "请选择本地文件");
    check_file(path)?;
    const LIMIT: u64 = 32 * 1024 * 1024;
    let mut data = String::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut data)?;
    ensure!(data.len() as u64 <= LIMIT, "文件不能超过 32 MB");
    Ok(data)
}

fn rows(raw: &str) -> Result<Vec<Value>> {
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
    Ok(values)
}

fn info(row: &Value) -> Result<(Value, String, Options)> {
    let (tokens, account) = extract_codex_tokens_from_value(row)
        .context("缺少完整的 ChatGPT 授权，请导出带登录态的文件")?;
    let claims = decode_jwt_payload_value(&tokens.id_token).unwrap_or_default();
    let account = account.or_else(|| {
        read_json_string(
            &claims["https://api.openai.com/auth"],
            &["chatgpt_account_id"],
        )
    });
    let metadata = CodexPortableAccountMetadata::from_value(row);
    let mut details = PortableRecord::default();
    apply_portable_account_metadata(&mut details, &metadata);
    let name = details
        .account_name
        .or_else(|| read_json_string(row, &["name", "email"]))
        .or_else(|| read_json_string(&claims, &["email"]))
        .unwrap_or_else(|| "导入账号".into());
    let name: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(55)
        .collect();
    ensure!(!name.is_empty(), "账号名称无效");
    let options = Options {
        group: metadata
            .group_name
            .unwrap_or_default()
            .chars()
            .take(48)
            .collect(),
        note: read_json_string(row, &["account_note", "note", "remark"])
            .unwrap_or_default()
            .chars()
            .take(500)
            .collect(),
        flagged: details
            .tags
            .is_some_and(|tags| tags.iter().any(|t| t == "降智")),
        ..Options::default()
    };
    let mut auth = json!({"auth_mode":"chatgpt","OPENAI_API_KEY":null,"tokens":tokens});
    if let Some(id) = account {
        auth["tokens"]["account_id"] = json!(id);
    }
    if let Some(time) = read_json_string(row, &["last_refresh", "lastRefresh"])
        .filter(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
    {
        auth["last_refresh"] = json!(time);
    }
    Ok((auth, name, options))
}

pub(super) struct Binding {
    pub identity: (String, String),
    pub stamp: String,
}

// These local claims are only matching hints. Authentication is performed by
// the CLI. A changed inode, size or modification timestamp invalidates consent.
fn identity(auth: &Value) -> Option<(String, String)> {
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

pub(super) fn binding(home: &Path) -> Result<Option<Binding>> {
    let file = home.join("auth.json");
    if !file.try_exists()? {
        return Ok(None);
    }
    let meta = file.symlink_metadata()?;
    let auth: Value = serde_json::from_str(&read(&file)?)
        .ok()
        .context("无法读取本机登录")?;
    if !(auth["auth_mode"].is_null() || auth["auth_mode"] == "chatgpt")
        || !auth["OPENAI_API_KEY"].is_null()
        || extract_codex_tokens_from_value(&auth).is_none()
    {
        return Ok(None);
    }
    let stamp = format!(
        "{}-{}-{}-{}-{}",
        meta.dev(),
        meta.ino(),
        meta.size(),
        meta.mtime(),
        meta.mtime_nsec()
    );
    Ok(identity(&auth).map(|identity| Binding { identity, stamp }))
}

pub(super) fn import(store: &mut Store, path: &Path) -> Result<Value> {
    let entries = rows(&read(path)?)?
        .iter()
        .map(info)
        .collect::<Result<Vec<_>>>()?;
    let mut seen = HashSet::new();
    let mut accounts = HashSet::new();
    let mut names = HashSet::new();
    for item in &store.instances {
        names.insert(item.name.clone());
        let file = store.home(item.id).join("auth.json");
        super::skydive::check_storage(&store.home(item.id))?;
        if let Ok(raw) = read(&file) {
            if let Ok(obj) = serde_json::from_str::<Value>(&raw) {
                if let Some(key) = identity(&obj) {
                    accounts.insert(key);
                }
                if let Some(key) = obj["tokens"]["access_token"].as_str() {
                    seen.insert(key.to_owned());
                }
            }
        }
    }
    let before = store.instances.len();
    let total = entries.len();
    let result = (|| -> Result<()> {
        for (auth, label, options) in entries {
            if !seen.insert(auth["tokens"]["access_token"].as_str().unwrap().to_owned()) {
                continue;
            }
            if identity(&auth).is_some_and(|key| !accounts.insert(key)) {
                continue;
            }
            let mut name = label.clone();
            let mut n = 1;
            while !names.insert(name.clone()) {
                n += 1;
                name = format!("{label} ({n})");
            }
            let id = Uuid::new_v4();
            fs::DirBuilder::new().mode(0o700).create(store.home(id))?;
            store.instances.push(Instance {
                id,
                name,
                options,
                project: None,
            });
            let home = store.prepare_home(id)?;
            write_private(&home.join("auth.json"), &serde_json::to_vec(&auth)?, 0o600)?;
        }
        if before < store.instances.len() {
            store.commit()?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        for item in store.instances.drain(before..).collect::<Vec<_>>() {
            let home = store.home(item.id);
            let _ = fs::remove_file(home.join("auth.json"));
            let _ = fs::remove_dir(home.join("desktop"));
            let _ = fs::remove_dir(home);
        }
        return Err(error);
    }
    let count = store.instances.len() - before;
    Ok(
        json!({"message":format!("已导入 {count} 个账号，跳过 {} 个重复授权。请刷新额度核对身份。",total-count)}),
    )
}

pub(super) fn export(store: &Store, ids: &[Uuid], path: &Path) -> Result<Value> {
    ensure!(!ids.is_empty() && path.is_absolute(), "请选择账号及新文件");
    let mut out = vec![];
    for id in ids {
        let item = store.get(*id)?;
        let home = store.prepare_home(*id)?;
        let raw =
            read(&home.join("auth.json")).context("所选实例缺少可导出的本地登录，请先授权")?;
        let row: Value = serde_json::from_str(&raw)
            .ok()
            .context("无法解析所选实例的授权")?;
        let (mut auth, _, _) = info(&row)?;
        auth["account_name"] = json!(item.name);
        auth["group_name"] = json!(item.options.group);
        auth["account_note"] = json!(item.options.note);
        if item.options.flagged {
            auth["tags"] = json!(["降智"]);
        }
        out.push(auth);
    }
    let data = serde_json::to_vec_pretty(&out)?;
    let mut file = fs::File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .context("请指定一个新的可写文件，不会覆盖原文件")?;
    if let Err(e) = file.write_all(&data).and_then(|_| file.sync_all()) {
        let _ = fs::remove_file(path);
        return Err(e.into());
    }
    Ok(json!({"message":format!("已导出 {} 个账号，请妥善保管授权文件。",out.len())}))
}
