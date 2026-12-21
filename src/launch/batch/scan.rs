use super::*;
use codexdock_core::recovery::{in_window, Decision, Review, Turn, SWITCH_COUNTDOWN};

// A matching string is insufficient after a junction is retargeted, or after
// a worktree has been removed and another checkout has taken its place.
fn directory_id(dir: &Path) -> Option<(u32, u64)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
    };
    let f = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(dir)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe {
        GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info).ok()?;
    }
    Some((
        info.dwVolumeSerialNumber,
        ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
    ))
}

pub(super) fn local_rows(
    unit: &Unit,
    root: &Path,
    since: i64,
    pending: &HashSet<Uuid>,
) -> Result<Vec<Row>> {
    let home = unit.home(root);
    let db = state::history(&home).context("无法打开实例历史")?;
    let mut query=db.prepare("SELECT id,cwd,rollout_path,substr(title,1,140),approval_mode,sandbox_policy,model,updated_at
        FROM threads WHERE archived=0 AND source='vscode' AND originator='Codex Desktop'
        AND (thread_source IS NULL OR thread_source='user') AND attached_thread_parent_id IS NULL
        AND agent_nickname IS NULL AND agent_role IS NULL AND model_provider='openai'
        AND (updated_at>=?1 OR ?2) ORDER BY cwd COLLATE NOCASE,updated_at DESC,id")?;
    let mut rows = query.query(rusqlite::params![since, !pending.is_empty()])?;
    let mut result = Vec::new();
    let mut projects = HashMap::new();
    while let Some(r) = rows.next()? {
        let id = Uuid::parse_str(&r.get::<_, String>(0)?)?;
        if r.get::<_, i64>(7)? < since && !pending.contains(&id) {
            continue;
        }
        let dir = PathBuf::from(r.get::<_, String>(1)?);
        let path = PathBuf::from(r.get::<_, String>(2)?);
        let title = r.get::<_, String>(3)?.replace(['\n', '\r'], " ");
        let project = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        let next = projects.len() + 1;
        let project_no = *projects
            .entry(project.to_string_lossy().to_lowercase())
            .or_insert(next);
        let mut row = Row {
            id,
            dir,
            path,
            title,
            project_no,
            number: result.len() + 1,
            approval: r.get(4)?,
            policy: r.get(5)?,
            model: r.get(6)?,
            ..Default::default()
        };
        row.directory_id = directory_id(&row.dir);
        if !row.valid_path(&home) {
            row.stage = Missing
        }
        result.push(row);
    }
    Ok(result)
}

impl Row {
    fn valid_path(&self, home: &Path) -> bool {
        self.dir.is_absolute()
            && self.dir.is_dir()
            && self.directory_id.is_some()
            && self.directory_id == directory_id(&self.dir)
            && self.path.is_file()
            && home.canonicalize().is_ok_and(|h| {
                self.path.canonicalize().is_ok_and(|p| {
                    p.starts_with(h.join("sessions"))
                        && p.file_name()
                            .and_then(|f| f.to_str())
                            .is_some_and(|f| f.ends_with(&format!("-{}.jsonl", self.id)))
                })
            })
    }
    pub(super) fn matches(&self, t: &Current) -> bool {
        t.local
            && same_directory(&self.dir, &t.cwd)
            && self.project == t.project
            && (self.model.is_none() || t.model.is_none() || self.model == t.model)
    }
    pub(super) fn still_valid(&self, unit: &Unit, root: &Path) -> bool {
        let home = unit.home(root);
        if !self.valid_path(&home) {
            return false;
        }
        let Some(db) = state::history(&home) else {
            return false;
        };
        db.query_row("SELECT cwd,rollout_path,approval_mode,sandbox_policy,model FROM threads WHERE id=? AND archived=0 AND agent_role IS NULL AND attached_thread_parent_id IS NULL AND source='vscode' AND originator='Codex Desktop' AND model_provider='openai' AND (thread_source IS NULL OR thread_source='user')",
            [self.id.to_string()],|r| Ok(same_directory(&self.dir,Path::new(&r.get::<_,String>(0)?)) &&
                same_directory(&self.path,Path::new(&r.get::<_,String>(1)?)) && self.approval==r.get::<_,String>(2)? &&
                self.policy==r.get::<_,String>(3)? && self.model==r.get::<_,Option<String>>(4)?)).unwrap_or(false)
    }
}
pub(super) fn recompute(row: &mut Row, t: &Current, since: i64, empty: bool) -> Stage {
    if !row.matches(t) {
        return Changed;
    }
    match t.turn_state(empty) {
        Turn::Waiting => Approval,
        Turn::Running => Active,
        Turn::Quota if t.turn.is_some() && in_window(t.completed, since, now()) => Quota,
        Turn::Quota | Turn::Missing => Skip,
        Turn::Failed => Error,
        Turn::Completed => Finished,
        Turn::Interrupted | Turn::Cancelled => Cancelled,
        Turn::Unknown => Unknown,
    }
}

impl Run {
    pub(super) fn inspect(
        &self,
        old: &Plan,
        client: &impl Native,
    ) -> Result<(Vec<Row>, Option<&'static str>)> {
        let since = self.unit.profile.last_launched_at.context("启动时间未知")?;
        let prior = old.pending(&self.unit);
        let carried: HashSet<_> = old
            .rows
            .iter()
            .filter(|r| {
                prior
                    && matches!(
                        r.stage,
                        Queued
                            | Deferred
                            | Depleted
                            | Quota
                            | StoppedForSwitch
                            | Running
                            | Waiting
                            | Submitted
                    )
            })
            .map(|r| r.id)
            .collect();
        let mut rows = local_rows(&self.unit, &self.root, since, &carried)?;
        let ids = rows
            .iter()
            .filter(|r| r.stage != Missing)
            .map(|r| r.id)
            .collect::<Vec<_>>();
        let snapshot = self.snapshot(client, &ids)?;
        let empty = [false, true].into_iter().any(|w| {
            self.account
                .remaining(w)
                .is_some_and(|(v, reset)| v == 0. && reset.is_none_or(|at| at > now()))
        });
        let mut hold = None;
        let mut seen = HashSet::new();
        for row in &mut rows {
            if row.stage == Missing {
                continue;
            }
            let t = &snapshot[&row.id];
            row.project = t.project.clone();
            row.turn = t.turn.unwrap_or_default();
            row.error = t.error.clone();
            row.completed = t.completed;
            let saved = old.rows.iter().find(|r| {
                r.id == row.id
                    && carried.contains(&r.id)
                    && (r.turn == row.turn
                        || matches!(r.stage, Depleted | Running | Waiting | Submitted)
                            && r.new_turn == Some(row.turn))
                    && r.project == row.project
                    && r.dir == row.dir
                    && r.directory_id == row.directory_id
            });
            row.stage = recompute(
                row,
                t,
                if saved.is_some() { old.launched } else { since },
                empty,
            );
            if row.stage == Cancelled
                && saved
                    .is_some_and(|s| s.stopped && s.turn == row.turn && s.completed == t.completed)
            {
                row.stopped = true;
                row.stage = StoppedForSwitch;
            }
            if t.active {
                seen.insert(row.id);
            }
            let review = Review {
                active: t.active,
                selected: true, // local_rows already restricts this to the verified desktop
                can_pause: self.rule.allow_interrupt,
                excluded: self
                    .rule
                    .excluded_projects
                    .iter()
                    .any(|p| same_directory(Path::new(p), &row.dir)),
                claimed: old.claimed(row.id, row.turn)
                    || self
                        .unit
                        .last_recovery
                        .as_ref()
                        .is_some_and(|r| r.turn == row.turn && !r.turn.is_nil()),
                ..Default::default()
            };
            let state = match row.stage {
                Approval => Turn::Waiting,
                Unknown | Changed => Turn::Unknown,
                Active => Turn::Running,
                Quota => Turn::Quota,
                _ => Turn::Missing,
            };
            match review.decide(state) {
                Decision::ActiveExcluded => {
                    row.stage = Excluded;
                    hold = Some("已排除的项目仍有任务运行");
                }
                Decision::ActiveClaimed => {
                    row.stage = Claimed;
                    hold = Some("已有续跑任务仍在执行");
                }
                Decision::Excluded => row.stage = Excluded,
                Decision::Claimed => row.stage = Claimed,
                Decision::Approval => hold = Some("等待原生审批或用户输入"),
                Decision::Unknown => hold = Some("会话状态不明，暂缓换号"),
                Decision::Running => hold = Some("仍有任务运行，结束后再检查"),
                Decision::Resume | Decision::Pause | Decision::Skip => {}
            }
        }
        if snapshot.values().any(|t| t.active && !seen.contains(&t.id)) {
            hold = Some("发现其他活动会话，暂缓换号")
        }
        if !rows
            .iter()
            .any(|r| matches!(r.stage, Quota | Finished | Active | StoppedForSwitch))
        {
            hold = hold.or(Some("本次启动没有可恢复的任务"))
        }
        Ok((rows, hold))
    }

    pub fn preview(&self, history: bool) {
        let Ok(mut plan) = Plan::read(&self.root, &self.unit) else {
            let mut v = self.view.lock().unwrap();
            v.note = "无法读取恢复清单，已暂停自动换号";
            v.done = true;
            return;
        };
        if history {
            let mut v = self.view.lock().unwrap();
            v.history = true;
            v.resumable = plan.switched
                && plan.pending(&self.unit)
                && plan
                    .rows
                    .iter()
                    .any(|r| matches!(r.stage, Queued | Quota | StoppedForSwitch));
            drop(v);
            let note = if plan.rows.is_empty() {
                "还没有多会话恢复记录"
            } else {
                "按上次恢复的会话显示。新一轮任务单独标注，原恢复结果可在本批日志中查看。"
            };
            let ids = plan
                .rows
                .iter()
                .filter(|r| r.stage.owned() || r.stage == Unknown && r.new_turn.is_some())
                .map(|r| r.id)
                .collect::<Vec<_>>();
            let state = if !ids.is_empty()
                && plan.target == self.account.id
                && self.authenticated().is_ok()
            {
                Client::open(&self.unit, &self.root)
                    .and_then(|client| self.snapshot(&client, &ids))
                    .ok()
            } else {
                None
            };
            for row in &mut plan.rows {
                if row.stage.owned() || row.stage == Sending || row.stage == Unknown {
                    row.stage = state
                        .as_ref()
                        .and_then(|map| map.get(&row.id))
                        .filter(|t| t.turn.is_some() && row.new_turn == t.turn)
                        .map_or(Unknown, |t| dispatch::result(row, t));
                }
            }
            plan.show(&self.view, note);
        } else {
            let snapshot = self
                .authenticated()
                .and_then(|_| Client::open(&self.unit, &self.root))
                .and_then(|client| self.inspect(&plan, &client));
            let (rows, note) = match snapshot {
                Ok((rows, hold)) => (
                    rows,
                    hold.unwrap_or("检查完成 · 只读预演，不会换号或发送消息"),
                ),
                Err(_) => (
                    local_rows(
                        &self.unit,
                        &self.root,
                        self.unit.profile.last_launched_at.unwrap_or(0),
                        &HashSet::new(),
                    )
                    .unwrap_or_default()
                    .into_iter()
                    .map(|mut r| {
                        if r.stage == Skip {
                            r.stage = Unknown
                        };
                        r
                    })
                    .collect(),
                    "无法连接原生会话，请通过工作台重启实例后检查",
                ),
            };
            plan.rows = rows;
            plan.batch = 0;
            plan.show(&self.view, note);
        }
        self.view.lock().unwrap().done = true;
    }

    pub fn open_thread(&self, id: Uuid) -> Result<()> {
        threads::open(&self.unit, &self.account, &self.root, id)
    }

    pub fn prepare(&self, target: &Account) -> Result<Result<Plan, &'static str>> {
        let Ok(client) = Client::open(&self.unit, &self.root) else {
            return Ok(Err("启用后请从工作台重启实例"));
        };
        if self.authenticated().is_err() {
            return Ok(Err("请核对当前登录身份"));
        }
        let old = Plan::read(&self.root, &self.unit)?;
        let mut used = old.blocked(&self.unit);
        if !target.eligible(&self.rule) || used.contains(&target.id) {
            return Ok(Err("备用账号已不可用，等待刷新"));
        }
        let mut switched_at = old.switched_at.clone();
        switched_at.retain(|id, _| used.contains(id));
        switched_at.insert(self.account.id.clone(), now());
        used.push(self.account.id.clone());
        let Ok((rows, hold)) = self.inspect(&old, &client) else {
            return Ok(Err("无法核对全部会话，保留原窗口"));
        };
        let mut plan = Plan {
            rows,
            batch: Uuid::new_v4().as_u128() as u64 % 900_000_000 + 100_000_000,
            source: self.account.id.clone(),
            target: target.id.clone(),
            launched: self.unit.profile.last_launched_at.unwrap_or_default(),
            started: now(),
            home: self.unit.profile.user_data_dir.clone(),
            used,
            switched_at,
            ..Default::default()
        };
        if old.pending(&self.unit) {
            plan.launched = plan.launched.min(old.launched)
        }
        recovery!(
            self.trace,
            "batch",
            "批次 {} · {} 个目录 · {} 条会话 · 上限 {} · {}",
            plan.batch,
            plan.rows
                .iter()
                .map(|r| r.project_no)
                .max()
                .unwrap_or_default(),
            plan.rows.len(),
            usize::from(codexdock_core::recovery::parallel(self.rule.parallel)),
            if self.rule.serial_directory {
                "每个目录一次只运行 1 条会话"
            } else {
                "允许同目录并行"
            }
        );
        for row in &plan.rows {
            self.record(&plan, row)
        }
        plan.show(&self.view, hold.unwrap_or("正在核对原会话"));
        if let Some(reason) = hold {
            return Ok(Err(reason));
        }
        if plan.rows.iter().any(|r| r.stage == Active) {
            recovery!(
                self.trace,
                "wait",
                "批次 {} · 允许中断，开始 {} 秒倒计时",
                plan.batch,
                u32::from(SWITCH_COUNTDOWN)
            );
            for seconds in (1..=SWITCH_COUNTDOWN).rev() {
                {
                    let mut v = self.view.lock().unwrap();
                    v.countdown = seconds;
                    v.note = "即将中断运行任务并换号";
                }
                if self.stopped() {
                    return Ok(Err("已取消本次换号"));
                }
                thread::sleep(Duration::from_secs(1));
            }
            self.view.lock().unwrap().countdown = 0;
        }
        if self.stopped() {
            return Ok(Err("已取消本次换号"));
        }
        let Ok((fresh, None)) = self.inspect(&old, &client) else {
            return Ok(Err("会话已变化，取消换号"));
        };
        if !same_set(&plan.rows, &fresh) {
            return Ok(Err("关窗前会话已变化"));
        }
        // A quota window may have reset during the countdown or native scan.
        if !self.rule.should_switch(&self.account) || !target.eligible(&self.rule) {
            return Ok(Err("额度已过期或重置，保留原窗口"));
        }
        recovery!(
            self.trace,
            "session",
            "批次 {} · 已复核原轮次和工作目录",
            plan.batch
        );
        plan.claims = old.claims;
        self.authenticated()?;
        self.publish(&plan, "已保存恢复清单")?;
        for i in 0..plan.rows.len() {
            if plan.rows[i].stage != Active {
                continue;
            }
            if self.stopped() {
                return Ok(Err("已取消本次换号"));
            }
            let row = &plan.rows[i];
            let mut req = row.act("stop", false);
            req["beforeClose"] = json!(true);
            let at = now();
            if self.call(&client, req)?["stopping"] != true {
                return Ok(Err("任务已变化，停止换号"));
            }
            let mut confirmed = None;
            for _ in 0..12 {
                thread::sleep(Duration::from_millis(250));
                let snap = self.snapshot(&client, &[row.id])?;
                let end = &snap[&row.id];
                if !end.active
                    && end.turn == Some(row.turn)
                    && end.state.as_deref() == Some("interrupted")
                    && end.completed.is_some_and(|t| (at..=now()).contains(&t))
                    && row.matches(end)
                {
                    confirmed = end.completed;
                    break;
                }
            }
            if confirmed.is_none() {
                return Ok(Err("中断结果待核对，保留窗口"));
            }
            let row = &mut plan.rows[i];
            row.stage = StoppedForSwitch;
            row.stopped = true;
            row.completed = confirmed;
            self.record(&plan, &plan.rows[i]);
            self.publish(&plan, "已核对由换号中断的轮次")?;
        }
        if self.stopped() {
            return Ok(Err("已取消本次换号"));
        }
        recovery!(
            self.trace,
            "close",
            "批次 {} · 已保存清单，正常退出原生客户端",
            plan.batch
        );
        client.close(&self.unit, &self.root, Some(&self.account))?;
        Ok(Ok(plan))
    }
}

fn same_set(a: &[Row], b: &[Row]) -> bool {
    a.len() == b.len()
        && a.iter().all(|r| {
            b.iter().any(|other| {
                other.id == r.id
                    && other.turn == r.turn
                    && other.stage == r.stage
                    && other.dir == r.dir
                    && other.directory_id == r.directory_id
                    && other.project == r.project
                    && other.approval == r.approval
                    && other.policy == r.policy
                    && other.model == r.model
            })
        })
}
