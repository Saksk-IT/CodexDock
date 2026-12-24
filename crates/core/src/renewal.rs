//! Renew expired logins in the background, a few accounts at a time. Hosts run
//! each attempt and report its result. No credentials pass through here.
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Give a step that needs the user this long to clear before moving on.
const MANUAL_GRACE: i64 = 10;
/// Stagger sign-ins, whatever the number running at the same time.
const GAP: i64 = 3;
/// The host's sign-in lanes set the upper bound.
pub const MAX_PARALLEL: usize = 4;
const RETRY: i64 = 30 * 60;
/// A login that keeps expiring is usually shared with another device. Signing
/// in again at once would only make the two copies revoke each other.
const COOLDOWN: i64 = 6 * 60 * 60;
const MAX_FAILURES: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Batch,
    Automatic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The page asked for something only the user can do.
    Manual,
    /// The site or the identity check refused this account.
    Refused,
    /// The network, the browser or a deadline. Worth another try later.
    Failed,
}

/// Saved with the account, so a restart cannot repeat a refused sign-in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub at: i64,
    pub failures: u32,
    pub blocked: bool,
}

impl History {
    /// Whether an expired account may be signed in without being asked again.
    pub fn allows(&self, now: i64) -> bool {
        let wait = if self.failures > 0 { RETRY } else { COOLDOWN };
        !self.blocked && (self.at == 0 || now < self.at || now - self.at >= wait)
    }
    pub fn record(&mut self, outcome: Outcome, now: i64) {
        self.at = now;
        match outcome {
            Outcome::Done => {
                self.failures = 0;
                self.blocked = false;
            }
            Outcome::Manual | Outcome::Refused => self.blocked = true,
            Outcome::Failed => {
                self.failures += 1;
                self.blocked = self.failures >= MAX_FAILURES;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub total: usize,
    pub done: usize,
    pub manual: usize,
    pub failed: usize,
}

#[derive(Debug)]
struct Current {
    id: String,
    source: Source,
    manual_since: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Finished {
    pub source: Source,
    /// Present once the last account of a batch has finished.
    pub summary: Option<Summary>,
}

#[derive(Debug, Default)]
pub struct Queue {
    pending: VecDeque<(String, Source)>,
    running: Vec<Current>,
    batch: Summary,
    ready_at: i64,
}

impl Queue {
    pub fn idle(&self) -> bool {
        self.pending.is_empty() && self.running.is_empty()
    }
    pub fn running(&self) -> impl Iterator<Item = &str> {
        self.running.iter().map(|c| c.id.as_str())
    }
    pub fn is_running(&self, id: &str) -> bool {
        self.running().any(|other| other == id)
    }
    pub fn contains(&self, id: &str) -> bool {
        self.is_running(id) || self.pending.iter().any(|(other, _)| other == id)
    }
    /// Finished and total accounts of the batch in progress.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let b = &self.batch;
        (b.total > 0).then_some((b.done + b.manual + b.failed, b.total))
    }
    /// A chosen account goes ahead of automatic ones. False if already listed.
    pub fn add(&mut self, id: &str, source: Source) -> bool {
        if self.is_running(id) {
            return false;
        }
        if let Some(i) = self.pending.iter().position(|(other, _)| other == id) {
            if source == Source::Automatic || self.pending[i].1 == Source::Batch {
                return false;
            }
            self.pending.remove(i);
        }
        let at = match source {
            Source::Batch => {
                self.batch.total += 1;
                self.pending
                    .iter()
                    .position(|(_, other)| *other == Source::Automatic)
            }
            Source::Automatic => None,
        };
        self.pending
            .insert(at.unwrap_or(self.pending.len()), (id.into(), source));
        true
    }
    pub fn start(&mut self, parallel: usize, now: i64) -> Option<(String, Source)> {
        if self.running.len() >= parallel.clamp(1, MAX_PARALLEL)
            || (now < self.ready_at && self.ready_at - now <= GAP)
        {
            return None;
        }
        let (id, source) = self.pending.pop_front()?;
        self.ready_at = now + GAP;
        self.running.push(Current {
            id: id.clone(),
            source,
            manual_since: None,
        });
        Some((id, source))
    }
    /// True once a running attempt should be left to the user.
    pub fn needs_user(&mut self, id: &str, manual: bool, now: i64) -> bool {
        let Some(current) = self.running.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        if !manual {
            current.manual_since = None;
            return false;
        }
        now - *current.manual_since.get_or_insert(now) >= MANUAL_GRACE
    }
    pub fn finish(&mut self, id: &str, outcome: Outcome, now: i64) -> Option<Finished> {
        let current = self.take(id)?;
        self.ready_at = now + GAP;
        if current.source == Source::Batch {
            match outcome {
                Outcome::Done => self.batch.done += 1,
                Outcome::Manual => self.batch.manual += 1,
                Outcome::Refused | Outcome::Failed => self.batch.failed += 1,
            }
        }
        Some(Finished {
            source: current.source,
            summary: self.close_batch(),
        })
    }
    fn take(&mut self, id: &str) -> Option<Current> {
        let i = self.running.iter().position(|c| c.id == id)?;
        Some(self.running.remove(i))
    }
    /// The user took over or cancelled this account. It leaves the totals.
    pub fn release(&mut self, id: &str, now: i64) -> Option<Finished> {
        let source = if let Some(current) = self.take(id) {
            self.ready_at = now + GAP;
            current.source
        } else {
            let i = self.pending.iter().position(|(other, _)| other == id)?;
            self.pending.remove(i)?.1
        };
        if source == Source::Batch {
            self.batch.total -= 1;
        }
        Some(Finished {
            source,
            summary: self.close_batch(),
        })
    }
    /// Drop everything from one source. Returns the attempts to cancel.
    pub fn stop(&mut self, source: Source, now: i64) -> Vec<String> {
        self.pending.retain(|(_, other)| *other != source);
        let (stopped, running) = std::mem::take(&mut self.running)
            .into_iter()
            .partition::<Vec<_>, _>(|c| c.source == source);
        self.running = running;
        if !stopped.is_empty() {
            self.ready_at = now + GAP;
        }
        if source == Source::Batch {
            self.batch = Summary::default();
        }
        stopped.into_iter().map(|c| c.id).collect()
    }
    fn close_batch(&mut self) -> Option<Summary> {
        let (finished, total) = self.progress()?;
        (finished == total).then(|| std::mem::take(&mut self.batch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_runs_one_at_a_time_with_a_gap_and_a_batch_summary() {
        let mut q = Queue::default();
        assert!(q.add("auto", Source::Automatic));
        for id in ["a", "b", "c", "d"] {
            assert!(q.add(id, Source::Batch));
            assert!(!q.add(id, Source::Batch) && !q.add(id, Source::Automatic));
        }
        assert_eq!(q.progress(), Some((0, 4)));
        let mut now = 100;
        for (id, outcome) in [
            ("a", Outcome::Done),
            ("b", Outcome::Manual),
            ("c", Outcome::Failed),
            ("d", Outcome::Refused),
        ] {
            assert_eq!(q.start(1, now), Some((id.into(), Source::Batch)));
            assert_eq!(q.start(1, now), None);
            assert_eq!(q.finish("other", Outcome::Done, now), None);
            let end = q.finish(id, outcome, now).unwrap();
            assert_eq!(end.summary.is_some(), id == "d");
            if let Some(s) = end.summary {
                assert_eq!((s.total, s.done, s.manual, s.failed), (4, 1, 1, 2));
            }
            assert_eq!(q.start(1, now + GAP - 1), None);
            now += GAP;
        }
        assert_eq!(q.progress(), None);
        assert_eq!(q.start(1, now), Some(("auto".into(), Source::Automatic)));
        let end = q.finish("auto", Outcome::Done, now).unwrap();
        assert_eq!((end.source, end.summary), (Source::Automatic, None));
        assert!(q.idle());
        // A clock set back must not stall the queue.
        q.add("later", Source::Batch);
        assert!(q.start(1, now - 10_000).is_some());
    }

    #[test]
    fn the_chosen_limit_covers_both_sources_and_can_change_midway() {
        let mut q = Queue::default();
        for id in ["a", "b", "c", "d", "e"] {
            q.add(id, Source::Batch);
        }
        q.add("auto", Source::Automatic);
        assert!(q.start(3, 0).is_some());
        assert!(q.start(3, GAP - 1).is_none());
        assert!(q.start(3, GAP).is_some() && q.start(3, 2 * GAP).is_some());
        assert!(q.start(3, 100).is_none());
        // A lower limit lets the running ones finish first.
        assert_eq!(q.finish("b", Outcome::Done, 100).unwrap().summary, None);
        assert!(q.start(2, 200).is_none());
        assert_eq!(q.start(99, 200).unwrap().0, "d");
        assert_eq!(q.start(99, 300).unwrap().0, "e");
        assert!(q.start(99, 400).is_none());
        assert_eq!(q.running().collect::<Vec<_>>(), ["a", "c", "d", "e"]);
        q.finish("e", Outcome::Failed, 400);
        assert_eq!(q.start(0, 500), None);
        assert_eq!(q.start(4, 500).unwrap(), ("auto".into(), Source::Automatic));
        assert_eq!(q.stop(Source::Batch, 500), ["a", "c", "d"]);
        assert!(q.is_running("auto") && q.progress().is_none());
    }

    #[test]
    fn user_steps_get_a_short_grace() {
        let mut q = Queue::default();
        assert!(!q.needs_user("a", true, 0));
        q.add("a", Source::Batch);
        q.start(1, 0);
        assert!(!q.needs_user("a", true, 100));
        assert!(!q.needs_user("a", true, 100 + MANUAL_GRACE - 1));
        assert!(!q.needs_user("a", false, 100 + MANUAL_GRACE));
        assert!(!q.needs_user("a", true, 200));
        assert!(q.needs_user("a", true, 200 + MANUAL_GRACE));
    }

    #[test]
    fn sources_stop_separately_and_a_choice_replaces_an_automatic_entry() {
        let mut q = Queue::default();
        q.add("a", Source::Automatic);
        q.add("b", Source::Automatic);
        assert!(q.add("b", Source::Batch));
        assert_eq!(q.start(1, 0).unwrap(), ("b".into(), Source::Batch));
        assert!(q.stop(Source::Automatic, 0).is_empty());
        assert!(!q.contains("a") && q.contains("b"));
        q.add("c", Source::Batch);
        assert_eq!(q.stop(Source::Batch, 0), ["b"]);
        assert!(q.idle() && q.progress().is_none());

        q.add("a", Source::Batch);
        q.add("b", Source::Batch);
        q.start(1, 100);
        assert_eq!(q.release("a", 100).unwrap().summary, None);
        assert_eq!(q.release("a", 100), None);
        assert_eq!(q.progress(), Some((0, 1)));
        q.start(1, 110);
        let summary = q.finish("b", Outcome::Done, 110).unwrap().summary.unwrap();
        assert_eq!((summary.total, summary.done), (1, 1));
    }

    #[test]
    fn automatic_attempts_back_off_and_wait_for_the_user_after_a_refusal() {
        let mut h = History::default();
        assert!(h.allows(1_000));
        h.record(Outcome::Done, 1_000);
        assert!(!h.allows(1_000 + COOLDOWN - 1) && h.allows(1_000 + COOLDOWN));
        for outcome in [Outcome::Manual, Outcome::Refused] {
            let mut h = h;
            h.record(outcome, 2_000);
            assert!(!h.allows(i64::MAX));
            h.record(Outcome::Done, 3_000);
            assert!(h.allows(3_000 + COOLDOWN));
        }
        for n in 1..=MAX_FAILURES {
            h.record(Outcome::Failed, 10_000);
            assert_eq!(h.allows(10_000 + RETRY), n < MAX_FAILURES);
            assert!(!h.allows(10_000 + RETRY - 1));
        }
        assert_eq!(
            serde_json::from_str::<History>("{}").unwrap(),
            History::default()
        );
    }
}
