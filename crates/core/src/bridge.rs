//! Stateless Swift boundary. Match include/CodexDockCore.h. Values only,
//! no allocations or pointers escape across the boundary.
use crate::quota::{self, Fit, Limits, Thresholds};

#[repr(C)]
pub struct Observation {
    short: f64,
    week: f64,
    short_reset: f64,
    week_reset: f64,
    blocked: bool,
}

impl From<Observation> for Limits {
    fn from(raw: Observation) -> Self {
        let present = |v: f64| v.is_finite().then_some(v);
        Self {
            short: present(raw.short),
            week: present(raw.week),
            short_reset: present(raw.short_reset),
            week_reset: present(raw.week_reset),
            blocked: raw.blocked,
        }
    }
}

#[no_mangle]
pub extern "C" fn cd_thresholds() -> Thresholds {
    Thresholds::default()
}

#[no_mangle]
pub extern "C" fn cd_classify(
    raw: Observation,
    rule: Thresholds,
    now: f64,
    updated: f64,
    flagged: bool,
    warning: bool,
) -> Fit {
    Limits::from(raw).classify(rule, now, updated, flagged, warning)
}

#[no_mangle]
pub extern "C" fn cd_precedes(left: Observation, right: Observation) -> bool {
    Limits::from(left).compare(right.into()).is_lt()
}

#[no_mangle]
pub extern "C" fn cd_fresh(now: f64, updated: f64, skew: f64) -> bool {
    quota::fresh(now, updated, skew)
}

#[no_mangle]
pub extern "C" fn cd_current(raw: Observation, now: f64) -> bool {
    Limits::from(raw).current(now)
}

#[no_mangle]
pub extern "C" fn cd_depleted(raw: Observation, rule: Thresholds) -> bool {
    let q = Limits::from(raw);
    q.blocked || q.low(rule, None)
}

#[no_mangle]
pub extern "C" fn cd_score(raw: Observation, rule: Thresholds, now: f64) -> f64 {
    Limits::from(raw).score(rule, now).unwrap_or(f64::NAN)
}

#[no_mangle]
pub extern "C" fn cd_can_wake(raw: Observation, flagged: bool, now: f64) -> bool {
    Limits::from(raw).wake_blocker(flagged, now).is_none()
}

#[no_mangle]
pub extern "C" fn cd_retry_seconds(failures: u32) -> u32 {
    quota::retry_seconds(failures)
}
