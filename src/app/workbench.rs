//! Transient navigation and read-only snapshots for the native workbench.
use super::*;
use crate::launch::threads::{self, Thread};
use std::path::Path;

pub const TASKS: usize = 7;
pub const SESSIONS: usize = 8;
pub const DETAIL: usize = 9;
pub const SETTINGS: usize = 10;
pub const TASK_KINDS: [&str; 8] = [
    "全部类型",
    "账号测智",
    "提前唤醒",
    "刷新额度",
    "会话恢复",
    "账号授权",
    "启动实例",
    "其他",
];
pub fn task_label(title: &str) -> &str {
    match title {
        "授权" => "账号授权",
        "校验" | "刷新" => "刷新额度",
        "唤醒" => "提前唤醒",
        "恢复会话" => "会话恢复",
        _ => title,
    }
}

pub struct Recent {
    pub unit: String,
    account: String,
    birth: u64,
    pub thread: Thread,
}

impl Recent {
    #[cfg(test)]
    pub(crate) fn fixture(m: &Model, i: usize, thread: Thread) -> Self {
        let u = &m.units[i];
        Self {
            unit: u.profile.id.clone(),
            account: u.bound().unwrap().into(),
            birth: u.birth,
            thread,
        }
    }
    pub fn owner(&self, m: &Model) -> Option<usize> {
        m.units.iter().position(|u| {
            u.profile.id == self.unit && u.bound() == Some(&self.account) && u.birth == self.birth
        })
    }
}

#[derive(Clone)]
pub struct Record {
    pub stamp: i64,
    pub title: String,
    pub who: String,
    pub state: &'static str,
    pub message: String,
}

pub(super) struct TerminalLaunch {
    pub unit: String,
    pub account: String,
    pub name: String,
    pub result: Receiver<Result<()>>,
    pub count: usize,
}

pub struct FilterDraft {
    pub choices: [Vec<String>; 3],
    pub selected: [usize; 3],
    pub menu: Option<(usize, usize)>,
    pub order: ResetOrder,
}

impl FilterDraft {
    pub fn new(m: &Model, filter: &LibraryFilter, order: ResetOrder) -> Self {
        let mut choices = [
            vec![String::new()],
            vec![String::new()],
            vec!["不限".into(), "降智".into(), "非降智".into()],
        ];
        for a in &m.accounts {
            choices[0].push(a.contact.group.clone());
            choices[1].extend(
                a.contact
                    .tags
                    .iter()
                    .filter(|t| t.as_str() != "降智")
                    .cloned(),
            );
        }
        let mut selected = [
            0,
            0,
            match filter.low_quality {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            },
        ];
        for (n, active) in [&filter.group_name, &filter.tag].into_iter().enumerate() {
            choices[n].push(active.clone());
            choices[n].sort();
            choices[n].dedup();
            selected[n] = choices[n].binary_search(active).unwrap_or_default();
        }
        Self {
            choices,
            selected,
            menu: None,
            order,
        }
    }
}

pub struct Dialogue {
    row: usize,
    id: uuid::Uuid,
    read: Option<Receiver<Option<Vec<codexdock_core::sessions::Excerpt>>>>,
    pub messages: Option<Vec<codexdock_core::sessions::Excerpt>>,
}

impl Dialogue {
    pub fn loading(&self) -> bool {
        self.read.is_some()
    }
    fn poll(&mut self) -> bool {
        let Some(rx) = &self.read else { return false };
        self.messages = match rx.try_recv() {
            Ok(msg) => msg,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(_) => None,
        };
        self.read = None;
        true
    }
}

#[derive(Default, Clone, Copy)]
pub struct Picker {
    pub details: bool,
    pub menu: bool,
    pub order: usize,
}

