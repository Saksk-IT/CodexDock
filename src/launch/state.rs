//! Stopped-profile preparation adapted from Cockpit Tools. See NOTICE.md.
//! Only local navigation belongs to an instance. Account identity, remote
//! connections and cloud preferences remain under Desktop's own owner keys.
use crate::transfer;
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde_json::{json, Map, Value};
use std::{fs, path::Path, time::Duration};
use uuid::Uuid;
use zeroize::Zeroizing;

const OWNER: &str = "electron-renderer-content-owner";
const LOCAL: &[&str] = &[
    "open-in-target-preferences",
    "worktree-repository-preferences",
    "active-workspace-roots",
    "electron-saved-workspace-roots",
    "electron-workspace-root-labels",
    "local-projects",
    "app-server-project-id-by-legacy-project-id-by-host",
    "app-server-projects-migration-by-host",
    "selected-project",
    "project-writable-roots",
    "project-appearances",
    "project-files",
    "pinned-thread-ids",
    "app-server-migrated-pinned-thread-ids-by-host",
    "pinned-project-ids",
    "sidebar-project-thread-orders",
    "sidebar-thread-metadata",
    "thread-project-assignments",
    "thread-project-membership-host-ids",
    "thread-writable-roots",
    "thread-workspace-root-hints",
    "thread-projectless-output-directories",
    "projectless-thread-ids",
    "project-order",
];
const SHARED: &[&str] = &[
    "last_completed_onboarding",
    "electron:onboarding-projectless-completed",
    "ctrl-tab-shortcut-notice-shown",
    "number-shortcut-notice-shown",
    "thread-sort-key",
];

pub(super) fn history(home: &Path) -> Option<Connection> {
    let (_, path) = fs::read_dir(home)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name
                .to_str()?
                .strip_prefix("state_")?
                .strip_suffix(".sqlite")?
                .parse::<u32>()
                .ok()?;
            Some((version, entry.path()))
        })
        .max_by_key(|(v, _)| *v)?;
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()
}

/// Pre-upgrade profiles have no reliable instance history. Only show offline
/// candidates and let the user explicitly select which old workspace to use.
pub fn old_profiles(root: &Path, model: &crate::model::Model) -> Result<Vec<(Uuid, String)>> {
    use std::os::windows::fs::MetadataExt;
    let base = root.join("profiles");
    let mut entries = Vec::new();
    if !base.try_exists()? {
        return Ok(entries);
    }
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|s| Uuid::parse_str(s).ok()) else {
            continue;
        };
        let path = entry.path();
        if entry.metadata()?.file_attributes() & 0x400 != 0
            || model
                .units
                .iter()
                .any(|u| u.home(root) == path || u.restore_from == Some(id))
            || !(path.join("desktop").is_dir() || path.join("sessions").is_dir())
        {
            continue;
        }
        let summary = history(&path).and_then(|db| {
            db.query_row(
                "SELECT count(*),max(updated_at) FROM threads WHERE archived=0",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
            )
            .ok()
        });
        let stamp = summary.and_then(|(_, stamp)| stamp).or_else(|| {
            fs::metadata(path.join("desktop"))
                .ok()?
                .modified()
                .ok()
                .map(|t| chrono::DateTime::<chrono::Local>::from(t).timestamp())
        });
        let count = summary
            .map(|(n, _)| format!("{n} 条会话"))
            .unwrap_or_else(|| "旧配置".into());
        let label = model
            .accounts
            .iter()
            .find(|a| a.id == id.to_string())
            .map(|a| a.contact.email.as_str())
            .unwrap_or("旧目录");
        entries.push((
            id,
            format!(
                "{}  ·  {count}  ·  {}  ·  {label}",
                crate::view::date(stamp),
                &id.to_string()[..8]
            ),
        ));
    }
    Ok(entries)
}

pub(super) fn last_cli_thread(home: &Path, dir: &Path) -> Option<Uuid> {
    let db = history(home)?;
    let id: String = db
        .query_row(
            "SELECT id FROM threads WHERE archived=0 AND source='cli'
         AND cwd COLLATE NOCASE IN (?1,?2) ORDER BY updated_at DESC LIMIT 1",
            params![
                dir.to_string_lossy(),
                dir.canonicalize().ok()?.to_string_lossy()
            ],
            |row| row.get(0),
        )
        .ok()?;
    Uuid::parse_str(&id).ok()
}

