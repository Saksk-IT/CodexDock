//! Runs against a local page only. Every credential here is made up.
use super::*;
use crate::{
    auth::Credentials,
    model::{now, Account, Model},
    transfer,
};

const KEYS: [&str; 2] = [
    "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
    "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
];

fn stored(root: &std::path::Path) -> Vec<Account> {
    let mut m = Model::fresh();
    let rows = (0..2)
        .map(|i| {
            format!(
                "auto{i}@example.com----p\"a\\ss 密码 {i}</script>----{}",
                KEYS[i]
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    transfer::import(&mut m, transfer::parse_text(&rows).unwrap(), root).unwrap();
    m.accounts
}

struct Case {
    login: Login,
    worker: crate::auth::Worker,
}

fn open(root: &std::path::Path, account: &Account, i: usize, password: &str, page: &str) -> Case {
    let private = Credentials::load(account).unwrap();
    let codes = (0..4)
        .map(|n| private.code(now() + n * 30).unwrap().to_string())
        .collect::<Vec<_>>();
    let setup = serde_json::json!({
        "email": account.contact.email, "password": password, "codes": codes, "page": page,
        "callback": format!("http://localhost:1455/auth/callback?code=fake&state=auto{i}"),
    });
    let site = root.join("auth-browser/fixture");
    fs::create_dir_all(&site).unwrap();
    let html = include_str!("login-page.html")
        .replace("/*SETUP*/null", &setup.to_string().replace("</", "<\\/"));
    fs::write(site.join(format!("auto{i}.html")), html).unwrap();
    let mut entry = Entry::parse(&format!("https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&state=auto{i}")).unwrap();
    *entry.url = format!("https://login.test/auto{i}.html");
    let mut login = Login::new(account, false, root, i + 1, Default::default());
    let worker = login.take_worker().unwrap();
    login.show(account).unwrap();
    assert!(login.can_automate());
    login.automate(account).unwrap();
    login.pilot.as_mut().unwrap().use_fixture();
    // The panel's copy is separate, so hiding it does not end the attempt.
    login.hide();
    assert!(login.pilot.is_some() && login.browser.is_none());
    worker
        .dialog
        .progress
        .send(Progress::Ready(entry, None))
        .unwrap();
    Case { login, worker }
}

fn web(login: &Login) -> Option<ICoreWebView2> {
    let window = &login.browser.as_ref()?.0;
    unsafe { window.controller.get()?.CoreWebView2().ok() }
}

fn title(login: &Login) -> String {
    let Some(web) = web(login) else {
        return String::new();
    };
    unsafe {
        let mut title = PWSTR::null();
        web.DocumentTitle(&mut title).unwrap();
        take_pwstr(title)
    }
}

fn evaluate(login: &Login, script: &str) -> String {
    let reply = Rc::new(RefCell::new(None));
    let slot = reply.clone();
    let handler = webview2_com::ExecuteScriptCompletedHandler::create(Box::new(move |_, json| {
        *slot.borrow_mut() = Some(json);
        Ok(())
    }));
    unsafe {
        web(login)
            .unwrap()
            .ExecuteScript(&HSTRING::from(script), &handler)
            .unwrap()
    };
    wait_for(|| reply.borrow().is_some());
    let text = reply.borrow_mut().take().unwrap();
    text
}

#[test]
#[ignore = "requires a WebView2 Runtime; only serves a local test page"]
fn fills_two_isolated_windows_with_their_own_credentials() {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
    let sandbox = Sandbox::new();
    let accounts = stored(&sandbox.0);
    let mut cases = [0, 1].map(|i| {
        let private = Credentials::load(&accounts[i]).unwrap();
        let password = private.password().unwrap().to_owned();
        open(&sandbox.0, &accounts[i], i, &password, ["", "verify"][i])
    });
    let mut profiles = vec![];
    let mut verified = false;
    wait_for(|| {
        for case in &mut cases {
            case.login.poll().unwrap();
            let title = title(&case.login);
            assert!(
                !title.starts_with("failed") && !title.starts_with("refused"),
                "{title}"
            );
            if let Some(browser) = &case.login.browser {
                let path = browser.0.profile.path.clone();
                if !profiles.contains(&path) {
                    profiles.push(path);
                }
            }
        }
        // The emailed code is the user's step. Nothing may be typed there.
        let paused = &cases[1].login;
        if !verified && paused.pilot.as_ref().is_some_and(|p| p.pause.is_some()) {
            assert!(paused
                .pilot
                .as_ref()
                .unwrap()
                .status
                .contains("收到的验证码"));
            assert_eq!(
                evaluate(paused, "document.querySelector('input').value"),
                "\"\""
            );
            evaluate(
                paused,
                "(() => { const box = document.querySelector('input'); box.value = 'by-user';
                box.dispatchEvent(new Event('input')); setTimeout(() => document.querySelector('button').click(), 700); })()",
            );
            verified = true;
        }
        cases.iter().all(|case| case.login.submitting)
    });
    assert!(verified);
    assert_eq!(profiles.len(), 2);
    for case in &mut cases {
        assert!(case.worker.dialog.callback.try_recv().is_ok());
        assert!(case.worker.dialog.callback.try_recv().is_err());
        assert!(case.login.pilot.is_none() && case.login.browser.is_none());
    }
    wait_for(|| profiles.iter().all(|path| !path.exists()));
    unsafe { CoUninitialize() };
}

#[test]
#[ignore = "requires a WebView2 Runtime; only serves a local test page"]
fn refused_password_is_sent_once_and_leaves_the_page_open() {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
    let sandbox = Sandbox::new();
    let accounts = stored(&sandbox.0);
    let mut case = open(&sandbox.0, &accounts[0], 0, "changed", "");
    let mut message = String::new();
    wait_for(|| {
        if let Err(error) = case.login.poll() {
            message = error.to_string();
        }
        !message.is_empty()
    });
    assert!(message.contains("未接受密码"), "{message}");
    assert!(case.login.pilot.is_none() && case.login.browser.is_some());
    let start = Instant::now();
    wait_for(|| {
        case.login.poll().unwrap();
        start.elapsed() > Duration::from_secs(1)
    });
    assert_eq!(evaluate(&case.login, "count['current-password']"), "1");
    assert_eq!(title(&case.login), "refused current-password");
    // The user can still finish by hand or start again on purpose.
    case.login.show(&accounts[0]).unwrap();
    assert!(case.login.can_automate() && !case.login.submitting);
    assert!(case.worker.dialog.callback.try_recv().is_err());
    let profile = case.login.browser.as_ref().unwrap().0.profile.path.clone();
    drop(case);
    wait_for(|| !profile.exists());
    unsafe { CoUninitialize() };
}

#[test]
#[ignore = "requires a WebView2 Runtime; only serves a local test page"]
fn pages_that_end_a_login_are_named_or_quoted() {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
    let sandbox = Sandbox::new();
    let accounts = stored(&sandbox.0);
    let expected = [
        ("phone", "需要绑定手机号"),
        ("gone", "账号已被停用或删除"),
        ("news", "无法识别登录页：Review our new terms"),
    ];
    let mut cases = expected.map(|(page, _)| {
        // Each attempt has its own profile, so one account is enough.
        let root = sandbox.0.join(page);
        fs::create_dir_all(&root).unwrap();
        open(&root, &accounts[0], 0, "unused", page)
    });
    wait_for(|| {
        for case in &mut cases {
            case.login.poll().unwrap();
        }
        cases.iter().all(|case| case.login.reason().is_some())
    });
    for (case, (page, reason)) in cases.iter().zip(expected) {
        assert_eq!(case.login.reason().as_deref(), Some(reason), "{page}");
        assert!(!case.login.submitting && case.login.browser.is_some());
    }
    drop(cases);
    unsafe { CoUninitialize() };
}

#[test]
fn incomplete_credentials_stay_manual() {
    let sandbox = Sandbox::new();
    let mut m = Model::fresh();
    let rows =
        "none@example.com\npassword@example.com----secret----0\nbad@example.com----secret----!!";
    transfer::import(&mut m, transfer::parse_text(rows).unwrap(), &sandbox.0).unwrap();
    assert_eq!(m.accounts.len(), 3);
    for account in &m.accounts {
        let mut login = Login::new(account, false, &sandbox.0, 1, Default::default());
        login.show(account).unwrap();
        assert!(!login.can_automate());
        assert!(login.automate(account).is_err());
        assert!(login.pilot.is_none() && !login.auto_open);
    }
    // Another account's stored fields are never accepted.
    let accounts = stored(&sandbox.0);
    let mut login = Login::new(&accounts[0], false, &sandbox.0, 1, Default::default());
    assert!(login.automate(&accounts[1]).is_err() && login.pilot.is_none());
    login.automate(&accounts[0]).unwrap();
    login.failed("test".into());
    assert!(login.pilot.is_none());
    login.automate(&accounts[0]).unwrap();
    login.cancel();
    assert!(login.pilot.is_none());
}
