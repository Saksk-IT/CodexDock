use crate::catalog::{self, Access, Availability, Row, Scope};
use crate::quota::{Limits, Thresholds};

#[no_mangle]
pub extern "C" fn cd_access(status: Availability, automatic: bool) -> Access {
    status.access(automatic)
}

#[no_mangle]
pub extern "C" fn cd_matches(row: Row, filter: u8, quality: u8, flagged: bool) -> bool {
    let scope = match filter {
        0 => Scope::All,
        1 => Scope::Running,
        2 => Scope::Free,
        3 => Scope::Low,
        4 => Scope::Archived,
        5 => Scope::Pending,
        6 => Scope::Failed,
        7 => Scope::Favorite,
        8 => Scope::Bound,
        9 => Scope::Unbound,
        _ => return false,
    };
    let wanted = match quality {
        0 => None,
        1 => Some(true),
        2 => Some(false),
        _ => return false,
    };
    catalog::matches_quality(flagged, wanted) && scope.matches(row)
}

#[no_mangle]
pub extern "C" fn cd_low_alert(raw: super::Observation, percent: f64) -> bool {
    percent != 0.0
        && Limits::from(raw).low(
            Thresholds {
                short: percent,
                week: percent,
            },
            None,
        )
}

use crate::recovery::{Decision, Review, Turn, SWITCH_COUNTDOWN};

#[no_mangle]
pub extern "C" fn cd_switch_countdown() -> u8 {
    SWITCH_COUNTDOWN
}

/// # Safety
/// `state` is a UTF-8 buffer borrowed for this call only.
#[no_mangle]
pub unsafe extern "C" fn cd_review(review: Review, state: *const u8, length: usize) -> Decision {
    let turn = unsafe {
        super::with_text(state, length, |value| match value {
            "waiting" => Turn::Waiting,
            "running" => Turn::Running,
            "quota" => Turn::Quota,
            "completed" => Turn::Completed,
            "stopped" => Turn::Failed,
            "previous" => Turn::Missing,
            "interrupted" => Turn::Interrupted,
            _ => Turn::Unknown,
        })
    }
    .unwrap_or(Turn::Unknown);
    // An unreadable activity can never imply permission to close the desktop.
    if matches!(turn, Turn::Waiting | Turn::Unknown) {
        return Review::default().decide(turn);
    }
    review.decide(turn)
}

use crate::sessions::{Snapshot, MANUAL_LIMIT, PAGE_SIZE};

#[repr(C)]
pub struct Session {
    state: Snapshot,
    active: bool,
}

/// # Safety
/// The UTF-8 status buffer is readable until this call returns.
#[no_mangle]
pub unsafe extern "C" fn cd_session(raw: *const u8, size: usize, waiting: bool) -> Session {
    let state = unsafe {
        super::with_text(raw, size, |status| {
            Snapshot::from_wire(Some(status), waiting)
        })
    }
    .unwrap_or(Snapshot::Unknown);
    Session {
        state,
        active: state.active(),
    }
}

#[no_mangle]
pub extern "C" fn cd_manual_limit() -> usize {
    MANUAL_LIMIT
}

#[no_mangle]
pub extern "C" fn cd_page_size() -> usize {
    PAGE_SIZE
}

#[repr(C)]
pub struct Closing {
    active: bool,
    cancel: bool,
    recheck: bool,
}

use crate::recovery::{BatchProgress, Delivery, OnClose};

fn delivery(step: u32) -> Option<Delivery> {
    Some(match step {
        0 => Delivery::Queued,
        1 => Delivery::Sending,
        2 => Delivery::Submitted,
        3 => Delivery::Running,
        4 => Delivery::Waiting,
        5 => Delivery::Terminal,
        6 => Delivery::Done,
        7 => Delivery::Unknown,
        8 => Delivery::Failed,
        9 => Delivery::Stopped,
        _ => return None,
    })
}

#[no_mangle]
pub extern "C" fn cd_count_step(mut totals: BatchProgress, step: u32) -> BatchProgress {
    totals.record(delivery(step).unwrap_or(Delivery::Unknown));
    totals
}

#[no_mangle]
pub extern "C" fn cd_close_step(step: u32, interrupted_after_switch: bool) -> Closing {
    let Some(phase) = delivery(step) else {
        return Closing {
            active: false,
            cancel: false,
            recheck: true,
        };
    };
    let queued = if interrupted_after_switch {
        OnClose::Recheck
    } else {
        OnClose::Cancel
    };
    let close = phase.on_close(queued);
    Closing {
        active: phase.active(),
        cancel: close == OnClose::Cancel,
        recheck: close == OnClose::Recheck,
    }
}

use crate::task::TestSummary;

#[no_mangle]
pub extern "C" fn cd_record_result(
    mut summary: TestSummary,
    reply: bool,
    failed: bool,
    cancelled: bool,
) -> TestSummary {
    summary.record(reply, failed, cancelled);
    summary
}
