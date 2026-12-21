//! Desktop-only automatic recovery. Readiness and progress can be queried
//! repeatedly. A start is issued at most once, on the pinned link.
use super::{
    apps::Desktop, automatic, catalog, launch, link::Link, recovery, service, storage, switch,
    transfer,
};
use crate::desktop_rpc::{history, sandboxes};
use anyhow::{bail, ensure, Context, Result};
use codexdock_core::recovery::continuity::{Bridge, Platform};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

mod receipt;
mod restart;
use receipt::Receipt;

const CHANGED: &str = "[turn_changed] 原会话或项目已变化，请在原桌面核对";
const POLICY_CHANGED: &str = "[policy_changed] 原会话的模型或权限已变化，未发送。";
const INCOMPATIBLE: &str =
    "[bridge_incompatible] 桌面连接版本过旧，请在任务结束后从工作台重启此实例";
const UNCONFIRMED: &str =
    "[dispatch_unconfirmed] 未确认原桌面已接收本轮，已停止派发。请在原会话核对，不会自动重发。";
const RECENT_LIMIT: usize = 500;

// Only a read performed before the atomic turn claim may requeue work.
fn preflight<T>(result: Result<T>) -> Result<T> {
    result.map_err(|err| {
        let reason = codexdock_core::diagnostics::journal_category(&err.to_string());
        if codexdock_core::recovery::continuity::transient_read(reason) {
            err.context("[dispatch_deferred] 发送前无法核对额度或连接，任务仍在队列中。")
        } else {
            err
        }
    })
}

fn marker_dir(home: &Path) -> Result<std::path::PathBuf> {
    let path = home.join(".dock-recovery");
    storage::private_dir(&path)?;
    Ok(path)
}

pub(super) fn check_control() -> Result<()> {
    // The Swift workspace keeps the control pipe open. Cancellation only
    // releases this observer. Never terminate the desktop or its active turn.
    let mut poll = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll reads one initialized descriptor and never takes ownership.
    ensure!(
        unsafe { libc::poll(&mut poll, 1, 0) } == 0,
        "已停止派发，已接收的任务仍由原桌面执行"
    );
    Ok(())
}