#[derive(Default)]
pub struct Workbench {
    pub picker: Picker,
    pub(super) quota_result: Option<(u64, usize, Option<usize>)>,
    pub dialogue: Option<Dialogue>,
    pub composer: Option<super::composer::TaskDraft>,
    pub rule_edit: Option<super::rules::RuleDraft>,
    pub library_filters: Option<FilterDraft>,
    pub collapsed: bool,
    pub exit_on_close: bool,
    pub(super) terminal: Option<TerminalLaunch>,
    pub list: bool,
    pub filter: usize,
    pub search: String,
    pub tab: usize,
    pub rail_start: usize,
    pub pins: HashSet<String>,
    pub ended: HashMap<String, launch::batch::Live>,
    pub tour: Option<usize>,
    before_tour: Option<bool>,
    pub settings_tab: usize,
    pub recovery_checked: bool,
    pub recent: Vec<Recent>,
    pub session_unit: Option<String>,
    pub session_query: String,
    pub session_tab: usize,
    pub session_tools: bool,
    pub session_hidden: bool,
    pub session_oldest: bool,
    pub marked: HashSet<usize>,
    pub folded_units: HashSet<String>,
    pub loading: bool,
    pub unreadable: usize,
    read: Option<Receiver<(Vec<Recent>, usize)>>,
    pub records: Vec<Record>,
    pub(super) refresh_batch: Option<super::task_dialogs::RefreshBatch>,
    pub tests: Vec<crate::store::TestSummary>,
    pub expanded_test: Option<TestBatch>,
    pub completed: Vec<Record>,
    pub task_filter: usize,
    pub task_kind: usize,
    pub usage_filter: usize,
    pub task_search: String,
}

impl Workbench {
    pub fn tutorial(step: usize, collapsed: bool) -> Self {
        let mut ui = Self {
            tour: Some(step),
            collapsed,
            ..Self::default()
        };
        if step == 4 {
            let examples = [
                ("自定义 · 3 个账号", "账号测智", "进行中"),
                ("alex.studio@example.com", "提前唤醒", "进行中"),
                ("evan.studio@example.com", "刷新额度", "失败"),
                ("前端开发 · 3 个项目", "会话恢复", "已完成"),
                ("noah.studio@example.com", "账号授权", "已完成"),
                ("jo.studio@example.com", "提前唤醒", "已完成"),
                ("接口服务", "启动实例", "已完成"),
                ("前端开发", "账号测智", "已取消"),
            ];
            ui.records = examples
                .into_iter()
                .enumerate()
                .map(|(i, (who, title, state))| Record {
                    stamp: now() - 83 * i as i64,
                    title: title.into(),
                    who: who.into(),
                    state,
                    message: String::new(),
                })
                .collect();
        }
        ui
    }
    pub fn load(root: &Path) -> Self {
        Self {
            collapsed: root.join("sidebar-collapsed").is_file(),
            exit_on_close: root.join("exit-on-close").is_file(),
            session_hidden: root.join("hide-session-titles").is_file(),
            list: root.join("overview-list").is_file(),

            ..Self::default()
        }
    }
    pub fn dialogue_row(&self, m: &Model) -> Option<(usize, usize)> {
        let d = self.dialogue.as_ref()?;
        let item = self.recent.get(d.row)?;
        if self.loading || self.session_hidden || item.thread.id != d.id {
            return None;
        }
        Some((d.row, item.owner(m)?))
    }

