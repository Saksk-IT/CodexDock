//! The UI thread owns each receiver. Dropping a slot invalidates all work
//! for its old binding, including replies arriving after a process restart.
use super::QuotaBar;
use crate::{
    launch::{
        self,
        threads::{self, Thread},
    },
    model::{Model, Unit},
    upstream::InstanceLaunchMode,
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::mpsc::{channel, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use tokio::runtime::Runtime;
use uuid::Uuid;

const PERIOD: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(6);
const PARALLEL: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Source {
    pub number: i32,
    id: String,
    account: String,
    home: String,
    pid: u32,
    birth: u64,
}
impl Source {
    fn new(u: &Unit) -> Option<Self> {
        Some(Self {
            number: u.number,
            id: u.profile.id.clone(),
            account: u.bound()?.to_owned(),
            home: u.profile.user_data_dir.clone(),
            pid: u.profile.last_pid?,
            birth: u.birth,
        })
    }
    pub(super) fn matches(&self, u: &Unit) -> bool {
        self.number == u.number
            && self.id == u.profile.id
            && Some(self.account.as_str()) == u.bound()
            && self.home == u.profile.user_data_dir
            && Some(self.pid) == u.profile.last_pid
            && self.birth == u.birth
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub source: Source,
    pub thread: Uuid,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Feed {
    Cli,
    Disconnected,
    Checking,
    Unavailable,
    Ready(Vec<Thread>),
}
impl Feed {
    pub fn rows(&self) -> &[Thread] {
        match self {
            Self::Ready(rows) => rows,
            _ => &[],
        }
    }
    pub fn message(&self) -> &'static str {
        match self {
            Self::Cli => "命令行实例不支持桌面会话跳转",
            Self::Disconnected => "未连接，请保存工作后从工作台重启此实例",
            Self::Checking => "正在读取会话状态…",
            Self::Unavailable => "状态暂不可用，正在等待重试",
            Self::Ready(_) => "空闲，暂无运行中或最近结束的会话",
        }
    }
}

pub(super) struct Slot {
    pub source: Source,
    pub feed: Feed,
    pending: Option<Receiver<Option<Vec<Thread>>>>,
    next: Instant,
}

impl Slot {
    fn new(u: &Unit, now: Instant) -> Self {
        Self {
            source: Source::new(u).unwrap(),
            feed: Feed::Checking,
            pending: None,
            next: now,
        }
    }
    fn start(&mut self, m: &Model, i: usize, k: usize, root: &Path, runtime: &Runtime) {
        let unit = m.units[i].clone();
        let account = m.accounts[k].clone();
        let root = root.to_owned();
        let (tx, rx) = channel();
        self.pending = Some(rx);
        runtime.spawn_blocking(move || {
            let _ = tx.send(threads::monitor(&unit, &account, &root).ok());
        });
    }
    #[cfg(test)]
    pub(super) fn sample(u: &Unit, rows: Vec<Thread>) -> Self {
        Self {
            source: Source::new(u).unwrap(),
            feed: Feed::Ready(rows),
            pending: None,
            next: Instant::now(),
        }
    }
    fn replace(&mut self, feed: Feed) -> bool {
        if self.feed == feed {
            return false;
        }
        self.feed = feed;
        true
    }
    fn poll(&mut self, now: Instant) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Some(rows)) => Feed::Ready(rows),
            _ => Feed::Unavailable,
        };
        self.pending = None;
        self.next = now
            + if result == Feed::Unavailable {
                RETRY
            } else {
                PERIOD
            };
        self.replace(result)
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    pub slots: BTreeMap<i32, Slot>,
    jump: Option<Receiver<bool>>,
}

impl Monitor {
    fn tick(
        &mut self,
        m: &Model,
        root: &Path,
        runtime: &Runtime,
        busy: impl Fn(&str) -> bool,
    ) -> bool {
        let now = Instant::now();
        let old = self.slots.len();
        self.slots
            .retain(|_, slot| m.units.iter().any(|u| slot.source.matches(u)));
        let mut dirty = old != self.slots.len();
        let mut due = Vec::new();
        let mut active = 0;
        for (i, u) in m.units.iter().enumerate() {
            if u.profile.last_pid.is_none() {
                continue;
            }
            let Some(k) = m.account(i) else { continue };
            let slot = self.slots.entry(u.number).or_insert_with(|| {
                dirty = true;
                Slot::new(u, now)
            });
            let blocked = if u.profile.launch_mode == InstanceLaunchMode::Cli {
                Some(Feed::Cli)
            } else if u.process_issue.is_some() {
                Some(Feed::Unavailable)
            } else if !launch::connected(u) {
                Some(Feed::Disconnected)
            } else if busy(&u.profile.id) {
                Some(Feed::Checking)
            } else {
                None
            };
            if let Some(feed) = blocked {
                slot.pending = None;
                slot.next = now;
                dirty |= slot.replace(feed);
                continue;
            }
            dirty |= slot.poll(now);
            if slot.pending.is_some() {
                active += 1;
            } else if now >= slot.next {
                due.push((slot.next, i, k));
            }
        }
        due.sort_unstable();
        for (_, i, k) in due.into_iter().take(PARALLEL.saturating_sub(active)) {
            let slot = self.slots.get_mut(&m.units[i].number).unwrap();
            slot.start(m, i, k, root, runtime);
        }
        dirty
    }
    pub fn jump(&mut self, target: Target, m: &Model, root: &Path, runtime: &Runtime) {
        if self.jump.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.jump = Some(rx);
        let Some((i, unit)) = m
            .units
            .iter()
            .enumerate()
            .find(|(_, u)| target.source.matches(u))
        else {
            return;
        };
        let Some(k) = m.account(i) else { return };
        let valid = m.monitor_sessions()
            && unit.profile.launch_mode == InstanceLaunchMode::App
            && unit.process_issue.is_none()
            && self.slots.get(&unit.number).is_some_and(|s| {
                s.source == target.source && s.feed.rows().iter().any(|r| r.id == target.thread)
            });
        if !valid {
            return;
        }
        let (unit, account, root) = (unit.clone(), m.accounts[k].clone(), root.to_owned());
        runtime.spawn_blocking(move || {
            let _ = tx.send(threads::open(&unit, &account, &root, target.thread).is_ok());
        });
    }
    fn jump_failed(&mut self) -> bool {
        let Some(rx) = &self.jump else { return false };
        let result = rx.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return false;
        }
        self.jump = None;
        !matches!(result, Ok(true))
    }
}

