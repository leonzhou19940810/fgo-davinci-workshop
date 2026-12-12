// Decoding: kept in the parent test module to preserve test names and access.

#[test]
fn jp_matching_requires_the_exact_host_and_login_path_and_removes_private_queries() {
    assert_eq!(
        target_url(Server::Jp, JP_URL).unwrap(),
        "https://game.fate-go.jp/login/top"
    );
    assert!(target_url(Server::Jp, "https://game.fate-go.jp/login/top").is_some());
    for wrong in [
        JP_URL.replace("https:", "http:"),
        JP_URL.replace("game.fate-go.jp", "game.fate-go.jp.evil.test"),
        JP_URL.replace("game.fate-go.jp", "evilgame.fate-go.jp"),
        JP_URL.replace("game.fate-go.jp", "game.fate-go.us"),
        JP_URL.replace("game.fate-go.jp", "game.fate-go.jp:444"),
        JP_URL.replace("game.fate-go.jp", "user:secret@game.fate-go.jp"),
        JP_URL.replace("/login/top", "/login/topExtra"),
        JP_URL.replace("/login/top", "/login/top/"),
        JP_URL.replace("/login/top", "/other?_key=toplogin"),
        URL.into(),
    ] {
        assert!(target_url(Server::Jp, &wrong).is_none(), "{wrong}");
    }
    assert!(target_url(Server::Cn, JP_URL).is_none());
}

#[test]
fn matching_requires_cn_ac_php_and_exact_query_selector_without_disclosing_other_parameters() {
    let matched = target_url(Server::Cn, URL).unwrap();
    assert!(matched.ends_with("ac.php?_key=toplogin"));
    assert!(!matched.contains("private"));
    assert!(!matched.contains("secret"));
    for wrong in [
        URL.replace("ac.php", "login.php"),
        URL.replace("toplogin", "otherAction"),
        URL.replace("toplogin", "toploginExtra"),
        URL.replace(".bilibiligame.net", ".bilibiligame.net.evil.test"),
        URL.replace("https:", "http:"),
        format!("{URL}&_key=another"),
        "https://game.fate-go.jp/login/top?_key=toplogin".into(),
    ] {
        assert!(target_url(Server::Cn, &wrong).is_none());
    }
    assert!(target_url(
        Server::Cn,
        &URL.replace("le1-ios-fate", "line3-s2-bili-fate")
    )
    .is_some());
    assert!(target_url(Server::Cn, &URL.replace("_key=toplogin", "_key=%74oplogin")).is_some());
}

#[test]
fn body_reading_handles_inline_base64_and_files_without_lossy_utf8() {
    let expected = "从者数据".as_bytes();
    for body in [
        Body {
            text: "从者数据".into(),
            encoding: "utf8".into(),
        },
        Body {
            text: STANDARD.encode(expected),
            encoding: "base64".into(),
        },
        Body {
            text: "/data/user/0/com.reqable.android/cache/body".into(),
            encoding: "file".into(),
        },
    ] {
        assert_eq!(
            body_bytes(body, &mut |_| Ok(expected.to_vec())).unwrap(),
            expected
        );
    }
    assert!(body_bytes(
        Body {
            text: "!".into(),
            encoding: "base64".into()
        },
        &mut |_| panic!()
    )
    .is_err());
    assert!(body_bytes(
        Body {
            text: "".into(),
            encoding: "other".into()
        },
        &mut |_| panic!()
    )
    .is_err());
    assert!(body_bytes(
        Body {
            text: "x".repeat(MAX_BODY + 1),
            encoding: "utf8".into()
        },
        &mut |_| panic!()
    )
    .is_err());
    assert_eq!(
        raw_body(vec![0xff, 0x00]).unwrap(),
        ("Base64（二进制响应）".into(), "/wA=".into())
    );
}

#[test]
fn only_reqable_cache_paths_are_readable_and_symlinks_are_resolved_before_reading() {
    for bad in [
        "/data/user/0/com.reqable.android/files/certificate/capture.bin",
        "/data/user/0/com.reqable.android/cache/../files/certificate/capture.bin",
        "/data/user/0/com.reqable.android/cache/%2e%2e/private",
        "/data/user/0/com.reqable.android/cache/a\nb",
        "file://external/data/user/0/com.reqable.android/cache/body",
        "/sdcard/unrelated/file",
        "/etc/passwd",
    ] {
        assert!(cache_path(bad).is_err());
    }
    assert!(cache_path("file:///data/user/0/com.reqable.android/cache/body").is_ok());
    assert!(cache_path("/data/user/0/com.reqable.android/files/tmp/body").is_ok());
    let mut read_binary = false;
    let result = read_cache(
        "device",
        "/data/user/0/com.reqable.android/cache/body",
        &mut |args| {
            let command = args.last().unwrap();
            if command.contains("id -u") {
                return Ok(b"0\n".to_vec());
            }
            if command.contains("readlink -f") {
                return Ok(
                    b"/data/user/0/com.reqable.android/files/certificate/capture.bin\n".to_vec(),
                );
            }
            read_binary = true;
            panic!("must not read a symlink outside the cache");
        },
    );
    assert!(result.is_err());
    assert!(!read_binary);
}

#[test]
fn cache_reads_use_binary_exec_out_and_reject_partial_files() {
    for partial in [false, true] {
        let mut commands = Vec::new();
        let result = read_cache(
            "device",
            "/data/user/0/com.reqable.android/cache/body",
            &mut |args| {
                commands.push(args.join(" "));
                let command = args.last().unwrap();
                if command.contains("id -u") {
                    Ok(b"0\n".to_vec())
                } else if command.contains("readlink -f") {
                    Ok(b"/data/user/0/com.reqable.android/cache/body\n".to_vec())
                } else if command.contains("stat -c") {
                    Ok(b"4\n".to_vec())
                } else {
                    assert_eq!(args[2], "exec-out");
                    Ok(if partial {
                        vec![0, 255]
                    } else {
                        vec![0, 255, 13, 10]
                    })
                }
            },
        );
        if partial {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap(), [0, 255, 13, 10]);
        }
        assert!(commands.iter().any(|command| command.contains("exec-out")));
    }
}

#[test]
fn raw_encoded_body_is_never_replaced_by_decoded_json_or_pretty_printing() {
    let json = r#"{"cache":{"userItem":[{"itemId":100,"num":5}]}}"#;
    let encoded = URL_SAFE.encode(json).replace('=', "%3D");
    for text in [json.to_string(), encoded] {
        let (format, raw) = raw_body(text.as_bytes().to_vec()).unwrap();
        assert_eq!(format, "原始响应");
        assert_eq!(raw, text);
        assert_eq!(
            decoded_json(&raw).unwrap(),
            serde_json::from_str::<serde_json::Value>(json).unwrap()
        );
    }
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(json.as_bytes()).unwrap();
    assert_eq!(raw_body(encoder.finish().unwrap()).unwrap().1, json);
    assert_eq!(
        raw_body(b"raw-response\r\n".to_vec()).unwrap().1,
        "raw-response\r\n"
    );
}
