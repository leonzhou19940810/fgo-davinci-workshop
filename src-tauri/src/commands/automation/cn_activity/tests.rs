use super::*;

#[test]
fn raid_ap_recovery_close_requires_only_the_verified_bottom_button() {
    let button = |text| raid_fragment(text, 1., 0.466, 0.815, 0.066, 0.081);
    let close = ap_recovery_close_point(&[button("关闭")]).unwrap();
    assert!((close.x - 0.499).abs() < 1e-6);
    assert!((close.y - 0.8555).abs() < 1e-6);
    // PP-OCRv6 also reads a clipped background label in the lower-right
    // corner of ap_recovery_cn_enabled_row.png (2560 × 1440).
    let corner = |text| raid_fragment(text, 0.75616, 0.61758, 0.91111, 0.03203, 0.02778);
    let large = raid_fragment("关闭", 0.99994, 0.46719, 0.81667, 0.06367, 0.07917);
    assert!(ap_recovery_close_point(&[large, corner("CA")]).is_some());
    for rows in [
        vec![],
        vec![raid_fragment("关闭", 1., 0.058, 0.025, 0.052, 0.062)],
        vec![raid_fragment("关闭", 1., 0.64, 0.815, 0.066, 0.081)],
        vec![raid_fragment("关闭", 0.84, 0.466, 0.815, 0.066, 0.081)],
        vec![button("关闭"), button("关闭")],
        vec![button("兑换青铜树苗")],
        vec![button("决定")],
        vec![button("关闭并使用")],
        vec![button("关闭"), button("决定")],
        vec![button("关闭"), corner("使用")],
        vec![button("关闭"), corner("OK")],
        vec![button("关闭"), corner("关闭")],
        vec![
            button("关闭"),
            raid_fragment("CA", 0.75, 0.48, 0.85, 0.03, 0.03),
        ],
        vec![
            button("关闭"),
            raid_fragment("使用", 0.8, 0.56, 0.815, 0.06, 0.08),
        ],
    ] {
        assert_eq!(ap_recovery_close_point(&rows), None, "{rows:?}");
    }
}

#[test]
fn raid_preexisting_ap_recovery_only_allows_two_verified_battle_closes() {
    let close = Point::new(0.499, 0.8555);
    let configured = RaidApPolicy::for_battle(true, false);
    let manual = "出现 AP 恢复弹窗且未能自动关闭，请手动关闭后重试";
    for taps in 0..2 {
        assert_eq!(configured.close_point(Some(close), taps), Ok(close));
        assert_eq!(configured.close_point(None, taps).unwrap_err(), manual);
    }
    assert_eq!(configured.close_point(Some(close), 2).unwrap_err(), manual);

    let pause = "出现 AP 恢复弹窗，已暂停柱子战定位";
    for point in [Some(close), None] {
        assert_eq!(
            RaidApPolicy::for_battle(false, false).close_point(point, 0).unwrap_err(),
            "当前游戏停在「行动力回复」弹窗，且当前队伍未勾选任何回复道具；请在「运行设置 → 行动力恢复」下方勾选苹果，或关闭弹窗后重试"
        );
        for policy in [
            RaidApPolicy::Pause,
            RaidApPolicy::for_battle(false, true),
            RaidApPolicy::for_battle(true, true),
        ] {
            assert_eq!(policy.close_point(point, 0).unwrap_err(), pause);
        }
        // Travel must reject the popup before any underlying row can reach preflight.
        let reading = ActivityReading::ApRecovery(point);
        assert_eq!(reading.into_page().err().as_deref(), Some(pause));
    }
}

#[test]
fn sent_screen_classifies_support_ap_recovery_and_wait_for_every_receipt() {
    use SentScreenOutcome::*;

    for (sent, pods, clear_receipt) in [
        (Sent::Row, 0, true),
        (Sent::Row, 1, false),
        (Sent::Confirmation, 0, false),
        (Sent::Confirmation, 1, false),
    ] {
        for allow_handoff in [false, true] {
            let classify = |screen| classify_sent_screen(screen, allow_handoff, sent, pods);
            assert_eq!(classify(Screen::SupportSelect), ArrivedSupport);
            assert_eq!(
                classify(Screen::APRecovery),
                if allow_handoff {
                    HandoffApRecovery
                } else {
                    FailInsufficientAp { clear_receipt }
                },
                "sent={sent:?} pods={pods} allow_handoff={allow_handoff}"
            );
            assert_eq!(classify(Screen::Unknown), Wait);
            assert_eq!(classify(Screen::TeamConfirm), Wait);
        }
    }
}

#[test]
fn sent_ap_recovery_only_releases_safe_receipts_and_binds_a_handoff_before_clearing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("activity-entry.json");
    let pending = || read_json_or_default::<Option<Receipt>>(&path, "test").unwrap();
    for (sent, pods, handoff, keep) in [
        (Sent::Row, 0, false, false),
        (Sent::Row, 1, false, true),
        (Sent::Confirmation, 0, false, true),
        (Sent::Confirmation, 1, false, true),
        (Sent::Row, 0, true, false),
        (Sent::Confirmation, 1, true, false),
    ] {
        let mut q = quest(if sent == Sent::Row { "raid" } else { "grand" });
        q.storm_pods = pods;
        let receipt = Receipt {
            quest_id: q.quest_id,
            serial: "device".into(),
            sent,
            ap: Some(q.ap),
            storm_pods: Some(pods),
        };
        write_json_atomic(&path, &Some(receipt), "test").unwrap();
        let outcome = classify_sent_screen(Screen::APRecovery, handoff, sent, pods);
        let mut remembered = false;
        let result = resolve_sent_screen(outcome, &q, &path, |target, refill| {
            assert!(refill, "only this arrival carries the open dialog");
            assert_eq!(pending().unwrap().quest_id, target.quest_id);
            remembered = true;
            Ok(())
        });
        assert_eq!(remembered, handoff);
        assert_eq!(pending().is_some(), keep);
        if handoff {
            let arrived = result.unwrap().unwrap();
            assert!(!arrived.confirmation_required);
            assert_eq!((arrived.quest_id, arrived.storm_pods), (q.quest_id, pods));
            assert_eq!(
                arrived.message,
                format!(
                    "已点选「{}」，检测到 AP 回复弹窗，交由战斗流程按设置处理",
                    q.title
                )
            );
        } else {
            assert_eq!(
                result.unwrap_err(),
                "当前行动力不足（游戏已弹出「行动力回复」窗口），尚未进入助战页；请先补充体力后重试"
            );
        }
    }
}

#[test]
fn sent_receipt_survives_unknown_and_route_save_failure_until_support_is_bound() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("activity-entry.json");
    let q = quest("grand");
    let receipt = Receipt {
        quest_id: q.quest_id,
        serial: "device".into(),
        sent: Sent::Confirmation,
        ap: Some(q.ap),
        storm_pods: Some(q.storm_pods),
    };
    write_json_atomic(&path, &Some(receipt), "test").unwrap();
    let pending = || read_json_or_default::<Option<Receipt>>(&path, "test").unwrap();
    let outcome = |screen| classify_sent_screen(screen, true, Sent::Confirmation, q.storm_pods);

    let waiting = resolve_sent_screen(outcome(Screen::Unknown), &q, &path, |_, _| {
        panic!("unknown screen cannot bind a route")
    });
    assert!(waiting.unwrap().is_none());
    assert!(pending().is_some());
    let failed = resolve_sent_screen(outcome(Screen::APRecovery), &q, &path, |_, _| {
        Err("路线保存失败".into())
    });
    assert_eq!(failed.unwrap_err(), "路线保存失败");
    assert!(pending().is_some());

    let arrival = resolve_sent_screen(outcome(Screen::SupportSelect), &q, &path, |target, refill| {
        assert!(!refill);
        assert_eq!(pending().unwrap().quest_id, target.quest_id);
        Ok(())
    })
    .unwrap()
    .unwrap();
    assert!(!arrival.confirmation_required);
    assert_eq!(arrival.message, format!("已到达「{}」助战页", q.title));
    assert!(pending().is_none());
}

#[test]
fn recovery_clears_only_a_pending_ingress_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("activity-entry.json");
    clear_ingress_receipt(&path, None).unwrap();
    assert!(!path.exists());
    let receipt = Receipt {
        quest_id: 1,
        serial: "old".into(),
        sent: Sent::Confirmation,
        ap: Some(40),
        storm_pods: Some(1),
    };
    write_json_atomic(&path, &Some(receipt), "test").unwrap();
    let prior: Option<Receipt> = read_json_or_default(&path, "test").unwrap();
    assert!(prior.is_some());
    clear_ingress_receipt(&path, prior).unwrap();
    assert!(read_json_or_default::<Option<Receipt>>(&path, "test")
        .unwrap()
        .is_none());
}

