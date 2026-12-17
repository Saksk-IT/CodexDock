//! Exercise the normal UI actions against independent offline child processes.
use super::*;
use std::{
    fs, thread,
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
    pub(crate) fn verify_proxies(&mut self, snapshot: impl Fn(&mut Self, &str)) {
        use crate::proxy::Catalog;
        let yaml = "proxies:\n  - {name: 日本东京 01, type: http, server: 127.0.0.1, port: 9001}\n  - {name: 新加坡 02, type: socks5, server: 127.0.0.1, port: 9002}\n  - {name: 美国西部 03, type: vmess, server: proxy.invalid, port: 9003}";
        let saved = self.data.clone();
        self.draw().unwrap();
        self.click_visible(("nav", 6));
        snapshot(self, "proxy-empty");
        self.import_proxies(Catalog::parse(yaml.as_bytes()).unwrap())
            .unwrap();
        let shared = self.data.proxies[0].id;
        let dedicated = self.data.proxies[1].id;
        self.import_proxies(Catalog::parse(yaml.as_bytes()).unwrap())
            .unwrap();
        assert_eq!(self.data.proxies.len(), 3);
        assert_eq!(self.data.proxies[0].id, shared);
        self.draw().unwrap();
        self.click_visible(("proxyTab", 2));
        self.draw().unwrap();
        self.click_visible(("proxy", 0));
        self.draw().unwrap();
        self.click_visible(("proxyPick", 0));
        snapshot(self, "proxy-instance");
        self.click_visible(("proxySave", 0));
        assert_eq!(self.data.units[0].proxy, Some(shared));
        assert_eq!(self.data.account_proxy(0), Some(shared));
        self.draw().unwrap();
        self.click_visible(("proxyTab", 1));
        snapshot(self, "proxy-account-list");
        self.click_visible(("accountProxy", 0));
        self.draw().unwrap();
        self.click_visible(("proxyFind", 0));
        unsafe {
            let input = FindWindowExW(self.hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, w!("新加坡")).unwrap();
        }
        self.act(("submit", 0));
        assert_eq!(self.proxy_ui.node_filter, "新加坡");
        assert!(matches!(self.popup, Some(Popup::Proxy(Target::Account(0)))));
        self.draw().unwrap();
        self.click_visible(("proxyPick", 1));
        snapshot(self, "proxy-account");
        self.click_visible(("proxySave", 0));
        let lookup = |app: &App, k: usize, job: Job| {
            app.task_route(&app.data.accounts[k], &job)
                .unwrap()
                .map(|r| r.id)
        };
        for job in [
            Job::Login,
            Job::Refresh,
            Job::Redeem("demo".into()),
            message(false),
            message(true),
        ] {
            assert_eq!(lookup(self, 0, job.clone()), Some(dedicated));
            assert_eq!(lookup(self, 1, job), None);
        }
        assert_eq!(lookup(self, 0, Job::Local), None);
        assert_eq!(self.data.units[0].proxy, Some(shared));
        let previous = self.data.units[0].profile.bind_account_id.clone();
        self.op = Some(Operation {
            i: 0,
            k: 3,
            title: String::new(),
            step: 2,
            failure: String::new(),
            was: previous,
            requested_close: false,
            run: true,
        });
        assert_eq!(lookup(self, 3, Job::Verify), Some(shared));
        self.data.accounts[3].proxy = Some(dedicated);
        assert_eq!(lookup(self, 3, Job::Verify), Some(dedicated));
        self.data.accounts[3].proxy = Some(uuid::Uuid::new_v4());
        assert!(self
            .task_route(&self.data.accounts[3], &Job::Verify)
            .is_err());
        self.data.accounts[3].proxy = None;
        self.op = None;
        self.act(("proxyTab", 0));
        snapshot(self, "proxy-library");
        self.click_visible(("proxyDelete", 0));
        assert!(self.form.is_none() && self.notice.contains("已分配"));
        self.act(("proxyDelete", 2));
        self.act(("submit", 0));
        assert_eq!(self.data.proxies.len(), 2);
        let db = self.db.read().unwrap();
        assert_eq!(db.units[0].proxy, Some(shared));
        assert_eq!(db.accounts[0].proxy, Some(dedicated));
        self.act(("nav", 1));
        snapshot(self, "proxy-cards");
        self.click_visible(("accountProxy", 0));
        self.draw().unwrap();
        let ticket = self
            .tasks
            .push(self.data.accounts[0].id.clone(), Job::Refresh)
            .unwrap();
        self.click_visible(("proxyClear", 0));
        assert_eq!(self.data.accounts[0].proxy, Some(dedicated));
        assert_eq!(self.tasks.start().unwrap().ticket, ticket);
        self.tasks.finish(ticket);
        self.act(("proxyClear", 0));
        assert_eq!(lookup(self, 0, Job::Refresh), Some(shared));
        self.act(("add", 0));
        unsafe {
            let input = FindWindowExW(self.hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, w!("proxy-new@example.com")).unwrap();
        }
        self.draw().unwrap();
        self.click_visible(("mailProxy", 0));
        self.draw().unwrap();
        self.click_visible(("proxyPick", 1));
        self.draw().unwrap();
        self.click_visible(("proxySave", 0));
        snapshot(self, "proxy-add");
        let f = self.form.as_ref().unwrap();
        assert_eq!(f.values().unwrap()[0], "proxy-new@example.com");
        assert_eq!(f.mail_proxy.as_ref().unwrap().0, dedicated);
        self.act(("pending", 0));
        assert_eq!(self.data.accounts.last().unwrap().proxy, Some(dedicated));
        self.data = saved;
        self.db.save_proxies(&[]).unwrap();
        self.commit().unwrap();
        self.go(0);
        self.notice.clear();
        fn message(wake: bool) -> Job {
            Job::Message {
                label: String::new(),
                prompt: String::new(),
                wake,
            }
        }
    }

    fn click_visible(&mut self, action: Action) {
        let (r, _) = self
            .canvas
            .hits
            .iter()
            .find(|(_, key)| *key == action)
            .unwrap_or_else(|| panic!("missing button {action:?}"));
        assert_eq!(
            self.canvas.which(r.0 + r.2 / 2., r.1 + r.3 / 2.),
            Some(action)
        );
        self.act(action);
    }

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
        self.cli = Some(crate::tests::fixture_cli(&self.root));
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
        self.act(("interval", 0));
        for k in [2, 1] {
            fs::remove_file(homes[k].join("hold")).unwrap();
            wait(self, |a| !a.tasks.busy(&a.data.accounts[k].id));
            let (label, _, out) = self
                .db
                .last(&self.data.accounts[k].id, k == 1)
                .unwrap()
                .unwrap();
            assert_eq!(
                label,
                if k == 1 {
                    "提前唤醒"
                } else {
                    "鹈鹕测试"
                }
            );
            assert!(out.contains(&self.data.accounts[k].contact.email));
            if k == 2 {
                // Finishing in the background must not displace an open form.
                assert_eq!(self.form.as_ref().unwrap().key.0, "interval");
                assert!(self.popup.is_none());
                self.dismiss();
                self.tick();
                assert!(matches!(self.popup, Some(Popup::TestResults(0))));
                assert_eq!(self.test_batches[0].prompt, PELICAN);
                assert_eq!(self.test_batches[0].rows[0].text(), out);
                snapshot(self, "pelican-result");
                self.act(("back", 0));
            }
            assert!(self.test_batches.is_empty() && self.popup.is_none());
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
        let (label, _, out) = self.db.last(&a.id, true).unwrap().unwrap();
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
        self.verify_test_results(&homes, snapshot);
    }

    fn verify_test_results(&mut self, homes: &[PathBuf], snapshot: impl Fn(&mut Self, &str)) {
        let long = "Ciallo～很高兴见到你！\n\n想学几句不同语言的问候语吗？\n英语里可以说 Hello，意大利语里可以说 Ciao。\n".to_owned()
            + &"这段文字用于检查长回复是否完整。\n".repeat(200) + "最后一行";
        fs::write(homes[0].join("hold"), "").unwrap();
        fs::write(
            homes[0].join("exec.reply"),
            "Ciallo～你好，有什么可以帮你的吗？",
        )
        .unwrap();
        fs::write(homes[1].join("no-quota"), "").unwrap();
        fs::write(homes[2].join("exec.reply"), &long).unwrap();
        fs::write(homes[3].join("exec.reply"), "你好！今天想聊点什么？").unwrap();
        self.act(("nav", 4));
        self.act(("mode", 1));
        self.act(("all", 0));
        self.act(("send", 0));
        assert_eq!(self.form.as_ref().unwrap().values().unwrap(), ["ciallo"]);
        self.act(("submit", 0));
        wait(self, |a| {
            a.tasks.list(Kind::Test).count() == 1 && a.tasks.busy(&a.data.accounts[0].id)
        });
        assert!(self.popup.is_none());
        self.act(("history", 0));
        assert_eq!(self.test_history.as_ref().unwrap().items.len(), 1);
        self.dismiss();
        assert_eq!(
            fs::read_to_string(homes[2].join("exec.prompt")).unwrap(),
            "ciallo"
        );

        // Run a second test on the same account while the first batch is waiting.
        let edited = "请用一句话介绍自己。";
        let reply = "你好，我是可以帮你阅读和编写代码的助手。";
        fs::write(homes[2].join("exec.reply"), reply).unwrap();
        self.act(("nav", 4));
        self.act(("select", 2));
        self.act(("send", 0));
        unsafe {
            let input = FindWindowExW(self.hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, &HSTRING::from(edited)).unwrap();
        }
        self.act(("submit", 0));
        self.act(("tasks", Kind::Test as usize));
        wait(self, |a| !a.tasks.busy(&a.data.accounts[2].id));
        assert!(matches!(self.popup, Some(Popup::TestResults(1))));
        assert_eq!(self.test_batches[1].prompt, edited);
        assert_eq!(self.test_batches[1].rows[0].text(), reply);
        assert_eq!(
            fs::read_to_string(homes[2].join("exec.prompt")).unwrap(),
            edited
        );
        snapshot(self, "test-single");
        // The first row of this batch belongs to the third account.
        assert!(self.data.available(0).contains(&2));
        self.click_visible(("flagResult", 1));
        assert!(matches!(self.popup, Some(Popup::TestResults(1))));
        assert!(self.data.accounts[2].low_quality() && !self.data.accounts[0].low_quality());
        assert!(!self.data.available(0).contains(&2));
        assert!(self.db.read().unwrap().accounts[2].low_quality());
        fs::remove_file(homes[0].join("hold")).unwrap();
        wait(self, |a| a.idle());
        assert!(matches!(self.popup, Some(Popup::TestResults(1))));
        self.dismiss();
        self.tick();
        assert!(matches!(self.popup, Some(Popup::TestResults(0))));
        let batch = &self.test_batches[0];
        assert_eq!(batch.prompt, "ciallo");
        assert_eq!(batch.rows.len(), 4);
        assert!(matches!(&batch.rows[1].outcome, Some(Err(e)) if e.contains("额度")));
        assert_eq!(batch.rows[2].text(), long);
        for (k, row) in batch.rows.iter().enumerate() {
            assert_eq!(row.account, self.data.account_label(k));
        }
        snapshot(self, "test-results");
        assert_eq!(
            self.canvas
                .hits
                .iter()
                .filter(|(_, key)| key.0 == "flagResult")
                .count(),
            4
        );
        assert!(!self
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("readResult", 1)));
        self.canvas.height = 620.;
        self.draw().unwrap();
        assert!(self.sheet_end > 0.);
        self.scroll_by(1000.);
        snapshot(self, "test-scrolled");
        let pos = self.sheet;
        assert!(!self
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("flagResult", 1)));
        self.click_visible(("flagResult", 4));
        assert!(self.data.accounts[3].low_quality());
        assert_eq!(self.sheet, pos);
        self.draw().unwrap();
        self.click_visible(("flagResult", 4));
        assert!(!self.data.accounts[3].low_quality());
        for action in [("copyResult", 0), ("readResult", 3), ("copyResult", 4)] {
            assert!(self.canvas.hits.iter().any(|(_, key)| *key == action));
        }
        self.act(("readResult", 3));
        snapshot(self, "test-full-reply");
        self.click_visible(("flagResult", 3));
        assert!(!self.db.read().unwrap().accounts[2].low_quality());
        assert!(self.data.available(0).contains(&2));
        let text = self.form.as_ref().unwrap().values().unwrap().remove(0);
        assert_eq!(text.replace("\r\n", "\n"), long);
        self.act(("submit", 0));
        assert!(self.form.is_none() && matches!(self.popup, Some(Popup::TestResults(0))));
        assert_eq!(self.sheet, pos);
        self.act(("readResult", 3));
        self.dismiss();
        assert!(matches!(self.popup, Some(Popup::TestResults(0))));
        self.act(("back", 0));
        self.tick();
        assert!(self.popup.is_none() && self.test_batches.is_empty());
        self.canvas.height = 768.;

        // Even a batch without a single successful reply should show the cause.
        let prompt = "第一行\r\n第二行\r\n第三行";
        self.act(("nav", 4));
        self.act(("select", 1));
        self.submit(("send", 0), vec![prompt.into()]).unwrap();
        wait(self, |a| a.idle());
        assert!(matches!(self.popup, Some(Popup::TestResults(0))));
        assert!(matches!(self.test_batches[0].rows[0].outcome, Some(Err(_))));
        snapshot(self, "test-failed");
        assert!(self
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("readResult", 0)));
        self.act(("readResult", 0));
        assert_eq!(self.form.as_ref().unwrap().values().unwrap(), [prompt]);
        self.draw().unwrap();
        assert!(!self
            .canvas
            .hits
            .iter()
            .any(|(_, key)| key.0 == "flagResult"));
        self.dismiss();
        // A removed account must never redirect a stale click to another row.
        let removed = self.data.accounts.remove(1);
        self.draw().unwrap();
        assert!(!self
            .canvas
            .hits
            .iter()
            .any(|(_, key)| key.0 == "flagResult"));
        assert!(self.handle(("flagResult", 1)).is_err());
        self.data.accounts.insert(1, removed);
        self.dismiss();
        self.verify_library_tests(homes, &long, snapshot);
    }

    fn verify_library_tests(
        &mut self,
        homes: &[PathBuf],
        original: &str,
        snapshot: impl Fn(&mut Self, &str),
    ) {
        self.act(("nav", 1));
        self.act(("libraryTest", 0));
        assert!(self.form.is_none() && self.idle() && self.notice.contains("勾选"));
        self.data.accounts[1].access = Access::Pending;
        self.act(("select", 1));
        self.act(("libraryTest", 0));
        assert!(self.form.is_none() && self.idle() && self.notice.contains("验证"));
        self.act(("select", 0));
        self.act(("select", 2));
        self.act(("layout", 1));
        snapshot(self, "library-list-selection");
        self.click_visible(("libraryTest", 0));
        let form = self.form.as_ref().unwrap();
        assert_eq!(form.values().unwrap(), ["ciallo"]);
        assert_eq!(form.test_accounts.len(), 2);
        snapshot(self, "library-prompt");
        unsafe {
            let input = FindWindowExW(self.hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, w!("我的提示词")).unwrap();
        }
        self.click_visible(("testMode", 0));
        assert_eq!(self.form.as_ref().unwrap().values().unwrap(), [PELICAN]);
        self.draw().unwrap();
        self.click_visible(("testMode", 1));
        assert_eq!(
            self.form.as_ref().unwrap().values().unwrap(),
            ["我的提示词"]
        );

        // A background refresh changed who would receive the prompt.
        self.data.accounts[1].access = Access::Verified;
        self.act(("submit", 0));
        assert!(self.form.as_ref().unwrap().error.contains("已变化") && self.idle());
        self.dismiss();
        self.data.accounts[1].access = Access::Pending;
        self.act(("layout", 0));
        snapshot(self, "library-selection");
        self.click_visible(("libraryTest", 0));
        self.draw().unwrap();
        self.click_visible(("submit", 0));
        wait(self, |a| a.idle());
        assert!(matches!(self.popup, Some(Popup::TestResults(0))));
        assert_eq!(self.page, 1);
        assert_eq!(self.selected, HashSet::from([0, 1, 2]));
        let batch = &self.test_batches[0];
        assert_eq!(batch.rows.len(), 2);
        assert_eq!(batch.label, "自定义测试");
        for (i, k) in [0, 2].into_iter().enumerate() {
            assert_eq!(batch.account_index(&self.data, i + 1), Some(k));
            assert_eq!(
                fs::read_to_string(homes[k].join("exec.prompt")).unwrap(),
                "ciallo"
            );
        }
        self.dismiss();
        self.data.accounts[1].access = Access::Verified;
        self.act(("filter", 2));
        self.act(("select", 0));
        self.act(("select", 2));
        snapshot(self, "library-verified");
        self.click_visible(("history", 0));
        snapshot(self, "test-history");
        let items = &self.test_history.as_ref().unwrap().items;
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].total, 2);
        let index = items.iter().position(|r| r.total == 4).unwrap();
        assert_eq!(items[index].replied, 3);
        assert_eq!(items[index].prompt.as_deref(), Some("ciallo"));
        self.canvas.height = 620.;
        self.draw().unwrap();
        self.scroll_by(1000.);
        let pos = self.sheet;
        assert!(pos > 0.);
        self.draw().unwrap();
        self.click_visible(("reopenTest", index));
        assert!(matches!(self.popup, Some(Popup::TestResults(0))));
        let replay = &self.test_batches[0];
        assert_eq!(replay.prompt, "ciallo");
        assert_eq!(replay.rows[2].text(), original);
        assert!(matches!(replay.rows[1].outcome, Some(Err(_))));
        self.draw().unwrap();
        self.click_visible(("flagResult", 3));
        assert!(self.db.read().unwrap().accounts[2].low_quality());
        self.click_visible(("readResult", 3));
        let text = self.form.as_ref().unwrap().values().unwrap().remove(0);
        assert_eq!(text.replace("\r\n", "\n"), original);
        self.dismiss();
        self.dismiss();
        assert_eq!(self.sheet, pos);
        assert!(matches!(self.popup, Some(Popup::TestHistory)));
        self.canvas.height = 768.;
        self.draw().unwrap();
        self.click_visible(("reopenTest", index));
        snapshot(self, "history-result");
        self.click_visible(("flagResult", 3));
        assert!(!self.db.read().unwrap().accounts[2].low_quality());
        self.dismiss();
        self.dismiss();
        self.tick();
        assert!(self.idle() && self.popup.is_none() && self.test_batches.is_empty());
        assert!(self.test_history.is_none());
        assert_eq!((self.page, self.filter), (1, 2));
        assert_eq!(self.selected, HashSet::from([0, 2]));

        // Old single-account records cannot be grouped or given a guessed prompt.
        self.db
            .record(&self.data.accounts[0].id, "自定义测试", "旧回复")
            .unwrap();
        self.act(("nav", 4));
        self.draw().unwrap();
        self.click_visible(("history", 0));
        let items = &self.test_history.as_ref().unwrap().items;
        assert_eq!(items.len(), 6);
        let old = items.iter().position(|r| r.prompt.is_none()).unwrap();
        self.act(("reopenTest", old));
        assert_eq!(self.test_batches[0].rows[0].text(), "旧回复");
        self.draw().unwrap();
        assert!(!self
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("copyResult", 0)));
        self.dismiss();
        self.dismiss();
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
