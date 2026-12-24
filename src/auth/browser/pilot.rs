//! Types locally stored credentials into the official login page. The decisions
//! are in codexdock-core. Scripts run in the main frame of this attempt's own
//! WebView2, so two accounts never share a page, a form or a secret.
use super::{navigation::source, Window};
use crate::{auth::Credentials, model::now};
use anyhow::{ensure, Context, Result};
use codexdock_core::autologin::{self, Flow, Page, Pause, Refused, Step};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use webview2_com::{ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2};
use windows::core::PCWSTR;
use zeroize::Zeroizing;

const FILLING: &str = "正在自动填写，请勿操作登录页。";
const REPLY: Duration = Duration::from_secs(3);

type Slot = Rc<Cell<Option<String>>>;
enum Request {
    Probe,
    Act(Step),
}

pub(in crate::auth) struct Pilot {
    email: Zeroizing<String>,
    secrets: Credentials,
    origin: &'static str,
    flow: Flow,
    begun: Instant,
    pending: Option<(Request, Slot, Instant)>,
    pub status: &'static str,
    /// The page is waiting for the user.
    pub pause: Option<Pause>,
    /// What the current page says. For display only, never for a log.
    notice: String,
}

pub(in crate::auth) enum Outcome {
    Same,
    Changed,
    Refused(Refused, String),
}

impl Pilot {
    pub fn new(email: &str, secrets: Credentials) -> Result<Self> {
        ensure!(!email.is_empty(), "缺少登录邮箱");
        secrets.password().context("未导入密码")?;
        secrets.code(now()).context(secrets.missing_code())?;
        Ok(Self {
            email: Zeroizing::new(email.into()),
            secrets,
            origin: autologin::ORIGIN,
            flow: Flow::default(),
            begun: Instant::now(),
            pending: None,
            status: FILLING,
            pause: None,
            notice: String::new(),
        })
    }

    #[cfg(test)]
    pub fn use_fixture(&mut self) {
        self.origin = "https://login.test";
    }

    /// Start over in a new window, which has none of the previous progress.
    pub fn restart(&mut self) {
        self.flow = Flow::default();
        self.begun = Instant::now();
        self.pending = None;
        self.status = FILLING;
        self.pause = None;
        self.notice.clear();
    }

    /// Why the page waits. Quotes it when the kind of page says too little.
    pub fn reason(&self) -> Option<String> {
        let pause = self.pause?;
        let mut text = pause.reason().to_owned();
        if pause.vague() && !self.notice.is_empty() {
            text += "：";
            text += &self.notice;
        }
        Some(text)
    }

    pub(super) fn drive(&mut self, window: &Window) -> Outcome {
        let Some(web) = window
            .controller
            .get()
            .filter(|_| !window.closed.get())
            .and_then(|control| unsafe { control.CoreWebView2().ok() })
        else {
            return Outcome::Same;
        };
        let mut page = None;
        if let Some((request, slot, sent)) = self.pending.take() {
            match (slot.take(), request) {
                (None, request) => {
                    // A page that closes mid-script may never answer.
                    if sent.elapsed() < REPLY {
                        self.pending = Some((request, slot, sent));
                        return Outcome::Same;
                    }
                }
                (Some(reply), Request::Probe) => page = serde_json::from_str(&reply).ok(),
                (Some(reply), Request::Act(step)) => {
                    // Null means that the page navigated during the script. A
                    // click may already have landed, so only retry on false.
                    if reply == "false" {
                        self.flow.missed(step);
                    }
                }
            }
        }
        let trusted = source(&web).is_some_and(|url| {
            url.strip_prefix(self.origin)
                .is_some_and(|rest| rest.starts_with('/'))
        });
        if !trusted {
            // Only a committed third-party login page needs the user.
            self.notice.clear();
            return if source(&web)
                .is_some_and(|url| super::navigation::trusted_host(&url).is_some())
            {
                self.show(Pause::External.text(), Some(Pause::External))
            } else {
                Outcome::Same
            };
        }
        let Some(page): Option<Page> = page else {
            self.run(&web, Request::Probe, &autologin::probe(self.origin));
            return Outcome::Same;
        };
        let time = now();
        let life = Duration::from_secs(30 - time.rem_euclid(30) as u64);
        self.notice = page.notice();
        let step = self.flow.next(&page, self.begun.elapsed(), life);
        match step {
            Step::Wait => {
                self.run(&web, Request::Probe, &autologin::probe(self.origin));
                Outcome::Same
            }
            Step::AwaitCode => {
                self.run(&web, Request::Probe, &autologin::probe(self.origin));
                self.show("验证码即将更新，稍后自动填写。", None)
            }
            Step::Pause(reason) => {
                self.run(&web, Request::Probe, &autologin::probe(self.origin));
                self.show(reason.text(), Some(reason))
            }
            Step::Stop(reason) => {
                let alert = !page.text.trim().is_empty();
                Outcome::Refused(reason, if alert { page.notice() } else { String::new() })
            }
            Step::Fill(field) => {
                let code;
                let value = match field {
                    autologin::Field::Email => Some(self.email.as_str()),
                    autologin::Field::Password => self.secrets.password(),
                    autologin::Field::Code => {
                        code = self.secrets.code(time);
                        code.as_ref().map(|code| code.as_str())
                    }
                    autologin::Field::Consent => None,
                };
                let script =
                    autologin::fill(self.origin, &page.path, field, value.unwrap_or_default());
                self.run(&web, Request::Act(step), &script);
                self.show(FILLING, None)
            }
            Step::Submit(field) => {
                let script = autologin::submit(self.origin, &page.path, field);
                self.run(&web, Request::Act(step), &script);
                self.show(FILLING, None)
            }
        }
    }

    fn show(&mut self, status: &'static str, pause: Option<Pause>) -> Outcome {
        if self.status == status && self.pause == pause {
            return Outcome::Same;
        }
        self.status = status;
        self.pause = pause;
        Outcome::Changed
    }

    fn run(&mut self, web: &ICoreWebView2, request: Request, script: &str) {
        let slot = Slot::default();
        let reply = slot.clone();
        // The script may hold a password. Clear our own wide copy after the
        // call. WebView2 keeps its copy only as long as the page needs it.
        let wide = Zeroizing::new(script.encode_utf16().chain([0]).collect::<Vec<_>>());
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            reply.set(Some(if result.is_ok() { json } else { "null".into() }));
            Ok(())
        }));
        if unsafe { web.ExecuteScript(PCWSTR(wide.as_ptr()), &handler) }.is_ok() {
            self.pending = Some((request, slot, Instant::now()));
        }
    }
}