#[test]
fn actual_caster_selector_ocr_alias_only_matches_the_selected_center_class() {
    let parsed: crate::screen::OcrRegionResult = serde_json::from_str(include_str!(
        "../fixtures/activity/grand-caster-selector.json"
    ))
    .unwrap();
    let mut v = view("selector");
    v.rows = parsed.fragments;
    let mut q = quest("grand");
    q.war = "冠位戴冠战\n魔术师".into();
    let mut route = RouteState::default();
    let Action::Tap(p) = route.next(&v, &q, false).unwrap() else {
        panic!("must select verified class challenge")
    };
    assert!(p.x > 0.65 && p.y > 0.7);
    assert!(!selected_grand_class(&v.rows, "弓兵"));
    for row in &mut v.rows {
        if row.text == "魔木师" {
            row.region.y = 0.2;
        }
    }
    assert!(!selected_grand_class(&v.rows, "魔术师"));
}
#[test]
fn submitted_receipt_is_observed_not_requoted_for_another_initial_entry() {
    let mut route = RouteState {
        sent: Some(Sent::Confirmation),
        ..Default::default()
    };
    assert!(matches!(
        route.next(&view("cost"), &quest("grand"), false).unwrap(),
        Action::Wait
    ));
    assert!(matches!(
        route
            .next(&view("support"), &quest("grand"), false)
            .unwrap(),
        Action::Arrived
    ));
    assert!(RouteState::default()
        .next(&view("support"), &quest("grand"), false)
        .is_err());
}
#[test]
fn ingress_receipt_preserves_discounted_costs_and_reads_legacy_receipts() {
    let value = serde_json::json!({"questId": 700, "serial":"sim", "sent":"Confirmation"});
    let old: Receipt = serde_json::from_value(value.clone()).unwrap();
    assert!(old.ap.is_none() && old.storm_pods.is_none());
    let mut discounted = value;
    discounted["ap"] = serde_json::json!(20);
    discounted["stormPods"] = serde_json::json!(0);
    let actual: Receipt = serde_json::from_value(discounted).unwrap();
    let reopened: Receipt = serde_json::from_str(&serde_json::to_string(&actual).unwrap()).unwrap();
    assert_eq!((reopened.ap, reopened.storm_pods), (Some(20), Some(0)));
}
fn quest(kind: &str) -> ActivityQuest {
    ActivityQuest {
        quest_id: 94150841,
        title: "冠位钻研战〔弓兵〕 Ⅰ".into(),
        war: "冠位戴冠战\n弓兵".into(),
        spot: String::new(),
        recommend_lv: None,
        kind: kind.into(),
        ap: 40,
        storm_pods: 1,
    }
}
fn view(name: &str) -> View {
    let text = match name {
        "terminal" => include_str!("../fixtures/activity/grand-terminal.json"),
        "selector" => include_str!("../fixtures/activity/grand-selector.json"),
        "list" => include_str!("../fixtures/activity/grand-archer-list.json"),
        "wide-list" => include_str!("../fixtures/activity/grand-list-wide-box.json"),
        "cost" => include_str!("../fixtures/activity/grand-cost-dialog.json"),
        _ => "{\"fragments\":[]}",
    };
    let data: crate::screen::OcrRegionResult = serde_json::from_str(text).unwrap();
    View {
        rows: data.fragments,
        support: name == "support",
        terminal: name == "terminal",
        grand: matches!(name, "selector" | "list" | "wide-list" | "cost"),
        back: Some(Point::new(0.05, 0.05)),
        leave: None,
        up: Some(Point::new(0.18, 0.27)),
        down: Some(Point::new(0.18, 0.71)),
    }
}
fn replace_value(v: &mut View, label: &str, text: &str) {
    let row = v
        .rows
        .iter()
        .find(|r| canonical(&r.text) == canonical(label))
        .unwrap()
        .region;
    v.rows
        .iter_mut()
        .filter(|r| r.region.x > row.x + row.w && (r.region.y - row.y).abs() < 0.025)
        .find(|r| r.text.parse::<u32>().is_ok())
        .unwrap()
        .text = text.into();
}
#[test]
fn real_grand_screens_reach_preview_across_loading_without_resource_action() {
    let mut state = RouteState::default();
    let q = quest("grand");
    for name in ["terminal", "selector", "list"] {
        assert!(
            matches!(state.next(&view(name), &q, false).unwrap(), Action::Tap(_)),
            "{name}"
        );
        assert!(matches!(
            state.next(&view("loading"), &q, false).unwrap(),
            Action::Wait
        ));
    }
    let Action::Quote(p) = state.next(&view("cost"), &q, false).unwrap() else {
        panic!()
    };
    assert_eq!((p.quest_id, p.ap, p.storm_pods), (94150841, 40, 1));
    assert!(p.confirmation_required);
    assert!(state.sent.is_none());
}
#[test]
fn real_wide_ocr_box_enters_tier_one_without_scrolling_the_whole_list() {
    assert!(matches!(
        RouteState::default()
            .next(&view("wide-list"), &quest("grand"), false)
            .unwrap(),
        Action::Tap(_)
    ));
}
#[test]
fn caster_difficulty_list_without_carousel_heading_can_seek_other_tiers() {
    let mut v = view("loading");
    let data: crate::screen::OcrRegionResult = serde_json::from_str(include_str!(
        "../../../../../sidecar/cv-code/tests/test_data/cn_activity/grand-caster-vii-list.json"
    ))
    .unwrap();
    v.rows = data.fragments;
    let q = ActivityQuest {
        title: "冠位钻研战〔魔术师〕 VII".into(),
        war: "冠位戴冠战\n魔术师".into(),
        ..quest("grand")
    };
    assert!(!v.grand);
    assert!(matches!(
        RouteState::default().next(&v, &q, false).unwrap(),
        Action::Scroll(_)
    ));
}
#[test]
fn actual_caster_vii_frozen_replay_selects_vii_but_not_vi() {
    // Real 1920x1080 ADB frame, replayed at all three resolutions through
    // the installed Frozen runtime's production ocr_activity request.
    // Only generic quest labels are retained in this fixture.
    let frames: serde_json::Value = serde_json::from_str(include_str!(
        "../fixtures/activity/grand-caster-vii-list.json"
    ))
    .unwrap();
    for width in ["1280", "1920", "2560"] {
        let data: crate::screen::OcrRegionResult =
            serde_json::from_value(frames[width].clone()).unwrap();
        let mut v = view("loading");
        v.rows = data.fragments;
        assert!(!v.grand && grand_difficulty_list(&v.rows));
        let q = ActivityQuest {
            title: "冠位钻研战〔魔术师〕 VII".into(),
            war: "冠位戴冠战\n魔术师".into(),
            ..quest("grand")
        };
        let mut state = RouteState::default();
        let action = state.next(&v, &q, false).unwrap();
        let Action::Tap(point) = action else {
            panic!("{width}: wrong route action")
        };
        assert!((0.67..0.72).contains(&point.x) && (0.24..0.29).contains(&point.y));
        println!(
            "actual-list {width}: VII -> open row ({:.6}, {:.6}), no resource confirmation",
            point.x, point.y
        );
        let mut game = Sim {
            ap: 120,
            pods: 0,
            submissions: 0,
        };
        game.dispatch(&mut state, action, &q);
        assert_eq!((game.ap, game.pods, game.submissions), (120, 0, 0));
        // Stable page after the tap must not be tapped a second time.
        assert!(matches!(state.next(&v, &q, false).unwrap(), Action::Wait));
        let vi = ActivityQuest {
            title: "冠位钻研战〔魔术师〕 VI".into(),
            ..q
        };
        assert!(matches!(
            RouteState::default().next(&v, &vi, false).unwrap(),
            Action::Scroll(_)
        ));
        println!("actual-list {width}: VI -> search list; VII is not selected");
    }
}
#[test]
fn grand_list_identity_requires_a_confident_label_in_the_list_region() {
    let mut v = view("loading");
    let data: crate::screen::OcrRegionResult = serde_json::from_str(include_str!(
        "../../../../../sidecar/cv-code/tests/test_data/cn_activity/grand-caster-vii-list.json"
    ))
    .unwrap();
    v.rows = data.fragments;
    for row in &mut v.rows {
        row.ocr_confidence = 0.84;
    }
    assert!(!grand_difficulty_list(&v.rows));
    for row in &mut v.rows {
        row.ocr_confidence = 0.99;
        row.region.y = 0.1;
    }
    assert!(!grand_difficulty_list(&v.rows));
    for row in &mut v.rows {
        row.region.y = 0.3;
        row.text = "魔术师".into();
    }
    assert!(!grand_difficulty_list(&v.rows));
}
#[test]
fn actual_half_ap_quote_is_accepted_but_changed_cost_is_not_submitted() {
    let mut v = view("cost");
    replace_value(&mut v, "AP消耗", "20");
    let q = quest("grand");
    assert_eq!(cost(&v.rows, &q, false).unwrap().unwrap().ap, 20);
    assert!(cost(&v.rows, &q, true).is_err());
    let q = ActivityQuest { ap: 20, ..q };
    assert!(cost(&v.rows, &q, true).unwrap().is_some());
    replace_value(&mut v, "风暴罐消耗", "2");
    assert!(cost(&v.rows, &q, true).is_err());
}
#[test]
fn wrong_tier_insufficient_items_and_ambiguous_title_never_submit() {
    let q = quest("grand");
    let mut v = view("cost");
    let mut other = q.clone();
    other.title = "冠位钻研战〔弓兵〕 Ⅱ".into();
    assert!(cost(&v.rows, &other, true).is_err());
    replace_value(&mut v, "风暴罐持有", "0");
    assert!(cost(&v.rows, &q, false).unwrap().is_some());
    assert!(cost(&v.rows, &q, true).is_err());
    let mut v = view("list");
    let row = v
        .rows
        .iter()
        .find(|r| canonical(&r.text) == canonical(&q.title))
        .unwrap()
        .clone();
    v.rows.push(row);
    assert!(!matches!(
        RouteState::default().next(&v, &q, true).unwrap(),
        Action::Tap(_) | Action::EnterRow(_)
    ));
}
#[test]
fn missing_storm_cost_is_not_quoted_as_free() {
    let mut v = view("cost");
    v.rows.retain(|r| canonical(&r.text) != "风暴罐消耗");
    assert!(cost(&v.rows, &quest("grand"), false).is_err());
    assert!(cost(&v.rows, &quest("grand"), true).is_err());
}
#[test]
fn actual_merged_zero_and_owned_digit_is_not_a_single_row_quantity() {
    let frames: serde_json::Value = serde_json::from_str(include_str!(
        "../fixtures/activity/grand-caster-zero-cost-dialog.json"
    ))
    .unwrap();
    for width in ["1280", "1920", "2560"] {
        let data: crate::screen::OcrRegionResult =
            serde_json::from_value(frames["before"][width].clone()).unwrap();
        // Actual broad OCR joined the vertically adjacent cost 0 and stock
        // 9 as "09". At 1280px its confidence is high enough to parse as 9.
        assert_eq!(quantity(&data.fragments, "风暴罐消耗"), None, "{width}");
        assert_eq!(quantity(&data.fragments, "风暴罐持有"), None, "{width}");
    }
}
fn actual_zero_cost_view(width: &str) -> View {
    let frames: serde_json::Value = serde_json::from_str(include_str!(
        "../fixtures/activity/grand-caster-zero-cost-dialog.json"
    ))
    .unwrap();
    let data: crate::screen::OcrRegionResult =
        serde_json::from_value(frames["after"][width].clone()).unwrap();
    let mut v = view("loading");
    v.rows = data.fragments;
    v
}
#[test]
fn actual_zero_cost_dialog_quotes_and_enters_without_spending_pods() {
    let q = ActivityQuest {
        title: "冠位钻研战〔魔术师〕 VII".into(),
        war: "冠位戴冠战\n魔术师".into(),
        ..quest("grand")
    };
    for width in ["1280", "1920", "2560"] {
        let v = actual_zero_cost_view(width);
        assert_eq!(quantity(&v.rows, "AP消耗"), Some(40), "{width}");
        assert_eq!(quantity(&v.rows, "风暴罐消耗"), Some(0), "{width}");
        assert_eq!(quantity(&v.rows, "风暴罐持有"), Some(9), "{width}");
        let mut state = RouteState::default();
        let Action::Quote(quoted) = state.next(&v, &q, false).unwrap() else {
            panic!("{width}: expected actual cost preview")
        };
        assert_eq!((quoted.ap, quoted.storm_pods), (40, 0));
        let actual = ActivityQuest {
            ap: quoted.ap,
            storm_pods: quoted.storm_pods,
            ..q.clone()
        };
        let mut game = Sim {
            ap: 120,
            pods: 9,
            submissions: 0,
        };
        let action = state.next(&v, &actual, true).unwrap();
        assert!(matches!(action, Action::Confirm(..)));
        game.dispatch(&mut state, action, &actual);
        // A stable confirmation frame after a submission is observed only.
        let action = state.next(&v, &actual, true).unwrap();
        assert!(matches!(action, Action::Wait));
        game.dispatch(&mut state, action, &actual);
        assert!(matches!(
            state.next(&view("support"), &actual, true).unwrap(),
            Action::Arrived
        ));
        assert_eq!((game.ap, game.pods, game.submissions), (80, 9, 1));
        println!(
            "actual fee {width}: AP 40, pods 0, owned 9; simulated entry once, pods unchanged"
        );
    }
}
#[test]
fn actual_normal_one_pod_dialog_remains_a_paid_entry() {
    let frames: serde_json::Value = serde_json::from_str(include_str!(
        "../fixtures/activity/grand-caster-zero-cost-dialog.json"
    ))
    .unwrap();
    for width in ["1280", "1920", "2560"] {
        let data: crate::screen::OcrRegionResult =
            serde_json::from_value(frames["normalCost"][width].clone()).unwrap();
        let quoted = cost(&data.fragments, &quest("grand"), true)
            .unwrap()
            .unwrap();
        assert_eq!((quoted.ap, quoted.storm_pods), (40, 1), "{width}");
        assert_eq!(quantity(&data.fragments, "风暴罐持有"), Some(9));
    }
}
#[test]
fn promotion_ending_after_zero_quote_requires_a_new_fee_confirmation() {
    let mut v = actual_zero_cost_view("1920");
    let quoted = ActivityQuest {
        title: "冠位钻研战〔魔术师〕 VII".into(),
        storm_pods: 0,
        ..quest("grand")
    };
    assert!(cost(&v.rows, &quoted, true).unwrap().is_some());
    // Synthetic change to the real zero-fee OCR models a promotion ending.
    replace_value(&mut v, "风暴罐消耗", "1");
    assert!(RouteState::default().next(&v, &quoted, true).is_err());
    let Action::Quote(updated) = RouteState::default().next(&v, &quoted, false).unwrap() else {
        panic!("changed cost should remain available for review")
    };
    assert_eq!(updated.storm_pods, 1);
    let accepted = ActivityQuest {
        storm_pods: 1,
        ..quoted
    };
    assert!(matches!(
        RouteState::default().next(&v, &accepted, true).unwrap(),
        Action::Confirm(..)
    ));
}
#[test]
fn unclear_or_conflicting_storm_cost_never_becomes_zero() {
    for failure in ["missing", "letter", "confidence", "conflict", "label"] {
        let mut v = view("cost");
        replace_value(&mut v, "风暴罐消耗", "0");
        let index = v.rows.iter().position(|r| r.text == "0").unwrap();
        match failure {
            "missing" => {
                v.rows.remove(index);
            }
            "letter" => v.rows[index].text = "O".into(),
            "confidence" => v.rows[index].ocr_confidence = 0.87,
            "conflict" => {
                let mut different = v.rows[index].clone();
                different.text = "1".into();
                v.rows.push(different);
            }
            "label" => {
                let label = v
                    .rows
                    .iter()
                    .find(|r| canonical(&r.text) == "风暴罐消耗")
                    .unwrap()
                    .clone();
                v.rows.push(label);
            }
            _ => unreachable!(),
        }
        assert_eq!(quantity(&v.rows, "风暴罐消耗"), None, "{failure}");
        assert!(cost(&v.rows, &quest("grand"), false).is_err(), "{failure}");
    }
}
#[test]
fn unresolved_animation_is_bounded_and_never_clicked() {
    let mut state = RouteState::default();
    for _ in 0..10 {
        assert!(matches!(
            state
                .next(&view("loading"), &quest("grand"), false)
                .unwrap(),
            Action::Wait
        ));
    }
    assert!(state
        .next(&view("loading"), &quest("grand"), false)
        .is_err());
}
struct Sim {
    ap: u32,
    pods: u32,
    submissions: u32,
}
impl Sim {
    fn dispatch(&mut self, state: &mut RouteState, action: Action, q: &ActivityQuest) {
        match action {
            Action::Confirm(_, pods) => {
                self.ap -= q.ap;
                self.pods -= pods;
                self.submissions += 1;
                state.sent = Some(Sent::Confirmation);
            }
            Action::EnterRow(_) => {
                self.ap -= q.ap;
                self.pods -= q.storm_pods;
                self.submissions += 1;
                state.sent = Some(Sent::Row);
            }
            _ => {}
        }
    }
}
pub(crate) fn replay_return(q: &ActivityQuest, resources: &mut (u32, u32)) -> Result<(), String> {
    let mut game = Sim {
        ap: resources.0,
        pods: resources.1,
        submissions: 0,
    };
    let mut state = RouteState::default();
    let initial = if q.kind == "grand" { "cost" } else { "list" };
    let action = state.next(&view(initial), q, true)?;
    game.dispatch(&mut state, action, q);
    let action = state.next(&view(initial), q, true)?;
    if !matches!(action, Action::Wait) {
        return Err("重复资源提交".into());
    }
    if !matches!(state.next(&view("support"), q, true)?, Action::Arrived) {
        return Err("未返回助战".into());
    }
    *resources = (game.ap, game.pods);
    Ok(())
}
#[test]
fn simulated_grand_return_debits_once_and_retry_only_observes_support() {
    let q = quest("grand");
    let mut state = RouteState::default();
    let mut game = Sim {
        ap: 130,
        pods: 9,
        submissions: 0,
    };
    let action = state.next(&view("cost"), &q, true).unwrap();
    game.dispatch(&mut state, action, &q);
    let saved = serde_json::to_string(&Receipt {
        ap: Some(40),
        storm_pods: Some(1),
        quest_id: q.quest_id,
        serial: "fake".into(),
        sent: state.sent.unwrap(),
    })
    .unwrap();
    let restored: Receipt = serde_json::from_str(&saved).unwrap();
    state = RouteState {
        sent: Some(restored.sent),
        ..Default::default()
    };
    for name in ["cost", "loading", "cost"] {
        let action = state.next(&view(name), &q, true).unwrap();
        assert!(matches!(action, Action::Wait));
        game.dispatch(&mut state, action, &q);
    }
    assert!(matches!(
        state.next(&view("support"), &q, true).unwrap(),
        Action::Arrived
    ));
    assert_eq!((game.ap, game.pods, game.submissions), (90, 8, 1));
}
#[test]
fn simulated_raid_list_quote_to_cost_to_same_support_does_not_repeat_row() {
    let mut q = quest("raid");
    q.storm_pods = 0;
    let v = view("list");
    let mut state = RouteState::default();
    let Action::Quote(p) = state.next(&v, &q, false).unwrap() else {
        panic!()
    };
    assert_eq!(p.ap, 40);
    let mut game = Sim {
        ap: 100,
        pods: 9,
        submissions: 0,
    };
    let action = state.next(&v, &q, true).unwrap();
    game.dispatch(&mut state, action, &q);
    assert!(matches!(state.next(&v, &q, true).unwrap(), Action::Wait));
    assert!(matches!(
        state.next(&view("support"), &q, true).unwrap(),
        Action::Arrived
    ));
    assert_eq!((game.ap, game.submissions), (60, 1));
    let mut q2 = q.clone();
    q2.ap = 20;
    assert!(RouteState::default().next(&v, &q2, true).is_err());
}
#[test]
fn unbound_support_cannot_silently_claim_a_different_quest() {
    assert!(RouteState::default()
        .next(&view("support"), &quest("grand"), true)
        .is_err());
}
#[test]
fn event_reward_terminal_without_terminal_title_still_routes_to_grand_duel() {
    let notice = OcrFragment {
        text: "通知".into(),
        region: area(0.062, 0.032, 0.045, 0.05),
        ocr_confidence: 0.999,
    };
    let back = OcrFragment {
        text: "返回".into(),
        region: area(0.04, 0.03, 0.06, 0.05),
        ocr_confidence: 0.99,
    };
    // Event reward button hides top-right "终端" title, but "菜单" + "通知" uniquely identifies Terminal.
    assert!(is_cn_terminal(false, true, std::slice::from_ref(&notice)));
    assert!(!is_cn_terminal(false, true, &[back]));
    assert!(!is_cn_terminal(false, false, std::slice::from_ref(&notice)));
    assert!(is_cn_terminal(true, false, &[]));

    // Real event-active CN terminal layout (活动报酬 at top-right, 冠位戴冠战 Caster banner on right list).
    let rows = vec![
        OcrFragment {
            text: "活动报酬".into(),
            region: area(0.876, 0.016, 0.096, 0.065),
            ocr_confidence: 0.999,
        },
        OcrFragment {
            text: "冠位戴冠战".into(),
            region: area(0.605, 0.223, 0.321, 0.163),
            ocr_confidence: 0.911,
        },
        OcrFragment {
            text: "Caster".into(),
            region: area(0.852, 0.324, 0.056, 0.041),
            ocr_confidence: 0.999,
        },
        OcrFragment {
            text: "冠位戴冠战开幕纪念".into(),
            region: area(0.378, 0.769, 0.088, 0.033),
            ocr_confidence: 0.999,
        },
    ];
    let v = View {
        rows,
        support: false,
        terminal: is_cn_terminal(false, true, &[notice]),
        grand: false,
        back: None,
        leave: None,
        up: None,
        down: None,
    };
    let caster_vii = ActivityQuest {
        quest_id: 94150871,
        title: "冠位钻研战〔魔术师〕 VII".into(),
        war: "冠位戴冠战\n魔术师".into(),
        ..quest("grand")
    };
    let Action::Tap(p) = RouteState::default().next(&v, &caster_vii, true).unwrap() else {
        panic!("expected tap on Grand Duel banner from event-active Terminal");
    };
    assert!((0.70..0.82).contains(&p.x) && (0.25..0.36).contains(&p.y));
}

