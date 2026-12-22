//! Stateless Swift boundary. Match include/CodexDockCore.h. Borrowed buffers
//! are scoped to a call. No ownership crosses the boundary.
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
pub extern "C" fn cd_account_sort_key(value: f64, reset: bool, descending: bool, now: f64) -> f64 {
    crate::workbench::account_sort_key(value, reset, descending, now)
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

#[no_mangle]
pub extern "C" fn cd_default_parallel() -> u8 {
    crate::recovery::DEFAULT_PARALLEL
}

#[no_mangle]
pub extern "C" fn cd_parallel(requested: u8) -> u8 {
    crate::recovery::parallel(requested)
}

#[no_mangle]
pub extern "C" fn cd_can_start(busy: usize, limit: usize, directory_busy: bool) -> bool {
    crate::recovery::blocker(busy, limit, directory_busy).is_none()
}

/// # Safety
/// The caller must lend an exclusive, aligned, initialized array of
/// `count` project numbers for this call. No references are retained.
#[no_mangle]
pub unsafe extern "C" fn cd_recovery_order(projects: *mut usize, count: usize) {
    use crate::recovery::{order, TieBreak};
    if count == 0 || projects.is_null() || count > isize::MAX as usize / size_of::<usize>() {
        return;
    }
    // SAFETY: Swift borrows the array using withUnsafeMutableBufferPointer.
    let rows = unsafe { std::slice::from_raw_parts_mut(projects, count) };
    let indices = order(rows.iter().copied().enumerate(), TieBreak::InputOrder);
    rows.copy_from_slice(&indices);
}

/// Only static labels and built-in defaults, never an address into user data.
#[repr(C)]
pub struct StaticText {
    bytes: *const u8,
    length: usize,
}

impl From<&'static str> for StaticText {
    fn from(text: &'static str) -> Self {
        Self {
            bytes: text.as_ptr(),
            length: text.len(),
        }
    }
}

#[no_mangle]
pub extern "C" fn cd_default_prompt() -> StaticText {
    crate::task::DEFAULT_WAKE_PROMPT.into()
}

#[repr(C)]
pub struct SkydiveHints {
    percent: StaticText,
    estimate: StaticText,
    reset: StaticText,
}

#[no_mangle]
pub extern "C" fn cd_skydive_hints(
    remaining: f64,
    exhausted: bool,
    will_reset: i8,
) -> SkydiveHints {
    let hints = crate::skydive::hints(
        remaining,
        exhausted,
        match will_reset {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
    );
    SkydiveHints {
        percent: hints.percent.into(),
        estimate: hints.estimate.into(),
        reset: hints.reset.into(),
    }
}

#[no_mangle]
pub extern "C" fn cd_skydive_status(
    available: bool,
    reset: i64,
    ends: i64,
    now: i64,
) -> StaticText {
    crate::skydive::status(available, (reset > 0).then_some(reset), ends, now)
        .unwrap_or_default()
        .into()
}

/// # Safety
/// `utf8` must be readable for `length` bytes for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn cd_journal_category(utf8: *const u8, length: usize) -> StaticText {
    unsafe { with_text(utf8, length, crate::diagnostics::journal_category) }
        .unwrap_or("unknown")
        .into()
}

/// # Safety
/// `utf8` must be readable for `length` bytes for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn cd_known_reason(utf8: *const u8, length: usize) -> bool {
    unsafe { with_text(utf8, length, crate::diagnostics::known_journal_reason) }.unwrap_or(false)
}

#[no_mangle]
pub extern "C" fn cd_prompt_limit() -> usize {
    crate::task::MAX_PROMPT
}

/// # Safety
/// The input must remain readable for `length` bytes until the closure returns.
unsafe fn with_text<T>(utf8: *const u8, length: usize, read: impl FnOnce(&str) -> T) -> Option<T> {
    if utf8.is_null() || length > isize::MAX as usize {
        return None;
    }
    // SAFETY: callers pass a Swift withUTF8 buffer and never retain a reference.
    let bytes = unsafe { std::slice::from_raw_parts(utf8, length) };
    std::str::from_utf8(bytes).ok().map(read)
}

/// # Safety
/// `utf8` must be readable for `length` bytes for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn cd_model_allowed(utf8: *const u8, length: usize) -> bool {
    unsafe { with_text(utf8, length, crate::task::restricted_model) }.unwrap_or(false)
}

#[repr(C)]
#[derive(Default)]
pub struct DrawingRange {
    offset: usize,
    length: usize,
    html: bool,
    found: bool,
}

/// # Safety
/// `utf8` must be readable for `length` bytes. Only byte offsets are returned.
#[no_mangle]
pub unsafe extern "C" fn cd_drawing(utf8: *const u8, length: usize) -> DrawingRange {
    let locate = |text: &str| {
        let drawing = crate::preview::embedded(text)?;
        let source = drawing.source;
        Some(DrawingRange {
            offset: (source.as_ptr() as usize).checked_sub(text.as_ptr() as usize)?,
            length: source.len(),
            html: drawing.html,
            found: true,
        })
    };
    unsafe { with_text(utf8, length, locate) }
        .flatten()
        .unwrap_or_default()
}

