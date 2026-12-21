use super::*;

impl Fixture {
    fn active() -> Result<Self> {
        let mut f = Self::new()?;
        f.thread.as_object_mut().unwrap().extend(json!({
            "active":true,"state":"inProgress","waiting":false,"hasError":false,"completed":null,
            "error":null,"status":{"type":"active","activeFlags":[]}
        }).as_object().unwrap().clone());
        f.input["running"] = json!(true);
        f.input["activeQuit"] = json!(true);
        f.input["switchID"] = json!(Uuid::new_v4());
        f.input["targets"] = json!([f.input]);
        Ok(f)
    }

    fn switch_scan(&self, request: &Value, low: bool) -> Value {
        let mut result = match request["op"].as_str().unwrap() {
            "limits" => {
                let mut limits = Self::limits();
                if low {
                    limits["rateLimits"]["secondary"]["usedPercent"] = json!(100);
                }
                limits
            }
            "scan" => json!({"rows":[self.thread]}),
            _ => panic!("unexpected mutation {request}"),
        };
        result["bridge"] = json!(Bridge::current("test", 4, Platform::Mac));
        result
    }

    fn replace_login(&mut self) -> Result<()> {
        let file = self.root.0.join("auth.json");
        let mut data: Value = serde_json::from_slice(&fs::read(&file)?)?;
        data["tokens"]["account_id"] = json!("new-account");
        fs::write(file, serde_json::to_vec(&data)?)?;
        let proof = transfer::binding(&self.root.0)?.unwrap();
        self.input["loginKey"] = json!(catalog::identity_key(&proof.identity));
        self.input["accountId"] = json!("new-account");
        self.input["binding"] = json!(proof.stamp);
        Ok(())
    }
}

#[test]
fn pinned_close_and_verified_new_login_resume_the_interrupted_turn_once() -> Result<()> {
    let mut f = Fixture::active()?;
    let quit = |req: Value| {
        if req["op"] == "quit" {
            assert_eq!(req["activeQuit"], true);
            assert_eq!(req["targets"][0]["turn"], "original");
            assert_eq!(req["targets"][0]["state"], "inProgress");
            return Ok(json!({"quitting":true, "stopStart":1234}));
        }
        Ok(f.switch_scan(&req, true))
    };
    let receipt = f.session(&quit).quit_idle()?.unwrap();
    assert!(Receipt::load(&f.session(&quit)).is_err());
    receipt.confirm(&f.root.0, 1236)?;
    // Same account and repeated close are both forbidden.
    assert!(Receipt::load(&f.session(&quit)).is_err());
    assert!(f.session(&quit).quit_idle().is_err());
    f.replace_login()?;
    f.thread["active"] = json!(false);
    f.thread["state"] = json!("interrupted");
    f.thread["status"] = json!({"type":"notLoaded"});
    f.thread["completed"] = json!(1235);
    f.input["items"] = json!([{"id":f.thread["id"],"cwd":f.thread["cwd"]}]);
    f.input["handoff"] = json!(true);
    let sends = Cell::new(0);
    let call = |req: Value| {
        if req["op"] == "start" {
            assert_eq!(req["stop"], json!({"start":1234,"end":1236}));
            assert_eq!(req["state"], "interrupted");
            assert_eq!(req["turn"], "original");
            sends.set(sends.get() + 1);
            return Ok(json!({"started":"next"}));
        }
        let mut result = f.switch_scan(&req, false);
        if req["op"] == "limits" {
            result["accountId"] = json!("new-account");
        }
        if req["op"] == "scan" && sends.get() == 1 {
            result["rows"][0]["turn"] = json!("next");
            result["rows"][0]["state"] = json!("completed");
        }
        Ok(result)
    };
    let session = f.session(&call);
    assert_eq!(session.review()?[0]["switchInterrupted"], true);
    assert_eq!(session.act(|_| Ok(()))?["completed"], true);
    assert_eq!(sends.get(), 1);
    // Even an old persisted view with the original interrupted turn can't replay.
    sends.set(0);
    assert!(session.act(|_| panic!("duplicate claim")).is_err());
    assert_eq!(sends.get(), 0);
    Ok(())
}

#[test]
fn close_is_rejected_on_unapproved_or_changed_activities_and_legacy_bridges() -> Result<()> {
    for patch in [
        json!({"turn":"other"}),
        json!({"state":"completed"}),
        json!({"waiting":true}),
        json!({"hasError":true}),
        json!({"completed":1234}),
        json!({"status":{"type":"active","activeFlags":["waitingOnApproval"]}}),
        json!({"status":{"type":"active"}}),
        json!({"project":"new"}),
    ] {
        let mut f = Fixture::active()?;
        f.thread
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(
            f.session(&|req| Ok(f.switch_scan(&req, true)))
                .quit_idle()
                .is_err(),
            "{patch}"
        );
    }
    let mut f = Fixture::active()?;
    assert!(f
        .session(&|req| Ok(f.switch_scan(&req, false)))
        .quit_idle()
        .is_err());
    let old = |req: Value| {
        let mut v = f.switch_scan(&req, true);
        v["bridge"]["adapterRevision"] = json!(1);
        Ok(v)
    };
    assert_eq!(
        f.session(&old).quit_idle().unwrap_err().to_string(),
        INCOMPATIBLE
    );
    f.input["activeQuit"] = json!(false);
    assert!(f
        .session(&|req| Ok(f.switch_scan(&req, true)))
        .quit_idle()
        .is_err());
    Ok(())
}