// Reuse the taskbar feed when enabled. Otherwise watch only the open
// progress dialog, without populating any taskbar slots or jump targets.
#[derive(Default)]
pub(crate) struct ProgressWatch(Option<Slot>);

impl ProgressWatch {
    pub fn read<'a>(
        &'a mut self,
        bar: &'a QuotaBar,
        m: &Model,
        i: usize,
        root: &Path,
        runtime: &Runtime,
    ) -> Option<&'a [Thread]> {
        let u = &m.units[i];
        let slot = if m.monitor_sessions() {
            self.0 = None;
            bar.monitor
                .slots
                .get(&u.number)
                .filter(|s| s.source.matches(u))?
        } else {
            if self.0.as_ref().is_some_and(|s| !s.source.matches(u)) {
                self.0 = None;
            }
            let k = m.account(i)?;
            let now = Instant::now();
            let slot = self.0.get_or_insert_with(|| Slot::new(u, now));
            slot.poll(now);
            if slot.pending.is_none() && now >= slot.next {
                slot.start(m, i, k, root, runtime);
            }
            slot
        };
        match &slot.feed {
            Feed::Ready(rows) => Some(rows),
            _ => None,
        }
    }
}

impl QuotaBar {
    pub(crate) fn watch(
        &mut self,
        m: &Model,
        root: &Path,
        runtime: &Runtime,
        busy: impl Fn(&str) -> bool,
    ) -> bool {
        if !m.monitor_sessions() {
            if !self.monitor.slots.is_empty() {
                self.monitor = Monitor::default();
                self.redraw();
            }
            return false;
        }
        if self.monitor.tick(m, root, runtime, busy) {
            self.layout = None;
        }
        self.monitor.jump_failed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::account;

    #[test]
    fn independent_of_auto_recovery_and_resets_on_process_or_binding_change() {
        let mut m = Model::fresh();
        m.accounts.push(account(0));
        m.assign(0, Some(0)).unwrap();
        m.units[0].profile.last_pid = Some(91);
        m.units[0].birth = 4;
        m.taskbar_quota = true;
        assert!(!m.needs_desktop_link(0));
        m.taskbar_sessions = true;
        assert!(m.needs_desktop_link(0));
        assert!(!m.rule(0).batch(&m.units[0]));
        let source = Source::new(&m.units[0]).unwrap();
        let mut wrong = m.units[0].clone();
        wrong.profile.bind_account_id = Some("different".into());
        assert!(!source.matches(&wrong));
        let mut mon = Monitor::default();
        let tmp = crate::tests::Sandbox::new();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        assert!(mon.tick(&m, &tmp.0, &runtime, |_| false));
        assert_eq!(mon.slots[&1].feed, Feed::Disconnected);
        let (tx, rx) = channel();
        mon.slots.get_mut(&1).unwrap().pending = Some(rx);
        m.units[0].birth += 1;
        assert!(mon.tick(&m, &tmp.0, &runtime, |_| false));
        assert!(tx.send(Some(vec![])).is_err());
        assert_ne!(mon.slots[&1].source, source);
        mon.jump(
            Target {
                source,
                thread: Uuid::new_v4(),
            },
            &m,
            &tmp.0,
            &runtime,
        );
        assert!(mon.jump_failed());
        m.taskbar_sessions = false;
        m.global.multi = true;
        m.global.auto_resume = true;
        assert!(m.needs_desktop_link(0));
        assert!(!m.monitor_sessions());
        m.units[0].profile.launch_mode = InstanceLaunchMode::Cli;
        m.taskbar_sessions = true;
        assert!(!m.needs_desktop_link(0));
        mon.tick(&m, &tmp.0, &runtime, |_| false);
        assert_eq!(mon.slots[&1].feed, Feed::Cli);
        m.units[0].stopped();
        assert!(mon.tick(&m, &tmp.0, &runtime, |_| false));
        assert!(mon.slots.is_empty());
    }

    #[test]
    fn read_failure_is_not_idle_and_backs_off() {
        let mut m = Model::fresh();
        m.accounts.push(account(0));
        m.assign(0, Some(0)).unwrap();
        m.units[0].profile.last_pid = Some(97);
        let mut slot = Slot::sample(&m.units[0], vec![]);
        let now = Instant::now();
        let (tx, rx) = channel();
        slot.pending = Some(rx);
        assert!(!slot.poll(now));
        tx.send(None).unwrap();
        assert!(slot.poll(now));
        assert_eq!(slot.feed, Feed::Unavailable);
        assert_eq!(slot.next, now + RETRY);
        let (tx, rx) = channel();
        slot.pending = Some(rx);
        tx.send(Some(vec![])).unwrap();
        assert!(slot.poll(now));
        assert_eq!(slot.feed, Feed::Ready(vec![]));
        assert_eq!(slot.next, now + PERIOD);
    }
}
