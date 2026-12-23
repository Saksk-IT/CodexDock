//! Transient navigation and read-only snapshots for the native workbench.
use super::*;
use crate::launch::threads::{self, Thread};
use std::path::Path;

pub const TASKS: usize = 7;
pub const SESSIONS: usize = 8;
pub const DETAIL: usize = 9;
pub const SETTINGS: usize = 10;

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
}

#[derive(Default)]
pub struct Workbench {
    pub collapsed: bool,
    pub(super) terminal: Option<TerminalLaunch>,
    pub list: bool,
    pub filter: usize,
    pub search: String,
    pub tab: usize,
    pub rail_start: usize,
    pub tour: Option<usize>,
    before_tour: Option<bool>,
    pub settings_tab: usize,
    pub rules_open: bool,
    pub recovery_checked: bool,
    pub recent: Vec<Recent>,
    pub loading: bool,
    pub unreadable: usize,
    read: Option<Receiver<(Vec<Recent>, usize)>>,
    pub records: Vec<Record>,
    pub tests: Vec<crate::store::TestSummary>,
    pub expanded_test: Option<TestBatch>,
    pub completed: Vec<Record>,
    pub task_filter: usize,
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
            list: root.join("overview-list").is_file(),

            ..Self::default()
        }
    }
    pub fn poll(&mut self) -> bool {
        let Some(read) = &self.read else { return false };
        let (rows, failed) = match read.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(_) => (vec![], 1),
        };
        self.recent = rows;
        self.unreadable = failed;
        self.loading = false;
        self.read = None;
        true
    }
    pub fn reset_sessions(&mut self) {
        self.recent.clear();
        self.read = None;
        self.loading = false;
        self.unreadable = 0;
    }
}

impl App {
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
        self.ui.terminal = None;
        let state = if result.is_ok() {
            "已完成"
        } else {
            "失败"
        };
        let message = match result {
            Ok(()) => format!("{name} · 已在当前工作目录启动 CLI"),
            Err(error) => format!("{name} · 无法启动 CLI，{error}"),
        };
        self.ui.completed.insert(
            0,
            Record {
                stamp: now(),
                title: "启动 CLI".into(),
                who: name,
                state,
                message: message.clone(),
            },
        );
        self.ui.completed.truncate(100);
        self.toast(message);
        true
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
            "readSessions" => self.read_sessions(),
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
                let row = list.get(k).context("记录已更新")?;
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
