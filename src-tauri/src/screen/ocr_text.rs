//! Bring OCR text to one spelling before comparing it with the game's own words.
use super::cjk_variants;

pub(crate) fn normalize_cjk_ocr_variants(text: &str) -> String {
    text.chars()
        .map(cjk_variants::normalize_cjk_ocr_variant)
        .collect()
}

pub(crate) fn fold_full_width(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap(),
        '\u{3000}' => ' ',
        _ => c,
    }
}

pub(crate) fn canonical_alnum(text: &str) -> String {
    text.chars()
        .map(fold_full_width)
        .filter(|c| c.is_alphanumeric())
        .map(cjk_variants::normalize_cjk_ocr_variant)
        .collect()
}