#[test]
fn needs_top_ocr_only_runs_when_terminal_enhancement_or_back_is_needed() {
    let q = quest("grand");
    // Event-active terminal (menu present without terminalTitle) needs top OCR for "通知".
    assert!(needs_top_ocr(false, true, false, false, &[], Some(&q.title)));
    // Normal terminal with terminalTitle skips top OCR.
    assert!(!needs_top_ocr(true, true, false, false, &[], Some(&q.title)));
    // Enhancement / bond screens always need top OCR to find leave button.
    assert!(needs_top_ocr(false, false, true, false, &[], Some(&q.title)));
    assert!(needs_top_ocr(false, false, false, true, &[], Some(&q.title)));
    // Loading frame (no menu/grand/enhancement) skips top OCR.
    assert!(!needs_top_ocr(false, false, false, false, &[], Some(&q.title)));
    // Grand selector ("挑战") and Cost dialog ("任务开始") skip top OCR.
    assert!(!needs_top_ocr(
        false,
        false,
        false,
        false,
        &view("selector").rows,
        Some(&q.title),
    ));
    assert!(!needs_top_ocr(
        false,
        false,
        false,
        false,
        &view("cost").rows,
        Some(&q.title),
    ));
    // Difficulty list with target title already present skips top OCR.
    assert!(!needs_top_ocr(
        false,
        false,
        false,
        false,
        &view("list").rows,
        Some(&q.title),
    ));
    // Difficulty list missing target title (e.g. wrong class) keeps top OCR for "返回".
    assert!(needs_top_ocr(
        false,
        false,
        false,
        false,
        &view("list").rows,
        Some("冠位钻研战〔魔术师〕 VII"),
    ));
}

#[test]
fn cost_records_confirm_point_and_fast_confirm_guard_enforces_exact_fresh_match() {
    let q = quest("grand");
    let preview = cost(&view("cost").rows, &q, false).unwrap().unwrap();
    let confirm_point = preview
        .confirm_point
        .expect("cost dialog preview must retain 任务开始 tap point");
    assert!((0.5..0.8).contains(&confirm_point.x) && (0.65..0.85).contains(&confirm_point.y));

    let now = Instant::now();
    let verified = VerifiedConfirm {
        quest_id: q.quest_id,
        ap: q.ap,
        storm_pods: q.storm_pods,
        verified_at: now,
    };
    assert!(can_fast_confirm(verified, &q, true, false, now));
    assert!(!can_fast_confirm(verified, &q, false, false, now));
    assert!(!can_fast_confirm(verified, &q, true, true, now));
    assert!(!can_fast_confirm(
        verified,
        &q,
        true,
        false,
        now + Duration::from_secs(9),
    ));
    let mut wrong_ap = q.clone();
    wrong_ap.ap = 20;
    assert!(!can_fast_confirm(verified, &wrong_ap, true, false, now));
    let mut wrong_pods = q.clone();
    wrong_pods.storm_pods = 0;
    assert!(!can_fast_confirm(verified, &wrong_pods, true, false, now));
    let mut wrong_id = q;
    wrong_id.quest_id += 1;
    assert!(!can_fast_confirm(verified, &wrong_id, true, false, now));
}

#[test]
fn screen_transition_resets_upward_scroll_state_so_grand_list_scrolls_down_from_top() {
    let caster_vii = ActivityQuest {
        quest_id: 94151207,
        title: "冠位钻研战〔魔术师〕 Ⅶ".into(),
        war: "冠位戴冠战\n魔术师".into(),
        ..quest("grand")
    };
    let mut state = RouteState::default();
    // Simulate Terminal scrolling down, flipping upward=true, then finding 冠位戴冠战 banner.
    let terminal_other = View {
        rows: vec![OcrFragment {
            text: "奏章Ⅳ".into(),
            region: area(0.60, 0.30, 0.25, 0.08),
            ocr_confidence: 0.99,
        }],
        support: false,
        terminal: true,
        grand: false,
        back: None,
        leave: None,
        up: None,
        down: None,
    };
    assert!(matches!(
        state.next(&terminal_other, &caster_vii, true).unwrap(),
        Action::Scroll(false)
    ));
    // Seeing the same Terminal frame again flips upward=true.
    assert!(matches!(
        state.next(&terminal_other, &caster_vii, true).unwrap(),
        Action::Scroll(true)
    ));
    assert!(state.upward);

    // Right after scrolling Terminal, first frame waits for vertical settle;
    // second stationary frame taps 冠位戴冠战 and MUST reset scroll direction & seen set.
    assert!(matches!(
        state.next(&view("terminal"), &caster_vii, true).unwrap(),
        Action::Wait
    ));
    let Action::Tap(_) = state.next(&view("terminal"), &caster_vii, true).unwrap() else {
        panic!("expected tap on 冠位戴冠战 after stationary settle");
    };
    assert!(!state.upward && state.scrolls == 0 && state.seen.is_empty());

    // Simulate carousel flipping upward=true before matching 魔术师 and tapping 挑战.
    state.upward = true;
    state.seen.push("stale-carousel-frame".into());
    let parsed: crate::screen::OcrRegionResult = serde_json::from_str(include_str!(
        "../fixtures/activity/grand-caster-selector.json"
    ))
    .unwrap();
    let mut selector = view("selector");
    selector.rows = parsed.fragments;
    let Action::Tap(_) = state.next(&selector, &caster_vii, true).unwrap() else {
        panic!("expected tap on 挑战");
    };
    assert!(!state.upward && state.scrolls == 0 && state.seen.is_empty());

    // Landing on the top of the Grand Caster list (I/II/III) MUST scroll DOWN (false), never UP.
    let caster_top = View {
        rows: vec![
            OcrFragment {
                text: "冠位钻研战〔魔术师] Ⅰ".into(),
                region: area(0.607, 0.191, 0.165, 0.032),
                ocr_confidence: 0.92,
            },
            OcrFragment {
                text: "冠位钻研战〔魔术师]".into(),
                region: area(0.607, 0.451, 0.151, 0.032),
                ocr_confidence: 0.95,
            },
        ],
        support: false,
        terminal: false,
        grand: false,
        back: Some(Point::new(0.05, 0.05)),
        leave: None,
        up: None,
        down: None,
    };
    assert!(matches!(
        state.next(&caster_top, &caster_vii, true).unwrap(),
        Action::Scroll(false)
    ));
}

#[test]
fn bottom_grand_recognition_row_and_cjk_brackets_stay_in_target_class_list() {
    let caster_vii = ActivityQuest {
        quest_id: 94151207,
        title: "冠位钻研战〔魔术师〕 Ⅶ".into(),
        war: "冠位戴冠战\n魔术师".into(),
        ..quest("grand")
    };
    // Exact bottom frame observed on live device: only 冠位认定战[魔术师] at y=0.164 is visible.
    let bottom = View {
        rows: vec![OcrFragment {
            text: "冠位认定战[魔术师]".into(),
            region: area(0.607, 0.164, 0.146, 0.032),
            ocr_confidence: 0.97,
        }],
        support: false,
        terminal: false,
        grand: false,
        back: Some(Point::new(0.05, 0.05)),
        leave: None,
        up: None,
        down: None,
    };
    assert!(grand_difficulty_list(&bottom.rows));
    let mut state = RouteState::default();
    // Must scroll rather than tapping `返回` (back).
    assert!(matches!(
        state.next(&bottom, &caster_vii, true).unwrap(),
        Action::Scroll(false)
    ));

    // CJK lenticular bracket `【` from RapidOCR must also be recognized as grand list.
    let lenticular = vec![OcrFragment {
        text: "冠位钻研战【魔术师]IV".into(),
        region: area(0.607, 0.413, 0.168, 0.033),
        ocr_confidence: 0.89,
    }];
    assert!(grand_difficulty_list(&lenticular));
}

#[test]
fn target_row_after_scroll_requires_two_stationary_frames_before_tapping() {
    let caster_vii = ActivityQuest {
        quest_id: 94151207,
        title: "冠位钻研战〔魔术师〕 Ⅶ".into(),
        war: "冠位戴冠战\n魔术师".into(),
        ..quest("grand")
    };
    let make_list = |rows: Vec<OcrFragment>| View {
        rows,
        support: false,
        terminal: false,
        grand: false,
        back: Some(Point::new(0.05, 0.05)),
        leave: None,
        up: None,
        down: None,
    };
    let mut state = RouteState::default();
    let top = make_list(vec![OcrFragment {
        text: "冠位钻研战[魔术师] Ⅰ".into(),
        region: area(0.607, 0.19, 0.165, 0.032),
        ocr_confidence: 0.95,
    }]);
    assert!(matches!(
        state.next(&top, &caster_vii, true).unwrap(),
        Action::Scroll(false)
    ));

    // Frame 1 right after scroll: Ⅶ appears at y=0.63 while list may still be gliding -> Wait.
    let moving_1 = make_list(vec![OcrFragment {
        text: "冠位钻研战[魔术师] Ⅶ".into(),
        region: area(0.607, 0.63, 0.165, 0.032),
        ocr_confidence: 0.96,
    }]);
    assert!(matches!(
        state.next(&moving_1, &caster_vii, true).unwrap(),
        Action::Wait
    ));

    // Frame 2: Ⅶ drifted upward to y=0.52 (inertia!) -> MUST still Wait, never tap old y=0.63!
    let moving_2 = make_list(vec![OcrFragment {
        text: "冠位钻研战[魔术师] Ⅶ".into(),
        region: area(0.607, 0.52, 0.165, 0.032),
        ocr_confidence: 0.96,
    }]);
    assert!(matches!(
        state.next(&moving_2, &caster_vii, true).unwrap(),
        Action::Wait
    ));

    // Frame 3: Ⅶ stayed stationary at y=0.522 (delta 0.002 <= 0.015) -> Tap settled coordinate!
    let settled = make_list(vec![OcrFragment {
        text: "冠位钻研战[魔术师] Ⅶ".into(),
        region: area(0.607, 0.522, 0.165, 0.032),
        ocr_confidence: 0.96,
    }]);
    let Action::Tap(p) = state.next(&settled, &caster_vii, true).unwrap() else {
        panic!("must tap once target row is stationary across two consecutive frames")
    };
    assert!((p.y - 0.538).abs() < 0.01);
}

#[test]
fn stranded_formation_restriction_and_team_confirm_yield_safe_exit_taps() {
    let restriction_rows = vec![
        OcrFragment {
            text: "队伍确认".into(),
            region: area(0.813, 0.0, 0.184, 0.095),
            ocr_confidence: 0.97,
        },
        OcrFragment {
            text: "编制限制".into(),
            region: area(0.438, 0.102, 0.124, 0.063),
            ocr_confidence: 0.999,
        },
        OcrFragment {
            text: "关闭".into(),
            region: area(0.466, 0.801, 0.068, 0.068),
            ocr_confidence: 0.999,
        },
    ];
    let top_back = vec![OcrFragment {
        text: "返回".into(),
        region: area(0.055, 0.021, 0.059, 0.070),
        ocr_confidence: 0.999,
    }];
    // First closes centered `关闭` on `编制限制` modal.
    let close_pt = prebattle_leave_point(&restriction_rows, &top_back, true).unwrap();
    assert!(close_pt.x > 0.40 && close_pt.y > 0.75);

    // Once modal is gone, taps top-left `返回` on `队伍确认`.
    let team_rows = vec![OcrFragment {
        text: "队伍确认".into(),
        region: area(0.813, 0.0, 0.184, 0.095),
        ocr_confidence: 0.97,
    }];
    let back_pt = prebattle_leave_point(&team_rows, &top_back, true).unwrap();
    assert!(back_pt.x < 0.14 && back_pt.y < 0.12);
}

#[test]
fn terminal_grand_entry_ignores_top_carousel_and_chaldea_gate_promo_badge() {
    let caster_vii = ActivityQuest {
        quest_id: 94151207,
        title: "冠位钻研战〔魔术师〕 Ⅶ".into(),
        war: "冠位戴冠战\n魔术师".into(),
        ..quest("grand")
    };
    let make_terminal = |rows: Vec<OcrFragment>| View {
        rows,
        support: false,
        terminal: true,
        grand: false,
        back: None,
        leave: None,
        up: None,
        down: None,
    };

    // 1. Live top-of-Terminal screenshot with BOTH top rotating news carousel
    //    (x=0.535, w=0.176, h=0.098) and genuine red 冠位戴冠战 entry banner
    //    (x=0.608, w=0.315, h=0.141) -> MUST immediately tap the red entry banner,
    //    never fail uniqueness or scroll past it.
    let top_with_carousel = make_terminal(vec![
        OcrFragment {
            text: "冠位戴冠战".into(),
            region: area(0.535, 0.153, 0.176, 0.098),
            ocr_confidence: 1.0,
        },
        OcrFragment {
            text: "冠位戴冠战".into(),
            region: area(0.608, 0.408, 0.315, 0.141),
            ocr_confidence: 0.978,
        },
    ]);
    let Action::Tap(p) = RouteState::default()
        .next(&top_with_carousel, &caster_vii, true)
        .unwrap()
    else {
        panic!("must tap genuine red 冠位戴冠战 banner even when top news carousel also shows it")
    };
    assert!((0.70..0.82).contains(&p.x) && (0.44..0.52).contains(&p.y));

    // 1b. Live returned-terminal capture where the top news carousel slide
    //     ("冠位戴冠战 开幕前夕纪念活动") has x=0.653 INSIDE [0.57, 0.72] and is
    //     excluded by its smaller box dimensions (w=0.147, h=0.085) so the red
    //     entry banner (x=0.610, y=0.419, w=0.227, h=0.123) is still uniquely tapped.
    let returned_terminal_carousel = make_terminal(vec![
        OcrFragment {
            text: "活动报酬".into(),
            region: area(0.877, 0.017, 0.097, 0.064),
            ocr_confidence: 1.0,
        },
        OcrFragment {
            text: "冠位戴冠战".into(),
            region: area(0.653, 0.131, 0.147, 0.085),
            ocr_confidence: 0.996,
        },
        OcrFragment {
            text: "开幕前夕纪念活动".into(),
            region: area(0.670, 0.257, 0.115, 0.037),
            ocr_confidence: 0.997,
        },
        OcrFragment {
            text: "冠位戴冠战".into(),
            region: area(0.610, 0.419, 0.227, 0.123),
            ocr_confidence: 0.999,
        },
    ]);
    let Action::Tap(p) = RouteState::default()
        .next(&returned_terminal_carousel, &caster_vii, true)
        .unwrap()
    else {
        panic!("must reject centered smaller carousel slide and tap genuine red entry banner")
    };
    assert!((0.70..0.76).contains(&p.x) && (0.46..0.50).contains(&p.y));

    // 2. Live scrolled-up Terminal frame showing ONLY 迦勒底之门 + its right-side
    //    promo badge `冠位戴冠战` at (x=0.806, y=0.249, w=0.123, h=0.072, ctr=(0.868, 0.285))
    //    -> MUST NOT tap the promo badge into 迦勒底之门; must keep scrolling.
    let chaldea_promo_only = make_terminal(vec![
        OcrFragment {
            text: "迦勒底之门".into(),
            region: area(0.559, 0.276, 0.177, 0.072),
            ocr_confidence: 1.0,
        },
        OcrFragment {
            text: "冠位戴冠战".into(),
            region: area(0.806, 0.249, 0.123, 0.072),
            ocr_confidence: 0.897,
        },
        OcrFragment {
            text: "开幕前夕紀念活动".into(),
            region: area(0.815, 0.350, 0.099, 0.035),
            ocr_confidence: 0.954,
        },
    ]);
    assert!(terminal_grand_entry(&chaldea_promo_only.rows).is_none());
    assert!(matches!(
        RouteState::default()
            .next(&chaldea_promo_only, &caster_vii, true)
            .unwrap(),
        Action::Scroll(false)
    ));

    // 3. When BOTH 迦勒底之门 promo badge AND the genuine red 冠位戴冠战 banner
    //    appear together (chapter-navigation/ocr.json), MUST select ONLY the red banner.
    let both = make_terminal(vec![
        OcrFragment {
            text: "迦勒底之门".into(),
            region: area(0.559, 0.276, 0.177, 0.072),
            ocr_confidence: 1.0,
        },
        OcrFragment {
            text: "冠位戴冠战".into(),
            region: area(0.806, 0.249, 0.123, 0.072),
            ocr_confidence: 0.897,
        },
        OcrFragment {
            text: "冠位戴冠战".into(),
            region: area(0.610, 0.475, 0.221, 0.124),
            ocr_confidence: 0.998,
        },
    ]);
    let Action::Tap(p) = RouteState::default()
        .next(&both, &caster_vii, true)
        .unwrap()
    else {
        panic!("must tap genuine red banner when Chaldea Gate promo badge is also visible")
    };
    assert!((0.70..0.76).contains(&p.x) && (0.51..0.57).contains(&p.y));
}

