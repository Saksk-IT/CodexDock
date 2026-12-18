//! One private DevTools pipe per explicitly enabled Desktop launch. No TCP
//! listener, endpoint discovery, arbitrary scripts from disk, or CLI failover.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::FromRawHandle},
    sync::{mpsc, Arc, LazyLock, Mutex},
    thread,
};
use uuid::Uuid;
use windows::{
    core::HSTRING,
    Win32::{Storage::FileSystem::*, System::Pipes::*},
};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Name {
    nonce: Uuid,
    owner: u32,
}
impl Name {
    fn path(self, direction: &str) -> String {
        format!(r"\\.\pipe\CodexDock-{}-{}", self.nonce, direction)
    }
    fn server(self, direction: &str, mode: FILE_FLAGS_AND_ATTRIBUTES) -> Result<File> {
        let path = HSTRING::from(self.path(direction));
        unsafe {
            let h = CreateNamedPipeW(
                &path,
                mode | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                65536,
                0,
                None,
            );
            if h.is_invalid() {
                return Err(std::io::Error::last_os_error().into());
            }
            Ok(File::from_raw_handle(h.0))
        }
    }
    fn client(self, direction: &str, read: bool) -> Result<File> {
        let file = OpenOptions::new()
            .read(read)
            .write(!read)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(self.path(direction))?;
        let h = HANDLE(file.as_raw_handle());
        let mut pid = 0;
        unsafe {
            GetNamedPipeServerProcessId(h, &mut pid)?;
        }
        ensure!(pid == self.owner, "本机连接归属不匹配");
        if pid != std::process::id() {
            let id = Pid::from_u32(pid);
            let details = process_details(&[id]);
            let exe = details
                .process(id)
                .and_then(|p| p.exe())
                .context("找不到启动进程")?;
            let this = std::env::current_exe()?;
            // The isolated debug integration test uses Cargo's test executable.
            let test_runner = cfg!(debug_assertions)
                && this.parent().is_some_and(|d| {
                    exe.starts_with(d.join("build/codexdock"))
                        && exe
                            .file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with("codexdock-"))
                });
            ensure!(same_directory(exe, &this) || test_runner, "启动程序不匹配");
        }
        Ok(file)
    }
}

pub(super) fn spawn(mut cmd: Command, name: Option<Name>) -> Result<std::process::Child> {
    let Some(name) = name else {
        return Ok(cmd.spawn()?);
    };
    let input = name.client("in", true)?;
    let output = name.client("out", false)?;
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
    Ok(cmd.spawn()?)
}

pub(super) struct Pipes {
    pub name: Name,
    pub peer: u32,
    input: File,
    output: File,
}
type Channel = Arc<Mutex<Transport>>;
static LINKS: LazyLock<Mutex<HashMap<(u32, u64), Channel>>> = LazyLock::new(Default::default);
impl Pipes {
    pub fn new() -> Result<Self> {
        let owner = std::process::id();
        let name = Name {
            nonce: Uuid::new_v4(),
            owner,
        };
        Ok(Self {
            name,
            peer: owner,
            input: name.server("in", PIPE_ACCESS_OUTBOUND)?,
            output: name.server("out", PIPE_ACCESS_INBOUND)?,
        })
    }
    pub fn attach(self, client: Started) -> Result<()> {
        for file in [&self.input, &self.output] {
            let mut pid = 0;
            unsafe {
                GetNamedPipeClientProcessId(HANDLE(file.as_raw_handle()), &mut pid)?;
            }
            ensure!(pid == self.peer, "桌面管道归属已变化");
        }
        let (send, requests) = mpsc::sync_channel::<Vec<u8>>(1);
        let (replies, recv) = mpsc::sync_channel(4);
        let mut writer = self.input;
        thread::spawn(move || {
            while let Ok(bytes) = requests.recv() {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        let key = (client.pid, client.birth);
        LINKS.lock().unwrap().insert(
            key,
            Arc::new(Mutex::new(Transport {
                send,
                recv,
                sequence: 0,
            })),
        );
        thread::spawn(move || {
            let mut reader = BufReader::new(self.output);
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
            LINKS.lock().unwrap().remove(&key);
        });
        Ok(())
    }
}

pub(crate) fn connected(unit: &Unit) -> bool {
    unit.profile
        .last_pid
        .is_some_and(|pid| LINKS.lock().unwrap().contains_key(&(pid, unit.birth)))
}
struct Transport {
    send: mpsc::SyncSender<Vec<u8>>,
    recv: mpsc::Receiver<Value>,
    sequence: u64,
}
impl Transport {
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
        let pipe = LINKS
            .lock()
            .unwrap()
            .get(&(pid, process.birth))
            .cloned()
            .context("请从工作台重启实例以连接原生会话")?;
        Ok(Self { pipe, process })
    }
    pub fn call(&self, request: Value) -> Result<Value> {
        let mut link = self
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
        let mut link = self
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
