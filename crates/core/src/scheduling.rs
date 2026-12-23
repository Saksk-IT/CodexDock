//! Scheduling has no process handles or clock reads. Native adapters supply
//! the jobs, profile reservations, current time and completion events.
use crate::quota::retry_seconds;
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Manual,
    Live,
    Pool,
}

/// Windows reserves a writable home at dispatch. Mac reserves both a
/// profile and its bound counterpart when adding the job to the queue.
#[derive(Clone, Copy)]
pub enum Policy {
    Independent,
    Linked,
}

impl Policy {
    pub fn has_room(self, kind: Kind, active: usize) -> bool {
        let limit = match (self, kind) {
            (Self::Independent, Kind::Login | Kind::Refresh | Kind::Verify) => 4,
            (Self::Independent, Kind::Wake | Kind::Test) => 2,
            (Self::Linked, Kind::Refresh | Kind::Test) => 3,
            _ => 1,
        };
        active < limit
    }

    pub fn accepts(self, kind: Kind, duplicate: bool, reserved: impl FnOnce() -> bool) -> bool {
        !duplicate && (matches!(self, Self::Independent) && kind != Kind::Refresh || !reserved())
    }
}

pub fn can_enqueue(kind: Kind, archived: bool, authorized: bool, observed: bool) -> bool {
    match kind {
        Kind::Refresh => authorized,
        _ => !archived && observed,
    }
}

pub trait Work: Clone {
    fn kind(&self) -> Kind;
    fn priority(&self) -> Priority {
        Priority::Manual
    }
}
#[derive(Clone)]
pub struct Task<J> {
    pub ticket: u64,
    pub id: String,
    pub job: J,
    cancelled: bool,
}

struct Lane<J> {
    ids: HashSet<String>,
    pending: VecDeque<Task<J>>,
    running: Vec<Task<J>>,
}

impl<J> Default for Lane<J> {
    fn default() -> Self {
        Self {
            ids: HashSet::new(),
            pending: VecDeque::new(),
            running: Vec::new(),
        }
    }
}

pub struct Queue<J> {
    next: u64,
    lanes: BTreeMap<Kind, Lane<J>>,
}

impl<J> Default for Queue<J> {
    fn default() -> Self {
        Self {
            next: 0,
            lanes: BTreeMap::new(),
        }
    }
}

