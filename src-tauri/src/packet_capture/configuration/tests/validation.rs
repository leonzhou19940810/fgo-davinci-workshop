// Validation: kept in the parent test module to preserve test names and access.

#[test]
fn version_requirement_compares_numbers_and_leaves_unknown_versions_for_capability_checks() {
    for version in [
        "3.3.5",
        "3.3.9",
        "3.3.9.1",
        "3.3.9-beta.1",
        "3.3.10",
        "3.4.0",
        "4.0.0",
    ] {
        assert_eq!(
            reqable_version(format!("  versionName={version}\r\n").as_bytes()).unwrap(),
            version
        );
    }
    for version in ["3.3.4", "3.2.99", "2.99.99"] {
        assert!(
            reqable_version(format!("versionName={version}\n").as_bytes())
                .unwrap_err()
                .contains("或以上版本")
        );
    }
    for info in [
        "",
        "versionName=",
        "versionName=3.3",
        "versionName=3.3.9.1",
        "versionName=unknown",
    ] {
        assert!(reqable_version(info.as_bytes()).is_ok());
    }
}

#[test]
fn newer_versions_can_be_configured_and_report_the_installed_version() {
    for version in [
        "3.3.5",
        "3.3.9",
        "3.3.9.1",
        "3.3.9-beta.1",
        "3.3.10",
        "3.4.0",
        "4.0.0",
    ] {
        let (result, _) = fake(Scenario {
            version: Some(version),
            ..Default::default()
        });
        assert_eq!(result.unwrap().reqable_version, version);
    }
}

#[test]
fn malformed_unknown_or_oversized_configuration_is_rejected() {
    assert!(parse_config(b"invalid").is_err());
    assert!(parse_config(b"[]").is_err());
    assert!(parse_config(&vec![b' '; MAX_CONFIG_SIZE + 1]).is_err());
    for field in [
        "androidApps",
        "vpnMode",
        "autoCapture",
        "hostMode",
        "androidAppsBypass",
    ] {
        let mut config = original();
        config[field] = serde_json::Value::Null;
        assert!(parse_config(&serde_json::to_vec(&config).unwrap()).is_err());
    }
}

#[test]
fn unverified_legacy_pip_key_is_preserved_without_becoming_a_capture_requirement() {
    for value in [
        serde_json::json!(true),
        serde_json::json!(false),
        Value::Null,
        serde_json::json!("legacy"),
    ] {
        let mut old = original();
        old["pipMode"] = value.clone();
        assert!(parse_config(&serde_json::to_vec(&old).unwrap()).is_ok());
        let configured = game_config(target::package(Server::Cn), old);
        assert_eq!(configured["pipMode"], value);
        assert_eq!(
            game_config(target::package(Server::Cn), configured.clone()),
            configured
        );
    }
}

#[test]
fn configuration_checks_prerequisites_before_stopping_or_writing() {
    for scenario in [
        Scenario {
            old_version: true,
            ..Default::default()
        },
        Scenario {
            missing_game: true,
            ..Default::default()
        },
        Scenario {
            no_root: true,
            ..Default::default()
        },
        Scenario {
            invalid_config: true,
            ..Default::default()
        },
    ] {
        let (result, commands) = fake(scenario);
        assert!(result.is_err());
        assert!(!commands.iter().any(
            |command| command.contains("force-stop") || command.contains("MASH_CONFIG_WRITTEN")
        ));
    }
}

#[test]
fn missing_managed_fields_can_be_filled_and_unrelated_readback_changes_are_allowed() {
    let partial = parse_config(br#"{"proxyPort":9123}"#).unwrap();
    let desired = game_config(PACKAGE, partial);
    assert_eq!(desired["proxyPort"], 9123);
    let mut actual = desired.clone();
    actual["proxyPort"] = serde_json::json!(9000);
    assert!(managed_fields_match(&desired, &actual));
    actual["vpnMode"] = serde_json::json!(false);
    assert!(!managed_fields_match(&desired, &actual));
}

#[test]
fn start_accepts_capture_preferences_but_rejects_a_filter_that_excludes_the_game() {
    let mut config = game_config(PACKAGE, serde_json::json!({}));
    config["autoCapture"] = true.into();
    config["hostMode"] = true.into();
    assert!(capture_warnings(PACKAGE, &config).unwrap().is_empty());
    config["androidApps"] = serde_json::json!([PACKAGE, "other.app"]);
    assert!(!capture_warnings(PACKAGE, &config).unwrap().is_empty());
    config["androidAppsBypass"] = true.into();
    assert!(capture_warnings(PACKAGE, &config).is_err());
    config["androidApps"] = serde_json::json!(["other.app"]);
    assert!(capture_warnings(PACKAGE, &config).is_ok());
    config["androidAppsBypass"] = false.into();
    assert!(capture_warnings(PACKAGE, &config).is_err());
    assert!(capture_warnings(PACKAGE, &serde_json::json!({})).is_ok());
}
