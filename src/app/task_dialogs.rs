use super::*;
use chrono::{Local, TimeZone};
use workbench::Record;

pub(super) struct RefreshBatch {
    pending: HashSet<u64>,
    total: usize,
    ok: usize,
    skipped: usize,
}
impl App {
    pub(super) fn refresh_multiple(&mut self, ids: Vec<usize>) -> Result<()> {
        let mut pending = HashSet::new();
        for &k in &ids {
            let id = &self.data.accounts[k].id;
            if !self.refresh_blocked(id) {
                if let Some(t) = self.tasks.push(id.clone(), Job::Refresh) {
                    pending.insert(t);
                }
            }
        }
        ensure!(
            !pending.is_empty(),
            "账号已有任务或实例正在操作，请稍后刷新"
        );
        let total = pending.len();
        self.ui.refresh_batch = Some(RefreshBatch {
            pending,
            total,
            ok: 0,
            skipped: ids.len() - total,
        });
        Ok(())
    }
    pub(super) fn count_manual(&mut self, ticket: u64, success: bool) {
        let Some(b) = &mut self.ui.refresh_batch else {
            return;
        };
        if !b.pending.remove(&ticket) {
            return;
        }
        b.ok += usize::from(success);
        if !b.pending.is_empty() {
            return;
        }
        let b = self.ui.refresh_batch.take().unwrap();
        if self.popup.is_some() || self.form.is_some() || self.ui.tour.is_some() {
            return;
        }
        let failed = b.total - b.ok;
        let summary = format!(
            "已检查 {} 个账号，{} 个成功，{} 个失败。",
            b.total, b.ok, failed
        );
        let note = if b.skipped > 0 {
            format!("另有 {} 个账号正在操作中，未重复提交。", b.skipped)
        } else if failed > 0 {
            "刷新失败不会触发自动换号。请核对失败原因和登录状态。".into()
        } else {
            "只更新本次选中的账号。".into()
        };
        self.prompt(
            "额度刷新结束",
            &summary,
            &note,
            "refresh",
            if failed > 0 {
                "查看失败记录"
            } else {
                "查看任务记录"
            },
            ("failedRefresh", usize::from(failed > 0)),
        );
    }
    pub(super) fn record_notice(&mut self, r: &Record) -> bool {
        let stamp = Local
            .timestamp_opt(r.stamp, 0)
            .single()
            .map(|t| t.format("%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();
        let label = format!("{}  ·  {stamp}", r.who);
        match (workbench::task_label(&r.title), r.state) {
            ("刷新额度", "失败") => {
                let mut candidates =
                    self.data.accounts.iter().enumerate().filter(|(_, a)| {
                        a.contact.email == r.who && a.access == Access::Reauthorize
                    });
                let reauth = candidates
                    .next()
                    .map(|(k, _)| k)
                    .filter(|_| candidates.next().is_none());
                self.prompt(
                    "刷新额度失败",
                    &format!("{} 未取得本次额度。", r.who),
                    &if reauth.is_some() {
                        format!("{stamp}  ·  当前登录已失效，请重新授权后再刷新。")
                    } else {
                        format!("{stamp}  ·  本次刷新未完成，请在账号库核对最新状态。")
                    },
                    "alert",
                    if reauth.is_some() {
                        "重新授权"
                    } else {
                        "查看账号库"
                    },
                    reauth.map_or(("nav", 1), |k| ("authSheet", k)),
                );
            }
            ("提前唤醒", "已完成") => {
                let long = r.message.chars().count() > 46 || r.message.contains(['\n', '\r']);
                let excerpt = if long {
                    format!(
                        "{}…",
                        r.message
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .take(35)
                            .collect::<String>()
                    )
                } else {
                    r.message.clone()
                };
                self.prompt(
                    "唤醒回复",
                    &label,
                    &excerpt,
                    "reply",
                    if long {
                        "查看完整回复"
                    } else {
                        "返回任务记录"
                    },
                    ("back", 0),
                );
                if long {
                    self.inspector.full_record = Some(r.clone());
                }
            }
            (_, "已取消") => {
                self.prompt(
                    &format!("{}已取消", r.title),
                    &label,
                    "任务在发送前取消，未生成回复。",
                    "stop",
                    "返回任务记录",
                    ("back", 0),
                );
            }
            _ => return false,
        }
        true
    }
    pub(super) fn task_dialog(&mut self, key: &str, k: usize) -> Result<()> {
        match key {
            "failedRefresh" => {
                self.go(workbench::TASKS);
                self.ui.task_filter = if k == 1 { 2 } else { 0 };
                self.ui.task_kind = 3;
                self.ui.task_search.clear();
            }
            "clearArchive" => {
                self.prompt(
                    "清空任务记录？",
                    "删除本机测智及唤醒记录、回复存档和本次运行的完成记录。",
                    "无法撤销。保留账号、恢复日志及桌面版和 CLI 的原会话。",
                    "bin",
                    "确认清空",
                    ("applyClear", 0),
                );
                self.inspector.notice.warning = true;
            }
            "applyClear" => {
                ensure!(
                    self.idle()
                        && self.ui.terminal.is_none()
                        && !self.test_batches.iter().any(|b| b.summary().active()),
                    "有任务正在执行，请完成后再清空"
                );
                self.db.clear_task_archive()?;
                self.tested.clear();
                self.test_batches.clear();
                self.test_history = None;
                self.ui.completed.clear();
                self.ui.expanded_test = None;
                self.previews = Default::default();
                self.load_records();
                self.toast("已清空测智、唤醒与本次运行的任务记录，保留恢复日志");
            }
            "queuedTest" | "queuedWake" => {
                let wake = key == "queuedWake";
                let a = self.data.accounts.get(k).context("账号已变化")?;
                let t = self
                    .tasks
                    .pending_message(if wake { Kind::Wake } else { Kind::Test }, &a.id)
                    .context("该任务已不在等待队列")?;
                let label = format!("{} 正在排队。", a.contact.email);
                if wake {
                    self.prompt(
                        "唤醒队列",
                        &label,
                        "等待可用通道。仅可在任务开始前取消本次排队。",
                        "clock",
                        "取消排队",
                        ("cancelMessage", 0),
                    );
                } else {
                    self.prompt(
                        "取消这项任务？",
                        &label,
                        "仅取消选中的未发送任务，其他任务继续。已开始的请求无法撤回。",
                        "alert",
                        "取消任务",
                        ("cancelMessage", 0),
                    );
                }
                self.inspector.notice.warning = true;
                self.inspector.ticket = Some(t);
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn confirm_pending(&mut self) -> Result<()> {
        let ticket = self.inspector.ticket.context("请重新选择任务")?;
        self.dismiss();
        // Unsent rows must not count as a failed test or change tested status.
        // The UI thread is the sole owner of the scheduler during this transaction.
        if let Some((batch, index)) = self.test_batches.iter().enumerate().find_map(|(j, b)| {
            b.rows
                .iter()
                .position(|r| r.ticket == Some(ticket) && r.outcome.is_none())
                .map(|k| (j, k))
        }) {
            let b = &mut self.test_batches[batch];
            let id = &b.rows[index].account_id;
            ensure!(
                self.tasks.pending_message(Kind::Test, id) == Some(ticket),
                "该任务已开始，未取消任何请求"
            );
            self.db.discard_unsent_test(b.id, id)?;
            b.rows.remove(index);
            if b.rows.is_empty() {
                self.test_batches.remove(batch);
            }
        }
        let job = self
            .tasks
            .cancel_pending_message(ticket)
            .context("任务已离开等待队列，未取消任何请求")?;
        let test = job.job.kind() == Kind::Test;
        let row = Record {
            stamp: now(),
            title: if test { "测智" } else { "提前唤醒" }.into(),
            who: self
                .data
                .accounts
                .iter()
                .find(|a| a.id == job.id)
                .map(|a| a.contact.email.clone())
                .unwrap_or_default(),
            state: "已取消",
            message: "任务在发送前取消，未生成回复。".into(),
        };
        self.record_notice(&row);
        self.ui.completed.insert(0, row);
        self.ui.completed.truncate(100);
        if self.page == workbench::TASKS {
            self.load_records();
        }
        Ok(())
    }
}
