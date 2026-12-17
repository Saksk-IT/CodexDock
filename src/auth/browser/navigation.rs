use super::{Entry, Event, Window};
use std::rc::Rc;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{w, Interface, Result, HSTRING, PWSTR},
    Win32::{
        Foundation::BOOL,
        System::WinRT::EventRegistrationToken,
        UI::{Shell::SHCreateMemStream, WindowsAndMessaging::SetWindowTextW},
    },
};
use zeroize::Zeroizing;

const EXTERNAL: &str = "该登录方式需要外部浏览器，请复制授权链接后打开。";
const FAILED: &str = "内置浏览器加载失败，请重新打开或复制授权链接到外部浏览器。";

// WebView2 provides a normalized URI. Match the whole authority, never a
// hostname substring, a redirect parameter or a page-provided title.
pub(super) fn trusted_host(url: &str) -> Option<&str> {
    let (host, _) = url.strip_prefix("https://")?.split_once('/')?;
    match host {
        "auth.openai.com"
        | "auth0.openai.com"
        | "chatgpt.com"
        | "accounts.google.com"
        | "login.microsoftonline.com"
        | "login.live.com"
        | "appleid.apple.com"
        | "account.apple.com"
        | "idmsa.apple.com" => Some(host),
        #[cfg(test)]
        "login.test" | "redirect.test" => Some(host),
        _ => None,
    }
}

pub(super) unsafe fn start(
    window: &Rc<Window>,
    web: ICoreWebView2,
    entry: Rc<Entry>,
) -> Result<()> {
    let mut token = EventRegistrationToken::default();
    // Cancelling a navigation alone can race an outgoing GET. Serve every
    // plain HTTP request locally. Only commit a callback from the main view.
    let env = web.cast::<ICoreWebView2_2>()?.Environment()?;
    web.add_WebResourceRequested(
        &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                // Explicitly supply an empty icon. A default favicon request
                // could otherwise reach the listener as the view shuts down.
                let page = SHCreateMemStream(Some(br#"<!doctype html><link rel="icon" href="data:,">"#));
                let blocked = env.CreateWebResourceResponse(
                    page.as_ref(), 200, w!("OK"),
                    w!("Content-Type: text/html\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; img-src data:"),
                )?;
                args.SetResponse(&blocked)?;
            }
            Ok(())
        })),
        &mut token,
    )?;
    web.cast::<ICoreWebView2_22>()?
        .AddWebResourceRequestedFilterWithRequestSourceKinds(
            w!("http://*/*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        )?;
    let weak = Rc::downgrade(window);
    let login = entry.clone();
    web.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            args.SetCancel(true)?;
            let Some(window) = weak.upgrade().filter(|w| !w.closed.get()) else {
                return Ok(());
            };
            let mut value = PWSTR::null();
            args.Uri(&mut value)?;
            let url = Zeroizing::new(take_pwstr(value));
            if trusted_host(&url).is_some() || login.is_destination(&url) {
                args.SetCancel(false)?;
            } else {
                window.finish(Event::Error(EXTERNAL));
            }
            Ok(())
        })),
        &mut token,
    )?;

    // Embedded challenges can use HTTPS, but only a top-level redirect can
    // complete OAuth. Keep subframes off the HTTP loopback listener.
    web.add_FrameNavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                args.SetCancel(true)?;
                let mut value = PWSTR::null();
                args.Uri(&mut value)?;
                let url = Zeroizing::new(take_pwstr(value));
                if url.starts_with("https://")
                    || matches!(url.as_str(), "about:blank" | "about:srcdoc")
                {
                    args.SetCancel(false)?;
                }
            }
            Ok(())
        })),
        &mut token,
    )?;

    let weak = Rc::downgrade(window);
    let login = entry.clone();
    web.add_SourceChanged(
        &SourceChangedEventHandler::create(Box::new(move |web, _| {
            if let (Some(window), Some(web)) = (weak.upgrade().filter(|w| !w.closed.get()), web) {
                let mut value = PWSTR::null();
                web.Source(&mut value)?;
                let url = Zeroizing::new(take_pwstr(value));
                if let Some(host) = trusted_host(&url) {
                    let title = format!(
                        "{host}   ·   账号授权 {:02}   |   CodexDock 内置浏览器",
                        window.number
                    );
                    SetWindowTextW(window.hwnd, &HSTRING::from(title))?;
                } else if login.is_destination(&url) {
                    window.finish(match login.callback(&url) {
                        Ok(callback) => Event::Redirect(callback),
                        Err(_) => Event::Error("回调与本次授权不匹配，请重新打开内置浏览器。"),
                    });
                }
            }
            Ok(())
        })),
        &mut token,
    )?;

    let weak = Rc::downgrade(window);
    web.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
            if let (Some(window), Some(args)) = (weak.upgrade(), args) {
                let mut ok = BOOL::default();
                args.IsSuccess(&mut ok)?;
                if !ok.as_bool() {
                    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                    args.WebErrorStatus(&mut status)?;
                    if status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                        window.finish(Event::Error(FAILED));
                    }
                }
            }
            Ok(())
        })),
        &mut token,
    )?;

    let weak = Rc::downgrade(window);
    web.add_ProcessFailed(
        &ProcessFailedEventHandler::create(Box::new(move |_, args| {
            if let (Some(window), Some(args)) = (weak.upgrade(), args) {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                args.ProcessFailedKind(&mut kind)?;
                if matches!(
                    kind,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                        | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                ) {
                    window.finish(Event::Error(FAILED));
                }
            }
            Ok(())
        })),
        &mut token,
    )?;

    let weak = Rc::downgrade(window);
    web.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                args.SetHandled(true)?;
            }
            if let Some(window) = weak.upgrade() {
                window.finish(Event::Error(EXTERNAL));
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
    web.cast::<ICoreWebView2_14>()?
        .add_ServerCertificateErrorDetected(
            &ServerCertificateErrorDetectedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL)?;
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

    #[cfg(test)]
    if trusted_host(&entry.url) == Some("login.test") {
        let site = window.profile.path.parent().unwrap().join("fixture");
        web.cast::<ICoreWebView2_3>()?
            .SetVirtualHostNameToFolderMapping(
                windows::core::w!("login.test"),
                &HSTRING::from(site.as_path()),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
            )?;
    }
    web.Navigate(&HSTRING::from(entry.url.as_str()))
}
