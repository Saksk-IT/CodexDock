//! Opt-in visual checks. The only store opened here belongs to Sandbox.
//! Do not start timers or pump account jobs for the tutorial's illustrative PIDs.
use super::*;
use crate::app::{workbench::*, App, Popup};
use crate::launch::threads::Thread;
use codexdock_core::sessions::Status;
use uuid::Uuid;

fn lighthouse(i: usize) -> String {
    let (sky, sea, red, sun) = if i == 0 {
        ("#ffe9cf", "#284e6b", "#d4523d", 313)
    } else {
        ("#daf1f4", "#226582", "#007c74", 122)
    };
    format!(
        r#"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 420 200' width='100%' height='100%' preserveAspectRatio='xMidYMid slice'><path fill='{sky}' d='M0 0H420V200H0Z'/><circle cx='{sun}' cy='110' r='44' fill='#f5af51'/><path fill='#94c6ca' d='M0 100L76 124 190 90 284 115 420 90V200H0Z'/><path fill='{sea}' d='M0 141Q75 128 190 147T420 140V200H0Z'/><path stroke='#b9dddf' fill='none' stroke-width='2' d='M0 179L182 163 308 179 420 165M211 185L324 190 392 184'/><g transform='translate({} 0)'><path fill='#243a50' d='M-101 153L-39 129 -7 127 73 143 125 150Z M-20 40L0 27 20 40ZM-15 42H15V60H-15Z'/><path fill='#f6a848' d='M-10 45H10V55H-10Z'/><path fill='white' d='M-12 60H12L21 135H-21Z'/><path fill='{red}' d='M-14 75L13 67 15 82 -16 91ZM-18 106L17 96 19 112 -20 122Z'/></g></svg>"#,
        if i == 0 { 135 } else { 292 }
    )
}

// The library design assumes this import order, while unit actions below
// refer to assigned accounts by their original IDs. Never reorder production data.
const LIBRARY_ORDER: [usize; 8] = [2, 3, 4, 1, 5, 0, 6, 7];
fn library_order(a: &mut App) -> Vec<Account> {
    let original = std::mem::take(&mut a.data.accounts);
    a.data.accounts = LIBRARY_ORDER.map(|i| original[i].clone()).into();
    original
}
fn scene(a: &mut App) {
    let mut m = crate::view::workspace::tutorial_sample(3);
    m.updates.automatic = false;
    m.global.quota_alert = true;
    m.global.parallel = 3;
    m.global.serial_directory = true;
    for i in 0..3 {
        let pid = m.units[i].profile.last_pid.take();
        m.units[i].profile.bind_account_id = None;
        m.accounts[i].id = new_id();
        m.accounts[i].contact.group = "研发组".into();
        m.assign(i, Some(i)).unwrap();
        m.units[i].profile.last_pid = pid;
    }
    for (i, name) in ["nora", "alex", "noah", "jo", "evan"]
        .into_iter()
        .enumerate()
    {
        let mut user = account(3 + i);
        user.contact.email = format!("{name}.studio@example.com");
        user.skydive = m.accounts[i % 3].skydive.clone();
        if i < 4 {
            let (five, minutes, week, hours, remaining, sky_minutes) = [
                (100, 0, 72, 53, 60., 36),
                (100, 0, 51, 96, 36., 22),
                (63, 120, 32, 48, 45., 27),
                (41, 180, 39, 72, 28., 17),
            ][i];
            user.contact.group = "备用组".into();
            user.contact.plan = "Plus".into();
            let q = user.quota.as_mut().unwrap();
            q.hourly_percentage = five;
            q.hourly_reset_time = (minutes != 0).then_some(now() + minutes * 60);
            q.weekly_percentage = week;
            q.weekly_reset_time = Some(now() + hours * 3600);
            let sky = user.skydive.as_mut().unwrap();
            sky.remaining = remaining;
            sky.minutes = sky_minutes;
        }
        if i == 4 {
            user.access = Access::Reauthorize;
            user.quota = None;
            user.skydive = None;
        }
        m.accounts.push(user);
    }
    m.proxies=crate::proxy::Catalog::parse("proxies:\n  - {name: 日本东京 01, type: http, server: 127.0.0.1, port: 9001}\n  - {name: 新加坡 02, type: socks5, server: 127.0.0.1, port: 9002}\n  - {name: 美国西部 03, type: http, server: proxy.invalid, port: 9003}".as_bytes()).unwrap().nodes;
    for user in &mut m.accounts {
        let private = serde_json::json!({"extra":{
            "account_password": Uuid::new_v4().to_string(),
            "two_factor_secret": data_encoding::BASE32_NOPAD.encode(Uuid::new_v4().as_bytes())
        }});
        user.portable = Some(crate::protected::Protected::seal(&user.id, &private).unwrap());
    }
    m.units[0].proxy = Some(m.proxies[0].id);
    m.units[0].configure_proxy(Some(m.proxies[2].id));
    m.accounts[2].proxy = Some(m.proxies[1].id);
    a.data = m;
    for (i, (title, project, status)) in [
        ("修复购物车数量更新", "web-client", Status::Running),
        ("补充下单流程测试", "web-client", Status::Done),
        ("检查接口兼容性", "order-service", Status::Waiting),
        ("修正日报汇总", "daily-report", Status::Unknown),
        ("核对退款逻辑", "order-service", Status::Done),
        ("检查请求超时策略", "gateway", Status::Failed),
        ("导出回归测试报告", "regression", Status::Stopped),
        ("整理组件文档", "web-client", Status::Done),
    ]
    .into_iter()
    .enumerate()
    {
        let owner = match i {
            5 => 1,
            6 => 2,
            _ => 0,
        };
        a.ui.recent.push(Recent::fixture(
            &a.data,
            owner,
            Thread {
                id: Uuid::new_v4(),
                turn: Some(Uuid::new_v4()),
                title: title.into(),
                directory: PathBuf::from("sample").join(project),
                project: project.into(),
                updated: now() - i as i64 * 89,
                status,
            },
        ));
    }
}

