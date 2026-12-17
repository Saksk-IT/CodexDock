//! Exercise the normal UI actions against independent offline child processes.
use super::*;
use std::{
    fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{w, HSTRING},
    Win32::UI::WindowsAndMessaging::{FindWindowExW, SetWindowTextW},
};

fn wait(a: &mut App, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    loop {
        a.tick();
        if done(a) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "timed out with {:?}, notice={:?}",
            a.tasks.counts().collect::<Vec<_>>(),
            a.notice
        );
        thread::sleep(Duration::from_millis(10));
    }
}

impl App {
    pub(crate) fn verify_rules(&mut self, snapshot: impl Fn(&mut Self, &str)) {
        let has = |a: &App, action: Action| a.canvas.hits.iter().any(|(_, k)| *k == action);
        for key in [
            "switchAlert",
            "changeRule",
            "copyRulePrompt",
            "viewCandidates",
            "refresh",
        ] {
            assert!(has(self, (key, 0)), "{key}");
        }
        assert_eq!(self.data.available(0), [3, 6, 7, 8]);
        self.act(("viewCandidates", 0));
        let contents = self.form.as_ref().unwrap().values().unwrap();
        for (k, a) in self.data.accounts.iter().enumerate() {
            assert_eq!(
                contents[0].contains(&a.contact.email),
                [3, 6, 7, 8].contains(&k)
            );
        }
        self.dismiss();
        self.act(("scope", 1));
        self.draw().unwrap();
        assert!(!has(self, ("inherit", 0)) && has(self, ("pick", 0)));
        self.act(("switchAlert", 0));
        assert!(self.data.rule(0).enabled && !self.data.global.enabled);
        self.act(("changeRule", 0));
        let mut values = self.form.as_ref().unwrap().values().unwrap();
        values[0] = "76".into();
        values[1] = "66".into(); // Every fixture has exactly 66% weekly quota.
        values[2] = "继续检查上次的测试结果".into();
        self.submit(("changeRule", 0), values).unwrap();
        self.dismiss();
        snapshot(self, "automation-instance");
        assert!(has(self, ("inherit", 0)) && !has(self, ("pick", 1)));
        assert!(self.data.rule(0).hit(&self.data.accounts[0]));
        assert_eq!(self.data.global.hourly, 5);
        let saved = Store::open(&self.root).unwrap().read().unwrap();
        assert_eq!(saved.rule(0).prompt, "继续检查上次的测试结果");
        assert!(saved.available(0).is_empty() && !saved.available(1).is_empty());
        assert!(!has(self, ("viewCandidates", 0)));
        self.act(("scope", 0));
        self.draw().unwrap();
        assert!(!has(self, ("pick", 0)) && has(self, ("pick", 1)));
        self.act(("pick", 1));
        assert!(matches!(self.popup, Some(Popup::Pick(1))));
        self.dismiss();
        self.act(("scope", 1));
        self.act(("inherit", 0));
        assert!(self.data.units[0].custom.is_none() && !self.data.rule(0).enabled);
        assert_eq!(self.data.rule(0).prompt, self.data.global.prompt);
        assert!(self.idle());
    }

