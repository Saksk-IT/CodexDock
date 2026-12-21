//! Continuity across desktop and manager restarts. None of these decisions
//! grants ownership. Callers supply verified local facts and recheck them on
//! the pinned connection immediately before an operation.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Windows,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bridge {
    pub helper_version: String,
    pub protocol_version: u16,
    pub adapter_revision: u16,
    pub helper_started: u64,
    pub capabilities: Vec<String>,
}

impl Bridge {
    pub fn current(version: &str, started: u64, platform: Platform) -> Self {
        Self {
            helper_version: version.into(),
            protocol_version: 1,
            adapter_revision: if platform == Platform::Mac { 2 } else { 1 },
            helper_started: started,
            capabilities: match platform {
                Platform::Mac => vec![
                    "turnReceipt",
                    "pinnedQuotaQuit",
                    "quitReason",
                    "pinnedActiveQuit",
                ],
                Platform::Windows => vec!["turnReceipt", "controlledStop"],
            }
            .into_iter()
            .map(String::from)
            .collect(),
        }
    }

    /// Windows' original native protocol already supports guarded stop and
    /// receipts. Old Mac adapters cannot prove they implement pinned quota quit.
    pub fn compatible(reply: &Value, platform: Platform) -> bool {
        let Some(raw) = reply.get("bridge") else {
            return platform == Platform::Windows;
        };
        let Ok(info) = serde_json::from_value::<Self>(raw.clone()) else {
            return false;
        };
        let has = |name: &str| info.capabilities.iter().any(|s| s == name);
        info.protocol_version == 1
            && info.adapter_revision >= 1
            && info.helper_started > 0
            && has("turnReceipt")
            && match platform {
                Platform::Mac => has("pinnedQuotaQuit") && has("quitReason"),
                Platform::Windows => has("controlledStop"),
            }
    }

    // Revision 1 remains usable for quota failures, even if the current
    // workspace has already been upgraded to support active switches.
    pub fn active_quit(reply: &Value) -> bool {
        Self::compatible(reply, Platform::Mac)
            && reply["bridge"]["adapterRevision"]
                .as_u64()
                .is_some_and(|v| v >= 2)
            && reply["bridge"]["capabilities"]
                .as_array()
                .is_some_and(|caps| caps.iter().any(|c| c == "pinnedActiveQuit"))
    }
}

/// Adapted from Cockpit Tools session_resume.js. A closed desktop can leave
/// an interrupted turn with an explicit null completion time. A missing or
/// malformed field is not evidence of an interruption.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct StopWindow {
    pub start: i64,
    pub end: i64,
}

impl StopWindow {
    pub fn valid(self) -> bool {
        self.start > 0 && self.end >= self.start && self.end - self.start <= 30
    }

    pub fn owns(self, row: &Value) -> bool {
        self.valid()
            && row["state"] == "interrupted"
            && row["active"] == false
            && row["waiting"] != true
            && (row["status"]["activeFlags"].is_null()
                || row["status"]["activeFlags"]
                    .as_array()
                    .is_some_and(Vec::is_empty))
            && row["hasError"] == false
            && row["error"].is_null()
            && matches!(row["status"]["type"].as_str(), Some("idle" | "notLoaded"))
            && row.get("completed").is_some_and(|at| {
                at.is_null() || super::in_window(at.as_i64(), self.start, self.end)
            })
    }
}

/// Only new, explicitly saved intent can authorize a cross-launch handoff.
/// Missing evidence (old history, unverified identity, changed policy) fails closed.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Handoff {
    pub authorized: bool,
    pub pending: bool,
    pub uncertain: bool,
    pub original: bool,
    pub switched: bool,
    pub expected: bool,
    pub confirmed: bool,
    pub compatible: bool,
    pub sufficient: bool,
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
#[repr(C)]
pub enum Next {
    Stop,
    CheckReceipt,
    UpdateBridge,
    Prepare,
    Ask,
    WaitQuota,
    Recheck,
}

