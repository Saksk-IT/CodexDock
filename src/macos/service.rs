//! Small, short-lived connections to the selected profile's official CLI.
//! Never forward server errors, stderr, authentication data or full thread records.
use super::{launch, storage::Options};
use crate::{credits, skydive_quota, upstream};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};
use uuid::Uuid;

mod scan;

struct Client {
    _child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    seq: u32,
}

impl Client {
    async fn start(mut cmd: Command) -> Result<Self> {
        let mut child = cmd.arg("app-server").spawn()?;
        let mut client = Self {
            input: child.stdin.take().context("无法连接 CLI 输入")?,
            output: BufReader::new(child.stdout.take().context("无法连接 CLI 输出")?),
            _child: child,
            seq: 0,
        };
        client.call("initialize", json!({
            "clientInfo":{"name":"codexdock","title":"CodexDock","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":true,"requestAttestation":false}
        })).await?;
        client.send(json!({"method":"initialized"})).await?;
        Ok(client)
    }

    async fn send(&mut self, msg: Value) -> Result<()> {
        let mut buf = serde_json::to_vec(&msg)?;
        buf.push(b'\n');
        self.input.write_all(&buf).await?;
        Ok(())
    }

    async fn receive(&mut self) -> Result<Value> {
        loop {
            let mut bytes = Vec::new();
            const LIMIT: u64 = 16 * 1024 * 1024;
            let n = (&mut self.output)
                .take(LIMIT)
                .read_until(b'\n', &mut bytes)
                .await?;
            ensure!(
                n > 0 && n < LIMIT as usize,
                "CLI 返回异常，请检查客户端版本"
            );
            if let Ok(msg) = serde_json::from_slice::<Value>(&bytes) {
                return Ok(msg);
            }
        }
    }

    async fn login(&mut self) -> Result<()> {
        use std::io::Write;
        let started = self
            .call("account/login/start", json!({"type":"chatgpt"}))
            .await?;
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

    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.seq += 1;
        self.send(json!({"id":self.seq,"method":method,"params":params}))
            .await?;
        loop {
            let mut msg = self.receive().await?;
            if msg["id"] != self.seq || msg.get("method").is_some() {
                continue;
            }
            ensure!(
                msg.get("error").is_none() && msg.get("result").is_some(),
                "Codex 请求失败（{method}），请检查登录、代理和 CLI 版本"
            );
            return Ok(msg["result"].take());
        }
    }

    async fn sessions(&mut self, cursor: Option<&str>) -> Result<Value> {
        let result = self
            .call(
                "thread/list",
                json!({
                    "limit":50,"archived":false,"cursor":cursor,"sortKey":"updated_at",
                    "sourceKinds":["cli","vscode","appServer"],"modelProviders":[]
                }),
            )
            .await?;
        let threads: Vec<_> = result["data"]
            .as_array()
            .context("无法读取会话列表")?
            .iter()
            .filter_map(super::recovery::summary)
            .take(50)
            .collect();
        Ok(json!({"threads":threads,"cursor":result["nextCursor"].as_str()}))
    }