impl<J: Work> Queue<J> {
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
    pub fn push(&mut self, id: String, job: J) -> Option<u64> {
        let kind = job.kind();
        if !Policy::Independent.accepts(kind, self.contains(kind, &id), || self.busy(&id)) {
            return None;
        }
        let lane = self.lanes.entry(kind).or_default();
        lane.ids.insert(id.clone());
        self.next += 1;
        let task = Task {
            ticket: self.next,
            id,
            job,
            cancelled: false,
        };
        // Don't make a live instance wait behind a large automatic pool scan.
        let pos = if task.job.priority() == Priority::Live {
            lane.pending
                .iter()
                .position(|t| t.job.priority() == Priority::Pool)
        } else {
            None
        };
        lane.pending.insert(pos.unwrap_or(lane.pending.len()), task);
        Some(self.next)
    }
    pub fn start(&mut self) -> Option<Task<J>> {
        let jobs = self.lanes.iter().flat_map(|(&kind, lane)| {
            let count = if Policy::Independent.has_room(kind, lane.running.len()) {
                lane.pending.len()
            } else {
                0
            };
            (0..count).map(move |index| ((kind, index), kind, lane.running.len()))
        });
        let (kind, pos) = select(Policy::Independent, jobs, |&(kind, index)| {
            let task = &self.lanes[&kind].pending[index];
            self.lanes
                .values()
                .any(|l| l.running.iter().any(|r| r.id == task.id))
        })?;
        let lane = self.lanes.get_mut(&kind)?;
        let task = lane.pending.remove(pos)?;
        lane.running.push(task.clone());
        Some(task)
    }
    /// The operation identifier, not the current lane position, owns the confirmation.
    pub fn pending_message(&self, kind: Kind, id: &str) -> Option<u64> {
        if !matches!(kind, Kind::Test | Kind::Wake) {
            return None;
        }
        self.lanes
            .get(&kind)?
            .pending
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.ticket)
    }
    pub fn cancel_pending_message(&mut self, ticket: u64) -> Option<Task<J>> {
        for kind in [Kind::Test, Kind::Wake] {
            let Some(lane) = self.lanes.get_mut(&kind) else {
                continue;
            };
            if let Some(pos) = lane.pending.iter().position(|t| t.ticket == ticket) {
                let task = lane.pending.remove(pos)?;
                lane.ids.remove(&task.id);
                return Some(task);
            }
        }
        None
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
    pub fn finish(&mut self, ticket: u64) -> Option<Task<J>> {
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

/// Select the first dispatchable job in the caller's established order.
/// Keep reserved-home checks lazy when a whole lane is full.
pub fn select<T>(
    policy: Policy,
    jobs: impl IntoIterator<Item = (T, Kind, usize)>,
    reserved: impl Fn(&T) -> bool,
) -> Option<T> {
    jobs.into_iter().find_map(|(job, kind, active)| {
        (policy.has_room(kind, active) && !reserved(&job)).then_some(job)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshGroup {
    Pool,
    Running,
}

#[derive(Clone, Copy, Debug)]
pub enum Retry {
    Periodic,
    Paused,
    After(f64),
    LegacyFailure,
}

pub fn due(periodic: bool, retry: Retry, now: f64) -> bool {
    match retry {
        Retry::Periodic => periodic,
        Retry::Paused => false,
        Retry::After(at) => now >= at,
        Retry::LegacyFailure => true,
    }
}

pub fn advance(last: &mut i64, interval: i64, now: i64) -> bool {
    if interval <= 0 || now.saturating_sub(*last) < interval {
        return false;
    }
    *last = now;
    true
}

pub fn failure(previous: u32, cap: u32) -> (u32, u32) {
    let count = previous.saturating_add(1).min(cap);
    (count, retry_seconds(count))
}

#[derive(Clone, Copy)]
pub struct RefreshSchedule {
    pub interval: f64,
    pub completed: Option<f64>,
    pub postponed: Option<f64>,
    pub retry: Retry,
}
impl RefreshSchedule {
    pub fn due(&self, now: f64) -> bool {
        self.interval > 0.
            && self.postponed.is_none_or(|t| now - t >= self.interval)
            && due(
                self.completed.is_none_or(|t| now - t >= self.interval),
                self.retry,
                now,
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Clone)]
    struct Job(Kind, Priority);
    impl Work for Job {
        fn kind(&self) -> Kind {
            self.0
        }
        fn priority(&self) -> Priority {
            self.1
        }
    }

    #[test]
    fn pending_cancel_cannot_cross_tickets_or_interrupt_an_active_job() {
        let mut q = Queue::default();
        let wake = Job(Kind::Wake, Priority::Manual);
        let old = q.push("a".into(), wake.clone()).unwrap();
        assert_eq!(q.pending_message(Kind::Wake, "a"), Some(old));
        assert_eq!(q.cancel_pending_message(old).unwrap().ticket, old);
        let new = q.push("a".into(), wake).unwrap();
        let login = q
            .push("b".into(), Job(Kind::Login, Priority::Manual))
            .unwrap();
        assert!(
            q.cancel_pending_message(old).is_none() && q.cancel_pending_message(login).is_none()
        );
        while q.start().is_some() {}
        assert!(q.cancel_pending_message(new).is_none() && q.busy("a"));
        assert_eq!(q.finish(new).unwrap().ticket, new);
    }
    #[test]
    fn profile_is_reserved_until_cancelled_worker_really_exits() {
        let mut q = Queue::default();
        let login = Job(Kind::Login, Priority::Manual);
        let old = q.push("a".into(), login.clone()).unwrap();
        assert_eq!(q.start().unwrap().ticket, old);
        q.cancel_login("a");
        let retry = q.push("a".into(), login).unwrap();
        assert!(q.start().is_none());
        assert!(q.finish(old).is_none());
        assert_eq!(q.start().unwrap().ticket, retry);
        assert!(q.finish(old).is_none());
        assert!(q.finish(retry).is_some() && q.idle());
    }

    #[test]
    fn live_first_and_saturated_lanes_do_not_block_other_kinds() {
        let mut q = Queue::default();
        q.push("a".into(), Job(Kind::Refresh, Priority::Pool));
        q.push("b".into(), Job(Kind::Refresh, Priority::Live));
        assert_eq!(q.start().unwrap().id, "b");
        let jobs = [(0, Kind::Test, 3), (1, Kind::Refresh, 2)];
        assert_eq!(select(Policy::Linked, jobs, |_| false), Some(1));
        assert_eq!(select(Policy::Linked, jobs, |&id| id == 1), None);
        assert!(!Policy::Linked.accepts(Kind::Test, false, || true));
        assert!(Policy::Independent.has_room(Kind::Refresh, 3));
        assert!(!Policy::Independent.has_room(Kind::Test, 2));
    }

    #[test]
    fn retries_do_not_bypass_pauses_or_postponement() {
        let mut timer = RefreshSchedule {
            interval: 60.,
            completed: Some(95.),
            postponed: None,
            retry: Retry::After(100.),
        };
        assert!(!timer.due(99.) && timer.due(100.));
        timer.postponed = Some(90.);
        assert!(!timer.due(149.) && timer.due(150.));
        timer.retry = Retry::Paused;
        assert!(!timer.due(1000.));
        assert!(due(false, Retry::LegacyFailure, 100.));
        assert_eq!(failure(4, 4), (4, 1800));
        assert_eq!(failure(u32::MAX, u32::MAX), (u32::MAX, 1800));
    }
}
