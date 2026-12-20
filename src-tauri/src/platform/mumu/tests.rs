use super::*;

fn running_game_package(
    query: impl FnMut(&[&str]) -> Result<String, String>,
) -> Result<(String, Option<u32>), String> {
    running_game_evidence(query).map(|target| (target.package, target.window))
}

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

/// Simulate a selected ADB transport, including the display snapshot.
fn discover(packages: &[&str], running: &[&str], windows: Option<&str>) -> Result<String, String> {
    running_game_package(|args| match args {
        ["pm", "list", "packages"] => Ok(packages
            .iter()
            .map(|package| format!("package:{package}\r\n"))
            .collect()),
        ["pidof", package] => Ok(if running.contains(package) {
            "123\n"
        } else {
            ""
        }
        .into()),
        ["dumpsys", "window", ..] => Ok(windows.unwrap_or_default().into()),
        ["ps", "-A"] => Ok(String::new()),
        _ => panic!("unexpected ADB query: {args:?}"),
    })
    .map(|(name, _)| name)
}

#[test]
fn official_and_channel_packages_are_discovered_without_server_selection() {
    for package in [
        "com.bilibili.fatego",
        "com.bilibili.fatego.channel",
        "com.komoe.fgomycard",
        "com.komoe.fgomycard2",
        "com.xiaomeng.fategrandorderX",
        "com.netmarble.fgok",
        "com.aniplex.fategrandorder",
        "com.aniplex.fategrandorder.en",
        "com.xiaomeng.fategrandorder",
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
fn fgo_substrings_in_unrelated_packages_are_not_game_evidence() {
    for package in [
        "com.fgol.HungrySharkEvolution",
        "com.reqable.android",
        "com.android.systemui",
        "com.android.launcher3",
        "android",
        "org.example.fgomycard",
        "org.example.fgok",
        "com.example.fategrandorderhelper",
        "com.bilibili.fatego:service",
        "com.fgo.bad;command",
    ] {
        assert!(!is_game_package(package), "{package}");
        let window =
            format!("{WINDOW_HEADER}\nDisplay #0\nmCurrentFocus=Window{{a u0 {package}/.Main}}");
        assert_eq!(
            discover(&[package], &[package], Some(&window)),
            Err("请先启动 FGO".into())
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
    let unscoped = format!(
        "{WINDOW_HEADER}\nmCurrentFocus=Window{{a1 u0 {}/.MainActivity}}",
        packages[1]
    );
    assert!(discover(&packages, &packages, Some(&unscoped)).is_err());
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
    assert_eq!(game_windows(windows).top, Some(2));
    assert_eq!(
        discover(&packages, &packages, Some(windows)),
        Ok(packages[1].into())
    );
}

#[test]
fn uncertain_foreground_never_guesses_between_running_games() {
    let packages = ["com.bilibili.fgo.mi", "com.aniplex.fategrandorder"];
    for focus in [
        "mCurrentFocus=Window{a1 u0 com.android.launcher/.Main}",
        "mCurrentFocus=null",
        "",
        "mCurrentFocus=Window{a1 u0 com.bilibili.fgo.mi/.Main}\n\
             mCurrentFocus=Window{b2 u0 com.aniplex.fategrandorder/.Main}",
    ] {
        let windows = format!("WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)\n{focus}");
        assert!(discover(&packages, &packages, Some(&windows)).is_err());
    }
    // Without the current-section header, do not trust any focus fields.
    let incomplete = "mCurrentFocus=Window{a1 u0 com.bilibili.fgo.mi/.Main}";
    assert!(game_windows(incomplete).games.is_empty());
    for windows in ["", incomplete] {
        assert!(discover(&packages, &packages, Some(windows)).is_err());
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
                "dumpsys" | "ps" => Err("device offline".into()),
                _ => panic!("unexpected query"),
            }
        });
        assert_eq!(result, Err("device offline".into()));
    }
}

#[test]
fn foreground_query_failure_never_guesses_between_running_games() {
    let packages = concat!(
        "package:com.bilibili.fgo.uc\n",
        "package:com.bilibili.fgo.mi\n",
        "package:com.aniplex.fategrandorder"
    );
    let result = running_game_package(|args| match args {
        ["pm", "list", "packages"] => Ok(packages.into()),
        ["pidof", "com.aniplex.fategrandorder"] => Ok(String::new()),
        ["pidof", _] => Ok("123".into()),
        ["ps", "-A"] => Ok(String::new()),
        ["dumpsys", "window", ..] => Err("window service unavailable".into()),
        _ => panic!("unexpected ADB query: {args:?}"),
    });
    assert!(result.unwrap_err().contains("多个运行中的 FGO"));
}

const GAME: &str = "com.bilibili.fatego";
const WINDOW_HEADER: &str = "WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)";

#[test]
fn failed_sibling_pidof_does_not_hide_a_running_package() {
    let target = running_game_package(|args| match args {
        ["pm", ..] => Ok(format!(
            "package:com.aniplex.fategrandorder\npackage:{GAME}"
        )),
        ["pidof", GAME] => Ok("315\n".into()),
        ["pidof", _] => Err("pidof: failed".into()),
        ["dumpsys", ..] | ["ps", "-A"] => Ok(String::new()),
        _ => panic!("{args:?}"),
    });
    assert_eq!(target, Ok((GAME.into(), None)));
}

#[test]
fn window_recovers_missing_package_or_pid_and_negative_sdk_id_on_either_live_display() {
    let live = "Display 0:\nDisplay 2:";
    for (id, other) in [(0, 2), (2, 0)] {
        for field in ["mCurrentFocus=Window", "mFocusedApp=ActivityRecord"] {
            let dump = format!(
                "{WINDOW_HEADER}\nDisplay: mDisplayId={other}\n mCurrentFocus=Window{{a u0 com.reqable.android/.Main}}\n\
                 Display: mDisplayId={id} (organized)\n {field}{{b u10 {GAME}/.Main}}\nmTopFocusedDisplayId={other}"
            );
            for packages in [String::new(), format!("package:{GAME}")] {
                let (name, window) = running_game_package(|args| match args {
                    ["pm", ..] => Ok(packages.clone()),
                    ["pidof", GAME] => Ok(String::new()),
                    ["dumpsys", "window", "displays"] => Ok(dump.clone()),
                    ["ps", "-A"] => Err("unavailable".into()),
                    _ => panic!("{args:?}"),
                })
                .unwrap();
                assert_eq!(name, GAME);
                assert_eq!(
                    game_display_id(live, &name, window, -1, || panic!("display is live")),
                    Ok(id)
                );
                assert!(
                    game_display_id(&format!("Display {other}:"), &name, window, -1, || Err(
                        "offline".into()
                    ))
                    .is_err()
                );
            }
        }
    }
    assert!(game_display_id(live, GAME, None, -1, || panic!("no conflicting window")).is_err());
    assert!(game_display_id(live, GAME, None, 3, || panic!("no conflicting window")).is_err());
    assert_eq!(
        game_display_id(live, GAME, None, 2, || panic!("no conflicting window")),
        Ok(2)
    );
    assert!(game_display_id(live, GAME, Some(8), 2, || Ok(live.into())).is_err());
}

#[test]
fn stale_window_requires_one_fresh_logical_display_snapshot_and_never_uses_user_zero() {
    let old = "MuMuScreen\nDisplay 0:\nDisplay 2:";
    for (refresh, expected) in [
        (Ok("MuMuScreen\nDisplay 0:\nDisplay 8:"), Some(8)),
        (Ok(old), None),
        (Ok("MuMuScreen\nPhysical Display 8:"), None),
        (Ok("Permission Denial\nMuMuScreen\nDisplay 8:"), None),
        (Err("offline"), None),
    ] {
        let mut reads = 0;
        let selected = game_display_id(old, GAME, Some(8), 0, || {
            reads += 1;
            refresh.map(String::from).map_err(String::from)
        });
        assert_eq!(reads, 1);
        assert_eq!(selected.as_ref().ok().copied(), expected);
        if let Err(error) = selected {
            assert!(error.contains("前台") && error.contains("重试"));
        }
    }
}

#[test]
fn occluded_clone_requires_top_focus_even_with_only_one_visible_window() {
    let visible =
        format!("{WINDOW_HEADER}\nDisplay #2\nmCurrentFocus=Window{{a u10 {GAME}/.Main}}");
    for (pids, ps) in [
        ("111 222\r\n", String::new()),
        (
            "111",
            format!("USER PID NAME\nu0_a1 111 {GAME}\nu10_a1 222 {GAME}"),
        ),
        (
            "",
            format!("USER PID NAME\nu0_a1 111 {GAME}\nu10_a1 222 {GAME}"),
        ),
        ("111", format!("u0_a1 111 {GAME}\nu10_a1 222 {GAME}")),
    ] {
        for (dump, expected) in [
            (String::new(), None),
            (visible.clone(), None),
            (format!("{visible}\nmTopFocusedDisplayId=0"), None),
            (format!("{visible}\nmTopFocusedDisplayId=2"), Some(2)),
        ] {
            let selected = running_game_package(|args| match args {
                ["pm", ..] => Ok(format!("package:{GAME}")),
                ["pidof", GAME] => Ok(pids.into()),
                ["ps", "-A"] => Ok(ps.clone()),
                ["dumpsys", "window", ..] => Ok(dump.clone()),
                _ => panic!("{args:?}"),
            });
            if let Some(id) = expected {
                assert_eq!(selected, Ok((GAME.into(), Some(id))));
            } else {
                assert!(selected.unwrap_err().contains("前台"));
            }
        }
    }
}

#[test]
fn explicit_non_game_focus_cannot_promote_an_occluded_app_when_games_compete() {
    let packages = [GAME, "com.aniplex.fategrandorder"];
    for current in [
        "Window{abc u0 NotificationShade}",
        "null",
        "Window{abc u0 StatusBar}",
        "Window{abc u0 com.reqable.android/.Main}",
        "unreadable",
        "",
    ] {
        let dump = format!(
            "{WINDOW_HEADER}\nmTopFocusedDisplayId=0\nDisplay: mDisplayId=0\n\
             mCurrentFocus={current}\nmFocusedApp=ActivityRecord{{def u0 {GAME}/.Main}}"
        );
        let reason = discover(&packages, &packages, Some(&dump)).unwrap_err();
        assert!(
            reason.contains("前台") && reason.contains("重试"),
            "{current}"
        );
        // With no process visibility the two windows alone prove contention.
        let both = format!(
            "{dump}\nDisplay #2\nmCurrentFocus=Window{{b u0 com.aniplex.fategrandorder/.Main}}"
        );
        assert!(discover(&[], &[], Some(&both))
            .unwrap_err()
            .contains("前台"));
        // Two PIDs of the same package also require real foreground evidence.
        let target = running_game_package(|args| match args {
            ["pm", ..] => Ok(format!("package:{GAME}")),
            ["pidof", GAME] => Ok("111 222".into()),
            ["ps", "-A"] => Ok(String::new()),
            ["dumpsys", "window", ..] => Ok(dump.clone()),
            _ => panic!("{args:?}"),
        });
        assert!(target.unwrap_err().contains("前台"), "{current}");
    }
}

#[test]
fn missing_focus_in_full_dump_cannot_erase_an_explicit_overlay() {
    let app =
        format!("{WINDOW_HEADER}\nDisplay #0\nmFocusedApp=ActivityRecord{{a u0 {GAME}/.Main}}");
    let result = running_game_package(|args| match args {
        ["pm", ..] => Ok(format!("package:{GAME}")),
        ["pidof", GAME] => Ok("111 222".into()),
        ["ps", "-A"] => Ok(String::new()),
        ["dumpsys", "window", "displays"] => Ok(format!("{app}\nmCurrentFocus=null")),
        ["dumpsys", "window"] => Ok(format!("{app}\nmTopFocusedDisplayId=0")),
        _ => panic!("{args:?}"),
    });
    assert!(result.unwrap_err().contains("前台"));
}

#[test]
fn focused_app_still_locates_a_single_game_or_a_display_without_current_focus() {
    let app = format!("mFocusedApp=ActivityRecord{{def u0 {GAME}/.Main}}");
    for current in ["null", "Window{abc u0 NotificationShade}"] {
        let dump = format!(
            "{WINDOW_HEADER}\nmTopFocusedDisplayId=0\nDisplay #0\n{app}\nmCurrentFocus={current}"
        );
        let target = running_game_package(|args| match args {
            ["pm", ..] => Ok(format!("package:{GAME}")),
            ["pidof", GAME] => Ok("111".into()),
            ["ps", "-A"] => Ok(String::new()),
            ["dumpsys", "window", ..] => Ok(dump.clone()),
            _ => panic!("{args:?}"),
        });
        assert_eq!(target, Ok((GAME.into(), Some(0))));
    }
    // Explicit focus on another display must not veto a missing field here.
    let packages = [GAME, "com.aniplex.fategrandorder"];
    let dump = format!(
        "{WINDOW_HEADER}\nmTopFocusedDisplayId=0\nDisplay #2\nmCurrentFocus=null\n\
         Display #0\n{app}"
    );
    assert_eq!(discover(&packages, &packages, Some(&dump)), Ok(GAME.into()));
}

#[test]
fn single_pid_and_window_must_agree_on_profile_without_top_focus() {
    let display =
        format!("{WINDOW_HEADER}\nDisplay #2\nmCurrentFocus=Window{{a u10 {GAME}/.Main}}");
    for (user, extra, expected) in [
        (10, "", true),
        (0, "", false),
        (0, "\nmTopFocusedDisplayId=2", true),
        (
            10,
            "\nmFocusedApp=ActivityRecord{b u0 com.bilibili.fatego/.Main}",
            false,
        ),
    ] {
        let target = running_game_package(|args| match args {
            ["pm", ..] => Ok(format!("package:{GAME}")),
            ["pidof", GAME] => Ok("111".into()),
            ["ps", "-A"] => Ok(format!("USER PID NAME\nu{user}_a1 111 {GAME}")),
            ["dumpsys", "window", ..] => Ok(format!("{display}{extra}")),
            _ => panic!("{args:?}"),
        });
        if expected {
            assert_eq!(target, Ok((GAME.into(), Some(2))));
        } else {
            assert!(target.unwrap_err().contains("前台"));
        }
    }
}

#[test]
fn user_conflicts_and_incomplete_second_dump_never_erase_competition() {
    let first = format!("{WINDOW_HEADER}\nDisplay #0\nmCurrentFocus=Window{{a u0 {GAME}/.Main}}");
    let both = format!("{first}\nmCurrentFocus=Window{{b u10 {GAME}/.Main}}");
    for full in [format!("{both}\nmTopFocusedDisplayId=0"), first] {
        let selected = running_game_package(|args| match args {
            ["pm", ..] => Ok(format!("package:{GAME}")),
            ["pidof", GAME] => Ok("123".into()),
            ["ps", "-A"] => Ok(String::new()),
            ["dumpsys", "window", "displays"] => Ok(both.clone()),
            ["dumpsys", "window"] => Ok(full.clone()),
            _ => panic!("{args:?}"),
        });
        assert!(selected.is_err());
    }
}

#[test]
fn ps_or_full_window_dump_can_confirm_game_after_pidof_error() {
    for use_ps in [false, true] {
        let result = running_game_package(|args| match args {
            ["pm", ..] => Ok(format!("package:{GAME}")),
            ["pidof", GAME] => Err("pidof unavailable".into()),
            ["dumpsys", "window"] if !use_ps => Ok(format!(
                "{WINDOW_HEADER}\nDisplay #2\nmFocusedApp=ActivityRecord{{b u10 {GAME}/.Main}}"
            )),
            ["dumpsys", ..] => Err("no display dump".into()),
            ["ps", "-A"] if use_ps => Ok(format!(
                "USER PID NAME\nu10_a1 42 {GAME}\nu0_a2 71 com.aniplex.fategrandorder:service"
            )),
            ["ps", "-A"] => Ok(String::new()),
            _ => panic!("{args:?}"),
        });
        assert_eq!(result, Ok((GAME.into(), (!use_ps).then_some(2))));
    }
}

#[test]
fn same_package_on_two_displays_requires_real_top_focus_even_when_pidof_succeeds() {
    let dump = format!(
        "{WINDOW_HEADER}\nDisplay: mDisplayId=0\nmCurrentFocus=Window{{a u0 {GAME}/.Main}}\n\
         Display: mDisplayId=2\nmCurrentFocus=Window{{b u10 {GAME}/.Main}}"
    );
    for top in ["", "mTopFocusedDisplayId=9", "mTopFocusedDisplayId=2"] {
        let result = running_game_package(|args| match args {
            ["pm", ..] => Ok(format!("package:{GAME}")),
            ["pidof", GAME] => Ok("123".into()),
            ["ps", "-A"] => Ok(String::new()),
            ["dumpsys", "window", "displays"] => Ok(dump.clone()),
            ["dumpsys", "window"] => Ok(format!("{dump}\n{top}")),
            _ => panic!("{args:?}"),
        });
        if top.ends_with('2') {
            let (name, window) = result.unwrap();
            assert_eq!(
                game_display_id("Display 0:\nDisplay 2:", &name, window, 0, || panic!(
                    "display is live"
                )),
                Ok(2)
            );
        } else {
            assert!(result.is_err());
        }
    }
}

#[test]
fn only_active_window_or_real_process_evidence_can_select_a_game() {
    let result = running_game_package(|args| {
        match args {
        ["pm", ..] => Ok(format!("package:{GAME}")),
        ["pidof", GAME] => Ok("error 1".into()),
        ["ps", "-A"] => Ok(format!("USER PID NAME\nu0_a1 123 {GAME}:service\nwarning {GAME}")),
        ["dumpsys", "window", ..] => Ok(format!(
            "{WINDOW_HEADER}\nDisplay: mDisplayId=2\nmCurrentFocus=null\n\
             mLastFocus=Window{{a u0 {GAME}/.Main}}\nWINDOW MANAGER WINDOWS (dumpsys window windows)\n\
             mCurrentFocus=Window{{x u0 {GAME}/.Main}}"
        )),
        _ => panic!("{args:?}"),
    }
    });
    assert_eq!(result, Err("请先启动 FGO".into()));
}

#[test]
fn partial_display_records_cannot_break_a_tie_without_top_focus() {
    let dump = format!(
        "{WINDOW_HEADER}\nmCurrentFocus=Window{{a u0 {GAME}/.Main}}\n\
         Display: mDisplayId=2\nmCurrentFocus=Window{{b u10 {GAME}/.Main}}"
    );
    assert!(discover(&[GAME], &[GAME], Some(&dump)).is_err());
}

#[test]
fn hidden_profile_competing_with_pidof_uses_the_full_dump_for_top_focus() {
    let dump = format!(
        "{WINDOW_HEADER}\nDisplay: mDisplayId=2\nmCurrentFocus=Window{{b u10 {GAME}/.Main}}"
    );
    let result = running_game_package(|args| match args {
        ["pm", ..] => Ok("package:com.aniplex.fategrandorder".into()),
        ["pidof", _] => Ok("345".into()),
        ["ps", "-A"] => Ok(String::new()),
        ["dumpsys", "window", "displays"] => Ok(dump.clone()),
        ["dumpsys", "window"] => Ok(format!(
            "{dump}\nWINDOW MANAGER WINDOWS (dumpsys window windows)\nmTopFocusedDisplayId=2"
        )),
        _ => panic!("{args:?}"),
    });
    assert_eq!(result, Ok((GAME.into(), Some(2))));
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

#[test]
fn android_15_resumed_game_overrides_sdk_launcher_only_with_live_logical_evidence() {
    let displays = r#"Logical Displays: size=2
      Display 0:
        mDisplayId=0
      Display #4:
        mBaseDisplayInfo=DisplayInfo{"mumuScreen004", displayId 4, uniqueId "local:1234", app 1920 x 1080}
      DisplayDeviceInfo{displayId 1234}"#;
    assert_eq!(display_kind(displays), Ok(true));
    assert_eq!(logical_display_ids(displays), [0, 4].into());
    assert_eq!(
        logical_display_ids("mBaseDisplayInfo=DisplayInfo{a, displayId 4, uniqueId 1234}"),
        [4].into()
    );
    let activities = format!(
        "ACTIVITY MANAGER ACTIVITIES (dumpsys activity activities)\n\
         Display #0 (activities from top to bottom):\n\
         * Hist #1: ActivityRecord{{x u0 {GAME}/.Old}}\n\
         Resumed activities in task display areas (from top to bottom):\n\
         Resumed: ActivityRecord{{a u0 com.launcher/.Home t1}}\n\
         Display #4 (activities from top to bottom):\n\
         Resumed activities in task display areas (from top to bottom):\n\
         Resumed: ActivityRecord{{b u0 {GAME}/.Main t2}}"
    );
    let window = resumed_game_display(&activities, GAME, Some(0), &mut BTreeSet::new()).unwrap();
    assert_eq!(window, Some(4));
    assert_eq!(
        resolve_for_displays(displays, || {
            game_display_id(displays, GAME, window, 0, || panic!()).map(Some)
        }),
        Ok(Some(4))
    );
    assert!(game_display_id("Display 0:", GAME, window, 0, || Ok("Display 0:".into())).is_err());
    let conflict = activities.replace("com.launcher", GAME);
    assert!(resumed_game_display(&conflict, GAME, Some(0), &mut BTreeSet::new()).is_err());
    assert!(resumed_game_display(
        &activities,
        "com.aniplex.fategrandorder",
        Some(0),
        &mut BTreeSet::new()
    )
    .is_err());
    assert_eq!(
        resumed_game_display(
            &activities.replace("Resumed:", "mLastPausedActivity:"),
            GAME,
            Some(0),
            &mut BTreeSet::new()
        ),
        Ok(None)
    );
}

#[test]
fn launcher_or_wrong_android_user_cannot_bind_a_game_on_an_unverified_display() {
    let displays = "Display 0:\nDisplay 4:";
    let target = running_game_evidence(|args| match args {
        ["pm", ..] => Ok(format!("package:{GAME}")),
        ["pidof", _] => Ok("42".into()),
        ["ps", "-A"] => Ok(format!("USER PID NAME\nu0_a80 42 {GAME}")),
        ["dumpsys", "window", ..] => Ok(format!(
            "{WINDOW_HEADER}\nDisplay: mDisplayId=0\nmCurrentFocus=Window{{a u0 com.launcher/.Home}}"
        )),
        _ => panic!("unexpected probe"),
    }).unwrap();
    let header = "ACTIVITY MANAGER ACTIVITIES (dumpsys activity activities)\n\
        Display #4 (activities from top to bottom):\n\
        Resumed activities in task display areas (from top to bottom):";
    let active = format!("{header}\nResumed: ActivityRecord{{a u0 {GAME}/.Main t1}}");
    assert_eq!(target.user, Some(0));
    assert!(target.other_windows.contains(&0));
    for probe in [
        Err("offline".into()),
        Ok("partial".into()),
        Ok(header.into()),
        Ok(active.replace("u0", "u10")),
        Ok(active.replace("#4", "#0")),
    ] {
        assert!(
            resolve_game_screen(displays, &target, || probe.clone(), || Ok(0), || panic!())
                .is_err()
        );
    }
    let mut retry = [Err("offline".to_string()), Ok(active.clone())].into_iter();
    assert_eq!(
        resolve_game_screen(
            displays,
            &target,
            || retry.next().unwrap(),
            || panic!("no SDK override"),
            || panic!()
        ),
        Ok(4)
    );
    let error = resolve_game_screen(
        displays,
        &target,
        || Err("offline".into()),
        || Ok(0),
        || panic!(),
    )
    .unwrap_err();
    assert!(error.contains("offline"));
    let no_activity = resolve_game_screen(
        displays,
        &target,
        || Ok(header.into()),
        || Ok(0),
        || panic!(),
    )
    .unwrap_err();
    assert!(no_activity.contains("未确认"));
    let conflict = GameEvidence {
        window: Some(0),
        ..target
    };
    assert!(resolve_game_screen(
        displays,
        &conflict,
        || Err("offline".into()),
        || Ok(0),
        || panic!()
    )
    .is_err());
    assert_eq!(
        resolve_game_screen(
            displays,
            &conflict,
            || Ok(active.clone()),
            || panic!("launcher cannot override resumed game"),
            || panic!()
        ),
        Ok(4)
    );
    assert!(game_display_id(displays, GAME, None, 0, || panic!()).is_err());
}