#[test]
fn test_switch_bypasses_only_source_threshold_in_test_build() -> Result<()> {
    let mut f = Fixture::active()?;
    f.input["testSwitch"] = json!(true);
    let call = |req: Value| {
        if req["op"] == "quit" {
            assert_eq!(req["activeQuit"], true);
            return Ok(json!({"quitting":true,"stopStart":1234}));
        }
        Ok(f.switch_scan(&req, false))
    };
    assert_eq!(
        f.session(&call).quit_idle().is_ok(),
        cfg!(feature = "recovery-test")
    );
    f.input["binding"] = json!("wrong");
    assert!(f.session(&|_| panic!("stale binding")).quit_idle().is_err());
    Ok(())
}

#[test]
fn no_receipt_or_changed_stop_evidence_cannot_claim() -> Result<()> {
    let mut f = Fixture::active()?;
    let mut proof =
        Receipt::prepare(&f.root.0, &f.input, f.input["targets"].as_array().unwrap())?.unwrap();
    proof.stop.start = 1234;
    f.replace_login()?;
    f.thread["active"] = json!(false);
    f.thread["state"] = json!("interrupted");
    f.thread["status"] = json!({"type":"idle"});
    let denied = |f: &Fixture| {
        let call = |req: Value| {
            let mut result = f.switch_scan(&req, false);
            if req["op"] == "limits" {
                result["accountId"] = json!("new-account");
            }
            Ok(result)
        };
        assert!(f.session(&call).act(|_| panic!("unsafe claim")).is_err());
    };
    denied(&f);
    proof.confirm(&f.root.0, 1236)?;
    for patch in [
        json!({"completed":1233}),
        json!({"completed":1237}),
        json!({"hasError":true}),
        json!({"turn":"another"}),
        json!({"state":"completed"}),
        json!({"state":"cancelled"}),
    ] {
        let saved = f.thread.clone();
        f.thread
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        denied(&f);
        f.thread = saved;
    }
    f.input["switchID"] = json!(Uuid::new_v4());
    denied(&f);
    Ok(())
}

fn managed(roots: &[&Path]) -> Value {
    let mut entries =
        vec![json!({"path":{"type":"special","value":{"kind":"root"}},"access":"read"})];
    for root in roots {
        entries.push(json!({"path":{"type":"path","path":root},"access":"write"}));
    }
    for kind in ["slash_tmp", "tmpdir"] {
        entries.push(json!({"path":{"type":"special","value":{"kind":kind}},"access":"write"}));
    }
    for name in [".git", ".agents", ".codex", ".aws"] {
        for root in roots {
            entries.push(json!({"path":{"type":"path","path":root.join(name)},"access":"read","missing_path_behavior":"skip"}));
        }
    }
    json!({"type":"managed","file_system":{"type":"restricted","entries":entries},"network":"restricted"})
}

