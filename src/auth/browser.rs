//! One WebView2 window per open, on CodexDock's STA. COM callbacks only queue
//! outcomes. The normal login poll closes the view outside of WebView2 callbacks.
use crate::webview;
mod navigation;
mod pilot;
mod window;

pub(super) use pilot::{Outcome, Pilot};

use super::{Callback, Entry, Profile};
use anyhow::{ensure, Context, Result};
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::Path,
    rc::Rc,
};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::*,
};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            DestroyWindow, FlashWindow, GetForegroundWindow, IsIconic, SetForegroundWindow,
            SetWindowTextW, ShowWindow, SW_RESTORE,
        },
    },
};

const UNAVAILABLE: &str = "无法启动独立会话，请检查 WebView2 运行时，或复制授权链接到外部浏览器。";

pub(super) enum Event {
    Closed,
    Redirect(Callback),
    Error(&'static str),
}

struct Window {
    hwnd: HWND,
    number: usize,
    controller: OnceCell<ICoreWebView2Controller>,
    closed: Cell<bool>,
    event: RefCell<Option<Event>>,
    profile: Profile,
    note: Cell<&'static str>,
    /// A background attempt keeps its window hidden until the user opens it.
    hidden: Cell<bool>,
}

pub(super) struct Browser(Rc<Window>);

impl Browser {
    pub fn open(
        root: &Path,
        entry: Rc<Entry>,
        proxy: Option<crate::proxy::Endpoint>,
        number: usize,
        hidden: bool,
    ) -> Result<Self> {
        let profile =
            Profile::new(root).context("无法创建临时浏览器目录，请复制授权链接到外部浏览器。")?;
        let browser = Self(Window::create(profile, number, hidden).context(UNAVAILABLE)?);
        let window = browser.0.clone();
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |result, environment| {
                if window.closed.get() {
                    return Ok(());
                }
                if let (Ok(()), Some(env)) = (result, environment) {
                    if window.create_controller(env, entry).is_ok() {
                        return Ok(());
                    }
                }
                window.finish(Event::Error(UNAVAILABLE));
                Ok(())
            },
        ));
        let options = proxy.map(|endpoint| {
            let options = webview2_com::CoreWebView2EnvironmentOptions::default();
            unsafe { options.set_additional_browser_arguments(endpoint.browser_args().join(" ")) };
            ICoreWebView2EnvironmentOptions::from(options)
        });
        webview::start(&browser.0.profile.path, &handler, options.as_ref()).context(UNAVAILABLE)?;
        Ok(browser)
    }

    pub fn poll(&self) -> Option<Event> {
        self.0.event.take()
    }

    /// Advance automatic filling. The title always starts with the real host.
    pub fn drive(&self, pilot: &mut Pilot) -> Outcome {
        let outcome = pilot.drive(&self.0);
        match outcome {
            Outcome::Same => {}
            Outcome::Changed => self.0.notify(pilot.status, pilot.pause.is_some()),
            Outcome::Refused(reason, _) => self.0.notify(reason.text(), true),
        }
        outcome
    }

    pub fn reveal(&self) {
        if self.0.hidden.replace(false) {
            #[cfg(not(test))]
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                let _ = ShowWindow(self.0.hwnd, SW_SHOWNORMAL);
            }
        }
    }

    pub fn focus(&self) -> Result<()> {
        ensure!(!self.0.closed.get(), "内置浏览器已关闭，请重新打开。");
        unsafe {
            if IsIconic(self.0.hwnd).as_bool() {
                let _ = ShowWindow(self.0.hwnd, SW_RESTORE);
            }
            ensure!(
                SetForegroundWindow(self.0.hwnd).as_bool(),
                "请从任务栏切回内置浏览器。"
            );
        }
        Ok(())
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        if !self.0.closed.get() {
            unsafe {
                let _ = DestroyWindow(self.0.hwnd);
            }
        }
    }
}

impl Window {
    fn notify(&self, note: &'static str, attention: bool) {
        self.note.set(note);
        if let Some(control) = self.controller.get() {
            if let Some(url) = unsafe { control.CoreWebView2() }
                .ok()
                .and_then(|web| navigation::source(&web))
            {
                self.retitle(&url);
            }
        }
        // Do not steal the focus from what the user is typing elsewhere.
        if attention && !self.hidden.get() {
            unsafe {
                let _ = FlashWindow(self.hwnd, true);
            }
        }
    }

    fn retitle(&self, url: &str) {
        let Some(host) = navigation::trusted_host(url) else {
            return;
        };
        let mut title = format!("{host}   ·   账号授权 {:02}", self.number);
        if !self.note.get().is_empty() {
            title += "   ·   ";
            title += self.note.get();
        }
        title += "   |   CodexDock 内置浏览器";
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(title));
        }
    }

    fn finish(&self, event: Event) {
        self.event.borrow_mut().get_or_insert(event);
    }

    fn create_controller(
        self: &Rc<Self>,
        environment: ICoreWebView2Environment,
        entry: Rc<Entry>,
    ) -> Result<()> {
        unsafe {
            let window = self.clone();
            let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |result, controller| {
                    if let Some(control) = controller {
                        if window.closed.get() {
                            let _ = control.Close();
                            return Ok(());
                        }
                        if result.is_ok() && window.configure(control, entry).is_ok() {
                            return Ok(());
                        }
                    }
                    window.finish(Event::Error(UNAVAILABLE));
                    Ok(())
                },
            ));
            webview::create_private(environment, &self.profile, self.hwnd, &handler)?;
        }
        Ok(())
    }

    fn configure(
        self: &Rc<Self>,
        controller: ICoreWebView2Controller,
        entry: Rc<Entry>,
    ) -> Result<()> {
        let control = self.controller.get_or_init(|| controller);
        unsafe {
            let web = webview::configure(control, &self.profile)?;
            self.resize()?;
            if GetForegroundWindow() == self.hwnd {
                let _ = control.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
            navigation::start(self, web, entry)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
