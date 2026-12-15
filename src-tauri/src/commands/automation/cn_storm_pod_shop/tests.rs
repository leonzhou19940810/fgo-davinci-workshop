use super::readings::{
    activity_cancel, all_visible_sold_out, area, dialog_from_focused_readings,
    dialog_from_readings, exit_shop_action, inside, list_owned_bounds, number, number_text,
    purchase_observed, purchase_success_close, quote_from_numbers, validate_purchase,
    ExitShopAction,
};
use super::{
    center_product_gesture, list_scroll_gesture, stock_decision, submit_verified_once,
    PurchaseQuote, ShopQuote, StockDecision, SubmitFailure, MANA_PRISM_BALANCE_BOUNDS,
    SHOP_LIST_OCR_BOUNDS, SHOP_LIST_SCROLL_LIMIT, SHOP_REACH_TIMEOUT_SECS,
};
use crate::screen::OcrFragment;
use serde::Deserialize;
fn quote(owned: u32, remaining: u32, mana_prisms: u64) -> ShopQuote {
    ShopQuote {
        owned,
        capacity: 9,
        remaining,
        unit_cost: 10,
        mana_prisms,
        max_quantity: (9 - owned).min(remaining).min((mana_prisms / 10) as u32),
    }
}
#[test]
fn only_verified_zero_requests_restock() {
    for owned in [1, 5, 9] {
        assert_eq!(stock_decision(Some(owned), 1), StockDecision::Ready);
    }
    assert_eq!(stock_decision(Some(0), 1), StockDecision::Restock);
    assert_eq!(stock_decision(None, 1), StockDecision::ReadAgain);
    assert_eq!(stock_decision(Some(1), 2), StockDecision::Insufficient);
    for owned in [None, Some(0), Some(1), Some(9)] {
        assert_eq!(stock_decision(owned, 0), StockDecision::Ready);
    }
}
#[test]
fn amount_parser_rejects_partial_numbers_and_unrelated_units() {
    assert_eq!(number_text("36,223"), Some(36223));
    assert_eq!(number_text("2 个"), Some(2));
    assert_eq!(number_text("34次"), Some(34));
    for text in ["1/9", "约10", "10日", "1O", "-1"] {
        assert_eq!(number_text(text), None)
    }
}
#[test]
fn preview_checks_capacity_stock_balance_and_total() {
    let mut p = PurchaseQuote {
        shop: quote(4, 34, 1000),
        quantity: 5,
        total_cost: 50,
    };
    assert!(validate_purchase(&p).is_ok());
    p.quantity = 6;
    p.total_cost = 60;
    assert!(validate_purchase(&p).is_err());
    p.quantity = 5;
    p.total_cost = 40;
    assert!(validate_purchase(&p).is_err());
    assert_eq!(quote(8, 40, 1000).max_quantity, 1);
    assert_eq!(quote(0, 2, 1000).max_quantity, 2);
    assert_eq!(quote(0, 40, 15).max_quantity, 1);
    assert_eq!(quote(9, 40, 1000).max_quantity, 0);
}
#[test]
fn readback_requires_inventory_stock_and_currency_to_match() {
    let before = PurchaseQuote {
        shop: quote(4, 34, 1000),
        quantity: 5,
        total_cost: 50,
    };
    let after = quote(9, 29, 950);
    assert!(purchase_observed(&before, &after));
    assert!(!purchase_observed(&before, &before.shop));
    assert!(!purchase_observed(&before, &quote(9, 34, 950)));
    assert!(!purchase_observed(&before, &quote(9, 29, 1000)));
    assert!(!purchase_observed(&before, &quote(8, 29, 950)));
}
#[test]
fn observed_list_inventory_reads_empty_partial_and_dimmed_full_counts() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Reading {
        expected: u64,
        title_y: f64,
        fragments: Vec<OcrFragment>,
    }
    // Frozen-runtime output from three actual list crops. Only the digit
    // crops and their OCR boxes are retained; no account screenshot.
    let readings: Vec<Reading> = serde_json::from_str(include_str!(
        "../fixtures/storm-shop/list-owned-counts.json"
    ))
    .unwrap();
    assert_eq!(
        readings.iter().map(|r| r.expected).collect::<Vec<_>>(),
        [0, 4, 9]
    );
    for reading in readings {
        let bounds = list_owned_bounds(reading.title_y);
        assert_eq!(number(&reading.fragments, bounds), Some(reading.expected));
        let mut uncertain = reading.fragments.clone();
        uncertain.iter_mut().for_each(|r| r.ocr_confidence = 0.91);
        assert_eq!(number(&uncertain, bounds), None);
        let mut notice = reading.fragments;
        notice
            .iter_mut()
            .for_each(|r| r.text = "风暴罐超过持有上限".into());
        assert_eq!(number(&notice, bounds), None);
    }
}

