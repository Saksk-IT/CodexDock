//! A unit owns its operation until the last process check or rollback.
//! Only the UI thread changes bindings. Workers receive snapshots, never indices.
use super::*;
use std::sync::mpsc::TryRecvError;

enum Phase {
    Verifying(u64),
    Verified,
    Stopping(Receiver<Result<()>>),
    Binding,
    Starting(Receiver<Result<launch::Started>>),
    Failed(usize, String),
}

pub struct Operation {
    pub title: &'static str,
    pub target: Option<String>, // None for a standalone stop.
    previous: Option<String>,
    restore: Option<String>,
    pub run: bool,
    pub requested_close: bool,
    phase: Phase,
}

impl Operation {
    pub(super) fn verifying(&self, id: &str) -> bool {
        matches!(self.phase, Phase::Verifying(_)) && self.target.as_deref() == Some(id)
    }
    pub fn step(&self) -> usize {
        match self.phase {
            Phase::Verifying(_) | Phase::Verified => 2,
            Phase::Stopping(_) => 3,
            Phase::Binding => 4,
            Phase::Starting(_) => 5,
            Phase::Failed(step, _) => step,
        }
    }
    pub fn failure(&self) -> Option<&str> {
        match &self.phase {
            Phase::Failed(_, message) => Some(message),
            _ => None,
        }
    }
    pub fn status(&self) -> &'static str {
        match self.phase {
            Phase::Verifying(_) | Phase::Verified => "正在核验账号",
            Phase::Stopping(_) => "正在停止实例",
            Phase::Binding => "正在同步登录信息",
            Phase::Starting(_) => "正在启动实例",
            Phase::Failed(..) => "操作未完成",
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
    fn close(app: &App, i: usize) -> Phase {
        let unit = app.data.units[i].clone();
        let root = app.root.clone();
        let (tx, rx) = channel();
        app.runtime.spawn_blocking(move || {
            let _ = tx.send(launch::stop(&unit, &root));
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
                if launch::running(unit)? {
                    self.requested_close = true;
                    self.phase = Self::close(app, i);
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
                ensure!(!launch::running(unit)?, "实例仍在运行，已保留绑定");
                app.data.units[i].stopped();
                app.commit()?;
                if self.target.is_none() {
                    return Ok(true);
                }
                self.phase = Phase::Binding;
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
                    unit.birth = started.birth;
                    unit.profile.last_pid = Some(started.pid);
                    ensure!(launch::running(unit)?, "Codex 进程在确认后退出");
                    unit.profile.last_launched_at = Some(now());
                    Ok(())
                });
                if let Err(err) = outcome {
                    app.data.units[i].stopped();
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
                        bail!("{err} 已恢复原绑定。")
                    }
                    bail!("{err} 已保留账号和实例数据。")
                }
                app.commit()?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl App {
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
        } else if u.profile.last_pid.is_some() {
            "重启 Codex 实例"
        } else {
            "启动 Codex 实例"
        };
        let ticket = self
            .tasks
            .push(a.id.clone(), Job::Verify)
            .context("此账号正在校验")?;
        self.progress.remove(&u.profile.id);
        self.operations.insert(
            u.profile.id.clone(),
            Operation {
                target: Some(a.id.clone()),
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
    pub(super) fn stop_unit(&mut self, i: usize) -> Result<()> {
        self.check_unit(i)?;
        let u = &self.data.units[i];
        self.progress.remove(&u.profile.id);
        self.operations.insert(
            u.profile.id.clone(),
            Operation {
                target: None,
                previous: u.profile.bind_account_id.clone(),
                restore: None,
                title: "停止实例",
                run: false,
                requested_close: true,
                phase: Operation::close(self, i),
            },
        );
        Ok(())
    }
    pub(super) fn verification(&mut self, ticket: u64, failure: Option<String>) {
        if let Some((id, op)) = self
            .operations
            .iter_mut()
            .find(|(_, op)| matches!(op.phase, Phase::Verifying(t) if t == ticket))
        {
            if let Some(message) = failure {
                op.phase = Phase::Failed(op.step(), message);
                if let Some(unit) = self.data.units.iter().find(|u| u.profile.id == *id) {
                    self.operation_failed(unit.number);
                }
            } else {
                op.phase = Phase::Verified;
            }
        }
    }
    fn operation_failed(&mut self, number: i32) {
        self.toast(format!("实例 {number:02} 操作未完成，可在工作台查看原因"));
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
                    self.progress.remove(id);
                    let action = if op.run {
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
                Ok(false) => changed |= step != op.step(),
                Err(err) => {
                    op.phase = Phase::Failed(step, err.to_string());
                    self.operation_failed(number);
                    changed = true;
                }
            }
            true
        });
        self.operations = ops;
        changed
    }
}
