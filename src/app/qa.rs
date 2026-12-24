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

#[track_caller]
fn wait(a: &mut App, done: impl Fn(&App) -> bool) {
    wait_until(a, 8, done)
}

#[track_caller]
fn wait_until(a: &mut App, seconds: u64, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    loop {
        a.tick();
        if done(a) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(seconds),
            "timed out with {:?}, operations={:?}, notice={:?}",
            a.tasks.counts().collect::<Vec<_>>(),
            a.operations
                .values()
                .map(Operation::status)
                .collect::<Vec<_>>(),
            a.notice
        );
        thread::sleep(Duration::from_millis(10));
    }
}

impl App {
    /// Inject the reply at the existing worker boundary. Never start a process,
    /// use a network client or bypass the checks in apply_result.
    pub(crate) fn complete_fixture_refresh(&mut self, k: usize, leave: bool) {
        assert!(self.idle() && self.root.starts_with(std::env::temp_dir()));
        let ticket = self.queue_single_refresh(k).unwrap();
        assert_eq!(self.tasks.start().unwrap().ticket, ticket);
        if leave {
            self.go(0);
        }
        let mut account = self.data.accounts[k].clone();
        account.updated = now();
        self.response((
            ticket,
            None,
            Ok(Update {
                account,
                login_file: None,
                note: "额度已更新".into(),
                reply: None,
            }),
        ));
        assert!(self.idle() && self.ui.quota_result.is_none());
        if leave {
            assert!(self.popup.is_none());
        } else {
            assert!(self.popup == Some(Popup::QuotaUpdated(k)));
        }
    }
    pub(crate) fn verify_proxies(&mut self, snapshot: impl Fn(&mut Self, &str)) {
        use crate::proxy::Catalog;
        let yaml = "proxies:\n  - {name: 日本东京 01, type: http, server: 127.0.0.1, port: 9001}\n  - {name: 新加坡 02, type: socks5, server: 127.0.0.1, port: 9002}\n  - {name: 美国西部 03, type: vmess, server: proxy.invalid, port: 9003}";
        let saved = self.data.clone();
        self.draw().unwrap();
        self.click_visible(("nav", 6));
        assert_eq!(self.proxy_ui.tab, 2);
        self.draw().unwrap();
        self.click_visible(("proxyInspect", 0));
        assert_eq!(self.proxy_ui.tab, 0);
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
        // Reproduce an independent desktop with the same directory, but no
        // launch receipt in CodexDock. Saving settings must not touch its files.
        let home = self.data.units[0].home(&self.root);
        let data = home.join("desktop");
        fs::create_dir_all(&data).unwrap();
        let login = home.join("auth.json");
        fs::write(&login, b"offline test login").unwrap();
        let mock = crate::tests::Sandbox::new();
        fs::create_dir_all(&mock.0).unwrap();
        fs::write(mock.0.join("mock-email"), "desktop@example.com").unwrap();
        let exe = mock.0.join("ChatGPT.exe");
        fs::copy(crate::tests::fixture_cli(&mock.0), &exe).unwrap();
        let mut desktop = std::process::Command::new(exe)
            .arg("--user-data-dir")
            .arg(&data)
            .env("CODEX_HOME", &mock.0)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        assert!(self.data.units[0].profile.last_pid.is_none());
        wait(self, |_| launch::ensure_closed(&home).is_err());
        self.click_visible(("proxy", 0));
        self.draw().unwrap();
        self.click_visible(("proxyPick", 0));
        snapshot(self, "proxy-instance");
        self.click_visible(("proxySave", 0));
        assert!(
            self.popup.is_none(),
            "stopped instance rejected proxy: {}",
            self.notice
        );
        assert_eq!(self.data.units[0].proxy, Some(shared));
        assert_eq!(self.data.account_proxy(0), Some(shared));
        assert_eq!(self.db.read().unwrap().units[0].proxy, Some(shared));
        assert!(launch::ensure_closed(&home).is_err());
        assert!(desktop.try_wait().unwrap().is_none());

        // Track the same child and verify that the active route is stable
        // until exit, including a persisted change back to the default route.
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        self.data.units[0].profile.last_pid = Some(desktop.id());
        self.data.units[0].birth = launch::birth(HANDLE(desktop.as_raw_handle())).unwrap();
        self.commit().unwrap();
        self.draw().unwrap();
        self.click_visible(("proxy", 0));
        self.draw().unwrap();
        self.click_visible(("proxyPick", 1));
        self.draw().unwrap();
        self.click_visible(("proxySave", 0));
        let stored = self.db.read().unwrap();
        assert_eq!(stored.units[0].launch_proxy(), Some(dedicated));
        assert_eq!(stored.units[0].proxy, Some(shared));
        assert_eq!(stored.account_proxy(0), Some(shared));
        assert!(stored.proxy_used(shared) && stored.proxy_used(dedicated));
        assert!(self.delete_proxy(1).is_err());
        self.draw().unwrap();
        self.click_visible(("proxy", 0));
        snapshot(self, "proxy-pending");
        self.click_visible(("proxyRevert", 0));
        assert!(self.db.read().unwrap().units[0].pending_proxy.is_none());
        self.act(("proxy", 0));
        self.act(("proxyClear", 0));
        let stored = self.db.read().unwrap();
        assert_eq!(stored.units[0].launch_proxy(), None);
        assert_eq!(stored.account_proxy(0), Some(shared));
        assert!(desktop.try_wait().unwrap().is_none());
        assert_eq!(fs::read(&login).unwrap(), b"offline test login");
        fs::remove_file(login).unwrap();
        drop(desktop.stdin.take());
        assert!(desktop.wait().unwrap().success());
        self.check_processes();
        let stored = self.db.read().unwrap();
        assert!(stored.units[0].pending_proxy.is_none());
        assert_eq!(stored.account_proxy(0), None);
        self.act(("proxy", 0));
        self.act(("proxyPick", 0));
        self.act(("proxySave", 0));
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
            Job::AutoRefresh(RefreshGroup::Pool),
            Job::AutoRefresh(RefreshGroup::Running),
            Job::Redeem("demo".into()),
            message(false),
            message(true),
        ] {
            assert_eq!(lookup(self, 0, job.clone()), Some(dedicated));
            assert_eq!(lookup(self, 1, job), None);
        }
        assert_eq!(lookup(self, 0, Job::Local), None);
        assert_eq!(self.data.units[0].proxy, Some(shared));
        // Hold the two profiles so the real switch requests stay queued.
        // Route resolution must use the destination unit of each request.
        for k in [3, 6] {
            self.tasks
                .push(self.data.accounts[k].id.clone(), Job::Refresh)
                .unwrap();
            assert_eq!(self.tasks.start().unwrap().job.kind(), Kind::Refresh);
        }
        self.data.units[1].proxy = Some(dedicated);
        self.begin(0, 3, true).unwrap();
        self.begin(1, 6, true).unwrap();
        assert_eq!(lookup(self, 3, Job::Verify), Some(shared));
        assert_eq!(lookup(self, 6, Job::Verify), Some(dedicated));
        let next = self.data.proxies[2].id;
        self.data.units[0].pending_proxy = Some(crate::model::PendingProxy { node: Some(next) });
        assert_eq!(lookup(self, 3, Job::Verify), Some(next));
        assert_eq!(lookup(self, 0, Job::Refresh), Some(dedicated));
        assert!(self.proxy_action(Target::Unit(0), "proxyClear", 0).is_err());
        assert!(self
            .proxy_action(Target::Account(3), "proxyClear", 0)
            .is_err());
        self.data.accounts[3].proxy = Some(dedicated);
        assert_eq!(lookup(self, 3, Job::Verify), Some(dedicated));
        self.data.accounts[3].proxy = Some(uuid::Uuid::new_v4());
        assert!(self
            .task_route(&self.data.accounts[3], &Job::Verify)
            .is_err());
        self.data.accounts[3].proxy = None;
        self.data.units[0].pending_proxy = None;
        self.data.units[1].proxy = None;
        self.operations.clear();
        self.tasks = Tasks::default();
        self.act(("proxyTab", 0));
        snapshot(self, "proxy-library");
        self.click_visible(("proxyPath", 0));
        snapshot(self, "proxy-routing");
        self.act(("back", 0));
        assert!(!self.data.proxies[0].follow_system);
        self.act(("proxyPath", 0));
        self.act(("submit", 0));
        let db = self.db.read().unwrap();
        assert!(db.proxy_node(shared).unwrap().follow_system);
        assert!(!db.proxy_node(dedicated).unwrap().follow_system);
        assert_eq!(db.units[0].proxy, Some(shared));
        self.act(("proxyPath", 0));
        self.act(("submit", 0));
        assert!(!self.data.proxies[0].follow_system);
        self.draw().unwrap();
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
        self.act(("addSheet", 0));
        self.act(("profileField", 0));
        unsafe {
            let input = FindWindowExW(self.hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, w!("proxy-new@example.com")).unwrap();
        }
        self.act(("submit", 0));
        self.draw().unwrap();
        self.click_visible(("profileNetwork", 0));
        self.draw().unwrap();
        self.click_visible(("draftProxy", 2));
        snapshot(self, "proxy-add");
        assert_eq!(self.inspector.contact.email, "proxy-new@example.com");
        assert_eq!(self.inspector.network, Some(dedicated));
        self.click_visible(("saveContacts", 0));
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
                test: (!wake).then(|| TestSettings::new("test", "high").unwrap()),
            }
        }
    }

    pub(crate) fn click_visible(&mut self, action: Action) {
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

    pub(crate) fn verify_skydive(&mut self, snapshot: impl Fn(&mut Self, &str)) {
        use codexdock_core::skydive::{Trial, ENDS_AT};

        let saved = self.data.clone();
        let original_layout = self.cards_view;
        // Binding and display order must not be used as account indices.
        self.data.accounts.swap(0, 2);
        let accounts = &mut self.data.accounts;
        accounts[0].contact.plan = "Pro".into();
        accounts[1].skydive = Some(Trial {
            remaining: 100.,
            minutes: 60,
            exhausted: false,
            reset_at: None,
            will_reset: Some(true),
        });
        accounts[2].skydive = Some(Trial {
            remaining: 82.,
            minutes: 49,
            exhausted: false,
            reset_at: Some(now() + 3600),
            will_reset: Some(true),
        });
        let refresh = ("refreshOne", 2);
        self.go(0);
        snapshot(self, "skydive-workspace");
        self.click_visible(("detail", 0));
        assert_eq!(self.data.account(0), Some(2));
        snapshot(self, "detail-quota");
        for action in [
            ("profileSheet", 2),
            ("unitMenu", 0),
            ("pick", 0),
            ("unitSheet", 0),
            ("editClient", 0),
            ("editFolder", 0),
            ("usageDetail", 2),
        ] {
            self.click_visible(action);
            assert!(self.form.is_some() || self.popup.is_some(), "{action:?}");
            if action.0 == "profileSheet" {
                assert!(
                    self.popup == Some(Popup::Inspector)
                        && self.inspector.current(&self.data).unwrap() == 2
                );
            } else if action.0 == "usageDetail" {
                assert!(matches!(self.popup, Some(Popup::AccountUsage(0, 2))));
                snapshot(self, "detail-usage");
                self.click_visible(("back", 0));
                assert!(self.popup.is_none());
            }
            assert_eq!(
                (self.page, self.scope, self.ui.tab),
                (workbench::DETAIL, Some(0), 0)
            );
            self.dismiss();
            self.draw().unwrap();
        }
        assert!(self
            .canvas
            .hits
            .iter()
            .any(|(_, k)| *k == ("refreshUnit", 0)));
        for tab in [1, 3, 2, 0] {
            self.click_visible(("detailTab", tab));
            snapshot(self, &format!("instance-tab-{tab}"));
            if tab == 2 {
                self.click_visible(("openRule", 1));
                self.draw().unwrap();
                assert!(self.popup == Some(Popup::RuleEditor));
                self.click_visible(("back", 0));
                assert!(self.ui.rule_edit.is_none() && self.scope == Some(0));
                self.draw().unwrap();
                for key in [
                    "recoveryLog",
                    "checkSession",
                    "batchLast",
                    "viewCandidates",
                    "pick",
                ] {
                    assert!(
                        self.canvas
                            .hits
                            .iter()
                            .any(|(_, action)| *action == (key, 0)),
                        "{key}"
                    );
                }
            }
            assert_eq!(
                (self.page, self.scope, self.ui.tab),
                (workbench::DETAIL, Some(0), tab)
            );
        }
        self.click_visible(("unitMenu", 0));
        snapshot(self, "instance-menu");
        self.click_visible(("detailProxy", 0));
        assert_eq!(self.ui.tab, 3);
        assert_eq!(self.scope, Some(0));
        for (page, cards, name) in [(1, true, "skydive-cards"), (1, false, "skydive-list")] {
            self.go(page);
            self.cards_view = cards;
            snapshot(self, name);
            let button = |key| self.canvas.hits.iter().find(|(_, act)| *act == key);
            assert!(button(("refreshOne", 0)).is_none());
            if now() < ENDS_AT {
                let &(r, _) = button(refresh).unwrap();
                assert_eq!(
                    self.canvas.which(r.0 + r.2 / 2., r.1 + r.3 / 2.),
                    Some(refresh)
                );
            } else {
                assert!(button(refresh).is_none());
            }
        }
        // The offline CLI returns ordinary limits but has no Skydive login.
        // Both refresh paths must discard old trial readings without invalidating the account.
        let cli = self.cli.replace(crate::tests::fixture_cli(&self.root));
        for account in &self.data.accounts[1..=2] {
            let home = account.home(&self.root);
            fs::create_dir_all(&home).unwrap();
            fs::write(home.join("mock-email"), &account.contact.email).unwrap();
        }
        if now() < ENDS_AT {
            self.click_visible(refresh);
        } else {
            self.act(refresh);
        }
        assert!(self
            .tasks
            .contains(Kind::Refresh, &self.data.accounts[2].id));
        self.draw().unwrap();
        assert!(!self.canvas.hits.iter().any(|(_, act)| *act == refresh));
        wait(self, App::idle);
        assert!(self.data.accounts[1].skydive.is_some());
        assert!(self.data.accounts[2].skydive.is_none());
        self.enqueue(1, Job::AutoRefresh(RefreshGroup::Pool));
        wait(self, App::idle);
        let stored = self.db.read().unwrap();
        for (i, weekly) in [91, 91, 66].into_iter().enumerate() {
            let account = &stored.accounts[stored.account(i).unwrap()];
            assert!(account.active() && account.skydive.is_none());
            assert_eq!(account.limit(true).unwrap().0, weekly);
        }
        self.cli = cli;
        self.cards_view = original_layout;
        self.data = saved;
        self.commit().unwrap();
        self.notice.clear();
        self.go(0);
    }

    pub(crate) fn verify_library_filters(&mut self, snapshot: impl Fn(&mut Self, &str)) {
        let accounts = self.data.accounts.clone();
        let at = now();
        let today = chrono::Local::now().date_naive();
        for (i, a) in self.data.accounts.iter_mut().enumerate() {
            let q = a.quota.as_mut().unwrap();
            if i != 7 {
                q.hourly_reset_time = Some(at + (8 - i as i64) * 2020 - 1);
            }
            q.weekly_reset_time = Some(at + (i as i64 + 1) * 77700);
            a.contact.until = (today + chrono::Duration::days(20 + i as i64)).to_string();
            a.updated = at - i as i64 * 106;
        }
        for k in [3, 5, 6] {
            self.data.accounts[k].contact.tags.push("工作".into());
        }
        let first = |a: &App| {
            a.canvas
                .hits
                .iter()
                .find_map(|(_, (key, k))| (*key == "accountProxy").then_some(*k))
                .unwrap()
        };
        let filter = |a: &mut App, quality: Option<usize>, order: usize| {
            a.draw().unwrap();
            if let Some(k) = quality {
                a.click_visible(("quality", k));
                assert!(a.popup.is_none());
                a.draw().unwrap();
            }
            a.click_visible(("libraryField", 2));
            a.draw().unwrap();
            a.click_visible(("libraryChoice", order));
            assert!(a.popup.is_none());
            a.draw().unwrap();
        };
        self.go(1);
        self.draw().unwrap();
        assert!(self.library_shortcut(0x31, false));
        assert_eq!(self.visible_accounts(), [5]);
        assert!(self.library_shortcut(0x31, true));
        assert_eq!(self.visible_accounts(), [5]);
        assert!(self.library_shortcut(0x31, false));
        assert_eq!(self.visible_accounts().len(), accounts.len());
        filter(self, Some(2), 0);
        assert_eq!(self.visible_accounts(), [0, 1, 2, 3, 4, 6, 7, 8]);
        filter(self, None, 1);
        snapshot(self, "library-countdown");
        assert_eq!(first(self), 6);
        self.click_visible(("layout", 1));
        self.draw().unwrap();
        self.click_visible(("select", 6));
        snapshot(self, "library-countdown-list");
        assert_eq!(first(self), 6);
        filter(self, None, 2);
        self.draw().unwrap();
        assert_eq!(first(self), 0);
        assert_eq!(self.selected, HashSet::from([6]));
        self.click_visible(("filter", 2));
        assert!(self.selected.is_empty());
        self.draw().unwrap();
        self.click_visible(("libraryField", 1));
        self.draw().unwrap();
        let tag = self
            .ui
            .library_choices
            .labels
            .iter()
            .position(|s| s == "工作")
            .unwrap();
        assert!(!self.ui.library_choices.labels.iter().any(|s| s == "降智"));
        self.click_visible(("libraryChoice", tag));
        assert_eq!(self.visible_accounts(), [3, 6]);
        self.draw().unwrap();
        assert_eq!(first(self), 3);
        self.click_visible(("all", 0));
        assert_eq!(self.batch(), [3, 6]);
        filter(self, Some(1), 0);
        assert_eq!(self.visible_accounts(), [5]);
        self.click_visible(("filter", 1));
        self.draw().unwrap();
        assert!(self.visible_accounts().is_empty());
        self.click_visible(("clearFilters", 0));
        assert_eq!(self.visible_accounts().len(), accounts.len());
        self.draw().unwrap();
        self.click_visible(("layout", 2));
        assert!(self.library_details && !self.cards_view);
        snapshot(self, "detailed-list");
        self.click_visible(("searchAccounts", 0));
        assert_eq!(self.form.as_ref().unwrap().key.0, "searchAccounts");
        assert!(!self.library_shortcut(0x32, false));
        self.dismiss();
        self.selected.insert(1);
        self.submit(
            ("searchAccounts", 0),
            vec![accounts[0].contact.email.clone()],
        )
        .unwrap();
        assert!(self.selected.is_empty());
        assert_eq!(self.visible_accounts(), [0]);
        self.draw().unwrap();
        self.click_visible(("clearAccounts", 0));
        self.click_visible(("layout", 0));
        assert!(!self.library_details && self.cards_view);
        self.draw().unwrap();
        assert_eq!(first(self), 0);
        self.data.accounts[0]
            .quota
            .as_mut()
            .unwrap()
            .weekly_percentage = 0;
        self.data.accounts[1]
            .quota
            .as_mut()
            .unwrap()
            .hourly_reset_time = Some(at - 1);
        self.data.accounts[1].updated = at - 86400;
        self.data.accounts[2].quota = None;
        self.data.accounts[2].updated = 0;
        snapshot(self, "library-reset-states");
        filter(self, Some(1), 0);
        assert_eq!(self.visible_accounts(), [5]);
        filter(self, Some(1), 0);
        assert_eq!(self.visible_accounts().len(), accounts.len());
        self.draw().unwrap();
        self.click_visible(("quality", 1));
        assert_eq!(self.visible_accounts(), [5]);
        filter(self, Some(2), 0);
        assert_eq!(self.visible_accounts().len(), accounts.len() - 1);
        self.data.accounts = accounts;
        self.go(0);
    }

    pub(crate) fn verify_rules(&mut self, snapshot: impl Fn(&mut Self, &str)) {
        let has = |a: &App, action: Action| a.canvas.hits.iter().any(|(_, k)| *k == action);
        for key in [
            "checkAllSessions",
            "openRule",
            "recoveryLog",
            "viewCandidates",
        ] {
            assert!(has(self, (key, 0)), "missing recovery board action {key}");
        }
        self.click_visible(("checkAllSessions", 0));
        wait(self, |a| !a.ui.loading);
        assert!(self.popup == Some(Popup::SessionScan));
        snapshot(self, "scan-complete");
        self.click_visible(("back", 0));
        self.draw().unwrap();
        assert!(self.ui.recovery_checked && self.scope.is_none() && self.idle());
        self.click_visible(("openRule", 1));
        self.draw().unwrap();
        let before = self.data.units[0].custom.clone();
        self.click_visible(("draftMode", 4));
        self.draw().unwrap();
        assert!(!has(self, ("saveRule", 0)));
        assert!(self.handle(("saveRule", 0)).is_err());
        self.click_visible(("ruleConsent", 0));
        self.draw().unwrap();
        assert!(has(self, ("saveRule", 0)));
        self.click_visible(("interrupt", 0));
        self.draw().unwrap();
        assert!(!has(self, ("saveRule", 0)));
        self.click_visible(("draftLimit", 0));
        assert!(self.form.is_some());
        assert!(self
            .submit(("draftLimit", 0), vec!["100".into(), "50".into()])
            .is_err());
        self.submit(("draftLimit", 0), vec!["6".into(), "12".into()])
            .unwrap();
        self.dismiss();
        assert_eq!(self.ui.rule_edit.as_ref().unwrap().rule.hourly, 6);
        self.draw().unwrap();
        self.click_visible(("draftPrompt", 0));
        self.act(("back", 0));
        assert!(self.popup == Some(Popup::RuleEditor));
        self.act(("back", 0));
        assert!(
            self.popup.is_none()
                && self.ui.rule_edit.is_none()
                && self.data.units[0].custom == before
        );
        self.draw().unwrap();
        self.click_visible(("openRule", 1));
        self.draw().unwrap();
        self.click_visible(("draftMode", 2));
        self.draw().unwrap();
        self.click_visible(("saveRule", 0));
        assert!(
            self.data.rule(0).quota_alert && !self.data.rule(0).auto_resume && self.scope.is_none()
        );
        self.draw().unwrap();
        self.click_visible(("openRule", 1));
        self.draw().unwrap();
        self.click_visible(("draftMode", 0));
        self.draw().unwrap();
        self.click_visible(("saveRule", 0));
        assert!(self.data.units[0].custom.is_none());
        self.draw().unwrap();
        self.click_visible(("openRule", 1));
        self.draw().unwrap();
        self.click_visible(("back", 0));
        self.draw().unwrap();
        assert!(
            self.ui.recovery_checked && self.scope.is_none() && has(self, ("checkAllSessions", 0))
        );
        self.click_visible(("openRule", 0));
        self.draw().unwrap();
        assert!(!has(self, ("draftMode", 0)));
        self.click_visible(("draftMode", 4));
        snapshot(self, "recovery-global-rules");
        for key in [
            "draftLimit",
            "draftPrompt",
            "copyRulePrompt",
            "parallel",
            "serial",
            "interrupt",
            "ruleConsent",
        ] {
            assert!(has(self, (key, 0)), "{key}");
        }
        self.click_visible(("back", 0));
        self.draw().unwrap();
        for key in ["refresh", "recoveryLog", "viewCandidates"] {
            assert!(has(self, (key, 0)), "{key}");
        }
        let save_mode = |app: &mut App, target, mode| {
            app.act(("openRule", target));
            app.draw().unwrap();
            app.click_visible(("draftMode", mode));
            app.draw().unwrap();
            if has(app, ("ruleConsent", 0)) {
                app.click_visible(("ruleConsent", 0));
                app.draw().unwrap();
            }
            app.click_visible(("saveRule", 0));
            assert!(app.popup.is_none());
        };
        assert_eq!(self.data.available(0), [7, 8, 6, 3]);
        self.click_visible(("checkSession", 0));
        wait(self, |a| a.session_check.is_none());
        assert!(self.session_preview.is_none() && self.idle());
        snapshot(self, "automation-no-session");
        self.click_visible(("back", 0));
        save_mode(self, 0, 3);
        self.notice.clear();
        let previous = self.data.units.clone();
        self.data.units[0].profile.last_pid = Some(12000);
        self.data.units[1].profile.last_pid = Some(12001);
        self.data.units[1].last_recovery = Some(RecoveryRecord {
            at: now() - 30,
            turn: uuid::Uuid::new_v4(),
            result: RecoveryResult::Completed,
        });
        snapshot(self, "automation-active");
        self.data.units = previous;
        self.click_visible(("recoveryLog", 0));
        assert!(self.recovery_log.is_empty());
        snapshot(self, "recovery-empty");
        let mut log = String::new();
        for (second, event) in [
            "trigger unit=2 run=42 定时刷新 · 5 小时剩余 0%（阈值 5%） · 周剩余 42%（阈值 10%）",
            "candidate unit=2 run=42 开始核验备用账号 · 核验任务 #43 · 5 小时 94% · 周 82%",
            "verified unit=2 run=42 备用账号身份和额度复核通过 · 5 小时 94% · 周 82%",
            "session unit=2 run=42 检查桌面版当前本地会话和同一实例的其他会话",
            "close unit=2 run=42 确认任务因额度中断，准备关闭原实例",
            "switch unit=2 run=42 已切换到核验通过的备用账号",
            "prompt unit=2 run=42 续跑提示词已交给 CLI，等待确认原会话",
            "resume unit=2 run=42 已核对原会话，等待本轮任务完成",
            "resumed unit=2 run=42 原会话本轮任务已完成",
            "restart unit=2 run=42 正在重新打开桌面版实例",
            "reopened unit=2 run=42 实例已重新打开 · 已换号并续跑完成",
            "trigger unit=1 run=46 定时刷新 · 5 小时剩余 0%（阈值 5%） · 周剩余 65%（阈值 10%）",
            "candidate unit=1 run=46 开始核验备用账号 · 核验任务 #47 · 5 小时 96% · 周 86%",
            "verified unit=1 run=46 备用账号身份和额度复核通过 · 5 小时 96% · 周 86%",
            "session unit=1 run=46 检查桌面版当前本地会话和同一实例的其他会话",
            "skip unit=1 run=46 其他会话也因额度中断，本轮未换号",
        ]
        .iter()
        .enumerate()
        {
            log.push_str(&format!(
                "2026-12-18T10:21:{second:02}.000+08:00 v0.4.14 pid=51 recovery.{event}\r\n"
            ));
        }
        fs::write(self.root.join("logs/CodexDock.recovery.log"), log).unwrap();
        self.click_visible(("recoveryLog", 0));
        snapshot(self, "recovery-log");
        assert_eq!(self.recovery_log.len(), 2);
        assert!(
            self.recovery_log[0].message.contains("阈值")
                && self.recovery_log[0].message.contains("未换号")
        );
        self.click_visible(("logRun", 0));
        assert_eq!(self.recovery_log.len(), 5);
        snapshot(self, "log-run");
        self.click_visible(("unfilterLog", 0));
        self.draw().unwrap();
        self.click_visible(("logMode", 0));
        snapshot(self, "recovery-details");
        assert_eq!(self.recovery_log.len(), 16);
        assert!(self.sheet_end > 0. && has(self, ("exportLog", 0)));
        self.scroll_by(1000.);
        snapshot(self, "recovery-log-scrolled");
        self.click_visible(("back", 0));
        assert!(self.recovery_log.is_empty());
        self.detail(0, 2).unwrap();
        self.draw().unwrap();
        self.click_visible(("recoveryLog", 0));
        assert_eq!(self.recovery_log.len(), 1);
        assert!(self.recovery_log.iter().all(|e| e.unit == 1));
        self.dismiss();
        self.go(2);
        save_mode(self, 0, 1);
        assert!(!self.data.global.auto_resume && !self.data.global.quota_alert);
        self.act(("viewCandidates", 0));
        let contents = self.form.as_ref().unwrap().values().unwrap();
        for (k, a) in self.data.accounts.iter().enumerate() {
            assert_eq!(
                contents[0].contains(&a.contact.email),
                [3, 6, 7, 8].contains(&k)
            );
        }
        self.dismiss();
        self.detail(0, 2).unwrap();
        self.draw().unwrap();
        assert!(has(self, ("pick", 0)));
        save_mode(self, 1, 2);
        assert!(self.data.rule(0).quota_alert && !self.data.global.quota_alert);
        self.act(("openRule", 1));
        self.act(("draftMode", 3));
        self.act(("draftLimit", 0));
        let mut values = self.form.as_ref().unwrap().values().unwrap();
        values[0] = "76".into();
        values[1] = "66".into();
        self.submit(("draftLimit", 0), values).unwrap();
        self.dismiss();
        self.act(("draftPrompt", 0));
        assert!(self
            .submit(("draftPrompt", 0), vec![String::new()])
            .is_err());
        self.submit(("draftPrompt", 0), vec!["继续检查上次的测试结果".into()])
            .unwrap();
        self.dismiss();
        assert!(!self.data.rule(0).auto_resume);
        snapshot(self, "automation-confirm");
        assert!(!has(self, ("saveRule", 0)));
        self.click_visible(("ruleConsent", 0));
        self.draw().unwrap();
        self.click_visible(("saveRule", 0));
        assert!(self.data.rule(0).auto_resume && !self.data.global.auto_resume);
        self.notice.clear();
        snapshot(self, "automation-instance");
        assert!(has(self, ("openRule", 1)) && !has(self, ("pick", 1)));
        assert!(self.data.rule(0).hit(&self.data.accounts[0]));
        assert_eq!(self.data.global.hourly, 5);
        let saved = Store::open(&self.root).unwrap().read().unwrap();
        assert_eq!(saved.rule(0).prompt, "继续检查上次的测试结果");
        assert!(saved.rule(0).auto_resume && !saved.global.auto_resume);
        assert!(saved.available(0).is_empty() && !saved.available(1).is_empty());
        self.click_visible(("viewCandidates", 0));
        assert_eq!(self.form.as_ref().unwrap().values().unwrap()[0], "");
        self.dismiss();
        self.detail(1, 2).unwrap();
        self.draw().unwrap();
        assert!(!has(self, ("pick", 0)) && has(self, ("pick", 1)));
        self.click_visible(("pick", 1));
        assert!(matches!(self.popup, Some(Popup::Pick(1))));
        self.dismiss();
        self.detail(0, 2).unwrap();
        save_mode(self, 1, 0);
        assert!(
            self.data.units[0].custom.is_none()
                && !self.data.rule(0).quota_alert
                && !self.data.rule(0).auto_resume
        );
        assert_eq!(self.data.rule(0).prompt, self.data.global.prompt);
        self.go(2);
        let original = self.data.global.clone();
        self.act(("openRule", 0));
        self.act(("draftMode", 4));
        assert_eq!(self.data.global, original);
        snapshot(self, "multi-options");
        self.click_visible(("serial", 0));
        snapshot(self, "multi-options-serial");
        self.click_visible(("parallel", 0));
        self.draw().unwrap();
        self.click_visible(("ruleConsent", 0));
        self.draw().unwrap();
        self.click_visible(("saveRule", 0));
        assert_eq!(self.data.global.parallel, 4);
        assert!(
            self.data.global.serial_directory
                && !self.data.global.allow_interrupt
                && self.data.global.multi
        );
        assert_eq!(self.data.available(0), [7, 8, 6, 3]);
        self.notice.clear();
        snapshot(self, "multi-settings");
        self.act(("batchLast", 0));
        wait(self, |a| a.batch_view.lock().unwrap().done);
        {
            use launch::batch::{Row, Stage::*};
            let mut v = self.batch_view.lock().unwrap();
            v.history = false;
            v.active = true;
            v.dispatching = true;
            v.batch = 13809;
            v.note = launch::batch::PROGRESS_NOTE;
            for (j, (project, title, stage)) in [
                ("商城前端", "修复购物车数量更新", Running),
                ("商城前端", "补充下单测试", Queued),
                ("订单服务", "核对退款逻辑", Done),
                ("订单服务", "检查接口兼容性", Waiting),
                ("数据报表", "修正日报汇总", Unknown),
            ]
            .into_iter()
            .enumerate()
            {
                let mut row = Row::default();
                row.id = uuid::Uuid::new_v4();
                row.dir = PathBuf::from("C:\\Projects").join(project);
                row.title = title.into();
                row.stage = stage;
                row.project_no = j / 2 + 1;
                row.number = j + 1;
                v.rows.push(row);
            }
        }
        let mut rest = self.batch_view.lock().unwrap().rows.split_off(1);
        snapshot(self, "multi-restored");
        assert!(has(self, ("stopRow", 0)) && !has(self, ("pauseBatch", 0)));
        {
            use launch::threads::{Status, Thread};
            let mut v = self.batch_view.lock().unwrap();
            let mut row = rest[0].clone();
            row.stage = launch::batch::Stage::Finished;
            v.observe(Some(&[Thread {
                id: row.id,
                turn: Some(uuid::Uuid::new_v4()),
                title: row.title.clone(),
                directory: Default::default(),
                project: row.project_name(),
                updated: now(),
                status: Status::Running,
            }]));
            v.rows.push(row);
            assert_eq!(v.display_progress().running, 2);
        }
        snapshot(self, "multi-follow-up");
        assert!(has(self, ("stopRow", 0)) && !has(self, ("stopRow", 1)));
        {
            let mut v = self.batch_view.lock().unwrap();
            v.rows.pop();
            v.observe(Some(&[]));
            let queued = rest.remove(0);
            v.waits
                .insert(queued.id, launch::batch::QueueWait::SameDirectory(1));
            v.rows.push(queued);
        }
        snapshot(self, "multi-queue-directory");
        assert!(has(self, ("stopRow", 1)) && has(self, ("pauseBatch", 0)));
        self.batch_view.lock().unwrap().rows.extend(rest);
        snapshot(self, "multi-progress");
        self.click_visible(("pauseBatch", 0));
        snapshot(self, "multi-queue-paused");
        self.click_visible(("stopRow", 0));
        assert!(self.batch_view.lock().unwrap().paused);
        assert_eq!(self.batch_view.lock().unwrap().stop.len(), 1);
        self.click_visible(("rowLog", 0));
        assert!(self.log_filter.is_some());
        self.dismiss();
        self.data.global = original;
        self.commit().unwrap();
        assert!(self.idle());
    }

    fn use_fixture_cli(&mut self) {
        self.cli = Some(crate::tests::fixture_cli(&self.root));
        self.callbacks.mock_exchange = Some(|email| {
            use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
            use serde_json::json;
            assert!(email.ends_with("@example.com"));
            let payload =
                json!({"email":email, "https://api.openai.com/auth":{"chatgpt_account_id":email}});
            let token = format!(
                "fixture.{}.test",
                URL_SAFE_NO_PAD.encode(payload.to_string())
            );
            json!({"id_token":token, "access_token":token, "refresh_token":"offline"})
        });
    }
    fn auth_window(&self, k: usize) -> &panels::AuthWindow {
        self.authorizations[&self.data.accounts[k].id]
            .window
            .as_ref()
            .unwrap()
    }
    fn auth_hwnd(&self, k: usize) -> HWND {
        self.auth_window(k).panel.hwnd
    }
    fn callback_for(&self, k: usize) -> Option<String> {
        let account = &self.data.accounts[k];
        self.authorizations
            .get(&account.id)?
            .login
            .test_callback(&account.contact.email)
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
        self.act(("importSheet", 0));
        self.act(("importMode", 1));
        self.act(("pickSource", 0));
        let fill = |hwnd, s: &str| unsafe {
            let input = FindWindowExW(hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, &HSTRING::from(s)).unwrap();
        };
        fill(
            self.hwnd,
            "demo@example.com----demo-pass----GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
        );
        self.act(("submit", 0));
        self.act(("reviewImport", 0));
        self.act(("applyImport", 0));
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
        let auth = self.auth_hwnd(3);
        assert_ne!(self.hwnd, auth);
        assert!(self.form.is_none() && self.popup.is_none());
        self.draw().unwrap();
        self.click_visible(("nav", 0));
        assert_eq!(self.page, 0);
        self.act(("interval", 0));
        self.dismiss();
        assert_eq!(self.auth_hwnd(3), auth);
        let ready = |a: &mut App| {
            let t = Instant::now();
            loop {
                a.tick();
                a.paint_panel(a.auth_hwnd(3));
                if a.auth_window(3)
                    .panel
                    .canvas
                    .hits
                    .iter()
                    .any(|(_, k)| k.0 == "copyUrl")
                {
                    break;
                }
                assert!(t.elapsed() < Duration::from_secs(4), "missing login link");
                thread::sleep(Duration::from_millis(20));
            }
        };
        ready(self);
        if std::env::var_os("CODEXDOCK_TEST_IMAGES").is_some() {
            // Draw only the dummy account, before any callback has been entered.
            let auth = &self.authorizations[&self.data.accounts[3].id];
            assert_eq!(self.data.accounts[3].contact.email, "demo@example.com");
            self.canvas.start();
            self.canvas.fill(
                auth.window.as_ref().unwrap().form.rect,
                crate::paint::PAPER,
                0.,
            );
            auth.login
                .draw(&auth.window.as_ref().unwrap().form, &mut self.canvas);
            self.canvas.finish().unwrap();
            snapshot(self, "authorization");
        }
        self.draw().unwrap();
        assert!(!self.canvas.hits.iter().any(|(_, k)| k.0 == "copyUrl"));
        // Capture the exact text sent by each button in the hidden EDIT control
        // instead of replacing the user's interactive clipboard.
        for key in ["copyEmail", "copyPassword", "copyCode", "copyUrl"] {
            let a = self
                .authorizations
                .get_mut(&self.data.accounts[3].id)
                .unwrap();
            let f = &mut a.window.as_mut().unwrap().form;
            a.login
                .handle(key, f, |s| {
                    fill(auth, s);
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
                        && value.contains("code_challenge_method=S256")
                        && value.contains("&state=")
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
            assert!(
                self.auth_window(3)
                    .panel
                    .canvas
                    .hits
                    .iter()
                    .any(|(_, k)| k.0 == key),
                "{key}"
            );
        }
        assert_eq!(
            self.auth_window(3)
                .panel
                .canvas
                .hits
                .iter()
                .filter(|(_, a)| a.0 == "back")
                .count(),
            1
        );
        self.panel_action(auth, "hideAuth");
        assert!(self.authorizations[&self.data.accounts[3].id]
            .window
            .is_none());
        for (k, page) in [(1, 3), (2, 4)] {
            fs::write(homes[k].join("hold"), "").unwrap();
            self.act(("nav", page));
            if page == 4 {
                self.draw().unwrap();
                self.click_visible(("selectUnflagged", 0));
                assert_eq!(self.selected, HashSet::from([0, 1, 2]));
                self.click_visible(("selectFlagged", 0));
                assert!(self.selected.is_empty());
                self.click_visible(("mode", 0));
            }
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
        let wake = fs::read_to_string(homes[1].join("exec.args")).unwrap();
        assert!(!wake.contains("--model") && !wake.contains("model_reasoning_effort"));
        let args = fs::read_to_string(homes[2].join("exec.args")).unwrap();
        assert!(args.ends_with("--model\ngpt-6.3-astra\n-c\nmodel_reasoning_effort=\"max\"\n-"));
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
        let pids: HashSet<_> = (0..3).map(pid).collect();
        assert_eq!(pids.len(), 3);
        assert!(self.callback_for(3).is_some());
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
        self.panel_action(self.auth_hwnd(3), "back");
        assert!(self.authorizations.is_empty());
        wait(self, |a| !a.tasks.busy(&a.data.accounts[3].id));
        assert!(!homes[3].join("auth.json").exists());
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
        // A refresh started before the user marked this account.
        self.act(("nav", 4));
        self.draw().unwrap();
        let before = now();
        self.click_visible(("flag", 0));
        let marked_at = self.data.accounts[0].low_quality_at.unwrap();
        assert!((before..=now()).contains(&marked_at));
        fs::remove_file(homes[0].join("hold-read")).unwrap();
        wait(self, |a| a.idle());
        assert_eq!(self.data.accounts[0].limit(false).unwrap().0, 100);
        assert_eq!(
            self.db.read().unwrap().accounts[0].low_quality_at,
            Some(marked_at)
        );
        self.draw().unwrap();
        self.click_visible(("flag", 0));
        assert!(self.db.read().unwrap().accounts[0].low_quality_at.is_none());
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
        self.act(("login", 3));
        ready(self);
        self.authorizations[&self.data.accounts[3].id]
            .login
            .simulate_denial();
        wait(self, |a| a.idle());
        assert!(!self.authorizations[&self.data.accounts[3].id]
            .login
            .failure
            .is_empty());
        self.paint_panel(self.auth_hwnd(3));
        assert!(self
            .auth_window(3)
            .panel
            .canvas
            .hits
            .iter()
            .any(|(_, k)| k.0 == "retryAuth"));
        self.panel_action(self.auth_hwnd(3), "retryAuth");
        ready(self);
        let callback = self.callback_for(3).unwrap();
        let auth = self.auth_hwnd(3);
        fill(auth, &callback.replace("state=", "state=previous"));
        self.panel_action(auth, "submit");
        assert!(self.auth_window(3).form.error.contains("不属于本次"));
        fill(auth, &callback);
        self.act(("showAuth", 0));
        assert_eq!(self.auth_hwnd(3), auth);
        assert_eq!(self.auth_window(3).form.values().unwrap(), [callback]);
        self.act(("interval", 0));
        let settings = self.form.as_ref().unwrap().values().unwrap();
        fs::write(homes[3].join("hold-quota"), "").unwrap();
        self.panel_action(auth, "submit");
        wait(self, |_| homes[3].join("quota.pid").exists());
        assert!(homes[3].join("auth.json").exists());
        assert!(self
            .tasks
            .contains(Kind::Refresh, &self.data.accounts[3].id));
        assert!(self.data.accounts[3].active() && self.authorizations.is_empty());
        assert_eq!(settings, self.form.as_ref().unwrap().values().unwrap());
        self.dismiss();
        fs::remove_file(homes[3].join("hold-quota")).unwrap();
        wait(self, |a| a.idle());
        assert!(
            self.data.accounts[3].active() && self.form.is_none() && self.authorizations.is_empty()
        );
        assert_eq!(self.data.accounts[3].limit(true).unwrap().0, 91);
        self.act(("login", 3));
        ready(self);
        self.last_pool_sync = now() - self.data.refresh - 1;
        self.last_tick = 0;
        self.tick();
        assert_eq!(self.tasks.list(Kind::Refresh).count(), 3);
        self.panel_action(self.auth_hwnd(3), "back");
        wait(self, |a| a.idle());
        self.act(("login", 3));
        self.panel_action(self.auth_hwnd(3), "back"); // Cancel before the link is ready.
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
        let before = now();
        self.click_visible(("flagResult", 1));
        assert!(matches!(self.popup, Some(Popup::TestResults(1))));
        assert!(self.data.accounts[2].low_quality() && !self.data.accounts[0].low_quality());
        assert!(!self.data.available(0).contains(&2));
        let saved = self.db.read().unwrap();
        assert!(saved.accounts[2].low_quality());
        assert!((before..=now()).contains(&saved.accounts[2].low_quality_at.unwrap()));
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
        assert_eq!(self.previews.comparison, Some(0));
        snapshot(self, "test-comparison");
        self.click_visible(("resultList", 0));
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
        let rect = self.form.as_ref().unwrap().rect;
        assert_eq!((rect.2, rect.3), (794., 566.));
        assert!(self
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("copyResult", 3)));
        self.click_visible(("flagResult", 3));
        assert!(!self.db.read().unwrap().accounts[2].low_quality());
        assert!(self.data.accounts[2].low_quality_at.is_none());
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
        self.act(("send", 0));
        unsafe {
            let input = FindWindowExW(self.hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, &HSTRING::from(prompt)).unwrap();
        }
        self.act(("submit", 0));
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
        let draft = self.ui.composer.as_ref().unwrap();
        assert_eq!(draft.prompt(), "ciallo");
        assert_eq!(draft.selected.len(), 2);
        assert_eq!(self.compose_rows(draft), vec![0, 2]);
        snapshot(self, "library-prompt");
        self.click_visible(("editTask", 0));
        let form = self.form.as_ref().unwrap();
        assert_eq!(form.values().unwrap(), ["ciallo"]);
        let default = TestSettings::new("gpt-6.3-astra", "max").unwrap();
        assert_eq!(form.test_settings().unwrap(), default);
        snapshot(self, "library-prompt-edit");
        let picker = unsafe { FindWindowExW(self.hwnd, None, w!("ComboBox"), None).unwrap() };
        unsafe {
            use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
            SendMessageW(picker, CB_SETCURSEL, WPARAM(1), LPARAM(0));
        }
        self.form.as_mut().unwrap().model_selected(picker);
        assert_eq!(
            self.form.as_ref().unwrap().test_settings().unwrap().effort,
            "medium"
        );
        self.click_visible(("testEffort", 3));
        unsafe {
            let input = FindWindowExW(self.hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, w!("我的提示词")).unwrap();
        }
        self.act(("submit", 0));
        assert!(self.form.is_none());
        self.act(("composeMode", 1));
        let draft = self.ui.composer.as_ref().unwrap();
        assert_eq!(draft.settings.effort, "xhigh");
        assert_eq!(draft.prompt(), PELICAN);
        self.act(("composeMode", 0));
        assert_eq!(self.ui.composer.as_ref().unwrap().prompt(), "我的提示词");
        self.act(("reviewTask", 0));
        assert!(self.ui.composer.as_ref().unwrap().confirming);
        self.data.accounts[1].access = Access::Verified;
        self.act(("dispatchTask", 0));
        assert!(self.notice.contains("已变化") && self.idle());
        self.dismiss();
        self.data.accounts[1].access = Access::Pending;
        self.act(("layout", 0));
        snapshot(self, "library-selection");
        self.click_visible(("libraryTest", 0));
        self.draw().unwrap();
        self.click_visible(("editTask", 0));
        assert_eq!(
            self.form.as_ref().unwrap().test_settings().unwrap(),
            default
        );
        let picker = unsafe { FindWindowExW(self.hwnd, None, w!("ComboBox"), None).unwrap() };
        unsafe { SetWindowTextW(picker, w!("  ")).unwrap() };
        self.act(("submit", 0));
        assert!(self.form.as_ref().unwrap().error.contains("模型") && self.idle());
        unsafe { SetWindowTextW(picker, w!("custom-model")).unwrap() };
        self.draw().unwrap();
        self.click_visible(("testEffort", 2));
        self.draw().unwrap();
        self.click_visible(("submit", 0));
        self.draw().unwrap();
        self.click_visible(("reviewTask", 0));
        self.draw().unwrap();
        self.click_visible(("dispatchTask", 0));
        wait(self, |a| a.idle());
        assert!(matches!(self.popup, Some(Popup::TestResults(0))));
        assert_eq!(self.page, 1);
        assert_eq!(self.selected, HashSet::from([0, 1, 2]));
        let batch = &self.test_batches[0];
        assert_eq!(batch.rows.len(), 2);
        assert_eq!(batch.label, "自定义测试");
        assert_eq!(
            batch.settings,
            Some(TestSettings::new("custom-model", "high").unwrap())
        );
        for (i, k) in [0, 2].into_iter().enumerate() {
            let args = fs::read_to_string(homes[k].join("exec.args")).unwrap();
            assert!(args.ends_with("--model\ncustom-model\n-c\nmodel_reasoning_effort=\"high\"\n-"));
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
        // The date belongs to the new mark, even when viewing an old reply.
        assert_eq!(self.previews.comparison, Some(0));
        self.click_visible(("compareResults", 2));
        self.draw().unwrap();
        let before = now();
        self.click_visible(("flagResult", 3));
        let saved = self.db.read().unwrap();
        assert!(saved.accounts[2].low_quality());
        assert!((before..=now()).contains(&saved.accounts[2].low_quality_at.unwrap()));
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
        assert_eq!(self.previews.comparison, Some(0));
        self.click_visible(("compareResults", 2));
        self.draw().unwrap();
        self.click_visible(("flagResult", 3));
        assert!(!self.db.read().unwrap().accounts[2].low_quality());
        assert!(self.data.accounts[2].low_quality_at.is_none());
        self.dismiss();
        self.dismiss();
        self.tick();
        assert!(self.idle() && self.popup.is_none() && self.test_batches.is_empty());
        assert!(self.test_history.is_none());
        assert_eq!((self.page, self.filter.group), (1, 2));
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

        // Keep the test queued until we can deliver a timeout without a real wait.
        let id = self.data.accounts[0].id.clone();
        self.tasks.push(id.clone(), Job::Refresh).unwrap();
        let refresh = self.tasks.start().unwrap();
        self.send_messages(vec![0], Some(default), PELICAN_LABEL, PELICAN.into())
            .unwrap();
        self.tasks.finish(refresh.ticket);
        let test = self.tasks.start().unwrap();
        let timeout = codex::ReplyTimeout(Duration::from_secs(15 * 60));
        self.response((test.ticket, None, Err(anyhow::anyhow!(timeout))));
        let saved = self.db.last_test(&id).unwrap();
        assert!(matches!(&saved.rows[0].outcome, Some(Err(e)) if e.contains("等待回复超时")));
        let account = &self.data.accounts[0];
        assert!(account.active() && account.issue.is_empty() && !account.low_quality());
        assert!(self.idle() && self.show_test_results());
        self.dismiss();
    }
}

// This uses a real IPv4 loopback connection, with the exchange itself stubbed.
fn visit_callback(url: &str) -> u16 {
    use std::io::{Read, Write};
    let uri: ureq::http::Uri = url.parse().unwrap();
    assert_eq!(uri.host(), Some("127.0.0.1"));
    let address = uri.authority().unwrap().as_str();
    let mut socket = std::net::TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    write!(
        socket,
        "GET {} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n",
        uri.path_and_query().unwrap()
    )
    .unwrap();
    let mut reply = String::new();
    socket.read_to_string(&mut reply).unwrap();
    assert!(!reply.contains("state=") && !reply.contains("code="));
    reply[9..12].parse().unwrap()
}

#[test]
fn parallel_authorizations_handle_wrong_stale_and_out_of_order_callbacks() {
    use crate::tests;
    use windows::Win32::{
        System::Com::*,
        UI::{Input::KeyboardAndMouse::IsWindowEnabled, WindowsAndMessaging::*},
    };
    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let main = crate::create_window().unwrap();
        let mut a = App::open(main, Canvas::create(main, 1120, 768).unwrap(), t.0.clone()).unwrap();
        a.use_fixture_cli();
        a.data.updates.automatic = false;
        a.data.refresh = 0;
        a.data.accounts = (0..3).map(tests::account).collect();
        let ids = [0, 1, 2].map(|i| a.data.accounts[i].id.clone());
        let paths = [0, 1, 2].map(|i| {
            let account = &mut a.data.accounts[i];
            let home = account.home(&t.0);
            fs::create_dir_all(&home).unwrap();
            fs::write(home.join("mock-email"), &account.contact.email).unwrap();
            account.access = Access::Pending;
            home.join("auth.json")
        });
        let previous = br#"{"personal_access_token":"previous"}"#;
        let import = serde_json::json!({
            "email":a.data.accounts[1].contact.email, "type":"codex",
            "access_token":"offline-access", "id_token":"offline-id", "refresh_token":"offline-refresh"
        });
        a.import_accounts(transfer::parse_backup(&import.to_string()).unwrap())
            .unwrap();
        assert!(transfer::awaiting_handoff(&a.data.accounts[1]).unwrap());
        fs::write(&paths[1], previous).unwrap();
        a.commit().unwrap();
        a.act(("nav", 1));
        for k in 0..3 {
            a.draw().unwrap();
            if k == 1 {
                a.act(("more", k));
                a.draw().unwrap();
            }
            if k == 1 {
                a.click_visible(("authSheet", k));
                a.draw().unwrap();
                a.click_visible(("authMode", 1));
                a.draw().unwrap();
                a.click_visible(("reviewIdentity", 0));
                a.draw().unwrap();
                a.click_visible(("authorizeTarget", 0));
            } else {
                a.click_visible(("login", k));
            }
            wait(&mut a, |a| a.callback_for(k).is_some());
        }
        let [one, two, three] = [0, 1, 2].map(|i| a.auth_hwnd(i));
        assert!(IsWindowEnabled(main).as_bool());
        assert!(one != two && two != three && one != three);
        for (i, hwnd) in [one, two, three].into_iter().enumerate() {
            assert!(GetWindow(hwnd, GW_OWNER).is_err());
            assert_eq!(a.auth_id(hwnd), Some(ids[i].as_str()));
            assert_eq!(a.authorizations[&ids[i]].login.number, i + 1);
        }
        assert_eq!(a.tasks.counts().collect::<Vec<_>>(), [(Kind::Login, 3, 0)]);
        let [first, second, third] = [0, 1, 2].map(|i| a.callback_for(i).unwrap());
        assert_eq!(
            first.split_once('?').unwrap().0,
            third.split_once('?').unwrap().0
        );
        let fill = |hwnd, s: &str| {
            let input = FindWindowExW(hwnd, None, w!("Edit"), None).unwrap();
            SetWindowTextW(input, &HSTRING::from(s)).unwrap();
        };
        fill(one, "preserve input");
        a.act(("login", 0));
        assert_eq!(a.auth_hwnd(0), one);
        assert_eq!(a.callback_for(0).unwrap(), first);
        fill(two, &first);
        a.panel_action(two, "submit");
        assert!(a.auth_window(1).form.error.contains("不属于本次"));
        assert!(a.auth_window(0).form.error.is_empty());
        a.panel_action(three, "hideAuth");
        a.draw().unwrap();
        a.click_visible(("showAuth", 0));
        assert!(matches!(a.popup, Some(Popup::Tasks(Kind::Login))));
        a.draw().unwrap();
        a.click_visible(("resumeAuth", 2));
        assert_eq!(a.callback_for(2).unwrap(), third);
        assert_eq!(a.auth_hwnd(1), two);
        assert!(a.popup.is_none());
        a.panel_action(two, "back");
        a.act(("login", 1)); // Immediate retry while the previous worker is leaving.
        wait(&mut a, |a| a.callback_for(1).is_some());
        let retry = a.callback_for(1).unwrap();
        assert_ne!(second, retry);
        assert_eq!(visit_callback(&second), 400);
        assert_eq!(
            visit_callback(&third.replace("/auth/callback?", "/cancel?")),
            400
        );
        assert_eq!(visit_callback(&third), 200);
        assert_eq!(visit_callback(&third), 400);
        wait(&mut a, |a| !a.tasks.busy(&ids[2]));
        assert_eq!(a.authorizations.len(), 2);
        assert!(a.data.accounts[2].active());
        assert_eq!(a.callback_for(1).unwrap(), retry);
        assert_eq!(a.auth_window(0).form.values().unwrap(), ["preserve input"]);
        assert!(!paths[0].exists());
        assert_eq!(fs::read(&paths[1]).unwrap(), previous);

        // Correct state, wrong browser identity. Only this account sees the failure.
        let wrong = a.authorizations[&ids[1]]
            .login
            .test_callback("wrong@example.com")
            .unwrap();
        assert_eq!(visit_callback(&wrong), 200);
        wait(&mut a, |a| !a.tasks.busy(&ids[1]));
        assert!(a.authorizations[&ids[1]].login.failure.contains("不匹配"));
        assert_eq!(fs::read(&paths[1]).unwrap(), previous);
        assert!(transfer::awaiting_handoff(&a.data.accounts[1]).unwrap());
        assert_eq!(a.callback_for(0).unwrap(), first);
        a.panel_action(a.auth_hwnd(1), "retryAuth");
        wait(&mut a, |a| a.callback_for(1).is_some());
        a.act(("interval", 0));
        let settings = a.form.as_ref().unwrap().values().unwrap();
        fill(a.auth_hwnd(1), &a.callback_for(1).unwrap());
        a.panel_action(a.auth_hwnd(1), "submit");
        wait(&mut a, |a| !a.tasks.busy(&ids[1]));
        assert_eq!(a.authorizations.len(), 1);
        assert!(!transfer::awaiting_handoff(&a.data.accounts[1]).unwrap());
        assert_eq!(a.auth_hwnd(0), one);
        assert_eq!(visit_callback(&first), 200);
        wait(&mut a, |a| a.idle());
        assert!(a.authorizations.is_empty());
        assert_eq!(settings, a.form.as_ref().unwrap().values().unwrap());
        for (account, path) in a.db.read().unwrap().accounts.iter().zip(&paths) {
            assert!(account.active());
            let file: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            assert_eq!(file["tokens"]["account_id"], account.contact.email);
        }

        // The CLI has finished but the UI has not consumed the reply yet.
        // Cancelling at this point must still prevent any write to the account.
        a.dismiss();
        a.act(("login", 0));
        wait(&mut a, |a| a.callback_for(0).is_some());
        fs::write(&paths[0], previous).unwrap();
        assert_eq!(visit_callback(&a.callback_for(0).unwrap()), 200);
        let reply = a.rx.recv_timeout(Duration::from_secs(6)).unwrap();
        assert!(reply.2.is_ok());
        a.panel_action(a.auth_hwnd(0), "back");
        a.response(reply);
        assert!(a.idle() && a.authorizations.is_empty());
        assert_eq!(fs::read(&paths[0]).unwrap(), previous);
        drop(a);
        DestroyWindow(main).unwrap();
        CoUninitialize();
    }
}

#[test]
fn recover_orphan_restart_and_release() {
    use crate::tests;
    use std::{
        os::windows::fs::OpenOptionsExt,
        process::{Command, Stdio},
    };
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    // Give only this child test an explicit desktop entry. Other tests and
    // the running application must never inherit the synthetic setting.
    if std::env::var_os("CODEXDOCK_FIXTURE_DESKTOP").is_none() {
        let mock = tests::Sandbox::new();
        fs::create_dir_all(&mock.0).unwrap();
        let exe = mock.0.join("ChatGPT.exe");
        fs::copy(tests::fixture_cli(&mock.0), &exe).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .env("CODEXDOCK_DESKTOP", &exe)
            .env("CODEXDOCK_FIXTURE_DESKTOP", "1")
            .args([
                "--exact",
                "app::qa::recover_orphan_restart_and_release",
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        return;
    }
    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let mut a = App::open(hwnd, Canvas::create(hwnd, 1120, 768).unwrap(), t.0.clone()).unwrap();
        a.use_fixture_cli();
        a.data.updates.automatic = false;
        a.data.refresh = 0;
        a.data.accounts = vec![tests::account(0)];
        a.data.assign(0, Some(0)).unwrap();
        a.commit().unwrap();
        let home = a.data.units[0].home(&t.0);
        let sibling = a.data.units[1].home(&t.0);
        let login = br#"{"personal_access_token":"fixture"}"#;
        for path in [&home, &sibling] {
            fs::create_dir_all(path.join("desktop")).unwrap();
            fs::write(path.join("mock-email"), &a.data.accounts[0].contact.email).unwrap();
            fs::write(path.join("auth.json"), login).unwrap();
            fs::write(path.join("mock-launch"), b"").unwrap();
        }
        let spawn = |p: &std::path::Path| {
            Command::new(std::env::var_os("CODEXDOCK_DESKTOP").unwrap())
                .arg("--user-data-dir")
                .arg(p.join("desktop"))
                .env("CODEX_HOME", p)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap()
        };
        let mut first = spawn(&home);
        let mut other = spawn(&sibling);
        wait(&mut a, |_| {
            launch::profile_busy(&home).unwrap() && launch::profile_busy(&sibling).unwrap()
        });
        // Simulate a persisted pre-reboot receipt whose PID now belongs to
        // a different profile. Reopen the manager just like a real reboot.
        a.data.units[0].profile.last_pid = Some(other.id());
        a.data.units[0].birth = (11_644_473_600 + sysinfo::System::boot_time() - 60) * 10_000_000;
        a.commit().unwrap();
        drop(a);
        let mut a = App::open(hwnd, Canvas::create(hwnd, 1120, 768).unwrap(), t.0.clone()).unwrap();
        a.use_fixture_cli();
        let saved = a.db.read().unwrap();
        assert_eq!(saved.units[0].profile.last_pid, Some(first.id()));
        assert!(launch::running(&saved.units[0]).unwrap());
        assert_eq!(saved.account(0), Some(0));
        let mut current = saved.units[0].clone();
        launch::track(
            &mut current,
            launch::Started {
                pid: first.id(),
                birth: saved.units[0].birth,
            },
        );
        assert_eq!(saved.units[0].boot_id, current.boot_id);
        assert!(other.try_wait().unwrap().is_none());
        a.data.units[0].stopped();
        a.commit().unwrap();
        assert!(a.data.units[0].profile.last_pid.is_none());
        a.act(("run", 0));
        assert_eq!(a.form.as_ref().unwrap().key, ("forceRestart", 0));
        a.act(("back", 0));
        assert!(first.try_wait().unwrap().is_none());
        a.act(("run", 0));
        a.act(("submit", 0));
        wait(&mut a, |a| a.idle());
        assert!(a.operations.is_empty(), "restart failed: {}", a.notice);
        assert!(first.try_wait().unwrap().is_some());
        assert!(launch::running(&a.data.units[0]).unwrap());
        assert_eq!(a.data.account(0), Some(0));
        // Lose the receipt again. A locked login file must postpone the
        // unbind, then succeed without a second confirmation after release.
        a.data.units[0].stopped();
        a.commit().unwrap();
        let lock = fs::File::options()
            .read(true)
            .share_mode(0)
            .open(home.join("auth.json"))
            .unwrap();
        a.act(("release", 0));
        a.act(("submit", 0));
        let id = a.data.units[0].profile.id.clone();
        // Keeping the lock through all attempts should give an actionable
        // failure, never a successful toast or a partially detached account.
        wait(&mut a, |a| a.idle());
        assert!(a.operations[&id].status().contains("解绑失败"));
        assert!(a.operations[&id]
            .failure()
            .unwrap()
            .contains("文件仍被占用"));
        assert_eq!(a.db.read().unwrap().account(0), Some(0));
        assert!(launch::ensure_closed(&home).is_ok());
        assert!(other.try_wait().unwrap().is_none());
        a.retry_operation(0, false).unwrap();
        wait(&mut a, |a| {
            a.operations
                .get(&id)
                .is_some_and(|op| op.status().contains("重试"))
        });
        assert_eq!(a.db.read().unwrap().account(0), Some(0));
        drop(lock);
        wait(&mut a, |a| a.idle());
        let stored = a.db.read().unwrap();
        assert!(a.notice.contains("已解绑"), "{}", a.notice);
        assert_eq!(stored.account(0), None);
        assert!(launch::ensure_closed(&home).is_ok());
        assert!(!home.join("auth.json").exists());
        assert!(stored.accounts[0].home(&t.0).join("auth.json").exists());
        assert!(other.try_wait().unwrap().is_none());
        assert_eq!(fs::read(sibling.join("auth.json")).unwrap(), login);
        drop(other.stdin.take());
        other.wait().unwrap();
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

#[test]
fn automatic_switch_resumes_once_with_the_verified_account() {
    use crate::tests;
    use std::process::Command;
    if std::env::var_os("CODEXDOCK_FIXTURE_RECOVERY").is_none() {
        let mock = tests::Sandbox::new();
        fs::create_dir_all(&mock.0).unwrap();
        let cli = tests::fixture_cli(&mock.0);
        let desktop = mock.0.join("ChatGPT.exe");
        fs::copy(&cli, &desktop).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .env("CODEXDOCK_CLI", cli)
            .env("CODEXDOCK_DESKTOP", desktop)
            .env("CODEXDOCK_FIXTURE_RECOVERY", "1")
            .args([
                "--exact",
                "app::qa::automatic_switch_resumes_once_with_the_verified_account",
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{} {}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        return;
    }
    let logs = tests::Sandbox::new();
    recovery::init_isolated(&logs.0);
    for (mode, expected) in [
        (InstanceLaunchMode::Cli, RecoveryResult::Completed),
        (InstanceLaunchMode::App, RecoveryResult::Completed),
        (InstanceLaunchMode::Cli, RecoveryResult::Cancelled),
        (InstanceLaunchMode::Cli, RecoveryResult::Switched),
        (InstanceLaunchMode::Cli, RecoveryResult::Failed),
    ] {
        exercise_automatic_switch(mode, expected, &logs.0);
    }
    exercise_multi_switch(false);
    let report = logs.0.join("report.log");
    crate::diagnostics::export(&logs.0, &report).unwrap();
    let data = fs::read_to_string(report).unwrap();
    assert!(
        data.contains("recovery.trigger")
            && data.contains("recovery.reopened")
            && data.contains("已恢复 · 任务执行中")
            && data.contains("本轮完成")
            && data.contains("instance.begin")
    );
    for secret in [
        "@example.com",
        "access_token",
        "untrusted-response",
        "续跑测试",
        "请检查上次已完成的工作",
        "auth.json",
        "rollout-test-",
    ] {
        assert!(!data.contains(secret));
    }
}

#[test]
#[ignore = "Exercises four verified account changes with three real countdowns against offline fixture desktops."]
fn consecutive_multi_switches() {
    if std::env::var_os("CODEXDOCK_CHAIN_FIXTURE").is_none() {
        let base = crate::tests::Sandbox::new();
        fs::create_dir_all(&base.0).unwrap();
        let cli = crate::tests::fixture_cli(&base.0);
        let desktop = base.0.join("ChatGPT.exe");
        fs::copy(&cli, &desktop).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::qa::consecutive_multi_switches",
                "--ignored",
                "--nocapture",
            ])
            .env("CODEXDOCK_CHAIN_FIXTURE", "1")
            .env("CODEXDOCK_CLI", cli)
            .env("CODEXDOCK_DESKTOP", desktop)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    exercise_multi_switch(true);
}

fn exercise_multi_switch(chain: bool) {
    use crate::tests;
    use launch::batch::Stage;
    use rusqlite::{params, Connection};
    use serde_json::json;
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    let temp = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let mut a = App::open(
            hwnd,
            Canvas::create(hwnd, 1120, 768).unwrap(),
            temp.0.clone(),
        )
        .unwrap();
        a.data.updates.automatic = false;
        a.data.accounts = (0..2).map(tests::account).collect();
        a.data.units[0].profile.launch_mode = InstanceLaunchMode::App;
        a.data.assign(0, Some(0)).unwrap();
        let home = a.data.units[0].home(&temp.0);
        for (k, account) in a.data.accounts.iter().enumerate() {
            let folder = account.home(&temp.0);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("mock-email"), &account.contact.email).unwrap();
            let bytes = json!({"tokens":{"access_token":format!("test.e30.test{k}")}}).to_string();
            fs::write(folder.join("auth.json"), &bytes).unwrap();
            if k == 0 {
                fs::write(folder.join("no-quota"), "").unwrap();
            } else {
                fs::write(home.join("expected-login"), bytes).unwrap();
            }
        }
        fs::create_dir_all(home.join("sessions")).unwrap();
        fs::write(home.join("mock-launch"), "").unwrap();
        let db = Connection::open(home.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT,archived INTEGER,cwd TEXT,rollout_path TEXT,source TEXT,originator TEXT,thread_source TEXT,attached_thread_parent_id TEXT,agent_nickname TEXT,agent_role TEXT,model_provider TEXT,approval_mode TEXT,sandbox_policy TEXT,model TEXT,title TEXT,updated_at INTEGER)").unwrap();
        let mut config = String::new();
        let stamp = now();
        let mut manual = json!(null);
        for j in 0..if chain { 5 } else { 6 } {
            let dir = temp.0.join(format!("{}/Same", j % 3));
            fs::create_dir_all(&dir).unwrap();
            let id = new_id();
            let old = new_id();
            let new = new_id();
            let file = home
                .join("sessions")
                .join(format!("rollout-fixture-{id}.jsonl"));
            fs::write(&file, "").unwrap();
            db.execute("INSERT INTO threads VALUES(?,0,?,?,'vscode','Codex Desktop','user',NULL,NULL,NULL,'openai','on-request','{}','test','续跑测试',?)",
                params![&id,dir.to_str(),file.to_str(),stamp]).unwrap();
            let state = |turn: &str, failed: bool| {
                json!({"id":id,"local":true,"active":false,"waiting":false,
                "turn":turn,"cwd":dir,"state":if failed{"failed"}else{"completed"},"completed":stamp,
                "error":failed.then_some("usageLimitExceeded"),"model":"test"})
            };
            let mut running = state(&new, false);
            // The sixth thread was already finished at the time of the switch.
            if j == 5 {
                manual = running.clone();
            }
            config += &format!("{id}|{old}|{new}|{}|{running}", state(&old, j < 5));
            // Leave one long-running task in native Codex after the others finish.
            if j == 0 {
                running["active"] = json!(true);
                running["state"] = json!("inProgress");
                running["completed"] = json!(null);
                config += &format!("|{running}");
            }
            config.push('\n');
        }
        fs::write(home.join("mock-cdp"), &config).unwrap();
        a.data.global.auto_resume = true;
        a.data.global.multi = true;
        a.data.taskbar_quota = chain;
        a.data.taskbar_sessions = chain;
        a.data.running_refresh = Some(60);
        a.commit().unwrap();
        a.act(("run", 0));
        wait(&mut a, |a| a.idle());
        assert!(launch::connected(&a.data.units[0]), "{}", a.notice);
        assert!(a.popup == Some(Popup::Inspector));
        a.act(("back", 0));
        assert!(a.popup.is_none());
        let pid = a.data.units[0].profile.last_pid;
        // The fixture prepopulates the history just before launching its window.
        a.data.units[0].profile.last_launched_at = Some(stamp);
        a.enqueue(0, Job::Refresh);
        wait(&mut a, |a| a.tasks.idle() || a.operating());
        a.schedule_recovery();
        let id = a.data.units[0].profile.id.clone();
        // Includes verification, close, startup, native readiness and five
        // turn acknowledgements, shared with the optional taskbar poller.
        wait_until(&mut a, 24, |a| {
            a.operations
                .get(&id)
                .and_then(Operation::batch_progress)
                .is_some_and(|p| p.running == 1 && p.done == 4)
        });
        assert_eq!(a.operations[&id].status(), "监测中");
        assert!(a.data.units[0].last_recovery.is_none());
        assert!(a.check_unit(0).is_err());
        a.act(("progress", 0));
        assert!(a.popup == Some(Popup::Batch(0)));
        assert!(a.batch_view.lock().unwrap().active);
        let write_turn = |turn: &serde_json::Value| {
            crate::transfer::write_atomic(&home.join("manual-turn"), turn.to_string().as_bytes())
                .unwrap();
        };
        if !chain {
            assert!(!a.data.monitor_sessions());
            let index = a
                .batch_view
                .lock()
                .unwrap()
                .rows
                .iter()
                .position(|r| r.stage == Stage::Finished)
                .unwrap();
            manual["active"] = json!(true);
            manual["state"] = json!("inProgress");
            manual["completed"] = json!(null);
            write_turn(&manual);
            wait(&mut a, |a| {
                a.batch_view.lock().unwrap().display_progress().running == 2
            });
            a.act(("stopRow", index));
            {
                let v = a.batch_view.lock().unwrap();
                assert_eq!(v.display_stage(&v.rows[index]), Stage::Running);
                assert_eq!(v.rows[index].stage, Stage::Finished);
                assert_eq!(v.progress().running, 1);
                assert!(v.stop.is_empty());
            }
            // The taskbar now supplies the very same view, including input waits.
            manual["waiting"] = json!(true);
            write_turn(&manual);
            a.data.taskbar_quota = true;
            a.data.taskbar_sessions = true;
            wait(&mut a, |a| {
                a.batch_view.lock().unwrap().display_progress().waiting == 1
            });
            let v = a.batch_view.lock().unwrap();
            assert_eq!(v.display_progress().running, 1);
            assert_eq!(v.progress().waiting, 0);
            assert_eq!(a.operations[&id].status(), "监测中");
        }
        let account = a.data.accounts[1].id.clone();
        assert!(a.reserved(&account));
        assert!(!a.refresh_blocked(&a.data.accounts[0].id));
        fs::write(home.join("mock-email"), &a.data.accounts[1].contact.email).unwrap();
        fs::remove_file(home.join("no-quota")).unwrap();
        a.data.edit_rule(None).hourly = 4;
        a.poll_operations();
        assert!(!a.batch_view.lock().unwrap().cancel);
        a.schedule_refresh(a.last_running_sync + 60);
        assert!(a.tasks.contains(Kind::Refresh, &account));
        wait(&mut a, |a| a.tasks.idle());
        assert_eq!(a.operations[&id].status(), "监测中");
        assert!(a.data.accounts[1].active());
        assert!(!a.operating());
        // A failed read must disarm an older pending decision, even during
        // a live restoration. No signal may reach the native task.
        a.data.units[0].recovery_check = RecoveryCheck::pending(405);
        fs::write(home.join("fail-quota"), "").unwrap();
        a.enqueue(1, Job::Refresh);
        wait(&mut a, |a| a.tasks.idle());
        assert_eq!(a.data.units[0].recovery_check, RecoveryCheck::Idle);
        assert_eq!(a.operations[&id].status(), "监测中");
        assert_eq!(a.data.accounts[1].access, Access::Offline);
        fs::remove_file(home.join("fail-quota")).unwrap();
        a.data.edit_rule(None).allow_interrupt = true;
        if chain {
            for k in 2..=4 {
                let before = a.data.units[0].profile.last_pid;
                let next = new_id();
                fs::write(home.join("next-turn"), &next).unwrap();
                fs::write(
                    home.join("mock-email"),
                    &a.data.accounts[k - 1].contact.email,
                )
                .unwrap();
                fs::write(home.join("no-quota"), "").unwrap();
                a.enqueue(k - 1, Job::Refresh);
                wait(&mut a, |a| a.tasks.idle());
                a.schedule_recovery();
                assert!(
                    matches!(
                        a.data.units[0].recovery_check,
                        RecoveryCheck::Pending { .. }
                    ),
                    "{:?} {}",
                    a.data.units[0].recovery_check,
                    a.notice
                );
                assert!(!a.batch_view.lock().unwrap().handoff);
                let target = tests::account(k);
                let folder = target.home(&temp.0);
                fs::create_dir_all(&folder).unwrap();
                fs::write(folder.join("mock-email"), &target.contact.email).unwrap();
                let auth =
                    json!({"tokens":{"access_token":format!("test.e30.test{k}")}}).to_string();
                fs::write(folder.join("auth.json"), &auth).unwrap();
                fs::write(home.join("expected-login"), auth).unwrap();
                a.data.accounts.push(target);
                a.schedule_recovery();
                let start = Instant::now();
                loop {
                    a.tick();
                    if a.data.account(0) == Some(k)
                        && a.operations
                            .get(&id)
                            .and_then(Operation::batch_progress)
                            .is_some_and(|p| p.running == 1)
                    {
                        break;
                    }
                    assert!(
                        start.elapsed() < Duration::from_secs(26),
                        "switch {k}: {:?}, {:?}, {:?}, {}",
                        a.data.account(0),
                        a.data.units[0].recovery_check,
                        a.operations.get(&id).map(Operation::status),
                        a.notice
                    );
                    thread::sleep(Duration::from_millis(30));
                }
                assert!(home.join(format!("submitted-{next}")).exists());
                assert_ne!(a.data.units[0].profile.last_pid, before);
                assert_eq!(a.operations[&id].status(), "监测中");
            }
        }
        fs::write(home.join("complete-turns"), "").unwrap();
        wait(&mut a, |a| a.idle() && a.operations.is_empty());
        assert!(a.batch_view.lock().unwrap().done);
        assert_eq!(
            a.data.units[0].last_recovery.as_ref().unwrap().result,
            RecoveryResult::Completed
        );
        assert!(!a.reserved(&account));
        assert_eq!(
            a.data.account(0),
            Some(if chain { 4 } else { 1 }),
            "{} {:?}",
            a.notice,
            a.data.units[0].recovery_check
        );
        assert_ne!(a.data.units[0].profile.last_pid, pid);
        let plan = launch::batch::Plan::read(&temp.0, &a.data.units[0]).unwrap();
        assert_eq!(plan.rows.len(), if chain { 1 } else { 6 });
        if !chain {
            assert_eq!(
                plan.rows
                    .iter()
                    .filter(|r| r.stage == Stage::Finished)
                    .count(),
                1
            );
            assert!(!home.join("submitted-5").exists());
            // A new reply must also stay visible after the worker has exited.
            a.dismiss();
            a.act(("batchLast", 0));
            wait(&mut a, |a| {
                let v = a.batch_view.lock().unwrap();
                v.history && v.done && v.display_progress().waiting == 1
            });
            manual["waiting"] = json!(false);
            manual["active"] = json!(false);
            manual["state"] = json!("completed");
            manual["completed"] = json!(now());
            db.execute(
                "UPDATE threads SET updated_at=? WHERE id=?",
                params![now(), manual["id"].as_str()],
            )
            .unwrap();
            write_turn(&manual);
            wait(&mut a, |a| {
                a.batch_view.lock().unwrap().display_progress().done == 6
            });
            assert_eq!(a.batch_view.lock().unwrap().progress().done, 5);
            a.dismiss();
        }
        for j in 0..if chain { 1 } else { 5 } {
            assert!(home.join(format!("submitted-{j}")).exists());
        }
        assert_eq!(
            plan.rows.iter().filter(|r| r.stage == Stage::Done).count(),
            if chain { 1 } else { 5 }
        );
        assert!(!home.join("resume.proof").exists());
        launch::close_instance(&a.data.units[0], &temp.0, true).unwrap();
        drop(a);
        let _ = DestroyWindow(hwnd);
        CoUninitialize();
    }
}
fn exercise_automatic_switch(
    mode: InstanceLaunchMode,
    expected: RecoveryResult,
    logs: &std::path::Path,
) {
    use crate::tests;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use rusqlite::{params, Connection};
    use serde_json::json;
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    let t = tests::Sandbox::new();
    let previous = recovery::history(logs, None).unwrap().len();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let mut a = App::open(hwnd, Canvas::create(hwnd, 1120, 768).unwrap(), t.0.clone()).unwrap();
        a.data.updates.automatic = false;
        a.data.accounts = (0..3).map(tests::account).collect();
        a.data.units[0].profile.launch_mode = mode.clone();
        a.data.assign(0, Some(0)).unwrap();
        let login = |k| {
            let claims = json!({"https://api.openai.com/auth":{
                "user_id": format!("fixture-{k}"), "chatgpt_account_id": format!("team-{k}")
            }});
            let token = format!("test.{}.test", URL_SAFE_NO_PAD.encode(claims.to_string()));
            json!({"tokens":{"access_token":token}}).to_string()
        };
        for (k, account) in a.data.accounts.iter().enumerate() {
            let home = account.home(&t.0);
            fs::create_dir_all(&home).unwrap();
            fs::write(home.join("mock-email"), &account.contact.email).unwrap();
            fs::write(home.join("auth.json"), login(k)).unwrap();
            if k < 2 {
                fs::write(home.join("no-quota"), "").unwrap();
            }
        }
        let id = a.data.units[0].profile.id.clone();
        let home = a.data.units[0].home(&t.0);
        let dir = a.data.units[0].project_dir(&t.0);
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(home.join("sessions")).unwrap();
        fs::write(home.join("mock-launch"), "").unwrap();
        let thread = uuid::Uuid::new_v4();
        let turn = uuid::Uuid::new_v4();
        let file = home
            .join("sessions")
            .join(format!("rollout-test-{thread}.jsonl"));
        let db = Connection::open(home.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT, archived INTEGER, cwd TEXT, rollout_path TEXT, updated_at INTEGER, source TEXT, title TEXT)").unwrap();
        let source = if mode == InstanceLaunchMode::App {
            "vscode"
        } else {
            "cli"
        };
        db.execute(
            "INSERT INTO threads VALUES(?,0,?,?,?,?, '续跑测试')",
            params![
                thread.to_string(),
                dir.to_string_lossy(),
                file.to_string_lossy(),
                now(),
                source
            ],
        )
        .unwrap();
        let desktop = Connection::open(home.join(".codex-global-state.sqlite")).unwrap();
        desktop.execute_batch("PRAGMA user_version=1; CREATE TABLE settings(scope TEXT,key TEXT,value TEXT, PRIMARY KEY(scope,key))").unwrap();
        let owner = |k| transfer::renderer_owner(login(k).as_bytes()).unwrap();
        let atoms = |k| format!("electron-owner-atoms:{}", owner(k));
        let route = json!({"route":format!("/local/{thread}")}).to_string();
        if mode == InstanceLaunchMode::App {
            desktop
                .execute(
                    "INSERT INTO settings VALUES('global','electron-renderer-content-owner',?)",
                    [json!(owner(0)).to_string()],
                )
                .unwrap();
            desktop
                .execute(
                    "INSERT INTO settings VALUES(?,'desktop-last-route-v1',?)",
                    params![atoms(0), route],
                )
                .unwrap();
        }
        a.commit().unwrap();
        a.act(("run", 0));
        wait(&mut a, |a| a.idle());
        assert!(launch::running(&a.data.units[0]).unwrap(), "{}", a.notice);
        // A successful desktop start now displays a receipt. Close it as a
        // user would before opening the session inspector for this instance.
        if mode == InstanceLaunchMode::App {
            assert!(a.popup == Some(Popup::Inspector));
            assert_eq!(a.inspector.notice.action, ("nav", workbench::TASKS));
            a.act(("back", 0));
            assert!(a.popup.is_none());
        }
        let pid = a.data.units[0].profile.last_pid;
        let interrupted = expected != RecoveryResult::Switched;
        let record = |kind: &str| {
            format!(
                "{}\n",
                json!({"type":"event_msg","payload":{
                    "type":kind,"turn_id":turn,"completed_at":now(),"error":interrupted.then(|| json!({"codex_error_info":"usage_limit_exceeded"}))
                }})
            )
        };
        fs::write(&file, record("task_started")).unwrap();
        a.data.global.auto_resume = true;
        a.commit().unwrap();
        // A previously persisted low snapshot is not an instruction to close.
        assert!(!a.schedule_recovery());
        let refresh = |a: &mut App| {
            let t = now();
            a.last_running_sync = t - a.data.running_interval();
            assert!(a.schedule_refresh(t));
            assert_eq!(a.tasks.list(Kind::Refresh).count(), 1);
            wait(a, |a| a.tasks.idle() || a.operating());
            a.schedule_recovery();
        };
        if mode == InstanceLaunchMode::App {
            a.job_error(
                100,
                Kind::Refresh,
                &a.data.accounts[0].id.clone(),
                anyhow::anyhow!("HTTP 401 fake@example.com untrusted-response"),
            );
            let entries = recovery::history(logs, None).unwrap();
            assert_eq!(entries[0].event, "error");
            assert!(entries[0].message.contains("auth"));
            let allowed = [a.data.accounts[1].allowed, a.data.accounts[2].allowed];
            a.data.accounts[1].allowed = Some(false);
            a.data.accounts[2].allowed = Some(false);
            refresh(&mut a);
            for _ in 0..4 {
                assert!(!a.schedule_recovery());
            }
            let entries = recovery::history(logs, None).unwrap();
            assert_eq!(entries[0].event, "wait");
            assert!(entries[0].message.contains("没有符合条件的备用账号"));
            assert_eq!(entries[1].event, "trigger");
            assert_eq!(a.data.units[0].profile.last_pid, pid);
            a.data.accounts[1].allowed = allowed[0];
            a.data.accounts[2].allowed = allowed[1];
        }
        refresh(&mut a);
        // First candidate fails fresh verification. A live turn still protects
        // the original window after a second candidate has been found.
        wait(&mut a, |a| {
            a.idle() && matches!(a.data.units[0].recovery_check, RecoveryCheck::Waiting(_))
        });
        assert_eq!(a.data.units[0].profile.last_pid, pid);
        assert_eq!(a.data.account(0), Some(0));
        assert!(!home.join("resume.proof").exists());
        assert_eq!(a.data.accounts[1].allowed, Some(false));
        fs::write(&file, record("task_complete")).unwrap();
        if mode == InstanceLaunchMode::App {
            let other = uuid::Uuid::new_v4();
            let sibling = home
                .join("sessions")
                .join(format!("rollout-test-{other}.jsonl"));
            fs::write(&sibling, record("task_complete")).unwrap();
            db.execute(
                "INSERT INTO threads VALUES(?,0,?,?,?,?,'其他会话')",
                params![
                    other.to_string(),
                    dir.to_string_lossy(),
                    sibling.to_string_lossy(),
                    now(),
                    source
                ],
            )
            .unwrap();
            refresh(&mut a);
            wait(&mut a, |a| {
                a.idle() && matches!(a.data.units[0].recovery_check, RecoveryCheck::Waiting(_))
            });
            assert_eq!(a.data.units[0].profile.last_pid, pid);
            assert_eq!(a.data.account(0), Some(0));
            assert!(!home.join("resume.proof").exists());
            let entries = recovery::history(logs, None).unwrap();
            assert_eq!(entries[0].event, "skip");
            assert!(entries[0].message.contains("其他会话也因额度中断"));
            db.execute(
                "UPDATE threads SET archived=1 WHERE id=?",
                [other.to_string()],
            )
            .unwrap();
        }
        if expected == RecoveryResult::Failed {
            fs::write(home.join("fail-resume"), "").unwrap();
        }
        a.act(("checkSession", 0));
        wait(&mut a, |a| a.session_check.is_none());
        let preview = a.session_preview.as_ref().unwrap();
        assert_eq!(preview.title, "续跑测试");
        assert!(preview.note.contains(if interrupted {
            "因额度中断"
        } else {
            "上一轮已完成"
        }));
        refresh(&mut a);
        assert!(matches!(
            a.data.units[0].recovery_check,
            RecoveryCheck::Pending { .. }
        ));
        assert!(a.operations.is_empty());
        for _ in 0..3 {
            assert!(!a.schedule_recovery());
        }
        a.dismiss();
        assert!(a.session_preview.is_none() && !home.join("resume.proof").exists());
        if interrupted {
            fs::write(home.join("hold-resume"), "").unwrap();
        }
        a.popup = Some(Popup::TestHistory);
        assert!(a.schedule_recovery());
        a.dismiss();
        if interrupted {
            wait(&mut a, |a| {
                fs::read_to_string(home.join("resume.proof"))
                    .is_ok_and(|s| s.ends_with(&a.data.global.prompt))
            });
            assert!(a.operations[&id].resuming() && a.reserved(&a.data.accounts[2].id));
            let saved = a.db.read().unwrap();
            assert_eq!(saved.account(0), Some(2));
            let claimed = saved.units[0].last_recovery.as_ref().unwrap();
            assert_eq!(
                (claimed.turn, claimed.result),
                (turn, RecoveryResult::Unconfirmed)
            );
            assert!(!a.schedule_recovery());
            if expected == RecoveryResult::Cancelled {
                a.act(("progress", 0));
                a.panel_action(a.progress[&id].hwnd, "cancelResume");
            } else {
                fs::remove_file(home.join("hold-resume")).unwrap();
            }
        }
        wait(&mut a, |a| a.idle());
        assert!(a.operations.is_empty(), "{}", a.notice);
        assert_eq!(a.data.account(0), Some(2));
        assert_eq!(
            fs::read_to_string(home.join("resume.proof")).ok(),
            interrupted.then(|| format!("{thread}\n{}\n{}", login(2), a.data.global.prompt))
        );
        if mode == InstanceLaunchMode::App {
            let opened: String = desktop
                .query_row(
                    "SELECT value FROM settings WHERE scope=? AND key='desktop-last-route-v1'",
                    [atoms(2)],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(opened, route);
        } else {
            assert_eq!(
                fs::read_to_string(home.join("reopened")).unwrap(),
                thread.to_string()
            );
        }
        let saved = a.db.read().unwrap();
        assert_eq!(
            saved.units[0].last_recovery.as_ref().unwrap().result,
            expected
        );
        assert_ne!(saved.units[0].profile.last_pid, pid);
        assert!(launch::running(&saved.units[0]).unwrap());
        let mut entries = recovery::history(logs, None).unwrap();
        entries.truncate(entries.len() - previous);
        assert!(entries
            .iter()
            .any(|e| e.event == "skip" && e.message.contains("任务进行中")));
        assert!(entries.iter().any(|e| e.event == "retry"));
        assert_eq!(entries[0].event, "reopened");
        assert!(entries[0].message.contains(expected.label()));
        let ticket = entries[0].ticket;
        let mut run = entries
            .iter()
            .filter(|e| e.ticket == ticket)
            .collect::<Vec<_>>();
        run.reverse();
        let count = |event| run.iter().filter(|e| e.event == event).count();
        assert_eq!(run[0].event, "trigger");
        assert!(run.iter().all(|e| e.unit == a.data.units[0].number));
        for kind in [
            "candidate",
            "verified",
            "session",
            "close",
            "closed",
            "switched",
            "restart",
            "reopened",
            "wait",
        ] {
            assert_eq!(count(kind), 1, "{kind}");
        }
        assert_eq!(count("prompt"), usize::from(interrupted));
        assert_eq!(
            count("resumed"),
            usize::from(expected == RecoveryResult::Completed)
        );
        assert_eq!(count("cancel") > 0, expected == RecoveryResult::Cancelled);
        assert_eq!(count("error") > 0, expected == RecoveryResult::Failed);
        if expected == RecoveryResult::Failed {
            assert!(run.iter().any(|e| e.message.contains("rate_limited")));
        }
        let text = entries
            .iter()
            .map(|e| e.message.as_str())
            .collect::<String>();
        assert!(!text.contains(&thread.to_string()) && !text.contains(&turn.to_string()));
        assert!(!text.contains(&*t.0.to_string_lossy()));
        fs::remove_file(home.join("mock-launch")).unwrap();
        wait(&mut a, |a| !launch::running(&a.data.units[0]).unwrap());
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

#[test]
fn independent_windows_and_out_of_order_launches() {
    use crate::{tests, APP};
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        System::Com::*,
        UI::{Input::KeyboardAndMouse::IsWindowEnabled, WindowsAndMessaging::*},
    };

    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let main = crate::create_window().unwrap();
        let mut a = App::open(main, Canvas::create(main, 1120, 768).unwrap(), t.0.clone()).unwrap();
        a.use_fixture_cli();
        a.data.updates.automatic = false;
        a.data.refresh = 0;
        a.data.accounts = (0..6).map(tests::account).collect();
        for i in 0..3 {
            a.data.units[i].profile.launch_mode = InstanceLaunchMode::Cli;
            a.data.assign(i, Some(i + 1)).unwrap();
        }
        a.commit().unwrap();
        for account in &a.data.accounts {
            let home = account.home(&t.0);
            fs::create_dir_all(&home).unwrap();
            fs::write(home.join("mock-email"), &account.contact.email).unwrap();
            fs::write(
                home.join("auth.json"),
                r#"{"personal_access_token":"fixture"}"#,
            )
            .unwrap();
        }
        let homes = [0, 1, 2].map(|i| a.data.units[i].home(&t.0));
        let ids = [0, 1, 2].map(|i| a.data.units[i].profile.id.clone());
        a.act(("login", 4));
        let auth = a.auth_hwnd(4);
        assert!(IsWindowEnabled(main).as_bool() && GetWindow(auth, GW_OWNER).is_err());
        let input = FindWindowExW(auth, None, w!("Edit"), None).unwrap();
        assert!(!IsChild(main, input).as_bool());
        for (i, home) in homes.iter().enumerate() {
            fs::write(home.join("hold-read"), "").unwrap();
            fs::write(home.join("mock-launch"), "").unwrap();
            a.draw().unwrap();
            a.click_visible(("run", i));
            assert!(a.form.is_none() && a.popup.is_none());
            a.draw().unwrap();
            a.click_visible(("progress", i));
            let panel = a.progress[&ids[i]].hwnd;
            assert_ne!(panel, auth);
            assert!(GetWindow(panel, GW_OWNER).is_err() && IsWindowEnabled(main).as_bool());
            a.paint_panel(panel);
        }
        wait(&mut a, |_| {
            homes.iter().all(|h| h.join("server.pid").exists())
        });
        assert_eq!(
            a.tasks
                .list(Kind::Verify)
                .filter(|(_, active)| *active)
                .count(),
            3
        );
        assert!(a.begin(0, 1, true).is_err());
        assert!(a.start_login(2, false).is_err());
        assert!(a.submit(("release", 1), vec![]).is_err());
        assert!(a.submit(("stop", 2), vec![]).is_err());
        a.act(("refresh", 0));
        assert_eq!(a.tasks.list(Kind::Refresh).count(), 0);
        a.act(("nav", 1));
        a.act(("removeOne", 0)); // Re-index the accounts under all four workers.
        a.act(("submit", 0));
        assert_eq!(a.login_index(a.auth_id(auth).unwrap()).unwrap(), 3);
        a.act(("interval", 0));
        let settings = a.form.as_ref().unwrap().values().unwrap();
        let detail = a.progress[&ids[1]].hwnd;
        SetWindowTextW(input, w!("pending callback")).unwrap();
        APP.with(|cell| *cell.borrow_mut() = Some(a));
        SetWindowPos(
            auth,
            None,
            0,
            0,
            445,
            380,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        APP.with(|cell| {
            let app = cell.borrow();
            let auth = app.as_ref().unwrap().auth_window(3);
            assert!(auth.panel.canvas.scale < 1.);
            assert_eq!(auth.form.values().unwrap(), ["pending callback"]);
        });
        SendMessageW(detail, WM_CLOSE, WPARAM(0), LPARAM(0));
        assert!(!IsWindow(detail).as_bool());
        let mut esc = MSG {
            hwnd: input,
            message: WM_KEYDOWN,
            wParam: WPARAM(27),
            ..Default::default()
        };
        assert!(crate::route_form_key(main, &esc));
        assert!(PeekMessageW(&mut esc, auth, WM_KEYDOWN, WM_KEYDOWN, PM_REMOVE).as_bool());
        DispatchMessageW(&esc);
        let mut a = APP.with(|cell| cell.borrow_mut().take().unwrap());
        assert!(a.authorizations.is_empty() && !IsWindow(auth).as_bool());
        assert_eq!((a.operations.len(), a.progress.len()), (3, 2));
        assert_eq!(a.form.as_ref().unwrap().values().unwrap(), settings);

        // Leave the first verification blocked until both other launches finish.
        for i in [2, 1] {
            fs::remove_file(homes[i].join("hold-read")).unwrap();
        }
        wait(&mut a, |a| a.operations.len() == 1);
        assert!(a.operations.contains_key(&ids[0]) && !a.idle());
        assert_eq!(a.form.as_ref().unwrap().values().unwrap(), settings);
        fs::remove_file(homes[0].join("hold-read")).unwrap();
        wait(&mut a, |a| a.idle());
        assert!(a.operations.is_empty() && a.progress.is_empty());
        let saved = a.db.read().unwrap();
        for (i, home) in homes.iter().enumerate() {
            let pid = fs::read_to_string(home.join("launch.pid"))
                .unwrap()
                .parse()
                .unwrap();
            assert_eq!(saved.account(i), Some(i));
            assert_eq!(saved.units[i].profile.last_pid, Some(pid));
            assert!(launch::running(&saved.units[i]).unwrap());
            fs::remove_file(home.join("mock-launch")).unwrap();
        }
        wait(&mut a, |a| {
            a.data.units.iter().all(|u| !launch::running(u).unwrap())
        });
        a.check_processes();
        a.dismiss();

        // A launch failure may roll back only its own binding. During the
        // switch the old and new accounts remain reserved even after Verify.
        a.data.units[1].profile.working_dir = Some(t.0.join("missing").display().to_string());
        a.begin(1, 4, true).unwrap();
        assert!(a.begin(2, 4, false).is_err());
        a.begin(2, 3, false).unwrap();
        a.submit(("removeUnit", 0), vec![]).unwrap(); // Unit indices change too.
        wait(&mut a, |a| {
            a.operations.get(&ids[1]).is_some_and(|op| op.step() == 5)
        });
        assert!(a.start_login(1, false).is_err() && a.start_login(4, false).is_err());
        wait(&mut a, |a| a.idle());
        let saved = a.db.read().unwrap();
        assert_eq!((saved.account(0), saved.account(1)), (Some(1), Some(3)));
        assert!(a.operations[&ids[1]]
            .failure()
            .unwrap()
            .contains("已恢复原绑定"));
        a.act(("nav", 0));
        a.draw().unwrap();
        a.click_visible(("progress", 0));
        let failed = a.progress[&ids[1]].hwnd;
        a.paint_panel(failed);
        for action in ["retry", "forceRetry"] {
            assert!(a.progress[&ids[1]]
                .canvas
                .hits
                .iter()
                .any(|(_, k)| k.0 == action));
        }
        assert!(a.progress[&ids[1]]
            .canvas
            .hits
            .iter()
            .any(|(_, k)| k.0 == "exportLog"));
        a.panel_action(failed, "back");
        assert!(a.operations.is_empty() && a.progress.is_empty());
        // A verification failure is routed by ticket, including when another
        // verification is still running and the first unit was removed.
        fs::write(homes[1].join("mock-email"), "wrong@example.com").unwrap();
        fs::write(
            homes[2].join("mock-email"),
            &a.data.accounts[3].contact.email,
        )
        .unwrap();
        fs::write(homes[2].join("hold-read"), "").unwrap();
        a.begin(1, 3, false).unwrap();
        a.begin(0, 1, false).unwrap();
        wait(&mut a, |a| a.operations[&ids[1]].failure().is_some());
        assert!(a.operations[&ids[2]].failure().is_none());
        assert!(a.notice.contains("02"));
        fs::remove_file(homes[2].join("hold-read")).unwrap();
        wait(&mut a, |a| a.idle());
        assert_eq!(a.operations.len(), 1);
        assert!(a.operations[&ids[1]].failure().unwrap().contains("不匹配"));
        assert_eq!(a.operations[&ids[1]].status(), "账号核验失败");
        drop(a);
        DestroyWindow(main).unwrap();
        CoUninitialize();
    }
}

#[test]
fn outlet_probe_keeps_unit_selection_and_never_falls_back_from_a_missing_node() {
    use crate::tests;
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    let tmp = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let mut a = App::open(
            hwnd,
            Canvas::create(hwnd, 1280, 800).unwrap(),
            tmp.0.clone(),
        )
        .unwrap();
        a.data.proxies = crate::proxy::Catalog::parse(
            b"proxies:\n  - {name: sample, type: http, server: proxy.invalid, port: 9001}",
        )
        .unwrap()
        .nodes;
        let id = Some(a.data.proxies[0].id);
        a.data.units[0].profile.last_pid = Some(102);
        a.data.units[0].proxy = id;
        a.data.units[0].configure_proxy(None);
        a.detail(0, 3).unwrap();
        a.fixture_outlet(Some(49));
        a.data.units[0].proxy = Some(uuid::Uuid::new_v4());
        assert!(a.handle(("currentProbe", 0)).is_err());
        assert!(a.handle(("unitProbe", 2)).is_err());
        assert!(a.popup.is_none() && !a.proxy_ui.busy());
        a.data.units[0].proxy = id;
        a.handle(("currentProbe", 0)).unwrap();
        assert!(a.popup == Some(Popup::Outlet(id)));
        assert!(a.handle(("retryProbe", 0)).is_err());
        a.dismiss();
        a.go(1);
        assert!(a.poll_proxy() && a.popup.is_none());
        assert_eq!(a.proxy_ui.reading(id, false), "49 ms");
        assert!(!a.notice.contains("203.0.113."));
        assert!(a.handle(("unitProbe", 0)).is_err());
        a.detail(0, 3).unwrap();
        a.fixture_outlet(None);
        a.handle(("unitProbe", 0)).unwrap();
        assert!(a.poll_proxy() && a.proxy_ui.failure(None).is_some());
        a.fixture_outlet(Some(75));
        a.handle(("retryProbe", 0)).unwrap();
        assert!(a.poll_proxy() && a.proxy_ui.failure(None).is_none());
        assert_eq!(a.proxy_ui.reading(None, false), "75 ms");
        assert_eq!(a.proxy_ui.reading(id, false), "49 ms");
        assert_eq!(a.data.units[0].proxy, id);
        assert_eq!(a.data.units[0].launch_proxy(), None);
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

#[test]
fn quota_timers_follow_running_bindings_and_prioritize_them_over_pool_scans() {
    use crate::tests;
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let mut a = App::open(hwnd, Canvas::create(hwnd, 1120, 768).unwrap(), t.0.clone()).unwrap();
        a.data.accounts = (0..4).map(tests::account).collect();
        a.data.assign(0, Some(2)).unwrap();
        a.data.assign(1, Some(1)).unwrap(); // Retains its binding while stopped.
        a.data.units[0].profile.last_pid = Some(101);
        a.data.units[0].background = true;
        a.data.accounts[0].contact.email = a.data.accounts[2].contact.email.clone();
        a.data.accounts[0].workspace.account_id = Some("other".into());
        a.data.accounts[3].access = Access::Imported;
        let start = a.last_pool_sync;
        // Occupy every worker so we can inspect the scheduled IDs without doing I/O.
        let block = |a: &mut App| {
            a.tasks = Tasks::default();
            [0, 1, 2, 3].map(|i| {
                a.tasks.push(format!("busy-{i}"), Job::Refresh).unwrap();
                a.tasks.start().unwrap().ticket
            })
        };
        let check = |a: &mut App, seconds: i64, expected: &[usize]| {
            a.schedule_refresh(start + seconds);
            a.schedule_refresh(start + seconds);
            let pending: Vec<_> = a
                .tasks
                .list(Kind::Refresh)
                .filter(|(_, running)| !running)
                .map(|(id, _)| a.data.accounts.iter().position(|acc| acc.id == id).unwrap())
                .collect();
            assert_eq!(pending, expected, "at {seconds}s");
        };
        let expect_skipped = |a: &mut App, occupied: [u64; 4]| {
            for ticket in occupied {
                a.tasks.finish(ticket);
            }
            a.pump();
            assert!(a.idle());
        };
        let occupied = block(&mut a);
        check(&mut a, 59, &[]);
        check(&mut a, 60, &[2]);
        // Stopping a running instance invalidates its already queued fast refresh.
        a.data.units[0].stopped();
        expect_skipped(&mut a, occupied);
        a.data.units[1].profile.last_pid = Some(102);
        a.data.running_refresh = Some(45);
        block(&mut a);
        check(&mut a, 105, &[1]);
        let occupied = block(&mut a);
        check(&mut a, 120, &[0, 2, 3]);
        check(&mut a, 150, &[1, 0, 2, 3]);
        a.data.units[1].stopped();
        a.data.refresh = 0;
        expect_skipped(&mut a, occupied);

        a.data.assign(0, Some(0)).unwrap();
        a.data.units[0].profile.last_pid = Some(103);
        a.data.running_refresh = Some(30);
        block(&mut a);
        check(&mut a, 180, &[0]);
        block(&mut a);
        a.data.refresh = 120;
        a.data.running_refresh = Some(0);
        check(&mut a, 240, &[1, 2, 3]);
        block(&mut a);
        a.data.running_refresh = Some(60);
        check(&mut a, 360, &[0, 1, 2, 3]);

        // Retry deadlines remain independent of both periodic timers.
        block(&mut a);
        a.data.accounts[0].refresh_failed(start + 365);
        a.data.accounts[1].refresh_failed(start + 365);
        a.data.refresh = 0;
        check(&mut a, 420, &[]);
        check(&mut a, 425, &[0]);
        block(&mut a);
        a.data.running_refresh = Some(0);
        check(&mut a, 426, &[]);
        a.data.refresh = 120;
        check(&mut a, 427, &[1]);
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

#[test]
fn automatic_verification_recovers_offline_accounts_and_stops_on_revocation() {
    use crate::tests;
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = crate::create_window().unwrap();
        let open =
            || App::open(hwnd, Canvas::create(hwnd, 1120, 768).unwrap(), t.0.clone()).unwrap();
        let mut a = open();
        a.use_fixture_cli();
        a.data.updates.automatic = false;
        a.data.refresh = 3600;
        a.data.accounts.push(tests::account(0));
        let import = r#"{"email":"import@example.com","id_token":"demo","account_id":"team","access_token":"fake","refresh_token":"fixture"}"#;
        a.import_accounts(transfer::parse_backup(import).unwrap())
            .unwrap();
        let homes: Vec<_> = a
            .data
            .accounts
            .iter()
            .map(|account| {
                let home = account.home(&t.0);
                fs::create_dir_all(&home).unwrap();
                fs::write(home.join("mock-email"), &account.contact.email).unwrap();
                home
            })
            .collect();
        fs::write(homes[0].join("fail-quota"), "").unwrap();
        a.commit().unwrap();
        a.data.auto_verify.verify_imported = false;
        a.last_pool_sync = now() - a.data.refresh;
        a.tick();
        wait(&mut a, App::idle);
        assert_eq!(a.data.accounts[1].access, Access::Imported);
        assert!(!homes[1].join("auth.json").exists());
        let first = a.data.accounts[0].retry.unwrap();
        assert_eq!(first.failures, 1);
        assert!(a.notice.is_empty());
        a.data.auto_verify.verify_imported = true;
        a.last_pool_sync = now() - a.data.refresh;
        a.schedule_refresh(now());
        wait(&mut a, App::idle);
        assert!(a.data.accounts[1].active() && homes[1].join("auth.json").exists());
        assert_eq!(a.data.accounts[0].retry.unwrap().at, first.at);
        let cli = a.cli.take();
        drop(a);

        let mut a = open();
        a.cli = cli;
        let id = a.data.accounts[0].id.clone();
        assert_eq!(a.data.accounts[0].retry.unwrap().at, first.at);
        a.schedule_refresh(first.at - 1);
        assert!(a.idle());
        // Saturate all four slots, then turn off retries before this one starts.
        let occupied = [0, 1, 2, 3].map(|i| {
            a.tasks.push(format!("busy-{i}"), Job::Refresh).unwrap();
            a.tasks.start().unwrap().ticket
        });
        a.schedule_refresh(first.at);
        assert_eq!(
            a.tasks.list(Kind::Refresh).last(),
            Some((id.as_str(), false))
        );
        a.data.auto_verify.retry_failed = false;
        for ticket in occupied {
            a.tasks.finish(ticket);
        }
        a.pump();
        assert!(a.idle());
        assert_eq!(a.data.accounts[0].retry.unwrap().at, first.at);
        a.data.auto_verify.retry_failed = true;
        a.schedule_refresh(first.at);
        a.schedule_refresh(first.at);
        assert_eq!(a.tasks.list(Kind::Refresh).count(), 1);
        wait(&mut a, App::idle);
        let second = a.data.accounts[0].retry.unwrap();
        assert_eq!(second.failures, 2);
        assert!(second.at > first.at && a.notice.is_empty());

        fs::remove_file(homes[0].join("fail-quota")).unwrap();
        a.schedule_refresh(second.at);
        wait(&mut a, App::idle);
        let saved = a.db.read().unwrap();
        let recovered = &saved.accounts[0];
        assert!(recovered.active() && recovered.retry.is_none() && recovered.issue.is_empty());
        assert_eq!(recovered.limit(true).unwrap().0, 91);
        assert!(a.notice.is_empty());

        // Even failures before starting a worker must not retry on every tick.
        a.data.accounts[0].proxy = Some(uuid::Uuid::new_v4());
        a.act(("refreshOne", 0));
        let retry = a.data.accounts[0].retry.unwrap();
        assert_eq!(retry.failures, 1);
        a.schedule_refresh(retry.at);
        a.schedule_refresh(retry.at + 1);
        assert_eq!(a.data.accounts[0].retry.unwrap().failures, 2);
        a.data.accounts[0].proxy = None;
        a.act(("refreshOne", 0));
        wait(&mut a, App::idle);
        assert!(a.data.accounts[0].active() && a.data.accounts[0].retry.is_none());

        fs::write(homes[0].join("expired-login"), "").unwrap();
        a.data.accounts[0].refresh_failed(now() - 60);
        a.schedule_refresh(now());
        wait(&mut a, App::idle);
        assert_eq!(a.data.accounts[0].access, Access::Reauthorize);
        assert!(a.data.accounts[0].retry.is_none());
        a.schedule_refresh(now() + 1800);
        assert!(!a.tasks.contains(Kind::Refresh, &id));
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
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
        a.last_pool_sync = now() - 120;
        let account = tests::account(0);
        let home = account.home(&t.0);
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("mock-email"), &account.contact.email).unwrap();
        a.data.accounts.push(account);
        // A pre-upgrade failure has no deadline. Recover it while in the tray.
        let mut legacy = tests::account(1);
        legacy.access = Access::Offline;
        let legacy_home = legacy.home(&t.0);
        fs::create_dir_all(&legacy_home).unwrap();
        fs::write(legacy_home.join("mock-email"), &legacy.contact.email).unwrap();
        a.data.accounts.push(legacy);
        a.commit().unwrap();
        let headless = std::env::var_os("CODEXDOCK_HEADLESS").is_some();
        if headless {
            assert!(FindWindowW(w!("Shell_TrayWnd"), None).is_err());
            a.tray.fixture_anchor = Some(windows::Win32::Foundation::RECT {
                left: 840,
                top: 752,
                right: 872,
                bottom: 800,
            });
            eprintln!("Isolated desktop: synthetic icon anchor, native menu and window messages");
        }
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
        assert!(saved.accounts[1].active());
        assert_eq!(saved.accounts[1].limit(true).unwrap().0, 91);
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
        // The system fallback runs a nested menu loop. Queue its keys before
        // sending the event. The custom menu has its own keyboard target.
        assert_ne!(SetTimer(hwnd, 2, 2000, Some(cancel_menu)), 0);
        if !headless {
            for key in [VK_UP, VK_RETURN] {
                PostMessageW(hwnd, WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(1)).unwrap();
            }
        }
        send(
            tray::TRAY_EVENT,
            tray::MANAGER_ID as usize,
            WM_RBUTTONUP as isize,
        );
        let _ = KillTimer(hwnd, 2);
        let card = APP.with(|c| c.borrow().as_ref().unwrap().tray.menu_handle());
        assert!(!headless || card.is_some());
        if let Some(menu) = card {
            for key in [VK_UP, VK_RETURN] {
                SendMessageW(menu, WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(1));
            }
            assert!(!IsWindowVisible(menu).as_bool());
        }
        let mut msg = MSG::default();
        if PeekMessageW(&mut msg, hwnd, WM_COMMAND, WM_COMMAND, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
        assert!(!IsWindow(hwnd).as_bool());
        APP.with(|cell| cell.borrow_mut().take());
        CoUninitialize();
    }
}

impl App {
    pub(crate) fn fixture_refresh_batch(&mut self) {
        assert!(self.root.starts_with(std::env::temp_dir()) && self.idle());
        self.refresh_multiple((0..self.data.accounts.len()).collect())
            .unwrap();
        while let Some(t) = self.tasks.start() {
            let mut account = self
                .data
                .accounts
                .iter()
                .find(|a| a.id == t.id)
                .unwrap()
                .clone();
            account.updated = now();
            let result = if account.access == Access::Reauthorize {
                Err(anyhow::anyhow!("登录已失效"))
            } else {
                Ok(Update {
                    account,
                    login_file: None,
                    note: "额度已更新".into(),
                    reply: None,
                })
            };
            self.response((t.ticket, None, result));
        }
        assert!(self.popup == Some(Popup::Inspector) && self.idle());
    }
    pub(crate) fn fixture_waiting(&mut self, k: usize, test: bool) {
        assert!(self.root.starts_with(std::env::temp_dir()) && self.idle());
        let settings = test.then(|| TestSettings::new("test", "medium").unwrap());
        let t = self
            .tasks
            .push(
                self.data.accounts[k].id.clone(),
                Job::Message {
                    label: "离线".into(),
                    prompt: "隔离样本".into(),
                    test: settings.clone(),
                },
            )
            .unwrap();
        if let Some(s) = settings {
            let mut b = self
                .db
                .start_test(&self.data, &[k], "鹈鹕测试", "隔离样本".into(), &s)
                .unwrap();
            b.rows[0].ticket = Some(t);
            self.test_batches.push(b);
        }
        self.act(("tasks", if test { Kind::Test } else { Kind::Wake } as usize));
    }
    pub(crate) fn fixture_clear(&mut self) {
        assert!(self.root.starts_with(std::env::temp_dir()) && self.idle());
        let n = self.db.test_history().unwrap().len();
        assert!(n > 0);
        self.act(("clearArchive", 0));
        self.act(("back", 0));
        assert_eq!(n, self.db.test_history().unwrap().len());
        self.act(("clearArchive", 0));
        self.act(("noticeOK", 0));
        assert!(
            self.db.test_history().unwrap().is_empty()
                && self.db.recent_wakes().unwrap().is_empty()
        );
        assert_eq!(
            self.db.read().unwrap().accounts.len(),
            self.data.accounts.len()
        );
    }
}

/// An offscreen target. Pictures are only written to CODEXDOCK_TEST_IMAGES.
struct Picture {
    dc: windows::Win32::Graphics::Gdi::HDC,
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    previous: windows::Win32::Graphics::Gdi::HGDIOBJ,
    data: *const u8,
}
impl Picture {
    const SIZE: (i32, i32) = (1280, 800);
    unsafe fn attach(a: &mut App) -> Self {
        use windows::Win32::Graphics::Gdi::*;
        let (w, h) = Self::SIZE;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let mut data = std::ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, None, 0).unwrap();
        let previous = SelectObject(dc, bitmap);
        a.canvas.bind_test_dc(dc, w, h).unwrap();
        a.canvas.test_scale(w as u32, h as u32, 96);
        Self {
            dc,
            bitmap,
            previous,
            data: data.cast(),
        }
    }
    fn save(&self, name: &str) {
        let Some(dir) = std::env::var_os("CODEXDOCK_TEST_IMAGES") else {
            return;
        };
        let pixels = unsafe {
            let _ = windows::Win32::Graphics::Gdi::GdiFlush();
            std::slice::from_raw_parts(self.data, (Self::SIZE.0 * Self::SIZE.1 * 4) as usize)
        };
        fs::write(PathBuf::from(dir).join(format!("{name}.bgra")), pixels).unwrap();
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::*;
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.dc);
        }
    }
}

#[test]
fn automatic_login_needs_complete_credentials_and_starts_from_the_dialog() {
    use crate::tests;
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let main = crate::create_window().unwrap();
        let mut a = App::open(main, Canvas::create(main, 1280, 800).unwrap(), t.0.clone()).unwrap();
        a.use_fixture_cli();
        a.data.updates.automatic = false;
        a.data.refresh = 0;
        let rows = "auto@example.com----made up----GEZDGNBVGY3TQOJQ\nmail@example.com\nbad@example.com----made up----!!";
        a.import_accounts(transfer::parse_text(rows).unwrap())
            .unwrap();
        assert_eq!(a.data.accounts.len(), 3);
        for account in &mut a.data.accounts {
            account.access = Access::Reauthorize;
        }
        let picture = Picture::attach(&mut a);
        let save = |name: &str| picture.save(name);
        let offered = |a: &App| a.canvas.hits.iter().any(|(_, key)| *key == ("authMode", 2));
        a.act(("nav", 1));
        for k in [1, 2] {
            a.act(("authSheet", k));
            a.draw().unwrap();
            assert!(!offered(&a) && !a.inspector.auto);
            a.act(("authMode", 2));
            assert!(!a.inspector.auto);
            a.dismiss();
        }
        for full in [false, true] {
            a.act((if full { "authFull" } else { "authSheet" }, 0));
            for dark in [true, false] {
                a.draw_theme(dark).unwrap();
                save(&format!("dialog-{full}-{dark}"));
            }
            assert!(offered(&a) && a.inspector.auto && !a.inspector.external);
            a.click_visible(("authMode", 1));
            assert!(!a.inspector.auto && a.inspector.external);
            a.draw().unwrap();
            a.click_visible(("authMode", 0));
            assert!(!a.inspector.auto && !a.inspector.external);
            a.draw().unwrap();
            a.click_visible(("authMode", 2));
            a.draw().unwrap();
            a.click_visible(("reviewIdentity", 0));
            a.draw_theme(false).unwrap();
            save(&format!("identity-{full}"));
            if !full {
                a.dismiss();
            }
        }
        // The worker only reports its link through tick, which would open the
        // real site. Inspect the attempt and cancel it before the next tick.
        a.click_visible(("authorizeTarget", 0));
        assert!(a.popup.is_none());
        let id = a.data.accounts[0].id.clone();
        let hwnd = a.auth_hwnd(0);
        let panel = |a: &mut App, name: &str| {
            let auth = &a.authorizations[&id];
            let c = &mut a.canvas;
            c.start();
            c.fill(Rect(0., 0., 1280., 800.), PAPER, 0.);
            auth.login.draw(&auth.window.as_ref().unwrap().form, c);
            c.finish().unwrap();
            save(name);
        };
        assert!(!a.authorizations[&id].login.can_automate());
        panel(&mut a, "panel-auto");
        a.panel_action(hwnd, "back");
        assert!(!a.authorizations.contains_key(&id));
        // The plain entry stays manual until automatic filling is chosen there.
        a.act(("login", 0));
        assert!(a.authorizations[&id].login.can_automate());
        let hwnd = a.auth_hwnd(0);
        let window = a.authorizations.get_mut(&id).unwrap().window.as_mut();
        window.unwrap().form.error = "上次的错误".into();
        a.panel_action(hwnd, "autoAuth");
        assert!(a.auth_window(0).form.error.is_empty());
        assert!(!a.authorizations[&id].login.can_automate());
        a.panel_action(hwnd, "back");
        assert!(a.authorizations.is_empty());
        drop(a);
        drop(picture);
        DestroyWindow(main).unwrap();
        CoUninitialize();
    }
}

unsafe fn renewal_scene(root: &std::path::Path) -> App {
    let main = crate::create_window().unwrap();
    let mut a = App::open(
        main,
        Canvas::create(main, 1280, 800).unwrap(),
        root.to_owned(),
    )
    .unwrap();
    a.use_fixture_cli();
    a.data.updates.automatic = false;
    a.data.refresh = 0;
    a.data.running_refresh = Some(0);
    // Names in display order. Only "plain" lacks the stored credentials.
    let rows = ["one", "two", "manual", "refused", "plain", "fine"]
        .map(|name| {
            let secrets = if name == "plain" {
                ""
            } else {
                "----made up----GEZDGNBVGY3TQOJQ"
            };
            format!("{name}@example.com{secrets}")
        })
        .join("\n");
    a.import_accounts(transfer::parse_text(&rows).unwrap())
        .unwrap();
    for account in &mut a.data.accounts {
        let home = account.home(root);
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("mock-email"), &account.contact.email).unwrap();
        account.access = Access::Reauthorize;
    }
    a.data.accounts[5].access = Access::Verified;
    a.commit().unwrap();
    a
}

impl App {
    fn renewing(&self) -> Vec<usize> {
        let mut rows = self
            .renewals
            .running()
            .map(|id| self.login_index(id).unwrap())
            .collect::<Vec<_>>();
        rows.sort_unstable();
        rows
    }
    fn background_login(&mut self, k: usize) -> &mut Login {
        let id = &self.data.accounts[k].id;
        &mut self.authorizations.get_mut(id).unwrap().login
    }
    /// Move the renewal clock without waiting for its pauses.
    fn skip_renewal_time(&mut self, seconds: i64) {
        self.renewal_skew += seconds;
        self.tick();
    }
    fn finish_background_login(&mut self, k: usize) {
        wait(self, |a| a.callback_for(k).is_some());
        assert_eq!(visit_callback(&self.callback_for(k).unwrap()), 200);
        let id = self.data.accounts[k].id.clone();
        wait(self, |a| !a.renewals.is_running(&id));
    }
}

#[test]
fn batch_renewal_runs_hidden_with_the_chosen_limit_and_reports_each_result() {
    use crate::{auth::Pause, tests};
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let mut a = renewal_scene(&t.0);
        let picture = Picture::attach(&mut a);
        assert_eq!(a.data.auto_verify.parallel(), 1);
        assert!(!a.data.auto_verify.renew_login);
        a.act(("preferences", 1));
        a.draw().unwrap();
        a.act(("rateMenu", 2));
        a.draw().unwrap();
        picture.save("renew-settings");
        a.click_visible(("setParallel", 2));
        let saved = Store::open(&t.0).unwrap().read().unwrap();
        assert_eq!(saved.auto_verify.parallel(), 2);

        // Nothing starts by itself while the switch is off.
        a.skip_renewal_time(1_000);
        assert!(a.renewals.idle());
        a.act(("nav", 1));
        a.draw().unwrap();
        a.click_visible(("libraryMenu", 0));
        a.draw().unwrap();
        picture.save("renew-menu");
        a.click_visible(("renewSheet", 0));
        let notice = &a.inspector.notice;
        assert!(notice.line.contains(" 4 个") && notice.info.contains("跳过 1 个"));
        assert!(notice.info.contains("同时进行 2 个") && a.renewals.idle());
        a.draw().unwrap();
        picture.save("renew-confirm");
        a.click_visible(("noticeOK", 0));
        assert_eq!(a.renewals.progress(), Some((0, 4)));
        a.tick();
        assert_eq!(a.renewing(), [0]);
        a.skip_renewal_time(3);
        assert_eq!(a.renewing(), [0, 1]);
        a.skip_renewal_time(3);
        assert_eq!(a.renewing(), [0, 1]);
        for auth in a.authorizations.values() {
            assert!(auth.window.is_none() && auth.login.background());
        }
        a.act(("layout", 0));
        a.act(("libraryMenu", 0));
        a.draw().unwrap();
        picture.save("renew-running");
        a.dismiss();
        a.finish_background_login(1);
        assert!(a.data.accounts[1].active());
        a.skip_renewal_time(3);
        assert_eq!(a.renewing(), [0, 2]);
        a.background_login(2).simulate_pause(Pause::Phone);
        a.tick();
        assert_eq!(a.renewing(), [0, 2]);
        a.skip_renewal_time(10);
        assert_eq!(a.data.accounts[2].issue, Pause::Phone.reason());
        a.skip_renewal_time(3);
        assert_eq!(a.renewing(), [0, 3]);
        a.background_login(3).simulate_refusal();
        a.tick();
        assert_eq!(a.renewing(), [0]);
        assert!(a.data.accounts[3].issue.contains("未接受密码"));
        a.finish_background_login(0);
        assert!(a.renewals.progress().is_none() && a.authorizations.is_empty());
        let notice = &a.inspector.notice;
        assert!(a.popup == Some(Popup::Inspector));
        assert_eq!(notice.line, "共 4 个，成功 2 个，需手动 1 个，失败 1 个。");
        for part in ["需要绑定手机号 1 个", "登录页未接受密码 1 个"] {
            assert!(notice.info.contains(part), "{}", notice.info);
        }
        a.draw().unwrap();
        picture.save("renew-summary");
        let records = a.ui.completed.iter().filter(|r| r.title == "授权").count();
        assert_eq!(records, 4);
        let saved = Store::open(&t.0).unwrap().read().unwrap();
        let blocked = |k: usize| saved.accounts[k].renewal.unwrap().blocked;
        assert!(!blocked(0) && !blocked(1) && blocked(2) && blocked(3));
        assert!(saved.accounts[4].renewal.is_none());
        a.dismiss();

        // The reason is on the account in both layouts and in the task list.
        assert_eq!(a.data.accounts[2].login_issue(), Some("需要绑定手机号"));
        a.draw().unwrap();
        picture.save("reason-cards");
        a.act(("layout", 1));
        a.draw().unwrap();
        picture.save("reason-list");
        a.act(("nav", workbench::TASKS));
        a.draw().unwrap();
        picture.save("reason-tasks");
        a.act(("nav", 1));

        // Stopping cancels the running attempt and keeps the rest untouched.
        a.act(("select", 2));
        a.act(("select", 3));
        a.act(("select", 5));
        assert_eq!(a.selected.len(), 3);
        a.act(("renewSheet", 0));
        assert!(a.inspector.notice.line.contains(" 2 个"));
        a.act(("noticeOK", 0));
        a.skip_renewal_time(3);
        assert_eq!(a.renewing(), [2]);
        a.act(("libraryMenu", 0));
        a.draw().unwrap();
        a.click_visible(("stopRenew", 0));
        assert!(a.renewals.idle() && a.authorizations.is_empty());
        wait(&mut a, |a| a.idle());
        assert_eq!(a.data.accounts[2].access, Access::Reauthorize);
        let main = a.hwnd;
        drop(a);
        drop(picture);
        DestroyWindow(main).unwrap();
        CoUninitialize();
    }
}