    pub fn poll(&mut self) -> bool {
        let loaded = self.dialogue.as_mut().is_some_and(Dialogue::poll);
        let Some(read) = &self.read else {
            return loaded;
        };
        let (rows, failed) = match read.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(_) => (vec![], 1),
        };
        self.marked.clear();
        self.recent = rows;
        self.unreadable = failed;
        self.loading = false;
        self.read = None;
        true
    }
    pub fn session_rows(&self, m: &Model, scope: Option<usize>) -> Vec<(usize, usize)> {
        let mut rows: Vec<_> = self
            .recent
            .iter()
            .enumerate()
            .filter_map(|(j, row)| {
                let i = row.owner(m)?;
                if scope.is_some_and(|idx| idx != i) {
                    return None;
                }
                let u = &m.units[i];
                if scope.is_none()
                    && self
                        .session_unit
                        .as_ref()
                        .is_some_and(|id| id != &u.profile.id)
                {
                    return None;
                }
                let mut haystack = format!("{:02} {}", u.number, u.profile.name);
                if !self.session_hidden {
                    haystack.push_str(&format!("\n{}\n{}", row.thread.title, row.thread.project));
                }
                codexdock_core::workbench::matches(0, false, false, &haystack, &self.session_query)
                    .then_some((j, i))
            })
            .collect();
        if self.session_oldest {
            rows.reverse();
        }
        rows
    }

    pub fn reset_sessions(&mut self) {
        self.dialogue = None;
        self.marked.clear();
        self.recent.clear();
        self.read = None;
        self.loading = false;
        self.unreadable = 0;
    }
}

impl App {
    pub(super) fn edit_filters(&mut self, key: &str, k: usize) -> Result<()> {
        ensure!(self.page == 1, "请返回账号库");
        let draft = self
            .ui
            .library_filters
            .as_mut()
            .context("请重新打开筛选窗口")?;
        match key {
            "labelMenu" if k < draft.choices.len() => {
                draft.menu = Some((k, draft.selected[k] / 5 * 5))
            }
            "labelPage" => {
                if let Some((i, _)) = draft.menu {
                    ensure!(k < draft.choices[i].len(), "筛选项已变化");
                    draft.menu = Some((i, k));
                }
            }
            "closeLabels" => draft.menu = None,
            "labelChoice" => {
                if let Some((i, _)) = draft.menu.take() {
                    ensure!(k < draft.choices[i].len(), "筛选项已变化");
                    draft.selected[i] = k;
                }
            }
            "draftOrder" => {
                draft.order = match k {
                    0 => ResetOrder::Shortest,
                    1 => ResetOrder::Longest,
                    _ => ResetOrder::Original,
                }
            }
            "resetDraft" => {
                draft.selected = [0; 3];
                draft.order = ResetOrder::Original;
                draft.menu = None;
            }
            "applyFilters" => {
                let clear = self.filter.group_name != draft.choices[0][draft.selected[0]]
                    || self.filter.tag != draft.choices[1][draft.selected[1]]
                    || self.filter.low_quality
                        != match draft.selected[2] {
                            1 => Some(true),
                            2 => Some(false),
                            _ => None,
                        };
                self.filter
                    .group_name
                    .clone_from(&draft.choices[0][draft.selected[0]]);
                self.filter
                    .tag
                    .clone_from(&draft.choices[1][draft.selected[1]]);
                self.filter.low_quality = match draft.selected[2] {
                    1 => Some(true),
                    2 => Some(false),
                    _ => None,
                };
                self.reset_order = draft.order;
                if clear {
                    self.selected.clear();
                }
                self.scroll = 0.;
                self.dismiss();
            }
            _ => {}
        }
        Ok(())
    }

