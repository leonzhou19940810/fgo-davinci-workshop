// Battle results: kept in the parent test module to preserve test names and access.

#[test]
fn five_star_ce_drop_regions_cover_first_two_loot_rows() {
    let regions = runner::five_star_ce_drop_regions();

    assert_eq!(regions.len(), 14);
    assert!((regions[0].x - 0.160_934_895_833_333_34).abs() < 0.000_001);
    assert!((regions[0].y - 0.253_683_333_333_333_3).abs() < 0.000_001);
    assert!((regions[0].w - 0.050_518_75).abs() < 0.000_001);
    assert!((regions[0].h - 0.028_740_740_740_740_74).abs() < 0.000_001);
    assert!((regions[1].x - 0.268_226_562_5).abs() < 0.000_001);
    assert!((regions[7].y - 0.450_905_555_555_555_56).abs() < 0.000_001);
}

#[test]
fn five_star_ce_template_size_uses_stream_frame_dimensions() {
    assert_eq!(runner::five_star_ce_template_size(1920, 1080), (88, 20));
    assert_eq!(runner::five_star_ce_template_size(2560, 1440), (117, 27));
}

#[test]
fn five_star_ce_drop_stop_action_uses_cumulative_total() {
    let (total, action) = runner::five_star_ce_drop_stop_action(1, 1, 3);
    assert_eq!(total, 2);
    assert_eq!(action, runner::FiveStarCeDropStopAction::Continue);

    let (total, action) = runner::five_star_ce_drop_stop_action(total, 1, 3);
    assert_eq!(total, 3);
    assert_eq!(action, runner::FiveStarCeDropStopAction::Stop);
}

#[test]
fn battle_result_loot_screenshot_path_uses_debug_directory_and_sortable_name() {
    let root = PathBuf::from("/tmp/mash-app-data");
    let dir = runner::battle_result_loot_screenshot_dir_in_root(&root);
    let filename = runner::battle_result_loot_screenshot_filename(
        std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_781_234_567_890),
        2,
    );

    assert_eq!(dir, root.join("debug").join("loot-screenshots"));
    assert_eq!(filename, "loot-1781234567890-run0003.jpg");
}
