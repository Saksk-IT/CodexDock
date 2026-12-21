use super::*;
use crate::macos::tests::Sandbox;
use rusqlite::{params, Connection};
mod active;
use std::{
    cell::{Cell, RefCell},
    fs,
};

struct Fixture {
    root: Sandbox,
    thread: Value,
    input: Value,
}

impl Fixture {
    fn new() -> Result<Self> {
        let root = Sandbox::new();
        let home = &root.0;
        let id = Uuid::new_v4();
        fs::create_dir(home.join("sessions"))?;
        let path = home.join("sessions").join(format!("rollout-{id}.jsonl"));
        fs::write(&path, [])?;
        let email = "unit@example.invalid";
        let account = "fixture-account";
        use base64::Engine;
        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(json!({"email":email}).to_string());
        fs::write(home.join("auth.json"),json!({"tokens":{"id_token":format!("test.{claims}.test"),"access_token":"fixture","account_id":account}}).to_string())?;
        let proof = transfer::binding(home)?.unwrap();
        let db = Connection::open(home.join("state_5.sqlite"))?;
        db.execute_batch("CREATE TABLE threads (id, cwd, rollout_path, approval_mode, sandbox_policy, model, archived, source, originator, model_provider, thread_source, attached_thread_parent_id, agent_nickname, agent_role, updated_at)")?;
        db.execute("INSERT INTO threads VALUES (?1,?2,?3,'on-request',?4,'test',0,'vscode','Codex Desktop','openai','user',NULL,NULL,NULL,1234)",
            params![id.to_string(),home.to_str(),path.to_str(),r#"{"type":"workspace-write"}"#])?;
        let thread = json!({"id":id,"cwd":home,"path":path,"local":true,"ephemeral":false,"source":"vscode",
            "originator":"Codex Desktop","modelProvider":"openai","model":"test","project":"project",
            "status":{"type":"notLoaded"},"active":false,"turn":"original","state":"failed",
            "error":"usageLimitExceeded","completed":1234,"updatedAt":1234});
        let mut input = inspect(home, id, &thread, home)?;
        input.as_object_mut().unwrap().extend(json!({"email":email,"accountId":account,"binding":proof.stamp,
            "loginKey":catalog::identity_key(&proof.identity),"prompt":"继续测试","short":5,"week":10}).as_object().unwrap().clone());
        Ok(Self {
            root,
            thread,
            input,
        })
    }

    fn session<'a>(&'a self, call: &'a dyn Fn(Value) -> Result<Value>) -> Session<'a> {
        Session {
            home: &self.root.0,
            input: &self.input,
            proof: transfer::binding(&self.root.0).unwrap().unwrap(),
            call,
            control: &|| Ok(()),
        }
    }

    fn limits() -> Value {
        json!({"accountId":"fixture-account","rateLimits":{"secondary":{"windowDurationMins":300,"usedPercent":0},"primary":{"windowDurationMins":10080,"usedPercent":20}}})
    }
}

#[test]
fn original_window_owns_turn_and_progress_including_approval() -> Result<()> {
    let f = Fixture::new()?;
    let sends = Cell::new(0);
    let mut running = f.thread.clone();
    running["turn"] = json!("resumed");
    running["state"] = json!("inProgress");
    running["active"] = json!(true);
    let mut waiting = running.clone();
    waiting["waiting"] = json!(true);
    let mut completed = running.clone();
    completed["state"] = json!("completed");
    completed["active"] = json!(false);
    // The first lookup after the receipt can still show the failed turn.
    let replies = RefCell::new(vec![
        completed,
        waiting,
        running,
        f.thread.clone(),
        f.thread.clone(),
    ]);
    let call = |req: Value| -> Result<Value> {
        assert_eq!(req["workspace"], "fixture-account");
        assert_eq!(req["platform"], "macos");
        match req["op"].as_str().unwrap() {
            "limits" => Ok(Fixture::limits()),
            "scan" => {
                assert_eq!(req["ids"], json!([f.thread["id"]]));
                assert_eq!(req["only"], true);
                Ok(
                    json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[replies.borrow_mut().pop().unwrap()]}),
                )
            }
            "start" => {
                assert_eq!(req["id"], f.thread["id"]);
                assert_eq!(req["cwd"], f.thread["cwd"]);
                assert_eq!(req["project"], "project");
                assert_eq!(req["turn"], "original");
                assert_eq!(req["prompt"], "继续测试");
                assert_eq!(req["approval"], "on-request");
                assert!(f
                    .root
                    .0
                    .join(".dock-recovery")
                    .join(f.input["turn"].as_str().unwrap())
                    .is_file());
                sends.set(sends.get() + 1);
                Ok(json!({"started":"resumed"}))
            }
            _ => panic!("unexpected operation"),
        }
    };
    let mut phases = vec![];
    let result = f.session(&call).act(|phase| {
        phases.push(phase.to_owned());
        Ok(())
    })?;
    assert_eq!(phases, ["sent", "accepted", "running", "waiting"]);
    assert_eq!(result, json!({"id":f.input["id"],"completed":true}));
    assert_eq!(sends.get(), 1);
    Ok(())
}

