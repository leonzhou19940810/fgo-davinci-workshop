use super::readings::{button, canonical, confirmation_point};
use super::*;

fn quote() -> BondQuote {
    BondQuote {
        servant: "水妃摩根".into(),
        level: 10,
        previous_cap: 10,
        next_cap: 11,
        lanterns: 1,
        owned_lanterns: 24,
        qp: 10_000_000,
        owned_qp: 20_000_000,
        portrait: vec![30; 360],
    }
}

#[test]
fn observed_cn_confirmation_uses_bound_preview_not_missing_dialog_name() {
    let dialog: Vec<OcrFragment> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/confirmation.json"
    ))
    .unwrap();
    assert!(confirmation_point(&dialog, 10_000_000, 20_000_000, &quote()).is_some());
}

#[test]
fn confirmation_rejects_wrong_cost_balance_cancel_and_other_dialogs() {
    let dialog: Vec<OcrFragment> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/confirmation.json"
    ))
    .unwrap();
    assert!(confirmation_point(&dialog, 100_000_000, 20_000_000, &quote()).is_none());
    assert!(confirmation_point(&dialog, 10_000_000, 10_000_000, &quote()).is_none());
    for text in [
        "牵绊等级上限开放",
        "是否进行牵绊等级上限开放",
        "取消",
        "决定",
    ] {
        let mut damaged = dialog.clone();
        damaged.retain(|row| canonical(&row.text) != text);
        assert!(confirmation_point(&damaged, 10_000_000, 20_000_000, &quote()).is_none());
    }
    let mut unknown_dialog = dialog.clone();
    unknown_dialog[0].text = "从者强化".into();
    assert!(confirmation_point(&unknown_dialog, 10_000_000, 20_000_000, &quote()).is_none());
}

#[test]
fn low_confidence_decide_is_local_to_the_verified_right_hand_button() {
    let dialog: Vec<OcrFragment> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/confirmation.json"
    ))
    .unwrap();
    assert!(button(&dialog, "决定").is_none());
    assert!(confirmation_point(&dialog, 10_000_000, 20_000_000, &quote()).is_some());
    for (confidence, x) in [(0.89, 0.62), (0.95, 0.15)] {
        let mut damaged = dialog.clone();
        let decide = damaged.iter_mut().find(|r| r.text == "决定").unwrap();
        decide.ocr_confidence = confidence;
        decide.region.x = x;
        assert!(confirmation_point(&damaged, 10_000_000, 20_000_000, &quote()).is_none());
    }
}

#[derive(serde::Deserialize)]
struct ResultRead {
    title: Vec<OcrFragment>,
    previous: Vec<OcrFragment>,
    next: Vec<OcrFragment>,
    footer: Vec<OcrFragment>,
}

#[test]
fn real_result_reports_opened_cap_without_claiming_a_bond_level_gain() {
    let read: ResultRead = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/result.json"
    ))
    .unwrap();
    assert!(result_point(
        &read.title,
        &read.previous,
        &read.next,
        &read.footer,
        &quote()
    )
    .is_some());
    let mut wrong = quote();
    wrong.level = 11;
    assert!(result_point(
        &read.title,
        &read.previous,
        &read.next,
        &read.footer,
        &wrong
    )
    .is_none());
    wrong = quote();
    wrong.next_cap = 12;
    assert!(result_point(
        &read.title,
        &read.previous,
        &read.next,
        &read.footer,
        &wrong
    )
    .is_none());
    assert!(result_point(&[], &read.previous, &read.next, &read.footer, &quote()).is_none());
    assert!(result_point(&read.title, &read.previous, &read.next, &[], &quote()).is_none());
}

#[test]
fn quantity_reads_never_accept_a_matching_substring_or_uncertain_digits() {
    let row = |text: &str, confidence: f64| OcrFragment {
        text: text.into(),
        region: rect(1, 1, 20, 20),
        ocr_confidence: confidence,
    };
    assert_eq!(
        number_from_rows(&[row("10,000,000", 0.99)]).unwrap(),
        10_000_000
    );
    assert!(number_from_rows(&[row("10,000,000", 0.90)]).is_err());
    assert!(number_from_rows(&[row("10,000,000", 0.99), row("100,000,000", 0.99)]).is_err());
    assert_eq!(pair_from_rows(&[row("10/11", 0.99)]).unwrap(), (10, 11));
    assert!(pair_from_rows(&[row("及10/11", 0.99)]).is_err());
}

#[test]
fn name_punctuation_does_not_bypass_owned_identity_binding() {
    assert_eq!(
        canonical("阿尔托莉雅 潘德拉贡"),
        canonical("阿尔托莉雅·潘德拉贡")
    );
    assert!(!matched_name("未知角色", "未知角色", &[]));
    assert!(!matched_name("未知角色", "阿尔托莉雅·潘德拉贡", &[]));
}