    fn use_fixture_cli(&mut self) {
        let exe = self.root.join("fixture.exe");
        assert!(Command::new("rustc")
            .args(["--edition=2021", "tests/fixtures/cli.rs", "-o"])
            .arg(&exe)
            .status()
            .unwrap()
            .success());
        self.cli = Some(exe);
    }
    pub(crate) fn verify_parallel_tasks(&mut self, snapshot: impl Fn(&mut Self, &str)) {
        self.use_fixture_cli();
        self.data = Model::fresh();
        self.data.updates.automatic = false;
        self.data.accounts = (0..3).map(crate::tests::account).collect();
        self.data.accounts[1]
            .quota
            .as_mut()
            .unwrap()
            .hourly_reset_time = None;
        self.act(("nav", 1));
        self.act(("text", 0));
        let fill = |hwnd, s: &str| unsafe {
            let input = FindWindowExW(hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, &HSTRING::from(s)).unwrap();
        };
        fill(
            self.hwnd,
            "demo@example.com----demo-pass----GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
        );
        self.act(("submit", 0));
        assert_eq!(self.data.accounts.len(), 4);
        let homes: Vec<_> = self
            .data
            .accounts
            .iter()
            .map(|a| {
                let home = a.home(&self.root);
                fs::create_dir_all(&home).unwrap();
                fs::write(home.join("mock-email"), &a.contact.email).unwrap();
                home
            })
            .collect();
        fs::write(homes[0].join("hold-read"), "").unwrap();
        self.act(("refreshOne", 0));
        self.act(("login", 3));
        assert!(self.auth_visible());
        wait(self, |_| homes[3].join("port").exists());
        let ready = |a: &mut App| {
            let t = Instant::now();
            loop {
                a.tick();
                a.draw().unwrap();
                if a.canvas.hits.iter().any(|(_, k)| k.0 == "copyUrl") {
                    break;
                }
                assert!(t.elapsed() < Duration::from_secs(4), "missing login link");
                thread::sleep(Duration::from_millis(20));
            }
        };
        ready(self);
        snapshot(self, "authorization");
        // Capture the exact text sent by each button in the hidden EDIT control
        // instead of replacing the user's interactive clipboard.
        for key in ["copyEmail", "copyPassword", "copyCode", "copyUrl"] {
            let f = self.form.as_mut().unwrap();
            self.login
                .as_mut()
                .unwrap()
                .handle(key, f, |s| {
                    fill(self.hwnd, s);
                    Ok(())
                })
                .unwrap();
            let value = f.values().unwrap().remove(0);
            match key {
                "copyEmail" => assert_eq!(value, "demo@example.com"),
                "copyPassword" => assert_eq!(value, "demo-pass"),
                "copyCode" => {
                    assert!(value.len() == 6 && value.bytes().all(|c| c.is_ascii_digit()))
                }
                _ => assert!(
                    value.starts_with("https://auth.openai.com/")
                        && value.ends_with("state=fixture")
                ),
            }
            f.clear_input();
        }
        for key in [
            "copyEmail",
            "copyPassword",
            "copyCode",
            "copyUrl",
            "openAuth",
            "pasteCallback",
            "submit",
            "hideAuth",
        ] {
            assert!(self.canvas.hits.iter().any(|(_, k)| k.0 == key), "{key}");
        }
        assert_eq!(
            self.canvas
                .hits
                .iter()
                .filter(|(_, a)| a.0 == "back")
                .count(),
            2
        );
        self.act(("hideAuth", 0));
        assert!(!self.auth_visible());
        for (k, page) in [(1, 3), (2, 4)] {
            fs::write(homes[k].join("hold"), "").unwrap();
            self.act(("nav", page));
            self.act(("select", k));
            self.act(("send", 0));
            assert_eq!(self.form.as_ref().unwrap().key.0, "send");
            self.act(("submit", 0));
            assert!(self.form.is_none());
        }
        wait(self, |_| {
            homes[1].join("exec.pid").exists()
                && homes[2].join("exec.pid").exists()
                && homes[0].join("server.pid").exists()
        });
        assert_eq!(
            fs::read_to_string(homes[1].join("exec.prompt")).unwrap(),
            "ciallo"
        );
        assert_eq!(
            fs::read_to_string(homes[2].join("exec.prompt")).unwrap(),
            PELICAN
        );
        let pid = |k: usize| {
            fs::read_to_string(homes[k].join(if [1, 2].contains(&k) {
                "exec.pid"
            } else {
                "server.pid"
            }))
            .unwrap()
            .parse::<u32>()
            .unwrap()
        };
        let pids: HashSet<_> = (0..4).map(pid).collect();
        assert_eq!(pids.len(), 4);
        eprintln!(
            "distinct mock child PIDs: refresh={}, login={}, wake={}, test={}",
            pid(0),
            pid(3),
            pid(1),
            pid(2)
        );
        self.act(("nav", 1));
        snapshot(self, "parallel");
        assert!(self.canvas.hits.iter().any(|(_, k)| k.0 == "showAuth"));
        assert_eq!(
            self.canvas
                .hits
                .iter()
                .filter(|(_, k)| k.0 == "tasks")
                .count(),
            3
        );
        self.act(("tasks", Kind::Refresh as usize));
        snapshot(self, "refresh-detail");
        self.dismiss();
        self.act(("showAuth", 0));
        ready(self);
        self.act(("back", 0));
        assert!(!self.auth_visible() && self.login.is_none());
        wait(self, |_| homes[3].join("cancelled").exists());
        assert_eq!(
            fs::read_to_string(homes[3].join("cancelled")).unwrap(),
            pid(3).to_string()
        );
        assert_eq!(self.tasks.counts().count(), 3);
        assert_eq!(self.data.accounts[3].access, Access::Pending);
        assert!(self.data.accounts[3].issue.is_empty());
        for k in [2, 1] {
            fs::remove_file(homes[k].join("hold")).unwrap();
            wait(self, |a| !a.tasks.busy(&a.data.accounts[k].id));
            let (label, _, out) = self.db.last(&self.data.accounts[k].id).unwrap().unwrap();
            assert_eq!(
                label,
                if k == 1 {
                    "提前唤醒"
                } else {
                    "鹈鹕测试"
                }
            );
            assert!(out.contains(&self.data.accounts[k].contact.email));
        }
        assert!(!self.idle());
        fs::remove_file(homes[0].join("hold-read")).unwrap();
        wait(self, |a| a.idle());
        assert_eq!(self.data.accounts[0].limit(false).unwrap().0, 100);
        // The fresh read can disagree with the selectable cached snapshot.
        fs::write(homes[0].join("future-reset"), "").unwrap();
        self.act(("nav", 3));
        assert!(self.data.accounts[0].can_wake());
        self.act(("select", 0));
        self.act(("send", 0));
        self.act(("submit", 0));
        wait(self, |a| a.idle());
        assert!(!homes[0].join("exec.pid").exists());
        let a = &self.data.accounts[0];
        assert!(!a.can_wake());
        let (label, _, out) = self.db.last(&a.id).unwrap().unwrap();
        assert_eq!(label, "提前唤醒");
        assert!(out.contains("重置时间未到") && out.contains("未发送消息"));
        fs::remove_file(homes[0].join("future-reset")).unwrap();
        self.act(("nav", 1));
        fs::write(homes[3].join("deny"), "").unwrap();
        self.act(("login", 3));
        wait(self, |a| a.idle());
        assert!(!self.login.as_ref().unwrap().failure.is_empty());
        snapshot(self, "auth-failure");
        fs::remove_file(homes[3].join("deny")).unwrap();
        self.act(("retryAuth", 0));
        ready(self);
        let port = fs::read_to_string(homes[3].join("port")).unwrap();
        let callback = format!("http://localhost:{port}/auth/callback?code=demo&state=fixture");
        fill(self.hwnd, &callback.replace("fixture", "previous"));
        self.act(("submit", 0));
        assert!(self.form.as_ref().unwrap().error.contains("不属于本次"));
        fill(self.hwnd, &callback);
        let auth_pid = pid(3);
        fs::write(homes[3].join("hold-quota"), "").unwrap();
        self.act(("submit", 0));
        wait(self, |_| homes[3].join("quota.pid").exists());
        assert_ne!(auth_pid, pid(3));
        assert!(self
            .tasks
            .contains(Kind::Refresh, &self.data.accounts[3].id));
        assert!(self.data.accounts[3].active() && self.form.is_none() && self.login.is_none());
        fs::remove_file(homes[3].join("hold-quota")).unwrap();
        wait(self, |a| a.idle());
        assert!(self.data.accounts[3].active() && self.form.is_none() && self.login.is_none());
        assert_eq!(self.data.accounts[3].limit(true).unwrap().0, 91);
        self.act(("login", 3));
        ready(self);
        self.last_sync = now() - self.data.refresh - 1;
        self.last_tick = 0;
        self.tick();
        assert_eq!(self.tasks.list(Kind::Refresh).count(), 3);
        assert!(self.auth_visible());
        self.dismiss();
        wait(self, |a| a.idle());
        self.act(("login", 3));
        self.dismiss(); // Cancel before the link is ready.
        wait(self, |a| a.idle());
        assert!(self.data.accounts[3].active());
    }
}

