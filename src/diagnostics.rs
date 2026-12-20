//! Local, bounded diagnostics shared by the UI, launcher and proxy supervisors.
//! No free-form payloads: only literal event names, fixed labels and numbers.
use anyhow::{ensure, Context, Result};
use chrono::Local;
use std::{
    fmt,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, OnceLock},
    time::Duration,
};

const LIMIT: u64 = 512 * 1024;
const CURRENT: &str = "CodexDock.log";
const PREVIOUS: &str = "CodexDock.previous.log";
pub mod recovery;
static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
tokio::task_local! { pub static TASK: u64; }

pub fn init() {
    if let Ok(root) = crate::root() {
        let _ = DIRECTORY.set(root.join("logs"));
    }
}

// Deliberately no String, arbitrary &str, Path, Error or blanket Debug impl.
pub trait Field: fmt::Display {}
impl Field for &'static str {}
impl Field for bool {}
impl Field for u16 {}
impl Field for u32 {}
impl Field for i32 {}
impl Field for u64 {}
impl Field for usize {}
impl Field for u128 {}
impl Field for Failure {}

pub fn field(value: impl Field) -> impl fmt::Display {
    value
}

macro_rules! diagnostic {
    ($event:literal $(, $field:ident = $value:expr)* $(,)?) => {
        $crate::diagnostics::record(|| format!(
            concat!($event, $(" ", stringify!($field), "={}"),*),
            $($crate::diagnostics::field($value)),*
        ))
    };
}

// As for diagnostic!, keep account data, paths and CLI output out of both
// the human-readable history and the exported log.
macro_rules! recovery {
    ($trace:expr, $event:literal, $message:literal $(, $value:expr)* $(,)?) => {{
        let trace: $crate::diagnostics::recovery::Trace = $trace;
        trace.record($event, || format!(
            concat!($message), $($crate::diagnostics::field($value)),*
        ))
    }};
}

// A transport error can embed a complete URL or account response. Convert
// known failures to fixed categories, even for nested error chains.
pub struct Failure(&'static str, Option<i32>);
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)?;
        if let Some(code) = self.1 {
            write!(f, "({code})")?;
        }
        Ok(())
    }
}
pub fn category(text: &str) -> &'static str {
    let text = text.to_ascii_lowercase();
    for (name, patterns) in [
        (
            "timeout",
            &["超时", "timed out", "timeout", "deadline exceeded"][..],
        ),
        (
            "dns",
            &[
                "no such host",
                "lookup ",
                "resolve host",
                "dns lookup",
                "name resolution",
            ],
        ),
        ("refused", &["refused", "拒绝连接"]),
        (
            "reset",
            &["reset by peer", "forcibly closed", "eof", "broken pipe"],
        ),
        ("tls", &["tls", "certificate", "handshake", "x509", "证书"]),
        ("unreachable", &["unreachable", "no route", "无法连接"]),
        (
            "access_denied",
            &["permission denied", "access is denied", "拒绝访问"],
        ),
        (
            "auth",
            &[
                "http 401",
                "unauthorized",
                "需要重新授权",
                "登录已失效",
                "尚未登录",
            ],
        ),
        ("forbidden", &["http 403", "forbidden"]),
        (
            "rate_limited",
            &[
                "http 429",
                "too many requests",
                "usage limit",
                "usage_limit_exceeded",
                "rate_limit_exceeded",
            ],
        ),
        (
            "profile_busy",
            &["独立桌面已打开", "目录被占用", "后台进程仍在运行"],
        ),
        ("working_dir", &["项目目录不存在"]),
        (
            "process_unconfirmed",
            &[
                "未确认独立桌面",
                "未找到独立桌面",
                "未确认窗口归属",
                "未能核对实例目录",
            ],
        ),
        ("proxy_mismatch", &["代理设置与所选节点不一致"]),
        ("process_exit", &["进程已退出", "提前退出"]),
        ("package", &["商店包", "商店激活"]),
        ("core", &["mihomo", "代理启动"]),
        ("proxy", &["代理", "proxy"]),
        ("mismatch", &["不匹配", "不一致"]),
    ] {
        if patterns.iter().any(|s| text.contains(s)) {
            return name;
        }
    }
    "other"
}

pub fn failure(error: &anyhow::Error) -> Failure {
    let kind = if error.is::<crate::launch::ProcessDenied>() {
        "process_access_denied"
    } else if error.is::<crate::proxy::ConnectionFailure>() {
        "proxy_connection"
    } else {
        "other"
    };
    let mut result = Failure(kind, None);
    for cause in error.chain() {
        if result.0 == "other" {
            result.0 = category(&cause.to_string());
        }
        if let Some(err) = cause.downcast_ref::<io::Error>() {
            result.1 = err.raw_os_error();
        } else if let Some(err) = cause.downcast_ref::<windows::core::Error>() {
            result.1 = Some(err.code().0);
        }
    }
    result
}