fn recent(home: &Path, since: i64) -> Result<Vec<Uuid>> {
    let db = history(home).context("无法读取原实例会话目录")?;
    let mut query=db.prepare("SELECT id FROM threads WHERE archived=0 AND source='vscode'
        AND originator='Codex Desktop' AND model_provider='openai' AND (thread_source IS NULL OR thread_source='user')
        AND attached_thread_parent_id IS NULL AND agent_nickname IS NULL AND agent_role IS NULL
        AND updated_at>=?1 ORDER BY updated_at DESC,id LIMIT 501")?;
    let mut ids = Vec::new();
    for id in query.query_map([since], |r| r.get::<_, String>(0))? {
        ids.push(Uuid::parse_str(&id?)?);
    }
    ensure!(
        ids.len() <= RECENT_LIMIT,
        "本次启动后会话超过 500 条，请手动核对"
    );
    Ok(ids)
}

fn policy(home: &Path, id: Uuid, row: &Value) -> Result<Value> {
    let db = history(home).context("无法读取桌面会话权限")?;
    let (cwd, path, approval, sandbox, model): (String, String, String, String, Option<String>) =
        db.query_row(
            "SELECT cwd,rollout_path,approval_mode,sandbox_policy,model FROM threads
        WHERE id=?1 AND archived=0 AND source='vscode' AND originator='Codex Desktop'
        AND model_provider='openai' AND (thread_source IS NULL OR thread_source='user')
        AND attached_thread_parent_id IS NULL AND agent_nickname IS NULL AND agent_role IS NULL",
            [id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .context(CHANGED)?;
    ensure!(
        row["cwd"] == cwd
            && row["path"] == path
            && (model.is_none() || row["model"].is_null() || row["model"] == json!(model)),
        CHANGED
    );
    let allowed = sandboxes(&sandbox);
    ensure!(
        !allowed.is_empty() && !approval.is_empty(),
        "无法核实原会话权限，已停止派发"
    );
    // Pin the complete sandbox, not just its broad mode. For example,
    // two managed policies may differ only in their writable roots.
    let policy: Value = serde_json::from_str(&sandbox)?;
    let selected = model.as_deref().or_else(|| row["model"].as_str());
    let context = restart::digest(selected, &approval, &policy)?;
    let mut result =
        json!({"model":model,"approval":approval,"sandboxes":allowed,"context":context});
    if row["state"] == "inProgress" {
        if let Some(narrowed) = restart::after_close(&policy, home, &cwd, id) {
            result["afterClose"] = json!(restart::digest(selected, &approval, &narrowed)?);
        }
    }
    Ok(result)
}

fn inspect(home: &Path, id: Uuid, row: &Value, cwd: &Path) -> Result<Value> {
    ensure!(row["local"] == true, "仅可恢复原桌面的本地用户会话");
    let turn = json!({"id":row["turn"],"status":row["state"],"completedAt":row["completed"],
        "error":{"codexErrorInfo":row["error"]}});
    let mut result = automatic::inspect(id, row, &turn, cwd, home)?;
    // The project directory alone cannot distinguish a different desktop
    // project or a replaced rollout. Keep the local path out of the log.
    let context = serde_json::to_vec(&(&row["path"], &row["project"]))?;
    result["desktopContext"] = json!(format!("{:x}", Sha256::digest(context)));
    if result["state"] == "quota" || result["state"] == "running" {
        let mut permissions = policy(home, id, row)?;
        result["policyContext"] = permissions["context"].take();
        if permissions["afterClose"].is_string() {
            result["afterClose"] = permissions["afterClose"].take();
        }
    }
    if result["state"] == "quota" {
        result["quotaSystemError"] = json!(row["status"]["type"] == "systemError");
    }
    if row["active"] == true && row["waiting"] == true {
        result["state"] = json!("waiting");
    }
    Ok(result)
}

struct Session<'a> {
    home: &'a Path,
    input: &'a Value,
    proof: transfer::Binding,
    call: &'a dyn Fn(Value) -> Result<Value>,
    control: &'a dyn Fn() -> Result<()>,
}

impl Session<'_> {
    fn rpc(&self, mut req: Value) -> Result<Value> {
        req["platform"] = json!("macos");
        req["email"] = json!(self.proof.identity.0);
        req["workspace"] = json!(self.proof.identity.1);
        req["workspaceName"] = self.input["workspace"].clone();
        req["user"] = self.input["userId"].clone();
        let result = (self.call)(req)?;
        ensure!(
            result["mismatch"] != true,
            "桌面登录或工作区不匹配，未继续操作"
        );
        Ok(result)
    }

    fn scan(&self, ids: &[Uuid], only: bool) -> Result<Vec<Value>> {
        let mut reply = self.rpc(json!({"op":"scan","ids":ids,"only":only}))?;
        // Keep legacy observations, but require a capable pipe owner
        // on the final, pinned scan before quit/start.
        if only {
            ensure!(Bridge::compatible(&reply, Platform::Mac), INCOMPATIBLE);
        }
        if !self.input["switchID"].is_null() {
            ensure!(Bridge::active_quit(&reply), INCOMPATIBLE);
        }
        let rows = reply["rows"].as_array_mut().context("未能核对原桌面会话")?;
        let mut returned = HashSet::new();
        for row in rows.iter() {
            let id = Uuid::parse_str(row["id"].as_str().context(CHANGED)?)?;
            ensure!(returned.insert(id), CHANGED);
        }
        ensure!(ids.iter().all(|id| returned.contains(id)), CHANGED);
        Ok(std::mem::take(rows))
    }

    fn one(&self, id: Uuid) -> Result<Value> {
        let mut rows = self.scan(&[id], true)?;
        ensure!(rows.len() == 1, CHANGED);
        Ok(rows.remove(0))
    }

    fn review(&self) -> Result<Value> {
        let since = self.input["since"].as_i64().filter(|s| *s > 0);
        let targets = if since.is_none() {
            if self.input["handoff"] == true {
                recovery::saved_selection(self.input, RECENT_LIMIT)?
            } else {
                recovery::selection(self.input)?
            }
        } else {
            vec![]
        };
        let ids = match since {
            Some(ts) => recent(self.home, ts)?,
            None => targets.iter().map(|t| t.id).collect(),
        };
        let mut result = vec![];
        let before_quit = self.input["beforeQuit"] == true;
        let receipt = if !self.input["switchID"].is_null() {
            ensure!(
                self.input["handoff"] == true && since.is_none() && !before_quit,
                CHANGED
            );
            Some(Receipt::load(self)?)
        } else {
            None
        };
        // Include every active desktop thread, even outside a selected project.
        for raw in self.scan(&ids, false)? {
            let id = Uuid::parse_str(raw["id"].as_str().context(CHANGED)?)?;
            let active = raw["active"] == true;
            if before_quit && active && (self.input["activeQuit"] != true || raw["waiting"] == true)
            {
                bail!(if raw["waiting"] == true {
                    "[turn_waiting] 有会话等待审批或输入，已保留窗口"
                } else {
                    "[turn_running] 其他任务仍在运行，已保留窗口"
                });
            }
            ensure!(
                !active || raw["local"] == true,
                "其他桌面任务仍在运行，已保留窗口"
            );
            if !active && raw["turn"].is_null() && raw["state"].is_null() {
                // A blank desktop tab has no turn to resume.
                continue;
            }
            let cwd = Path::new(raw["cwd"].as_str().context(CHANGED)?);
            if since.is_none()
                && !active
                && !targets
                    .iter()
                    .any(|t| t.id == id && t.cwd.as_deref() == Some(cwd))
            {
                continue;
            }
            let mut row = inspect(self.home, id, &raw, cwd)?;
            // Alternate contexts are derived by this helper only, never taken from Swift.
            row.as_object_mut().context(CHANGED)?.remove("afterClose");
            if let Some(proof) = &receipt {
                if row["state"] == "interrupted" && row["sent"] == false {
                    let live = policy(self.home, id, &raw)?;
                    let owned = proof.verify(self.home, &raw, &mut row, &live)?;
                    row["switchInterrupted"] = json!(owned);
                }
            }
            if let Some(start) = since {
                if row["state"] == "quota"
                    && !codexdock_core::recovery::in_window(
                        row["ended"].as_i64(),
                        start,
                        chrono::Utc::now().timestamp(),
                    )
                {
                    row["state"] = json!("previous");
                }
                if active && !row["updated"].as_i64().is_some_and(|v| v >= start) {
                    row["state"] = json!("unknown");
                }
            }
            result.push(row);
        }
        result.sort_by_key(|r| std::cmp::Reverse(r["updated"].as_i64()));
        Ok(json!(result))
    }

    fn verify_binding(&self) -> Result<()> {
        let proof = transfer::binding(self.home)?.context("无法确认原实例的绑定")?;
        ensure!(
            proof.stamp == self.proof.stamp
                && proof.identity == self.proof.identity
                && self.input["binding"] == proof.stamp
                && self.input["loginKey"] == catalog::identity_key(&proof.identity)
                && self.input["email"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&proof.identity.0))
                && (self.input["accountId"].is_null()
                    || self.input["accountId"] == proof.identity.1),
            "[binding_changed] 登录或绑定已变化，未发送"
        );
        Ok(())
    }

    fn account(&self) -> Result<Value> {
        let raw = self.rpc(json!({"op":"limits"}))?;
        let limits = service::format_limits(&raw)?;
        let who = &raw["identity"];
        ensure!(
            who["email"]
                .as_str()
                .is_some_and(|email| email.eq_ignore_ascii_case(&self.proof.identity.0))
                && (limits["accountId"].is_null() || limits["accountId"] == self.proof.identity.1),
            "桌面登录与原实例不符"
        );
        let proof = transfer::binding(self.home)?.context("原实例未登录")?;
        ensure!(proof.identity == self.proof.identity, "桌面登录已变化");
        let mut account = json!({"email":who["email"],"userId":who["userId"],"workspace":who["workspace"],
            "plan":who["plan"],"limits":limits,"updated":chrono::Utc::now().timestamp(),
            "binding":proof.stamp, "loginKey":catalog::identity_key(&proof.identity)});
        account["bridgeCompatible"] = json!(Bridge::compatible(&raw, Platform::Mac));
        account["activeQuitCompatible"] = json!(Bridge::active_quit(&raw));
        if let Ok(bridge) = serde_json::from_value::<Bridge>(raw["bridge"].clone()) {
            account["bridge"] = json!(bridge);
        }
        // A desktop check only reads ordinary limits. It never queries Skydive.
        service::attach_skydive(&mut account, None);
        Ok(account)
    }

    // Resolve the opaque turn stamp only on the original desktop. A thread
    // error alone never authorizes closing the window or starting a turn.
    fn verified_turn(
        &self,
        id: Uuid,
        target: &Value,
        raw: &Value,
        closing: Option<&mut Receipt>,
    ) -> Result<Value> {
        let cwd = Path::new(target["cwd"].as_str().context(CHANGED)?);
        let mut current = inspect(self.home, id, raw, cwd)?;
        ensure!(
            target["desktopContext"] == current["desktopContext"],
            CHANGED
        );
        let mut request = json!({"id":id,"turn":raw["turn"],"state":raw["state"],"error":raw["error"],
            "cwd":cwd,"path":raw["path"],"project":raw["project"],"model":raw["model"]});
        if target["running"] != true {
            automatic::verify(target, &current)?;
        } else if let Some(proof) = closing {
            automatic::verify_state(target, &current, "running")?;
            ensure!(
                raw["active"] == true
                    && raw["waiting"] == false
                    && raw["status"]["activeFlags"] == json!([])
                    && raw["hasError"] == false
                    && raw["completed"].is_null(),
                CHANGED
            );
            proof.pin(&current)?;
        } else {
            automatic::verify_state(target, &current, "interrupted")?;
            let proof = Receipt::load(self)?;
            let live = policy(self.home, id, raw)?;
            ensure!(proof.verify(self.home, raw, &mut current, &live)?, CHANGED);
            request["stop"] = json!(proof.stop);
        }
        ensure!(
            target["policyContext"].is_string()
                && target["policyContext"] == current["policyContext"],
            POLICY_CHANGED
        );
        Ok(request)
    }

    fn verify_active_switch(&self) -> Result<()> {
        let raw = self.rpc(json!({"op":"limits"}))?;
        ensure!(Bridge::active_quit(&raw), INCOMPATIBLE);
        let data = service::format_limits(&raw)?;
        let limits = automatic::limits(&data);
        let now = chrono::Utc::now().timestamp() as f64;
        let threshold = |key: &str| {
            self.input[key]
                .as_f64()
                .filter(|v| (0.0..=90.0).contains(v))
                .context(CHANGED)
        };
        let rule = codexdock_core::quota::Thresholds {
            short: threshold("short")?,
            week: threshold("week")?,
        };
        let test_switch = cfg!(feature = "recovery-test") && self.input["testSwitch"] == true;
        ensure!(
            self.input["activeQuit"] == true
                && data["accountId"] == self.input["accountId"]
                && limits.current(now)
                && (limits.blocked
                    || limits.low(rule, Some(now))
                    || (test_switch && (limits.short.is_some() || limits.week.is_some()))),
            "当前登录或额度已变化，已保留窗口"
        );
        Ok(())
    }

    fn quit_idle(&self) -> Result<Option<Receipt>> {
        self.verify_binding()?;
        (self.control)()?;
        let selected = self.input["targets"]
            .as_array()
            .filter(|rows| (1..=RECENT_LIMIT).contains(&rows.len()))
            .context(CHANGED)?;
        let mut expected = HashMap::new();
        for target in selected {
            let id = Uuid::parse_str(target["id"].as_str().context(CHANGED)?)?;
            ensure!(expected.insert(id, target).is_none(), CHANGED);
        }
        let ids: Vec<_> = expected.keys().copied().collect();
        let mut receipt = Receipt::prepare(self.home, self.input, selected)?;
        if receipt.is_some() {
            self.verify_active_switch()?;
        }
        let mut targets = Vec::with_capacity(ids.len());
        for raw in self.scan(&ids, true)? {
            let id = Uuid::parse_str(raw["id"].as_str().context(CHANGED)?)?;
            targets.push(self.verified_turn(
                id,
                expected.get(&id).context(CHANGED)?,
                &raw,
                receipt.as_mut(),
            )?);
        }
        self.verify_binding()?;
        (self.control)()?;
        let reply =
            self.rpc(json!({"op":"quit","targets":targets,"activeQuit":receipt.is_some()}))?;
        if reply["quitting"] != true {
            bail!(match reply["reason"].as_str() {
                Some("active") => "[turn_running] 其他任务仍在运行，已暂缓换号",
                Some("waiting") => "[turn_waiting] 有会话等待审批或输入，已暂缓换号",
                Some("otherError") => "[other_thread_error] 其他会话状态异常，已保留窗口",
                Some("changed") => "[turn_changed] 退出前会话或轮次已变化，已暂缓换号",
                Some("unverified") => "无法确认所有会话已空闲，已暂缓换号",
                Some("timeout") => "退出前检查会话超时，已暂缓换号",
                _ => "[quit_rejected] 原桌面拒绝退出，已暂缓换号",
            });
        }
        if let Some(proof) = &mut receipt {
            proof.stop.start = reply["stopStart"].as_i64().context(CHANGED)?;
        }
        Ok(receipt)
    }

    fn act(&self, mut report: impl FnMut(&str) -> Result<()>) -> Result<Value> {
        let input = self.input;
        let id = Uuid::parse_str(input["id"].as_str().context("缺少会话")?)?;
        ensure!(input["desktop"] == true, "自动恢复仅支持原桌面会话");
        let _thread = switch::thread_lock(self.home, id)?;
        (self.control)()?;
        self.verify_binding()?;
        let limits = service::format_limits(&preflight(self.rpc(json!({"op":"limits"})))?)?;
        ensure!(
            limits["accountId"] == input["accountId"] && automatic::enough(&limits, input),
            "桌面账号或可用额度未通过核验"
        );
        let raw = preflight(self.one(id))?;
        let mut request = self.verified_turn(id, input, &raw, None)?;
        self.verify_binding()?;
        let prompt = input["prompt"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 2000 && !s.contains('\0'))
            .context("续跑指令长度需为 1 至 2000 字")?;
        let permissions = policy(self.home, id, &raw)?;
        if permissions["context"] != input["policyContext"] {
            ensure!(input["running"] == true, POLICY_CHANGED);
            // Settings may have been reapplied between the two reads. Bind
            // the live permissions to the same verified stop before claiming.
            let proof = Receipt::load(self)?;
            let mut pinned = input.clone();
            ensure!(
                request["stop"] == json!(proof.stop)
                    && proof.verify(self.home, &raw, &mut pinned, &permissions)?
                    && pinned["policyContext"] == input["policyContext"],
                POLICY_CHANGED
            );
        }
        request["approval"] = permissions["approval"].clone();
        request["sandboxes"] = permissions["sandboxes"].clone();
        if permissions["model"].is_string() {
            request["model"] = permissions["model"].clone();
        }
        request["op"] = json!("start");
        request["prompt"] = json!(prompt);
        request["reveal"] = json!(input["reveal"] == true);
        (self.control)()?;
        automatic::mark(
            &marker_dir(self.home)?,
            input["turn"].as_str().context(CHANGED)?,
        )?;
        report("sent")?;
        (self.control)()?;
        let response = self.rpc(request).context(UNCONFIRMED)?;
        ensure!(response["policy"] != true, "桌面模型或权限已变化，未发送");
        ensure!(
            response["skip"] != true,
            "桌面已接手或原轮次已变化，未重复发送"
        );
        let turn = response["started"]
            .as_str()
            .filter(|t| !t.is_empty() && t.len() <= 128 && raw["turn"] != *t)
            .context(UNCONFIRMED)?;
        report("accepted")?;
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut confirmed = false;
        loop {
            (self.control)()?;
            let next = self.one(id).context(UNCONFIRMED)?;
            ensure!(
                next["local"] == true
                    && next["path"] == raw["path"]
                    && next["cwd"] == raw["cwd"]
                    && next["project"] == raw["project"],
                UNCONFIRMED
            );
            if next["turn"] == turn {
                confirmed = true;
                match next["state"].as_str() {
                    Some("completed") => return Ok(json!({"id":id,"completed":true})),
                    Some("failed") => {
                        return Ok(json!({"id":id,"completed":false,"state":"failed"}))
                    }
                    Some("interrupted" | "cancelled" | "canceled") => {
                        return Ok(json!({"id":id,"completed":false,"state":"interrupted"}));
                    }
                    Some("inProgress") if next["active"] == true => {
                        report(if next["waiting"] == true {
                            "waiting"
                        } else {
                            "running"
                        })?
                    }
                    _ if Instant::now() < deadline => {}
                    _ => bail!("无法确认本轮状态，请查看原会话"),
                }
            } else {
                ensure!(
                    !confirmed && next["turn"] == raw["turn"] && Instant::now() < deadline,
                    UNCONFIRMED
                );
            }
            thread::sleep(Duration::from_millis(900));
        }
    }
}

