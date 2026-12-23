use crate::{
    auth::Login,
    codex::{self, Job, Update},
    diagnostics::recovery::{self, Percent, Trace},
    forms::{file_dialog, Form},
    launch,
    model::*,
    paint::*,
    proxy::{Route, Target},
    store::Store,
    tasks::{Kind, KindLabel, Task, Tasks},
    transfer,
    upstream::{InstanceLaunchMode, PELICAN},
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc::{channel, Receiver, Sender},
};
use windows::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::SetFocus};
mod batches;
pub(crate) mod composer;
pub(crate) mod inspector;
pub(crate) mod live_controls;
mod operations;
mod panels;
pub(crate) mod unit_editor;
pub(crate) mod workbench;
pub use operations::Operation;
pub(crate) use panels::Authorization;
use panels::Panel;
mod proxies;
#[cfg(test)]
mod qa;
mod results;
pub(crate) mod rules;
mod task_dialogs;
pub use proxies::ProxyPanel;
pub use results::TestHistory;

#[derive(Default)]
pub struct LibraryFilter {
    pub group: usize,
    pub group_name: String,
    pub low_quality: Option<bool>,
    pub tag: String,
    pub query: String,
}

impl LibraryFilter {
    pub fn matches_query(&self, m: &Model, k: usize) -> bool {
        if self.query.trim().is_empty() {
            return true;
        }
        let a = &m.accounts[k];
        let c = &a.contact;
        let owner = m
            .identity_owner(k)
            .map_or("", |i| m.units[i].profile.name.as_str());
        let content = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            c.email,
            c.alias,
            c.note,
            c.group,
            c.plan,
            c.tags.join("\n"),
            a.workspace_name.as_deref().unwrap_or_default(),
            owner
        );
        codexdock_core::workbench::matches(0, false, false, &content, &self.query)
    }
    pub fn matches_tag(&self, a: &Account) -> bool {
        codexdock_core::catalog::matches_labels(
            &a.contact.group,
            &a.contact.tags,
            &self.group_name,
            &self.tag,
        )
    }
    pub fn matches_quality(&self, a: &Account) -> bool {
        codexdock_core::catalog::matches_quality(a.low_quality(), self.low_quality)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ResetOrder {
    #[default]
    Original,
    Shortest,
    Longest,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Popup {
    Inspector,
    DesktopUpdates,
    BatchSettings,
    Batch(usize),
    Options(usize),
    UnitMenu(usize),
    NewTask,
    TaskMenu,
    SessionScan,
    Dialogue,
    QuotaUpdated(usize),
    Outlet(Option<uuid::Uuid>),
    LibraryFilters,
    RuleEditor,
    TaskKinds,
    SessionUnits(usize),
    UsageFilter,
    AccountUsage(usize, usize),
    Proxy(Target),
    Recover(usize),
    CheckSession(usize),
    RecoveryLog,
    Pick(usize),
    PickDetails(usize),
    More(usize),
    AccountTools(usize),
    Tasks(Kind),
    TestHistory,
    TestResults(usize),
}
type Response = (u64, Option<PathBuf>, Result<Update>);
pub struct App {
    pub hwnd: HWND,
    pub root: PathBuf,
    db: Store,
    pub data: Model,
    pub canvas: Canvas,
    pub page: usize,
    pub ui: workbench::Workbench,
    pub scroll: f32,
    pub end: f32,
    pub popup: Option<Popup>,
    pub picked: Option<usize>,
    pub old_profiles: Vec<(uuid::Uuid, String)>,
    pub session_preview: Option<launch::SessionPreview>,
    pub session_check: Option<Receiver<Option<launch::SessionPreview>>>,
    pub recovery_log: Vec<recovery::Entry>,
    pub batch_view: launch::batch::Live,
    progress_watch: crate::taskbar::ProgressWatch,
    pub batch_rule: Rule,
    pub log_details: bool,
    pub log_run: Option<recovery::RunKey>,
    pub log_filter: Option<(i32, String)>,
    pub inspector: inspector::Inspector,
    pub proxy_ui: ProxyPanel,
    pub sheet: f32,
    pub sheet_end: f32,
    pub form: Option<Form>,
    pub notice: String,
    pub notice_end: i64,
    pub selected: HashSet<usize>,
    pub filter: LibraryFilter,
    pub reset_order: ResetOrder,
    pub week: bool,
    pub custom_test: bool,
    pub test_batches: Vec<TestBatch>,
    pub test_history: Option<TestHistory>,
    pub previews: crate::preview::Previews,
    pub operations: HashMap<String, Operation>,
    progress: HashMap<String, Panel>,
    pub(crate) authorizations: HashMap<String, Authorization>,
    callbacks: crate::auth::Callbacks,
    pub tested: HashSet<String>,
    pub cards_view: bool,
    pub library_details: bool,
    pub tasks: Tasks,
    rx: Receiver<Response>,
    tx: Sender<Response>,
    cli: Option<PathBuf>,
    pub(crate) runtime: tokio::runtime::Runtime,
    pub last_tick: i64,
    last_pool_sync: i64,
    last_running_sync: i64,
    pub scope: Option<usize>,
    pub tray: crate::tray::Tray,
    pub quotas: crate::taskbar::QuotaBar,
    pub updater: crate::update::Updater,
    pub desktop: crate::desktop::Versions,
}
impl Drop for App {
    fn drop(&mut self) {
        // The runtime waits for blocking observers on shutdown. Detach them
        // before dropping it, leaving desktop tasks and helpers independent.
        for op in self
            .operations
            .values()
            .filter(|op| op.batch_progress().is_some())
        {
            if let Some(live) = &op.live {
                live.lock().unwrap_or_else(|e| e.into_inner()).handoff = true;
            }
        }
    }
}

impl App {
    pub fn open(hwnd: HWND, canvas: Canvas, root: PathBuf) -> Result<Self> {
        let db = Store::open(&root)?;
        crate::auth::clear_abandoned(&root);
        let data = db.read()?;
        let (tx, rx) = channel();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let started = now();
        let mut a = Self {
            hwnd,
            ui: workbench::Workbench::load(&root),
            root,
            tested: db.tested_accounts()?,
            db,
            data,
            canvas,
            page: 0,
            scroll: 0.,
            end: 0.,
            picked: None,
            old_profiles: Vec::new(),
            session_preview: None,
            session_check: None,
            recovery_log: Vec::new(),
            batch_view: launch::batch::live(),
            progress_watch: Default::default(),
            batch_rule: Rule::default(),
            log_filter: None,
            log_run: None,
            log_details: false,
            inspector: Default::default(),
            proxy_ui: ProxyPanel::default(),
            sheet: 0.,
            sheet_end: 0.,
            popup: None,
            form: None,
            notice: String::new(),
            notice_end: 0,
            selected: HashSet::new(),
            filter: LibraryFilter::default(),
            reset_order: ResetOrder::Original,
            week: false,
            custom_test: true,
            test_batches: Vec::new(),
            test_history: None,
            previews: Default::default(),
            operations: HashMap::new(),
            progress: HashMap::new(),
            authorizations: HashMap::new(),
            callbacks: Default::default(),
            cards_view: false,
            library_details: false,
            tasks: Tasks::default(),
            rx,
            tx,
            cli: None,
            runtime,
            last_tick: 0,
            last_pool_sync: started,
            last_running_sync: started,
            scope: None,
            tray: crate::tray::Tray::new(hwnd),
            quotas: crate::taskbar::QuotaBar::default(),
            updater: crate::update::Updater::default(),
            desktop: Default::default(),
        };
        a.proxy_ui.tab = 2;
        if !cfg!(test) && !a.root.join("tour-complete").is_file() {
            a.show_tour(0)?;
        }
        a.check_processes();
        for unit in &a.data.units {
            if unit
                .last_recovery
                .as_ref()
                .is_some_and(|r| r.result == RecoveryResult::Unconfirmed)
            {
                recovery!(
                    Trace {
                        unit: unit.number,
                        ticket: 0
                    },
                    "unknown",
                    "上一次续跑结果未确认，保留记录，避免重发"
                );
            }
        }
        a.sync_quotas();
        Ok(a)
    }
    pub fn sync_quotas(&mut self) {
        let entries = self.data.running_quotas();
        // Switch surfaces together. The manager icon is independent of both.
        if self.data.taskbar_quota {
            self.tray.sync(&[]);
            self.update_session_monitor();
            self.quotas.sync(entries);
        } else {
            self.quotas = Default::default();
            self.tray.sync(&entries);
        }
    }
    fn update_session_monitor(&mut self) {
        let ops = &self.operations;
        let failed = self
            .quotas
            .watch(&self.data, &self.root, &self.runtime, |id| {
                ops.get(id)
                    .is_some_and(|op| op.failure().is_none() && op.batch_progress().is_none())
            });
        if failed {
            unsafe { crate::show_window(self.hwnd) };
            self.toast("未能跳转，会话、账号或实例连接已变化，请重新查看任务栏");
        }
    }
    pub fn toast(&mut self, s: impl ToString) {
        self.notice = s.to_string();
        self.notice_end = now() + 5
    }
    fn toggle_low_quality(&mut self, k: usize) -> Result<bool> {
        let a = &mut self.data.accounts[k];
        let marked = !a.low_quality();
        let mut contact = a.contact.clone();
        use codexdock_core::account::LOW_QUALITY_TAG;
        if marked {
            contact.tags.push(LOW_QUALITY_TAG.into());
        } else {
            contact.tags.retain(|s| s != LOW_QUALITY_TAG);
        }
        a.edit_contact(contact);
        self.commit()?;
        Ok(marked)
    }
    fn commit(&mut self) -> Result<()> {
        if let Err(err) = self.db.save(&self.data) {
            self.data = self.db.read()?;
            return Err(err);
        }
        self.sync_quotas();
        Ok(())
    }
    fn check_processes(&mut self) {
        let mut changed = false;
        for u in &mut self.data.units {
            if self
                .operations
                .get(&u.profile.id)
                .is_some_and(|op| op.failure().is_none())
            {
                continue;
            }
            match launch::reconcile(u, &self.root) {
                Ok(updated) => {
                    changed |= updated;
                    u.process_issue = None;
                    if u.profile.last_pid.is_some() {
                        launch::reconnect(u, &self.root);
                        u.background = launch::background(u);
                    }
                }
                Err(err) => {
                    let issue = if err.is::<launch::ProcessDenied>() {
                        "进程访问被拒绝"
                    } else {
                        "进程归属待确认"
                    };
                    if u.process_issue != Some(issue) {
                        diagnostic!(
                            "instance.check_failed",
                            unit = u.number,
                            client = u.profile.last_pid.unwrap_or_default(),
                            error = crate::diagnostics::failure(&err)
                        );
                        u.process_issue = Some(issue);
                    }
                }
            }
        }
        if changed {
            if let Err(e) = self.commit() {
                self.toast(e)
            }
        }
    }
    fn refresh_process(&mut self, i: usize) -> Result<()> {
        self.check_unit(i)?;
        if launch::reconcile(&mut self.data.units[i], &self.root)? {
            self.commit()?;
        }
        self.data.units[i].process_issue = None;
        Ok(())
    }
    pub(crate) fn focus_unit(&mut self, i: usize) -> Result<()> {
        self.refresh_process(i)?;
        let unit = &self.data.units[i];
        ensure!(
            unit.profile.last_pid.is_some(),
            "原进程已退出，已更新状态。请点击「启动实例」。"
        );
        launch::focus(unit)
    }
    fn enqueue(&mut self, k: usize, job: Job) {
        let id = if matches!(job, Job::Local) {
            String::new()
        } else {
            self.data.accounts[k].id.clone()
        };
        if job.kind() == Kind::Refresh && self.refresh_blocked(&id) {
            return;
        }
        self.tasks.push(id, job);
        self.pump()
    }
    fn queue_single_refresh(&mut self, k: usize) -> Result<u64> {
        let acct = self.data.accounts.get(k).context("账号已变更，请刷新")?;
        ensure!(acct.access != Access::Pending, "此账号尚未授权");
        ensure!(!self.refresh_blocked(&acct.id), "实例操作中，请稍后刷新");
        let ticket = self
            .tasks
            .push(acct.id.clone(), Job::Refresh)
            .context("此账号已有待完成任务")?;
        self.ui.quota_result = Some((ticket, self.page, self.scope));
        Ok(ticket)
    }
    fn pump(&mut self) {
        while let Some(task) = self.tasks.start() {
            let Task {
                id, job, ticket, ..
            } = task;
            let a = if matches!(job, Job::Local) {
                Account::default()
            } else if let Some(k) = self.data.accounts.iter().position(|a| a.id == id) {
                // Settings or the binding can change while an automatic job is queued.
                if let Job::AutoRefresh(group) = job {
                    if self.refresh_blocked(&id)
                        || self.data.auto_refresh_group(&self.data.accounts[k]) != Some(group)
                    {
                        self.tasks.finish(ticket);
                        continue;
                    }
                }
                if !matches!(job, Job::Login) {
                    let prepared =
                        transfer::prepare_profile(&mut self.data.accounts[k], &self.root)
                            .and_then(|changed| if changed { self.commit() } else { Ok(()) });
                    if let Err(e) = prepared {
                        self.tasks.finish(ticket);
                        self.job_error(ticket, job.kind(), &id, e);
                        continue;
                    }
                }
                self.data.accounts[k].clone()
            } else {
                self.tasks.finish(ticket);
                self.job_error(
                    ticket,
                    job.kind(),
                    &id,
                    anyhow::anyhow!("找不到任务对应的账号"),
                );
                continue;
            };
            let route = match self.task_route(&a, &job) {
                Ok(route) => route,
                Err(e) if job.kind() == Kind::Refresh => {
                    // A missing route must also advance the retry deadline.
                    self.response((ticket, None, Err(e)));
                    continue;
                }
                Err(e) => {
                    self.tasks.finish(ticket);
                    self.job_error(ticket, job.kind(), &id, e);
                    continue;
                }
            };
            let source = if route.is_none() {
                "default"
            } else if a.proxy.is_some() {
                "account"
            } else {
                "instance"
            };
            diagnostic!(
                "task.start",
                ticket = ticket,
                kind = job.kind().title(),
                route = source
            );
            let login = if matches!(job, Job::Login) {
                self.authorizations
                    .get_mut(&id)
                    .and_then(|a| a.login.take_worker())
            } else {
                None
            };
            let tx = self.tx.clone();
            let root = self.root.clone();
            let cli = self.cli.clone();
            let worker = self
                .runtime
                .spawn(crate::diagnostics::TASK.scope(ticket, async move {
                    let exe = cli
                        .filter(|p| p.is_file())
                        .map(Ok)
                        .unwrap_or_else(codex::cli);
                    match exe {
                        Ok(exe) => {
                            let r = codex::run(&exe, &root, a, &job, login, route).await;
                            (ticket, Some(exe), r)
                        }
                        Err(e) => (ticket, None, Err(e)),
                    }
                }));
            self.runtime.spawn(async move {
                let response = worker
                    .await
                    .unwrap_or_else(|_| (ticket, None, Err(anyhow::anyhow!("任务已中断，请重试"))));
                let _ = tx.send(response);
            });
        }
    }
    fn task_route(&self, a: &Account, job: &Job) -> Result<Option<Route>> {
        if matches!(job, Job::Local) {
            return Ok(None);
        }
        // On a switch the destination is known before the binding transaction.
        if matches!(job, Job::Verify) {
            let (id, _) = self
                .operations
                .iter()
                .find(|(_, op)| op.verifying(&a.id))
                .context("未找到验证任务的目标实例")?;
            let target = self
                .data
                .units
                .iter()
                .find(|unit| unit.profile.id == *id)
                .context("目标实例已移除")?;
            return self.data.route(a.proxy.or_else(|| target.launch_proxy()));
        }
        let unit = self
            .data
            .units
            .iter()
            .find(|unit| unit.bound() == Some(&a.id));
        self.data.route(a.effective_proxy(unit))
    }
    fn recovery_settings(&self, scope: Option<usize>, action: &'static str) {
        let trace = Trace {
            unit: scope.map_or(0, |i| self.data.units[i].number),
            ticket: 0,
        };
        let rule = self.data.scoped_rule(scope);
        recovery!(
            trace,
            "config",
            "{} · {} · 5 小时阈值 {}% · 周阈值 {}%",
            action,
            rule.mode(),
            rule.hourly,
            rule.weekly
        );
    }

    fn check_recovery_quota(&mut self, i: usize, k: usize, ticket: u64, manual: bool) {
        let rule = self.data.rule(i);
        let account = &self.data.accounts[k];
        let unit = &self.data.units[i];
        let low = rule.should_switch(account);
        let running = unit.profile.last_pid.is_some();
        if rule.multi && !rule.batch(unit) {
            self.data.units[i].recovery_check = RecoveryCheck::Idle;
            return;
        }
        if rule.auto_resume {
            let trace = Trace {
                unit: unit.number,
                ticket,
            };
            let source = if manual { "手动" } else { "定时" };
            let hourly = Percent(account.remaining(false).map(|w| w.0));
            let weekly = Percent(account.remaining(true).map(|w| w.0));
            if low && running {
                let now = now() as f64;
                let hit = |w| account.limits().hit(rule.thresholds(), w, Some(now));
                let cause = match (hit(false), hit(true)) {
                    (true, true) => "两项均达到阈值",
                    (true, false) => "5 小时额度达到阈值",
                    _ => "周额度达到阈值",
                };
                recovery!(
                    trace,
                    "trigger",
                    "{}刷新成功 · {} · 5 小时剩余 {}（阈值 {}%） · 周剩余 {}（阈值 {}%）",
                    source,
                    cause,
                    hourly,
                    rule.hourly,
                    weekly,
                    rule.weekly
                );
            } else {
                let reason = if !running {
                    "实例未运行"
                } else if rule.prompt.trim().is_empty() {
                    "未设置提示词"
                } else if rule.hit(account) {
                    "额度记录已过期或窗口已重置"
                } else if account.limit(false).is_none() && account.limit(true).is_none() {
                    "未获取到额度"
                } else {
                    "未达到阈值"
                };
                recovery!(
                    trace,
                    "check",
                    "{}刷新 · 5 小时剩余 {} · 周剩余 {} · {}",
                    source,
                    hourly,
                    weekly,
                    reason
                );
            }
        }
        self.data.units[i].recovery_check = if low && running {
            RecoveryCheck::pending(ticket)
        } else {
            RecoveryCheck::Idle
        };
    }

    fn recovery_trace(&self, id: &str, ticket: u64) -> Option<Trace> {
        let i = self
            .data
            .units
            .iter()
            .position(|unit| unit.bound() == Some(id))?;
        self.data.rule(i).auto_resume.then_some(Trace {
            unit: self.data.units[i].number,
            ticket,
        })
    }

    fn disarm_recovery(&mut self, id: &str) {
        for unit in &mut self.data.units {
            if unit.bound() == Some(id) {
                unit.recovery_check = RecoveryCheck::Idle;
            }
        }
    }
    fn recovery_refresh_error(&mut self, id: &str, ticket: u64, err: &anyhow::Error) {
        self.disarm_recovery(id);
        if let Some(trace) = self.recovery_trace(id, ticket) {
            recovery!(
                trace,
                "error",
                "额度刷新失败，未触发换号 · {}",
                crate::diagnostics::failure(err)
            );
        }
    }

    fn response(&mut self, (ticket, exe, reply): Response) {
        let Some(task) = self.tasks.finish(ticket) else {
            return; // Cancelled or already delivered.
        };
        if exe.is_some() {
            self.cli = exe;
        }
        let kind = task.job.kind();
        if let Err(err) = &reply {
            diagnostic!(
                "task.error",
                ticket = ticket,
                kind = kind.title(),
                error = crate::diagnostics::failure(err)
            );
        } else {
            diagnostic!("task.response", ticket = ticket, kind = kind.title());
        }
        let id = task.id.clone();
        let result = self.apply_result(task, reply);
        if self.ui.quota_result.is_some_and(|(n, _, _)| n == ticket) {
            self.ui.quota_result = None;
        }
        if matches!(kind, Kind::Wake | Kind::Test) {
            if self.page == workbench::TASKS {
                self.load_records();
            }
        } else {
            let who = self
                .data
                .accounts
                .iter()
                .find(|a| a.id == id)
                .map(|a| a.contact.email.clone())
                .unwrap_or_else(|| "本机".into());
            let message = if result.is_ok() {
                format!("{}已完成", kind.title())
            } else {
                format!("{}未完成，请核对账号状态", kind.title())
            };
            self.ui.completed.insert(
                0,
                workbench::Record {
                    stamp: now(),
                    title: kind.title().into(),
                    who,
                    state: if result.is_ok() {
                        "已完成"
                    } else {
                        "失败"
                    },
                    message,
                },
            );
            self.ui.completed.truncate(100);
        }
        if result.is_ok() && kind == Kind::Refresh {
            self.count_manual(ticket, true);
        }
        if let Err(e) = result {
            self.job_error(ticket, kind, &id, e);
        } else if kind == Kind::Login {
            self.authorizations.remove(&id);
        }
    }
    fn apply_result(&mut self, task: Task, reply: Result<Update>) -> Result<()> {
        let Task {
            id, job, ticket, ..
        } = task;
        if matches!(job, Job::Local) {
            let u = reply?;
            let n = self.data.import(vec![u.account.contact])?.len();
            self.commit()?;
            self.toast(if n == 0 {
                "本机账号已在账号库中"
            } else {
                &u.note
            });
            return Ok(());
        }
        let Some(k) = self.data.accounts.iter().position(|a| a.id == id) else {
            ensure!(
                !matches!(job.kind(), Kind::Test | Kind::Verify),
                "找不到任务对应的账号"
            );
            return Ok(());
        };
        // A file may have arrived while a previous refresh was in flight.
        // A reply about the old profile must not promote the replacement.
        if !matches!(job, Job::Login) && transfer::awaiting_handoff(&self.data.accounts[k])? {
            ensure!(
                job.kind() == Kind::Refresh,
                "账号登录资料已经更新，请重新操作"
            );
            self.disarm_recovery(&id);
            if let Some(trace) = self.recovery_trace(&id, ticket) {
                recovery!(trace, "skip", "登录资料已更新，忽略之前的额度结果");
            }
            return Ok(());
        }
        match reply {
            Ok(mut update) => {
                ensure!(update.account.id == id, "任务与账号不匹配");
                if self.data.accounts.iter().any(|other| {
                    other.id != id
                        && other.uid.is_some()
                        && other.uid == update.account.uid
                        && other.workspace == update.account.workspace
                }) {
                    if !matches!(job, Job::Login) {
                        self.data.accounts[k].access = Access::Reauthorize;
                        self.data.accounts[k].retry = None;
                        self.commit()?;
                    }
                    bail!("该身份已存在，不能重复绑定")
                }
                let a = &mut self.data.accounts[k];
                if matches!(job, Job::Login) {
                    ensure!(
                        a.directory() == update.account.directory(),
                        "登录目录已经变更，请重新授权"
                    );
                    let bytes = update.login_file.take().context("未收到已核对的登录资料")?;
                    transfer::install_login(a, &self.root, &bytes)?;
                }
                let plan = update.account.contact.plan;
                update.account.portable = a.portable.clone();
                update.account.proxy = a.proxy;
                update.account.contact = a.contact.clone();
                update.account.low_quality_at = a.low_quality_at;
                update.account.contact.plan = plan;
                *a = update.account;
                if let (Kind::Wake, Some((label, out))) = (job.kind(), &update.reply) {
                    self.db.record(&id, label, out)?;
                }
                self.commit()?;
                // Arm only on an accepted fresh quota read, never from a saved
                // low balance at startup, a failed refresh or an old alert.
                if job.kind() == Kind::Refresh {
                    if let Some(i) = self.data.owner(k) {
                        self.check_recovery_quota(i, k, ticket, matches!(job, Job::Refresh));
                    }
                }
                if matches!(job, Job::Refresh)
                    && self.ui.quota_result == Some((ticket, self.page, self.scope))
                    && (self.page == 1
                        || (self.page == workbench::DETAIL
                            && self.scope.is_some_and(|i| self.data.account(i) == Some(k))))
                    && self.popup.is_none()
                    && self.form.is_none()
                    && self.ui.tour.is_none()
                {
                    self.popup = Some(Popup::QuotaUpdated(k));
                    self.sheet = 0.;
                    self.notice.clear();
                    return Ok(());
                }
                if matches!(job, Job::Login) {
                    self.tasks.push(id, Job::Refresh);
                }
                if job.kind() == Kind::Test {
                    let (_, out) = update.reply.context("没有收到回复")?;
                    self.finish_test(ticket, Ok(out));
                } else if matches!(job, Job::Verify) {
                    self.verification(ticket, None)
                } else if !matches!(job, Job::AutoRefresh(_))
                    && self.tasks.list(job.kind()).next().is_none()
                {
                    if self.page == workbench::DETAIL && job.kind() == Kind::Refresh {
                        self.toast(format!(
                            "{} · {}",
                            self.data.accounts[k].contact.email, update.note
                        ));
                    } else {
                        self.toast(update.note)
                    }
                }
            }
            // A local deadline says nothing about login or account health.
            // job_error still records this result against the test ticket.
            Err(err) if job.kind() == Kind::Test && err.is::<codex::ReplyTimeout>() => {
                return Err(err);
            }
            Err(err) => {
                let msg = err.to_string();
                let a = &mut self.data.accounts[k];
                if !matches!(job, Job::Login)
                    && (msg.contains("尚未登录")
                        || msg.contains("已失效")
                        || msg.contains("不匹配"))
                {
                    a.access = if a.access == Access::Pending {
                        Access::Pending
                    } else {
                        Access::Reauthorize
                    };
                    a.retry = None;
                } else if a.can_verify() && matches!(job.kind(), Kind::Refresh | Kind::Verify) {
                    a.refresh_failed(now());
                }
                a.issue = msg.clone();
                if matches!(job, Job::Redeem(_)) {
                    a.cards = None;
                    a.card_until = None;
                }
                if let Job::Message {
                    label, test: None, ..
                } = &job
                {
                    self.db.record(&id, label, &format!("未完成 · {msg}"))?;
                }
                self.commit()?;
                if matches!(job, Job::AutoRefresh(_)) {
                    self.recovery_refresh_error(&id, ticket, &err);
                    return Ok(());
                }
                return Err(err);
            }
        }
        Ok(())
    }
    pub fn idle(&self) -> bool {
        self.tasks.idle() && !self.operating() && !self.proxy_ui.busy()
    }
    fn job_error(&mut self, ticket: u64, kind: Kind, id: &str, err: anyhow::Error) {
        if kind == Kind::Refresh {
            self.recovery_refresh_error(id, ticket, &err);
            self.count_manual(ticket, false);
        }
        let message = err.to_string();
        diagnostic!(
            "task.failed",
            ticket = ticket,
            kind = kind.title(),
            error = crate::diagnostics::failure(&err)
        );
        match kind {
            Kind::Test => self.finish_test(ticket, Err(message)),
            Kind::Verify => self.verification(ticket, Some(err)),
            Kind::Login => {
                if let Some(a) = self.authorizations.get_mut(id) {
                    if let Some(window) = &mut a.window {
                        window.form.error.clear();
                        window.form.clear_input();
                        a.login.failed(message);
                    } else {
                        let number = a.login.number;
                        self.authorizations.remove(id);
                        self.toast(format!("授权 {number:02} 未完成 · {message}"));
                    }
                }
            }
            _ => self.toast(format!("{} · {message}", kind.title())),
        }
    }
    fn schedule_refresh(&mut self, t: i64) -> bool {
        let running = self.data.running_interval();
        if self.data.refresh <= 0 && running <= 0 {
            return false;
        }
        use codexdock_core::scheduling::advance;
        let pool_due = advance(&mut self.last_pool_sync, self.data.refresh, t);
        let running_due = advance(&mut self.last_running_sync, running, t);
        let mut queued = false;
        let mut countdown = false;
        for a in &self.data.accounts {
            if !pool_due && !running_due && a.access != Access::Offline {
                continue;
            }
            let Some(group) = self.data.auto_refresh_group(a) else {
                continue;
            };
            countdown |= a.access == Access::Offline;
            let periodic = match group {
                RefreshGroup::Pool => pool_due,
                RefreshGroup::Running => running_due,
            };
            if a.refresh_due(periodic, t) && !self.refresh_blocked(&a.id) && !self.tasks.busy(&a.id)
            {
                self.tasks.push(a.id.clone(), Job::AutoRefresh(group));
                queued = true;
            }
        }
        if queued {
            self.pump();
        }
        queued || (countdown && matches!(self.page, 0 | 1))
    }
    pub fn tick(&mut self) -> bool {
        let t = now();
        let mut changed = self.poll_proxy();
        changed |= self.ui.poll();
        changed |= self.poll_terminal();
        if let Some(check) = &self.session_check {
            match check.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                result => {
                    self.session_preview = result.ok().flatten();
                    self.session_check = None;
                    changed = true;
                }
            }
        }
        if self.previews.failed() {
            self.preview_unavailable();
            changed = true;
        }
        changed |= self.poll_version();
        let mut hidden_error = None;
        for a in self
            .authorizations
            .values_mut()
            .filter(|a| a.login.failure.is_empty())
        {
            match a.login.poll() {
                Ok(progress) => changed |= progress,
                Err(e) => {
                    if let Some(window) = &mut a.window {
                        window.form.error = e.to_string();
                    } else {
                        hidden_error = Some(format!("授权 {:02} · {e}", a.login.number));
                    }
                    changed = true;
                }
            }
        }
        if let Some(message) = hidden_error {
            self.toast(message);
        }
        while let Ok(message) = self.rx.try_recv() {
            self.response(message);
            self.pump();
            changed = true;
        }
        if self.popup == Some(Popup::Tasks(Kind::Login))
            && self.tasks.list(Kind::Login).next().is_none()
        {
            self.popup = None;
            self.sheet = 0.;
            changed = true;
        }
        changed |= self.poll_operations();
        if self.data.monitor_sessions() {
            self.update_session_monitor();
        }
        changed |= self.update_batch_activity();
        let second = self.last_tick != t;
        if second {
            self.last_tick = t;
            changed |= self
                .desktop
                .tick(&self.data, !cfg!(test) && self.data.check_desktop_updates());
            if matches!(self.popup, Some(Popup::Batch(_))) {
                changed = true;
            }
            if self.form.is_none() && self.popup.is_none() {
                for (i, unit) in self.data.units.iter().enumerate() {
                    if let Some(live) = self
                        .operations
                        .get(&unit.profile.id)
                        .and_then(|op| op.live.as_ref())
                    {
                        let mut v = live.lock().unwrap();
                        if v.countdown > 0 && !v.shown {
                            v.shown = true;
                            self.batch_view = live.clone();
                            self.popup = Some(Popup::Batch(i));
                            self.sheet = 0.;
                            changed = true;
                            break;
                        }
                    }
                }
            }
            if t % 3 == 0 {
                self.check_processes();
            }
            if self.notice_end > 0 && t >= self.notice_end {
                self.notice.clear();
                self.notice_end = 0;
                changed = true
            }
            changed |= self.schedule_refresh(t);
            changed |= self.schedule_recovery();
            if t % 3 == 0 {
                changed = true
            }
        }
        if changed || second {
            for auth in self
                .authorizations
                .values()
                .filter_map(|a| a.window.as_ref())
            {
                auth.panel.invalidate();
            }
        }
        if changed {
            for panel in self.progress.values() {
                panel.invalidate();
            }
        }
        self.show_test_results() || changed
    }
    pub fn visible_accounts(&self) -> Vec<usize> {
        self.visible_accounts_on(self.page)
    }
    pub(crate) fn visible_accounts_on(&self, page: usize) -> Vec<usize> {
        use codexdock_core::catalog::{Row, Scope};
        let owner = self.data.identity_owners();
        let scope = match (page, self.filter.group) {
            (3, _) => Scope::Free,
            (4, _) => Scope::All,
            (_, 1) => Scope::Bound,
            (_, 2) => Scope::Free,
            (_, 3) => Scope::Pending,
            (_, 5) => Scope::Expiring,
            _ => Scope::All,
        };
        self.data
            .accounts
            .iter()
            .enumerate()
            .filter(|(k, a)| {
                page != 1
                    || (self.filter.matches_tag(a)
                        && self.filter.matches_quality(a)
                        && self.filter.matches_query(&self.data, *k))
            })
            .filter(|(k, a)| {
                // A workspace can be unbound but share an identity with a bound one.
                let bound = match scope {
                    Scope::Bound => self.data.owner(*k).is_some(),
                    Scope::Free => owner(*k).is_some(),
                    _ => false,
                };
                (page != 4 || a.active())
                    && scope.matches(Row {
                        bound,
                        ready: a.active(),
                        pending: !a.active(),
                        expiring: scope == Scope::Expiring && a.expiring(),
                        ..Row::default()
                    })
            })
            .map(|(k, _)| k)
            .collect()
    }
    pub fn go(&mut self, page: usize) {
        self.navigate(page, false);
    }
    fn navigate(&mut self, page: usize, retain_scan: bool) {
        self.page = page;
        self.ui.quota_result = None;
        self.ui.refresh_batch = None;
        self.ui.rules_open = false;
        self.ui.recovery_checked = false;
        self.ui.session_tab = 0;
        self.ui.session_unit = None;
        self.ui.session_query.clear();
        if !retain_scan {
            self.ui.reset_sessions();
            if page == workbench::SESSIONS {
                self.scope = None;
                self.read_sessions();
            }
        } else {
            self.ui.marked.clear();
        }
        if page == workbench::TASKS {
            self.load_records();
            if self.ui.expanded_test.is_none() {
                self.ui.expanded_test = self
                    .ui
                    .tests
                    .first()
                    .filter(|b| b.total > 1)
                    .and_then(|s| self.db.load_test(s).ok());
            }
        }
        self.scroll = 0.;
        self.filter = LibraryFilter::default();
        self.reset_order = ResetOrder::Original;
        self.selected.clear();
        self.scope = None;
    }
    fn selectable(&self) -> Vec<usize> {
        self.visible_accounts()
            .into_iter()
            .filter(|&k| self.page != 3 || self.data.accounts[k].can_wake())
            .collect()
    }
    fn batch(&self) -> Vec<usize> {
        self.selectable()
            .into_iter()
            .filter(|k| self.selected.is_empty() || self.selected.contains(k))
            .collect()
    }
    fn form(
        &mut self,
        key: Action,
        title: &str,
        info: &str,
        ok: &str,
        fields: &[(&str, String)],
    ) -> Result<()> {
        self.popup = None;
        let mut form = Form::new(self.hwnd, &self.canvas, key, title, info, ok, fields)?;
        if key.0 == "interval" {
            form.auto_update = self.data.updates.automatic;
            form.install_on_exit = self.data.updates.install_on_exit;
            form.taskbar_quota = self.data.taskbar_quota;
            form.taskbar_sessions = self.data.monitor_sessions();
            form.auto_verify = self.data.auto_verify;
        }
        self.form = Some(form);
        Ok(())
    }
    fn check_removal(&self) -> Result<()> {
        ensure!(
            !self.selected.iter().any(|&k| {
                let id = &self.data.accounts[k].id;
                self.data.owner(k).is_none() && (self.tasks.busy(id) || self.reserved(id))
            }),
            "所选账号中有任务正在执行，请先取消勾选对应账号"
        );
        Ok(())
    }
    pub fn menu_key(&mut self, vk: usize) -> bool {
        if self.form.is_some() || self.popup.is_none() || self.canvas.menu_actions.is_empty() {
            return false;
        }
        let c = &mut self.canvas;
        let actions = &c.menu_actions;
        let count = actions.len();
        let selected = c
            .menu_focus
            .and_then(|key| actions.iter().position(|a| *a == key));
        let next = match vk {
            38 => selected.map_or(count - 1, |n| (n + count - 1) % count),
            40 => selected.map_or(0, |n| (n + 1) % count),
            36 => 0,
            35 => count - 1,
            13 => {
                if let Some(n) = selected {
                    let action = actions[n];
                    self.act(action);
                }
                return true;
            }
            _ => return false,
        };
        c.menu_focus = Some(actions[next]);
        true
    }
    pub fn dismiss(&mut self) {
        self.canvas.menu_focus = None;
        self.canvas.menu_actions.clear();
        // A nested details or search form returns to the underlying popup.
        if self.form.take().is_none()
            || !matches!(
                self.popup,
                Some(
                    Popup::Inspector
                        | Popup::TestResults(_)
                        | Popup::Proxy(_)
                        | Popup::RuleEditor
                        | Popup::NewTask
                )
            )
        {
            self.sheet = 0.;
            match self.popup.take() {
                Some(Popup::Proxy(Target::NewAccount)) => {
                    self.form = self.proxy_ui.mail.take();
                    if let Some(f) = &mut self.form {
                        f.layout(&self.canvas);
                    }
                }
                Some(Popup::TestResults(i)) => {
                    self.previews = Default::default();
                    // An open comparison can include pending tickets. Keep them
                    // attached to their original accounts until completion.
                    if !self.test_batches[i].summary().active() {
                        self.test_batches.remove(i);
                        if self.page == workbench::TASKS {
                            self.load_records();
                        }
                    }
                    if let Some(history) = &self.test_history {
                        self.popup = Some(Popup::TestHistory);
                        self.sheet = history.offset;
                        self.notice.clear();
                    }
                }
                Some(Popup::Inspector) => self.inspector = Default::default(),
                Some(Popup::NewTask) => self.ui.composer = None,
                Some(Popup::Dialogue) => self.ui.dialogue = None,
                Some(Popup::RuleEditor) => self.ui.rule_edit = None,
                Some(Popup::LibraryFilters) => self.ui.library_filters = None,
                Some(Popup::TestHistory) => self.test_history = None,
                Some(Popup::RecoveryLog) => {
                    self.recovery_log.clear();
                    self.log_filter = None;
                    self.log_run = None;
                    self.log_details = false;
                }
                Some(Popup::Batch(_)) => self.batch_view = launch::batch::live(),
                Some(Popup::CheckSession(_)) => {
                    self.session_check = None;
                    self.session_preview = None;
                }
                _ => {}
            }
        }
        unsafe {
            let _ = SetFocus(self.hwnd);
        }
    }
    pub fn scroll_by(&mut self, d: f32) {
        if self.form.is_some() || (self.ui.tour.is_some() && self.popup.is_none()) {
            return;
        }
        if self.popup.is_some() {
            self.sheet = (self.sheet + d).clamp(0., self.sheet_end)
        } else {
            self.scroll = (self.scroll + d).clamp(0., self.end)
        }
    }
    fn import_accounts(&mut self, rows: Vec<transfer::Incoming>) -> Result<(usize, usize)> {
        transfer::import_checked(&mut self.data, rows, &self.root, |id| {
            self.operations.values().any(|op| op.reserves(id))
                || self.tasks.contains(Kind::Login, id)
        })
    }
    /// Same direct-file path as Cockpit Tools: import first, no quota or login job.
    pub(crate) fn import_files(&mut self, paths: &[PathBuf]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut rows = Vec::new();
        let mut failed = Vec::new();
        for path in paths {
            match transfer::read_file(path) {
                Ok(batch) => rows.extend(batch),
                Err(err) if paths.len() == 1 => return Err(err),
                Err(err) => {
                    let file = path.file_name().unwrap_or_default().to_string_lossy();
                    failed.push(format!("{file}    {err}"));
                }
            }
        }
        let total = rows.len();
        let mut summary = "未导入账号".to_owned();
        if total != 0 {
            let (added, updated) = self.import_accounts(rows)?;
            self.commit()?;
            self.dismiss();
            self.go(1);
            summary = format!(
                "新增 {added} 个，更新 {updated} 个，重复 {} 条",
                total - added - updated
            );
        }
        if failed.is_empty() {
            self.toast(format!("已导入 {total} 条，{summary}"));
        } else {
            self.form(
                ("view", 0),
                "JSON 导入结果",
                &format!("{summary}。以下 {} 个文件未导入。", failed.len()),
                "关闭",
                &[("*文件名与原因", failed.join("\r\n"))],
            )?;
        }
        Ok(())
    }
    pub fn act(&mut self, a: Action) {
        self.canvas.menu_focus = None;
        self.canvas.menu_actions.clear();
        self.notice.clear();
        if let Err(e) = self.handle(a) {
            diagnostic!(
                "ui.failed",
                action = a.0,
                error = crate::diagnostics::failure(&e)
            );
            if let Some(f) = &mut self.form {
                f.error = match f.key.0 {
                    "restart" | "forceRestart" => format!("重启失败，{e}"),
                    "stop" => format!("停止失败，{e}"),
                    "assign" => format!("切号失败，{e}"),
                    _ => e.to_string(),
                }
            } else {
                self.toast(e)
            }
        }
    }
    fn handle(&mut self, (key, k): Action) -> Result<()> {
        if key == "back" {
            if self.popup == Some(Popup::Inspector) && self.form.is_none() && self.inspector.back()
            {
                self.sheet = 0.;
                return Ok(());
            }
            self.dismiss();
            return Ok(());
        }
        if key == "desktopUpdates" {
            self.desktop.rescan();
            self.popup = Some(Popup::DesktopUpdates);
            self.sheet = 0.;
            self.sheet_end = 0.;
            return Ok(());
        }
        if self.popup == Some(Popup::DesktopUpdates) {
            return match key {
                "checkDesktop" => self.desktop.check(),
                "desktopAuto" => {
                    self.data.desktop_checks = Some(!self.data.check_desktop_updates());
                    self.commit()
                }
                "desktopStore" => {
                    crate::desktop::open_store(self.hwnd)?;
                    self.desktop.rescan();
                    Ok(())
                }
                _ => Ok(()),
            };
        }
        if key == "includePrivate" {
            if let Some(f) = self.form.as_mut().filter(|f| f.key.0 == "backup") {
                f.key.1 ^= 1;
            }
            return Ok(());
        }
        if matches!(key, "testMode" | "testEffort") {
            if let Some(f) = &mut self.form {
                if key == "testMode" {
                    f.switch_test_prompt(k)?;
                } else {
                    f.select_effort(k);
                }
            }
            return Ok(());
        }
        if matches!(
            key,
            "autoUpdate"
                | "installOnExit"
                | "taskbarQuota"
                | "taskbarSessions"
                | "retryFailed"
                | "verifyImported"
        ) {
            // The page edits directly. The existing modal retains its draft until Save.
            let direct =
                self.form.is_none() && self.page == workbench::SETTINGS && self.popup.is_none();
            let (quota, sessions, verify, auto, on_exit) = if direct {
                let model = &mut self.data;
                (
                    &mut model.taskbar_quota,
                    &mut model.taskbar_sessions,
                    &mut model.auto_verify,
                    &mut model.updates.automatic,
                    &mut model.updates.install_on_exit,
                )
            } else if let Some(f) = self.form.as_mut().filter(|f| f.key.0 == "interval") {
                (
                    &mut f.taskbar_quota,
                    &mut f.taskbar_sessions,
                    &mut f.auto_verify,
                    &mut f.auto_update,
                    &mut f.install_on_exit,
                )
            } else {
                return Ok(());
            };
            match key {
                "taskbarQuota" => {
                    *quota = !*quota;
                    if !*quota {
                        *sessions = false;
                    }
                }
                "taskbarSessions" => {
                    *sessions = !*sessions;
                    if *sessions {
                        *quota = true;
                    }
                }
                "retryFailed" => verify.retry_failed = !verify.retry_failed,
                "verifyImported" => verify.verify_imported = !verify.verify_imported,
                "installOnExit" => *on_exit = !*on_exit,
                _ => *auto = !*auto,
            }
            if direct {
                self.commit()?;
                if key == "autoUpdate" {
                    self.updater.reset();
                }
            }
            return Ok(());
        }
        if key == "exportLog" && self.popup.is_none() && self.form.is_none() {
            self.prompt(
                "导出诊断日志",
                "将导出操作时间、匿名编号、任务类型、批次、耗时和错误分类。",
                "排除账号名称、凭据、目录和会话正文。",
                "export",
                "选择位置",
                ("writeLog", 0),
            );
            return Ok(());
        }
        if key == "writeLog" || key == "exportLog" {
            crate::forms::export_log(self.hwnd, &self.root);
            return Ok(());
        }
        if matches!(key, "releaseNotes" | "openManual") {
            use crate::update::ProjectPage;
            let page = if key == "openManual" {
                ProjectPage::Manual
            } else {
                ProjectPage::Releases
            };
            return crate::update::open_project_page(self.hwnd, page);
        }
        if key == "aboutCheck"
            && self.page == workbench::SETTINGS
            && self.ui.settings_tab == 3
            && self.form.is_none()
            && self.popup.is_none()
        {
            return self.updater.begin(true);
        }
        if key == "checkUpdate" {
            let form = self
                .form
                .as_ref()
                .filter(|f| f.key.0 == "interval")
                .context("请先打开设置")?;
            self.submit(form.key, form.values()?)?;
            self.updater.begin(true)?;
            self.form.as_mut().unwrap().error.clear();
            return Ok(());
        }
        if key == "restartUpdate" {
            if self.updater.restart {
                return Ok(());
            }
            ensure!(self.idle(), "请等待当前任务完成");
            ensure!(self.updater.ready(), "请先检查更新");
            ensure!(self.popup.is_none(), "请先关闭当前弹窗");
            if let Some(form) = &self.form {
                ensure!(form.key.0 == "interval", "请先关闭当前窗口");
                self.submit(form.key, form.values()?)?;
                ensure!(self.updater.ready(), "设置已更改，请重新检查更新");
            }
            unsafe {
                use windows::Win32::{
                    Foundation::{LPARAM, WPARAM},
                    UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE},
                };
                PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0))?;
            }
            self.updater.restart = true;
            return Ok(());
        }
        if key == "pending" {
            if let Some(f) = &self.form {
                let values = f.values()?;
                self.submit(("savePending", 0), values)?;
                self.dismiss();
            }
            return Ok(());
        }
        if key == "submit" {
            if let Some(f) = &self.form {
                if f.key.0 == "view" {
                    self.dismiss();
                    return Ok(());
                }
                let vals = f.values()?;
                let a = f.key;
                if a.0 == "credit" {
                    let email = self.data.accounts[a.1].contact.email.clone();
                    self.form(
                        ("redeem", a.1),
                        "确认使用 1 张重置卡？",
                        &format!("将为 {email} 消耗 1 张可用重置卡。提交后无法撤销。"),
                        "确认使用",
                        &[],
                    )?;
                    return Ok(());
                }
                self.submit(a, vals)?;
                self.form = None;
                if a.0 != "mail" {
                    unsafe {
                        let _ = SetFocus(self.hwnd);
                    }
                }
            }
            return Ok(());
        }
        if self.popup == Some(Popup::Inspector) {
            return self.inspect_action(key, k);
        }
        if let Some(Popup::Outlet(id)) = self.popup {
            if key == "retryProbe" {
                return self.probe_outlet(id);
            }
            return Ok(());
        }
        if self.popup == Some(Popup::Dialogue) {
            if key == "openOriginal" {
                let (j, i) = self
                    .ui
                    .dialogue_row(&self.data)
                    .context("实例或绑定已变化，请刷新会话")?;
                self.dismiss();
                if self.data.units[i].profile.last_pid.is_some() {
                    return self.workbench_action("viewThread", j);
                }
                return self.handle(("run", i));
            }
            return Ok(());
        }
        if self.popup == Some(Popup::NewTask) {
            return self.compose_action(key, k);
        }
        if self.popup == Some(Popup::RuleEditor) {
            return self.edit_rule_dialog(key, k);
        }
        if self.popup == Some(Popup::LibraryFilters) {
            return self.edit_filters(key, k);
        }
        if self.popup == Some(Popup::BatchSettings) {
            return self.batch_settings(key, k);
        }
        if let Some(Popup::Batch(i)) = self.popup {
            return self.batch_action(i, key, k);
        }
        if let Some(Popup::Proxy(i)) = self.popup {
            return self.proxy_action(i, key, k);
        }
        if let Some(Popup::TestResults(i)) = self.popup {
            return self.result_action(i, key, k);
        }
        if self.popup == Some(Popup::TestHistory) {
            return if key == "reopenTest" {
                self.reopen_test(k)
            } else {
                Ok(())
            };
        }
        if let ("pickDetails", Some(Popup::Pick(i))) = (key, self.popup) {
            self.sheet = 0.;
            self.popup = Some(Popup::PickDetails(i));
            return Ok(());
        }
        if key == "candidate" {
            self.picked = Some(k);
            return Ok(());
        }
        if let ("chooseRestore", Some(Popup::Recover(i))) = (key, self.popup) {
            let (_, label) = self.old_profiles.get(k).context("未找到旧目录")?;
            let info = format!(
                "{label}。下次启动时使用这套配置和会话，保留绑定账号和现有目录。两套会话不会合并。"
            );
            self.picked = Some(k);
            return self.form(
                ("queueRestore", i),
                "找回旧实例数据",
                &info,
                "下次启动时恢复",
                &[],
            );
        }
        if key == "pickRefresh" {
            for id in 0..self.data.accounts.len() {
                if self.data.accounts[id].can_verify() {
                    self.enqueue(id, Job::Refresh)
                }
            }
            return Ok(());
        }
        self.popup = None;
        self.sheet = 0.;
        match key {
            "createUnit"|"unitSheet"|"editClient"|"editFolder"|"showRate"|"archiveUnit"=>return self.unit_panel(key,k),
            "profileSheet"|"addSheet"|"editBatch"|"authSheet"|"authFull"|"importSheet"|"exportSheet"=>return self.open_inspector(key,k),
            "applyManual" => return self.restore_sessions(true),
            "monitorInfo"=>self.prompt("任务栏会话监控","通过实例的本机连接读取会话状态。","仅显示运行中和等待交互的会话，不自动处理审批。","guard","监控设置",("interval",0)),
            "importNodes"=>self.prompt("导入代理节点","从可信的 YAML 文件中读取节点，保留已有的节点和绑定。","跳过重名或不支持的节点。原文件可能含私密参数，请妥善保存。","upload","选择文件",("proxyFile",0)),
            "nav" => self.go(k),
            "checkCli" => {
                let path = codex::cli()?;
                self.form(("view", 0), "命令行工具", "已找到 Codex CLI。", "关闭",
                    &[("*可执行文件", path.display().to_string())])?;
            }
            "settingsTab" if k < 4 => {
                self.ui.settings_tab = k;
                self.scroll = 0.;
            }
            "recordSettings"=>{self.go(workbench::SETTINGS);self.ui.settings_tab=2;}
            "accountTest" | "accountWake" => {
                let page = if key=="accountTest" {4} else {3};
                let a = self.data.accounts.get(k).context("账号已变化")?;
                if page == 4 {
                    ensure!(a.active(),"请先验证账号");
                } else {
                    ensure!(a.can_wake() && self.data.identity_owner(k).is_none(),"请先核对账号绑定和可用额度");
                }
                self.go(page);
                self.selected.insert(k);
            }
            "taskMenu" => self.popup = Some(Popup::TaskMenu),
            "clearArchive"|"applyClear"|"queuedWake"|"queuedTest"|"failedRefresh"=>return self.task_dialog(key,k),
            "scanSessions" if self.ui.recovery_checked && !self.ui.loading && self.scope.is_none() && self.page == 2 => self.navigate(workbench::SESSIONS,true),
            "newTask" if self.page==workbench::TASKS => {
                self.ui.composer=Some(composer::TaskDraft::new()?);
                self.popup=Some(Popup::NewTask);
            }
            "taskKinds"=>self.popup=Some(Popup::TaskKinds),
            "sessionUnits"=>self.popup=Some(Popup::SessionUnits(k)),
            "taskKind"|"sessionUnit"=>return self.workbench_action(key,k),
            "rail"|"railStart"|"overviewList"|"overviewFilter"|"searchUnits"|"clearSearch"|"clearTaskFilters"|"taskFilter"|"searchTasks"|
            "closeToTray"|"sessionTab"|"sessionPrivacy"|"sessionSort"|"sessionSearch"|"clearSession"|"markSession"|"markSessions"|"confirmSessions"|"foldUnit"|
            "detail"|"detailTab"|"detailRecent"|"detailProxy"|"unitMenu"|"readSessions"|"dialogue"|"viewThread"|"record"|
            "expandTask"|"batchChild"|"batchRecord"|"finishedRecord"|"unitFolders"|"unitClient"|"unitCli"|"tour" =>return self.workbench_action(key,k),
            "showAuth" => {
                let ids = self.tasks.list(Kind::Login).map(|(id, _)| id).collect::<Vec<_>>();
                match ids.as_slice() {
                    [id] => self.start_login(self.login_index(id)?, false)?,
                    [] => (),
                    _ => self.popup = Some(Popup::Tasks(Kind::Login)),
                }
            }
            "resumeAuth" => {
                if self.data.accounts.get(k).is_some_and(|a| self.tasks.contains(Kind::Login, &a.id)) {
                    self.start_login(k, false)?;
                }
            }
            "progress" => self.show_progress(k)?,
            "livePause"|"liveStop"|"liveLog"|"liveExport"=>return self.open_batch_control(key,k,0),
            "liveCheck"=>return self.open_batch_control(key,k%100,k/100),
            "recoveryLog" | "unfilterLog" | "logMode" | "logRun" => {
                match key {
                    "unfilterLog" => {
                        self.log_filter = None;
                        self.log_run = None;
                        self.log_details = false;
                    }
                    "logMode" => {
                        self.log_details = !self.log_details;
                        self.log_run = None;
                    }
                    "logRun" => {
                        self.log_run = Some(self.recovery_log.get(k).context("日志已更新")?.key());
                    }
                    _ => {}
                }
                self.load_logs()?;
            }
            "batchLast"=>self.show_batch(k,true)?,
            "checkSession" => {
                if self.data.rule(k).batch(&self.data.units[k]){return self.show_batch(k,false)}
                self.check_unit(k)?;
                let unit = self.data.units[k].clone();
                let root = self.root.clone();
                let (tx, rx) = channel();
                self.session_check = Some(rx);
                self.session_preview = None;
                self.popup = Some(Popup::CheckSession(k));
                self.runtime.spawn_blocking(move || {
                    let _ = tx.send(launch::Session::preview(&unit, &root));
                });
            }
            "tasks" => {
                self.popup = self
                    .tasks
                    .counts()
                    .find(|(kind, _, _)| *kind as usize == k)
                    .map(|(kind, _, _)| Popup::Tasks(kind));
            }
            "unitTools"=>{ self.check_unit(k)?; self.popup=Some(Popup::Options(k)); }
            "options" => {
                if self.check_unit(k).is_err() {
                    self.show_progress(k)?;
                } else {
                    self.popup = Some(Popup::UnitMenu(k));
                }
            }
            "proxy" => self.open_proxy(Target::Unit(k)),
            "accountProxy" => self.open_proxy(Target::Account(k)),
            "mailProxy" => {
                let form = self.form.take().context("请先填写邮箱")?;
                form.hide_inputs();
                self.proxy_ui.mail = Some(form);
                self.open_proxy(Target::NewAccount);
            }
            "unitProbe" | "currentProbe" => return self.probe_unit(key, k),
            "proxyInspect" => {
                self.proxy_manager("proxyTab", 0)?;
                self.toast("请选择要检测的节点。检测时会通过该节点访问 api.ipify.org。");
            }
            "proxyFile" | "proxyTab" | "proxyDelete" | "proxyPath" | "proxyTest" | "proxyDownload" | "proxyInstall" | "proxySearch" | "proxyResetSearch" => return self.proxy_manager(key, k),
            "recover" => {
                self.old_profiles = launch::old_profiles(&self.root, &self.data)?;
                ensure!(!self.old_profiles.is_empty(), "未找到尚未使用的旧实例数据");
                self.popup = Some(Popup::Recover(k));
            }
            "cancelRestore" => {
                self.check_unit(k)?;
                self.data.units[k].restore_from = None;
                self.commit()?;
                self.toast("已取消恢复，现有目录保持不变");
            }
            "more" => self.popup = Some(Popup::More(k)),
            "add" => self.handle(("mail", 0))?,
            "files" => self.form(
                ("files", 0),
                "添加账号",
                if self.data.refresh > 0 && self.data.auto_verify.verify_imported {
                    "选择文件后直接导入。带登录信息的账号将在下次刷新账号池时自动验证。"
                } else {
                    "选择文件后直接导入。手动刷新或切换实例时验证登录状态。"
                },
                "导入",
                &[],
            )?,
            "pick" => {
                self.check_unit(k)?;
                self.picked = None;
                self.popup = Some(Popup::Pick(k))
            }
            "choose" => {
                let i = k / 100000;
                let id = k % 100000;
                let a = &self.data.accounts[id];
                let info = format!(
                    "仅更改实例 {:02}。新账号为 {}。{}{}",
                    self.data.units[i].number,
                    self.data.account_label(id),
                    if self.data.units[i].profile.last_pid.is_some() {
                        "保留本机项目与会话。请先保存，重启时会结束托盘进程。"
                    } else {
                        "保留本机项目与会话，绑定后可启动。"
                    },
                    if a.low_quality() {
                        "此账号已标记降智。"
                    } else {
                        ""
                    }
                );
                self.form(("assign", k), "确认切换账号", &info, "确认切换", &[])?;
            }
            "run" => {
                if let Some(id) = self.data.account(k) {
                    self.refresh_process(k)?;
                    let unit = &self.data.units[k];
                    if launch::running(unit)? || launch::profile_busy(&unit.home(&self.root))? {
                        diagnostic!("instance.running_conflict", unit = unit.number);
                        return self.form(
                            ("forceRestart", k),
                            &format!("实例 {:02} 仍在运行，要重新启动吗？", unit.number),
                            "检测到这个实例的窗口或后台进程。请先保存工作，确认后将尝试正常退出，必要时强制关闭，再重新启动。未保存的内容可能丢失。",
                            "强制关闭并重启",
                            &[],
                        );
                    }
                    self.begin(k, id, true)?
                } else {
                    self.picked = None;
                    self.popup = Some(Popup::Pick(k))
                }
            }
            "forceRestart" => self.form(
                ("forceRestart", k),
                &format!("强制关闭并重启实例 {:02}？", self.data.units[k].number),
                "请先保存工作。将核验账号，关闭这个实例的窗口和后台进程，然后按当前设置重新启动。强制关闭可能丢失未保存的内容。",
                "关闭并重启",
                &[],
            )?,
            "restart" => self.form(
                ("restart", k),
                "重启 Codex 实例",
                if self.data.units[k].restore_from.is_some() {
                    "这次重启将接回已选的旧项目和会话，保留当前账号。现在的目录仍保留。请先保存工作。"
                } else {
                    "请先保存工作。核验账号后将原地重启该实例。若退到托盘，将结束该实例的后台进程。"
                },
                "确认重启",
                &[],
            )?,
            "focus" => { self.focus_unit(k)?;self.unit_feedback(k,"focus"); }
            "stop" => self.form(
                ("stop", k),
                "停止当前实例",
                "请先保存工作。将关闭该实例并保留账号绑定。若退到托盘，将结束该实例的后台进程。",
                "停止实例",
                &[],
            )?,
            "release" => self.form(
                ("release", k),
                &format!("解除实例 {:02} 的账号绑定？", self.data.units[k].number),
                "将自动关闭此实例并解绑，保留账号、项目和会话。若窗口无法正常退出，将强制关闭，未保存的内容可能丢失。请先保存工作。",
                "关闭并解绑",
                &[],
            )?,
            "removeUnit" => self.form(
                ("removeUnit", k),
                "删除实例",
                "仅删除已停止的实例配置，保留账号和项目文件。",
                "删除实例",
                &[],
            )?,
            "new" | "editUnit" => {
                let u = if key == "new" {
                    None
                } else {
                    self.data.units.get(k)
                };
                self.form((key,k),if u.is_none(){"新建实例"}else{"编辑实例"},"每个实例保留自己的配置、项目和会话。项目目录留空时使用独立工作区。","保存实例",&[
                    ("实例名称",u.map(|u|u.profile.name.clone()).unwrap_or_default()),
                    ("项目目录（可选，填写完整路径）",u.and_then(|u|u.profile.working_dir.clone()).unwrap_or_default()),
                    ("启动方式（App 桌面版 / CLI 命令行）",if u.is_some_and(|u|u.profile.launch_mode==InstanceLaunchMode::Cli){"CLI"}else{"App"}.into())
                ])?;
            }
            "select" => {
                if !self.selected.remove(&k) {
                    self.selected.insert(k);
                }
            }
            "all" => {
                let ids = self.selectable();
                if ids.iter().all(|j| self.selected.contains(j)) {
                    self.selected.clear()
                } else {
                    self.selected = ids.into_iter().collect()
                }
            }
            "libraryFilters" if self.page == 1 => {
                self.ui.library_filters=Some(workbench::FilterDraft::new(&self.data,&self.filter,self.reset_order));
                self.popup=Some(Popup::LibraryFilters);
            }
            "filter" | "quality" | "clearFilters" => {
                match key {
                    "filter" => self.filter.group = k,
                    "quality" => self.filter.low_quality = match k {
                        1 => Some(true),
                        2 => Some(false),
                        _ => None,
                    },
                    _ => self.filter = LibraryFilter::default(),
                }
                self.selected.clear();
                self.scroll = 0.
            }
            "resetOrder" => {
                self.reset_order = match k {
                    1 => ResetOrder::Shortest,
                    2 => ResetOrder::Longest,
                    _ => ResetOrder::Original,
                };
                self.scroll = 0.
            }
            "searchAccounts" => self.form((key,0),"搜索账号库","支持账号、别名、备注、标签、分组、套餐、工作区或实例名称。留空显示全部。","搜索",&[("关键词",self.filter.query.clone())])?,
            "clearAccounts" => { self.filter.query.clear(); self.selected.clear(); self.scroll=0.; }
            "layout" => {
                self.library_details = k==2;
                self.cards_view = k == 0;
                self.scroll = 0.
            }
            "tags" => {
                let tags = self
                    .data
                    .accounts
                    .iter()
                    .flat_map(|a| a.contact.tags.iter().cloned())
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect::<Vec<_>>();
                let choices = if tags.is_empty() {
                    "尚未设置标签，可在编辑账号中添加。".to_owned()
                } else {
                    tags.join("、")
                };
                self.form(
                    ("tags", 0),
                    "按标签筛选",
                    &choices,
                    "应用筛选",
                    &[("标签名称（留空清除标签筛选）", self.filter.tag.clone())],
                )?;
            }
            "refresh" => {
                let ids = if self.page == 0 {
                    self.data
                        .units
                        .iter()
                        .enumerate()
                        .filter_map(|(i, _)| self.data.account(i))
                        .collect()
                } else if self.page == 3 {
                    self.visible_accounts()
                } else if self.page == 5 {
                    (0..self.data.accounts.len()).filter(|&k| {
                        codexdock_core::workbench::usage_visible(self.ui.usage_filter, self.data.owner(k).is_some())
                    }).collect()
                } else if self.page == workbench::DETAIL {
                    self.scope.and_then(|i| self.data.account(i)).into_iter().collect()
                } else {
                    self.batch()
                };
                let ids: Vec<_> = ids
                    .into_iter()
                    .filter(|&id| self.data.accounts[id].can_verify())
                    .collect();
                ensure!(!ids.is_empty(), "还没有可刷新的账号");
                self.refresh_multiple(ids)?;
                self.pump();
            }
            "refreshOne" | "refreshAccount" => {
                self.queue_single_refresh(k)?;
                self.pump()
            }
            "refreshUnit" => {
                if let Some(id) = self.data.account(k) {
                    self.queue_single_refresh(id)?;
                    self.pump()
                }
            }
            "local" => {
                self.form = None;
                self.enqueue(0, Job::Local)
            }
            "mail" => self.form(
                ("mail", 0),
                "内置浏览器授权",
                "请填写本人账号邮箱。每次打开内置浏览器都会创建独立的临时会话。",
                "打开内置浏览器",
                &[("账号邮箱", String::new())],
            )?,
            "text" => self.form(
                ("text", 0),
                "批量导入账号",
                "每行一个账号。密码和 2FA 密钥仅在本机加密保存，导入后仍需本人授权。",
                "导入账号",
                &[("*邮箱 或 邮箱----密码----2FA 密钥", String::new())],
            )?,
            "login" => self.start_login(k, false)?,
            "edit" => {
                let a = &self.data.accounts[k].contact;
                self.form(
                    ("edit", k),
                    "编辑账号",
                    &a.email.clone(),
                    "保存修改",
                    &[
                        ("显示名", a.alias.clone()),
                        (
                            "账号标签（逗号分隔，降智标签会排除自动候选）",
                            a.tags.join("，"),
                        ),
                        ("订阅有效期（YYYY-MM-DD，手动记录）", a.until.clone()),
                        ("备注", a.note.clone()),
                    ],
                )?
            }
            "flag" => {
                self.toggle_low_quality(k)?;
            }
            "remove" | "removeOne" => {
                if key == "removeOne" {
                    self.selected.clear();
                    self.selected.insert(k);
                }
                ensure!(!self.selected.is_empty(), "请先选择账号");
                self.check_removal()?;
                let n = self
                    .selected
                    .iter()
                    .filter(|&&i| self.data.owner(i).is_none())
                    .count();
                ensure!(n > 0, "所选账号仍被实例占用，请先解除绑定");
                self.form(("remove",0),"删除所选账号",&format!("将移除 {n} 条账号资料及任务记录。跳过占用中的账号，保留磁盘上的 Codex 工作目录。"),"确认删除",&[])?;
            }
            "backup" => {
                let n = self.batch().len();
                ensure!(n > 0, "没有可导出的账号资料");
                self.form(("backup",0),"导出 JSON · Cockpit Tools",&format!("将导出 {n} 个账号及其标签、分组和登录信息。JSON 为明文，拿到文件的人可能使用这些账号，请妥善保管。"),"选择保存位置",&[])?;
            }
            "import" => {
                let paths = file_dialog(self.hwnd, false)?;
                self.import_files(&paths)?;
            }
            "credit" => {
                let a = &self.data.accounts[k];
                ensure!(
                    a.active() && a.cards.unwrap_or(0) > 0,
                    "暂无已验证的可用重置卡"
                );
                self.form(
                    ("credit", k),
                    "使用一张重置卡",
                    &format!(
                        "{}   剩余 {} 张，最早到期 {}。实际重置范围由 Codex 返回。",
                        a.contact.email,
                        a.cards.unwrap(),
                        crate::view::date(a.card_until)
                    ),
                    "下一步",
                    &[],
                )?;
            }
            "checkAllSessions" if self.page == 2 && self.scope.is_none() && !self.ui.loading => {
                self.read_sessions();
                self.ui.recovery_checked = true;
                self.popup = Some(Popup::SessionScan);
            }
            "recoveryBoard" => {
                self.ui.rules_open = false;
                self.scope = None;
                self.scroll = 0.;
            }
            "openRule" => return self.open_rule(k),
            "scope" => {
                ensure!(k <= self.data.units.len(), "实例已变化");
                self.ui.rules_open = true;
                self.scope = k.checked_sub(1);
                self.scroll = 0.
            }
            "rule" => return self.detail(k,2),
            "inherit" => {
                let info = if self.data.global.auto_resume {
                    "此实例将改用全局阈值和提示词。额度不足时会自动换号并重启，续跑会向新账号发送原会话内容并消耗额度。"
                } else {
                    "此实例将改用全局处理方式、阈值和提示词。当前的独立设置将被移除。"
                };
                self.form(("inherit", k), "重新跟随全局设置？", info, "跟随全局", &[])?;
            }
            "recoveryMode" => {
                let r = self.data.scoped_rule(self.scope);
                if k==3 {
                    rules::validate_automatic(r)?;
                    self.batch_rule=r.clone();self.batch_rule.parallel=codexdock_core::recovery::parallel(self.batch_rule.parallel);
                    self.batch_rule.multi=true;self.batch_rule.auto_resume=true;self.batch_rule.quota_alert=false;
                    self.sheet=0.;self.popup=Some(Popup::BatchSettings);
                    return Ok(())
                }
                if k == 2 && (!r.auto_resume || r.multi) {
                    rules::validate_automatic(r)?;
                    let who = self.scope.map_or_else(|| "所有跟随全局设置的实例".to_owned(),
                        |i| format!("实例 {:02}", self.data.units[i].number));
                    let info = format!("{who}在额度不足时会自动换号并重启。新账号可访问本地会话。续跑会发送提示词、执行任务并消耗额度。");
                    return self.form(("enableRecovery", 0), "开启自动换号并续跑？", &info, "确认开启", &[]);
                }
                if k < 2 && (r.auto_resume || r.quota_alert != (k == 1)) {
                    let r = self.data.edit_rule(self.scope);
                    r.quota_alert = k == 1;
                    r.auto_resume = false;
                    r.multi=false;
                    self.commit()?;
                    self.recovery_settings(self.scope, "处理方式已更改");
                }
            }
            "copyRulePrompt" => {
                let rule = self.data.scoped_rule(self.scope);
                crate::auth::copy(self.hwnd, &rule.prompt)?;
                self.toast("已复制会话续跑提示词");
            }
            "viewCandidates" => {
                let rule = self.data.scoped_rule(self.scope);
                let ids: Vec<_> = self.data.candidates(rule).into_iter()
                    .filter(|&k| !self.reserved(&self.data.accounts[k].id) && !self.tasks.busy(&self.data.accounts[k].id)).collect();
                let detail = ids
                    .iter()
                    .map(|&k| {
                        let a = &self.data.accounts[k];
                        format!(
                            "{}\r\n5 小时剩余 {}　周额度剩余 {}",
                            self.data.account_label(k),
                            Percent(a.remaining(false).map(|w|w.0)),
                            Percent(a.remaining(true).map(|w|w.0))
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\r\n\r\n");
                self.form(
                    ("view", 0),
                    &format!("可用备用账号（{}）", ids.len()),
                    "按两项剩余额度中的较低值从高到低排列。换号前会再次核验，跳过被占用、过期或标记为降智的账号。",
                    "关闭",
                    &[("*符合当前规则的备用账号", detail)],
                )?;
            }
            "changeRule" | "editResumePrompt" => {
                let r = self.data.scoped_rule(self.scope);
                let who = self.scope.map_or_else(|| "全局".to_owned(),
                    |i| format!("实例 {:02}", self.data.units[i].number));
                if key == "editResumePrompt" {
                    self.form((key, 0), &format!("{who} · 续跑提示词"),
                        "仅在自动恢复开启且任务因额度中断时，向原会话发送一次。请避免在提示词中填写账号或密钥。",
                        "保存提示词", &[("*提示词", r.prompt.clone())])?;
                } else {
                    self.form((key, 0), &format!("{who} · 触发条件"),
                        "任一项剩余额度达到或低于阈值时触发。填 0 表示用完才触发。备用账号的两项剩余额度都要高于阈值。",
                        "保存阈值", &[("5 小时剩余（%）", r.hourly.to_string()), ("周额度剩余（%）", r.weekly.to_string())])?;
                }
            }
            "interval" => self.form(
                ("interval", 0),
                "额度与更新设置",
                &if cfg!(test) { "本机数据目录　隔离测试目录".to_owned() } else { format!("本机数据目录　{}", self.root.display()) },
                "保存设置",
                &[
                    ("账号池刷新间隔（秒）", self.data.refresh.to_string()),
                    ("运行中实例的账号刷新间隔（秒）", self.data.running_interval().to_string()),
                ],
            )?,
            "selectFlagged" | "selectUnflagged" if self.page == 4 => {
                let flagged = key == "selectFlagged";
                self.selected = self
                    .visible_accounts()
                    .into_iter()
                    .filter(|&i| self.data.accounts[i].low_quality() == flagged)
                    .collect();
            }
            "reserve" => {
                let owner = self.data.identity_owners();
                self.selected = self
                    .visible_accounts()
                    .into_iter()
                    .filter(|k| owner(*k).is_none())
                    .collect()
            }
            "history" if self.page == 3 => {
                let history = self.db.wake_history()?;
                self.form(
                    ("view", 0),
                    "唤醒记录",
                    "按时间倒序显示最近 50 条唤醒记录。",
                    "关闭",
                    &[("*本机任务记录", history)],
                )?;
            }
            "history" => self.open_test_history()?,
            "usageFilter" => self.popup = Some(Popup::UsageFilter),
            "setUsageFilter" if k < codexdock_core::workbench::SCOPES.len() => {
                self.ui.usage_filter = k;
                self.scroll = 0.;
            }
            "usageDetail" => {
                let a = self.data.accounts.get(k).context("账号已变化")?;
                if self.page == workbench::DETAIL {
                    let i = self.scope.context("实例已变化")?;
                    ensure!(self.data.account(i) == Some(k), "实例绑定已变化，请重试");
                    self.popup = Some(Popup::AccountUsage(i, k));
                    return Ok(());
                }
                let mut days = a
                    .daily
                    .iter()
                    .rev()
                    .map(|(day, n)| format!("{day}    {n} Tokens"))
                    .collect::<Vec<_>>()
                    .join("\r\n");
                if days.is_empty() {
                    days = "目前没有可用的每日用量数据。".to_owned();
                }
                self.form(
                    ("view", k),
                    "用量详情",
                    &a.contact.email.clone(),
                    "关闭",
                    &[("*当前账号的每日用量", days)],
                )?;
            }
            "mode" => self.custom_test = k == 1,
            "week" => self.week = k == 1,
            "libraryTest" => self.open_test(true)?,
            "send" if self.page == 4 => self.open_test(false)?,
            "send" if self.page == 3 => {
                let targets = self.batch();
                ensure!(
                    !self.selected.is_empty() && !targets.is_empty(),
                    "请先勾选可用账号"
                );
                let detail = format!(
                    "向 {} 个所选账号各发送一次请求，会消耗额度。额度窗口以官方实际返回为准。",
                    targets.len()
                );
                self.form(
                    ("send", 0),
                    "提前唤醒",
                    &detail,
                    "确认发送",
                    &[("*提示词", DEFAULT_WAKE_PROMPT.into())],
                )?;
            }
            "reply" => {
                let a = &self.data.accounts[k];
                let batch = self.db.last_test(&a.id)?;
                if batch.label == PELICAN_LABEL {
                    self.test_batches.push(batch);
                    self.open_results(self.test_batches.len() - 1);
                } else {
                    self.form(
                        ("view", k),
                        &batch.label,
                        &a.contact.email.clone(),
                        "关闭",
                        &[("*原始回复（只读）", batch.rows[0].text().to_owned())],
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn submit(&mut self, (key, k): Action, v: Vec<String>) -> Result<()> {
        match key {
            "panelInput" => return self.inspector.input(k, v),
            "unitInput" => return self.unit_input(k, v),
            "draftMessage" => return self.apply_message(v),
            "draftLimit" | "draftPrompt" => return self.edit_rule_field(key, &v),
            "sessionSearch" => {
                self.ui.session_query = v[0].trim().to_owned();
                self.ui.marked.clear();
                self.scroll = 0.;
                return Ok(());
            }
            "resumeSelected" => return self.restore_sessions(true),
            "searchAccounts" => {
                self.filter.query = v[0].trim().to_string();
                self.selected.clear();
                self.scroll = 0.;
                return Ok(());
            }
            "searchUnits" | "searchTasks" => {
                if key == "searchUnits" {
                    self.ui.search = v[0].clone()
                } else {
                    self.ui.task_search = v[0].clone()
                }
                self.scroll = 0.;
                return Ok(());
            }
            "proxyDelete" => return self.delete_proxy(k),
            "proxyPath" => return self.change_proxy_path(k),
            "proxyFind" => {
                self.proxy_ui.node_filter = v[0].trim().to_lowercase();
                self.sheet = 0.;
                self.picked = None;
                return Ok(());
            }
            "proxySearch" => {
                self.proxy_ui.filter = v[0].to_lowercase();
                self.scroll = 0.;
                return Ok(());
            }
            "queueRestore" => {
                self.check_unit(k)?;
                let (id, _) = self
                    .picked
                    .and_then(|n| self.old_profiles.get(n))
                    .context("请选择旧目录")?;
                self.data.units[k].restore_from = Some(*id);
                self.toast("下次启动此实例时恢复旧数据");
            }
            "new" | "editUnit" => {
                ensure!(
                    !v[0].is_empty() && v[0].chars().count() <= 16,
                    "请输入 1 到 16 字的名称"
                );
                let path = (!v[1].is_empty()).then(|| v[1].trim_matches('"').to_string());
                if let Some(p) = &path {
                    let p = std::path::Path::new(p);
                    ensure!(p.is_absolute() && p.is_dir(), "请输入存在的项目完整路径")
                }
                let mode = match v[2].to_ascii_lowercase().as_str() {
                    "app" => InstanceLaunchMode::App,
                    "cli" => InstanceLaunchMode::Cli,
                    _ => bail!("请输入 App 或 CLI"),
                };
                if key == "new" {
                    let n = (1..=99)
                        .find(|n| self.data.units.iter().all(|u| u.number != *n))
                        .context("实例编号已用完")?;
                    let mut u = Unit::new(n, v[0].clone(), path);
                    u.profile.launch_mode = mode;
                    self.data.units.push(u);
                    self.scroll = (self.data.units.len() - 1) as f32 / 3. * 490.;
                } else {
                    self.check_unit(k)?;
                    let u = &mut self.data.units[k].profile;
                    ensure!(
                        u.last_pid.is_none() || mode == u.launch_mode,
                        "请先停止实例，再更改启动方式"
                    );
                    u.name = v[0].clone();
                    u.working_dir = path;
                    u.launch_mode = mode
                }
                if self.popup == Some(Popup::Inspector)
                    && self.inspector.unit.route != self.inspector.unit.original
                {
                    self.data.units[k].configure_proxy(self.inspector.unit.route);
                }
            }
            "release" => {
                self.stop_unit(k, true, true)?;
                return self.show_progress(k);
            }
            "removeUnit" => {
                self.check_unit(k)?;
                ensure!(
                    self.data.units[k].profile.last_pid.is_none(),
                    "请先停止实例"
                );
                if let Some(id) = self.data.units[k].bound() {
                    ensure!(
                        !self.tasks.busy(id) && !self.reserved(id),
                        "请等待该账号的后台任务结束"
                    );
                    self.db.bind(&self.root, &mut self.data, k, None, false)?;
                    self.sync_quotas();
                }
                let id = &self.data.units[k].profile.id;
                self.progress.remove(id);
                self.operations.remove(id);
                self.data.units.remove(k);
                self.go(0);
            }
            "stop" => return self.stop_unit(k, false, false),
            "forceRestart" => {
                self.begin_with_close(
                    k,
                    self.data.account(k).context("重启失败，请先绑定账号")?,
                    true,
                    true,
                )?;
                return self.show_progress(k);
            }
            "restart" => self.begin(k, self.data.account(k).context("尚未绑定账号")?, true)?,
            "assign" => {
                let i = k / 100000;
                self.begin(i, k % 100000, self.data.units[i].profile.last_pid.is_some())?
            }
            "text" => {
                let input = zeroize::Zeroizing::new(v);
                let rows = transfer::parse_text(&input[0])?;
                let total = rows.len();
                let (added, updated) = self.import_accounts(rows)?;
                self.commit()?;
                self.go(1);
                self.toast(format!(
                    "新增 {added} 个，更新 {updated} 个，重复 {} 条",
                    total - added - updated
                ));
                return Ok(());
            }
            "mail" | "savePending" => {
                let proxy = self
                    .form
                    .as_ref()
                    .and_then(|form| form.mail_proxy.as_ref().map(|(id, _)| *id));
                self.data.route(proxy)?;
                let n = self
                    .data
                    .import(vec![Contact {
                        email: v[0].clone(),
                        ..Default::default()
                    }])?
                    .len();
                ensure!(n == 1, "此邮箱已存在，请在账号库重新授权");
                self.data.accounts.last_mut().unwrap().proxy = proxy;
                self.commit()?;
                self.go(1);
                if key == "mail" {
                    self.start_login(self.data.accounts.len() - 1, true)?;
                } else {
                    self.toast("已保存待授权账号");
                }
                return Ok(());
            }
            "edit" => {
                let mut contact = self.data.accounts[k].contact.clone();
                contact.alias = v[0].clone();
                contact.tags = v[1].split([',', '，']).map(String::from).collect();
                contact.until = v[2].clone();
                contact.note = v[3].clone();
                contact.clean()?;
                self.data.accounts[k].edit_contact(contact);
            }
            "backup" => {
                if let Some(path) = file_dialog(self.hwnd, true)?.pop() {
                    ensure!(
                        path.extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("json")),
                        "请选择 JSON 文件"
                    );
                    let accounts: Vec<_> = self
                        .batch()
                        .into_iter()
                        .map(|i| &self.data.accounts[i])
                        .collect();
                    let contents = transfer::export(&accounts, &self.root, k != 0)?;
                    transfer::write_atomic(&path, &contents)?;
                    self.toast(format!(
                        "已导出 {} 个账号，请妥善保管 JSON 文件",
                        accounts.len()
                    ))
                }
                return Ok(());
            }
            "remove" => {
                self.check_removal()?;
                let mut ids: Vec<_> = self
                    .selected
                    .iter()
                    .copied()
                    .filter(|&i| self.data.owner(i).is_none())
                    .collect();
                ids.sort_unstable();
                for i in ids.into_iter().rev() {
                    self.data.accounts.remove(i);
                }
                self.selected.clear();
                self.commit()?;
                self.authorizations
                    .retain(|id, _| self.data.accounts.iter().any(|a| a.id == *id));
                self.tested = self.db.tested_accounts()?;
            }
            "redeem" => {
                let id = &self.data.accounts[k].id;
                ensure!(
                    !self.reserved(id)
                        && !self.tasks.contains(Kind::Login, id)
                        && !self.tasks.contains(Kind::Redeem, id)
                        && self.data.accounts[k].active(),
                    "此账号有任务正在进行或需要刷新"
                );
                ensure!(
                    self.data.accounts[k].cards.unwrap_or(0) > 0,
                    "没有可用重置卡"
                );
                self.enqueue(k, Job::Redeem(new_id()))
            }
            "inherit" => {
                self.data.units[k].custom = None;
                self.data.units[k].recovery_check = RecoveryCheck::Idle;
            }
            "enableRecovery" => {
                let rule = self.data.edit_rule(self.scope);
                rule.auto_resume = true;
                rule.multi = false;
                rule.quota_alert = false;
                self.toast("已开启自动恢复，下次刷新额度时检查");
            }
            "editResumePrompt" => {
                ensure!(!v[0].trim().is_empty(), "续跑提示词不能为空");
                self.data.edit_rule(self.scope).prompt = v[0].clone();
            }
            "changeRule" => {
                let limits = rules::limits(&v, self.data.scoped_rule(self.scope).auto_resume)?;
                let rule = self.data.edit_rule(self.scope);
                (rule.hourly, rule.weekly) = limits;
            }
            "interval" => {
                let interval = |value: &str, name: &str| {
                    value
                        .parse::<i64>()
                        .ok()
                        .filter(|&n| n == 0 || (30..=86400).contains(&n))
                        .with_context(|| {
                            format!("{name}刷新间隔请填 30 到 86400 的整数，或填 0 关闭")
                        })
                };
                let pool = interval(&v[0], "账号池")?;
                let running = interval(&v[1], "运行中实例的账号")?;
                let form = self.form.as_ref().context("请先打开设置")?;
                let settings = crate::update::Settings {
                    install_on_exit: form.install_on_exit,
                    automatic: form.auto_update,
                };
                let changed = settings.automatic != self.data.updates.automatic;
                let interval_changed =
                    running != self.data.running_interval() || pool != self.data.refresh;
                self.data.refresh = pool;
                self.data.running_refresh = Some(running);
                self.data.auto_verify = form.auto_verify;
                self.data.taskbar_quota = form.taskbar_quota;
                self.data.taskbar_sessions = form.taskbar_sessions;
                self.data.updates = settings;
                self.commit()?;
                if interval_changed {
                    recovery!(
                        Trace { unit: 0, ticket: 0 },
                        "config",
                        "运行中实例每 {} 秒检查，账号池每 {} 秒检查（0 表示仅手动刷新）",
                        running as u64,
                        pool as u64
                    );
                }
                if changed {
                    self.updater.reset();
                }
                return Ok(());
            }
            "send" | "libraryTest" => {
                ensure!(!v[0].is_empty(), "请输入提示词");
                let wake = self.page == 3;
                let mut targets = self.batch();
                ensure!(
                    !targets.is_empty()
                        && !self.selected.is_empty()
                        && targets.len() == self.selected.len(),
                    "请核对所选账号"
                );
                let (custom, test) = if wake {
                    ensure!(key == "send", "请从唤醒页面发起");
                    (false, None)
                } else {
                    let form = self.form.as_ref().context("请重新选择测试账号")?;
                    let library = key == "libraryTest";
                    let expected_page = if library { 1 } else { 4 };
                    targets.retain(|&i| self.data.accounts[i].active());
                    ensure!(
                        self.page == expected_page
                            && !targets.is_empty()
                            && targets
                                .iter()
                                .map(|&i| &self.data.accounts[i].id)
                                .eq(&form.test_accounts),
                        "可测试账号已变化，请关闭窗口重新核对"
                    );
                    (
                        if library { k == 1 } else { self.custom_test },
                        Some(form.test_settings()?),
                    )
                };
                return self.queue_messages(targets, test, custom, v[0].clone());
            }
            "tags" => {
                ensure!(
                    v[0].is_empty()
                        || self
                            .data
                            .accounts
                            .iter()
                            .any(|a| a.contact.tags.contains(&v[0])),
                    "请输入已有标签"
                );
                // The former tag shortcut should follow the same selector as the footer.
                if v[0] == "降智" {
                    self.filter.low_quality = Some(true);
                    self.filter.tag.clear();
                } else {
                    self.filter.tag = v[0].clone();
                }
                self.selected.clear();
                self.scroll = 0.;
                return Ok(());
            }
            _ => {}
        }
        self.commit()?;
        match key {
            "inherit" => self.recovery_settings(Some(k), "已跟随全局"),
            "enableRecovery" => self.recovery_settings(self.scope, "已开启自动换号并续跑"),
            "editResumePrompt" => self.recovery_settings(self.scope, "续跑提示词已更新"),
            "changeRule" => self.recovery_settings(self.scope, "触发条件已更新"),
            _ => {}
        }
        Ok(())
    }
}
