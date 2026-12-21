use super::*;

pub(super) fn order(rows: &[Row]) -> Vec<usize> {
    use codexdock_core::recovery::{self, TieBreak};
    recovery::order(
        rows.iter()
            .enumerate()
            .filter(|(_, row)| row.stage == Queued)
            .map(|(index, row)| (index, row.project_no)),
        TieBreak::ProjectNumber,
    )
}
pub(super) fn result(row: &Row, t: &Current) -> Stage {
    if !row.matches(t) {
        return Changed;
    }
    if row.new_turn.is_none() {
        if t.active || t.turn != Some(row.turn) {
            return Native;
        }
        if t.completed != row.completed
            || t.error != row.error
            || t.state.as_deref() != Some(if row.stopped { "interrupted" } else { "failed" })
        {
            return Changed;
        }
        return Queued;
    }
    if t.turn != row.new_turn {
        return if t.turn == Some(row.turn) {
            Submitted
        } else {
            Unknown
        };
    }
    // A delayed inProgress snapshot does not prove that the desktop has
    // accepted the send. An explicit terminal result belongs to this turn.
    use codexdock_core::recovery::{inspect, Turn};
    let in_progress = t.state.as_deref() == Some("inProgress");
    if in_progress && !t.active {
        return Submitted;
    }
    match inspect(
        in_progress,
        t.waiting,
        true,
        t.state.as_deref(),
        t.error.as_deref(),
        false,
    ) {
        Turn::Waiting => Waiting,
        Turn::Running => Running,
        Turn::Completed => Done,
        Turn::Interrupted | Turn::Cancelled => Interrupted,
        Turn::Quota => Depleted,
        Turn::Failed => Failed,
        Turn::Missing | Turn::Unknown => Unknown,
    }
}
fn occupied(snapshot: &Snapshot, rows: &[Row]) -> HashMap<Uuid, PathBuf> {
    let mut busy: HashMap<_, _> = snapshot
        .values()
        .filter(|t| t.active)
        .map(|t| (t.id, t.cwd.clone()))
        .collect();
    for r in rows.iter().filter(|r| {
        r.stage.owned() || matches!(r.stage, Sending | Unknown) && snapshot.contains_key(&r.id)
    }) {
        busy.insert(r.id, r.dir.clone());
    }
    busy
}

// Use the same occupied slots for the decision and its explanation. They
// include native tasks outside this batch and starts made in this pass.
pub(super) fn queue_wait(
    row: &Row,
    rows: &[Row],
    busy: &HashMap<Uuid, PathBuf>,
    serial_directory: bool,
    limit: usize,
) -> Option<QueueWait> {
    use codexdock_core::recovery::{blocker, Blocker};
    let mut same = busy.iter().filter(|(_, dir)| same_directory(dir, &row.dir));
    let first = if serial_directory { same.next() } else { None };
    match blocker(busy.len(), limit, first.is_some())? {
        Blocker::Limit => Some(QueueWait::Limit(limit)),
        Blocker::Directory => {
            // Only name a specific session if it is the sole blocker here.
            if same.next().is_some() {
                return Some(QueueWait::DirectoryBusy);
            }
            let (id, _) = first?;
            Some(match rows.iter().find(|r| r.id == *id) {
                Some(r) if r.stage == Waiting => QueueWait::NeedsInput(r.number),
                Some(r) if r.stage == Unknown => QueueWait::Unconfirmed(r.number),
                Some(r) => QueueWait::SameDirectory(r.number),
                None => QueueWait::DirectoryBusy,
            })
        }
    }
}