fn merge(target: &mut Value, other: &Value) {
    match (target, other) {
        (a @ Value::Null, b) => *a = b.clone(),
        (Value::Array(a), Value::Array(b)) => {
            for item in b {
                if !a.contains(item) {
                    a.push(item.clone());
                }
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in b {
                merge(a.entry(key).or_insert(Value::Null), value);
            }
        }
        _ => {}
    }
}

fn inherit(state: &Map<String, Value>, from: &str, to: &str) -> Map<String, Value> {
    let mut updates = Map::new();
    for key in LOCAL {
        let src = format!("electron-owner-value:{key}:{from}");
        let dest = format!("electron-owner-value:{key}:{to}");
        let Some(mut value) = state.get(&src).cloned() else {
            continue;
        };
        if let Some(previous) = state.get(&dest) {
            merge(&mut value, previous);
        }
        if state.get(&dest) != Some(&value) {
            updates.insert(dest, value);
        }
    }
    let src = format!("electron-owner-atoms:{from}");
    let dest = format!("electron-owner-atoms:{to}");
    let mut atoms = state
        .get(&dest)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for key in SHARED {
        if let Some(v) = state.get(&src).and_then(|v| v.get(key)) {
            atoms.insert(key.to_string(), v.clone());
        }
    }
    if !atoms.is_empty() && state.get(&dest).and_then(Value::as_object) != Some(&atoms) {
        updates.insert(dest, Value::Object(atoms));
    }
    updates
}

fn put(db: &Connection, scope: &str, key: &str, value: &Value) -> Result<()> {
    db.execute(
        "INSERT INTO settings(scope,key,value) VALUES(?,?,?)
        ON CONFLICT(scope,key) DO UPDATE SET value=excluded.value",
        params![scope, key, value.to_string()],
    )?;
    Ok(())
}

// Current Desktop builds store the last open view as a separate SQLite atom.
// A cloud URL, missing thread or archived chat is never a restore candidate.
fn route_id(route: &Value) -> Option<Uuid> {
    let path = route["route"].as_str()?;
    Uuid::parse_str(path.strip_prefix("/local/")?).ok()
}

pub(super) fn desktop_thread(home: &Path) -> Option<Uuid> {
    let db = Connection::open_with_flags(
        home.join(".codex-global-state.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    if db
        .pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))
        .ok()?
        != 1
    {
        return None;
    }
    let get = |scope: &str, key: &str| -> Option<Value> {
        let raw = db
            .query_row(
                "SELECT value FROM settings WHERE scope=? AND key=?",
                params![scope, key],
                |row| row.get::<_, String>(0),
            )
            .ok()?;
        serde_json::from_str(&raw).ok()
    };
    let owner = get("global", OWNER)?;
    let scope = format!("electron-owner-atoms:{}", owner.as_str()?);
    route_id(&get(&scope, "desktop-last-route-v1")?)
}

fn local_route(home: &Path, route: &Value, projects: Option<&Value>) -> Option<Value> {
    let id = route_id(route)?;
    let db = history(home)?;
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM threads WHERE id=? AND archived=0)",
            [id.to_string()],
            |row| row.get(0),
        )
        .ok()?;
    if !exists {
        return None;
    }
    let mut result = json!({"route": format!("/local/{id}")});
    if let Some(row) = route["row"].as_object() {
        for (key, val) in row {
            if val
                .as_str()
                .and_then(|s| s.strip_prefix("unified-project:"))
                .is_some_and(|id| projects.is_some_and(|v| v.get(id).is_some()))
            {
                result["row"][key] = val.clone();
            }
        }
    }
    Some(result)
}

