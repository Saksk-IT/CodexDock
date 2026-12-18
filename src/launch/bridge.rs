//! A private native pipe belongs to the desktop for its entire lifetime.
//! The manager connects on demand. Losing a manager never closes the CDP writer.
use super::*;
use crate::protected::Protected;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsHandle, FromRawHandle},
    },
    sync::{mpsc, Arc, LazyLock, Mutex},
    thread,
};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use uuid::Uuid;
use windows::Win32::{Storage::FileSystem::SECURITY_IDENTIFICATION, System::Pipes::*};

pub(crate) const LINK_HELPER: &str = "--desktop-link";
const PURPOSE: &str = "CodexDock.desktop-link.1";
const BOOT: &str = "CODEXDOCK_LINK";
const LIMIT: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Link {
    desktop: Started,
    name: Uuid,
    secret: Uuid,
}
impl Link {
    fn path(self) -> String {
        format!(r"\\.\pipe\CodexDock-link-{}", self.name)
    }
}
#[derive(Serialize, Deserialize)]
struct Record {
    home: PathBuf,
    owner: Started,
    link: Link,
}
type Channel = Arc<Mutex<Record>>;
static LINKS: LazyLock<Mutex<HashMap<(u32, u64), Channel>>> = LazyLock::new(Default::default);

fn pair() -> Result<(File, File)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    unsafe {
        CreatePipe(&mut read, &mut write, None, 65536)?;
        Ok((
            File::from_raw_handle(read.0),
            File::from_raw_handle(write.0),
        ))
    }
}

pub(super) fn spawn(mut cmd: Command, home: &Path, with_link: bool) -> Result<std::process::Child> {
    if !with_link {
        return Ok(cmd.spawn()?);
    }
    // Only the two child ends may be inherited by Chromium. Drop both before
    // starting the lifetime helper, even on concurrent direct launches.
    static LAUNCH: Mutex<()> = Mutex::new(());
    let _guard = LAUNCH.lock().unwrap();
    let (input, writer) = pair()?;
    let (reader, output) = pair()?;
    let handles = [input.as_raw_handle(), output.as_raw_handle()];
    cmd.arg("--remote-debugging-pipe").arg(format!(
        "--remote-debugging-io-pipes={},{}",
        handles[0] as usize, handles[1] as usize
    ));
    for h in handles {
        unsafe {
            SetHandleInformation(HANDLE(h), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        }
    }
    let child = cmd.spawn()?;
    drop((input, output));
    let link = Link {
        desktop: child_identity(&child)?,
        name: Uuid::new_v4(),
        secret: Uuid::new_v4(),
    };
    let owner = start_link(link, reader, writer)?;
    let record = Record {
        home: home.to_owned(),
        owner,
        link,
    };
    let sealed = Protected::seal(PURPOSE, &record)?;
    crate::transfer::write_atomic(&home.join(".dock-link.json"), &serde_json::to_vec(&sealed)?)?;
    Ok(child)
}

fn start_link(link: Link, reader: File, writer: File) -> Result<Started> {
    #[cfg(not(test))]
    let helper = std::env::current_exe()?;
    #[cfg(test)]
    let Some(helper) = std::env::var_os("CODEXDOCK_TEST_HELPER") else {
        // Cargo test harnesses have no application main().
        thread::spawn(move || {
            let _ = host(link, reader, writer);
        });
        return identify(std::process::id(), false);
    };
    let child = Command::new(helper)
        .arg(LINK_HELPER)
        .env(BOOT, serde_json::to_string(&link)?)
        .stdin(Stdio::from(reader))
        .stdout(Stdio::from(writer))
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    child_identity(&child)
}

pub(crate) fn run_link() -> Result<()> {
    let link: Link = serde_json::from_str(&std::env::var(BOOT)?)?;
    ensure!(
        process_running(link.desktop.pid, link.desktop.birth)?,
        "桌面进程已变化"
    );
    // The standard handles are borrowed. Hold our own binary pipe handles.
    let reader = File::from(std::io::stdin().as_handle().try_clone_to_owned()?);
    let writer = File::from(std::io::stdout().as_handle().try_clone_to_owned()?);
    host(link, reader, writer)
}

fn host(link: Link, reader: File, writer: File) -> Result<()> {
    let mut transport = Transport::new(reader, writer);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let mut options = ServerOptions::new();
        options
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .max_instances(1);
        while process_running(link.desktop.pid, link.desktop.birth)? {
            let mut pipe = match options.create(link.path()) {
                Ok(p) => p,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    continue;
                }
            };
            loop {
                match tokio::time::timeout(Duration::from_secs(2), pipe.connect()).await {
                    Err(_) if process_running(link.desktop.pid, link.desktop.birth)? => continue,
                    Err(_) => return Ok(()),
                    Ok(Ok(())) => {
                        // A partial, invalid or abandoned request only loses its own connection.
                        let _ = tokio::time::timeout(
                            Duration::from_secs(6),
                            exchange(&mut pipe, link, &mut transport),
                        )
                        .await;
                    }
                    Ok(Err(_)) => {}
                }
                let _ = pipe.disconnect();
                break;
            }
        }
        Ok(())
    })
}