fn summarize(rows: &[Row]) -> Summary {
    let has = |s| rows.iter().any(|r| r.stage == s);
    let result = if has(Unknown) || has(Sending) {
        RecoveryResult::Unconfirmed
    } else if has(Failed) || has(Policy) || has(Depleted) || has(Missing) || has(Changed) {
        RecoveryResult::Failed
    } else if has(Interrupted) {
        RecoveryResult::Cancelled
    } else if has(Done) {
        RecoveryResult::Completed
    } else {
        RecoveryResult::Switched
    };
    Summary {
        yielded: false,
        result,
        exhausted: has(Depleted),
        turn: rows
            .iter()
            .find(|r| r.new_turn.is_some())
            .map_or(Uuid::nil(), |r| r.turn),
    }
}
impl Run {
    pub fn dispatch(&self, mut plan: Plan) -> Result<Summary> {
        ensure!(
            plan.target == self.account.id && plan.home == self.unit.profile.user_data_dir,
            "备用账号或实例目录已变化"
        );
        self.authenticated()?;
        plan.switched = true;
        for row in &mut plan.rows {
            if matches!(row.stage, Quota | StoppedForSwitch) {
                row.stage = Queued
            } else if row.stage.delivery().on_close(OnClose::Keep) == OnClose::Recheck {
                // A prior process might already have sent this request. Reconcile
                // it by ID, but never acquire cancellation rights from history.
                row.stage = Unknown;
            }
        }
        self.publish(&plan, "等待原生客户端就绪")?;
        recovery!(
            self.trace,
            "reopened",
            "批次 {} · 原窗口已重开，复核会话",
            plan.batch
        );
        let client = Client::open(&self.unit, &self.root)?;
        // Let the native client restore any in-flight work first.
        thread::sleep(Duration::from_secs(3));
        let mut ready = false;
        for _ in 0..15 {
            if self.snapshot(&client, &[]).is_ok() {
                ready = true;
                break;
            }
            thread::sleep(Duration::from_secs(1));
        }
        ensure!(ready, "连接原生会话失败，已保留恢复清单");
        let pending: Vec<_> = plan
            .rows
            .iter()
            .filter(|r| r.stage == Unknown && r.new_turn.is_some())
            .map(|r| r.id)
            .collect();
        if !pending.is_empty() {
            let states = self.snapshot(&client, &pending)?;
            for row in &mut plan.rows {
                if let Some(t) = states
                    .get(&row.id)
                    .filter(|t| t.turn == row.new_turn && !t.active)
                {
                    let stage = result(row, t);
                    if !stage.owned() {
                        row.stage = stage
                    }
                }
            }
        }
        self.run_queue(&mut plan, &client)
    }

    fn transition(&self, plan: &mut Plan, index: usize, stage: Stage) -> Result<()> {
        if plan.rows[index].stage == stage {
            return Ok(());
        }
        if plan.rows[index].stage == Queued {
            self.view.lock().unwrap().waits.remove(&plan.rows[index].id);
        }
        plan.rows[index].stage = stage;
        self.record(plan, &plan.rows[index]);
        self.publish(plan, PROGRESS_NOTE)
    }

