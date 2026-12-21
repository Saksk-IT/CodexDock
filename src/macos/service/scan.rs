//! Automatic recovery reads only local thread metadata and the last turn.
//! Only a positively acknowledged pause in this batch can resume a stopped turn.
use super::{login_key, Client, Request};
use crate::macos::{automatic, recovery, storage, switch, transfer};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path, time::Duration};
use uuid::Uuid;

fn marker(row: &Value) -> String {
    format!(
        "paused-{}-{}",
        row["turn"].as_str().unwrap_or(""),
        row["ended"]
    )
}

fn idle(row: &Value) -> bool {
    matches!(
        row["status"].as_str(),
        Some("idle" | "notLoaded" | "systemError")
    ) && row["waiting"] != true
}

impl Client {
    pub(super) async fn watch(
        &mut self,
        id: Uuid,
        cwd: &Path,
        home: &Path,
    ) -> Result<(Value, Value)> {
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
        let mut row = automatic::inspect(id, &data["thread"], turn, cwd, home)?;
        if row["state"] == "interrupted" && row["ended"].is_i64() {
            row["paused"] = json!(home
                .join(".dock-recovery")
                .join(marker(&row))
                .try_exists()?);
        }
        Ok((row, turn["id"].clone()))
    }

    pub(super) async fn review(&mut self, input: &Value, home: &Path) -> Result<Value> {
        let quitting = input["beforeQuit"] == true;
        let since = input["since"].as_i64().filter(|v| *v > 0);
        let mut rows = Vec::new();
        if quitting || since.is_some() {
            let mut cursor = None;
            let mut seen = HashSet::new();
            for _ in 0..10 {
                let page = self.sessions(cursor.as_deref()).await?;
                for session in page["threads"].as_array().context("无法核对桌面会话")? {
                    ensure!(
                        !quitting || idle(session),
                        "有正在执行、待交互或状态未知的会话，保留桌面窗口"
                    );
                    let Some(start) = since else { continue };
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
                        self.watch(id, Path::new(path), home)
                            .await
                            .ok()
                            .map(|pair| pair.0)
                    } else {
                        None
                    };
                    // Never treat a task in a terminal or a foreign thread as
                    // one that this desktop has given us permission to stop.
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
            if since.is_some() {
                return Ok(json!(rows));
            }
        }
        for target in recovery::selection(input)? {
            let cwd = target.cwd.context("未提供会话项目")?;
            if let Ok(_lock) = switch::thread_lock(home, target.id) {
                if let Ok((row, _)) = self.watch(target.id, &cwd, home).await {
                    if !matches!(row["state"].as_str(), Some("running" | "waiting")) {
                        rows.push(row);
                    }
                }
            }
        }
        Ok(json!(rows))
    }

    pub(super) async fn pause(&mut self, input: &Value, home: &Path) -> Result<Value> {
        let id = Uuid::parse_str(input["id"].as_str().context("缺少会话")?)?;
        let cwd = Path::new(input["cwd"].as_str().context("缺少目录")?);
        let _lock = switch::thread_lock(home, id)?;
        let (current, turn) = self.watch(id, cwd, home).await?;
        let proof = transfer::binding(home)?.context("无法确认本机登录")?;
        ensure!(
            input["allowInterrupt"] == true
                && current["desktop"] == true
                && current["state"] == "running"
                && current["sent"] == false
                && automatic::same_turn(input, &current)
                && input["binding"] == proof.stamp
                && input["loginKey"] == login_key(&proof),
            "任务或登录状态已变化，保留原窗口"
        );
        let start = chrono::Utc::now().timestamp();
        self.call(Request::new(
            "turn/interrupt",
            json!({"threadId":id,"turnId":turn}),
        ))
        .await?;
        for _ in 0..12 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let (row, _) = self.watch(id, cwd, home).await?;
            ensure!(automatic::same_turn(&current, &row), "会话已变化，停止切换");
            if row["state"] == "running" {
                continue;
            }
            ensure!(
                row["state"] == "interrupted"
                    && row["ended"]
                        .as_i64()
                        .is_some_and(|at| at >= start && at <= chrono::Utc::now().timestamp()),
                "未确认任务暂停，保留原窗口"
            );
            let dir = home.join(".dock-recovery");
            storage::private_dir(&dir)?;
            std::fs::File::create_new(dir.join(marker(&row)))?.sync_all()?;
            return Ok(row);
        }
        anyhow::bail!("暂停结果待核对，保留原窗口")
    }
}