#[test]
fn chaldea_gate_subpage_exits_via_top_left_close_button() {
    let gate_rows = vec![
        OcrFragment {
            text: "迦勒底之门".into(),
            region: area(0.775, 0.0, 0.224, 0.090),
            ocr_confidence: 1.0,
        },
        OcrFragment {
            text: "魔术师测试关卡".into(),
            region: area(0.608, 0.704, 0.105, 0.031),
            ocr_confidence: 0.998,
        },
    ];
    let top_close = vec![OcrFragment {
        text: "关闭".into(),
        region: area(0.058, 0.026, 0.054, 0.065),
        ocr_confidence: 1.0,
    }];
    assert!(needs_top_ocr(
        false,
        false,
        false,
        false,
        &gate_rows,
        Some("冠位钻研战〔魔术师〕 Ⅶ"),
    ));
    let close_pt = chaldea_gate_leave_point(&gate_rows, &top_close).unwrap();
    assert!(close_pt.x < 0.14 && close_pt.y < 0.12);

    let v = View {
        rows: gate_rows,
        support: false,
        terminal: false,
        grand: false,
        back: Some(close_pt),
        leave: Some(close_pt),
        up: None,
        down: None,
    };
    let Action::Tap(p) = RouteState::default()
        .next(&v, &quest("grand"), true)
        .unwrap()
    else {
        panic!("must exit Chaldea Gate back to Terminal via top-left 关闭")
    };
    assert_eq!(p, close_pt);
}

#[test]
fn cost_dialog_fade_in_unreadable_retries_bounded_frames_while_confirmed_mismatch_fails_immediately() {
    let caster_vii = ActivityQuest {
        quest_id: 94151247,
        title: "冠位钻研战〔魔术师〕 Ⅶ".into(),
        war: "冠位戴冠战\n魔术师".into(),
        spot: String::new(),
        recommend_lv: None,
        kind: "grand".into(),
        ap: 40,
        storm_pods: 0,
    };
    let make_dialog = |rows: Vec<OcrFragment>| View {
        rows,
        support: false,
        terminal: false,
        grand: true,
        back: None,
        leave: None,
        up: None,
        down: None,
    };
    // Exact settled 2026-12-11 live Grand Caster VII cost dialog fragments (40 AP, 0 pods, 5 held).
    let settled_rows = vec![
        OcrFragment {
            text: "冠位钻研战〔魔术师〕VII".into(),
            region: area(0.3432, 0.1343, 0.3146, 0.0583),
            ocr_confidence: 0.8894,
        },
        OcrFragment {
            text: "AP 消耗：".into(),
            region: area(0.3922, 0.3639, 0.1010, 0.0500),
            ocr_confidence: 0.9398,
        },
        OcrFragment {
            text: "40".into(),
            region: area(0.5719, 0.3657, 0.0365, 0.0463),
            ocr_confidence: 1.0,
        },
        OcrFragment {
            text: "风暴罐消耗：".into(),
            region: area(0.4594, 0.4870, 0.1276, 0.0472),
            ocr_confidence: 0.9798,
        },
        OcrFragment {
            text: "0".into(),
            region: area(0.6299, 0.4935, 0.0174, 0.0370),
            ocr_confidence: 0.9996,
        },
        OcrFragment {
            text: "风暴罐持有：".into(),
            region: area(0.4599, 0.5343, 0.1271, 0.0463),
            ocr_confidence: 0.9663,
        },
        OcrFragment {
            text: "5".into(),
            region: area(0.6299, 0.5375, 0.0185, 0.0398),
            ocr_confidence: 1.0,
        },
        OcrFragment {
            text: "任务开始".into(),
            region: area(0.6068, 0.7583, 0.0984, 0.0509),
            ocr_confidence: 0.9991,
        },
    ];
    // Mid-fade-in frame: 任务开始 and title are readable, but AP value dropped out due to background bleed.
    let fade_in_missing_ap = make_dialog(
        settled_rows
            .iter()
            .filter(|r| r.text != "40")
            .cloned()
            .collect(),
    );
    let settled = make_dialog(settled_rows.clone());

    // 1. Transient unreadable AP waits cleanly for up to 4 frames, forces strictly-newer
    //    frame capture on every retry, issues zero taps/submissions, then quotes once settled.
    let mut state = RouteState::default();
    let mut game = Sim {
        ap: 110,
        pods: 5,
        submissions: 0,
    };
    let a1 = state.next(&fade_in_missing_ap, &caster_vii, false).unwrap();
    assert!(matches!(a1, Action::Wait));
    assert_eq!(state.cost_read_retries, 1);
    assert!(runtime::needs_fresh_frame(false, &state));
    game.dispatch(&mut state, a1, &caster_vii);
    let a2 = state.next(&fade_in_missing_ap, &caster_vii, false).unwrap();
    assert!(matches!(a2, Action::Wait));
    assert_eq!(state.cost_read_retries, 2);
    assert!(runtime::needs_fresh_frame(false, &state));
    game.dispatch(&mut state, a2, &caster_vii);
    assert_eq!((game.ap, game.pods, game.submissions), (110, 5, 0));
    let Action::Quote(quote) = state.next(&settled, &caster_vii, false).unwrap() else {
        panic!("expected Quote once fade-in dialog settles")
    };
    assert_eq!((quote.ap, quote.storm_pods, quote.held_storm_pods), (40, 0, Some(5)));
    assert_eq!(state.cost_read_retries, 0);
    assert!(!runtime::needs_fresh_frame(false, &state));

    // 2. Split fade-in title fragments ("冠位钻研战" + "魔术师"), corrupted Roman
    //    suffixes ("V1", "Vl", "VI|"), dropped suffixes, garbled class names, or
    //    translucent background bleed in header MUST retry as Unreadable (never ConfirmedMismatch).
    let mut split_title_rows: Vec<OcrFragment> = settled_rows[1..].to_vec();
    split_title_rows.push(OcrFragment {
        text: "冠位钻研战".into(),
        region: area(0.3432, 0.1343, 0.1400, 0.0583),
        ocr_confidence: 0.96,
    });
    split_title_rows.push(OcrFragment {
        text: "魔术师".into(),
        region: area(0.4900, 0.1343, 0.0900, 0.0583),
        ocr_confidence: 0.94,
    });
    let mut split_state = RouteState::default();
    assert!(matches!(
        split_state
            .next(&make_dialog(split_title_rows), &caster_vii, false)
            .unwrap(),
        Action::Wait
    ));
    assert!(matches!(
        split_state.next(&settled, &caster_vii, false).unwrap(),
        Action::Quote(_)
    ));

    for corrupted_title in [
        "冠位钻研战〔魔术师〕V1",
        "冠位钻研战〔魔术师〕Vl",
        "冠位钻研战〔魔术师〕VI|",
        "冠位钻研战〔魔术师〕",
        "冠位钻研战〔魔木师〕VII",
        "冠位钻研战〔魔术师〕VII 推荐",
        "推荐 职阶",
    ] {
        let mut glitch_rows = settled_rows.clone();
        glitch_rows[0].text = corrupted_title.into();
        glitch_rows[0].ocr_confidence = 0.95;
        let mut glitch_state = RouteState::default();
        assert!(
            matches!(
                glitch_state
                    .next(&make_dialog(glitch_rows), &caster_vii, false)
                    .unwrap(),
                Action::Wait
            ),
            "corrupted header {corrupted_title:?} must retry as Unreadable"
        );
        assert!(matches!(
            glitch_state.next(&settled, &caster_vii, false).unwrap(),
            Action::Quote(_)
        ));
    }

    let mut unreadable_title_rows = settled_rows.clone();
    unreadable_title_rows[0].ocr_confidence = 0.0;
    let unreadable_title = make_dialog(unreadable_title_rows);
    let mut title_state = RouteState::default();
    assert!(matches!(
        title_state.next(&unreadable_title, &caster_vii, false).unwrap(),
        Action::Wait
    ));
    assert!(matches!(
        title_state.next(&settled, &caster_vii, false).unwrap(),
        Action::Quote(_)
    ));

    // 3. Persistently unreadable AP fails on the 5th frame (after 4 bounded retries).
    let mut bounded = RouteState::default();
    for _ in 0..4 {
        assert!(matches!(
            bounded.next(&fade_in_missing_ap, &caster_vii, false).unwrap(),
            Action::Wait
        ));
    }
    assert!(bounded
        .next(&fade_in_missing_ap, &caster_vii, false)
        .unwrap_err()
        .contains("未能核对活动入场 AP"));

    // 4. Confirmed different complete quest titles — including a distinct Roman
    //    tier (`VI` / `Ⅵ`) that is a prefix of `VII`, a different quest kind
    //    (`冠位认定战`), or another class — fail IMMEDIATELY on frame 1 (zero retries).
    for wrong_title in [
        "冠位钻研战〔魔术师〕VI",
        "冠位钻研战〔魔术师〕 Ⅵ",
        "冠位认定战〔魔术师〕",
        "冠位解放战〔魔术师〕",
        "冠位钻研战〔弓兵〕 Ⅰ",
    ] {
        let mut wrong_title_rows = settled_rows.clone();
        wrong_title_rows[0].text = wrong_title.into();
        wrong_title_rows[0].ocr_confidence = 0.99;
        let mut mismatch_state = RouteState::default();
        assert!(
            mismatch_state
                .next(&make_dialog(wrong_title_rows), &caster_vii, false)
                .unwrap_err()
                .contains("不一致"),
            "confirmed different quest {wrong_title:?} must fail on frame 1"
        );
        assert_eq!(mismatch_state.cost_read_retries, 0);
    }

    // 4b. Extra-class Grand titles validate both element prefix (`地`/`火`/`水`/`风`) and tier.
    let extra_earth_vii = ActivityQuest {
        quest_id: 94151307,
        title: "冠位钻研战〔额外职阶Ⅰ〕 地Ⅶ".into(),
        war: "冠位戴冠战\n额外职阶Ⅰ".into(),
        spot: String::new(),
        recommend_lv: None,
        kind: "grand".into(),
        ap: 40,
        storm_pods: 0,
    };
    let mut extra_fire_rows = settled_rows.clone();
    extra_fire_rows[0].text = "冠位钻研战〔额外职阶Ⅰ〕 火Ⅶ".into();
    extra_fire_rows[0].ocr_confidence = 0.98;
    let mut extra_mismatch_state = RouteState::default();
    assert!(extra_mismatch_state
        .next(&make_dialog(extra_fire_rows), &extra_earth_vii, false)
        .unwrap_err()
        .contains("不一致"));
    assert_eq!(extra_mismatch_state.cost_read_retries, 0);

    for extra_glitch in [
        "冠位钻研战〔额外职阶Ⅰ〕 地V1",
        "冠位钻研战〔额外职阶Ⅰ〕 Ⅶ",
    ] {
        let mut rows = settled_rows.clone();
        rows[0].text = extra_glitch.into();
        rows[0].ocr_confidence = 0.95;
        let mut st = RouteState::default();
        assert!(matches!(
            st.next(&make_dialog(rows), &extra_earth_vii, false).unwrap(),
            Action::Wait
        ));
    }

    // 5. Confirmed AP mismatch (e.g. half-AP 20 reverted to 40) fails IMMEDIATELY on frame 1
    //    EVEN IF the storm-pod cost row is transiently missing on the same fade-in frame.
    let half_ap_caster = ActivityQuest {
        ap: 20,
        ..caster_vii.clone()
    };
    let ap_40_missing_pods: Vec<OcrFragment> = settled_rows
        .iter()
        .filter(|r| r.text != "0")
        .cloned()
        .collect();
    let mut ap_mismatch_state = RouteState::default();
    assert!(ap_mismatch_state
        .next(&make_dialog(ap_40_missing_pods), &half_ap_caster, true)
        .unwrap_err()
        .contains("费用与原关记录不一致"));
    assert_eq!(ap_mismatch_state.cost_read_retries, 0);

    // 6. Confirmed insufficient storm pods when entering fails IMMEDIATELY on frame 1,
    //    BOTH when storm-pod cost is readable AND when storm-pod cost is transiently missing.
    let paid_caster = ActivityQuest {
        storm_pods: 1,
        ..caster_vii
    };
    let mut low_pod_rows = settled_rows.clone();
    low_pod_rows[4].text = "1".into();
    low_pod_rows[6].text = "0".into();
    let mut stock_state = RouteState::default();
    assert!(stock_state
        .next(&make_dialog(low_pod_rows), &paid_caster, true)
        .unwrap_err()
        .contains("风暴罐数量不足"));
    assert_eq!(stock_state.cost_read_retries, 0);

    let mut low_pod_missing_cost_rows = settled_rows;
    low_pod_missing_cost_rows[6].text = "0".into();
    low_pod_missing_cost_rows.remove(4); // drop storm-pod cost value while keeping held=0
    let mut stock_missing_cost_state = RouteState::default();
    assert!(stock_missing_cost_state
        .next(&make_dialog(low_pod_missing_cost_rows), &paid_caster, true)
        .unwrap_err()
        .contains("风暴罐数量不足"));
    assert_eq!(stock_missing_cost_state.cost_read_retries, 0);
}

