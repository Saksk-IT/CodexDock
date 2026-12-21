//! Model selection and CLI tasks. Never pass prompts on the command line.
use anyhow::{ensure, Result};

pub const DEFAULT_WAKE_PROMPT: &str = "ciallo";
pub const DEFAULT_TEST_PROMPT: &str = DEFAULT_WAKE_PROMPT;
pub const DEFAULT_TEST_MODEL: &str = "gpt-6.3-astra";
pub const PELICAN_LABEL: &str = "鹈鹕测试";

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

pub const MAX_PROMPT: usize = 4_000;

pub fn reply_seconds(drawing: bool) -> u64 {
    if drawing {
        900
    } else {
        180
    }
}

/// The Mac helper accepts only these IDs over its existing IPC boundary.
/// Desktop form input on Windows also supports custom model names.
pub fn restricted_model(model: &str) -> bool {
    (1..=100).contains(&model.len())
        && !model.starts_with('-')
        && model
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b".-_:".contains(&ch))
}

impl TestSettings {
    pub fn restricted(model: &str, effort: &str) -> Result<Self> {
        ensure!(restricted_model(model), "请选择支持的模型和推理强度");
        Self::new(model, effort).map_err(|_| anyhow::anyhow!("请选择支持的模型和推理强度"))
    }
}

pub fn prompt_args(test: Option<&TestSettings>) -> Vec<String> {
    let mut args = [
        "exec",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
    ]
    .map(String::from)
    .into_iter()
    .collect::<Vec<_>>();
    if let Some(test) = test {
        args.extend([
            "--model".into(),
            test.model.clone(),
            "-c".into(),
            format!(r#"model_reasoning_effort="{}""#, test.effort),
        ]);
    }
    args.push("-".into());
    args
}

#[derive(Debug)]
pub struct ReplyTimeout(pub std::time::Duration);

impl std::fmt::Display for ReplyTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "等待回复超时（{} 分钟），未收到完整结果。请稍后重试。",
            self.0.as_secs() / 60
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Output {
    Trimmed,
    Bounded,
}

impl Output {
    pub fn limit(self) -> u64 {
        match self {
            Self::Trimmed => u64::MAX,
            Self::Bounded => 1_048_576,
        }
    }

    pub fn check_size(self, len: usize) -> Result<()> {
        ensure!(
            (len as u64) < self.limit(),
            "任务未完成，请检查模型和账号状态"
        );
        Ok(())
    }

    pub fn finish(self, success: bool, bytes: &[u8]) -> Result<String> {
        self.check_size(bytes.len())?;
        match self {
            Self::Trimmed => {
                ensure!(success, "任务未完成，请检查 Codex 登录及模型设置");
                let text = reply(bytes, true);
                ensure!(!text.is_empty(), "没有收到回复");
                Ok(text)
            }
            Self::Bounded => {
                ensure!(
                    success && !bytes.is_empty(),
                    "任务未完成，请检查模型和账号状态"
                );
                Ok(reply(bytes, false))
            }
        }
    }
}

pub fn reply(bytes: &[u8], trim: bool) -> String {
    let text = String::from_utf8_lossy(bytes);
    let body = if trim { text.trim() } else { &text };
    body.chars().take(120_000).collect()
}

#[test]
fn task_policy_is_compatible_with_old_custom_ids_and_strict_ipc() {
    assert_eq!(DEFAULT_TEST_PROMPT, "ciallo");
    let settings = TestSettings::restricted("demo:1.0_2", "medium").unwrap();
    assert!(TestSettings::restricted("demo/1", "medium").is_err());
    assert!(TestSettings::new("demo/1", "medium").is_ok());
    assert_eq!(
        prompt_args(Some(&settings)),
        [
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--model",
            "demo:1.0_2",
            "-c",
            r#"model_reasoning_effort="medium""#,
            "-"
        ]
    );
    assert_eq!(prompt_args(None).last().unwrap(), "-");
    assert_eq!(reply(b" x\n", true), "x");
    assert_eq!(reply(b" x\n", false), " x\n");
    assert_eq!(
        reply("字".repeat(120_001).as_bytes(), false)
            .chars()
            .count(),
        120_000
    );
}

#[test]
fn platform_reply_bounds_do_not_truncate_silently_at_the_pipe_limit() {
    let cap = 1_048_576;
    assert!(Output::Bounded.check_size(cap - 1).is_ok());
    assert!(Output::Bounded.check_size(cap).is_err());
    assert!(Output::Trimmed.check_size(cap).is_ok());
    assert!(Output::Trimmed.finish(true, b"  ").is_err());
    assert!(Output::Bounded.finish(true, b"").is_err());
    assert!(Output::Bounded.finish(false, b"partial").is_err());
}

/// Reports are built from the original run's rows, never from today's
/// library order. Old archives can retain a row without a saved reply.
/// Keep flags independent (e.g. an old failed row can still have text).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct TestSummary {
    pub pending: usize,
    pub replies: usize,
    pub failed: usize,
    pub cancelled: usize,
}

impl TestSummary {
    pub fn record(&mut self, reply: bool, failed: bool, cancelled: bool) {
        self.replies += usize::from(reply);
        self.failed += usize::from(failed);
        self.cancelled += usize::from(cancelled);
    }

    pub fn active(self) -> bool {
        self.pending != 0
    }
}

#[test]
fn result_totals_keep_partial_and_cancelled_rows_distinct() {
    let mut stats = TestSummary {
        pending: 1,
        ..Default::default()
    };
    stats.record(false, false, false);
    stats.record(false, false, true);
    stats.record(false, true, false);
    stats.record(true, false, false);
    assert!(stats.active());
    assert_eq!((stats.replies, stats.failed, stats.cancelled), (1, 1, 1));
}
