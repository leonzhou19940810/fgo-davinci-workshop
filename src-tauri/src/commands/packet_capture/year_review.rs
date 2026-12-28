//! The yearly summary picture: its numbers, and saving what the page drew.
use crate::chaldea_account::{
    year_review::{compute, YearReview},
    AccountStore,
};
use crate::commands::catalog::{gacha_facts, servant_facts, year_review_portrait};
use crate::sync_util::MutexExt;
use crate::{ProfileApp, Server};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::sync::Mutex;

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub(crate) enum YearReviewResult {
    /// Nothing synced yet, or saved before summon records were kept.
    NeedsSync,
    Ready { review: Box<YearReview> },
}

/// Inline, so the page can export the canvas it draws them on.
fn portrait(app: &ProfileApp, svt_id: u32) -> Option<String> {
    let bytes = std::fs::read(year_review_portrait(app, svt_id)?).ok()?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

#[tauri::command]
pub(crate) async fn get_year_review(app: ProfileApp) -> Result<YearReviewResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let server = *app.state::<Mutex<Server>>().lock_or_recover();
        let Some(records) = app.state::<AccountStore>().year_records(server)? else {
            return Ok(YearReviewResult::NeedsSync);
        };
        let mut review = compute(
            server,
            &records,
            &gacha_facts(&app, server, &records.gachas)?,
            &servant_facts(server)?,
        );
        for banner in &mut review.banners {
            banner.portrait = portrait(&app, banner.svt_id);
        }
        for class in &mut review.grand {
            class.portrait = class.svt_id.and_then(|svt_id| portrait(&app, svt_id));
        }
        Ok(YearReviewResult::Ready {
            review: Box::new(review),
        })
    })
    .await
    .map_err(|_| "生成年鉴失败，请重试".to_string())?
}

/// The dialog may name an existing file, so only a picture that reads to its end
/// may replace it.
fn decode_png(png: &str) -> Result<Vec<u8>, String> {
    let broken = "图片数据不完整，请重试";
    let bytes = STANDARD.decode(png).map_err(|_| broken)?;
    let mut reader = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|_| broken)?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    reader.next_frame(&mut pixels).map_err(|_| broken)?;
    reader.finish().map_err(|_| broken)?;
    Ok(bytes)
}

/// None when the save dialog was cancelled.
#[tauri::command]
pub(crate) async fn save_year_review(
    app: ProfileApp,
    png: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = decode_png(&png)?;
        let target = app
            .file_dialog()
            .set_title("保存星之年鉴")
            .add_filter("PNG", &["png"])
            .set_file_name("星之年鉴.png")
            .blocking_save_file();
        let Some(target) = target else {
            return Ok(None);
        };
        let target = target
            .into_path()
            .map_err(|error| format!("保存路径无效：{error}"))?;
        crate::storage::write_bytes_atomic(&target, &bytes, "图片")?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| "保存图片失败，请重试".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_png_is_saved() {
        let mut bytes = vec![];
        let mut encoder = png::Encoder::new(&mut bytes, 40, 40);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        let pixels: Vec<u8> = (0..6400u32).map(|n| (n * n % 251) as u8).collect();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        assert_eq!(decode_png(&STANDARD.encode(&bytes)).unwrap(), bytes);
        for cut in [8, bytes.len() / 2, bytes.len() - 12] {
            assert!(decode_png(&STANDARD.encode(&bytes[..cut])).is_err());
        }
        assert!(decode_png("data:image/png;base64,AAAA").is_err());
    }

    #[test]
    fn the_page_reads_a_tagged_result() {
        let value = serde_json::to_value(YearReviewResult::NeedsSync).unwrap();
        assert_eq!(value, serde_json::json!({ "status": "needsSync" }));
    }
}
