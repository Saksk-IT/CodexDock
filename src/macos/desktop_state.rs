//! Inspect Electron's process singleton without following or removing its links.
use std::path::Path;

fn local_pid(target: &Path, host: &str) -> Option<i32> {
    let (name, digits) = target.to_str()?.rsplit_once('-')?;
    if host.is_empty() || name != host || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|pid| *pid > 0)
}

fn temporary_socket(target: &Path, root: &Path) -> bool {
    use std::path::Component::Normal;
    let Ok(suffix) = target.strip_prefix(root) else {
        return false;
    };
    let mut parts = suffix.components();
    matches!(parts.next(), Some(Normal(_)))
        && matches!(parts.next(), Some(Normal(name)) if name == "SingletonSocket")
        && parts.next().is_none()
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use anyhow::{ensure, Context, Result};
    use std::{fs, io, path::PathBuf};

    const BUSY: &str =
        "桌面版或 Skydive 仍可能在使用此实例。请保存工作，完整退出对应客户端后重新检查。";

    fn marker(path: PathBuf) -> Result<Option<PathBuf>> {
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Ok(m) if m.is_symlink() => Ok(Some(fs::read_link(path).context(BUSY)?)),
            _ => anyhow::bail!(BUSY),
        }
    }

    fn host_name() -> Result<String> {
        let mut buf = [0u8; 256];
        // SAFETY: the buffer is writable for exactly the supplied length.
        ensure!(
            unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0,
            BUSY
        );
        let len = buf.iter().position(|&b| b == 0).context(BUSY)?;
        Ok(std::str::from_utf8(&buf[..len]).context(BUSY)?.into())
    }

    pub(in crate::macos) fn check(desktop: &Path) -> Result<()> {
        let owner = marker(desktop.join("SingletonLock"))?;
        let socket = marker(desktop.join("SingletonSocket"))?;
        let Some(link) = owner else {
            ensure!(socket.is_none(), BUSY);
            return Ok(());
        };
        let pid = local_pid(&link, &host_name()?).context(BUSY)?;
        // SAFETY: signal 0 only probes the positive PID. Permission errors,
        // PID reuse and unrecognised markers must all block the operation.
        ensure!(
            unsafe { libc::kill(pid, 0) } == -1
                && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH),
            BUSY
        );
        if let Some(path) = socket {
            let temp = std::env::temp_dir();
            ensure!(
                path.is_absolute()
                    && (temporary_socket(&path, &temp)
                        || temp
                            .canonicalize()
                            .is_ok_and(|root| temporary_socket(&path, &root))),
                BUSY
            );
            ensure!(
                fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
                BUSY
            );
        }
        Ok(())
    }

    #[cfg(test)]
    #[test]
    fn only_a_dead_local_owner_and_missing_socket_are_stale() -> Result<()> {
        use crate::macos::tests::Sandbox;
        use std::{os::unix::fs::symlink, process};
        let dir = Sandbox::new();
        let lock = dir.0.join("SingletonLock");
        let socket = dir.0.join("SingletonSocket");
        let host = host_name()?;
        assert!(check(&dir.0).is_ok());
        for name in [
            "missing".into(),
            "other-host-9".into(),
            format!("{host}-{}", process::id()),
        ] {
            symlink(name, &lock)?;
            assert!(check(&dir.0).is_err());
            fs::remove_file(&lock)?;
        }
        let mut child = process::Command::new("/usr/bin/true").spawn()?;
        let pid = child.id();
        child.wait()?;
        symlink(format!("{host}-{pid}"), &lock)?;
        check(&dir.0)?;
        let other = Sandbox::new();
        let destination = other.0.join("SingletonSocket");
        symlink(&destination, &socket)?;
        check(&dir.0)?;
        assert!(lock.is_symlink() && socket.is_symlink());
        fs::write(&destination, [])?;
        assert!(check(&dir.0).is_err());
        fs::remove_file(&destination)?;
        fs::remove_file(&lock)?;
        assert!(check(&dir.0).is_err());
        fs::write(&lock, [])?;
        assert!(check(&dir.0).is_err());
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub(super) use native::check;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_only_local_positive_singleton_owners() {
        let pid = |s: &str| local_pid(Path::new(s), "work-mac");
        assert_eq!(pid("work-mac-99"), Some(99));
        for s in [
            "work-mac-0",
            "work-mac--1",
            "work-mac-+1",
            "work-mac-99999999999",
            "/work-mac-7",
            "other-mac-12",
            "work-mac-",
            "work-mac-7/x",
        ] {
            assert_eq!(pid(s), None);
        }
    }

    #[test]
    fn reject_ambiguous_socket_destinations() {
        let socket = |s: &str| temporary_socket(Path::new(s), Path::new("/tmp"));
        assert!(socket("/tmp/org.example.1/SingletonSocket"));
        for s in [
            "/tmp/../SingletonSocket",
            "/tmp/SingletonSocket",
            "/var/a/SingletonSocket",
            "/tmp/a/b/SingletonSocket",
            "/tmp/dir/other",
            "dir/SingletonSocket",
        ] {
            assert!(!socket(s));
        }
    }
}
