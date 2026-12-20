//! The workspace owns the write end of the pipe. Even an unexpected GUI
//! exit closes it and reaps the verified process. No YAML or logs on disk.
use super::storage::{check_file, private_dir};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

const BINARY: &str = "f3e8ae41397c08cbf900ce1f7c8a168285d29954e9bca5d84d69a2b2561adfe9";

struct Worker(Option<Child>, PathBuf);
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.1);
    }
}

fn listening(pid: u32, port: u16) -> bool {
    Command::new("/usr/sbin/lsof")
        .args([
            "-nP",
            "-a",
            "-t",
            "-p",
            &pid.to_string(),
            &format!("-iTCP:{port}"),
            "-sTCP:LISTEN",
        ])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|out| {
            out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == pid.to_string()
        })
}

pub(super) fn serve(user: &Path, mut request: Value) -> Result<()> {
    let dir = user.join("Library/Application Support/CodexDock/proxy-engine");
    private_dir(&dir)?;
    let exe = dir.join("mihomo");
    check_file(&exe)?;
    ensure!(
        fs::metadata(&exe).ok().is_some_and(|m| m.len() == 56810034),
        "请先安装指定版本的 Apple Silicon 内核"
    );
    let digest = Sha256::digest(fs::read(&exe)?);
    ensure!(format!("{digest:x}") == BINARY, "内核校验失败，已停止启动");
    let node = crate::nodes::Node::parse(request["value"].take())?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let settings = serde_json::to_vec(&crate::nodes::config(node.value, port))?;
    let directory = dir.join(Uuid::new_v4().to_string());
    private_dir(&directory)?;
    let mut worker = Worker(None, directory);
    drop(listener);
    let child = Command::new(exe)
        .env_clear()
        .env("HOME", &worker.1)
        .args(["-f", "-", "-d"])
        .arg(&worker.1)
        .current_dir(&worker.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("无法启动内核，请核对安装和系统许可")?;
    worker.0 = Some(child);
    let child = worker.0.as_mut().unwrap();
    child
        .stdin
        .take()
        .context("无法连接内核")?
        .write_all(&settings)?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut b = [0u8; 1];
        let _ = io::stdin().read(&mut b);
        let _ = tx.send(());
    });
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        ensure!(
            child.try_wait()?.is_none(),
            "内核拒绝了节点，请检查节点配置"
        );
        ensure!(Instant::now() < until, "代理内核启动超时");
        if rx.recv_timeout(Duration::from_millis(120)).is_ok() {
            return Ok(());
        }
        if listening(child.id(), port) {
            break;
        }
    }
    println!("{port}");
    io::stdout().flush()?;
    loop {
        if rx.recv_timeout(Duration::from_millis(300)).is_ok() {
            return Ok(());
        }
        ensure!(child.try_wait()?.is_none(), "代理内核意外退出");
    }
}
