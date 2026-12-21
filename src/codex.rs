//! Local official Codex CLI adapter. Login and refresh use isolated account homes.
use crate::auth;
use crate::model::{now, Access, Account, Contact, RefreshGroup, TestSettings, PELICAN_LABEL};
use crate::proxy::{ConnectionFailure, Endpoint, Lease, Route};
use crate::upstream::quota_from_protocol;
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    time::timeout,
};

const HIDDEN: u32 = 0x08000000;
pub fn cli() -> Result<PathBuf> {
    if let Some(p) = env::var_os("CODEXDOCK_CLI")
        .map(PathBuf::from)
        .filter(|s| s.is_absolute() && s.is_file())
    {
        return Ok(p);
    }
    let dirs = env::var_os("PATH").unwrap_or_default();
    let candidates: Vec<_> = env::split_paths(&dirs)
        .filter(|s| s.is_absolute())
        .map(|s| s.join("codex.exe"))
        .filter(|s| s.is_file())
        .collect();
    if let Some(p) = candidates
        .iter()
        .find(|p| p.parent().is_some_and(|dir| dir.ends_with("resources")))
    {
        return Ok(p.clone());
    }
    // Explorer's PATH may lack the CLI bundled with the Store app.
    if let Some(p) = find_packaged_cli() {
        return Ok(p);
    }
    candidates
        .into_iter()
        .next()
        .context("没有找到 Codex。请安装 Codex 桌面版，或设置 CODEXDOCK_CLI")
}
fn find_packaged_cli() -> Option<PathBuf> {
    let root = crate::launch::package::installed_root().ok()??;
    let cli = root.join("app/resources/codex.exe");
    (cli.is_absolute() && cli.is_file()).then_some(cli)
}
fn command(exe: &Path, home: &Path, proxy: Option<Endpoint>) -> Result<Command> {
    std::fs::create_dir_all(home)?;
    let mut cmd = Command::new(exe);
    if let Some(endpoint) = proxy {
        endpoint.environment(cmd.as_std_mut());
    }
    cmd.current_dir(home)
        .env("CODEX_HOME", home)
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(HIDDEN)
        .kill_on_drop(true);
    Ok(cmd)
}

struct Client {
    proxy: Option<Endpoint>,
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    seq: u32,
}

// The CLI can include URLs, response bodies and logins in the RPC error.
// Only the fixed category and our own short message may leave this layer.
fn request_error(method: &str, message: &str, proxied: bool) -> anyhow::Error {
    let msg = message.to_ascii_lowercase();
    if msg.split(|c: char| !c.is_ascii_digit()).any(|s| s == "401")
        || [
            "unauthorized",
            "not authenticated",
            "login required",
            "invalid_grant",
            "refresh_token_expired",
            "refresh_token_reused",
            "refresh_token_invalidated",
            "invalid_refresh_token",
            "refresh token was revoked",
            "refresh token has expired",
        ]
        .iter()
        .any(|pattern| msg.contains(pattern))
    {
        return anyhow!("登录已失效，请重新授权");
    }
    let category = crate::diagnostics::category(&msg);
    if method == "initialize" && category == "timeout" {
        return anyhow!("Codex 本地进程初始化超时，请重试。");
    }
    let transport = matches!(
        category,
        "timeout" | "dns" | "refused" | "reset" | "tls" | "unreachable" | "proxy"
    ) || msg.contains("error sending request")
        || msg.contains("connection failed");
    if method != "initialize" && transport {
        if proxied {
            return ConnectionFailure(if category == "timeout" {
                "通过代理访问服务超时，请在「代理管理」检测出口后重试。"
            } else {
                "通过代理连接服务失败，请在「代理管理」检测出口后重试。"
            })
            .into();
        }
        return anyhow!("连接服务失败，请检查网络后重试。");
    }
    anyhow!("Codex 请求未完成（{}）", method)
}

