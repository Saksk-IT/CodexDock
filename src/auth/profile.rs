//! Scratch space for isolated browser views and separate login checks.
//! Never touch existing Codex account homes.
use anyhow::{ensure, Result};
use std::{
    cell::Cell,
    fs,
    os::windows::{
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
};

const DIR: &str = "auth-browser";

fn plain_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0)
}

pub(crate) struct Profile {
    pub path: PathBuf,
    process: Cell<Option<OwnedHandle>>,
    login_file: bool,
}

impl Profile {
    pub fn new(root: &Path) -> Result<Self> {
        let parent = root.join(DIR);
        fs::create_dir_all(&parent)?;
        ensure!(plain_dir(&parent));
        let path = parent.join(format!("session-{}", crate::model::new_id()));
        fs::create_dir(&path)?;
        Ok(Self {
            path,
            process: Cell::new(None),
            login_file: false,
        })
    }

    pub fn for_check(root: &Path, file: &[u8]) -> Result<Self> {
        let mut scratch = Self::new(root)?;
        scratch.login_file = true;
        crate::transfer::write_atomic(&scratch.path.join("auth.json"), file)?;
        Ok(scratch)
    }

    pub fn track(&self, pid: u32) {
        if let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
            self.process
                .set(Some(unsafe { OwnedHandle::from_raw_handle(handle.0) }));
        }
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let path = self.path.clone();
        // Also runs on cancellation or failure to initialize the verifier.
        if self.login_file && plain_dir(&path) {
            let _ = fs::remove_file(path.join("auth.json"));
        }
        let process = self.process.take();
        // WebView2 releases files asynchronously after the last controller closes.
        let _ = thread::Builder::new().spawn(move || {
            if let Some(process) = process {
                let result =
                    unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), 15_000) };
                if result != WAIT_OBJECT_0 {
                    return;
                }
            }
            for delay in [100, 300, 600, 1500, 3000] {
                thread::sleep(Duration::from_millis(delay));
                if fs::remove_dir_all(&path).is_ok() || !path.exists() {
                    break;
                }
            }
        });
    }
}

// Snapshot before the first login, under the app's single-instance mutex. Only
// retry our own interrupted sessions, never follow a junction at the root.
pub(crate) fn clear_abandoned(root: &Path) {
    let parent = root.join(DIR);
    if !plain_dir(&parent) {
        return;
    }
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    let paths: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|path| {
            plain_dir(path)
                && path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.strip_prefix("session-"))
                    .is_some_and(|s| uuid::Uuid::try_parse(s).is_ok_and(|id| id.to_string() == s))
        })
        .collect();
    if !paths.is_empty() {
        let _ = thread::Builder::new().spawn(move || {
            for path in paths {
                let _ = fs::remove_dir_all(path);
            }
        });
    }
}
