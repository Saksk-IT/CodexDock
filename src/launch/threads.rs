//! Local Desktop thread access. Shared with recovery, but independent of its
//! policies, journal and dispatch queue. Only explicit clicks navigate.
use super::{bridge::Client, state, *};
use crate::{model::now, transfer};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;
mod dialogue;
pub(crate) use dialogue::read_dialogue;
#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize, Default)]
pub(super) struct Current {
    pub id: Uuid,
    pub active: bool,
    pub waiting: bool,
    pub local: bool,
    pub cwd: PathBuf,
    pub project: Option<String>,
    pub model: Option<String>,
    pub turn: Option<Uuid>,
    pub state: Option<String>,
    pub completed: Option<i64>,
    pub error: Option<String>,
}
pub(super) type Snapshot = HashMap<Uuid, Current>;
pub(super) trait Native {
    fn invoke(&self, request: Value) -> Result<Value>;
}
impl Native for Client {
    fn invoke(&self, request: Value) -> Result<Value> {
        self.call(request)
    }
}

pub(super) fn authenticated(unit: &Unit, account: &Account, root: &Path) -> Result<()> {
    ensure!(
        unit.bound() == Some(&account.id) && unit.home(root) == account.home(root),
        "账号绑定已变化"
    );
    transfer::checked_login(account, root)?;
    Ok(())
}

pub(super) fn call(client: &impl Native, account: &Account, mut req: Value) -> Result<Value> {
    req["email"] = json!(account.contact.email);
    req["user"] = json!(account.uid);
    req["workspace"] = json!(account.workspace.account_id);
    let reply = client.invoke(req)?;
    ensure!(reply["mismatch"] != true, "原生登录身份已变化");
    Ok(reply)
}

pub(super) fn snapshot(client: &impl Native, account: &Account, ids: &[Uuid]) -> Result<Snapshot> {
    let mut state = HashMap::new();
    for chunk in ids.chunks(40).chain(ids.is_empty().then_some(&[][..])) {
        let mut res = call(client, account, json!({"op":"scan","ids":chunk}))?;
        let rows: Vec<Current> = serde_json::from_value(res["rows"].take())?;
        for row in rows {
            if let Some(old) = state.insert(row.id, row.clone()) {
                ensure!(
                    old.active == row.active && old.turn == row.turn && old.waiting == row.waiting,
                    "会话状态正在变化"
                );
            }
        }
    }
    ensure!(
        ids.iter().all(|i| state.contains_key(i)),
        "原生会话清单不完整"
    );
    Ok(state)
}

pub(crate) fn open(unit: &Unit, account: &Account, root: &Path, id: Uuid) -> Result<()> {
    authenticated(unit, account, root)?;
    let client = Client::open(unit, root)?;
    navigate(&client, account, id)
}

fn navigate(client: &impl Native, account: &Account, id: Uuid) -> Result<()> {
    ensure!(
        call(client, account, json!({"op":"open","id":id}))?["opened"] == true,
        "无法打开原会话，请核对实例连接"
    );
    Ok(())
}

pub(crate) use codexdock_core::sessions::Status;
impl Current {
    pub(super) fn turn_state(&self, confirmed_empty: bool) -> codexdock_core::recovery::Turn {
        codexdock_core::recovery::inspect(
            self.active,
            self.waiting,
            self.turn.is_some(),
            self.state.as_deref(),
            self.error.as_deref(),
            confirmed_empty,
        )
    }

