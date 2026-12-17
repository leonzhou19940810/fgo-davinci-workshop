use super::*;

#[test]
fn default_display_skips_all_package_and_sdk_queries() {
    for dump in [
        "Logical Displays: size=1\n  Display 0:\n    mDisplayId=0",
        "LogicalDisplay:\n    mDisplayId=0",
    ] {
        assert_eq!(
            resolve_for_displays(dump, || panic!("must not inspect apps or SDK")),
            Ok(Some(0))
        );
    }
}

#[test]
fn extra_logical_displays_require_lookup_and_preserve_errors() {
    let dump = "Display 0:\n mDisplayId=0\nDisplay 2:\n mDisplayId=2";
    assert_eq!(resolve_for_displays(dump, || Ok(Some(2))), Ok(Some(2)));
    assert_eq!(resolve_for_displays(dump, || Ok(None)), Ok(None));
    assert_eq!(
        resolve_for_displays(dump, || Err("SDK failure".into())),
        Err("SDK failure".into())
    );
    assert!(resolve_for_displays("Display 2:", || Err("lookup".into())).is_err());
    for dump in [
        "",
        "device offline",
        "Physical Display 0:",
        "DisplayDeviceInfo{displayId 0}",
    ] {
        assert!(resolve_for_displays(dump, || panic!("unknown topology")).is_err());
    }
}

/// Simulate ADB responses; unexpected queries fail the test, especially
/// foreground lookups when just one game is running in the background.
fn discover(packages: &[&str], running: &[&str], windows: Option<&str>) -> Result<String, String> {
    running_game_package(|args| match args {
        ["pm", "list", "packages"] => Ok(packages
            .iter()
            .map(|package| format!("package:{package}\r\n"))
            .collect()),
        ["pidof", package] => Ok(if running.contains(package) {
            "123 456\n"
        } else {
            ""
        }
        .into()),
        ["dumpsys", "window"] => Ok(windows.expect("unexpected foreground lookup").into()),
        _ => panic!("unexpected ADB query: {args:?}"),
    })
}

#[test]
fn official_and_channel_packages_are_discovered_without_server_selection() {
    for package in [
        "com.bilibili.fatego",
        "com.aniplex.fategrandorder",
        "com.bilibili.fgo.mi",
        "com.bilibili.fgo.mz",
        "com.tencent.tmgp.fgo",
        "com.bilibili.fgo.uc",
        "com.bilibili.fgo.huawei",
        "com.bilibili.fgo.vivo",
        "com.bilibili.fgo.nearme.gamecenter",
        "other.channel.FGO.custom",
    ] {
        // Return the exact installed package, including its case/suffix.
        assert_eq!(
            discover(&["com.android.launcher", package], &[package], None),
            Ok(package.into())
        );
    }
}

#[test]
fn installed_but_stopped_games_and_unrelated_apps_are_not_selected() {
    assert_eq!(
        discover(&["com.bilibili.fgo.mi"], &[], None),
        Err("请先启动 FGO".into())
    );
    assert!(discover(&["com.android.launcher"], &["com.android.launcher"], None).is_err());
    assert!(discover(&[], &[], None).is_err());
    assert_eq!(
        discover(
            &["com.bilibili.fgo.mi", "com.aniplex.fategrandorder"],
            &["com.bilibili.fgo.mi"],
            None
        ),
        Ok("com.bilibili.fgo.mi".into())
    );
}

#[test]
fn multiple_running_games_prefer_the_focused_candidate() {
    let packages = ["com.aniplex.fategrandorder", "com.bilibili.fgo.mi"];
    assert_eq!(
        discover(
            &packages,
            &packages,
            Some(
                "WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)\n\
                 mFocusedApp=ActivityRecord{ignored com.aniplex.fategrandorder/.Main}\n\
                 mCurrentFocus=Window{a1 u0 com.bilibili.fgo.mi/.MainActivity}"
            )
        ),
        Ok(packages[1].into())
    );
    assert_eq!(
        discover(
            &packages,
            &packages,
            Some(
                "WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)\n\
                 Display: mDisplayId=0\n\
                   mCurrentFocus=Window{a1 u0 com.aniplex.fategrandorder/.Main}\n\
                 Display: mDisplayId=2 (organized)\n\
                   mCurrentFocus=Window{b2 u0 com.bilibili.fgo.mi/.Main}\n\
                 WINDOW MANAGER WINDOWS (dumpsys window windows)\n\
                 mTopFocusedDisplayId=2"
            )
        ),
        Ok(packages[1].into())
    );
}

