use super::{apps::Desktop, link, profile, storage::write_private};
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

pub(super) use super::settings::endpoint;

// Only an explicit user action may send an IP check. Ignore curlrc and the
// inherited proxy/no_proxy environment so a bad proxy can never fall back.
pub(super) fn exit_ip(addr: std::net::SocketAddr) -> Result<std::net::IpAddr> {
    let out = Command::new("/usr/bin/curl")
        .env_clear()
        .args([
            "--disable",
            "--silent",
            "--fail",
            "--connect-timeout",
            "5",
            "--max-time",
            "12",
            "--max-filesize",
            "128",
            "--noproxy",
            "",
            "--proxy",
        ])
        .arg(crate::nodes::http_url(addr))
        .arg("https://api.ipify.org")
        .output()?;
    ensure!(out.status.success(), "代理出口检测失败，请检查节点和网络");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .context("出口服务没有返回有效的 IP 地址")
}

fn route(cmd: &mut Command, proxy: &str, desktop: bool) -> Result<Option<String>> {
    if proxy.is_empty() {
        return Ok(None);
    }
    let url = if proxy == "direct" {
        String::new()
    } else {
        crate::nodes::http_url(endpoint(proxy)?)
    };
    for (key, value) in crate::nodes::environment(&url, crate::nodes::Environment::Posix) {
        if value.is_empty() {
            cmd.env_remove(key);
        } else {
            cmd.env(key, value);
        }
        if desktop {
            cmd.arg("--env").arg(format!("{key}={value}"));
        }
    }
    Ok(Some(url))
}

pub(super) fn cli(path: &Path, home: &Path, work: &Path, proxy: &str) -> Result<Command> {
    let mut cmd = command(path, home, work);
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    cmd.env("PATH", env::join_paths(dirs)?);
    route(&mut cmd, proxy, false)?;
    Ok(cmd)
}

// The helper owns the instance/session locks until the foreground CLI exits.
// Rust's close-on-exec descriptors keep them out of the CLI and its daemons.
// A terminal sends interrupts to the entire foreground process group. Use a
// caught (not ignored) disposition: exec restores the default in the child.
pub(super) fn interactive(cmd: &mut Command) -> Result<std::process::ExitStatus> {
    extern "C" fn handled_by_client(_: libc::c_int) {}
    for signal in [libc::SIGINT, libc::SIGQUIT, libc::SIGHUP] {
        // SAFETY: the handler is an empty C function with static lifetime.
        // This is the final command of a dedicated, single-use helper.
        let old =
            unsafe { libc::signal(signal, handled_by_client as *const () as libc::sighandler_t) };
        ensure!(old != libc::SIG_ERR, "无法准备终端信号处理");
    }
    cmd.status().context("无法运行 Codex CLI")
}

fn shell_word(path: &Path) -> Result<String> {
    let s = path.to_str().context("终端程序路径编码无效")?;
    Ok(format!("'{}'", s.replace('\'', "'\\''")))
}

// Only fixed verbs and parsed UUIDs can become shell words.
fn terminal_script(
    helper: &Path,
    cli: &Path,
    id: Uuid,
    action: &str,
    thread: Option<Uuid>,
) -> Result<String> {
    ensure!(
        matches!(
            action,
            "cli" | "resume" | "resume-here" | "login" | "logout"
        ),
        "无效终端操作"
    );
    let arg = thread.map(|id| format!(" {id}")).unwrap_or_default();
    Ok(format!(
        "#!/bin/sh\nexport CODEXDOCK_CLI={}\nexec {} {action} {id}{arg}\n",
        shell_word(cli)?,
        shell_word(helper)?
    ))
}

