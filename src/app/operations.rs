//! A unit owns its operation until the last process check or rollback.
//! Only the UI thread changes bindings. Workers receive snapshots, never indices.
use super::*;
use launch::batch::{self, ProgressLabel};
use std::sync::mpsc::TryRecvError;

enum CloseOutcome {
    Batch(batch::Plan),
    Closed(Option<launch::Session>),
    Skipped(&'static str),
}

enum Phase {
    Dispatch(Receiver<Result<batch::Summary>>, batch::Progress),
    Verifying(u64),
    Verified,
    Stopping(Receiver<Result<CloseOutcome>>),
    Releasing(std::time::Instant),
    Binding,
    Resuming(
        Receiver<RecoveryResult>,
        Option<tokio::sync::oneshot::Sender<()>>,
    ),
    Starting(Receiver<Result<launch::Started>>),
    Failed(usize, FailureKind, String),
}

#[derive(Clone, Copy, PartialEq)]
enum FailureKind {
    Account,
    Proxy,
    ProcessDenied,
    Other,
}

impl FailureKind {
    fn from_error(step: usize, err: &anyhow::Error) -> Self {
        if err.is::<launch::ProcessDenied>() {
            Self::ProcessDenied
        } else if err.is::<crate::proxy::ConnectionFailure>() {
            Self::Proxy
        } else if step == 2 {
            Self::Account
        } else {
            Self::Other
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Account => "account_verification",
            Self::Proxy => "proxy_connection",
            Self::ProcessDenied => "process_access_denied",
            Self::Other => "operation",
        }
    }
}

struct Automatic {
    rule: Rule,
    trace: Trace,
}
pub struct Operation {
    pub title: &'static str,
    pub target: Option<String>, // None for stop and release.
    pub release: bool,
    force: bool,
    binding_retries: u8,
    retry_after: Option<std::time::Instant>,
    previous: Option<String>,
    restore: Option<String>,
    automatic: Option<Automatic>,
    session: Option<launch::Session>,
    plan: Option<batch::Plan>,
    pub live: Option<batch::Live>,
    pub run: bool,
    pub requested_close: bool,
    phase: Phase,
}

impl Operation {
    pub fn batch_progress(&self) -> Option<batch::Progress> {
        match self.phase {
            Phase::Dispatch(_, p) => Some(p),
            _ => None,
        }
    }

    pub fn resuming(&self) -> bool {
        matches!(self.phase, Phase::Resuming(..))
    }
    pub fn cancel_resume(&mut self) {
        if let Phase::Resuming(_, cancel) = &mut self.phase {
            if let Some(tx) = cancel.take() {
                if let Some(auto) = &self.automatic {
                    recovery!(auto.trace, "cancel", "用户请求停止续跑");
                }
                let _ = tx.send(());
            }
        }
    }
    fn trace(&self) -> Option<Trace> {
        self.automatic.as_ref().map(|auto| auto.trace)
    }
    pub fn force_action(&self) -> Option<&'static str> {
        if self.live.is_some() {
            return None;
        }
        if self.failure().is_none() || self.release || self.step() < 3 {
            None
        } else if self.target.is_none() {
            Some("强制关闭")
        } else if self.run {
            Some("强制关闭并重启")
        } else {
            Some("强制关闭并切号")
        }
    }

