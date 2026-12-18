//! Reconcile the persisted receipt with this boot before using it. Never use
//! a PID, a process name, or a wall-clock comparison as permission to close.
use super::*;
use ntapi::ntexapi::{
    NtQuerySystemInformation, SystemBootEnvironmentInformation, SYSTEM_BOOT_ENVIRONMENT_INFORMATION,
};
use uuid::Uuid;

// Keep the boot identifier local. Unavailable on some Windows configurations,
// so older receipts and failed queries still use PID + creation time.
fn current_boot() -> Option<Uuid> {
    static BOOT: std::sync::OnceLock<Option<Uuid>> = std::sync::OnceLock::new();
    *BOOT.get_or_init(|| {
        let mut info = std::mem::MaybeUninit::<SYSTEM_BOOT_ENVIRONMENT_INFORMATION>::zeroed();
        let mut returned = 0;
        // The kernel writes one fixed-size structure. Read only the GUID
        // after a successful query with the expected layout.
        let size = std::mem::size_of::<SYSTEM_BOOT_ENVIRONMENT_INFORMATION>() as u32;
        let status = unsafe {
            NtQuerySystemInformation(
                SystemBootEnvironmentInformation,
                info.as_mut_ptr().cast(),
                size,
                &mut returned,
            )
        };
        if status < 0 || returned != size {
            return None;
        }
        let id = unsafe { (*info.as_ptr()).BootIdentifier };
        let value = Uuid::from_fields(id.Data1, id.Data2, id.Data3, &id.Data4);
        (!value.is_nil()).then_some(value)
    })
}

pub(crate) fn track(unit: &mut Unit, started: Started) {
    unit.profile.last_pid = Some(started.pid);
    unit.birth = started.birth;
    unit.boot_id = current_boot();
    unit.process_issue = None;
}

#[derive(Debug)]
pub(crate) struct ProcessDenied;

impl std::fmt::Display for ProcessDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Windows 拒绝访问实例进程。已保留账号绑定，请手动退出该实例，再点「重试」。")
    }
}
impl std::error::Error for ProcessDenied {}

pub(super) fn process_error(err: anyhow::Error) -> anyhow::Error {
    if !err.is::<ProcessDenied>()
        && err.chain().any(|cause| {
            cause
                .downcast_ref::<windows::core::Error>()
                .is_some_and(|e| e.code() == ERROR_ACCESS_DENIED.to_hresult())
                || cause
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.raw_os_error() == Some(5))
        })
    {
        err.context(ProcessDenied)
    } else {
        err
    }
}

// GetProcessTimes returns 100 ns ticks since 1601. System::boot_time is in
// Unix seconds. Allow for rounding. A live matching handle always wins even
// if the system clock changed.
fn before_boot(birth: u64, boot: u64) -> bool {
    (birth / 10_000_000)
        .checked_sub(11_644_473_600)
        .is_some_and(|created| created.saturating_add(2) < boot)
}

// Some processes allow the creation-time query but deny SYNCHRONIZE.
// A different timestamp independently proves the old PID was recycled.
fn limited_birth(pid: u32) -> Option<u64> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let created = birth(handle);
        let _ = CloseHandle(handle);
        created.ok()
    }
}

fn stale_after_denial(
    expected: u64,
    current: Option<u64>,
    tracked: TrackedPid,
    previous_boot: bool,
) -> bool {
    if let Some(actual) = current {
        return actual != expected;
    }
    match tracked {
        TrackedPid::Other => true,
        TrackedPid::Absent => previous_boot,
        TrackedPid::PossibleOwner => false,
    }
}

pub(crate) fn reconcile(unit: &mut Unit, root: &Path) -> Result<bool> {
    let Some(pid) = unit.profile.last_pid else {
        return Ok(false);
    };
    // A different boot invalidates the entire old receipt, including PIDs
    // reassigned to inaccessible processes. Skip polling the recorded PID.
    let changed_boot = unit
        .boot_id
        .zip(current_boot())
        .is_some_and(|(saved, now)| saved != now);
    let status = if changed_boot {
        Ok(false)
    } else {
        running(unit)
    };
    reconcile_status(unit, root, pid, status)
}

