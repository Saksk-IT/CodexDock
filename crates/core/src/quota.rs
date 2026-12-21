//! Protocol snapshots and decisions. Timestamps are Unix seconds. Never use
//! rounded presentation percentages for switching or recovery decisions.
use crate::{
    credits::parse_reset_credits_snapshot,
    upstream::{quota_from_protocol, CodexQuota},
};
use anyhow::{ensure, Result};
use serde_json::Value;
use std::cmp::Ordering;

pub struct Report {
    pub quota: CodexQuota,
    pub allowed: Option<bool>,
    pub credits: Option<u64>,
    pub expiry: Option<i64>,
}
impl Report {
    pub fn parse(raw: &Value) -> Result<Self> {
        let mut snapshot = &raw["rateLimitsByLimitId"]["codex"];
        if snapshot.is_null() {
            snapshot = &raw["rateLimits"];
        }
        ensure!(snapshot.is_object(), "暂未返回额度");
        let (credits, expiry) = parse_reset_credits_snapshot(&raw["rateLimitResetCredits"]);
        Ok(Self {
            quota: quota_from_protocol(snapshot)?,
            allowed: raw["ordinaryUsageAllowed"].as_bool(),
            credits,
            expiry,
        })
    }
}

impl CodexQuota {
    pub fn remaining(&self, weekly: bool) -> Option<(f64, Option<i64>)> {
        let (present, value, reset) = if weekly {
            (
                self.weekly_window_present,
                self.weekly_percentage,
                self.weekly_reset_time,
            )
        } else {
            (
                self.hourly_window_present,
                self.hourly_percentage,
                self.hourly_reset_time,
            )
        };
        let value = self.fractional_remaining[weekly as usize].unwrap_or(value as f64);
        (present? && (0.0..=100.0).contains(&value)).then_some((value, reset))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    pub short: Option<f64>,
    pub week: Option<f64>,
    pub short_reset: Option<f64>,
    pub week_reset: Option<f64>,
    pub blocked: bool,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Thresholds {
    pub short: f64,
    pub week: f64,
}
impl Default for Thresholds {
    fn default() -> Self {
        Self {
            short: 5.,
            week: 10.,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[repr(C)]
pub enum Fit {
    Ready,
    Unknown,
    Stale,
    Below,
    Flagged,
    Verify,
    Exhausted,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeBlock {
    Flagged,
    Weekly,
    Short,
    Blocked,
    Missing,
    NotFull,
    NotReset,
}

pub fn fresh(now: f64, updated: f64, clock_skew: f64) -> bool {
    (-clock_skew..=600.).contains(&(now - updated))
}

pub fn retry_seconds(failures: u32) -> u32 {
    match failures {
        0 | 1 => 60,
        2 => 300,
        3 => 900,
        _ => 1800,
    }
}

impl Limits {
    pub fn from_quota(quota: Option<&CodexQuota>, allowed: Option<bool>) -> Self {
        let window = |weekly| quota.and_then(|q| q.remaining(weekly));
        Self {
            short: window(false).map(|(v, _)| v),
            week: window(true).map(|(v, _)| v),
            short_reset: window(false).and_then(|(_, t)| t).map(|t| t as f64),
            week_reset: window(true).and_then(|(_, t)| t).map(|t| t as f64),
            blocked: allowed == Some(false),
        }
    }

    pub fn current(self, now: f64) -> bool {
        [self.short_reset, self.week_reset]
            .into_iter()
            .flatten()
            .all(|t| t > now)
    }

    pub fn hit(self, rule: Thresholds, weekly: bool, now: Option<f64>) -> bool {
        let (left, reset, threshold) = if weekly {
            (self.week, self.week_reset, rule.week)
        } else {
            (self.short, self.short_reset, rule.short)
        };
        left.is_some_and(|v| v <= threshold) && now.zip(reset).is_none_or(|(now, t)| t > now)
    }

    pub fn low(self, rule: Thresholds, now: Option<f64>) -> bool {
        self.hit(rule, false, now) || self.hit(rule, true, now)
    }

    pub fn score(self, rule: Thresholds, now: f64) -> Option<f64> {
        let (short, week) = (self.short?, self.week?);
        (!self.blocked
            && self.current(now)
            && short > rule.short
            && week > rule.week
            && short <= 100.
            && week <= 100.)
            .then_some(short.min(week))
    }

    /// Identity, expiration and current binding are checked by each adapter
    /// before this function. A stale or flagged account is never auto-picked.
    pub fn classify(
        self,
        rule: Thresholds,
        now: f64,
        updated: f64,
        flagged: bool,
        warning: bool,
    ) -> Fit {
        let current = fresh(now, updated, 0.) && self.current(now);
        if current {
            if [self.short, self.week]
                .into_iter()
                .flatten()
                .any(|x| x <= 0.)
            {
                return Fit::Exhausted;
            }
            if self.blocked {
                return Fit::Blocked;
            }
        }
        if flagged {
            return Fit::Flagged;
        }
        if warning {
            return Fit::Verify;
        }
        if self.short.is_none() || self.week.is_none() {
            return Fit::Unknown;
        }
        if !current {
            return Fit::Stale;
        }
        if self.score(rule, now).is_some() {
            Fit::Ready
        } else {
            Fit::Below
        }
    }

    /// Stable ordering: largest bottleneck first, then short, then weekly.
    pub fn compare(self, other: Self) -> Ordering {
        let pair = |q: Self| (q.short.unwrap_or(-1.), q.week.unwrap_or(-1.));
        let (h, w) = pair(self);
        let (h2, w2) = pair(other);
        h2.min(w2)
            .total_cmp(&h.min(w))
            .then_with(|| h2.total_cmp(&h))
            .then_with(|| w2.total_cmp(&w))
    }

    pub fn wake_blocker(self, flagged: bool, now: f64) -> Option<WakeBlock> {
        if flagged {
            return Some(WakeBlock::Flagged);
        }
        if self.week.is_some_and(|w| w <= 0.) {
            return Some(WakeBlock::Weekly);
        }
        if self.short.is_some_and(|h| h <= 0.) {
            return Some(WakeBlock::Short);
        }
        if self.blocked {
            return Some(WakeBlock::Blocked);
        }
        match self.short {
            None => Some(WakeBlock::Missing),
            Some(v) if v != 100. => Some(WakeBlock::NotFull),
            _ if self.short_reset.is_some_and(|r| r > now) => Some(WakeBlock::NotReset),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preferred_protocol_and_legacy_fallback_preserve_fractions() {
        let window = json!({"primary":{"windowDurationMins":300,"usedPercent":94.9},
                            "secondary":{"windowDurationMins":10080,"usedPercent":20}});
        for payload in [
            json!({"rateLimits":window}),
            json!({"rateLimitsByLimitId":{"codex":window}, "rateLimits":{}}),
        ] {
            let report = Report::parse(&payload).unwrap();
            let q = Limits::from_quota(Some(&report.quota), report.allowed);
            assert!((q.short.unwrap() - 5.1).abs() < 1e-6);
            assert_eq!(q.week, Some(80.));
            assert!(q.score(Thresholds::default(), 100.).is_some());
        }
        assert!(Report::parse(&json!({"rateLimits":{}})).is_err());
    }

    #[test]
    fn thresholds_and_reset_boundaries_do_not_round_or_promote_unknowns() {
        let q = Limits {
            short: Some(5.1),
            week: Some(10.1),
            ..Default::default()
        };
        let rule = Thresholds::default();
        let fit = |q: Limits| q.classify(rule, 1000., 400., false, false);
        assert_eq!(fit(q), Fit::Ready);
        assert_eq!(
            fit(Limits {
                short: Some(5.),
                ..q
            }),
            Fit::Below
        );
        assert_eq!(fit(Limits { week: None, ..q }), Fit::Unknown);
        assert_eq!(
            fit(Limits {
                short_reset: Some(1000.),
                ..q
            }),
            Fit::Stale
        );
        assert_eq!(fit(Limits { blocked: true, ..q }), Fit::Blocked);
        assert_eq!(q.classify(rule, 1000., 399., false, false), Fit::Stale);
        assert_eq!(q.classify(rule, 1000., 400., true, false), Fit::Flagged);
        assert_eq!(q.classify(rule, 1000., 400., false, true), Fit::Verify);
        let low = Limits {
            short: Some(5.),
            short_reset: Some(1000.),
            ..q
        };
        assert!(low.low(rule, None));
        assert!(!low.low(rule, Some(1000.)));
        assert_eq!(low.compare(q), Ordering::Greater);
        assert_eq!(q.compare(q), Ordering::Equal);
    }

    #[test]
    fn wake_and_backoff() {
        assert_eq!(
            [1, 2, 3, 4, 50].map(retry_seconds),
            [60, 300, 900, 1800, 1800]
        );
        let full = Limits {
            short: Some(100.),
            short_reset: Some(400.),
            ..Default::default()
        };
        assert_eq!(full.wake_blocker(false, 399.), Some(WakeBlock::NotReset));
        assert_eq!(full.wake_blocker(false, 400.), None);
        assert_eq!(full.wake_blocker(true, 400.), Some(WakeBlock::Flagged));
        assert_eq!(
            Limits {
                week: Some(0.),
                ..full
            }
            .wake_blocker(false, 400.),
            Some(WakeBlock::Weekly)
        );
    }
}
