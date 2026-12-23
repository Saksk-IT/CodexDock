use super::*;
use crate::tests::account;
use std::cell::RefCell;

#[derive(Default)]
struct Desktop {
    rows: Vec<Current>,
    requests: RefCell<Vec<Value>>,
    mismatch: bool,
}
impl Native for Desktop {
    fn invoke(&self, request: Value) -> Result<Value> {
        self.requests.borrow_mut().push(request.clone());
        if self.mismatch {
            return Ok(json!({"mismatch":true}));
        }
        match request["op"].as_str() {
            Some("scan") => {
                let ids: Vec<Uuid> = serde_json::from_value(request["ids"].clone())?;
                let rows: Vec<_> = self
                    .rows
                    .iter()
                    .filter(|r| r.active || ids.contains(&r.id))
                    .collect();
                Ok(json!({"rows":rows}))
            }
            Some("open") => {
                Ok(json!({"opened":self.rows.iter().any(|r|r.local && json!(r.id)==request["id"])}))
            }
            _ => panic!("monitor must never dispatch or interrupt a turn"),
        }
    }
}
fn current(state: &str) -> Current {
    Current {
        id: Uuid::new_v4(),
        local: true,
        active: state == "inProgress",
        cwd: PathBuf::from(r"C:\work\taskbar"),
        state: Some(state.into()),
        turn: Some(Uuid::new_v4()),
        ..Default::default()
    }
}
fn fixture() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY, title TEXT, updated_at INTEGER,
        archived INTEGER DEFAULT 0, source TEXT DEFAULT 'vscode', originator TEXT DEFAULT 'Codex Desktop',
        thread_source TEXT DEFAULT 'user', attached_thread_parent_id TEXT, agent_nickname TEXT,
        agent_role TEXT, model_provider TEXT DEFAULT 'openai')").unwrap();
    db
}
fn index(db: &Connection, t: &Current, updated: i64) {
    db.execute(
        "INSERT INTO threads(id,title,updated_at) VALUES(?,?,?)",
        rusqlite::params![t.id.to_string(), "  修复\r\n  任务栏   ", updated],
    )
    .unwrap();
}

#[test]
fn observes_live_and_recent_local_threads_without_recovery_or_messages() {
    let a = account(0);
    let db = fixture();
    let mut api = Desktop::default();
    let mut wait = current("inProgress");
    wait.waiting = true;
    let running = current("inProgress");
    let failed = current("failed");
    let done = current("completed");
    let old = current("completed");
    let archived = current("inProgress");
    let child = Current {
        local: false,
        ..current("inProgress")
    };
    for t in [&wait, &failed, &done, &archived] {
        index(&db, t, 105)
    }
    index(&db, &old, 80);
    db.execute(
        "UPDATE threads SET archived=1 WHERE id=?",
        [archived.id.to_string()],
    )
    .unwrap();
    let chosen = wait.id;
    let before_index = running.id;
    api.rows = vec![running, done, archived, wait, old, child, failed];
    let rows = collect(&api, &a, &db, 100).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.status).collect::<Vec<_>>(),
        [
            Status::Waiting,
            Status::Failed,
            Status::Running,
            Status::Done
        ]
    );
    assert_eq!(rows[0].title, "修复 任务栏");
    assert_eq!(rows[0].project, "taskbar");
    assert_eq!(rows[0].id, chosen);
    assert_eq!(rows[2].id, before_index);
    assert!(!rows[2].title.is_empty());
    assert_eq!(api.requests.borrow().len(), 1);
    navigate(&api, &a, chosen).unwrap();
    let calls = api.requests.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["op"], "scan");
    assert_eq!(calls[0]["ids"].as_array().unwrap().len(), 3);
    assert_eq!(calls[1]["op"], "open");
    assert_eq!(calls[1]["id"], json!(chosen));
    for call in calls.iter() {
        assert_eq!(call["email"], a.contact.email);
        assert_eq!(call["user"], json!(a.uid));
        assert_eq!(call["workspace"], json!(a.workspace.account_id));
        assert!(call.get("prompt").is_none());
    }
}

#[test]
fn terminal_recheck_uses_original_index_and_never_sends_a_message() {
    let tmp = crate::tests::Sandbox::new();
    std::fs::create_dir_all(&tmp.0).unwrap();
    let mut t = current("completed");
    t.cwd = tmp.0.clone();
    let db = fixture();
    db.execute_batch("ALTER TABLE threads ADD COLUMN cwd TEXT")
        .unwrap();
    index(&db, &t, 88);
    db.execute("UPDATE threads SET cwd=?", [tmp.0.to_str().unwrap()])
        .unwrap();
    let mut api = Desktop {
        rows: vec![t.clone()],
        ..Default::default()
    };
    let a = account(0);
    let item = collect(&api, &a, &db, 0).unwrap().pop().unwrap();
    assert_eq!(
        checked_directory(&api, &a, &db, &item).unwrap(),
        tmp.0.canonicalize().unwrap()
    );
    for bad in [
        Current {
            active: true,
            ..t.clone()
        },
        Current {
            waiting: true,
            ..t.clone()
        },
        Current {
            local: false,
            ..t.clone()
        },
        Current {
            turn: Some(Uuid::new_v4()),
            ..t.clone()
        },
        Current {
            cwd: PathBuf::new(),
            ..t.clone()
        },
    ] {
        api.rows = vec![bad];
        assert!(checked_directory(&api, &a, &db, &item).is_err());
    }
    api.rows = vec![t];
    api.mismatch = true;
    assert!(checked_directory(&api, &a, &db, &item).is_err());
    api.mismatch = false;
    db.execute("UPDATE threads SET archived=1", []).unwrap();
    assert!(checked_directory(&api, &a, &db, &item).is_err());
    assert!(api.requests.borrow().iter().all(|r| r["op"] == "scan"));
}

#[test]
fn no_false_idle_on_incomplete_or_mismatched_snapshot() {
    let a = account(1);
    let db = fixture();
    let mut api = Desktop::default();
    assert!(collect(&api, &a, &db, 0).unwrap().is_empty());
    let t = current("completed");
    index(&db, &t, 11);
    assert!(collect(&api, &a, &db, 0).is_err());
    assert!(navigate(&api, &a, t.id).is_err());
    api.rows.push(t.clone());
    api.rows[0].completed = Some(1);
    assert!(collect(&api, &a, &db, 10).unwrap().is_empty());
    api.mismatch = true;
    assert!(collect(&api, &a, &db, 0).is_err());
    assert!(navigate(&api, &a, t.id).is_err());
}

#[test]
fn no_running_marker_for_stale_turn_and_no_cap_on_active_threads() {
    let mut t = current("inProgress");
    t.active = false;
    assert_eq!(t.status(), Status::Unknown);
    assert_eq!(current("interrupted").status(), Status::Stopped);
    let db = fixture();
    let mut api = Desktop::default();
    for i in 0..25 {
        let t = current("inProgress");
        index(&db, &t, i);
        api.rows.push(t);
    }
    assert_eq!(recent(&db, 0).unwrap().len(), 16);
    let rows = collect(&api, &account(1), &db, 0).unwrap();
    assert_eq!(rows.len(), 25);
    assert!(rows.iter().all(|r| r.status == Status::Running));
    assert_eq!(rows[0].updated, 24);
}