impl Client {
    async fn open(exe: &Path, home: &Path, proxy: Option<Endpoint>) -> Result<Self> {
        let mut child = command(exe, home, proxy)?
            .arg("app-server")
            .spawn()
            .context("无法启动官方 Codex 本地进程")?;
        let lines = BufReader::new(child.stdout.take().context("无法读取 Codex 输出")?).lines();
        let mut c = Self {
            proxy,
            child,
            lines,
            seq: 0,
        };
        c.call("initialize",json!({"clientInfo":{"name":"codexdock","title":"CodexDock","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true,"requestAttestation":false}})).await?;
        c.send(json!({"method":"initialized"})).await?;
        Ok(c)
    }
    async fn send(&mut self, request: Value) -> Result<()> {
        let writer = self.child.stdin.as_mut().context("Codex 连接已关闭")?;
        let mut encoded = serde_json::to_vec(&request)?;
        encoded.push(10);
        writer.write_all(&encoded).await?;
        writer.flush().await?;
        Ok(())
    }
    async fn recv(&mut self) -> Result<Value> {
        let line = self.lines.next_line().await?.context("Codex 已关闭连接")?;
        serde_json::from_str(&line).context("Codex 本地协议格式不兼容")
    }
    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.seq += 1;
        self.send(json!({"method":method,"id":self.seq,"params":params}))
            .await?;
        timeout(Duration::from_secs(22), async {
            loop {
                let response = self.recv().await?;
                if response["id"] != self.seq {
                    continue;
                }
                if let Some(err) = response.get("error") {
                    return Err(request_error(
                        method,
                        err["message"].as_str().unwrap_or_default(),
                        self.proxy.is_some(),
                    ));
                }
                return Ok(response["result"].clone());
            }
        })
        .await
        .map_err(|_| request_error(method, "timeout", self.proxy.is_some()))?
    }
}

fn merge_limits(a: &mut Account, r: &Value) -> Result<()> {
    let workspace = r["accountId"]
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    if let Some(workspace) = workspace {
        ensure!(
            a.workspace
                .account_id
                .as_deref()
                .is_none_or(|id| id == workspace),
            "返回的额度与当前工作区不匹配，请核对登录账号"
        );
    }
    let mut snap = &r["rateLimitsByLimitId"]["codex"];
    if snap.is_null() {
        snap = &r["rateLimits"]
    }
    ensure!(snap.is_object(), "暂未返回额度");
    a.quota = Some(quota_from_protocol(snap)?);
    if let Some(workspace) = workspace {
        a.workspace.account_id = Some(workspace.to_owned());
    }
    a.allowed = r["ordinaryUsageAllowed"].as_bool();
    (a.cards, a.card_until) =
        crate::credits::parse_reset_credits_snapshot(&r["rateLimitResetCredits"]);
    a.updated = now();
    Ok(())
}
#[derive(Debug, Clone)]
pub enum Job {
    Refresh,
    AutoRefresh(RefreshGroup),
    Login,
    Local,
    Redeem(String),
    Message {
        label: String,
        prompt: String,
        // Wakeups inherit the profile's CLI defaults. Tests always pin both options.
        test: Option<TestSettings>,
    },
    Verify,
}
pub struct Update {
    pub account: Account,
    // Installed by the UI only after it accepts the ticket and identity.
    pub login_file: Option<zeroize::Zeroizing<Vec<u8>>>,
    pub note: String,
    pub reply: Option<(String, String)>,
}
pub async fn run(
    exe: &Path,
    root: &Path,
    account: Account,
    job: &Job,
    login: Option<auth::Worker>,
    route: Option<Route>,
) -> Result<Update> {
    let local = matches!(job, Job::Local);
    let home = if local {
        env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))
            .context("未找到本机 Codex 目录")?
    } else {
        account.home(root)
    };
    if matches!(job, Job::Login) {
        let mut worker = login.context("缺少授权窗口")?;
        return tokio::select! {
            biased;
            _ = &mut worker.cancelled => Err(anyhow!("已取消授权")),
            result = async {
                let lease = Lease::open(route).await?;
                let proxy = lease.endpoint();
                let tokens = worker.dialog.authorize(proxy).await?;
                let file = crate::transfer::login_candidate(&account, &tokens)?;
                drop(tokens);
                // Never point the verification CLI at a previous login. A late
                // completion, wrong identity or cancellation leaves it intact.
                let scratch = auth::Profile::for_check(root, &file)?;
                let mut cli = Client::open(exe, &scratch.path, proxy).await?;
                let result = sync(&mut cli, exe, root, &scratch.path, account, job).await;
                let _ = cli.child.kill().await;
                let mut update = result?;
                update.login_file = Some(file);
                Ok(update)
            } => result,
        };
    }
    let lease = Lease::open(route).await?;
    let mut cli = Client::open(exe, &home, lease.endpoint()).await?;
    sync(&mut cli, exe, root, &home, account, job).await
}

async fn refresh_trial(account: &mut Account, home: &Path, proxy: Option<Endpoint>) {
    account.skydive = crate::skydive_quota::read(
        home,
        &account.contact.plan,
        account.uid.as_deref(),
        account.workspace.account_id.as_deref(),
        proxy.map(Endpoint::url),
    )
    .await;
}

async fn sync(
    cli: &mut Client,
    exe: &Path,
    root: &Path,
    home: &Path,
    mut account: Account,
    job: &Job,
) -> Result<Update> {
    let local = matches!(job, Job::Local);
    let refresh =
        !matches!(job, Job::Login | Job::Local) && crate::transfer::refresh_due(&account, root)?;
    let response = cli
        .call("account/read", json!({"refreshToken":refresh}))
        .await?;
    let user = &response["account"];
    if user.is_null() {
        bail!("尚未登录，请在浏览器中授权")
    }
    ensure!(user["type"] == "chatgpt", "仅支持 ChatGPT 账号");
    let email = user["email"]
        .as_str()
        .context("未返回邮箱，无法确认账号")?
        .trim()
        .to_lowercase();
    let uid = response["userId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from);
    if local {
        account = Account::new(Contact {
            email,
            plan: user["planType"].as_str().unwrap_or("").into(),
            ..Default::default()
        })?;
        return Ok(Update {
            login_file: None,
            account,
            note: "已读取本机账号资料，绑定前请为独立目录授权".into(),
            reply: None,
        });
    }
    ensure!(
        email == account.contact.email.to_lowercase()
            && account.uid.as_ref().is_none_or(|v| uid.as_ref() == Some(v)),
        "登录的账号不匹配，请重新授权"
    );
    account.uid = uid;
    crate::transfer::sync_profile_identity(&mut account, home)?;
    if let Some(workspace) = user["workspaceName"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        account.workspace_name = Some(workspace.to_owned());
    }
    account.contact.plan = user["planType"].as_str().unwrap_or("未知").to_owned();
    account.access = Access::Verified;
    account.retry = None;
    account.issue.clear();
    if matches!(job, Job::Login) {
        // Fetch a fresh quota snapshot separately after the login is installed.
        account.quota = None;
        account.skydive = None;
        account.cards = None;
        account.card_until = None;
        account.allowed = None;
        account.updated = 0;
        return Ok(Update {
            login_file: None,
            account,
            note: "授权成功，正在同步额度".into(),
            reply: None,
        });
    }
    let mut note = "已刷新账号".to_owned();
    let mut reply = None;
    if let Job::Redeem(key) = job {
        let r = cli
            .call(
                "account/rateLimitResetCredit/consume",
                json!({"idempotencyKey":key}),
            )
            .await?;
        note = match r["outcome"].as_str() {
            Some("reset") => "已使用重置卡",
            Some("nothingToReset") => "当前无需重置",
            Some("noCredit") => "无可用重置卡",
            Some("alreadyRedeemed") => "此次重置已处理",
            _ => bail!("未确认重置结果，请刷新后再检查"),
        }
        .into();
    }
    let limits = cli.call("account/rateLimits/read", Value::Null).await?;
    merge_limits(&mut account, &limits)?;
    if let Job::Message {
        label,
        prompt,
        test,
    } = job
    {
        if test.is_none() {
            if let Some((reason, _)) = account.wake_blocker() {
                // Keep the fresh quota snapshot so the row also explains the skip.
                let note = format!("已跳过唤醒 · {reason}，未发送消息");
                refresh_trial(&mut account, home, cli.proxy).await;
                return Ok(Update {
                    login_file: None,
                    account,
                    reply: Some((label.clone(), note.clone())),
                    note,
                });
            }
        }
        ensure!(
            account.allowed != Some(false)
                && [false, true]
                    .iter()
                    .all(|&w| account.limit(w).is_none_or(|s| s.0 > 0)),
            "额度暂不可用"
        );
        let output = run_test(
            exe,
            home,
            root,
            prompt,
            test.as_ref(),
            cli.proxy,
            reply_limit(label),
        )
        .await?;
        reply = Some((label.clone(), output));
        note = format!("{label}已完成");
        if let Ok(r) = cli.call("account/rateLimits/read", Value::Null).await {
            let _ = merge_limits(&mut account, &r);
        }
    }
    if matches!(job, Job::Verify) {
        refresh_trial(&mut account, home, cli.proxy).await;
    } else {
        let ((), usage) = tokio::join!(
            refresh_trial(&mut account, home, cli.proxy),
            timeout(
                Duration::from_secs(7),
                cli.call("account/usage/read", json!({}))
            ),
        );
        if let Ok(Ok(v)) = usage {
            if let Some(rows) = v["dailyUsageBuckets"].as_array() {
                account.daily = rows
                    .iter()
                    .filter_map(|r| {
                        Some((
                            r["startDate"].as_str()?.get(..10)?.to_owned(),
                            r["tokens"].as_u64()?,
                        ))
                    })
                    .collect();
            }
        }
    }
    Ok(Update {
        login_file: None,
        account,
        note,
        reply,
    })
}

// A complete animated page can take several minutes at high reasoning effort.
// Use the selected mode even when the user edits the built-in prompt.
fn reply_limit(label: &str) -> Duration {
    let minutes = if label == PELICAN_LABEL { 15 } else { 3 };
    Duration::from_secs(minutes * 60)
}

#[derive(Debug)]
pub(crate) struct ReplyTimeout(pub Duration);

impl std::fmt::Display for ReplyTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "等待回复超时（{} 分钟），未收到完整结果。请稍后重试。",
            self.0.as_secs() / 60
        )
    }
}

