//! Recovery has its own rotation so a large pool refresh cannot evict it.
use super::{append_pair, read_logs, Field, DIRECTORY, LIMIT};
use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{fmt, path::Path};

pub(super) const FILES: [&str; 2] = ["CodexDock.recovery.previous.log", "CodexDock.recovery.log"];
static WRITE_FAILED: AtomicBool = AtomicBool::new(false);

pub fn write_failed() -> bool {
    WRITE_FAILED.load(Ordering::Relaxed)
}

// The refresh ticket follows a decision across candidate retries and workers.
// The common log prefix already includes the application PID and timestamp.
#[derive(Clone, Copy, Debug)]
pub struct Trace {
    pub unit: i32,
    pub ticket: u64,
}

impl Trace {
    pub fn record(self, event: &'static str, message: impl FnOnce() -> String) {
        let Some(dir) = DIRECTORY.get() else { return };
        let line = format!(
            "recovery.{event} unit={} run={} {}",
            self.unit,
            self.ticket,
            message()
        );
        if append_pair(dir, &line, LIMIT, FILES).is_err() {
            WRITE_FAILED.store(true, Ordering::Relaxed);
        }
    }
}

pub struct Percent(pub Option<i32>);
impl Field for Percent {}
impl fmt::Display for Percent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(v) => write!(f, "{v}%"),
            None => f.write_str("未知"),
        }
    }
}

pub struct Entry {
    pub time: String,
    pub unit: i32,
    pub ticket: u64,
    pub event: String,
    pub message: String,
}

impl Entry {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.splitn(7, ' ');
        let time = chrono::DateTime::parse_from_rfc3339(fields.next()?).ok()?;
        fields.next()?.strip_prefix('v')?;
        fields.next()?.strip_prefix("pid=")?;
        let event = fields.next()?.strip_prefix("recovery.")?;
        let unit = fields.next()?.strip_prefix("unit=")?.parse().ok()?;
        let ticket = fields.next()?.strip_prefix("run=")?.parse().ok()?;
        let message = fields.next()?;
        Some(Self {
            time: time.format("%m-%d %H:%M:%S").to_string(),
            unit,
            ticket,
            event: event.to_owned(),
            message: message.to_owned(),
        })
    }
}

pub fn history(root: &Path, unit: Option<i32>) -> Result<Vec<Entry>> {
    let data = read_logs(root, &FILES)?;
    Ok(String::from_utf8_lossy(&data)
        .lines()
        .rev()
        .filter_map(Entry::parse)
        .filter(|e| unit.is_none_or(|n| n == e.unit))
        .collect())
}

#[cfg(test)]
pub fn init_isolated(root: &Path) {
    // Only used inside the dedicated process for the fake CLI/desktop test.
    DIRECTORY.set(root.join("logs")).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Sandbox;
    use std::fs;

    #[test]
    fn recovery_rotation_filters_and_exports_both_files() -> Result<()> {
        let temp = Sandbox::new();
        let dir = temp.0.join("logs");
        for n in 1..=3 {
            append_pair(
                &dir,
                &format!("recovery.check unit={n} run={n} 定时刷新 · 余量充足"),
                120,
                FILES,
            )?;
        }
        let entries = history(&temp.0, None)?;
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[0].ticket, entries[1].ticket), (3, 2));
        assert_eq!(history(&temp.0, Some(2))?.len(), 1);
        assert!(history(&temp.0, Some(1))?.is_empty());
        assert!(Entry::parse("invalid").is_none());
        fs::write(dir.join("CodexDock.recovery.private.log"), "excluded")?;
        let dest = temp.0.join("report.log");
        crate::diagnostics::export(&temp.0, &dest)?;
        let text = fs::read_to_string(dest)?;
        assert!(text.contains("unit=2") && text.contains("unit=3"));
        assert!(!text.contains("unit=1") && !text.contains("excluded"));
        Ok(())
    }
}
