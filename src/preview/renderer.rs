//! One in-memory WebView2 preview per results dialog. The model's document runs
//! inside an opaque-origin frame and never enters the parent page as markup.
use crate::{
    auth::Profile,
    paint::{Canvas, Rect},
    webview,
};
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{w, Interface, HSTRING, PWSTR},
    Win32::{
        Foundation::{BOOL, HWND, RECT},
        System::WinRT::EventRegistrationToken,
    },
};

const SHELL: &str = include_str!("frame.html");

pub(super) struct Renderer(Rc<State>);

struct State {
    profile: Profile,
    controller: OnceCell<ICoreWebView2Controller>,
    failed: Cell<bool>,
    pending: RefCell<Option<String>>,
    expected: RefCell<Option<String>>,
    loading: Cell<Option<Instant>>,
    navigation: Cell<Option<u64>>,
    bounds: Cell<Option<RECT>>,
}

impl Renderer {
    pub fn start(owner: HWND, root: &Path) -> Result<Self> {
        let state = Rc::new(State {
            profile: Profile::new(root)?,
            controller: OnceCell::new(),
            failed: Cell::new(false),
            pending: RefCell::default(),
            expected: RefCell::default(),
            loading: Cell::default(),
            navigation: Cell::default(),
            bounds: Cell::default(),
        });
        let weak = Rc::downgrade(&state);
        let handler =
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
                let Some(state) = weak.upgrade() else {
                    return Ok(());
                };
                if let (Ok(()), Some(env)) = (result, env) {
                    let weak = Rc::downgrade(&state);
                    let created = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                        move |result, controller| {
                            let Some(state) = weak.upgrade() else {
                                if let Some(control) = controller {
                                    unsafe {
                                        let _ = control.Close();
                                    }
                                }
                                return Ok(());
                            };
                            if let (Ok(()), Some(control)) = (result, controller) {
                                if state.configure(control).is_ok() {
                                    return Ok(());
                                }
                            }
                            state.failed.set(true);
                            Ok(())
                        },
                    ));
                    if webview::create_private(env, &state.profile, owner, &created).is_ok() {
                        return Ok(());
                    }
                }
                state.failed.set(true);
                Ok(())
            }));
        webview::start(&state.profile.path, &handler, None)?;
        Ok(Self(state))
    }

    pub fn load(&self, html: &str) -> Result<()> {
        // A rapid A → B → A switch can leave two identical documents in flight.
        // Give each host navigation a distinct URL even when replies are identical.
        let mut shell = SHELL.replace("$DOCUMENT", &STANDARD.encode(html));
        shell.push_str(&format!("<!--{}-->", crate::model::new_id()));
        self.0.loading.set(Some(Instant::now()));
        self.0.navigation.set(None);
        self.0.layout()?;
        self.0.pending.replace(Some(shell));
        self.0.navigate()
    }

    pub fn place(&self, rect: Option<Rect>, c: &Canvas) {
        let bounds = rect.map(|Rect(x, y, w, h)| RECT {
            left: ((c.left + x) * c.scale).round() as i32,
            top: (y * c.scale).round() as i32,
            right: ((c.left + x + w) * c.scale).round() as i32,
            bottom: ((y + h) * c.scale).round() as i32,
        });
        if self.0.bounds.replace(bounds) != bounds && self.0.layout().is_err() {
            self.0.failed.set(true);
        }
    }

    #[cfg(test)]
    pub(super) fn presented(&self) -> bool {
        self.0.controller.get().is_some()
            && self.0.loading.get().is_none()
            && self.0.bounds.get().is_some()
            && !self.failed()
    }

    pub fn failed(&self) -> bool {
        self.0.failed.get()
            || self
                .0
                .loading
                .get()
                .is_some_and(|t| t.elapsed() > Duration::from_secs(20))
    }
}

impl State {
    fn layout(&self) -> Result<()> {
        if let Some(control) = self.controller.get() {
            unsafe {
                if let Some(bounds) = self.bounds.get() {
                    control.SetBounds(bounds)?;
                }
                control
                    .SetIsVisible(self.bounds.get().is_some() && self.loading.get().is_none())?;
            }
        }
        Ok(())
    }

    fn navigate(&self) -> Result<()> {
        if let Some(control) = self.controller.get() {
            if let Some(page) = self.pending.take() {
                // NavigateToString may announce a data URL instead of about:blank.
                // Only admit the exact document just requested by this host.
                self.expected.replace(Some(format!(
                    "data:text/html;charset=utf-8;base64,{}",
                    STANDARD.encode(&page)
                )));
                unsafe {
                    control
                        .CoreWebView2()?
                        .NavigateToString(&HSTRING::from(page))?;
                }
            }
        }
        Ok(())
    }

    fn configure(self: &Rc<Self>, control: ICoreWebView2Controller) -> Result<()> {
        let control = self.controller.get_or_init(|| control);
        let web = webview::configure(control, &self.profile)?;
        unsafe {
            control.SetIsVisible(false)?;
            let mut token = EventRegistrationToken::default();
            let env = web.cast::<ICoreWebView2_2>()?.Environment()?;
            web.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let blocked = env.CreateWebResourceResponse(
                            None,
                            403,
                            w!("Forbidden"),
                            w!("Cache-Control: no-store"),
                        )?;
                        args.SetResponse(&blocked)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.cast::<ICoreWebView2_22>()?
                .AddWebResourceRequestedFilterWithRequestSourceKinds(
                    w!("*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )?;
            let weak = Rc::downgrade(self);
            web.add_NavigationStarting(
                &allow_only(move |uri, id| {
                    weak.upgrade().is_some_and(|state| {
                        let mut expected = state.expected.borrow_mut();
                        let ok = expected
                            .as_deref()
                            .is_some_and(|page| uri == "about:blank" || uri == page);
                        if ok {
                            *expected = None;
                            state.navigation.set(Some(id));
                        }
                        ok
                    })
                }),
                &mut token,
            )?;
            web.add_FrameNavigationStarting(
                &allow_only(|uri, _| uri == "about:srcdoc"),
                &mut token,
            )?;
            // Hide the previous account's page until this particular navigation finishes.
            let weak = Rc::downgrade(self);
            web.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    if let (Some(state), Some(args)) = (weak.upgrade(), args) {
                        let mut id = 0;
                        args.NavigationId(&mut id)?;
                        if state.navigation.get() == Some(id) {
                            let mut success = BOOL::default();
                            args.IsSuccess(&mut success)?;
                            state.loading.set(None);
                            if !success.as_bool() || state.layout().is_err() {
                                state.failed.set(true);
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetHandled(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.cast::<ICoreWebView2_18>()?
                .add_LaunchingExternalUriScheme(
                    &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            args.SetCancel(true)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            let weak = Rc::downgrade(self);
            web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                    if let Some(state) = weak.upgrade() {
                        state.failed.set(true);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        self.navigate()?;
        self.layout()
    }
}

fn allow_only(
    allowed: impl Fn(&str, u64) -> bool + 'static,
) -> ICoreWebView2NavigationStartingEventHandler {
    NavigationStartingEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            unsafe {
                args.SetCancel(true)?;
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                let mut id = 0;
                args.NavigationId(&mut id)?;
                if allowed(&uri, id) {
                    args.SetCancel(false)?;
                }
            }
        }
        Ok(())
    }))
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(control) = self.controller.get() {
            unsafe {
                let _ = control.Close();
            }
        }
    }
}

#[cfg(test)]
mod tests;
