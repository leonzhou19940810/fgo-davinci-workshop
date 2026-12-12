// Server: kept in the parent test module to preserve test names and access.

// --- Server enum --------------------------------------------------

#[test]
fn server_default_is_jp() {
    assert_eq!(Server::default(), Server::Jp);
}

#[test]
fn server_display_and_dir_token_match_serde() {
    for s in [Server::Jp, Server::Cn] {
        // Display + dir_token must agree with the serde tag (the
        // value the frontend sees) so JSON, file paths, and stderr
        // logs all line up.
        let serialized = serde_json::to_string(&s).unwrap();
        assert_eq!(serialized, format!("\"{}\"", s));
        assert_eq!(serialized.to_lowercase().trim_matches('"'), s.dir_token());
    }
}

#[test]
fn server_from_str_round_trips_both_cases() {
    // Persisted settings file stores `"JP"` / `"CN"`; defensive
    // lower / mixed-case parsing keeps a hand-edited file working.
    for (input, expected) in [
        ("JP", Server::Jp),
        ("jp", Server::Jp),
        ("Jp", Server::Jp),
        ("CN", Server::Cn),
        ("cn", Server::Cn),
    ] {
        assert_eq!(Server::from_str(input).unwrap(), expected, "input={input}");
    }
    assert!(Server::from_str("us").is_err());
}

#[test]
fn server_serde_uses_uppercase_tag() {
    let value: Server = serde_json::from_str("\"CN\"").unwrap();
    assert_eq!(value, Server::Cn);
    assert!(serde_json::from_str::<Server>("\"cn\"").is_err());
}
