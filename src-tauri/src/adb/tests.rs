use super::*;

#[test]
fn screen_size_prefers_valid_override_regardless_of_output_order() {
    for output in [
        "Physical size: 1080x2400\nOverride size: 1080x1920\n",
        "Override size: 1080x1920\nPhysical size: 1080x2400\n",
        " Physical size: 1080x2400\r\n Override size: 1080x1920\r\n",
    ] {
        assert_eq!(Adb::parse_screen_size(output), Some((1080, 1920)));
    }
}

#[test]
fn screen_size_falls_back_when_override_is_missing_or_invalid() {
    for output in [
        "Physical size: 1080x2400\n",
        "Physical size: 1080x2400\nOverride size: invalid\n",
        "Physical size: 1080x2400\nOverride size: 0x1920\n",
        "Physical size: 1080x2400\nOverride size: 1080x0\n",
        "1080x2400\n",
    ] {
        assert_eq!(Adb::parse_screen_size(output), Some((1080, 2400)));
    }
    for output in ["", "error: device offline", "Physical size: invalid", "0x0"] {
        assert_eq!(Adb::parse_screen_size(output), None);
    }
}

#[test]
fn screen_size_preserves_native_16_9_and_honors_its_override() {
    for (output, expected) in [
        ("Physical size: 1080x1920\n", (1080, 1920)),
        ("Physical size: 1920x1080\n", (1920, 1080)),
        (
            "Physical size: 1080x1920\nOverride size: 1080x1920\n",
            (1080, 1920),
        ),
        (
            "Physical size: 1080x1920\nOverride size: 720x1280\n",
            (720, 1280),
        ),
    ] {
        assert_eq!(Adb::parse_screen_size(output), Some(expected));
    }
}

#[cfg(unix)]
#[test]
fn display_diagnostics_preserve_physical_and_override_values_for_selected_display() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let adb_path = dir.path().join("adb");
    for display_id in [0, 2] {
        let display_arg = if display_id == 0 { "" } else { " -d 2" };
        std::fs::write(&adb_path, format!(
                "#!/bin/sh\ncase \"$*\" in\n\
                 '-s emulator-5554 shell wm size{display_arg}') printf 'Physical size: 1080x1920\\nOverride size: 720x1280\\n';;\n\
                 '-s emulator-5554 shell wm density{display_arg}') printf 'Physical density: 320\\nOverride density: 240\\n';;\n\
                 *) echo 'unexpected device or display' >&2; exit 1;;\nesac\n"
            )).unwrap();
        std::fs::set_permissions(&adb_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let adb = Adb {
            adb_path: adb_path.clone(),
            device: Some("emulator-5554".into()),
            selected_serial: None,
            display_id,
            is_mumu: false,
            size_cache: Default::default(),
            mumu_lookup: Default::default(),
            emulator_selection: Default::default(),
        };
        let info = adb.diagnostic_display_info();
        assert_eq!(info["displayId"], display_id);
        assert_eq!(
            info["wmSize"]["output"],
            "Physical size: 1080x1920\nOverride size: 720x1280"
        );
        assert_eq!(
            info["wmDensity"]["output"],
            "Physical density: 320\nOverride density: 240"
        );
        assert_eq!(
            adb.screen_size(),
            Some((720, 1280)),
            "input coordinates must use the selected display's override size"
        );
        std::fs::remove_file(&adb_path).unwrap();
        let unavailable = adb.diagnostic_display_info();
        assert!(unavailable["wmSize"]["error"].is_string());
        assert!(unavailable["wmDensity"]["error"].is_string());
    }
}

#[test]
fn bundled_adb_candidates_cover_dev_and_bundle_resource_layouts() {
    let base = PathBuf::from("/app/resources");
    #[cfg(debug_assertions)]
    assert_eq!(
        bundled_adb_candidates(base.clone())[0],
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources/adb")
            .join(adb_executable_name())
    );
    let offset = if cfg!(debug_assertions) { 1 } else { 0 };
    assert_eq!(
        bundled_adb_candidates(base.clone())[offset],
        base.join("adb").join(adb_executable_name())
    );
    assert_eq!(
        bundled_adb_candidates(base.clone())[offset + 1],
        base.join("resources/adb").join(adb_executable_name())
    );
}

#[test]
fn bundled_adb_candidates_prefer_app_bundle_resources_before_dev_tree() {
    let app_resources = PathBuf::from("/Users/example/Applications/Mash.app/Contents/Resources");
    let candidates = bundled_adb_candidates(app_resources.clone());
    assert_eq!(
        candidates[0],
        app_resources.join("adb").join(adb_executable_name())
    );
    assert_eq!(
        candidates[1],
        app_resources
            .join("resources/adb")
            .join(adb_executable_name())
    );
    #[cfg(debug_assertions)]
    assert_eq!(
        candidates[2],
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources/adb")
            .join(adb_executable_name())
    );
}

