use crate::upstream::{CodexQuota, InstanceLaunchMode, InstanceProfile};
use anyhow::{ensure, Context, Result};
use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const DEFAULT_WAKE_PROMPT: &str = "ciallo";
pub const DEFAULT_TEST_PROMPT: &str = "ciallo";
pub const DEFAULT_TEST_MODEL: &str = "gpt-6.3-astra";
pub const PELICAN_LABEL: &str = "鹈鹕测试";
const DEFAULT_RUNNING_REFRESH: i64 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestSettings {
    pub model: String,
    pub effort: String,
}

impl TestSettings {
    pub fn default_effort(model: &str) -> &'static str {
        if model == DEFAULT_TEST_MODEL {
            "max"
        } else {
            "medium"
        }
    }

    pub fn new(model: &str, effort: &str) -> Result<Self> {
        let model = model.trim();
        ensure!(!model.is_empty(), "请选择或输入模型");
        ensure!(
            model.len() <= 128
                && !model.starts_with('-')
                && !model.contains(|c: char| c.is_whitespace() || c.is_control()),
            "请输入有效的模型名称（最多 128 字节，不能包含空格）"
        );
        ensure!(
            crate::upstream::TEST_EFFORTS
                .iter()
                .any(|&(id, _)| id == effort),
            "请选择思考强度"
        );
        Ok(Self {
            model: model.into(),
            effort: effort.into(),
        })
    }

    pub fn summary(&self) -> String {
        format!("{}  ·  {}", self.model, self.effort)
    }
}

#[test]
fn benchmark_selection_is_validated_before_scheduling() {
    assert_eq!(TestSettings::default_effort(DEFAULT_TEST_MODEL), "max");
    for &(id, _) in crate::upstream::TEST_EFFORTS {
        assert_eq!(
            TestSettings::new("  custom-id  ", id).unwrap().model,
            "custom-id"
        );
    }
    for invalid in ["", " -c", "bad model", "bad\nmodel", &"a".repeat(129)] {
        assert!(TestSettings::new(invalid, "max").is_err());
    }
    assert!(TestSettings::new(DEFAULT_TEST_MODEL, "bogus").is_err());
}

pub fn now() -> i64 {
    Local::now().timestamp()
}
pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}

/// The account names and their order are captured when the send is confirmed.
/// Only the quality flag is looked up in the current account library.
pub struct TestBatch {
    pub id: i64,
    pub started: i64,
    pub label: String,
    pub prompt: String,
    // Older batches did not capture explicit model settings.
    pub settings: Option<TestSettings>,
    pub rows: Vec<TestRow>,
}

pub struct TestRow {
    pub ticket: Option<u64>,
    pub account_id: String,
    pub account: String,
    pub outcome: Option<Result<String, String>>,
}

impl TestBatch {
    // Action 0 belongs to the prompt. Account positions can change while testing.
    pub fn account_index(&self, model: &Model, action: usize) -> Option<usize> {
        let row = self.rows.get(action.checked_sub(1)?)?;
        model.accounts.iter().position(|a| a.id == row.account_id)
    }
}