impl Handoff {
    pub fn next(self) -> Next {
        if self.uncertain {
            return Next::CheckReceipt;
        }
        if !self.authorized || !self.pending {
            return Next::Stop;
        }
        if !self.compatible {
            return Next::UpdateBridge;
        }
        if self.original {
            return if self.switched {
                Next::Stop
            } else {
                Next::Prepare
            };
        }
        if !(self.confirmed || self.switched && self.expected) {
            return Next::Ask;
        }
        if !self.sufficient {
            return Next::WaitQuota;
        }
        Next::Recheck
    }
}

/// Confirm the old failed turn *before* claiming it. An unconfirmed previous
/// start must not be interpreted as an empty queue on restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum Recheck {
    Ready,
    Progressed,
    Claimed,
    Changed,
}

pub fn recheck(same_turn: bool, same_context: bool, eligible: bool, claimed: bool) -> Recheck {
    if claimed {
        Recheck::Claimed
    } else if !same_context {
        Recheck::Changed
    } else if !same_turn {
        Recheck::Progressed
    } else if !eligible {
        Recheck::Changed
    } else {
        Recheck::Ready
    }
}

/// A native restart may have already picked up the original active turn.
/// An explicit negative result means this stop was outside our window.
/// Missing evidence leaves the row blocked, even when it says "interrupted".
#[derive(Debug, Clone, Copy, Default)]
#[repr(C)]
pub struct StoppedTurn {
    pub same_turn: bool,
    pub same_context: bool,
    pub permitted: bool,
    pub claimed: bool,
    pub verified: bool,
    pub unrelated: bool,
}

impl StoppedTurn {
    pub fn recheck(self, turn: super::Turn) -> Recheck {
        use super::Turn;
        let skip = match turn {
            Turn::Interrupted => self.unrelated,
            Turn::Missing | Turn::Unknown => false,
            _ => true,
        };
        recheck(
            self.same_turn && !skip,
            self.same_context,
            turn == Turn::Interrupted && self.verified && self.permitted,
            self.same_turn && self.claimed,
        )
    }
}

pub fn transient_read(reason: &str) -> bool {
    matches!(
        reason,
        "quota_read_timeout" | "quota_unavailable" | "bridge_disconnected" | "desktop_not_ready"
    )
}

/// Only a test with no evidence of delivery may yield its place to a new
/// quota failure. The platform keeps the original batch for manual review.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct QueueHead {
    pub test: bool,
    pub switched: bool,
    pub has_intent: bool,
    pub abandoned: bool,
    pub all_queued: bool,
    pub delivery_possible: bool,
}

impl QueueHead {
    pub fn can_park(self) -> bool {
        self.test
            && self.switched
            && self.has_intent
            && !self.abandoned
            && self.all_queued
            && !self.delivery_possible
    }
}

/// A legacy connection or pending confirmation can block the test without
/// stopping read-only quota discovery. A lost receipt always stops retries.
pub fn discovery_delay(reason: &str, failures: u32, can_park: bool) -> u32 {
    if can_park && matches!(reason, "bridge_incompatible" | "confirmation_required") {
        return retry_seconds("idle", failures);
    }
    retry_seconds(reason, failures)
}

/// Delay until the next read-only observation. Never retry a mutation.
pub fn retry_seconds(reason: &str, failures: u32) -> u32 {
    match reason {
        "turn_running" | "recovery_active" => 15,
        "turn_waiting" | "recovery_changed" | "turn_changed" => 30,
        "bridge_incompatible" | "dispatch_unconfirmed" | "confirmation_required" => 0,
        code if transient_read(code) || code == "dispatch_deferred" => {
            [5, 15, 30].get(failures as usize).copied().unwrap_or(180)
        }
        "no_spare" | "quota" | "idle" => 60,
        _ => 180,
    }
}
