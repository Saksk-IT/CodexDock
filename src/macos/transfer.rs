//! Only explicitly selected files and private, per-instance Codex homes participate.
use super::catalog::{identity_key, AccountRecord, Instance};
use super::records::{self, identity, Entry};
use super::storage::{check_file, write_private, Options, Store};
use anyhow::{ensure, Context, Result};
use codexdock_core::catalog::{self, Evidence};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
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

fn file_entries(paths: &[PathBuf]) -> Result<Vec<Entry>> {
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
    Ok(entries)
}

// Share the exact file parser and limits with the commit path. Do not write
// or return identities, credentials or tokens while the user reviews the count.
pub(super) fn preview_import(paths: &[PathBuf]) -> Result<Value> {
    let entries = file_entries(paths)?;
    let private = entries
        .iter()
        .any(|row| row.password.is_some() || row.two_factor_secret.is_some());
    Ok(json!({"total": entries.len(), "privateFields": private}))
}

pub(super) fn import(store: &mut Store, paths: &[PathBuf]) -> Result<Value> {
    install(store, file_entries(paths)?)
}

pub(super) fn contacts(store: &mut Store, text: &str) -> Result<Value> {
    install(store, records::contacts(text)?)
}

fn merge_secret(slot: &mut Option<String>, incoming: Option<String>, label: &str) -> Result<bool> {
    let Some(incoming) = incoming else {
        return Ok(false);
    };
    if let Some(current) = slot {
        ensure!(
            current == &incoming,
            "同一账号的{label}不一致，请保留一份资料后重试"
        );
        Ok(false)
    } else {
        *slot = Some(incoming);
        Ok(true)
    }
}

fn merge_metadata(account: &mut AccountRecord, entry: &Entry, name_available: bool) -> bool {
    let mut changed = false;
    if entry.auth.is_some()
        && entry.name_explicit
        && name_available
        && !entry.name.is_empty()
        && account.name != entry.name
    {
        account.profile.name = entry.name.clone();
        changed = true;
    }
    if account.email.is_none() {
        if let Some(email) = &entry.email {
            account.email = Some(email.clone());
            changed = true;
        }
    }
    let options = &mut account.profile.options;
    changed |= catalog::merge_labels(
        &mut options.group,
        &mut options.note,
        &mut options.tags,
        &entry.group,
        &entry.note,
        &entry.tags,
    );
    if entry.flagged && !options.flagged {
        options.flagged = true;
        changed = true;
    }
    changed
}

fn find_existing(
    store: &Store,
    pair: Option<&(String, String)>,
    email: Option<&str>,
    access: Option<&str>,
    access_tokens: &HashMap<String, Uuid>,
) -> Option<usize> {
    let key = pair.map(identity_key);
    let session = access.and_then(|token| access_tokens.get(token));
    let email = email.map(str::to_lowercase);
    let candidates = store.accounts.iter().enumerate().filter_map(|(i, a)| {
        let evidence = if key.is_some() && a.key == key {
            Evidence::Exact
        } else if Some(&a.id) == session {
            Evidence::Session
        } else if !a.options.archived
            && a.email
                .as_ref()
                .zip(email.as_ref())
                .is_some_and(|(left, right)| left.eq_ignore_ascii_case(right))
        {
            Evidence::Email
        } else {
            return None;
        };
        Some((i, evidence))
    });
    catalog::resolve(candidates, |i| {
        let a = &store.accounts[i];
        pair.is_none()
            || (a.key.is_none()
                && a.owner.is_none()
                && !store
                    .own_home(a)
                    .join("auth.json")
                    .try_exists()
                    .unwrap_or(true))
    })
}

