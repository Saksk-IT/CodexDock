//! Skydive belongs to the desktop which opened it. Its settings channel
//! is created by that desktop and its task store lives under CODEX_HOME.
use anyhow::{ensure, Context, Result};
use std::{fs, io::ErrorKind, path::Path, process::Command};

#[cfg(windows)]
fn redirected(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

#[cfg(unix)]
fn redirected(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.is_symlink() || (meta.is_file() && meta.nlink() > 1)
}

const COMPANION_ENV: &[&str] = &[
    "SKYDIVE_SETTINGS_SOCKET",
    "SKYDIVE_SETTINGS_TOKEN",
    "SKYDIVE_BACKGROUND_LAUNCH",
    "SKYDIVE_HELPER",
];

pub(super) fn isolate(cmd: &mut Command) {
    for name in COMPANION_ENV {
        cmd.env_remove(name);
    }
}

// The model enforces unique names. Also reject a link that makes two
// otherwise distinct instances write to the same task directory. Check
// parents first, without creating or opening another profile's database.
pub(crate) fn check_storage(home: &Path) -> Result<()> {
    let desktop = home.join("desktop");
    let sky = home.join("skydive");
    let tasks = sky.join("tasks");
    for path in [home, &desktop, &sky, &tasks] {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e).context("无法核对实例的 Skydive 任务目录"),
        };
        ensure!(
            meta.is_dir() && !redirected(&meta),
            "实例目录 {} 存在重定向或同名文件，请检查后再启动，避免共用 Skydive 任务库",
            path.display()
        );
    }
    check_task_dirs(&tasks, 2).context("无法确认 Skydive 任务目录独立，请检查任务目录及其子目录")
}

// Check the two directory levels between tasks and primary.sqlite3, too.
// Never follow a link, descend into task attachments, or read database contents.
fn check_task_dirs(dir: &Path, levels: u8) -> Result<()> {
    if levels == 0 {
        // Only look up the database itself. No need to enumerate captures.
        match fs::symlink_metadata(dir.join("primary.sqlite3")) {
            Ok(meta) => ensure!(
                meta.is_file() && !redirected(&meta),
                "Skydive 任务库存在重定向或同名目录"
            ),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        return Ok(());
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        let entry = entry?;
        let meta = entry.metadata()?;
        ensure!(!redirected(&meta), "Skydive 任务目录存在重定向");
        if meta.is_dir() {
            check_task_dirs(&entry.path(), levels - 1)?;
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
#[path = "skydive/tests.rs"]
mod tests;
