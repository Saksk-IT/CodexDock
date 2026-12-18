//! One private engine per active client/task. A small supervisor lets a desktop
//! keep its route when the user quits or updates the manager.
use super::{config, Endpoint, Route};
use crate::launch::{birth, Started};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    net::{Ipv4Addr, TcpListener},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::*,
        NetworkManagement::IpHelper::*,
        Networking::WinSock::AF_INET,
        Storage::FileSystem::FILE_SHARE_READ,
        System::{JobObjects::*, Threading::*},
    },
};
use zeroize::Zeroizing;

pub const HELPER: &str = "--codexdock-instance-proxy";
pub(super) const CORE_HASH: &str =
    "a4fbf2b8bc2b5416ce2d0d392ac59f2e0a234ea4fcf635b66bd21e62ea9641b9";
const UNAVAILABLE: &str = "代理启动失败，请检查节点和 Mihomo 内核";
const INSTALL: &str = "请在「代理管理」安装 Mihomo 1.19.33 内核";

fn binary() -> Result<PathBuf> {
    let path = match env::var_os("CODEXDOCK_MIHOMO") {
        Some(path) => PathBuf::from(path),
        None => crate::root()?.join("proxy-engine/mihomo.exe"),
    };
    ensure!(path.is_absolute() && path.is_file(), INSTALL);
    Ok(path)
}

pub fn installed() -> bool {
    binary().is_ok()
}

struct Supervisor {
    endpoint: Endpoint,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
pub struct Lease(Option<Supervisor>);

impl Lease {
    pub async fn open(route: Option<Route>) -> Result<Self> {
        Self::open_for(route, None).await
    }

    pub async fn open_for(route: Option<Route>, unit: Option<i32>) -> Result<Self> {
        let Some(route) = route else {
            return Ok(Self(None));
        };
        Self::start(route, unit).await.with_context(|| {
            super::ConnectionFailure(if installed() { UNAVAILABLE } else { INSTALL })
        })
    }

