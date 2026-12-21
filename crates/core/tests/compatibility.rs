//! Exercise both adapters' data contracts without opening a database, a
//! network connection, a real account directory or a platform credential store.
use codexdock_core::{
    account::{flagged, Format, MarkTime},
    credits::parse_reset_credits_snapshot,
    nodes,
    portable::{self, CodexPortableAccountMetadata, Document},
    quota::{Fit, Limits, Thresholds},
    upstream::CodexQuota,
};
use serde_json::json;

#[test]
fn old_integer_quota_round_trips_and_missing_windows_stay_unknown() {
    let legacy = json!({
        "hourly_percentage": 80, "hourly_window_present": true, "hourly_reset_time": 5000,
        "weekly_percentage": 60, "weekly_window_present": true, "weekly_reset_time": 6000,
        "raw_data": {"retained": true}
    });
    let snapshot: CodexQuota = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(snapshot.fractional_remaining, [None; 2]);
    let saved = serde_json::to_value(&snapshot).unwrap();
    for (key, value) in legacy.as_object().unwrap() {
        assert_eq!(&saved[key], value);
    }
    let classify = |quota: &CodexQuota| {
        Limits::from_quota(Some(quota), None).classify(
            Thresholds::default(),
            1000.,
            950.,
            false,
            false,
        )
    };
    assert_eq!(classify(&snapshot), Fit::Ready);
    let mut missing = saved;
    missing
        .as_object_mut()
        .unwrap()
        .remove("weekly_window_present");
    assert_eq!(
        classify(&serde_json::from_value(missing).unwrap()),
        Fit::Unknown
    );
}

#[test]
fn account_aliases_keep_the_original_flag_without_inventing_a_timestamp() {
    let Some(Document::Single(row)) = portable::decode(
        r#"{"accountEmail":"demo@example.invalid","accountName":"alias","folder_name":"group","tags":[" A ","降智","a"]}"#,
    ) else {
        panic!("legacy account rejected")
    };
    let data = CodexPortableAccountMetadata::from_value(&row);
    assert_eq!(data.account_name.as_deref(), Some("alias"));
    assert_eq!(data.group_name.as_deref(), Some("group"));
    let raw = data.tags.unwrap();
    assert!(flagged(&raw));
    let contact = Format::TaggedContact;
    let profile = Format::SeparateFlag;
    assert_eq!(contact.tags(&raw).unwrap(), ["A", "降智", "a"]);
    assert_eq!(profile.tags(&raw).unwrap(), ["A"]);
    for format in [contact, profile] {
        assert_eq!(format.mark_time(true, true, false), MarkTime::Keep);
    }
}

#[test]
fn reset_credit_snapshots_keep_old_names_units_and_missing_values() {
    let credits = json!([
        {"status":"available","expiresAt":4102444800000_i64},
        {"status":"available","expiresAt":4102444810_i64}
    ]);
    for payload in [
        json!({"availableCount":2, "credits":credits}),
        json!({"data":{"available_count":2, "credits":credits}}),
    ] {
        assert_eq!(
            parse_reset_credits_snapshot(&payload),
            (Some(2), Some(4102444800))
        );
    }
    assert_eq!(parse_reset_credits_snapshot(&json!(null)), (None, None));
}

#[test]
fn imported_node_isolated_from_file_level_routes_and_local_settings() {
    let yaml = br#"
allow-lan: true
external-controller: 0.0.0.0:8000
rules: ["MATCH,DIRECT"]
proxies:
  - &node {name: Example, type: http, server: example.invalid, port: "8123"}
  - {<<: *node, name: Other, port: 8124}
  - {<<: *node, name: Invalid, skip-cert-verify: true}
"#;
    let (mut nodes, skipped) = nodes::parse(yaml).unwrap();
    assert_eq!((nodes.len(), skipped), (2, 1));
    let config = nodes::config(nodes.remove(0).value, 10001);
    assert_eq!(config["allow-lan"], false);
    assert_eq!(config["bind-address"], "127.0.0.1");
    assert_eq!(config["mixed-port"], 10001);
    assert_eq!(config["proxies"][0]["port"], 8123);
    assert_eq!(config["rules"], json!(["MATCH,dock-node", "MATCH,REJECT"]));
    assert!(config.get("external-controller").is_none());
}

#[test]
fn proxy_environment_keeps_local_bypass_and_platform_overrides() {
    use codexdock_core::nodes::{browser_route, environment, http_address, http_url, Environment};
    use std::collections::HashMap;
    let url = http_url(http_address("localhost:8040").unwrap());
    assert_eq!(url, "http://127.0.0.1:8040");
    assert_eq!(browser_route(&url), "--proxy-server=http://127.0.0.1:8040");
    assert_eq!(browser_route(""), "--no-proxy-server");
    assert!(http_address("http://name@localhost:8040").is_err());
    let win: HashMap<_, _> = environment(&url, Environment::Windows).collect();
    let mac: HashMap<_, _> = environment(&url, Environment::Posix).collect();
    for map in [&win, &mac] {
        assert_eq!(map["HTTPS_PROXY"], url);
        assert!(map["NO_PROXY"].contains("127.0.0.1"));
    }
    assert_eq!(win["ALL_PROXY"], url);
    assert_eq!(win["NODE_USE_ENV_PROXY"], "1");
    assert_eq!(mac["https_proxy"], url);
    assert_eq!(mac["ALL_PROXY"], "");
    assert!(environment("", Environment::Posix)
        .all(|(k, v)| k.eq_ignore_ascii_case("NO_PROXY") || v.is_empty()));
}
