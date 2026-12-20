//! Only explicitly selected files and private, per-instance Codex homes participate.
use super::catalog::{identity_key, AccountRecord, Instance};
use super::records::{self, identity, Entry};
use super::storage::{check_file, write_private, Options, Store};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const MAX_BYTES: u64 = 32 * 1024 * 1024;

fn read(path: &Path) -> Result<String> {
    ensure!(path.is_absolute(), "请选择本地文件");
    check_file(path)?;
    let mut data = String::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut data)?;
    ensure!(data.len() as u64 <= MAX_BYTES, "文件不能超过 32 MB");
    Ok(data)
}

pub(super) struct Binding {
    pub identity: (String, String),
    pub stamp: String,
}

pub(super) fn binding(home: &Path) -> Result<Option<Binding>> {
    match home.symlink_metadata() {
        Ok(meta) => ensure!(meta.is_dir(), "登录目录不能是符号链接或文件"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    }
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
        || !records::has_tokens(&auth)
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

pub(super) fn import(store: &mut Store, paths: &[PathBuf]) -> Result<Value> {
    let mut entries = Vec::new();
    let mut size = 0;
    ensure!((1..=100).contains(&paths.len()), "请选择 1 至 100 个文件");
    for (index, path) in paths.iter().enumerate() {
        let text = read(path).with_context(|| format!("第 {} 个文件无法读取", index + 1))?;
        size += text.len() as u64;
        ensure!(size <= MAX_BYTES, "文件总大小不能超过 32 MB");
        let records =
            records::parse(&text).with_context(|| format!("第 {} 个文件无法导入", index + 1))?;
        ensure!(
            entries.len() + records.len() <= 500,
            "每次最多导入 500 个账号"
        );
        entries.extend(records);
    }
    install(store, entries)
}

pub(super) fn contacts(store: &mut Store, text: &str) -> Result<Value> {
    install(store, records::contacts(text)?)
}

fn install(store: &mut Store, mut entries: Vec<Entry>) -> Result<Value> {
    let mut seen = HashSet::new();
    let mut accounts = HashSet::new();
    let mut names = HashSet::new();
    let mut emails = HashSet::new();
    for item in &store.accounts {
        names.insert(item.name.clone());
        if let Some(email) = &item.email {
            emails.insert(email.to_lowercase());
        }
        let file = store.home(item.id).join("auth.json");
        super::skydive::check_storage(&store.home(item.id))?;
        if let Ok(raw) = read(&file) {
            if let Ok(obj) = serde_json::from_str::<Value>(&raw) {
                if let Some(key) = identity(&obj) {
                    emails.insert(key.0.clone());
                    accounts.insert(key);
                }
                if let Some(key) = obj["tokens"]["access_token"].as_str() {
                    seen.insert(key.to_owned());
                }
            }
        }
    }
    // A login takes precedence over a pending entry for the same email in this batch.
    entries.sort_by_key(|entry| entry.auth.is_none());
    let before = store.accounts.len();
    let mut filled = Vec::new();
    let mut imported = Vec::new();
    let mut guards = Vec::new();
    let total = entries.len();
    let result = (|| -> Result<()> {
        for Entry {
            name: label,
            email,
            auth,
            group,
            note,
            tags,
            flagged,
        } in entries
        {
            let options = Options {
                group,
                note,
                tags,
                flagged,
                ..Options::default()
            };
            let identity = auth.as_ref().and_then(identity);
            if let Some(auth) = &auth {
                let key = auth["tokens"]["access_token"]
                    .as_str()
                    .context("授权文件不完整")?;
                if !seen.insert(key.to_owned()) {
                    continue;
                }
                if let Some(account) = identity.clone() {
                    emails.insert(account.0.clone());
                    if !accounts.insert(account) {
                        continue;
                    }
                }
                if let Some(email) = &email {
                    emails.insert(email.clone());
                    if let Some(index) = store.accounts.iter().position(|a| {
                        a.email.as_ref() == Some(email)
                            && a.key.is_none()
                            && a.owner.is_none()
                            && !a.options.archived
                    }) {
                        let home = store.prepare_home(store.accounts[index].id)?;
                        let path = home.join("auth.json");
                        if !path.try_exists()? {
                            guards.push(super::switch::idle(&home)?);
                            let mut file = fs::File::options()
                                .write(true)
                                .create_new(true)
                                .mode(0o600)
                                .open(&path)?;
                            filled.push((index, path));
                            file.write_all(&serde_json::to_vec(auth)?)?;
                            file.sync_all()?;
                            store.accounts[index].key = identity.as_ref().map(identity_key);
                            imported.push(store.accounts[index].id);
                            continue;
                        }
                    }
                }
            } else if !emails.insert(label.clone()) {
                continue;
            }
            let mut name = label.clone();
            let mut n = 1;
            while !names.insert(name.clone()) {
                n += 1;
                name = format!("{label} ({n})");
            }
            let id = Uuid::new_v4();
            let account = AccountRecord {
                profile: Instance {
                    id,
                    name,
                    options,
                    project: None,
                },
                email,
                key: identity.as_ref().map(identity_key),
                legacy_home: false,
                owner: None,
            };
            fs::DirBuilder::new()
                .mode(0o700)
                .create(store.own_home(&account))?;
            store.accounts.push(account);
            imported.push(id);
            let home = store.prepare_home(id)?;
            if let Some(auth) = auth {
                write_private(&home.join("auth.json"), &serde_json::to_vec(&auth)?, 0o600)?;
            }
        }
        if !imported.is_empty() {
            store.commit()?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        for (index, path) in filled {
            store.accounts[index].key = None;
            let _ = fs::remove_file(path);
        }
        for item in store.accounts.drain(before..).collect::<Vec<_>>() {
            let home = store.own_home(&item);
            let _ = fs::remove_file(home.join("auth.json"));
            let _ = fs::remove_dir(home);
        }
        return Err(error);
    }
    let count = imported.len();
    Ok(
        json!({"imported":imported,"message":format!("已导入 {count} 个账号，跳过 {} 个重复项。",total-count)}),
    )
}

pub(super) fn export(store: &Store, ids: &[Uuid], path: &Path) -> Result<Value> {
    ensure!(!ids.is_empty() && path.is_absolute(), "请选择账号及新文件");
    ensure!(ids.len() <= 500, "每次最多导出 500 个账号");
    let mut out = vec![];
    for id in ids {
        let item = store.account(*id)?;
        let home = store.prepare_home(*id)?;
        let raw =
            read(&home.join("auth.json")).context("所选账号缺少可导出的本地登录，请先授权")?;
        let row: Value = serde_json::from_str(&raw)
            .ok()
            .context("无法解析所选账号的授权")?;
        let mut source = records::info(&row)?
            .auth
            .context("所选账号缺少完整的本机授权")?;
        if let Some(expected) = &item.key {
            ensure!(
                identity(&source)
                    .is_some_and(|pair| &super::catalog::identity_key(&pair) == expected),
                "登录身份已变化，请刷新后重新选择账号"
            );
        }
        let email = identity(&source).map(|(email, _)| email);
        let mut auth = source["tokens"].take();
        ensure!(auth.is_object(), "所选账号缺少完整的本机授权");
        auth["type"] = json!("codex");
        if let Some(email) = email {
            auth["email"] = json!(email);
        }
        if let Some(time) = source.get("last_refresh") {
            auth["last_refresh"] = time.clone();
        }
        auth["account_name"] = json!(item.name);
        auth["group_name"] = json!(item.options.group);
        auth["account_note"] = json!(item.options.note);
        let mut tags = item.options.tags.clone();
        if item.options.flagged {
            tags.push("降智".into());
        }
        if !tags.is_empty() {
            auth["tags"] = json!(tags);
        }
        out.push(auth);
    }
    let data = serde_json::to_vec_pretty(&out)?;
    ensure!(
        data.len() as u64 <= MAX_BYTES,
        "导出文件超过 32 MB，请分批导出"
    );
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
