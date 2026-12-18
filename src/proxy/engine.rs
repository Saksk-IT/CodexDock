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
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::ChildStdin,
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

pub struct Lease(Option<(Endpoint, ChildStdin)>);

impl Lease {
    pub async fn open(route: Option<Route>) -> Result<Self> {
        let Some(route) = route else {
            return Ok(Self(None));
        };
        binary()?;
        #[cfg(not(test))]
        let exe = env::current_exe()?;
        #[cfg(test)]
        let exe = PathBuf::from(env::var_os("CODEXDOCK_TEST_HELPER").context("请设置测试助手")?);
        let mut child = tokio::process::Command::new(exe)
            .arg(HELPER)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .context(UNAVAILABLE)?;
        let mut input = child.stdin.take().context(UNAVAILABLE)?;
        let mut output = BufReader::new(child.stdout.take().context(UNAVAILABLE)?);
        let mut line = String::new();
        let endpoint = tokio::time::timeout(Duration::from_secs(15), async {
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
        // The supervisor receives EOF on cancellation or manager termination.
        // Closing the parent's process handle must not kill a handed-off route.
        drop(child);
        Ok(Self(Some((endpoint, input))))
    }

    pub fn endpoint(&self) -> Option<Endpoint> {
        self.0.as_ref().map(|v| v.0)
    }

    pub async fn attach(self, started: Started) -> Result<()> {
        if let Some((_, mut input)) = self.0 {
            input
                .write_all(&serde_json::to_vec(&started)?)
                .await
                .context(UNAVAILABLE)?;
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
    fn start(route: &Route) -> Result<Self> {
        let mut node = route.node()?;
        // Never allow YAML to select a NIC. Apply only a locally verified
        // interface after validation, to the upstream node alone.
        if !route.follow_system {
            if let Some(alias) = super::uplink::for_server(&node) {
                node["interface-name"] = alias.into();
            }
        }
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
        let bytes = Zeroizing::new(serde_json::to_vec(&config(node, port))?);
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
            .stdout(Stdio::null())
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
        };
        drop(reservation);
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
    let engine = Engine::start(&route);
    let status = engine
        .as_ref()
        .map(|v| v.endpoint)
        .map_err(|e| e.to_string());
    writeln!(io::stdout(), "{}", serde_json::to_string(&status)?)?;
    io::stdout().flush()?;
    let mut engine = engine?;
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
            while WaitForSingleObject(handle, 1000) == WAIT_TIMEOUT
                && engine.child.try_wait()?.is_none()
            {}
        }
    }
    Ok(())
}