    pub(super) fn verifying(&self, id: &str) -> bool {
        matches!(self.phase, Phase::Verifying(_)) && self.target.as_deref() == Some(id)
    }
    pub fn step(&self) -> usize {
        match self.phase {
            Phase::Verifying(_) => 2,
            Phase::Verified | Phase::Stopping(_) => 3,
            Phase::Binding | Phase::Releasing(_) => 4,
            Phase::Resuming(..) | Phase::Starting(_) | Phase::Dispatch(..) => 5,
            Phase::Failed(step, ..) => step,
        }
    }
    pub fn failure(&self) -> Option<&str> {
        match &self.phase {
            Phase::Failed(_, _, message) => Some(message),
            _ => None,
        }
    }
    pub fn proxy_failed(&self) -> bool {
        matches!(self.phase, Phase::Failed(_, FailureKind::Proxy, _))
    }
    pub fn status(&self) -> &'static str {
        if self.retry_after.is_some() && self.failure().is_none() {
            return "文件被占用，正在重试";
        }
        match self.phase {
            Phase::Verifying(_) => "正在核验账号",
            Phase::Verified => "正在检查实例进程",
            Phase::Stopping(_) if self.live.is_some() => "核对全部会话",
            Phase::Stopping(_) => "正在停止实例",
            Phase::Dispatch(_, p) => p.label(),
            Phase::Releasing(_) => "正在解除账号绑定",
            Phase::Binding => "正在同步登录信息",
            Phase::Resuming(_, Some(_)) => "正在续跑原会话",
            Phase::Resuming(_, None) => "正在停止续跑",
            Phase::Starting(_) => "正在启动实例",
            Phase::Failed(..) if self.release => "解绑失败，账号仍绑定",
            Phase::Failed(_, FailureKind::ProcessDenied, _) => "进程访问被拒绝",
            Phase::Failed(_, FailureKind::Proxy, _) => "代理连接失败",
            Phase::Failed(_, FailureKind::Account, _) => "账号核验失败",
            Phase::Failed(..) if self.target.is_none() => "停止失败",
            Phase::Failed(..) if self.target != self.previous => "切号失败",
            Phase::Failed(..) if self.run => "启动失败",
            Phase::Failed(..) => "切换账号失败",
        }
    }
    fn accounts(&self) -> impl Iterator<Item = &str> {
        [
            self.target.as_deref(),
            self.previous.as_deref(),
            self.restore.as_deref(),
        ]
        .into_iter()
        .flatten()
    }
    pub fn reserves(&self, id: &str) -> bool {
        self.failure().is_none()
            && if self.batch_progress().is_some() {
                self.target.as_deref() == Some(id)
            } else {
                self.accounts().any(|a| a == id)
            }
    }
    fn close(
        app: &App,
        i: usize,
        force: bool,
        trace: Option<Trace>,
        batch: Option<(batch::Run, Account)>,
    ) -> Phase {
        let unit = app.data.units[i].clone();
        let root = app.root.clone();
        let (tx, rx) = channel();
        app.runtime.spawn_blocking(move || {
            let close = || -> Result<CloseOutcome> {
                if let Some((run, target)) = batch {
                    let prepared = run.prepare(&target)?;
                    return Ok(match prepared {
                        Ok(plan) => CloseOutcome::Batch(plan),
                        Err(note) => CloseOutcome::Skipped(note),
                    });
                }
                let session = if let Some(trace) = trace {
                    recovery!(
                        trace,
                        "session",
                        "检查{}和同一实例的其他会话",
                        if unit.profile.launch_mode == InstanceLaunchMode::App {
                            "桌面版当前本地会话"
                        } else {
                            "当前项目最近的 CLI 会话"
                        }
                    );
                    let session = match launch::Session::inspect(&unit, &root) {
                        Ok(session) => session,
                        Err(note) => return Ok(CloseOutcome::Skipped(note)),
                    };
                    if session.claimed(&unit) {
                        return Ok(CloseOutcome::Skipped("此任务已尝试续跑"));
                    }
                    if !launch::running(&unit)? {
                        return Ok(CloseOutcome::Skipped("原实例已退出"));
                    }
                    recovery!(
                        trace,
                        "close",
                        "{}，准备关闭原实例",
                        if session.interrupted {
                            "确认任务因额度中断"
                        } else {
                            "上一轮已完成，仅换号"
                        }
                    );
                    Some(session)
                } else {
                    None
                };
                launch::close_instance(&unit, &root, force)?;
                Ok(CloseOutcome::Closed(session))
            };
            let _ = tx.send(close());
        });
        Phase::Stopping(rx)
    }
    fn start(&mut self, app: &App, i: usize, k: usize) -> Result<()> {
        let unit = app.data.units[i].clone();
        let account = app.data.accounts[k].clone();
        let root = app.root.clone();
        let cli = app.cli.clone().context("未找到 Codex")?;
        let route = app.data.route(unit.launch_proxy())?;
        let with_link = app.data.needs_desktop_link(i);
        if let Some(trace) = self.trace() {
            recovery!(
                trace,
                "restart",
                "正在重新打开{}",
                if unit.profile.launch_mode == InstanceLaunchMode::App {
                    "桌面版实例"
                } else {
                    "CLI 实例"
                }
            );
        }
        let (tx, rx) = channel();
        app.runtime.spawn(async move {
            let _ = tx.send(launch::start(&unit, &account, &root, &cli, route, with_link).await);
        });
        self.phase = Phase::Starting(rx);
        Ok(())
    }
    fn account(&self, model: &Model) -> Result<usize> {
        model
            .accounts
            .iter()
            .position(|a| Some(&a.id) == self.target.as_ref())
            .context("找不到目标账号")
    }
    // Return true only after the entire operation has completed successfully.
    fn advance(&mut self, app: &mut App, i: usize) -> Result<bool> {
        if let (Some(live), Some(auto)) = (&self.live, &self.automatic) {
            let rule = app.data.rule(i);
            if rule != &auto.rule {
                let mut v = live.lock().unwrap();
                // Display, threshold and prompt edits affect the next batch.
                // Revoking recovery or changing exclusions also stops new sends.
                if !matches!(self.phase, Phase::Dispatch(..))
                    || !rule.batch(&app.data.units[i])
                    || rule.excluded_projects != auto.rule.excluded_projects
                {
                    v.settings_changed = true;
                }
            }
        }
        if self
            .retry_after
            .is_some_and(|at| std::time::Instant::now() < at)
        {
            return Ok(false);
        }
        self.retry_after = None;
        let unit = &app.data.units[i];
        match &self.phase {
            Phase::Verifying(_) | Phase::Failed(..) => {}
            Phase::Verified => {
                let k = self.account(&app.data)?;
                ensure!(
                    unit.profile.bind_account_id == self.previous
                        && app.data.identity_owner(k).is_none_or(|o| o == i),
                    "账号归属已发生变化"
                );
                if let Some(Automatic { rule, trace }) = &self.automatic {
                    // A refresh can be stale by the time verification finishes.
                    // Do not touch a live instance if either side no longer fits.
                    if unit.profile.last_pid.is_none() {
                        recovery!(*trace, "skip", "原实例已退出，取消换号");
                        app.data.units[i].recovery_check = RecoveryCheck::Idle;
                        return Ok(true);
                    }
                    if app.data.rule(i) != rule
                        || unit.restore_from.is_some()
                        || !app
                            .data
                            .account(i)
                            .is_some_and(|old| rule.should_switch(&app.data.accounts[old]))
                    {
                        recovery!(*trace, "skip", "设置、额度或实例状态已变化，取消换号");
                        app.data.units[i].recovery_check =
                            RecoveryCheck::Waiting("设置或额度已变化");
                        return Ok(true);
                    }
                    if !app.data.accounts[k].eligible(rule) {
                        let a = &app.data.accounts[k];
                        recovery!(
                            *trace,
                            "retry",
                            "备用账号不再符合条件，重新选择 · 5 小时 {} · 周 {}",
                            Percent(a.remaining(false).map(|x| x.0)),
                            Percent(a.remaining(true).map(|x| x.0))
                        );
                        app.data.units[i].recovery_check = RecoveryCheck::pending(trace.ticket);
                        return Ok(true);
                    }
                    recovery!(
                        *trace,
                        "verified",
                        "备用账号身份和额度复核通过 · 5 小时 {} · 周 {}",
                        Percent(app.data.accounts[k].remaining(false).map(|x| x.0)),
                        Percent(app.data.accounts[k].remaining(true).map(|x| x.0))
                    );
                    app.data.route(unit.launch_proxy())?;
                }
                // The worker rechecks the receipt and the actual profile on
                // each attempt. Never abort verification on an obsolete PID.
                if self.force || unit.profile.last_pid.is_some() {
                    self.requested_close = true;
                    let prepare = if let (Some(view), Some(auto)) = (&self.live, &self.automatic) {
                        let old = app.data.account(i).context("原账号已变化")?;
                        Some((
                            app.batch_run(i, old, view.clone(), auto.trace),
                            app.data.accounts[k].clone(),
                        ))
                    } else {
                        None
                    };
                    self.phase = Self::close(app, i, self.force, self.trace(), prepare);
                } else {
                    self.phase = Phase::Binding;
                }
            }
            Phase::Stopping(rx) => {
                match rx.try_recv() {
                    Err(TryRecvError::Empty) => return Ok(false),
                    Err(_) => bail!("停止任务中断"),
                    Ok(result) => match result? {
                        CloseOutcome::Closed(session) => self.session = session,
                        CloseOutcome::Batch(plan) => self.plan = Some(plan),
                        CloseOutcome::Skipped(note) => {
                            if let Some(trace) = self.trace() {
                                recovery!(trace, "skip", "{}，本轮未换号", note);
                            }
                            app.data.units[i].recovery_check = if note == "本次启动没有可恢复的任务"
                            {
                                RecoveryCheck::Idle
                            } else {
                                RecoveryCheck::Waiting(note)
                            };
                            return Ok(true);
                        }
                    },
                }
                // close_instance already confirmed the profile was released.
                // The snapshot here can still refer to a recycled PID.
                app.data.units[i].stopped();
                app.commit()?;
                if let Some(trace) = self.trace() {
                    recovery!(trace, "closed", "原实例已关闭，准备切换绑定");
                }
                if self.release {
                    self.phase = Phase::Releasing(std::time::Instant::now());
                    return Ok(false);
                }
                if self.target.is_none() {
                    return Ok(true);
                }
                self.phase = Phase::Binding;
            }
            Phase::Releasing(since) => {
                ensure!(
                    unit.profile.bind_account_id == self.previous,
                    "绑定已变化，请核对后重试"
                );
                if self.accounts().any(|id| app.tasks.busy(id)) {
                    ensure!(
                        since.elapsed().as_secs() < 60,
                        "账号任务仍在进行，结束后可点「重试解绑」"
                    );
                    return Ok(false);
                }
                app.db.bind(&app.root, &mut app.data, i, None, false)?;
                app.sync_quotas();
                return Ok(true);
            }
            Phase::Binding => {
                if self.accounts().any(|id| app.tasks.busy(id)) {
                    return Ok(false);
                }
                let k = self.account(&app.data)?;
                ensure!(
                    unit.profile.bind_account_id == self.previous,
                    "账号归属已发生变化"
                );
                ensure!(!launch::running(unit)?, "请先退出原实例");
                let cli = app.cli.clone().context("未找到 Codex")?;
                if let Some(Automatic { rule, .. }) = &self.automatic {
                    ensure!(
                        (self.session.is_some() || self.plan.is_some())
                            && app.data.accounts[k].eligible(rule)
                            && app.data.rule(i) == rule,
                        "备用账号额度已变化，已保留原绑定"
                    );
                }
                let route = if self.run {
                    app.data.route(unit.launch_proxy())?
                } else {
                    None
                };
                app.data.units[i].stopped();
                app.db
                    .bind(&app.root, &mut app.data, i, Some(k), self.run)?;
                app.sync_quotas();
                if let Some(plan) = self.plan.as_mut() {
                    plan.switched = true;
                    plan.save(&app.root, &app.data.units[i])?;
                }
                if let Some(trace) = self.trace() {
                    recovery!(trace, "switched", "已切换到核验通过的备用账号");
                }
                if !self.run {
                    return Ok(true);
                }
                if let (Some(session), Some(Automatic { rule, trace })) = (
                    self.session.as_ref().filter(|s| s.interrupted),
                    &self.automatic,
                ) {
                    let send = app.data.rule(i) == rule;
                    // Claim the failed turn before any request leaves the process.
                    // A crash, cancellation or a launch retry cannot resend it.
                    app.data.units[i].last_recovery = Some(RecoveryRecord {
                        at: now(),
                        turn: session.turn,
                        result: if send {
                            RecoveryResult::Unconfirmed
                        } else {
                            RecoveryResult::Cancelled
                        },
                    });
                    app.commit()?;
                    if send {
                        let trace = *trace;
                        recovery!(trace, "resume", "已保存防重发记录，准备核对原会话并续跑");
                        let (tx, rx) = channel();
                        let (cancel, stop) = tokio::sync::oneshot::channel();
                        let unit = app.data.units[i].clone();
                        let root = app.root.clone();
                        let session = session.clone();
                        let prompt = rule.prompt.clone();
                        app.runtime.spawn(async move {
                            let request = codex::Resume {
                                session: &session,
                                prompt: &prompt,
                                trace,
                            };
                            let result = codex::resume(&cli, &root, &unit, request, route, stop)
                                .await
                                .unwrap_or_else(|err| {
                                    recovery!(
                                        trace,
                                        "error",
                                        "后台续跑出错 · {}",
                                        crate::diagnostics::failure(&err)
                                    );
                                    RecoveryResult::Failed
                                });
                            let _ = tx.send(result);
                        });
                        self.phase = Phase::Resuming(rx, Some(cancel));
                        return Ok(false);
                    }
                    recovery!(*trace, "cancel", "设置已变化，未发送提示词");
                }
                self.start(app, i, k)?;
            }
            Phase::Resuming(rx, _) => {
                let result = match rx.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Empty) => return Ok(false),
                    Err(_) => RecoveryResult::Unconfirmed,
                };
                if let Some(trace) = self.trace() {
                    match result {
                        RecoveryResult::Completed => {
                            recovery!(trace, "resumed", "原会话本轮任务已完成")
                        }
                        RecoveryResult::Unconfirmed => {
                            recovery!(trace, "unknown", "未收到续跑结果，不自动重发")
                        }
                        RecoveryResult::Failed => {
                            recovery!(trace, "error", "续跑未完成，不自动重发")
                        }
                        RecoveryResult::Cancelled => {
                            recovery!(trace, "cancel", "已停止续跑，不自动重发")
                        }
                        RecoveryResult::Switched => {}
                    }
                }
                ensure!(
                    unit.profile.bind_account_id == self.target,
                    "续跑期间账号已变化"
                );
                let record = app.data.units[i]
                    .last_recovery
                    .as_mut()
                    .context("续跑记录丢失")?;
                record.at = now();
                record.result = result;
                app.commit()?;
                self.start(app, i, self.account(&app.data)?)?;
            }
            Phase::Starting(rx) => {
                let result = match rx.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Empty) => return Ok(false),
                    Err(_) => Err(anyhow::anyhow!("启动任务中断")),
                };
                ensure!(
                    unit.profile.bind_account_id == self.target,
                    "账号归属已发生变化"
                );
                let outcome = result.and_then(|started| {
                    let unit = &mut app.data.units[i];
                    launch::track(unit, started);
                    ensure!(launch::running(unit)?, "Codex 进程在确认后退出");
                    unit.profile.last_launched_at = Some(now());
                    Ok(())
                });
                if let Err(err) = outcome {
                    if err.is::<launch::ProcessDenied>()
                        && app.data.units[i].profile.last_pid.is_some()
                    {
                        // The new process may still own the profile. Leave the
                        // receipt in place for a fresh check on the next tick.
                        app.commit()?;
                        return Err(err);
                    }
                    app.data.units[i].stopped();
                    if let Some(desktop) = err.downcast_ref::<launch::UnconfirmedDesktop>() {
                        // The new process still owns this profile. Keep the
                        // binding and never project the previous login onto it.
                        launch::track(&mut app.data.units[i], desktop.0);
                        app.commit()?;
                        return Err(err);
                    }
                    if self.plan.is_some() {
                        return Err(err.context(
                            "原生窗口启动失败，已保留新绑定和恢复清单。重试仅启动窗口。",
                        ));
                    }
                    if self.session.as_ref().is_some_and(|s| s.interrupted) {
                        return Err(
                            err.context("续跑后窗口启动失败，已保留新绑定。重试只会启动实例。")
                        );
                    }
                    if self.previous != self.target {
                        let previous = self
                            .previous
                            .as_ref()
                            .map(|id| {
                                app.data
                                    .accounts
                                    .iter()
                                    .position(|a| &a.id == id)
                                    .context("原账号已移除，已保留新绑定")
                            })
                            .transpose()?;
                        app.db
                            .bind(&app.root, &mut app.data, i, previous, false)
                            .with_context(|| format!("{err} 无法安全还原，已保留新绑定"))?;
                        app.sync_quotas();
                        if let Some(trace) = self.trace() {
                            recovery!(trace, "rollback", "窗口重开失败，已恢复原绑定");
                        }
                        let detail = format!("{err} 已恢复原绑定。");
                        return Err(err.context(detail));
                    }
                    let detail = format!("{err} 已保留账号和实例数据。");
                    return Err(err.context(detail));
                }
                if let Some(session) = self.session.as_ref().filter(|s| !s.interrupted) {
                    app.data.units[i].last_recovery = Some(RecoveryRecord {
                        at: now(),
                        turn: session.turn,
                        result: RecoveryResult::Switched,
                    });
                }
                app.commit()?;
                if let (Some(plan), Some(live), Some(auto)) =
                    (self.plan.take(), &self.live, &self.automatic)
                {
                    if app.data.rule(i) != &auto.rule {
                        bail!("恢复设置已变化，未派发任务")
                    }
                    let run = app.batch_run(i, self.account(&app.data)?, live.clone(), auto.trace);
                    self.phase = Self::dispatch(app, run, plan);
                    return Ok(false);
                }
                return Ok(true);
            }
            Phase::Dispatch(rx, _) => {
                let result = match rx.try_recv() {
                    Err(TryRecvError::Empty) => return Ok(false),
                    Ok(Ok(result)) => result,
                    Ok(Err(_)) | Err(_) => {
                        if let Some(trace) = self.trace() {
                            let id = self
                                .live
                                .as_ref()
                                .map(|l| l.lock().unwrap().batch)
                                .unwrap_or_default();
                            recovery!(
                                trace,
                                "unknown",
                                "批次 {} · 中断，已暂停派发。请先核对原生连接和上次恢复记录",
                                id
                            );
                        }
                        app.data.units[i].recovery_check =
                            RecoveryCheck::Waiting("已暂停，请查看上次恢复");
                        batch::Summary {
                            yielded: false,
                            result: RecoveryResult::Unconfirmed,
                            turn: uuid::Uuid::nil(),
                            exhausted: false,
                        }
                    }
                };
                if result.yielded {
                    // No terminal result belongs to this observer.
                    self.phase = Phase::Verified;
                    return Ok(true);
                }
                app.data.units[i].last_recovery = Some(RecoveryRecord {
                    at: now(),
                    turn: result.turn,
                    result: result.result,
                });
                app.commit()?;
                if result.exhausted {
                    let k = self.account(&app.data)?;
                    app.enqueue(k, Job::Refresh);
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn dispatch(app: &App, run: batch::Run, plan: batch::Plan) -> Phase {
        let (tx, rx) = channel();
        app.runtime.spawn_blocking(move || {
            let _ = tx.send(run.dispatch(plan));
        });
        Phase::Dispatch(rx, batch::Progress::default())
    }
}

impl App {
    pub(super) fn continue_batch(&mut self, i: usize) -> Result<()> {
        self.check_unit(i)?;
        let unit = &self.data.units[i];
        let k = self.data.account(i).context("请先核对当前绑定")?;
        let rule = self.data.rule(i);
        let account = &self.data.accounts[k];
        let plan = batch::Plan::read(&self.root, unit)?;
        ensure!(
            plan.can_continue(unit, rule, self.batch_view.lock().unwrap().batch)
                && account.eligible(rule)
                && !self.tasks.busy(&account.id)
                && launch::running(unit)?,
            "请核对实例和备用账号，刷新额度后再继续"
        );
        let trace = Trace {
            unit: unit.number,
            ticket: 0,
        };
        let live = batch::live();
        live.lock().unwrap().active = true;
        let run = self.batch_run(i, k, live.clone(), trace);
        let phase = Operation::dispatch(self, run, plan);
        self.operations.insert(
            unit.profile.id.clone(),
            Operation {
                title: "继续多会话恢复",
                target: Some(account.id.clone()),
                release: false,
                force: false,
                binding_retries: 0,
                retry_after: None,
                previous: Some(account.id.clone()),
                restore: None,
                automatic: Some(Automatic {
                    rule: rule.clone(),
                    trace,
                }),
                session: None,
                plan: None,
                live: Some(live.clone()),
                run: true,
                requested_close: false,
                phase,
            },
        );
        self.batch_view = live;
        Ok(())
    }
    pub(super) fn batch_run(
        &self,
        i: usize,
        k: usize,
        view: batch::Live,
        trace: Trace,
    ) -> batch::Run {
        batch::Run {
            unit: self.data.units[i].clone(),
            account: self.data.accounts[k].clone(),
            root: self.root.clone(),
            rule: self.data.rule(i).clone(),
            trace,
            view,
        }
    }
    pub(super) fn retry_operation(&mut self, i: usize, force: bool) -> Result<()> {
        let unit = self.data.units.get(i).context("找不到实例")?;
        let op = self
            .operations
            .get(&unit.profile.id)
            .context("这次操作已结束")?;
        ensure!(op.failure().is_some(), "正在处理，请稍候");
        ensure!(
            !force || op.force_action().is_some(),
            "本次操作无需强制关闭"
        );
        ensure!(
            unit.profile.bind_account_id == op.previous
                || op.target.is_some() && unit.profile.bind_account_id == op.target,
            "账号绑定已变化，请回到工作台重新选择"
        );
        if let Some(trace) = op.trace() {
            recovery!(
                trace,
                "retry",
                "用户选择手动重试实例操作，不会自动重新发送提示词"
            );
        }
        diagnostic!(
            "instance.retry",
            unit = unit.number,
            force = force,
            action = op.title
        );
        if op.target.is_some() {
            let k = op.account(&self.data)?;
            self.begin_with_close(i, k, op.run, force)?;
        } else {
            self.stop_unit(i, op.release, force || op.release)?;
        }
        self.show_progress(i)
    }

    pub fn operating(&self) -> bool {
        self.ui.terminal.is_some()
            || self.operations.values().any(|op| {
                op.failure().is_none()
                    && !op
                        .batch_progress()
                        .is_some_and(|p| p.tracking() && !p.stopping)
            })
    }
    pub(super) fn reserved(&self, id: &str) -> bool {
        self.ui.terminal.as_ref().is_some_and(|t| t.account == id)
            || self.operations.values().any(|op| op.reserves(id))
    }
    // Allow normal quota checks once the new account is running the turns.
    // Keep the instance reserved for mutations and overlapping switches.
    pub(super) fn refresh_blocked(&self, id: &str) -> bool {
        self.ui.terminal.as_ref().is_some_and(|t| t.account == id)
            || self
                .operations
                .values()
                .any(|op| op.reserves(id) && op.batch_progress().is_none())
    }
    pub(super) fn check_unit(&self, i: usize) -> Result<()> {
        let u = self.data.units.get(i).context("未找到实例")?;
        ensure!(
            self.ui
                .terminal
                .as_ref()
                .is_none_or(|t| t.unit != u.profile.id),
            "请等待 CLI 启动完成"
        );
        ensure!(
            self.operations
                .get(&u.profile.id)
                .is_none_or(|op| op.failure().is_some()),
            "该实例正在操作中，可在工作台查看进度"
        );
        Ok(())
    }
    pub(super) fn begin(&mut self, i: usize, k: usize, run: bool) -> Result<()> {
        self.begin_with_close(i, k, run, false)
    }
    pub(super) fn begin_with_close(
        &mut self,
        i: usize,
        k: usize,
        run: bool,
        force: bool,
    ) -> Result<()> {
        self.begin_operation(i, k, run, force, None)
    }
    fn begin_operation(
        &mut self,
        i: usize,
        k: usize,
        run: bool,
        force: bool,
        automatic: Option<Automatic>,
    ) -> Result<()> {
        self.check_unit(i)?;
        let u = &self.data.units[i];
        let a = self.data.accounts.get(k).context("未找到账号")?;
        ensure!(
            self.data.identity_owner(k).is_none_or(|o| o == i),
            "此账号已被其他实例独占"
        );
        ensure!(a.can_verify(), "请先在账号库完成授权");
        let restore = u.restore_from.map(|id| id.to_string());
        for id in [Some(a.id.as_str()), u.bound(), restore.as_deref()]
            .into_iter()
            .flatten()
        {
            ensure!(
                !self.tasks.contains(Kind::Login, id),
                "请先完成或取消关联账号的授权"
            );
            ensure!(!self.reserved(id), "关联账号正在由其他实例使用");
        }
        // Different workspace records can still represent the same user.
        ensure!(
            !self
                .data
                .accounts
                .iter()
                .any(|other| { self.reserved(&other.id) && a.same_identity(other) }),
            "此账号正在由其他实例使用"
        );
        let title = if automatic.is_some() {
            "自动恢复会话"
        } else if u.bound() != Some(&a.id) {
            "切换实例账号"
        } else if force || u.profile.last_pid.is_some() {
            "重启 Codex 实例"
        } else {
            "启动 Codex 实例"
        };
        let ticket = self
            .tasks
            .push(a.id.clone(), Job::Verify)
            .context("此账号正在校验")?;
        if let Some(auto) = &automatic {
            recovery!(
                auto.trace,
                "candidate",
                "开始核验备用账号 · 核验任务 #{} · 5 小时 {} · 周 {}",
                ticket,
                Percent(a.remaining(false).map(|x| x.0)),
                Percent(a.remaining(true).map(|x| x.0))
            );
        }
        diagnostic!(
            "instance.begin",
            unit = u.number,
            task = ticket,
            action = title,
            launch = run,
            proxy = u.launch_proxy().is_some(),
            account_proxy = a.proxy.is_some(),
            same_node = a.proxy.is_some() && a.proxy == u.launch_proxy(),
            previous_client = u.profile.last_pid.unwrap_or_default()
        );
        self.progress.remove(&u.profile.id);
        self.ui.ended.remove(&u.profile.id);
        self.operations.insert(
            u.profile.id.clone(),
            Operation {
                target: Some(a.id.clone()),
                release: false,
                force,
                binding_retries: 0,
                retry_after: None,
                previous: u.profile.bind_account_id.clone(),
                restore,
                live: automatic.as_ref().filter(|a| a.rule.batch(u)).map(|_| {
                    let live = batch::live();
                    live.lock().unwrap().active = true;
                    live
                }),
                plan: None,
                automatic,
                session: None,
                title,
                run,
                requested_close: false,
                phase: Phase::Verifying(ticket),
            },
        );
        if self.popup == Some(Popup::Batch(i)) {
            if let Some(live) = self
                .operations
                .get(&u.profile.id)
                .and_then(|op| op.live.clone())
            {
                self.batch_view = live;
                self.sheet = 0.;
            }
        }
        // Preparing the profile can fail synchronously. Register the ticket first.
        self.pump();
        Ok(())
    }
    pub(super) fn schedule_recovery(&mut self) -> bool {
        let editing = self
            .form
            .as_ref()
            .is_some_and(|f| !matches!(f.key.0, "view" | "interval"));
        let mut changed = false;
        for i in 0..self.data.units.len() {
            let unit = &self.data.units[i];
            let RecoveryCheck::Pending { ticket, wait } = unit.recovery_check else {
                continue;
            };
            let trace = Trace {
                unit: unit.number,
                ticket,
            };
            // This scheduler runs every second. A waiting reason is only
            // recorded when it changes or a new quota decision is made.
            let defer = |app: &mut Self, reason: &'static str| {
                if wait != Some(reason) {
                    recovery!(trace, "wait", "{}", reason);
                    app.data.units[i].recovery_check = RecoveryCheck::Pending {
                        ticket,
                        wait: Some(reason),
                    };
                }
            };
            let observer = self
                .operations
                .get(&unit.profile.id)
                .filter(|op| op.batch_progress().is_some());
            if self.updater.restart
                || editing
                || observer.is_none() && self.operations.contains_key(&unit.profile.id)
            {
                defer(
                    self,
                    if self.updater.restart {
                        "等待程序更新"
                    } else if editing {
                        "等待当前编辑结束"
                    } else {
                        "实例有其他操作待处理"
                    },
                );
                continue;
            }
            // Keep the instance stable during manual selection or inspection.
            // An unrelated task list or another instance's menu can stay open.
            if matches!(self.popup, Some(Popup::Options(j) | Popup::UnitMenu(j) | Popup::Pick(j) | Popup::PickDetails(j)
                | Popup::Recover(j) | Popup::CheckSession(j) | Popup::Proxy(Target::Unit(j))) if j == i)
                || self.popup == Some(Popup::Inspector)
                    && self.inspector.unit.index(&self.data) == Some(i)
                || self.popup == Some(Popup::BatchSettings)
                || self.popup == Some(Popup::Batch(i)) && self.batch_view.lock().unwrap().batch == 0
            {
                defer(self, "正在查看或修改该实例，关闭弹窗后继续");
                continue;
            }
            let rule = self.data.rule(i);
            if unit.profile.last_pid.is_none()
                || unit.restore_from.is_some()
                || unit.process_issue.is_some()
                || !self
                    .data
                    .account(i)
                    .is_some_and(|k| rule.should_switch(&self.data.accounts[k]))
            {
                let reason = if unit.profile.last_pid.is_none() {
                    "实例已退出"
                } else if unit.restore_from.is_some() {
                    "实例等待恢复旧数据"
                } else {
                    unit.process_issue.unwrap_or("当前额度或设置不再满足条件")
                };
                recovery!(trace, "skip", "{}，取消本轮换号", reason);
                self.data.units[i].recovery_check = RecoveryCheck::Idle;
                changed = true;
                continue;
            }
            if unit
                .bound()
                .is_some_and(|id| self.tasks.busy(id) || observer.is_none() && self.reserved(id))
            {
                defer(self, "当前账号正在执行其他操作");
                continue;
            }
            let candidates = self.data.available(i);
            if rule.batch(unit) && wait.is_none() {
                let owners = self.data.identity_owners();
                let mut occupied = 0usize;
                let mut unsuitable = 0usize;
                for (k, a) in self.data.accounts.iter().enumerate() {
                    if owners(k).is_some() || self.tasks.busy(&a.id) || self.reserved(&a.id) {
                        occupied += 1
                    } else if !a.eligible(rule) {
                        unsuitable += 1
                    }
                }
                recovery!(
                    trace,
                    "candidate",
                    "按工作台推荐选择 · 已占用或繁忙 {} · 额度、有效期或状态不符 {}",
                    occupied,
                    unsuitable
                );
            }
            if rule.multi && !rule.batch(unit) {
                defer(self, "CLI 不参与多会话恢复");
                continue;
            }
            if rule.batch(unit) && !launch::connected(unit) {
                defer(self, "请从工作台重启实例以连接原生会话");
                continue;
            }
            let blocked = if rule.batch(unit) {
                match batch::Plan::read(&self.root, unit) {
                    Ok(plan) => plan.blocked(unit),
                    Err(_) => {
                        defer(self, "恢复记录无法读取，已暂停");
                        continue;
                    }
                }
            } else {
                Vec::new()
            };
            let candidate = candidates.iter().copied().find(|&k| {
                let a = &self.data.accounts[k];
                !blocked.contains(&a.id)
                    && !self.tasks.busy(&a.id)
                    && !self
                        .data
                        .accounts
                        .iter()
                        .any(|b| self.reserved(&b.id) && b.same_identity(a))
            });
            // A later reply in this refresh batch may free a better account.
            let Some(k) = candidate else {
                defer(
                    self,
                    if candidates.is_empty() {
                        "没有符合条件的备用账号，等待额度刷新"
                    } else if candidates
                        .iter()
                        .all(|&k| blocked.contains(&self.data.accounts[k].id))
                    {
                        "刚切出的账号冷却中，稍后重试"
                    } else {
                        "备用账号正在使用中，等待释放"
                    },
                );
                continue;
            };
            if let Some(live) = observer.and_then(|op| op.live.clone()) {
                let reason = {
                    let mut v = live.lock().unwrap();
                    let p = v.progress();
                    if p.waiting != 0 {
                        "等待审批或输入"
                    } else if p.paused {
                        "已暂停派发"
                    } else if !p.can_yield() {
                        "等待当前会话操作确认"
                    } else if p.running > 0 && !rule.allow_interrupt {
                        "等待运行任务结束"
                    } else {
                        v.handoff = true;
                        "保留原会话，准备再次换号"
                    }
                };
                defer(self, reason);
                continue;
            }
            let rule = rule.clone();
            self.data.units[i].recovery_check = RecoveryCheck::Idle;
            if let Err(err) =
                self.begin_operation(i, k, true, false, Some(Automatic { rule, trace }))
            {
                recovery!(
                    trace,
                    "error",
                    "无法开始换号 · {}",
                    crate::diagnostics::failure(&err)
                );
                self.data.units[i].recovery_check =
                    RecoveryCheck::Waiting("无法开始换号，请检查账号");
            }
            changed = true;
        }
        changed
    }
    pub(super) fn stop_unit(&mut self, i: usize, release: bool, force: bool) -> Result<()> {
        self.check_unit(i)?;
        let u = &self.data.units[i];
        if release {
            let account = u.bound().context("此实例已经解绑")?;
            ensure!(!self.reserved(account), "解绑失败，账号正在被其他实例使用");
            ensure!(
                !self.tasks.contains(Kind::Login, account),
                "解绑失败，请先取消该账号正在进行的授权后重试"
            );
        }
        diagnostic!(
            "instance.stop",
            unit = u.number,
            release = release,
            force = force,
            client = u.profile.last_pid.unwrap_or_default()
        );
        self.progress.remove(&u.profile.id);
        self.operations.insert(
            u.profile.id.clone(),
            Operation {
                target: None,
                release,
                force,
                binding_retries: 0,
                retry_after: None,
                previous: u.profile.bind_account_id.clone(),
                restore: None,
                automatic: None,
                live: None,
                plan: None,
                session: None,
                title: if release {
                    "解除账号绑定"
                } else {
                    "停止实例"
                },
                run: false,
                requested_close: true,
                phase: Operation::close(self, i, force, None, None),
            },
        );
        Ok(())
    }
    pub(super) fn verification(&mut self, ticket: u64, failure: Option<anyhow::Error>) {
        if let Some((id, op)) = self
            .operations
            .iter_mut()
            .find(|(_, op)| matches!(op.phase, Phase::Verifying(t) if t == ticket))
        {
            if let Some(err) = failure {
                // A candidate whose verification failed is no longer eligible.
                // Try another available identity without closing the source.
                if let Some(trace) = op.trace().filter(|_| {
                    op.account(&self.data)
                        .is_ok_and(|k| !self.data.accounts[k].active())
                }) {
                    recovery!(
                        trace,
                        "retry",
                        "备用账号核验失败 · 任务 #{} · {}",
                        ticket,
                        crate::diagnostics::failure(&err)
                    );
                    op.phase = Phase::Verified;
                    return;
                }
                let kind = FailureKind::from_error(2, &err);
                if let Some(trace) = op.trace() {
                    recovery!(
                        trace,
                        "error",
                        "备用账号核验失败，已停止换号 · 任务 #{} · {}",
                        ticket,
                        crate::diagnostics::failure(&err)
                    );
                }
                let number = self
                    .data
                    .units
                    .iter()
                    .find(|u| u.profile.id == *id)
                    .map(|u| u.number);
                diagnostic!(
                    "instance.verify_failed",
                    unit = number.unwrap_or_default(),
                    task = ticket,
                    kind = kind.label(),
                    error = crate::diagnostics::failure(&err)
                );
                op.phase = Phase::Failed(2, kind, err.to_string());
                if let Some(number) = number {
                    let status = op.status();
                    self.toast(format!("实例 {number:02} {status}，可点击查看原因并重试"));
                }
            } else {
                diagnostic!("instance.verified", task = ticket);
                op.phase = Phase::Verified;
            }
        }
    }
    pub(super) fn poll_operations(&mut self) -> bool {
        let mut changed = false;
        let mut ops = std::mem::take(&mut self.operations);
        ops.retain(|id, op| {
            if op.failure().is_some() || matches!(op.phase, Phase::Verifying(_)) {
                return true;
            }
            let Some(i) = self.data.units.iter().position(|u| u.profile.id == *id) else {
                if let Some(trace) = op.trace() {
                    recovery!(trace, "skip", "实例已移除，结束本次恢复");
                }
                self.progress.remove(id);
                return false;
            };
            let step = op.step();
            let was_resuming = op.resuming();
            if let (Phase::Dispatch(_, progress), Some(live)) = (&mut op.phase, &op.live) {
                let next = live.lock().unwrap().progress();
                if next.restored() && !progress.restored() {
                    if let Some(Automatic { trace, .. }) = &op.automatic {
                        recovery!(
                            *trace,
                            "monitor",
                            "已恢复 {} 条 · 运行 {} · 等待交互 {} · 已完成 {} · 继续监测额度",
                            next.running + next.waiting + next.done,
                            next.running,
                            next.waiting,
                            next.done
                        );
                    }
                }
                changed |= *progress != next;
                *progress = next;
            }
            let number = self.data.units[i].number;
            match op.advance(self, i) {
                Ok(true) => {
                    self.progress.remove(id);
                    if let Some(live) = &op.live {
                        let mut v = live.lock().unwrap();
                        if v.cancel && v.batch != 0 {
                            self.ui.ended.insert(id.clone(), live.clone());
                        } else {
                            self.ui.ended.remove(id);
                        }
                        v.active = false;
                        v.done = true;
                        v.countdown = 0;
                        if let RecoveryCheck::Waiting(note) = self.data.units[i].recovery_check {
                            v.note = note
                        }
                    }
                    if op.trace().is_some()
                        && op.session.is_none()
                        && !matches!(op.phase, Phase::Dispatch(..))
                    {
                        // Deferred or rejected candidates have not switched.
                        changed = true;
                        return false;
                    }
                    diagnostic!(
                        "instance.complete",
                        unit = number,
                        action = op.title,
                        client = self.data.units[i].profile.last_pid.unwrap_or_default()
                    );
                    let action = if let Some(trace) = op.trace() {
                        let result = self.data.units[i]
                            .last_recovery
                            .as_ref()
                            .map_or("已自动换号", |r| r.result.label());
                        if op.live.is_none() {
                            recovery!(trace, "reopened", "实例已重新打开 · {}", result);
                        }
                        result
                    } else if op.release {
                        "已解绑，原账号保留在账号库中"
                    } else if op.run {
                        "已启动"
                    } else if op.target.is_some() {
                        "已切换账号"
                    } else {
                        "已停止，账号绑定已保留"
                    };
                    if op.trace().is_none() && op.run && op.title == "启动 Codex 实例" {
                        self.unit_feedback(
                            i,
                            if self.data.units[i].profile.launch_mode == InstanceLaunchMode::Cli {
                                "cli"
                            } else {
                                "start"
                            },
                        );
                    }
                    self.toast(format!("实例 {number:02} {action}"));
                    changed = true;
                    return false;
                }
                Ok(false) if step != op.step() || was_resuming != op.resuming() => {
                    diagnostic!(
                        "instance.phase",
                        unit = number,
                        step = op.step(),
                        status = op.status()
                    );
                    changed = true;
                }
                Ok(false) => {}
                Err(err) if step == 4 && op.binding_retries < 2 && file_busy(&err) => {
                    op.binding_retries += 1;
                    if let Some(trace) = op.trace() {
                        recovery!(
                            trace,
                            "retry",
                            "登录文件被占用，第 {} 次重试切换绑定",
                            u32::from(op.binding_retries)
                        );
                    }
                    diagnostic!(
                        "instance.binding_retry",
                        unit = number,
                        retry = u32::from(op.binding_retries),
                        error = crate::diagnostics::failure(&err)
                    );
                    op.retry_after = Some(
                        std::time::Instant::now()
                            + std::time::Duration::from_millis(350 * u64::from(op.binding_retries)),
                    );
                    changed = true;
                }
                Err(err) => {
                    if let Some(live) = &op.live {
                        let mut v = live.lock().unwrap();
                        v.active = false;
                        v.done = true;
                        v.note = "本批已停止，请查看恢复日志";
                    }
                    let kind = FailureKind::from_error(step, &err);
                    if let Some(trace) = op.trace() {
                        let binding = if self.data.units[i].profile.bind_account_id == op.target {
                            "当前为新绑定"
                        } else if self.data.units[i].profile.bind_account_id == op.previous {
                            "当前为原绑定"
                        } else {
                            "绑定已变化"
                        };
                        recovery!(
                            trace,
                            "error",
                            "操作失败 · {} · {} · {}",
                            op.status(),
                            binding,
                            crate::diagnostics::failure(&err)
                        );
                    }
                    diagnostic!(
                        "instance.failed",
                        unit = number,
                        step = step,
                        status = op.status(),
                        kind = kind.label(),
                        error = crate::diagnostics::failure(&err)
                    );
                    let detail = if file_busy(&err) {
                        "文件仍被占用。请退出正在使用此实例的窗口或程序，然后点「重试」。"
                            .to_owned()
                    } else if kind != FailureKind::Other || step == 5 {
                        err.to_string()
                    } else {
                        format!("{err:#}")
                    };
                    op.phase = Phase::Failed(step, kind, detail);
                    self.toast(format!(
                        "实例 {number:02} {}，可点击查看原因并重试",
                        op.status()
                    ));
                    changed = true;
                }
            }
            true
        });
        self.operations = ops;
        changed
    }
}