    pub(super) fn run_queue(&self, plan: &mut Plan, client: &impl Native) -> Result<Summary> {
        let order = order(&plan.rows);
        let mut stops = HashSet::new();
        let mut sent = HashMap::<Uuid, Instant>::new();
        let mut lost = 0;
        let limit = codexdock_core::recovery::parallel(self.rule.parallel) as usize;
        {
            // Even the first item may have to wait for an existing Codex task.
            let mut view = self.view.lock().unwrap();
            view.dispatching = true;
            view.note = PROGRESS_NOTE;
        }
        for &i in &order {
            self.record(plan, &plan.rows[i])
        }
        loop {
            let ids: Vec<_> = plan
                .rows
                .iter()
                .filter(|r| {
                    r.stage.owned()
                        || r.stage == Queued
                        || r.stage == Unknown && sent.contains_key(&r.id)
                })
                .filter(|r| r.valid_for_scan(&self.unit, &self.root))
                .map(|r| r.id)
                .collect();
            let snap = match self.snapshot(client, &ids) {
                Ok(s) => {
                    lost = 0;
                    s
                }
                Err(_) if lost < 3 => {
                    lost += 1;
                    thread::sleep(Duration::from_secs(1));
                    continue;
                }
                Err(_) => {
                    for &i in &order {
                        if plan.rows[i].stage.owned() {
                            self.transition(plan, i, Unknown)?
                        }
                    }
                    bail!("原生会话连接中断，已停止派发并保留记录");
                }
            };
            for &i in &order {
                let row = &plan.rows[i];
                if !row.stage.owned() && row.stage != Queued && row.stage != Unknown {
                    continue;
                }
                let Some(t) = snap.get(&row.id) else {
                    if row.stage != Unknown {
                        self.transition(
                            plan,
                            i,
                            if row.stage == Queued {
                                Missing
                            } else {
                                Unknown
                            },
                        )?
                    }
                    continue;
                };
                if row.stage == Unknown {
                    if !t.active
                        && sent
                            .get(&row.id)
                            .is_some_and(|s| s.elapsed() >= Duration::from_secs(5))
                    {
                        sent.remove(&row.id);
                    }
                    continue;
                }
                let mut next = result(row, t);
                if next == Submitted {
                    // Allow a fresh confirmation window if an already running
                    // turn briefly goes out of sync, even on a long task.
                    if matches!(row.stage, Running | Waiting) {
                        sent.insert(row.id, Instant::now());
                    } else if sent
                        .get(&row.id)
                        .is_some_and(|s| s.elapsed() > Duration::from_secs(20))
                    {
                        next = Unknown
                    }
                }
                let stop = {
                    let v = self.view.lock().unwrap();
                    v.cancel || v.stop.contains(&row.id)
                };
                if stop && next == Queued {
                    next = Interrupted
                }
                if stop
                    && matches!(next, Running | Waiting)
                    && t.turn == row.new_turn
                    && stops.insert(row.id)
                {
                    recovery!(
                        self.trace,
                        "cancel",
                        "批次 {} · 项目 {} · 会话 {} · 请求停止本轮",
                        plan.batch,
                        row.project_no,
                        row.number
                    );
                    if !self
                        .call(client, row.act("stop", true))
                        .is_ok_and(|r| r["stopping"] == true)
                    {
                        next = Unknown
                    }
                }
                self.transition(plan, i, next)?;
            }
            let depleted = plan.rows.iter().any(|r| r.stage == Depleted);
            // Retire the old observer before the scheduler verifies another
            // switch. Never signal turn/interrupt or claim unsent turns here.
            let yielding = {
                let v = self.view.lock().unwrap();
                (v.handoff || v.settings_changed)
                    && !v.cancel
                    && !plan
                        .rows
                        .iter()
                        .any(|r| r.stage.stoppable() && v.stop.contains(&r.id))
            };
            if yielding {
                self.publish(plan, "已保留队列，正在执行的会话继续运行")?;
                recovery!(
                    self.trace,
                    "handoff",
                    "批次 {} · 保留原会话及未发送队列，未中断任务",
                    plan.batch
                );
                return Ok(Summary {
                    yielded: true,
                    ..summarize(&plan.rows)
                });
            }
            let mut busy = occupied(&snap, &plan.rows);
            for &i in &order {
                let row = &plan.rows[i];
                if row.stage != Queued {
                    continue;
                }
                let (pause, stop) = {
                    let view = self.view.lock().unwrap();
                    (
                        view.paused || view.handoff || view.settings_changed,
                        view.cancel || view.stop.contains(&row.id),
                    )
                };
                if stop || depleted {
                    self.transition(plan, i, if stop { Interrupted } else { Deferred })?;
                    continue;
                }
                if pause {
                    continue;
                }
                if let Some(reason) =
                    queue_wait(row, &plan.rows, &busy, self.rule.serial_directory, limit)
                {
                    let previous = self.view.lock().unwrap().waits.insert(row.id, reason);
                    if previous != Some(reason) {
                        recovery!(
                            self.trace,
                            "thread",
                            "批次 {} · 项目 {} · 会话 {} · 排队中 · {} · {} 秒",
                            plan.batch,
                            row.project_no,
                            row.number,
                            reason,
                            now().abs_diff(plan.started)
                        );
                    }
                    continue;
                }
                if !row.still_valid(&self.unit, &self.root) {
                    self.transition(plan, i, Changed)?;
                    continue;
                }
                self.authenticated()?;
                let key = (row.id, row.turn);
                if !plan.claims.insert(key) {
                    self.transition(plan, i, Claimed)?;
                    continue;
                }
                // This save must finish before the only permitted turn/start.
                self.transition(plan, i, Sending)?;
                let row = &plan.rows[i];
                let mut request = row.act("start", false);
                request["prompt"] = json!(self.rule.prompt);
                if self.stopped() {
                    self.transition(plan, i, Interrupted)?;
                    continue;
                }
                sent.insert(row.id, Instant::now());
                busy.insert(row.id, row.dir.clone());
                let reply = self.call(client, request).unwrap_or_default();
                let next = if reply["skip"] == true {
                    Changed
                } else if reply["policy"] == true {
                    Policy
                } else if let Some(id) = reply["started"]
                    .as_str()
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .filter(|id| *id != row.turn)
                {
                    plan.rows[i].new_turn = Some(id);
                    Submitted
                } else {
                    Unknown
                };
                self.transition(plan, i, next)?;
                if next == Unknown {
                    break;
                }
            }
            if !plan
                .rows
                .iter()
                .any(|r| r.stage.owned() || r.stage == Queued)
            {
                break;
            }
            thread::sleep(Duration::from_millis(850));
        }
        let summary = summarize(&plan.rows);
        self.publish(plan, "本批续跑已结束，请查看各会话的结果。")?;
        recovery!(
            self.trace,
            "batch",
            "批次 {} · 完成 {} · 失败 {} · 待核对 {} · 停止 {}",
            plan.batch,
            plan.rows.iter().filter(|r| r.stage == Done).count(),
            plan.rows
                .iter()
                .filter(|r| matches!(r.stage, Failed | Depleted | Policy))
                .count(),
            plan.rows.iter().filter(|r| r.stage == Unknown).count(),
            plan.rows.iter().filter(|r| r.stage == Interrupted).count()
        );
        Ok(summary)
    }
}
impl Row {
    fn valid_for_scan(&self, unit: &Unit, root: &Path) -> bool {
        self.stage != Queued || self.still_valid(unit, root)
    }
}