#[test]
fn only_recognize_complete_generated_directories_in_the_same_chat() {
    let home = Path::new("/instance");
    let workspace = Path::new("/workspace");
    let cwd = "/workspace/2026-12-22/new-chat";
    let id = Uuid::new_v4();
    let visual = home.join(format!("visualizations/2026/12/21/{id}"));
    let profile = managed(&[workspace, Path::new(cwd), &visual]);
    let reduce = |p: &Value| restart::after_close(p, home, cwd, id);
    assert_eq!(reduce(&profile), Some(managed(&[workspace])));
    assert!(reduce(&managed(&[Path::new(cwd)])).is_none());
    assert!(reduce(&managed(&[workspace, Path::new("/workspace/project")])).is_none());
    assert!(reduce(&managed(&[
        workspace,
        &visual.with_file_name(Uuid::new_v4().to_string())
    ]))
    .is_none());
    assert!(reduce(&managed(&[workspace, &visual, &visual])).is_none());
    let mut incomplete = managed(&[workspace, &visual]);
    incomplete["file_system"]["entries"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(reduce(&incomplete).is_none());
    let other = Path::new("/workspace/2026-12-22/new-chat/other");
    assert_eq!(
        reduce(&managed(&[workspace, Path::new(cwd), &visual, other])),
        Some(managed(&[workspace, other]))
    );
}

fn restart_after_inspection(legacy: bool) -> Result<()> {
    let mut f = Fixture::active()?;
    let id = Uuid::parse_str(f.thread["id"].as_str().unwrap())?;
    let workspace = f.root.0.join("workspace");
    let cwd = workspace.join("2026-12-22/new-chat");
    let visual = f.root.0.join(format!("visualizations/2026/12/21/{id}"));
    fs::create_dir_all(&cwd)?;
    let original = managed(&[&workspace, &cwd, &visual]);
    let base = managed(&[&workspace]);
    let db = Connection::open(f.root.0.join("state_5.sqlite"))?;
    db.execute(
        "UPDATE threads SET cwd=?1, sandbox_policy=?2",
        params![cwd.to_str(), original.to_string()],
    )?;
    f.thread["cwd"] = json!(cwd);
    f.thread["project"] = Value::Null;
    let row = inspect(&f.root.0, id, &f.thread, &cwd)?;
    for key in ["cwd", "project", "desktopContext", "policyContext"] {
        f.input[key] = row[key].clone();
    }
    f.input["targets"] = json!([f.input]);
    let quit = |req: Value| {
        if req["op"] == "quit" {
            return Ok(json!({"quitting":true, "stopStart":1234}));
        }
        Ok(f.switch_scan(&req, true))
    };
    let mut receipt = f.session(&quit).quit_idle()?.unwrap();
    if legacy {
        let mut old = serde_json::to_value(receipt)?;
        old.as_object_mut().unwrap().remove("after_close");
        receipt = serde_json::from_value(old)?;
    }
    receipt.confirm(&f.root.0, 1236)?;
    f.replace_login()?;
    f.thread["active"] = json!(false);
    f.thread["state"] = json!("interrupted");
    f.thread["status"] = json!({"type":"notLoaded"});
    f.thread["completed"] = json!(1235);
    f.input["items"] = json!([{"id":id,"cwd":cwd}]);
    f.input["handoff"] = json!(true);
    let sends = Cell::new(0);
    let call = |req: Value| {
        if req["op"] == "start" {
            assert_eq!(req["turn"], "original");
            assert!(req["project"].is_null());
            assert_eq!(req["approval"], "on-request");
            assert_eq!(req["sandboxes"], json!(["readonly", "workspacewrite"]));
            sends.set(sends.get() + 1);
            return Ok(json!({"started":"next"}));
        }
        let mut result = f.switch_scan(&req, false);
        if req["op"] == "limits" {
            result["accountId"] = json!("new-account");
        }
        if req["op"] == "scan" && sends.get() == 1 {
            result["rows"][0]["turn"] = json!("next");
            result["rows"][0]["state"] = json!("completed");
        }
        Ok(result)
    };
    let session = f.session(&call);
    // The original policy still matches during watch-turn. Desktop applies
    // its base settings before continue-turn, after the first inspection.
    assert_eq!(session.review()?[0]["switchInterrupted"], true);
    let apply = |profile: &Value| -> Result<()> {
        db.execute(
            "UPDATE threads SET sandbox_policy=?1, approval_mode='on-request',model='test'",
            [profile.to_string()],
        )?;
        Ok(())
    };
    let denied = || -> Result<()> {
        assert!(session.act(|_| panic!("unexpected claim")).is_err());
        assert_eq!(sends.get(), 0);
        assert!(!f
            .root
            .0
            .join(".dock-recovery")
            .join(f.input["turn"].as_str().unwrap())
            .exists());
        Ok(())
    };
    apply(&base)?;
    if legacy {
        denied()?;
        let context = |turn: &str, profile: &Value| -> Result<()> {
            let line = json!({"type":"turn_context","payload":{"turn_id":turn,"cwd":cwd,
                "model":"test","approval_policy":"on-request","permission_profile":profile}});
            fs::write(f.thread["path"].as_str().unwrap(), format!("{line}\n"))?;
            Ok(())
        };
        context("different", &original)?;
        denied()?;
        context("original", &managed(&[&workspace, &visual]))?;
        denied()?;
        context("original", &original)?;
    }
    fs::create_dir(cwd.join(".git"))?;
    denied()?;
    fs::remove_dir(cwd.join(".git"))?;
    db.execute("UPDATE threads SET approval_mode='never'", [])?;
    denied()?;
    db.execute(
        "UPDATE threads SET approval_mode='on-request', model='different'",
        [],
    )?;
    denied()?;
    let mut network = base.clone();
    network["network"] = json!("enabled");
    let mut modified = base.clone();
    modified["file_system"]["entries"][4]["access"] = json!("write");
    for invalid in [
        network,
        modified,
        managed(&[&workspace, &cwd.join("additional")]),
        json!({"type":"disabled"}),
    ] {
        apply(&invalid)?;
        assert_eq!(session.review().unwrap_err().to_string(), POLICY_CHANGED);
        denied()?;
    }
    apply(&base)?;
    let observed = session.review()?;
    assert_eq!(observed[0]["policyContext"], f.input["policyContext"]);
    assert_eq!(observed[0]["switchInterrupted"], true);
    assert_eq!(session.act(|_| Ok(()))?["completed"], true);
    assert_eq!(sends.get(), 1);
    sends.set(0);
    assert!(session.act(|_| panic!("duplicate claim")).is_err());
    assert_eq!(sends.get(), 0);
    assert_eq!(session.review()?[0]["sent"], true);
    Ok(())
}

#[test]
fn new_stop_accepts_only_pinned_restart_settings_once() -> Result<()> {
    restart_after_inspection(false)
}

#[test]
fn old_stop_requires_authenticated_original_turn_context() -> Result<()> {
    restart_after_inspection(true)
}