    fn remember(&self, key: &str, enabled: bool) -> Result<()> {
        let path = self.root.join(key);
        if enabled {
            match std::fs::File::create_new(path) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
                _ => {}
            }
        } else if path.is_file() {
            std::fs::remove_file(path)?
        }
        Ok(())
    }
    pub(super) fn poll_terminal(&mut self) -> bool {
        let Some(task) = self.ui.terminal.as_ref() else {
            return false;
        };
        let result = match task.result.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err(anyhow::anyhow!("启动 CLI 的操作已中止")),
        };
        let name = task.name.clone();
        let unit =
            self.data.units.iter().position(|u| {
                u.profile.id == task.unit && u.bound() == Some(task.account.as_str())
            });
        let count = task.count;
        let action = if count == 0 {
            "启动 CLI"
        } else {
            "恢复会话"
        };
        self.ui.terminal = None;
        let state = if result.is_ok() {
            "已完成"
        } else {
            "失败"
        };
        let message = match result {
            Ok(()) if count > 0 => format!("{name} · 已在原项目打开 {count} 个会话终端"),
            Ok(()) => format!("{name} · 已在当前工作目录启动 CLI"),
            Err(error) => format!("{name} · {action}失败，{error}"),
        };
        self.ui.completed.insert(
            0,
            Record {
                stamp: now(),
                title: action.into(),
                who: name,
                state,
                message: message.clone(),
            },
        );
        self.ui.completed.truncate(100);
        if let Some(i) = unit.filter(|_| count == 0 && state == "已完成") {
            self.unit_feedback(i, "cli");
        }
        self.toast(message);
        true
    }
    pub(super) fn restore_sessions(&mut self, submit: bool) -> Result<()> {
        ensure!(
            !self.ui.session_hidden && !self.ui.loading && !self.ui.marked.is_empty(),
            "请勾选已结束的会话"
        );
        let selected: Vec<_> = self
            .ui
            .session_rows(&self.data, self.scope)
            .into_iter()
            .filter(|(j, _)| self.ui.marked.contains(j))
            .collect();
        ensure!(
            selected.len() == self.ui.marked.len()
                && selected.len() <= codexdock_core::sessions::MANUAL_LIMIT,
            "会话或绑定已变化，请刷新"
        );
        let i = selected[0].1;
        self.check_unit(i)?;
        let mut items = vec![];
        for (j, owner) in selected {
            let t = &self.ui.recent[j].thread;
            ensure!(
                i == owner
                    && t.status.in_tab(self.ui.session_tab)
                    && t.status.can_resume()
                    && t.turn.is_some(),
                "会话状态已变化，请重新选择"
            );
            items.push(t.clone());
        }
        let u = &self.data.units[i];
        let a = &self.data.accounts[self.data.account(i).context("未绑定账号")?];
        ensure!(
            u.profile.last_pid.is_some() && a.active(),
            "请启动并验证原实例"
        );
        ensure!(
            !self.tasks.busy(&a.id) && !self.reserved(&a.id) && self.ui.terminal.is_none(),
            "请等待账号操作完成"
        );
        if !submit && items.len() == 1 {
            let line = format!(
                "{}  ·  {}  ·  {}",
                u.profile.name, items[0].project, items[0].title
            );
            self.prompt(
                "恢复所选会话？",
                &line,
                "将在原项目目录中打开终端，不自动发消息。请核对账号权限和会话内容。",
                "terminal",
                "在终端恢复",
                ("applyManual", 0),
            );
            return Ok(());
        }
        if !submit {
            let lines = items
                .iter()
                .map(|t| format!("{}  ·  {}", t.project, t.title))
                .collect::<Vec<_>>()
                .join("\r\n");
            let info=format!("{}  ·  {} 条会话。将核对原项目并打开 CLI 终端，不会自动发送消息。继续对话会消耗额度。",u.profile.name,items.len());
            return self.form(
                ("resumeSelected", 0),
                "恢复所选会话？",
                &info,
                "仅恢复会话",
                &[("*项目和会话", lines)],
            );
        }
        let cli = codex::cli()?;
        let route = self.data.route(u.proxy)?;
        let (tx, rx) = channel();
        let (u, a, root) = (u.clone(), a.clone(), self.root.clone());
        self.ui.terminal = Some(TerminalLaunch {
            unit: u.profile.id.clone(),
            account: a.id.clone(),
            name: u.profile.name.clone(),
            result: rx,
            count: items.len(),
        });
        self.ui.marked.clear();
        self.runtime.spawn_blocking(move || {
            let _ = tx.send(
                tokio::runtime::Handle::current()
                    .block_on(threads::resume_terminals(&u, &a, &root, &cli, route, items)),
            );
        });
        self.toast("正在核对原实例、会话和项目目录");
        Ok(())
    }

    pub(super) fn read_sessions(&mut self) {
        let scope = self.scope;
        let sources: Vec<_> = self
            .data
            .units
            .iter()
            .enumerate()
            .filter(|(i, _)| scope.is_none_or(|id| *i == id))
            .filter_map(|(i, u)| {
                Some((u.clone(), self.data.accounts[self.data.account(i)?].clone()))
            })
            .collect();
        self.ui.reset_sessions();
        let (tx, rx) = channel();
        self.ui.read = Some(rx);
        self.ui.loading = true;
        let root = self.root.clone();
        self.runtime.spawn_blocking(move || {
            let mut failed = 0;
            let mut items = vec![];
            for (unit, account) in sources {
                match threads::list(&unit, &account, &root) {
                    Ok(rows) => items.extend(rows.into_iter().map(|thread| Recent {
                        unit: unit.profile.id.clone(),
                        account: account.id.clone(),
                        birth: unit.birth,
                        thread,
                    })),
                    Err(_) => failed += 1,
                }
            }
            items.sort_by_key(|r| std::cmp::Reverse(r.thread.updated));
            let _ = tx.send((items, failed));
        });
    }
    pub(super) fn load_records(&mut self) {
        self.ui.records.clear();
        self.ui.tests = self.db.test_history().unwrap_or_default();
        if let Some(id) = self.ui.expanded_test.as_ref().map(|b| b.id) {
            self.ui.expanded_test = self
                .ui
                .tests
                .iter()
                .find(|s| s.prompt.is_some() && s.id == id)
                .and_then(|s| self.db.load_test(s).ok());
        }
        if let Ok(history) = self.db.recent_wakes() {
            for (stamp, title, who, message) in history {
                self.ui.records.push(Record {
                    stamp,
                    title,
                    who,
                    state: if message.starts_with("未完成 · ") {
                        "失败"
                    } else {
                        "已完成"
                    },
                    message,
                });
            }
        }
        if let Ok(events) = recovery::history(&self.root, None) {
            for event in recovery::summaries(&events).into_iter().take(50) {
                let stamp = event.stamp;
                self.ui.records.push(Record {
                    stamp,
                    title: "会话恢复".to_owned(),
                    who: format!("实例 {:02}", event.unit),
                    state: if event.event == "error" {
                        "失败"
                    } else {
                        "已记录"
                    },
                    message: format!("{}  {}", event.time, event.message),
                });
            }
        }
        self.ui
            .records
            .sort_by_key(|row| std::cmp::Reverse(row.stamp));
    }
    pub(super) fn detail(&mut self, i: usize, tab: usize) -> Result<()> {
        ensure!(i < self.data.units.len() && tab < 4, "实例已变化");
        self.go(DETAIL);
        self.scope = Some(i);
        self.ui.tab = tab;
        if tab == 1 {
            self.read_sessions();
        }
        Ok(())
    }
    pub(super) fn show_tour(&mut self, step: usize) -> Result<()> {
        if step >= codexdock_core::workbench::TOUR.len() {
            self.ui.tour = None;
            if let Some(collapsed) = self.ui.before_tour.take() {
                self.ui.collapsed = collapsed;
            }
            return self.remember("tour-complete", true);
        }
        // Replaying the tour must not navigate, clear a selection, or read real sessions.
        self.ui.before_tour.get_or_insert(self.ui.collapsed);
        self.ui.collapsed = false;
        self.ui.tour = Some(step);
        Ok(())
    }
    pub(super) fn workbench_action(&mut self, key: &'static str, k: usize) -> Result<()> {
        match key {
            "rail" => {
                self.ui.collapsed = !self.ui.collapsed;
                if self.ui.tour.is_none() {
                    self.remember("sidebar-collapsed", self.ui.collapsed)?;
                }
            }
            "railStart" => self.ui.rail_start = k,
            "overviewList" => {
                self.ui.list = k != 0;
                self.remember("overview-list", self.ui.list)?;
            }
            "overviewFilter" => {
                self.scroll = 0.;
                self.ui.filter = k;
            }
            "sessionUnit" => {
                self.ui.session_unit = if k == 0 {
                    None
                } else {
                    Some(
                        self.data
                            .units
                            .get(k - 1)
                            .context("实例已变化")?
                            .profile
                            .id
                            .clone(),
                    )
                };
                self.ui.marked.clear();
                self.scroll = 0.;
            }
            "taskKind" if k < TASK_KINDS.len() => {
                self.ui.task_kind = k;
                self.scroll = 0.;
            }
            "clearTaskFilters" => {
                self.ui.task_filter = 0;
                self.ui.task_kind = 0;
                self.ui.task_search.clear();
                self.scroll = 0.;
            }
            "taskFilter" => {
                self.scroll = 0.;
                self.ui.task_filter = k;
            }
            "searchUnits" | "searchTasks" => {
                let unit = key == "searchUnits";
                let text = if unit {
                    self.ui.search.clone()
                } else {
                    self.ui.task_search.clone()
                };
                self.form(
                    (key, 0),
                    if unit {
                        "搜索实例或账号"
                    } else {
                        "搜索任务记录"
                    },
                    "留空显示全部结果。",
                    "搜索",
                    &[("关键词", text)],
                )?;
            }
            "clearSearch" => {
                if self.page == TASKS {
                    self.ui.task_search.clear();
                } else {
                    self.ui.search.clear();
                }
                self.scroll = 0.;
            }
            "detail" => self.detail(k, 0)?,
            "detailTab" => self.detail(self.scope.context("请选择实例")?, k)?,
            "detailRecent" => self.detail(k, 1)?,
            "detailProxy" => self.detail(k, 3)?,
            "unitMenu" => self.popup = Some(Popup::UnitMenu(k)),
            "readSessions" => {
                self.scroll = 0.;
                self.read_sessions();
            }
            "closeToTray" => {
                self.remember("exit-on-close", !self.ui.exit_on_close)?;
                self.ui.exit_on_close = !self.ui.exit_on_close;
            }
            "sessionTab" | "sessionPrivacy" | "clearSession" => {
                match key {
                    "sessionTab" => self.ui.session_tab = k,
                    "sessionPrivacy" => {
                        self.remember("hide-session-titles", !self.ui.session_hidden)?;
                        self.ui.session_hidden = !self.ui.session_hidden;
                        self.ui.session_query.clear();
                    }
                    _ => self.ui.session_query.clear(),
                }
                self.ui.marked.clear();
                self.scroll = 0.;
            }
            "sessionTools" if self.page == DETAIL && self.ui.tab == 1 => {
                self.ui.session_tools = !self.ui.session_tools;
                if !self.ui.session_tools {
                    self.ui.session_query.clear();
                    self.ui.marked.clear();
                    if self.ui.session_tab != 3 {
                        self.ui.session_tab = 0;
                    }
                }
                self.scroll = 0.;
            }
            "sessionSort" => {
                self.ui.session_oldest = !self.ui.session_oldest;
                self.scroll = 0.;
            }
            "sessionSearch" => self.form(
                (key, 0),
                "搜索会话",
                "留空显示全部结果。",
                "搜索",
                &[("关键词", self.ui.session_query.clone())],
            )?,
            "markSession" | "markSessions" => {
                ensure!(
                    !self.ui.loading && !self.ui.session_hidden,
                    "请先显示会话标题"
                );
                if key == "markSessions" && !self.ui.marked.is_empty() {
                    self.ui.marked.clear();
                    return Ok(());
                }
                if key == "markSession" && self.ui.marked.remove(&k) {
                    return Ok(());
                }
                let mut owner = self
                    .ui
                    .marked
                    .iter()
                    .next()
                    .and_then(|&j| self.ui.recent.get(j)?.owner(&self.data));
                for (j, i) in self.ui.session_rows(&self.data, self.scope) {
                    if key == "markSession" && j != k {
                        continue;
                    }
                    let row = &self.ui.recent[j];
                    if !row.thread.status.in_tab(self.ui.session_tab)
                        || !row.thread.status.can_resume()
                        || row.thread.turn.is_none()
                        || self.data.units[i].profile.last_pid.is_none()
                    {
                        continue;
                    }
                    let conflict =
                        owner.is_some_and(|n| n != i)
                            || self.ui.marked.iter().any(|&n| {
                                self.ui.recent[n].thread.directory == row.thread.directory
                            });
                    if conflict || self.ui.marked.len() >= codexdock_core::sessions::MANUAL_LIMIT {
                        ensure!(
                            key == "markSessions",
                            "限同一实例，每个项目选一条，最多 12 条"
                        );
                        continue;
                    }
                    self.ui.marked.insert(j);
                    owner = Some(i);
                }
                ensure!(
                    !self.ui.marked.is_empty(),
                    "没有可恢复的会话，请启动并连接原实例"
                );
            }
            "confirmSessions" => self.restore_sessions(false)?,
            "foldUnit" => {
                let id = self
                    .data
                    .units
                    .get(k)
                    .context("实例已变化")?
                    .profile
                    .id
                    .clone();
                if !self.ui.folded_units.remove(&id) {
                    self.ui.folded_units.insert(id);
                }
            }

            "dialogue" => {
                ensure!(
                    !self.ui.session_hidden && !self.ui.loading,
                    "请先显示会话标题并等待读取完成"
                );
                let row = self.ui.recent.get(k).context("会话已更新")?;
                let i = row.owner(&self.data).context("请刷新会话")?;
                ensure!(self.scope.is_none_or(|s| s == i), "当前实例已变化");
                self.check_unit(i)?;
                let unit = self.data.units[i].clone();
                let acct = self.data.accounts[self.data.account(i).context("实例未绑定")?].clone();
                let thread = row.thread.clone();
                let root = self.root.clone();
                let (tx, rx) = channel();
                self.ui.dialogue = Some(Dialogue {
                    row: k,
                    id: thread.id,
                    read: Some(rx),
                    messages: None,
                });
                self.popup = Some(Popup::Dialogue);
                self.runtime.spawn_blocking(move || {
                    let reply = threads::read_dialogue(&unit, &acct, &root, &thread);
                    let _ = tx.send(reply.ok());
                });
            }
            "viewThread" => {
                let row = self.ui.recent.get(k).context("会话已更新")?;
                let i = row
                    .owner(&self.data)
                    .context("实例或绑定已变化，请刷新会话")?;
                let u = &self.data.units[i];
                let account = &self.data.accounts[self.data.account(i).context("实例未绑定")?];
                self.check_unit(i)?;
                ensure!(launch::running(u)?, "请先启动实例，再定位原会话");
                threads::open(u, account, &self.root, row.thread.id)?;
                self.focus_unit(i)?;
            }
            "expandTask" => {
                let item = self.ui.tests.get(k).context("记录已更新")?;
                ensure!(item.prompt.is_some(), "旧记录没有批次信息");
                self.ui.expanded_test = if self
                    .ui
                    .expanded_test
                    .as_ref()
                    .is_some_and(|b| b.id == item.id)
                {
                    None
                } else {
                    Some(self.db.load_test(item)?)
                };
            }
            "batchRecord" | "batchChild" => {
                let child = key == "batchChild";
                let item = if child {
                    let id = self.ui.expanded_test.as_ref().context("批次已收起")?.id;
                    self.ui
                        .tests
                        .iter()
                        .find(|s| s.prompt.is_some() && s.id == id)
                } else {
                    self.ui.tests.get(k)
                }
                .context("记录已更新")?;
                let i = if let Some(i) = self
                    .test_batches
                    .iter()
                    .position(|b| item.prompt.is_some() && b.id == item.id)
                {
                    i
                } else {
                    let batch = self.db.load_test(item)?;
                    self.test_batches.push(batch);
                    self.test_batches.len() - 1
                };
                if child {
                    let expected = self.ui.expanded_test.as_ref().and_then(|b| b.rows.get(k));
                    let current = self.test_batches[i].rows.get(k);
                    if !expected
                        .zip(current)
                        .is_some_and(|(a, b)| a.account_id == b.account_id)
                    {
                        if !self.test_batches[i].summary().active() {
                            self.test_batches.remove(i);
                        }
                        bail!("账号记录发生变化，请刷新后重试");
                    }
                    if self.test_batches[i].rows[k].outcome.is_none() {
                        self.popup = Some(Popup::Tasks(Kind::Test));
                    } else {
                        self.popup = Some(Popup::TestResults(i));
                        self.sheet = 0.;
                        self.previews = crate::preview::Previews::for_batch(&self.test_batches[i]);
                        self.result_action(i, "compareResults", k / 2 * 2)?;
                        self.result_action(i, "readResult", k + 1)?;
                    }
                } else if self.test_batches[i].rows.len() > 1
                    || self.test_batches[i].summary().active()
                {
                    self.popup = Some(Popup::TestResults(i));
                    self.previews = crate::preview::Previews::for_batch(&self.test_batches[i]);
                    self.result_action(i, "compareResults", 0)?;
                } else {
                    self.open_results(i);
                }
            }
            "record" | "finishedRecord" => {
                let list = if key == "record" {
                    &self.ui.records
                } else {
                    &self.ui.completed
                };
                let row = list.get(k).context("记录已更新")?.clone();
                if self.record_notice(&row) {
                    return Ok(());
                }
                let title = row.title.clone();
                let info = format!("{}  ·  {}", row.who, row.state);
                let msg = row.message.clone();
                self.form(("view", 0), &title, &info, "关闭", &[("*任务详情", msg)])?;
            }
            "unitFolders" | "unitClient" => {
                let unit = &self.data.units[k];
                let project = unit.project_dir(&self.root);
                let msg = if key == "unitFolders" {
                    format!(
                        "项目目录\r\n{}\r\n\r\n实例目录\r\n{}",
                        project.display(),
                        unit.home(&self.root).display()
                    )
                } else {
                    format!(
                        "{}\r\n\r\nCodex CLI\r\n{}",
                        self.desktop.client_label(unit),
                        codex::cli()
                            .map_or_else(|_| "未检测到".into(), |p| p.display().to_string())
                    )
                };
                self.form(
                    ("view", 0),
                    if key == "unitFolders" {
                        "工作目录"
                    } else {
                        "客户端"
                    },
                    &unit.profile.name.clone(),
                    "关闭",
                    &[("*本机信息", msg)],
                )?;
            }
            "unitCli" => {
                self.check_unit(k)?;
                let u = &self.data.units[k];
                if u.profile.launch_mode == InstanceLaunchMode::Cli && u.profile.last_pid.is_some()
                {
                    return self.focus_unit(k);
                }
                let id = self.data.account(k).context("请先绑定账号")?;
                let a = &self.data.accounts[id];
                ensure!(
                    !self.tasks.busy(&a.id) && !self.reserved(&a.id),
                    "请等待当前账号操作完成"
                );
                if u.profile.launch_mode == InstanceLaunchMode::Cli {
                    return self.handle(("run", k));
                }
                let cli = codex::cli()?;
                let route = self.data.route(u.proxy)?;
                ensure!(self.ui.terminal.is_none(), "请等待上一个 CLI 启动完成");
                let (tx, rx) = channel();
                let (u, a, root) = (u.clone(), a.clone(), self.root.clone());
                self.ui.terminal = Some(TerminalLaunch {
                    unit: u.profile.id.clone(),
                    account: a.id.clone(),
                    name: u.profile.name.clone(),
                    result: rx,
                    count: 0,
                });
                self.runtime.spawn_blocking(move || {
                    let _ = tx.send(
                        tokio::runtime::Handle::current()
                            .block_on(launch::terminal(&u, &a, &root, &cli, route)),
                    );
                });
                self.toast("正在核对当前账号并启动 CLI");
            }
            "tour" => self.show_tour(k)?,
            _ => bail!("未知工作台操作"),
        }
        Ok(())
    }
}
