//! Pure OCR, identity, fee, and result interpretation for dreamfire pages.
use super::BondQuote;
use crate::screen::{NormRect, OcrFragment, Point};

pub(super) fn rect(x: u32, y: u32, r: u32, b: u32) -> NormRect {
    NormRect {
        x: x as f64 / 960.,
        y: y as f64 / 540.,
        w: (r - x) as f64 / 960.,
        h: (b - y) as f64 / 540.,
    }
}

pub(super) fn number_from_rows(rows: &[OcrFragment]) -> Result<u64, String> {
    let digits: Vec<_> = rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.92)
        .filter_map(|r| r.text.replace([',', '，', ' '], "").parse::<u64>().ok())
        .collect();
    match digits.as_slice() {
        [n] => Ok(*n),
        _ => Err("未能核对梦火页面的数量".into()),
    }
}

pub(super) fn pair_from_rows(rows: &[OcrFragment]) -> Result<(u32, u32), String> {
    let rows: Vec<_> = rows.iter().filter(|r| r.ocr_confidence >= 0.92).collect();
    // The crop starts right at the first digit, which can come back a second
    // time as a box of its own inside the complete pair. On 2026-12-25 that made
    // 13/14 read as 113/14, and an opened cap was never confirmed.
    // Caps being opened run from 10 to 15, so a complete pair has two digits on
    // both sides, and only a copy of its first digit at its left end is dropped.
    let complete = |text: &str| {
        text.split_once('/').is_some_and(|(a, b)| {
            [a, b]
                .iter()
                .all(|n| n.len() == 2 && n.bytes().all(|c| c.is_ascii_digit()))
        })
    };
    let repeated = |r: &OcrFragment| {
        rows.iter().any(|whole| {
            let (part, w) = (r.region, whole.region);
            let middle = part.y + part.h / 2.;
            let shared = part.x + part.w - w.x;
            let text = whole.text.replace(' ', "");
            complete(&text)
                && r.text.len() == 1
                && text.starts_with(&r.text)
                && (w.y..w.y + w.h).contains(&middle)
                && part.x + part.w < w.x + w.w / 2.
                && shared > part.w / 2.
        })
    };
    let text: String = rows
        .iter()
        .filter(|r| !repeated(r))
        .map(|r| r.text.replace(' ', ""))
        .collect();
    let (a, b) = text.split_once('/').ok_or("未能核对牵绊等级与上限")?;
    Ok((
        a.parse().map_err(|_| "未能读取牵绊等级")?,
        b.parse().map_err(|_| "未能读取牵绊上限")?,
    ))
}

pub(super) fn button(rows: &[OcrFragment], name: &str) -> Option<Point> {
    let mut hits = rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.92 && r.text.replace(' ', "") == name);
    let row = hits.next()?;
    hits.next().is_none().then(|| {
        Point::new(
            row.region.x + row.region.w / 2.,
            row.region.y + row.region.h / 2.,
        )
    })
}

pub(super) fn confirmation_point(
    dialog: &[OcrFragment],
    cost: u64,
    owned: u64,
    quote: &BondQuote,
) -> Option<Point> {
    if !has_text(dialog, "牵绊等级上限开放")
        || !has_text(dialog, "是否进行牵绊等级上限开放")
        || !has_text(dialog, "开放牵绊等级上限所需的量子")
        || cost != quote.qp
        || owned != quote.owned_qp
        || owned < cost
    {
        return None;
    }
    let cancel = button(dialog, "取消")?;
    // The CN font reads 决定 at 0.918 on one capture and steadily at 0.76 on
    // another. This concession is local to a verified bond confirmation. The
    // word must also mirror a clearly read 取消 on the same line.
    let region = rect(530, 410, 735, 470);
    let mut hits = dialog.iter().filter(|r| {
        let x = r.region.x + r.region.w / 2.;
        let y = r.region.y + r.region.h / 2.;
        r.ocr_confidence >= 0.70
            && canonical(&r.text) == "决定"
            && (y - cancel.y).abs() < 0.012
            && ((x + cancel.x) / 2. - 0.501).abs() < 0.008
            && x >= region.x
            && x <= region.x + region.w
            && y >= region.y
            && y <= region.y + region.h
    });
    let row = hits.next()?;
    hits.next().is_none().then(|| {
        Point::new(
            row.region.x + row.region.w / 2.,
            row.region.y + row.region.h / 2.,
        )
    })
}

pub(super) fn has_text(rows: &[OcrFragment], expected: &str) -> bool {
    rows.iter()
        .any(|r| r.ocr_confidence >= 0.92 && canonical(&r.text) == expected)
}

pub(super) fn result_point(
    title: &[OcrFragment],
    previous: &[OcrFragment],
    next: &[OcrFragment],
    footer: &[OcrFragment],
    quote: &BondQuote,
) -> Option<Point> {
    if !has_text(title, "牵绊等级上限开放")
        || pair_from_rows(previous).ok() != Some((quote.level, quote.previous_cap))
        || pair_from_rows(next).ok() != Some((quote.level, quote.next_cap))
    {
        return None;
    }
    button(footer, "请点击游戏界面")
}

pub(super) fn canonical(text: &str) -> String {
    crate::commands::automation::cn_nav::canonical_alnum(text)
}

pub(super) fn matched_name(actual: &str, expected: &str, allowed_ids: &[u32]) -> bool {
    use crate::commands::catalog::resolve_cn_servant_identity_name;
    match (
        resolve_cn_servant_identity_name(actual, allowed_ids),
        resolve_cn_servant_identity_name(expected, allowed_ids),
    ) {
        (Ok(actual_id), Ok(expected_id)) => actual_id == expected_id,
        _ => false,
    }
}

pub(super) fn same_card(first: &[u8], second: &[u8]) -> bool {
    first.len() == 360
        && second.len() == 360
        && first
            .iter()
            .zip(second)
            .map(|(a, b)| a.abs_diff(*b) as u32)
            .sum::<u32>()
            <= 360 * 4
}