async fn exchange(pipe: &mut NamedPipeServer, link: Link, transport: &mut Transport) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let n = pipe.read_u32_le().await? as usize;
    ensure!(n <= LIMIT);
    let mut data = vec![0; n];
    pipe.read_exact(&mut data).await?;
    let (key, request): (Uuid, Value) = serde_json::from_slice(&data)?;
    ensure!(key == link.secret);
    ensure!(matches!(
        request["op"].as_str(),
        Some("probe" | "scan" | "open" | "stop" | "start" | "quit")
    ));
    ensure!(process_running(link.desktop.pid, link.desktop.birth)?);
    // Only execute the operations compiled into native.js, never caller-supplied JS.
    let reply = serde_json::to_vec(&transport.execute(request).ok())?;
    ensure!(reply.len() <= LIMIT);
    pipe.write_u32_le(reply.len() as u32).await?;
    pipe.write_all(&reply).await?;
    pipe.read_u8().await?;
    Ok(())
}

impl Record {
    fn alive(&self) -> bool {
        process_running(self.owner.pid, self.owner.birth).unwrap_or(false)
    }
    fn execute(&self, request: Value) -> Result<Value> {
        let until = Instant::now() + Duration::from_secs(3);
        let mut f = loop {
            match OpenOptions::new()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_IDENTIFICATION.0)
                .open(self.link.path())
            {
                Ok(f) => break f,
                Err(_) if Instant::now() < until && self.alive() => {
                    thread::sleep(Duration::from_millis(40))
                }
                Err(e) => return Err(e.into()),
            }
        };
        let mut pid = 0;
        unsafe {
            GetNamedPipeServerProcessId(HANDLE(f.as_raw_handle()), &mut pid)?;
        }
        ensure!(pid == self.owner.pid && self.alive(), "连接进程已变化");
        // Never replay a command after any part of it has been written.
        let bytes = serde_json::to_vec(&(self.link.secret, request))?;
        ensure!(bytes.len() <= LIMIT);
        f.write_all(&(bytes.len() as u32).to_le_bytes())?;
        f.write_all(&bytes)?;
        let mut size = [0; 4];
        f.read_exact(&mut size)?;
        let n = u32::from_le_bytes(size) as usize;
        ensure!(n <= LIMIT);
        let mut data = vec![0; n];
        f.read_exact(&mut data)?;
        let _ = f.write_all(&[1]);
        let value: Value = serde_json::from_slice(&data)?;
        ensure!(value.is_object(), "原生会话服务暂不可用");
        Ok(value)
    }
}

pub(super) fn attach(home: &Path, desktop: Started) -> bool {
    let load = || -> Result<Record> {
        let sealed: Protected =
            serde_json::from_slice(&std::fs::read(home.join(".dock-link.json"))?)?;
        let r: Record = sealed.open(PURPOSE)?;
        ensure!(r.home == home && r.link.desktop == desktop && r.alive());
        Ok(r)
    };
    let Ok(r) = load() else { return false };
    let mut links = LINKS.lock().unwrap();
    links.retain(|&(pid, birth), _| process_running(pid, birth).unwrap_or(false));
    links.insert((desktop.pid, desktop.birth), Arc::new(Mutex::new(r)));
    true
}

#[cfg(test)]
pub(super) fn forget(process: Started) {
    LINKS.lock().unwrap().remove(&(process.pid, process.birth));
}

pub(crate) fn connected(unit: &Unit) -> bool {
    let Some(pid) = unit.profile.last_pid else {
        return false;
    };
    let record = LINKS.lock().unwrap().get(&(pid, unit.birth)).cloned();
    record.is_some_and(|r| match r.try_lock() {
        Ok(link) => link.alive(),
        Err(std::sync::TryLockError::WouldBlock) => true,
        _ => false,
    })
}

pub(crate) fn reconnect(unit: &Unit, root: &Path) {
    let Some(pid) = unit.profile.last_pid else {
        return;
    };
    let home = unit.home(root);
    if unit.profile.launch_mode != InstanceLaunchMode::App
        || connected(unit)
        || !home.join(".dock-link.json").is_file()
    {
        return;
    }
    let desktop = Started {
        pid,
        birth: unit.birth,
    };
    if control::verified_desktop(unit, root, pid).is_ok_and(|p| p == desktop)
        && attach(&home, desktop)
    {
        diagnostic!("desktop.reconnected", unit = unit.number, client = pid);
    }
}

