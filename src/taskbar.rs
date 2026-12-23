//! Keep the manager separate even when launched from a packaged Codex session.
mod quota;
pub(crate) use quota::ProgressWatch;
pub use quota::{QuotaBar, QUOTA_EVENT};

use windows::{
    core::{HSTRING, PROPVARIANT},
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Storage::EnhancedStorage::{
            PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand,
            PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
        },
        UI::{
            Shell::{PropertiesSystem::*, SetCurrentProcessExplicitAppUserModelID},
            WindowsAndMessaging::*,
        },
    },
};

pub const ID: &str = if crate::UI_REVIEW {
    "CodexDock.Desktop.UIReview"
} else {
    "CodexDock.Desktop.Manager"
};

pub fn identify_process() {
    // Packaged hosts can supply a process identity. The explicit HWND
    // property below is independent of that and takes precedence for grouping.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(ID));
    }
}

pub fn identify(hwnd: HWND, large: HICON, small: HICON) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.display();
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(large.0 as isize),
        );
        SendMessageW(
            hwnd,
            WM_SETICON,
            WPARAM(ICON_SMALL as usize),
            LPARAM(small.0 as isize),
        );
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd)?;
        // Set relaunch metadata before the ID, which notifies the shell.
        for (key, text) in [
            (PKEY_AppUserModel_RelaunchCommand, format!("\"{exe}\"")),
            (
                PKEY_AppUserModel_RelaunchDisplayNameResource,
                format!("@{exe},-101"),
            ),
            (PKEY_AppUserModel_RelaunchIconResource, format!("{exe},0")),
            (PKEY_AppUserModel_ID, ID.into()),
        ] {
            let mut value = PROPVARIANT::from(text.as_str());
            let _ = PSCoerceToCanonicalValue(&key, &mut value);
            store.SetValue(&key, &value)?;
        }
    }
    Ok(())
}

pub fn clear(hwnd: HWND) {
    unsafe {
        if let Ok(store) = SHGetPropertyStoreForWindow::<_, IPropertyStore>(hwnd) {
            for key in [
                PKEY_AppUserModel_ID,
                PKEY_AppUserModel_RelaunchCommand,
                PKEY_AppUserModel_RelaunchDisplayNameResource,
                PKEY_AppUserModel_RelaunchIconResource,
            ] {
                let _ = store.SetValue(&key, &PROPVARIANT::default());
            }
        }
    }
}

#[cfg(test)]
pub unsafe fn verify(hwnd: HWND) {
    let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).unwrap();
    assert_eq!(
        store.GetValue(&PKEY_AppUserModel_ID).unwrap().to_string(),
        ID
    );
    let icon = store
        .GetValue(&PKEY_AppUserModel_RelaunchIconResource)
        .unwrap()
        .to_string();
    assert_eq!(
        icon,
        format!("{},0", std::env::current_exe().unwrap().display())
    );
    for size in [ICON_SMALL, ICON_BIG] {
        assert_ne!(
            SendMessageW(hwnd, WM_GETICON, WPARAM(size as usize), LPARAM(0)).0,
            0
        );
    }
}
