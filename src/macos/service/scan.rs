//! User-requested rule previews only. This client cannot decide to close a
//! desktop or send a turn. Live recovery always uses the desktop connection.
use super::{Client, Request};
use crate::macos::{automatic, recovery, switch};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};
use uuid::Uuid;

fn idle(row: &Value) -> bool {
    row["waiting"] != true
        && codexdock_core::sessions::Snapshot::from_wire(row["status"].as_str(), false).idle()
}

impl Client {
    async fn watch(&mut self, id: Uuid, cwd: &Path, home: &Path) -> Result<Value> {
        let data = self
            .call(Request::new(
                "thread/read",
                json!({"threadId":id,"includeTurns":false}),
            ))
            .await?;
        let latest = self
            .call(Request::new(
                "thread/turns/list",
                json!({"threadId":id,"itemsView":"notLoaded","limit":1,"sortDirection":"desc"}),
            ))
            .await?;
        let turn = &latest["data"][0];
        automatic::inspect(id, &data["thread"], turn, cwd, home)
    }

    pub(super) async fn review(&mut self, input: &Value, home: &Path) -> Result<Value> {
        ensure!(
            input["beforeQuit"] != true && input.get("pid").is_none(),
            "请通过原桌面核对实时状态"
        );
        let since = input["since"].as_i64().filter(|v| *v > 0);
        let mut rows = Vec::new();
        if let Some(start) = since {
            let mut cursor = None;
            let mut seen = HashSet::new();
            for _ in 0..10 {
                let page = self.sessions(cursor.as_deref()).await?;
                for session in page["threads"].as_array().context("无法核对桌面会话")? {
                    let id = Uuid::parse_str(session["id"].as_str().context("会话缺少编号")?)?;
                    if !seen.insert(id)
                        || (idle(session) && session["updated"].as_i64().is_some_and(|t| t < start))
                    {
                        continue;
                    }
                    let Some(path) = session["cwd"].as_str() else {
                        ensure!(idle(session), "其他活动会话缺少项目，保留窗口");
                        continue;
                    };
                    let mut row = if let Ok(_lock) = switch::thread_lock(home, id) {
                        self.watch(id, Path::new(path), home).await.ok()
                    } else {
                        None
                    };
                    // A terminal thread is not a desktop recovery candidate.
                    if row.as_ref().is_some_and(|r| r["desktop"] != true) {
                        ensure!(idle(session), "其他客户端仍有活动会话，保留窗口");
                        continue;
                    }
                    let value = row.get_or_insert_with(|| json!({
                        "id":id,"cwd":path,"title":session["title"],"project":"","turn":"","state":"unknown","sent":false
                    }));
                    if !idle(session) && value["state"] != "running" {
                        value["state"] = json!("unknown");
                    }
                    if session["waiting"] == true {
                        value["state"] = json!("waiting");
                    }
                    if value["state"] == "quota"
                        && !codexdock_core::recovery::in_window(
                            value["ended"].as_i64(),
                            start,
                            chrono::Utc::now().timestamp(),
                        )
                    {
                        value["state"] = json!("previous");
                    }
                    if value["state"] == "running"
                        && !session["updated"].as_i64().is_some_and(|at| at >= start)
                    {
                        value["state"] = json!("unknown");
                    }
                    rows.push(value.take());
                }
                cursor = page["cursor"].as_str().map(str::to_owned);
                if cursor.is_none() {
                    break;
                }
            }
            ensure!(
                cursor.is_none(),
                "会话超过 500 条，无法完整检查，请手动核对"
            );
            return Ok(json!(rows));
        }
        for target in recovery::selection(input)? {
            let cwd = target.cwd.context("未提供会话项目")?;
            if let Ok(_lock) = switch::thread_lock(home, target.id) {
                if let Ok(row) = self.watch(target.id, &cwd, home).await {
                    if row["desktop"] == true
                        && !matches!(row["state"].as_str(), Some("running" | "waiting"))
                    {
                        rows.push(row);
                    }
                }
            }
        }
        Ok(json!(rows))
    }
}
