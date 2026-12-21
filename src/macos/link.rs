//! One private Chromium pipe per opted-in desktop. The pipe owner outlives the
//! workspace and never accepts caller-supplied JavaScript or arbitrary CDP calls.
use super::{apps::Desktop, launch, storage};
use crate::desktop_rpc::Transport;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
        unix::{
            fs::DirBuilderExt,
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use uuid::Uuid;

const BOOT: &str = "CODEXDOCK_LINK_BOOT";
const RECORD: &str = ".dock-native.json";
const LIMIT: usize = 8 * 1024 * 1024;
const RESTART: &str =
    "[bridge_disconnected] 未连接原实例的桌面服务。请先保存工作，再从工作台重启该实例。";

#[derive(Serialize, Deserialize)]
pub(super) struct Link {
    pid: u32,
    started: u64,
    owner: u32,
    name: Uuid,
    secret: Uuid,
}

impl Link {
    // macOS sockaddr_un has only 104 bytes. Never truncate a profile path.
    fn directory(&self) -> PathBuf {
        Path::new("/private/tmp").join(format!("codexdock-{}", self.name))
    }

    pub(super) fn remember(mut self, home: &Path, pid: u32, started: u64) -> Result<()> {
        ensure!(self.pid == pid && started != 0, "原桌面进程与启动回执不符");
        self.started = started;
        storage::write_private(&home.join(RECORD), &serde_json::to_vec(&self)?, 0o600)
    }

    pub(super) fn connect(app: &Desktop, home: &Path, input: &Value) -> Result<Self> {
        let path = home.join(RECORD);
        storage::check_file(&path)?;
        let link: Self = serde_json::from_reader(File::open(path).context(RESTART)?.take(1024))
            .context(RESTART)?;
        ensure!(
            input["pid"] == link.pid
                && input["started"] == link.started
                && launch::running(app).get(&home.join("desktop"))
                    == Some(&(link.pid, link.started)),
            RESTART
        );
        Ok(link)
    }

    pub(super) fn call(&self, request: Value) -> Result<Value> {
        let mut stream = UnixStream::connect(self.directory().join("rpc")).context(RESTART)?;
        ensure!(peer_pid(&stream)? == self.owner, "实例连接进程已变化");
        stream.set_read_timeout(Some(Duration::from_secs(20)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;
        // Wait for our turn before sending. An observer that leaves while
        // another session is busy cannot leave a queued start in the socket.
        let mut ready = [0];
        stream
            .read_exact(&mut ready)
            .context("原生桌面连接繁忙，未发送")?;
        ensure!(ready == [1], RESTART);
        if matches!(request["op"].as_str(), Some("start" | "quit")) {
            super::native::check_control()?;
        }
        // No retries after sending any part of a command.
        send(&mut stream, &(self.secret, request))?;
        let response: Value = receive(&mut stream).context("未收到原桌面回执，请核对会话")?;
        ensure!(
            response.is_object(),
            "[bridge_disconnected] 原桌面服务未就绪或版本不兼容"
        );
        crate::desktop_rpc::check_reply(&response)?;
        Ok(response)
    }
}

fn peer_pid(stream: &UnixStream) -> Result<u32> {
    let mut pid: libc::pid_t = 0;
    let mut size = std::mem::size_of_val(&pid) as libc::socklen_t;
    // SAFETY: the connected fd stays open and the output is one pid_t.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            std::ptr::addr_of_mut!(pid).cast(),
            &mut size,
        )
    };
    ensure!(result == 0 && pid > 0, "无法核验本机连接");
    Ok(pid as u32)
}

fn send(stream: &mut UnixStream, data: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(data)?;
    ensure!(bytes.len() <= LIMIT);
    stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
    stream.write_all(&bytes)?;
    Ok(())
}

fn receive<T: serde::de::DeserializeOwned>(stream: &mut UnixStream) -> Result<T> {
    let mut prefix = [0; 4];
    stream.read_exact(&mut prefix)?;
    let size = u32::from_be_bytes(prefix) as usize;
    ensure!(size <= LIMIT);
    let mut bytes = vec![0; size];
    stream.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn exchange(mut stream: UnixStream, link: &Link, transport: &mut Transport) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(&[1])?;
    let (secret, request): (Uuid, Value) = receive(&mut stream)?;
    ensure!(
        secret == link.secret
            && matches!(
                request["op"].as_str(),
                Some("probe" | "scan" | "limits" | "start" | "quit" | "open")
            )
    );
    send(&mut stream, &transport.exchange(request))
}

pub(super) fn host() -> Result<()> {
    let link: Link = serde_json::from_str(&env::var(BOOT)?)?;
    ensure!((2..=i32::MAX as u32).contains(&link.pid));
    let dir = link.directory();
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let path = dir.join("rpc");
    let listener = UnixListener::bind(&path)?;
    let reader = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let writer = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    let mut transport = Transport::new(reader, writer);
    let mut watch = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: signal zero only checks for existence. A stale PID cannot
    // redirect this pipe, which was inherited by exactly one desktop.
    while unsafe { libc::kill(link.pid as i32, 0) } == 0 {
        // SAFETY: watch refers to the live listener for the duration of poll.
        if unsafe { libc::poll(&mut watch, 1, 1000) } > 0 {
            if let Ok((stream, _)) = listener.accept() {
                let _ = exchange(stream, &link, &mut transport);
            }
        }
    }
    let _ = fs::remove_file(path);
    let _ = fs::remove_dir(dir);
    Ok(())
}

// Keep the sources clear of both destination descriptors even when the helper
// has already opened the catalog lock, a proxy or other files on fd 3/4.
fn above_stdio(pipe: impl AsRawFd) -> io::Result<OwnedFd> {
    // SAFETY: fcntl returns a new owned descriptor on success.
    let fd = unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the new fd has no other owner.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(super) fn spawn(mut cmd: Command, helper: &Path) -> Result<Link> {
    let (input, writer) = io::pipe()?;
    let (reader, output) = io::pipe()?;
    let input = above_stdio(input)?;
    let output = above_stdio(output)?;
    cmd.arg("--remote-debugging-pipe")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    // SAFETY: only dup2 and errno are used between fork and exec. Neither the
    // parent nor any other launched instance inherits these extra descriptors.
    unsafe {
        cmd.pre_exec(move || {
            if libc::dup2(input.as_raw_fd(), 3) < 0 || libc::dup2(output.as_raw_fd(), 4) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let desktop = cmd.spawn().context("无法启动原生桌面进程")?;
    let mut link = Link {
        pid: desktop.id(),
        started: 0,
        owner: 0,
        name: Uuid::new_v4(),
        secret: Uuid::new_v4(),
    };
    let owner = Command::new(helper)
        .arg("--desktop-link")
        .env_clear()
        .env(BOOT, serde_json::to_string(&link)?)
        .process_group(0)
        .stdin(reader)
        .stdout(writer)
        .stderr(Stdio::null())
        .spawn()
        .context("无法建立原生桌面连接")?;
    link.owner = owner.id();
    Ok(link)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macos::{apps::Search, tests::Sandbox};
    use serde_json::json;
    use std::thread;

    #[test]
    #[ignore = "Requires a built CODEXDOCK_TEST_HELPER and an installed desktop. Uses a disposable offline home."]
    fn offline_desktop_pipe() -> Result<()> {
        let tmp = Sandbox::new();
        let app = Search::new(&tmp.0).desktop()?;
        app.verify()?;
        let helper = PathBuf::from(env::var_os("CODEXDOCK_TEST_HELPER").context("missing helper")?);
        let home = tmp.0.join("instance");
        let data = home.join("desktop");
        fs::create_dir_all(&data)?;
        fs::write(
            home.join("auth.json"),
            br#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-offline-dock-fixture"}"#,
        )?;
        fs::write(
            home.join("config.toml"),
            "openai_base_url=\"http://127.0.0.1:1/v1\"\n[analytics]\nenabled=false\n",
        )?;
        let mut cmd = Command::new(&app.executable);
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &tmp.0)
            .env("TMPDIR", &tmp.0)
            .env("CODEX_HOME", &home)
            .env("CODEX_ELECTRON_USER_DATA_PATH", &data)
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("HTTPS_PROXY", "http://127.0.0.1:1")
            .arg(format!("--user-data-dir={}", data.display()))
            .args([
                "--proxy-server=http://127.0.0.1:1",
                "--disable-background-networking",
                "--no-first-run",
            ])
            .current_dir(&home);
        let link = spawn(cmd, &helper)?;
        let pid = link.pid;
        let check = || -> Result<()> {
            let (_, started) = launch::running(&app)
                .get(&data)
                .copied()
                .context("missing test desktop")?;
            link.remember(&home, pid, started)?;
            let target = json!({"pid":pid,"started":started});
            ensure!(Link::connect(&app, &home, &json!({"pid":pid,"started":started+1})).is_err());
            for _ in 0..30 {
                thread::sleep(Duration::from_millis(500));
                let first = Link::connect(&app, &home, &target)?;
                if let Ok(v) = first.call(json!({"op":"probe"})) {
                    ensure!(v["connected"] == true && v["count"] == 0);
                    use codexdock_core::recovery::continuity::{Bridge, Platform};
                    ensure!(Bridge::compatible(&v, Platform::Mac));
                    ensure!(Bridge::active_quit(&v));
                    ensure!(v["bridge"]["helperVersion"] == env!("CARGO_PKG_VERSION"));
                    let reconnected = Link::connect(&app, &home, &target)?;
                    ensure!(
                        reconnected
                            .call(json!({"op":"scan","ids":[],"email":"wrong@example.invalid"}))?
                            ["mismatch"]
                            == true
                    );
                    return Ok(());
                }
            }
            anyhow::bail!("no native response from test instance")
        };
        thread::sleep(Duration::from_secs(1));
        let result = check();
        // SAFETY: only signal and reap the exact unreaped child created above.
        unsafe {
            libc::kill(pid as i32, libc::SIGTERM);
            libc::waitpid(pid as i32, std::ptr::null_mut(), 0);
        }
        result
    }
}