// Give each synthetic desktop its own index and matching public message events.
// The owner check, database lookup and asynchronous file reader are the real ones.
fn index_messages(a: &App) {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    for row in &a.ui.recent {
        let i = row.owner(&a.data).unwrap();
        let home = a.data.units[i].home(&a.root);
        assert!(home.starts_with(&a.root) && a.root.starts_with(std::env::temp_dir()));
        let folder = home.join("sessions");
        std::fs::create_dir_all(&folder).unwrap();
        let acct = &a.data.accounts[a.data.account(i).unwrap()];
        let claim = json!({"email":acct.contact.email,"https://api.openai.com/auth":{"user_id":"fixture","chatgpt_account_id":"sample"}});
        let token = format!("test.{}.test", URL_SAFE_NO_PAD.encode(claim.to_string()));
        std::fs::write(
            home.join("auth.json"),
            json!({"tokens":{"access_token":token,"id_token":token}}).to_string(),
        )
        .unwrap();
        let db = rusqlite::Connection::open(home.join("state_7.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE IF NOT EXISTS threads(id TEXT PRIMARY KEY,updated_at INTEGER,archived INTEGER DEFAULT 0,source TEXT DEFAULT 'vscode',originator TEXT DEFAULT 'Codex Desktop',thread_source TEXT DEFAULT 'user',attached_thread_parent_id TEXT,agent_role TEXT,agent_nickname TEXT,model_provider TEXT DEFAULT 'openai',cwd TEXT,rollout_path TEXT,title TEXT)").unwrap();
        let t = &row.thread;
        let path = folder.join(format!("rollout-test-{}.jsonl", t.id));
        db.execute("INSERT OR REPLACE INTO threads(id,cwd,updated_at,rollout_path,title) VALUES(?,?,?,?,?)",rusqlite::params![t.id.to_string(),t.directory.to_str(),t.updated,path.to_str(),t.title]).unwrap();
        let input = [
            json!({"type":"session_meta","payload":{"id":t.id,"cwd":t.directory}}),
            json!({"type":"event_msg","payload":{"type":"user_message","message":format!("请帮我检查「{}」的边界情况。",t.title)}}),
            json!({"type":"event_msg","payload":{"type":"tool_call","message":"not a chat message"}}),
            json!({"type":"event_msg","payload":{"type":"agent_message","message":format!("已整理 {} 的本地测试样例，覆盖了正常输入、空值和重复提交。",t.project)}}),
        ];
        std::fs::write(
            path,
            input.iter().map(|v| format!("{v}\n")).collect::<String>(),
        )
        .unwrap();
    }
}

fn wait_for_dialogue(a: &mut App) {
    let start = std::time::Instant::now();
    while a.ui.dialogue.as_ref().unwrap().loading() {
        assert!(start.elapsed().as_secs() < 4);
        std::thread::sleep(std::time::Duration::from_millis(10));
        a.ui.poll();
    }
    let messages =
        a.ui.dialogue
            .as_ref()
            .unwrap()
            .messages
            .as_ref()
            .expect("expected verified sample");
    assert!(messages.len() == 2 && !messages[0].assistant && messages[1].assistant);
}

// One reusable native Direct2D target for all scenes at a given resolution.
unsafe fn render(a: &mut App, out: &std::path::Path, w: i32, h: i32, dpi: u32, suffix: &str) {
    let dc = CreateCompatibleDC(None);
    let mut data = std::ptr::null_mut();
    let bitmap = CreateDIBSection(
        dc,
        &BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        },
        DIB_RGB_COLORS,
        &mut data,
        None,
        0,
    )
    .unwrap();
    let previous = SelectObject(dc, bitmap);
    a.canvas.bind_test_dc(dc, w, h).unwrap();
    a.canvas.test_scale(w as u32, h as u32, dpi);
    let shot = |a: &mut App, key: &str| {
        for dark in [false, true] {
            a.draw_theme(dark).unwrap();
            let _ = GdiFlush();
            if let Some(f) = &a.form {
                f.print_review(dc, &a.canvas);
                let _ = GdiFlush();
            }
            let pixels = std::slice::from_raw_parts_mut(data.cast::<u8>(), (w * h * 4) as usize);
            if key == "compare" {
                a.previews.print_review_pair(pixels, w as usize).unwrap();
            }
            if suffix.is_empty() && matches!(key, "unit0_proxy" | "rail_unit0_proxy") {
                // Blank header space between labels, with the rail open or folded.
                let p = (420 * w as usize + 590) * 4;
                assert!(
                    pixels[p..p + 3]
                        .iter()
                        .all(|&v| if dark { v < 90 } else { v > 220 }),
                    "{key} table header did not follow theme"
                );
            }
            let theme = if dark { "-dark" } else { "" };
            std::fs::write(
                out.join(format!("review-{key}{theme}{suffix}.bgra")),
                pixels,
            )
            .unwrap();
        }
    };
    a.ui.collapsed = false;
    a.page = 0;
    a.scope = None;
    if suffix.is_empty() {
        let model = std::mem::replace(&mut a.data, crate::view::workspace::tutorial_sample(0));
        shot(a, "first");
        a.data = model;
    }
    a.ui.list = false;
    a.week = false;
    a.ui.tab = 0;
    a.ui.settings_tab = 0;
    a.proxy_ui.tab = 2;
    a.cards_view = false;
    shot(a, "home");
    assert_eq!(
        a.canvas.which(310. - a.canvas.left, 208.),
        Some(("detail", 0))
    );
    if suffix.is_empty() {
        for (page, name) in [
            (0, "list"),
            (1, "gridacct"),
            (3, "wake-full"),
            (4, "compose-full"),
            (5, "week"),
            (6, "netacct"),
            (6, "nodes"),
            (SETTINGS, "pref"),
            (SETTINGS, "retention"),
            (SETTINGS, "about"),
        ] {
            a.page = page;
            match name {
                "list" => a.ui.list = true,
                "gridacct" => a.cards_view = true,
                "week" => a.week = true,
                "netacct" => a.proxy_ui.tab = 1,
                "nodes" => a.proxy_ui.tab = 0,
                "pref" => a.ui.settings_tab = 1,
                "retention" => a.ui.settings_tab = 2,
                "about" => a.ui.settings_tab = 3,
                _ => (),
            }
            if name == "gridacct" {
                let original = library_order(a);
                shot(a, name);
                a.data.accounts = original;
            } else {
                shot(a, name);
            }
        }
        a.week = false;
        a.proxy_ui.tab = 2;
        a.ui.settings_tab = 0;
        a.page = 1;
        a.cards_view = false;
        let original = library_order(a);
        a.selected.extend([0, 3, 5]);
        shot(a, "selected");
        a.click_visible(("libraryMenu", 0));
        shot(a, "library-selected-menu");
        assert_eq!(a.canvas.menu_actions, [("newTask", 0), ("remove", 0)]);
        a.dismiss();
        a.data.accounts = original;
        a.selected.clear();
    }
    a.cards_view = false;
    if suffix.is_empty() {
        a.page = TASKS;
        a.act(("expandTask", 0));
        assert!(a.ui.expanded_test.is_some());
        a.draw().unwrap();
        a.click_visible(("batchRecord", 0));
        shot(a, "compare");
        assert_eq!(a.previews.comparison, Some(0));
        for (key, n) in [("source0", 1), ("source1", 2)] {
            a.click_visible(("readResult", n));
            assert!(a.form.is_some());
            shot(a, key);
            a.click_visible(("back", 0));
            a.draw().unwrap();
        }
        a.click_visible(("compareResults", 2));
        shot(a, "compare-page2");
        a.click_visible(("resultList", 0));
        assert!(a.previews.comparison.is_none());
        shot(a, "all-results");
        let reply = a.test_batches[0].rows[0].outcome.take();
        let other = a.test_batches[0].rows[1]
            .outcome
            .replace(Err("请求超时，可在任务记录中查看原因。".into()));
        shot(a, "pending-results");
        assert!(!a
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("copyResult", 1)));
        assert!(a
            .canvas
            .hits
            .iter()
            .any(|(_, key)| *key == ("copyResult", 2)));
        a.act(("readResult", 1));
        assert!(a.form.is_none() && a.notice.contains("等待账号回复"));
        a.test_batches[0].rows[0].outcome = reply;
        a.test_batches[0].rows[1].outcome = other;
        a.click_visible(("back", 0));
        assert!(a.test_batches.is_empty());
        a.ui.records = Workbench::tutorial(4, false)
            .records
            .into_iter()
            .skip(1)
            .collect();
        a.draw().unwrap();
        a.click_visible(("taskKinds", 0));
        shot(a, "types");
        for (i, label) in [
            (1, "onlytest"),
            (2, "wakeonly"),
            (3, "onlyrefresh"),
            (4, "onlyrecover"),
            (5, "onlyauth"),
            (6, "onlyunit"),
        ] {
            if a.popup.is_none() {
                a.click_visible(("taskKinds", 0));
                a.draw().unwrap();
            }
            a.click_visible(("taskKind", i));
            shot(a, label);
            assert_eq!(a.ui.task_kind, i);
        }
        a.act(("taskKind", 0));
        a.ui.task_search = "没有这条任务".into();
        shot(a, "noresult");
        a.click_visible(("clearTaskFilters", 0));
        assert!(a.ui.task_search.is_empty() && a.ui.task_filter == 0 && a.ui.task_kind == 0);
        let saved = (
            std::mem::take(&mut a.ui.records),
            std::mem::take(&mut a.ui.tests),
        );
        shot(a, "emptytasks");
        a.click_visible(("newTask", 0));
        assert!(a.popup == Some(Popup::NewTask));
        a.dismiss();
        (a.ui.records, a.ui.tests) = saved;
        a.draw().unwrap();
        a.click_visible(("newTask", 0));
        let click_task = |a: &mut App, key| {
            a.draw().unwrap();
            a.click_visible(key);
        };
        for i in 0..3 {
            click_task(a, ("taskAccount", i));
        }
        shot(a, "compose");
        click_task(a, ("taskPage", 3));
        click_task(a, ("taskPage", 0));
        click_task(a, ("reviewTask", 0));
        shot(a, "confirmtest");
        click_task(a, ("reviseTask", 0));
        click_task(a, ("composeMode", 1));
        assert_eq!(a.ui.composer.as_ref().unwrap().selected.len(), 3);
        shot(a, "pelican");
        let old = a.data.accounts[3..5].to_vec();
        for acct in &mut a.data.accounts[3..5] {
            acct.quota=Some(quota_from_protocol(&json!({"primary":{"usedPercent":0,"windowDurationMins":300,"resetsAt":now()-60},"secondary":{"usedPercent":34,"windowDurationMins":10080,"resetsAt":now()+195000}})).unwrap());
        }
        click_task(a, ("composeMode", 2));
        assert!(a.ui.composer.as_ref().unwrap().selected.is_empty());
        click_task(a, ("taskAccount", 3));
        click_task(a, ("taskAccount", 4));
        shot(a, "wake");
        click_task(a, ("reviewTask", 0));
        shot(a, "confirmwake");
        // The account becomes ineligible during the confirmation step.
        a.data.accounts[3].quota.as_mut().unwrap().hourly_percentage = 63;
        click_task(a, ("reviseTask", 0));
        click_task(a, ("reviewTask", 0));
        assert!(!a.ui.composer.as_ref().unwrap().confirming && a.idle());
        a.data.accounts[3..5].clone_from_slice(&old);
        a.act(("back", 0));
        assert!(a.ui.composer.is_none());
        for (i, label) in [(1, "live"), (2, "fails"), (3, "replies")] {
            a.act(("taskFilter", i));
            shot(a, label);
        }
        a.act(("taskFilter", 0));
        a.act(("expandTask", 0));
        shot(a, "collapsed");
        a.act(("expandTask", 0));
        a.draw().unwrap();
        a.click_visible(("taskMenu", 0));
        shot(a, "moretask");
        assert!(a.canvas.hits.iter().any(|(_, k)| *k == ("recoveryLog", 0)));
        a.dismiss();
        a.page = SESSIONS;
        a.draw().unwrap();
        a.click_visible(("dialogue", 3));
        wait_for_dialogue(a);
        shot(a, "dialogue");
        a.click_visible(("dialogueLog", 0));
        assert!(a.popup == Some(Popup::RecoveryLog));
        assert_eq!(
            a.log_filter.as_ref().map(|f| f.0),
            Some(a.data.units[0].number)
        );
        shot(a, "dialogue-log");
        a.click_visible(("back", 0));
        assert!(a.popup == Some(Popup::Dialogue));
        a.data.units[0].birth += 1;
        a.act(("dialogueLog", 0));
        assert!(a.popup == Some(Popup::Dialogue));
        assert!(a.ui.dialogue_row(&a.data).is_none());
        a.data.units[0].birth -= 1;
        a.dismiss();
        assert!(a.ui.dialogue.is_none());
        a.draw().unwrap();
        a.click_visible(("sessionUnits", 0));
        shot(a, "session-filter");
        a.click_visible(("sessionUnit", 2));
        assert_eq!(a.ui.session_rows(&a.data, None), [(5, 1)]);
        a.act(("sessionUnit", 0));
        a.draw().unwrap();
        assert!(!a
            .canvas
            .hits
            .iter()
            .any(|(_, k)| *k == ("markSession", 0) || *k == ("markSession", 2)));
        a.click_visible(("markSession", 1));
        a.act(("markSession", 7));
        assert_eq!(a.ui.marked.len(), 1, "same directory");
        a.act(("markSession", 5));
        assert_eq!(a.ui.marked.len(), 1, "other instance");
        a.act(("sessionSort", 0));
        assert_eq!(a.ui.session_rows(&a.data, None)[0].0, 7);
        a.act(("sessionSort", 0));
        shot(a, "sessions-selected");
        a.click_visible(("confirmSessions", 0));
        assert!(
            a.popup == Some(Popup::Inspector) && a.inspector.notice.action == ("applyManual", 0)
        );
        shot(a, "manual");
        a.dismiss();
        assert!(a.idle());
        a.act(("sessionPrivacy", 0));
        assert!(a.ui.marked.is_empty());
        a.ui.session_query = "web-client".into();
        assert!(a.ui.session_rows(&a.data, None).is_empty());
        a.ui.session_query.clear();
        shot(a, "sessions-private");
        assert!(!a.canvas.hits.iter().any(|(_, key)| key.0 == "dialogue"));
        a.act(("dialogue", 0));
        assert!(a.ui.dialogue.is_none() && a.popup.is_none());
        a.act(("sessionPrivacy", 0));
        for (i, label) in [(1, "busy"), (2, "await"), (3, "ended")] {
            a.act(("sessionTab", i));
            shot(a, label);
        }
        a.act(("sessionTab", 0));
        assert_eq!(a.ui.session_rows(&a.data, Some(0)).len(), 6);
        a.page = 2;
        a.act(("foldUnit", 1));
        a.act(("foldUnit", 2));
        shot(a, "recovery-folded");
        a.ui.recovery_checked = true;
        a.popup = Some(Popup::SessionScan);
        shot(a, "scan");
        a.click_visible(("scanSessions", 0));
        assert!(a.ui.recent.len() == 8 && !a.ui.loading && a.page == SESSIONS);
        a.ui.recovery_checked = false;
        a.ui.folded_units.clear();
        a.page = 1;
        a.act(("more", 0));
        shot(a, "accountmenu");
        assert!(a.canvas.hits.iter().any(|(_, k)| *k == ("authSheet", 0)));
        let recent = std::mem::take(&mut a.ui.recent);
        a.click_visible(("accountTest", 0));
        a.ui.recent = recent;
        let draft = a.ui.composer.as_ref().unwrap();
        assert!(
            draft.selected.len() == 1
                && draft.selected.contains(&a.data.accounts[0].id)
                && a.idle()
        );
        shot(a, "account-test");
        a.click_visible(("reviewTask", 0));
        assert!(a.ui.composer.as_ref().unwrap().confirming);
        a.dismiss();
        a.draw().unwrap();
        a.click_visible(("libraryMenu", 0));
        shot(a, "library-menu");
        assert_eq!(a.canvas.menu_actions, [("newTask", 0), ("history", 0)]);
        a.draw().unwrap();
        a.click_visible(("newTask", 0));
        a.draw().unwrap();
        a.click_visible(("composeMode", 2));
        assert!(a.ui.composer.as_ref().unwrap().wake());
        a.dismiss();
        a.selected.clear();
        a.page = 1;
        a.selected.extend([0, 3, 7]);
        a.draw().unwrap();
        a.click_visible(("libraryTest", 0));
        assert_eq!(a.compose_rows(a.ui.composer.as_ref().unwrap()), vec![0, 3]);
        shot(a, "library-test");
        a.click_visible(("editTask", 0));
        shot(a, "library-edit");
        if std::env::var_os("CODEXDOCK_HEADLESS").is_some() {
            a.click_visible(("testModels", 0));
            let picker = FindWindowExW(a.hwnd, None, w!("ComboBox"), None).unwrap();
            assert_ne!(
                SendMessageW(picker, CB_GETDROPPEDSTATE, WPARAM(0), LPARAM(0)).0,
                0
            );
            SendMessageW(picker, CB_SHOWDROPDOWN, WPARAM(0), LPARAM(0));
        }
        a.click_visible(("submit", 0));
        a.draw().unwrap();
        a.click_visible(("reviewTask", 0));
        shot(a, "library-confirm");
        a.dismiss();
        assert!(a.idle());
        a.selected.clear();
        for (group, name) in [(1, "bound"), (2, "spare"), (3, "expa")] {
            a.act(("filter", group));
            shot(a, name);
        }
        a.act(("clearFilters", 0));
        let original = library_order(a);
        for (i, tag) in [
            (0, "常用"),
            (1, "工作"),
            (3, "常用"),
            (4, "工作"),
            (6, "个人"),
        ] {
            a.data.accounts[i].contact.tags.push(tag.into());
        }
        let click_filter = |a: &mut App, key: crate::paint::Action| {
            a.draw().unwrap();
            a.click_visible(key);
        };
        for (i, name) in [(0, "filters"), (1, "filter-tags"), (2, "filter-sort")] {
            click_filter(a, ("libraryField", i));
            shot(a, name);
            assert!(a.popup == Some(Popup::LibraryField(i)));
        }
        a.dismiss();
        a.data.accounts = original;
        let old_group =
            std::mem::replace(&mut a.data.accounts[1].contact.group, "01-测试分组".into());
        let old_tags = std::mem::replace(
            &mut a.data.accounts[1].contact.tags,
            (0..9).map(|i| format!("01-样本{i}")).collect(),
        );
        a.selected.insert(1);
        click_filter(a, ("libraryField", 0));
        a.draw().unwrap();
        assert!(matches!(a.popup, Some(Popup::LibraryField(0))));
        assert!(!a.library_shortcut(0x31, false));
        let field = a
            .canvas
            .hits
            .iter()
            .find(|(_, key)| *key == ("libraryField", 0))
            .unwrap()
            .0;
        let option = a
            .canvas
            .hits
            .iter()
            .find(|(_, key)| *key == ("libraryChoice", 0))
            .unwrap()
            .0;
        assert!(option.1 > field.1 + field.3 && option.1 < field.1 + field.3 + 16.);
        click_filter(a, ("libraryField", 1));
        a.draw().unwrap();
        assert!(a.menu_key(35)); // End reveals the last tag, even on a later page.
        a.draw().unwrap();
        assert!(a.ui.library_choices.first > 0);
        a.scroll_by(-400.);
        assert_eq!(a.ui.library_choices.first, 0);
        assert!(a.canvas.menu_focus.is_none());
        click_filter(a, ("libraryPage", 1));
        a.draw().unwrap();
        let first = a.ui.library_choices.first;
        assert!(first > 0);
        assert!(a.menu_key(13)); // The checked item is off screen.
        assert!(a.popup.is_some() && a.filter.tag.is_empty());
        assert!(a.menu_key(40));
        assert_eq!(a.canvas.menu_focus, Some(("libraryChoice", first)));
        click_filter(a, ("libraryPage", 0));
        click_filter(a, ("back", 0));
        assert!(a.selected.contains(&1) && a.filter.tag.is_empty() && a.popup.is_none());
        click_filter(a, ("libraryField", 1));
        click_filter(a, ("libraryChoice", 6));
        assert!(a.selected.is_empty() && a.popup.is_none());
        click_filter(a, ("libraryField", 0));
        a.draw().unwrap();
        assert!(a.menu_key(40) && a.menu_key(13));
        assert_eq!(a.filter.group_name, "01-测试分组");
        assert_eq!(a.filter.tag, "01-样本5");
        assert_eq!(a.visible_accounts(), [1]);
        click_filter(a, ("libraryField", 2));
        a.draw().unwrap();
        click_filter(a, ("libraryChoice", 1));
        assert!(a.reset_order == crate::app::ResetOrder::Shortest);
        click_filter(a, ("clearFilters", 0));
        assert!(
            a.visible_accounts().len() == 8 && a.reset_order == crate::app::ResetOrder::Original
        );
        a.data.accounts[1].contact.group = old_group;
        a.data.accounts[1].contact.tags = old_tags;
        let original = library_order(a);
        for i in [2, 3] {
            a.data.accounts[i].contact.tags.push("降智".into());
        }
        click_filter(a, ("quality", 1));
        shot(a, "quality-flagged");
        assert_eq!(a.visible_accounts(), [2, 3]);
        assert!(a.filter.low_quality == Some(true) && a.popup.is_none());
        click_filter(a, ("quality", 2));
        shot(a, "quality-normal");
        assert_eq!(a.visible_accounts(), [0, 1, 4, 5, 6, 7]);
        assert_eq!(a.filter.low_quality, Some(false));
        click_filter(a, ("layout", 0));
        click_filter(a, ("all", 0));
        assert_eq!(a.selected.len(), a.visible_accounts().len());
        assert!(!a.selected.is_empty());
        shot(a, "quality-selected");
        click_filter(a, ("libraryMenu", 0));
        shot(a, "quality-selected-menu");
        assert_eq!(a.canvas.menu_actions, [("newTask", 0), ("remove", 0)]);
        a.dismiss();
        a.data.accounts = original;
        click_filter(a, ("quality", 2));
        assert!(a.filter.low_quality.is_none() && a.selected.is_empty());
        click_filter(a, ("layout", 1));
        click_filter(a, ("filter", 5));
        shot(a, "library-expiring");
        click_filter(a, ("clearFilters", 0));
        let saved = std::mem::replace(&mut a.data, Model::fresh());
        shot(a, "library-empty");
        click_filter(a, ("libraryMenu", 0));
        shot(a, "library-empty-menu");
        assert_eq!(a.canvas.menu_actions, [("newTask", 0), ("history", 0)]);
        a.dismiss();
        click_filter(a, ("libraryField", 0));
        shot(a, "groups-empty");
        click_filter(a, ("libraryField", 1));
        shot(a, "tags-empty");
        click_filter(a, ("libraryField", 1));
        assert!(a.popup.is_none());
        a.data = saved;
        let tap = |a: &mut App, key| {
            a.draw_theme(false).unwrap();
            a.click_visible(key);
        };
        tap(a, ("addSheet", 0));
        a.inspector
            .input(0, vec!["review@example.com".into()])
            .unwrap();
        a.inspector.input(1, vec!["文档校对".into()]).unwrap();
        a.inspector.input(2, vec!["备用组".into()]).unwrap();
        shot(a, "add");
        a.dismiss();
        tap(a, ("importSheet", 0));
        shot(a, "import");
        tap(a, ("importMode", 1));
        a.inspector
            .input(
                5,
                vec![format!(
                    "{}\nfirst@example.com\nsecond@example.com\nthird@example.com",
                    a.data.accounts[1].contact.email
                )],
            )
            .unwrap();
        tap(a, ("reviewImport", 0));
        assert_eq!((a.inspector.imports.len(), a.inspector.skipped), (4, 1));
        shot(a, "importcheck");
        a.dismiss();
        tap(a, ("exportSheet", 0));
        shot(a, "export");
        tap(a, ("reviewExport", 0));
        shot(a, "exportcheck");
        a.dismiss();
        a.selected.extend([0, 1, 2]);
        tap(a, ("editBatch", 0));
        a.inspector.input(2, vec!["研发组".into()]).unwrap();
        shot(a, "batch");
        let original = a.data.accounts[1].contact.group.clone();
        a.dismiss();
        assert_eq!(a.data.accounts[1].contact.group, original);
        a.selected.clear();
        a.act(("authFull", 7));
        shot(a, "auth");
        tap(a, ("manualHelp", 0));
        shot(a, "callback");
        tap(a, ("prepareCallback", 0));
        shot(a, "identity");
        a.dismiss();
        a.act(("profileSheet", 3));
        shot(a, "accountdetail");
        a.dismiss();
        for i in 0..8 {
            a.act(("profileSheet", i));
            assert_eq!(a.inspector.current(&a.data).unwrap(), i);
            shot(a, &format!("acct{i}_profile"));
            tap(a, ("privateFields", 0));
            shot(a, &format!("acct{i}_private"));
            for n in [1, 2] {
                assert!(a
                    .canvas
                    .hits
                    .iter()
                    .any(|(_, key)| *key == ("copyField", n)));
            }
            tap(a, ("back", 0));
            assert!(a.popup == Some(Popup::Inspector));
            a.dismiss();
            a.act(("more", i));
            tap(a, ("authSheet", i));
            shot(a, &format!("acct{i}_auth"));
            tap(a, ("reviewIdentity", 0));
            shot(a, &format!("acct{i}_identity"));
            assert_eq!(a.inspector.current(&a.data).unwrap(), i);
            a.dismiss();
        }
        assert!(a.idle() && a.authorizations.is_empty());
        for i in 0..8 {
            if i < 7 {
                a.complete_fixture_refresh(i, false);
                shot(a, &format!("acct{i}_refresh"));
                a.dismiss();
            }
            let original = library_order(a);
            let index = LIBRARY_ORDER.iter().position(|k| *k == i).unwrap();
            a.draw_theme(false).unwrap();
            a.click_visible(("more", index));
            shot(a, &format!("acct{i}_more"));
            let row = a
                .canvas
                .hits
                .iter()
                .find(|(_, k)| *k == ("profileSheet", index))
                .unwrap()
                .0;
            assert!(row.0 + row.2 <= 1280. && row.1 >= 44. && row.1 + 6. * 37. <= 800.);
            eprintln!("account {i} menu {:.0} {:.0}", row.0 - 5., row.1 - 7.);
            if i == 0 {
                assert!(a.menu_key(40));
                assert_eq!(a.canvas.menu_focus, Some(("profileSheet", index)));
                shot(a, "acct0-hover");
                a.canvas.pressed = Some(("profileSheet", index));
                shot(a, "acct0-press");
                a.canvas.pressed = None;
                assert!(a.menu_key(13));
                assert!(a.popup == Some(Popup::Inspector));
                assert_eq!(a.inspector.current(&a.data).unwrap(), index);
            }
            a.dismiss();
            a.data.accounts = original;
            if i < 3 {
                a.page = DETAIL;
                a.scope = Some(i);
                a.ui.tab = 0;
            }
            a.act(("accountProxy", i));
            shot(a, &format!("acct{i}_proxy"));
            a.dismiss();
            a.page = 1;
            a.scope = None;
        }
        let recent = std::mem::take(&mut a.ui.recent);
        a.complete_fixture_refresh(0, true);
        a.ui.recent = recent;
        a.notice.clear();
        a.page = 6;
        a.act(("proxy", 0));
        shot(a, "nodepick");
        a.dismiss();
        a.page = 0;
        a.ui.list = false;
        for (filter, name) in [(1, "running"), (2, "stopped"), (3, "low")] {
            a.act(("overviewFilter", filter));
            shot(a, name);
        }
        a.act(("overviewFilter", 0));
    }
    // Render the task board independently of the preceding quota update tests.
    a.ui.completed.clear();
    a.ui.records = Workbench::tutorial(4, false)
        .records
        .into_iter()
        .skip(1)
        .collect();
    if a.ui.expanded_test.is_none() && !a.ui.tests.is_empty() {
        a.act(("expandTask", 0));
    }
    for folded in [false, true] {
        a.ui.collapsed = folded;
        let rail = if folded { "rail_" } else { "" };
        for (page, name) in [
            (0, "home"),
            (0, "list"),
            (1, "accounts"),
            (TASKS, "tasks"),
            (SESSIONS, "sessions"),
            (2, "recover"),
            (5, "usage"),
            (6, "network"),
            (SETTINGS, "settings"),
            (DETAIL, "unit0"),
            (DETAIL, "unit0_recent"),
            (DETAIL, "unit0_recovery_empty"),
            (DETAIL, "unit0_proxy"),
        ] {
            if !suffix.is_empty()
                && !matches!(name, "home" | "accounts" | "tasks" | "sessions" | "recover")
            {
                continue;
            }
            a.page = page;
            a.scope = (page == DETAIL).then_some(0);
            a.ui.list = name == "list";
            a.ui.tab = match name {
                "unit0_recent" => 1,
                "unit0_recovery_empty" => 2,
                "unit0_proxy" => 3,
                _ => 0,
            };
            if name == "sessions" {
                assert_eq!(
                    a.ui.session_rows(&a.data, None).len(),
                    8,
                    "session sample at {suffix}"
                );
                a.act(("markSession", 7));
                assert!(a.ui.marked.contains(&7));
                shot(a, &format!("{rail}{name}"));
                a.act(("markSession", 7));
            } else if name == "accounts" {
                let original = library_order(a);
                shot(a, &format!("{rail}{name}"));
                a.data.accounts = original;
            } else {
                shot(a, &format!("{rail}{name}"));
            }
        }
    }
    a.ui.collapsed = false;
    a.scope = None;
    a.page = 0;
    if !suffix.is_empty() {
        a.draw_theme(false).unwrap();
        a.click_visible(("options", 2));
        shot(a, "menu2");
        let c = &a.canvas;
        for (rect, key) in &c.hits {
            if matches!(key.0, "unitCli" | "archiveUnit") {
                assert!(
                    rect.0 >= -c.left
                        && rect.0 + rect.2 <= 1120. + c.left
                        && rect.1 >= 40.
                        && rect.1 + rect.3 <= c.height
                );
            }
        }
        a.dismiss();
    }
    if suffix.is_empty() {
        for (page, key, pop) in [
            (0, "menu0", Popup::UnitMenu(0)),
            (0, "switch", Popup::Pick(1)),
            (2, "history-summary", Popup::RecoveryLog),
            (2, "session-preview", Popup::CheckSession(0)),
            (5, "usage-filter", Popup::UsageFilter),
            (0, "menu2", Popup::UnitMenu(2)),
            (DETAIL, "unit0_menu", Popup::UnitMenu(0)),
        ] {
            a.page = page;
            a.ui.tab = 0;
            a.scope = (page == DETAIL).then_some(0);
            a.picked = None;
            if let Popup::UnitMenu(i) = pop {
                a.draw_theme(false).unwrap();
                a.click_visible((
                    if page == DETAIL {
                        "unitMenu"
                    } else {
                        "options"
                    },
                    i,
                ));
                assert!(a.popup == Some(pop));
            } else {
                a.popup = Some(pop);
            }
            shot(a, key);
            if key == "menu2" {
                let r = a
                    .canvas
                    .hits
                    .iter()
                    .find(|(_, k)| *k == ("unitSheet", 2))
                    .unwrap()
                    .0;
                eprintln!("menu2 {:.0} {:.0}", r.0 - 5., r.1 - 44.);
                a.canvas.mouse = (r.0 + 25., r.1 + 15.);
                shot(a, "menu2-hover");
                a.canvas.pressed = Some(("unitSheet", 2));
                shot(a, "menu2-press");
                a.canvas.pressed = None;
                assert!(a.menu_key(38));
                assert_eq!(a.canvas.menu_focus, Some(("archiveUnit", 2)));
                shot(a, "menu2-warning");
                assert!(a.menu_key(40));
                assert_eq!(a.canvas.menu_focus, Some(("unitCli", 2)));
                assert_eq!(a.canvas.which(220., 230.), Some(("back", 0)));
                a.canvas.mouse = (-1., -1.);
            }
            a.dismiss();
        }
        a.scope = None;
        a.page = 2;
        a.act(("openRule", 0));
        a.act(("draftMode", 4));
        shot(a, "rules");
        a.dismiss();
        a.page = 0;
        let press = |a: &mut App, key| {
            a.draw_theme(false).unwrap();
            a.click_visible(key);
        };
        press(a, ("createUnit", 0));
        a.inspector.unit.name = "开发沙盒".into();
        a.inspector.unit.path = "sandbox".into();
        press(a, ("unitAccount", 0));
        assert!(!a.inspector.ids.is_empty());
        press(a, ("unitChoose", 0));
        shot(a, "newaccount");
        press(a, ("commitChoice", 0));
        press(a, ("unitRoute", 0));
        shot(a, "newproxy");
        press(a, ("commitChoice", 0));
        press(a, ("unitOption", 0));
        shot(a, "create");
        a.dismiss();
        a.act(("unitMenu", 2));
        press(a, ("archiveUnit", 2));
        shot(a, "archive");
        a.dismiss();
        a.act(("unitSheet", 0));
        shot(a, "edit");
        a.dismiss();
        for (key, i, name) in [
            ("choose", 3, "swconfirm"),
            ("restart", 0, "restart"),
            ("stop", 0, "shutdown"),
            ("release", 2, "unbind"),
        ] {
            a.act((key, i));
            assert!(a.form.as_ref().unwrap().unit_confirmation.is_some());
            shot(a, name);
            a.dismiss();
        }
        let saved = std::mem::take(&mut a.ui.completed);
        a.unit_feedback(1, "start");
        shot(a, "launch");
        a.dismiss();
        a.ui.completed = saved;
        for i in 0..3 {
            a.page = 0;
            a.scope = None;
            a.act(("pick", i));
            shot(a, &format!("switch{i}"));
            a.dismiss();
            if i == 1 {
                a.popup = Some(Popup::UnitMenu(i));
                shot(a, "menu1");
                a.dismiss();
            }
            a.scope = Some(i);
            a.page = DETAIL;
            a.ui.tab = 0;
            let mut cases = if i == 2 {
                vec![("release", i, "unbind".to_owned())]
            } else {
                vec![
                    ("restart", i, "restart".to_owned()),
                    ("stop", i, "quit".to_owned()),
                ]
            };
            cases.extend(
                (3..7).map(|target| ("choose", i * 100000 + target, format!("confirm{target}"))),
            );
            for (key, n, label) in cases {
                a.act((key, n));
                let f = a.form.as_ref().unwrap();
                assert!(f.unit_confirmation.as_ref().unwrap().unit);
                assert_eq!(f.key.1, n);
                shot(a, &format!("unit{i}_{label}"));
                assert!(a
                    .canvas
                    .hits
                    .iter()
                    .any(|(_, action)| *action == ("submit", 0)));
                a.act(("back", 0));
                assert!(a.form.is_none() && a.idle());
            }
            for (key, label) in [
                ("unitSheet", "edit"),
                ("editClient", "client"),
                ("editFolder", "folder"),
                ("showRate", "rate"),
            ] {
                press(a, (key, i));
                shot(a, &format!("unit{i}_{label}"));
                a.dismiss();
            }
            if i == 0 {
                press(a, ("unitSheet", i));
                press(a, ("unitOption", 0));
                let edited = a.inspector.unit.pin;
                a.act(("unitTools", 0));
                assert!(a.popup == Some(Popup::Inspector) && a.inspector.unit.pin == edited);
                press(a, ("unitOption", 0));
                press(a, ("unitTools", 0));
                assert!(a.popup == Some(Popup::Options(i)));
                shot(a, "unit-maintenance");
                a.dismiss();
            }
            if i == 2 {
                press(a, ("unitMenu", i));
                press(a, ("archiveUnit", i));
                shot(a, "unit2_archive");
                a.dismiss();
            }
            for kind in ["cli", if i == 2 { "start" } else { "focus" }] {
                let saved = std::mem::take(&mut a.ui.completed);
                a.unit_feedback(i, kind);
                assert!(a.popup == Some(Popup::Inspector));
                shot(a, &format!("unit{i}_{kind}"));
                a.dismiss();
                a.ui.completed = saved;
            }
            a.act(("profileSheet", a.data.account(i).unwrap()));
            shot(a, &format!("unit{i}_profile"));
            a.dismiss();
            a.ui.tab = 0;
            a.act(("openRule", i + 1));
            if i == 0 {
                a.act(("draftMode", 4));
            }
            shot(a, &format!("unit{i}_auto"));
            let previous = a.data.units[i].custom.clone();
            for mode in 0..5 {
                a.click_visible(("draftMode", mode));
                shot(a, &format!("unit{i}_rule{mode}"));
                if mode >= 3 {
                    assert!(!a.canvas.hits.iter().any(|(_, k)| *k == ("saveRule", 0)));
                    a.click_visible(("ruleConsent", 0));
                    shot(a, &format!("unit{i}_rule{mode}yes"));
                    assert!(a.canvas.hits.iter().any(|(_, k)| *k == ("saveRule", 0)));
                }
            }
            a.dismiss();
            assert!(a.data.units[i].custom == previous && a.ui.rule_edit.is_none());
            a.ui.tab = 0;
            if i != 0 {
                for (tab, suffix) in [(0, ""), (1, "_recent"), (2, "_recovery"), (3, "_proxy")] {
                    a.ui.tab = tab;
                    shot(a, &format!("unit{i}{suffix}"));
                }
                a.ui.tab = 0;
                a.popup = Some(Popup::UnitMenu(i));
                shot(a, &format!("unit{i}_menu"));
                a.dismiss();
            }
            a.ui.tab = 1;
            if i == 0 {
                press(a, ("sessionTools", 0));
                shot(a, "local-tools");
                press(a, ("sessionTools", 0));
            }
            a.act(("sessionTab", 3));
            shot(a, &format!("unit{i}_completed"));
            a.act(("sessionTab", 0));
            for j in 0..a.ui.recent.len() {
                if a.ui.recent[j].owner(&a.data) != Some(i) {
                    continue;
                }
                a.act(("dialogue", j));
                wait_for_dialogue(a);
                shot(a, &format!("unit{i}_record{j}"));
                a.dismiss();
            }
            a.ui.tab = 0;
            a.complete_fixture_refresh(i, false);
            shot(a, &format!("unit{i}_refresh"));
            a.dismiss();
            a.draw_theme(false).unwrap();
            a.click_visible(("usageDetail", i));
            assert!(a.popup == Some(Popup::AccountUsage(i, i)));
            shot(a, &format!("unit{i}_usage"));
            a.dismiss();
            a.act(("pick", i));
            shot(a, &format!("unit{i}_switch"));
            a.click_visible(("pickDetails", 0));
            assert!(a.popup == Some(Popup::Pick(i)) && a.ui.picker.details);
            shot(a, &format!("unit{i}_switch_expanded"));
            a.click_visible(("pickSort", 0));
            shot(a, &format!("unit{i}_switch_sort"));
            a.click_visible(("pickOrder", 1));
            assert_eq!(a.ui.picker.order, 1);
            a.draw_theme(false).unwrap();
            a.dismiss();
            a.act(("pick", i));
            for j in 3..7 {
                a.picked = Some(j);
                shot(a, &format!("unit{i}_switch{j}"));
            }
            a.dismiss();
            a.picked = None;
            a.ui.tab = 3;
            let selected = a.data.units[i].proxy;
            let next = a.data.units[i].launch_proxy();
            for (j, ms) in [Some(19), Some(48), Some(86), None].into_iter().enumerate() {
                let id = j.checked_sub(1).map(|n| a.data.proxies[n].id);
                a.draw_theme(false).unwrap();
                a.fixture_outlet(ms);
                a.click_visible(("unitProbe", j));
                assert!(a.popup == Some(Popup::Outlet(id)) && a.proxy_ui.busy());
                assert_eq!(a.proxy_ui.reading(id, false), "正在检测…");
                if j == 3 {
                    shot(a, &format!("unit{i}_test{j}"));
                }
                assert!(a.poll_proxy() && !a.proxy_ui.busy());
                if let Some(ms) = ms {
                    assert_eq!(a.proxy_ui.reading(id, false), format!("{ms} ms"));
                    shot(a, &format!("unit{i}_test{j}"));
                } else {
                    assert!(a.proxy_ui.failure(id).unwrap().contains("超时"));
                    if i == 0 {
                        shot(a, "network-error");
                    }
                    a.draw_theme(false).unwrap();
                    a.fixture_outlet(Some(74));
                    a.click_visible(("retryProbe", 0));
                    a.dismiss();
                    assert!(a.poll_proxy() && a.popup.is_none());
                    assert_eq!(a.proxy_ui.reading(id, false), "74 ms");
                    a.notice.clear();
                    continue;
                }
                a.click_visible(("back", 0));
            }
            assert_eq!(a.data.units[i].proxy, selected);
            assert_eq!(a.data.units[i].launch_proxy(), next);
            if i == 0 {
                a.data.units[i].proxy = Some(uuid::Uuid::new_v4());
                a.fixture_outlet(Some(42));
                a.act(("currentProbe", i));
                assert!(a.popup.is_none() && !a.proxy_ui.busy());
                a.data.units[i].proxy = selected;
                a.notice.clear();
                a.act(("currentProbe", i));
                assert!(a.popup == Some(Popup::Outlet(selected)) && a.poll_proxy());
                a.dismiss();
            }
            shot(a, &format!("unit{i}_proxy"));
            a.act(("proxy", i));
            shot(a, &format!("unit{i}_pick"));
            for j in 0usize..4 {
                a.draw_theme(false).unwrap();
                a.click_visible(
                    j.checked_sub(1)
                        .map_or(("proxyDefault", 0), |n| ("proxyPick", n)),
                );
                assert_eq!(a.picked, j.checked_sub(1));
                shot(a, &format!("unit{i}_pick{j}"));
            }
            a.dismiss();
            a.picked = None;
            a.ui.tab = 0;
        }
        let tap = |a: &mut App, key| {
            a.draw_theme(false).unwrap();
            a.click_visible(key);
        };
        a.scope = None;
        let previous_rule = a.data.units[0].custom.clone();
        a.data.units[0].custom = Some(crate::model::Rule {
            quota_alert: true,
            auto_resume: true,
            multi: true,
            ..a.data.global.clone()
        });
        let live = a.sample_batch(0);
        for detail in [false, true] {
            a.scope = detail.then_some(0);
            a.page = if detail { DETAIL } else { 2 };
            a.ui.tab = 2;
            if detail {
                shot(a, "unit0_recovery");
                a.ui.collapsed = true;
                shot(a, "rail_unit0_recovery");
                a.ui.collapsed = false;
            } else {
                shot(a, "recover");
            }
            let prefix = if detail { "unit0_" } else { "" };
            tap(a, ("liveLog", 0));
            shot(a, &format!("{prefix}log"));
            tap(a, ("pendingFilter", 0));
            tap(a, ("liveCheck", 5));
            shot(a, &format!("{prefix}check"));
            a.dismiss();
            if detail {
                tap(a, ("liveLog", 0));
                tap(a, ("liveExport", 0));
                shot(a, "unit0_diagnosis");
                a.dismiss();
            }
            tap(a, ("livePause", 0));
            shot(a, &format!("{prefix}pause"));
            assert!(!live.lock().unwrap().paused);
            tap(a, ("noticeOK", 0));
            assert!(live.lock().unwrap().paused);
            shot(a, &format!("{prefix}paused"));
            tap(a, ("livePause", 0));
            assert!(!live.lock().unwrap().paused);
            tap(a, ("liveStop", 0));
            shot(a, if detail { "unit0_stop" } else { "stopbatch" });
            if !detail {
                a.dismiss();
                assert!(!live.lock().unwrap().cancel);
            } else {
                tap(a, ("noticeOK", 0));
                assert!(live.lock().unwrap().cancel);
            }
        }
        let id = a.data.units[0].profile.id.clone();
        a.operations.remove(&id);
        live.lock().unwrap().active = false;
        a.ui.ended.insert(id.clone(), live);
        shot(a, "unit0_ended");
        tap(a, ("liveLog", 0));
        a.dismiss();
        a.ui.ended.remove(&id);
        a.data.units[0].custom = previous_rule;
        a.ui.tab = 0;
        a.scope = None;
        a.page = TASKS;
        tap(a, ("exportLog", 0));
        shot(a, "diagnosis");
        a.dismiss();
        a.page = SETTINGS;
        a.ui.settings_tab = 0;
        tap(a, ("monitorInfo", 0));
        shot(a, "permission");
        a.dismiss();
        a.ui.settings_tab = 1;
        tap(a, ("rateMenu", 0));
        shot(a, "rate-menu");
        tap(a, ("interval", 0));
        assert_eq!(a.form.as_ref().unwrap().key.0, "interval");
        shot(a, "rate-input");
        a.act(("back", 0));
        a.ui.settings_tab = 3;
        tap(a, ("aboutCheck", 0));
        for _ in 0..150 {
            a.poll_version();
            if a.popup.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(a.popup == Some(Popup::Inspector));
        shot(a, "update");
        a.dismiss();
        a.ui.settings_tab = 0;
        a.page = 6;
        a.proxy_ui.tab = 2;
        tap(a, ("importNodes", 0));
        shot(a, "importnode");
        a.dismiss();
        a.scope = None;
        a.page = 6;
        a.proxy_ui.tab = 0;
        a.draw_theme(false).unwrap();
        a.fixture_outlet(Some(48));
        a.click_visible(("proxyTest", 0));
        assert!(a.popup == Some(Popup::Outlet(Some(a.data.proxies[0].id))) && a.poll_proxy());
        shot(a, "testnode");
        a.click_visible(("back", 0));
        a.proxy_ui.tab = 2;
        a.page = 0;
        for step in 0..6 {
            a.ui.tour = Some(step);
            shot(a, &format!("tour{}", step + 1));
        }
        a.ui.collapsed = true;
        shot(a, "tourRail");
        a.ui.collapsed = false;
        a.ui.tour = None;
        let recent = std::mem::take(&mut a.ui.recent);
        a.go(1);
        a.fixture_refresh_batch();
        shot(a, "refresh");
        tap(a, ("noticeOK", 0));
        assert_eq!((a.page, a.ui.task_filter), (TASKS, 2));
        tap(a, ("finishedRecord", 0));
        shot(a, "failed");
        a.dismiss();
        a.act(("clearTaskFilters", 0));
        a.ui.expanded_test = None;
        a.ui.records.push(Record {
            stamp: now() + 1,
            title: "提前唤醒".into(),
            who: "jo.studio@example.com".into(),
            state: "已完成",
            message: "已收到你的消息。需要我帮你处理什么任务？".into(),
        });
        tap(a, ("record", a.ui.records.len() - 1));
        shot(a, "reply");
        a.dismiss();
        tap(a, ("taskMenu", 0));
        tap(a, ("clearArchive", 0));
        shot(a, "clear");
        a.dismiss();
        for test in [false, true] {
            a.fixture_waiting(4, test);
            tap(a, (if test { "queuedTest" } else { "queuedWake" }, 4));
            shot(a, if test { "stopjob" } else { "queue" });
            tap(a, ("noticeOK", 0));
            assert!(a.idle() && a.test_batches.is_empty() && a.popup == Some(Popup::Inspector));
            if test {
                shot(a, "cancelled");
            }
            a.dismiss();
        }
        a.ui.recent = recent;
        a.ui.completed.clear();
        a.ui.task_kind = 0;
        a.ui.task_filter = 0;
    }
    let _ = SelectObject(dc, previous);
    let _ = DeleteObject(bitmap);
    let _ = DeleteDC(dc);
}

