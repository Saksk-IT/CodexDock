//! Small, short-lived connections to the selected profile's official CLI.
//! Never forward server errors, stderr, authentication data or full thread records.
use super::{launch, storage::Options};
use crate::{cli_transport, upstream};
use anyhow::{bail, ensure, Context, Result};
use codexdock_core::{
    quota::{Report, WakeBlock},
    rpc::{self, Redemption, Request, ResponsePolicy},
    sessions::PAGE_SIZE,
    skydive, task,
};
use serde_json::{json, Value};
use std::{fs, path::Path, time::Duration};
use tokio::{process::Command, time::timeout};
use uuid::Uuid;

mod scan;

type Client = cli_transport::Server<Helper>;
struct Helper;

impl cli_transport::Protocol for Helper {
    const RESPONSE: ResponsePolicy = ResponsePolicy::RequireResult;
    // The helper enforces a deadline on the entire operation, including startup.
    const DEADLINE: Option<Duration> = None;
    fn request_error(&self, method: &str, _failure: rpc::Failure) -> anyhow::Error {
        anyhow::anyhow!("Codex 请求失败（{method}），请检查登录、代理和 CLI 版本")
    }
}

impl Client {
    async fn start(cmd: Command) -> Result<Self> {
        Self::connect(cmd, Helper).await
    }

    async fn login(&mut self) -> Result<()> {
        use std::io::Write;
        let started = self.call(Request::login()).await?;
        let key = started["loginId"].as_str().context("登录会话创建失败")?;
        Uuid::parse_str(key).context("无效授权会话")?;
        let url = started["authUrl"].as_str().context("未收到授权地址")?;
        ensure!(
            url.len() <= 16000
                && ["https://auth.openai.com/", "https://chatgpt.com/"]
                    .iter()
                    .any(|prefix| url.starts_with(prefix)),
            "授权地址无效"
        );
        // Send only to the initiating GUI through the private pipe. The official
        // app-server owns the local callback, token exchange and credential store.
        println!("{}", json!({"browser":url}));
        std::io::stdout().flush()?;
        loop {
            let msg = self.receive().await?;
            if msg["method"] == "account/login/completed" && msg["params"]["loginId"] == key {
                ensure!(msg["params"]["success"] == true, "授权未完成，请重试");
                return Ok(());
            }
        }
    }

    async fn sessions(&mut self, cursor: Option<&str>) -> Result<Value> {
        let result = self
            .call(Request::new(
                "thread/list",
                json!({
                    "limit":PAGE_SIZE,"archived":false,"cursor":cursor,"sortKey":"updated_at",
                    "sourceKinds":["cli","vscode","appServer"],"modelProviders":[]
                }),
            ))
            .await?;
        let threads: Vec<_> = result["data"]
            .as_array()
            .context("无法读取会话列表")?
            .iter()
            .filter_map(super::recovery::summary)
            .take(PAGE_SIZE)
            .collect();
        Ok(json!({"threads":threads,"cursor":result["nextCursor"].as_str()}))
    }

