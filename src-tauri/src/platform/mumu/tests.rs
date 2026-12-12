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
