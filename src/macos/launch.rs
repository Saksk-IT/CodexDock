use super::{apps::Desktop, profile, storage::write_private};
use anyhow::{ensure, Context, Result};
use std::{
    collections::HashMap,
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use uuid::Uuid;

fn command(program: &Path, home: &Path, work: &Path) -> Command {
    let mut cmd = profile::command(program, home, work);
    // Finder and a shell inside another Codex session have different environments.
    for (name, _) in env::vars_os() {
        let key = name.as_encoded_bytes();
        if name != "CODEX_HOME"
            && ["CODEX_", "CODEXDOCK_", "ELECTRON_", "SKYDIVE_", "OPENAI_"]
                .iter()
                .any(|prefix| key.starts_with(prefix.as_bytes()))
        {
            cmd.env_remove(name);
        }
    }
    cmd
}

pub(super) fn cli(path: &Path, home: &Path, work: &Path, resume: bool) -> Result<Command> {
    let mut cmd = command(path, home, work);
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    cmd.env("PATH", env::join_paths(dirs)?);
    if resume {
        cmd.arg("resume");
    }
    Ok(cmd)
}

fn shell_word(path: &Path) -> Result<String> {
    let s = path.to_str().context("终端程序路径编码无效")?;
    Ok(format!("'{}'", s.replace('\'', "'\\''")))
}

// Terminal must supply a real TTY. Only the helper path, selected CLI and a UUID
// go into the private script, never credentials, project names or command text.
fn terminal_script(helper: &Path, cli: &Path, id: Uuid, resume: bool) -> Result<String> {
    let action = if resume { "resume" } else { "cli" };
    Ok(format!(
        "#!/bin/sh\nexport CODEXDOCK_CLI={}\nexec {} {action} {id}\n",
        shell_word(cli)?,
        shell_word(helper)?
    ))
}

pub(super) fn terminal(home: &Path, cli: &Path, id: Uuid, resume: bool) -> Result<()> {
    let path = home.join(if resume {
        "Resume.command"
    } else {
        "Codex.command"
    });
    let script = terminal_script(&env::current_exe()?, cli, id, resume)?;
    write_private(&path, script.as_bytes(), 0o700)?;
    let status = Command::new("/usr/bin/open")
        .args(["-b", "com.apple.Terminal"])
        .arg(path)
        .status()?;
    ensure!(status.success(), "无法打开系统终端，请检查 Terminal.app");
    Ok(())
}

fn assignment(key: &str, path: &Path) -> OsString {
    let mut value = OsString::from(key);
    value.push(path);
    value
}

fn desktop_command(bundle: &Path, home: &Path, work: &Path, project: bool) -> Result<Command> {
    let data = home.join("desktop");
    let mut cmd = command(Path::new("/usr/bin/open"), home, work);
    // LaunchServices must deliver both environment variables to a NEW instance.
    // An existing Chromium singleton otherwise consumes the workspace URL.
    cmd.arg("-n")
        .arg("--env")
        .arg(assignment("CODEX_HOME=", home))
        .arg("--env")
        .arg(assignment("CODEX_ELECTRON_USER_DATA_PATH=", &data))
        .arg("-a")
        .arg(bundle);
    if project {
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("path", work.to_str().context("项目路径编码无效")?)
            .finish();
        cmd.arg(format!("codex://threads/new?{query}"));
    }
    cmd.arg("--args").arg(assignment("--user-data-dir=", &data));
    Ok(cmd)
}

pub(super) fn running(app: &Desktop) -> HashMap<PathBuf, (u32, u64)> {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let ids: Vec<_> = system
        .processes()
        .iter()
        .filter_map(|(&id, process)| {
            (Some(process.name()) == app.executable.file_name()).then_some(id)
        })
        .collect();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&ids),
        true,
        ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::Always)
            .with_cmd(UpdateKind::Always),
    );
    ids.into_iter()
        .filter_map(|id| {
            let p = system.process(id)?;
            if p.exe()? != app.executable {
                return None;
            }
            let data = profile::main_directory(p.cmd())?;
            Some((data, (id.as_u32(), p.start_time())))
        })
        .collect()
}

pub(super) fn desktop(app: &Desktop, home: &Path, work: &Path, project: bool) -> Result<()> {
    app.verify()?;
    open_desktop(app, home, work, project)
}

