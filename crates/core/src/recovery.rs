//! Session recovery rules. The adapters prove ownership, path and turn identity
//! and supply only the fields used to make a decision. No message text is needed.
use std::collections::HashMap;

pub const DEFAULT_PARALLEL: u8 = 5;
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
}