#[test]
fn anr_history_does_not_override_current_foreground() {
    let packages = ["com.aniplex.fategrandorder", "com.bilibili.fgo.mi"];
    let windows = "WINDOW MANAGER LAST ANR (dumpsys window lastanr)\n\
            WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)\n\
              Display: mDisplayId=1\n\
                mCurrentFocus=Window{a1 u0 com.aniplex.fategrandorder/.Main}\n\
              Display: mDisplayId=2\n\
                mCurrentFocus=Window{b2 u0 com.bilibili.fgo.mi/.Main}\n\
              mTopFocusedDisplayId=1\n\
            WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)\n\
              Display: mDisplayId=1\n\
                mCurrentFocus=Window{a1 u0 com.aniplex.fategrandorder/.Main}\n\
              Display: mDisplayId=2\n\
                mCurrentFocus=Window{b2 u0 com.bilibili.fgo.mi/.Main}\n\
            WINDOW MANAGER WINDOWS (dumpsys window windows)\n\
              mTopFocusedDisplayId=2";
    assert_eq!(focused_package(windows), Some(packages[1]));
    assert_eq!(
        discover(&packages, &packages, Some(windows)),
        Ok(packages[1].into())
    );
}

#[test]
fn uncertain_foreground_falls_back_to_first_running_game() {
    let packages = ["com.bilibili.fgo.mi", "com.aniplex.fategrandorder"];
    for focus in [
        "mCurrentFocus=Window{a1 u0 com.android.launcher/.Main}",
        "mCurrentFocus=null",
        "",
        "mCurrentFocus=Window{a1 u0 com.bilibili.fgo.mi/.Main}\n\
             mCurrentFocus=Window{b2 u0 com.aniplex.fategrandorder/.Main}",
    ] {
        let windows = format!("WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)\n{focus}");
        assert_eq!(
            discover(&packages, &packages, Some(&windows)),
            Ok(packages[1].into())
        );
    }
    // Without the current-section header, do not trust any focus fields.
    let incomplete = "mCurrentFocus=Window{a1 u0 com.bilibili.fgo.mi/.Main}";
    assert_eq!(focused_package(incomplete), None);
    for windows in ["", incomplete] {
        assert_eq!(
            discover(&packages, &packages, Some(windows)),
            Ok(packages[1].into())
        );
    }
}

#[test]
fn adb_query_failures_are_not_reported_as_stopped_games() {
    for failing in ["pm", "pidof"] {
        let result = running_game_package(|args| {
            if args[0] == failing {
                return Err("device offline".into());
            }
            match args[0] {
                "pm" => Ok("package:com.bilibili.fgo.mi\npackage:com.bilibili.fgo.uc".into()),
                "pidof" => Ok("123".into()),
                _ => panic!("unexpected query"),
            }
        });
        assert_eq!(result, Err("device offline".into()));
    }
}

#[test]
fn foreground_query_failure_falls_back_to_first_running_game() {
    let packages = concat!(
        "package:com.bilibili.fgo.uc\n",
        "package:com.bilibili.fgo.mi\n",
        "package:com.aniplex.fategrandorder"
    );
    let result = running_game_package(|args| match args {
        ["pm", "list", "packages"] => Ok(packages.into()),
        ["pidof", "com.aniplex.fategrandorder"] => Ok(String::new()),
        ["pidof", _] => Ok("123".into()),
        ["dumpsys", "window"] => Err("window service unavailable".into()),
        _ => panic!("unexpected ADB query: {args:?}"),
    });
    assert_eq!(result, Ok("com.bilibili.fgo.mi".into()));
}

#[test]
fn boot_identity_ignores_cli_noise_and_cannot_match_empty_or_android_id() {
    assert_eq!(
        boot_id("connected\r\n79882AE6-EAE2-475A-856F-2E45913666B9\r\n"),
        Some("79882ae6-eae2-475a-856f-2e45913666b9".into())
    );
    for invalid in [
        "",
        "device offline",
        "79882ae6eae2475a",
        "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx",
    ] {
        assert!(boot_id(invalid).is_none());
    }
}