fn open_desktop(app: &Desktop, home: &Path, work: &Path, project: bool) -> Result<()> {
    let data = home.join("desktop");
    ensure!(
        !running(app).contains_key(&data),
        "该实例已打开，请刷新工作台"
    );
    let status = desktop_command(&app.bundle, home, work, project)?.status()?;
    ensure!(
        status.success(),
        "LaunchServices 无法打开桌面版，请检查安装"
    );
    let until = Instant::now() + Duration::from_secs(15);
    let mut last = None;
    while Instant::now() < until {
        thread::sleep(Duration::from_millis(500));
        let current = running(app).get(&data).copied();
        if current.is_some() && current == last {
            return Ok(());
        }
        last = current;
    }
    anyhow::bail!("未能确认独立桌面进程，请先检查窗口和应用版本，避免重复启动")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_services_keeps_literal_paths_and_a_single_main_profile() {
        let home = Path::new("/tmp/工作 台/实例 A");
        let work = Path::new("/tmp/项目 #1?&");
        let app = Path::new("/Applications/ChatGPT.app");
        let cmd = desktop_command(app, home, work, true).unwrap();
        let args = cmd.get_args().collect::<Vec<_>>();
        assert_eq!(cmd.get_program(), "/usr/bin/open");
        assert_eq!(cmd.get_current_dir(), Some(work));
        assert_eq!(
            args,
            [
                "-n",
                "--env",
                "CODEX_HOME=/tmp/工作 台/实例 A",
                "--env",
                "CODEX_ELECTRON_USER_DATA_PATH=/tmp/工作 台/实例 A/desktop",
                "-a",
                "/Applications/ChatGPT.app",
                "codex://threads/new?path=%2Ftmp%2F%E9%A1%B9%E7%9B%AE+%231%3F%26",
                "--args",
                "--user-data-dir=/tmp/工作 台/实例 A/desktop"
            ]
        );
        for key in [
            "OPENAI_API_KEY",
            "ELECTRON_RUN_AS_NODE",
            "SKYDIVE_HELPER",
            "SKYDIVE_BACKGROUND_LAUNCH",
            "SKYDIVE_SETTINGS_TOKEN",
            "SKYDIVE_SETTINGS_SOCKET",
        ] {
            assert!(cmd.get_envs().any(|(k, v)| k == key && v.is_none()));
        }
        let mut argv = vec!["ChatGPT".into(), args.last().unwrap().to_os_string()];
        assert_eq!(profile::main_directory(&argv), Some(home.join("desktop")));
        argv.push("--type=renderer".into());
        assert!(profile::main_directory(&argv).is_none());
        argv[2] = "--open-skydive".into();
        assert!(profile::main_directory(&argv).is_none());
    }

    #[test]
    fn launch_services_starts_two_distinct_processes_and_rejects_duplicates() -> Result<()> {
        use crate::macos::tests::Sandbox;
        use std::fs;
        let tmp = Sandbox::new();
        let bundle = tmp.0.join("Dock Fixture.app");
        let executable = bundle.join("Contents/MacOS/DockFixture");
        fs::create_dir_all(executable.parent().unwrap())?;
        fs::write(
            bundle.join("Contents/Info.plist"),
            format!(
                r#"<?xml version="1.0"?>
            <plist version="1.0"><dict>
            <key>CFBundleIdentifier</key><string>io.github.saksk-it.fixture.{}</string>
            <key>CFBundleExecutable</key><string>DockFixture</string>
            <key>CFBundlePackageType</key><string>APPL</string>
            <key>LSUIElement</key><true/></dict></plist>"#,
                Uuid::new_v4()
            ),
        )?;
        assert!(Command::new("/usr/bin/xcrun")
            .args(["swiftc", "tests/fixtures/macos.swift", "-o"])
            .arg(&executable)
            .status()?
            .success());
        let app = Desktop { bundle, executable };
        let homes = [tmp.0.join("实例 A"), tmp.0.join("实例 B")];
        let project = tmp.0.join("项目 + #1 & test");
        fs::create_dir(&project)?;
        for (i, home) in homes.iter().enumerate() {
            fs::create_dir_all(home.join("desktop"))?;
            open_desktop(&app, home, &project, i == 1)?;
            assert!(home.join("received").is_file());
        }
        assert!(!homes[0].join("project").exists());
        assert_eq!(
            PathBuf::from(fs::read_to_string(homes[1].join("project"))?),
            project
        );
        let processes = running(&app);
        assert_eq!(processes.len(), 2);
        assert_ne!(
            processes[&homes[0].join("desktop")].0,
            processes[&homes[1].join("desktop")].0
        );
        assert!(open_desktop(&app, &homes[0], &tmp.0, false).is_err());
        for home in homes {
            fs::write(home.join("done"), "")?;
        }
        Ok(())
    }

    #[test]
    fn terminal_quotes_paths_and_only_passes_the_selected_action_and_id() {
        let id = Uuid::new_v4();
        let script = terminal_script(
            Path::new("/usr/bin/printf"),
            Path::new("/tmp/a' $(false)"),
            id,
            false,
        )
        .unwrap();
        assert!(script.contains("'/tmp/a'\\'' $(false)'"));
        assert!(script.ends_with(&format!("exec '/usr/bin/printf' cli {id}\n")));
        assert!(Command::new("/bin/sh")
            .args(["-n", "-c", &script])
            .status()
            .unwrap()
            .success());
    }
}
