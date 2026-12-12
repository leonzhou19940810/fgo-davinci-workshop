// Recognition: kept in the parent test module to preserve test names and access.

#[test]
fn classifies_main_status_combinations() {
    for (extra, selected, ready) in [
        (vec!["element_enhancement_new"], false, false),
        (vec![], true, false),
        (
            vec!["element_enhancement_new", "button_enhancement_ready"],
            false,
            true,
        ),
        (vec!["button_enhancement_ready"], true, true),
    ] {
        let mut keys = vec!["icon_enhancement_result", "element_enhancement_ce_stripe"];
        keys.extend(extra);
        assert_eq!(
            classify_screen(&ProbeSnapshot::from_keys(&keys)),
            Screen::Main {
                target_selected: selected,
                ready,
            }
        );
    }
}

#[test]
fn level_max_requires_both_ocr_fragments_and_an_allowed_stage() {
    assert!(material_level_max_text_detected(
        "等级达到\n等级达到\n最大值\n最大值"
    ));
    assert!(!material_level_max_text_detected("等级1/15\n等级提升"));
    assert!(!material_accepts_level_max(StrategyStage::PacketSelected));
    assert!(material_accepts_level_max(
        StrategyStage::BombSelectedForFeed
    ));
    assert!(!material_accepts_level_max(StrategyStage::BombBaseSelected));
}

#[test]
fn distinguishes_target_material_and_dialog_states() {
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "button_enhancement_ce_select_ce_mark",
            "button_enhancement_ce_lock_mode_active",
        ])),
        Screen::CraftEssenceLockMode
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "button_enhancement_ce_select_ce_mark"
        ])),
        Screen::CraftEssenceSelect { descending: false }
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "button_enhancement_ce_select_ce_mark",
            "button_enhancement_ce_clean_all_select"
        ])),
        Screen::MaterialSelect
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "button_enhancement_ce_select_ce_mark",
            "dialog_enhancement_ce_filter",
            "button_enhancement_ce_filter_init"
        ])),
        Screen::FilterDialog
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "button_enhancement_ce_select_ce_mark",
            "dialog_enhancement_ce_order"
        ])),
        Screen::OrderDialog
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "icon_enhancement_result",
            "element_enhancement_ce_stripe",
            "dialog_enhancement_ce_recommend_material",
            "dialog_enhancement_ce_recommend_empty"
        ])),
        Screen::RecommendMaterialEmptyDialog
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "icon_enhancement_result",
            "element_enhancement_ce_stripe",
            "dialog_enhancement_ce_recommend_material"
        ])),
        Screen::RecommendMaterialDialog
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "icon_enhancement_result",
            "element_enhancement_ce_stripe",
            "button_enhancement_ready",
            "dialog_enhancement_ce_confirm",
            "dialog_enhancement_ce_enhanced_material_warning"
        ])),
        Screen::EnhancedMaterialWarningDialog
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "icon_enhancement_result",
            "element_enhancement_ce_stripe",
            "button_enhancement_ready",
            "dialog_enhancement_ce_confirm"
        ])),
        Screen::EnhancementConfirmDialog
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "icon_enhancement_result",
            "element_enhancement_ce_stripe",
            "dialog_enhancement_ce_confirm_compact"
        ])),
        Screen::EnhancementConfirmDialog
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "icon_enhancement_result",
            "element_enhancement_ce_stripe",
            "text_exp_overflow",
            "element_enhancement_ce_success"
        ])),
        Screen::ExpOverflowDialog
    );
    assert_eq!(
        classify_screen(&ProbeSnapshot::from_keys(&[
            "icon_enhancement_result",
            "element_enhancement_ce_stripe",
            "element_enhancement_ce_success"
        ])),
        Screen::EnhancementSuccess
    );
}