#[test]
fn ready_devices_from_output_filters_unusable_rows() {
    let devices = Adb::ready_devices_from_output(
        "List of devices attached\n\
             emulator-5554\tdevice product:sdk model:Pixel\n\
             offline-1\toffline product:sdk\n\
             unauthorized-1\tunauthorized product:sdk\n\
             127.0.0.1:5555\tdevice product:bluestacks\n",
    );
    assert_eq!(
        devices
            .iter()
            .map(|device| device.serial.as_str())
            .collect::<Vec<_>>(),
        vec!["emulator-5554", "127.0.0.1:5555"]
    );
    assert_eq!(devices[0].description, "product:sdk model:Pixel");
}

#[test]
fn select_ready_serial_prefers_saved_online_device() {
    let devices = Adb::ready_devices_from_output(
        "List of devices attached\n\
             emulator-5554\tdevice\n\
             127.0.0.1:5555\tdevice\n",
    );
    assert_eq!(
        Adb::select_ready_serial(&devices, Some("127.0.0.1:5555")).unwrap(),
        Some("127.0.0.1:5555".into())
    );
}

#[test]
fn select_ready_serial_auto_selects_only_device() {
    let devices =
        Adb::ready_devices_from_output("List of devices attached\nemulator-5554\tdevice\n");
    assert_eq!(
        Adb::select_ready_serial(&devices, None).unwrap(),
        Some("emulator-5554".into())
    );
}

#[test]
fn select_ready_serial_never_prefers_a_shared_port_over_ambiguous_devices() {
    let devices = Adb::ready_devices_from_output(
        "List of devices attached\n\
             emulator-5554\tdevice\n\
             127.0.0.1:5555\tdevice\n",
    );
    assert!(Adb::select_ready_serial(&devices, Some("missing")).is_err());
    assert!(Adb::select_ready_serial(&devices, None).is_err());
}

#[test]
fn select_ready_serial_rejects_ambiguous_non_bluestacks_devices() {
    let devices = Adb::ready_devices_from_output(
        "List of devices attached\n\
             emulator-5554\tdevice\n\
             emulator-5556\tdevice\n",
    );
    assert!(Adb::select_ready_serial(&devices, Some("missing")).is_err());
    assert!(Adb::select_ready_serial(&devices, None).is_err());
}

#[cfg(unix)]
#[test]
fn connect_preferred_serial_attempts_saved_serial_first() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("adb.log");
    let adb_path = dir.path().join("adb");
    std::fs::write(
        &adb_path,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
            log_path.display()
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&adb_path).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&adb_path, permissions).unwrap();

    Adb::connect_preferred_serial(&adb_path, Some("127.0.0.1:5565"));
    Adb::connect_preferred_serial(&adb_path, None);

    assert_eq!(
        std::fs::read_to_string(log_path).unwrap(),
        "connect 127.0.0.1:5565\nconnect 127.0.0.1:5555\n"
    );
}

#[test]
fn tcp_serials_accept_endpoints_and_wireless_adb_services() {
    for serial in [
        "127.0.0.1:5555",
        "localhost:5565",
        "[::1]:5555",
        "192.168.1.2:37123",
        "adb-device._adb-tls-connect._tcp",
        "adb-device._adb._tcp",
    ] {
        assert!(Adb::is_tcp_serial(serial), "{serial}");
    }
    for serial in [
        "",
        "emulator-5554",
        "R58M123456",
        "adb-device._adb-tls-pairing._tcp",
        "._adb-tls-connect._tcp",
        "host:0",
        "host:65536",
        "host:abc",
        ":5555",
        "bad host:5555",
    ] {
        assert!(!Adb::is_tcp_serial(serial), "{serial}");
    }
}

#[test]
fn settle_swipe_script_starts_with_down_at_from() {
    let script = build_settle_swipe_script((540, 1500), (540, 432), 600, 400);
    assert!(
        script.starts_with("input motionevent DOWN 540 1500"),
        "expected DOWN event at the start, got: {script}"
    );
}

#[test]
fn settle_swipe_script_ends_with_move_then_up_at_destination() {
    // The MOVE-then-UP pattern at `to` is what guarantees the
    // velocity tracker sees a zero-velocity sample right before
    // lift-off; without it, the OS may extrapolate from an older
    // MOVE event and still fling.
    let script = build_settle_swipe_script((540, 1500), (540, 432), 600, 400);
    let expected_tail =
        "input motionevent MOVE 540 432) || _s=$?; input motionevent UP 540 432 || _s=$?; exit $_s";
    assert!(
        script.ends_with(expected_tail),
        "expected '{expected_tail}' at end, got: {script}"
    );
}

