use super::*;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
};

pub(super) struct Sandbox(pub PathBuf);

impl Sandbox {
    pub fn new() -> Self {
        let root = env::temp_dir().join(format!("codexdock 工作台 {}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root.canonicalize().unwrap())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn independent_homes_survive_rename_and_cli_can_use_project_paths() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    let a = store.save(None, "A", Some(tmp.0.clone()))?;
    let b = store.save(None, "B", None)?;
    let (home, work) = store.prepare(store.get(a)?)?;
    assert!(home.starts_with(
        tmp.0
            .join("Library/Application Support/CodexDock/instances")
    ));
    assert_eq!(work, tmp.0);
    assert_eq!(home.metadata()?.permissions().mode() & 0o777, 0o700);
    let marker = "skydive/tasks/account/scope";
    for (i, value) in [(a, "one"), (b, "two")] {
        let (dir, _) = store.prepare(store.get(i)?)?;
        fs::create_dir_all(dir.join(marker))?;
        fs::write(dir.join(marker).join("primary.sqlite3"), value)?;
    }
    store.save(Some(a), "../renamed", Some(work.clone()))?;
    assert!(store.save(None, "B", None).is_err());
    assert!(store.save(None, "C", Some(PathBuf::from("."))).is_err());
    drop(store);
    let store = Store::open(&tmp.0)?;
    let (reopened, _) = store.prepare(store.get(a)?)?;
    assert_eq!(home, reopened);
    assert_eq!(
        fs::read_to_string(home.join(marker).join("primary.sqlite3"))?,
        "one"
    );
    let cli = tmp.0.join("测试 cli");
    fs::write(
        &cli,
        "#!/bin/sh\nprintf '%s\\n' \"$CODEX_HOME\" \"$PWD\" \"$1\" \"$SKYDIVE_SETTINGS_TOKEN\"\n",
    )?;
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700))?;
    let output = launch::cli(&cli, &home, &work, "")?
        .arg("resume")
        .output()?;
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout)?,
        format!("{}\n{}\nresume\n\n", home.display(), work.display())
    );
    Ok(())
}

#[test]
fn reject_redirected_instance_tasks_and_databases() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    let id = store.save(None, "A", None)?;
    let item = store.get(id)?;
    let other = tmp.0.join("B");
    fs::create_dir(&other)?;
    let home = store.home(id);
    for path in [
        home.clone(),
        home.join("desktop"),
        home.join("skydive/tasks"),
        home.join("skydive/tasks/one/two"),
    ] {
        fs::create_dir_all(path.parent().unwrap())?;
        symlink(&other, &path)?;
        assert!(store.prepare(item).is_err());
        assert!(fs::read_dir(&other)?.next().is_none());
        fs::remove_file(path)?;
    }
    let db = home.join("skydive/tasks/one/two/primary.sqlite3");
    fs::create_dir_all(db.parent().unwrap())?;
    let original = other.join("kept");
    fs::write(&original, "keep")?;
    fs::hard_link(&original, &db)?;
    assert!(store.prepare(item).is_err());
    assert_eq!(fs::read_to_string(original)?, "keep");
    Ok(())
}

#[test]
fn old_database_keeps_its_home_and_new_options_survive_edits() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    let id = store.save(None, "demo", None)?;
    let home = store.home(id);
    let file = home
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("instances.json");
    drop(store);
    fs::write(
        &file,
        serde_json::to_vec(&json!([{"id":id,"name":"demo","project":null}]))?,
    )?;
    let mut store = Store::open(&tmp.0)?;
    assert!(!store.get(id)?.options.archived);
    let mut options = store.get(id)?.options.clone();
    options.flagged = true;
    options.proxy = "localhost:8080".into();
    store.configure(Some(id), "new", None, options)?;
    store.save(Some(id), "updated", None)?;
    drop(store);
    let store = Store::open(&tmp.0)?;
    assert!(store.get(id)?.options.flagged);
    assert_eq!(store.home(id), home);
    let cmd = launch::cli(
        PathBuf::from("/bin/echo").as_path(),
        &home,
        &tmp.0,
        &store.get(id)?.options.proxy,
    )?;
    assert!(cmd.get_envs().any(
        |(k, v)| k == "HTTPS_PROXY" && v == Some(std::ffi::OsStr::new("http://127.0.0.1:8080"))
    ));
    for bad in [
        "host:0",
        "127.0.0.1:0",
        "user@127.0.0.1:90",
        "http://localhost:1/path",
        "https://localhost:2",
        "0.0.0.0:80",
    ] {
        assert!(launch::endpoint(bad).is_err());
    }
    Ok(())
}

