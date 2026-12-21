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