mod prop_tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        /// P2/P5 (81a55cd9, f48aafc4):
        /// Right after any scroll, if the target row drifts vertically by > 0.015
        /// between frames, `RouteState::next` MUST return `Action::Wait` (never `Tap`).
        /// Once two consecutive frames settle within <= 0.015, it taps the settled row.
        /// Distinct Roman tiers `Ⅰ..Ⅶ` with arbitrary CJK brackets never collide.
        #[test]
        fn prop_p2_scroll_inertia_never_taps_drifting_row_and_tiers_never_collide(
            y1 in 0.25f64..0.70f64,
            drift in 0.025f64..0.18f64,
            settle_eps in -0.008f64..0.008f64,
            bracket_pair in prop_oneof![Just(("[", "]")), Just(("〔", "〕")), Just(("【", "】"))],
            tier_idx in 0usize..7usize,
        ) {
            let tiers = ["Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ", "Ⅴ", "Ⅵ", "Ⅶ"];
            let target_tier = tiers[tier_idx];
            let other_tier = tiers[(tier_idx + 1) % tiers.len()];
            let q = ActivityQuest {
                quest_id: 94151201 + tier_idx as u32,
                title: format!("冠位钻研战〔魔术师〕 {target_tier}"),
                war: "冠位戴冠战\n魔术师".into(),
                ..quest("grand")
            };
            let make_list = |rows: Vec<OcrFragment>| View {
                rows,
                support: false,
                terminal: false,
                grand: false,
                back: Some(Point::new(0.05, 0.05)),
                leave: None,
                up: None,
                down: None,
            };
            let mut state = RouteState::default();
            // Frame 0: only non-target tier visible -> triggers scroll.
            let other_frame = make_list(vec![OcrFragment {
                text: format!("冠位钻研战{}魔术师{} {other_tier}", bracket_pair.0, bracket_pair.1),
                region: area(0.60, 0.22, 0.18, 0.032),
                ocr_confidence: 0.96,
            }]);
            prop_assert!(matches!(state.next(&other_frame, &q, true).unwrap(), Action::Scroll(false)));

            // Frame 1 right after scroll: target appears at y1 -> must Wait.
            let f1 = make_list(vec![OcrFragment {
                text: format!("冠位钻研战{}魔术师{} {target_tier}", bracket_pair.0, bracket_pair.1),
                region: area(0.60, y1, 0.18, 0.032),
                ocr_confidence: 0.96,
            }]);
            prop_assert!(matches!(state.next(&f1, &q, true).unwrap(), Action::Wait));

            // Frame 2: drifted by `drift` (> 0.015) -> MUST still Wait, never tap!
            let y2 = (y1 - drift).max(0.14);
            if (y1 - y2).abs() > 0.016 {
                let f2 = make_list(vec![OcrFragment {
                    text: format!("冠位钻研战{}魔术师{} {target_tier}", bracket_pair.0, bracket_pair.1),
                    region: area(0.60, y2, 0.18, 0.032),
                    ocr_confidence: 0.96,
                }]);
                prop_assert!(matches!(state.next(&f2, &q, true).unwrap(), Action::Wait));

                // Frame 3: settled within <= 0.015 of y2 -> taps settled coordinate and resets scroll state!
                let y3 = (y2 + settle_eps).clamp(0.14, 0.78);
                let f3 = make_list(vec![OcrFragment {
                    text: format!("冠位钻研战{}魔术师{} {target_tier}", bracket_pair.0, bracket_pair.1),
                    region: area(0.60, y3, 0.18, 0.032),
                    ocr_confidence: 0.96,
                }]);
                let action = state.next(&f3, &q, true).unwrap();
                prop_assert!(matches!(action, Action::Tap(_)), "expected Tap once stationary, got {action:?}");
                prop_assert!(!state.just_scrolled);
                prop_assert!(!state.upward);
                prop_assert_eq!(state.scrolls, 0);
            }
        }

        /// P2 (Terminal false-positive & inertia guard):
        /// Top news carousel slides and Chaldea Gate right-side promo badges
        /// reading `冠位戴冠战` MUST NEVER be matched by `terminal_grand_entry`.
        /// When a genuine red `冠位戴冠战` banner is also present outside the
        /// Chaldea Gate band, `terminal_grand_entry` ALWAYS picks the red banner;
        /// and after a Terminal scroll, a drifting banner MUST wait until settled.
        #[test]
        fn prop_p2_terminal_grand_entry_rejects_carousel_and_chaldea_gate_promo_badges(
            carousel_x in 0.51f64..0.70f64,
            carousel_w in 0.13f64..0.185f64,
            carousel_h in 0.075f64..0.104f64,
            promo_x in 0.78f64..0.84f64,
            promo_y in 0.16f64..0.38f64,
            promo_w in 0.10f64..0.15f64,
            promo_h in 0.06f64..0.09f64,
            real_x in 0.59f64..0.63f64,
            real_y in 0.54f64..0.72f64,
            real_w in 0.21f64..0.32f64,
            real_h in 0.115f64..0.16f64,
            drift in 0.025f64..0.10f64,
        ) {
            let fake_rows = vec![
                OcrFragment {
                    text: "冠位戴冠战".into(),
                    region: area(carousel_x, 0.15, carousel_w, carousel_h),
                    ocr_confidence: 1.0,
                },
                OcrFragment {
                    text: "迦勒底之门".into(),
                    region: area(0.555, promo_y + 0.02, 0.18, 0.072),
                    ocr_confidence: 1.0,
                },
                OcrFragment {
                    text: "冠位戴冠战".into(),
                    region: area(promo_x, promo_y, promo_w, promo_h),
                    ocr_confidence: 0.95,
                },
            ];
            prop_assert!(terminal_grand_entry(&fake_rows).is_none());

            let mut with_real = fake_rows;
            with_real.push(OcrFragment {
                text: "冠位戴冠战".into(),
                region: area(real_x, real_y, real_w, real_h),
                ocr_confidence: 0.98,
            });
            let picked = terminal_grand_entry(&with_real)
                .expect("genuine red banner must be selected alongside fakes");
            let expected_x = real_x + real_w / 2.0;
            let expected_y = real_y + real_h / 2.0;
            prop_assert!((picked.x - expected_x).abs() < 1e-6);
            prop_assert!((picked.y - expected_y).abs() < 1e-6);

            // After scrolling Terminal, a drifting genuine banner must Wait until stationary.
            let mut state = RouteState {
                just_scrolled: true,
                ..Default::default()
            };
            let q = quest("grand");
            let v1 = View {
                rows: with_real.clone(),
                support: false,
                terminal: true,
                grand: false,
                back: None,
                leave: None,
                up: None,
                down: None,
            };
            prop_assert!(matches!(state.next(&v1, &q, true).unwrap(), Action::Wait));

            let mut shifted = with_real;
            shifted.last_mut().unwrap().region.y = (real_y - drift).max(0.52);
            let v2 = View { rows: shifted.clone(), ..v1 };
            if (shifted.last().unwrap().region.y - real_y).abs() > 0.016 {
                prop_assert!(matches!(state.next(&v2, &q, true).unwrap(), Action::Wait));
                let v3 = View { rows: shifted, ..v2 };
                prop_assert!(matches!(state.next(&v3, &q, true).unwrap(), Action::Tap(_)));
            }
        }

        /// P5 (Cost-dialog fade-in retry vs confirmed mismatch):
        /// 1. Any distinct valid Grand quest title (different tier including prefix
        ///    tiers like `VI` vs `VII`, different class, or different Extra element)
        ///    MUST return `ConfirmedMismatch` on frame 1 (never wait/retry).
        /// 2. Corrupted suffixes (`V1`, `Vl`, `VI|`, dropped tier, trailing bleed)
        ///    MUST return `Unreadable` so fade-in OCR glitches retry cleanly.
        /// 3. Entering with insufficient held storm pods against a confirmed quote
        ///    MUST return `ConfirmedMismatch` on frame 1 even if the storm-pod cost
        ///    row is transiently unreadable.
        #[test]
        fn prop_p5_cost_dialog_title_and_stock_classification(
            class_idx in 0usize..7usize,
            other_class_offset in 1usize..7usize,
            tier_idx in 0usize..7usize,
            other_tier_offset in 1usize..7usize,
            bracket_pair in prop_oneof![Just(("〔", "〕")), Just(("[", "]")), Just(("【", "】"))],
            corrupted in prop_oneof![Just("V1"), Just("Vl"), Just("VI|"), Just(""), Just("VII 推荐")],
            required_pods in 1u32..=9u32,
            shortfall in 1u32..=9u32,
        ) {
            let classes = ["剑士", "弓兵", "枪兵", "骑兵", "魔术师", "暗匿者", "狂战士"];
            let tiers = ["Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ", "Ⅴ", "Ⅵ", "Ⅶ"];
            let cls = classes[class_idx];
            let other_cls = classes[(class_idx + other_class_offset) % classes.len()];
            let tier = tiers[tier_idx];
            let other_tier = tiers[(tier_idx + other_tier_offset) % tiers.len()];
            let held = required_pods.saturating_sub(shortfall).min(required_pods - 1);

            let q = ActivityQuest {
                quest_id: 94151200 + (class_idx * 10 + tier_idx) as u32,
                title: format!("冠位钻研战〔{cls}〕 {tier}"),
                war: format!("冠位戴冠战\n{cls}"),
                spot: String::new(),
                recommend_lv: None,
                kind: "grand".into(),
                ap: 40,
                storm_pods: required_pods,
            };
            let base_rows = |title: String, include_pod_cost: bool| -> Vec<OcrFragment> {
                let mut rows = vec![
                    OcrFragment {
                        text: title,
                        region: area(0.34, 0.13, 0.32, 0.06),
                        ocr_confidence: 0.96,
                    },
                    OcrFragment {
                        text: "AP 消耗：".into(),
                        region: area(0.39, 0.36, 0.10, 0.05),
                        ocr_confidence: 0.96,
                    },
                    OcrFragment {
                        text: "40".into(),
                        region: area(0.57, 0.36, 0.04, 0.05),
                        ocr_confidence: 0.99,
                    },
                    OcrFragment {
                        text: "风暴罐消耗：".into(),
                        region: area(0.46, 0.49, 0.13, 0.05),
                        ocr_confidence: 0.97,
                    },
                    OcrFragment {
                        text: "风暴罐持有：".into(),
                        region: area(0.46, 0.54, 0.13, 0.05),
                        ocr_confidence: 0.97,
                    },
                    OcrFragment {
                        text: held.to_string(),
                        region: area(0.63, 0.54, 0.02, 0.04),
                        ocr_confidence: 0.99,
                    },
                    OcrFragment {
                        text: "任务开始".into(),
                        region: area(0.61, 0.76, 0.10, 0.05),
                        ocr_confidence: 0.99,
                    },
                ];
                if include_pod_cost {
                    rows.push(OcrFragment {
                        text: required_pods.to_string(),
                        region: area(0.63, 0.49, 0.02, 0.04),
                        ocr_confidence: 0.99,
                    });
                }
                rows
            };

            let diff_tier_title = format!("冠位钻研战{}{cls}{} {other_tier}", bracket_pair.0, bracket_pair.1);
            prop_assert!(matches!(
                cost_checked(&base_rows(diff_tier_title, true), &q, false),
                Err(CostReadError::ConfirmedMismatch(_))
            ));

            let diff_class_title = format!("冠位钻研战{}{other_cls}{} {tier}", bracket_pair.0, bracket_pair.1);
            prop_assert!(matches!(
                cost_checked(&base_rows(diff_class_title, true), &q, false),
                Err(CostReadError::ConfirmedMismatch(_))
            ));

            let corrupted_title = format!("冠位钻研战{}{cls}{} {corrupted}", bracket_pair.0, bracket_pair.1);
            prop_assert!(matches!(
                cost_checked(&base_rows(corrupted_title, true), &q, false),
                Err(CostReadError::Unreadable(_))
            ));

            // Entering with insufficient stock fails immediately even without the storm-pod cost row.
            let exact_title = format!("冠位钻研战{}{cls}{} {tier}", bracket_pair.0, bracket_pair.1);
            prop_assert!(matches!(
                cost_checked(&base_rows(exact_title, false), &q, true),
                Err(CostReadError::ConfirmedMismatch(_))
            ));
        }
    }

    #[test]
    fn fast_confirm_accepts_slow_ocr_but_expires_after_eight_seconds() {
        let q = quest("grand");
        let t0 = Instant::now();
        let verified = runtime::VerifiedConfirm {
            quest_id: q.quest_id,
            ap: q.ap,
            storm_pods: q.storm_pods,
            verified_at: t0,
        };
        assert!(runtime::can_fast_confirm(
            verified,
            &q,
            true,
            false,
            t0 + Duration::from_secs(8)
        ));
        // If sidecar recovery takes longer than 8s, fast-confirm must refuse to
        // issue any click and force full loop re-verification.
        assert!(!runtime::can_fast_confirm(
            verified,
            &q,
            true,
            false,
            t0 + Duration::from_millis(8001)
        ));
    }

    #[test]
    fn grand_dialog_header_split_into_prefix_and_roman_tier_matches_or_rejects_strictly() {
        let mut q = quest("grand");
        q.title = "冠位钻研战〔弓兵〕 Ⅵ".into();
        q.war = "冠位戴冠战\n弓兵".into();
        let make_split = |suffix: &str| {
            vec![
                OcrFragment {
                    text: "冠位钻研战〔弓兵]".into(),
                    region: area(0.356, 0.134, 0.244, 0.059),
                    ocr_confidence: 0.93,
                },
                OcrFragment {
                    text: suffix.into(),
                    region: area(0.620, 0.136, 0.025, 0.055),
                    ocr_confidence: 0.96,
                },
                OcrFragment {
                    text: "AP消耗".into(),
                    region: area(0.39, 0.36, 0.10, 0.045),
                    ocr_confidence: 0.98,
                },
                OcrFragment {
                    text: "40".into(),
                    region: area(0.57, 0.36, 0.04, 0.045),
                    ocr_confidence: 0.99,
                },
                OcrFragment {
                    text: "风暴罐消耗".into(),
                    region: area(0.46, 0.49, 0.12, 0.045),
                    ocr_confidence: 0.98,
                },
                OcrFragment {
                    text: "1".into(),
                    region: area(0.62, 0.49, 0.02, 0.045),
                    ocr_confidence: 0.99,
                },
                OcrFragment {
                    text: "风暴罐持有".into(),
                    region: area(0.46, 0.54, 0.12, 0.045),
                    ocr_confidence: 0.98,
                },
                OcrFragment {
                    text: "9".into(),
                    region: area(0.62, 0.54, 0.02, 0.045),
                    ocr_confidence: 0.99,
                },
                OcrFragment {
                    text: "任务开始".into(),
                    region: area(0.56, 0.74, 0.18, 0.06),
                    ocr_confidence: 0.99,
                },
            ]
        };

        // Matching split header (`冠位钻研战〔弓兵]` + `Ⅵ` or `VI`) confirms cleanly.
        assert!(matches!(cost_checked(&make_split("Ⅵ"), &q, true), Ok(Some(_))));
        assert!(matches!(cost_checked(&make_split("VI"), &q, true), Ok(Some(_))));
        // Different valid tier (`Ⅶ`) fails immediately as ConfirmedMismatch.
        assert!(matches!(
            cost_checked(&make_split("Ⅶ"), &q, true),
            Err(CostReadError::ConfirmedMismatch(_))
        ));
        // Corrupted suffix (`V1`) stays Unreadable (never mis-confirmed).
        assert!(matches!(
            cost_checked(&make_split("V1"), &q, true),
            Err(CostReadError::Unreadable(_))
        ));

        // Contradictory full title (`VI`) + detached different suffix (`Ⅶ`) in title_bounds
        // MUST fail closed as Unreadable and never accept the single `VI` box.
        let mut contradictory = make_split("Ⅶ");
        contradictory[0].text = "冠位钻研战〔弓兵〕VI".into();
        assert!(matches!(
            cost_checked(&contradictory, &q, true),
            Err(CostReadError::Unreadable(_))
        ));

        // Non-adjacent far-apart fragments (`gap > 0.14`) must NOT be glued into a valid title.
        let mut far_apart = make_split("Ⅵ");
        far_apart[0].region = area(0.20, 0.134, 0.20, 0.058);
        far_apart[1].region = area(0.70, 0.134, 0.03, 0.058);
        assert!(matches!(
            cost_checked(&far_apart, &q, true),
            Err(CostReadError::Unreadable(_))
        ));

        // Detached punctuation/broken-stroke noise (`|` or `!`) next to a complete or
        // split Grand title MUST NOT be stripped by `canonical()` into a valid VI match.
        for bad_tail in ["|", "!"] {
            let mut full_plus_noise = make_split(bad_tail);
            full_plus_noise[0].text = "冠位钻研战〔弓兵〕VI".into();
            assert!(
                matches!(
                    cost_checked(&full_plus_noise, &q, true),
                    Err(CostReadError::Unreadable(_))
                ),
                "complete title + {bad_tail:?} must be Unreadable"
            );

            let mut split_plus_noise = make_split(bad_tail);
            split_plus_noise[0] = OcrFragment {
                text: "冠位钻研战".into(),
                region: area(0.35, 0.134, 0.14, 0.058),
                ocr_confidence: 0.99,
            };
            split_plus_noise.insert(
                1,
                OcrFragment {
                    text: "〔弓兵〕VI".into(),
                    region: area(0.495, 0.134, 0.115, 0.058),
                    ocr_confidence: 0.99,
                },
            );
            assert!(
                matches!(
                    cost_checked(&split_plus_noise, &q, true),
                    Err(CostReadError::Unreadable(_))
                ),
                "split title + {bad_tail:?} must be Unreadable"
            );
        }
    }

    #[test]
    fn grand_activity_strict_title_and_list_row_normalize_cjk_variants() {
        assert!(is_grand_list_row_text("冠位鑽研戰〔弓兵〕 Ⅰ"));
        assert!(is_grand_list_row_text("冠位認定戰〔魔術師〕"));
        assert!(is_grand_list_row_text("冠位解放戰〔額外職階Ⅰ〕"));

        let q = ActivityQuest {
            quest_id: 94151299,
            title: "冠位钻研战〔额外职阶Ⅰ〕 风Ⅲ".into(),
            war: "冠位戴冠战\n额外职阶Ⅰ".into(),
            spot: String::new(),
            recommend_lv: None,
            kind: "grand".into(),
            ap: 40,
            storm_pods: 1,
        };
        let rows = vec![
            OcrFragment {
                text: "冠位鑽研戰〔額外職階Ⅰ〕 風Ⅲ".into(),
                region: area(0.32, 0.134, 0.36, 0.058),
                ocr_confidence: 0.96,
            },
            OcrFragment {
                text: "AP 消耗：".into(),
                region: area(0.39, 0.36, 0.10, 0.05),
                ocr_confidence: 0.96,
            },
            OcrFragment {
                text: "40".into(),
                region: area(0.57, 0.36, 0.04, 0.05),
                ocr_confidence: 0.99,
            },
            OcrFragment {
                text: "風暴罐消耗：".into(),
                region: area(0.46, 0.49, 0.13, 0.05),
                ocr_confidence: 0.97,
            },
            OcrFragment {
                text: "1".into(),
                region: area(0.62, 0.49, 0.03, 0.05),
                ocr_confidence: 0.99,
            },
            OcrFragment {
                text: "風暴罐持有：".into(),
                region: area(0.46, 0.54, 0.13, 0.05),
                ocr_confidence: 0.97,
            },
            OcrFragment {
                text: "9".into(),
                region: area(0.62, 0.54, 0.03, 0.05),
                ocr_confidence: 0.99,
            },
            OcrFragment {
                text: "任務開始".into(),
                region: area(0.56, 0.74, 0.18, 0.06),
                ocr_confidence: 0.99,
            },
        ];
        assert!(matches!(
            cost_checked(&rows, &q, true),
            Ok(Some(preview)) if preview.ap == 40 && preview.storm_pods == 1
        ));

        let mut corrupted = rows;
        corrupted[0].text = "冠位鑽研戰〔額外職階Ⅰ〕 風V1".into();
        assert!(matches!(
            cost_checked(&corrupted, &q, true),
            Err(CostReadError::Unreadable(_))
        ));
    }
}

