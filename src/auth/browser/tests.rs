use super::*;
mod autologin;
use crate::{
    auth::{clear_abandoned, Login, Progress},
    tests::{account, Sandbox},
};
use std::{
    fs,
    io::{ErrorKind, Read},
    thread,
    time::{Duration, Instant},
};
use webview2_com::take_pwstr;
use windows::{
    core::{w, Interface, HSTRING, PWSTR},
    Win32::{System::Com::*, UI::WindowsAndMessaging::*},
};

#[test]
fn only_trusted_top_level_origins() {
    for url in [
        "http://auth.openai.com/",
        "https://auth.openai.com.evil.test/",
        "https://auth.openai.com@evil.test/",
        "https://auth.openai.com:4430/",
        "https://evil.test/?url=https://auth.openai.com/",
        "file:///C:/",
        "javascript:alert(1)",
        "http://localhost:1455/cancel",
    ] {
        assert!(navigation::trusted_host(url).is_none());
    }
    assert_eq!(
        navigation::trusted_host("https://auth.openai.com/login"),
        Some("auth.openai.com")
    );
}

#[test]
fn unavailable_browser_leaves_authorization_open_for_manual_callback() {
    let root = Sandbox::new();
    fs::create_dir_all(&root.0).unwrap();
    fs::write(root.0.join("auth-browser"), "not a directory").unwrap();
    let mut login = Login::new(&account(0), true, &root.0, 1, Default::default());
    let mut worker = login.take_worker().unwrap();
    let entry = Entry::parse("https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&state=fixture").unwrap();
    worker
        .dialog
        .progress
        .send(Progress::Ready(entry, None))
        .unwrap();
    let error = login.poll().unwrap_err().to_string();
    assert!(error.contains("复制授权链接") && !error.contains("fixture"));
    assert!(login.browser.is_none());
    let callback = login
        .entry
        .as_ref()
        .unwrap()
        .callback("http://localhost:1455/auth/callback?code=test&state=fixture")
        .unwrap();
    login.submit(callback).unwrap();
    assert!(worker.dialog.callback.try_recv().is_ok());
}

#[test]
fn cleanup_only_touches_previous_browser_sessions() {
    let sandbox = Sandbox::new();
    let dir = sandbox.0.join("auth-browser");
    let stale = dir.join(format!("session-{}", crate::model::new_id()));
    let other = dir.join("session-mine");
    for path in [&stale, &other] {
        fs::create_dir_all(path).unwrap();
    }
    clear_abandoned(&sandbox.0);
    let active = Profile::new(&sandbox.0).unwrap();
    wait_for(|| !stale.exists());
    assert!(other.exists() && active.path.exists());
}

#[test]
#[ignore = "opens a temporary WebView2 with a loopback test proxy"]
fn webview_sends_https_to_login_proxy() {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
    let sandbox = Sandbox::new();
    let proxy = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    proxy.set_nonblocking(true).unwrap();
    let endpoint = crate::proxy::Endpoint::new(proxy.local_addr().unwrap().port()).unwrap();
    let mut login = Login::new(&account(0), true, &sandbox.0, 1, Default::default());
    let mut worker = login.take_worker().unwrap();
    let mut entry = Entry::parse("https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&state=fixture").unwrap();
    *entry.url = "https://redirect.test/fixture".into();
    worker
        .dialog
        .progress
        .send(Progress::Ready(entry, Some(endpoint)))
        .unwrap();
    login.poll().unwrap();
    let profile = login.browser.as_ref().unwrap().0.profile.path.clone();
    wait_for(|| {
        while let Ok((mut stream, _)) = proxy.accept() {
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut bytes = [0; 2048];
            if stream
                .read(&mut bytes)
                .is_ok_and(|n| bytes[..n].starts_with(b"CONNECT redirect.test:443 "))
            {
                return true;
            }
        }
        false
    });
    assert!(worker.dialog.callback.try_recv().is_err());
    drop(login);
    wait_for(|| !profile.exists());
    unsafe { CoUninitialize() };
}

fn wait_for(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timed out waiting for WebView2"
        );
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn fresh_page(login: &mut Login) {
    wait_for(|| {
        login.poll().unwrap();
        let window = &login.browser.as_ref().unwrap().0;
        let Some(controller) = window.controller.get() else {
            return false;
        };
        unsafe {
            let mut title = PWSTR::null();
            controller
                .CoreWebView2()
                .unwrap()
                .DocumentTitle(&mut title)
                .unwrap();
            match take_pwstr(title).as_str() {
                "fresh" => true,
                "shared" => panic!("previous session was visible"),
                "write failed" => panic!("fixture did not store its cookie and local data"),
                _ => false,
            }
        }
    });
}

