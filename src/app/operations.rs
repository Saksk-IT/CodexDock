//! A unit owns its operation until the last process check or rollback.
//! Only the UI thread changes bindings. Workers receive snapshots, never indices.
use super::*;
use std::sync::mpsc::TryRecvError;

enum Phase {
    Verifying(u64),
    Verified,
    Stopping(Receiver<Result<()>>),
    Releasing(std::time::Instant),
    Binding,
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

pub struct Operation {
    pub title: &'static str,
    pub target: Option<String>, // None for stop and release.
    pub release: bool,
    force: bool,
    binding_retries: u8,
    retry_after: Option<std::time::Instant>,
    previous: Option<String>,
    restore: Option<String>,
    pub run: bool,
    pub requested_close: bool,
    phase: Phase,
}

impl Operation {
    pub fn force_action(&self) -> Option<&'static str> {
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
            Phase::Starting(_) => 5,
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
            Phase::Stopping(_) => "正在停止实例",
            Phase::Releasing(_) => "正在解除账号绑定",
            Phase::Binding => "正在同步登录信息",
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
        self.failure().is_none() && self.accounts().any(|a| a == id)
    }
    fn close(app: &App, i: usize, force: bool) -> Phase {
        let unit = app.data.units[i].clone();
        let root = app.root.clone();
        let (tx, rx) = channel();
        app.runtime.spawn_blocking(move || {
            let _ = tx.send(launch::close_instance(&unit, &root, force));
        });
        Phase::Stopping(rx)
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
                // The worker rechecks the receipt and the actual profile on
                // each attempt. Never abort verification on an obsolete PID.
                if self.force || unit.profile.last_pid.is_some() {
                    self.requested_close = true;
                    self.phase = Self::close(app, i, self.force);
                } else {
                    self.phase = Phase::Binding;
                }
            }
            Phase::Stopping(rx) => {
                match rx.try_recv() {
                    Err(TryRecvError::Empty) => return Ok(false),
                    Err(_) => bail!("停止任务中断"),
                    Ok(result) => result?,
                }
                // close_instance already confirmed the profile was released.
                // The snapshot here can still refer to a recycled PID.
                app.data.units[i].stopped();
                app.commit()?;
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
                let route = if self.run {
                    app.data.route(unit.launch_proxy())?
                } else {
                    None
                };
                app.data.units[i].stopped();
                app.db
                    .bind(&app.root, &mut app.data, i, Some(k), self.run)?;
                app.sync_quotas();
                if !self.run {
                    return Ok(true);
                }
                let unit = app.data.units[i].clone();
                let account = app.data.accounts[k].clone();
                let root = app.root.clone();
                let (tx, rx) = channel();
                app.runtime.spawn(async move {
                    let _ = tx.send(launch::start(&unit, &account, &root, &cli, route).await);
                });
                self.phase = Phase::Starting(rx);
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
                        let detail = format!("{err} 已恢复原绑定。");
                        return Err(err.context(detail));
                    }
                    let detail = format!("{err} 已保留账号和实例数据。");
                    return Err(err.context(detail));
                }
                app.commit()?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl App {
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
        self.operations.values().any(|op| op.failure().is_none())
    }
    pub(super) fn reserved(&self, id: &str) -> bool {
        self.operations.values().any(|op| op.reserves(id))
    }
    pub(super) fn check_unit(&self, i: usize) -> Result<()> {
        let u = self.data.units.get(i).context("未找到实例")?;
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
        let title = if u.bound() != Some(&a.id) {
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
                title,
                run,
                requested_close: false,
                phase: Phase::Verifying(ticket),
            },
        );
        // Preparing the profile can fail synchronously. Register the ticket first.
        self.pump();
        Ok(())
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
                title: if release {
                    "解除账号绑定"
                } else {
                    "停止实例"
                },
                run: false,
                requested_close: true,
                phase: Operation::close(self, i, force),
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
                let kind = FailureKind::from_error(2, &err);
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
                self.progress.remove(id);
                return false;
            };
            let step = op.step();
            let number = self.data.units[i].number;
            match op.advance(self, i) {
                Ok(true) => {
                    diagnostic!(
                        "instance.complete",
                        unit = number,
                        action = op.title,
                        client = self.data.units[i].profile.last_pid.unwrap_or_default()
                    );
                    self.progress.remove(id);
                    let action = if op.release {
                        "已解绑，原账号保留在账号库中"
                    } else if op.run {
                        "已启动"
                    } else if op.target.is_some() {
                        "已切换账号"
                    } else {
                        "已停止，账号绑定已保留"
                    };
                    self.toast(format!("实例 {number:02} {action}"));
                    changed = true;
                    return false;
                }
                Ok(false) if step != op.step() => {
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
                    let kind = FailureKind::from_error(step, &err);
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
            title: "重启 Codex 实例",
            target: Some("test".into()),
            previous: Some("test".into()),
            release: false,
            force: false,
            binding_retries: 0,
            retry_after: None,
            restore: None,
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
