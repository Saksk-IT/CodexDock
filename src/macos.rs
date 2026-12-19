//! Rust runtime for the macOS workspace. The app invokes this helper with
//! argument arrays. Interactive CLI sessions replace the helper via exec.
mod apps;
mod launch;
#[path = "launch/profile.rs"]
mod profile;
#[path = "launch/skydive.rs"]
mod skydive;
mod storage;

use anyhow::{bail, ensure, Context, Result};
use apps::Search;
use serde_json::json;
use std::{env, os::unix::process::CommandExt, path::PathBuf};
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
                "home": home, "workdir": store.workdir(item),
                "pid": running.get(&home.join("desktop")).map(|r| r.0),
            })
        })
        .collect();
    println!(
        "{}",
        json!({
            "instances": instances,
            "desktop": app.map(|d| &d.bundle),
            "desktopError": desktop.as_ref().err().map(ToString::to_string),
            "cli": cli.as_ref().ok(),
            "cliError": cli.as_ref().err().map(ToString::to_string),
        })
    );
}

pub(super) fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h") {
        println!("CodexDock {}\nlist | create NAME [PROJECT] | edit UUID NAME [PROJECT] | desktop UUID | cli UUID | resume UUID | terminal UUID | terminal-resume UUID", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let user = env::home_dir().context("找不到 macOS 用户主目录")?;
    let search = Search::new(&user);
    let mut store = Store::open(&user)?;
    let id = |s: &str| Uuid::parse_str(s).context("无效的实例编号");
    match args[0].as_str() {
        "list" if args.len() == 1 => list(&store, &search),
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
        action @ ("desktop" | "cli" | "resume" | "terminal" | "terminal-resume")
            if args.len() == 2 =>
        {
            let item = store.get(id(&args[1])?)?;
            let (home, work) = store.prepare(item)?;
            if action == "desktop" {
                return launch::desktop(&search.desktop()?, &home, &work, item.project.is_some());
            }
            let desktop = search.desktop().ok();
            let cli = search.cli(desktop.as_ref())?;
            if let Some(app) = desktop.filter(|app| cli.starts_with(&app.bundle)) {
                app.verify()?;
            }
            if action.starts_with("terminal") {
                return launch::terminal(&home, &cli, item.id, action == "terminal-resume");
            }
            drop(store);
            let mut cmd = launch::cli(&cli, &home, &work, action == "resume")?;
            return Err(cmd.exec()).context("无法运行 Codex CLI");
        }
        _ => bail!("参数无效，请运行 codexdock --help"),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