#[test]
fn instance_enumeration_excludes_stopped_and_invalid_instances() {
    let indexes = running_indexes(
        r#"{
            "0":{"index":"0","is_android_started":true},
            "2":{"index":"2","is_android_started":false},
            "4":{"is_android_started":true},
            "9":{"index":8,"is_android_started":true},
            "bad":{"index":"-1","is_android_started":true}
        }"#,
    )
    .unwrap();
    assert_eq!(indexes, [0, 4, 8]);
    assert!(running_indexes("not JSON").is_err());
}

#[test]
fn single_map_and_array_reports_share_running_and_endpoint_rules() {
    let single = r#"{"index":0,"is_android_started":true,"adb_port":16384}"#;
    let process = r#"{"index":"0","is_process_started":true,"adb_port":"16384"}"#;
    for info in [
        single.to_owned(),
        format!("\u{feff}{single}"),
        format!(r#"{{"0":{single},"1":{{"is_android_started":false}}}}"#),
        format!("\u{feff}[{process}]"),
        process.to_owned(),
    ] {
        assert_eq!(running_indexes(&info).unwrap(), [0]);
        assert_eq!(parse_endpoints(&info), [(0, "127.0.0.1:16384".into())]);
    }
    let invalid = r#"[{"index":1,"is_process_started":true,"adb_port":0},
        {"index":2,"is_process_started":true,"adb_port":65536},
        {"index":3,"is_process_started":true},{"index":4,"adb_port":16384},
        {"is_android_started":true,"adb_port":16384}]"#;
    assert!(running_indexes(invalid).unwrap().is_empty());
    assert!(parse_endpoints(invalid).is_empty());
}

#[test]
fn endpoints_only_for_running_vms_with_valid_ports() {
    let info = r#"{"0":{"is_android_started":true,"adb_host_ip":"127.0.0.1","adb_port":16384},
        "1":{"index":"1","is_android_started":true,"adb_port":"16416"},
        "2":{"index":2,"is_android_started":true,"adb_host_ip":"127.0.0.2","adb_port":16448},
        "3":{"is_android_started":false,"adb_port":16480},
        "4":{"is_android_started":true,"adb_port":70000}}"#;
    assert_eq!(
        parse_endpoints(info),
        vec![
            (0, "127.0.0.1:16384".into()),
            (1, "127.0.0.1:16416".into()),
            (2, "127.0.0.2:16448".into())
        ]
    );
    assert!(parse_endpoints("bad output").is_empty());
}

#[test]
fn stale_mumu_path_only_matters_on_mumu() {
    let stale = Some(Path::new("missing-mumu-installation"));
    for result in [Err("timeout".into()), Ok(" \n".into())] {
        let mut attempts = 0;
        let probe = display_probe(|| {
            attempts += 1;
            result.clone()
        });
        assert!(matches!(probe, DisplayProbe::ProbeFailed(_)));
        assert_eq!(attempts, 2);
    }
    assert!(resolve_device_displays("", stale, || panic!("no SDK")).is_err());
    let mut replies = [Err("timeout".into()), Ok("Display 0:\nMuMuScreen".to_owned())].into_iter();
    assert!(matches!(
        display_probe(|| replies.next().unwrap()),
        DisplayProbe::ConfirmedMumu(_)
    ));
    assert!(matches!(
        display_probe(|| Ok("Display 0:".into())),
        DisplayProbe::ConfirmedNonMumu(_)
    ));
    for output in [
        "Display 0:\nDisplay 2:",
        "DisplayDeviceInfo{LDPlayer}",
        "Display States:\n  mDisplayId=0",
    ] {
        assert_eq!(
            resolve_device_displays(output, stale, || panic!("must skip SDK")),
            Ok(Some(0))
        );
    }
    assert!(
        resolve_device_displays("Display 0:\nMuMuScreen", stale, || panic!())
            .unwrap_err()
            .contains("安装路径")
    );
}