#[test]
fn portable_files_are_private_atomic_and_never_replace_existing_logins() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    let import = tmp.0.join("输入.json");
    let export = tmp.0.join("输出.json");
    let a = json!({"account_name":"demo","id_token":"example","access_token":"fixture-one","group":"开发","tags":["降智"]});
    let b =
        json!({"account_name":"demo","tokens":{"id_token":"example","access_token":"fixture-two"}});
    fs::write(&import, format!("{a}\n{{}}"))?;
    assert!(transfer::import(&mut store, std::slice::from_ref(&import)).is_err());
    assert!(store.accounts.is_empty());
    assert!(transfer::preview_import(std::slice::from_ref(&import)).is_err());
    fs::write(&import, format!("{a}\n{b}"))?;
    let preview = transfer::preview_import(std::slice::from_ref(&import))?;
    assert_eq!(preview, json!({"total":2, "privateFields":false}));
    assert!(store.accounts.is_empty());
    transfer::import(&mut store, std::slice::from_ref(&import))?;
    transfer::import(&mut store, std::slice::from_ref(&import))?;
    assert!(store.instances.is_empty());
    assert_eq!(store.accounts.len(), 2);
    assert!(store.accounts[0].options.flagged);
    assert_eq!(store.accounts[0].options.group, "开发");
    assert_ne!(store.accounts[0].name, store.accounts[1].name);
    let ids: Vec<_> = store.accounts.iter().map(|i| i.id).collect();
    let path = store.home(ids[0]).join("auth.json");
    assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
    let minimal = tmp.0.join("minimal.json");
    transfer::export(&store, &ids, None, false, &minimal)?;
    let rows: Value = serde_json::from_slice(&fs::read(minimal)?)?;
    assert!(rows[0].get("account_note").is_none());
    assert!(rows[0].get("group_name").is_none());
    assert_eq!(rows[0]["tags"], json!(["降智"]));
    transfer::export(&store, &ids, None, true, &export)?;
    assert_eq!(export.metadata()?.permissions().mode() & 0o777, 0o600);
    assert!(transfer::export(&store, &ids, None, true, &export).is_err());
    let mut other = Store::open(&tmp.0.join("Library"))?;
    transfer::import(&mut other, &[export])?;
    assert_eq!(other.accounts.len(), 2);
    assert_eq!(
        fs::read(path)?,
        fs::read(other.home(other.accounts[0].id).join("auth.json"))?
    );
    Ok(())
}

#[test]
fn portable_import_completes_duplicates_and_round_trips_private_fields() -> Result<()> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

    let root = Sandbox::new();
    let mut store = Store::open(&root.0)?;
    transfer::contacts(&mut store, "user@example.invalid")?;
    let pending = store.accounts[0].id;
    let claims = URL_SAFE_NO_PAD.encode(
        json!({
            "email": "user@example.invalid",
            "https://api.openai.com/auth": {"chatgpt_account_id": "workspace"}
        })
        .to_string(),
    );
    let row = json!({
        "type": "codex",
        "email": "user@example.invalid",
        "account_name": "Work account",
        "group_name": "Team",
        "tags": ["降智"],
        "account_password": "secret-password",
        "two_factor_secret": "JBSWY3DPEHPK3PXP",
        "tokens": {
            "id_token": format!("demo.{claims}.fixture"),
            "access_token": "access-1",
            "refresh_token": "refresh-1",
            "account_id": "workspace"
        }
    });
    let input = root.0.join("private.json");
    fs::write(&input, row.to_string())?;
    let first = transfer::import(&mut store, std::slice::from_ref(&input))?;
    assert_eq!(store.accounts.len(), 1);
    assert_eq!(store.accounts[0].id, pending);
    assert_eq!(store.accounts[0].name, "Work account");
    assert_eq!(store.accounts[0].options.group, "Team");
    assert!(store.accounts[0].options.flagged);
    assert_eq!(
        first["credentials"][0]["account_password"],
        "secret-password"
    );
    assert_eq!(
        first["credentials"][0]["two_factor_secret"],
        "JBSWY3DPEHPK3PXP"
    );
    assert!(store.home(pending).join("auth.json").is_file());

    transfer::contacts(&mut store, "USER@example.invalid")?;
    assert_eq!(store.accounts.len(), 1);
    assert_eq!(store.accounts[0].name, "Work account");

    let second = transfer::import(&mut store, std::slice::from_ref(&input))?;
    assert_eq!(store.accounts.len(), 1);
    assert!(second["imported"]
        .as_array()
        .is_some_and(|items| items.is_empty()));
    assert_eq!(second["credentials"].as_array().map(Vec::len), Some(1));

    let preview = transfer::preview_import(&[input])?;
    assert_eq!(preview, json!({"total":1, "privateFields":true}));
    let output = root.0.join("round-trip.json");
    let private = json!({
        pending.to_string(): {
            "account_password": "secret-password",
            "two_factor_secret": "JBSWY3DPEHPK3PXP"
        }
    });
    transfer::export(&store, &[pending], Some(&private), true, &output)?;
    let exported: Value = serde_json::from_slice(&fs::read(&output)?)?;
    assert_eq!(exported[0]["account_password"], "secret-password");
    assert_eq!(exported[0]["two_factor_secret"], "JBSWY3DPEHPK3PXP");
    Ok(())
}

