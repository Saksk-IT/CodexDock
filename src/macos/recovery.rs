//! Batch recovery only selects existing local sessions. Never run a prompt or
//! accept a project path supplied by the UI as the working directory.
use anyhow::{ensure, Result};
use codexdock_core::sessions::{Snapshot, MANUAL_LIMIT};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashSet, path::PathBuf};
use uuid::Uuid;

// Only copy fields needed by the native session list. An app-server snapshot
// can distinguish a waiting turn from a running one, but may not have it loaded.
pub(super) fn summary(row: &Value) -> Option<Value> {
    let id = Uuid::parse_str(row["id"].as_str()?).ok()?;
    let title = row["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| row["preview"].as_str())
        .unwrap_or("未命名会话");
    let status = &row["status"];
    Some(json!({
        "id":id,"title":title.chars().take(200).collect::<String>(),
        "cwd":row["cwd"].as_str(),"updated":row["updatedAt"].as_i64(),
        "status":status["type"].as_str(),
        "waiting":Snapshot::read(status) == Snapshot::Waiting
    }))
}

#[derive(Deserialize)]
pub(super) struct Target {
    pub id: Uuid,
    pub cwd: Option<PathBuf>,
}

pub(super) fn selection(input: &Value) -> Result<Vec<Target>> {
    saved_selection(input, MANUAL_LIMIT)
}

// A read-only recheck can include the entire saved automatic scan.
pub(super) fn saved_selection(input: &Value, limit: usize) -> Result<Vec<Target>> {
    let items: Vec<Target> = serde_json::from_value(input["items"].clone())?;
    let mut seen = HashSet::new();
    ensure!(
        (1..=limit).contains(&items.len()) && items.iter().all(|t| seen.insert(t.id)),
        "请选择 1 至 {limit} 个不同的会话"
    );
    Ok(items)
}

pub(super) fn assess(
    target: &Target,
    actual: &Value,
    available: bool,
    dirs: &mut HashSet<PathBuf>,
) -> Value {
    let cwd = actual["cwd"].as_str().map(PathBuf::from);
    let reason = match (actual["status"].as_str(), cwd.as_ref()) {
        (Some("active"), _) => Some("会话正在运行"),
        (Some("idle" | "notLoaded"), _) if !available => Some("已在本机终端打开"),
        (Some("idle" | "notLoaded"), Some(dir)) => {
            if target.cwd.as_ref().is_some_and(|original| original != dir) {
                Some("项目已变化，请重新载入")
            } else if !dir.is_absolute() || !dir.is_dir() {
                Some("项目目录不可用")
            } else if let Ok(real) = dir.canonicalize() {
                if dirs.insert(real) {
                    None
                } else {
                    Some("同一目录仅恢复第一条")
                }
            } else {
                Some("无法核对项目目录")
            }
        }
        (Some("idle" | "notLoaded"), None) => Some("请单独在当前实例项目恢复"),
        _ => Some("无法确认会话状态"),
    };
    json!({"id":target.id, "cwd":cwd, "reason":reason})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_summary_limits_fields_and_keeps_unloaded_distinct_from_idle() {
        let mut input = json!({
            "id":Uuid::new_v4(),"name":"","preview":"例".repeat(250),
            "status":{"type":"active","activeFlags":["approval"]},
            "secret":"private-field"
        });
        let summary_row = summary(&input).unwrap();
        assert_eq!(summary_row["title"].as_str().unwrap().chars().count(), 200);
        assert_eq!(summary_row["waiting"], true);
        assert!(!summary_row.to_string().contains("private-field"));
        input["status"]["type"] = json!("notLoaded");
        let unloaded = summary(&input).unwrap();
        assert_eq!(unloaded["waiting"], false);
        assert_eq!(unloaded["status"], "notLoaded");
        input["id"] = json!("bad");
        assert!(summary(&input).is_none());
    }

    #[test]
    fn invalid_or_duplicate_ids_are_never_queued() {
        let id = Uuid::new_v4();
        for rows in [
            json!([]),
            json!([{"id":"bad"}]),
            json!([{"id":id},{"id":id}]),
            json!((0..13)
                .map(|_| json!({"id":Uuid::new_v4()}))
                .collect::<Vec<_>>()),
        ] {
            assert!(selection(&json!({"items":rows})).is_err());
        }
    }

    #[test]
    fn accept_only_idle_threads_in_distinct_unchanged_project_directories() -> Result<()> {
        let dir = std::env::current_dir()?;
        let mut dirs = HashSet::new();
        let id = Uuid::new_v4();
        let target = selection(&json!({"items":[{"id":id,"cwd":dir}]}))?.remove(0);
        let good = json!({"cwd":dir,"status":"idle"});
        for bad in [
            json!({"cwd":dir,"status":"active"}),
            json!({"cwd":dir}),
            json!({"status":"notLoaded","cwd":"relative"}),
            json!(null),
        ] {
            assert!(assess(&target, &bad, true, &mut dirs)["reason"].is_string());
        }
        assert!(assess(&target, &good, false, &mut dirs)["reason"].is_string());
        assert!(dirs.is_empty());
        assert!(assess(&target, &good, true, &mut dirs)["reason"].is_null());
        let other = Target {
            id: Uuid::new_v4(),
            cwd: None,
        };
        let alias = json!({"cwd":dir.join("."),"status":"notLoaded"});
        assert_eq!(
            assess(&other, &alias, true, &mut dirs)["reason"],
            "同一目录仅恢复第一条"
        );
        Ok(())
    }
}