    async fn thread(&mut self, id: Uuid) -> Result<Value> {
        let data = self
            .call("thread/read", json!({"threadId":id,"includeTurns":false}))
            .await?;
        let row = &data["thread"];
        ensure!(
            row["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) == Some(id),
            "会话编号已变化，请重新载入"
        );
        Ok(json!({"cwd":row["cwd"].as_str(),"status":row["status"]["type"].as_str()}))
    }

    async fn turns(&mut self, id: Uuid, cursor: Option<&str>) -> Result<Value> {
        let response = self.call("thread/turns/list",json!({
            "threadId":id,"itemsView":"full","limit":8,"sortDirection":"desc","cursor":cursor
        })).await?;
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
        let limits = self.call("account/rateLimits/read", Value::Null).await?;
        format_limits(&limits)
    }

    async fn account(&mut self) -> Result<Value> {
        let who = self
            .call("account/read", json!({"refreshToken":false}))
            .await?;
        let account = &who["account"];
        ensure!(
            account["type"] == "chatgpt",
            "请先在此实例登录 ChatGPT 账号"
        );
        let email = account["email"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("无法核对登录账号")?;
        Ok(
            json!({"email":email, "userId":who["userId"].as_str(), "plan":account["planType"].as_str(),
            "workspace":account["workspaceName"].as_str()}),
        )
    }
}

fn format_limits(raw: &Value) -> Result<Value> {
    let mut r = &raw["rateLimitsByLimitId"]["codex"];
    if r.is_null() {
        r = &raw["rateLimits"];
    }
    let q = upstream::quota_from_protocol(r)?;
    let week = q
        .weekly_window_present
        .unwrap_or(false)
        .then_some(q.fractional_remaining[1].unwrap_or(q.weekly_percentage as f64));
    let short = q
        .hourly_window_present
        .unwrap_or(false)
        .then_some(if week == Some(0.0) {
            0.0
        } else {
            q.fractional_remaining[0].unwrap_or(q.hourly_percentage as f64)
        });
    let (credits, expiry) = credits::parse_reset_credits_snapshot(&raw["rateLimitResetCredits"]);
    Ok(json!({
        "accountId":raw["accountId"].as_str(),
        "short":short,"week":week,
        "shortReset":q.hourly_reset_time,"weekReset":q.weekly_reset_time,
        "allowed":raw["ordinaryUsageAllowed"].as_bool(),"credits":credits,"expiry":expiry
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
    ensure!(!flagged, "已标记降智，跳过唤醒");
    ensure!(
        limits["allowed"] != false && limits["week"].as_f64() != Some(0.0),
        "当前周额度或普通请求不可用"
    );
    ensure!(
        limits["short"].as_f64() == Some(100.0)
            && limits["shortReset"].as_i64().unwrap_or_default() <= chrono::Utc::now().timestamp(),
        "5 小时额度尚未完全恢复，跳过唤醒"
    );
    Ok(())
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
            !text.trim().is_empty() && text.chars().count() <= 4000,
            "提示词应为 1 至 4000 个字符"
        );
        return Ok((text, 180));
    }
    Ok(if test {
        (upstream::PELICAN, 900)
    } else {
        ("ciallo", 180)
    })
}

async fn prompt(mut cmd: Command, test: Option<(&str, &str)>, input: &Value) -> Result<String> {
    let (text, seconds) = task_text(input, test.is_some())?;
    let dir = TaskDir(std::env::temp_dir().join(format!("codexdock-{}", Uuid::new_v4())));
    let temp = &dir.0;
    super::storage::private_dir(temp)?;
    cmd.current_dir(temp).args([
        "exec",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
    ]);
    if let Some((model, effort)) = test {
        ensure!(
            (1..=100).contains(&model.len())
                && !model.starts_with('-')
                && model
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || b".-_:".contains(&ch))
                && upstream::TEST_EFFORTS.iter().any(|e| e.0 == effort),
            "请选择支持的模型和推理强度"
        );
        cmd.args([
            "--model",
            model,
            "-c",
            &format!("model_reasoning_effort=\"{effort}\""),
        ]);
    }
    let output = timeout(Duration::from_secs(seconds), async {
        let mut child = cmd.arg("-").spawn()?;
        let mut input = child.stdin.take().context("无法发送任务")?;
        input.write_all(text.as_bytes()).await?;
        drop(input);
        let mut buf = vec![];
        child
            .stdout
            .take()
            .context("未收到回复")?
            .take(1_048_576)
            .read_to_end(&mut buf)
            .await?;
        ensure!(
            buf.len() < 1_048_576 && child.wait().await?.success() && !buf.is_empty(),
            "任务未完成，请检查模型和账号状态"
        );
        Ok::<_, anyhow::Error>(
            String::from_utf8_lossy(&buf)
                .chars()
                .take(120000)
                .collect::<String>(),
        )
    })
    .await;
    output.context("等待任务回复超时")?
}

fn command(cli: &Path, home: &Path, options: &Options) -> Result<Command> {
    let mut cmd = Command::from(launch::cli(cli, home, home, options.background_route())?);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    Ok(cmd)
}

fn login_key(binding: &super::transfer::Binding) -> String {
    super::catalog::identity_key(&binding.identity)
}

async fn resume(
    mut cmd: Command,
    id: Uuid,
    home: &Path,
    cwd: &Path,
    input: &Value,
    current: &Value,
) -> Result<Value> {
    let text = input["prompt"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 2000 && !s.contains('\0'))
        .context("续跑指令长度需为 1 至 2000 字")?;
    cmd.env_remove("CODEX_APP_TOOLS_PIPE_PATH")
        .env_remove("CODEX_ELECTRON_USER_DATA_PATH")
        .current_dir(cwd)
        .args(["exec", "resume", "--json"]);
    if let Some(path) = input["instanceProject"]
        .as_str()
        .and_then(|s| Path::new(s).canonicalize().ok())
    {
        if cwd.canonicalize()? == path {
            cmd.arg("--skip-git-repo-check");
        }
    }
    let dir = home.join(".dock-recovery");
    super::storage::private_dir(&dir)?;
    super::automatic::mark(&dir, current["turn"].as_str().context("缺少轮次")?)?;
    // Claim before launch. On interruption an uncertain send must never be retried.
    let mut child = cmd.arg(id.to_string()).arg("-").spawn()?;
    let mut pipe = child.stdin.take().context("无法发送续跑指令")?;
    pipe.write_all(text.as_bytes()).await?;
    drop(pipe);
    let mut output = BufReader::new(child.stdout.take().context("无法确认任务")?);
    let mut started = false;
    let mut phase = "";
    // The GUI receives only status transitions. Never forward CLI messages,
    // prompts, tool parameters or paths from the JSON event stream.
    let mut report = |value: &'static str| -> Result<()> {
        if input["progress"] == true && phase != value {
            use std::io::Write;
            println!("{}", json!({"phase":value}));
            std::io::stdout().flush()?;
            phase = value;
        }
        Ok(())
    };
    report("sent")?;
    loop {
        let mut line = Vec::new();
        const MAX: u64 = 16 * 1024 * 1024;
        let n = (&mut output).take(MAX).read_until(b'\n', &mut line).await?;
        ensure!(n != 0, "未确认续跑完成，请在原会话查看");
        ensure!(n < MAX as usize, "任务输出过大，请在原会话确认");
        let Ok(msg) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        match msg["type"].as_str() {
            Some("thread.started") => {
                ensure!(msg["thread_id"] == id.to_string(), "会话不符，请手动核对");
                started = true;
                report("accepted")?;
            }
            Some("item.started")
                if started
                    && matches!(
                        msg["item"]["type"].as_str(),
                        Some("request_user_input" | "approval_request")
                    ) =>
            {
                report("waiting")?
            }
            Some("turn.started" | "item.started" | "item.completed") if started => {
                report("running")?
            }
            Some("turn.completed") if started => break,
            Some("turn.failed") => bail!("续跑未完成，请在原会话查看"),
            _ => {}
        }
    }
    // A tool or child process may inherit stdout long after the turn ends.
    // Bound shutdown and drain concurrently instead of waiting for EOF.
    let exit = timeout(Duration::from_secs(8), async {
        let mut sink = tokio::io::sink();
        tokio::select! {
            status = child.wait() => status,
            _ = tokio::io::copy(&mut output, &mut sink) => child.wait().await,
        }
    })
    .await
    .context("已收到完成事件，客户端退出状态待核对")??;
    ensure!(exit.success(), "未确认续跑完成，请在原会话查看");
    Ok(json!({"id":id,"completed":true}))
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
        "thread" | "threads" | "turns" | "inspect" | "watch-turn" | "continue-turn" | "pause-turn"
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
        if matches!(action, "watch-turn" | "pause-turn") {
            return timeout(limit, async {
                if action == "pause-turn" {
                    client.pause(&input, home).await
                } else {
                    client.review(&input, home).await
                }
            })
            .await
            .context("会话检查超时，已保留原窗口")?;
        }
        if action == "continue-turn" {
            let id = Uuid::parse_str(input["id"].as_str().context("缺少会话")?)?;
            let cwd = Path::new(input["cwd"].as_str().context("缺少目录")?);
            let _thread = super::switch::thread_lock(home, id)?;
            let current = timeout(limit, async {
                let mut account = client.account().await?;
                account["limits"] = client.limits().await?;
                verify_identity(&input, &account)?;
                ensure!(
                    super::automatic::enough(&account["limits"], &input),
                    "新登录额度不足或未知"
                );
                let (row, _) = client.watch(id, cwd, home).await?;
                super::automatic::verify(&input, &row)?;
                let proof = super::transfer::binding(home)?.context("无法确认本机登录")?;
                ensure!(
                    input["binding"] == proof.stamp && input["loginKey"] == login_key(&proof),
                    "登录已变更，未发送"
                );
                Ok::<_, anyhow::Error>(row)
            })
            .await
            .context("续跑前核验超时")??;
            drop(client);
            return timeout(
                Duration::from_secs(3600),
                resume(
                    command(cli, home, &options)?,
                    id,
                    home,
                    cwd,
                    &input,
                    &current,
                ),
            )
            .await
            .context("续跑已超时，请在原会话确认")?;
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
                let used = client
                    .call(
                        "account/rateLimitResetCredit/consume",
                        json!({"idempotencyKey":key}),
                    )
                    .await?;
                account["message"] = json!(match used["outcome"].as_str() {
                    Some("reset") => "已使用重置卡",
                    Some("nothingToReset") => "当前无需重置",
                    Some("noCredit") => "没有可用重置卡",
                    Some("alreadyRedeemed") => "此次重置已处理",
                    _ => bail!("未确认重置结果，请先刷新后核对"),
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
        let trial = async {
            let proxy = match options.background_route() {
                "" if ureq::Proxy::try_from_env().is_none() => {
                    std::env::var("CODEXDOCK_SKYDIVE_PROXY").ok()
                }
                "" => None,
                "direct" => Some("direct".to_owned()),
                route => Some(format!("http://{}", launch::endpoint(route).ok()?)),
            };
            skydive_quota::read(
                home,
                plan,
                result["userId"].as_str(),
                result["limits"]["accountId"].as_str(),
                proxy,
            )
            .await
        };
        let (trial, usage) = tokio::join!(
            trial,
            timeout(
                Duration::from_secs(7),
                client.call("account/usage/read", json!({}))
            ),
        );
        if plan.eq_ignore_ascii_case("plus") {
            result["skydive"] = json!({"endsAt":skydive_quota::ENDS_AT, "trial":trial});
        }
        if let Ok(Ok(usage)) = usage {
            let daily: Vec<Value> = usage["dailyUsageBuckets"].as_array().into_iter().flatten()
                .filter_map(|d| Some(json!({"date":d["startDate"].as_str()?.get(..10)?,"tokens":d["tokens"].as_u64()?}))).collect();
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
