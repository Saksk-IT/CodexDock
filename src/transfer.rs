//! Cockpit Tools JSON interchange. See NOTICE.md for upstream sources.
//! Only the explicitly selected file and CodexDock-managed profiles participate.
use crate::{
    credits::parse_subscription_timestamp,
    model::{new_id, Access, Account, Contact, Model, Workspace},
    protected::Protected,
};
use anyhow::{ensure, Context, Result};
use chrono::{DateTime, Local, SecondsFormat, Utc};
use codexdock_core::catalog;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::Path,
};
use zeroize::Zeroizing;

use crate::portable::{
    self, decode_jwt_payload_value, extract_codex_tokens_from_value, read_json_string,
    CodexPortableAccountMetadata, CodexTokens, Document, EMAIL,
};

pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Legacy {
    version: u32,
    accounts: Vec<Contact>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Session {
    tokens: CodexTokens,
    last_refresh: Option<String>,
    expired: Option<String>,
}

// Cockpit Tools keeps these values inside the token. Show them in the UI,
// but don't add duplicate top-level fields when transferring the file back.
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Inferred {
    plan: bool,
    until: bool,
    organization_id: bool,
}

#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Fields {
    // Only populated until first use. After handoff the CLI owns rotation.
    session: Option<Session>,
    extra: Map<String, Value>,
    #[serde(default)]
    inferred: Inferred,
}

impl Fields {
    fn load(a: &Account) -> Result<Self> {
        match &a.portable {
            Some(data) => data.open(&a.id),
            None => Ok(Self::default()),
        }
    }
    fn save(&self, a: &mut Account) -> Result<()> {
        a.portable = if *self == Self::default() {
            None
        } else {
            Some(Protected::seal(&a.id, self)?)
        };
        Ok(())
    }
}

// No Debug or Serialize on an import row: this type only lives during a local import.
pub struct Incoming {
    contact: Contact,
    workspace: Workspace,
    fields: Fields,
}

