// Ap recovery: kept in the parent test module to preserve test names and access.

#[test]
fn pending_ap_recovery_waits_for_a_recognized_closed_screen() {
    let item = ApRecoveryItem::Gold;
    assert_eq!(
        resolve_pending_ap_recovery_item(Some(item), Screen::Unknown),
        (Some(item), None)
    );
    assert_eq!(
        resolve_pending_ap_recovery_item(Some(item), Screen::TeamConfirm),
        (None, Some(item))
    );
}

#[test]
fn pending_ap_recovery_is_not_counted_when_the_dialog_remains_open() {
    assert_eq!(
        resolve_pending_ap_recovery_item(Some(ApRecoveryItem::Silver), Screen::APRecovery),
        (None, None)
    );
}

#[test]
fn battle_load_ap_recovery_releases_guard_and_allows_a_fresh_start() {
    let mut battle = BattleState::new();
    let at = Instant::now();
    battle.transition(BattleFlowEvent::QuestStartTapped {
        source: BattleLoadSource::TeamConfirm,
        at,
    });
    assert_eq!(
        battle.observe_battle_load(Screen::APRecovery, at + Duration::from_secs(1), 100),
        BattleLoadGate::NotWaiting
    );
    assert_eq!(battle.flow, BattleFlowState::PreBattle);
    assert_eq!(
        battle.observe_battle_load(Screen::TeamConfirm, at + Duration::from_secs(2), 100),
        BattleLoadGate::NotWaiting
    );
    let restarted_at = at + Duration::from_secs(3);
    assert!(
        battle
            .transition(BattleFlowEvent::QuestStartTapped {
                source: BattleLoadSource::TeamConfirm,
                at: restarted_at
            })
            .accepted
    );
    assert_eq!(
        battle.flow,
        BattleFlowState::AwaitingBattleLoad {
            source: BattleLoadSource::TeamConfirm,
            wait: BattleLoadWait::new(restarted_at)
        }
    );
}

#[test]
fn ap_recovery_drag_grabs_the_thumb_and_covers_its_full_travel() {
    // Measured on the CN top-of-list and CN/JP bottom-of-list screenshots.
    // The overlap is where the thumb can be grabbed from any scroll position.
    let thumb_overlap_x = 0.785..=0.800;
    let thumb_overlap_y = 0.380..=0.560;
    let thumb_travel = 0.225;
    let jitter_x = 6.0 / 1920.0;
    let jitter_y = 6.0 / 1080.0;
    let from = AP_RECOVERY_SCROLL_FROM;
    let to = AP_RECOVERY_SCROLL_TO;

    for point in [from, to] {
        assert!(thumb_overlap_x.contains(&(point.x - jitter_x)));
        assert!(thumb_overlap_x.contains(&(point.x + jitter_x)));
    }
    assert!(thumb_overlap_y.contains(&(from.y - jitter_y)));
    assert!(thumb_overlap_y.contains(&(from.y + jitter_y)));
    assert!(to.y - from.y - 2.0 * jitter_y >= thumb_travel);
}

#[test]
fn ap_recovery_template_maps_frontend_items_to_template_keys() {
    assert_eq!(
        ap_recovery_template(ApRecoveryItem::Rainbow),
        ApRecoveryTemplate {
            item: ApRecoveryItem::Rainbow,
            page: ApRecoveryPage::Top,
            label: "圣晶石",
            template_key: "items/item_saint_quartz",
        }
    );
    assert_eq!(
        ap_recovery_template(ApRecoveryItem::Bronze),
        ApRecoveryTemplate {
            item: ApRecoveryItem::Bronze,
            page: ApRecoveryPage::Bottom,
            label: "青铜苹果",
            template_key: "items/item_apple_bronzed_cobalt",
        }
    );
    assert_eq!(
        ap_recovery_template(ApRecoveryItem::Copper),
        ApRecoveryTemplate {
            item: ApRecoveryItem::Copper,
            page: ApRecoveryPage::Bottom,
            label: "赤铜苹果",
            template_key: "items/item_apple_bronze",
        }
    );
}

#[test]
fn ap_recovery_list_label_probes_keep_old_cn_template_and_add_new_one() {
    assert_eq!(
        ap_recovery_list_label_probes(Server::Cn),
        &[
            (AP_RECOVERY_LIST_LABEL_TEMPLATE, None),
            (
                AP_RECOVERY_LIST_LABEL_NEW_TEMPLATE,
                Some(AP_RECOVERY_LIST_LABEL_NEW_REFERENCE_WIDTH),
            ),
        ]
    );
    assert_eq!(
        ap_recovery_list_label_probes(Server::Jp),
        &[(AP_RECOVERY_LIST_LABEL_TEMPLATE, None)]
    );
}

