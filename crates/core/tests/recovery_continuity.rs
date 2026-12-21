use codexdock_core::diagnostics::{journal_category, known_journal_reason, RECOVERY_CODES};
use codexdock_core::recovery::continuity::*;
use serde_json::json;

#[test]
fn only_verified_unchanged_interrupted_turn_can_be_queued_after_close() {
    use codexdock_core::recovery::Turn;
    let good = StoppedTurn {
        same_context: true,
        same_turn: true,
        permitted: true,
        verified: true,
        ..Default::default()
    };
    assert_eq!(good.recheck(Turn::Interrupted), Recheck::Ready);
    for turn in [
        Turn::Running,
        Turn::Waiting,
        Turn::Completed,
        Turn::Quota,
        Turn::Cancelled,
        Turn::Failed,
    ] {
        assert_eq!(good.recheck(turn), Recheck::Progressed);
    }
    for facts in [
        StoppedTurn {
            same_context: false,
            ..good
        },
        StoppedTurn {
            permitted: false,
            ..good
        },
        StoppedTurn {
            verified: false,
            ..good
        },
    ] {
        assert_eq!(facts.recheck(Turn::Interrupted), Recheck::Changed);
    }
    assert_eq!(
        StoppedTurn {
            claimed: true,
            ..good
        }
        .recheck(Turn::Interrupted),
        Recheck::Claimed
    );
    assert_eq!(
        StoppedTurn {
            same_turn: false,
            ..good
        }
        .recheck(Turn::Interrupted),
        Recheck::Progressed
    );
    assert_eq!(
        StoppedTurn {
            unrelated: true,
            verified: false,
            ..good
        }
        .recheck(Turn::Interrupted),
        Recheck::Progressed
    );
    assert_eq!(good.recheck(Turn::Unknown), Recheck::Changed);
}

#[test]
fn active_mac_quit_requires_specific_capability_and_recent_revision() {
    let mut reply = json!({"bridge":Bridge::current("test",123,Platform::Mac)});
    assert!(Bridge::active_quit(&reply));
    reply["bridge"]["adapterRevision"] = json!(1);
    assert!(Bridge::compatible(&reply, Platform::Mac));
    assert!(!Bridge::active_quit(&reply));
    reply["bridge"]["adapterRevision"] = json!(2);
    reply["bridge"]["capabilities"] = json!(["turnReceipt", "pinnedQuotaQuit", "quitReason"]);
    assert!(!Bridge::active_quit(&reply));
    assert!(!Bridge::active_quit(
        &json!({"bridge":Bridge::current("test",123,Platform::Windows)})
    ));
}

#[test]
fn only_an_interruption_during_this_close_is_eligible() {
    let stop = StopWindow { start: 10, end: 12 };
    let row = json!({"active":false,"state":"interrupted","status":{"type":"idle"},"hasError":false,"completed":10});
    for at in [json!(10), json!(11), json!(12), json!(null)] {
        let mut test = row.clone();
        test["completed"] = at;
        assert!(stop.owns(&test));
    }
    for patch in [
        json!({"completed":9}),
        json!({"completed":13}),
        json!({"completed":"10"}),
        json!({"hasError":true}),
        json!({"active":true}),
        json!({"state":"inProgress"}),
        json!({"state":"completed"}),
        json!({"state":"failed"}),
        json!({"state":"cancelled"}),
        json!({"status":{"type":"systemError"}}),
    ] {
        let mut test = row.clone();
        test.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(!stop.owns(&test), "{patch}");
    }
    let mut missing = row.clone();
    missing.as_object_mut().unwrap().remove("completed");
    assert!(!stop.owns(&missing));
    for bad in [
        StopWindow { start: 0, end: 12 },
        StopWindow { start: 10, end: 9 },
        StopWindow { start: 10, end: 41 },
    ] {
        assert!(!bad.owns(&row));
    }
}

