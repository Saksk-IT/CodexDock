//! Resolve the exact local thread before closing a client. Read only a bounded
//! tail of its rollout. Message text is never evidence that a turn failed.
use super::{state, InstanceLaunchMode, Unit};
use crate::model::now;
use rusqlite::params;
use serde_json::Value;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub thread: Uuid,
    pub turn: Uuid,
    pub dir: PathBuf,
    pub interrupted: bool,
}

pub(crate) struct SessionPreview {
    pub title: String,
    pub updated: Option<i64>,
    pub note: &'static str,
}

const MISSING: &str = "未找到可恢复的本地会话";
const UNKNOWN: &str = "无法确认任务状态";
const BUSY: &str = "任务进行中，等待结束";
const CHANGED: &str = "会话已变化，等待下次检查";
const ABORTED: &str = "已手动停止，不续跑";
const FAILED: &str = "任务因其他错误停止";

#[derive(Debug)]
struct End {
    turn: Uuid,
    quota: bool,
    completed: i64,
}

fn last_end(home: &Path, thread: Uuid, path: &Path) -> Result<End, &'static str> {
    // A copied profile can still reference another instance's absolute path.
    let root = home.canonicalize().map_err(|_| MISSING)?.join("sessions");
    let path = path.canonicalize().map_err(|_| MISSING)?;
    if !path.starts_with(root)
        || !path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| name.ends_with(&format!("-{thread}.jsonl")))
    {
        return Err(MISSING);
    }
    let mut file = File::open(path).map_err(|_| UNKNOWN)?;
    let len = file.metadata().map_err(|_| UNKNOWN)?.len();
    let offset = len.saturating_sub(512 * 1024);
    file.seek(SeekFrom::Start(offset)).map_err(|_| UNKNOWN)?;
    let mut bytes = vec![0; (len - offset) as usize];
    file.read_exact(&mut bytes).map_err(|_| UNKNOWN)?;
    if !bytes.ends_with(b"\n") || file.metadata().map_err(|_| UNKNOWN)?.len() != len {
        return Err(CHANGED);
    }
    let mut lines = bytes.split(|b| *b == b'\n');
    if offset != 0 {
        lines.next(); // Discard the potentially partial first record.
    }
    for line in lines.rev().filter(|line| !line.is_empty()) {
        let record: Value = serde_json::from_slice(line).map_err(|_| UNKNOWN)?;
        let p = &record["payload"];
        if record["type"] != "event_msg" {
            // A new context or message invalidates earlier completions.
            if matches!(
                record["type"].as_str(),
                Some("turn_context" | "response_item")
            ) {
                return Err(BUSY);
            }
            return Err(UNKNOWN);
        }
        match p["type"].as_str() {
            Some("task_complete") => {
                let quota = matches!(
                    p["error"]["codex_error_info"].as_str(),
                    Some("usage_limit_exceeded" | "rate_limit_exceeded")
                );
                if !quota && !p["error"].is_null() {
                    return Err(FAILED);
                }
                let turn =
                    Uuid::parse_str(p["turn_id"].as_str().ok_or(UNKNOWN)?).map_err(|_| UNKNOWN)?;
                let completed = p["completed_at"].as_i64().ok_or(UNKNOWN)?;
                return Ok(End {
                    turn,
                    quota,
                    completed,
                });
            }
            Some("turn_aborted") => return Err(ABORTED),
            Some("token_count" | "thread_settings_applied") => continue,
            Some("task_started" | "item_completed" | "user_message" | "agent_message") => {
                return Err(BUSY)
            }
            _ => return Err(UNKNOWN),
        }
    }
    Err(UNKNOWN)
}

impl Session {
    fn target(unit: &Unit, root: &Path) -> Option<Uuid> {
        let home = unit.home(root);
        match unit.profile.launch_mode {
            InstanceLaunchMode::App => state::desktop_thread(&home),
            InstanceLaunchMode::Cli => state::last_cli_thread(&home, &unit.project_dir(root)),
        }
    }

