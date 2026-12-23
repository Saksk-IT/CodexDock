use super::*;
use crate::{store::Store, tests::Sandbox};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

const ROW: &str = r#"{
    "email": "Demo@example.com", "type": "codex",
    "account_id": "team-a", "last_refresh": "2026-03-21T07:12:59.222Z",
    "expired":"2026-03-22T07:12:59.000Z", "id_token":"fixture-id",
    "access_token":"fixture-access","refresh_token":"fixture-refresh",
    "tags":["主力","实验"],"account_name":"工作", "group":"分组",
    "account_structure":"personal", "account_note":"测试备注",
    "plan_type":"Plus","subscription_active_until":"2027-02-01T20:15:00Z",
    "account_password":"example-secret","two_factor_secret":"example-factor",
    "phone_number":"example-contact","mail_url":"https://example.invalid/",
    "codex_fingerprint_mode":"default","extension":{"a":1}
}"#;

fn backup(a: &Account, root: &Path, sensitive: bool) -> Value {
    let bytes = export(&[a], root, sensitive).unwrap();
    let mut rows: Vec<Value> = serde_json::from_slice(&bytes).unwrap();
    rows.remove(0)
}

#[test]
fn login_candidate_requires_matching_workspace_and_complete_response() {
    let mut account = crate::tests::account(0);
    account.workspace.account_id = Some("team-a".to_owned());
    let token = |workspace: &str| {
        let claims = json!({"email":account.contact.email, "https://api.openai.com/auth":{"chatgpt_account_id":workspace}});
        format!("test.{}.token", URL_SAFE_NO_PAD.encode(claims.to_string()))
    };
    let mut response = json!({"id_token": token("team-a"), "access_token": token("team-a"), "refresh_token":"fixture"});
    assert!(login_candidate(&account, &response).is_ok());
    response["access_token"] = json!(token("team-b"));
    assert!(login_candidate(&account, &response).is_err());
    response["id_token"] = json!(token("team-b"));
    assert!(login_candidate(&account, &response).is_err());
    response["access_token"] = json!(token("team-a"));
    response["id_token"] = json!(token("team-a"));
    response["refresh_token"] = Value::Null;
    assert!(login_candidate(&account, &response).is_err());
}

#[test]
fn text_private_fields_survive_restart_without_authorizing_or_leaking() {
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let mut m = db.read().unwrap();
    let rows = parse_text("\u{feff}one+alias@example.com----P@ss# &!----ABCD2345EFGH6789\r\n\r\nother@example.com\none+alias@example.com").unwrap();
    assert_eq!(import(&mut m, rows, &t.0).unwrap(), (2, 0));
    db.save(&m).unwrap();
    drop(db);
    let mut m = Store::open(&t.0).unwrap().read().unwrap();
    let a = &m.accounts[0];
    assert_eq!(a.access, Access::Pending);
    assert!(!a.can_verify() && !t.0.join("profiles").exists());
    for pass in [false, true] {
        for code in [false, true] {
            let bytes = export_selection(&[a], &t.0, [false, pass, code]).unwrap();
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value[0]["account_password"].is_string(), pass);
            assert_eq!(value[0]["two_factor_secret"].is_string(), code);
        }
    }
    let mut candidates =
        parse_text("other@example.com\nnews@example.com\nnews@example.com").unwrap();
    assert_eq!(retain_new(&mut candidates, &m), 2);
    assert_eq!(candidates.len(), 1);
    for raw in [
        fs::read(t.0.join("codexdock.sqlite3")).unwrap(),
        export(&[a], &t.0, false).unwrap().to_vec(),
    ] {
        for secret in ["P@ss# &!", "ABCD2345EFGH6789"] {
            assert!(!raw.windows(secret.len()).any(|s| s == secret.as_bytes()));
        }
    }
    let private = backup(a, &t.0, true);
    assert_eq!(private["account_password"], "P@ss# &!");
    assert_eq!(private["two_factor_secret"], "ABCD2345EFGH6789");
    let replacement = parse_text("ONE+alias@example.com----new----\r\nFICTIONALKEY2345").unwrap();
    assert_eq!(import(&mut m, replacement, &t.0).unwrap(), (0, 1));
    assert_eq!(
        backup(&m.accounts[0], &t.0, true)["account_password"],
        "new"
    );
    for row in [
        "x@example.com----private",
        "x@example.com----private----",
        "x@example.com--------private",
        "x@example.com----private----a----b",
    ] {
        let error = parse_text(&format!("ok@example.com\n{row}"))
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("第 2 行") && !error.contains("private"));
    }
}