#[test]
fn only_preclaim_disconnects_can_be_deferred() -> Result<()> {
    for when in ["limits", "scan", "start", "observe", "project_after_start"] {
        let f = Fixture::new()?;
        let started = Cell::new(false);
        let call = |req: Value| match req["op"].as_str().unwrap() {
            "limits" if when == "limits" => bail!("[quota_read_timeout] 模拟超时"),
            "limits" => Ok(Fixture::limits()),
            "scan" if started.get() && when == "project_after_start" => {
                let mut row = f.thread.clone();
                row["project"] = json!("replaced");
                Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[row]}))
            }
            "scan" if when == "scan" || started.get() => bail!("[bridge_disconnected] 模拟断线"),
            "scan" => {
                Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[f.thread]}))
            }
            "start" => {
                assert!(!started.replace(true));
                if when == "start" {
                    bail!("[bridge_disconnected] 模拟回执丢失");
                }
                Ok(json!({"started":"new"}))
            }
            _ => panic!("unexpected request"),
        };
        let error = f.session(&call).act(|_| Ok(())).unwrap_err();
        let after_claim = matches!(when, "start" | "observe" | "project_after_start");
        assert_eq!(started.get(), after_claim);
        assert_eq!(f.root.0.join(".dock-recovery").exists(), after_claim);
        assert_eq!(
            codexdock_core::diagnostics::journal_category(&error.to_string()),
            if after_claim {
                "dispatch_unconfirmed"
            } else {
                "dispatch_deferred"
            }
        );
    }
    Ok(())
}

#[test]
fn lost_reply_or_new_user_turn_never_resends_or_stops() -> Result<()> {
    for outcome in ["lost", "old", "newer", "cancelled"] {
        let f = Fixture::new()?;
        let count = Cell::new(0);
        let call = |req: Value| -> Result<Value> {
            match req["op"].as_str().unwrap() {
                "limits" => Ok(Fixture::limits()),
                "scan" => {
                    let mut row = f.thread.clone();
                    if outcome == "newer" && count.get() > 0 {
                        row["turn"] = json!("later-user-turn");
                        row["state"] = json!("completed");
                    }
                    Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[row]}))
                }
                "start" => {
                    count.set(count.get() + 1);
                    match outcome {
                        "lost" => bail!("dropped receipt"),
                        "old" => Ok(json!({"started":"original"})),
                        _ => Ok(json!({"started":"new"})),
                    }
                }
                _ => panic!("must not send a stop or open a second client"),
            }
        };
        let control = || {
            ensure!(outcome != "cancelled" || count.get() == 0);
            Ok(())
        };
        let mut session = f.session(&call);
        session.control = &control;
        assert!(session.act(|_| Ok(())).is_err());
        assert!(f.session(&call).act(|_| Ok(())).is_err());
        assert_eq!(count.get(), 1);
    }
    Ok(())
}

#[test]
fn stale_login_other_project_other_thread_and_cli_are_never_sent() -> Result<()> {
    for field in [
        "binding",
        "loginKey",
        "email",
        "project",
        "desktopContext",
        "policyContext",
        "turn",
        "id",
        "desktop",
        "accountId",
        "cwd",
        "week",
    ] {
        let mut f = Fixture::new()?;
        f.input[field] = match field {
            "week" => json!(90),
            "desktop" => json!(false),
            "id" => json!(Uuid::new_v4()),
            _ => json!("other"),
        };
        let call = |req: Value| -> Result<Value> {
            match req["op"].as_str().unwrap() {
                "limits" => Ok(Fixture::limits()),
                "scan" => {
                    Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[f.thread]}))
                }
                _ => panic!("invalid entry reached desktop send"),
            }
        };
        assert!(f.session(&call).act(|_| Ok(())).is_err(), "{field}");
        assert!(!f.root.0.join(".dock-recovery").exists());
    }
    Ok(())
}