    // User-requested, read-only preview. Neither thread titles nor conversation
    // content are carried on the operation or persisted in CodexDock.
    pub fn preview(unit: &Unit, root: &Path) -> Option<SessionPreview> {
        let thread = Self::target(unit, root)?;
        let db = state::history(&unit.home(root))?;
        let (title, updated): (String, Option<i64>) = db
            .query_row(
                "SELECT substr(title,1,160),updated_at FROM threads WHERE id=? AND archived=0",
                [thread.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()?;
        let note = match Self::inspect(unit, root) {
            Ok(s) if s.thread != thread => CHANGED,
            Ok(s) if !s.interrupted => "上一轮已完成，换号时不会发送提示词",
            Ok(s) if s.claimed(unit) => "此任务已尝试续跑，不会重复发送",
            Ok(_) => "任务因额度中断，自动换号后可续跑",
            Err(note) => note,
        };
        let title = if title.trim().is_empty() {
            thread.to_string()
        } else {
            title.replace(['\r', '\n'], " ")
        };
        Some(SessionPreview {
            title,
            updated,
            note,
        })
    }

    pub fn claimed(&self, unit: &Unit) -> bool {
        self.interrupted
            && unit
                .last_recovery
                .as_ref()
                .is_some_and(|r| r.turn == self.turn)
    }

    pub fn inspect(unit: &Unit, root: &Path) -> Result<Self, &'static str> {
        let home = unit.home(root);
        let thread = Self::target(unit, root).ok_or(MISSING)?;
        let launched = unit.profile.last_launched_at.ok_or(UNKNOWN)?;
        let db = state::history(&home).ok_or(MISSING)?;
        let (dir, path): (String, String) = db
            .query_row(
                "SELECT cwd,rollout_path FROM threads WHERE id=? AND archived=0",
                [thread.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| MISSING)?;
        let dir = PathBuf::from(dir);
        if !dir.is_absolute() || !dir.is_dir() {
            return Err("原项目目录不可用");
        }
        // Never restart a window with other unfinished threads. If the
        // inspection would be unbounded, leave this switch to the user.
        let mut query = db.prepare(
            "SELECT id,rollout_path FROM threads WHERE archived=0 AND id<>? AND updated_at>=? LIMIT 33"
        ).map_err(|_| UNKNOWN)?;
        let others = query
            .query_map(params![thread.to_string(), launched], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|_| UNKNOWN)?;
        for (index, row) in others.enumerate() {
            let (id, path) = row.map_err(|_| UNKNOWN)?;
            if index >= 32 {
                return Err("其他会话可能仍在运行");
            }
            match last_end(
                &home,
                Uuid::parse_str(&id).map_err(|_| UNKNOWN)?,
                Path::new(&path),
            ) {
                Ok(end) if end.quota && end.completed >= launched => {
                    return Err("其他会话也因额度中断")
                }
                Ok(_) | Err(ABORTED | FAILED) => {}
                Err(_) => return Err("其他会话可能仍在运行"),
            }
        }
        let end = last_end(&home, thread, Path::new(&path))?;
        if end.quota
            && super::batch::Plan::read(root, unit)
                .map_err(|_| UNKNOWN)?
                .claimed(thread, end.turn)
        {
            return Err("此轮已尝试多会话恢复，不重发");
        }
        if end.quota && (end.completed < launched || end.completed > now()) {
            return Err("不会重复续跑旧任务");
        }
        Ok(Self {
            thread,
            turn: end.turn,
            dir,
            interrupted: end.quota,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Sandbox;
    use rusqlite::Connection;
    use serde_json::json;
    use std::fs;

    #[test]
    fn only_the_active_local_thread_and_a_terminal_quota_error_can_resume() {
        let temp = Sandbox::new();
        let mut u = Unit::new(1, "test".into(), None);
        let home = u.home(&temp.0);
        fs::create_dir_all(home.join("sessions")).unwrap();
        let thread = Uuid::new_v4();
        let turn = Uuid::new_v4();
        let file = home
            .join("sessions")
            .join(format!("rollout-fixture-{thread}.jsonl"));
        let db = Connection::open(home.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT, archived INTEGER, cwd TEXT, rollout_path TEXT, updated_at INTEGER)").unwrap();
        db.execute(
            "INSERT INTO threads VALUES(?,0,?,?,?)",
            params![
                thread.to_string(),
                home.to_string_lossy(),
                file.to_string_lossy(),
                now()
            ],
        )
        .unwrap();
        let desktop = Connection::open(home.join(".codex-global-state.sqlite")).unwrap();
        desktop
            .execute_batch(
                "PRAGMA user_version=1;
            CREATE TABLE settings(scope TEXT,key TEXT,value TEXT,PRIMARY KEY(scope,key));
            INSERT INTO settings VALUES('global','electron-renderer-content-owner','\"fixture\"')",
            )
            .unwrap();
        let route = |path: &str| {
            desktop.execute("INSERT OR REPLACE INTO settings VALUES('electron-owner-atoms:fixture','desktop-last-route-v1',?)",
                [json!({"route": path}).to_string()]).unwrap();
        };
        let ended = |error: Value| {
            format!(
                "{}\n",
                json!({"type":"event_msg","payload":{
                    "type":"task_complete","turn_id":turn,"completed_at":now()-2,"error":error
                }})
            )
        };
        let quota = ended(json!({"codex_error_info":"usage_limit_exceeded"}));
        fs::write(&file, &quota).unwrap();
        u.profile.last_launched_at = Some(now() - 10);
        let inspect = |u: &Unit| Session::inspect(u, &temp.0);
        route("/cloud/test");
        assert!(inspect(&u).is_err());
        route(&format!("/local/{thread}"));
        let session = inspect(&u).unwrap();
        assert!(session.interrupted && session.thread == thread && session.turn == turn);
        u.profile.last_launched_at = Some(now());
        assert!(inspect(&u).is_err());
        u.profile.last_launched_at = Some(now() - 10);
        for kind in ["turn_aborted", "task_started", "item_completed"] {
            fs::write(
                &file,
                format!(
                    "{quota}{}\n",
                    json!({"type":"event_msg","payload":{"type":kind}})
                ),
            )
            .unwrap();
            assert!(inspect(&u).is_err());
        }
        fs::write(&file, format!("{quota}{{")).unwrap();
        assert!(inspect(&u).is_err());
        fs::write(
            &file,
            ended(json!({"message":"usage_limit_exceeded","codex_error_info":"unauthorized"})),
        )
        .unwrap();
        assert!(inspect(&u).is_err());
        fs::write(&file, format!("{quota}{}", ended(Value::Null))).unwrap();
        assert!(!inspect(&u).unwrap().interrupted);
        let other = Uuid::new_v4();
        let active = home
            .join("sessions")
            .join(format!("rollout-fixture-{other}.jsonl"));
        fs::write(
            &active,
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        )
        .unwrap();
        db.execute(
            "INSERT INTO threads VALUES(?,0,?,?,?)",
            params![
                other.to_string(),
                home.to_string_lossy(),
                active.to_string_lossy(),
                now()
            ],
        )
        .unwrap();
        assert!(inspect(&u).is_err());
        fs::write(&active, &quota).unwrap();
        assert!(inspect(&u).is_err());
        fs::write(
            &active,
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"turn_aborted\"}}\n",
        )
        .unwrap();
        assert!(!inspect(&u).unwrap().interrupted);
        db.execute("UPDATE threads SET archived=1", []).unwrap();
        assert!(inspect(&u).is_err());
        let outside = temp.0.join(format!("rollout-fixture-{thread}.jsonl"));
        fs::write(&outside, &quota).unwrap();
        assert!(last_end(&home, thread, &outside).is_err());
    }
}
