// Configuration: kept in the parent test module to preserve test names and access.

#[test]
fn battle_run_progress_serializes_all_recovery_counts() {
    let mut usage = BattleRunApRecoveryUsage::default();
    for item in [
        ApRecoveryItem::Gold,
        ApRecoveryItem::Silver,
        ApRecoveryItem::Bronze,
        ApRecoveryItem::Copper,
        ApRecoveryItem::Rainbow,
    ] {
        usage.increment(item);
    }
    let value = serde_json::to_value(BattleRunProgressEvent {
        bond_observations: vec![],
        returned_to_map: false,
        raid_depleted: false,
        stop_reason: Some("行动力不足"),
        reached_settlement: true,
        ap_recovery_seen: true,
        story_ap_recovery: Some(StoryApRecoveryOutcome::ConsumedAndClosed),
        completed_runs: 15,
        max_runs: Some(30),
        ap_recovery_usage: usage,
    })
    .unwrap();

    assert!(value.get("reachedSettlement").is_none());
    assert!(value.get("apRecoverySeen").is_none());
    assert!(value.get("storyApRecovery").is_none());
    assert!(value.get("returnedToMap").is_none());
    assert!(value.get("raidDepleted").is_none());
    assert!(value.get("stopReason").is_none());
    assert_eq!(value["completedRuns"], 15);
    assert_eq!(value["maxRuns"], 30);
    for key in ["gold", "silver", "bronze", "copper", "rainbow"] {
        assert_eq!(value["apRecoveryUsage"][key], 1);
    }
}

#[test]
fn run_config_defaults_support_ce_to_none_when_field_missing() {
    let cfg: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    assert!(cfg.support_craft_essence_id.is_none());
    assert!(cfg.support_craft_essence_ids.is_empty());
    assert_eq!(
        cfg.support_ce_threshold,
        crate::commands::settings::SUPPORT_CE_THRESHOLD_DEFAULT
    );
    assert_eq!(
        cfg.support_ce_full_gate_threshold,
        crate::commands::settings::SUPPORT_CE_FULL_GATE_THRESHOLD_DEFAULT
    );
    assert_eq!(
        cfg.support_mlb_icon_threshold,
        crate::commands::settings::SUPPORT_ICON_THRESHOLD_DEFAULT
    );
    assert_eq!(
        cfg.support_bond_icon_threshold,
        crate::commands::settings::SUPPORT_ICON_THRESHOLD_DEFAULT
    );
    assert!(!cfg.stop_on_bond_level_up);
    assert!(!cfg.stop_on_bond_max_level);
    assert!(!cfg.auto_capture_bond_level_up);
    assert_eq!(cfg.support_craft_essence_mlb_required, true);
    assert_eq!(cfg.support_grand_mode, false);
    assert_eq!(cfg.support_grand_craft_essence_ids, [None; 3]);
    assert!(cfg
        .support_grand_craft_essence_id_lists
        .iter()
        .all(Vec::is_empty));
    assert_eq!(cfg.support_grand_craft_essence_mlb_required, [true; 3]);
    assert_eq!(cfg.support_grand_bond_ce_mode, SupportGrandBondCeMode::Any);
    assert!(cfg.grand_servants.is_empty());
    assert_eq!(
        cfg.grand_card_strategy.chain_priority,
        default_grand_chain_priority()
    );
    assert!(cfg.grand_card_strategy.custom_rules.is_empty());
    // Other defaults travel through the same path; sanity-check
    // them so legacy `projects.json` rows keep deserializing.
    assert!(cfg.support_servant_id.is_none());
    assert!(cfg.support_servant_variant_key.is_none());
    assert!(cfg.enable_extra_class_filter);
    assert!(!cfg.support_full_list_ocr_fallback);
    assert!(cfg.support_slot_index.is_none());
    assert!(cfg.support_servant_level_min.is_none());
    assert!(cfg.support_noble_phantasm_level_min.is_none());
    assert!(cfg.support_star_map_score_min.is_none());
    assert!(cfg.support_grand_star_map_score_min.is_none());
    assert_eq!(cfg.support_skill_level_mins, [None; 3]);
    assert_eq!(cfg.support_append_skill_level_mins, [None; 5]);
    assert_eq!(cfg.repeat_mission, false);
    assert_eq!(cfg.max_mission_runs, None);
    assert!(cfg.ap_recovery_items.is_empty());
    assert_eq!(cfg.ap_recovery_limits, ApRecoveryLimits::default());
    assert!(!cfg.verify_skill_activation);
    assert_eq!(
        cfg.unknown_screen_timeout_count,
        crate::commands::settings::UNKNOWN_SCREEN_TIMEOUT_COUNT_DEFAULT
    );
    assert!(!cfg.auto_capture_battle_before_attack);
    assert!(!cfg.auto_capture_battle_result_loot);
    assert!(!cfg.auto_capture_skill_use_probe);
    assert!(!cfg.auto_capture_unrecognized_critical_chance);
    assert!(!cfg.prefer_higher_critical_chance);
}