#[test]
fn tray_keeps_quota_timer_until_explicit_exit() {
    use crate::{tests, tray, APP};
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        System::Com::*,
        UI::{
            Input::KeyboardAndMouse::{VK_RETURN, VK_UP},
            WindowsAndMessaging::*,
        },
    };

    unsafe extern "system" fn cancel_menu(_: HWND, _: u32, _: usize, _: u32) {
        let _ = EndMenu();
    }

    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let mut a = App::open(hwnd, Canvas::create(hwnd, 1120, 768).unwrap(), t.0.clone()).unwrap();
        a.use_fixture_cli();
        a.data.updates.automatic = false;
        a.data.refresh = 120;
        a.last_sync = now() - 120;
        let account = tests::account(0);
        let home = account.home(&t.0);
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("mock-email"), &account.contact.email).unwrap();
        a.data.accounts.push(account);
        a.commit().unwrap();
        let taskbar_created = a.tray.taskbar_created;
        assert_ne!(taskbar_created, 0);
        APP.with(|cell| *cell.borrow_mut() = Some(a));
        let send = |msg, wp, lp| SendMessageW(hwnd, msg, WPARAM(wp), LPARAM(lp));
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        assert_ne!(SetTimer(hwnd, 1, 20, None), 0);
        send(WM_SYSCOMMAND, SC_CLOSE as usize, 0);
        assert!(IsWindow(hwnd).as_bool() && !IsWindowVisible(hwnd).as_bool());
        send(taskbar_created, 0, 0);

        // Let Windows deliver the timer and the fixture CLI return new limits.
        let start = Instant::now();
        while !home.join("quota.pid").exists()
            || !APP.with(|cell| cell.borrow().as_ref().unwrap().idle())
        {
            assert!(start.elapsed() < Duration::from_secs(8));
            let mut msg = MSG::default();
            if PeekMessageW(&mut msg, hwnd, WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            thread::sleep(Duration::from_millis(10));
        }
        let saved = Store::open(&t.0).unwrap().read().unwrap();
        assert_eq!(saved.accounts[0].limit(true).unwrap().0, 91);
        assert!(!IsWindowVisible(hwnd).as_bool());

        send(
            tray::TRAY_EVENT,
            tray::MANAGER_ID as usize,
            WM_LBUTTONUP as isize,
        );
        assert!(IsWindowVisible(hwnd).as_bool());
        send(WM_CLOSE, 0, 0);
        send(WM_COMMAND, tray::OPEN, 0);
        assert!(IsWindowVisible(hwnd).as_bool());
        send(WM_CLOSE, 0, 0);
        // Select the last command in the real right-click menu. Target only
        // this test HWND and bound the wait if the menu fails to respond.
        assert_ne!(SetTimer(hwnd, 2, 2000, Some(cancel_menu)), 0);
        for key in [VK_UP, VK_RETURN] {
            PostMessageW(hwnd, WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(1)).unwrap();
        }
        send(
            tray::TRAY_EVENT,
            tray::MANAGER_ID as usize,
            WM_RBUTTONUP as isize,
        );
        let mut msg = MSG::default();
        if PeekMessageW(&mut msg, hwnd, WM_COMMAND, WM_COMMAND, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
        assert!(!IsWindow(hwnd).as_bool());
        APP.with(|cell| cell.borrow_mut().take());
        CoUninitialize();
    }
}
