//! A swap changes only the two Codex-managed login files. Sessions, project
//! directories and desktop state never move. No copied secrets or rollback log.
use super::{
    storage::{check_file, Store},
    transfer::binding,
};
use anyhow::{ensure, Context, Result};
use std::{
    ffi::CString,
    fs::{self, File},
    io::ErrorKind,
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawFd},
    path::Path,
};
use uuid::Uuid;

fn lock_file(home: &Path, name: &str) -> Result<File> {
    let file = home.join(name);
    check_file(&file)?;
    Ok(File::options()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(file)?)
}

// Release an exclusive lock explicitly. Closing the descriptor alone may leave
// the lock alive until the last duplicate (e.g. a child between fork and exec)
// is closed. Interactive clients intentionally keep their shared locks on exec.
pub(super) struct Exclusive(File);

impl Drop for Exclusive {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) fn job_lock(home: &Path) -> Result<Exclusive> {
    let file = lock_file(home, ".dock-job")?;
    file.try_lock().context("此实例已有后台操作，请稍后再试")?;
    Ok(Exclusive(file))
}

// Unlike the short-lived launcher, the interactive CLI runs after exec.
// Keep just this descriptor open so switching waits for its actual lifetime.
pub(super) fn cli_lock(home: &Path) -> Result<File> {
    let file = lock_file(home, ".dock-client")?;
    file.try_lock_shared()
        .context("正在切换账号，暂时无法启动")?;
    inherit(file)
}

pub(super) fn thread_lock(home: &Path, id: Uuid) -> Result<File> {
    let file = lock_file(home, &format!(".dock-thread-{id}"))?;
    file.try_lock().context("此会话已在本机终端打开")?;
    inherit(file)
}

fn inherit(file: File) -> Result<File> {
    // SAFETY: file owns this valid descriptor. F_SETFD only changes descriptor flags.
    let status = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) };
    if status < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(file)
}

// The slow LaunchServices handshake must not hold the global instance store.
// Reserve just this profile until its process is visible or the launch fails.
pub(super) fn desktop_lock(home: &Path) -> Result<Exclusive> {
    let file = lock_file(home, ".dock-launch")?;
    file.try_lock().context("此实例的桌面版正在启动，请稍候")?;
    Ok(Exclusive(file))
}

pub(super) fn idle(home: &Path) -> Result<[Exclusive; 3]> {
    let desktop = desktop_lock(home)?;
    let job = job_lock(home)?;
    let client = lock_file(home, ".dock-client")?;
    client.try_lock().context("请先退出所选实例的终端客户端")?;
    // Electron's singleton may be a dangling link. Do not use exists().
    for marker in ["SingletonLock", "SingletonSocket"] {
        ensure!(
            fs::symlink_metadata(home.join("desktop").join(marker))
                .is_err_and(|e| e.kind() == ErrorKind::NotFound),
            "请先完整退出桌面实例和 Skydive"
        );
    }
    Ok([desktop, job, Exclusive(client)])
}

pub(super) fn swap(store: &Store, a: Uuid, b: Uuid, expected: [&str; 2]) -> Result<()> {
    ensure!(a != b, "请选择不同实例");
    let mut guards = Vec::new();
    let mut paths = Vec::new();
    let mut identities = Vec::new();
    for (i, id) in [a, b].into_iter().enumerate() {
        let item = store.get(id)?;
        ensure!(
            !item.options.archived && !item.options.flagged,
            "已归档或标记降智的实例不参与切换"
        );
        let home = store.prepare_home(id)?;
        guards.push(idle(&home)?);
        let proof = binding(&home)?.context("无法确认本机文件登录，请重新授权并刷新")?;
        ensure!(
            proof.stamp == expected[i],
            "登录已变化，请重新刷新两个实例的额度"
        );
        identities.push(proof.identity);
        paths.push(CString::new(home.join("auth.json").as_os_str().as_bytes())?);
    }
    ensure!(
        identities[0] != identities[1],
        "这两个实例已使用相同账号和工作区"
    );
    // SAFETY: both NUL-terminated paths are live, distinct and checked above.
    // A filesystem that doesn't support an atomic exchange must fail closed.
    let status =
        unsafe { libc::renamex_np(paths[0].as_ptr(), paths[1].as_ptr(), libc::RENAME_SWAP) };
    if status != 0 {
        return Err(std::io::Error::last_os_error())
            .context("文件系统无法原子交换登录，已保留原文件");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macos::tests::Sandbox;

    #[test]
    fn completed_job_releases_its_lock_even_with_a_duplicate_descriptor() -> Result<()> {
        let home = Sandbox::new();
        for _ in 0..20 {
            let held = job_lock(&home.0)?;
            let duplicate = held.0.try_clone()?;
            assert!(job_lock(&home.0).is_err());
            drop(held);
            let next = job_lock(&home.0)?;
            drop(duplicate);
            assert!(job_lock(&home.0).is_err());
            drop(next);
        }
        Ok(())
    }
}
