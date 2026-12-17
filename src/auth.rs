//! One local OAuth listener. Only the active dialog can send to this attempt.
mod callback;
mod credentials;
mod dialog;
use crate::{
    forms::Form,
    model::{now, Account},
};
use anyhow::{ensure, Context, Result};
use callback::Callback;
pub use callback::Entry;
use credentials::{copy, Credentials};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc as async_channel, oneshot};
use windows::Win32::Foundation::HWND;

pub const TIMEOUT: Duration = Duration::from_secs(240);
pub enum Progress {
    Ready(Entry),
    Checking,
}

pub struct Worker {
    pub dialog: Dialog,
    pub cancelled: oneshot::Receiver<()>,
}
pub struct Dialog {
    pub progress: mpsc::Sender<Progress>,
    pub callback: async_channel::Receiver<Callback>,
}

pub struct Login {
    pub id: String,
    email: String,
    auto_open: bool,
    worker: Option<Worker>,
    events: mpsc::Receiver<Progress>,
    callback: async_channel::Sender<Callback>,
    cancel: Option<oneshot::Sender<()>>,
    private: Credentials,
    private_error: bool,
    entry: Option<Entry>,
    deadline: Option<Instant>,
    submitting: bool,
    checking: bool,
    pub failure: String,
    hint: Option<(&'static str, i64)>,
}

impl Login {
    pub fn new(account: &Account, auto_open: bool) -> Self {
        let (progress, events) = mpsc::channel();
        let (callback, input) = async_channel::channel(1);
        let (cancel, cancelled) = oneshot::channel();
        Self {
            id: account.id.clone(),
            email: account.contact.email.clone(),
            auto_open,
            worker: Some(Worker {
                dialog: Dialog {
                    progress,
                    callback: input,
                },
                cancelled,
            }),
            events,
            callback,
            cancel: Some(cancel),
            private: Credentials::default(),
            private_error: false,
            entry: None,
            deadline: None,
            submitting: false,
            checking: false,
            failure: String::new(),
            hint: None,
        }
    }
    pub fn show(&mut self, account: &Account) -> Result<()> {
        ensure!(self.id == account.id, "请先完成或取消当前账号的授权");
        let fields = Credentials::load(account);
        self.private_error = fields.is_err();
        self.private = fields.unwrap_or_default();
        Ok(())
    }
    pub fn hide(&mut self) {
        self.private = Credentials::default();
        self.hint = None;
    }
    pub fn take_worker(&mut self) -> Option<Worker> {
        self.worker.take()
    }
    pub fn cancel(&mut self) {
        if let Some(signal) = self.cancel.take() {
            let _ = signal.send(());
        }
    }
    #[cfg(test)]
    pub fn simulate_denial(&self) {
        let entry = self.entry.as_ref().unwrap();
        let fields = form_urlencoded::parse(entry.url.split_once('?').unwrap().1.as_bytes())
            .collect::<std::collections::HashMap<_, _>>();
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("state", &fields["state"])
            .append_pair("error", "access_denied")
            .finish();
        let cb = entry
            .callback(&format!("{}?{query}", fields["redirect_uri"]))
            .unwrap();
        assert!(self.callback.try_send(cb).is_ok());
    }
    pub fn failed(&mut self, message: String) {
        self.entry = None;
        self.deadline = None;
        self.hint = None;
        self.failure = message;
    }
    pub fn poll(&mut self) -> Result<bool> {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            changed = true;
            match event {
                Progress::Ready(entry) => {
                    self.entry = Some(entry);
                    self.deadline = Some(Instant::now() + TIMEOUT);
                    if self.auto_open {
                        self.open()?;
                    }
                }
                Progress::Checking => {
                    self.entry = None;
                    self.deadline = None;
                    self.checking = true;
                }
            }
        }
        Ok(changed)
    }
    fn open(&self) -> Result<()> {
        let url = &self.entry.as_ref().context("授权链接还未生成")?.url;
        let edge = [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        ]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .context("未找到 Edge，请复制授权链接到浏览器打开")?;
        std::process::Command::new(edge)
            .args(["--inprivate", "--new-window", url.as_str()])
            .spawn()
            .context("无法打开 Edge，请复制授权链接到浏览器打开")?;
        Ok(())
    }
    pub fn action(&mut self, key: &str, owner: HWND, form: &mut Form) -> Result<()> {
        self.handle(key, form, |text| copy(owner, text))
    }
    pub(crate) fn handle(
        &mut self,
        key: &str,
        form: &mut Form,
        copy_to: impl FnOnce(&str) -> Result<()>,
    ) -> Result<()> {
        form.error.clear();
        self.hint = None;
        let hint = match key {
            "copyEmail" => {
                copy_to(&self.email)?;
                "已复制账号"
            }
            "copyPassword" => {
                copy_to(self.private.password().context("未导入密码")?)?;
                "已复制密码"
            }
            "copyCode" => {
                let value = self
                    .private
                    .code(now())
                    .context(self.private.missing_code())?;
                copy_to(&value)?;
                "已复制当前验证码"
            }
            "copyUrl" => {
                copy_to(&self.entry.as_ref().context("请等待授权链接生成")?.url)?;
                "已复制授权链接"
            }
            "openAuth" => {
                self.open()?;
                "已请求打开 Edge 无痕窗口"
            }
            "pasteCallback" => {
                form.paste();
                return Ok(());
            }
            "submit" => {
                ensure!(!self.submitting, "回调已提交");
                let entry = self.entry.as_ref().context("请先获取授权链接")?;
                let input = zeroize::Zeroizing::new(form.values()?);
                let cb = entry.callback(&input[0])?;
                self.callback
                    .try_send(cb)
                    .map_err(|_| anyhow::anyhow!("授权已结束，请重新授权"))?;
                self.submitting = true;
                form.clear_input();
                "已提交回调链接"
            }
            _ => return Ok(()),
        };
        self.hint = Some((hint, now() + 3));
        Ok(())
    }
}