fn server_redirect(login: &Login, port: u16, state: &str) {
    use webview2_com::WebResourceRequestedEventHandler;
    let window = &login.browser.as_ref().unwrap().0;
    unsafe {
        let web = window.controller.get().unwrap().CoreWebView2().unwrap();
        let env = web
            .cast::<ICoreWebView2_2>()
            .unwrap()
            .Environment()
            .unwrap();
        let location = format!("Location: http://localhost:{port}/auth/callback?code=fake&state={state}\r\nContent-Length: 0");
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let args = args.unwrap();
                let mut value = PWSTR::null();
                args.Request()?.Uri(&mut value)?;
                if take_pwstr(value) == "https://redirect.test/finish" {
                    let response = env.CreateWebResourceResponse(
                        None,
                        302,
                        w!("Found"),
                        &HSTRING::from(&location),
                    )?;
                    args.SetResponse(&response)?;
                }
                Ok(())
            })),
            &mut Default::default(),
        )
        .unwrap();
        web.AddWebResourceRequestedFilter(
            w!("https://redirect.test/*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )
        .unwrap();
        web.Navigate(w!("https://redirect.test/finish")).unwrap();
    }
}

#[test]
#[ignore = "requires a WebView2 Runtime; only serves a local test page"]
fn isolated_webview_and_callback() {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
    let sandbox = Sandbox::new();
    let site = sandbox.0.join("auth-browser/fixture");
    fs::create_dir_all(&site).unwrap();
    fs::write(
        site.join("index.html"),
        r#"<!doctype html><script>
        const shared = document.cookie !== '' || localStorage.getItem('seen');
        document.cookie = 'seen=yes; Path=/; Secure';
        localStorage.setItem('seen', 'yes');
        const ok = document.cookie.includes('seen=yes') && localStorage.getItem('seen') === 'yes';
        document.title = shared ? 'shared' : (ok ? 'fresh' : 'write failed');
    </script>"#,
    )
    .unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    fs::write(site.join("redirect.html"), format!(r#"<!doctype html><script>
        location.replace("http://localhost:{port}/auth/callback?code=fake&state=" + location.search.slice(1));
    </script>"#)).unwrap();
    let open = |i| {
        let mut entry = Entry::parse(&format!("https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2Fauth%2Fcallback&state=fixture{i}")).unwrap();
        *entry.url = "https://login.test/index.html".into();
        let mut login = Login::new(&account(i), true, &sandbox.0, i + 1, Default::default());
        let worker = login.take_worker().unwrap();
        worker
            .dialog
            .progress
            .send(Progress::Ready(entry, None))
            .unwrap();
        login.poll().unwrap();
        (login, worker)
    };
    let (mut login, mut worker) = open(0);
    let (mut other, mut other_worker) = open(1);
    let (mut third, mut third_worker) = open(2);
    fresh_page(&mut login);
    fresh_page(&mut other);
    fresh_page(&mut third);
    let first = login.browser.as_ref().unwrap().0.profile.path.clone();
    let middle = other.browser.as_ref().unwrap().0.profile.path.clone();
    let final_view = third.browser.as_ref().unwrap().0.profile.path.clone();
    assert!(first != middle && first != final_view && middle != final_view);
    server_redirect(&third, port, "fixture2");
    other.cancel();
    wait_for(|| {
        third.poll().unwrap();
        third.submitting
    });
    assert!(third_worker.dialog.callback.try_recv().is_ok());
    assert!(other_worker.cancelled.try_recv().is_ok());
    assert!(worker.dialog.callback.try_recv().is_err());
    assert!(!login.submitting && login.browser.is_some());
    wait_for(|| !middle.exists() && !final_view.exists());
    login.hide();
    assert!(login.browser.is_some());
    login.open().unwrap();
    let second = login.browser.as_ref().unwrap().0.profile.path.clone();
    assert_ne!(first, second);
    fresh_page(&mut login);

    // Reject a stale redirect without ending the current attempt.
    unsafe {
        let window = &login.browser.as_ref().unwrap().0;
        let web = window.controller.get().unwrap().CoreWebView2().unwrap();
        web.Navigate(w!("https://login.test/redirect.html?bad"))
            .unwrap();
    }
    wait_for(|| {
        login
            .poll()
            .is_err_and(|e| e.to_string().contains("不匹配"))
    });
    assert!(login.browser.is_none() && !login.submitting);
    assert!(worker.dialog.callback.try_recv().is_err());

    // Closing the browser itself keeps the current attempt available. Reopen
    // immediately while the old environment is still being created.
    login.open().unwrap();
    let pending = login.browser.as_ref().unwrap().0.profile.path.clone();
    unsafe { DestroyWindow(login.browser.as_ref().unwrap().0.hwnd).unwrap() };
    login.poll().unwrap();
    assert!(login.browser.is_none());
    login.open().unwrap();
    fresh_page(&mut login);
    let last = login.browser.as_ref().unwrap().0.profile.path.clone();
    server_redirect(&login, port, "fixture0");
    wait_for(|| {
        login.poll().unwrap();
        login.submitting
    });
    assert!(worker.dialog.callback.try_recv().is_ok());
    assert!(worker.dialog.callback.try_recv().is_err());
    assert!(login.browser.is_none());
    assert!(login.open().is_err());
    wait_for(|| !first.exists() && !second.exists() && !pending.exists() && !last.exists());
    // Chromium can speculatively open TCP sockets before NavigationStarting.
    // No HTTP request may reach the listener outside the validated worker.
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                match stream.read(&mut [0u8; 1]) {
                    Ok(0) => {}
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                        ) => {}
                    Ok(_) => panic!("unexpected direct browser request to the OAuth listener"),
                    Err(e) => panic!("unexpected browser connection: {e}"),
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) => panic!("test listener: {e}"),
        }
    }
    unsafe { CoUninitialize() };
}