    async fn thread(&mut self, id: Uuid) -> Result<Value> {
        let data = self
            .call(Request::new(
                "thread/read",
                json!({"threadId":id,"includeTurns":false}),
            ))
            .await?;
        let row = &data["thread"];
        ensure!(
            row["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) == Some(id),
            "会话编号已变化，请重新载入"
        );
        Ok(json!({"cwd":row["cwd"].as_str(),"status":row["status"]["type"].as_str()}))
    }

    async fn turns(&mut self, id: Uuid, cursor: Option<&str>) -> Result<Value> {
        let response = self.call(Request::new("thread/turns/list",json!({
            "threadId":id,"itemsView":"full","limit":8,"sortDirection":"desc","cursor":cursor
        }))).await?;
        let mut rows = vec![];
        for turn in response["data"].as_array().context("未收到会话轮次")? {
            let mut messages = vec![];
            for item in turn["items"].as_array().into_iter().flatten() {
                let (role, text) = match item["type"].as_str() {
                    Some("userMessage") => {
                        let text = item["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|part| part["type"] == "text")
                            .filter_map(|part| part["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        ("user", text)
                    }
                    Some("agentMessage") => {
                        ("assistant", item["text"].as_str().unwrap_or("").to_owned())
                    }
                    _ => continue,
                };
                if !text.trim().is_empty() {
                    messages.push(
                        json!({"role":role,"text":text.chars().take(10000).collect::<String>()}),
                    );
                }
            }
            rows.push(json!({"id":turn["id"].as_str(),"status":turn["status"].as_str(),"messages":messages}));
        }
        Ok(json!({"turns":rows, "cursor":response["nextCursor"].as_str()}))
    }

    async fn limits(&mut self) -> Result<Value> {
        let limits = self.call(Request::limits()).await?;
        format_limits(&limits)
    }

    async fn account(&mut self) -> Result<Value> {
        let who = self.call(Request::account(false)).await?;
        let identity = rpc::identity(&who).map_err(|err| match err {
            rpc::IdentityError::MissingEmail => anyhow::anyhow!("无法核对登录账号"),
            _ => anyhow::anyhow!("请先在此实例登录 ChatGPT 账号"),
        })?;
        Ok(json!({"email":identity.email, "userId":identity.user,
            "plan":identity.plan, "workspace":identity.workspace}))
    }
}

pub(super) fn attach_skydive(account: &mut Value, trial: Option<skydive::Trial>) {
    if account["plan"].as_str().is_some_and(skydive::for_plus) {
        account["skydive"] = json!({"endsAt":skydive::ENDS_AT, "trial":trial});
    }
}

pub(super) fn format_limits(raw: &Value) -> Result<Value> {
    let Report {
        quota: q,
        allowed,
        credits,
        expiry,
    } = Report::parse(raw)?;
    let week = q.remaining(true).map(|(value, _)| value);
    let short = q
        .remaining(false)
        .map(|(value, _)| if week == Some(0.) { 0. } else { value });
    Ok(json!({
        "accountId":raw["accountId"].as_str(),
        "short":short,"week":week,
        "shortReset":q.hourly_reset_time,"weekReset":q.weekly_reset_time,
        "allowed":allowed,"credits":credits,"expiry":expiry
    }))
}

fn verify_identity(input: &Value, current: &Value) -> Result<()> {
    ensure!(
        input["email"].is_string()
            && input["email"] == current["email"]
            && input["workspace"] == current["workspace"]
            && input["userId"] == current["userId"]
            && input["accountId"] == current["limits"]["accountId"],
        "登录身份或工作区发生变化，请重新刷新并确认"
    );
    Ok(())
}

fn may_wake(limits: &Value, flagged: bool) -> Result<()> {
    match super::automatic::limits(limits)
        .wake_blocker(flagged, chrono::Utc::now().timestamp() as f64)
    {
        None => Ok(()),
        Some(WakeBlock::Flagged) => bail!("已标记降智，跳过唤醒"),
        Some(WakeBlock::Weekly | WakeBlock::Blocked) => bail!("当前周额度或普通请求不可用"),
        Some(_) => bail!("5 小时额度尚未完全恢复，跳过唤醒"),
    }
}

struct TaskDir(std::path::PathBuf);

impl Drop for TaskDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

fn task_text(input: &Value, test: bool) -> Result<(&str, u64)> {
    if let Some(text) = input["prompt"].as_str() {
        ensure!(
            !text.trim().is_empty() && text.chars().count() <= task::MAX_PROMPT,
            "提示词应为 1 至 4000 个字符"
        );
        return Ok((text, task::reply_seconds(false)));
    }
    Ok(if test {
        (upstream::PELICAN, task::reply_seconds(true))
    } else {
        (task::DEFAULT_WAKE_PROMPT, task::reply_seconds(false))
    })
}

async fn prompt(mut cmd: Command, test: Option<(&str, &str)>, input: &Value) -> Result<String> {
    let (text, seconds) = task_text(input, test.is_some())?;
    let dir = TaskDir(std::env::temp_dir().join(format!("codexdock-{}", Uuid::new_v4())));
    let temp = &dir.0;
    super::storage::private_dir(temp)?;
    let settings = test
        .map(|(model, effort)| task::TestSettings::restricted(model, effort))
        .transpose()?;
    cmd.current_dir(temp)
        .args(task::prompt_args(settings.as_ref()));
    cli_transport::execute(
        &mut cmd,
        text,
        Duration::from_secs(seconds),
        task::Output::Bounded,
    )
    .await
}

fn command(cli: &Path, home: &Path, options: &Options) -> Result<Command> {
    let cmd = Command::from(launch::cli(cli, home, home, options.background_route())?);
    Ok(cli_transport::piped(cmd))
}

fn login_key(binding: &super::transfer::Binding) -> String {
    super::catalog::identity_key(&binding.identity)
}

pub(super) fn run(
    action: &str,
    cli: &Path,
    home: &Path,
    options: Options,
    input: Value,
) -> Result<Value> {
    // A terminal holds both its shared client lock and a per-thread lock.
    // Its read-only launch check must not block a sibling opening another project.
    // Session queries take a shared client lease in the caller before the
    // catalog lock is released. They do not modify the login or send a turn.
    let _guard = (!matches!(
        action,
        "thread" | "threads" | "turns" | "inspect" | "preview-turn"
    ))
    .then(|| super::switch::job_lock(home))
    .transpose()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let work = async {
        let limit = Duration::from_secs(35);
        let mut client = timeout(limit, Client::start(command(cli, home, &options)?))
            .await
            .context("CLI 连接超时")??;
        if action == "preview-turn" {
            return timeout(limit, client.review(&input, home))
                .await
                .context("会话检查超时，已保留原窗口")?;
        }
        if action == "authorize" {
            ensure!(
                !home.join("auth.json").try_exists()?,
                "已有本机登录，请使用新实例或先退出原账号"
            );
            timeout(Duration::from_secs(300), client.login())
                .await
                .context("授权超时，请重试")??;
        }
        if action == "inspect" {
            let targets = super::recovery::selection(&input)?;
            return timeout(limit, async {
                let mut rows = Vec::new();
                let mut dirs = std::collections::HashSet::new();
                for target in targets {
                    let current = client.thread(target.id).await.unwrap_or(Value::Null);
                    let available = super::switch::thread_lock(home, target.id).is_ok();
                    rows.push(super::recovery::assess(
                        &target, &current, available, &mut dirs,
                    ));
                }
                Ok(json!(rows))
            })
            .await
            .context("检查会话超时，请减少本次选择")?;
        }
        if action == "threads" {
            return timeout(limit, client.sessions(input["cursor"].as_str()))
                .await
                .context("读取会话超时")?;
        }
        if matches!(action, "thread" | "turns") {
            let id = Uuid::parse_str(input["id"].as_str().context("缺少会话编号")?)?;
            if action == "thread" {
                return timeout(limit, client.thread(id))
                    .await
                    .context("核对会话超时")?;
            }
            return timeout(limit, client.turns(id, input["cursor"].as_str()))
                .await
                .context("读取会话记录超时")?;
        }
        let mut result = timeout(limit, async {
            let mut account = client.account().await?;
            if action == "authorize" {
                account["message"] = json!("已完成 ChatGPT 授权");
            }
            match client.limits().await {
                Ok(limits) => account["limits"] = limits,
                Err(e) if matches!(action, "redeem" | "wake" | "test") => return Err(e),
                Err(_) => account["warning"] = json!("额度暂不可用，请稍后刷新"),
            }
            if matches!(action, "redeem" | "test" | "wake") {
                verify_identity(&input, &account)?;
            }
            if action == "redeem" {
                let key = Uuid::parse_str(input["key"].as_str().context("缺少操作编号")?)?;
                let used = client.call(Request::redeem(&key.to_string())).await?;
                account["message"] = json!(match rpc::redemption(&used) {
                    Some(Redemption::Reset) => "已使用重置卡",
                    Some(Redemption::NothingToReset) => "当前无需重置",
                    Some(Redemption::NoCredit) => "没有可用重置卡",
                    Some(Redemption::AlreadyRedeemed) => "此次重置已处理",
                    None => bail!("未确认重置结果，请先刷新后核对"),
                });
            }
            Ok(account)
        })
        .await
        .context("查询超时，请刷新核对账号状态")??;
        if matches!(action, "test" | "wake") {
            let test = if action == "test" {
                Some((
                    input["model"].as_str().unwrap_or(""),
                    input["effort"].as_str().unwrap_or(""),
                ))
            } else {
                may_wake(&result["limits"], options.flagged)?;
                None
            };
            result["reply"] = json!(prompt(command(cli, home, &options)?, test, &input).await?);
        }
        if matches!(action, "redeem" | "test" | "wake") {
            match timeout(limit, client.limits()).await {
                Ok(Ok(limits)) if limits["accountId"] == result["limits"]["accountId"] => {
                    result["limits"] = limits;
                }
                _ => {
                    result["limits"] = Value::Null;
                    result["warning"] = json!("任务已完成，请重新刷新额度");
                }
            }
        }
        let plan = result["plan"].as_str().unwrap_or_default();
        let proxy = match options.background_route() {
            "" if ureq::Proxy::try_from_env().is_none() => {
                std::env::var("CODEXDOCK_SKYDIVE_PROXY").ok()
            }
            "" => None,
            "direct" => Some("direct".to_owned()),
            route => Some(crate::nodes::http_url(launch::endpoint(route)?)),
        };
        let (trial, usage) = client
            .usage(
                home,
                plan,
                result["userId"].as_str(),
                result["limits"]["accountId"].as_str(),
                proxy,
                true,
            )
            .await;
        attach_skydive(&mut result, trial);
        if let Some(usage) = usage {
            let daily: Vec<Value> = rpc::daily(&usage)
                .into_iter()
                .flatten()
                .map(|(date, tokens)| json!({"date":date,"tokens":tokens}))
                .collect();
            result["daily"] = json!(daily);
        }
        if let Ok(Some(proof)) = super::transfer::binding(home) {
            if result["email"]
                .as_str()
                .is_some_and(|s| s.to_lowercase() == proof.identity.0)
                && result["limits"]["accountId"]
                    .as_str()
                    .is_none_or(|id| id == proof.identity.1)
            {
                result["binding"] = json!(proof.stamp);
                result["loginKey"] = json!(login_key(&proof));
            }
        }
        result["updated"] = json!(chrono::Utc::now().timestamp());
        Ok(result)
    };
    if std::env::var_os("CODEXDOCK_JOB").is_none() {
        return runtime.block_on(work);
    }
    // Closing the control pipe (including app quit) drops the operation and its
    // kill-on-drop children. A detached blocking read never holds up runtime exit.
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_line(&mut String::new());
        let _ = tx.send(());
    });
    runtime.block_on(async {
        tokio::select! {
            result = work => result,
            _ = rx => bail!("已取消任务"),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_matching_display_name_alone_cannot_authorize_a_task() {
        let current = json!({"email":"demo@example.invalid","userId":"one","workspace":"Work","limits":{"accountId":"a"}});
        let mut expected = json!({"email":"demo@example.invalid","userId":"one","workspace":"Work","accountId":"a"});
        assert!(verify_identity(&expected, &current).is_ok());
        expected["accountId"] = json!("b");
        assert!(verify_identity(&expected, &current).is_err());
        expected["accountId"] = json!("a");
        expected["userId"] = Value::Null;
        assert!(verify_identity(&expected, &current).is_err());
    }

    #[test]
    fn custom_prompts_have_a_short_limit_and_cannot_be_empty() -> Result<()> {
        assert_eq!(task_text(&json!({"prompt":"你好"}), true)?, ("你好", 180));
        assert!(task_text(&json!({"prompt":"     "}), false).is_err());
        assert!(task_text(&json!({"prompt":"文".repeat(4001)}), true).is_err());
        assert_eq!(task_text(&json!({}), true)?.1, 900);
        Ok(())
    }

    #[test]
    fn limits_distinguish_unknown_exhausted_and_fractional_windows() -> Result<()> {
        let limits = format_limits(
            &json!({"rateLimits":{"primary":{"windowDurationMins":10080,"usedPercent":99.5}}}),
        )?;
        assert_eq!(limits["week"], 0.5);
        assert!(limits["short"].is_null());
        let empty = format_limits(&json!({"rateLimits":{
            "primary":{"windowDurationMins":300,"usedPercent":20},
            "secondary":{"windowDurationMins":10080,"usedPercent":100}
        }}))?;
        assert_eq!(empty["short"], 0.0);
        assert_eq!(empty["week"], 0.0);
        assert!(may_wake(&limits, false).is_err());
        let mut full = json!({"short":100.0,"week":52.0});
        assert!(may_wake(&full, false).is_ok());
        assert!(may_wake(&full, true).is_err());
        full["week"] = json!(0.0);
        assert!(may_wake(&full, false).is_err());
        Ok(())
    }
}