fn reconcile_status(unit: &mut Unit, root: &Path, pid: u32, status: Result<bool>) -> Result<bool> {
    if matches!(status, Ok(true)) {
        if let (None, Some(boot)) = (unit.boot_id, current_boot()) {
            unit.boot_id = Some(boot);
            return Ok(true);
        }
        return Ok(false);
    }
    let previous_boot = unit.boot_id.zip(current_boot()).map_or_else(
        || before_boot(unit.birth, System::boot_time()),
        |(saved, now)| saved != now,
    );
    let desktop = unit.profile.launch_mode == InstanceLaunchMode::App;
    let denial = match status {
        Err(err) if err.is::<ProcessDenied>() => Some(err),
        Err(err) => return Err(err),
        Ok(_) => None,
    };
    let denied = denial.is_some();
    let matches = if desktop || denied {
        let scan = desktop_inventory(&unit.home(root).join("desktop"), Some(pid))?;
        if let Some(err) = denial {
            // Never infer a CLI's profile from its executable name. A current
            // or unreadable candidate can still own the user's session.
            let tracked = if !desktop && scan.tracked != TrackedPid::Absent {
                TrackedPid::PossibleOwner
            } else {
                scan.tracked
            };
            if !stale_after_denial(unit.birth, limited_birth(pid), tracked, previous_boot) {
                return Err(err);
            }
        }
        if desktop {
            scan.matches
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    ensure!(
        matches.len() <= 1,
        "同一实例有多个桌面窗口进程，请退出重复窗口后重试。"
    );
    let reason = if previous_boot {
        "previous_boot"
    } else if denied {
        "pid_reused"
    } else {
        "exited"
    };
    if let Some(&candidate) = matches.first() {
        let recovered = control::verified_desktop(unit, root, candidate).map_err(process_error)?;
        diagnostic!(
            "instance.recovered",
            unit = unit.number,
            previous_client = pid,
            client = candidate,
            reason = reason,
            denied = denied
        );
        // Reattaching a live window must not apply its next-launch proxy.
        track(unit, recovered);
    } else {
        diagnostic!(
            "instance.exit",
            unit = unit.number,
            client = pid,
            reason = reason,
            denied = denied
        );
        unit.stopped();
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Sandbox;

    fn denied() -> anyhow::Error {
        process_error(windows::core::Error::from_hresult(ERROR_ACCESS_DENIED.to_hresult()).into())
    }

    #[test]
    fn previous_boot_and_recycled_pid_require_independent_evidence() {
        let created = (11_644_473_600 + 1_700_000_000) * 10_000_000u64;
        assert!(before_boot(created, 1_700_000_060));
        assert!(!before_boot(created, 1_700_000_001));
        assert!(!before_boot(created, 0));
        assert!(!before_boot(0, 1_700_000_060));
        use TrackedPid::*;
        assert!(stale_after_denial(created, None, Absent, true));
        assert!(!stale_after_denial(created, None, Absent, false));
        assert!(stale_after_denial(created, None, Other, false));
        assert!(!stale_after_denial(created, None, PossibleOwner, true));
        assert!(!stale_after_denial(created, Some(created), Other, true));
        assert!(stale_after_denial(
            created,
            Some(created + 1),
            PossibleOwner,
            false
        ));
    }

    #[test]
    fn boot_change_discards_receipt_even_if_the_pid_now_exists() {
        let t = Sandbox::new();
        let mut unit = Unit::new(2, "test".into(), None);
        let live = identify(std::process::id(), false).unwrap();
        track(&mut unit, live);
        let Some(boot) = unit.boot_id else {
            assert!(!reconcile(&mut unit, &t.0).unwrap());
            return;
        };
        assert!(!boot.is_nil());
        assert!(!reconcile(&mut unit, &t.0).unwrap());
        unit.boot_id = Some(Uuid::new_v4());
        assert!(reconcile(&mut unit, &t.0).unwrap());
        assert!(unit.profile.last_pid.is_none());
        assert!(unit.boot_id.is_none());
        assert_eq!(identify(live.pid, false).unwrap(), live);
    }

    #[test]
    fn denied_live_receipt_is_retained_and_a_previous_boot_receipt_is_cleared() {
        let t = Sandbox::new();
        let mut unit = Unit::new(2, "test".into(), None);
        let pid = std::process::id();
        let live = identify(pid, false).unwrap();
        unit.profile.last_pid = Some(pid);
        unit.birth = live.birth;
        unit.profile.bind_account_id = Some("fixture".into());
        let next = uuid::Uuid::new_v4();
        unit.configure_proxy(Some(next));
        let error = reconcile_status(&mut unit, &t.0, pid, Err(denied())).unwrap_err();
        assert!(error.is::<ProcessDenied>());
        assert_eq!(
            crate::diagnostics::failure(&error).to_string(),
            "process_access_denied(-2147024891)"
        );
        assert_eq!(unit.profile.last_pid, Some(pid));
        assert_eq!(unit.birth, live.birth);
        assert!(unit.pending_proxy.is_some());
        assert_eq!(
            reconcile(&mut unit, &t.0).unwrap(),
            current_boot().is_some()
        );
        assert!(!reconcile(&mut unit, &t.0).unwrap());
        unit.boot_id = None;
        unit.birth = (11_644_473_600 + System::boot_time() - 60) * 10_000_000;
        assert!(reconcile_status(&mut unit, &t.0, pid, Err(denied())).unwrap());
        assert_eq!(unit.profile.last_pid, None);
        assert_eq!(unit.birth, 0);
        assert_eq!(unit.bound(), Some("fixture"));
        assert_eq!(unit.proxy, Some(next));
        assert!(unit.pending_proxy.is_none());
    }
}