#[test]
fn original_fields_survive_restart_and_selective_export() {
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let mut m = db.read().unwrap();
    assert_eq!(
        import(&mut m, parse_backup(ROW).unwrap(), &t.0).unwrap(),
        (1, 0)
    );
    db.save(&m).unwrap();
    drop(db);
    assert!(!t.0.join("profiles").exists());
    let on_disk = fs::read(t.0.join("codexdock.sqlite3")).unwrap();
    for needle in [
        "fixture-id",
        "fixture-access",
        "fixture-refresh",
        "example-secret",
        "example-factor",
    ] {
        assert!(!on_disk
            .windows(needle.len())
            .any(|window| window == needle.as_bytes()));
    }
    let mut m = Store::open(&t.0).unwrap().read().unwrap();
    assert_eq!(
        import(&mut m, parse_backup(ROW).unwrap(), &t.0).unwrap(),
        (0, 0)
    );
    let a = &mut m.accounts[0];
    assert_eq!(a.access, Access::Imported);
    assert!(!a.active());
    assert!(a.can_verify());
    assert_eq!(a.workspace.account_id.as_deref(), Some("team-a"));
    assert_eq!(a.contact.until, "2027-02-01");
    let full = backup(a, &t.0, true);
    assert_eq!(full, serde_json::from_str::<Value>(ROW).unwrap());
    let standard = backup(a, &t.0, false);
    assert_eq!(standard["access_token"], "fixture-access");
    assert_eq!(standard["group"], "分组");
    for key in [
        "authorization_status",
        "account_password",
        "account_note",
        "two_factor_secret",
        "phone_number",
        "mail_url",
        "extension",
    ] {
        assert!(standard.get(key).is_none());
    }
    assert!(!format!("{a:?}").contains("fixture-refresh"));
    let mut swapped = a.clone();
    swapped.id = new_id();
    assert!(Fields::load(&swapped).is_err());
    a.contact.tags = vec!["新版".into()];
    a.contact.alias.clear();
    a.contact.until = "2030-01-01".into();
    let edited = backup(a, &t.0, true);
    assert_eq!(edited["tags"], json!(["新版"]));
    assert!(edited.get("account_name").is_none());
    assert_eq!(edited["subscription_active_until"], "2030-01-01");
}

#[test]
fn profile_handoff_never_replays_an_older_export() {
    let t = Sandbox::new();
    let mut m = Model::fresh();
    import(&mut m, parse_backup(ROW).unwrap(), &t.0).unwrap();
    let a = &mut m.accounts[0];
    assert!(prepare_profile(a, &t.0).unwrap());
    let path = a.home(&t.0).join("auth.json");
    assert!(!t.0.join("auth.json").exists());
    let mut official: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(official["auth_mode"], "chatgpt");
    assert_eq!(official["tokens"]["account_id"], "team-a");
    assert_eq!(official["tokens"]["refresh_token"], "fixture-refresh");
    assert!(official.get("mail_url").is_none());
    assert!(Fields::load(a).unwrap().session.is_none());
    official["tokens"]["refresh_token"] = json!("rotated");
    official["last_refresh"] = json!("2026-05-01T10:00:00Z");
    write_atomic(&path, &serde_json::to_vec(&official).unwrap()).unwrap();
    a.access = Access::Verified;
    let mut db = Store::open(&t.0).unwrap();
    db.save(&m).unwrap();
    db.bind(&t.0, &mut m, 0, Some(0), true).unwrap();
    let path = m.units[0].home(&t.0).join("auth.json");
    assert_eq!(
        import(&mut m, parse_backup(ROW).unwrap(), &t.0).unwrap(),
        (0, 0)
    );
    assert_eq!(m.owner(0), Some(0));
    assert!(!prepare_profile(&mut m.accounts[0], &t.0).unwrap());
    assert_eq!(
        backup(&m.accounts[0], &t.0, true)["refresh_token"],
        "rotated"
    );
    official["tokens"]["account_id"] = json!("unrelated");
    write_atomic(&path, &serde_json::to_vec(&official).unwrap()).unwrap();
    assert!(export(&[&m.accounts[0]], &t.0, false).is_err());
    assert!(sync_profile_identity(&mut m.accounts[0], path.parent().unwrap()).is_err());
}