#[test]
#[ignore = "writes native BGRA to CODEXDOCK_TEST_IMAGES"]
fn review_workbench() {
    let out = PathBuf::from(std::env::var_os("CODEXDOCK_TEST_IMAGES").unwrap());
    let tmp = Sandbox::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = create_window().unwrap();
        // Single-line EDIT skips painting on a hidden parent. Only the headless
        // harness supplies this flag after checking the private desktop name.
        if std::env::var_os("CODEXDOCK_HEADLESS").is_some() {
            assert!(FindWindowW(w!("Shell_TrayWnd"), None).is_err());
            SetWindowPos(
                hwnd,
                None,
                -16000,
                -16000,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW,
            )
            .unwrap();
        }
        let mut a = App::open(
            hwnd,
            paint::Canvas::create(hwnd, 1280, 800).unwrap(),
            tmp.0.clone(),
        )
        .unwrap();
        scene(&mut a);
        index_messages(&a);
        let mut db = Store::open(&tmp.0).unwrap();
        db.save(&a.data).unwrap();
        let mut batch = db
            .start_test(
                &a.data,
                &[0, 1, 2],
                "自定义测智",
                "用 SVG 绘制海边的灯塔。".into(),
                &TestSettings::new("test", "medium").unwrap(),
            )
            .unwrap();
        for (row, msg) in batch.rows.iter_mut().zip([
            lighthouse(0),
            lighthouse(1),
            "海上的第一束光来自山崖上的灯塔。".into(),
        ]) {
            row.outcome = Some(Ok(msg.replace("><", ">\n<")));
            db.record_test(batch.id, row).unwrap();
        }
        a.ui.tests = db.test_history().unwrap();
        a.ui.records = Workbench::tutorial(4, false)
            .records
            .into_iter()
            .skip(1)
            .collect();
        render(&mut a, &out, 1280, 800, 96, "");
        if std::env::var_os("CODEXDOCK_TEST_SCALES").is_some() {
            for (w, h, dpi, key) in [
                (1600, 1000, 120, "-125"),
                (1920, 1200, 144, "-150"),
                (940, 615, 96, "-small"),
                (1920, 1080, 96, "-wide"),
            ] {
                render(&mut a, &out, w, h, dpi, key);
            }
        }
        a.fixture_clear();
        a.go(0);
        let before = a.data.units.len();
        a.act(("createUnit", 0));
        a.inspector.unit.name = "离线草稿".into();
        a.inspector.unit.path = "relative".into();
        a.act(("applyUnit", 0));
        assert!(a.popup == Some(Popup::Inspector) && a.data.units.len() == before);
        a.inspector.unit.path.clear();
        a.act(("unitRoute", 0));
        a.act(("unitChoose", 1));
        a.act(("commitChoice", 0));
        a.act(("applyUnit", 0));
        assert_eq!(a.data.units.len(), before + 1);
        assert_eq!(
            db.read().unwrap().units[before].proxy,
            Some(a.data.proxies[0].id)
        );
        a.act(("unitSheet", before));
        a.act(("unitMode", 0));
        a.act(("unitOption", 0));
        a.act(("applyUnit", 0));
        assert!(a.ui.pins.contains(&a.data.units[before].profile.id));
        assert!(
            db.read().unwrap().units[before].profile.launch_mode
                == crate::upstream::InstanceLaunchMode::Cli
        );
        a.act(("archiveUnit", before));
        a.act(("noticeOK", 0));
        assert_eq!(db.read().unwrap().units.len(), before);
        if std::env::var_os("CODEXDOCK_HEADLESS").is_some() {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                GetKeyboardState, SetKeyboardState, VK_CONTROL,
            };
            assert!(FindWindowW(w!("Shell_TrayWnd"), None).is_err());
            a.go(1);
            assert!(a.form.is_none() && a.popup.is_none());
            APP.with(|cell| *cell.borrow_mut() = Some(a));
            // Only set the test thread's keyboard state. No global keyboard events.
            let mut old = [0u8; 256];
            GetKeyboardState(&mut old).unwrap();
            let mut keys = [0u8; 256];
            keys[VK_CONTROL.0 as usize] = 0x80;
            SetKeyboardState(&keys).unwrap();
            let key = |vk, flag| {
                SendMessageW(hwnd, WM_KEYDOWN, WPARAM(vk), LPARAM(flag));
                APP.with(|cell| cell.borrow().as_ref().unwrap().filter.low_quality)
            };
            let states = [key(0x31, 1), key(0x31, 1 << 30), key(0x32, 1), key(0x32, 1)];
            SetKeyboardState(&old).unwrap();
            APP.with(|cell| cell.borrow_mut().take());
            assert_eq!(states, [Some(true), Some(true), Some(false), None]);
        } else {
            drop(a);
        }
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
    }
}

