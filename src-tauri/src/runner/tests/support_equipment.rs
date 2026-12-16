// Support equipment: kept in the parent test module to preserve test names and access.

#[test]
fn ce_search_region_uses_fixed_ce_column_and_anchor_y() {
    let anchor = NormRect {
        x: 0.84,
        y: 0.29,
        w: 0.07,
        h: 0.06,
    };
    let out = ce_search_region(anchor);
    assert!(SUPPORT_CE_CENTER_FROM_BUTTON_TOP_Y - SUPPORT_CE_H / 2.0 < 0.155);
    approx(out.y - anchor.y, 0.148);
    approx(out.x, SUPPORT_CE_X);
    approx(
        out.y,
        0.29 + SUPPORT_CE_CENTER_FROM_BUTTON_TOP_Y - SUPPORT_CE_H / 2.0,
    );
    approx(out.w, SUPPORT_CE_W);
    approx(out.h, SUPPORT_CE_H);
}

#[test]
fn ce_search_region_tracks_anchor_when_list_scrolls() {
    let anchor = NormRect {
        x: 0.84,
        y: 0.61,
        w: 0.07,
        h: 0.06,
    };
    let out = ce_search_region(anchor);
    approx(out.x, SUPPORT_CE_X);
    approx(
        out.y,
        0.61 + SUPPORT_CE_CENTER_FROM_BUTTON_TOP_Y - SUPPORT_CE_H / 2.0,
    );
}

#[test]
fn grand_ce_search_region_anchors_to_confirm_button() {
    let region = NormRect {
        x: 0.30,
        y: 0.40,
        w: 0.50,
        h: 0.10,
    };
    let mut row = support_row(None, vec![], vec![]);
    row.row_region = region;
    row.score_anchor = Some(NormRect {
        x: 0.80,
        y: 0.60,
        w: 0.04,
        h: 0.06,
    });
    let first = grand_ce_search_region(&row, 0).unwrap();
    let second = grand_ce_search_region(&row, 1).unwrap();
    let third = grand_ce_search_region(&row, 2).unwrap();

    assert!(first.y < second.y);
    assert!(second.y < third.y);
    approx(first.x, SUPPORT_GRAND_CE_X);
    approx(first.w, SUPPORT_GRAND_CE_W);
    approx(
        third.y + third.h / 2.0,
        0.60 + SUPPORT_GRAND_CE_THIRD_CENTER_FROM_BUTTON_TOP_Y,
    );
    assert!(grand_ce_search_region(&row, 3).is_none());
}

#[test]
fn format_ce_verification_summary_empty_when_no_checks() {
    assert_eq!(format_ce_verification_summary(&[], &[]), "");
}

#[test]
fn format_ce_verification_summary_artwork_only() {
    let summary = format_ce_verification_summary(&[artwork_check("full", 0.85, 0.70, true)], &[]);
    assert!(summary.contains("完整匹配"), "should contain variant label");
    assert!(summary.contains("0.85"), "should contain score");
    assert!(summary.contains("0.70"), "should contain threshold");
    assert!(!summary.contains("满破"), "should not contain icon label");
}

#[test]
fn format_ce_verification_summary_includes_icon_check() {
    let summary = format_ce_verification_summary(&[], &[icon_check("mlb", 0.60, 0.75, false)]);
    assert!(summary.contains("满破图标"), "should contain mlb label");
    assert!(summary.contains("0.60"), "should contain score");
}

#[test]
fn mismatch_from_ce_result_none_when_passed() {
    let mut result = ce_result();
    result.score = 0.90;
    result.passed = true;
    assert!(mismatch_from_ce_result("礼装 1", &result, 0.70).is_none());
}

#[test]
fn mismatch_from_ce_result_plain_mismatch_reason_has_no_scores() {
    let mut result = ce_result();
    result.score = 0.55;
    result.artwork_checks = vec![artwork_check("full", 0.55, 0.70, false)];
    let mismatch = mismatch("礼装 1", 0.70, result);

    assert_reason_and_debug(&mismatch, "礼装 1 不匹配", &["完整匹配", "0.55"]);
}

#[test]
fn mismatch_from_ce_result_plain_mismatch_no_score_details_in_reason() {
    let mut result = ce_result();
    result.score = 0.55;
    result.artwork_checks = vec![artwork_check("full", 0.55, 0.70, false)];
    let mismatch = mismatch("礼装 1", 0.70, result);

    assert!(
        !mismatch.reason().contains("0.55"),
        "reason must not contain raw score"
    );
    assert!(
        !mismatch.reason().contains("完整匹配"),
        "reason must not contain variant label"
    );
}

#[test]
fn grand_ce_artwork_failure_takes_precedence_over_mlb_icon() {
    for (score, expected) in [
        (-0.07, "冠位礼装 1 不匹配"),
        (0.88, "冠位礼装 1 满破图标不匹配"),
    ] {
        let mut result = ce_result();
        result.score = score;
        result.full_gate_passed = score >= 0.70;
        result.icon_checks = vec![icon_check("mlb", 0.54, 0.70, false)];
        assert_reason_and_debug(
            &mismatch("冠位礼装 1", 0.70, result),
            expected,
            &["满破图标"],
        );
    }
}

#[test]
fn mismatch_from_ce_result_icon_mismatch_names_icon_kind() {
    let mut result = ce_result();
    result.score = 0.85;
    result.artwork_checks = vec![artwork_check("full", 0.85, 0.70, true)];
    result.icon_checks = vec![icon_check("mlb", 0.50, 0.75, false)];
    let mismatch = mismatch("礼装 2", 0.70, result);

    assert_reason_and_debug(&mismatch, "礼装 2 满破图标不匹配", &["满破图标"]);
    assert!(
        !mismatch.reason().contains("0.50"),
        "reason must not contain score"
    );
}

#[test]
fn mismatch_from_ce_result_full_gate_mismatch_reason_contains_scores_but_not_summary() {
    let mut result = ce_result();
    result.score = 0.90;
    result.artwork_checks = vec![
        artwork_check("full", 0.72, 0.80, false),
        artwork_check("center", 0.90, 0.70, true),
    ];
    result.full_gate_passed = false;
    result.full_gate_score = 0.72;
    result.full_gate_threshold = 0.80;

    let mismatch = mismatch("礼装 3", 0.70, result);

    assert!(
        mismatch.reason().contains("礼装 3 完整匹配不足"),
        "reason should start with label"
    );
    assert!(
        mismatch.reason().contains("0.72"),
        "reason should include gate score"
    );
    assert!(
        mismatch.reason().contains("0.80"),
        "reason should include gate threshold"
    );
    assert!(
        !mismatch.reason().contains("完整匹配（"),
        "reason must not contain variant summary"
    );
    assert_reason_and_debug(&mismatch, mismatch.reason(), &["完整匹配"]);
}
