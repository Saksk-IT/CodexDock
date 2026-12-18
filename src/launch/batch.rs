//! Desktop recovery is scoped to one verified instance, not the foreground tab.
//! The encrypted journal is separate from diagnostic logs and survives rotation.
use super::{bridge::Client, state, *};
use crate::{
    diagnostics::recovery::Trace,
    model::{now, RecoveryResult, Rule},
    protected::Protected,
    transfer,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::{Arc, Mutex},
    thread,
};
use uuid::Uuid;
mod dispatch;
mod scan;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Stage {
    #[default]
    Skip,
    Finished,
    Cancelled,
    Error,
    Excluded,
    Missing,
    Changed,
    Claimed,
    Active,
    Approval,
    Quota,
    StoppedForSwitch,
    Queued,
    Sending,
    Submitted,
    Running,
    Waiting,
    Done,
    Failed,
    Interrupted,
    Unknown,
    Native,
    Policy,
    Depleted,
    Deferred,
}
use Stage::*;
pub const PROGRESS_NOTE: &str = "「已恢复」表示 Codex 已接手任务。「本轮完成」表示本次回复已结束。";

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Skip => "无需续跑",
            Finished => "原任务已完成",
            Cancelled => "已手动停止",
            Error => "其他错误",
            Excluded => "已排除",
            Missing => "目录不可用",
            Changed => "会话已变化",
            Claimed => "已尝试，不重发",
            Active => "任务仍在运行",
            Approval => "等待审批或输入",
            Quota => "额度中断",
            StoppedForSwitch => "换号中断",
            Queued => "排队中",
            Sending => "准备发送",
            Submitted => "已提交，等待确认",
            Running => "已恢复 · 任务执行中",
            Waiting => "已恢复 · 等待审批或输入",
            Done => "本轮完成",
            Failed => "续跑失败",
            Interrupted => "已停止",
            Unknown => "待核对，不重发",
            Native => "原生已接手",
            Policy => "模型或权限不匹配",
            Depleted => "再次耗尽额度",
            Deferred => "等待下一次换号",
        }
    }
    pub fn stoppable(self) -> bool {
        matches!(self, Queued | Submitted | Running | Waiting)
    }
    fn owned(self) -> bool {
        matches!(self, Submitted | Running | Waiting)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Row {
    pub id: Uuid,
    pub title: String,
    pub dir: PathBuf,
    pub stage: Stage,
    pub project_no: usize,
    pub number: usize,
    turn: Uuid,
    new_turn: Option<Uuid>,
    project: Option<String>,
    model: Option<String>,
    approval: String,
    policy: String,
    path: PathBuf,
    #[serde(default)]
    directory_id: Option<(u32, u64)>,
    error: Option<String>,
    completed: Option<i64>,
    #[serde(default)]
    stopped: bool,
}
impl Row {
    pub fn directory(&self) -> String {
        self.dir
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_owned()
    }
    fn act(&self, op: &str, owned: bool) -> Value {
        let state = if owned || self.stage == Active {
            "inProgress"
        } else if self.stopped {
            "interrupted"
        } else {
            "failed"
        };
        let policy = serde_json::from_str::<Value>(&self.policy).unwrap_or_default();
        let write = policy["file_system"]["entries"]
            .as_array()
            .is_some_and(|entries| entries.iter().any(|e| e["access"] == "write"));
        let sandboxes: &[&str] = match policy["type"].as_str() {
            Some("disabled" | "danger-full-access") => &["dangerfullaccess"],
            Some("managed") if write => &["readonly", "workspacewrite"],
            Some("managed") => &["readonly"],
            Some("read-only") => &["readonly"],
            Some("workspace-write") => &["workspacewrite", "readonly"],
            _ => &[],
        };
        json!({"op":op,"id":self.id,"turn":if owned {self.new_turn} else {Some(self.turn)},"cwd":self.dir,
          "project":self.project,"state":state,"error":self.error,"model":self.model,"approval":self.approval,"sandboxes":sandboxes})
    }
    pub fn project_name(&self) -> String {
        self.dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}
#[derive(Default)]
pub struct View {
    pub rows: Vec<Row>,
    pub note: &'static str,
    pub countdown: u8,
    pub paused: bool,
    pub cancel: bool,
    pub stop: HashSet<Uuid>,
    pub active: bool,
    pub dispatching: bool,
    pub batch: u64,
    pub done: bool,
    pub shown: bool,
    pub history: bool,
    pub resumable: bool,
}

// A successful turn/start only acknowledges submission. Once the matching
// turn is running, the worker stays attached for stops and the final result.
#[derive(Default, Clone, Copy, Eq, PartialEq)]
pub struct Progress {
    dispatching: bool,
    paused: bool,
    stopping: bool,
    pub queued: usize,
    pub sending: usize,
    pub submitted: usize,
    pub running: usize,
    pub waiting: usize,
    pub done: usize,
    pub unknown: usize,
    pub failed: usize,
    pub stopped: usize,
}

impl View {
    pub fn progress(&self) -> Progress {
        let mut p = Progress {
            dispatching: self.dispatching,
            paused: self.paused,
            stopping: self.cancel,
            ..Default::default()
        };
        for row in &self.rows {
            match row.stage {
                Queued => p.queued += 1,
                Sending => p.sending += 1,
                Submitted => p.submitted += 1,
                Running => p.running += 1,
                Waiting => p.waiting += 1,
                Done => p.done += 1,
                Unknown => p.unknown += 1,
                Failed | Depleted | Policy | Missing | Changed => p.failed += 1,
                Interrupted => p.stopped += 1,
                _ => {}
            }
            if row.stage.stoppable() && self.stop.contains(&row.id) {
                p.stopping = true;
            }
        }
        p
    }
}

impl Progress {
    fn pending(self) -> usize {
        self.queued + self.sending + self.submitted
    }

    pub fn tracking(self) -> bool {
        self.dispatching && self.pending() == 0 && self.running + self.waiting > 0
    }

    pub fn restored(self) -> bool {
        self.tracking() && !self.stopping && self.failed + self.unknown + self.stopped == 0
    }

    pub fn label(self) -> &'static str {
        if self.stopping {
            "正在停止续跑"
        } else if !self.dispatching {
            "正在复核原会话"
        } else if self.paused && self.queued > 0 {
            "已暂停派发"
        } else if self.restored() {
            if self.waiting > 0 {
                Waiting.label()
            } else {
                Running.label()
            }
        } else if self.running + self.waiting > 0 || self.done > 0 && self.pending() > 0 {
            "部分会话已恢复"
        } else if self.sending > 0 {
            "正在发送续跑指令"
        } else if self.submitted > 0 {
            Submitted.label()
        } else if self.queued > 0 {
            "等待派发"
        } else {
            "正在汇总结果"
        }
    }
}

pub type Live = Arc<Mutex<View>>;
pub fn live() -> Live {
    Arc::new(Mutex::new(View {
        note: "正在核对各项目会话",
        ..Default::default()
    }))
}

#[derive(Default, Serialize, Deserialize)]
pub struct Plan {
    pub rows: Vec<Row>,
    batch: u64,
    claims: HashSet<(Uuid, Uuid)>,
    source: String,
    target: String,
    launched: i64,
    started: i64,
    home: String,
    used: Vec<String>,
    #[serde(default)]
    pub switched: bool,
}
impl Plan {
    fn path(root: &Path, unit: &Unit) -> Result<PathBuf> {
        let id = Uuid::parse_str(&unit.profile.id)?;
        Ok(root.join("recovery").join(format!("{id}.json")))
    }
    pub fn read(root: &Path, unit: &Unit) -> Result<Self> {
        let path = Self::path(root, unit)?;
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let data: Protected = serde_json::from_slice(&fs::read(path)?)?;
        data.open(&unit.profile.id)
    }
    pub fn save(&self, root: &Path, unit: &Unit) -> Result<()> {
        let path = Self::path(root, unit)?;
        fs::create_dir_all(path.parent().unwrap())?;
        let sealed = Protected::seal(&unit.profile.id, self)?;
        transfer::write_atomic(&path, &serde_json::to_vec(&sealed)?)
    }
    pub fn claimed(&self, id: Uuid, turn: Uuid) -> bool {
        self.claims.contains(&(id, turn))
    }
    pub fn blocked(&self, unit: &Unit) -> Vec<String> {
        if self.pending(unit) {
            self.used.clone()
        } else {
            Vec::new()
        }
    }
    pub fn can_continue(&self, unit: &Unit, rule: &Rule, batch: u64) -> bool {
        self.switched
            && self.batch == batch
            && self.pending(unit)
            && rule.batch(unit)
            && self
                .rows
                .iter()
                .any(|r| matches!(r.stage, Queued | StoppedForSwitch | Quota))
            && !self.rows.iter().any(|r| {
                matches!(r.stage, Queued | StoppedForSwitch | Quota)
                    && rule
                        .excluded_projects
                        .iter()
                        .any(|s| same_directory(Path::new(s), &r.dir))
            })
    }
    fn pending(&self, unit: &Unit) -> bool {
        self.switched
            && self.home == unit.profile.user_data_dir
            && unit.bound() == Some(self.target.as_str())
            && self.rows.iter().any(|r| {
                matches!(
                    r.stage,
                    Queued | Deferred | Depleted | StoppedForSwitch | Quota
                )
            })
    }
    pub fn show(&self, live: &Live, note: &'static str) {
        let mut v = live.lock().unwrap();
        v.rows = self.rows.clone();
        v.note = note;
        v.batch = self.batch;
    }
}
#[derive(Clone)]
pub struct Run {
    pub unit: Unit,
    pub root: PathBuf,
    pub account: Account,
    pub rule: Rule,
    pub trace: Trace,
    pub view: Live,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct Current {
    id: Uuid,
    active: bool,
    waiting: bool,
    local: bool,
    cwd: PathBuf,
    project: Option<String>,
    model: Option<String>,
    turn: Option<Uuid>,
    state: Option<String>,
    completed: Option<i64>,
    error: Option<String>,
}
type Snapshot = HashMap<Uuid, Current>;
trait Native {
    fn invoke(&self, request: Value) -> Result<Value>;
}
impl Native for Client {
    fn invoke(&self, request: Value) -> Result<Value> {
        self.call(request)
    }
}
impl Run {
    fn authenticated(&self) -> Result<()> {
        ensure!(
            self.unit.bound() == Some(&self.account.id)
                && self.unit.home(&self.root) == self.account.home(&self.root),
            "账号绑定已变化"
        );
        transfer::checked_login(&self.account, &self.root)?;
        Ok(())
    }
    fn call(&self, client: &impl Native, mut req: Value) -> Result<Value> {
        req["email"] = json!(self.account.contact.email);
        req["user"] = json!(self.account.uid);
        req["workspace"] = json!(self.account.workspace.account_id);
        let reply = client.invoke(req)?;
        ensure!(reply["mismatch"] != true, "原生登录身份已变化");
        Ok(reply)
    }
    fn snapshot(&self, client: &impl Native, ids: &[Uuid]) -> Result<Snapshot> {
        let mut state = HashMap::new();
        for chunk in ids.chunks(40).chain(ids.is_empty().then_some(&[][..])) {
            let mut res = self.call(client, json!({"op":"scan","ids":chunk}))?;
            let rows: Vec<Current> = serde_json::from_value(res["rows"].take())?;
            for row in rows {
                if let Some(old) = state.insert(row.id, row.clone()) {
                    ensure!(
                        old.active == row.active
                            && old.turn == row.turn
                            && old.waiting == row.waiting,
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
    fn record(&self, plan: &Plan, row: &Row) {
        recovery!(
            self.trace,
            "thread",
            "批次 {} · 项目 {} · 会话 {} · {} · {} 秒",
            plan.batch,
            row.project_no,
            row.number,
            row.stage.label(),
            now().abs_diff(plan.started)
        );
    }
    fn stopped(&self) -> bool {
        self.view.lock().unwrap().cancel
    }
    fn publish(&self, plan: &Plan, note: &'static str) -> Result<()> {
        plan.save(&self.root, &self.unit)?;
        plan.show(&self.view, note);
        Ok(())
    }
}

pub struct Summary {
    pub result: RecoveryResult,
    pub exhausted: bool,
    pub turn: Uuid,
}