#[test]
fn pending_accounts_export_without_login_and_private_aliases_are_preserved() -> Result<()> {
    let root = Sandbox::new();
    let mut store = Store::open(&root.0)?;
    transfer::contacts(&mut store, "Pending@example.invalid")?;
    let id = store.accounts[0].id;
    let output = root.0.join("pending.json");
    transfer::export(&store, &[id], None, true, &output)?;
    assert_eq!(fs::metadata(&output)?.permissions().mode() & 0o777, 0o600);
    let rows: Value = serde_json::from_slice(&fs::read(&output)?)?;
    assert_eq!(rows[0]["authorization_status"], "pending");
    assert_eq!(rows[0]["email"], "pending@example.invalid");
    assert!(rows[0].get("access_token").is_none());

    let aliases = json!({
        "email": "pending@example.invalid",
        "accountPassword": "from-windows",
        "totpSecret": "JBSWY3DPEHPK3PXP"
    });
    let parsed = records::info(&aliases)?;
    assert_eq!(parsed.password.as_deref(), Some("from-windows"));
    assert_eq!(
        parsed.two_factor_secret.as_deref(),
        Some("JBSWY3DPEHPK3PXP")
    );

    let other_root = root.0.join("other");
    fs::create_dir(&other_root)?;
    let mut other = Store::open(&other_root)?;
    transfer::import(&mut other, &[output])?;
    assert_eq!(other.accounts.len(), 1);
    assert_eq!(
        other.accounts[0].email.as_deref(),
        Some("pending@example.invalid")
    );
    assert!(!other.home(other.accounts[0].id).join("auth.json").exists());
    Ok(())
}

#[test]
fn login_exchange_preserves_history_and_refuses_stale_or_busy_profiles() -> Result<()> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let root = Sandbox::new();
    let mut store = Store::open(&root.0)?;
    let a = store.save(None, "A", None)?;
    let b = store.save(None, "B", None)?;
    for (id, name) in [(a, "one"), (b, "two")] {
        let home = store.prepare_home(id)?;
        let payload =
            URL_SAFE_NO_PAD.encode(json!({"email":format!("{name}@example.invalid")}).to_string());
        let fake = json!({"tokens":{"account_id":name,"id_token":format!("demo.{payload}.example"),"access_token":name}});
        fs::write(home.join("auth.json"), serde_json::to_vec(&fake)?)?;
        fs::write(home.join("history"), name)?;
    }
    let proof = |id| transfer::binding(&store.home(id)).unwrap().unwrap();
    let first = proof(a);
    let second = proof(b);
    let pair = [first.stamp.as_str(), second.stamp.as_str()];
    assert!(switch::swap(&store, a, b, ["wrong", pair[1]]).is_err());
    let lock = switch::job_lock(&store.home(b))?;
    assert!(switch::swap(&store, a, b, pair).is_err());
    drop(lock);
    let marker = store.home(a).join("desktop/SingletonLock");
    symlink("missing", &marker)?;
    assert!(switch::swap(&store, a, b, pair).is_err());
    fs::remove_file(marker)?;
    assert_eq!(proof(a).identity, first.identity);
    assert_eq!(proof(b).identity, second.identity);
    switch::swap(&store, a, b, pair)?;
    assert_eq!(proof(a).identity, second.identity);
    assert_eq!(proof(b).identity, first.identity);
    assert_eq!(fs::read_to_string(store.home(a).join("history"))?, "one");
    assert_eq!(fs::read_to_string(store.home(b).join("history"))?, "two");
    assert!(switch::swap(&store, a, b, pair).is_err());
    Ok(())
}