#[test]
fn actual_success_dialog_closes_only_for_matching_receipt() {
    let body: Vec<OcrFragment> =
        serde_json::from_str(include_str!("../fixtures/storm-shop/purchase-success.json")).unwrap();
    let receipt = PurchaseQuote {
        shop: quote(0, 34, 1000),
        quantity: 9,
        total_cost: 90,
    };
    let close = purchase_success_close(&body, &receipt).unwrap();
    assert!(close.x > 0.4 && close.x < 0.6 && close.y > 0.7);
    for (old, new) in [
        ("『风暴罐x9』。", "『风暴罐x8』。"),
        ("『风暴罐x9』。", "『灵脉石x9』。"),
        ("所持 0个→9个", "所持 1个→9个"),
        ("成功获得", "是否交换"),
    ] {
        let mut wrong = body.clone();
        wrong
            .iter_mut()
            .filter(|r| r.text == old)
            .for_each(|r| r.text = new.into());
        assert!(purchase_success_close(&wrong, &receipt).is_none(), "{new}");
    }
    let mut uncertain = body.clone();
    uncertain
        .iter_mut()
        .filter(|r| r.text.contains("风暴罐"))
        .for_each(|r| r.ocr_confidence = 0.8);
    assert!(purchase_success_close(&uncertain, &receipt).is_none());
    let mut different = receipt.clone();
    different.quantity = 8;
    different.total_cost = 80;
    assert!(purchase_success_close(&body, &different).is_none());
    // A success notice only permits closing it. It never replaces the
    // inventory, stock, and currency verification on the revealed shop.
    assert!(!purchase_observed(&receipt, &quote(9, 34, 1000)));
    assert!(purchase_observed(&receipt, &quote(9, 25, 910)));
}
fn fixture(name: &str) -> Vec<OcrFragment> {
    let text = match name {
        "one" => include_str!("../fixtures/storm-shop/quantity-one.json"),
        "two" => include_str!("../fixtures/storm-shop/quantity-two.json"),
        "entry" => include_str!("../fixtures/storm-shop/activity-cancel.json"),
        _ => unreachable!(),
    };
    serde_json::from_str::<crate::screen::OcrRegionResult>(text)
        .unwrap()
        .fragments
}
#[test]
fn captured_dialog_fragments_keep_one_and_two_quantities() {
    for (name, n) in [("one", 1), ("two", 2)] {
        let body = fixture(name);
        let quote = dialog_from_readings(&body, 2, 16, 10, 7, 1000).unwrap();
        assert_eq!(quote.quantity, n);
        assert_eq!(quote.total_cost, u64::from(n * 10));
    }
}