// Screen evidence is restricted to a visible window in this test process.
// Never record the desktop, other taskbar buttons or the notification area.
pub(crate) unsafe fn capture(hwnd: HWND, label: &str) {
    capture_owned(hwnd, label, std::process::id());
}

unsafe fn capture_owned(hwnd: HWND, label: &str, owner: u32) {
    use std::thread::sleep;
    use std::time::Duration;
    let Some(dir) = std::env::var_os("CODEXDOCK_TEST_IMAGES") else {
        return;
    };
    sleep(Duration::from_millis(360));
    windows::Win32::Graphics::Dwm::DwmFlush().unwrap();
    assert!(IsWindowVisible(hwnd).as_bool());
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    assert_eq!(pid, owner);
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).unwrap();
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    let desktop = label == "window-svg";
    let main = label.starts_with("window-") && !desktop;
    let pad = if main && IsZoomed(hwnd).as_bool() {
        (GetDpiForWindow(hwnd) as i32 / 96) * 9
    } else if main {
        5
    } else if label.starts_with("strip") {
        0
    } else {
        12
    };
    let (w, h) = (w - pad * 2, h - pad * 2);
    assert!(w > 0 && h > 0);
    eprintln!("Capturing {label}");
    if !main {
        for y in (0..h).step_by(18) {
            for x in (0..w).step_by(18) {
                assert_eq!(
                    GetAncestor(
                        WindowFromPoint(POINT {
                            x: r.left + x + pad,
                            y: r.top + y + pad
                        }),
                        GA_ROOT
                    ),
                    hwnd,
                    "test area occluded at {x},{y}"
                );
            }
        }
    }
    let screen = if main { GetWindowDC(hwnd) } else { GetDC(None) };
    let dc = CreateCompatibleDC(screen);
    let mut data = std::ptr::null_mut();
    let bitmap = CreateDIBSection(
        dc,
        &BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        },
        DIB_RGB_COLORS,
        &mut data,
        None,
        0,
    )
    .unwrap();
    let previous = SelectObject(dc, bitmap);
    BitBlt(
        dc,
        0,
        0,
        w,
        h,
        screen,
        if main { pad } else { r.left + pad },
        if main { pad } else { r.top + pad },
        if main { SRCCOPY } else { SRCCOPY | CAPTUREBLT },
    )
    .unwrap();
    let _ = GdiFlush();
    let pixels = std::slice::from_raw_parts(data.cast::<u8>(), (w * h * 4) as usize);
    if desktop {
        for color in [[207, 233, 255], [244, 241, 218]] {
            let n = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[..3] == color)
                .count();
            eprintln!("Rendered sky {color:?}: {n} pixels");
            assert!(n > 2000, "missing rendered SVG panel");
        }
    } else if label == "window-tray" {
        let colors = pixels.as_chunks::<4>().0;
        let bright = colors.iter().filter(|p| p[1] > 175).count();
        assert!(
            bright > 100 && bright + 100 < colors.len(),
            "menu pixels missing"
        );
    } else if main {
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0].abs_diff(p[2]) > 80)
                .count()
                > 500,
            "the native window has not presented"
        );
    } else if !label.starts_with("strip") {
        let covered = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| {
                matches!(
                    &p[..3],
                    [253, 249, 247] | [48, 41, 36] | [58, 50, 44] | [59, 43, 32]
                )
            })
            .count();
        assert!(
            covered > pixels.len() / 8,
            "unexpected popup surface {label}, not capturing"
        );
    }
    std::fs::write(
        PathBuf::from(dir).join(format!("screen-{label}-{w}x{h}.bgra")),
        pixels,
    )
    .unwrap();
    let _ = SelectObject(dc, previous);
    let _ = DeleteObject(bitmap);
    let _ = DeleteDC(dc);
    let _ = ReleaseDC(if main { hwnd } else { HWND::default() }, screen);
}