#[test]
fn settle_swipe_script_includes_settle_sleep_before_lift() {
    // The settle sleep must appear after the last interpolated
    // MOVE and before the final MOVE+UP pair. 400 ms = 0.400 s.
    let script = build_settle_swipe_script((540, 1500), (540, 432), 600, 400);
    assert!(
        script.contains(
            "sleep 0.400 && input motionevent MOVE 540 432) || _s=$?; input motionevent UP 540 432"
        ),
        "expected '0.400' settle sleep before final lift, got: {script}"
    );
}

#[test]
fn settle_swipe_script_models_stationary_long_press() {
    let script = build_settle_swipe_script((948, 192), (948, 192), 0, 900);
    assert!(script.starts_with("input motionevent DOWN 948 192"));
    assert!(script.contains("sleep 0.900 && input motionevent MOVE 948 192"));
    assert!(script.contains("input motionevent UP 948 192"));
}

#[test]
fn settle_swipe_script_interpolates_intermediate_moves() {
    // 600-ms swipe → 30 evenly-spaced MOVE steps from y=1500 to
    // y=500 → step size of (1500 - 500) / 30 ≈ 33.33 px.
    // Sample a handful of the interpolated y values along the
    // way; the exact rounded pixel positions are derived from
    // the same step count the production code picks, so any
    // future tuning of `settle_swipe_move_steps` only needs to
    // keep the linear-interp contract intact.
    let swipe_ms = 600u32;
    let steps = settle_swipe_move_steps(swipe_ms);
    let script = build_settle_swipe_script((540, 1500), (540, 500), swipe_ms, 400);
    // First, midpoint, and last MOVE positions — these pin the
    // start/middle/end of the interpolation without depending on
    // the exact step count.
    for &i in &[1, steps / 2, steps] {
        let t = i as f64 / steps as f64;
        let expected_y = (1500.0 + (500.0 - 1500.0) * t).round() as u32;
        assert!(
            script.contains(&format!("MOVE 540 {expected_y}")),
            "expected interpolated MOVE at y={expected_y} (step {i}/{steps}), got: {script}"
        );
    }
}

#[test]
fn settle_swipe_script_uses_per_step_sleep_proportional_to_swipe_ms() {
    // `swipe_ms / steps` ≈ target step interval. 600 ms across
    // 30 steps = 20 ms = 0.020 s per step (matches the target
    // cadence — see `SETTLE_SWIPE_TARGET_STEP_MS`).
    let swipe_ms = 600u32;
    let steps = settle_swipe_move_steps(swipe_ms);
    let per_step_ms = swipe_ms as f64 / steps as f64;
    let script = build_settle_swipe_script((540, 1500), (540, 500), swipe_ms, 400);
    let needle = format!(
        "sleep {per_step_ms_s:.3}",
        per_step_ms_s = per_step_ms / 1000.0
    );
    let count = script.matches(&needle).count();
    assert_eq!(
        count, steps as usize,
        "expected {steps} '{needle}' segments (one per interpolated MOVE), got: {script}"
    );
}

#[test]
fn settle_swipe_script_handles_diagonal_swipe() {
    // Diagonal motion must interpolate both axes — sample the
    // first, midpoint, and final positions for a 600 px × 600 px
    // diagonal from (100,200) to (700,800).
    let swipe_ms = 600u32;
    let steps = settle_swipe_move_steps(swipe_ms);
    let script = build_settle_swipe_script((100, 200), (700, 800), swipe_ms, 300);
    for &i in &[1, steps / 2, steps] {
        let t = i as f64 / steps as f64;
        let expected_x = (100.0 + 600.0 * t).round() as u32;
        let expected_y = (200.0 + 600.0 * t).round() as u32;
        assert!(
            script.contains(&format!("MOVE {expected_x} {expected_y}")),
            "expected MOVE at ({expected_x},{expected_y}) for step {i}/{steps}, got: {script}"
        );
    }
}

#[cfg(unix)]
#[test]
fn settle_swipe_script_propagates_mid_move_failure_and_still_releases_touch() {
    let script = build_settle_swipe_script((100, 200), (100, 500), 80, 0);
    // Stub `sleep` (no-op) and `input`: fail on the 2nd MOVE call and record every event.
    let harness = format!(
        "sleep() {{ :; }}; n=0; input() {{ echo \"$*\"; if [ \"$2\" = MOVE ]; then n=$((n+1)); [ $n -eq 2 ] && return 7; fi; return 0; }}; {script}"
    );
    let output = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(harness)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(7),
        "mid-move failure must propagate non-zero exit status (stdout={stdout})"
    );
    assert!(
        stdout.lines().any(|line| line.starts_with("motionevent UP 100 500")),
        "UP must still be emitted to release touch contact after mid-move failure (stdout={stdout})"
    );
}