fn iso(time: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(time, 0).map(|v| v.to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn date(raw: &str) -> Option<String> {
    let s = raw.trim().replace('/', "-");
    if chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d").is_ok() {
        return Some(s);
    }
    parse_subscription_timestamp(&s)
        .and_then(|t| DateTime::from_timestamp(t, 0))
        .map(|d| d.with_timezone(&Local).date_naive().to_string())
}

// These are display and matching hints, never evidence that a login is valid.
fn hints(tokens: &CodexTokens) -> (Value, Value) {
    (
        decode_jwt_payload_value(&tokens.id_token).unwrap_or_default(),
        decode_jwt_payload_value(&tokens.access_token).unwrap_or_default(),
    )
}

fn auth_hint(id: &Value, access: &Value, keys: &[&str]) -> Option<String> {
    [id, access]
        .into_iter()
        .find_map(|v| read_json_string(&v["https://api.openai.com/auth"], keys))
}

fn read_session(value: &Value) -> Result<Option<(Session, Workspace)>> {
    let get = |keys: &[&str]| read_json_string(value, keys);
    let (tokens, account_id) = if let Some(pair) = extract_codex_tokens_from_value(value) {
        pair
    } else {
        let nested = &value["tokens"];
        let read = |keys: &[&str]| get(keys).or_else(|| read_json_string(nested, keys));
        ensure!(
            read(&["id_token", "idToken", "refresh_token", "refreshToken"]).is_none(),
            "账号登录信息不完整，请重新导出"
        );
        let Some(access_token) = read(&["personal_access_token", "access_token", "accessToken"])
        else {
            return Ok(None);
        };
        (
            CodexTokens {
                id_token: String::new(),
                access_token,
                refresh_token: None,
            },
            read(&["account_id", "accountId"]),
        )
    };
    let (id, access) = hints(&tokens);
    let workspace = Workspace {
        account_id: account_id
            .or_else(|| auth_hint(&id, &access, &["chatgpt_account_id", "account_id"])),
        organization_id: get(&["organization_id", "organizationId"])
            .or_else(|| auth_hint(&id, &access, &["organization_id", "poid"])),
    };
    let last_refresh = get(&["last_refresh", "lastRefresh"])
        .or_else(|| value["token_updated_at"].as_i64().and_then(iso));
    let expired = get(&["expired"]).or_else(|| access["exp"].as_i64().and_then(iso));
    Ok(Some((
        Session {
            tokens,
            last_refresh,
            expired,
        },
        workspace,
    )))
}

const NOTE: &[&str] = &["account_note", "accountNote", "note", "notes", "remark"];
const UNTIL: &[&str] = &["subscription_active_until", "validUntil", "until"];
const PLAN: &[&str] = &["plan_type", "planType", "plan"];
const GROUP: &[&str] = &[
    "group",
    "group_name",
    "groupName",
    "folder",
    "folderName",
    "folder_name",
];

fn parse_row(mut value: Value) -> Result<Incoming> {
    ensure!(value.is_object(), "应为 JSON 对象");
    let get = |keys: &[&str]| read_json_string(&value, keys);
    let mode = get(&["auth_mode", "authMode"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    ensure!(
        matches!(mode.as_str(), "" | "oauth" | "chatgpt")
            && !get(&["type"]).is_some_and(|s| s.eq_ignore_ascii_case("apikey"))
            && get(&["OPENAI_API_KEY", "openai_api_key", "api_key"]).is_none()
            && value["agent_identity"].is_null(),
        "只支持 Codex 个人或工作区账号"
    );
    let record = CodexPortableAccountMetadata::from_value(&value);
    let mut workspace = Workspace {
        account_id: get(&["account_id", "accountId"]),
        organization_id: get(&["organization_id", "organizationId"]),
    };
    let mut email = get(EMAIL);
    let mut plan = get(PLAN);
    let mut until = UNTIL.iter().find_map(|k| match &value[*k] {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    });
    let mut fields = Fields::default();
    if let Some((session, identity)) = read_session(&value)? {
        let (id, access) = hints(&session.tokens);
        if let Some(mail) = read_json_string(&id, EMAIL)
            .or_else(|| read_json_string(&access["https://api.openai.com/profile"], EMAIL))
        {
            ensure!(
                email.as_ref().is_none_or(|s| s.eq_ignore_ascii_case(&mail)),
                "账号邮箱与登录信息不匹配"
            );
            email.get_or_insert(mail);
        }
        plan = plan.or_else(|| auth_hint(&id, &access, &["chatgpt_plan_type"]));
        until = until.or_else(|| auth_hint(&id, &access, &["chatgpt_subscription_active_until"]));
        workspace = identity;
        fields.session = Some(session);
    }
    let mut contact = Contact {
        email: email
            .or_else(|| record.account_name.clone())
            .context("找不到账号邮箱")?,
        alias: record
            .account_name
            .or_else(|| get(&["displayName", "alias"]))
            .unwrap_or_default(),
        tags: record.tags.unwrap_or_default(),
        note: get(NOTE).unwrap_or_default(),
        plan: plan.unwrap_or_default(),
        until: until.as_deref().and_then(date).unwrap_or_default(),
        structure: record.account_structure.unwrap_or_default(),
        group: record.group_name.unwrap_or_default(),
    };
    contact.clean()?;
    if fields.session.is_some() && value["type"] == "codex" && value.get("access_token").is_some() {
        fields.inferred = Inferred {
            plan: get(PLAN).is_none() && !contact.plan.is_empty(),
            until: !UNTIL.iter().any(|k| value.get(*k).is_some()) && !contact.until.is_empty(),
            organization_id: get(&["organization_id", "organizationId"]).is_none()
                && workspace.organization_id.is_some(),
        };
    }
    // Preserve per-account extensions and full subscription precision, without
    // keeping a second copy of the input file or arbitrary executable settings.
    let extra = value.as_object_mut().unwrap();
    for key in [
        EMAIL,
        NOTE,
        PLAN,
        GROUP,
        &[
            "type",
            "auth_mode",
            "authMode",
            "tokens",
            "account_id",
            "accountId",
            "organization_id",
            "organizationId",
            "id_token",
            "idToken",
            "access_token",
            "accessToken",
            "refresh_token",
            "refreshToken",
            "personal_access_token",
            "last_refresh",
            "lastRefresh",
            "expired",
            "token_updated_at",
            "authorization_status",
            "authorizationStatus",
            "account_name",
            "accountName",
            "displayName",
            "alias",
            "tags",
            "account_structure",
            "accountStructure",
            "OPENAI_API_KEY",
            "openai_api_key",
            "api_key",
        ],
    ]
    .into_iter()
    .flatten()
    {
        extra.remove(*key);
    }
    fields.extra = std::mem::take(extra);
    Ok(Incoming {
        contact,
        workspace,
        fields,
    })
}

// Text rows carry private metadata, never evidence of a successful login.
pub fn parse_text(raw: &str) -> Result<Vec<Incoming>> {
    let mut rows = Vec::new();
    let mut lines = raw
        .trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .peekable();
    while let Some((index, line)) = lines.next() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        ensure!(rows.len() < 10_000, "一次最多导入 10000 个账号");
        let n = index + 1;
        let mut parts = line.split("----");
        let mut contact = Contact {
            email: parts.next().unwrap_or_default().trim().into(),
            ..Contact::default()
        };
        contact
            .clean()
            .map_err(|_| anyhow::anyhow!("第 {n} 行邮箱格式不正确"))?;
        let mut fields = Fields::default();
        if let Some(password) = parts.next() {
            let mut secret = parts.next().map(str::trim);
            // Some clipboard sources insert a real line break after the last delimiter.
            if secret == Some("") && lines.peek().is_some_and(|(_, s)| !s.contains(['@', '-'])) {
                secret = lines.next().map(|(_, s)| s.trim());
            }
            let secret = secret.unwrap_or_default();
            ensure!(
                parts.next().is_none()
                    && !password.trim().is_empty()
                    && !secret.is_empty()
                    && !secret.contains('@')
                    && !password.chars().any(char::is_control)
                    && !secret.chars().any(char::is_control),
                "第 {n} 行请使用「邮箱」或「邮箱----密码----2FA 密钥」，不要留空字段"
            );
            fields
                .extra
                .insert("account_password".into(), json!(password));
            fields
                .extra
                .insert("two_factor_secret".into(), json!(secret));
        }
        rows.push(Incoming {
            contact,
            workspace: Workspace::default(),
            fields,
        });
    }
    ensure!(!rows.is_empty(), "请填写账号资料");
    Ok(rows)
}

pub fn parse_backup(raw: &str) -> Result<Vec<Incoming>> {
    ensure!(raw.len() as u64 <= MAX_BYTES, "备份文件超过 64 MB");
    let invalid =
        || anyhow::anyhow!("无效的账号 JSON，请使用 Cockpit Tools 或 CodexDock 的导出文件");
    let rows = match portable::decode(raw).ok_or_else(invalid)? {
        Document::Rows(items) => items,
        Document::Single(obj) if obj.get("accounts").is_some() => {
            let legacy: Legacy = serde_json::from_value(obj).map_err(|_| invalid())?;
            ensure!(legacy.version == 1, "不支持此备份版本");
            legacy.accounts.into_iter().map(|c| json!(c)).collect()
        }
        Document::Single(other) => vec![other],
    };
    ensure!(
        !rows.is_empty() && rows.len() <= 10_000,
        "账号数量应为 1 到 10000"
    );
    rows.into_iter()
        .enumerate()
        .map(|(i, value)| {
            parse_row(value).map_err(|e| anyhow::anyhow!("第 {} 条导入失败，{e}", i + 1))
        })
        .collect()
}

pub fn read_file(path: &Path) -> Result<Vec<Incoming>> {
    let file = fs::File::open(path).context("无法打开 JSON 文件")?;
    ensure!(file.metadata()?.len() <= MAX_BYTES, "文件大于 64 MB");
    let mut raw = Zeroizing::new(String::new());
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut raw)
        .context("请使用 UTF-8 编码的 JSON 文件")?;
    parse_backup(&raw)
}

// Adapted from find_existing_account_id in codex_account_token_refresh.rs.
// Only a unique legacy email or matching account without an org can be upgraded.
fn find_existing(
    accounts: &[Account],
    candidates: &[usize],
    expected: &Workspace,
) -> Option<usize> {
    catalog::resolve(
        candidates.iter().filter_map(|&i| {
            accounts[i]
                .workspace
                .evidence(expected)
                .map(|kind| (i, kind))
        }),
        |_| true,
    )
}

fn merge_contact(cur: &mut Contact, contact: Contact) -> bool {
    let mut changed = catalog::merge_labels(
        &mut cur.group,
        &mut cur.note,
        &mut cur.tags,
        &contact.group,
        &contact.note,
        &contact.tags,
    );
    macro_rules! merge {
        ($($field:ident),+) => {$(
            if !contact.$field.is_empty() && cur.$field != contact.$field {
                cur.$field = contact.$field;
                changed = true;
            }
        )+};
    }
    merge!(alias, structure, plan, until);
    changed
}

fn profile_session(a: &Account, root: &Path) -> Result<Option<Session>> {
    if a.access == Access::Pending {
        return Ok(None);
    }
    let path = a.home(root).join("auth.json");
    if !path.try_exists()? {
        return Ok(None);
    }
    let raw = Zeroizing::new(fs::read(path).context("无法读取此账号的独立登录目录")?);
    let v: Value = serde_json::from_slice(&raw).context("独立目录的账号文件格式不正确")?;
    let Some((session, identity)) = read_session(&v)? else {
        return Ok(None);
    };
    check_profile(a, &session, &identity)?;
    Ok(Some(session))
}

/// Only the already verified, local native login travels between homes.
/// Preserve the original encoding and any fields understood by newer clients.
pub(crate) fn checked_login(a: &Account, root: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let raw = Zeroizing::new(
        fs::read(a.home(root).join("auth.json"))
            .context("找不到已验证的账号登录文件，请重新授权")?,
    );
    let v: Value = serde_json::from_slice(&raw).context("无法解析账号登录文件")?;
    let (session, workspace) = read_session(&v)?.context("未找到可用的账号登录信息")?;
    check_profile(a, &session, &workspace)?;
    Ok(raw)
}

// Native renderer storage key, following Cockpit Tools' renderer_project_owner_from_auth.
// This is a lookup key for local preferences, never proof of authorization.
pub(crate) fn renderer_owner(bytes: &[u8]) -> Option<String> {
    use sha2::{Digest, Sha256};
    let auth: Value = serde_json::from_slice(bytes).ok()?;
    let payload = decode_jwt_payload_value(auth["tokens"]["access_token"].as_str()?)?;
    let claims = &payload["https://api.openai.com/auth"];
    let user = read_json_string(claims, &["user_id", "chatgpt_user_id"])?;
    let workspace = read_json_string(claims, &["chatgpt_account_id", "account_id"])?;
    let identity = serde_json::to_vec(&[user, workspace]).ok()?;
    Some(format!("{:x}", Sha256::digest(identity)))
}

fn check_profile(a: &Account, session: &Session, identity: &Workspace) -> Result<()> {
    let (id, access) = hints(&session.tokens);
    let mail = read_json_string(&id, EMAIL)
        .or_else(|| read_json_string(&access["https://api.openai.com/profile"], EMAIL));
    ensure!(
        mail.is_none_or(|s| s.eq_ignore_ascii_case(&a.contact.email))
            && a.workspace
                .account_id
                .as_ref()
                .is_none_or(|expected| identity
                    .account_id
                    .as_ref()
                    .map_or(session.tokens.id_token.is_empty(), |actual| actual
                        == expected))
            && a.workspace
                .organization_id
                .as_ref()
                .zip(identity.organization_id.as_ref())
                .is_none_or(|(l, r)| l == r),
        "独立目录中的账号或工作区不匹配，请重新授权"
    );
    Ok(())
}

/// Cockpit Tools codex_oauth::is_token_expired and managed_account_tokens_need_refresh.
/// Only a managed login with a due access token can request rotation. Never
/// rotate just because an ID token is old, and leave opaque tokens to the CLI.
pub fn refresh_due(a: &Account, root: &Path) -> Result<bool> {
    const TOKEN_REFRESH_SKEW_SECONDS: i64 = 300;
    let Some(session) = profile_session(a, root)? else {
        return Ok(false);
    };
    if session.tokens.refresh_token.is_none() {
        return Ok(false);
    }
    Ok(decode_jwt_payload_value(&session.tokens.access_token)
        .and_then(|claims| claims["exp"].as_i64())
        .is_some_and(|exp| exp < crate::model::now() + TOKEN_REFRESH_SKEW_SECONDS))
}

fn should_replace(current: Option<&Session>, incoming: &Session) -> bool {
    let Some(old) = current else { return true };
    let time = |s: &Session| {
        s.last_refresh.as_deref().and_then(|raw| {
            DateTime::parse_from_rfc3339(raw)
                .ok()
                .map(|t| t.timestamp_millis())
                .or_else(|| parse_subscription_timestamp(raw)?.checked_mul(1000))
        })
    };
    old.tokens != incoming.tokens && time(incoming) >= time(old)
}

fn merge_row(a: &mut Account, row: Incoming, running: bool, root: &Path) -> Result<bool> {
    let mut changed = merge_contact(&mut a.contact, row.contact);
    // A tag imported without its original date must not inherit an old mark.
    if !a.low_quality() {
        a.low_quality_at = None;
    }
    let mut fields = Fields::load(a)?;
    let mut write = false;
    if let Some(incoming) = row.fields.session {
        let profile = if fields.session.is_none() {
            profile_session(a, root)?
        } else {
            None
        };
        let current = fields.session.as_ref().or(profile.as_ref());
        if should_replace(current, &incoming) {
            ensure!(!running, "此账号的实例正在运行，请先停止实例再更新登录信息");
            // Never mark a row verified based on JSON. Preserve its binding and
            // history, but invalidate cached actions until a successful CLI read.
            a.access = Access::Imported;
            a.retry = None;
            a.issue.clear();
            a.quota = None;
            a.skydive = None;
            a.allowed = None;
            a.updated = 0;
            a.cards = None;
            a.card_until = None;
            fields.session = Some(incoming);
            fields.inferred = row.fields.inferred;
            write = true;
        } else if current.is_some_and(|s| s.tokens == incoming.tokens)
            && fields.inferred != row.fields.inferred
        {
            fields.inferred = row.fields.inferred;
            write = true;
        }
    }
    if row.workspace != Workspace::default() && row.workspace != a.workspace {
        ensure!(!running, "请先停止实例再更新工作区");
        a.workspace = row.workspace;
        changed = true;
    }
    for (key, value) in row.fields.extra {
        if fields.extra.get(&key) != Some(&value) {
            fields.extra.insert(key, value);
            write = true;
        }
    }
    if write {
        fields.save(a)?;
    }
    Ok(changed || write)
}

#[cfg(test)]
pub fn import(model: &mut Model, rows: Vec<Incoming>, root: &Path) -> Result<(usize, usize)> {
    import_checked(model, rows, root, |_| false)
}

pub fn import_checked(
    model: &mut Model,
    rows: Vec<Incoming>,
    root: &Path,
    reserved: impl Fn(&str) -> bool,
) -> Result<(usize, usize)> {
    ensure!(!rows.is_empty(), "请选择有效的账号资料");
    let mut next = model.clone();
    let before = next.accounts.len();
    let mut by_mail: HashMap<String, Vec<usize>> = HashMap::new();
    let mut updated = HashSet::new();
    for (i, a) in next.accounts.iter().enumerate() {
        by_mail
            .entry(a.contact.email.to_lowercase())
            .or_default()
            .push(i);
    }
    let running: HashSet<_> = next
        .units
        .iter()
        .filter(|u| u.profile.last_pid.is_some())
        .filter_map(|u| u.bound())
        .collect();
    for row in rows {
        let candidates = by_mail.entry(row.contact.email.to_lowercase()).or_default();
        if let Some(i) = find_existing(&next.accounts, candidates, &row.workspace) {
            let account = &mut next.accounts[i];
            ensure!(
                !reserved(&account.id),
                "待更新的账号正在授权或用于实例操作，请稍后再导入"
            );
            let busy = running.contains(account.id.as_str());
            if merge_row(account, row, busy, root)? && i < before {
                updated.insert(i);
            }
        } else {
            let mut account = Account::new(row.contact)?;
            account.workspace = row.workspace;
            if row.fields.session.is_some() {
                account.access = Access::Imported;
            }
            row.fields.save(&mut account)?;
            candidates.push(next.accounts.len());
            next.accounts.push(account);
        }
    }
    next.validate()?;
    *model = next;
    Ok((model.accounts.len() - before, updated.len()))
}

pub fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    let tmp = path.with_file_name(format!(".codexdock-{}.tmp", new_id()));
    let mut out = fs::File::create_new(&tmp)?;
    let write = || -> std::io::Result<()> {
        out.write_all(contents)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, path)
    };
    if let Err(err) = write() {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

// Adapted from codex_account_projection.rs::build_auth_file_value. No unrelated
// imported settings or URLs ever enter an instance's configuration.
fn auth_file(workspace: &Workspace, session: &Session) -> Value {
    let tokens = &session.tokens;
    if tokens.id_token.is_empty() && tokens.refresh_token.is_none() {
        return json!({"OPENAI_API_KEY":null,"personal_access_token":tokens.access_token});
    }
    let mut out = json!({
        "auth_mode":"chatgpt",
        "OPENAI_API_KEY":null,
        "tokens":{
            "id_token":tokens.id_token,
            "access_token":tokens.access_token,
            "refresh_token":tokens.refresh_token.as_deref().unwrap_or_default(),
            "account_id":workspace.account_id,
        },
    });
    if let Some(stamp) = session.last_refresh.as_deref().and_then(|raw| {
        if DateTime::parse_from_rfc3339(raw).is_ok() {
            Some(raw.to_string())
        } else {
            parse_subscription_timestamp(raw).and_then(iso)
        }
    }) {
        out["last_refresh"] = Value::String(stamp);
    }
    out
}

// Only the HTTPS token response for this attempt reaches this path. Check the
// expected profile before giving a candidate file to an isolated CLI process.
pub fn login_candidate(a: &Account, value: &Value) -> Result<Zeroizing<Vec<u8>>> {
    let (mut session, identity) = read_session(value)?.context("未返回登录信息")?;
    ensure!(
        !session.tokens.id_token.is_empty()
            && session.tokens.refresh_token.is_some()
            && identity.account_id.is_some(),
        "授权信息不完整，请重新授权"
    );
    check_profile(a, &session, &identity)?;
    let (id, access) = hints(&session.tokens);
    for claims in [&id, &access] {
        if let Some(workspace) = read_json_string(
            &claims["https://api.openai.com/auth"],
            &["chatgpt_account_id"],
        ) {
            ensure!(
                Some(&workspace) == identity.account_id.as_ref(),
                "登录的工作区不匹配"
            );
        }
    }
    ensure!(
        read_json_string(&id, EMAIL)
            .is_some_and(|email| email.eq_ignore_ascii_case(&a.contact.email)),
        "登录的账号不匹配，请重新授权"
    );
    session.last_refresh = iso(crate::model::now());
    Ok(Zeroizing::new(serde_json::to_vec(&auth_file(
        &identity, &session,
    ))?))
}

// An explicit browser login supersedes an unverified import only when the
// matching ticket is accepted. Preserve any edits made while it was open.
pub fn install_login(a: &mut Account, root: &Path, bytes: &[u8]) -> Result<()> {
    let mut fields = Fields::load(a)?;
    fields.session = None;
    install_profile(a, root, bytes, fields)
}

fn install_profile(a: &mut Account, root: &Path, bytes: &[u8], fields: Fields) -> Result<()> {
    let home = a.home(root);
    fs::create_dir_all(&home)?;
    let mut staged = a.clone();
    fields.save(&mut staged)?;
    write_atomic(&home.join("auth.json"), bytes).context("无法写入账号的独立登录目录")?;
    a.portable = staged.portable;
    Ok(())
}

// Called by a refresh or instance operation, never by file import.
// Update the encrypted record before invoking the CLI so retries cannot undo
// a token rotation that occurred before a later quota request failed.
pub fn prepare_profile(a: &mut Account, root: &Path) -> Result<bool> {
    if a.access != Access::Imported || a.portable.is_none() {
        return Ok(false);
    }
    let mut fields = Fields::load(a)?;
    let Some(session) = fields.session.take() else {
        return Ok(false);
    };
    let bytes = Zeroizing::new(serde_json::to_vec_pretty(&auth_file(
        &a.workspace,
        &session,
    ))?);
    install_profile(a, root, &bytes, fields)?;
    Ok(true)
}

pub fn awaiting_handoff(a: &Account) -> Result<bool> {
    Ok(a.access == Access::Imported && Fields::load(a)?.session.is_some())
}

// Verify that a new browser login or a rotated session still belongs to this
// workspace. account/read supplies the authoritative email and user ID.
pub fn sync_profile_identity(a: &mut Account, home: &Path) -> Result<()> {
    let path = home.join("auth.json");
    if !path.try_exists()? {
        return Ok(());
    }
    let bytes = Zeroizing::new(fs::read(path)?);
    let value: Value = serde_json::from_slice(&bytes).context("无法解析独立账号文件")?;
    if let Some((session, identity)) = read_session(&value)? {
        check_profile(a, &session, &identity)?;
        if a.workspace.account_id.is_none() {
            a.workspace.account_id = identity.account_id;
        }
        if a.workspace.organization_id.is_none() {
            a.workspace.organization_id = identity.organization_id;
        }
    }
    Ok(())
}

fn nonempty(out: &mut Map<String, Value>, name: &str, text: &str) {
    if !text.is_empty() {
        out.insert(name.into(), Value::String(text.into()));
    }
}

// Port of toPortableTokenStorage / appendCockpitToolsAccountMetadata from
// src/utils/codexExportFormats.ts. Only the pending branch writes "pending".
fn export_row(a: &Account, root: &Path, include_private: bool) -> Result<Value> {
    let Fields {
        session,
        mut extra,
        inferred,
    } = Fields::load(a)?;
    let session = match session {
        Some(saved) => Some(saved),
        None => profile_session(a, root)?,
    };
    // A later CLI refresh can change or omit claims. Only omit the visible
    // metadata when the current session still carries the same information.
    let (id, access) = session
        .as_ref()
        .filter(|_| inferred != Inferred::default())
        .map(|s| hints(&s.tokens))
        .unwrap_or_default();
    let claim = |keys: &[&str]| auth_hint(&id, &access, keys);
    let c = &a.contact;
    let until = UNTIL.iter().find_map(|key| extra.remove(*key));
    if !include_private {
        extra.retain(|key, _| {
            matches!(
                key.as_str(),
                "codex_fingerprint_mode" | "created_at" | "last_used" | "createdAt" | "lastUsed"
            )
        });
    } else {
        nonempty(&mut extra, "account_note", &c.note);
    }
    extra.insert("type".into(), json!("codex"));
    extra.insert("email".into(), json!(c.email));
    if let Some(session) = session {
        let tokens = session.tokens;
        extra.insert("id_token".into(), json!(tokens.id_token));
        extra.insert("access_token".into(), json!(tokens.access_token));
        extra.insert(
            "refresh_token".into(),
            json!(tokens.refresh_token.unwrap_or_default()),
        );
        extra.insert(
            "last_refresh".into(),
            json!(session.last_refresh.unwrap_or_default()),
        );
        extra.insert("expired".into(), json!(session.expired.unwrap_or_default()));
        extra.insert(
            "account_id".into(),
            json!(a.workspace.account_id.as_deref().unwrap_or_default()),
        );
    } else {
        ensure!(
            a.access == Access::Pending,
            "独立目录缺少可导出的账号文件，请重新导入或授权"
        );
        extra.insert("auth_mode".into(), json!("oauth"));
        extra.insert("authorization_status".into(), json!("pending"));
        if let Some(id) = &a.workspace.account_id {
            extra.insert("account_id".into(), json!(id));
        }
    }
    if let Some(org) = a.workspace.organization_id.as_ref().filter(|org| {
        !inferred.organization_id || claim(&["organization_id", "poid"]).as_ref() != Some(org)
    }) {
        extra.insert("organization_id".into(), json!(org));
    }
    if !c.tags.is_empty() {
        extra.insert("tags".into(), json!(c.tags));
    }
    nonempty(&mut extra, "account_name", &c.alias);
    nonempty(&mut extra, "account_structure", &c.structure);
    nonempty(&mut extra, "group", &c.group);
    if !inferred.plan || claim(&["chatgpt_plan_type"]).as_ref() != Some(&c.plan) {
        nonempty(&mut extra, "plan_type", &c.plan);
    }
    if let Some(original) = until.filter(|v| {
        let text = v
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| v.to_string());
        date(&text).unwrap_or_default() == c.until
    }) {
        extra.insert("subscription_active_until".into(), original);
    } else if !inferred.until
        || claim(&["chatgpt_subscription_active_until"])
            .as_deref()
            .and_then(date)
            .as_ref()
            != Some(&c.until)
    {
        nonempty(&mut extra, "subscription_active_until", &c.until);
    }
    Ok(Value::Object(extra))
}

