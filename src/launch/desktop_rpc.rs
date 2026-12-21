//! Shared desktop transport. Only the compiled renderer adapter can issue requests.
use anyhow::{ensure, Context, Result};
#[cfg(target_os = "macos")]
use codexdock_core::recovery::continuity::{Bridge, Platform};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub(crate) fn history(home: &Path) -> Option<Connection> {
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

pub(crate) fn sandboxes(policy: &str) -> &'static [&'static str] {
    let policy = serde_json::from_str::<Value>(policy).unwrap_or_default();
    let write = policy["file_system"]["entries"]
        .as_array()
        .is_some_and(|entries| entries.iter().any(|e| e["access"] == "write"));
    match policy["type"].as_str() {
        Some("disabled" | "danger-full-access") => &["dangerfullaccess"],
        Some("managed") if write => &["readonly", "workspacewrite"],
        Some("managed") => &["readonly"],
        Some("read-only") => &["readonly"],
        Some("workspace-write") => &["workspacewrite", "readonly"],
        _ => &[],
    }
}

// Only closed, non-sensitive reason codes leave the private transport.
#[cfg(target_os = "macos")]
pub(crate) fn check_reply(reply: &Value) -> Result<()> {
    match reply.get("dockFailure").and_then(Value::as_str) {
        Some("quota_read_timeout") => {
            anyhow::bail!("[quota_read_timeout] 原生额度查询超时，稍后重试")
        }
        Some("quota_unavailable") => anyhow::bail!("[quota_unavailable] 原生额度暂不可用"),
        Some(_) => anyhow::bail!("[bridge_disconnected] 原生会话连接不可用，请检查桌面"),
        None => Ok(()),
    }
}

pub(crate) struct Transport {
    send: mpsc::SyncSender<Vec<u8>>,
    recv: mpsc::Receiver<Value>,
    sequence: u64,
    #[cfg(target_os = "macos")]
    bridge: Bridge,
}
impl Transport {
    pub(crate) fn new(reader: File, mut writer: File) -> Self {
        let (send, requests) = mpsc::sync_channel::<Vec<u8>>(1);
        let (replies, recv) = mpsc::sync_channel(4);
        thread::spawn(move || {
            while let Ok(bytes) = requests.recv() {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || {
            let mut reader = BufReader::new(reader);
            loop {
                let mut bytes = Vec::new();
                if reader
                    .by_ref()
                    .take(8 * 1024 * 1024)
                    .read_until(0, &mut bytes)
                    .is_err()
                    || bytes.pop() != Some(0)
                {
                    break;
                }
                let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                    break;
                };
                if value["id"].is_u64() && replies.send(value).is_err() {
                    break;
                }
            }
        });
        Self {
            send,
            recv,
            sequence: 0,
            #[cfg(target_os = "macos")]
            bridge: Bridge::current(
                env!("CARGO_PKG_VERSION"),
                chrono::Utc::now().timestamp() as u64,
                Platform::Mac,
            ),
        }
    }
    fn command(&mut self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        self.sequence += 1;
        let mut message = json!({"id":self.sequence,"method":method,"params":params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(0);
        self.send
            .try_send(bytes)
            .map_err(|_| anyhow::anyhow!("原生连接忙"))?;
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            let reply = self
                .recv
                .recv_timeout(until.saturating_duration_since(Instant::now()))?;
            if reply["id"].as_u64() != Some(self.sequence) {
                continue;
            }
            ensure!(reply["error"].is_null(), "桌面版不支持该原生请求");
            return Ok(reply["result"].clone());
        }
    }
    // The long-lived pipe owner knows which adapter it actually compiled.
    // Never infer this from the manager on disk, or trust a renderer version.
    #[cfg(target_os = "macos")]
    pub(crate) fn exchange(&mut self, request: Value) -> Value {
        let mut reply = self
            .execute(request)
            .unwrap_or_else(|_| json!({"dockFailure":"bridge_disconnected"}));
        reply["bridge"] = json!(self.bridge);
        reply
    }

    pub(crate) fn execute(&mut self, request: Value) -> Result<Value> {
        let list = self.command("Target.getTargets", json!({}), None)?;
        let target = list["targetInfos"]
            .as_array()
            .context("未找到原生窗口")?
            .iter()
            .filter(|t| {
                t["type"] == "page"
                    && t["url"]
                        .as_str()
                        .is_some_and(|s| s.split(['?', '#']).next() == Some("app://-/index.html"))
            })
            .find_map(|t| t["targetId"].as_str())
            .context("原生会话窗口尚未就绪")?;
        let attach = self.command(
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
            None,
        )?;
        let session = attach["sessionId"]
            .as_str()
            .context("无法连接原生会话窗口")?;
        let expression = format!(
            "({})({})",
            include_str!("native.js"),
            serde_json::to_string(&request)?
        );
        let reply = self.command(
            "Runtime.evaluate",
            json!({"expression":expression,"awaitPromise":true,"returnByValue":true,"silent":true}),
            Some(session),
        );
        let _ = self.command(
            "Target.detachFromTarget",
            json!({"sessionId":session}),
            None,
        );
        let result = reply?;
        let value = &result["result"]["value"];
        ensure!(
            result["exceptionDetails"].is_null() && value.is_object(),
            "原生会话服务不可用"
        );
        Ok(value.clone())
    }
}
