//! Per-kind process limits. Only operations sharing a writable CODEX_HOME
//! exclude each other. Completion belongs to a ticket, never a list index.
use crate::{codex::Job, model::RefreshGroup};
use std::collections::{BTreeMap, HashSet, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Login,
    Verify,
    Local,
    Redeem,
    Wake,
    Test,
    Refresh,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Login => "授权",
            Self::Verify => "校验",
            Self::Local => "本机",
            Self::Redeem => "用卡",
            Self::Wake => "唤醒",
            Self::Test => "测试",
            Self::Refresh => "刷新",
        }
    }
    fn limit(self) -> usize {
        match self {
            Self::Login | Self::Refresh | Self::Verify => 4,
            Self::Wake | Self::Test => 2,
            _ => 1,
        }
    }
}

impl Job {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Login => Kind::Login,
            Self::Local => Kind::Local,
            Self::Verify => Kind::Verify,
            Self::Refresh | Self::AutoRefresh(_) => Kind::Refresh,
            Self::Redeem(_) => Kind::Redeem,
            Self::Message { test: None, .. } => Kind::Wake,
            Self::Message { .. } => Kind::Test,
        }
    }
}

#[derive(Clone)]
pub struct Task {
    pub ticket: u64,
    pub id: String,
    pub job: Job,
    cancelled: bool,
}

#[derive(Default)]
struct Lane {
    ids: HashSet<String>,
    pending: VecDeque<Task>,
    running: Vec<Task>,
}

#[derive(Default)]
pub struct Tasks {
    next: u64,
    lanes: BTreeMap<Kind, Lane>,
}

