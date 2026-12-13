// Result screens: kept in the parent test module to preserve test names and access.

#[test]
fn bond_result_stop_action_ignores_normal_bond_page() {
    assert_eq!(
        bond_result_stop_action(true, None, false, false),
        BondResultStopAction::Continue
    );
    assert_eq!(
        bond_result_stop_action(false, None, true, true),
        BondResultStopAction::Continue
    );
}

#[test]
fn bond_result_stop_action_stops_on_any_level_up_when_enabled() {
    assert_eq!(
        bond_result_stop_action(true, None, true, false),
        BondResultStopAction::StopOnLevelUp
    );
}

#[test]
fn bond_result_stop_action_stops_on_max_level_threshold() {
    let below = bond_level_read(Some(9));
    let max = bond_level_read(Some(10));
    let above = bond_level_read(Some(11));

    assert_eq!(
        bond_result_stop_action(true, Some(&below), false, true),
        BondResultStopAction::Continue
    );
    assert_eq!(
        bond_result_stop_action(true, Some(&max), false, true),
        BondResultStopAction::StopOnMaxLevel
    );
    assert_eq!(
        bond_result_stop_action(true, Some(&above), false, true),
        BondResultStopAction::StopOnMaxLevel
    );
}

#[test]
fn bond_result_stop_action_continues_when_max_level_read_fails() {
    let failed = bond_level_read(None);

    assert_eq!(
        bond_result_stop_action(true, Some(&failed), false, true),
        BondResultStopAction::Continue
    );
    assert_eq!(
        bond_result_stop_action(true, None, false, true),
        BondResultStopAction::Continue
    );
}

#[test]
fn battle_result_popup_skip_only_applies_to_result_screens() {
    assert!(is_battle_result_screen(Screen::BattleResultBond));
    assert!(is_battle_result_screen(Screen::BattleResultExp));
    assert!(is_battle_result_screen(Screen::BattleResultLoot));
    assert!(is_battle_result_screen(Screen::BattleResultFriendRequest));
    assert!(is_battle_result_screen(Screen::BattleResultContinue));

    assert!(!is_battle_result_screen(Screen::Battle));
    assert!(!is_battle_result_screen(Screen::Attack));
    assert!(!is_battle_result_screen(Screen::SupportSelect));
    assert!(!is_battle_result_screen(Screen::APRecovery));
    assert!(!is_battle_result_screen(Screen::Unknown));
}

#[test]
fn bond_level_up_screenshot_path_uses_dedicated_directory_and_sortable_name() {
    let root = PathBuf::from("/tmp/mash-app-test");
    let timestamp = std::time::UNIX_EPOCH + Duration::from_millis(12_345);

    assert_eq!(
        bond_level_up_screenshot_dir_in_root(&root),
        root.join("screenshots").join("bond-level-up")
    );
    assert_eq!(
        bond_level_up_screenshot_filename(timestamp, 2),
        "bond-level-up-0000000012345-run0003.jpg"
    );
}

#[test]
fn post_result_chapter_clear_unknown_timeout_covers_3d_map_reloads() {
    assert_eq!(
        engine::unknown_screen_timeout_for_context(100, true, true),
        engine::POST_RESULT_UNKNOWN_MIN_TIMEOUT_POLLS
    );
    assert_eq!(engine::unknown_screen_timeout_for_context(300, true, true), 300);
    assert_eq!(engine::unknown_screen_timeout_for_context(100, false, true), 100);
    assert_eq!(engine::unknown_screen_timeout_for_context(100, true, false), 100);
}