#[test]
fn focused_dialog_crops_avoid_wide_body_bleed_and_low_confidence() {
    let mut body = fixture("one");
    for row in &mut body {
        if inside(row, area(0.65, 0.62, 0.095, 0.09)) {
            row.ocr_confidence = 0.84;
        }
        if inside(row, area(0.65, 0.52, 0.095, 0.08)) {
            row.text = "2240 个 20次".into();
        }
    }
    assert!(dialog_from_readings(&body, 0, 15, 10, 9, 38098).is_err());

    let mk = |text: &str, x, y, w, h, conf| OcrFragment {
        text: text.into(),
        region: area(x, y, w, h),
        ocr_confidence: conf,
    };
    let qty_rows = vec![
        mk("1", 0.679, 0.644, 0.029, 0.050, 0.997),
        mk("个", 0.692, 0.632, 0.042, 0.067, 0.963),
    ];
    let cost_rows = vec![
        mk("10", 0.661, 0.529, 0.041, 0.059, 0.9999),
        mk("个", 0.703, 0.541, 0.026, 0.046, 0.962),
    ];
    let quote =
        dialog_from_focused_readings(&body, &qty_rows, &cost_rows, 0, 15, 10, 9, 38098).unwrap();
    assert_eq!(quote.quantity, 1);
    assert_eq!(quote.total_cost, 10);
}
#[test]
fn changed_product_currency_or_low_confidence_cannot_be_submitted() {
    for (old, new) in [("风暴罐", "迦勒底之人"), ("魔力棱镜", "稀有魔力棱镜")] {
        let mut body = fixture("two");
        body.iter_mut()
            .filter(|r| r.text == old)
            .for_each(|r| r.text = new.into());
        assert!(dialog_from_readings(&body, 2, 16, 10, 7, 1000).is_err());
    }
    let mut body = fixture("two");
    body.iter_mut()
        .filter(|r| inside(r, area(0.65, 0.62, 0.095, 0.09)))
        .for_each(|r| r.ocr_confidence = 0.80);
    assert!(dialog_from_readings(&body, 2, 16, 10, 7, 1000).is_err());
    let mut body = fixture("two");
    let quantity = body
        .iter()
        .find(|r| inside(r, area(0.65, 0.62, 0.095, 0.09)))
        .unwrap()
        .clone();
    body.push(quantity);
    assert!(dialog_from_readings(&body, 2, 16, 10, 7, 1000).is_err());
}
#[test]
fn empty_stock_full_inventory_and_insufficient_funds_are_not_errors() {
    assert_eq!(quote_from_numbers(9, 16, 10, 1000).unwrap().max_quantity, 0);
    assert_eq!(quote_from_numbers(0, 0, 10, 1000).unwrap().max_quantity, 0);
    assert_eq!(quote_from_numbers(0, 16, 10, 9).unwrap().max_quantity, 0);
    assert!(quote_from_numbers(10, 16, 10, 1000).is_err());
    assert!(quote_from_numbers(0, 16, 0, 1000).is_err());
    assert!(quote_from_numbers(u64::MAX, 16, 10, 1000).is_err());
}
#[test]
fn confirmation_never_retries_and_distinguishes_uncertain_transport_failure() {
    let quote = PurchaseQuote {
        shop: quote(4, 34, 1000),
        quantity: 5,
        total_cost: 50,
    };
    let mut changed = quote.clone();
    changed.quantity = 4;
    changed.total_cost = 40;
    let mut calls = 0;
    let err = submit_verified_once(&quote, &changed, || {
        calls += 1;
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(err, SubmitFailure::BeforeSend(_)));
    assert_eq!(calls, 0);
    let err = submit_verified_once(&quote, &quote, || {
        calls += 1;
        Err("disconnected after send".into())
    })
    .unwrap_err();
    assert!(matches!(err, SubmitFailure::AfterSend(_)));
    assert_eq!(calls, 1);
    assert!(!purchase_observed(&quote, &quote.shop));
    submit_verified_once(&quote, &quote, || {
        calls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(calls, 2); // One call for each independent submission, no hidden retry.
    assert!(!purchase_observed(&quote, &quote.shop)); // A successful ADB send is not a receipt.
}
#[test]
fn resource_entry_preview_can_only_cancel_never_start_mission() {
    let rows = fixture("entry");
    let point = activity_cancel(&rows).unwrap().unwrap();
    assert!(point.x < 0.46 && point.y > 0.70);
    let mut missing = rows.clone();
    missing.retain(|r| r.text != "取消");
    assert!(activity_cancel(&missing).is_err());
    let mut missing = rows.clone();
    missing.retain(|r| !r.text.contains("风暴罐"));
    assert!(activity_cancel(&missing).is_err());
    assert!(activity_cancel(&fixture("one")).unwrap().is_none());
}

#[test]
fn shop_scroll_and_centering_gestures_cannot_skip_or_overshoot_product_window() {
    let readable_min = 0.13;
    let readable_max = 0.69;
    let visible_max = 0.85;

    let (down_from, down_to, down_ms) = list_scroll_gesture(false);
    let (up_from, up_to, up_ms) = list_scroll_gesture(true);
    let down_delta = down_from - down_to;
    let up_delta = up_to - up_from;
    assert!(down_delta > 0.30 && down_delta < (readable_max - readable_min));
    assert!((down_delta - up_delta).abs() < 1e-9);
    assert!(down_ms >= 600 && up_ms >= 600);

    // Gentle centering drag must bring any bottom-visible product (y in (0.69, 0.85])
    // strictly inside [0.13, 0.69] without flinging it above the top edge.
    let (c_from, c_to, c_ms) = center_product_gesture();
    let c_delta = c_from - c_to;
    assert!(c_ms >= 550);
    for y in [0.70_f64, 0.76, 0.84] {
        let landed = y - c_delta;
        assert!(
            landed >= readable_min + 0.10 && landed <= readable_max,
            "y={y} landed at {landed}"
        );
    }
    assert!(visible_max - c_delta <= readable_max);

    // Narrow scroll OCR strip must cover shop title, product title, and list key bounds.
    let contains = |outer: crate::screen::NormRect, inner: crate::screen::NormRect| {
        inner.x >= outer.x - 1e-9
            && inner.y >= outer.y - 1e-9
            && inner.x + inner.w <= outer.x + outer.w + 1e-9
            && inner.y + inner.h <= outer.y + outer.h + 1e-9
    };
    assert!(contains(SHOP_LIST_OCR_BOUNDS, area(0.7, 0., 0.3, 0.12)));
    assert!(contains(SHOP_LIST_OCR_BOUNDS, area(0.55, 0.13, 0.36, 0.72)));
    assert!(contains(SHOP_LIST_OCR_BOUNDS, area(0.54, 0.13, 0.42, 0.72)));
    assert!(SHOP_LIST_SCROLL_LIMIT >= 60 && SHOP_REACH_TIMEOUT_SECS >= 150);
    // Wallet crop must start below the quantity dialog's bright bottom border (~0.901)
    // and stay tall enough (>= 0.06) for 720p DB text detection.
    assert!(MANA_PRISM_BALANCE_BOUNDS.y > 0.902);
    assert!(MANA_PRISM_BALANCE_BOUNDS.h >= 0.06);
    assert!(MANA_PRISM_BALANCE_BOUNDS.x <= 0.22 && MANA_PRISM_BALANCE_BOUNDS.x + MANA_PRISM_BALANCE_BOUNDS.w >= 0.31);
}

#[test]
fn sold_out_zone_detector_triggers_only_when_no_available_items_are_visible() {
    let frag = |y: f64, text: &str, conf: f64| OcrFragment {
        text: text.into(),
        region: area(0.75, y, 0.05, 0.03),
        ocr_confidence: conf,
    };
    assert!(all_visible_sold_out(&[
        frag(0.18, "售罄", 0.99),
        frag(0.46, "售罄", 0.99),
        frag(0.74, "售罄", 0.99),
    ]));
    // Boundary screen with an active item still visible must stay false.
    assert!(!all_visible_sold_out(&[
        frag(0.18, "34次", 0.99),
        frag(0.46, "售罄", 0.99),
        frag(0.74, "售罄", 0.99),
    ]));
    // Single or low-confidence sold-out label must not falsely trigger bounce.
    assert!(!all_visible_sold_out(&[frag(0.46, "售罄", 0.99)]));
    assert!(!all_visible_sold_out(&[
        frag(0.18, "售罄", 0.80),
        frag(0.46, "售罄", 0.99),
    ]));
    assert!(!all_visible_sold_out(&[
        frag(0.18, "20次", 0.99),
        frag(0.46, "20次", 0.99),
    ]));
}

#[test]
fn exit_shop_steps_back_from_grand_submap_until_terminal() {
    let f = |x: f64, y: f64, text: &str| OcrFragment {
        text: text.into(),
        region: area(x, y, 0.06, 0.04),
        ocr_confidence: 0.99,
    };
    // 1. Inside Da Vinci's Shop -> tap top-left 关闭.
    let shop = [f(0.82, 0.03, "达·芬奇工房"), f(0.05, 0.04, "关闭"), f(0.89, 0.88, "菜单")];
    assert!(matches!(exit_shop_action(&shop, false), ExitShopAction::Tap(p) if p.x < 0.14 && p.y < 0.12));

    // 2. Returned from Shop into Grand Duel difficulty list / class selector (菜单 + 返回, not Terminal) -> tap 返回.
    let grand_submap = [f(0.05, 0.04, "返回"), f(0.89, 0.88, "菜单")];
    assert!(matches!(
        exit_shop_action(&grand_submap, false),
        ExitShopAction::Tap(p) if p.x < 0.14 && p.y < 0.12
    ));

    // 3. Inside Chaldea Gate subpage (迦勒底之门 + top-left 关闭 + 菜单) -> tap 关闭 back to Terminal.
    let chaldea_gate = [
        f(0.80, 0.03, "迦勒底之门"),
        f(0.06, 0.04, "关闭"),
        f(0.89, 0.88, "菜单"),
    ];
    assert!(matches!(
        exit_shop_action(&chaldea_gate, false),
        ExitShopAction::Tap(p) if p.x < 0.14 && p.y < 0.12
    ));

    // Unrecognized subpage with top-left 关闭 + 菜单 MUST Wait (never tap unknown close blindly).
    let unknown_close = [f(0.06, 0.04, "关闭"), f(0.89, 0.88, "菜单")];
    assert_eq!(exit_shop_action(&unknown_close, false), ExitShopAction::Wait);

    // 4. Reached Terminal (event-active "通知" OR terminalTitle template) -> Arrived.
    let event_terminal = [f(0.05, 0.04, "通知"), f(0.89, 0.88, "菜单")];
    assert_eq!(exit_shop_action(&event_terminal, false), ExitShopAction::Arrived);
    assert_eq!(exit_shop_action(&[f(0.89, 0.88, "菜单")], true), ExitShopAction::Arrived);

    // 5. Loading frame -> Wait, never click blindly.
    assert_eq!(exit_shop_action(&[], false), ExitShopAction::Wait);
}

mod prop_tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        /// P1/P5 (8948ea13, 5e1d741d, 4f834dfd, 62238639):
        /// Focused OCR readings for storm-pod purchase ALWAYS enforce
        /// `qty * unit_cost == total_cost`, `qty <= remaining`, `total_cost <= mana_prisms`,
        /// and remain immune to arbitrary translucent background bleed in `body`.
        #[test]
        fn prop_p1_focused_storm_pod_dialog_enforces_arithmetic_and_ignores_background_bleed(
            owned in 0u64..=9u64,
            remaining in 1u64..=20u64,
            unit_cost in prop_oneof![Just(10u64), Just(20u64), Just(50u64)],
            qty in 1u64..=10u64,
            cost_mismatch in any::<bool>(),
            mana_prisms in 0u64..=50_000u64,
            bleed_noise in prop_oneof![Just("2240 个 20次"), Just("9999 个"), Just("剩余 22日")],
        ) {
            let max_quantity = remaining
                .min(9u64.saturating_sub(owned))
                .min(mana_prisms / unit_cost);
            let reported_total = if cost_mismatch {
                qty * unit_cost + 1
            } else {
                qty * unit_cost
            };
            let body = vec![
                OcrFragment {
                    text: "风暴罐".into(),
                    region: area(0.39, 0.14, 0.12, 0.05),
                    ocr_confidence: 0.99,
                },
                OcrFragment {
                    text: "魔力棱镜".into(),
                    region: area(0.31, 0.52, 0.12, 0.05),
                    ocr_confidence: 0.99,
                },
                OcrFragment {
                    text: "取消".into(),
                    region: area(0.30, 0.79, 0.10, 0.06),
                    ocr_confidence: 0.99,
                },
                OcrFragment {
                    text: "交换".into(),
                    region: area(0.58, 0.79, 0.10, 0.06),
                    ocr_confidence: 0.99,
                },
                // Translucent background bleed must NEVER corrupt focused crop numbers.
                OcrFragment {
                    text: bleed_noise.into(),
                    region: area(0.58, 0.56, 0.20, 0.05),
                    ocr_confidence: 0.99,
                },
            ];
            let qty_rows = vec![OcrFragment {
                text: format!("{qty} 个"),
                region: area(0.67, 0.64, 0.05, 0.04),
                ocr_confidence: 0.99,
            }];
            let total_rows = vec![OcrFragment {
                text: format!("{reported_total} 个"),
                region: area(0.67, 0.54, 0.05, 0.04),
                ocr_confidence: 0.99,
            }];

            let res = dialog_from_focused_readings(
                &body,
                &qty_rows,
                &total_rows,
                owned,
                remaining,
                unit_cost,
                max_quantity,
                mana_prisms,
            );
            let valid = !cost_mismatch
                && qty > 0
                && qty <= max_quantity
                && reported_total <= mana_prisms;
            if valid {
                let quote = res.expect("valid focused storm-pod dialog must succeed");
                prop_assert_eq!(u64::from(quote.quantity), qty);
                prop_assert_eq!(quote.total_cost, qty * unit_cost);
                prop_assert!(quote.total_cost <= quote.shop.mana_prisms);
            } else {
                prop_assert!(res.is_err(), "invalid dialog must be rejected: owned={owned} rem={remaining} qty={qty} total={reported_total} mp={mana_prisms}");
            }
        }

        /// P2 (1a0264b5, 439b3710, 96585a99):
        /// Any list page with >=2 sold-out entries and zero remaining-count rows
        /// triggers `all_visible_sold_out`; adding ANY active row immediately disables it.
        /// Exiting shop from a sub-map with `菜单`+`返回` (no `通知`) always taps `返回`.
        #[test]
        fn prop_p2_shop_sold_out_detection_and_submap_exit_invariants(
            sold_count in 2usize..=6usize,
            has_active_row in any::<bool>(),
            terminal_title in any::<bool>(),
            has_notice in any::<bool>(),
        ) {
            let mut rows: Vec<OcrFragment> = (0..sold_count)
                .map(|i| OcrFragment {
                    text: "售罄".into(),
                    region: area(0.75, 0.16 + i as f64 * 0.10, 0.06, 0.04),
                    ocr_confidence: 0.96,
                })
                .collect();
            if has_active_row {
                rows.push(OcrFragment {
                    text: "剩余 10次".into(),
                    region: area(0.74, 0.72, 0.08, 0.04),
                    ocr_confidence: 0.96,
                });
            }
            prop_assert_eq!(all_visible_sold_out(&rows), !has_active_row);

            let mut nav_rows = vec![
                OcrFragment {
                    text: "菜单".into(),
                    region: area(0.88, 0.86, 0.08, 0.08),
                    ocr_confidence: 0.96,
                },
                OcrFragment {
                    text: "返回".into(),
                    region: area(0.02, 0.02, 0.08, 0.06),
                    ocr_confidence: 0.96,
                },
            ];
            if has_notice {
                nav_rows.push(OcrFragment {
                    text: "通知".into(),
                    region: area(0.02, 0.02, 0.08, 0.06),
                    ocr_confidence: 0.96,
                });
            }
            let act = exit_shop_action(&nav_rows, terminal_title);
            if terminal_title || has_notice {
                prop_assert_eq!(act, ExitShopAction::Arrived);
            } else {
                prop_assert!(matches!(act, ExitShopAction::Tap(_)));
            }
        }
    }
}

#[test]
fn purchase_verification_reads_new_list_before_old_dialog_file_can_be_reused() {
    // The repository keeps the confirmation OCR, not the account screenshot.
    // Use distinct PNG identities for the stale file and the live stream.
    let dialog = fixture("two");
    let before = dialog_from_readings(&dialog, 2, 16, 10, 7, 1000).unwrap();
    let old = include_bytes!(
        "../../../../../sidecar/cv-code/tests/test_data/cn_storm_shop/list-owned-0.png"
    );
    let live = include_bytes!(
        "../../../../../sidecar/cv-code/tests/test_data/cn_storm_shop/list-owned-4.png"
    );
    let dir = tempfile::tempdir().unwrap();
    let frame = dir.path().join("shop.png");
    std::fs::write(&frame, old).unwrap();
    let samples: serde_json::Value = serde_json::from_str(include_str!(
        "../fixtures/storm-shop/list-owned-counts.json"
    ))
    .unwrap();
    let list = &samples[1];
    let read_text = |_: &mut (), path: &std::path::Path| -> Result<Vec<OcrFragment>, String> {
        let bytes = std::fs::read(path).unwrap();
        if bytes == old.as_slice() {
            return Ok(dialog.clone());
        }
        assert_eq!(bytes, live.as_slice());
        Ok(serde_json::from_value(list["fragments"].clone()).unwrap())
    };
    assert!(super::readings::is_dialog(
        &read_text(&mut (), &frame).unwrap()
    ));
    // Simulate observe_file_with_recovery publishing a fresh stream PNG.
    // Reuse the file immediately on return, before checking the receipt.
    let observe = |read: &mut dyn FnMut(&std::path::Path) -> Result<super::VerifyObs, String>| {
        std::fs::write(&frame, live).unwrap();
        let result = read(&frame);
        std::fs::write(&frame, old).unwrap();
        result.unwrap()
    };
    let result = observe(&mut |observed| {
        super::purchase_snapshot(
            &mut (),
            observed,
            (1920, 1080),
            &before,
            read_text,
            |_, _| panic!("stale confirmation dialog"),
            |_, path, rows| {
                assert_eq!(std::fs::read(path).unwrap(), live.as_slice());
                let owned =
                    number(rows, list_owned_bounds(list["titleY"].as_f64().unwrap())).unwrap();
                quote_from_numbers(owned, 14, 10, 980)
            },
        )
    });
    assert!(
        matches!(result, super::VerifyObs::Quote(Some(ref after)) if purchase_observed(&before, after))
    );
}