#[test]
fn lost_profile_cannot_silently_turn_into_pending_export() {
    let t = Sandbox::new();
    let mut m = Model::fresh();
    import(&mut m, parse_backup(ROW).unwrap(), &t.0).unwrap();
    let a = &mut m.accounts[0];
    prepare_profile(a, &t.0).unwrap();
    fs::remove_file(a.home(&t.0).join("auth.json")).unwrap();
    for state in [
        Access::Imported,
        Access::Verified,
        Access::Offline,
        Access::Reauthorize,
    ] {
        a.access = state;
        assert!(export(&[a], &t.0, true).is_err());
    }
}

#[test]
fn quality_time_tracks_local_tag_changes_without_guessing_import_dates() {
    let t = Sandbox::new();
    let mut m = Model::fresh();
    let tagged = r#"{"email":"test@example.com","tags":["降智"]}"#;
    let untagged = r#"{"email":"test@example.com","tags":["备用"]}"#;
    import(&mut m, parse_backup(tagged).unwrap(), &t.0).unwrap();
    let a = &mut m.accounts[0];
    assert!(a.low_quality() && a.low_quality_at.is_none());
    let mut contact = a.contact.clone();
    contact.alias = "Demo".into();
    a.edit_contact(contact.clone());
    assert!(a.low_quality_at.is_none());
    contact.tags.clear();
    a.edit_contact(contact.clone());
    contact.tags.push("降智".into());
    let before = crate::model::now();
    a.edit_contact(contact.clone());
    assert!((before..=crate::model::now()).contains(&a.low_quality_at.unwrap()));
    a.low_quality_at = Some(123);
    contact.note = "更新备注".into();
    a.edit_contact(contact.clone());
    assert_eq!(a.low_quality_at, Some(123));
    contact.tags.clear();
    a.edit_contact(contact.clone());
    assert!(a.low_quality_at.is_none());
    contact.tags.push("降智".into());
    a.edit_contact(contact);
    let marked_at = a.low_quality_at.unwrap();
    assert!((before..=crate::model::now()).contains(&marked_at));
    import(&mut m, parse_backup(tagged).unwrap(), &t.0).unwrap();
    assert_eq!(m.accounts[0].low_quality_at, Some(marked_at));
    import(&mut m, parse_backup(untagged).unwrap(), &t.0).unwrap();
    assert!(!m.accounts[0].low_quality() && m.accounts[0].low_quality_at.is_none());
    import(&mut m, parse_backup(tagged).unwrap(), &t.0).unwrap();
    assert!(m.accounts[0].low_quality() && m.accounts[0].low_quality_at.is_none());
}

#[test]
fn multiple_workspaces_one_instance_and_atomic_updates() {
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let mut m = Model::fresh();
    let pending = r#"{"email":"demo@example.com","authorization_status":"pending"}"#;
    import(&mut m, parse_backup(pending).unwrap(), &t.0).unwrap();
    let id = m.accounts[0].id.clone();
    let list = format!("[{ROW},{}]", ROW.replace("team-a", "team-b"));
    assert_eq!(
        import(&mut m, parse_backup(&list).unwrap(), &t.0).unwrap(),
        (1, 1)
    );
    assert_eq!(m.accounts[0].id, id);
    assert_ne!(m.account_label(0), m.account_label(1));
    assert_eq!(
        import(&mut m, parse_backup(&list).unwrap(), &t.0).unwrap(),
        (0, 0)
    );
    for a in &mut m.accounts {
        a.access = Access::Verified;
        a.uid = Some("fixture-user".into());
    }
    m.assign(0, Some(1)).unwrap();
    assert!(m.assign(1, Some(0)).is_err());
    assert_eq!(m.identity_owner(0), Some(0));
    m.units[0].profile.last_pid = Some(12);
    db.save(&m).unwrap();
    let mut saved = db.read().unwrap();
    assert_eq!(saved.accounts.len(), 2);
    assert_eq!(saved.owner(1), Some(0));
    let changed = format!(
        r#"[{{"email":"new@example.com"}},{}]"#,
        ROW.replace("team-a", "team-b")
            .replace("fixture-id", "replacement")
    );
    assert!(import(&mut saved, parse_backup(&changed).unwrap(), &t.0).is_err());
    assert_eq!(saved.accounts.len(), 2);
    assert_eq!(saved.accounts[1].access, Access::Verified);
}

