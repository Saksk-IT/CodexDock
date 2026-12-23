use super::*;
use crate::tests::{account, Sandbox};
use rusqlite::{params, Connection};
use std::cell::RefCell;

#[derive(Default)]
struct Mock {
    current: RefCell<Snapshot>,
    sent: RefCell<Vec<Uuid>>,
    peaks: RefCell<Vec<usize>>,
    stopped: RefCell<Vec<Uuid>>,
    turns: RefCell<HashMap<Uuid, Uuid>>,
    lost: Option<Uuid>,
    exhaust: Option<Uuid>,
    stop: Option<(Uuid, Live)>,
    native: Option<Uuid>,
    watch: Option<Live>,
    observed: RefCell<Vec<(Uuid, QueueWait)>>,
}
impl Native for Mock {
    fn invoke(&self, v: Value) -> Result<Value> {
        let mut current = self.current.borrow_mut();
        let id = || serde_json::from_value::<Uuid>(v["id"].clone()).unwrap();
        match v["op"].as_str().unwrap() {
            "scan" => {
                if let Some(view) = &self.watch {
                    self.observed.borrow_mut().extend(
                        view.lock()
                            .unwrap()
                            .waits
                            .iter()
                            .map(|(&id, &reason)| (id, reason)),
                    );
                }
                let ids: Vec<Uuid> = serde_json::from_value(v["ids"].clone())?;
                let result: Vec<_> = current
                    .values()
                    .filter(|t| ids.contains(&t.id) || t.active)
                    .cloned()
                    .collect();
                for t in current
                    .values_mut()
                    .filter(|t| t.active && Some(t.id) != self.native)
                {
                    t.active = false;
                    t.state = Some("completed".into());
                    if Some(t.id) == self.exhaust {
                        t.state = Some("failed".into());
                        t.error = Some("usageLimitExceeded".into());
                    }
                }
                Ok(json!({"rows":result}))
            }
            "start" => {
                let id = id();
                let t = current.get_mut(&id).unwrap();
                assert_eq!(v["turn"], json!(t.turn));
                assert_eq!(v["cwd"], json!(t.cwd));
                assert!(!t.active && t.state.as_deref() == Some("failed"));
                assert!(!self.sent.borrow().contains(&id), "duplicate turn/start");
                self.sent.borrow_mut().push(id);
                let new_turn = Uuid::new_v4();
                self.turns.borrow_mut().insert(id, new_turn);
                if self.lost == Some(id) {
                    bail!("lost reply")
                }
                t.turn = Some(new_turn);
                t.active = true;
                t.state = Some("inProgress".into());
                t.error = None;
                self.peaks
                    .borrow_mut()
                    .push(current.values().filter(|c| c.active).count());
                if let Some((target, live)) = &self.stop {
                    if id == *target {
                        live.lock().unwrap().stop.insert(id);
                    }
                }
                Ok(json!({"started":new_turn}))
            }
            "stop" => {
                let id = id();
                let t = current.get_mut(&id).unwrap();
                assert_eq!(v["turn"], json!(self.turns.borrow()[&id]));
                t.active = false;
                t.state = Some("interrupted".into());
                self.stopped.borrow_mut().push(id);
                Ok(json!({"stopping":true}))
            }
            _ => unreachable!(),
        }
    }
}