#[test]
fn legacy_windows_is_supported_but_unversioned_mac_is_observation_only() {
    let legacy = json!({"connected":true,"rows":[]});
    assert!(Bridge::compatible(&legacy, Platform::Windows));
    assert!(!Bridge::compatible(&legacy, Platform::Mac));
    for platform in [Platform::Windows, Platform::Mac] {
        let current = json!({"bridge":Bridge::current("different-patch",123,platform)});
        let other = if platform == Platform::Mac {
            Platform::Windows
        } else {
            Platform::Mac
        };
        assert!(!Bridge::compatible(&current, other));
        assert!(Bridge::compatible(&current, platform));
        for field in [
            "adapterRevision",
            "protocolVersion",
            "capabilities",
            "helperStarted",
        ] {
            let mut damaged = current.clone();
            damaged["bridge"][field] = json!(0);
            assert!(!Bridge::compatible(&damaged, platform));
        }
        assert!(!Bridge::compatible(&json!({"bridge":null}), platform));
    }
    let mut partial = json!({"bridge":Bridge::current("test",123,Platform::Mac)});
    partial["bridge"]["capabilities"] = json!(["turnReceipt", "controlledStop"]);
    assert!(Bridge::compatible(&partial, Platform::Windows));
    assert!(!Bridge::compatible(&partial, Platform::Mac));
}

#[test]
fn only_the_proved_target_or_explicit_consent_can_enter_recheck() {
    // Exhaust every combination, including invalid or partially upgraded data.
    for bits in 0..512u16 {
        let bit = |n| bits & (1u16 << n) != 0u16;
        let facts = Handoff {
            authorized: bit(0),
            pending: bit(1),
            uncertain: bit(2),
            original: bit(3),
            switched: bit(4),
            expected: bit(5),
            confirmed: bit(6),
            compatible: bit(7),
            sufficient: bit(8),
        };
        let gate = facts.authorized && facts.pending && !facts.uncertain && facts.compatible;
        assert_eq!(
            facts.next() == Next::Recheck,
            gate && !facts.original
                && facts.sufficient
                && (facts.confirmed || facts.switched && facts.expected)
        );
        assert_eq!(
            facts.next() == Next::Prepare,
            gate && facts.original && !facts.switched
        );
        if facts.uncertain {
            assert_eq!(facts.next(), Next::CheckReceipt);
        }
    }
}

#[test]
fn a_later_turn_cannot_be_submitted_as_the_saved_turn() {
    assert_eq!(recheck(true, true, true, false), Recheck::Ready);
    assert_eq!(recheck(false, true, true, false), Recheck::Progressed);
    assert_eq!(recheck(true, false, true, false), Recheck::Changed);
    assert_eq!(recheck(true, true, false, false), Recheck::Changed);
    assert_eq!(recheck(true, true, true, true), Recheck::Claimed);
}

#[test]
fn only_a_wholly_unsent_test_can_yield_to_new_quota_discovery() {
    for mask in 0_u8..64 {
        let bit = |n: u32| mask & (1_u8 << n) != 0;
        let head = QueueHead {
            test: bit(0),
            switched: bit(1),
            has_intent: bit(2),
            abandoned: bit(3),
            all_queued: bit(4),
            delivery_possible: bit(5),
        };
        let safe = mask == 0b01_0111;
        assert_eq!(head.can_park(), safe);
        for code in ["bridge_incompatible", "confirmation_required"] {
            assert_eq!(
                discovery_delay(code, 0, head.can_park()),
                if safe { 60 } else { 0 }
            );
        }
        assert_eq!(
            discovery_delay("dispatch_unconfirmed", 0, head.can_park()),
            0
        );
        assert_eq!(
            discovery_delay("quota_read_timeout", 1, head.can_park()),
            15
        );
    }
}

#[test]
fn retry_and_reason_codes_are_closed_and_do_not_expose_details() {
    for reason in RECOVERY_CODES {
        assert!(known_journal_reason(reason));
        assert_eq!(journal_category(&format!("[{reason}] 桌面会话")), *reason);
    }
    assert!(!known_journal_reason("something private"));
    assert_eq!(journal_category("[untrusted] 桌面会话"), "desktop_busy");
    for reason in [
        "dispatch_unconfirmed",
        "bridge_incompatible",
        "confirmation_required",
    ] {
        assert_eq!(retry_seconds(reason, 0), 0);
    }
    assert_eq!(retry_seconds("turn_running", 0), 15);
    assert_eq!(retry_seconds("turn_waiting", 0), 30);
    assert_eq!(
        [0, 1, 2, 3].map(|n| retry_seconds("quota_read_timeout", n)),
        [5, 15, 30, 180]
    );
}
