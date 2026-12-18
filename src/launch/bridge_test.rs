use super::*;
use crate::model::{Access, Contact};
use serde_json::json;

#[tokio::test]
#[ignore = "Opens a disposable, offline Store desktop. Requires CODEXDOCK_TEST_HELPER."]
async fn private_store_pipe() -> Result<()> {
    ensure!(std::env::var_os("CODEXDOCK_TEST_HELPER").is_some());
    let base = crate::tests::Sandbox::new();
    let mut account = Account::new(Contact {
        email: "example@example.org".into(),
        ..Default::default()
    })?;
    account.access = Access::Verified;
    let mut unit = Unit::new(1, "Offline".into(), None);
    unit.profile.bind_account_id = Some(account.id.clone());
    account.login_dir = Some(unit.profile.user_data_dir.clone());
    let home = unit.home(&base.0);
    std::fs::create_dir_all(&home)?;
    std::fs::write(
        home.join("auth.json"),
        br#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-offline-dock-fixture"}"#,
    )?;
    std::fs::write(
        home.join("config.toml"),
        "openai_base_url=\"http://127.0.0.1:1/v1\"\n[analytics]\nenabled=false\n",
    )?;
    let cli = crate::codex::cli()?;
    let started = start(&unit, &account, &base.0, &cli, None, true).await?;
    unit.birth = started.birth;
    unit.profile.last_pid = Some(started.pid);
    let run = || -> Result<()> {
        let client = bridge::Client::open(&unit, &base.0)?;
        let mut reached = false;
        for _ in 0..20 {
            if let Ok(status) = client.call(json!({"op":"probe"})) {
                if status["connected"] == true {
                    reached = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        ensure!(reached, "未连到原生会话服务");
        drop(client);
        bridge::forget(started);
        ensure!(!connected(&unit) && running(&unit)?);
        let mut stale = unit.clone();
        stale.birth += 1;
        reconnect(&stale, &base.0);
        ensure!(!connected(&stale));
        reconnect(&unit, &base.0);
        ensure!(connected(&unit));
        let client = bridge::Client::open(&unit, &base.0)?;
        ensure!(client.call(json!({"op":"probe"}))?["connected"] == true);
        ensure!(
            client.call(json!({"op":"scan","ids":[],"email":"wrong@example.org"}))?["mismatch"]
                == true
        );
        client.close(&unit, &base.0, None)?;
        ensure!(!running(&unit)?);
        Ok(())
    };
    let result = run();
    if running(&unit)? {
        close_instance(&unit, &base.0, true)?;
    }
    result
}

#[test]
#[ignore = "Requires the built CODEXDOCK_TEST_HELPER binary. Only fixture desktops are started."]
fn reconnect_three_after_forced_manager_exit() -> Result<()> {
    use std::{fs, thread};
    ensure!(std::env::var_os("CODEXDOCK_TEST_HELPER").is_some());
    let Some(folder) = std::env::var_os("DOCK_DISPOSABLE_MANAGER") else {
        if std::env::var_os("DOCK_TEST_SUPERVISOR").is_none() {
            let temp = crate::tests::Sandbox::new();
            fs::create_dir_all(&temp.0)?;
            let exe = temp.0.join("ChatGPT.exe");
            let cli = crate::tests::fixture_cli(&temp.0);
            fs::copy(&cli, &exe)?;
            let result = Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "launch::bridge_test::reconnect_three_after_forced_manager_exit",
                    "--ignored",
                    "--nocapture",
                ])
                .env("DOCK_TEST_SUPERVISOR", "1")
                .env("CODEXDOCK_CLI", cli)
                .env("CODEXDOCK_DESKTOP", &exe)
                .status()?;
            ensure!(result.success());
            return Ok(());
        }
        let base = crate::tests::Sandbox::new();
        fs::create_dir_all(&base.0)?;
        let mut manager = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "launch::bridge_test::reconnect_three_after_forced_manager_exit",
                "--ignored",
                "--nocapture",
            ])
            .env("DOCK_DISPOSABLE_MANAGER", &base.0)
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()?;
        let proof = base.0.join("connected.json");
        for _ in 0..300 {
            if proof.exists() {
                break;
            }
            ensure!(manager.try_wait()?.is_none(), "测试管理进程提前退出");
            thread::sleep(Duration::from_millis(100));
        }
        manager.kill()?;
        manager.wait()?;
        let units: Vec<Unit> = serde_json::from_slice(&fs::read(proof)?)?;
        ensure!(units.len() == 3);
        thread::sleep(Duration::from_millis(600));
        let verify = || -> Result<()> {
            for unit in &units {
                ensure!(running(unit)? && !connected(unit));
                reconnect(unit, &base.0);
                ensure!(connected(unit));
                let client = bridge::Client::open(unit, &base.0)?;
                ensure!(client.call(json!({"op":"probe"}))?["rows"].is_array());
                ensure!(client.call(json!({"op":"unexpected"})).is_err());
                ensure!(client.call(json!({"op":"probe"}))?["rows"].is_array());
            }
            Ok(())
        };
        let result = verify();
        for unit in &units {
            if running(unit)?
                && bridge::Client::open(unit, &base.0)
                    .and_then(|c| c.close(unit, &base.0, None))
                    .is_err()
            {
                close_instance(unit, &base.0, true)?;
            }
        }
        return result;
    };
    let root = PathBuf::from(folder);
    let mut units = Vec::new();
    for i in 1..=3 {
        let mut u = Unit::new(i, "Disposable".into(), None);
        let home = u.home(&root);
        fs::create_dir_all(&home)?;
        fs::write(home.join("mock-email"), "offline@example.com")?;
        fs::write(home.join("mock-launch"), "")?;
        fs::write(home.join("mock-cdp"), "")?;
        let child = bridge::spawn(
            desktop_command(
                &PathBuf::from(std::env::var_os("CODEXDOCK_DESKTOP").unwrap()),
                &home,
                &root,
                None,
            ),
            &home,
            true,
        )?;
        let p = child_identity(&child)?;
        u.birth = p.birth;
        u.profile.last_pid = Some(p.pid);
        ensure!(bridge::attach(&home, p));
        ensure!(bridge::Client::open(&u, &root)?.call(json!({"op":"probe"}))?["rows"].is_array());
        units.push(u);
    }
    crate::transfer::write_atomic(&root.join("connected.json"), &serde_json::to_vec(&units)?)?;
    thread::sleep(Duration::from_secs(45));
    bail!("测试管理进程未按预期强制结束")
}
