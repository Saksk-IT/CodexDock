use super::{storage::Store, switch, tests::Sandbox, transfer};
use anyhow::Result;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;
use std::fs;
use uuid::Uuid;

fn token(name: &str, access: &str) -> serde_json::Value {
    let claims =
        URL_SAFE_NO_PAD.encode(json!({"email":format!("{name}@example.invalid")}).to_string());
    json!({"tokens":{"account_id":name,"id_token":format!("demo.{claims}.example"),"access_token":access}})
}

#[test]
fn legacy_sidebar_is_split_once_without_moving_projects_or_sessions() -> Result<()> {
    let root = Sandbox::new();
    let store = Store::open(&root.0)?;
    let ids = [
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    ];
    let db = root.0.join("Library/Application Support/CodexDock");
    let list = json!([
        {"id":ids[0],"name":"codex"},{"id":ids[1],"name":"codex 2"},
        {"id":ids[2],"name":"example@example.invalid","options":{"tags":["work"]}},
        {"id":ids[3],"name":"from-file"}]);
    let path = db.join("instances.json");
    fs::write(&path, list.to_string())?;
    let home = store.prepare_home(ids[3])?;
    fs::write(home.join("auth.json"), token("demo", "import").to_string())?;
    drop(store);
    let store = Store::open(&root.0)?;
    assert_eq!(store.instances.len(), 2);
    assert_eq!(store.accounts.len(), 2);
    assert_eq!(store.home(ids[3]), home);
    assert_eq!(store.account(ids[2])?.options.tags, ["work"]);
    assert_eq!(
        fs::read_to_string(db.join("instances.before-v2.json"))?,
        list.to_string()
    );
    drop(store);
    let mut store = Store::open(&root.0)?;
    assert_eq!(store.accounts.len(), 2);
    store.classify(ids[2], None)?;
    assert!(store.get(ids[2]).is_ok());
    store.classify(ids[2], Some("another@example.invalid"))?;
    assert_eq!(store.instances.len(), 2);
    Ok(())
}

#[test]
fn contacts_import_and_binding_roundtrip_preserve_live_tokens_and_instance_history() -> Result<()> {
    let root = Sandbox::new();
    let mut store = Store::open(&root.0)?;
    let a = store.save_account(None, "alias", "first@example.invalid", Default::default())?;
    assert!(store.instances.is_empty());
    assert!(!store.home(a).exists());
    let file = root.0.join("fixtures.json");
    fs::write(
        &file,
        json!([token("first", "test1"), token("second", "test2")]).to_string(),
    )?;
    transfer::import(&mut store, &[file])?;
    assert_eq!(store.accounts.len(), 2);
    assert!(store.instances.is_empty());
    assert!(store.get(a).is_err());
    let b = store.accounts[1].id;
    let unit = store.save(None, "alias", None)?;
    let second = store.save(None, "other", None)?;
    let home = store.prepare_home(unit)?;
    fs::create_dir(home.join("sessions"))?;
    fs::write(home.join("sessions/keep"), "history")?;
    let proof = |s: &Store, id| transfer::binding(&s.home(id)).unwrap().unwrap().stamp;
    let req = json!({"account":a,"second":proof(&store,a)});
    switch::bind(&store, unit, &req)?;
    drop(store);
    let store = Store::open(&root.0)?;
    assert_eq!(store.account(a)?.owner, Some(unit));
    assert!(switch::bind(&store, second, &req).is_err());
    let stale = proof(&store, unit);
    fs::write(
        home.join("auth.json"),
        token("first", "refreshed").to_string(),
    )?;
    assert!(switch::bind(&store, unit, &json!({"unbind":true,"first":stale})).is_err());
    let change = json!({"first":proof(&store,unit),"account":b,"second":proof(&store,b)});
    let guard = switch::job_lock(&home)?;
    assert!(switch::preflight(&store, unit, &change).is_err());
    assert!(switch::bind(&store, unit, &change).is_err());
    drop(guard);
    let active_cli = switch::cli_lock(&home)?;
    assert!(switch::preflight(&store, unit, &change).is_err());
    let blocked = switch::bind(&store, unit, &change).unwrap_err().to_string();
    assert!(blocked.contains("终端") && !blocked.contains("would block"));
    assert_eq!(change["first"], proof(&store, unit));
    assert_eq!(change["second"], proof(&store, b));
    drop(active_cli);
    switch::preflight(&store, unit, &change)?;
    assert_eq!(change["first"], proof(&store, unit));
    assert_eq!(change["second"], proof(&store, b));
    let mut invalid = change.clone();
    invalid["second"] = json!("different");
    assert!(switch::preflight(&store, unit, &invalid).is_err());
    let marker = home.join("desktop/SingletonLock");
    fs::write(&marker, "busy")?;
    assert!(switch::bind(&store, unit, &change).is_err());
    assert_eq!(change["first"], proof(&store, unit));
    fs::remove_file(marker)?;
    switch::bind(&store, unit, &change)?;
    drop(store);
    let store = Store::open(&root.0)?;
    assert!(store.account(a)?.owner.is_none());
    assert!(fs::read_to_string(store.home(a).join("auth.json"))?.contains("refreshed"));
    assert_eq!(store.account(b)?.owner, Some(unit));
    let back = json!({"first":proof(&store,unit),"account":a,"second":proof(&store,a)});
    switch::bind(&store, unit, &back)?;
    drop(store);
    let store = Store::open(&root.0)?;
    assert_eq!(store.account(a)?.owner, Some(unit));
    assert!(store.account(b)?.owner.is_none());
    assert_eq!(change["first"], proof(&store, unit));
    assert_eq!(change["second"], proof(&store, b));
    assert_eq!(fs::read_to_string(home.join("sessions/keep"))?, "history");
    switch::bind(
        &store,
        unit,
        &json!({"unbind":true,"first":proof(&store,unit)}),
    )?;
    drop(store);
    let store = Store::open(&root.0)?;
    assert!(!home.join("auth.json").exists());
    assert_eq!(fs::read_to_string(home.join("sessions/keep"))?, "history");
    assert!(store.account(a)?.owner.is_none());
    assert!(store.account(b)?.owner.is_none());
    assert!(store
        .accounts
        .iter()
        .all(|a| store.home(a.id).join("auth.json").is_file()));
    assert_eq!(store.instances.len(), 2);
    let out = root.0.join("selected.json");
    assert!(transfer::export(&store, &[unit], None, true, &out).is_err());
    fs::write(
        store.home(a).join("auth.json"),
        token("unexpected", "another").to_string(),
    )?;
    assert!(transfer::export(&store, &[a], None, true, &out).is_err());
    assert!(!out.exists());
    transfer::export(&store, &[b], None, true, &out)?;
    assert!(fs::read_to_string(&out)?.contains("second@example.invalid"));
    Ok(())
}