fn install(store: &mut Store, mut entries: Vec<Entry>) -> Result<Value> {
    let mut names = HashSet::new();
    let mut access_tokens = HashMap::new();
    for item in &store.accounts {
        names.insert(item.name.clone());
        let home = store.home(item.id);
        super::skydive::check_storage(&home)?;
        if let Ok(raw) = read(&home.join("auth.json")) {
            if let Ok(obj) = serde_json::from_str::<Value>(&raw) {
                if let Some(token) = obj["tokens"]["access_token"].as_str() {
                    access_tokens.insert(token.to_owned(), item.id);
                }
            }
        }
    }
    // A login takes precedence over a pending entry for the same email in this batch.
    entries.sort_by_key(|entry| entry.auth.is_none());
    let original = store.accounts.clone();
    let mut created = Vec::new();
    let mut written = Vec::new();
    let mut imported = Vec::new();
    let mut updated = 0usize;
    let mut skipped = 0usize;
    let mut guards = Vec::new();
    let mut credentials: HashMap<Uuid, (String, Option<String>, Option<String>)> = HashMap::new();
    let total = entries.len();
    let result = (|| -> Result<()> {
        for entry in entries {
            let Entry {
                name: label,
                name_explicit,
                email,
                auth,
                group,
                note,
                tags,
                flagged,
                password,
                two_factor_secret,
            } = entry;
            let entry = Entry {
                name: label.clone(),
                name_explicit,
                email: email.clone(),
                auth: auth.clone(),
                group: group.clone(),
                note: note.clone(),
                tags: tags.clone(),
                flagged,
                password: password.clone(),
                two_factor_secret: two_factor_secret.clone(),
            };
            let pair = auth.as_ref().and_then(identity);
            let access = auth
                .as_ref()
                .and_then(|row| row["tokens"]["access_token"].as_str())
                .map(str::to_owned);
            if auth.is_some() {
                ensure!(access.is_some(), "授权文件不完整")
            }
            let existing = find_existing(
                store,
                pair.as_ref(),
                email.as_deref(),
                access.as_deref(),
                &access_tokens,
            );
            if let Some(index) = existing {
                let id = store.accounts[index].id;
                let name_available = !store
                    .accounts
                    .iter()
                    .any(|a| a.id != id && a.name == entry.name);
                let mut changed =
                    merge_metadata(&mut store.accounts[index], &entry, name_available);
                if store.accounts[index].key.is_none() {
                    if let Some(pair) = pair.as_ref() {
                        store.accounts[index].key = Some(identity_key(pair));
                        changed = true;
                    }
                }
                if let Some(auth) = &auth {
                    let home = store.prepare_home(id)?;
                    let path = home.join("auth.json");
                    if !path.try_exists()? {
                        guards.push(super::switch::idle(&home)?);
                        let mut file = fs::File::options()
                            .write(true)
                            .create_new(true)
                            .mode(0o600)
                            .open(&path)?;
                        file.write_all(&serde_json::to_vec(auth)?)?;
                        file.sync_all()?;
                        written.push(path);
                        if let Some(token) = access.as_deref() {
                            access_tokens.insert(token.to_owned(), id);
                        }
                        imported.push(id);
                        changed = true;
                    }
                }
                if let Some(email) = store.accounts[index].email.as_deref().or(email.as_deref()) {
                    let value = credentials
                        .entry(id)
                        .or_insert_with(|| (email.to_owned(), None, None));
                    ensure!(value.0.eq_ignore_ascii_case(email), "同一账号的邮箱不一致");
                    let private = merge_secret(&mut value.1, password, "密码")?
                        | merge_secret(&mut value.2, two_factor_secret, "2FA 密钥")?;
                    changed |= private;
                } else {
                    ensure!(
                        password.is_none() && two_factor_secret.is_none(),
                        "私密资料缺少邮箱"
                    )
                }
                if changed {
                    updated += 1
                } else {
                    skipped += 1
                }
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
                    options: Options {
                        group,
                        note,
                        tags,
                        flagged,
                        ..Options::default()
                    },
                    project: None,
                },
                email: email.or_else(|| pair.as_ref().map(|(mail, _)| mail.clone())),
                key: pair.as_ref().map(identity_key),
                legacy_home: false,
                owner: None,
            };
            let home = store.own_home(&account);
            fs::DirBuilder::new().mode(0o700).create(&home)?;
            store.accounts.push(account);
            created.push((id, home.clone()));
            imported.push(id);
            if let Some(auth) = auth {
                write_private(&home.join("auth.json"), &serde_json::to_vec(&auth)?, 0o600)?;
                if let Some(token) = access.as_deref() {
                    access_tokens.insert(token.to_owned(), id);
                }
            }
            let email = store.accounts.last().and_then(|a| a.email.clone());
            if let Some(email) = email {
                let value = credentials.entry(id).or_insert((email.clone(), None, None));
                merge_secret(&mut value.1, password, "密码")?;
                merge_secret(&mut value.2, two_factor_secret, "2FA 密钥")?;
            } else {
                ensure!(
                    password.is_none() && two_factor_secret.is_none(),
                    "私密资料缺少邮箱"
                )
            }
        }
        if !imported.is_empty() || updated > 0 {
            store.commit()?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        for path in written {
            let _ = fs::remove_file(path);
        }
        for (_, home) in created {
            let _ = fs::remove_file(home.join("auth.json"));
            let _ = fs::remove_dir(home);
        }
        store.accounts = original;
        return Err(error);
    }
    let credential_rows: Vec<Value> = credentials
        .into_iter()
        .filter_map(|(id, (email, password, seed))| {
            if password.is_none() && seed.is_none() {
                return None;
            }
            let mut row = json!({"id": id.to_string(), "email": email});
            if let Some(value) = password {
                row["account_password"] = json!(value);
            }
            if let Some(value) = seed {
                row["two_factor_secret"] = json!(value);
            }
            Some(row)
        })
        .collect();
    Ok(json!({
        "imported": imported,
        "updated": updated,
        "credentials": credential_rows,
        "message": format!("已导入 {} 个账号，补全 {} 个账号，跳过 {} 个重复项。", imported.len(), updated, total.saturating_sub(imported.len() + updated))
    }))
}

pub(super) fn export(
    store: &Store,
    ids: &[Uuid],
    credentials: Option<&Value>,
    include_details: bool,
    path: &Path,
) -> Result<Value> {
    ensure!(!ids.is_empty() && path.is_absolute(), "请选择账号及新文件");
    ensure!(ids.len() <= 500, "每次最多导出 500 个账号");
    let mut out = vec![];
    for id in ids {
        let item = store.account(*id)?;
        let home = store.prepare_home(*id)?;
        let auth_path = home.join("auth.json");
        let mut auth = if auth_path.try_exists()? {
            let raw = read(&auth_path).context("无法读取所选账号的本地登录")?;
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
            let mut auth = source["tokens"].take();
            ensure!(auth.is_object(), "所选账号缺少完整的本机授权");
            auth["type"] = json!("codex");
            if let Some(email) = identity(&source).map(|(email, _)| email) {
                auth["email"] = json!(email);
            } else if let Some(email) = &item.email {
                auth["email"] = json!(email);
            }
            if let Some(time) = source.get("last_refresh") {
                auth["last_refresh"] = time.clone();
            }
            auth
        } else {
            // Email-only records are deliberately exportable so a pending
            // account can move between Windows and macOS before authorization.
            // A previously verified record with a missing auth file is treated
            // as data loss and must be re-authorized instead of being silently
            // downgraded to pending.
            ensure!(
                item.email.is_some() && item.key.is_none() && item.owner.is_none(),
                "所选账号缺少可导出的本地登录，请先授权或重新导入"
            );
            json!({
                "type": "codex",
                "email": item.email,
                "auth_mode": "oauth",
                "authorization_status": "pending"
            })
        };
        auth["account_name"] = json!(item.name);
        let mut tags = if include_details {
            auth["group_name"] = json!(item.options.group);
            auth["account_note"] = json!(item.options.note);
            item.options.tags.clone()
        } else {
            Vec::new()
        };
        // The manual-only flag remains part of the account's eligibility.
        if item.options.flagged {
            tags.push("降智".into());
        }
        if !tags.is_empty() {
            auth["tags"] = json!(tags);
        }
        if let Some(private) = credentials
            .and_then(Value::as_object)
            .and_then(|map| map.get(&id.to_string()))
        {
            for (key, max, label) in [
                ("account_password", 4096usize, "密码"),
                ("two_factor_secret", 1024usize, "2FA 密钥"),
            ] {
                if let Some(value) = private.get(key) {
                    let value = value.as_str().context("私密资料必须是字符串")?;
                    ensure!(
                        value.chars().count() <= max && !value.contains('\0'),
                        "{label}过长或包含无效字符"
                    );
                    if !value.is_empty() {
                        auth[key] = json!(value);
                    }
                }
            }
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