#[test]
#[ignore = "starts the opt-in UI preview EXE using a temporary LOCALAPPDATA"]
fn review_isolated_executable() {
    use std::time::{Duration, Instant};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    let tmp = Sandbox::new();
    let exe =
        std::env::var("CODEXDOCK_REVIEW_EXE").unwrap_or_else(|_| "CodexDock-UI-Review.exe".into());
    assert!(
        exe.starts_with("CodexDock-UI-Review")
            && exe.ends_with(".exe")
            && !exe.contains(['/', '\\', ':'])
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/preview")
        .join(exe);
    let launch = || {
        std::process::Command::new(&path)
            .env("LOCALAPPDATA", &tmp.0)
            .spawn()
            .unwrap()
    };
    let sleep = || std::thread::sleep(Duration::from_millis(100));
    unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = w!("CodexDock.Native.UIReview");
        assert!(
            FindWindowW(class, None).is_err(),
            "another review is already open"
        );
        let mut child = launch();
        let start = Instant::now();
        let hwnd = loop {
            if let Ok(h) = FindWindowW(class, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                assert_eq!(pid, child.id());
                if IsWindowVisible(h).as_bool() {
                    break h;
                }
            }
            assert!(
                child.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(20)
            );
            sleep();
        };
        let review = tmp.0.join("CodexDock-UI-Review");
        let checks = std::panic::catch_unwind(|| {
            assert!(review.join("codexdock.sqlite3").is_file());
            assert!(!tmp.0.join("CodexDock").exists());
            let (width, height) = size(hwnd).unwrap();
            let dpi = GetDpiForWindow(hwnd);
            eprintln!("UI preview {width} x {height} @ {dpi} DPI · isolated database");
            capture_owned(hwnd, "window-preview-tour", child.id());
            // Skip is part of the first-run overlay. No account or instance controls.
            if width * 96 == 1280 * dpi && height * 96 == 800 * dpi {
                let lp = LPARAM(((894 * dpi / 96) | ((518 * dpi / 96) << 16)) as isize);
                for msg in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                    SendMessageW(hwnd, msg, WPARAM(0), lp);
                }
                sleep();
                assert!(review.join("tour-complete").is_file());
                capture_owned(hwnd, "window-preview-start", child.id());
            }
            if std::env::var_os("CODEXDOCK_HEADLESS").is_some() {
                // No Explorer on this desktop. WM_CLOSE would intentionally exit
                // to avoid leaving the app inaccessible without a tray icon.
                assert!(FindWindowW(w!("Shell_TrayWnd"), None).is_err());
                let _ = ShowWindow(hwnd, SW_HIDE);
                eprintln!("UI preview hidden without an Explorer tray");
            } else {
                SendMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            assert!(IsWindow(hwnd).as_bool() && !IsWindowVisible(hwnd).as_bool());
            let mut second = launch();
            while second.try_wait().unwrap().is_none() {
                assert!(start.elapsed() < Duration::from_secs(30));
                sleep();
            }
            assert!(second.wait().unwrap().success());
            assert!(IsWindowVisible(hwnd).as_bool());
            eprintln!("Second launch reopened the same preview window");
        });
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == child.id() {
            SendMessageW(hwnd, WM_COMMAND, WPARAM(tray::EXIT), LPARAM(0));
        }
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(40));
            sleep();
        }
        assert!(child.wait().unwrap().success());
        assert!(!tmp.0.join("CodexDock").exists());
        assert!(Store::open(&review)
            .unwrap()
            .read()
            .unwrap()
            .accounts
            .is_empty());
        SetThreadDpiAwarenessContext(old);
        checks.unwrap();
    }
}

