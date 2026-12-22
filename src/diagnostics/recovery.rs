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

pub struct Percent(pub Option<f64>);
impl Field for Percent {}
impl fmt::Display for Percent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(v) = self.0 else {
            return f.write_str("未知");
        };
        let val = format!("{v:.6}");
        let whole = v.floor();
        if v != whole && (v - whole) < 0.0000005 {
            return write!(f, ">{whole}%");
        }
        if v != whole && (v.ceil() - v) < 0.0000005 {
            return write!(f, "<{}%", v.ceil());
        }
        write!(f, "{}%", val.trim_end_matches('0').trim_end_matches('.'))
    }
}

pub type RunKey = (u32, i32, u64);

#[derive(Clone)]
pub struct Entry {
    pid: u32,
    pub time: String,
    pub stamp: i64,
    pub unit: i32,
    pub ticket: u64,
    pub event: String,
    pub message: String,
}

impl Entry {
    pub fn key(&self) -> RunKey {
        (self.pid, self.unit, self.ticket)
    }
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.splitn(7, ' ');
        let time = chrono::DateTime::parse_from_rfc3339(fields.next()?).ok()?;
        fields.next()?.strip_prefix('v')?;
        let pid = fields.next()?.strip_prefix("pid=")?.parse().ok()?;
        let event = fields.next()?.strip_prefix("recovery.")?;
        let unit = fields.next()?.strip_prefix("unit=")?.parse().ok()?;
        let ticket = fields.next()?.strip_prefix("run=")?.parse().ok()?;
        let message = fields.next()?;
        Some(Self {
            pid,
            stamp: time.timestamp(),
            time: time.format("%m-%d %H:%M:%S").to_string(),
            unit,
            ticket,
            event: event.to_owned(),
            message: message.to_owned(),
        })
    }
}

// Input is newest first. A ticket is local to one manager and instance.
// Keep the original events for drill-down and legacy log compatibility.
pub fn summaries(entries: &[Entry]) -> Vec<Entry> {
    use std::collections::HashMap;
    let mut by_key: HashMap<RunKey, usize> = HashMap::new();
    let mut groups: Vec<Vec<&Entry>> = Vec::new();
    for entry in entries {
        if entry.event == "check" {
            continue;
        }
        if entry.ticket == 0 {
            groups.push(vec![entry]);
            continue;
        }
        let index = *by_key.entry(entry.key()).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[index].push(entry);
    }
    groups
        .into_iter()
        .map(|group| {
            let mut latest = group[0].clone();
            let mut lines = Vec::new();
            for stage in ["trigger", "verified"] {
                if let Some(e) = group.iter().skip(1).find(|e| e.event == stage) {
                    lines.push(e.message.as_str());
                }
            }
            // Legacy "switch" entries covered both closing the old window
            // and a committed binding. Only the latter proves a switch.
            let switched = group.iter().any(|e| {
                e.event == "switched"
                    || e.event == "switch" && e.message.starts_with("已切换到核验通过的备用账号")
            });
            let result = if switched
                && !matches!(latest.event.as_str(), "switch" | "switched" | "rollback")
                && !latest.message.contains("已换号")
            {
                format!("已换号 · {}", latest.message)
            } else {
                latest.message.clone()
            };
            lines.push(&result);
            latest.message = lines.join("\n");
            latest
        })
        .collect()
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
    fn summarize_by_process_unit_and_ticket_without_hiding_failed_checks() {
        let inputs = [
            "pid=20 recovery.error unit=1 run=7 刷新失败，未触发换号",
            "pid=10 recovery.check unit=1 run=8 尚未达到阈值",
            "pid=10 recovery.wait unit=2 run=7 等待审批",
            "pid=10 recovery.monitor unit=1 run=7 已恢复 2 条",
            "pid=10 recovery.switch unit=1 run=7 已切换到核验通过的备用账号",
            "pid=10 recovery.verified unit=1 run=7 备用账号核验通过",
            "pid=10 recovery.trigger unit=1 run=7 周额度达到阈值",
        ];
        let events = inputs
            .map(|s| Entry::parse(&format!("2026-12-18T11:00:00+08:00 v0.4.18 {s}")).unwrap());
        let summary = summaries(&events);
        assert_eq!(summary.len(), 3);
        assert_eq!(summary[0].message, "刷新失败，未触发换号");
        assert_eq!(summary[1].message, "等待审批");
        assert_eq!(
            summary[2].message,
            "周额度达到阈值\n备用账号核验通过\n已换号 · 已恢复 2 条"
        );
    }

    #[test]
    fn closing_a_window_is_not_proof_of_a_switch() {
        let events = [
            "error unit=1 run=9 绑定失败",
            "switch unit=1 run=9 原实例已关闭，准备切换绑定",
        ]
        .map(|line| {
            Entry::parse(&format!(
                "2026-12-18T11:00:00+08:00 v0.4.16 pid=6 recovery.{line}"
            ))
            .unwrap()
        });
        assert_eq!(summaries(&events)[0].message, "绑定失败");
    }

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
