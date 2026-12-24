//! One isolated authorization attempt per account. External redirects share
//! only the loopback listener and are matched to an attempt by OAuth state.
mod browser;
mod callback;
mod credentials;
mod dialog;
mod loopback;
mod oauth;
mod profile;
use crate::{
    forms::Form,
    model::{now, Account},
    proxy::Endpoint,
};
use anyhow::{bail, ensure, Context, Result};
use browser::{Browser, Outcome, Pilot};
use callback::Callback;
pub use callback::Entry;
pub(crate) use codexdock_core::autologin::Pause;
pub(crate) use credentials::copy;
pub(crate) use credentials::Credentials;
pub use loopback::Callbacks;
#[cfg(test)]
pub(crate) use oauth::verify_cli_link;
pub(crate) use profile::{clear_abandoned, Profile};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc as async_channel, oneshot};
use windows::Win32::Foundation::HWND;

pub const TIMEOUT: Duration = Duration::from_secs(240);
pub enum Progress {
    Ready(Entry, Option<Endpoint>),
    Checking,
}

pub struct Worker {
    pub dialog: Dialog,
    pub cancelled: oneshot::Receiver<()>,
}
pub struct Dialog {
    pub progress: mpsc::Sender<Progress>,
    pub callback: async_channel::Receiver<Callback>,
    callbacks: Callbacks,
}