pub fn export(rows: &[&Account], root: &Path, include_private: bool) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(!rows.is_empty(), "没有可导出的账号");
    let result: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(i, a)| {
            export_row(a, root, include_private)
                .map_err(|e| anyhow::anyhow!("第 {} 条导出失败，{e}", i + 1))
        })
        .collect::<Result<_>>()?;
    Ok(Zeroizing::new(serde_json::to_vec_pretty(&result)?))
}

#[cfg(test)]
mod tests;

pub(crate) fn new_rows(rows: &[Incoming], m: &Model) -> Vec<bool> {
    catalog::new_addresses(
        m.accounts.iter().map(|a| a.contact.email.as_str()),
        rows.iter().map(|a| a.contact.email.as_str()),
    )
}

pub(crate) fn retain_new(rows: &mut Vec<Incoming>, m: &Model) -> usize {
    let mask = new_rows(rows, m);
    let before = rows.len();
    let mut keep = mask.into_iter();
    rows.retain(|_| keep.next() == Some(true));
    before - rows.len()
}

/// Start with the normal public metadata export. Never leak unselected
/// private extensions when only one of the two checkboxes is selected.
pub(crate) fn export_selection(
    rows: &[&Account],
    root: &Path,
    [meta, pass, otp]: [bool; 3],
) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(!rows.is_empty(), "没有可导出的账号");
    let mut result = Vec::new();
    for (n, a) in rows.iter().enumerate() {
        let mut value =
            export_row(a, root, false).with_context(|| format!("第 {} 条导出核对失败", n + 1))?;
        let object = value.as_object_mut().context("导出格式无效")?;
        if meta {
            nonempty(object, "account_note", &a.contact.note);
        } else {
            for key in ["tags", "group", "account_note"] {
                object.remove(key);
            }
        }
        if pass || otp {
            let fields = Fields::load(a)?;
            for (key, item) in fields.extra {
                if (pass && matches!(key.as_str(), "account_password" | "accountPassword"))
                    || (otp && matches!(key.as_str(), "two_factor_secret" | "twoFactorSecret"))
                {
                    object.insert(key, item);
                }
            }
        }
        result.push(value);
    }
    Ok(Zeroizing::new(serde_json::to_vec_pretty(&result)?))
}