#[test]
#[ignore = "opens native fixture dialogs, captures their child controls and cancels each one"]
fn review_desktop_dialogs() {
    let tmp = Sandbox::new();
    unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = create_window().unwrap();
        let (w, h) = size(hwnd).unwrap();
        let mut a = App::open(
            hwnd,
            paint::Canvas::create(hwnd, w, h).unwrap(),
            tmp.0.clone(),
        )
        .unwrap();
        a.ui.tour = None;
        scene(&mut a);
        // Keep the owner out of APP so input cannot submit a form or start background tasks.
        SetWindowTextW(hwnd, w!("CodexDock · Native Dialog Review")).unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let mut show = |page, scope, action, name: &str| {
            a.page = page;
            a.scope = scope;
            a.ui.tab = 0;
            a.ui.settings_tab = if name == "threshold" { 1 } else { 0 };
            a.act(action);
            assert!(
                a.form.is_some() || a.popup.is_some(),
                "{name} expected a confirmation or editor"
            );
            a.draw().unwrap();
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            a.draw().unwrap();
            capture(hwnd, &format!("window-{name}"));
            a.act(("back", 0));
            assert!(a.form.is_none() && a.idle());
        };
        for (page, key, i, name) in [
            (0, "unitSheet", 0, "edit"),
            (0, "choose", 3, "swconfirm"),
            (0, "restart", 0, "restart"),
            (0, "stop", 0, "shutdown"),
            (0, "release", 2, "unbind"),
            (0, "removeUnit", 2, "archive"),
            (1, "addSheet", 0, "add"),
            (1, "importSheet", 0, "import"),
            (1, "exportSheet", 0, "export"),
            (1, "profileSheet", 0, "accountdetail"),
            (SETTINGS, "changeRule", 0, "threshold"),
            (SETTINGS, "interval", 0, "update"),
        ] {
            show(page, None, (key, i), name);
        }
        for i in 0..8 {
            show(1, None, ("profileSheet", i), &format!("acct{i}_profile"));
        }
        for i in 0..3 {
            let unit = format!("unit{i}");
            show(DETAIL, Some(i), ("unitSheet", i), &format!("{unit}_edit"));
            show(
                DETAIL,
                Some(i),
                ("profileSheet", i),
                &format!("{unit}_profile"),
            );
            show(DETAIL, Some(i), ("showRate", i), &format!("{unit}_rate"));
            if i < 2 {
                show(DETAIL, Some(i), ("restart", i), &format!("{unit}_restart"));
                show(DETAIL, Some(i), ("stop", i), &format!("{unit}_quit"));
            } else {
                show(DETAIL, Some(i), ("release", i), &format!("{unit}_unbind"));
                show(
                    DETAIL,
                    Some(i),
                    ("removeUnit", i),
                    &format!("{unit}_archive"),
                );
            }
            for n in 3..7 {
                show(
                    DETAIL,
                    Some(i),
                    ("choose", i * 100000 + n),
                    &format!("{unit}_confirm{n}"),
                );
            }
        }
        drop(a);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
        SetThreadDpiAwarenessContext(old);
    }
}

