use codexdock_core::catalog::{
    matches_labels, matches_quality, merge_labels, resolve, Access, Availability, Evidence::*, Row,
    Scope, Workspace,
};

#[test]
fn group_and_tag_filters_must_both_match_whole_labels() {
    let tags = ["A1".to_string(), "日常".to_string()];
    assert!(matches_labels("", &[], "", ""));
    assert!(matches_labels("开发", &[], "开发", ""));
    assert!(matches_labels("", &tags, "", "A1"));
    assert!(matches_labels("开发", &tags, "开发", "日常"));
    assert!(!matches_labels("开发", &tags, "开", "日常"));
    assert!(!matches_labels("开发", &tags, "开发", "A"));
    assert!(!matches_labels("开发", &tags, "", "a1"));
}

#[test]
fn strongest_verified_match_wins_without_touching_native_files() {
    let evidence = [
        Email,
        Legacy,
        MissingOrganization,
        Session,
        Session,
        Exact,
        Exact,
    ];
    for (end, expected) in [(7, 5), (5, 3), (3, 2), (2, 1)] {
        assert_eq!(
            resolve(evidence[..end].iter().copied().enumerate(), |_| panic!()),
            Some(expected)
        );
    }
    let same_mail = [(2, Email), (5, Email)];
    assert_eq!(resolve(same_mail, |_| true), None);
    assert_eq!(resolve(same_mail, |i| i == 5), Some(5));
    assert_eq!(resolve(same_mail, |_| false), None);
}

#[test]
fn old_workspace_is_upgradeable_but_a_different_organization_is_not() {
    let legacy: Workspace = serde_json::from_str("{}").unwrap();
    let partial: Workspace = serde_json::from_str(r#"{"account_id":"id"}"#).unwrap();
    let full = Workspace {
        organization_id: Some("org".into()),
        ..partial.clone()
    };
    let other = Workspace {
        organization_id: Some("other".into()),
        ..partial.clone()
    };
    assert_eq!(other.evidence(&full), None);
    assert_eq!(legacy.evidence(&full), Some(Legacy));
    assert_eq!(partial.evidence(&full), Some(MissingOrganization));
    assert_eq!(full.evidence(&full), Some(Exact));
    assert_eq!(full.evidence(&legacy), Some(Email));
    assert_eq!(
        serde_json::to_string(&full).unwrap(),
        r#"{"account_id":"id","organization_id":"org"}"#
    );
}

#[test]
fn importing_twice_keeps_local_notes_and_empty_fields() {
    let mut group = "one".to_owned();
    let mut note = "local".to_owned();
    let mut tags = vec!["tag".to_owned()];
    for first in [true, false] {
        assert_eq!(
            merge_labels(&mut group, &mut note, &mut tags, "two", "", &[]),
            first
        );
        assert_eq!(group, "two");
        assert_eq!(note, "local");
        assert_eq!(tags, ["tag"]);
    }
}

#[test]
fn explicit_and_automatic_assignment_keep_different_flag_rules() {
    let account = Availability {
        flagged: true,
        authorized: true,
        ..Default::default()
    };
    assert_eq!(account.access(false), Access::Available);
    assert_eq!(account.access(true), Access::Flagged);
    for auto in [false, true] {
        assert_eq!(
            Availability {
                assigned: true,
                ..account
            }
            .access(auto),
            Access::Assigned
        );
        assert_eq!(
            Availability {
                authorized: false,
                ..account
            }
            .access(auto),
            Access::Unauthorized
        );
        assert_eq!(
            Availability {
                busy: true,
                ..account
            }
            .access(auto),
            Access::Busy
        );
        assert_eq!(
            Availability {
                archived: true,
                ..account
            }
            .access(auto),
            Access::Archived
        );
    }
    let free = Row {
        ready: true,
        ..Default::default()
    };
    assert!(Scope::Free.matches(free));
    assert!(!Scope::Free.matches(Row {
        bound: true,
        ..free
    }));
    assert!(!Scope::Free.matches(Row {
        running: true,
        ..free
    }));
    assert!(!Scope::All.matches(Row {
        archived: true,
        ..free
    }));
    assert!(matches_quality(true, None));
    assert!(!matches_quality(true, Some(false)));
}
