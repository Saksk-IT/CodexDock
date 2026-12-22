//! Rust runtime for the macOS workspace. The app invokes this helper with
//! argument arrays. Interactive CLI sessions keep a lock-owning parent.
mod apps;
mod automatic;
mod catalog;
mod clients;
mod desktop_state;
mod engine;
mod launch;
mod link;
mod login;
mod native;
#[path = "launch/profile.rs"]
mod profile;
mod records;
mod recovery;
mod service;
mod settings;
#[path = "launch/skydive.rs"]
mod skydive;
mod storage;
mod switch;
mod transfer;
use crate::upstream;
use serde_json::Value;
use std::{
    io::{self, BufRead, Read},
    path::Path,
};

use anyhow::{bail, ensure, Context, Result};
use apps::Search;
use serde_json::json;
use std::{env, path::PathBuf};
use storage::Store;
use uuid::Uuid;

fn list(store: &Store, search: &Search) {
    let desktop = search.desktop();
    let app = desktop.as_ref().ok();
    let cli = search.cli(app);
    let running = app.map(launch::running).unwrap_or_default();
    let instances: Vec<_> = store
        .instances
        .iter()
        .map(|item| {
            let home = store.home(item.id);
            json!({
                "id": item.id, "name": item.name, "project": item.project,
                "accountId":store.bound(item.id).map(|a|a.id),
                "binding":transfer::binding(&home).ok().flatten().map(|b|b.stamp),
                "home": home, "workdir": store.workdir(item), "options":item.options, "hasLogin":home.join("auth.json").is_file(),
                "pid": running.get(&home.join("desktop")).map(|r| r.0),
                "started": running.get(&home.join("desktop")).map(|r| r.1),
            })
        })
        .collect();
    println!(
        "{}",
        json!({
            "instances": instances,
            "library": store.accounts.iter().map(|a|{
                let home=store.home(a.id);
                json!({"id":a.id,"name":a.name,"home":home,"workdir":home,"project":null,"email":a.email,
                    "ownerId":a.owner,"options":a.options,"legacyHome":a.legacy_home,"isAccount":true,
                    "binding":transfer::binding(&home).ok().flatten().map(|b|b.stamp),
                    "hasLogin":home.join("auth.json").is_file(),
                    "pid":a.owner.and_then(|_|running.get(&home.join("desktop")).map(|r|r.0))})
            }).collect::<Vec<_>>(),
            "models":upstream::TEST_MODELS, "efforts":upstream::TEST_EFFORTS.iter().map(|e|e.0).collect::<Vec<_>>(),
            "desktop": app.map(|d| &d.bundle),
            "desktopError": desktop.as_ref().err().map(ToString::to_string),
            "cli": cli.as_ref().ok(),
            "cliError": cli.as_ref().err().map(ToString::to_string),
        })
    );
}

fn input() -> Result<Value> {
    let mut buf = Vec::new();
    // Account migration files may legitimately contain hundreds of records
    // and private fields.  The Swift bridge and transfer module still cap the
    // selected files at 32 MiB, while normal control requests stay small in
    // practice.  Keep one bounded limit here so a malformed caller cannot
    // make the helper read unbounded stdin.
    const LIMIT: u64 = 32 * 1024 * 1024;
    io::stdin().lock().take(LIMIT).read_until(b'\n', &mut buf)?;
    ensure!((buf.len() as u64) < LIMIT, "参数过长，请分批导入");
    if buf.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&buf).context("无法读取操作信息")
}

fn verified_cli(search: &Search) -> Result<PathBuf> {
    let desktop = search.desktop().ok();
    let cli = search.cli(desktop.as_ref())?;
    if let Some(app) = desktop.filter(|app| cli.starts_with(&app.bundle)) {
        app.verify()?;
    }
    Ok(cli)
}

