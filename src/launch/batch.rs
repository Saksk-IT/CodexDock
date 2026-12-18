//! Desktop recovery is scoped to one verified instance, not the foreground tab.
//! The encrypted journal is separate from diagnostic logs and survives rotation.
use super::{
    bridge::Client,
    state,
    threads::{Current, Native, Snapshot, Status, Thread},
    *,
};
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
            Cancelled => "已中断，未自动重发",
            Error => "其他错误",
            Excluded => "已排除",
            Missing => "目录不可用",
            Changed => "会话已变化",
            Claimed => "已尝试，不重发",
            Active => "任务仍在运行",
            Approval => "等待审批或输入",
            Quota => "额度中断",
            StoppedForSwitch => "换号中断",
            Queued => "已加入队列，正在核对会话",
            Sending => "准备发送",
            Submitted => "已提交，等待确认",
            Running => "已恢复 · 任务执行中",
            Waiting => "已恢复 · 等待审批或输入",
            Done => "本轮完成",
            Failed => "续跑失败",
            Interrupted => "已停止",
            Unknown => "待核对，不重发",
            Native => "Codex 已接手，未重发",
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
// Live scheduling information only. Never replay a previous wait as a
// current blocker when displaying or resuming a saved batch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueueWait {
    SameDirectory(usize),
    NeedsInput(usize),
    Unconfirmed(usize),
    DirectoryBusy,
    Limit(usize),
}

impl std::fmt::Display for QueueWait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SameDirectory(n) => write!(f, "同目录 · 等 #{n} 本轮结束"),
            Self::NeedsInput(n) => write!(f, "等 #{n} 的审批或回复"),
            Self::Unconfirmed(n) => write!(f, "同目录 · #{n} 状态待核对"),
            Self::DirectoryBusy => f.write_str("等同目录的其他任务结束"),
            Self::Limit(n) => write!(f, "已达并发上限（{n} 条）"),
        }
    }
}
impl crate::diagnostics::Field for QueueWait {}

#[derive(Default)]
pub struct View {
    pub rows: Vec<Row>,
    pub(crate) activity: Activity,
    pub waits: HashMap<Uuid, QueueWait>,
    pub note: &'static str,
    pub countdown: u8,
    pub paused: bool,
    pub cancel: bool,
    // Only explicit user stops may interrupt an already dispatched turn.
    pub handoff: bool,
    pub settings_changed: bool,
    pub stop: HashSet<Uuid>,
    pub active: bool,
    pub dispatching: bool,
    pub batch: u64,
    pub done: bool,
    pub shown: bool,
    pub history: bool,
    pub resumable: bool,
}

// Only the dialog consumes this data. A later turn in a known thread
// never becomes a submission, claim or cancellation target of this batch.
#[derive(Default)]
pub(crate) struct Activity {
    target: String,
    home: String,
    latest: HashMap<Uuid, (Uuid, Status)>,
}

// A successful turn/start only acknowledges submission. Once the matching
// turn is running, the worker stays attached for stops and the final result.
#[derive(Default, Clone, Copy, Eq, PartialEq)]
pub struct Progress {
    dispatching: bool,
    pub paused: bool,
    pub stopping: bool,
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
    pub fn watching(&self, unit: &Unit) -> bool {
        self.batch != 0
            && (self.dispatching || self.done)
            && !self.rows.is_empty()
            && unit.bound() == Some(self.activity.target.as_str())
            && unit.profile.user_data_dir == self.activity.home
    }

    pub fn clear_activity(&mut self) -> bool {
        let changed = !self.activity.latest.is_empty();
        self.activity.latest.clear();
        changed
    }