fn prepare_sqlite(home: &Path, path: &Path, to: &str) -> Result<()> {
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.busy_timeout(Duration::from_millis(1500))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: u32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version != 1 {
        return Ok(());
    }
    let mut state = Map::new();
    {
        let mut statement = tx.prepare(
            "SELECT key,value FROM settings WHERE scope='global'
            AND (key IN ('electron-renderer-content-owner','local-projects')
              OR key LIKE 'electron-owner-value:%' OR key LIKE 'electron-owner-atoms:%')",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            state.insert(
                row.get(0)?,
                serde_json::from_str(&row.get::<_, String>(1)?)?,
            );
        }
    }
    let Some(from) = state
        .get(OWNER)
        .and_then(Value::as_str)
        .filter(|&s| s != to)
    else {
        return Ok(());
    };
    for (k, v) in inherit(&state, from, to) {
        put(&tx, "global", &k, &v)?;
    }
    let source = format!("electron-owner-atoms:{from}");
    let target = format!("electron-owner-atoms:{to}");
    for key in SHARED.iter().copied().chain([
        "desktop-last-route-v1",
        "flat-project-sidebar-preferences-v1",
    ]) {
        let Some(raw) = tx
            .query_row(
                "SELECT value FROM settings WHERE scope=? AND key=?",
                params![source, key],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        else {
            continue;
        };
        let value: Value = serde_json::from_str(&raw)?;
        if key == "desktop-last-route-v1" {
            if let Some(route) = local_route(home, &value, state.get("local-projects")) {
                put(&tx, &target, key, &route)?;
            }
        } else {
            put(&tx, &target, key, &value)?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn prepare(home: &Path) -> Result<()> {
    let auth = home.join("auth.json");
    if !auth.try_exists()? {
        return Ok(());
    }
    let Some(owner) = transfer::renderer_owner(&Zeroizing::new(fs::read(auth)?)) else {
        return Ok(());
    };
    let sqlite = home.join(".codex-global-state.sqlite");
    if sqlite.try_exists()? {
        return prepare_sqlite(home, &sqlite, &owner).context("无法接续实例的桌面状态，请稍后重试");
    }
    let legacy = home.join(".codex-global-state.json");
    if !legacy.try_exists()? {
        return Ok(());
    }
    let before = fs::read(&legacy)?;
    let mut state: Map<String, Value> =
        serde_json::from_slice(before.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&before))?;
    let Some(from) = state
        .get(OWNER)
        .and_then(Value::as_str)
        .filter(|s| **s != owner)
    else {
        return Ok(());
    };
    let changes = inherit(&state, from, &owner);
    if !changes.is_empty() {
        state.extend(changes);
        ensure!(before == fs::read(&legacy)?, "桌面状态正在变化，请稍后重试");
        transfer::write_atomic(&legacy, &serde_json::to_vec(&state)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Sandbox;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

    fn fixture() -> (Sandbox, String) {
        let t = Sandbox::new();
        fs::create_dir_all(&t.0).unwrap();
        let payload = URL_SAFE_NO_PAD.encode(
            json!({"https://api.openai.com/auth":{
                "user_id":"fixture-user","chatgpt_account_id":"fixture-team"
            }})
            .to_string(),
        );
        let bytes = json!({"tokens":{"access_token": format!("test.{payload}.test")}}).to_string();
        fs::write(t.0.join("auth.json"), &bytes).unwrap();
        let owner = transfer::renderer_owner(bytes.as_bytes()).unwrap();
        (t, owner)
    }

    fn get(db: &Connection, scope: &str, key: &str) -> Option<Value> {
        let raw = db
            .query_row(
                "SELECT value FROM settings WHERE scope=? AND key=?",
                [scope, key],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .unwrap()?;
        Some(serde_json::from_str(&raw).unwrap())
    }

    #[test]
    fn sqlite_switch_recovers_only_local_navigation_and_cli_selects_matching_project() {
        let (t, owner) = fixture();
        let id = Uuid::new_v4();
        let cli = Uuid::new_v4();
        let index = Connection::open(t.0.join("state_5.sqlite")).unwrap();
        index.execute_batch("CREATE TABLE threads(id TEXT, archived INTEGER, source TEXT, cwd TEXT, updated_at INTEGER)").unwrap();
        for (thread, archived, source, dir, stamp) in [
            (id, 0, "vscode", t.0.clone(), 10),
            (cli, 0, "cli", t.0.clone(), 1),
            (Uuid::new_v4(), 0, "cli", t.0.join("other"), 3),
            (Uuid::new_v4(), 1, "cli", t.0.clone(), 5),
        ] {
            index
                .execute(
                    "INSERT INTO threads VALUES(?,?,?,?,?)",
                    params![
                        thread.to_string(),
                        archived,
                        source,
                        dir.to_string_lossy(),
                        stamp
                    ],
                )
                .unwrap();
        }
        assert_eq!(last_cli_thread(&t.0, &t.0), Some(cli));
        let db = Connection::open(t.0.join(".codex-global-state.sqlite")).unwrap();
        db.execute_batch("PRAGMA user_version=1; CREATE TABLE settings(scope TEXT,key TEXT,value TEXT, PRIMARY KEY(scope,key))").unwrap();
        let source = "electron-owner-atoms:previous";
        let target = format!("electron-owner-atoms:{owner}");
        put(&db, "global", OWNER, &json!("previous")).unwrap();
        put(&db, "global", "local-projects", &json!({"p": {}})).unwrap();
        put(
            &db,
            "global",
            "electron-owner-value:project-order:previous",
            &json!(["p", "q"]),
        )
        .unwrap();
        let order = format!("electron-owner-value:project-order:{owner}");
        put(&db, "global", &order, &json!(["q", "other"])).unwrap();
        put(
            &db,
            "global",
            "electron-owner-value:remote-projects:previous",
            &json!(["private"]),
        )
        .unwrap();
        let route = json!({"route": format!("/local/{id}"), "row":{"project":"unified-project:p"}});
        put(&db, source, "desktop-last-route-v1", &route).unwrap();
        put(&db, source, "last_completed_onboarding", &json!(true)).unwrap();
        put(&db, source, "private", &json!("alice")).unwrap();
        put(&db, &target, "private", &json!("bob")).unwrap();
        prepare(&t.0).unwrap();
        assert_eq!(get(&db, "global", &order), Some(json!(["p", "q", "other"])));
        assert_eq!(
            get(
                &db,
                "global",
                &format!("electron-owner-value:remote-projects:{owner}")
            ),
            None
        );
        assert_eq!(
            get(&db, &target, "desktop-last-route-v1"),
            Some(route.clone())
        );
        assert_eq!(
            get(&db, &target, "last_completed_onboarding"),
            Some(json!(true))
        );
        assert_eq!(get(&db, &target, "private"), Some(json!("bob")));
        assert_eq!(get(&db, "global", OWNER), Some(json!("previous")));
        assert!(local_route(&t.0, &json!({"route":"/cloud/other"}), None).is_none());
        index.execute("UPDATE threads SET archived=1", []).unwrap();
        assert!(local_route(&t.0, &route, None).is_none());
        assert!(last_cli_thread(&t.0, &t.0).is_none());
    }

    #[test]
    fn json_fallback_does_not_copy_private_atoms_or_rewrite_same_owner() {
        let (t, owner) = fixture();
        let file = t.0.join(".codex-global-state.json");
        let mut state = json!({OWNER:"previous", "electron-owner-atoms:previous":{
            "thread-sort-key":"modified","private":true
        },"electron-owner-value:active-workspace-roots:previous":["demo"]});
        fs::write(&file, state.to_string()).unwrap();
        prepare(&t.0).unwrap();
        state = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            state[format!("electron-owner-atoms:{owner}")],
            json!({"thread-sort-key":"modified"})
        );
        assert_eq!(
            state[format!("electron-owner-value:active-workspace-roots:{owner}")],
            json!(["demo"])
        );
        state[OWNER] = json!(owner);
        let raw = serde_json::to_vec_pretty(&state).unwrap();
        fs::write(&file, &raw).unwrap();
        prepare(&t.0).unwrap();
        assert_eq!(fs::read(file).unwrap(), raw);
    }

    #[test]
    #[ignore = "set CODEXDOCK_TEST_SNAPSHOT to a stopped local backup with a saved route"]
    fn copied_desktop_snapshot_keeps_threads_project_and_route() {
        let Some(path) = std::env::var_os("CODEXDOCK_TEST_SNAPSHOT") else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        let (t, owner) = fixture();
        for name in [".codex-global-state.sqlite", "state_5.sqlite"] {
            fs::copy(path.join(name), t.0.join(name)).unwrap();
        }
        let db = Connection::open(t.0.join(".codex-global-state.sqlite")).unwrap();
        let old = get(&db, "global", OWNER).unwrap();
        let from = format!("electron-owner-atoms:{}", old.as_str().unwrap());
        let to = format!("electron-owner-atoms:{owner}");
        let before = get(&db, &from, "desktop-last-route-v1").unwrap();
        let thread_count = || {
            history(&t.0)
                .unwrap()
                .query_row("SELECT count(*) FROM threads WHERE archived=0", [], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap()
        };
        let n = thread_count();
        let p = get(&db, "global", "local-projects").unwrap();
        prepare(&t.0).unwrap();
        let after = get(&db, &to, "desktop-last-route-v1").unwrap();
        assert!(before == after && get(&db, "global", "local-projects").unwrap() == p);
        assert_eq!(thread_count(), n);
        assert!(n > 0);
        println!(
            "Verified {n} local threads, {} projects and local route in isolated copy",
            p.as_object().unwrap().len()
        );
    }
}