fn fixture_token(claims: Value) -> String {
    format!(
        "test.{}.fixture",
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}

#[test]
fn only_refresh_a_due_managed_session() {
    for (age, managed, due) in [
        (3600, true, false),
        (60, true, true),
        (-5, true, true),
        (-5, false, false),
    ] {
        let t = Sandbox::new();
        let mut m = Model::fresh();
        let mut row = json!({
            "email":"test@example.com",
            "access_token":fixture_token(json!({"exp":crate::model::now()+age})),
            "id_token":fixture_token(json!({"exp":0})),
        });
        if managed {
            row["refresh_token"] = json!("fixture");
        }
        import(&mut m, parse_backup(&row.to_string()).unwrap(), &t.0).unwrap();
        assert!(!refresh_due(&m.accounts[0], &t.0).unwrap());
        prepare_profile(&mut m.accounts[0], &t.0).unwrap();
        assert_eq!(refresh_due(&m.accounts[0], &t.0).unwrap(), due);
    }
}

#[test]
fn official_nested_format_and_untrusted_claims() {
    let id = fixture_token(
        json!({"email":"example@example.com", "https://api.openai.com/auth":{
            "chatgpt_plan_type":"Plus","chatgpt_account_id":"team-123","organization_id":"org"
        }}),
    );
    let mut value = json!({"type":"codex","OPENAI_API_KEY":null,"tokens":{
        "id_token": id,"access_token":fixture_token(json!({"exp":1800000000})), "refresh_token":"test"
    }});
    let mut m = Model::fresh();
    let t = Sandbox::new();
    import(&mut m, parse_backup(&value.to_string()).unwrap(), &t.0).unwrap();
    let a = &m.accounts[0];
    assert_eq!(a.contact.email, "example@example.com");
    assert_eq!(a.contact.plan, "Plus");
    assert_eq!(a.access, Access::Imported);
    let out = backup(a, &t.0, false);
    assert_eq!(out["account_id"], "team-123");
    assert_eq!(out["organization_id"], "org");
    assert_eq!(out["id_token"], id);
    assert_eq!(out["expired"], "2027-01-15T08:00:00.000Z");
    value["email"] = json!("another@example.com");
    assert!(parse_backup(&value.to_string()).is_err());
}

#[test]
fn aliases_bom_lines_legacy_and_failed_rows() {
    let input = "\u{feff}{\"accountName\":\"Project\",\"email\":\"Dev1@example.com\",\"tags\":[\"test\",\"qa\"],\"folder_name\":\"Lab\",\"notes\":\"abc\"}\n{\"account_email\":\"Dev2@example.com\",\"account_structure\":\"personal\"}";
    let rows = parse_backup(input).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].contact.alias, "Project");
    assert_eq!(rows[0].contact.tags, ["test", "qa"]);
    assert_eq!(rows[0].contact.note, "abc");
    assert_eq!(rows[0].contact.group, "Lab");
    assert_eq!(rows[1].contact.structure, "personal");
    let legacy = parse_backup(r#"{"version":1,"accounts":[{"email":"old@example.com","displayName":"旧账号","validUntil":"2027-01-01"}]}"#).unwrap();
    assert_eq!(legacy[0].contact.alias, "旧账号");
    assert_eq!(legacy[0].contact.until, "2027-01-01");
    for bad in [
        "\u{feff}",
        "[]",
        r#"{"email":"test@example.com","auth_mode":"apikey"}"#,
        r#"{"email":"test@example.com","OPENAI_API_KEY":"fixture"}"#,
        r#"{"email":"test@example.com","id_token":"missing-access"}"#,
        r#"[{"email":"first@example.com"},{"type":"codex"}]"#,
    ] {
        assert!(parse_backup(bad).is_err());
    }
}