impl Tasks {
    pub fn idle(&self) -> bool {
        self.lanes
            .values()
            .all(|q| q.running.is_empty() && q.pending.is_empty())
    }
    pub fn contains(&self, kind: Kind, id: &str) -> bool {
        self.lanes.get(&kind).is_some_and(|q| q.ids.contains(id))
    }
    pub fn busy(&self, id: &str) -> bool {
        self.lanes
            .values()
            .any(|q| q.ids.contains(id) || q.running.iter().any(|t| t.cancelled && t.id == id))
    }
    pub fn counts(&self) -> impl Iterator<Item = (Kind, usize, usize)> + '_ {
        self.lanes.iter().filter_map(|(&kind, lane)| {
            let active = lane.running.iter().filter(|t| !t.cancelled).count();
            (!lane.ids.is_empty()).then_some((kind, active, lane.pending.len()))
        })
    }
    pub fn list(&self, kind: Kind) -> impl Iterator<Item = (&str, bool)> {
        self.lanes.get(&kind).into_iter().flat_map(|lane| {
            lane.running
                .iter()
                .filter(|t| !t.cancelled)
                .map(|t| (t.id.as_str(), true))
                .chain(lane.pending.iter().map(|t| (t.id.as_str(), false)))
        })
    }
    pub fn push(&mut self, id: String, job: Job) -> Option<u64> {
        let kind = job.kind();
        if kind == Kind::Refresh && self.busy(&id) {
            return None;
        }
        let lane = self.lanes.entry(kind).or_default();
        if !lane.ids.insert(id.clone()) {
            return None;
        }
        self.next += 1;
        let task = Task {
            ticket: self.next,
            id,
            job,
            cancelled: false,
        };
        // Don't make a live instance wait behind a large automatic pool scan.
        let pos = if matches!(task.job, Job::AutoRefresh(RefreshGroup::Running)) {
            lane.pending
                .iter()
                .position(|t| matches!(t.job, Job::AutoRefresh(RefreshGroup::Pool)))
        } else {
            None
        };
        lane.pending.insert(pos.unwrap_or(lane.pending.len()), task);
        Some(self.next)
    }
    pub fn start(&mut self) -> Option<Task> {
        let (kind, pos) = self.lanes.iter().find_map(|(&kind, lane)| {
            if lane.running.len() >= kind.limit() {
                return None;
            }
            lane.pending
                .iter()
                .position(|t| {
                    !self
                        .lanes
                        .values()
                        .any(|l| l.running.iter().any(|r| r.id == t.id))
                })
                .map(|pos| (kind, pos))
        })?;
        let lane = self.lanes.get_mut(&kind)?;
        let task = lane.pending.remove(pos)?;
        lane.running.push(task.clone());
        Some(task)
    }
    pub fn cancel_login(&mut self, id: &str) {
        if let Some(lane) = self.lanes.get_mut(&Kind::Login) {
            lane.pending.retain(|t| t.id != id);
            lane.ids.remove(id);
            // A retry must wait for this profile's old worker to exit.
            for task in lane.running.iter_mut().filter(|t| t.id == id) {
                task.cancelled = true;
            }
        }
    }
    pub fn finish(&mut self, ticket: u64) -> Option<Task> {
        for lane in self.lanes.values_mut() {
            if let Some(index) = lane.running.iter().position(|t| t.ticket == ticket) {
                let task = lane.running.swap_remove(index);
                if task.cancelled {
                    return None;
                }
                lane.ids.remove(&task.id);
                return Some(task);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn message(wake: bool) -> Job {
        Job::Message {
            label: String::new(),
            prompt: String::new(),
            test: (!wake).then(|| crate::model::TestSettings::new("test", "high").unwrap()),
        }
    }
    #[test]
    fn saturated_refresh_does_not_block_other_kinds_and_results_can_reorder() {
        let mut tasks = Tasks::default();
        for i in 0..8 {
            let job = if i % 2 == 0 {
                Job::Refresh
            } else {
                Job::AutoRefresh(RefreshGroup::Pool)
            };
            assert!(tasks.push(i.to_string(), job).is_some());
            assert!(tasks.push(i.to_string(), Job::Refresh).is_none());
            assert!(tasks
                .push(i.to_string(), Job::AutoRefresh(RefreshGroup::Running))
                .is_none());
        }
        let mut running = std::iter::from_fn(|| tasks.start()).collect::<Vec<_>>();
        assert_eq!(running.len(), 4);
        for (id, job) in [
            ("auth", Job::Login),
            ("wake", message(true)),
            ("test", message(false)),
            ("switch", Job::Verify),
            ("card", Job::Redeem(String::new())),
            ("", Job::Local),
        ] {
            tasks.push(id.into(), job);
            let task = tasks.start().unwrap();
            assert_eq!(task.id, id);
            running.push(task);
        }
        assert_eq!(tasks.counts().count(), 7);
        for task in running.iter().rev() {
            assert_eq!(tasks.finish(task.ticket).unwrap().id, task.id);
            assert!(tasks.finish(task.ticket).is_none());
        }
        assert_eq!(tasks.counts().collect::<Vec<_>>(), [(Kind::Refresh, 0, 4)]);
    }
    #[test]
    fn profile_exclusion_and_cancelled_attempt_cannot_steal_retry() {
        let mut tasks = Tasks::default();
        tasks.push("a".into(), Job::Refresh);
        let refresh = tasks.start().unwrap();
        tasks.push("a".into(), Job::Login);
        tasks.push("a".into(), message(false));
        tasks.push("b".into(), message(false));
        let b = tasks.start().unwrap();
        assert_eq!(b.id, "b");
        assert!(tasks.start().is_none());
        tasks.cancel_login("a");
        tasks.finish(refresh.ticket);
        let test = tasks.start().unwrap();
        assert_eq!(test.job.kind(), Kind::Test);
        tasks.finish(test.ticket);
        tasks.push("a".into(), Job::Login);
        let first = tasks.start().unwrap();
        tasks.cancel_login("a");
        tasks.push("a".into(), Job::Login);
        assert!(tasks.start().is_none());
        assert!(tasks.finish(first.ticket).is_none());
        let retry = tasks.start().unwrap();
        assert_ne!(retry.ticket, first.ticket);
        assert!(tasks.finish(first.ticket).is_none());
        assert!(tasks.busy("a"));
        tasks.finish(retry.ticket);
        tasks.finish(b.ticket);
        assert!(tasks.idle());
    }
    #[test]
    fn login_cancellation_only_releases_its_own_slot() {
        let mut tasks = Tasks::default();
        let tickets =
            ["a", "b", "c", "d", "e", "f"].map(|id| tasks.push(id.into(), Job::Login).unwrap());
        for ticket in &tickets[..4] {
            assert_eq!(tasks.start().unwrap().ticket, *ticket);
        }
        assert!(tasks.start().is_none());
        tasks.cancel_login("e");
        tasks.cancel_login("b");
        let retry = tasks.push("b".into(), Job::Login).unwrap();
        assert!(tasks.push("c".into(), Job::Login).is_none());
        assert!(tasks.finish(tickets[1]).is_none());
        assert_eq!(tasks.start().unwrap().ticket, tickets[5]);
        assert_eq!(tasks.finish(tickets[2]).unwrap().id, "c");
        assert_eq!(tasks.start().unwrap().ticket, retry);
        assert!(tasks.finish(tickets[1]).is_none());
        for ticket in [retry, tickets[5], tickets[0], tickets[3]] {
            assert!(tasks.finish(ticket).is_some());
        }
        assert!(tasks.idle());
    }
}