// Windows sharing violation or lock violation. bind() rechecks its journal
// and account ownership on each attempt.
fn file_busy(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| matches!(e.raw_os_error(), Some(32 | 33)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguish_account_proxy_and_post_verification_access_errors() {
        let mut op = Operation {
            live: None,
            plan: None,
            title: "重启 Codex 实例",
            target: Some("test".into()),
            previous: Some("test".into()),
            release: false,
            force: false,
            binding_retries: 0,
            retry_after: None,
            restore: None,
            automatic: None,
            session: None,
            run: true,
            requested_close: false,
            phase: Phase::Verifying(1),
        };
        for (err, status, step) in [
            (anyhow::anyhow!("登录已失效，请重新授权"), "账号核验失败", 2),
            (
                anyhow::Error::new(crate::proxy::ConnectionFailure("代理连接超时")),
                "代理连接失败",
                2,
            ),
            (
                anyhow::Error::new(launch::ProcessDenied),
                "进程访问被拒绝",
                3,
            ),
        ] {
            op.phase = if step == 2 {
                Phase::Verifying(1)
            } else {
                Phase::Verified
            };
            assert_eq!(op.step(), step);
            let kind = FailureKind::from_error(op.step(), &err);
            op.phase = Phase::Failed(step, kind, err.to_string());
            assert_eq!(op.status(), status);
            assert_eq!(
                op.proxy_failed(),
                step == 2 && err.is::<crate::proxy::ConnectionFailure>()
            );
        }
    }
}

#[cfg(test)]
impl App {
    pub(crate) fn sample_batch(&mut self, i: usize) -> batch::Live {
        use batch::{Row, Stage::*};
        let live = batch::live();
        let mut v = live.lock().unwrap();
        v.batch = 24;
        v.dispatching = true;
        v.active = true;
        for (n, (project, title, stage)) in [
            ("web-client", "修复购物车数量更新", Running),
            ("web-client", "补充下单流程测试", Queued),
            ("order-service", "检查接口兼容性", Waiting),
            ("order-service", "核对退款逻辑", Done),
            ("daily-report", "修正日报汇总", Unknown),
        ]
        .into_iter()
        .enumerate()
        {
            let mut r = Row::default();
            r.id = uuid::Uuid::new_v4();
            r.number = n + 1;
            r.project_no = n / 2 + 1;
            r.dir = PathBuf::from(project);
            r.title = title.into();
            r.stage = stage;
            if stage == Queued {
                v.waits.insert(r.id, batch::QueueWait::SameDirectory(1));
            }
            v.rows.push(r);
        }
        let summary = super::live_controls::snapshot(&v);
        assert!(
            summary.contains("项目 03")
                && !summary.contains("修正日报")
                && !summary.contains("daily-report")
        );
        let progress = v.progress();
        drop(v);
        self.operations.insert(
            self.data.units[i].profile.id.clone(),
            Operation {
                title: "自动恢复会话",
                target: None,
                release: false,
                force: false,
                binding_retries: 0,
                retry_after: None,
                previous: None,
                restore: None,
                automatic: None,
                session: None,
                plan: None,
                live: Some(live.clone()),
                run: false,
                requested_close: false,
                phase: Phase::Dispatch(channel().1, progress),
            },
        );
        live
    }
}