#[test]
fn motionevent_unavailable_falls_back_unless_transport_failed() {
    for denial in [
        "java.lang.SecurityException",
        "requires INJECT_EVENTS permission",
    ] {
        assert!(is_motionevent_unsupported(denial));
        for error in [
            "device offline",
            "not found",
            "unauthorized",
            "protocol fault",
            "closed",
        ] {
            assert!(!is_motionevent_unsupported(&format!("{denial}: {error}")));
        }
    }
    assert!(is_motionevent_unsupported(
        "adb swipe_with_settle exited with: exit status: 1 (Error: Unknown command 'motionevent')"
    ));
    assert!(is_motionevent_unsupported(
        "adb swipe_with_settle exited with: exit status: 2 (Usage: input [<source>] ...)"
    ));
    assert!(!is_motionevent_unsupported(
        "adb swipe_with_settle exited with: exit status: 1 (error: device offline)"
    ));
    assert!(!is_motionevent_unsupported(
        "adb swipe_with_settle exited with: exit status: 1 (error: device '127.0.0.1:5555' not found)"
    ));
}

#[test]
fn settle_swipe_move_steps_targets_50hz_within_bounds() {
    // Short swipes get the minimum step floor so even a 100-ms
    // swipe is broken into a handful of MOVE events instead of
    // landing in a single jump (which is what `input swipe` does
    // and is exactly what triggers Android's fling extrapolation).
    assert_eq!(
        settle_swipe_move_steps(0),
        SETTLE_SWIPE_MIN_STEPS,
        "zero-length swipe must still emit the minimum steps"
    );
    assert_eq!(
        settle_swipe_move_steps(50),
        SETTLE_SWIPE_MIN_STEPS,
        "swipe under {} ms must clamp to the {}-step floor",
        SETTLE_SWIPE_MIN_STEPS * SETTLE_SWIPE_TARGET_STEP_MS,
        SETTLE_SWIPE_MIN_STEPS
    );
    // Typical scroll swipes (400–600 ms) target ~50 Hz, so step
    // count scales linearly with `swipe_ms` in this range.
    assert_eq!(settle_swipe_move_steps(400), 20);
    assert_eq!(settle_swipe_move_steps(600), 30);
    // Long swipes are capped so we don't pile on hundreds of
    // events when a planned 2-second swipe meets a slow emulator
    // whose per-`input` overhead already paces events at ~10 Hz.
    assert_eq!(settle_swipe_move_steps(2000), SETTLE_SWIPE_MAX_STEPS);
    assert_eq!(settle_swipe_move_steps(u32::MAX), SETTLE_SWIPE_MAX_STEPS);
}

#[test]
fn alias_dedup_requires_matching_boot_and_preserves_selection() {
    let devices = Adb::ready_devices_from_output(
        "List\n127.0.0.1:5555 device\nemulator-5554 device\nUSB device\n",
    );
    for (selected, expected) in [
        (None, "emulator-5554"),
        (Some("127.0.0.1:5555"), "127.0.0.1:5555"),
    ] {
        let found = unique_boot_devices(
            devices.clone(),
            selected,
            vec![Some("boot".into()), Some("boot".into()), None],
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].serial, expected);
    }
    assert_eq!(
        unique_boot_devices(devices.clone(), None, vec![None, None, None]),
        devices
    );
    let emulators = Emulators {
        ld: vec![crate::platform::ldplayer::Instance {
            index: 0,
            emulator: "emulator-5554".into(),
            endpoint: "127.0.0.1:5555".into(),
        }],
        ..Default::default()
    };
    for d in &devices[..2] {
        assert_eq!(
            emulators.label(d, false),
            ("ldplayer", Some("雷电 · 实例 0".into()))
        );
    }
}

#[cfg(unix)]
#[test]
fn screen_size_cache_scopes_reads_to_transport_and_display() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let mut device = Adb::test_device("A");
    device.adb_path = root.path().join("adb");
    std::fs::write(
        device.path(),
        "#!/bin/sh\necho \"$*\" >> \"$0.log\"\necho 'Physical size: 1920x1080'\n",
    )
    .unwrap();
    std::fs::set_permissions(device.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    for _ in 0..10 {
        assert_eq!(device.cached_screen_size(), Some((1920, 1080)));
    }
    device.display_id = 2;
    device.cached_screen_size();
    device.device = Some("B".into());
    device.cached_screen_size();
    assert_eq!(
        std::fs::read_to_string(root.path().join("adb.log"))
            .unwrap()
            .lines()
            .count(),
        3
    );
}