fn fixture(n: usize) -> (Sandbox, Run, Mock) {
    let temp = Sandbox::new();
    let mut unit = Unit::new(1, "test".into(), None);
    let mut account = account(0);
    account.login_dir = Some(unit.profile.user_data_dir.clone());
    unit.profile.bind_account_id = Some(account.id.clone());
    unit.profile.last_launched_at = Some(now() - 20);
    let home = unit.home(&temp.0);
    fs::create_dir_all(home.join("sessions")).unwrap();
    fs::write(
        home.join("auth.json"),
        json!({"tokens":{"access_token":"test.e30.test"}}).to_string(),
    )
    .unwrap();
    let db = Connection::open(home.join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads(id TEXT,archived INTEGER,cwd TEXT,rollout_path TEXT,source TEXT, originator TEXT,thread_source TEXT,attached_thread_parent_id TEXT,agent_nickname TEXT,agent_role TEXT,model_provider TEXT,approval_mode TEXT,sandbox_policy TEXT,model TEXT,title TEXT,updated_at INTEGER)").unwrap();
    let mock = Mock::default();
    for i in 0..n {
        let id = Uuid::new_v4();
        let dir = temp.0.join(format!("group-{}/Same Project", i % 3));
        fs::create_dir_all(&dir).unwrap();
        let path = home
            .join("sessions")
            .join(format!("rollout-test-{id}.jsonl"));
        fs::write(&path, "").unwrap();
        db.execute("INSERT INTO threads VALUES(?,0,?,?,'vscode','Codex Desktop','user',NULL,NULL,NULL,'openai','on-request','{}','test','sensitive_title',?)",
            params![id.to_string(),dir.to_str(),path.to_str(),now()]).unwrap();
        mock.current.borrow_mut().insert(
            id,
            Current {
                id,
                cwd: dir,
                local: true,
                model: Some("test".into()),
                turn: Some(Uuid::new_v4()),
                state: Some("failed".into()),
                completed: Some(now() - 1),
                error: Some("usageLimitExceeded".into()),
                ..Default::default()
            },
        );
    }
    let run = Run {
        unit,
        root: temp.0.clone(),
        account,
        rule: Rule {
            multi: true,
            auto_resume: true,
            ..Default::default()
        },
        trace: Trace {
            unit: 1,
            ticket: 34,
        },
        view: live(),
    };
    (temp, run, mock)
}
fn queued(run: &Run, mock: &Mock) -> Plan {
    let (mut rows, hold) = run.inspect(&Plan::default(), mock).unwrap();
    assert_eq!(hold, None);
    assert!(rows.iter().all(|r| r.stage == Quota));
    for row in &mut rows {
        row.stage = Queued
    }
    Plan {
        rows,
        started: now(),
        batch: 1655,
        home: run.unit.profile.user_data_dir.clone(),
        target: run.account.id.clone(),
        switched: true,
        ..Default::default()
    }
}

#[test]
fn matching_native_turn_resumes_before_its_reply_finishes() {
    let (_tmp, run, mock) = fixture(1);
    let mut plan = queued(&run, &mock);
    let row = &mut plan.rows[0];
    row.new_turn = Some(Uuid::new_v4());
    let mut current = mock.current.borrow()[&row.id].clone();
    assert_eq!(dispatch::result(row, &current), Submitted);
    current.turn = row.new_turn;
    current.state = Some("inProgress".into());
    current.completed = None;
    current.error = None;
    assert_eq!(dispatch::result(row, &current), Submitted);
    current.active = true;
    row.stage = dispatch::result(row, &current);
    assert_eq!(row.stage, Running);
    let mut view = View {
        dispatching: true,
        active: true,
        rows: vec![row.clone()],
        ..Default::default()
    };
    assert_eq!(view.progress().label(), "监测中");
    assert_eq!(view.progress().done, 0);
    current.waiting = true;
    view.rows[0].stage = dispatch::result(row, &current);
    assert_eq!(view.progress().label(), "等待审批或输入");
    assert_eq!(view.progress().running, 0);
    current.waiting = false;
    current.active = false;
    current.state = Some("completed".into());
    view.rows[0].stage = dispatch::result(row, &current);
    assert_eq!(view.progress().done, 1);
    assert!(!view.progress().tracking());
    current.turn = Some(Uuid::new_v4());
    assert_eq!(dispatch::result(row, &current), Unknown);
}

#[test]
fn later_turns_change_visible_counts_without_acquiring_control() {
    let original = Uuid::new_v4();
    let sent = Uuid::new_v4();
    let row = Row {
        id: Uuid::new_v4(),
        turn: original,
        new_turn: Some(sent),
        stage: Done,
        ..Default::default()
    };
    let mut v = View {
        rows: vec![row.clone()],
        active: true,
        dispatching: true,
        ..Default::default()
    };
    let mut latest = Thread {
        id: row.id,
        title: String::new(),
        directory: Default::default(),
        project: String::new(),
        updated: now(),
        status: Status::Running,
        turn: Some(original),
    };
    for turn in [None, Some(original), Some(sent)] {
        latest.turn = turn;
        v.observe(Some(std::slice::from_ref(&latest)));
        assert_eq!(v.display_stage(&row), Done);
        assert_eq!(v.later_turn(&row), None);
    }
    latest.turn = Some(Uuid::new_v4());
    latest.id = Uuid::new_v4();
    v.observe(Some(std::slice::from_ref(&latest)));
    assert_eq!(v.display_progress().running, 0);
    latest.id = row.id;
    v.observe(Some(std::slice::from_ref(&latest)));
    assert_eq!(v.display_progress().running, 1);
    assert_eq!(v.display_progress().done, 0);
    assert_eq!(v.progress().done, 1);
    // A stale button cannot stop the new turn even if the worker still
    // considers the submitted turn active.
    v.rows[0].stage = Running;
    assert!(!v.can_stop(&v.rows[0]));
    v.rows[0].stage = Done;
    assert!(v.observe(None));
    assert_eq!(v.display_progress().unknown, 1);
    assert_eq!(v.display_progress().done, 0);
    for (status, expected) in [
        (Status::Waiting, Waiting),
        (Status::Done, Done),
        (Status::Running, Running),
        (Status::Stopped, Interrupted),
        (Status::Failed, Failed),
    ] {
        if status == Status::Running {
            latest.turn = Some(Uuid::new_v4());
        }
        latest.status = status;
        v.observe(Some(std::slice::from_ref(&latest)));
        assert_eq!(v.display_stage(&row), expected);
        assert_eq!(v.progress().done, 1);
    }
    v.observe(Some(&[]));
    assert_eq!(v.display_stage(&row), Failed);
    assert!(v.clear_activity());
    assert_eq!(v.display_stage(&row), Done);
}

#[test]
fn progress_does_not_count_unconfirmed_or_queued_turns_as_running() {
    let mut v = View {
        dispatching: true,
        active: true,
        ..Default::default()
    };
    let row = |stage| Row {
        stage,
        ..Default::default()
    };
    v.rows = vec![row(Submitted)];
    assert_eq!(v.progress().label(), "已提交，等待确认");
    assert_eq!(v.progress().running, 0);
    v.rows = vec![row(Running), row(Queued), row(Done), row(Finished)];
    let p = v.progress();
    assert_eq!(p.label(), "部分会话已恢复");
    assert_eq!((p.running, p.queued, p.done), (1, 1, 1));
    assert!(!p.tracking());
    v.paused = true;
    assert_eq!(v.progress().label(), "已暂停派发");
    for stage in [Sending, Submitted, Failed, Unknown, Interrupted] {
        v.rows[1].stage = stage;
        assert!(!v.progress().restored());
    }
    v.rows[1].stage = Done;
    assert!(v.progress().restored());
    v.cancel = true;
    assert_eq!(v.progress().label(), "正在停止续跑");
}

#[test]
fn parallel_seven_stay_in_their_projects_and_release_slots() {
    let (_tmp, run, mock) = fixture(7);
    let mut plan = queued(&run, &mock);
    let schedule = dispatch::order(&plan.rows);
    assert_eq!(
        schedule
            .iter()
            .map(|&j| plan.rows[j].project_no)
            .collect::<Vec<_>>(),
        [1, 2, 3, 1, 2, 3, 1]
    );
    let status = run.run_queue(&mut plan, &mock).unwrap();
    assert_eq!(status.result, RecoveryResult::Completed);
    assert_eq!(mock.peaks.borrow().iter().max(), Some(&5));
    assert_eq!(mock.sent.borrow().len(), 7);
    let saved = Plan::read(&run.root, &run.unit).unwrap();
    assert_eq!(saved.claims.len(), 7);
    assert!(saved.rows.iter().all(|r| r.stage == Done));
    let disk = fs::read_to_string(Plan::path(&run.root, &run.unit).unwrap()).unwrap();
    assert!(
        !disk.contains("sensitive_title")
            && !disk.contains("Same Project")
            && !disk.contains(&saved.rows[0].id.to_string())
    );
}

#[test]
fn same_directory_names_the_blocker_then_releases_the_queued_session() {
    let (_tmp, mut run, mut mock) = fixture(4);
    let mut plan = queued(&run, &mock);
    // The fixture sorts by cwd. Only the first two rows share a directory.
    plan.rows.truncate(2);
    assert_eq!(plan.rows[0].dir, plan.rows[1].dir);
    let first = plan.rows[0].id;
    let second = plan.rows[1].id;
    run.rule.serial_directory = true;
    mock.watch = Some(run.view.clone());
    let result = run.run_queue(&mut plan, &mock).unwrap();
    assert_eq!(result.result, RecoveryResult::Completed);
    assert_eq!(*mock.sent.borrow(), [first, second]);
    assert_eq!(*mock.peaks.borrow(), [1, 1]);
    assert!(mock
        .observed
        .borrow()
        .contains(&(second, QueueWait::SameDirectory(1))));
    assert!(run.view.lock().unwrap().waits.is_empty());
}

#[test]
fn an_existing_task_can_hold_the_first_slot_without_a_batch_number() {
    let (_tmp, mut run, mut mock) = fixture(1);
    let mut plan = queued(&run, &mock);
    let id = plan.rows[0].id;
    run.rule.serial_directory = true;
    plan.show(&run.view, "等待原生客户端就绪");
    mock.watch = Some(run.view.clone());
    let mut other = mock.current.borrow()[&id].clone();
    other.id = Uuid::new_v4();
    other.active = true;
    other.state = Some("inProgress".into());
    mock.current.borrow_mut().insert(other.id, other);
    run.run_queue(&mut plan, &mock).unwrap();
    assert_eq!(*mock.observed.borrow(), [(id, QueueWait::DirectoryBusy)]);
    assert_eq!(*mock.sent.borrow(), [id]);
}

#[test]
fn queue_reasons_use_busy_slots_including_native_tasks_and_new_submissions() {
    let (_tmp, run, mock) = fixture(4);
    let mut plan = queued(&run, &mock);
    let rows = &mut plan.rows;
    let mut busy = HashMap::from([(rows[0].id, rows[0].dir.clone())]);
    let reason = |rows: &[Row], index: usize, busy: &HashMap<Uuid, PathBuf>, serial, limit| {
        dispatch::queue_wait(&rows[index], rows, busy, serial, limit)
    };
    rows[0].stage = Submitted;
    assert_eq!(
        reason(rows, 1, &busy, true, 5),
        Some(QueueWait::SameDirectory(1))
    );
    assert_eq!(reason(rows, 1, &busy, false, 5), None);
    assert_eq!(reason(rows, 2, &busy, true, 5), None);
    assert_eq!(reason(rows, 2, &busy, true, 1), Some(QueueWait::Limit(1)));
    rows[0].stage = Waiting;
    assert_eq!(
        reason(rows, 1, &busy, true, 5),
        Some(QueueWait::NeedsInput(1))
    );
    rows[0].stage = Unknown;
    assert_eq!(
        reason(rows, 1, &busy, true, 5),
        Some(QueueWait::Unconfirmed(1))
    );
    busy.insert(Uuid::new_v4(), rows[0].dir.clone());
    assert_eq!(
        reason(rows, 1, &busy, true, 5),
        Some(QueueWait::DirectoryBusy)
    );
    busy.remove(&rows[0].id);
    assert_eq!(
        reason(rows, 1, &busy, true, 5),
        Some(QueueWait::DirectoryBusy)
    );
}

#[test]
fn cancel_one_and_serialize_each_working_directory() {
    let (_tmp, mut run, mut mock) = fixture(5);
    let mut plan = queued(&run, &mock);
    let id = plan.rows[0].id;
    run.rule.serial_directory = true;
    mock.stop = Some((id, run.view.clone()));
    run.run_queue(&mut plan, &mock).unwrap();
    assert_eq!(*mock.stopped.borrow(), [id]);
    assert_eq!(mock.peaks.borrow().iter().max(), Some(&3));
    assert_eq!(plan.rows.iter().filter(|r| r.stage == Done).count(), 4);
    assert_eq!(plan.rows[0].stage, Interrupted);
}
#[test]
fn native_takeover_lost_reply_and_missing_path_are_isolated() {
    let (_tmp, run, mut mock) = fixture(5);
    let mut plan = queued(&run, &mock);
    let id = plan.rows[0].id;
    mock.native = Some(id);
    mock.current.borrow_mut().get_mut(&id).unwrap().active = true;
    let key = (plan.rows[1].id, plan.rows[1].turn);
    mock.lost = Some(key.0);
    plan.rows[2].dir.push("missing");
    run.run_queue(&mut plan, &mock).unwrap();
    assert_eq!(plan.rows[0].stage, Native);
    assert_eq!(plan.rows[1].stage, Unknown);
    assert_eq!(plan.rows[2].stage, Missing);
    assert_eq!(mock.sent.borrow().len(), 3);
    let saved = Plan::read(&run.root, &run.unit).unwrap();
    assert!(saved.claimed(key.0, key.1));
    let (rows, hold) = run.inspect(&saved, &mock).unwrap();
    assert!(hold.is_some());
    assert_eq!(rows.iter().find(|r| r.id == key.0).unwrap().stage, Claimed);
}

#[test]
fn detaching_observer_never_cancels_or_dispatches_another_turn() {
    for settings in [true, false] {
        let (_tmp, run, mut mock) = fixture(2);
        let mut plan = queued(&run, &mock);
        let row = &mut plan.rows[0];
        let id = row.id;
        let turn = Uuid::new_v4();
        row.stage = Queued;
        row.new_turn = Some(turn);
        mock.native = Some(id);
        {
            let mut current = mock.current.borrow_mut();
            let t = current.get_mut(&id).unwrap();
            t.turn = Some(turn);
            t.active = true;
            t.state = Some("inProgress".into());
        }
        {
            let mut v = run.view.lock().unwrap();
            v.settings_changed = settings;
            v.handoff = !settings;
        }
        let summary = run.run_queue(&mut plan, &mock).unwrap();
        assert!(
            summary.yielded && mock.sent.borrow().is_empty() && mock.stopped.borrow().is_empty()
        );
        assert_eq!(plan.rows[0].stage, Running);
        assert_eq!(plan.rows[1].stage, Queued);
        assert_eq!(mock.current.borrow()[&id].turn, Some(turn));
        assert!(plan.claims.is_empty());
    }
}

#[test]
fn quota_exhausted_again_pauses_unsent_work() {
    let (_tmp, mut run, mut mock) = fixture(3);
    let mut plan = queued(&run, &mock);
    mock.exhaust = Some(plan.rows[0].id);
    run.rule.parallel = 1;
    plan.used.push("prior".into());
    let result = run.run_queue(&mut plan, &mock).unwrap();
    assert!(result.exhausted);
    assert_eq!(mock.sent.borrow().len(), 1);
    assert_eq!(plan.rows[0].stage, Depleted);
    assert!(plan.rows[1..].iter().all(|r| r.stage == Deferred));
    assert_eq!(plan.blocked(&run.unit), ["prior"]);
    plan.switched_at.insert("prior".into(), now() - 121);
    assert!(plan.blocked(&run.unit).is_empty());
    let mut other = run.unit.clone();
    other.profile.bind_account_id = Some("another".into());
    assert!(plan.blocked(&other).is_empty());
}

#[test]
fn complete_scan_includes_more_than_32_and_an_approval_blocks_closing() {
    let (_tmp, run, mock) = fixture(58);
    let mut plan = queued(&run, &mock);
    assert_eq!(plan.rows.len(), 58);
    let first = &mut plan.rows[0];
    let id = first.id;
    {
        let mut state = mock.current.borrow_mut();
        let row = state.get_mut(&id).unwrap();
        row.active = true;
        row.waiting = true;
        row.state = Some("inProgress".into());
    }
    let (rows, hold) = run.inspect(&Plan::default(), &mock).unwrap();
    assert_eq!(rows[0].stage, Approval);
    assert!(hold.is_some());
    assert!(mock.sent.borrow().is_empty());
}
#[test]
fn typed_quota_errors_only_and_legacy_rules_stay_single() {
    let (_tmp, run, mock) = fixture(1);
    let plan = queued(&run, &mock);
    let row = &plan.rows[0];
    let mut t = mock.current.borrow()[&row.id].clone();
    t.error = Some("rateLimitExceeded".into());
    assert_eq!(
        scan::recompute(&mut row.clone(), &t, now() - 5, false),
        Error
    );
    assert_eq!(
        scan::recompute(&mut row.clone(), &t, now() - 5, true),
        Quota
    );
    t.completed = Some(now() - 120);
    assert_eq!(scan::recompute(&mut row.clone(), &t, now() - 5, true), Skip);
    t.state = Some("interrupted".to_owned());
    assert_eq!(
        scan::recompute(&mut row.clone(), &t, now() - 5, true),
        Cancelled
    );
    t.state = Some("failed".to_owned());
    t.error = Some("HTTP 429".to_owned());
    assert_eq!(
        scan::recompute(&mut row.clone(), &t, now() - 5, true),
        Error
    );
    let legacy: Rule = serde_json::from_value(json!({"auto_resume":true})).unwrap();
    assert!(!legacy.batch(&run.unit) && legacy.auto_resume);
    let prior: Rule = serde_json::from_value(json!({"backup_ids":["retired"]})).unwrap();
    assert_eq!(prior, Rule::default());
    assert_eq!(run.rule.parallel, 5);
}

#[test]
fn replacing_worktree_at_same_path_or_excluding_project_blocks_submission() {
    let (_tmp, mut run, mock) = fixture(5);
    let plan = queued(&run, &mock);
    let row = &plan.rows[0];
    assert!(row.still_valid(&run.unit, &run.root));
    run.rule.excluded_projects.push(row.directory());
    let (rows, hold) = run.inspect(&Plan::default(), &mock).unwrap();
    assert_eq!(hold, None);
    assert_eq!(rows.iter().filter(|r| r.stage == Excluded).count(), 2);
    assert!(!plan.can_continue(&run.unit, &run.rule, plan.batch));
    let previous = row.dir.with_file_name("old");
    fs::rename(&row.dir, previous).unwrap();
    fs::create_dir(&row.dir).unwrap();
    assert!(!row.still_valid(&run.unit, &run.root));
}

#[test]
fn cancellation_before_dispatch_is_final_and_never_submits() {
    let (_tmp, run, mock) = fixture(5);
    let mut plan = queued(&run, &mock);
    run.view.lock().unwrap().cancel = true;
    let status = run.run_queue(&mut plan, &mock).unwrap();
    assert_eq!(status.result, RecoveryResult::Cancelled);
    assert!(mock.sent.borrow().is_empty());
    assert!(plan.rows.iter().all(|r| r.stage == Interrupted));
    assert!(!plan.can_continue(&run.unit, &run.rule, plan.batch));
}

#[test]
fn changing_turn_after_snapshot_never_steers_the_new_turn() {
    let (_tmp, run, mock) = fixture(1);
    let mut plan = queued(&run, &mock);
    let id = plan.rows[0].id;
    mock.current.borrow_mut().get_mut(&id).unwrap().turn = Some(Uuid::new_v4());
    run.run_queue(&mut plan, &mock).unwrap();
    assert_eq!(plan.rows[0].stage, Native);
    assert!(plan.claims.is_empty());
    assert!(mock.sent.borrow().is_empty());
}