    async fn start(route: Route, unit: Option<i32>) -> Result<Self> {
        let started = Instant::now();
        let task = crate::diagnostics::TASK
            .try_with(|v| *v)
            .unwrap_or_default();
        let unit = unit.unwrap_or_default();
        diagnostic!(
            "proxy.open",
            unit = unit,
            task = task,
            follow_system = route.follow_system
        );
        binary().inspect_err(|_| diagnostic!("proxy.missing_core", unit = unit, task = task))?;
        #[cfg(not(test))]
        let exe = env::current_exe()?;
        #[cfg(test)]
        let exe = PathBuf::from(env::var_os("CODEXDOCK_TEST_HELPER").context("请设置测试助手")?);
        let mut child = tokio::process::Command::new(exe)
            .arg(HELPER)
            .env("CODEXDOCK_PROXY_UNIT", unit.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .context(UNAVAILABLE)?;
        let supervisor = child.id().unwrap_or_default();
        diagnostic!(
            "proxy.spawn",
            unit = unit,
            task = task,
            supervisor = supervisor
        );
        let mut input = child.stdin.take().context(UNAVAILABLE)?;
        let mut output = BufReader::new(child.stdout.take().context(UNAVAILABLE)?);
        let mut line = String::new();
        let endpoint: Endpoint = tokio::time::timeout(Duration::from_secs(15), async {
            let mut request = serde_json::to_vec(&route)?;
            request.push(b'\n');
            input.write_all(&request).await?;
            output.read_line(&mut line).await?;
            serde_json::from_str::<std::result::Result<Endpoint, String>>(&line)
                .context(UNAVAILABLE)?
                .map_err(anyhow::Error::msg)
        })
        .await
        .context("代理启动超时")??;
        diagnostic!(
            "proxy.ready",
            unit = unit,
            task = task,
            supervisor = supervisor,
            port = endpoint.0.get(),
            ms = started.elapsed().as_millis()
        );
        // The supervisor receives EOF on cancellation or manager termination.
        // Closing the parent's process handle must not kill a handed-off route.
        drop(child);
        Ok(Self(Some(Supervisor {
            endpoint,
            input,
            output,
        })))
    }

    pub fn endpoint(&self) -> Option<Endpoint> {
        self.0.as_ref().map(|v| v.endpoint)
    }

    pub async fn attach(self, started: Started) -> Result<()> {
        if let Some(mut supervisor) = self.0 {
            let port = supervisor.endpoint.0.get();
            diagnostic!("proxy.attach", client = started.pid, port = port);
            let handshake = async {
                let mut msg = serde_json::to_vec(&started)?;
                msg.push(b'\n');
                supervisor.input.write_all(&msg).await?;
                let mut reply = String::new();
                supervisor.output.read_line(&mut reply).await?;
                ensure!(
                    reply.trim() == "attached",
                    "实例代理未能接管，请导出诊断日志"
                );
                Ok::<_, anyhow::Error>(())
            };
            tokio::time::timeout(Duration::from_secs(5), handshake)
                .await
                .context(super::ConnectionFailure(
                    "实例代理接管超时，请检查节点后重试。",
                ))?
                .context(super::ConnectionFailure(
                    "实例代理连接失败，请检查节点后重试。",
                ))?;
            diagnostic!("proxy.attached", client = started.pid, port = port);
        }
        Ok(())
    }
}

// An ephemeral port reservation is insufficient: another listener can win the
// handoff. Check the owning PID and the loopback address before sending traffic.
fn owns_listener(pid: u32, port: u16) -> Result<bool> {
    let mut size = 0;
    let query = |buffer, size: &mut u32| unsafe {
        GetExtendedTcpTable(
            buffer,
            size,
            false,
            AF_INET.0 as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    ensure!(
        query(None, &mut size) == ERROR_INSUFFICIENT_BUFFER.0 && (4..=16_777_216).contains(&size),
        UNAVAILABLE
    );
    let mut table = vec![0u32; (size as usize).div_ceil(4)];
    if query(Some(table.as_mut_ptr().cast()), &mut size) != ERROR_SUCCESS.0 {
        return Ok(false);
    }
    // MIB_TCPTABLE_OWNER_PID is a DWORD count followed by aligned rows.
    let count = table[0] as usize;
    ensure!(
        count <= (table.len() - 1) * 4 / size_of::<MIB_TCPROW_OWNER_PID>(),
        UNAVAILABLE
    );
    let rows = unsafe {
        std::slice::from_raw_parts(table[1..].as_ptr().cast::<MIB_TCPROW_OWNER_PID>(), count)
    };
    Ok(rows.iter().any(|row| {
        row.dwOwningPid == pid
            && row.dwLocalAddr.to_ne_bytes() == Ipv4Addr::LOCALHOST.octets()
            && u16::from_be(row.dwLocalPort as u16) == port
    }))
}

fn job(child: &Child) -> Result<OwnedHandle> {
    unsafe {
        let handle = CreateJobObjectW(None, PCWSTR::null())?;
        let owner = OwnedHandle::from_raw_handle(handle.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(handle, HANDLE(child.as_raw_handle()))?;
        Ok(owner)
    }
}

struct Engine {
    child: Child,
    _job: OwnedHandle,
    endpoint: Endpoint,
    dir: PathBuf,
    events: Arc<AtomicU32>,
}

// Consume the private core's pipe in memory. Never copy its raw messages,
// hostnames, addresses, URLs or parts of a connection into the diagnostics.
fn traffic_event(line: &[u8]) -> Option<&'static str> {
    let text = std::str::from_utf8(line).ok()?;
    if !text.contains("[TCP]") && !text.contains("[UDP]") {
        return None;
    }
    if text.contains("level=warning") || text.contains("level=error") || text.contains(" dial ") {
        return Some(crate::diagnostics::category(text));
    }
    text.contains("using dock-node").then_some("routed")
}

fn monitor(
    stream: std::process::ChildStdout,
    unit: i32,
    port: u16,
    events: Arc<AtomicU32>,
) -> io::Result<()> {
    std::thread::Builder::new()
        .name("core-events".into())
        .spawn(move || {
            let mut reader = io::BufReader::new(stream);
            let mut line = Vec::new();
            let mut recent = std::collections::HashMap::new();
            loop {
                line.clear();
                let read = reader.by_ref().take(16 * 1024).read_until(b'\n', &mut line);
                if !matches!(read, Ok(n) if n > 0) {
                    break;
                }
                if let Some(event) = traffic_event(&line) {
                    events.fetch_add(1, Ordering::Relaxed);
                    // Limit repeated messages independently for each category.
                    if recent
                        .get(event)
                        .is_none_or(|last: &Instant| last.elapsed() >= Duration::from_secs(60))
                    {
                        diagnostic!("proxy.traffic", unit = unit, port = port, result = event);
                        recent.insert(event, Instant::now());
                    }
                }
            }
        })?;
    Ok(())
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Only known Mihomo cache files in our own fresh directory.
        let _ = fs::remove_file(self.dir.join("cache.db"));
        let _ = fs::remove_dir(&self.dir);
    }
}

impl Engine {
    fn start(route: &Route, unit: i32) -> Result<Self> {
        let mut node = route.node()?;
        // Never allow YAML to select a NIC. Apply only a locally verified
        // interface after validation, to the upstream node alone.
        if !route.follow_system {
            if let Some(alias) = super::uplink::for_server(&node) {
                node["interface-name"] = alias.into();
            }
        }
        diagnostic!(
            "proxy.core",
            unit = unit,
            version = "1.19.33",
            physical_uplink = node.get("interface-name").is_some(),
            follow_system = route.follow_system
        );
        let exe = binary()?;
        let mut file = fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(&exe)
            .context(INSTALL)?;
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash)?;
        ensure!(
            format!("{:x}", hash.finalize()) == CORE_HASH,
            "Mihomo 文件校验失败，请重新安装 1.19.33 内核"
        );
        let reservation = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = reservation.local_addr()?.port();
        let mut settings = config(node, port);
        if unit > 0 {
            settings["log-level"] = "info".into();
        }
        let bytes = Zeroizing::new(serde_json::to_vec(&settings)?);
        drop(settings);
        let dir = env::temp_dir().join(format!("codexdock-mihomo-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir)?;
        let mut cmd = Command::new(&exe);
        cmd.env_clear();
        for key in [
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "LOCALAPPDATA",
        ] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let mut child = cmd
            .args(["-f", "-", "-d"])
            .arg(&dir)
            .current_dir(&dir)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(if unit > 0 {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::null())
            .spawn()
            .context(UNAVAILABLE)?;
        drop(file);
        let lifetime = job(&child).inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })?;
        let mut engine = Self {
            child,
            _job: lifetime,
            endpoint: Endpoint::new(port)?,
            dir,
            events: Arc::default(),
        };
        drop(reservation);
        if let Some(pipe) = engine.child.stdout.take() {
            monitor(pipe, unit, port, engine.events.clone())?;
        }
        engine
            .child
            .stdin
            .take()
            .context(UNAVAILABLE)?
            .write_all(&bytes)?;
        let deadline = Instant::now() + Duration::from_secs(9);
        loop {
            ensure!(
                engine.child.try_wait()?.is_none(),
                "Mihomo 未接受节点配置，请检查节点参数"
            );
            if owns_listener(engine.child.id(), port)? {
                diagnostic!(
                    "proxy.listening",
                    unit = unit,
                    core = engine.child.id(),
                    port = port
                );
                return Ok(engine);
            }
            ensure!(Instant::now() < deadline, "Mihomo 未能监听本机端口");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub fn helper() -> Result<()> {
    let mut reader = io::stdin().lock().take(512 * 1024);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let route: Route = serde_json::from_str(&line)?;
    let unit = env::var("CODEXDOCK_PROXY_UNIT")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or_default();
    let engine = Engine::start(&route, unit);
    let status = engine
        .as_ref()
        .map(|v| v.endpoint)
        .map_err(|e| e.to_string());
    writeln!(io::stdout(), "{}", serde_json::to_string(&status)?)?;
    io::stdout().flush()?;
    let mut engine = engine?;
    let port = engine.endpoint.0.get();
    line.clear();
    if reader.read_line(&mut line)? > 0 {
        // A verified desktop / interactive CLI takes over from the manager.
        // Retain an open handle so PID reuse cannot extend a lease.
        let started: Started = serde_json::from_str(&line)?;
        unsafe {
            let handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                started.pid,
            )?;
            let _owner = OwnedHandle::from_raw_handle(handle.0);
            ensure!(birth(handle)? == started.birth, "实例已变化");
            ensure!(WaitForSingleObject(handle, 0) == WAIT_TIMEOUT, "实例已退出");
            // TCP table size can change between the Windows size query and
            // the second call. Retry the same listener before rejecting it.
            for attempt in 1..=3 {
                ensure!(engine.child.try_wait()?.is_none(), "实例代理内核已退出");
                if owns_listener(engine.child.id(), port)? {
                    break;
                }
                diagnostic!("proxy.recheck", port = port, attempt = attempt);
                ensure!(attempt < 3, "实例代理端口已失效");
                std::thread::sleep(Duration::from_millis(80));
            }
            writeln!(io::stdout(), "attached")?;
            io::stdout().flush()?;
            diagnostic!(
                "proxy.watch",
                unit = unit,
                port = port,
                client = started.pid
            );
            let mut elapsed = 0u32;
            while WaitForSingleObject(handle, 1000) == WAIT_TIMEOUT {
                elapsed += 1;
                if unit > 0 && matches!(elapsed, 5 | 20 | 60) {
                    let listener = match owns_listener(engine.child.id(), port) {
                        Ok(true) => "ready",
                        Ok(false) => "not_found",
                        Err(_) => "unknown",
                    };
                    diagnostic!(
                        "proxy.health",
                        unit = unit,
                        port = port,
                        seconds = elapsed,
                        listener = listener,
                        traffic_events = engine.events.load(Ordering::Relaxed)
                    );
                }
                if let Some(status) = engine.child.try_wait()? {
                    diagnostic!(
                        "proxy.core_exit",
                        unit = unit,
                        port = port,
                        exit = status.code().unwrap_or(-1)
                    );
                    return Ok(());
                }
            }
            diagnostic!(
                "proxy.release",
                unit = unit,
                port = port,
                reason = "client_exit"
            );
        }
    } else if unit > 0 {
        diagnostic!(
            "proxy.release",
            unit = unit,
            port = port,
            reason = "not_attached"
        );
    }
    Ok(())
}

#[test]
fn core_messages_are_reduced_to_categories() {
    let routed = b"level=info msg=\"[TCP] 127.0.0.1:40123 --> private.invalid:443 match Match using dock-node\"";
    assert_eq!(traffic_event(routed), Some("routed"));
    let failed =
        b"level=warning msg=\"[TCP] dial dock-node to private.invalid:443 failed: i/o timeout\"";
    assert_eq!(traffic_event(failed), Some("timeout"));
    assert_eq!(traffic_event(b"level=error secret=value"), None);
}