struct Transport {
    send: mpsc::SyncSender<Vec<u8>>,
    recv: mpsc::Receiver<Value>,
    sequence: u64,
}
impl Transport {
    fn new(reader: File, mut writer: File) -> Self {
        let (send, requests) = mpsc::sync_channel::<Vec<u8>>(1);
        let (replies, recv) = mpsc::sync_channel(4);
        thread::spawn(move || {
            while let Ok(bytes) = requests.recv() {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || {
            let mut reader = BufReader::new(reader);
            loop {
                let mut bytes = Vec::new();
                if reader
                    .by_ref()
                    .take(8 * 1024 * 1024)
                    .read_until(0, &mut bytes)
                    .is_err()
                    || bytes.pop() != Some(0)
                {
                    break;
                }
                let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                    break;
                };
                if value["id"].is_u64() && replies.send(value).is_err() {
                    break;
                }
            }
        });
        Self {
            send,
            recv,
            sequence: 0,
        }
    }
    fn command(&mut self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        self.sequence += 1;
        let mut message = json!({"id":self.sequence,"method":method,"params":params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(0);
        self.send
            .try_send(bytes)
            .map_err(|_| anyhow::anyhow!("原生连接忙"))?;
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            let reply = self
                .recv
                .recv_timeout(until.saturating_duration_since(Instant::now()))?;
            if reply["id"].as_u64() != Some(self.sequence) {
                continue;
            }
            ensure!(reply["error"].is_null(), "桌面版不支持该原生请求");
            return Ok(reply["result"].clone());
        }
    }
    fn execute(&mut self, request: Value) -> Result<Value> {
        let list = self.command("Target.getTargets", json!({}), None)?;
        let target = list["targetInfos"]
            .as_array()
            .context("未找到原生窗口")?
            .iter()
            .filter(|t| {
                t["type"] == "page"
                    && t["url"]
                        .as_str()
                        .is_some_and(|s| s.split(['?', '#']).next() == Some("app://-/index.html"))
            })
            .find_map(|t| t["targetId"].as_str())
            .context("原生会话窗口尚未就绪")?;
        let attach = self.command(
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
            None,
        )?;
        let session = attach["sessionId"]
            .as_str()
            .context("无法连接原生会话窗口")?;
        let expression = format!(
            "({})({})",
            include_str!("native.js"),
            serde_json::to_string(&request)?
        );
        let reply = self.command(
            "Runtime.evaluate",
            json!({"expression":expression,"awaitPromise":true,"returnByValue":true,"silent":true}),
            Some(session),
        );
        let _ = self.command(
            "Target.detachFromTarget",
            json!({"sessionId":session}),
            None,
        );
        let result = reply?;
        let value = &result["result"]["value"];
        ensure!(
            result["exceptionDetails"].is_null() && value.is_object(),
            "原生会话服务不可用"
        );
        Ok(value.clone())
    }
}

#[derive(Clone)]
pub(super) struct Client {
    pipe: Channel,
    process: Started,
}
impl Client {
    pub fn open(unit: &Unit, root: &Path) -> Result<Self> {
        let pid = unit.profile.last_pid.context("实例未启动")?;
        let process = control::verified_desktop(unit, root, pid)?;
        ensure!(process.birth == unit.birth, "实例进程已变化");
        if !connected(unit) {
            attach(&unit.home(root), process);
        }
        let pipe = LINKS
            .lock()
            .unwrap()
            .get(&(pid, process.birth))
            .cloned()
            .context("请从工作台重启实例以连接原生会话")?;
        Ok(Self { pipe, process })
    }
    pub fn call(&self, request: Value) -> Result<Value> {
        let link = self
            .pipe
            .lock()
            .map_err(|_| anyhow::anyhow!("原生连接中断"))?;
        ensure!(
            process_running(self.process.pid, self.process.birth)?,
            "实例已退出"
        );
        link.execute(request)
    }
    pub fn close(&self, unit: &Unit, root: &Path, account: Option<&Account>) -> Result<()> {
        ensure!(
            control::verified_desktop(unit, root, self.process.pid)? == self.process,
            "窗口归属变化"
        );
        let link = self
            .pipe
            .lock()
            .map_err(|_| anyhow::anyhow!("原生连接中断"))?;
        // Ask the client to quit normally. A dropped reply is not proof of exit.
        if let Ok(reply)=link.execute(json!({"op":"quit","email":account.map(|a|&a.contact.email),"user":account.map(|a|&a.uid),"workspace":account.map(|a|&a.workspace.account_id)})) {
            ensure!(reply["quitting"]==true,"有活动任务或账号已变化，取消退出");
        }
        for _ in 0..100 {
            if !running(unit)? {
                return ensure_closed(&unit.home(root));
            }
            thread::sleep(Duration::from_millis(120));
        }
        bail!("原生窗口未退出，已保留原绑定")
    }
}