pub(super) fn run(action: &str, app: &Desktop, home: &Path, input: &Value) -> Result<Value> {
    let link = Link::connect(app, home, input)?;
    let proof = transfer::binding(home)?.context("原实例未登录")?;
    let session = Session {
        home,
        input,
        proof,
        call: &|req| link.call(req),
        control: &check_control,
    };
    match action {
        "watch-turn" => session.review(),
        "native-account" => session.account(),
        "quit-idle" => {
            let receipt = session.quit_idle()?;
            let until = Instant::now() + Duration::from_secs(8);
            while launch::running(app).contains_key(&home.join("desktop")) {
                ensure!(
                    Instant::now() < until,
                    "[quit_timeout] 原桌面尚未正常退出，已停止换号"
                );
                thread::sleep(Duration::from_millis(200));
            }
            if let Some(proof) = receipt {
                if proof.confirm(home, chrono::Utc::now().timestamp()).is_err() {
                    return Ok(json!({"closed":true,"recorded":false}));
                }
                return Ok(json!({"closed":true,"recorded":true}));
            }
            Ok(json!({"closed":true}))
        }
        "open-thread" => {
            let id = Uuid::parse_str(input["id"].as_str().context(CHANGED)?)?;
            let response = session.rpc(json!({"op":"open","id":id,"cwd":input["cwd"]}))?;
            ensure!(response["opened"] == true, CHANGED);
            Ok(response)
        }
        "native-ready" => {
            let deadline = Instant::now() + Duration::from_secs(25);
            loop {
                if let Ok(reply) = link.call(json!({"op":"probe"})) {
                    if reply["connected"] == true {
                        ensure!(Bridge::compatible(&reply, Platform::Mac), INCOMPATIBLE);
                        return Ok(json!({"ready":true}));
                    }
                }
                ensure!(
                    Instant::now() < deadline,
                    "[desktop_not_ready] 原桌面会话服务未就绪，未发送指令。请检查客户端版本。"
                );
                thread::sleep(Duration::from_millis(400));
            }
        }
        "continue-turn" => {
            let mut phase = String::new();
            session.act(|event| {
                if input["progress"] == true && event != phase {
                    println!("{}", json!({"phase":event}));
                    io::stdout().flush()?;
                    phase = event.into();
                }
                Ok(())
            })
        }
        _ => bail!("不支持的桌面操作"),
    }
}

#[cfg(test)]
mod tests;
