//! Session recovery rules. The adapters prove ownership, path and turn identity
//! and supply only the fields used to make a decision. No message text is needed.
use std::collections::HashMap;

pub mod continuity;

pub const DEFAULT_PARALLEL: u8 = 5;
pub const SWITCH_COUNTDOWN: u8 = 8;
pub const MAX_PARALLEL: u8 = 10;

pub fn parallel(requested: u8) -> u8 {
    requested.clamp(1, MAX_PARALLEL)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TieBreak {
    ProjectNumber,
    InputOrder,
}

/// One session per project in each round. Keep the original index even
/// when a caller filters out existing jobs before building the queue.
pub fn order(rows: impl IntoIterator<Item = (usize, usize)>, ties: TieBreak) -> Vec<usize> {
    let mut counts = HashMap::new();
    let mut keys = Vec::new();
    for (index, project) in rows {
        let round = counts.entry(project).or_insert(0usize);
        let rank = match ties {
            TieBreak::ProjectNumber => project,
            TieBreak::InputOrder => index,
        };
        keys.push((*round, rank, index));
        *round += 1;
    }
    keys.sort_unstable();
    keys.into_iter().map(|(_, _, index)| index).collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Blocker {
    Directory,
    Limit,
}

pub fn blocker(busy: usize, limit: usize, directory_busy: bool) -> Option<Blocker> {
    if directory_busy {
        Some(Blocker::Directory)
    } else if busy >= limit {
        Some(Blocker::Limit)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Turn {
    Waiting,
    Running,
    Quota,
    Failed,
    Completed,
    Interrupted,
    Cancelled,
    Missing,
    Unknown,
}

/// A rate limit alone is not evidence of exhausted quota. Some older
/// clients return that error even for non-quota throttling.
pub fn inspect(
    active: bool,
    waiting: bool,
    has_turn: bool,
    status: Option<&str>,
    error: Option<&str>,
    confirmed_empty: bool,
) -> Turn {
    match status {
        _ if active && waiting => Turn::Waiting,
        Some("inProgress") if active && has_turn => Turn::Running,
        _ if active => Turn::Unknown,
        Some("failed")
            if error == Some("usageLimitExceeded")
                || confirmed_empty && error == Some("rateLimitExceeded") =>
        {
            Turn::Quota
        }
        Some("failed") => Turn::Failed,
        Some("completed") => Turn::Completed,
        Some("interrupted") => Turn::Interrupted,
        Some("cancelled" | "canceled") => Turn::Cancelled,
        None if !has_turn => Turn::Missing,
        _ => Turn::Unknown,
    }
}

/// A quota failure outside the observed launch cannot authorize a new send.
pub fn in_window(ended: Option<i64>, started: i64, now: i64) -> bool {
    ended.is_some_and(|at| (started..=now).contains(&at))
}

/// Evidence for one native session at the time of inspection. Callers still
/// recheck the actual directory, current turn, ownership and policy at dispatch.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Review {
    pub active: bool,
    pub excluded: bool,
    pub claimed: bool,
    pub selected: bool,
    pub cancelled: bool,
    pub can_pause: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum Decision {
    Skip,
    Resume,
    Pause,
    Approval,
    Unknown,
    Running,
    Excluded,
    Claimed,
    ActiveExcluded,
    ActiveClaimed,
}

impl Review {
    pub fn decide(self, turn: Turn) -> Decision {
        let busy = self.active || matches!(turn, Turn::Running | Turn::Waiting);
        if self.excluded {
            return if busy {
                Decision::ActiveExcluded
            } else {
                Decision::Excluded
            };
        }
        if self.claimed {
            return if busy {
                Decision::ActiveClaimed
            } else {
                Decision::Claimed
            };
        }
        match turn {
            Turn::Waiting => Decision::Approval,
            Turn::Unknown => Decision::Unknown,
            Turn::Running if self.can_pause && self.selected && !self.cancelled => Decision::Pause,
            Turn::Running => Decision::Running,
            _ if self.active => Decision::Unknown,
            Turn::Quota if self.selected && !self.cancelled => Decision::Resume,
            _ => Decision::Skip,
        }
    }
}

/// A stored in-flight send does not confer ownership on a new process.
/// The native journal can keep pending work only if it still has proof that
/// no dispatch started. A completed entry is never rewritten on restart.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Delivery {
    Queued,
    Sending,
    Submitted,
    Running,
    Waiting,
    Terminal,
    Done,
    Unknown,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OnClose {
    Keep,
    Cancel,
    Recheck,
}

impl Delivery {
    pub fn owned(self) -> bool {
        matches!(self, Self::Submitted | Self::Running | Self::Waiting)
    }

    pub fn stoppable(self) -> bool {
        self == Self::Queued || self.owned()
    }

    pub fn active(self) -> bool {
        self == Self::Sending || self.owned()
    }

    pub fn on_close(self, queued: OnClose) -> OnClose {
        match self {
            Self::Queued => queued,
            _ if self.active() => OnClose::Recheck,
            _ => OnClose::Keep,
        }
    }
}

// A successful turn/start only acknowledges submission. Once the matching
// turn is running, the worker stays attached for stops and the final result.
#[derive(Default, Clone, Copy, Eq, PartialEq)]
#[repr(C)]
pub struct BatchProgress {
    pub dispatching: bool,
    pub paused: bool,
    pub stopping: bool,
    pub queued: usize,
    pub sending: usize,
    pub submitted: usize,
    pub running: usize,
    pub waiting: usize,
    pub done: usize,
    pub unknown: usize,
    pub failed: usize,
    pub stopped: usize,
}

impl BatchProgress {
    pub fn pending(self) -> usize {
        self.queued + self.sending + self.submitted
    }

    pub fn tracking(self) -> bool {
        self.dispatching && self.pending() == 0 && self.running + self.waiting > 0
    }

    pub fn can_yield(self) -> bool {
        self.dispatching
            && !self.stopping
            && !self.paused
            && self.sending + self.submitted + self.waiting == 0
    }

    pub fn restored(self) -> bool {
        self.tracking() && !self.stopping && self.failed + self.unknown + self.stopped == 0
    }

    pub fn record(&mut self, step: Delivery) {
        match step {
            Delivery::Queued => self.queued += 1,
            Delivery::Sending => self.sending += 1,
            Delivery::Submitted => self.submitted += 1,
            Delivery::Running => self.running += 1,
            Delivery::Waiting => self.waiting += 1,
            Delivery::Done => self.done += 1,
            Delivery::Unknown => self.unknown += 1,
            Delivery::Failed => self.failed += 1,
            Delivery::Stopped => self.stopped += 1,
            Delivery::Terminal => {}
        }
    }
}

/// Only an instance's own verified workspace may bypass the repository check.
pub fn resume_args(id: &str, instance_project: bool) -> Vec<&str> {
    let mut args = vec!["exec", "resume", "--json"];
    if instance_project {
        args.push("--skip-git-repo-check");
    }
    args.extend([id, "-"]);
    args
}

/// Only these transitions leave the CLI adapter. Never forward tool data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    Other,
    Matched,
    WrongThread,
    Waiting,
    Running,
    Completed,
    Failed,
}

pub struct Resume<'a> {
    thread: &'a str,
    matched: bool,
    completed: bool,
}

impl<'a> Resume<'a> {
    pub fn new(thread: &'a str) -> Self {
        Self {
            thread,
            matched: false,
            completed: false,
        }
    }

    pub fn matched(&self) -> bool {
        self.matched
    }
    pub fn completed(&self) -> bool {
        self.completed
    }

    /// The caller must abort on WrongThread and Failed. Completion without
    /// a matching thread.started is never a success.
    pub fn event(&mut self, event: &serde_json::Value) -> Progress {
        match event["type"].as_str() {
            Some("thread.started") => {
                if event["thread_id"] != self.thread {
                    return Progress::WrongThread;
                }
                self.matched = true;
                Progress::Matched
            }
            Some("turn.failed") => Progress::Failed,
            _ if !self.matched => Progress::Other,
            Some("item.started")
                if matches!(
                    event["item"]["type"].as_str(),
                    Some("request_user_input" | "approval_request")
                ) =>
            {
                Progress::Waiting
            }
            Some("turn.started" | "item.started" | "item.completed") => Progress::Running,
            Some("turn.completed") => {
                self.completed = true;
                Progress::Completed
            }
            _ => Progress::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fair_rounds_keep_both_native_orderings() {
        let rows = [(1, 2), (2, 5), (4, 5), (6, 2), (7, 5)];
        assert_eq!(order(rows, TieBreak::ProjectNumber), [1, 2, 6, 4, 7]);
        assert_eq!(order(rows, TieBreak::InputOrder), [1, 2, 4, 6, 7]);
        assert!(order([], TieBreak::InputOrder).is_empty());
        assert_eq!([0, 1, 5, 10, 255].map(parallel), [1, 1, 5, 10, 10]);
        assert_eq!(blocker(2, 2, true), Some(Blocker::Directory));
        assert_eq!(blocker(2, 2, false), Some(Blocker::Limit));
        assert_eq!(blocker(1, 2, false), None);
    }

    #[test]
    fn never_retry_an_active_unknown_or_unconfirmed_turn() {
        let status = Some("failed");
        let usage = Some("usageLimitExceeded");
        let rate = Some("rateLimitExceeded");
        assert_eq!(
            inspect(true, true, true, status, usage, true),
            Turn::Waiting
        );
        assert_eq!(
            inspect(true, false, true, status, usage, true),
            Turn::Unknown
        );
        assert_eq!(
            inspect(false, false, true, status, rate, false),
            Turn::Failed
        );
        assert_eq!(inspect(false, false, true, status, rate, true), Turn::Quota);
        assert_eq!(
            inspect(false, false, true, status, usage, false),
            Turn::Quota
        );
        assert_eq!(
            inspect(false, false, false, None, usage, true),
            Turn::Missing
        );
        assert_eq!(
            inspect(false, false, true, Some("inProgress"), None, true),
            Turn::Unknown
        );
    }

    #[test]
    fn stream_requires_matching_thread_before_completion() {
        use serde_json::json;
        assert_eq!(
            resume_args("t", false),
            ["exec", "resume", "--json", "t", "-"]
        );
        assert_eq!(resume_args("t", true)[3], "--skip-git-repo-check");
        let mut stream = Resume::new("t");
        let done = json!({"type": "turn.completed"});
        assert_eq!(stream.event(&done), Progress::Other);
        assert!(!stream.completed());
        assert_eq!(
            stream.event(&json!({"type":"thread.started","thread_id":"other"})),
            Progress::WrongThread
        );
        assert!(!stream.matched());
        let mut stream = Resume::new("t");
        assert_eq!(
            stream.event(&json!({"type":"thread.started","thread_id":"t"})),
            Progress::Matched
        );
        assert_eq!(
            stream.event(&json!({"type":"item.started","item":{"type":"approval_request"}})),
            Progress::Waiting
        );
        assert_eq!(
            stream.event(&json!({"type":"item.completed"})),
            Progress::Running
        );
        assert_eq!(stream.event(&done), Progress::Completed);
        assert!(stream.completed());
        assert_eq!(
            Resume::new("a").event(&json!({"type":"turn.failed"})),
            Progress::Failed
        );
    }
}