#[test]
fn carousel_rescans_clipped_left_label_once_and_enters_only_the_matching_class() {
    for (label, target) in [
        ("额外职阶I", "额外职阶Ⅰ"),
        ("額外職階Ⅱ", "额外职阶II"),
        ("狂战士", "狂战士"),
        ("魔木师", "魔术师"),
        ("暗医者", "暗匿者"),
    ] {
        let mut v = view("selector");
        v.rows.retain(|r| r.region.x >= 0.33);
        let mut q = quest("grand");
        q.war = format!("冠位戴冠战\n{target}");
        supplement_grand_class(&mut v.rows, v.grand, Some(target), |roi| {
            assert_eq!((roi.x, roi.y, roi.w, roi.h), (0.03, 0.40, 0.30, 0.20));
            Ok(vec![OcrFragment {
                text: label.into(),
                region: area(0.05, 0.48, 0.17, 0.04),
                ocr_confidence: 0.95,
            }])
        }).unwrap();
        supplement_grand_class(&mut v.rows, v.grand, Some(target), |_| panic!("already read")).unwrap();
        let action = RouteState::default().next(&v, &q, false).unwrap();
        assert!(matches!(action, Action::Tap(p) if p.x > 0.65 && p.y > 0.70), "{label}");
        assert!(matches_grand_class_text(&format!("冠位钻研战〔{label}〕"), target));
    }
    assert!(!matches_grand_class_text("冠位钻研战〔额外职阶Ⅱ〕风Ⅶ", "额外职阶Ⅰ"));
    assert!(!matches_grand_class_text("冠位钻研战〔额外职阶Ⅰ〕火Ⅱ", "额外职阶Ⅱ"));
    for mut v in [view("terminal"), view("list"), view("cost")] {
        supplement_grand_class(&mut v.rows, v.grand, Some("狂战士"), |_| panic!("not a carousel")).unwrap();
    }
}

#[test]
fn extra_class_list_selects_only_the_verified_element_and_tier_after_scrolling() {
    let q = ActivityQuest {
        title: "冠位钻研战〔额外职阶Ⅰ〕 火Ⅶ".into(),
        war: "冠位戴冠战\n额外职阶Ⅰ".into(),
        ..quest("grand")
    };
    let mut v = view("list");
    let row = |text: &str, y, ocr_confidence| OcrFragment {
        text: text.into(),
        region: area(0.52, y, 0.30, 0.04),
        ocr_confidence,
    };
    v.rows = vec![
        row("冠位钻研战〔额外职阶I〕地VII", 0.20, 0.99),
        row("冠位钻研战〔额外职阶I〕火VI", 0.36, 0.98),
        row("冠位钻研战〔额外职阶I〕火VII", 0.52, 0.0),
    ];
    let mut route = RouteState::default();
    // Conflicting OCR evidence is zeroed by the sidecar. Keep searching.
    assert!(matches!(route.next(&v, &q, false), Ok(Action::Scroll(false))));
    v.rows[2].ocr_confidence = 0.85;
    assert!(matches!(route.next(&v, &q, false), Ok(Action::Wait)));
    assert!(matches!(
        route.next(&v, &q, false),
        Ok(Action::Tap(p)) if (p.y - 0.54).abs() < 1e-6
    ));
}

#[test]
fn long_grand_lists_allow_28_scrolls_but_still_reverse_at_a_repeat() {
    let mut route = RouteState::default();
    for n in 0..28 {
        assert!(matches!(route.scroll(n.to_string()), Ok(Action::Scroll(false))));
    }
    assert!(matches!(route.scroll("28".into()), Ok(Action::Scroll(true))));
    assert!(route.scroll("28".into()).is_err());

    let mut route = RouteState::default();
    assert!(matches!(route.scroll("bottom".into()), Ok(Action::Scroll(false))));
    assert!(matches!(route.scroll("bottom".into()), Ok(Action::Scroll(true))));
}

#[test]
fn archer_vii_discount_uses_live_price_and_does_not_accept_vi_or_a_price_increase() {
    let mut q = quest("grand");
    q.title = "冠位钻研战〔弓兵〕 Ⅶ".into();
    let mut v = actual_zero_cost_view("1920");
    for row in &mut v.rows {
        if row.text.starts_with("冠位钻研战") {
            row.text = "冠位钻研战〔弓兵〕VII".into();
        } else if row.text == "9" {
            row.text = "0".into();
        }
    }
    let p = cost(&v.rows, &q, true).unwrap().unwrap();
    assert_eq!((p.ap, p.storm_pods, p.held_storm_pods), (40, 0, Some(0)));
    assert!(matches!(
        RouteState::default().next(&v, &q, true),
        Ok(Action::Confirm(_, 0))
    ));
    let mut list = view("loading");
    list.rows.push(OcrFragment {
        text: "冠位钻研战〔弓兵〕VII".into(),
        region: area(0.56, 0.42, 0.24, 0.05),
        ocr_confidence: 0.96,
    });
    assert!(matches!(
        RouteState::default().next(&list, &q, false),
        Ok(Action::Tap(_))
    ));
    q.title = "冠位钻研战〔弓兵〕 Ⅵ".into();
    assert!(matches!(
        cost_checked(&v.rows, &q, true),
        Err(CostReadError::ConfirmedMismatch(_))
    ));
    let mut free = quest("grand");
    free.storm_pods = 0;
    assert!(matches!(
        cost_checked(&view("cost").rows, &free, true),
        Err(CostReadError::ConfirmedMismatch(_))
    ));
}

fn carousel(label: &str, up: bool, down: bool) -> View {
    let mut v = view("selector");
    v.rows.iter_mut().find(|r| r.text == "弓兵").unwrap().text = label.into();
    v.up = v.up.filter(|_| up);
    v.down = v.down.filter(|_| down);
    v
}

#[test]
fn bounded_carousel_reverses_once_and_finds_archer_or_stops_at_top() {
    for start_at_bottom in [false, true] {
        let mut q = quest("grand");
        q.title = "冠位钻研战〔弓兵〕 Ⅶ".into();
        let mut state = RouteState::default();
        let near = carousel("额外职阶 I", true, true);
        if !start_at_bottom {
            assert!(
                matches!(state.next(&near, &q, false), Ok(Action::Tap(p)) if Some(p) == near.down)
            );
        }
        let bottom = carousel("额外职阶 II", true, false);
        for _ in 0..2 {
            assert!(matches!(state.next(&bottom, &q, false), Ok(Action::Wait)));
        }
        assert!(
            matches!(state.next(&bottom, &q, false), Ok(Action::Tap(p)) if Some(p) == bottom.up)
        );
        assert!(matches!(state.next(&near, &q, false), Ok(Action::Tap(p)) if Some(p) == near.up));
        if start_at_bottom {
            let top = carousel("剑士", false, true);
            for _ in 0..2 {
                assert!(matches!(state.next(&top, &q, false), Ok(Action::Wait)));
            }
            assert_eq!(
                state.next(&top, &q, false).unwrap_err(),
                "冠位职阶轮播未找到目标职阶，请核对开放进度"
            );
        } else {
            assert!(
                matches!(state.next(&view("selector"), &q, false), Ok(Action::Tap(p)) if p.x > 0.65)
            );
        }
    }
}

#[test]
fn missing_grand_arrows_wait_without_consuming_a_visit() {
    let q = quest("grand");
    for upward in [false, true] {
        let mut state = RouteState {
            upward,
            ..Default::default()
        };
        let blank = carousel("术士", false, false);
        for _ in 0..4 {
            assert!(matches!(state.next(&blank, &q, false), Ok(Action::Wait)));
            assert!(runtime::needs_fresh_frame(false, &state));
        }
        assert_eq!(
            state.next(&blank, &q, false).unwrap_err(),
            "未能核对戴冠职阶轮播按钮"
        );
        let live = carousel("术士", true, true);
        assert!(
            matches!(state.next(&live, &q, false), Ok(Action::Tap(p)) if Some(p) == if upward { live.up } else { live.down })
        );
    }
}

pub(crate) fn raid_rows(tiers: &str) -> Vec<OcrFragment> {
    let row = |text: String, x, y| OcrFragment {
        text,
        region: area(x, y, 0.18, 0.03),
        ocr_confidence: 0.98,
    };
    let mut rows = vec![
        row("关闭".into(), 0.03, 0.04),
        row("菜单".into(), 0.87, 0.92),
    ];
    for (i, tier) in tiers.chars().enumerate() {
        let y = 0.15 + 0.12 * i as f64;
        rows.push(row(format!("M·光谱 追忆战{tier}"), 0.58, y));
        rows.push(row("ＡＰ　４０".into(), 0.59, y + 0.065));
    }
    rows
}

#[test]
fn raid_all_six_tiers_in_both_orders_require_exact_unique_same_row_ap() {
    assert_eq!(canonical("Ｍ·光谱 追忆战ζ"), canonical("M·光谱 追忆战ζ"));
    for order in ["ζεδγβα", "αβγδεζ"] {
        let mut v = view("loading");
        v.rows = raid_rows(order);
        for (i, tier) in order.chars().enumerate() {
            let q = ActivityQuest {
                title: format!("Ｍ·光谱 追忆战{tier}"),
                storm_pods: 0,
                ..quest("raid")
            };
            let mut state = RouteState::default();
            assert!(matches!(state.next(&v, &q, false).unwrap(),
                Action::Quote(p) if p.ap == 40 && p.confirmation_required && p.storm_pods == 0));
            let Action::EnterRow(p) = state.next(&v, &q, true).unwrap() else {
                panic!()
            };
            assert!((p.y - (0.165 + i as f64 * 0.12)).abs() < 0.001);
        }
    }
    let mut rows = raid_rows("αβ");
    rows.remove(3);
    assert_eq!(raid_list(&rows, "Ｍ光谱追忆战α", 40), RaidList::Unreadable);
    rows.insert(3, raid_rows("α")[3].clone());
    rows[3].text = "AP 26".into();
    assert_eq!(raid_list(&rows, "Ｍ光谱追忆战α", 40), RaidList::WrongAp);
}

#[test]
fn raid_confusables_duplicates_and_nonmonotone_siblings_retry_without_input() {
    for (seen, wanted) in [
        ("a", "α"),
        ("B", "β"),
        ("y", "γ"),
        ("e", "ε"),
        ("8", "ζ"),
        ("αα", "α"),
        ("ζεδβγα", "β"),
        ("ζεδγγα", "α"),
        ("αβδεγζ", "α"),
    ] {
        let mut v = view("loading");
        v.rows = raid_rows(seen);
        let q = ActivityQuest {
            title: format!("Ｍ·光谱 追忆战{wanted}"),
            storm_pods: 0,
            ..quest("raid")
        };
        let mut route = RouteState::default();
        for _ in 0..10 {
            assert!(matches!(route.next(&v, &q, true).unwrap(), Action::Wait));
        }
        assert!(route.next(&v, &q, true).is_err());
    }
    let mut rows = raid_rows("ζεδγβα");
    rows[6].text = "其他空想树 追忆战α".into();
    assert!(matches!(
        raid_list(&rows, "Ｍ光谱追忆战α", 40),
        RaidList::Target(_)
    ));
}