#[no_mangle]
pub extern "C" fn cd_record_mark(previous: bool, flagged: bool, explicit: bool) -> bool {
    use crate::account::{Format, MarkTime};
    Format::SeparateFlag.mark_time(previous, flagged, explicit) == MarkTime::Stamp
}

mod scheduling;
mod updates;

mod workflows;

#[repr(C)]
pub struct CardHint {
    bytes: [u8; 64],
    length: usize,
}

#[no_mangle]
pub extern "C" fn cd_account_card_hint(
    left: f64,
    reset: f64,
    now: f64,
    wakeable: bool,
) -> CardHint {
    let hint = crate::workbench::account_card_hint(
        Some(left),
        reset.is_finite().then_some(reset as i64),
        now as i64,
        wakeable,
    );
    let mut result = CardHint {
        bytes: [0; 64],
        length: 0,
    };
    if let Some(bytes) = result.bytes.get_mut(..hint.len()) {
        bytes.copy_from_slice(hint.as_bytes());
        result.length = hint.len();
    }
    result
}

#[no_mangle]
pub extern "C" fn cd_task_matches(
    filter: usize,
    active: bool,
    failed: bool,
    replied: bool,
) -> bool {
    crate::workbench::task_matches(filter, active, failed, replied)
}
#[no_mangle]
pub extern "C" fn cd_usage_share(tokens: u64, total: u64) -> i32 {
    crate::workbench::usage_share(tokens, total)
}

#[no_mangle]
pub extern "C" fn cd_workbench_label(group: u8, index: usize) -> StaticText {
    use crate::workbench::{FILTERS, TOUR, TOUR_COLLAPSED};
    match group {
        1 if index == TOUR.len() => Some(TOUR_COLLAPSED.0),
        2 if index == TOUR.len() => Some(TOUR_COLLAPSED.1),
        0 => FILTERS.get(index).copied(),
        1 => TOUR.get(index).map(|s| s.0),
        2 => TOUR.get(index).map(|s| s.1),
        3 => crate::workbench::TASK_FILTERS.get(index).copied(),
        4 => crate::workbench::SCOPES.get(index).copied(),
        _ => None,
    }
    .unwrap_or_default()
    .into()
}

/// # Safety
/// Both borrowed UTF-8 buffers must be valid until return.
#[no_mangle]
pub unsafe extern "C" fn cd_instance_matches(
    filter: usize,
    running: bool,
    low: bool,
    fields: *const u8,
    n: usize,
    query: *const u8,
    q: usize,
) -> bool {
    unsafe {
        with_text(fields, n, |all| {
            with_text(query, q, |term| {
                crate::workbench::matches(filter, running, low, all, term)
            })
        })
    }
    .flatten()
    .unwrap_or(false)
}

/// # Safety
/// The date buffer must remain readable until return.
#[no_mangle]
pub unsafe extern "C" fn cd_week_slot(date: *const u8, n: usize) -> i32 {
    unsafe {
        with_text(date, n, |text| {
            crate::workbench::week_slot(chrono::Local::now().date_naive(), text)
        })
    }
    .flatten()
    .map_or(-1, |v| v as i32)
}

#[no_mangle]
pub extern "C" fn cd_usage_visible(filter: usize, bound: bool) -> bool {
    crate::workbench::usage_visible(filter, bound)
}

/// # Safety
/// A non-null pointer must refer to seven readable i64 observations.
#[no_mangle]
pub unsafe extern "C" fn cd_daily_average(days: *const [i64; 7]) -> i64 {
    let Some(days) = (unsafe { days.as_ref() }) else {
        return -1;
    };
    crate::workbench::daily_average(&days.map(|value| u64::try_from(value).ok()))
        .map_or(-1, |average| average as i64)
}

/// # Safety
/// The caller supplies non-overlapping buffers with 7*n input observations
/// and 8+2*n output slots. Negative readings represent a missing day.
#[no_mangle]
pub unsafe extern "C" fn cd_usage_report(
    days: *const i64,
    n: usize,
    full_week: bool,
    out: *mut i64,
) -> bool {
    if n == 0 || n > (isize::MAX as usize) / 64 || days.is_null() || out.is_null() {
        return false;
    }
    let data = unsafe { std::slice::from_raw_parts(days, 7 * n) };
    let result = unsafe { std::slice::from_raw_parts_mut(out, 8 + 2 * n) };
    let weeks: Vec<_> = data
        .as_chunks::<7>()
        .0
        .iter()
        .map(|row| row.map(|value| u64::try_from(value).ok()))
        .collect();
    let report = crate::workbench::usage_report(&weeks, full_week);
    let encode = |v: Option<u64>| v.map_or(-1, |amount| amount.min(i64::MAX as u64) as i64);
    result[0] = encode(report.total);
    result[1..8].copy_from_slice(&report.trend.map(encode));
    for (slot, (index, amount)) in result[8..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(report.rows)
    {
        slot[0] = index as i64;
        slot[1] = encode(amount);
    }
    true
}
