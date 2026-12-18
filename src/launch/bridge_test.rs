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
