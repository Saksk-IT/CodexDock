//! One local CLI transport for both system adapters. Command discovery, profile
//! ownership, proxies, working directory and task lifetime belong to the caller.
use anyhow::{ensure, Context, Result};
use codexdock_core::{
    rpc::{self, Request, ResponsePolicy},
    skydive::Trial,
    task::{Output, ReplyTimeout},
};
use serde_json::Value;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    time::timeout,
};

pub fn piped(mut command: Command) -> Command {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command
}

pub trait Protocol {
    const RESPONSE: ResponsePolicy;
    const DEADLINE: Option<Duration>;
    // The raw server message must never be returned to a caller or written to a log.
    fn request_error(&self, method: &str, failure: rpc::Failure) -> anyhow::Error;
}

enum Frames<R> {
    Strict(Lines<R>),
    Bounded(R),
}

impl<R: AsyncBufRead + Unpin> Frames<R> {
    async fn receive(&mut self) -> Result<Value> {
        match self {
            Self::Strict(lines) => {
                let line = lines.next_line().await?.context("Codex 已关闭连接")?;
                serde_json::from_str(&line).context("Codex 本地协议格式不兼容")
            }
            Self::Bounded(reader) => loop {
                const LIMIT: u64 = 16 * 1024 * 1024;
                let mut bytes = Vec::new();
                let n = (&mut *reader)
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
            },
        }
    }

    async fn response<P: Protocol>(&mut self, id: u32, method: &str, policy: &P) -> Result<Value> {
        loop {
            let message = self.receive().await?;
            if let Some(result) = rpc::response(message, id, P::RESPONSE) {
                return result.map_err(|err| {
                    policy.request_error(
                        method,
                        rpc::failure(method, err["message"].as_str().unwrap_or_default()),
                    )
                });
            }
        }
    }
}

pub struct Server<P> {
    pub policy: P,
    pub child: Child,
    frames: Frames<BufReader<ChildStdout>>,
    seq: u32,
}

impl<P: Protocol> Server<P> {
    pub async fn connect(mut cmd: Command, policy: P) -> Result<Self> {
        let mut child = cmd
            .arg("app-server")
            .spawn()
            .context("无法启动官方 Codex 本地进程")?;
        let output = BufReader::new(child.stdout.take().context("无法读取 Codex 输出")?);
        let frames = match P::RESPONSE {
            ResponsePolicy::AllowMissingResult => Frames::Strict(output.lines()),
            ResponsePolicy::RequireResult => Frames::Bounded(output),
        };
        let mut server = Self {
            policy,
            child,
            frames,
            seq: 0,
        };
        server
            .call(Request::initialize(env!("CARGO_PKG_VERSION")))
            .await?;
        server.send(rpc::initialized()).await?;
        Ok(server)
    }

    async fn send(&mut self, request: Value) -> Result<()> {
        let writer = self.child.stdin.as_mut().context("Codex 连接已关闭")?;
        writer.write_all(&rpc::line(&request)?).await?;
        writer.flush().await?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub async fn receive(&mut self) -> Result<Value> {
        self.frames.receive().await
    }

    /// Supplement a verified quota snapshot without changing normal limits on
    /// failure. Verify-only jobs intentionally omit the daily CLI request.
    pub async fn usage(
        &mut self,
        home: &Path,
        plan: &str,
        user: Option<&str>,
        account: Option<&str>,
        proxy: Option<String>,
        include_daily: bool,
    ) -> (Option<Trial>, Option<Value>) {
        let daily = async {
            if !include_daily {
                return None;
            }
            timeout(Duration::from_secs(7), self.call(Request::usage()))
                .await
                .ok()?
                .ok()
        };
        tokio::join!(
            crate::skydive_quota::read(home, plan, user, account, proxy),
            daily
        )
    }

    pub async fn call(&mut self, request: Request) -> Result<Value> {
        let method = request.method;
        let message = request.message(&mut self.seq);
        self.send(message).await?;
        let reply = self.frames.response(self.seq, method, &self.policy);
        match P::DEADLINE {
            Some(limit) => timeout(limit, reply).await.map_err(|_| {
                self.policy
                    .request_error(method, rpc::failure(method, "timeout"))
            })?,
            None => reply.await,
        }
    }
}

/// Feed only stdin and wait for termination before the caller releases the
/// private task directory. Never wait on a child blocked by a full stdout pipe.
pub async fn execute(
    cmd: &mut Command,
    prompt: &str,
    limit: Duration,
    policy: Output,
) -> Result<String> {
    let mut child = cmd.spawn()?;
    let mut input = child.stdin.take().context("无法写入提示词")?;
    let output = child.stdout.take().context("无法读取 Codex 回复")?;
    let mut bytes = Vec::new();
    let result = timeout(limit, async {
        input.write_all(prompt.as_bytes()).await?;
        drop(input);
        output.take(policy.limit()).read_to_end(&mut bytes).await?;
        policy.check_size(bytes.len())?;
        Ok::<_, anyhow::Error>(child.wait().await?)
    })
    .await;
    if !matches!(result, Ok(Ok(_))) {
        let _ = child.kill().await;
    }
    let status = match policy {
        Output::Trimmed => result.context(ReplyTimeout(limit))??,
        Output::Bounded => result.context("等待任务回复超时")??,
    };
    policy.finish(status.success(), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Local;
    impl Protocol for Local {
        const RESPONSE: ResponsePolicy = ResponsePolicy::RequireResult;
        const DEADLINE: Option<Duration> = None;
        fn request_error(&self, method: &str, failure: rpc::Failure) -> anyhow::Error {
            anyhow::anyhow!("{method}: {failure:?}")
        }
    }

    #[tokio::test]
    async fn interleaved_notifications_and_errors_never_escape_their_request() -> Result<()> {
        let trace = br#"banner
{"id":4,"result":"previous"}
{"id":5,"method":"notification","params":{}}
{"id":5,"result":"current"}
{"id":6,"error":{"message":"401 private diagnostics"}}
"#;
        let mut reader = Frames::Bounded(&trace[..]);
        assert_eq!(reader.response(5, "account/read", &Local).await?, "current");
        let err = reader
            .response(6, "account/read", &Local)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "account/read: Login");
        assert!(reader.receive().await.is_err());
        let mut strict = Frames::Strict(trace.as_slice().lines());
        assert!(strict.receive().await.is_err());
        assert_eq!(strict.response(5, "account/read", &Local).await?, "current");
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn prompt_uses_stdin_and_timeouts_release_the_worker() -> Result<()> {
        let text = "  sample\n";
        let mut cmd = piped(Command::new("/bin/cat"));
        for (mode, expected) in [(Output::Trimmed, "sample"), (Output::Bounded, text)] {
            assert_eq!(
                execute(&mut cmd, text, Duration::from_secs(2), mode).await?,
                expected
            );
        }
        let mut sleep = piped(Command::new("/bin/sleep"));
        sleep.arg("5");
        let error = execute(&mut sleep, "", Duration::from_millis(75), Output::Trimmed)
            .await
            .unwrap_err();
        assert!(error.is::<ReplyTimeout>());
        assert_eq!(
            execute(&mut cmd, text, Duration::from_secs(2), Output::Trimmed).await?,
            "sample"
        );
        Ok(())
    }
}