#[test]
fn run_config_round_trips_support_craft_essence_id() {
    let mut payload = minimal_run_config_json();
    payload["supportCraftEssenceId"] = serde_json::json!(1485);
    payload["supportCraftEssenceIds"] = serde_json::json!([1485, 1001]);
    payload["supportSlotIndex"] = serde_json::json!(5);
    payload["supportGrandMode"] = serde_json::json!(true);
    payload["supportGrandCraftEssenceIds"] = serde_json::json!([1001, null, 1003]);
    payload["supportGrandCraftEssenceIdLists"] =
        serde_json::json!([[1001, 1002], [], [1003, 1004]]);
    payload["supportCraftEssenceMlbRequired"] = serde_json::json!(false);
    payload["supportCeFullGateThreshold"] = serde_json::json!(0.55);
    payload["supportMlbIconThreshold"] = serde_json::json!(0.76);
    payload["supportBondIconThreshold"] = serde_json::json!(0.78);
    payload["verifySkillActivation"] = serde_json::json!(true);
    payload["supportGrandCraftEssenceMlbRequired"] = serde_json::json!([true, false, true]);
    payload["supportGrandBondCeMode"] = serde_json::json!("bondNp");
    payload["grandServants"] = serde_json::json!([
        { "slotIndex": 0, "npCard": "buster", "priority": "damage" },
        { "slotIndex": 2, "npCard": "auto", "priority": "np" }
    ]);
    let cfg: RunConfig = serde_json::from_value(payload).unwrap();
    assert_eq!(cfg.support_craft_essence_id, Some(1485));
    assert_eq!(cfg.support_craft_essence_ids, vec![1485, 1001]);
    assert_eq!(cfg.support_craft_essence_mlb_required, false);
    assert_eq!(cfg.support_ce_full_gate_threshold, 0.55);
    assert_eq!(cfg.support_mlb_icon_threshold, 0.76);
    assert_eq!(cfg.support_bond_icon_threshold, 0.78);
    assert!(cfg.verify_skill_activation);
    assert_eq!(cfg.support_slot_index, Some(5));
    assert_eq!(cfg.support_grand_mode, true);
    assert_eq!(
        cfg.support_grand_craft_essence_ids,
        [Some(1001), None, Some(1003)]
    );
    assert_eq!(
        cfg.support_grand_craft_essence_id_lists,
        [vec![1001, 1002], vec![], vec![1003, 1004]]
    );
    assert_eq!(
        cfg.support_grand_craft_essence_mlb_required,
        [true, false, true]
    );
    assert_eq!(
        cfg.support_grand_bond_ce_mode,
        SupportGrandBondCeMode::BondNp
    );
    assert_eq!(cfg.grand_servants.len(), 2);
    assert_eq!(cfg.grand_servants[0].slot_index, 0);
    assert_eq!(cfg.grand_servants[0].np_card, "buster");
    assert_eq!(cfg.grand_servants[1].priority, "np");

    // Re-serialize and confirm the field round-trips under the
    // camelCase rename rule applied to the whole struct.
    let json = serde_json::to_value(&cfg).unwrap();
    assert_eq!(json["supportCraftEssenceId"], serde_json::json!(1485));
    assert_eq!(
        json["supportCraftEssenceIds"],
        serde_json::json!([1485, 1001])
    );
    assert_eq!(json["supportSlotIndex"], serde_json::json!(5));
    assert_eq!(json["supportGrandMode"], serde_json::json!(true));
    assert_eq!(
        json["supportGrandCraftEssenceIds"],
        serde_json::json!([1001, null, 1003])
    );
    assert_eq!(
        json["supportGrandCraftEssenceIdLists"],
        serde_json::json!([[1001, 1002], [], [1003, 1004]])
    );
    assert_eq!(
        json["supportCraftEssenceMlbRequired"],
        serde_json::json!(false)
    );
    assert_eq!(
        json["supportGrandCraftEssenceMlbRequired"],
        serde_json::json!([true, false, true])
    );
    assert_eq!(json["supportGrandBondCeMode"], serde_json::json!("bondNp"));
    assert_eq!(
        json["grandServants"],
        serde_json::json!([
            { "memberId": null, "slotIndex": 0, "servantId": null, "isSupport": false, "npCard": "buster", "priority": "damage" },
            { "memberId": null, "slotIndex": 2, "servantId": null, "isSupport": false, "npCard": "auto", "priority": "np" }
        ])
    );
}

