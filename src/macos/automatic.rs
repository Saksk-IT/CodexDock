//! Bound each automatic send to one local failed turn. This module is also
//! compiled by the Windows test target. Never interpret textual errors as quota.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};
use uuid::Uuid;

pub(super) fn marker(row: &Value) -> String {
    format!(
        "paused-{}-{}",
        row["turn"].as_str().unwrap_or(""),
        row["ended"]
    )
}

pub(super) fn inspect(
    id: Uuid,
    row: &Value,
    turn: &Value,
    cwd: &Path,
    home: &Path,
) -> Result<Value> {
    ensure!(
        row["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) == Some(id),
        "会话已改变"
    );
    let active = row["status"]["type"] == "active";
    let waiting = row["status"]["activeFlags"]
        .as_array()
        .is_some_and(|a| !a.is_empty());
    ensure!(
        active
            || (matches!(
                row["status"]["type"].as_str(),
                Some("idle" | "notLoaded" | "systemError")
            ) && !waiting),
        "会话状态未知"
    );
    ensure!(
        row["modelProvider"] == "openai"
            && row["ephemeral"] == false
            && (row["source"] == "cli"
                || (row["source"] == "vscode" && row["originator"] == "Codex Desktop"))
            && [
                "parentThreadId",
                "attachedToThreadId",
                "agentRole",
                "agentNickname"
            ]
            .iter()
            .all(|key| row[key].is_null())
            && (row["threadSource"].is_null() || row["threadSource"] == "user"),
        "自动恢复仅支持本地桌面会话"
    );
    let path = Path::new(row["path"].as_str().context("缺少本地会话文件")?);
    let sessions = home.join("sessions");
    ensure!(
        sessions.symlink_metadata()?.is_dir()
            && path.is_absolute()
            && path.symlink_metadata()?.is_file()
            && path.canonicalize()?.starts_with(sessions.canonicalize()?)
            && path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(&format!("{id}.jsonl"))),
        "会话已归档或不在本实例"
    );
    ensure!(
        cwd.is_absolute() && cwd.is_dir() && row["cwd"].as_str().map(Path::new) == Some(cwd),
        "项目目录已变更或离线"
    );
    let turn_id = turn["id"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .context("缺少轮次")?;
    let state = match turn["status"].as_str() {
        _ if active && waiting => "waiting",
        Some("inProgress") if active => "running",
        _ if active => anyhow::bail!("活动轮次不明"),
        Some("failed") if turn["error"]["codexErrorInfo"] == "usageLimitExceeded" => "quota",
        Some("completed") => "completed",
        Some("interrupted") => "interrupted",
        Some("failed" | "cancelled" | "canceled") => "stopped",
        _ => anyhow::bail!("轮次尚未结束或状态未知"),
    };
    let meta = fs::metadata(cwd)?;
    #[cfg(unix)]
    let key = {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}", meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let key = format!("{:?}", meta.created()?);
    let stamp = format!("{:x}", Sha256::digest(format!("{id}:{turn_id}")));
    let sent = home.join(".dock-recovery").join(&stamp).try_exists()?;
    // A preview can contain the first user message. Recovery history is
    // separate from the opt-in reply archive, so keep only an explicit name.
    let title = row["name"].as_str().filter(|s| !s.trim().is_empty());
    let mut result = json!({"id":id,"cwd":cwd,"project":key,"turn":stamp,"state":state,"sent":sent,
        "desktop": row["source"]=="vscode", "title":title.map(|s| s.chars().take(140).collect::<String>()),
        "ended":turn["completedAt"].as_i64(), "updated":row["updatedAt"].as_i64()});
    if state == "interrupted" && result["ended"].is_i64() {
        result["paused"] = json!(home
            .join(".dock-recovery")
            .join(marker(&result))
            .try_exists()?);
    }
    Ok(result)
}

pub(super) fn same_turn(request: &Value, current: &Value) -> bool {
    ["id", "cwd", "project", "turn"]
        .iter()
        .all(|k| current[k].is_string() && current[k] == request[k])
        && request["desktop"] == true
        && current["desktop"] == true
}

pub(super) fn verify(request: &Value, current: &Value) -> Result<()> {
    ensure!(
        (current["state"] == "quota"
            || (current["state"] == "interrupted"
                && current["desktop"] == true
                && current["paused"] == true
                && current["ended"].is_i64()
                && request["pausedAt"] == current["ended"]))
            && current["sent"] == false
            && same_turn(request, current),
        "会话已有进展、项目变化或本轮已发送，未重复续跑"
    );
    Ok(())
}

pub(super) fn mark(dir: &Path, stamp: &str) -> Result<()> {
    ensure!(
        stamp.len() == 64 && stamp.bytes().all(|x| x.is_ascii_hexdigit()),
        "无效的轮次"
    );
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(dir.join(stamp))
        .context("无法创建防重记录，未发送")?;
    file.write_all(b"claimed\n")?;
    file.sync_all()?;
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}

pub(super) fn enough(limits: &Value, request: &Value) -> bool {
    limits["allowed"] != false
        && ["shortReset", "weekReset"].iter().all(|key| {
            limits[key].is_null()
                || limits[key]
                    .as_i64()
                    .is_some_and(|at| at > chrono::Utc::now().timestamp())
        })
        && ["short", "week"].iter().all(|key| {
            let Some(threshold) = request[key].as_f64().filter(|n| (0.0..=90.0).contains(n)) else {
                return false;
            };
            limits[key]
                .as_f64()
                .is_some_and(|n| n > threshold && n <= 100.0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_both_windows_and_available_ordinary_usage() {
        let req = json!({"short":5,"week":10});
        for value in [
            json!({"short":50}),
            json!({"short":5,"week":90}),
            json!({"short":80,"week":10}),
            json!({"short":45,"week":88,"allowed":false}),
            json!({"short":45,"week":88,"shortReset":1}),
        ] {
            assert!(!enough(&value, &req));
        }
        assert!(enough(&json!({"short":5.1,"week":10.1}), &req));
    }

    #[test]
    fn only_explicit_quota_failures_in_unchanged_local_projects_can_send_once() -> Result<()> {
        let id = Uuid::new_v4();
        let home = std::env::temp_dir().join(format!("dock-automation-{id}"));
        let dir = home.join(".dock-recovery");
        fs::create_dir_all(&dir)?;
        fs::create_dir(home.join("sessions"))?;
        let path = home.join("sessions").join(format!("rollout-{id}.jsonl"));
        fs::write(&path, [])?;
        let row = json!({"id":id,"path":path,"cwd":home,"status":{"type":"notLoaded"},"modelProvider":"openai","source":"vscode","originator":"Codex Desktop","ephemeral":false,"preview":"private-message"});
        let failed =
            json!({"id":"t1","status":"failed","error":{"codexErrorInfo":"usageLimitExceeded"}});
        let good = inspect(id, &row, &failed, &home, &home)?;
        assert!(good["title"].is_null() && !good.to_string().contains("private-message"));
        verify(&good, &good)?;
        let mut cli = row.clone();
        cli["source"] = json!("cli");
        let cli = inspect(id, &cli, &failed, &home, &home)?;
        assert!(verify(&cli, &cli).is_err());
        assert!(verify(&good, &cli).is_err());
        for patch in [
            json!({"status":{"type":"active"}}),
            json!({"parentThreadId":"other"}),
            json!({"source":"exec"}),
            json!({"ephemeral":true}),
            json!({"status":{"type":"idle","activeFlags":["approval"]}}),
        ] {
            let mut changed = row.clone();
            changed
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(inspect(id, &changed, &failed, &home, &home).is_err());
        }
        for other in [
            json!({"id":"t1","status":"interrupted"}),
            json!({"id":"t1","status":"failed","error":{"message":"usageLimitExceeded"}}),
            json!({"id":"t1","status":"completed"}),
            json!({"id":"t2","status":"failed","error":{"codexErrorInfo":"usageLimitExceeded"}}),
        ] {
            let info = inspect(id, &row, &other, &home, &home)?;
            assert!(verify(&good, &info).is_err());
        }
        let stamp = good["turn"].as_str().unwrap();
        mark(&dir, stamp)?;
        assert!(mark(&dir, stamp).is_err());
        assert!(verify(&good, &inspect(id, &row, &failed, &home, &home)?).is_err());
        assert!(mark(&dir, "../x").is_err());
        fs::remove_dir_all(home)?;
        Ok(())
    }
}
