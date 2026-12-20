//! Adapted from jlcodes99/cockpit-tools d62beb45 (CC BY-NC-SA 4.0). See NOTICE.md.

#![allow(clippy::derivable_impls)]

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use std::path::Path;

#[cfg(windows)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum InstanceLaunchMode {
    App,
    Cli,
}

#[cfg(windows)]
impl Default for InstanceLaunchMode {
    fn default() -> Self {
        Self::App
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceProfile {
    pub id: String,
    pub name: String,
    pub user_data_dir: String,
    #[serde(default)]
    pub working_dir: Option<String>,
    pub extra_args: String,
    pub bind_account_id: Option<String>,
    #[serde(default)]
    pub launch_mode: InstanceLaunchMode,
    pub created_at: i64,
    pub last_launched_at: Option<i64>,
    #[serde(default)]
    pub last_pid: Option<u32>,
}

/// Codex 配额数据（5小时配额 + 周配额）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodexQuota {
    #[serde(default)]
    pub fractional_remaining: [Option<f64>; 2],
    /// 5小时配额百分比 (0-100)
    pub hourly_percentage: i32,
    /// 5小时配额重置时间 (Unix timestamp)
    pub hourly_reset_time: Option<i64>,
    /// 主窗口时长（分钟）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hourly_window_minutes: Option<i64>,
    /// 主窗口是否存在（接口返回）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hourly_window_present: Option<bool>,
    /// 周配额百分比 (0-100)
    pub weekly_percentage: i32,
    /// 周配额重置时间 (Unix timestamp)
    pub weekly_reset_time: Option<i64>,
    /// 次窗口时长（分钟）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekly_window_minutes: Option<i64>,
    /// 次窗口是否存在（接口返回）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekly_window_present: Option<bool>,
    /// 原始响应数据
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_data: Option<serde_json::Value>,
}

/// 使用率窗口（5小时/周）
#[derive(Debug, Clone, Serialize, Deserialize)]
struct WindowInfo {
    #[serde(rename = "used_percent")]
    used_percent: Option<i32>,
    #[serde(rename = "limit_window_seconds")]
    limit_window_seconds: Option<i64>,
    #[serde(rename = "reset_after_seconds")]
    reset_after_seconds: Option<i64>,
    #[serde(rename = "reset_at")]
    reset_at: Option<i64>,
}

/// 速率限制信息
#[derive(Debug, Clone, Serialize, Deserialize)]
struct RateLimitInfo {
    allowed: Option<bool>,
    #[serde(rename = "limit_reached")]
    limit_reached: Option<bool>,
    #[serde(rename = "primary_window")]
    primary_window: Option<WindowInfo>,
    #[serde(rename = "secondary_window")]
    secondary_window: Option<WindowInfo>,
}

/// 使用率响应
#[derive(Debug, Clone, Serialize, Deserialize)]
struct UsageResponse {
    #[serde(rename = "plan_type")]
    plan_type: Option<String>,
    #[serde(rename = "rate_limit")]
    rate_limit: Option<RateLimitInfo>,
    #[serde(rename = "code_review_rate_limit")]
    code_review_rate_limit: Option<RateLimitInfo>,
}

fn normalize_remaining_percentage(window: &WindowInfo) -> i32 {
    let used = window.used_percent.unwrap_or(0).clamp(0, 100);
    100 - used
}

fn normalize_window_minutes(window: &WindowInfo) -> Option<i64> {
    let seconds = window.limit_window_seconds?;
    if seconds <= 0 {
        return None;
    }
    Some((seconds + 59) / 60)
}

fn normalize_reset_time(window: &WindowInfo) -> Option<i64> {
    if let Some(reset_at) = window.reset_at {
        return Some(reset_at);
    }

    let reset_after_seconds = window.reset_after_seconds?;
    if reset_after_seconds < 0 {
        return None;
    }

    Some(chrono::Utc::now().timestamp() + reset_after_seconds)
}

fn parse_quota_from_usage(usage: &UsageResponse, raw_body: &str) -> Result<CodexQuota, String> {
    let rate_limit = usage.rate_limit.as_ref();
    let primary_window = rate_limit.and_then(|r| r.primary_window.as_ref());
    let secondary_window = rate_limit.and_then(|r| r.secondary_window.as_ref());

    // Primary window = 5小时配额（session）
    let (hourly_percentage, hourly_reset_time, hourly_window_minutes) =
        if let Some(primary) = primary_window {
            (
                normalize_remaining_percentage(primary),
                normalize_reset_time(primary),
                normalize_window_minutes(primary),
            )
        } else {
            (100, None, None)
        };

    // Secondary window = 周配额
    let (weekly_percentage, weekly_reset_time, weekly_window_minutes) =
        if let Some(secondary) = secondary_window {
            (
                normalize_remaining_percentage(secondary),
                normalize_reset_time(secondary),
                normalize_window_minutes(secondary),
            )
        } else {
            (100, None, None)
        };

    // 保存原始响应
    let raw_data: Option<serde_json::Value> = serde_json::from_str(raw_body).ok();

    Ok(CodexQuota {
        fractional_remaining: [None; 2],
        hourly_percentage,
        hourly_reset_time,
        hourly_window_minutes,
        hourly_window_present: Some(primary_window.is_some()),
        weekly_percentage,
        weekly_reset_time,
        weekly_window_minutes,
        weekly_window_present: Some(secondary_window.is_some()),
        raw_data,
    })
}

#[cfg(windows)]
fn build_codex_app_launch_args(extra_args: &[String]) -> Vec<String> {
    extra_args
        .iter()
        .map(|arg| arg.trim())
        .filter(|arg| !arg.is_empty())
        .map(str::to_string)
        .collect()
}

/// Use the selected profile exactly once, even if saved extra arguments contain
/// an old --user-data-dir. Both direct and packaged launches share this builder.
#[cfg(target_os = "windows")]
pub fn build_codex_windows_profile_args(
    extra_args: &[String],
    app_user_data_dir: Option<&Path>,
) -> Vec<String> {
    let mut args = Vec::new();
    let mut input = build_codex_app_launch_args(extra_args).into_iter();
    while let Some(arg) = input.next() {
        if arg == "--user-data-dir" {
            let _ = input.next();
        } else if !arg.starts_with("--user-data-dir=") {
            args.push(arg);
        }
    }
    if let Some(app_user_data_dir) = app_user_data_dir {
        args.push(format!(
            "--user-data-dir={}",
            app_user_data_dir.to_string_lossy()
        ));
    }
    args
}

#[cfg(target_os = "macos")]
pub const PELICAN: &str =
    "用 SVG 绘制鹈鹕骑自行车的 2D 动画。只回复完整的 HTML 源码，用内联 CSS 或 SVG 动画，无需 JavaScript，不依赖外部资源，不要写文件或运行测试。";

#[cfg(windows)]
pub const PELICAN: &str =
    "用 SVG 绘制鹈鹕骑自行车的 2D 动画。只回复完整的 HTML 源码，内联样式和脚本，不依赖外部资源，不要写文件或运行测试。";

// Cockpit Tools' Pelican setup uses the wakeup presets and a separate effort selector.
pub const TEST_MODELS: &[&str] = &[
    "gpt-6.3-astra",
    "gpt-6.2-astra",
    "gpt-6.2-sol",
    "gpt-6.1-sol",
    "gpt-6.1-terra",
    "gpt-6-astra",
    "gpt-6-sol",
    "gpt-6-luna",
    "gpt-5.6-sol",
    "gpt-5.6-terra",
    "gpt-5.6-luna",
];
pub const TEST_EFFORTS: &[(&str, &str)] = &[
    ("low", "低"),
    ("medium", "中"),
    ("high", "高"),
    ("xhigh", "超高"),
    ("max", "最大"),
    ("ultra", "极致"),
];

// The official local Codex protocol expresses window length in minutes.
// Do not treat absent or unknown limits as available capacity.
pub fn quota_from_protocol(snapshot: &serde_json::Value) -> anyhow::Result<CodexQuota> {
    let mut windows = [None, None];
    let mut fractions = [None; 2];
    for (index, key) in ["primary", "secondary"].iter().enumerate() {
        let row = &snapshot[key];
        if row.is_null() {
            continue;
        }
        let used = row["usedPercent"]
            .as_f64()
            .filter(|v| (0.0..=100.0).contains(v))
            .ok_or_else(|| anyhow::anyhow!("额度百分比无效"))?;
        anyhow::ensure!(
            row["windowDurationMins"].is_null() || row["windowDurationMins"].is_i64(),
            "额度窗口无效"
        );
        anyhow::ensure!(
            row["resetsAt"].is_null() || row["resetsAt"].is_i64(),
            "额度重置时间无效"
        );
        let minutes = row["windowDurationMins"].as_i64();
        let slot = match minutes {
            Some(300) => 0,
            Some(10080) => 1,
            None => index,
            _ => continue,
        };
        anyhow::ensure!(windows[slot].is_none(), "额度窗口重复");
        if used.fract() != 0. {
            fractions[slot] = Some(100. - used);
        }
        windows[slot] = Some(WindowInfo {
            used_percent: Some(used.ceil() as i32),
            limit_window_seconds: minutes.map(|m| m * 60),
            reset_after_seconds: None,
            reset_at: row["resetsAt"].as_i64(),
        });
    }
    anyhow::ensure!(windows.iter().any(Option::is_some), "缺少有效额度窗口");
    let [primary_window, secondary_window] = windows;
    let usage = UsageResponse {
        plan_type: None,
        code_review_rate_limit: None,
        rate_limit: Some(RateLimitInfo {
            allowed: None,
            limit_reached: None,
            primary_window,
            secondary_window,
        }),
    };
    let mut quota = parse_quota_from_usage(&usage, "").map_err(anyhow::Error::msg)?;
    quota.fractional_remaining = fractions;
    Ok(quota)
}