pub(super) fn terminal(
    home: &Path,
    cli: &Path,
    id: Uuid,
    action: &str,
    thread: Option<Uuid>,
    proxy: &str,
) -> Result<()> {
    let mut script = terminal_script(&env::current_exe()?, cli, id, action, thread)?;
    if let Some(key) = super::settings::managed(proxy)? {
        // Terminal is launched by LaunchServices and cannot inherit the GUI's environment.
        let port = endpoint(proxy)?.port();
        script.insert_str("#!/bin/sh\n".len(), &format!("export {key}={port}\n"));
    }
    let path = home.join(format!(
        "{action}{}.command",
        thread.map(|s| format!("-{s}")).unwrap_or_default()
    ));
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

fn desktop_command(
    app: &Desktop,
    home: &Path,
    work: &Path,
    project: bool,
    proxy: &str,
    native: bool,
) -> Result<Command> {
    let data = home.join("desktop");
    let mut cmd = if native {
        let mut cmd = command(&app.executable, home, work);
        cmd.env("CODEX_ELECTRON_USER_DATA_PATH", &data);
        cmd
    } else {
        // LaunchServices must deliver both variables to a NEW instance.
        let mut cmd = command(Path::new("/usr/bin/open"), home, work);
        cmd.arg("-n")
            .arg("--env")
            .arg(assignment("CODEX_HOME=", home))
            .arg("--env")
            .arg(assignment("CODEX_ELECTRON_USER_DATA_PATH=", &data));
        cmd
    };
    let routed = route(&mut cmd, proxy, !native)?;
    if !native {
        cmd.arg("-a").arg(&app.bundle);
    }
    if project {
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("path", work.to_str().context("项目路径编码无效")?)
            .finish();
        cmd.arg(format!("codex://threads/new?{query}"));
    }
    if !native {
        cmd.arg("--args");
    }
    cmd.arg(assignment("--user-data-dir=", &data));
    if let Some(url) = routed {
        cmd.arg(crate::nodes::browser_route(&url));
    }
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

pub(super) fn desktop(
    app: &Desktop,
    home: &Path,
    work: &Path,
    project: bool,
    proxy: &str,
    native: bool,
) -> Result<()> {
    app.verify()?;
    open_desktop(app, home, work, project, proxy, native)
}

fn open_desktop(
    app: &Desktop,
    home: &Path,
    work: &Path,
    project: bool,
    proxy: &str,
    native: bool,
) -> Result<()> {
    let data = home.join("desktop");
    ensure!(
        !running(app).contains_key(&data),
        "该实例已打开，请刷新工作台"
    );
    let mut cmd = desktop_command(app, home, work, project, proxy, native)?;
    let link = if native {
        Some(link::spawn(cmd, &env::current_exe()?)?)
    } else {
        let status = cmd.status()?;
        ensure!(
            status.success(),
            "LaunchServices 无法打开桌面版，请检查安装"
        );
        None
    };
    let until = Instant::now() + Duration::from_secs(15);
    let mut last = None;
    while Instant::now() < until {
        thread::sleep(Duration::from_millis(500));
        let current = running(app).get(&data).copied();
        if let Some((pid, started)) = current.filter(|_| current == last) {
            if let Some(link) = link {
                link.remember(home, pid, started)?;
            }
            // Only the workbench requests this transient receipt on its private pipe.
            // The configured route can change without changing this running process.
            if env::var_os("CODEXDOCK_LAUNCH_RECEIPT").as_deref() == Some(std::ffi::OsStr::new("1"))
            {
                println!(
                    "{}",
                    serde_json::json!({"pid": pid, "started": started, "proxy": proxy})
                );
            }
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
        let app = Desktop {
            bundle: "/Applications/ChatGPT.app".into(),
            executable: "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT".into(),
        };
        let cmd = desktop_command(&app, home, work, true, "", false).unwrap();
        let args = cmd.get_args().collect::<Vec<_>>();
        assert_eq!(cmd.get_program(), "/usr/bin/open");
        assert_eq!(cmd.get_current_dir(), Some(work));
        let url = "codex://threads/new?path=%2Ftmp%2F%E9%A1%B9%E7%9B%AE+%231%3F%26";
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
                url,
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
        let manual = desktop_command(&app, home, work, true, "", true).unwrap();
        assert_eq!(manual.get_args().next(), Some(std::ffi::OsStr::new(url)));
        let automatic = desktop_command(&app, home, work, false, "direct", true).unwrap();
        assert_eq!(automatic.get_program(), app.executable);
        assert_eq!(
            automatic.get_args().collect::<Vec<_>>(),
            [
                "--user-data-dir=/tmp/工作 台/实例 A/desktop",
                "--no-proxy-server"
            ]
        );
        for (key, path) in [
            ("CODEX_HOME", home.to_owned()),
            ("CODEX_ELECTRON_USER_DATA_PATH", home.join("desktop")),
        ] {
            assert!(automatic
                .get_envs()
                .any(|(k, v)| k == key && v == Some(path.as_os_str())));
        }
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
            open_desktop(&app, home, &project, i == 1, "", false)?;
            // LaunchServices can report a stable PID before the fixture's AppKit
            // delegate has handled the initial URL, especially during parallel builds.
            let deadline = Instant::now() + Duration::from_secs(4);
            while !home.join("received").is_file() || (i == 1 && !home.join("project").is_file()) {
                ensure!(Instant::now() < deadline, "测试客户端未完成启动或项目交接");
                thread::sleep(Duration::from_millis(25));
            }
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
        for home in &homes {
            let scope = crate::macos::clients::inspect(&app, home)?;
            let (pid, started) = processes[&home.join("desktop")];
            let result = serde_json::to_value(scope)?;
            assert_eq!(result["desktop"]["pid"], pid);
            assert_eq!(result["desktop"]["started"], started);
            assert_eq!(result["skydive"], serde_json::json!([]));
        }
        assert!(open_desktop(&app, &homes[0], &tmp.0, false, "", false).is_err());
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
            "cli",
            None,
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
