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