async fn run_test(
    exe: &Path,
    home: &Path,
    root: &Path,
    prompt: &str,
    test: Option<&TestSettings>,
    proxy: Option<Endpoint>,
    limit: Duration,
) -> Result<String> {
    let mut cmd = command(exe, home, proxy)?;
    cmd.args([
        "exec",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
    ]);
    if let Some(test) = test {
        cmd.arg("--model")
            .arg(&test.model)
            .arg("-c")
            .arg(format!(r#"model_reasoning_effort="{}""#, test.effort));
    }
    let dir = root.join("tasks").join(crate::model::new_id());
    std::fs::create_dir_all(&dir)?;
    let result = execute_prompt(cmd.current_dir(&dir).arg("-"), prompt, limit).await;
    let _ = std::fs::remove_dir(&dir);
    result
}

async fn execute_prompt(cmd: &mut Command, prompt: &str, limit: Duration) -> Result<String> {
    let mut child = cmd.spawn()?;
    let mut input = child.stdin.take().context("无法写入提示词")?;
    let mut output = child.stdout.take().context("无法读取 Codex 回复")?;
    let mut bytes = Vec::new();
    let result = timeout(limit, async {
        input.write_all(prompt.as_bytes()).await?;
        drop(input);
        output.read_to_end(&mut bytes).await?;
        child.wait().await
    })
    .await;
    // On Windows the CLI can hold its working directory open until it exits.
    if !matches!(result, Ok(Ok(_))) {
        let _ = child.kill().await;
    }
    let status = result.context(ReplyTimeout(limit))??;
    ensure!(status.success(), "任务未完成，请检查 Codex 登录及模型设置");
    let text = String::from_utf8_lossy(&bytes)
        .trim()
        .chars()
        .take(120000)
        .collect::<String>();
    ensure!(!text.is_empty(), "没有收到回复");
    Ok(text)
}

pub(crate) struct Resume<'a> {
    pub session: &'a crate::launch::Session,
    pub prompt: &'a str,
    pub trace: crate::diagnostics::recovery::Trace,
}

// Run one turn in the original project while the desktop/interactive CLI is
// closed. Never put user prompts on a command line or in diagnostic output.
pub(crate) async fn resume(
    exe: &Path,
    root: &Path,
    unit: &crate::model::Unit,
    request: Resume<'_>,
    route: Option<Route>,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
) -> Result<crate::model::RecoveryResult> {
    use crate::model::RecoveryResult;
    let Resume {
        session,
        prompt,
        trace,
    } = request;
    let home = unit.home(root);
    let lease = Lease::open_for(route, Some(unit.number)).await?;
    let id = session.thread.to_string();
    ensure!(
        session.interrupted && !prompt.trim().is_empty(),
        "没有待续跑的任务"
    );
    crate::launch::ensure_closed(&home)?;
    match crate::launch::Session::inspect(unit, root) {
        Ok(current) if &current == session => {}
        result => {
            recovery!(
                trace,
                "skip",
                "续跑前复查未通过 · {} · 未发送提示词",
                result.err().unwrap_or("会话或轮次已变化")
            );
            return Ok(RecoveryResult::Failed);
        }
    }
    if cancel.try_recv().is_ok() {
        return Ok(RecoveryResult::Cancelled);
    }
    let mut cmd = command(exe, &home, lease.endpoint())?;
    cmd.env_remove("CODEX_APP_TOOLS_PIPE_PATH")
        .env_remove("CODEX_ELECTRON_USER_DATA_PATH")
        .current_dir(&session.dir)
        .args(["exec", "resume", "--json"]);
    // The instance's own workspace can be an empty, non-Git directory.
    // Keep the CLI's directory check for any other Desktop project.
    if let Ok(project) = unit.project_dir(root).canonicalize() {
        if session.dir.canonicalize()? == project {
            cmd.arg("--skip-git-repo-check");
        }
    }
    let mut child = cmd.arg(&id).arg("-").spawn().inspect_err(|e| {
        recovery!(
            trace,
            "error",
            "无法启动后台 CLI · 系统错误码 {}",
            e.raw_os_error().unwrap_or_default()
        );
    })?;
    recovery!(
        trace,
        "resume",
        "会话复查通过，已启动后台 CLI · PID {}",
        child.id().unwrap_or_default()
    );
    let mut output = BufReader::new(child.stdout.take().context("无法读取续跑结果")?).lines();
    let mut input = child.stdin.take().context("无法写入续跑请求")?;
    let result = async {
        input.write_all(prompt.as_bytes()).await?;
        drop(input);
        recovery!(trace, "prompt", "续跑提示词已交给 CLI，等待确认原会话");
        let mut matched = false;
        let mut complete = false;
        while let Some(line) = output.next_line().await? {
            let event: Value = serde_json::from_str(&line).inspect_err(|_| {
                recovery!(trace, "error", "CLI 返回了无法解析的事件");
            })?;
            match event["type"].as_str() {
                Some("thread.started") => {
                    if event["thread_id"] != id {
                        recovery!(trace, "error", "CLI 返回的会话与原会话不匹配，已停止");
                        return Ok(RecoveryResult::Failed);
                    }
                    matched = true;
                    recovery!(trace, "resume", "已核对原会话，等待本轮任务完成");
                }
                Some("turn.completed") => complete = matched,
                Some("turn.failed") => {
                    let reason = event["error"]["message"].as_str().unwrap_or_default();
                    recovery!(
                        trace,
                        "error",
                        "CLI 报告任务失败 · {}",
                        crate::diagnostics::category(reason)
                    );
                    return Ok(RecoveryResult::Failed);
                }
                _ => {}
            }
        }
        let status = child.wait().await?;
        Ok(if status.success() && complete {
            RecoveryResult::Completed
        } else {
            recovery!(
                trace,
                "error",
                "CLI 退出码 {} · {}",
                status.code().unwrap_or(-1),
                if !matched {
                    "未确认原会话"
                } else if !complete {
                    "未收到任务完成事件"
                } else {
                    "进程异常退出"
                }
            );
            RecoveryResult::Failed
        })
    };
    let outcome = tokio::select! {
        biased;
        _ = &mut cancel => Ok(RecoveryResult::Cancelled),
        result = result => result,
    };
    // Wait for the writer to exit before letting the interactive client reopen.
    if child.try_wait()?.is_none() {
        child.kill().await?;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pelican_has_an_extended_reply_limit() {
        let limit = reply_limit("鹈鹕测试");
        assert_eq!(limit, Duration::from_secs(15 * 60));
        for label in ["自定义测试", "提前唤醒"] {
            assert_eq!(reply_limit(label), Duration::from_secs(180));
        }
        let message = ReplyTimeout(limit).to_string();
        assert!(message.contains("15 分钟") && !message.contains("账号"));
    }

    #[tokio::test]
    async fn timed_out_cli_leaves_no_task_directory_and_can_run_again() -> Result<()> {
        let root = crate::tests::Sandbox::new();
        let home = root.0.join("home");
        std::fs::create_dir_all(&home)?;
        std::fs::write(home.join("mock-email"), "local@example.com")?;
        std::fs::write(home.join("hold"), "")?;
        let exe = crate::tests::fixture_cli(&root.0);
        let settings = TestSettings::new("test", "max")?;
        let run = |limit| run_test(&exe, &home, &root.0, "edited", Some(&settings), None, limit);
        let err = run(Duration::from_millis(250)).await.unwrap_err();
        assert!(err.is::<ReplyTimeout>());
        assert_eq!(crate::diagnostics::failure(&err).to_string(), "timeout");
        let tasks = root.0.join("tasks");
        assert_eq!(std::fs::read_dir(&tasks)?.count(), 0);
        std::fs::remove_file(home.join("hold"))?;
        let reply = "<html><body>完整回复</body></html>";
        std::fs::write(home.join("exec.reply"), reply)?;
        assert_eq!(run(Duration::from_secs(5)).await?, reply);
        assert_eq!(std::fs::read_dir(tasks)?.count(), 0);
        Ok(())
    }

    #[test]
    fn proxy_outages_are_distinct_from_auth_and_do_not_expose_rpc_data() {
        let method = "account/rateLimits/read";
        for message in [
            "invalid_grant",
            "HTTP 401 unauthorized",
            "refresh_token_expired",
        ] {
            let error = request_error(method, message, true);
            assert!(!error.is::<ConnectionFailure>());
            assert!(error.to_string().contains("重新授权"));
        }
        for message in [
            "timeout",
            "connection refused 127.0.0.1:40123",
            "error sending request for url https://private.invalid",
        ] {
            let err = request_error(method, message, true);
            assert!(err.is::<ConnectionFailure>());
            assert_eq!(
                crate::diagnostics::failure(&err).to_string(),
                "proxy_connection"
            );
            assert!(!err.to_string().contains(message));
            assert!(!request_error(method, message, false).is::<ConnectionFailure>());
        }
        assert!(!request_error("initialize", "timeout", true).is::<ConnectionFailure>());
        assert!(!request_error(method, "unknown", true).is::<ConnectionFailure>());
    }
    #[test]
    fn limits() {
        let mut a = Account::default();
        merge_limits(&mut a,&json!({"rateLimits":{"primary":{"windowDurationMins":10080,"usedPercent":78,"resetsAt":501}},"rateLimitResetCredits":{"availableCount":2,"credits":[{"status":"available","expiresAt":4102444800_i64}]}})).unwrap();
        assert_eq!(a.limit(true), Some((22, Some(501))));
        assert_eq!(a.limit(false), None);
        assert_eq!(a.cards, Some(2));
        assert_eq!(a.card_until, Some(4102444800_i64));
        a.workspace.account_id = Some("first".into());
        assert!(merge_limits(&mut a, &json!({"accountId":"second","rateLimits":{}})).is_err());
        assert_eq!(a.limit(true), Some((22, Some(501))));
        assert_eq!(a.workspace.account_id.as_deref(), Some("first"));
    }
    #[tokio::test]
    #[ignore = "requires an installed Codex CLI and a free local OAuth callback port"]
    async fn installed_cli_login_contract() {
        let root = crate::tests::Sandbox::new();
        let mut client = Client::open(&cli().unwrap(), &root.0, None).await.unwrap();
        // Never start the CLI's listener while another application is using it.
        let check =
            std::net::TcpListener::bind(("127.0.0.1", 1455)).expect("OAuth port is occupied");
        drop(check);
        let result = client
            .call("account/login/start", json!({"type":"chatgpt"}))
            .await
            .unwrap();
        let _ = client
            .call("account/login/cancel", json!({"loginId":result["loginId"]}))
            .await;
        let _ = client.child.kill().await;
        auth::verify_cli_link(result["authUrl"].as_str().unwrap());
    }
    #[tokio::test]
    async fn isolated_login_cancel() {
        for denied in [false, true] {
            let root = crate::tests::Sandbox::new();
            let account = Account::new(Contact {
                email: "test@example.org".into(),
                ..Default::default()
            })
            .unwrap();
            let mut login = auth::Login::new(&account, false, &root.0, 1, Default::default());
            let worker = login.take_worker();
            let exe = root.0.join("no-child-before-success.exe");
            let path = root.0.clone();
            let job =
                tokio::spawn(
                    async move { run(&exe, &path, account, &Job::Login, worker, None).await },
                );
            timeout(Duration::from_secs(25), async {
                while !login.poll().unwrap() {
                    assert!(!job.is_finished(), "failed before generating the link");
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            })
            .await
            .unwrap();
            let expected = if denied {
                login.simulate_denial();
                "授权已取消或失败"
            } else {
                login.cancel();
                "已取消授权"
            };
            let result = timeout(Duration::from_secs(5), job).await.unwrap().unwrap();
            assert_eq!(result.err().unwrap().to_string(), expected);
        }
    }
    #[tokio::test]
    #[ignore = "requires installed Codex CLI, a built helper and verified Mihomo"]
    async fn installed_cli_quota_uses_local_proxy() {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        use tokio::io::AsyncBufReadExt;
        let root = crate::tests::Sandbox::new();
        std::fs::create_dir_all(&root.0).unwrap();
        // The endpoint is a reserved test hostname and the local upstream
        // never acknowledges CONNECT. No tokens can leave the test profile.
        std::fs::write(root.0.join("config.toml"),
            "cli_auth_credentials_store = \"file\"\nchatgpt_base_url = \"https://quota-check.invalid/backend-api\"\n").unwrap();
        let claims = json!({"email":"mock@example.com","exp":now()+3600,
            "https://api.openai.com/auth":{"chatgpt_account_id":"demo","chatgpt_plan_type":"plus","chatgpt_user_id":"demo"}});
        let fixture = format!(
            "fixture.{}.test",
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let auth = json!({"auth_mode":"chatgpt","tokens":{"id_token":fixture,"access_token":fixture,"refresh_token":"mock","account_id":"demo"},
           "last_refresh":chrono::Utc::now().to_rfc3339()});
        std::fs::write(root.0.join("auth.json"), auth.to_string()).unwrap();
        let (route, listener) = crate::proxy::tests::local_node().await;
        let lease = Lease::open(Some(route)).await.unwrap();
        let mut client = Client::open(&cli().unwrap(), &root.0, lease.endpoint())
            .await
            .unwrap();
        let request = client.call("account/rateLimits/read", Value::Null);
        let seen = async {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let mut first = String::new();
                BufReader::new(stream).read_line(&mut first).await.unwrap();
                if first.starts_with("CONNECT quota-check.invalid:443 ") {
                    break;
                }
            }
        };
        let reached = tokio::select! {
            _ = request => false,
            result = timeout(Duration::from_secs(12),seen) => result.is_ok(),
        };
        let _ = client.child.kill().await;
        assert!(
            reached,
            "the quota request never reached the assigned mock node"
        );
    }
    #[tokio::test]
    #[ignore = "requires installed Codex CLI"]
    async fn isolated_cli() {
        let tmp = env::temp_dir().join(crate::model::new_id());
        let mut c = Client::open(&cli().unwrap(), &tmp, None).await.unwrap();
        let r = c
            .call("account/read", json!({"refreshToken":false}))
            .await
            .unwrap();
        assert!(r["account"].is_null());
        let _ = c.child.kill().await;
        let _ = std::fs::remove_dir_all(tmp);
    }
}