#[test]
fn successful_shell_errors_or_unstructured_text_never_confirm_display_zero() {
    for output in [
        "Permission Denial: can't dump Display",
        "Can't find service: display",
        "SecurityException: DISPLAY MANAGER",
        "Exception occurred",
        "Error: Display 0: MuMuScreen",
        "DISPLAY MANAGER (dumpsys display)",
        "Display States:",
        "DisplayDeviceInfo{\"Built-in Screen\": 1920 x 1080",
        "DisplayDeviceInfo{}",
        "Unexpected notice mentioning Display 0: inline",
        "Failed to inspect mDisplayId=0",
        "Unable to query Display 0:",
        "LDPlayer",
        "random unrelated text",
        "BlueStacks",
    ] {
        let mut attempts = 0;
        assert!(matches!(
            display_probe(|| {
                attempts += 1;
                Ok(output.into())
            }),
            DisplayProbe::ProbeFailed(_)
        ));
        assert_eq!(attempts, 2);
        assert!(resolve_device_displays(output, None, || panic!()).is_err());
    }
    assert!(check_display_output(true, b"", b"Can't find service: display\n").is_err());
    assert!(check_display_output(false, b"Display 0:\n", b"").is_err());
    assert_eq!(
        check_display_output(true, b"Display 0:\n", b"").unwrap(),
        "Display 0:\n"
    );
    let ordinary = "DISPLAY MANAGER (dumpsys display)\n  Display 0:\n    mDisplayId=0\nDisplayDeviceInfo{\"Built-in Screen\": 1920 x 1080}";
    let mut replies = ["Permission Denial", ordinary].into_iter();
    assert!(matches!(
        display_probe(|| Ok(replies.next().unwrap().into())),
        DisplayProbe::ConfirmedNonMumu(_)
    ));
}

#[test]
fn display_tree_takes_precedence_over_android_diagnostic_fields() {
    let ordinary = r#"DISPLAY MANAGER (dumpsys display)
  DisplayDeviceInfo{"Built-in Screen": 1920 x 1080, type INTERNAL}
  mLastError=0
  DisplayDeviceConfig file not found
  WifiDisplayAdapter: connection failed, unable to connect"#;
    let mumu = r#"DISPLAY MANAGER (dumpsys display)
  mDisplayDeviceInfo=DisplayDeviceInfo{"mumuScreen": 1920 x 1080, type VIRTUAL}
  errorCount=0
  DisplayDeviceConfig file not found"#;
    assert_eq!(display_kind(ordinary), Ok(false));
    assert_eq!(display_kind(mumu), Ok(true));
    for dump in [ordinary, mumu] {
        for warning in [
            "* daemon started successfully",
            "* daemon not running; starting now at tcp:5037\r\n\r\n* daemon started successfully",
            "adb: warning: using a different server port",
        ] {
            let read = || check_display_output(true, dump.as_bytes(), warning.as_bytes());
            assert_eq!(read().unwrap(), dump);
            match display_probe(read) {
                DisplayProbe::ConfirmedNonMumu(_) => assert_eq!(dump, ordinary),
                DisplayProbe::ConfirmedMumu(_) => assert_eq!(dump, mumu),
                DisplayProbe::ProbeFailed(e) => panic!("{e}"),
            }
            assert!(check_display_output(true, b"DISPLAY MANAGER", warning.as_bytes()).is_err());
            assert!(check_display_output(false, dump.as_bytes(), warning.as_bytes()).is_err());
        }
        assert!(check_display_output(false, dump.as_bytes(), b"error: offline").is_err());
    }
}

#[test]
fn fatal_shell_output_beats_a_partial_display_tree_even_on_success() {
    for fatal in [
        "Permission Denial", "PERMISSION denied", "Can't find service: display",
        "java.lang.SecurityException", "Exception occurred",
    ] {
        for tree in ["Display 0:", "DisplayDeviceInfo{mumuScreen}"] {
            for output in [format!("{tree}\n{fatal}"), format!("{fatal}\n{tree}")] {
                assert_eq!(display_kind(&output), Err("设备拒绝或未完成显示查询".into()));
                assert!(matches!(display_probe(|| Ok(output.clone())), DisplayProbe::ProbeFailed(_)));
            }
        }
        assert!(check_display_output(true, b"Display 0:", format!("adb: warning: {fatal}").as_bytes()).is_err());
    }
}