#[test]
fn ordinary_support_ce_ids_deduplicates_and_caps_the_allow_list() {
    let mut payload = minimal_run_config_json();
    payload["supportCraftEssenceId"] = serde_json::json!(99);
    payload["supportCraftEssenceIds"] = serde_json::json!([1, 2, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    let cfg: RunConfig = serde_json::from_value(payload).unwrap();

    assert_eq!(
        ordinary_support_ce_ids(&cfg),
        vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    );
}

#[test]
fn grand_support_ce_ids_caps_outer_slots_and_keeps_middle_slot_single() {
    let mut payload = minimal_run_config_json();
    payload["supportGrandCraftEssenceIds"] = serde_json::json!([99, 88, 77]);
    payload["supportGrandCraftEssenceIdLists"] =
        serde_json::json!([[1, 2, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11], [20, 21], [30, 31]]);
    let cfg: RunConfig = serde_json::from_value(payload).unwrap();

    assert_eq!(
        grand_support_ce_ids(&cfg, 0),
        vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    );
    assert_eq!(grand_support_ce_ids(&cfg, 1), vec![20]);
    assert_eq!(grand_support_ce_ids(&cfg, 2), vec![30, 31, 77]);
}

#[test]
fn run_config_round_trips_support_servant_id_and_repeat_flag() {
    let mut payload = minimal_run_config_json();
    payload["supportServantId"] = serde_json::json!(284);
    payload["supportServantVariantKey"] = serde_json::json!("284:2");
    payload["enableExtraClassFilter"] = serde_json::json!(false);
    payload["supportFullListOcrFallback"] = serde_json::json!(true);
    payload["supportNoblePhantasmLevelMin"] = serde_json::json!(2);
    payload["supportStarMapScoreMin"] = serde_json::json!(40);
    payload["supportGrandStarMapScoreMin"] = serde_json::json!(16);
    payload["supportSkillLevelMins"] = serde_json::json!([10, null, 9]);
    payload["supportAppendSkillLevelMins"] = serde_json::json!([null, 10, null, null, 6]);
    payload["repeatMission"] = serde_json::json!(true);
    payload["maxMissionRuns"] = serde_json::json!(3);
    payload["apRecoveryItems"] = serde_json::json!(["gold", "bronze"]);
    payload["apRecoveryLimits"] = serde_json::json!({
        "gold": 2,
        "bronze": null
    });
    let cfg: RunConfig = serde_json::from_value(payload).unwrap();
    assert_eq!(cfg.support_servant_id, Some(284));
    assert_eq!(cfg.support_servant_variant_key.as_deref(), Some("284:2"));
    assert!(!cfg.enable_extra_class_filter);
    assert!(cfg.support_full_list_ocr_fallback);
    assert_eq!(cfg.grand_class, GrandClass::Saber);
    assert_eq!(cfg.support_noble_phantasm_level_min, Some(2));
    assert_eq!(cfg.support_star_map_score_min, Some(40));
    assert_eq!(cfg.support_grand_star_map_score_min, Some(16));
    assert_eq!(cfg.support_skill_level_mins, [Some(10), None, Some(9)]);
    assert_eq!(
        cfg.support_append_skill_level_mins,
        [None, Some(10), None, None, Some(6)]
    );
    assert_eq!(cfg.repeat_mission, true);
    assert_eq!(cfg.max_mission_runs, Some(3));
    assert_eq!(
        cfg.ap_recovery_items,
        vec![ApRecoveryItem::Gold, ApRecoveryItem::Bronze]
    );
    assert_eq!(cfg.ap_recovery_limits.gold, Some(2));
    assert_eq!(cfg.ap_recovery_limits.bronze, None);
}

#[test]
fn run_config_round_trips_grand_class() {
    let mut payload = minimal_run_config_json();
    payload["grandClass"] = serde_json::json!("berserker");

    let cfg: RunConfig = serde_json::from_value(payload).unwrap();

    assert_eq!(cfg.grand_class, GrandClass::Berserker);
    let serialized = serde_json::to_value(&cfg).unwrap();
    assert_eq!(serialized["grandClass"], serde_json::json!("berserker"));
}

#[test]
fn run_config_round_trips_rider_grand_class() {
    let mut payload = minimal_run_config_json();
    payload["grandClass"] = serde_json::json!("rider");

    let cfg: RunConfig = serde_json::from_value(payload).unwrap();

    assert_eq!(cfg.grand_class, GrandClass::Rider);
    let serialized = serde_json::to_value(&cfg).unwrap();
    assert_eq!(serialized["grandClass"], serde_json::json!("rider"));
}

#[test]
fn run_config_round_trips_assassin_grand_class() {
    let mut payload = minimal_run_config_json();
    payload["grandClass"] = serde_json::json!("assassin");

    let cfg: RunConfig = serde_json::from_value(payload).unwrap();

    assert_eq!(cfg.grand_class, GrandClass::Assassin);
    let serialized = serde_json::to_value(&cfg).unwrap();
    assert_eq!(serialized["grandClass"], serde_json::json!("assassin"));
}

#[test]
fn run_config_round_trips_archer_grand_class() {
    let mut payload = minimal_run_config_json();
    payload["grandClass"] = serde_json::json!("archer");

    let cfg: RunConfig = serde_json::from_value(payload).unwrap();

    assert_eq!(cfg.grand_class, GrandClass::Archer);
    let serialized = serde_json::to_value(&cfg).unwrap();
    assert_eq!(serialized["grandClass"], serde_json::json!("archer"));
}

#[test]
fn run_config_round_trips_lancer_roles() {
    let mut payload = minimal_run_config_json();
    payload["grandClass"] = serde_json::json!("lancer");
    payload["grandServants"] = serde_json::json!([
        { "slotIndex": 0, "lancerRole": "single" },
        { "slotIndex": 1, "lancerRole": "aoe" }
    ]);

    let mut cfg: RunConfig = serde_json::from_value(payload).unwrap();
    assert_eq!(cfg.grand_class, GrandClass::Lancer);
    grand_strategy(cfg.grand_class).normalize_servants(&mut cfg.grand_servants);
    assert_eq!(cfg.grand_servants[0].role.as_deref(), Some("single"));
    assert_eq!(cfg.grand_servants[1].role.as_deref(), Some("aoe"));
    let serialized = serde_json::to_value(&cfg).unwrap();
    assert_eq!(serialized["grandServants"][0]["role"], "single");
    assert_eq!(serialized["grandServants"][1]["role"], "aoe");
    assert!(serialized["grandServants"][0].get("lancerRole").is_none());
}
#[test]
fn project_run_uses_saved_lineup_repeat_ap_and_stop_settings() {
    let mut project =
        crate::commands::projects::new_project("周回".into(), false, Default::default());
    project.slots.swap(0, 2);
    project.slots[1].servant_id = Some(9);
    project.support_servant_id = Some(9);
    project.slots[0].craft_essence_ids = vec![14, 15];
    project.slots[0].craft_essence_mlb_required = false;
    project.repeat_mode = Some(crate::ProjectRepeatMode::Count);
    project.repeat_count = Some(12);
    project.ap_recovery_items = vec![ApRecoveryItem::Gold, ApRecoveryItem::Rainbow];
    project.ap_recovery_limits.gold = Some(3);
    project.ap_recovery_limits.rainbow = Some(0);
    project.recognition_settings = Some(crate::ProjectRecognitionSettings {
        stop_on_five_star_ce_drop: Some(true),
        five_star_ce_drop_target_count: Some(2),
        ..Default::default()
    });

    let run = RunConfig::from_project(&project);
    assert_eq!(run.support_slot_index, Some(0));
    assert_eq!(run.support_servant_id, Some(9));
    assert_eq!(
        run.support_member_id.as_deref(),
        Some(project.slots[0].id.as_str())
    );
    assert_eq!(run.support_craft_essence_ids, vec![14, 15]);
    assert!(!run.support_craft_essence_mlb_required);
    assert_eq!(run.servant_selections.len(), 1);
    assert_eq!(
        run.servant_selections[0].member_id.as_deref(),
        Some(project.slots[1].id.as_str())
    );
    assert!(!run.repeat_mission);
    assert_eq!(run.max_mission_runs, Some(12));
    assert_eq!(run.ap_recovery_items, project.ap_recovery_items);
    assert_eq!(run.ap_recovery_limits.gold, Some(3));
    assert_eq!(run.ap_recovery_limits.rainbow, None);
    assert!(run.stop_on_five_star_ce_drop);
    assert_eq!(run.five_star_ce_drop_target_count, 2);
}

#[test]
fn ce_only_support_run_preserves_backline_equipment_filters() {
    for grand_mode in [false, true] {
        let mut project = crate::commands::projects::new_project(
            "礼装助战".into(),
            grand_mode,
            Default::default(),
        );
        project.slots.swap(2, 3);
        project.support_servant_id = Some(9);
        project.slots[0].servant_id = Some(9);
        project.slots[3].craft_essence_id = Some(14);
        project.slots[3].craft_essence_ids = vec![14, 15];
        project.slots[3].craft_essence_multi_select = true;
        project.slots[3].craft_essence_mlb_required = false;
        project.support_grand_craft_essence_ids = [Some(20), Some(191), Some(30)];
        project.support_grand_craft_essence_id_lists = [vec![20, 21], vec![191], vec![30]];
        project.support_grand_craft_essence_mlb_required = [false, true, true];
        project.support_grand_bond_ce_mode = crate::SupportGrandBondCeMode::BondNp;
        crate::commands::projects::clear_project_support_servant(&mut project);
        let run = RunConfig::from_project(&project);

        assert!(run.support_servant_id.is_none());
        assert!(run.support_servant_variant_key.is_none());
        assert_eq!(run.support_slot_index, Some(3));
        assert_eq!(
            run.support_member_id.as_deref(),
            Some(project.slots[3].id.as_str())
        );
        assert_eq!(ordinary_support_ce_ids(&run), vec![14, 15]);
        assert!(!run.support_craft_essence_mlb_required);
        assert_eq!(run.support_grand_mode, grand_mode);
        assert_eq!(grand_support_ce_ids(&run, 0), vec![20, 21]);
        assert_eq!(grand_support_ce_ids(&run, 1), vec![191]);
        assert_eq!(grand_support_ce_ids(&run, 2), vec![30]);
        assert_eq!(
            run.support_grand_craft_essence_mlb_required,
            [false, true, true]
        );
        assert!(matches!(
            run.support_grand_bond_ce_mode,
            SupportGrandBondCeMode::BondNp
        ));
        assert_eq!(run.servant_selections.len(), 1);
        assert_eq!(run.servant_selections[0].servant_id, 9);
    }
}

#[test]
fn project_run_respects_repeat_modes_and_legacy_repeat_flag() {
    use crate::ProjectRepeatMode::{Count, Infinite, Single};

    let mut project =
        crate::commands::projects::new_project("编队".into(), false, Default::default());
    for (mode, count, legacy_repeat, expected_repeat) in [
        (Some(Single), Some(12), true, false),
        (Some(Infinite), Some(12), false, true),
        (Some(Count), Some(0), true, false),
        (None, None, true, true),
        (None, None, false, false),
    ] {
        project.repeat_mode = mode;
        project.repeat_count = count;
        project.repeat_mission = legacy_repeat;
        let normalized = crate::commands::projects::normalize_project(project.clone());
        let run = RunConfig::from_project(&normalized);
        assert_eq!(run.repeat_mission, expected_repeat);
        assert_eq!(run.max_mission_runs, None);
    }
}

#[test]
fn story_push_battle_keeps_ap_recovery_evidence_across_frame_changes() {
    let mut progress = BattleRunProgressEvent::default();
    progress.observe_battle_screen(Screen::TeamConfirm);
    assert!(!progress.ap_recovery_seen);
    progress.observe_battle_screen(Screen::APRecovery);
    progress.observe_battle_screen(Screen::Unknown);
    assert!(progress.ap_recovery_seen);
    assert!(!progress.reached_settlement);
    assert_eq!(
        progress.ap_recovery_usage,
        BattleRunApRecoveryUsage::default()
    );
}

#[test]
fn story_editor_placeholders_start_overtime_unless_the_wave_has_real_commands() {
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.story_clear = true;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut runner = Runner::cancel_on_detection(config, &run);
    runner.scenes = crate::commands::projects::load_test_editor_waves();
    assert_eq!(runner.scenes.len(), 3);
    for wave in 0..2 {
        runner.battle.current_scene_index = wave;
        assert_eq!(runner.scenes[wave].turns.len(), 1);
        assert_eq!(runner.scenes[wave].turns[0].attack_priority.len(), 3);
        for index in 0..5 {
            runner.battle.current_turn_index = index;
            let offset = runner.story_overtime_offset();
            assert_eq!(offset, Some(index));
            assert_eq!(
                runner.config.story_cast_on_turn(index, offset),
                index % 2 == 0
            );
        }
    }

    let blank = runner.scenes[1].turns[0].clone();
    runner.scenes[1].turns.push(blank.clone());
    runner.battle.current_turn_index = 0;
    assert_eq!(runner.story_overtime_offset(), Some(0));
    runner.battle.current_scene_index = 2;
    assert!(runner.scenes[2].turns[0].preparation_actions.is_empty());
    assert_eq!(runner.scenes[2].turns[1].preparation_actions.len(), 1);
    for (index, expected) in [None, None, Some(0), Some(1)].into_iter().enumerate() {
        runner.battle.current_turn_index = index;
        let offset = runner.story_overtime_offset();
        assert_eq!(offset, expected);
        assert_eq!(runner.config.story_cast_on_turn(index, offset), index == 2);
    }
    runner.battle.current_scene_index = 1;
    runner.battle.current_turn_index = 0;
    let mut priority = blank.clone();
    priority.attack_priority[0].card = Some("buster".into());
    let mut critical = blank.clone();
    critical.attack_mode = AttackMode::Critical;
    let mut advanced = blank;
    advanced.advanced_card_strategy.avoid_adjacent_same_servant = true;
    for configured in [priority, critical, advanced] {
        runner.scenes[1].turns = vec![configured];
        assert_eq!(runner.story_overtime_offset(), None);
    }
}

#[test]
fn story_skills_start_on_the_first_unconfigured_turn_of_each_wave() {
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.story_clear = true;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut runner = Runner::cancel_on_detection(config, &run);
    let turn = || {
        let mut turn = normal_turn(vec![], vec![]);
        turn.enemy_target = Some("enemy_2".into());
        turn
    };
    runner.scenes = vec![
        normal_scene("one", vec![turn()]),
        normal_scene("two", vec![turn(), turn()]),
        normal_scene("empty", vec![]),
    ];
    for (wave, expected) in [
        (0, &[false, true, false, true][..]),
        (1, &[false, false, true, false, true]),
        (2, &[true, false, true]),
        (3, &[true, false, true]),
    ] {
        runner.battle.current_scene_index = wave;
        for (index, &cast) in expected.iter().enumerate() {
            runner.battle.current_turn_index = index;
            let offset = runner.story_overtime_offset();
            assert_eq!(
                runner.config.story_cast_on_turn(index, offset),
                cast,
                "wave {wave}, turn {index}"
            );
        }
    }
    runner.config.story_support_only = true;
    for index in 0..4 {
        runner.battle.current_turn_index = index;
        assert_eq!(runner.story_overtime_offset(), None);
        assert_eq!(
            runner.config.story_cast_on_turn(index, None),
            index % 2 == 0
        );
    }
}

#[test]
fn story_universal_auto_keeps_team_and_support_and_uses_np_first_every_turn() {
    let mut base: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    assert!(!base.story_universal_auto);
    assert!(base.story_auto_scenes().is_none());
    assert!(!base.story_cast_on_turn(0, None));
    base.story_universal_auto = true;
    assert!(
        !base.story_auto_battle(),
        "ordinary farming must not use the story switch"
    );
    base.story_clear = true;
    base.support_servant_id = Some(100100);
    base.support_class_filter = Some("caster".into());
    base.mystic_code_id = Some(200);
    base.servant_selections = vec![ServantSlotConfig {
        slot_index: 0,
        servant_id: 333,
        member_id: Some("own".into()),
    }];
    assert!(base.story_auto_battle());
    for turn in 0..6 {
        assert!(base.story_cast_on_turn(turn, turn.checked_sub(1)));
    }
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut runner = Runner::cancel_on_detection(base, &run);
    runner.scenes = runner.config.story_auto_scenes().unwrap();
    assert!(!runner.config.story_support_only);
    assert_eq!(runner.config.support_servant_id, Some(100100));
    assert_eq!(
        runner.config.support_class_filter.as_deref(),
        Some("caster")
    );
    assert_eq!(runner.config.mystic_code_id, Some(200));
    assert_eq!(runner.config.servant_selections[0].servant_id, 333);
    for wave in &runner.scenes {
        let turn = &wave.turns[0];
        assert!(turn.preparation_actions.is_empty() && turn.command_spell_actions.is_empty());
        assert_eq!(
            turn.attack_priority
                .iter()
                .filter_map(|c| c.card.as_deref())
                .collect::<Vec<_>>(),
            [
                "servant_1_np",
                "servant_2_np",
                "servant_3_np",
                "any_buster",
                "any_arts",
                "any_quick"
            ]
        );
    }
}

#[test]
fn support_requirements_of_the_team_reach_the_run() {
    let mut project =
        crate::commands::projects::new_project("助战".into(), false, Default::default());
    project.support_servant_id = Some(444);
    project.support_servant_variant_key = Some("444:1".into());
    project.support_star_map_score_min = Some(62);
    project.support_grand_star_map_score_min = Some(16);
    project.support_noble_phantasm_level_min = Some(2);
    project.support_skill_level_mins = [Some(10), None, Some(9)];
    project.support_append_skill_level_mins = [None, Some(10), None, None, Some(6)];
    let run = RunConfig::from_project(&crate::commands::projects::normalize_project(project));
    assert_eq!(run.support_servant_id, Some(444));
    assert_eq!(run.support_servant_variant_key.as_deref(), Some("444:1"));
    assert_eq!(run.support_star_map_score_min, Some(62));
    assert_eq!(run.support_grand_star_map_score_min, Some(16));
    assert_eq!(run.support_noble_phantasm_level_min, Some(2));
    assert_eq!(run.support_skill_level_mins, [Some(10), None, Some(9)]);
    assert_eq!(
        run.support_append_skill_level_mins,
        [None, Some(10), None, None, Some(6)]
    );
    assert!(!run.stop_on_five_star_ce_drop);
    assert_eq!(run.five_star_ce_drop_target_count, 1);
}
