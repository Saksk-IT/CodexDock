//! One WebView2 window per open, on CodexDock's STA. COM callbacks only queue
//! outcomes. The normal login poll closes the view outside of WebView2 callbacks.
mod loader;
mod navigation;
mod profile;
mod window;

use super::{Callback, Entry};
use anyhow::{ensure, Context, Result};
pub(crate) use profile::clear_abandoned;
use profile::Profile;
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::Path,
    rc::Rc,
};
use webview2_com::{
    take_pwstr, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, Microsoft::Web::WebView2::Win32::*,
};
use windows::{
    core::{Interface, PWSTR},
    Win32::{
        Foundation::{BOOL, HWND},
        UI::WindowsAndMessaging::{
            DestroyWindow, GetForegroundWindow, IsIconic, SetForegroundWindow, ShowWindow,
            SW_RESTORE,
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
    controller: OnceCell<ICoreWebView2Controller>,
    closed: Cell<bool>,
    event: RefCell<Option<Event>>,
    profile: Profile,
}

pub(super) struct Browser(Rc<Window>);

impl Browser {
    pub fn open(
        root: &Path,
        entry: Rc<Entry>,
        proxy: Option<crate::proxy::Endpoint>,
    ) -> Result<Self> {
        let profile =
            Profile::new(root).context("无法创建临时浏览器目录，请复制授权链接到外部浏览器。")?;
        let browser = Self(Window::create(profile).context(UNAVAILABLE)?);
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
        loader::start(&browser.0.profile.path, &handler, options.as_ref()).context(UNAVAILABLE)?;
        Ok(browser)
    }

    pub fn poll(&self) -> Option<Event> {
        self.0.event.take()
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
    fn finish(&self, event: Event) {
        self.event.borrow_mut().get_or_insert(event);
    }

    fn create_controller(
        self: &Rc<Self>,
        environment: ICoreWebView2Environment,
        entry: Rc<Entry>,
    ) -> Result<()> {
        unsafe {
            let env = environment.cast::<ICoreWebView2Environment10>()?;
            // Environment variables or machine policies may redirect the UDF.
            // Refuse to navigate unless the runtime actually honored isolation.
            let mut folder = PWSTR::null();
            env.UserDataFolder(&mut folder)?;
            ensure!(
                std::fs::canonicalize(take_pwstr(folder))? == self.profile.path.canonicalize()?
            );
            let options = env.CreateCoreWebView2ControllerOptions()?;
            options.SetIsInPrivateModeEnabled(true)?;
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
            env.CreateCoreWebView2ControllerWithOptions(self.hwnd, &options, &handler)?;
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
            let web = control.CoreWebView2()?;
            let mut pid = 0;
            web.BrowserProcessId(&mut pid)?;
            self.profile.track(pid);
            let profile = web.cast::<ICoreWebView2_13>()?.Profile()?;
            let mut private = BOOL::default();
            profile.IsInPrivateModeEnabled(&mut private)?;
            ensure!(private.as_bool());
            profile
                .cast::<ICoreWebView2Profile3>()?
                .SetPreferredTrackingPreventionLevel(
                    COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
                )?;
            let settings = web.Settings()?.cast::<ICoreWebView2Settings4>()?;
            settings.SetIsPasswordAutosaveEnabled(false)?;
            settings.SetIsGeneralAutofillEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            settings.SetIsWebMessageEnabled(false)?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            control
                .cast::<ICoreWebView2Controller4>()?
                .SetAllowExternalDrop(false)?;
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
