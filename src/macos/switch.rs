//! A swap changes only the two Codex-managed login files. Sessions, project
//! directories and desktop state never move. No copied secrets or rollback log.
use super::{
    storage::{check_file, Store},
    transfer::binding,
};
use anyhow::{ensure, Context, Result};
use codexdock_core::catalog::{Access, Availability};
use std::{
    ffi::CString,
    fs::File,
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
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

// Release each lock explicitly. Closing the descriptor alone may leave
// the lock alive until the last duplicate (e.g. a child between fork and exec)
// is closed.
pub(super) struct Lease(File);

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) fn job_lock(home: &Path) -> Result<Lease> {
    let file = lock_file(home, ".dock-job")?;
    file.try_lock().context("此实例已有后台操作，请稍后再试")?;
    Ok(Lease(file))
}

// Keep the shared lease in the waiting helper, never in the client process.
pub(super) fn cli_lock(home: &Path) -> Result<Lease> {
    let file = lock_file(home, ".dock-client")?;
    file.try_lock_shared()
        .context("正在切换账号，暂时无法启动")?;
    Ok(Lease(file))
}

pub(super) fn thread_lock(home: &Path, id: Uuid) -> Result<Lease> {
    let file = lock_file(home, &format!(".dock-thread-{id}"))?;
    file.try_lock()
        .context("此会话正在续跑或已在本机终端打开")?;
    Ok(Lease(file))
}

// The slow LaunchServices handshake must not hold the global instance store.
// Reserve just this profile until its process is visible or the launch fails.
pub(super) fn desktop_lock(home: &Path) -> Result<Lease> {
    let file = lock_file(home, ".dock-launch")?;
    file.try_lock().context("此实例的桌面版正在启动，请稍候")?;
    Ok(Lease(file))
}

fn leases(home: &Path) -> Result<[Lease; 3]> {
    let desktop = desktop_lock(home)?;
    let job = job_lock(home)?;
    Ok([desktop, job, exclusive_client(home)?])
}

pub(super) fn exclusive_client(home: &Path) -> Result<Lease> {
    let client = lock_file(home, ".dock-client")?;
    client.try_lock().map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => anyhow::anyhow!(
            "终端或后台客户端仍占用该实例。请在对应终端退出 Codex，等待相关任务结束后重新检查。"
        ),
        std::fs::TryLockError::Error(e) => {
            anyhow::Error::new(e).context("无法核对终端占用，请检查实例目录权限")
        }
    })?;
    Ok(Lease(client))
}

pub(super) fn idle(home: &Path) -> Result<[Lease; 3]> {
    let locks = leases(home)?;
    super::desktop_state::check(&home.join("desktop"))?;
    Ok(locks)
}

fn move_login(from: &Path, to: &Path) -> Result<()> {
    check_file(from)?;
    check_file(to)?;
    let source = CString::new(from.as_os_str().as_bytes())?;
    let dest = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: valid NUL-terminated names. An unexpected destination is never overwritten.
    if unsafe { libc::renamex_np(source.as_ptr(), dest.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(std::io::Error::last_os_error()).context("无法转移登录，已保留原文件");
    }
    Ok(())
}

// Standalone accounts own their login until bound. The instance then owns the
// only live copy. Re-opening the catalog reconstructs links even after a crash
// between the two renames (both accounts are then safely unbound).
pub(super) fn bind(store: &Store, id: Uuid, request: &serde_json::Value) -> Result<()> {
    change(store, id, request, false)
}

// Check the same login stamps, ownership and leases before asking the UI to
// close a running desktop. No input parameter can waive the final idle check.
pub(super) fn preflight(store: &Store, id: Uuid, request: &serde_json::Value) -> Result<()> {
    ensure!(request.get("account").is_some(), "请先选择账号");
    change(store, id, request, true)
}

fn change(store: &Store, id: Uuid, request: &serde_json::Value, check_only: bool) -> Result<()> {
    let unit = store.get(id)?;
    ensure!(!unit.options.archived, "请先恢复实例");
    let home = store.prepare_home(id)?;
    let mut locks = vec![if check_only {
        leases(&home)?
    } else {
        idle(&home)?
    }];
    let live = home.join("auth.json");
    let proof = binding(&home)?;
    ensure!(
        live.try_exists()? == proof.is_some(),
        "当前登录无法核实，保留原文件"
    );
    let current = store.bound(id);
    ensure!(
        proof.is_some() == current.is_some()
            && request["first"].as_str() == proof.as_ref().map(|b| b.stamp.as_str()),
        "原登录已变化或重复，请刷新后再试"
    );
    let old = if let (Some(row), Some(p)) = (current, proof) {
        ensure!(
            row.key.as_ref() == Some(&super::catalog::identity_key(&p.identity)),
            "原账号不匹配"
        );
        let path = store.own_home(row);
        super::storage::private_dir(&path)?;
        locks.push(idle(&path)?);
        let target = path.join("auth.json");
        ensure!(!target.try_exists()?, "原账号已有另一份登录，未覆盖");
        Some(target)
    } else {
        None
    };
    let incoming = if let Some(key) = request.get("account") {
        let aid: Uuid = serde_json::from_value(key.clone())?;
        let row = store.account(aid)?;
        let automatic = request["automatic"] == true;
        // Credential verification still requires the lease and stamp below.
        let status = Availability {
            archived: row.options.archived,
            assigned: row.owner.is_some(),
            busy: false,
            authorized: true,
            flagged: row.options.flagged
                || unit.options.flagged
                || current.is_none_or(|a| a.options.flagged),
        };
        match status.access(automatic) {
            Access::Available => {}
            Access::Flagged => anyhow::bail!("已标记降智，停止自动切换"),
            _ => anyhow::bail!("账号已绑定或已归档，请先解绑或恢复"),
        }
        let dir = store.prepare_home(aid)?;
        locks.push(idle(&dir)?);
        let p = binding(&dir)?.context("请先完成账号授权并刷新额度")?;
        ensure!(
            row.key.as_ref() == Some(&super::catalog::identity_key(&p.identity))
                && request["second"] == p.stamp,
            "备用账号身份或登录已变化，请刷新"
        );
        Some(dir.join("auth.json"))
    } else {
        ensure!(
            request["unbind"] == true && old.is_some(),
            "请明确选择账号或解除绑定"
        );
        None
    };
    if check_only {
        return Ok(());
    }
    if let Some(path) = &old {
        move_login(&live, path)?;
    }
    if let Some(path) = incoming {
        if let Err(error) = move_login(&path, &live) {
            if let Some(previous) = old {
                move_login(&previous, &live).context("原登录仍保存在账号库，请刷新后重新绑定")?;
            }
            return Err(error);
        }
    }
    Ok(())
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
    fn client_and_session_leases_release_even_if_a_child_holds_a_duplicate() -> Result<()> {
        let home = Sandbox::new();
        let id = Uuid::new_v4();
        let first = cli_lock(&home.0)?;
        let second = cli_lock(&home.0)?;
        let session = thread_lock(&home.0, id)?;
        let _dup_client = first.0.try_clone()?;
        let _dup_session = session.0.try_clone()?;
        assert!(idle(&home.0).is_err());
        assert!(thread_lock(&home.0, id).is_err());
        drop(first);
        assert!(idle(&home.0).is_err());
        drop(second);
        drop(session);
        let _free = idle(&home.0)?;
        let _resumed = thread_lock(&home.0, id)?;
        Ok(())
    }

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