pub struct Login {
    pub id: String,
    pub number: usize,
    email: String,
    auto_open: bool,
    background: bool,
    refused: bool,
    root: PathBuf,
    browser: Option<Browser>,
    pilot: Option<Pilot>,
    proxy: Option<Endpoint>,
    worker: Option<Worker>,
    events: mpsc::Receiver<Progress>,
    callback: async_channel::Sender<Callback>,
    cancel: Option<oneshot::Sender<()>>,
    private: Credentials,
    private_error: bool,
    entry: Option<Rc<Entry>>,
    deadline: Option<Instant>,
    submitting: bool,
    checking: bool,
    pub failure: String,
    /// Never open the real site while callbacks use the offline exchange.
    #[cfg(test)]
    offline: bool,
    #[cfg(test)]
    simulated: Option<&'static str>,
    hint: Option<(&'static str, i64)>,
}

impl Login {
    pub fn new(
        account: &Account,
        auto_open: bool,
        root: &Path,
        number: usize,
        callbacks: Callbacks,
    ) -> Self {
        #[cfg(test)]
        let offline = callbacks.mock_exchange.is_some();
        let (progress, events) = mpsc::channel();
        let (callback, input) = async_channel::channel(1);
        let (cancel, cancelled) = oneshot::channel();
        Self {
            id: account.id.clone(),
            number,
            email: account.contact.email.clone(),
            auto_open,
            background: false,
            refused: false,
            root: root.to_owned(),
            browser: None,
            pilot: None,
            proxy: None,
            worker: Some(Worker {
                dialog: Dialog {
                    progress,
                    callback: input,
                    callbacks,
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
            #[cfg(test)]
            offline,
            #[cfg(test)]
            simulated: None,
            hint: None,
        }
    }
    pub fn show(&mut self, account: &Account) -> Result<()> {
        ensure!(self.id == account.id, "授权窗口与账号不匹配");
        let fields = Credentials::load(account);
        self.private_error = fields.is_err();
        self.private = fields.unwrap_or_default();
        Ok(())
    }
    /// Fill the login page with this account's own stored credentials. They are
    /// kept apart from the panel, which clears its copy when it is hidden.
    pub fn automate(&mut self, account: &Account) -> Result<()> {
        ensure!(self.id == account.id, "授权窗口与账号不匹配");
        ensure!(!self.submitting && !self.checking, "回调已提交");
        self.pilot = Some(Pilot::new(&self.email, Credentials::load(account)?)?);
        self.hint = None;
        if self.browser.is_none() {
            if self.entry.is_some() {
                self.open()?;
            } else {
                self.auto_open = true;
            }
        }
        Ok(())
    }
    /// Run without a panel or a visible browser window.
    pub fn automate_hidden(&mut self, account: &Account) -> Result<()> {
        self.background = true;
        self.automate(account)
    }
    pub fn background(&self) -> bool {
        self.background
    }
    /// The user opened a background attempt and continues it in its window.
    pub fn reveal(&mut self) {
        self.background = false;
        if let Some(browser) = &self.browser {
            browser.reveal();
        }
    }
    pub fn pause(&self) -> Option<Pause> {
        self.pilot.as_ref()?.pause
    }
    /// The pause in words, with the page's own notice where that helps.
    pub fn reason(&self) -> Option<String> {
        self.pilot.as_ref()?.reason()
    }
    /// The login page rejected a stored credential.
    pub fn refused(&self) -> bool {
        self.refused
    }
    pub fn can_automate(&self) -> bool {
        self.pilot.is_none()
            && !self.email.is_empty()
            && self.private.password().is_some()
            && self.private.code(now()).is_some()
    }
    pub fn hide(&mut self) {
        self.private = Credentials::default();
        self.hint = None;
    }
    pub fn take_worker(&mut self) -> Option<Worker> {
        self.worker.take()
    }
    pub fn label(&self) -> Option<String> {
        if !self.failure.is_empty() {
            return None;
        }
        let status = if self.worker.is_some() {
            "排队中"
        } else if self.checking || self.submitting {
            "核对中"
        } else {
            "进行中"
        };
        let title = if self.background {
            "后台授权"
        } else {
            "授权"
        };
        Some(format!("{title} {:02} · {status}", self.number))
    }
    pub fn cancel(&mut self) {
        self.browser = None;
        self.pilot = None;
        if let Some(signal) = self.cancel.take() {
            let _ = signal.send(());
        }
    }
    #[cfg(test)]
    pub fn test_callback(&self, code: &str) -> Option<String> {
        let entry = self.entry.as_ref()?;
        let fields = form_urlencoded::parse(entry.url.split_once('?')?.1.as_bytes())
            .collect::<std::collections::HashMap<_, _>>();
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("state", &fields["state"])
            .append_pair("code", code)
            .finish();
        Some(format!("{}?{query}", fields["redirect_uri"]))
    }
    #[cfg(test)]
    pub fn simulate_pause(&mut self, pause: Pause) {
        self.pilot.as_mut().unwrap().pause = Some(pause);
    }
    #[cfg(test)]
    pub fn simulate_refusal(&mut self) {
        self.simulated = Some("登录页未接受密码");
    }
    #[cfg(test)]
    pub fn simulate_denial(&self) {
        let entry = self.entry.as_ref().unwrap();
        let url = self
            .test_callback("deny")
            .unwrap()
            .replace("&code=deny", "&error=access_denied");
        let cb = entry.callback(&url).unwrap();
        assert!(self.callback.try_send(cb).is_ok());
    }
    pub fn failed(&mut self, message: String) {
        self.browser = None;
        self.pilot = None;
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
                Progress::Ready(entry, proxy) => {
                    self.proxy = proxy;
                    self.entry = Some(Rc::new(entry));
                    self.deadline = Some(Instant::now() + TIMEOUT);
                    if self.auto_open {
                        self.open()?;
                    }
                }
                Progress::Checking => {
                    self.browser = None;
                    self.pilot = None;
                    self.entry = None;
                    self.deadline = None;
                    self.checking = true;
                }
            }
        }
        if let Some(event) = self.browser.as_ref().and_then(Browser::poll) {
            self.browser = None;
            self.hint = None;
            changed = true;
            match event {
                browser::Event::Closed => {}
                browser::Event::Redirect(callback) => self.submit(callback)?,
                browser::Event::Error(message) => bail!(message),
            }
        }
        #[cfg(test)]
        if let Some(message) = self.simulated.take() {
            self.pilot = None;
            self.refused = true;
            bail!(message);
        }
        if let (Some(browser), Some(pilot)) = (&self.browser, &mut self.pilot) {
            match browser.drive(pilot) {
                Outcome::Same => {}
                Outcome::Changed => changed = true,
                Outcome::Refused(reason, notice) => {
                    // Forget the credentials. The page stays open for the user.
                    self.pilot = None;
                    self.refused = true;
                    match (self.background, notice.is_empty()) {
                        (true, true) => bail!(reason.reason()),
                        (true, false) => bail!("{}：{notice}", reason.reason()),
                        (false, true) => bail!(reason.text()),
                        (false, false) => bail!("{}页面提示：{notice}", reason.text()),
                    }
                }
            }
        }
        Ok(changed)
    }
    fn open(&mut self) -> Result<()> {
        ensure!(!self.submitting, "回调已提交");
        let entry = self.entry.as_ref().context("授权链接还未生成")?;
        #[cfg(test)]
        if self.offline {
            return Ok(());
        }
        self.browser = None;
        if let Some(pilot) = &mut self.pilot {
            pilot.restart();
        }
        self.browser = Some(Browser::open(
            &self.root,
            entry.clone(),
            self.proxy,
            self.number,
            self.background,
        )?);
        Ok(())
    }
    fn submit(&mut self, callback: Callback) -> Result<()> {
        ensure!(!self.submitting, "回调已提交");
        self.callback
            .try_send(callback)
            .map_err(|_| anyhow::anyhow!("授权已结束，请重新授权"))?;
        self.submitting = true;
        self.browser = None;
        self.pilot = None;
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
                "正在打开内置浏览器，本次使用独立会话。"
            }
            "focusAuth" => {
                return self
                    .browser
                    .as_ref()
                    .context("请重新打开内置浏览器。")?
                    .focus();
            }
            "pasteCallback" => {
                form.paste();
                return Ok(());
            }
            "submit" => {
                let entry = self.entry.as_ref().context("请先获取授权链接")?;
                let input = zeroize::Zeroizing::new(form.values()?);
                let cb = entry.callback(&input[0])?;
                self.submit(cb)?;
                form.clear_input();
                "已提交回调链接"
            }
            _ => return Ok(()),
        };
        self.hint = Some((hint, now() + 3));
        Ok(())
    }
}