pub(super) fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--desktop-link"] {
        return link::host();
    }
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h") {
        println!("CodexDock {}\nlist | create NAME [PROJECT] | edit UUID NAME [PROJECT] | desktop UUID | cli UUID | resume UUID [THREAD] | terminal UUID | terminal-resume UUID [THREAD] | terminal-resume-here UUID THREAD | terminal-login UUID | terminal-logout UUID | configure | batch | account UUID | threads UUID | inspect UUID | check-proxy UUID [client|task] | proxy-ip UUID [client|task] | import | contacts | export", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let user = env::home_dir().context("找不到 macOS 用户主目录")?;
    let search = Search::new(&user);
    let mut store = Store::open(&user)?;
    let id = |s: &str| Uuid::parse_str(s).context("无效的实例编号");
    match args[0].as_str() {
        "list" if args.len() == 1 => list(&store, &search),
        "node-run" if args.len() == 1 => {
            drop(store);
            return engine::serve(&user, input()?);
        }
        "node-probe" if args.len() == 2 => {
            drop(store);
            let port: u16 = args[1].parse()?;
            ensure!(port > 1023, "节点端口无效");
            let start = std::time::Instant::now();
            let ip = launch::exit_ip(([127, 0, 0, 1], port).into())?;
            println!(
                "{}",
                json!({"message":format!("出口 IP {ip}，耗时 {} 毫秒",start.elapsed().as_millis())})
            );
        }
        "route" if args.len() == 2 => {
            let options = store.effective(id(&args[1])?)?;
            println!(
                "{}",
                json!({"client":options.proxy,"task":options.background_route()})
            );
        }
        "node-import" if args.len() == 1 => {
            drop(store);
            let request = input()?;
            let path = Path::new(request["path"].as_str().context("请选择 YAML 文件")?);
            storage::check_file(path)?;
            ensure!(path.is_absolute() && path.is_file(), "请选择本地配置文件");
            let mut bytes = Vec::new();
            std::fs::File::open(path)?
                .take(crate::nodes::MAX_FILE + 1)
                .read_to_end(&mut bytes)?;
            let (nodes, skipped) = crate::nodes::parse(&bytes)?;
            println!("{}", json!({"nodes":nodes,"skipped":skipped}));
        }
        "node-config" if args.len() == 1 => {
            drop(store);
            let mut request = input()?;
            let node = crate::nodes::Node::parse(request["value"].take())?;
            let port: u16 = serde_json::from_value(request["port"].take())?;
            ensure!(port > 1023, "请选择非特权端口");
            println!("{}", crate::nodes::config(node.value, port));
        }
        "create" | "edit" => {
            let edit = args[0] == "edit";
            let index = if edit { 2 } else { 1 };
            ensure!(
                matches!(args.len().checked_sub(index), Some(1 | 2)),
                "请输入实例名称和可选的项目路径"
            );
            let prior = if edit { Some(id(&args[1])?) } else { None };
            let project = args.get(index + 1).map(PathBuf::from);
            println!("{}", store.save(prior, &args[index], project)?);
        }
        "desktop-clients" | "switch-plan" if args.len() == 2 => {
            let target = id(&args[1])?;
            let item = store.get(target)?;
            let home = store.prepare_home(target)?;
            if args[0] == "switch-plan" {
                switch::preflight(&store, target, &input()?)?;
            }
            let app = search.desktop().ok();
            let clients = match &app {
                Some(desktop) => clients::inspect(desktop, &home)?,
                None => clients::Clients::default(),
            };
            if args[0] == "switch-plan" {
                if clients.idle() {
                    desktop_state::check(&home.join("desktop"))?;
                } else {
                    store.prepare(item)?;
                }
            }
            drop(store);
            if !clients.idle() && args[0] == "switch-plan" {
                app.context("找不到实例的桌面版")?.verify()?;
            }
            println!("{}", serde_json::to_string(&clients)?);
        }
        "binding-status" if args.len() == 2 => {
            let target = id(&args[1])?;
            let unit = store.get(target)?;
            ensure!(!unit.options.archived, "请先在侧栏恢复已归档的实例");
            let home = store.prepare_home(target)?;
            drop(store);
            if let Ok(app) = search.desktop() {
                ensure!(
                    clients::inspect(&app, &home)?.idle(),
                    "桌面版仍在运行，请先保存工作并退出对应窗口和 Skydive。"
                );
            }
            let _locks = switch::idle(&home)?;
        }
        "bind" | "classify" if args.len() == 2 => {
            let target = id(&args[1])?;
            let req = input()?;
            if let Ok(desktop) = search.desktop() {
                ensure!(
                    clients::inspect(&desktop, &store.home(target))?.idle(),
                    "请先退出此实例及 Skydive"
                );
            }
            if args[0] == "bind" {
                switch::bind(&store, target, &req)?;
            } else {
                ensure!(
                    req["email"].is_string() || req["restore"] == true,
                    "请选择整理方式"
                );
                store.classify(target, req["email"].as_str())?;
            }
        }
        "save-account" if args.len() == 1 => {
            #[derive(serde::Deserialize)]
            struct AccountDraft {
                id: Option<Uuid>,
                name: String,
                email: String,
                #[serde(default)]
                options: storage::Options,
            }
            let draft: AccountDraft = serde_json::from_value(input()?)?;
            println!(
                "{}",
                store.save_account(draft.id, &draft.name, &draft.email, draft.options)?
            );
        }
        "configure" if args.len() == 1 => {
            #[derive(serde::Deserialize)]
            struct Draft {
                id: Option<Uuid>,
                name: String,
                project: Option<PathBuf>,
                options: storage::Options,
            }
            let draft: Draft = serde_json::from_value(input()?)?;
            println!(
                "{}",
                store.configure(draft.id, &draft.name, draft.project, draft.options)?
            );
        }
        "remove-instance" if args.len() == 2 => {
            let target = id(&args[1])?;
            let request = input()?;
            if let Ok(app) = search.desktop() {
                ensure!(
                    clients::inspect(&app, &store.home(target))?.idle(),
                    "请先退出此实例的桌面版和 Skydive"
                );
            }
            let removed = store
                .remove_archived(target, request["name"].as_str().context("请确认实例名称")?)?;
            println!("{}", json!({ "removed": removed }));
        }
        "batch" if args.len() == 1 => {
            let change: settings::Change = serde_json::from_value(input()?)?;
            let ids = change.targets()?;
            if change.action == settings::Action::Archive {
                if let Ok(app) = search.desktop() {
                    let running = launch::running(&app);
                    ensure!(
                        !ids.iter()
                            .any(|id| running.contains_key(&store.home(*id).join("desktop"))),
                        "请先退出相关实例的桌面版"
                    );
                }
            }
            store.change(&change, &ids)?;
            println!(
                "{}",
                json!({"message":format!("已更新 {} 条记录。",ids.len())})
            );
        }
        "import" | "preview-import" | "contacts" | "export" if args.len() == 1 => {
            let req = input()?;
            let result = if args[0] == "contacts" {
                transfer::contacts(&mut store, req["text"].as_str().context("请填写邮箱")?)?
            } else if matches!(args[0].as_str(), "import" | "preview-import") {
                let paths: Vec<PathBuf> = if let Some(file) = req["path"].as_str() {
                    vec![PathBuf::from(file)]
                } else {
                    serde_json::from_value(req["paths"].clone())?
                };
                if args[0] == "preview-import" {
                    transfer::preview_import(&paths)?
                } else {
                    transfer::import(&mut store, &paths)?
                }
            } else {
                let file = Path::new(req["path"].as_str().context("请选择文件")?);
                let ids: Vec<Uuid> = serde_json::from_value(req["ids"].clone())?;
                let include_details = req["includeDetails"].as_bool().unwrap_or(true);
                transfer::export(&store, &ids, req.get("credentials"), include_details, file)?
            };
            println!("{result}");
        }
        "swap" if args.len() == 3 => {
            let a = id(&args[1])?;
            let b = id(&args[2])?;
            let req = input()?;
            if let Ok(desktop) = search.desktop() {
                let active = launch::running(&desktop);
                ensure!(
                    [a, b]
                        .iter()
                        .all(|id| !active.contains_key(&store.home(*id).join("desktop"))),
                    "请先退出两个桌面实例"
                );
            }
            switch::swap(
                &store,
                a,
                b,
                [
                    req["first"].as_str().unwrap_or(""),
                    req["second"].as_str().unwrap_or(""),
                ],
            )?;
        }
        "check-proxy" | "proxy-ip" if (2..=3).contains(&args.len()) => {
            let options = store.effective(id(&args[1])?)?;
            let route = match args.get(2).map(String::as_str) {
                None | Some("client") => options.proxy.as_str(),
                Some("task") => options.background_route(),
                _ => bail!("代理范围无效"),
            };
            let endpoint = launch::endpoint(route)?;
            drop(store);
            let start = std::time::Instant::now();
            let status = if args[0] == "proxy-ip" {
                format!("出口 IP {}", launch::exit_ip(endpoint)?)
            } else {
                std::net::TcpStream::connect_timeout(&endpoint, std::time::Duration::from_secs(6))
                    .context("无法连接代理端口")?;
                "已连接代理端口".into()
            };
            println!(
                "{}",
                json!({"message":format!("{status}，耗时 {} 毫秒", start.elapsed().as_millis())})
            );
        }
        "web-login" if args.len() == 2 => {
            ensure!(env::var_os("CODEXDOCK_JOB").is_some(), "请从工作台授权");
            let item = store.profile(id(&args[1])?)?;
            ensure!(!item.options.archived, "请先恢复归档");
            let home = store.prepare_home(item.id)?;
            let options = store.effective(item.id)?;
            let mut request = input()?;
            if let Ok(row) = store.account(item.id) {
                if let Some(mail) = &row.email {
                    ensure!(
                        request["email"]
                            .as_str()
                            .is_some_and(|s| s.trim().eq_ignore_ascii_case(mail)),
                        "邮箱与账号库不一致，请编辑对应账号"
                    );
                }
                if request.is_object() {
                    request["expectedKey"] = json!(row.key);
                }
            }
            if let Ok(app) = search.desktop() {
                ensure!(
                    !launch::running(&app).contains_key(&home.join("desktop")),
                    "请先退出对应的桌面窗口和 Skydive"
                );
            }
            let _idle = switch::idle(&home)?;
            let target_id = item.id;
            drop(store);
            let result = login::authorize(
                &verified_cli(&search)?,
                &home,
                options,
                request,
                &user,
                target_id,
            )?;
            println!("{result}");
        }
        action @ ("account" | "threads" | "turns" | "inspect" | "test" | "wake" | "redeem"
        | "preview-turn" | "watch-turn" | "open-thread" | "native-ready"
        | "native-account" | "continue-turn" | "quit-idle" | "authorize")
            if args.len() == 2 =>
        {
            let target = id(&args[1])?;
            let item = if matches!(action, "account" | "test" | "wake" | "redeem") {
                store.profile(target)?
            } else {
                store.get(target)?
            };
            let home = store.prepare_home(item.id)?;
            let options = store.effective(target)?;
            if let Ok(a) = store.account(target) {
                if let Some(key) = &a.key {
                    ensure!(
                        transfer::binding(&home)?
                            .is_some_and(|p| &catalog::identity_key(&p.identity) == key),
                        "账号登录已变化或失效，请重新授权"
                    );
                }
            }
            if matches!(
                action,
                "preview-turn" | "watch-turn" | "continue-turn" | "quit-idle" | "native-account"
            ) {
                ensure!(
                    !options.flagged && !options.archived,
                    "已归档或标记降智的实例不参与自动续跑"
                );
            }
            if matches!(action, "continue-turn" | "quit-idle") {
                ensure!(
                    env::var_os("CODEXDOCK_JOB").is_some(),
                    "请从工作台启动自动恢复"
                );
            }
            // Hold the login stable before releasing the catalog. Independent
            // sessions, read-only views and the desktop can all share it.
            let _lease = if action == "quit-idle" {
                Some(switch::exclusive_client(&home)?)
            } else if matches!(
                action,
                "threads"
                    | "turns"
                    | "inspect"
                    | "preview-turn"
                    | "watch-turn"
                    | "open-thread"
                    | "native-ready"
                    | "native-account"
                    | "continue-turn"
            ) {
                Some(switch::cli_lock(&home)?)
            } else {
                None
            };
            drop(store);
            let live = env::var_os("CODEXDOCK_JOB").is_some();
            ensure!(action != "authorize" || live, "请从工作台授权");
            let req = if action == "account" && !live {
                json!({})
            } else {
                input()?
            };
            let result = if matches!(
                action,
                "continue-turn"
                    | "quit-idle"
                    | "open-thread"
                    | "native-ready"
                    | "watch-turn"
                    | "native-account"
            ) {
                native::run(action, &search.desktop()?, &home, &req)?
            } else {
                service::run(action, &verified_cli(&search)?, &home, options, req)?
            };
            println!("{result}");
        }
        action @ ("desktop"
        | "desktop-bound"
        | "cli"
        | "resume"
        | "resume-here"
        | "terminal-resume-here"
        | "login"
        | "logout"
        | "terminal"
        | "terminal-resume"
        | "terminal-login"
        | "terminal-logout")
            if (args.len() == 2 && !action.ends_with("-here"))
                || (matches!(
                    action,
                    "resume" | "terminal-resume" | "resume-here" | "terminal-resume-here"
                ) && args.len() == 3) =>
        {
            let item = store.get(id(&args[1])?)?;
            ensure!(!item.options.archived, "请先在侧栏恢复已归档的实例");
            let verb = action
                .strip_prefix("terminal-")
                .unwrap_or(if action == "terminal" { "cli" } else { action });
            let thread = args.get(2).map(|arg| id(arg)).transpose()?;
            let (home, mut work) =
                if matches!(verb, "login" | "logout") || (verb == "resume" && thread.is_some()) {
                    let home = store.prepare_home(item.id)?;
                    (home.clone(), home)
                } else {
                    store.prepare(item)?
                };
            if matches!(action, "desktop" | "desktop-bound") {
                let _launch = switch::desktop_lock(&home)?;
                let mut automatic = false;
                if action == "desktop-bound" {
                    let expected = input()?;
                    automatic = expected["automatic"] == true;
                    let account = id(expected["account"].as_str().context("请选择账号")?)?;
                    ensure!(
                        store.bound(item.id).is_some_and(|row| row.id == account)
                            && transfer::binding(&home)?
                                .is_some_and(|proof| expected["second"] == proof.stamp),
                        "绑定已变更，已取消自动启动。请核对账号后手动启动。"
                    );
                }
                // A manual project launch can request a new chat. An automatic
                // restart must leave existing threads in place and use the pipe.
                let project = item.project.is_some() && !automatic;
                let native = automatic
                    || env::var_os("CODEXDOCK_NATIVE").as_deref()
                        == Some(std::ffi::OsStr::new("1"));
                let proxy = item.options.proxy.clone();
                drop(store);
                return launch::desktop(&search.desktop()?, &home, &work, project, &proxy, native);
            }
            let cli = verified_cli(&search)?;
            if action.starts_with("terminal") {
                return launch::terminal(&home, &cli, item.id, verb, thread, &item.options.proxy);
            }
            let options = item.options.clone();
            let lease = if matches!(verb, "login" | "logout") {
                switch::exclusive_client(&home)?
            } else {
                switch::cli_lock(&home)?
            };
            let thread_lock = thread
                .map(|id| switch::thread_lock(&home, id))
                .transpose()?;
            drop(store);
            if let Some(id) = thread {
                let mut client_options = options.clone();
                client_options.task_proxy.clear();
                let info = service::run("thread", &cli, &home, client_options, json!({"id":id}))?;
                ensure!(info["status"] != "active", "会话正在运行，未重复打开");
                if verb == "resume" {
                    work = PathBuf::from(
                        info["cwd"]
                            .as_str()
                            .context("找不到原项目，请选择在当前项目恢复")?,
                    );
                    ensure!(
                        work.is_absolute() && work.is_dir(),
                        "原项目目录不可用，挂载后重试或选择在当前项目恢复"
                    );
                }
            }
            let mut cmd = launch::cli(&cli, &home, &work, &options.proxy)?;
            if verb != "cli" {
                cmd.arg(if verb == "resume-here" {
                    "resume"
                } else {
                    verb
                });
            }
            if let Some(thread) = thread {
                cmd.arg(thread.to_string());
            }
            let status = launch::interactive(&mut cmd)?;
            drop((thread_lock, lease));
            if !status.success() {
                use std::os::unix::process::ExitStatusExt;
                std::process::exit(
                    status
                        .code()
                        .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)),
                );
            }
        }
        _ => bail!("参数无效，请运行 codexdock --help"),
    }
    Ok(())
}

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod tests;