#[test]
fn dropped_accounts_renew_once_and_never_loop_or_disturb_running_instances() {
    use crate::tests;
    use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DestroyWindow};
    let t = tests::Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let mut a = renewal_scene(&t.0);
        for account in &mut a.data.accounts[1..5] {
            account.access = Access::Verified;
        }
        // Switching it on also covers an account that dropped earlier.
        let id = a.data.accounts[0].id.clone();
        a.act(("preferences", 1));
        a.draw().unwrap();
        a.act(("renewLogin", 0));
        assert!(a.data.auto_verify.renew_login);
        a.tick();
        assert_eq!(a.renewing(), [0]);
        a.finish_background_login(0);
        wait(&mut a, |a| a.idle());
        assert!(a.data.accounts[0].active());

        // It drops again while its instance still uses the login.
        a.db.bind(&t.0, &mut a.data, 0, Some(0), false).unwrap();
        let home = a.data.accounts[0].home(&t.0);
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("mock-email"), "one@example.com").unwrap();
        a.data.accounts[0].access = Access::Reauthorize;
        a.data.units[0].profile.last_pid = Some(std::process::id());
        a.renewal_skew += 7 * 3600;
        a.poll_renewals(vec![]);
        assert!(a.renewals.idle());
        a.data.units[0].profile.last_pid = None;
        a.skip_renewal_time(10);
        assert_eq!(a.renewing(), [0]);
        assert!(a.authorizations[&id].window.is_none());
        assert!(a.renewals.progress().is_none());
        a.finish_background_login(0);
        assert!(a.data.accounts[0].active() && a.popup.is_none());
        assert!(a.notice.contains("已自动重新授权"));
        wait(&mut a, |a| a.idle());

        // An account that drops again at once waits, also after a restart.
        a.data.accounts[0].access = Access::Reauthorize;
        a.commit().unwrap();
        a.skip_renewal_time(60);
        assert!(a.renewals.idle());
        let saved = Store::open(&t.0).unwrap().read().unwrap();
        assert!(saved.accounts[0].renewal.unwrap().at > 0 && saved.auto_verify.renew_login);
        a.skip_renewal_time(6 * 3600);
        assert_eq!(a.renewing(), [0]);

        // Opening the account hands the same attempt to the user.
        wait(&mut a, |a| a.callback_for(0).is_some());
        let link = a.callback_for(0).unwrap();
        a.start_login(0, false).unwrap();
        assert!(a.renewals.idle() && !a.background_login(0).background());
        assert_eq!(a.callback_for(0).unwrap(), link);
        let hwnd = a.auth_hwnd(0);
        a.panel_action(hwnd, "back");
        wait(&mut a, |a| a.idle());

        // A refusal is final until the user signs in. Turning the switch off
        // ends the attempt in progress.
        a.skip_renewal_time(7 * 3600);
        assert_eq!(a.renewing(), [0]);
        a.background_login(0).simulate_refusal();
        a.tick();
        assert!(a.notice.contains("未完成"));
        a.skip_renewal_time(30 * 24 * 3600);
        assert!(a.renewals.idle());
        a.data.accounts[1].access = Access::Reauthorize;
        a.skip_renewal_time(10);
        assert_eq!(a.renewing(), [1]);
        a.act(("preferences", 1));
        a.act(("renewLogin", 0));
        assert!(a.renewals.idle() && a.authorizations.is_empty());
        a.skip_renewal_time(60);
        assert!(a.renewals.idle());
        wait(&mut a, |a| a.idle());
        a.act(("renewLogin", 0));
        a.skip_renewal_time(10);
        assert_eq!(a.renewing(), [1]);
        a.act(("renewLogin", 0));
        assert!(a.renewals.idle());
        let main = a.hwnd;
        drop(a);
        DestroyWindow(main).unwrap();
        CoUninitialize();
    }
}