#[test]
#[ignore = "needs Node with TypeScript support and the pinned Cockpit Tools source tree"]
fn cockpit_tools_actual_exporter_roundtrip() {
    let script = r#"
      import { transformCodexExportJson as encode } from './.reference/cockpit-tools/src/utils/codexExportFormats.ts';
      const fixture = claims => 'fixture.'+Buffer.from(JSON.stringify(claims)).toString('base64url')+'.test';
      const items = ['one','two'].map((id,i) => ({
        id, email:id+'@example.com', account_name:'样本 '+id,
        tokens:{
          id_token:i ? fixture({email:id+'@example.com','https://api.openai.com/auth':{
            chatgpt_plan_type:'team',chatgpt_account_id:'space-'+id,organization_id:'org-'+id,
            chatgpt_subscription_active_until:'2028-05-06T12:00:00Z'
          }}) : 'fixture-id-'+id,
          access_token:i ? fixture({exp:1893456000}) : 'fixture-access-'+id,
          refresh_token:'fixture-refresh-'+id
        },
        token_updated_at:1700000000+i,account_id:'space-'+id,
        account_structure:'personal',tags:['demo','标签'],account_note:'note-'+id,
        account_password:'example-only',two_factor_secret:'example-only',
        phone_number:'example-only',mail_url:'https://example.invalid/'
      }));
      console.log(encode(JSON.stringify(items),'cockpit_tools',
        {includeSensitiveNotes:true,accountGroupNames:{one:'Team',two:'Lab'}}));
    "#;
    let out = std::process::Command::new("node")
        .args(["--input-type=module", "-e", script])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let t = Sandbox::new();
    let mut db = Store::open(&t.0).unwrap();
    let path = t.0.join("codex_accounts_fixture.json");
    fs::write(&path, &out.stdout).unwrap();
    let mut m = db.read().unwrap();
    assert_eq!(
        import(&mut m, read_file(&path).unwrap(), &t.0).unwrap(),
        (2, 0)
    );
    db.save(&m).unwrap();
    drop(db);
    let mut m = Store::open(&t.0).unwrap().read().unwrap();
    assert!(m.accounts.iter().all(|a| a.access == Access::Imported));
    assert_eq!(m.accounts[1].contact.plan, "team");
    assert_eq!(
        m.accounts[1].workspace.organization_id.as_deref(),
        Some("org-two")
    );
    assert!(!m.accounts[1].contact.until.is_empty());
    let bytes = export(&m.accounts.iter().collect::<Vec<_>>(), &t.0, true).unwrap();
    let original = serde_json::from_slice::<Value>(&out.stdout).unwrap();
    let roundtrip = serde_json::from_slice::<Value>(&bytes).unwrap();
    assert_eq!(original, roundtrip);
    for row in roundtrip.as_array().unwrap() {
        assert!(extract_codex_tokens_from_value(row).is_some());
    }
    assert_eq!(fs::read(path).unwrap(), out.stdout);
    assert!(!t.0.join("profiles").exists());
    let a = &mut m.accounts[1];
    prepare_profile(a, &t.0).unwrap();
    assert_eq!(backup(a, &t.0, true), original[1]);
    a.contact.until = "2029-04-01".into();
    assert_eq!(
        backup(a, &t.0, true)["subscription_active_until"],
        "2029-04-01"
    );
    let path = a.home(&t.0).join("auth.json");
    let mut rotated: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    rotated["tokens"]["id_token"] = json!(fixture_token(json!({"email":a.contact.email})));
    write_atomic(&path, &serde_json::to_vec(&rotated).unwrap()).unwrap();
    let preserved = backup(a, &t.0, true);
    assert_eq!(preserved["organization_id"], "org-two");
    assert_eq!(preserved["plan_type"], "team");
}
