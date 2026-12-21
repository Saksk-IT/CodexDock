use codexdock_core::recovery::{in_window, inspect, Decision, Review, Turn, SWITCH_COUNTDOWN};

#[test]
fn new_failure_requires_a_matching_window_and_recheck() {
    assert!(in_window(Some(10), 10, 20) && in_window(Some(20), 10, 20));
    for end in [None, Some(9), Some(21)] {
        assert!(!in_window(end, 10, 20));
    }
    assert!(!in_window(Some(10), 20, 10));
    let quota = inspect(
        false,
        false,
        true,
        Some("failed"),
        Some("usageLimitExceeded"),
        false,
    );
    let selected = Review {
        selected: true,
        ..Default::default()
    };
    assert_eq!(selected.decide(quota), Decision::Resume);
    for invalid in [
        Review::default(),
        Review {
            cancelled: true,
            ..selected
        },
        Review {
            claimed: true,
            ..selected
        },
        Review {
            excluded: true,
            ..selected
        },
        Review {
            active: true,
            ..selected
        },
    ] {
        assert_ne!(invalid.decide(quota), Decision::Resume);
    }
    assert_eq!(selected.decide(Turn::Completed), Decision::Skip);
    assert_eq!(selected.decide(Turn::Interrupted), Decision::Skip);
    assert_eq!(selected.decide(Turn::Unknown), Decision::Unknown);
}

#[test]
fn consent_to_pause_does_not_cover_another_client_or_an_approval() {
    assert_eq!(SWITCH_COUNTDOWN, 8);
    let row = Review {
        active: true,
        selected: true,
        ..Default::default()
    };
    assert_eq!(row.decide(Turn::Running), Decision::Running);
    let consent = Review {
        can_pause: true,
        ..row
    };
    assert_eq!(consent.decide(Turn::Running), Decision::Pause);
    assert_eq!(consent.decide(Turn::Waiting), Decision::Approval);
    assert_eq!(consent.decide(Turn::Unknown), Decision::Unknown);
    assert_eq!(
        Review {
            selected: false,
            ..consent
        }
        .decide(Turn::Running),
        Decision::Running
    );
    assert_eq!(
        Review {
            cancelled: true,
            ..consent
        }
        .decide(Turn::Running),
        Decision::Running
    );
    assert_eq!(
        Review {
            excluded: true,
            ..consent
        }
        .decide(Turn::Running),
        Decision::ActiveExcluded
    );
    assert_eq!(
        Review {
            claimed: true,
            ..consent
        }
        .decide(Turn::Running),
        Decision::ActiveClaimed
    );
}

#[test]
fn reopening_never_takes_ownership_of_an_unconfirmed_send() {
    use codexdock_core::recovery::{Delivery::*, OnClose::*};
    for queued in [Keep, Cancel, Recheck] {
        assert_eq!(Queued.on_close(queued), queued);
        assert_eq!(Terminal.on_close(queued), Keep);
        for active in [Sending, Submitted, Running, Waiting] {
            assert!(active.active());
            assert_eq!(active.on_close(queued), Recheck);
        }
    }
    assert!(Queued.stoppable() && !Queued.owned());
    assert!(!Sending.stoppable() && !Sending.owned());
    assert!(Running.stoppable() && Running.owned());
    assert!(!Terminal.active() && !Terminal.stoppable());
}

#[test]
fn pending_submissions_and_uncertainty_never_count_as_finished() {
    use codexdock_core::recovery::{BatchProgress, Delivery::*};
    let mut batch = BatchProgress {
        dispatching: true,
        ..Default::default()
    };
    batch.record(Running);
    batch.record(Done);
    assert!(batch.tracking() && batch.restored() && batch.can_yield());
    batch.record(Waiting);
    assert!(!batch.can_yield());
    batch.record(Unknown);
    assert!(!batch.restored());
    for event in [Sending, Submitted, Queued, Failed, Stopped, Terminal] {
        batch.record(event);
    }
    assert!(!batch.tracking());
    assert_eq!(batch.pending(), 3);
    assert_eq!(
        (batch.done, batch.unknown, batch.failed, batch.stopped),
        (1, 1, 1, 1)
    );
}
