use crate::scheduling::{self, Kind, Policy, RefreshSchedule, Retry};

fn kind(raw: u8) -> Kind {
    match raw {
        0 => Kind::Refresh,
        1 => Kind::Test,
        2 => Kind::Wake,
        3 => Kind::Redeem,
        4 => Kind::Login,
        _ => Kind::Local,
    }
}

#[repr(C)]
pub struct Offer {
    kind: u8,
    duplicate: bool,
    reserved: bool,
    archived: bool,
    authorized: bool,
    observed: bool,
}

#[no_mangle]
pub extern "C" fn cd_accept_task(offer: Offer) -> bool {
    let lane = kind(offer.kind);
    Policy::Linked.accepts(lane, offer.duplicate, || offer.reserved)
        && scheduling::can_enqueue(lane, offer.archived, offer.authorized, offer.observed)
}

#[repr(C)]
pub struct Slot {
    kind: u8,
    active: usize,
}

/// # Safety
/// The caller provides an initialized array of count slots for this call.
/// Return count if every lane is full.
#[no_mangle]
pub unsafe extern "C" fn cd_next_task(slots: *const Slot, count: usize) -> usize {
    if slots.is_null() || count > isize::MAX as usize / size_of::<Slot>() {
        return count;
    }
    let rows = unsafe { std::slice::from_raw_parts(slots, count) };
    let jobs = rows
        .iter()
        .enumerate()
        .map(|(i, s)| (i, kind(s.kind), s.active));
    // Linked profiles are already reserved at enqueue. Native code checks
    // the current binding again immediately before launching the task.
    scheduling::select(Policy::Linked, jobs, |_| false).unwrap_or(count)
}

#[repr(C)]
pub struct Schedule {
    interval: f64,
    completed: f64,
    postponed: f64,
    retry: f64,
    failed: bool,
    automatic_retry: bool,
}

#[no_mangle]
pub extern "C" fn cd_refresh_due(input: Schedule, now: f64) -> bool {
    let retry = if input.failed && !input.retry.is_finite() {
        Retry::Paused
    } else if input.failed && input.automatic_retry {
        Retry::After(input.retry)
    } else {
        Retry::Periodic
    };
    RefreshSchedule {
        interval: input.interval,
        completed: input.completed.is_finite().then_some(input.completed),
        postponed: input.postponed.is_finite().then_some(input.postponed),
        retry,
    }
    .due(now)
}

#[no_mangle]
pub extern "C" fn cd_next_failure(previous: u32) -> u32 {
    scheduling::failure(previous, 4).0
}