impl TestRow {
    pub fn text(&self) -> &str {
        match &self.outcome {
            Some(Ok(text) | Err(text)) => text,
            None => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Access {
    #[default]
    Pending,
    Imported,
    Verified,
    Reauthorize,
    Offline,
}
impl Access {
    pub fn text(&self) -> &'static str {
        match self {
            Self::Pending => "待授权",
            Self::Imported => "待刷新验证",
            Self::Verified => "已验证",
            Self::Reauthorize => "需重新授权",
            Self::Offline => "刷新失败",
        }
    }
    pub fn retryable(&self) -> bool {
        matches!(self, Self::Imported | Self::Offline)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoVerify {
    pub retry_failed: bool,
    pub verify_imported: bool,
}
impl Default for AutoVerify {
    fn default() -> Self {
        Self {
            retry_failed: true,
            verify_imported: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RefreshRetry {
    pub failures: u32,
    pub at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshGroup {
    Pool,
    Running,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Contact {
    pub email: String,
    #[serde(rename = "displayName", alias = "alias")]
    pub alias: String,
    pub tags: Vec<String>,
    pub note: String,
    pub structure: String,
    pub group: String,
    pub plan: String,
    #[serde(rename = "validUntil", alias = "until")]
    pub until: String,
}
impl Contact {
    pub fn clean(&mut self) -> Result<()> {
        self.email = self.email.trim().to_owned();
        let (local, host) = self.email.split_once('@').context("请输入有效的账号邮箱")?;
        ensure!(
            !local.is_empty()
                && !host.starts_with('.')
                && !host.ends_with('.')
                && host.contains('.')
                && self.email.len() <= 254
                && !self.email.contains("----")
                && !host.contains('@')
                && !self
                    .email
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control()),
            "请只输入账号邮箱，不要输入密码或验证码"
        );
        self.until = self.until.trim().replace('/', "-");
        ensure!(
            self.until.is_empty() || NaiveDate::parse_from_str(&self.until, "%Y-%m-%d").is_ok(),
            "有效期请使用 YYYY-MM-DD 或留空"
        );
        self.tags = self
            .tags
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        let mut seen = std::collections::HashSet::new();
        self.tags.retain(|tag| seen.insert(tag.clone()));
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct Workspace {
    pub account_id: Option<String>,
    pub organization_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Account {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<Uuid>,
    /// Relative to the application root. A bound account always uses the
    /// instance's live login, including rotations made by Desktop itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_dir: Option<String>,
    pub contact: Contact,
    /// Unix time of the current flag. Older or imported tags may lack a date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low_quality_at: Option<i64>,
    pub access: Access,
    pub uid: Option<String>,
    pub workspace: Workspace,
    pub workspace_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub portable: Option<crate::protected::Protected>,
    pub quota: Option<CodexQuota>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skydive: Option<crate::skydive_quota::Trial>,
    pub allowed: Option<bool>,
    pub updated: i64,
    pub issue: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry: Option<RefreshRetry>,
    pub cards: Option<u64>,
    pub card_until: Option<i64>,
    pub daily: BTreeMap<String, u64>,
}
impl Account {
    pub fn same_identity(&self, other: &Account) -> bool {
        self.contact
            .email
            .eq_ignore_ascii_case(&other.contact.email)
            || (self.uid.is_some() && self.uid == other.uid)
    }
    pub fn new(mut contact: Contact) -> Result<Self> {
        contact.clean()?;
        Ok(Self {
            id: new_id(),
            contact,
            ..Self::default()
        })
    }
    pub fn home(&self, root: &Path) -> PathBuf {
        root.join(self.directory().replace('/', "\\"))
    }
    pub fn directory(&self) -> String {
        self.login_dir
            .clone()
            .unwrap_or_else(|| format!("profiles/{}", self.id))
    }
    pub fn detach(&mut self) {
        self.login_dir = Some(format!("accounts/{}", self.id));
    }
    pub fn low_quality(&self) -> bool {
        self.contact.tags.iter().any(|s| s == "降智")
    }
    pub fn edit_contact(&mut self, contact: Contact) {
        let was_marked = self.low_quality();
        self.contact = contact;
        let marked = self.low_quality();
        if marked != was_marked {
            self.low_quality_at = marked.then(now);
        }
    }
    /// Remaining percentage and reset time of one window. The 5-hour window
    /// cannot be used while the weekly window is exhausted, so it then reads as
    /// 0% until the weekly reset, whatever the upstream 5-hour figure says.
    pub fn limit(&self, weekly: bool) -> Option<(i32, Option<i64>)> {
        let q = self.quota.as_ref()?;
        let week = q
            .weekly_window_present?
            .then_some((q.weekly_percentage, q.weekly_reset_time));
        if weekly {
            return week;
        }
        if !q.hourly_window_present? {
            return None;
        }
        Some(match week {
            Some((..=0, reset)) if q.fractional_remaining[1].is_none() => {
                (0, reset.or(q.hourly_reset_time))
            }
            _ => (q.hourly_percentage, q.hourly_reset_time),
        })
    }
    pub fn active(&self) -> bool {
        self.access == Access::Verified
    }
    pub fn can_verify(&self) -> bool {
        self.active() || self.access.retryable()
    }
    pub fn refresh_due(&self, periodic: bool, t: i64) -> bool {
        // A regular quota check must never bypass an account's backoff.
        // Older versions saved the failure but had no retry deadline.
        match self.access {
            Access::Offline => self.retry.is_none_or(|r| t >= r.at),
            _ => periodic,
        }
    }
    pub fn refresh_failed(&mut self, at: i64) {
        let failures = self.retry.map_or(1, |r| r.failures.saturating_add(1));
        let minutes = match failures {
            1 => 1,
            2 => 5,
            3 => 15,
            _ => 30,
        };
        self.access = Access::Offline;
        self.retry = Some(RefreshRetry {
            failures,
            at: at + minutes * 60,
        });
    }
    pub fn can_wake(&self) -> bool {
        self.wake_blocker().is_none()
    }
    /// Return the reason and the reset time of the window it refers to, if any.
    pub fn wake_blocker(&self) -> Option<(&'static str, Option<i64>)> {
        if !self.active() {
            return Some(("账号未验证", None));
        }
        if self.low_quality() {
            return Some(("已标记降智", None));
        }
        if let Some((..=0, reset)) = self.limit(true) {
            return Some(("周额度已用完", reset));
        }
        let short = self.limit(false);
        if let Some((..=0, reset)) = short {
            return Some(("5 小时额度已用完", reset));
        }
        if self.allowed == Some(false) {
            return Some(("普通请求不可用", None));
        }
        match short {
            None => Some(("未获取到 5 小时额度", None)),
            Some((left, reset)) if left != 100 => Some(("5 小时额度未满", reset)),
            Some((_, Some(t))) if t > now() => Some(("5 小时重置时间未到", Some(t))),
            _ => None,
        }
    }
    pub fn expiring(&self) -> bool {
        NaiveDate::parse_from_str(&self.contact.until, "%Y-%m-%d")
            .is_ok_and(|date| (0..=3).contains(&(date - Local::now().date_naive()).num_days()))
    }
    // Decisions use each real window separately, before rounding or applying the
    // display convention that an exhausted week also empties the 5h bar.
    pub fn remaining(&self, weekly: bool) -> Option<(f64, Option<i64>)> {
        let q = self.quota.as_ref()?;
        let (present, value, reset) = if weekly {
            (
                q.weekly_window_present,
                q.weekly_percentage,
                q.weekly_reset_time,
            )
        } else {
            (
                q.hourly_window_present,
                q.hourly_percentage,
                q.hourly_reset_time,
            )
        };
        let value = q.fractional_remaining[weekly as usize].unwrap_or(value as f64);
        (present? && (0.0..=100.0).contains(&value)).then_some((value, reset))
    }
    pub fn recommendation_order(&self, other: &Self) -> std::cmp::Ordering {
        let values = |a: &Self| {
            let remaining = |w| a.remaining(w).map(|v| v.0).unwrap_or(-1.);
            (remaining(false), remaining(true))
        };
        let (h, w) = values(self);
        let (h2, w2) = values(other);
        h2.min(w2)
            .total_cmp(&h.min(w))
            .then_with(|| h2.total_cmp(&h))
            .then_with(|| w2.total_cmp(&w))
    }
    pub fn eligible(&self, rule: &Rule) -> bool {
        self.active()
            && !self.low_quality()
            && self.allowed != Some(false)
            && (0..=600).contains(&(now() - self.updated))
            && (self.contact.until.is_empty()
                || self.contact.until >= Local::now().format("%Y-%m-%d").to_string())
            && [false, true].into_iter().all(|w| {
                self.remaining(w).is_some_and(|(v, t)| {
                    v > f64::from(if w { rule.weekly } else { rule.hourly })
                        && t.is_none_or(|x| x > now())
                })
            })
    }
    pub fn total(&self, days: i64) -> Option<u64> {
        if self.daily.is_empty() {
            return None;
        }
        let today = Local::now().date_naive();
        (0..days)
            .filter_map(|d| {
                self.daily
                    .get(&(today - chrono::Duration::days(d)).to_string())
            })
            .copied()
            .reduce(u64::saturating_add)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    // The original "enabled" switch only controlled quota notifications.
    #[serde(rename = "enabled")]
    pub quota_alert: bool,
    pub auto_resume: bool,
    pub multi: bool,
    pub parallel: u8,
    pub serial_directory: bool,
    pub allow_interrupt: bool,
    pub excluded_projects: Vec<String>,
    pub hourly: i32,
    pub weekly: i32,
    pub prompt: String,
}
impl Default for Rule {
    fn default() -> Self {
        Self {
            quota_alert: false,
            auto_resume: false,
            multi: false,
            parallel: 5,
            serial_directory: false,
            allow_interrupt: false,
            excluded_projects: Vec::new(),
            hourly: 5,
            weekly: 10,
            prompt: "请核对上次已完成的工作和仍在运行的操作，从中断处继续。避免重复提交、发布、付款或发送消息。无法确认操作结果时先询问。".into(),
        }
    }
}
impl Rule {
    pub fn batch(&self, unit: &Unit) -> bool {
        self.auto_resume && self.multi && unit.profile.launch_mode == InstanceLaunchMode::App
    }
    pub fn mode(&self) -> &'static str {
        if self.auto_resume && self.multi {
            "多会话恢复"
        } else if self.auto_resume {
            "自动恢复"
        } else if self.quota_alert {
            "仅提醒"
        } else {
            "已关闭"
        }
    }
    pub fn hit(&self, a: &Account) -> bool {
        (self.quota_alert || self.auto_resume)
            && a.active()
            && [false, true].into_iter().any(|w| {
                a.remaining(w)
                    .is_some_and(|(v, _)| v <= f64::from(if w { self.weekly } else { self.hourly }))
            })
    }
    pub fn should_switch(&self, a: &Account) -> bool {
        self.auto_resume
            && self.hit(a)
            && !self.prompt.trim().is_empty()
            && (0..=600).contains(&now().saturating_sub(a.updated))
            && [false, true].into_iter().any(|w| {
                a.remaining(w).is_some_and(|(v, reset)| {
                    v <= f64::from(if w { self.weekly } else { self.hourly })
                        && reset.is_none_or(|t| t > now())
                })
            })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecoveryCheck {
    #[default]
    Idle,
    Pending {
        ticket: u64,
        wait: Option<&'static str>,
    },
    Waiting(&'static str),
}

impl RecoveryCheck {
    pub fn pending(ticket: u64) -> Self {
        Self::Pending { ticket, wait: None }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum RecoveryResult {
    Switched,
    Unconfirmed,
    Completed,
    Failed,
    Cancelled,
}
impl RecoveryResult {
    pub fn label(self) -> &'static str {
        match self {
            Self::Switched => "已换号，无需续跑",
            Self::Unconfirmed => "续跑结果待确认",
            Self::Completed => "已换号并续跑完成",
            Self::Failed => "续跑未完成",
            Self::Cancelled => "已停止续跑",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryRecord {
    pub at: i64,
    pub turn: Uuid,
    pub result: RecoveryResult,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingProxy {
    // A pending return to the default network must survive a JSON round trip.
    pub node: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Unit {
    pub number: i32,
    pub profile: InstanceProfile,
    pub custom: Option<Rule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_recovery: Option<RecoveryRecord>,
    #[serde(skip)]
    pub recovery_check: RecoveryCheck,
    #[serde(default)]
    pub birth: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<Uuid>,
    #[serde(skip)]
    pub background: bool,
    #[serde(skip)]
    pub process_issue: Option<&'static str>,
    /// Kept on the instance across account switches and directory restores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_proxy: Option<PendingProxy>,
    /// Explicitly selected old profile, applied only at the next launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_from: Option<Uuid>,
}
impl Unit {
    pub fn new(number: i32, name: String, dir: Option<String>) -> Self {
        let id = new_id();
        Self {
            number,
            custom: None,
            last_recovery: None,
            recovery_check: RecoveryCheck::Idle,
            birth: 0,
            boot_id: None,
            background: false,
            process_issue: None,
            proxy: None,
            pending_proxy: None,
            restore_from: None,
            profile: InstanceProfile {
                user_data_dir: format!("instances/{id}"),
                id,
                name,
                working_dir: dir,
                extra_args: String::new(),
                bind_account_id: None,
                launch_mode: InstanceLaunchMode::App,
                created_at: now(),
                last_launched_at: None,
                last_pid: None,
            },
        }
    }
    pub fn bound(&self) -> Option<&str> {
        self.profile.bind_account_id.as_deref()
    }
    pub fn home(&self, root: &Path) -> PathBuf {
        root.join(self.profile.user_data_dir.replace('/', "\\"))
    }
    pub fn project_dir(&self, root: &Path) -> PathBuf {
        self.profile
            .working_dir
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("workspaces").join(&self.profile.id))
    }
    // Through 0.3.3 userDataDir was a placeholder equal to the instance ID.
    // Preserve paths in place: thread indexes and host IDs contain absolute paths.
    pub fn adopt_legacy_home(&mut self) {
        if self.profile.user_data_dir == self.profile.id {
            self.profile.user_data_dir = match self.bound() {
                Some(id) => format!("profiles/{id}"),
                None => format!("instances/{}", self.profile.id),
            };
        }
    }
    pub fn launch_proxy(&self) -> Option<Uuid> {
        self.pending_proxy
            .as_ref()
            .map_or(self.proxy, |change| change.node)
    }

    pub fn configure_proxy(&mut self, node: Option<Uuid>) {
        // The running client and accounts following it keep their current
        // route until the tracked process exits. No desktop files are touched.
        if self.profile.last_pid.is_some() {
            self.pending_proxy = (node != self.proxy).then_some(PendingProxy { node });
        } else {
            self.proxy = node;
            self.pending_proxy = None;
        }
    }

    pub fn stopped(&mut self) {
        self.recovery_check = RecoveryCheck::Idle;
        if let Some(change) = self.pending_proxy.take() {
            self.proxy = change.node;
        }
        self.profile.last_pid = None;
        self.boot_id = None;
        self.background = false;
        self.process_issue = None;
        self.birth = 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuotaEntry {
    pub number: i32,
    pub name: String,
    pub remaining: [Option<i32>; 2],
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    /// Persisted independently of routine quota updates.
    #[serde(skip)]
    pub proxies: Vec<crate::proxy::Route>,
    pub units: Vec<Unit>,
    pub accounts: Vec<Account>,
    pub global: Rule,
    /// Pool interval in seconds. Keep the original settings key on upgrade.
    pub refresh: i64,
    /// Absent in versions with a single timer. An explicit zero means manual.
    pub running_refresh: Option<i64>,
    pub auto_verify: AutoVerify,
    pub taskbar_quota: bool,
    pub taskbar_sessions: bool,
    /// Older installations inherit the existing automatic check preference.
    pub desktop_checks: Option<bool>,
    pub updates: crate::update::Settings,
}
impl Model {
    pub fn check_desktop_updates(&self) -> bool {
        self.desktop_checks.unwrap_or(self.updates.automatic)
    }
    pub fn monitor_sessions(&self) -> bool {
        self.taskbar_quota && self.taskbar_sessions
    }
    pub fn needs_desktop_link(&self, i: usize) -> bool {
        let unit = &self.units[i];
        unit.profile.launch_mode == InstanceLaunchMode::App
            && (self.monitor_sessions() || self.rule(i).batch(unit))
    }
    pub fn running_interval(&self) -> i64 {
        // Older settings have one interval. Preserve manual mode and faster checks.
        self.running_refresh
            .unwrap_or_else(|| self.refresh.min(DEFAULT_RUNNING_REFRESH))
    }
    pub fn auto_refresh_group(&self, a: &Account) -> Option<RefreshGroup> {
        let enabled = match a.access {
            Access::Verified => true,
            Access::Imported => self.auto_verify.verify_imported,
            Access::Offline => self.auto_verify.retry_failed,
            Access::Pending | Access::Reauthorize => false,
        };
        if !enabled {
            return None;
        }
        // Only the exact workspace bound to a live instance is in use.
        if self
            .units
            .iter()
            .any(|u| u.profile.last_pid.is_some() && u.bound() == Some(a.id.as_str()))
        {
            (self.running_interval() > 0).then_some(RefreshGroup::Running)
        } else {
            (self.refresh > 0).then_some(RefreshGroup::Pool)
        }
    }
    pub fn fresh() -> Self {
        Self {
            units: ["前端开发", "接口开发", "自动化测试"]
                .iter()
                .enumerate()
                .map(|(i, n)| Unit::new(i as i32 + 1, n.to_string(), None))
                .collect(),
            refresh: 120,
            running_refresh: Some(DEFAULT_RUNNING_REFRESH),
            ..Self::default()
        }
    }
    pub fn running_quotas(&self) -> Vec<QuotaEntry> {
        self.units
            .iter()
            .enumerate()
            .filter_map(|(i, unit)| {
                unit.profile.last_pid?;
                let account = &self.accounts[self.account(i)?];
                Some(QuotaEntry {
                    number: unit.number,
                    name: unit.profile.name.clone(),
                    remaining: [false, true].map(|week| {
                        account
                            .limit(week)
                            .filter(|_| account.active())
                            .map(|v| v.0)
                    }),
                })
            })
            .collect()
    }
    pub fn owner(&self, k: usize) -> Option<usize> {
        let id = self.accounts.get(k)?.id.as_str();
        self.units.iter().position(|u| u.bound() == Some(id))
    }
    pub fn account(&self, i: usize) -> Option<usize> {
        let id = self.units.get(i)?.bound()?;
        self.accounts.iter().position(|a| a.id == id)
    }
    /// Make a workspace distinguishable even when two cards have the same email.
    pub fn account_label(&self, k: usize) -> String {
        let a = &self.accounts[k];
        let email = &a.contact.email;
        let alias = a.contact.alias.trim();
        let multiple = self
            .accounts
            .iter()
            .any(|other| other.id != a.id && other.contact.email.eq_ignore_ascii_case(email));
        let prefix = if multiple {
            let workspace = a
                .workspace_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| (!alias.is_empty()).then_some(alias))
                .unwrap_or("工作区");
            let id = if self.accounts.iter().any(|other| {
                other.id != a.id
                    && other.contact.email.eq_ignore_ascii_case(email)
                    && other.workspace.account_id == a.workspace.account_id
            }) {
                a.workspace.organization_id.as_deref()
            } else {
                a.workspace.account_id.as_deref()
            };
            let id = id.unwrap_or(&a.id);
            let suffix: String = id
                .chars()
                .skip(id.chars().count().saturating_sub(6))
                .collect();
            format!("{workspace} {suffix}")
        } else {
            alias.to_owned()
        };
        if prefix.is_empty() || prefix.eq_ignore_ascii_case(email) {
            email.clone()
        } else {
            format!("{prefix} · {email}")
        }
    }
    // A user can own several workspaces, but only one instance at a time.
    pub fn identity_owners(&self) -> impl Fn(usize) -> Option<usize> + '_ {
        // Resolve UUIDs once per list, not once for each card in a large import.
        let bound: Vec<_> = self
            .units
            .iter()
            .enumerate()
            .filter_map(|(i, u)| {
                let id = u.bound()?;
                self.accounts.iter().find(|a| a.id == id).map(|a| (i, a))
            })
            .collect();
        move |k| {
            let a = self.accounts.get(k)?;
            bound
                .iter()
                .find_map(|(i, other)| a.same_identity(other).then_some(*i))
        }
    }
    pub fn identity_owner(&self, k: usize) -> Option<usize> {
        self.identity_owners()(k)
    }
    pub fn rule(&self, i: usize) -> &Rule {
        self.scoped_rule(Some(i))
    }
    pub fn scoped_rule(&self, scope: Option<usize>) -> &Rule {
        scope
            .and_then(|i| self.units[i].custom.as_ref())
            .unwrap_or(&self.global)
    }
    pub fn edit_rule(&mut self, scope: Option<usize>) -> &mut Rule {
        // A pending decision belongs to the settings at the time of refresh.
        for (i, unit) in self.units.iter_mut().enumerate() {
            if scope.map_or(unit.custom.is_none(), |target| target == i) {
                unit.recovery_check = RecoveryCheck::Idle;
            }
        }
        match scope {
            Some(i) => self.units[i]
                .custom
                .get_or_insert_with(|| self.global.clone()),
            None => &mut self.global,
        }
    }
    pub fn available(&self, i: usize) -> Vec<usize> {
        self.candidates(self.rule(i))
    }
    pub fn candidate_ids<'a>(&'a self, rule: &'a Rule) -> impl Iterator<Item = usize> + 'a {
        let owner = self.identity_owners();
        (0..self.accounts.len())
            .filter(move |&k| owner(k).is_none() && self.accounts[k].eligible(rule))
    }
    pub fn candidates(&self, rule: &Rule) -> Vec<usize> {
        let mut list: Vec<_> = self.candidate_ids(rule).collect();
        list.sort_by(|&a, &b| self.accounts[a].recommendation_order(&self.accounts[b]));
        list
    }
    pub fn assign(&mut self, i: usize, k: Option<usize>) -> Result<()> {
        ensure!(
            self.units
                .get(i)
                .is_some_and(|u| u.profile.last_pid.is_none()),
            "请先停止目标实例"
        );
        let id = if let Some(k) = k {
            let account = self.accounts.get(k).context("找不到账号")?;
            ensure!(account.active(), "请先完成账号验证");
            ensure!(
                self.identity_owner(k).is_none_or(|owner| owner == i),
                "此账号已由其他实例独占"
            );
            Some(account.id.clone())
        } else {
            None
        };
        if let Some(previous) = self.account(i) {
            if Some(previous) != k {
                self.accounts[previous].detach();
            }
        }
        if let Some(k) = k {
            self.accounts[k].login_dir = Some(self.units[i].profile.user_data_dir.clone());
        }
        self.units[i].profile.bind_account_id = id;
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        let mut mails = HashSet::new();
        let mut uids = HashSet::new();
        let mut aids = HashSet::new();
        for a in &self.accounts {
            ensure!(
                Uuid::parse_str(&a.id).is_ok() && aids.insert(&a.id),
                "账号标识重复或无效"
            );
            ensure!(
                mails.insert((a.contact.email.to_lowercase(), &a.workspace)),
                "此账号的工作区已在账号库中"
            );
            if let Some(uid) = &a.uid {
                ensure!(
                    uids.insert((uid, &a.workspace)),
                    "同一个账号的工作区不能重复添加"
                )
            }
        }
        let mut occupied = HashSet::new();
        let mut bound_users = HashSet::new();
        let mut bound_emails = HashSet::new();
        let mut numbers = HashSet::new();
        let mut dirs = HashSet::new();
        let mut instances = HashSet::new();
        for u in &self.units {
            ensure!(
                instances.insert(Uuid::parse_str(&u.profile.id)?)
                    && u.number > 0
                    && numbers.insert(u.number),
                "无效的实例编号"
            );
            let dir = &u.profile.user_data_dir;
            ensure!(
                (dir == &format!("instances/{}", u.profile.id)
                    || dir
                        .strip_prefix("profiles/")
                        .is_some_and(|v| Uuid::parse_str(v).is_ok_and(|id| id.to_string() == v)))
                    && dirs.insert(dir.to_ascii_lowercase()),
                "实例数据目录无效或重复"
            );
            if let Some(id) = u.restore_from {
                ensure!(
                    dirs.insert(format!("profiles/{id}")),
                    "待恢复的目录已由其他实例使用"
                );
            }
            if let Some(id) = &u.profile.bind_account_id {
                let a = self
                    .accounts
                    .iter()
                    .find(|a| &a.id == id)
                    .context("找不到绑定的账号")?;
                ensure!(a.directory() == *dir, "账号与实例目录不一致");
                ensure!(
                    occupied.insert(id)
                        && bound_emails.insert(a.contact.email.to_lowercase())
                        && a.uid.as_ref().is_none_or(|uid| bound_users.insert(uid)),
                    "同一账号只能绑定一个实例"
                );
            }
        }
        for a in &self.accounts {
            if !occupied.contains(&a.id) {
                let directory = a.directory();
                ensure!(
                    a.login_dir
                        .as_ref()
                        .is_none_or(|dir| dir == &format!("accounts/{}", a.id))
                        && !self
                            .units
                            .iter()
                            .any(|u| u.profile.user_data_dir.eq_ignore_ascii_case(&directory)),
                    "账号目录与实例目录冲突"
                );
            }
        }
        Ok(())
    }
    pub fn import(&mut self, mut rows: Vec<Contact>) -> Result<Vec<String>> {
        ensure!(
            !rows.is_empty() && rows.len() <= 10000,
            "请选择有效的账号资料"
        );
        for c in &mut rows {
            c.clean()?;
        }
        let mut emails: HashSet<_> = self
            .accounts
            .iter()
            .map(|a| a.contact.email.to_lowercase())
            .collect();
        let mut ids = Vec::new();
        for row in rows {
            if emails.insert(row.email.to_lowercase()) {
                let a = Account::new(row)?;
                ids.push(a.id.clone());
                self.accounts.push(a)
            }
        }
        Ok(ids)
    }
}