    pub fn observe(&mut self, threads: Option<&[Thread]>) -> bool {
        let mut next: HashMap<_, _> = threads
            .unwrap_or_default()
            .iter()
            .filter_map(|t| Some((t.id, (t.turn?, t.status))))
            .collect();
        // Only recent terminal replies are in the feed. Losing sight of
        // a follow-up is not evidence that the old result is current again.
        for row in &self.rows {
            if let Some(&(turn, status)) = self.activity.latest.get(&row.id) {
                next.entry(row.id).or_insert((
                    turn,
                    match status {
                        Status::Running | Status::Waiting => Status::Unknown,
                        other => other,
                    },
                ));
            }
        }
        if next == self.activity.latest {
            return false;
        }
        self.activity.latest = next;
        true
    }

    pub fn later_turn(&self, row: &Row) -> Option<Status> {
        let &(turn, status) = self.activity.latest.get(&row.id)?;
        (turn != row.turn && Some(turn) != row.new_turn).then_some(status)
    }

    pub fn display_stage(&self, row: &Row) -> Stage {
        let status = self.later_turn(row).or_else(|| {
            // A saved running turn can finish while history is open.
            let &(turn, status) = self.activity.latest.get(&row.id)?;
            (self.done && row.stage.owned() && row.new_turn == Some(turn)).then_some(status)
        });
        match status {
            Some(Status::Running) => Running,
            Some(Status::Waiting) => Waiting,
            Some(Status::Done) => Done,
            Some(Status::Stopped) => Interrupted,
            Some(Status::Failed) => Failed,
            Some(Status::Unknown) => Unknown,
            None => row.stage,
        }
    }

    pub fn can_stop(&self, row: &Row) -> bool {
        self.active && row.stage.stoppable() && self.later_turn(row).is_none()
    }

    pub fn display_progress(&self) -> Progress {
        self.counts(|row| self.display_stage(row))
    }

    pub fn progress(&self) -> Progress {
        self.counts(|row| row.stage)
    }

    fn counts(&self, stage: impl Fn(&Row) -> Stage) -> Progress {
        let mut p = Progress {
            dispatching: self.dispatching,
            paused: self.paused,
            stopping: self.cancel,
            ..Default::default()
        };
        for row in &self.rows {
            match stage(row) {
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

    pub fn can_yield(self) -> bool {
        self.dispatching
            && !self.stopping
            && !self.paused
            && self.sending + self.submitted + self.waiting == 0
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
        } else if self.restored() && self.waiting > 0 {
            "等待审批或输入"
        } else if self.restored() {
            "监测中"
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
    switched_at: HashMap<String, i64>,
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
            self.used
                .iter()
                .filter(|id| {
                    let at = self.switched_at.get(*id).copied().unwrap_or(self.started);
                    now().saturating_sub(at) < 120
                })
                .cloned()
                .collect()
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
                    Queued
                        | Deferred
                        | Depleted
                        | StoppedForSwitch
                        | Quota
                        | Running
                        | Waiting
                        | Submitted
                )
            })
    }
    pub fn show(&self, live: &Live, note: &'static str) {
        let mut v = live.lock().unwrap();
        if self.switched && self.batch != 0 {
            v.activity.target.clone_from(&self.target);
            v.activity.home.clone_from(&self.home);
        }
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

impl Run {
    fn authenticated(&self) -> Result<()> {
        threads::authenticated(&self.unit, &self.account, &self.root)
    }
    fn call(&self, client: &impl Native, req: Value) -> Result<Value> {
        threads::call(client, &self.account, req)
    }
    fn snapshot(&self, client: &impl Native, ids: &[Uuid]) -> Result<Snapshot> {
        threads::snapshot(client, &self.account, ids)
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
        let view = self.view.lock().unwrap();
        view.cancel || view.settings_changed && !view.dispatching
    }
    fn publish(&self, plan: &Plan, note: &'static str) -> Result<()> {
        plan.save(&self.root, &self.unit)?;
        plan.show(&self.view, note);
        Ok(())
    }
}

pub struct Summary {
    pub yielded: bool,
    pub result: RecoveryResult,
    pub exhausted: bool,
    pub turn: Uuid,
}
