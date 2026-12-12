// Diagnostics: kept in the parent test module to preserve test names and access.

#[test]
fn mystic_code_item_uses_one_size_relative_to_the_cv_frame() {
    use super::prebattle::mystic_code_item_template_size;

    assert_eq!(mystic_code_item_template_size(1920, 1080), (84, 84));
    assert_eq!(mystic_code_item_template_size(2560, 1440), (112, 112));
    assert_eq!(mystic_code_item_template_size(1280, 720), (56, 56));
}

#[test]
fn unknown_screen_wait_message_includes_localized_server() {
    assert_eq!(
        super::engine::unknown_screen_wait_message(Server::Cn, 1, 75),
        "等待识别画面[国服]... (1/75)"
    );
    assert_eq!(
        super::engine::unknown_screen_wait_message(Server::Jp, 2, 75),
        "等待识别画面[日服]... (2/75)"
    );
}

#[test]
fn shadow_battle_model_digit_log_orders_turn_and_all_gauge_positions() {
    let mut third = np_slot(2, false);
    third.gauge_digit_model_labels = Some(vec!["未识别".into(), "9".into(), "0".into()]);
    third.turn_count_model_label = Some("4".into());
    let mut first = np_slot(0, false);
    first.gauge_digit_model_labels = Some(vec!["1".into(), "0".into(), "0".into()]);
    first.turn_count_model_label = Some("4".into());
    let mut second = np_slot(1, false);
    second.gauge_digit_model_labels = Some(vec!["未识别".into(), "6".into(), "0".into()]);
    second.turn_count_model_label = Some("4".into());

    assert_eq!(
        diagnostics::format_shadow_battle_model_digits(&[third, first, second]).as_deref(),
        Some(
            "影子模式数字验证：回合=4；宝具1[百=1 十=0 个=0]；宝具2[百=未识别 十=6 个=0]；宝具3[百=未识别 十=9 个=0]"
        )
    );
}

#[test]
fn battle_before_attack_capture_path_records_context_as_png() {
    let root = PathBuf::from("/tmp/mash-app-data");
    let timestamp = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_781_234_567_890);

    assert_eq!(
        diagnostics::battle_before_attack_screenshot_dir_in_root(&root, Server::Cn),
        root.join("debug").join("battle-before-attack").join("cn")
    );
    assert_eq!(
        diagnostics::battle_before_attack_screenshot_dir_in_root(&root, Server::Jp),
        root.join("debug").join("battle-before-attack").join("jp")
    );
    assert_eq!(
        diagnostics::battle_before_attack_screenshot_filename(timestamp, Server::Cn, 2, 1, 3),
        "battle-before-attack-cn-1781234567890-run0003-scene02-turn04.png"
    );
}

#[test]
fn unknown_element_error_helper_matches_exact_lookup() {
    assert!(is_unknown_element_error(
        "unknown element: SupportSelect.dialog_refresh_support",
        "SupportSelect",
        "dialog_refresh_support",
    ));
    assert!(!is_unknown_element_error(
        "unknown element: SupportSelect.support_scroll_end",
        "SupportSelect",
        "dialog_refresh_support",
    ));
}

#[test]
fn classify_skill_use_dialog_luma_separates_confirm_and_already_used() {
    assert_eq!(
        classify_skill_use_dialog_luma(236.0, 210.0),
        SkillUseDialogState::Confirm
    );
    assert_eq!(
        classify_skill_use_dialog_luma(182.0, 210.0),
        SkillUseDialogState::AlreadyUsed
    );
}

#[test]
fn debug_coordinates_include_all_enemy_targets() {
    let coords = debug_coordinates();
    let group = coords
        .groups
        .iter()
        .find(|group| group.id == "enemyTargets")
        .expect("enemy target coordinate group");

    let labels: Vec<&str> = group
        .points
        .iter()
        .map(|point| point.label.as_str())
        .collect();
    assert_eq!(
        labels,
        vec!["Enemy1", "Enemy2", "Enemy3", "Enemy4", "Enemy5", "Enemy6"]
    );
}