    fn status(&self) -> Status {
        self.turn_state(false).into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Thread {
    pub id: Uuid,
    pub turn: Option<Uuid>,
    pub title: String,
    pub project: String,
    pub directory: PathBuf,
    pub updated: i64,
    pub status: Status,
}

// The adapter always adds *all* active threads, even if the SQLite index
// hasn't caught up. Limit only the extra lookups for recent terminal turns.
fn recent(db: &Connection, since: i64) -> Result<Vec<Uuid>> {
    let mut q = db.prepare(
        "SELECT id FROM threads WHERE archived=0 AND source='vscode' AND originator='Codex Desktop'
        AND (thread_source IS NULL OR thread_source='user') AND attached_thread_parent_id IS NULL
        AND agent_nickname IS NULL AND agent_role IS NULL AND model_provider='openai'
        AND updated_at>=? ORDER BY updated_at DESC,id LIMIT 16",
    )?;
    let mut ids = Vec::new();
    for id in q.query_map([since], |r| r.get::<_, String>(0))? {
        if let Ok(id) = Uuid::parse_str(&id?) {
            ids.push(id);
        }
    }
    Ok(ids)
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collect(
    client: &impl Native,
    account: &Account,
    db: &Connection,
    since: i64,
) -> Result<Vec<Thread>> {
    let ids = recent(db, since)?;
    let state = snapshot(client, account, &ids)?;
    let mut metadata =
        db.prepare("SELECT substr(title,1,140),updated_at,archived FROM threads WHERE id=?")?;
    let mut rows = Vec::new();
    for t in state.values().filter(|t| t.local) {
        let info: Option<(String, i64, bool)> = metadata
            .query_row([t.id.to_string()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let (title, updated) = match info {
            Some((title, updated, false)) => (single_line(&title), updated),
            None if t.active => (String::new(), 0),
            _ => continue,
        };
        // Merely reopening an older thread can update its title or timestamp.
        if !t.active
            && (updated < since || t.turn.is_none() || t.completed.is_some_and(|at| at < since))
        {
            continue;
        }
        rows.push(Thread {
            id: t.id,
            turn: t.turn,
            title: if title.is_empty() {
                format!("会话 {}", &t.id.to_string()[..8])
            } else {
                title
            },
            directory: t.cwd.clone(),
            project: t
                .cwd
                .file_name()
                .map(|p| single_line(&p.to_string_lossy()))
                .unwrap_or_default(),
            updated,
            status: t.status(),
        });
    }
    rows.sort_by_key(|r| (r.status, std::cmp::Reverse(r.updated), r.id));
    Ok(rows)
}

// UI snapshots only identify candidates. Resolve the directory from the
// current Desktop and local index, never a path or prompt entered in a form.
fn checked_directory(
    client: &impl Native,
    account: &Account,
    db: &Connection,
    item: &Thread,
) -> Result<PathBuf> {
    ensure!(
        item.status.can_resume() && item.turn.is_some(),
        "会话状态不允许恢复"
    );
    let state = snapshot(client, account, &[item.id])?;
    let live = state.get(&item.id).context("未找到原会话")?;
    ensure!(
        live.local
            && !live.active
            && !live.waiting
            && live.turn == item.turn
            && live.status() == item.status,
        "会话已变化，请刷新后核对"
    );
    let original:String=db.query_row("SELECT cwd FROM threads WHERE id=? AND archived=0 AND source='vscode' AND originator='Codex Desktop'
        AND (thread_source IS NULL OR thread_source='user') AND attached_thread_parent_id IS NULL
        AND agent_nickname IS NULL AND agent_role IS NULL AND model_provider='openai' AND updated_at=?",
        rusqlite::params![item.id.to_string(),item.updated],|r|r.get(0)).context("会话索引已变化，请刷新")?;
    ensure!(
        live.cwd == item.directory && live.cwd.is_absolute() && live.cwd.is_dir(),
        "原项目目录已变化或不可用"
    );
    let dir = live.cwd.canonicalize().context("无法核对项目目录")?;
    ensure!(
        Path::new(&original).is_absolute()
            && Path::new(&original).canonicalize().ok().as_ref() == Some(&dir),
        "原项目与本地索引不一致"
    );
    Ok(dir)
}

// Only an explicit confirmation reaches this function. Never dispatch a turn.
pub(crate) async fn resume_terminals(
    unit: &Unit,
    account: &Account,
    root: &Path,
    cli: &Path,
    route: Option<Route>,
    items: Vec<Thread>,
) -> Result<()> {
    use std::sync::{LazyLock, Mutex};
    static OPEN: LazyLock<Mutex<HashMap<Uuid, Started>>> = LazyLock::new(Default::default);
    ensure!(
        (1..=codexdock_core::sessions::MANUAL_LIMIT).contains(&items.len()),
        "请选择会话"
    );
    ensure!(unit.proxy == route.as_ref().map(|r| r.id), "实例代理已变化");
    ensure!(account.active() && running(unit)?, "请先启动并验证原实例");
    authenticated(unit, account, root)?;
    let client = Client::open(unit, root)?;
    let db = state::history(&unit.home(root)).context("无法读取会话索引")?;
    let mut dirs = std::collections::HashSet::new();
    let mut plan = vec![];
    for item in items {
        if let Some(old) = OPEN.lock().unwrap().get(&item.id).copied() {
            ensure!(
                !process_running(old.pid, old.birth)?,
                "所选会话已经在终端打开"
            );
        }
        let dir = checked_directory(&client, account, &db, &item)?;
        ensure!(dirs.insert(dir.clone()), "同一项目目录请只选择一条会话");
        plan.push((item, dir));
    }
    for (n, (item, dir)) in plan.into_iter().enumerate() {
        let result: Result<()> = async {
            let lease = Lease::open_for(route.clone(), Some(unit.number)).await?;
            authenticated(unit, account, root)?;
            ensure!(
                running(unit)? && checked_directory(&client, account, &db, &item)? == dir,
                "原项目或实例已变化"
            );
            let mut cmd = clean_command(cli, &unit.home(root), &dir, lease.endpoint());
            cmd.arg("resume").arg(item.id.to_string());
            let child = cmd
                .creation_flags(CREATE_NEW_CONSOLE.0)
                .spawn()
                .context("无法启动恢复终端")?;
            let started = child_identity(&child)?;
            OPEN.lock().unwrap().insert(item.id, started);
            lease.attach(started).await?;
            Ok(())
        }
        .await;
        if let Err(e) = result {
            bail!(
                "已启动 {n} 个终端，第 {} 项未能确认，请检查已打开的终端。{e}",
                n + 1
            );
        }
    }
    Ok(())
}

pub(crate) fn monitor(unit: &Unit, account: &Account, root: &Path) -> Result<Vec<Thread>> {
    authenticated(unit, account, root)?;
    let client = Client::open(unit, root)?;
    let db = state::history(&unit.home(root)).context("无法读取会话索引")?;
    db.busy_timeout(Duration::from_millis(200))?;
    let since = (now() - 900).max(unit.profile.last_launched_at.unwrap_or_default());
    collect(&client, account, &db, since)
}

/// A deliberate visit to the session page is independent of tray monitoring.
/// Keep offline rows unobserved. Never infer a completion from local metadata.
pub(crate) fn list(unit: &Unit, account: &Account, root: &Path) -> Result<Vec<Thread>> {
    authenticated(unit, account, root)?;
    let db = state::history(&unit.home(root)).context("无法读取会话索引")?;
    db.busy_timeout(Duration::from_millis(200))?;
    if let Ok(client) = Client::open(unit, root) {
        return collect(&client, account, &db, 0);
    }
    let mut result = vec![];
    let mut query = db.prepare(
        "SELECT substr(title,1,140),updated_at,cwd FROM threads WHERE id=? AND archived=0",
    )?;
    for id in recent(&db, 0)? {
        let (title, updated, cwd): (String, i64, String) =
            query.query_row([id.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        result.push(Thread {
            id,
            turn: None,
            title: single_line(&title),
            directory: PathBuf::from(&cwd),
            project: Path::new(&cwd)
                .file_name()
                .map(|p| single_line(&p.to_string_lossy()))
                .unwrap_or_default(),
            updated,
            status: Status::Unknown,
        });
    }
    Ok(result)
}
