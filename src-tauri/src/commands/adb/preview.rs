//! Device screenshot previews and cleanup.

use super::*;

pub(super) fn capture_device_preview(
    app: &crate::ProfileApp,
    adb_path: &Path,
    serial: &str,
) -> Option<PathBuf> {
    let mut device = adb::Adb::from_ready_serial(app, adb_path.to_path_buf(), serial.to_string());
    // Device discovery must also work before FGO is launched. Preview the
    // primary screen if game lookup fails on a multi-display device.
    if let Err(error) = device.bind_game_display_preview() {
        eprintln!("[adb] game preview unavailable, showing device screen: {error}");
    }
    let png = device.screenshot_png().ok()?;
    let app_data = profile_data_dir(app);
    let _ = app.asset_protocol_scope().allow_directory(&app_data, true);
    let dir = app_data.join("adb-device-previews");
    fs::create_dir_all(&dir).ok()?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let filename = format!("{}-{stamp}.png", sanitize_serial_filename(serial));
    let path = dir.join(filename);
    fs::write(&path, &png).ok()?;
    Some(path)
}

pub(super) fn clear_device_previews(app: &crate::ProfileApp) {
    let dir = profile_data_dir(app).join("adb-device-previews");
    if let Err(err) = fs::remove_dir_all(&dir) {
        if err.kind() != std::io::ErrorKind::NotFound {
            eprintln!("[adb] clear device previews failed: {err}");
        }
    }
}

pub(super) fn sanitize_serial_filename(serial: &str) -> String {
    serial
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}