#[test]
fn mixed_contact_and_file_import_validates_every_row_before_creating_homes() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    assert!(transfer::contacts(&mut store, "one@example.invalid\nbad line").is_err());
    assert!(transfer::contacts(&mut store, "one@example.invalid----value").is_err());
    let first = tmp.0.join("first.json");
    let second = tmp.0.join("second.json");
    fs::write(&first, r#"{"email":"one@example.invalid"}"#)?;
    fs::write(&second, "{")?;
    let paths = [first, second];
    assert!(transfer::import(&mut store, &paths).is_err());
    assert!(store.accounts.is_empty());
    fs::write(
        &paths[1],
        r#"{"accounts":[{"email":"two@example.invalid","group":"新项目"}]}"#,
    )?;
    transfer::import(&mut store, &paths)?;
    transfer::contacts(&mut store, "ONE@example.invalid\nthree@example.invalid")?;
    assert!(store.instances.is_empty());
    assert_eq!(store.accounts.len(), 3);
    assert_eq!(store.accounts[1].options.group, "新项目");
    for item in &store.accounts {
        assert!(!store.home(item.id).join("auth.json").exists());
    }
    Ok(())
}

#[test]
fn removal_is_scoped_to_inactive_archived_homes_and_keeps_projects() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    let a = store.save(None, "A", None)?;
    let b = store.save(None, "B", Some(tmp.0.clone()))?;
    let (home, work) = store.prepare(store.get(a)?)?;
    fs::write(work.join("keep"), "project")?;
    fs::write(home.join("history"), "session")?;
    assert!(store.remove_archived(a, "A").is_err());
    let archive = settings::Change {
        ids: vec![a, b],
        action: settings::Action::Archive,
        value: String::new(),
    };
    store.change(&archive, &archive.targets()?)?;
    let reader = switch::cli_lock(&home)?;
    let job = switch::job_lock(&home)?;
    assert!(store.remove_archived(a, "A").is_err());
    drop(job);
    assert!(store.remove_archived(a, "A").is_err());
    drop(reader);
    assert!(store.remove_archived(a, "stale").is_err());
    fs::write(home.join("auth.json"), "unknown")?;
    assert!(store.remove_archived(a, "A").is_err());
    fs::remove_file(home.join("auth.json"))?;
    let removed = store.remove_archived(a, "A")?;
    assert!(!home.exists());
    assert_eq!(fs::read_to_string(removed.join("history"))?, "session");
    assert_eq!(fs::read_to_string(work.join("keep"))?, "project");
    assert!(store.home(b).exists());
    store.remove_archived(b, "B")?;
    drop(store);
    assert!(Store::open(&tmp.0)?.instances.is_empty());
    assert!(work.join("keep").exists());
    Ok(())
}

#[test]
fn batch_changes_are_atomic_and_archive_checks_client_locks() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    let first = store.save(None, "A", None)?;
    let second = store.save(None, "B", None)?;
    let mut req = settings::Change {
        ids: vec![first, second],
        action: settings::Action::AddTag,
        value: "项目组".into(),
    };
    let ids = req.targets()?;
    let extra = std::collections::HashSet::from([first, Uuid::new_v4()]);
    assert!(store.change(&req, &extra).is_err());
    assert!(store.get(first)?.options.tags.is_empty());
    store.change(&req, &ids)?;
    let lease = switch::cli_lock(&store.prepare_home(second)?)?;
    req.action = settings::Action::Archive;
    assert!(store.change(&req, &ids).is_err());
    assert!(!store.get(first)?.options.archived);
    drop(lease);
    let home = store.prepare_home(second)?;
    let launching = switch::desktop_lock(&home)?;
    assert!(switch::desktop_lock(&home).is_err());
    assert!(switch::desktop_lock(&store.prepare_home(first)?).is_ok());
    assert!(store.change(&req, &ids).is_err());
    assert!(!store.get(first)?.options.archived);
    let stale = store.get(first)?.options.clone();
    drop(launching);
    store.change(&req, &ids)?;
    assert!(store.configure(Some(first), "stale", None, stale).is_err());
    drop(store);
    let store = Store::open(&tmp.0)?;
    for id in ids {
        let opts = &store.get(id)?.options;
        assert_eq!(opts.tags, ["项目组"]);
        assert!(opts.archived);
    }
    Ok(())
}