#[test]
#[ignore = "opens an interactive, isolated Win32 workbench for local inspection"]
fn review_desktop_window() {
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    let tmp = Sandbox::new();
    unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = create_window().unwrap();
        let (w, h) = size(hwnd).unwrap();
        let mut a = App::open(
            hwnd,
            paint::Canvas::create(hwnd, w, h).unwrap(),
            tmp.0.clone(),
        )
        .unwrap();
        // Use the same sandbox-only, noninteractive data as the first-run tour.
        a.data.updates.automatic = false;
        a.act(("tour", 0));
        SetWindowTextW(hwnd, w!("CodexDock · Native UI Review")).unwrap();
        // Release the application before thread-local teardown even if
        // Windows refuses a screen capture because the area is occluded.
        struct WindowGuard;
        impl Drop for WindowGuard {
            fn drop(&mut self) {
                APP.with(|cell| cell.borrow_mut().take());
            }
        }
        let _guard = WindowGuard;
        APP.with(|cell| *cell.borrow_mut() = Some(a));
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = UpdateWindow(hwnd);
        let pump = || {
            let mut msg = MSG::default();
            for _ in 0..14 {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            let _ = UpdateWindow(hwnd);
        };
        let press = |key| {
            let _ = InvalidateRect(hwnd, None, false);
            let _ = UpdateWindow(hwnd);
            let lp = APP.with(|cell| {
                let a = cell.borrow();
                let c = &a.as_ref().unwrap().canvas;
                let r = c
                    .hits
                    .iter()
                    .rev()
                    .find(|(_, k)| *k == key)
                    .unwrap_or_else(|| panic!("missing {key:?}"))
                    .0;
                assert_eq!(c.which(r.0 + r.2 / 2., r.1 + r.3 / 2.), Some(key));
                let x = ((c.left + r.0 + r.2 / 2.) * c.scale) as isize;
                let y = ((r.1 + r.3 / 2.) * c.scale) as isize;
                LPARAM(x + (y << 16))
            });
            for msg in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                SendMessageW(hwnd, msg, WPARAM(0), lp);
            }
            pump();
        };
        pump();
        eprintln!(
            "Native window {:?} at {} DPI",
            size(hwnd).unwrap(),
            GetDpiForWindow(hwnd)
        );
        for step in 0..6 {
            assert_eq!(
                APP.with(|a| a.borrow().as_ref().unwrap().ui.tour),
                Some(step)
            );
            if step == 2 {
                press(("tour", 1));
                press(("tour", 2));
                capture(hwnd, "window-tour3");
            }
            if step == 5 {
                press(("rail", 0));
                capture(hwnd, "window-rail");
            }
            press(("tour", step + 1));
        }
        APP.with(|cell| {
            let mut state = cell.borrow_mut();
            let a = state.as_mut().unwrap();
            assert!(a.ui.tour.is_none() && a.data.accounts.is_empty() && a.tray.ensure_manager());
            scene(a);
        });
        let _ = InvalidateRect(hwnd, None, false);
        pump();
        capture(hwnd, "window-home");
        press(("options", 2));
        capture(hwnd, "window-menu2");
        press(("unitSheet", 2));
        capture(hwnd, "window-detail2Edit");
        press(("back", 0));
        press(("maximize", 0));
        assert!(IsZoomed(hwnd).as_bool());
        capture(hwnd, "window-max");
        press(("maximize", 0));
        assert!(!IsZoomed(hwnd).as_bool());
        press(("detail", 0));
        press(("detailTab", 3));
        capture(hwnd, "window-unit0_proxy");
        APP.with(|cell| cell.borrow_mut().as_mut().unwrap().fixture_outlet(Some(48)));
        press(("unitProbe", 1));
        APP.with(|cell| {
            let mut a = cell.borrow_mut();
            let a = a.as_mut().unwrap();
            a.poll_proxy();
            assert!(a.popup == Some(Popup::Outlet(Some(a.data.proxies[0].id))));
        });
        let _ = InvalidateRect(hwnd, None, false);
        pump();
        capture(hwnd, "window-unit0_test1");
        press(("back", 0));
        press(("nav", 1));
        press(("layout", 0));
        capture(hwnd, "window-cards");
        press(("layout", 1));
        capture(hwnd, "window-accounts");
        press(("libraryField", 0));
        capture(hwnd, "window-filters");
        press(("back", 0));
        press(("quality", 1));
        press(("quality", 1));
        assert!(APP.with(|c| c.borrow().as_ref().unwrap().filter.low_quality.is_none()));
        press(("more", 0));
        capture(hwnd, "window-acct0_more");
        press(("profileSheet", 0));
        capture(hwnd, "window-inspectProfile");
        press(("privateFields", 0));
        capture(hwnd, "window-inspectPrivate");
        press(("back", 0));
        press(("back", 0));
        press(("more", 0));
        press(("authSheet", 0));
        capture(hwnd, "window-inspectAuth");
        press(("reviewIdentity", 0));
        capture(hwnd, "window-inspectIdentity");
        press(("back", 0));
        press(("back", 0));
        press(("importSheet", 0));
        capture(hwnd, "window-inspectImport");
        press(("back", 0));
        press(("exportSheet", 0));
        press(("reviewExport", 0));
        capture(hwnd, "window-exportcheck");
        press(("back", 0));
        press(("back", 0));
        press(("searchAccounts", 0));
        capture(hwnd, "window-search");
        press(("back", 0));
        let show_page = |page| {
            APP.with(|cell| cell.borrow_mut().as_mut().unwrap().page = page);
            let _ = InvalidateRect(hwnd, None, false);
            pump();
        };
        APP.with(|cell| {
            let mut a = cell.borrow_mut();
            let a = a.as_mut().unwrap();
            a.ui.recent.clear();
            scene(a);
            index_messages(a);
        });
        show_page(2);
        press(("openRule", 0));
        press(("draftMode", 4));
        capture(hwnd, "window-rules");
        press(("draftLimit", 0));
        capture(hwnd, "window-rule-limits");
        press(("back", 0));
        press(("ruleConsent", 0));
        press(("back", 0));
        APP.with(|c| {
            let state = c.borrow();
            let a = state.as_ref().unwrap();
            assert!(a.popup.is_none() && !a.data.global.auto_resume && a.scope.is_none());
        });
        show_page(SESSIONS);
        press(("dialogue", 3));
        APP.with(|cell| wait_for_dialogue(cell.borrow_mut().as_mut().unwrap()));
        let _ = InvalidateRect(hwnd, None, false);
        pump();
        capture(hwnd, "window-dialogue");
        press(("back", 0));
        press(("markSession", 1));
        press(("confirmSessions", 0));
        capture(hwnd, "window-manual");
        press(("back", 0));
        APP.with(|cell| {
            let mut state = cell.borrow_mut();
            let a = state.as_mut().unwrap();
            let mut db = Store::open(&tmp.0).unwrap();
            db.save(&a.data).unwrap();
            let mut batch = db
                .start_test(
                    &a.data,
                    &[0, 1],
                    "自定义测智",
                    "用 SVG 绘制海边的灯塔。".into(),
                    &TestSettings::new("test", "medium").unwrap(),
                )
                .unwrap();
            for (i, row) in batch.rows.iter_mut().enumerate() {
                let body = lighthouse(i);
                row.outcome = Some(Ok(body.replace("><", ">\n<")));
                db.record_test(batch.id, row).unwrap();
            }
            a.ui.tests = db.test_history().unwrap();
        });
        show_page(TASKS);
        press(("taskMenu", 0));
        capture(hwnd, "window-moretask");
        press(("back", 0));
        press(("newTask", 0));
        press(("taskAccount", 0));
        press(("taskAccount", 1));
        press(("taskAccount", 2));
        capture(hwnd, "window-compose");
        press(("editTask", 0));
        press(("testEffort", 1));
        press(("submit", 0));
        APP.with(|cell| {
            let state = cell.borrow();
            let a = state.as_ref().unwrap();
            assert!(
                a.form.is_none() && a.ui.composer.as_ref().unwrap().settings.effort == "medium"
            );
        });
        press(("reviewTask", 0));
        capture(hwnd, "window-confirmtest");
        press(("reviseTask", 0));
        press(("composeMode", 2));
        capture(hwnd, "window-wake");
        press(("back", 0));
        assert!(APP.with(|cell| cell.borrow().as_ref().unwrap().idle()));
        press(("batchRecord", 0));
        for _ in 0..80 {
            pump();
            if APP.with(|c| c.borrow().as_ref().unwrap().previews.pair_presented()) {
                break;
            }
        }
        pump();
        pump();
        APP.with(|cell| {
            let state = cell.borrow();
            let a = state.as_ref().unwrap();
            assert!(a.previews.comparison == Some(0) && a.previews.pair_presented());
        });
        let panels_only = std::env::var_os("CODEXDOCK_REVIEW_PANELS_ONLY").is_some();
        if !panels_only {
            // Only raise the test's own window. Do not activate other apps or
            // take a screenshot until capture() has verified the visible area.
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
            .unwrap();
            pump();
            capture(hwnd, "window-svg");
            SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
            .unwrap();
        }
        press(("readResult", 1));
        capture(hwnd, "window-source0");
        press(("back", 0));
        press(("readResult", 2));
        capture(hwnd, "window-source");
        press(("back", 0));
        press(("back", 0));
        show_page(0);
        press(("detail", 0));
        for (key, name) in [
            ("unitSheet", "Edit"),
            ("editClient", "Client"),
            ("editFolder", "Folder"),
            ("showRate", "Rate"),
            ("pick", "Switch"),
            ("usageDetail", "Usage"),
        ] {
            press((key, 0));
            capture(hwnd, &format!("window-detail{name}"));
            press(("back", 0));
        }
        press(("nav", 0));
        press(("createUnit", 0));
        capture(hwnd, "window-create");
        press(("unitAccount", 0));
        capture(hwnd, "window-newaccount");
        press(("back", 0));
        press(("unitRoute", 0));
        capture(hwnd, "window-newproxy");
        press(("back", 0));
        press(("back", 0));
        SendMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        assert!(!IsWindowVisible(hwnd).as_bool());
        SendMessageW(
            hwnd,
            tray::TRAY_EVENT,
            WPARAM(tray::MANAGER_ID as _),
            LPARAM(WM_LBUTTONUP as _),
        );
        assert!(IsWindowVisible(hwnd).as_bool());
        unsafe extern "system" fn snapshot_menu(owner: HWND, _: u32, id: usize, _: u32) {
            let _ = KillTimer(owner, id);
            let _ = std::panic::catch_unwind(|| {
                let mut menu = HWND::default();
                while let Ok(next) = FindWindowExW(None, menu, w!("#32768"), None) {
                    menu = next;
                    let mut pid = 0;
                    GetWindowThreadProcessId(menu, Some(&mut pid));
                    if pid == std::process::id() && IsWindowVisible(menu).as_bool() {
                        capture(menu, "window-tray");
                        break;
                    }
                }
            });
            let _ = EndMenu();
        }
        if !panels_only {
            assert_ne!(SetTimer(hwnd, 9, 550, Some(snapshot_menu)), 0);
            SendMessageW(
                hwnd,
                tray::TRAY_EVENT,
                WPARAM(tray::MANAGER_ID as _),
                LPARAM(WM_RBUTTONUP as _),
            );
            let _ = KillTimer(hwnd, 9);
            if let Some(menu) = APP.with(|c| c.borrow().as_ref().unwrap().tray.menu_handle()) {
                capture(menu, "window-trayCard");
                SendMessageW(menu, WM_KEYDOWN, WPARAM(27), LPARAM(0));
                assert!(!IsWindowVisible(menu).as_bool());
            }
        }
        SendMessageW(hwnd, WM_COMMAND, WPARAM(tray::SETTINGS), LPARAM(0));
        pump();
        assert_eq!(
            APP.with(|cell| cell.borrow().as_ref().unwrap().page),
            SETTINGS
        );
        capture(hwnd, "window-settings");
        SendMessageW(hwnd, WM_COMMAND, WPARAM(tray::EXIT), LPARAM(0));
        assert!(!IsWindow(hwnd).as_bool());
        APP.with(|cell| cell.borrow_mut().take());
        CoUninitialize();
        SetThreadDpiAwarenessContext(old);
    }
}