// Use a separate lock file so rollover and export see the same two generations,
// including when the user restarts the manager while instances keep running.
fn guard(dir: &Path) -> io::Result<(File, MutexGuard<'static, ()>)> {
    // Queue local readers and writers so a busy thread cannot exhaust another
    // thread's file-lock retries. Drop the file before admitting the next one.
    static LOCAL: Mutex<()> = Mutex::new(());
    fs::create_dir_all(dir)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("writer.lock"))?;
    for _ in 0..10 {
        let local = LOCAL.lock().unwrap_or_else(|e| e.into_inner());
        match file.try_lock() {
            Ok(()) => return Ok((file, local)),
            Err(fs::TryLockError::WouldBlock) => drop(local),
            Err(fs::TryLockError::Error(err)) => return Err(err),
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Err(io::ErrorKind::WouldBlock.into())
}

fn append(dir: &Path, event: &str, limit: u64) -> io::Result<()> {
    append_pair(dir, event, limit, [PREVIOUS, CURRENT])
}

fn append_pair(
    dir: &Path,
    event: &str,
    limit: u64,
    [previous, current]: [&str; 2],
) -> io::Result<()> {
    let _guard = guard(dir)?;
    let path = dir.join(current);
    let line = format!(
        "{} v{} pid={} {event}\r\n",
        Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z"),
        crate::update::VERSION,
        std::process::id()
    );
    if fs::metadata(&path).is_ok_and(|m| m.len() + line.len() as u64 > limit) {
        fs::rename(&path, dir.join(previous))?;
    }
    File::options()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

pub fn record(event: impl FnOnce() -> String) {
    let Some(dir) = DIRECTORY.get() else { return };
    // A locked file or a full disk must not prevent launch or proxy cleanup.
    let _ = append(dir, &event(), LIMIT);
}

fn read_logs(root: &Path, names: &[&str]) -> Result<Vec<u8>> {
    let dir = root.join("logs");
    let mut data = Vec::new();
    {
        let _guard = guard(&dir).context("暂时无法读取诊断日志，请稍后重试")?;
        for name in names {
            let path = dir.join(name);
            if path.try_exists()? {
                let file = File::open(path)?;
                ensure!(file.metadata()?.len() <= LIMIT, "日志文件过大");
                if !data.is_empty() && !data.ends_with(b"\n") {
                    data.push(b'\n');
                }
                file.take(LIMIT).read_to_end(&mut data)?;
            }
        }
    }
    Ok(data)
}

pub fn export(root: &Path, dest: &Path) -> Result<()> {
    ensure!(
        dest.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("log")),
        "请将诊断日志另存为 .log 文件"
    );
    let data = read_logs(
        root,
        &[PREVIOUS, CURRENT, recovery::FILES[0], recovery::FILES[1]],
    )?;
    ensure!(!data.is_empty(), "还没有诊断记录，请重试出错的操作后再导出");
    let mut file = File::create_new(dest).context("请选择新的日志文件名和可写入的位置")?;
    file.write_all(&data)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Sandbox;

    #[test]
    fn export_combines_only_rotated_diagnostics_and_never_overwrites() -> Result<()> {
        let temp = Sandbox::new();
        let dir = temp.0.join("logs");
        let dest = temp.0.join("report.log");
        assert!(export(&temp.0, &dest).is_err());
        fs::write(dir.join("private.log"), b"must-not-export")?;
        fs::write(temp.0.join("auth.json"), b"secret")?;
        for id in 1..=4 {
            append(&dir, &format!("desktop.test index={id}"), 100)?;
        }
        export(&temp.0, &dest)?;
        let text = fs::read_to_string(&dest)?;
        assert_eq!(text.lines().count(), 2);
        assert!(text.lines().next().unwrap().ends_with("index=3"));
        assert!(text.lines().last().unwrap().ends_with("index=4"));
        assert!(!text.contains("must-not-export") && !text.contains("secret"));
        assert!(export(&temp.0, &dest).is_err());
        assert!(export(&temp.0, &temp.0.join("auth.json")).is_err());
        assert_eq!(fs::read_to_string(dest)?, text);
        assert_eq!(fs::read(temp.0.join("auth.json"))?, b"secret");
        Ok(())
    }

    #[test]
    fn only_fixed_categories_and_os_codes_survive_errors() {
        let raw =
            "TLS handshake: alice@example.org https://private.invalid/token?secret=abc\r\napp.fake";
        let e = anyhow::Error::new(io::Error::from_raw_os_error(5)).context(raw);
        assert_eq!(failure(&e).to_string(), "tls(5)");
        assert_eq!(category("dial tcp 192.0.2.9:40123 i/o timeout"), "timeout");
        assert_eq!(category("private@example.org:40123"), "other");
        assert_eq!(category("登录失败，HTTP 403"), "forbidden");
        assert_eq!(
            category("未确认窗口归属。已保留代理"),
            "process_unconfirmed"
        );
        assert_eq!(
            category("已保留代理，但未能核对实例目录"),
            "process_unconfirmed"
        );
        assert_eq!(category("代理设置与所选节点不一致"), "proxy_mismatch");
    }

    #[test]
    fn busy_log_file_still_returns_would_block_then_recovers() -> io::Result<()> {
        let temp = Sandbox::new();
        let dir = temp.0.join("logs");
        fs::create_dir_all(&dir)?;
        let other = File::create(dir.join("writer.lock"))?;
        other.try_lock().unwrap();
        let err = append(&dir, "busy", LIMIT).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        other.unlock()?;
        append(&dir, "resumed", LIMIT)?;
        let text = fs::read_to_string(dir.join(CURRENT))?;
        assert_eq!(text.lines().count(), 1);
        assert!(text.trim_end().ends_with("resumed"));
        Ok(())
    }

    #[test]
    fn concurrent_writers_leave_valid_separate_events() {
        let temp = Sandbox::new();
        let dir = temp.0.join("logs");
        let start = std::sync::Barrier::new(3);
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    start.wait();
                    for _ in 0..8 {
                        append(&dir, "proxy.ready unit=2", LIMIT).unwrap();
                    }
                });
            }
        });
        let text = fs::read_to_string(dir.join(CURRENT)).unwrap();
        assert_eq!(text.lines().count(), 24);
        assert!(text
            .lines()
            .all(|line| line.ends_with("proxy.ready unit=2")));
    }
}
