//! Workbench controls use a live batch reference and stable identities. A later
//! recovery must never inherit a pending pause, stop or open-thread action.
use super::*;
use launch::batch::{Live, Stage, View};
use std::sync::Arc;

pub struct Review {
    pub live: Live,
    pub unit: String,
    pub batch: u64,
    pub thread: Option<uuid::Uuid>,
    pub project: usize,
    pub pending: bool,
    pub events: Vec<recovery::Entry>,
    pub detail: bool,
}

pub(crate) fn snapshot(v: &View) -> String {
    let mut out = format!("CodexDock · 批次 {} · {} 条会话\r\n", v.batch, v.rows.len());
    for r in &v.rows {
        out.push_str(&format!(
            "项目 {:02} · 会话 #{} · {}\r\n",
            r.project_no,
            r.number,
            r.stage.label()
        ));
    }
    out
}

impl App {
    pub(super) fn open_batch_control(&mut self, key: &str, i: usize, number: usize) -> Result<()> {
        let u = self.data.units.get(i).context("实例已变化")?;
        let live = self
            .operations
            .get(&u.profile.id)
            .and_then(|op| op.live.clone())
            .or_else(|| self.ui.ended.get(&u.profile.id).cloned())
            .context("该批次已结束，请重新打开日志")?;
        let v = live.lock().unwrap();
        let detail = self.page == workbench::DETAIL;
        let name = &u.profile.name;
        let label = format!("{name}   ·   批次 {:03}", v.batch);
        let mut review = Review {
            unit: u.profile.id.clone(),
            live: live.clone(),
            batch: v.batch,
            thread: None,
            project: 0,
            pending: false,
            events: vec![],
            detail,
        };
        let (title, line, info, icon, button, action) = match key {
            "liveLog" => {
                let prefix = format!("批次 {} · ", v.batch);
                let number = u.number;
                drop(v);
                review.events = recovery::history(&self.root, Some(number))?
                    .into_iter()
                    .filter(|e| e.message.starts_with(&prefix))
                    .collect();
                self.show_inspector(inspector::Inspector {
                    page: inspector::Page::LiveLog,
                    review: Some(review),
                    ..Default::default()
                });
                return Ok(());
            }
            "liveExport" => (
                "导出本批诊断".to_string(),
                format!("{label}   ·   仅包含本批的匿名状态记录。"),
                "排除账号、目录、凭据和对话正文。",
                "export",
                "选择位置",
                "exportSnapshot",
            ),
            "liveCheck" => {
                let row = v
                    .rows
                    .iter()
                    .find(|r| r.number == number && v.display_stage(r) == Stage::Unknown)
                    .context("已无待核对的会话")?;
                review.thread = Some(row.id);
                (
                    if detail {
                        format!("核对原会话 · {name}")
                    } else {
                        "核对原会话".into()
                    },
                    if self.ui.session_hidden {
                        format!(
                            "会话 #{}  ·  项目 {}  ·  未收到回执",
                            row.number, row.project_no
                        )
                    } else {
                        format!("{}  ·  {}  ·  未收到回执", row.title, row.project_name())
                    },
                    "为避免重复操作，不会自动重发。请先查看原会话的执行结果。",
                    "guard",
                    "查看原会话",
                    "openThread",
                )
            }
            "livePause" => {
                ensure!(v.active && v.dispatching && !v.cancel, "此批次已停止派发");
                if v.paused {
                    drop(v);
                    self.batch_view = live;
                    return self.batch_action(i, "resumeLive", 0);
                }
                (
                    if detail {
                        format!("暂停派发 · {name}")
                    } else {
                        "暂停派发？".into()
                    },
                    format!("{} 条未发送的会话将保留在本批队列中。", v.progress().queued),
                    "已被原会话接收的任务将继续执行。",
                    "history",
                    "暂停派发",
                    "pauseLive",
                )
            }
            "liveStop" => {
                ensure!(v.active && !v.cancel, "本批恢复已结束");
                (
                    "停止本批恢复？".into(),
                    format!("{label}  ·  仅停止本批已确认的轮次和未发送的队列。"),
                    "新一轮对话不受影响。已完成的文件改动和外部操作无法撤销。",
                    "stop",
                    "停止本批",
                    "stopBatch",
                )
            }
            _ => bail!("未知的批次操作"),
        };
        drop(v);
        self.prompt(&title, &line, info, icon, button, (action, i));
        self.inspector.review = Some(review);
        self.inspector.notice.unit = detail;
        self.inspector.notice.warning = action == "stopBatch";
        Ok(())
    }
    pub(super) fn confirm_batch_control(&mut self) -> Result<()> {
        let d = self.inspector.review.as_ref().context("请重新打开批次")?;
        let i = self
            .data
            .units
            .iter()
            .position(|u| u.profile.id == d.unit)
            .context("原实例已移除")?;
        let live = d.live.clone();
        let (action, _) = self.inspector.notice.action;
        let v = live.lock().unwrap();
        ensure!(v.batch == d.batch, "批次已变化，请重新打开");
        if action == "exportSnapshot" {
            let bytes = snapshot(&v);
            drop(v);
            if let Some(file) = crate::forms::batch_destination(self.hwnd)? {
                transfer::write_atomic(&file, bytes.as_bytes())?;
                self.dismiss();
                self.toast("已导出本批匿名状态");
            }
            return Ok(());
        }
        ensure!(
            self.operations
                .get(&d.unit)
                .and_then(|op| op.live.as_ref())
                .is_some_and(|other| Arc::ptr_eq(other, &live)),
            "批次已结束，请重新检查"
        );
        let row = if action == "openThread" {
            v.rows
                .iter()
                .position(|r| Some(r.id) == d.thread && v.display_stage(r) == Stage::Unknown)
                .context("该会话的回执状态已变化")?
        } else {
            ensure!(v.active && !v.cancel, "本批已结束");
            0
        };
        drop(v);
        self.dismiss();
        self.batch_view = live;
        self.batch_action(i, action, row)
    }
}