#[test]
fn ap_recovery_order_visits_only_needed_pages_and_always_leaves_quartz_last() {
    use ApRecoveryItem::*;
    use ApRecoveryOrder::*;
    let down = Some((AP_RECOVERY_SCROLL_FROM, AP_RECOVERY_SCROLL_TO));
    let up = Some((AP_RECOVERY_SCROLL_TO, AP_RECOVERY_SCROLL_FROM));
    let plan = |items: &[ApRecoveryItem], order| {
        ap_recovery_plan(items, order)
            .into_iter()
            .map(|(t, gesture)| (t.item, gesture))
            .collect::<Vec<_>>()
    };
    let all = [Rainbow, Silver, Bronze, Gold, Copper];
    assert_eq!(
        plan(&all, LargeFirst),
        [
            (Gold, None),
            (Silver, None),
            (Bronze, down),
            (Copper, None),
            (Rainbow, up)
        ]
    );
    assert_eq!(
        plan(&all, SmallFirst),
        [
            (Copper, down),
            (Bronze, None),
            (Silver, up),
            (Gold, None),
            (Rainbow, None)
        ]
    );
    assert_eq!(
        plan(&[Gold, Silver], SmallFirst),
        [(Silver, None), (Gold, None)]
    );
    let limits = ApRecoveryLimits {
        copper: Some(1),
        bronze: Some(0),
        ..Default::default()
    };
    let usage = BattleRunApRecoveryUsage {
        copper: 1,
        ..Default::default()
    };
    let available = available_ap_recovery_items(&all, limits, &usage);
    assert_eq!(
        plan(&available, SmallFirst),
        [(Silver, None), (Gold, None), (Rainbow, None)]
    );
}

#[test]
fn ap_recovery_order_defaults_for_legacy_projects_and_run_payloads() {
    let project = crate::commands::projects::new_project("order".into(), false, Default::default());
    let mut value = serde_json::to_value(project).unwrap();
    value.as_object_mut().unwrap().remove("apRecoveryOrder");
    let mut project: crate::models::Project = serde_json::from_value(value).unwrap();
    assert_eq!(project.ap_recovery_order, ApRecoveryOrder::LargeFirst);
    project.ap_recovery_order = ApRecoveryOrder::SmallFirst;
    let config = RunConfig::from_project(&project);
    assert_eq!(
        serde_json::to_value(&config).unwrap()["apRecoveryOrder"],
        "smallFirst"
    );
    let legacy: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    assert_eq!(legacy.ap_recovery_order, ApRecoveryOrder::LargeFirst);
}

#[test]
fn ap_recovery_limits_skip_exhausted_items_and_keep_unlimited_items() {
    let configured = [
        ApRecoveryItem::Gold,
        ApRecoveryItem::Silver,
        ApRecoveryItem::Bronze,
    ];
    let limits = ApRecoveryLimits {
        gold: Some(2),
        silver: Some(1),
        bronze: None,
        ..Default::default()
    };
    let usage = BattleRunApRecoveryUsage {
        gold: 2,
        silver: 0,
        bronze: 20,
        ..Default::default()
    };

    assert_eq!(
        available_ap_recovery_items(&configured, limits, &usage),
        vec![ApRecoveryItem::Silver, ApRecoveryItem::Bronze]
    );
}

#[test]
fn ap_recovery_limits_report_no_candidate_after_every_cap_is_reached() {
    let configured = [ApRecoveryItem::Gold, ApRecoveryItem::Silver];
    let limits = ApRecoveryLimits {
        gold: Some(1),
        silver: Some(3),
        ..Default::default()
    };
    let usage = BattleRunApRecoveryUsage {
        gold: 1,
        silver: 3,
        ..Default::default()
    };

    assert!(available_ap_recovery_items(&configured, limits, &usage).is_empty());
}

#[test]
fn ap_recovery_defaults_to_one_second_before_confirmation() {
    let cfg: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    assert_eq!(cfg.ap_recovery_confirm_wait_ms, 1_000);
    let mut json = minimal_run_config_json();
    json["apRecoveryConfirmWaitMs"] = serde_json::json!(2_500);
    let cfg: RunConfig = serde_json::from_value(json).unwrap();
    assert_eq!(cfg.ap_recovery_confirm_wait_ms, 2_500);
    assert_eq!(AP_RECOVERY_TAP_SETTLE, Duration::from_millis(500));
}

#[test]
fn ap_recovery_confirmation_always_waits_at_least_500_ms() {
    for wait_ms in [0, 1, 499, 500] {
        assert_eq!(
            ap_recovery_confirm_wait_duration(wait_ms),
            Duration::from_millis(500)
        );
    }
    assert_eq!(
        ap_recovery_confirm_wait_duration(1_750),
        Duration::from_millis(1_750)
    );
}

#[test]
fn ap_recovery_confirm_point_uses_dialog_layout_for_each_item_group() {
    for item in [ApRecoveryItem::Rainbow, ApRecoveryItem::Gold] {
        let point = ap_recovery_confirm_point(item);
        approx(point.x, 0.66);
        approx(point.y, 0.78);
    }
    for item in [
        ApRecoveryItem::Silver,
        ApRecoveryItem::Bronze,
        ApRecoveryItem::Copper,
    ] {
        let point = ap_recovery_confirm_point(item);
        approx(point.x, 0.66);
        approx(point.y, 0.81);
    }
}

#[test]
fn ap_recovery_close_observation_yields_unknown_to_the_main_loop() {
    assert_eq!(
        classify_ap_recovery_close_observation(Screen::APRecovery),
        ApRecoveryCloseObservation::StillOpen
    );
    assert_eq!(
        classify_ap_recovery_close_observation(Screen::Unknown),
        ApRecoveryCloseObservation::Obscured
    );
    assert_eq!(
        classify_ap_recovery_close_observation(Screen::Battle),
        ApRecoveryCloseObservation::Closed
    );
}
