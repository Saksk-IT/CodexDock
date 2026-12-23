//! Identity evidence and account selection. Platform adapters verify local files,
//! locks and login stamps. No credential data is needed to rank matches.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct Workspace {
    pub account_id: Option<String>,
    pub organization_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    Exact,
    Session,
    MissingOrganization,
    Legacy,
    Email,
}

impl Workspace {
    /// The caller has already limited the search to this email or user.
    pub fn evidence(&self, expected: &Self) -> Option<Evidence> {
        if self == expected {
            Some(Evidence::Exact)
        } else if expected == &Self::default() {
            Some(Evidence::Email)
        } else if expected.account_id.is_some()
            && self.account_id == expected.account_id
            && self.organization_id.is_none()
        {
            Some(Evidence::MissingOrganization)
        } else if self == &Self::default() {
            Some(Evidence::Legacy)
        } else {
            None
        }
    }
}

/// Prefer a verified workspace to a matching session. Consider email-only
/// upgrades only in the absence of stronger matches, never across ambiguity.
/// Delay the orphan check (which can require disk access) until then.
pub fn resolve(
    candidates: impl IntoIterator<Item = (usize, Evidence)>,
    mut may_upgrade: impl FnMut(usize) -> bool,
) -> Option<usize> {
    let mut session = None;
    let mut unscoped = None;
    let mut legacy = None;
    let mut emails = Vec::new();
    for (index, kind) in candidates {
        match kind {
            Evidence::Exact => return Some(index),
            Evidence::Session => {
                session.get_or_insert(index);
            }
            Evidence::MissingOrganization => {
                unscoped.get_or_insert(index);
            }
            Evidence::Legacy => legacy = Some(index),
            Evidence::Email => emails.push(index),
        }
    }
    session.or(unscoped).or(legacy).or_else(|| {
        let mut eligible = emails.into_iter().filter(|&i| may_upgrade(i));
        let only = eligible.next()?;
        eligible.next().is_none().then_some(only)
    })
}

/// Empty fields in a backup never erase local annotations.
pub fn merge_labels(
    group: &mut String,
    note: &mut String,
    tags: &mut Vec<String>,
    incoming_group: &str,
    incoming_note: &str,
    incoming_tags: &[String],
) -> bool {
    let mut changed = false;
    for (target, value) in [(group, incoming_group), (note, incoming_note)] {
        if !value.is_empty() && target != value {
            value.clone_into(target);
            changed = true;
        }
    }
    if !incoming_tags.is_empty() && tags != incoming_tags {
        incoming_tags.clone_into(tags);
        changed = true;
    }
    changed
}

/// Facts for a specific operation. Ownership by the current target is
/// permitted on platforms which allow reassigning the same account.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Availability {
    pub archived: bool,
    pub assigned: bool,
    pub busy: bool,
    pub authorized: bool,
    pub flagged: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Available,
    Archived,
    Assigned,
    Busy,
    Unauthorized,
    Flagged,
}

impl Availability {
    pub fn access(self, automatic: bool) -> Access {
        if self.archived {
            Access::Archived
        } else if self.assigned {
            Access::Assigned
        } else if self.busy {
            Access::Busy
        } else if !self.authorized {
            Access::Unauthorized
        } else if automatic && self.flagged {
            Access::Flagged
        } else {
            Access::Available
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Running,
    Free,
    Low,
    Archived,
    Pending,
    Failed,
    Favorite,
    Bound,
    Unbound,
    Expiring,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Row {
    pub archived: bool,
    pub running: bool,
    pub bound: bool,
    pub ready: bool,
    pub low: bool,
    pub pending: bool,
    pub failed: bool,
    pub favorite: bool,
    pub expiring: bool,
}

impl Scope {
    pub fn matches(self, row: Row) -> bool {
        if row.archived != (self == Self::Archived) {
            return false;
        }
        match self {
            Self::All | Self::Archived => true,
            Self::Running => row.running,
            Self::Free => !row.running && !row.bound && row.ready,
            Self::Low => row.low,
            Self::Pending => row.pending,
            Self::Failed => row.failed,
            Self::Favorite => row.favorite,
            Self::Bound => row.bound,
            Self::Unbound => !row.bound,
            Self::Expiring => row.expiring,
        }
    }
}

/// Match exact catalogue labels. An empty selection leaves that dimension open.
pub fn matches_labels(
    group: &str,
    tags: &[String],
    selected_group: &str,
    selected_tag: &str,
) -> bool {
    (selected_group.is_empty() || selected_group == group)
        && (selected_tag.is_empty() || tags.iter().any(|tag| tag == selected_tag))
}

pub fn matches_quality(flagged: bool, filter: Option<bool>) -> bool {
    filter.is_none_or(|wanted| wanted == flagged)
}

/// Conservative "add only" import. Never replace an existing login or guess
/// between workspaces sharing an address. The full merge flow remains separate.
pub fn new_addresses<'a>(
    existing: impl IntoIterator<Item = &'a str>,
    incoming: impl IntoIterator<Item = &'a str>,
) -> Vec<bool> {
    let mut seen: std::collections::HashSet<_> =
        existing.into_iter().map(str::to_lowercase).collect();
    incoming
        .into_iter()
        .map(|email| seen.insert(email.to_lowercase()))
        .collect()
}

#[test]
fn new_addresses_preserve_first_occurrence_and_never_replace() {
    assert_eq!(
        new_addresses(
            ["a@example.com"],
            ["B@example.com", "a@example.com", "b@example.com"]
        ),
        [true, false, false]
    );
}
