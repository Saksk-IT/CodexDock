//! Adapted from jlcodes99/cockpit-tools d62beb45 (CC BY-NC-SA 4.0). See NOTICE.md.

#![allow(clippy::derivable_impls)]

#[cfg(windows)]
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

pub use codexdock_core::upstream::*;