#[test]
fn quota_error_is_pinned_to_the_reviewed_turn_before_quit() -> Result<()> {
    let mut f = Fixture::new()?;
    f.thread["status"] = json!({"type":"systemError"});
    f.input["since"] = json!(1234);
    f.input["beforeQuit"] = json!(true);
    let scan = |req: Value| {
        assert_eq!(req["op"], "scan");
        assert_eq!(req["ids"], json!([f.thread["id"]]));
        Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[f.thread]}))
    };
    let reviewed = f.session(&scan).review()?;
    assert_eq!(reviewed[0]["state"], "quota");
    assert_ne!(reviewed[0]["turn"], f.thread["turn"]);
    assert_eq!(reviewed[0]["quotaSystemError"], true);
    f.input["targets"] = reviewed;
    let call = |req: Value| {
        if req["op"] == "scan" {
            assert_eq!(req["only"], true);
            return scan(req);
        }
        assert_eq!(req["op"], "quit");
        assert_eq!(
            req["targets"],
            json!([{
                "id":f.thread["id"],"turn":"original","state":"failed","error":"usageLimitExceeded",
                "cwd":f.thread["cwd"],"path":f.thread["path"],"project":"project","model":"test"
            }])
        );
        Ok(json!({"quitting":true}))
    };
    f.session(&call).quit_idle()?;
    for (reason, category) in [
        ("active", "turn_running"),
        ("waiting", "turn_waiting"),
        ("otherError", "other_thread_error"),
        ("changed", "turn_changed"),
        ("unverified", "recovery_unverified"),
        ("timeout", "timeout"),
        ("unrecognized", "quit_rejected"),
    ] {
        let err = f
            .session(&|req| {
                if req["op"] == "scan" {
                    return scan(req);
                }
                assert_eq!(req["op"], "quit");
                Ok(json!({"busy":true,"reason":reason}))
            })
            .quit_idle()
            .unwrap_err();
        assert_eq!(
            codexdock_core::diagnostics::journal_category(&err.to_string()),
            category
        );
    }
    assert!(!f.root.0.join(".dock-recovery").exists());
    Ok(())
}

#[test]
fn changed_approval_model_or_writable_roots_block_quit_and_dispatch() -> Result<()> {
    for sql in [
        "UPDATE threads SET approval_mode='never'",
        "UPDATE threads SET model='different'",
        r#"UPDATE threads SET sandbox_policy='{"type":"workspace-write","writable_roots":["/other"]}'"#,
    ] {
        let mut f = Fixture::new()?;
        f.input["targets"] = json!([f.input]);
        Connection::open(f.root.0.join("state_5.sqlite"))?.execute_batch(sql)?;
        let call = |req: Value| match req["op"].as_str().unwrap() {
            "scan" => {
                Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[f.thread]}))
            }
            "limits" => Ok(Fixture::limits()),
            _ => panic!("changed policy must not reach a mutation"),
        };
        let session = f.session(&call);
        assert!(session.quit_idle().is_err());
        assert!(session.act(|_| panic!("no claim")).is_err());
        assert!(!f.root.0.join(".dock-recovery").exists());
    }
    Ok(())
}

#[test]
fn changed_or_claimed_quota_turn_cannot_authorize_quit() -> Result<()> {
    let mut f = Fixture::new()?;
    f.input["targets"] = json!([f.input]);
    for patch in [
        json!({"turn":"other"}),
        json!({"project":"other"}),
        json!({"local":false}),
        json!({"error":"rateLimitExceeded"}),
        json!({"state":"completed"}),
        json!({"status":{"type":"systemError","activeFlags":["waitingOnApproval"]}}),
    ] {
        let mut row = f.thread.clone();
        row.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let call = |req: Value| {
            assert_eq!(req["op"], "scan");
            Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[row]}))
        };
        assert!(f.session(&call).quit_idle().is_err(), "{patch}");
    }
    automatic::mark(&marker_dir(&f.root.0)?, f.input["turn"].as_str().unwrap())?;
    let call = |req: Value| {
        assert_eq!(req["op"], "scan");
        Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[f.thread]}))
    };
    assert!(f.session(&call).quit_idle().is_err());
    Ok(())
}

