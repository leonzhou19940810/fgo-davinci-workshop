//! Device screenshot previews and cleanup.

use super::*;

pub(super) fn capture_device_preview(
    app: &crate::ProfileApp,
    adb_path: &Path,
    serial: &str,
) -> Option<(PathBuf, bool)> {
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
    Some((path, black_png(&png).unwrap_or(false)))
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

fn black_png(bytes: &[u8]) -> Option<bool> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return None;
    }
    let bytes = reader.output_buffer_size();
    if bytes > 64 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0; bytes];
    let info = reader.next_frame(&mut buf).ok()?;
    let channels = info.color_type.samples();
    let colors = if channels >= 3 { 3 } else { 1 };
    Some(
        info.buffer_size() > 0
            && buf[..info.buffer_size()]
                .chunks_exact(channels)
                .all(|pixel| pixel[..colors].iter().all(|&value| value < 10)),
    )
}

#[test]
fn black_preview_ignores_alpha_but_never_ignores_bright_pixels() {
    for value in [0, 9, 10, 255] {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[0, 0, 0, 255, 0, value, 0, 255])
            .unwrap();
        assert_eq!(black_png(&bytes), Some(value < 10));
    }
    assert_eq!(black_png(b"invalid"), None);
}

#[test]
fn black_preview_handles_color_models_and_bounds_decoded_memory() {
    use png::{BitDepth::*, ColorType::*};
    for color in [Rgb, Rgba, Grayscale, GrayscaleAlpha, Indexed] {
        for depth in [Eight, Sixteen] {
            if color == Indexed && depth == Sixteen {
                continue;
            }
            for value in [9, 10] {
                let mut bytes = Vec::new();
                let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
                encoder.set_color(color);
                encoder.set_depth(depth);
                let mut pixel = vec![value; color.samples()];
                if color == Indexed {
                    encoder.set_palette(vec![0, value, 0]);
                    pixel[0] = 0;
                } else if matches!(color, Rgba | GrayscaleAlpha) {
                    *pixel.last_mut().unwrap() = 255;
                }
                if depth == Sixteen {
                    pixel = pixel.into_iter().flat_map(|v| [v, 255]).collect();
                }
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&pixel)
                    .unwrap();
                assert_eq!(black_png(&bytes), Some(value < 10), "{color:?} {depth:?}");
            }
        }
    }
    for (w, h) in [(8193, 1), (1, 8193), (8192, 4096)] {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, w, h);
        encoder.set_color(Rgba);
        // Reach the dimension check without manufacturing a large image.
        {
            let mut writer = encoder.write_header().unwrap();
            writer.write_chunk(png::chunk::IDAT, &[]).unwrap();
        }
        assert_eq!(black_png(&bytes), None);
    }
}