fn raid_fragment(text: &str, confidence: f64, x: f64, y: f64, w: f64, h: f64) -> OcrFragment {
    OcrFragment {
        text: text.into(),
        region: area(x, y, w, h),
        ocr_confidence: confidence,
    }
}

const FROZEN_ALPHA: &str = "大蛇·冻土 追忆战α";
const FROZEN_BETA: &str = "大蛇·冻土 追忆战β";

// CN Lostbelt-No.1, 1920x1080, PP-OCRv6 at 2x with activity title completion.
fn frozen_alpha_frame() -> Vec<OcrFragment> {
    vec![
        raid_fragment("关闭", 1., 0.058, 0.025, 0.052, 0.062),
        raid_fragment("推荐", 1., 0.882, 0.224, 0.032, 0.032),
        raid_fragment("大蛇·冻土追忆战α", 1., 0.606, 0.243, 0.139, 0.036),
        raid_fragment("等级120**倾向", 0.899, 0.864, 0.246, 0.095, 0.043),
        raid_fragment("编制需符合要求", 1., 0.496, 0.367, 0.101, 0.033),
        raid_fragment("AP 40", 0.958, 0.611, 0.344, 0.051, 0.040),
        raid_fragment("-完成-", 0.809, 0.511, 0.396, 0.078, 0.047),
        raid_fragment("完里常任务77", 0.698, 0.380, 0.771, 0.074, 0.071),
        raid_fragment("剩余4日", 0.986, 0.386, 0.825, 0.065, 0.032),
        raid_fragment("等级187/190", 0.998, 0.164, 0.846, 0.131, 0.051),
        raid_fragment("菜单", 0.997, 0.895, 0.875, 0.063, 0.061),
        raid_fragment("行动力72/1500/9", 0.995, 0.137, 0.915, 0.166, 0.042),
        raid_fragment("完全回复剩余06:27:30", 0.998, 0.145, 0.958, 0.157, 0.039),
        // Additional left-map counters to exercise the list boundary.
        raid_fragment("剩余12345体", 0.99, 0.102, 0.262, 0.128, 0.034),
        raid_fragment("剩余0体", 0.99, 0.216, 0.531, 0.088, 0.034),
    ]
}

#[test]
fn raid_after_clear_still_requires_verified_cost_on_the_target_row() {
    let mut rows = frozen_alpha_frame();
    rows.push(raid_fragment("上次执行", 0.999, 0.482, 0.224, 0.059, 0.049));
    // Same 1080p replay before and after the sidecar's two local reads.
    rows[5] = raid_fragment("AP 40", 0.86906, 0.611, 0.344, 0.05, 0.04);
    assert_eq!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::Unreadable);
    rows[5].ocr_confidence = 0.9995;
    assert!(matches!(
        raid_list(&rows, FROZEN_ALPHA, 40),
        RaidList::Target(_)
    ));
    rows[5].text = "AP 20".into();
    assert_eq!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::WrongAp);
}

#[test]
fn raid_live_1706_weekly_slash_read_as_one_keeps_the_frozen_alpha_target() {
    // Relevant lines from live_1706.png. Reuse the 1080p layout for boxes
    // without reported coordinates, keeping the exact PP-OCRv6 counter box.
    let rows = [
        raid_fragment("关闭", 1., 0.058, 0.025, 0.052, 0.062),
        raid_fragment("大蛇·冻土追忆战α", 1., 0.606, 0.243, 0.139, 0.036),
        raid_fragment("等级120★*★倾向", 0.899, 0.864, 0.246, 0.095, 0.043),
        raid_fragment("AP 40", 0.958, 0.611, 0.344, 0.051, 0.040),
        raid_fragment("Lostbelt-No.1", 0.99, 0.20, 0.66, 0.13, 0.04),
        raid_fragment("周常任务", 0.99, 0.380, 0.771, 0.074, 0.032),
        raid_fragment("完成217", 0.885, 0.385, 0.799, 0.064, 0.033),
        raid_fragment("剩余4日", 0.986, 0.386, 0.825, 0.065, 0.032),
        raid_fragment("菜单", 0.997, 0.895, 0.875, 0.063, 0.061),
        raid_fragment("行动力156/1500/9", 0.995, 0.137, 0.915, 0.166, 0.042),
    ];
    assert!(!raid_obscured(&rows));
    assert_eq!(
        raid_list(&rows, FROZEN_ALPHA, 40),
        RaidList::Target(Point::new(0.606 + 0.139 / 2., 0.243 + 0.036 / 2.))
    );
}

#[test]
fn raid_cn_ocr_alpha_with_master_ap_and_weekly_hud_enters_only_the_verified_row() {
    use crate::commands::automation::cn_nav::{arbitrate_cn_modal_from_unified, CnModalDecision};
    let rows = frozen_alpha_frame();
    assert!(matches!(
        arbitrate_cn_modal_from_unified(None, &rows),
        CnModalDecision::None
    ));
    assert!(!raid_obscured(&rows));
    let point = Point::new(0.606 + 0.139 / 2., 0.243 + 0.036 / 2.);
    assert_eq!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::Target(point));
    let mut v = view("loading");
    v.rows = rows;
    let q = ActivityQuest {
        title: FROZEN_ALPHA.into(),
        storm_pods: 0,
        ..quest("raid")
    };
    assert!(matches!(
        RouteState::default().next(&v, &q, true),
        Ok(Action::EnterRow(p)) if p == point
    ));
}

#[test]
fn raid_cn_ocr_delta_gamma_beta_allows_scrolling_for_alpha_and_selecting_beta() {
    use crate::commands::automation::cn_nav::{arbitrate_cn_modal_from_unified, CnModalDecision};
    // The second capture supplied positions and scores. Reuse matching box sizes from frame 1.
    let rows = vec![
        raid_fragment("大蛇·冻土追忆战δ", 0.999, 0.606, 0.261, 0.139, 0.036),
        raid_fragment("等级100*★倾向", 0.883, 0.864, 0.263, 0.095, 0.043),
        raid_fragment("AP 40", 0.927, 0.612, 0.361, 0.051, 0.040),
        raid_fragment("大蛇·冻土追忆战γ", 0.999, 0.607, 0.522, 0.139, 0.036),
        raid_fragment("等级100**★倾问", 0.857, 0.864, 0.522, 0.095, 0.043),
        raid_fragment("AP 40", 0.941, 0.611, 0.619, 0.051, 0.040),
        raid_fragment("完里常任务77", 0.697, 0.380, 0.771, 0.074, 0.071),
        raid_fragment("大蛇·冻土追忆战β", 1., 0.606, 0.781, 0.139, 0.036),
        raid_fragment("等级110***倾问", 0.890, 0.864, 0.782, 0.095, 0.043),
        raid_fragment("剩余4日", 0.994, 0.387, 0.825, 0.065, 0.032),
        raid_fragment("AP 40", 0.946, 0.611, 0.881, 0.051, 0.040),
        raid_fragment("行动力72/1500/9", 0.965, 0.136, 0.914, 0.166, 0.042),
        raid_fragment("距离下一次回复剩余02:20", 0.999, 0.145, 0.960, 0.157, 0.039),
    ];
    assert!(matches!(
        arbitrate_cn_modal_from_unified(None, &rows),
        CnModalDecision::None
    ));
    assert!(!raid_obscured(&rows));
    assert!(matches!(
        raid_list(&rows, FROZEN_ALPHA, 40),
        RaidList::Siblings(_)
    ));
    assert_eq!(
        raid_list(&rows, FROZEN_BETA, 40),
        RaidList::Target(Point::new(0.606 + 0.139 / 2., 0.781 + 0.036 / 2.))
    );
    let mut v = view("loading");
    v.rows = rows;
    let q = ActivityQuest {
        title: FROZEN_ALPHA.into(),
        storm_pods: 0,
        ..quest("raid")
    };
    assert!(matches!(
        RouteState::default().next(&v, &q, true),
        Ok(Action::Scroll(_))
    ));
}

#[test]
fn raid_cn_ocr_split_levels_verify_beta_alpha_but_reject_swapped_titles() {
    let mut rows = vec![
        raid_fragment("大蛇·冻土追忆战β", 1., 0.606, 0.261, 0.139, 0.036),
        raid_fragment("等级110***倾问", 0.890, 0.864, 0.262, 0.095, 0.043),
        raid_fragment("AP 40", 0.946, 0.611, 0.361, 0.051, 0.040),
        raid_fragment("推荐", 1., 0.882, 0.503, 0.032, 0.032),
        raid_fragment("大蛇·冻土追忆战α", 1., 0.606, 0.522, 0.139, 0.036),
        raid_fragment("等级120**倾向", 0.899, 0.864, 0.525, 0.095, 0.043),
        raid_fragment("AP 40", 0.958, 0.611, 0.623, 0.051, 0.040),
    ];
    for title in [FROZEN_ALPHA, FROZEN_BETA] {
        assert!(matches!(raid_list(&rows, title, 40), RaidList::Target(_)));
    }
    rows[0].text = FROZEN_ALPHA.into();
    rows[4].text = FROZEN_BETA.into();
    assert_eq!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::Unreadable);
}

#[test]
fn raid_cn_ocr_noisy_stars_only_distinguish_equal_levels_with_an_exact_count() {
    let read = |order: &str, label: &str| {
        let mut rows = raid_rows(order);
        rows.push(raid_fragment(label, 0.857, 0.864, 0.152, 0.095, 0.043));
        raid_list(&rows, &rows[2].text, 40)
    };
    for (order, label) in [
        ("αβ", "等级120**倾向"),
        ("δγ", "等级100★★倾向"),
        ("γδ", "等级100**★倾问"),
        ("γδ", "推薦等級１００＊＊＊职阶"),
    ] {
        assert!(matches!(read(order, label), RaidList::Target(_)), "{label}");
    }
    assert_eq!(read("δγ", "等级100*★倾向"), RaidList::NeedsTierEvidence);
    for label in [
        "等级100**倾向",
        "等级187/190",
        "等级100***其他",
        "等级100***倾问2",
    ] {
        assert_eq!(read("γδ", label), RaidList::NeedsTierEvidence, "{label}");
    }
    for label in ["等级110**倾问", "等级100****", "等级100★★倾向"] {
        assert_eq!(read("γδ", label), RaidList::Unreadable, "{label}");
    }
}

fn raid_delta_gamma_rows(order: &str, lower_level: &str) -> Vec<OcrFragment> {
    let mut rows = raid_rows(order);
    rows.push(raid_fragment(
        "等级100*★倾向",
        0.883,
        0.864,
        0.152,
        0.095,
        0.043,
    ));
    rows.push(raid_fragment(
        lower_level,
        0.857,
        0.864,
        0.272,
        0.095,
        0.043,
    ));
    rows
}

#[test]
fn raid_cn_ocr_delta_gamma_three_stars_verify_only_the_matching_order() {
    let mut claimed = raid_delta_gamma_rows("δγ", "等级100**★倾问");
    let swapped = raid_delta_gamma_rows("γδ", "等级100**★倾问");
    for title in ["Ｍ光谱追忆战δ", "Ｍ光谱追忆战γ"] {
        assert!(matches!(
            raid_list(&claimed, title, 40),
            RaidList::Target(_)
        ));
        assert_eq!(raid_list(&swapped, title, 40), RaidList::Unreadable);
    }
    // Even after ruling out the swap, every reading must fit the claimed order.
    claimed.push(raid_fragment("等级100★★", 0.99, 0.864, 0.274, 0.095, 0.043));
    assert_eq!(
        raid_list(&claimed, "Ｍ光谱追忆战δ", 40),
        RaidList::Unreadable
    );
}

#[test]
fn raid_cn_ocr_delta_gamma_ambiguous_two_stars_only_allow_rereading_in_either_order() {
    for order in ["δγ", "γδ"] {
        let mut v = view("loading");
        v.rows = raid_delta_gamma_rows(order, "等级100*★倾问");
        for title in ["Ｍ光谱追忆战δ", "Ｍ光谱追忆战γ"] {
            let q = ActivityQuest {
                title: title.into(),
                storm_pods: 0,
                ..quest("raid")
            };
            assert_eq!(raid_list(&v.rows, title, 40), RaidList::NeedsTierEvidence);
            for enter in [false, true] {
                let mut route = RouteState::default();
                for _ in 0..2 {
                    assert!(matches!(route.next(&v, &q, enter), Ok(Action::Wait)));
                }
            }
        }
    }
}

#[test]
fn raid_cn_ocr_hud_text_is_never_taken_for_a_button() {
    for text in [
        "周常任务",
        "完里常任务77",
        "完常任务7I7",
        "完常任77",
        "完常任IT7",
        "完常任7IT7",
        "完成 2/7",
        "周常任务 完成 2/7",
        "剩余4小时",
        "完成217",
        "完成2l7",
        "完成2|7",
        "完成27",
        "已全部完成",
        "全部完成",
    ] {
        let badge = |x, y| raid_fragment(text, 1., x, y, 0.074, 0.04);
        assert!(!raid_obscured(&[badge(0.36, 0.72)]), "{text}");
        assert!(!raid_obscured(&[badge(0.38, 0.77)]), "{text}");
        assert!(!raid_obscured(&[badge(0.469, 0.86)]), "{text}");
        assert!(!raid_obscured(&[badge(0.35, 0.77)]), "{text}");
        assert!(!raid_obscured(&[badge(0.38, 0.71)]), "{text}");
    }
    let counter = |x, y| {
        [
            raid_fragment("行动力72/1500/9", 0.995, x, y, 0.166, 0.042),
            raid_fragment("完全回复剩余06:27:30", 0.998, x, y, 0.157, 0.039),
        ]
    };
    assert!(!raid_obscured(&counter(0.359, 0.88)));
    assert!(raid_obscured(&counter(0.36, 0.88)));
    assert!(raid_obscured(&counter(0.137, 0.879)));
}

#[test]
fn raid_countdown_missing_colons_is_ignored_only_in_the_master_hud() {
    for text in [
        "完全回复剩余062730",
        "完全回复剩余06:2730",
        "完全回复剩余0627:30",
        "距离下一次回复剩余0220",
    ] {
        // Keep an independent AP cue outside the HUD so filtering the
        // ordinary AP counter alone cannot make this test pass.
        let rows = |x, y| {
            [
                raid_fragment("行动力", 1., 0.3, 0.4, 0.12, 0.04),
                raid_fragment(text, 1., x, y, 0.157, 0.039),
            ]
        };
        assert!(!raid_obscured(&rows(0.145, 0.958)), "{text}");
        assert!(raid_obscured(&rows(0.36, 0.958)), "{text}");
        assert!(raid_obscured(&rows(0.145, 0.879)), "{text}");
    }
}