#[test]
fn non_whitelisted_stderr_retries_once_then_fails_even_with_display_zero() {
    for error in [
        "Can't find service: display",
        "warning",
        "* daemon started successfully\nunknown message",
        "* daemon not running; starting now at tcp:5037\nCan't find service: display",
        "adb: warning: device offline", "adb: warning: device not found",
        "adb: warning: unauthorized", "adb: warning: ERROR: no devices",
        "* daemon not running; starting now FAILED", "adb: warning: failed to start",
        "adb: error: offline\n* daemon started successfully",
    ] {
        assert!(check_display_output(true, b"Display 0:", error.as_bytes()).is_err(), "{error}");
        let mut attempts = 0;
        let result = display_probe(|| {
            attempts += 1;
            check_display_output(true, b"Display 0:", error.as_bytes())
        });
        assert_eq!(attempts, 2);
        assert!(matches!(result, DisplayProbe::ProbeFailed(reason) if reason.contains(error)));
    }
}

#[test]
fn unstructured_display_errors_cannot_identify_mumu() {
    for text in ["error: mumuscreen not found", "Permission Denial: display", "Can't find service: display"] {
        assert_eq!(display_kind(text), Err("设备拒绝或未完成显示查询".into()));
    }
    for text in ["", "mumuScreen", "DISPLAY MANAGER (dumpsys display)"] {
        assert_eq!(display_kind(text), Err("未返回有效的 Android 显示信息".into()));
        assert!(check_display_output(true, text.as_bytes(), b"error: offline").is_err());
    }
}

#[test]
fn sdk_verification_rejects_untrusted_and_accepts_verified_dll() {
    let sdk = std::path::PathBuf::from("external_renderer_ipc.dll");
    use crate::platform::publisher::VerificationError::*;
    assert!(verify_sdk_with::<()>(None, |_| Ok(())).is_err());
    for (failure, reason) in [
        (Timeout, "超时"),
        (Spawn, "无法启动系统 PowerShell"),
        (ExitFailed, "PowerShell 验签进程异常退出"),
        (Image, "锁定"),
        (InvalidResponse, "完整"),
    ] {
        let message = verify_sdk_with::<()>(Some(sdk.clone()), |_| Err(failure)).unwrap_err();
        assert!(message.contains(reason) && !message.contains("签名校验未通过"));
    }
    assert!(verify_sdk_with::<()>(Some(sdk.clone()), |_| Err(Untrusted))
        .unwrap_err()
        .contains("签名校验未通过"));
    let (verified_path, token) = verify_sdk_with(Some(sdk.clone()), |path| {
        (path == sdk.as_path())
            .then_some("verified-handle")
            .ok_or(Untrusted)
    })
    .unwrap();
    assert_eq!(verified_path, sdk);
    assert_eq!(token, "verified-handle");
}

#[test]
fn discovery_uses_only_fixed_process_layouts_and_complete_installs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("MuMu");
    let main = root.join("nx_main");
    let device = root.join("nx_device/12.0/shell/MuMuNxDevice.exe");
    std::fs::create_dir_all(&main).unwrap();
    std::fs::write(main.join("MuMuManager.exe"), b"isolated").unwrap();
    assert!(installation_root("install", &root).is_none());
    let player = main.join("MuMuNxMain.exe");
    std::fs::write(&player, b"core").unwrap();
    std::fs::create_dir_all(device.parent().unwrap()).unwrap();
    std::fs::write(&device, b"device").unwrap();
    for (source, path) in [
        ("install", &root),
        ("process", &player),
        ("process", &device),
    ] {
        assert_eq!(installation_root(source, path).as_ref(), Some(&root));
    }
    std::fs::remove_file(&player).unwrap();
    assert_eq!(installation_root("process", &device).as_ref(), Some(&root));
    #[cfg(unix)]
    {
        let alias = root.with_file_name("redirect");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        assert!(installation_root("install", &alias).is_none());
        std::os::unix::fs::symlink(&main, root.join("shell")).unwrap();
        assert!(installation_root("process", &root.join("shell/MuMuNxMain.exe")).is_none());
    }
    let unrelated = root.join("unrelated/deep/MuMuPlayer.exe");
    std::fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
    std::fs::write(&unrelated, b"unrelated").unwrap();
    assert!(installation_root("process", &unrelated).is_none());
    assert!(installation_root("process", &main.join("MuMuManager.exe")).is_none());
    assert!(installation_root("install", &unrelated).is_none());
}