#[test]
fn busy_or_unconfirmed_desktop_never_receives_an_interrupt_or_a_start() -> Result<()> {
    let mut f = Fixture::new()?;
    f.input["targets"] = json!([f.input]);
    f.input["since"] = json!(1234);
    f.input["beforeQuit"] = json!(true);
    let mut row = f.thread.clone();
    row["active"] = json!(true);
    row["state"] = json!("inProgress");
    row["status"] = json!({"type":"active","activeFlags":[]});
    let call = |req: Value| -> Result<Value> {
        match req["op"].as_str().unwrap() {
            "scan" => Ok(json!({"bridge":Bridge::current("test",1,Platform::Mac),"rows":[row]})),
            "limits" => Ok(Fixture::limits()),
            "quit" => Ok(json!({"busy":true})),
            _ => panic!("unexpected interrupt or start"),
        }
    };
    assert!(f.session(&call).review().is_err());
    assert!(f.session(&call).quit_idle().is_err());
    assert!(f.session(&call).act(|_| Ok(())).is_err());
    f.input["beforeQuit"] = json!(false);
    assert_eq!(f.session(&call).review()?[0]["state"], "running");
    f.input["binding"] = json!("stale");
    assert!(f
        .session(&|_| panic!("unexpected close"))
        .quit_idle()
        .is_err());
    Ok(())
}

#[test]
fn desktop_account_requires_the_expected_workspace_and_identity() -> Result<()> {
    let f = Fixture::new()?;
    let mut raw = Fixture::limits();
    raw["identity"] = json!({"email":f.input["email"],"userId":"demo","workspace":"test"});
    let info = f.session(&|_| Ok(raw.clone())).account()?;
    assert_eq!(info["loginKey"], f.input["loginKey"]);
    assert_eq!(info["binding"], f.input["binding"]);
    assert_eq!(info["userId"], "demo");
    assert_eq!(info["workspace"], "test");
    assert!(info.get("skydive").is_none());
    raw["identity"]["plan"] = json!("Plus");
    let info = f.session(&|_| Ok(raw.clone())).account()?;
    assert_eq!(
        info["skydive"],
        json!({"endsAt":codexdock_core::skydive::ENDS_AT,"trial":null})
    );
    raw["accountId"] = json!("changed");
    assert!(f.session(&|_| Ok(raw.clone())).account().is_err());
    Ok(())
}

#[test]
fn old_pipe_can_observe_but_cannot_quit_or_claim_a_turn() -> Result<()> {
    let mut f = Fixture::new()?;
    f.thread["status"] = json!({"type":"systemError"});
    f.input["targets"] = json!([f.input]);
    f.input["since"] = json!(1234);
    let legacy = |request: Value| match request["op"].as_str().unwrap() {
        "scan" => Ok(json!({"rows":[f.thread]})),
        "limits" => Ok(Fixture::limits()),
        _ => panic!("legacy host received a mutation"),
    };
    let session = f.session(&legacy);
    assert_eq!(session.review()?[0]["state"], "quota");
    assert_eq!(session.quit_idle().unwrap_err().to_string(), INCOMPATIBLE);
    assert_eq!(
        session
            .act(|_| panic!("no progress"))
            .unwrap_err()
            .to_string(),
        INCOMPATIBLE
    );
    assert!(!f.root.0.join(".dock-recovery").exists());
    Ok(())
}

#[test]
fn saved_targets_cross_launch_only_when_explicitly_rechecked() -> Result<()> {
    let mut f = Fixture::new()?;
    let read = |_: Value| Ok(json!({"rows":[f.thread]}));
    f.input["since"] = json!(1235);
    // An ordinary discovery scan won't carry a failure that predates launch.
    assert_eq!(f.session(&read).review()?[0]["state"], "previous");
    f.input["since"] = Value::Null;
    f.input["handoff"] = json!(true);
    f.input["items"] = json!([{"id": f.thread["id"],"cwd": f.thread["cwd"]}]);
    let checked = f.session(&read).review()?;
    assert_eq!(checked[0]["state"], "quota");
    assert_eq!(checked[0]["turn"], f.input["turn"]);
    automatic::mark(
        &marker_dir(&f.root.0)?,
        checked[0]["turn"].as_str().unwrap(),
    )?;
    assert_eq!(f.session(&read).review()?[0]["sent"], true);
    Ok(())
}