#[test]
fn raid_outer_map_plaques_allow_navigation_but_never_authorize_a_row_tap() {
    for (x, y) in [(0.29, 0.67), (0.385, 0.799), (0.385, 0.85)] {
        let plaque = |text: &str| raid_fragment(text, 0.99, x, y, 0.13, 0.04);
        for name in (1..=7)
            .map(|i| format!("Lostbelt-No.{i}"))
            .chain([
                "Lostbelt-NO_No.".into(),
                "Lostbelt No.1".into(),
                "Lostbelt-No1".into(),
                "lostbeltnono".into(),
                // Each of these stopped a user's run on v0.40.0 or v0.40.1.
                "第2部终章 开幕前夕".into(),
                "15406".into(),
                "麦哲伦·星路".into(),
            ])
        {
            let rows = [plaque(&name)];
            assert!(!raid_obscured(&rows), "{name}");
            assert_eq!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::Outside);
        }
        for text in ["未知按钮", "前往商店", "领取奖励"] {
            let rows = [plaque(text)];
            assert!(raid_obscured(&rows), "{text}");
            assert_eq!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::Unreadable);
        }
        let modal = [
            plaque("Lostbelt-No.1"),
            raid_fragment("使用圣晶石", 0.99, 0.4, 0.4, 0.2, 0.04),
        ];
        assert!(raid_obscured(&modal));
        assert_eq!(raid_list(&modal, FROZEN_ALPHA, 40), RaidList::Unreadable);
    }
}

#[test]
fn raid_cn_ocr_hud_exceptions_never_hide_modal_or_unknown_button_text() {
    for text in [
        "前往商店",
        "确认",
        "关闭",
        "取消",
        "重试",
        "使用",
        "未知按钮",
        "完成217使用",
        "确定",
        "使用圣晶石",
        "行动力回复",
        "是否续关",
        "复活",
        "周常任务确认",
        "剩余4日前往商店",
    ] {
        for (x, y) in [(0.380, 0.86), (0.330, 0.771), (0.440, 0.80), (0.380, 0.70)] {
            let mut rows = frozen_alpha_frame();
            rows.push(raid_fragment(text, 1., x, y, 0.074, 0.04));
            assert_eq!(
                raid_list(&rows, FROZEN_ALPHA, 40),
                RaidList::Unreadable,
                "{text} at {x},{y}"
            );
        }
    }
    for text in [
        "果实",
        "黄金果实",
        "使用圣晶石",
        "行动力回复",
        "行动力72/150回复",
    ] {
        let mut rows = frozen_alpha_frame();
        rows.push(raid_fragment(text, 1., 0.137, 0.915, 0.166, 0.042));
        assert_eq!(
            raid_list(&rows, FROZEN_ALPHA, 40),
            RaidList::Unreadable,
            "{text}"
        );
    }
    let mut rows = frozen_alpha_frame();
    rows.push(raid_fragment("行动力", 1., 0.30, 0.40, 0.12, 0.04));
    rows.push(raid_fragment("回复", 1., 0.30, 0.47, 0.12, 0.04));
    assert_eq!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::Unreadable);
}

#[test]
fn raid_obscured_reason_reports_the_same_veto_as_the_click_guard() {
    let clear = frozen_alpha_frame();
    assert_eq!(raid_obscured_reason(&clear), None);
    assert!(!raid_obscured(&clear));
    for text in [
        "完成217",
        "Lostbelt-No.1",
        "未知按钮",
        "确认",
        "重试",
        "行动力回复",
        "使用圣晶石",
        "是否续关",
        "通信错误",
    ] {
        let mut rows = clear.clone();
        rows.push(raid_fragment(text, 0.99, 0.385, 0.740, 0.064, 0.033));
        let reason = raid_obscured_reason(&rows);
        assert_eq!(reason.is_some(), raid_obscured(&rows), "{text}");
        assert_eq!(
            reason.is_none(),
            matches!(text, "完成217" | "Lostbelt-No.1")
        );
        if text == "未知按钮" {
            let detail = reason.unwrap();
            assert!(detail.contains(text) && detail.contains("0.385") && detail.contains("0.740"));
        }
    }
}

#[test]
fn raid_danger_and_unknown_dialog_veto_the_underlying_list() {
    for text in [
        "使用圣晶石",
        "行动力回复",
        "是否续关",
        "确认",
        "关闭",
        "取消",
        "复活",
    ] {
        let mut rows = raid_rows("α");
        rows.push(OcrFragment {
            text: text.into(),
            region: area(0.4, 0.72, 0.12, 0.04),
            ocr_confidence: 1.,
        });
        assert_eq!(raid_list(&rows, "Ｍ光谱追忆战α", 40), RaidList::Unreadable);
    }
    for text in ["已击退", "讨伐完成", "剩余 0", "决断战"] {
        let mut rows = raid_rows("α");
        rows[2].text = text.into();
        rows[3].text = "AP 26".into();
        assert_eq!(raid_list(&rows, "Ｍ光谱追忆战α", 40), RaidList::Unreadable);
        rows[2].text = format!("Ｍ·光谱 {text}");
        assert_eq!(raid_list(&rows, "Ｍ光谱追忆战α", 40), RaidList::Defeated);
    }
}

#[test]
fn raid_foreign_defeat_relocates_instead_of_stopping_target_tree() {
    let q = ActivityQuest {
        title: "大蛇·冻土 追忆战α".into(),
        storm_pods: 0,
        ..quest("raid")
    };
    let mut opened = view("loading");
    opened.rows = raid_rows("α");
    opened.rows[2].text = "大蛇·冻土 决断战".into();
    opened.rows[3].text = "AP 26".into();
    for submit in [false, true] {
        assert_eq!(
            RouteState::default().next(&opened, &q, submit).unwrap_err(),
            RAID_DEPLETED
        );
    }
    for other in ["Ｍ·光谱 决断战", "Ｍ·光谱 追忆战β", "Ｍ·光谱 已击退"] {
        let mut v = view("loading");
        v.rows = raid_rows("β");
        v.rows[2].text = other.into();
        v.rows[3].text = "AP 26".into();
        let mut status = v.rows[2].clone();
        status.text = "已击退".into();
        v.rows.push(status);
        assert_eq!(raid_preflight(&v, &q).unwrap(), RaidList::Outside);
        assert!(matches!(
            RouteState::default().next(&v, &q, true),
            Ok(Action::Wait)
        ));
        v.rows[2].text = "大蛇·冻土 追忆战β".into();
        assert_eq!(raid_preflight(&v, &q).unwrap(), RaidList::Defeated);
        v.rows[4].text = other.into();
        assert_eq!(raid_preflight(&v, &q).unwrap(), RaidList::Unreadable);
    }
}

#[test]
fn raid_two_visible_tiers_require_distinguishing_level_or_stars_and_reject_swap() {
    for (order, a, b) in [
        ("βα", "推荐 Lv.110★★★", "Lv.120★★★"),
        ("αβ", "推荐等级120", "推荐Ｌｖ．１１０"),
        ("εδ", "Lv.100★", "Lv.100★★"),
    ] {
        let mut rows = raid_rows(order);
        let title = rows[2].text.clone();
        assert_eq!(raid_list(&rows, &title, 40), RaidList::NeedsTierEvidence);
        let mut mixed = rows.clone();
        mixed.push(OcrFragment {
            text: "已击退".into(),
            region: area(0.62, 0.53, 0.18, 0.03),
            ocr_confidence: 0.99,
        });
        assert_eq!(raid_list(&mixed, &title, 40), RaidList::NeedsTierEvidence);
        for (i, label) in [(3, a), (5, b)] {
            let mut level = rows[i].clone();
            level.region.x = 0.78;
            level.text = label.into();
            rows.push(level);
        }
        assert!(matches!(raid_list(&rows, &title, 40), RaidList::Target(_)));
        let second = rows[4].text.clone();
        rows[4].text = title.clone();
        rows[2].text = second;
        assert_eq!(raid_list(&rows, &title, 40), RaidList::Unreadable);
    }
}

#[test]
fn raid_preflight_bypasses_map_only_for_verified_list_and_never_resubmits() {
    let q = ActivityQuest {
        title: "Ｍ·光谱 追忆战α".into(),
        storm_pods: 0,
        ..quest("raid")
    };
    let mut v = view("loading");
    assert_eq!(raid_preflight(&v, &q).unwrap(), RaidList::Outside);
    v.rows = raid_rows("βα");
    assert_eq!(raid_preflight(&v, &q).unwrap(), RaidList::NeedsTierEvidence);
    for submit in [false, true] {
        assert!(matches!(
            RouteState::default().next(&v, &q, submit).unwrap(),
            Action::Wait
        ));
    }
    v.rows = raid_rows("γβα");
    assert!(matches!(
        raid_preflight(&v, &q).unwrap(),
        RaidList::Target(_)
    ));
    v.support = true;
    assert!(raid_preflight(&v, &q).is_err());
    v.support = false;
    let mut sent = RouteState {
        sent: Some(Sent::Row),
        ..Default::default()
    };
    assert!(matches!(sent.next(&v, &q, true).unwrap(), Action::Wait));
    v.rows[7].text = "AP 26".into();
    assert_eq!(raid_preflight(&v, &q).unwrap(), RaidList::WrongAp);
    assert!(RouteState::default().next(&v, &q, true).is_err());
    for tiers in ["αα", "γαβ", "a"] {
        v.rows = raid_rows(tiers);
        assert_eq!(raid_preflight(&v, &q).unwrap(), RaidList::Unreadable);
    }
    v.rows = raid_rows("γβ");
    assert!(matches!(
        raid_preflight(&v, &q).unwrap(),
        RaidList::Siblings(_)
    ));
    v.rows = raid_rows("α");
    v.rows[1].text = "是否复活".into();
    assert_eq!(raid_preflight(&v, &q).unwrap(), RaidList::Unreadable);
}

#[test]
fn raid_weekly_badge_is_ignored_by_place_however_it_is_misread() {
    let bare = || {
        let mut rows = frozen_alpha_frame();
        rows.retain(|r| !(0.36..0.47).contains(&r.region.x));
        rows
    };
    // The first two stopped the owner's runs on 2026-12-24.
    for text in [
        "完周常任7",
        "完周常任77",
        "完眼常任行7",
        "完常任 I7",
        "一周常任务",
        "完成2X7",
        "未知文字",
        "5/7",
    ] {
        let mut rows = bare();
        rows.push(raid_fragment(text, 0.7, 0.377, 0.764, 0.079, 0.079));
        assert!(
            matches!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::Target(_)),
            "{text}: {:?}",
            raid_obscured_reason(&rows)
        );
    }
    for (text, x, y, w, h) in [
        // Text that leaves the badge on any side is judged as before.
        ("前往商店", 0.340, 0.800, 0.030, 0.030),
        ("前往商店", 0.386, 0.740, 0.030, 0.030),
        ("前往商店", 0.386, 0.800, 0.100, 0.040),
        ("前往商店", 0.386, 0.830, 0.030, 0.040),
    ] {
        let mut rows = bare();
        rows.push(raid_fragment(text, 1., x, y, w, h));
        assert_eq!(
            raid_list(&rows, FROZEN_ALPHA, 40),
            RaidList::Unreadable,
            "{text} at {x},{y}"
        );
    }
    // A dialog whose left button lies in the badge is caught by the rest of it.
    for (label, body) in [
        ("否", "是否确认执行？"),
        ("取消", "使用圣晶石"),
        ("关闭", "行动力回复"),
        ("未知按钮", "通信错误"),
    ] {
        let mut rows = bare();
        rows.push(raid_fragment(label, 1., 0.380, 0.780, 0.040, 0.040));
        assert!(matches!(
            raid_list(&rows, FROZEN_ALPHA, 40),
            RaidList::Target(_)
        ));
        rows.push(raid_fragment(body, 1., 0.36, 0.42, 0.28, 0.05));
        assert_eq!(raid_list(&rows, FROZEN_ALPHA, 40), RaidList::Unreadable, "{body}");
    }
}

#[test]
fn a_raid_can_leave_its_support_and_team_pages_but_not_under_a_dialog() {
    let back = Some(Point::new(0.08, 0.055));
    let mut support = view("support");
    support.rows.clear();
    support.leave = back;
    assert_eq!(raid_prebattle_leave(&support), back);
    support.leave = None;
    assert_eq!(raid_prebattle_leave(&support), None);

    let team = || {
        let mut v = view("terminal");
        v.leave = back;
        v.rows = vec![
            raid_fragment("返回", 1., 0.056, 0.025, 0.055, 0.061),
            raid_fragment("队伍确认", 1., 0.813, 0.001, 0.183, 0.093),
            raid_fragment("120级", 1., 0.346, 0.721, 0.05, 0.03),
            raid_fragment("确认", 1., 0.405, 0.907, 0.031, 0.039),
            raid_fragment("特效详情", 1., 0.390, 0.940, 0.065, 0.039),
        ];
        v
    };
    assert_eq!(raid_prebattle_leave(&team()), back);
    for dialog in ["确认", "取消", "是否执行", "行动力回复", "圣晶石"] {
        let mut v = team();
        v.rows.push(raid_fragment(dialog, 1., 0.45, 0.5, 0.1, 0.04));
        assert_eq!(raid_prebattle_leave(&v), None, "{dialog}");
    }
    // Any other page with a leave button keeps its existing handling.
    let mut other = team();
    other.rows.retain(|r| r.text != "队伍确认");
    assert_eq!(raid_prebattle_leave(&other), None);
}

#[test]
fn a_lancer_raid_list_showing_one_row_is_recognized_after_a_battle() {
    // The frame saved when a repeat stopped on 2026-12-24 17:50.
    let parsed: crate::screen::OcrRegionResult =
        serde_json::from_str(include_str!("../fixtures/activity/raid-lancer-return.json")).unwrap();
    assert!(matches!(
        raid_list(&parsed.fragments, "类星体·创世记 追忆战α", 40),
        RaidList::Target(p) if (p.y - 0.26).abs() < 0.02
    ));
    assert_eq!(raid_map_chrome(&parsed.fragments), (true, true));
}

#[test]
fn starting_a_raid_from_inside_a_battle_is_recognized() {
    let rows = |text| {
        serde_json::from_str::<crate::screen::OcrRegionResult>(text)
            .unwrap()
            .fragments
    };
    let battle = rows(include_str!("../fixtures/activity/raid-battle-page.json"));
    assert!(in_battle(&battle));
    assert!(raid_obscured(&battle), "a battle page is never tapped as a list");
    assert!(!in_battle(&rows(include_str!(
        "../fixtures/activity/raid-lancer-return.json"
    ))));
    // One label alone, or the words elsewhere on a page, prove nothing.
    assert!(!in_battle(&[raid_fragment("战斗场次", 1., 0.61, 0.013, 0.08, 0.04)]));
    assert!(!in_battle(&[
        raid_fragment("战斗场次", 1., 0.2, 0.4, 0.08, 0.04),
        raid_fragment("回合数", 1., 0.2, 0.5, 0.08, 0.04),
    ]));
}

#[test]
fn an_interrupted_entry_never_passes_on_a_refill_dialog() {
    let receipt = Receipt {
        quest_id: 700,
        serial: "device".into(),
        sent: Sent::Row,
        ap: Some(40),
        storm_pods: Some(0),
    };
    for (follows, prior, passes) in [
        (true, None, true),
        (true, Some(&receipt), false),
        (false, None, false),
    ] {
        assert_eq!(may_hand_over_refill(follows, prior), passes);
        let outcome = classify_sent_screen(
            Screen::APRecovery,
            may_hand_over_refill(follows, prior),
            Sent::Row,
            0,
        );
        assert_eq!(outcome == SentScreenOutcome::HandoffApRecovery, passes);
    }
}
