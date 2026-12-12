// Materials: kept in the parent test module to preserve test names and access.

#[test]
fn bomb_policy_uses_first_safe_candidate_from_game_sorted_order() {
    let cells = vec![
        ce_cell(44, 50, 1, 4, true, "bomb-a"),
        ce_cell(49, 50, 1, 4, false, "unlocked"),
        ce_cell(11, 55, 2, 4, true, "two-star"),
        ce_cell(46, 50, 1, 4, true, "bomb-b"),
        ce_cell(50, 50, 1, 4, true, "finished"),
    ];

    let selected = choose_incomplete_bomb(&cells).unwrap();
    assert_eq!(selected.level, Some(44));
    assert_eq!(selected.art_fingerprint, "bomb-a");
    assert!(!is_incomplete_locked_bomb(&cells[1]));
    assert!(!is_incomplete_locked_bomb(&cells[2]));
    assert!(!is_incomplete_locked_bomb(&cells[4]));
    assert!(is_complete_locked_bomb(&cells[4]));
}

#[test]
fn packet_policy_requires_two_unlocked_one_star_base_copies() {
    let cells = vec![
        ce_cell(1, 10, 1, 0, false, "single"),
        ce_cell(1, 10, 1, 0, false, "pair"),
        ce_cell(1, 10, 1, 0, false, "pair"),
        ce_cell(1, 15, 2, 0, false, "two-star"),
        ce_cell(1, 10, 1, 0, true, "locked-pair"),
        ce_cell(1, 10, 1, 0, false, "locked-pair"),
    ];

    let selected = choose_packet_base(&cells).unwrap();
    assert_eq!(selected.art_fingerprint, "pair");
    assert!(is_raw_food(&cells[0]));
    assert!(is_raw_food(&cells[3]));
    assert!(!is_raw_food(&cells[4]));
    assert!(is_packet(&ce_cell(8, 20, 1, 1, false, "packet")));
    assert!(is_packet(&ce_cell(13, 50, 1, 4, false, "packet-mlb")));
    assert!(is_packet(&ce_cell(11, 30, 1, 2, false, "packet-two-break")));
    assert!(!is_packet(&ce_cell(8, 20, 1, 1, true, "locked")));
    assert!(!is_packet(&ce_cell(10, 10, 1, 0, false, "raw")));
}

#[test]
fn bomb_base_policy_requires_five_unlocked_same_art_copies() {
    let near_fingerprints = [
        "353555d353535656",
        "3535555353535656",
        "353555535b535656",
        "3535555353535656",
        "353555d353535656",
    ];
    let mut cells = near_fingerprints[..4]
        .iter()
        .map(|fingerprint| ce_cell(1, 10, 1, 0, false, fingerprint))
        .collect::<Vec<_>>();
    assert!(choose_bomb_base(&cells).is_none());

    cells.push(ce_cell(1, 10, 1, 0, false, near_fingerprints[4]));
    let selected = choose_bomb_base(&cells).unwrap();
    assert!(same_art_fingerprint(
        &selected.art_fingerprint,
        near_fingerprints[2]
    ));
    assert!(!same_art_fingerprint(
        &selected.art_fingerprint,
        "ffffffffffffffff"
    ));

    let mut locked = ce_cell(1, 10, 1, 0, true, "base");
    locked.row = 2;
    locked.col = 3;
    assert!(!is_verified_locked_bomb_base(&locked, Some(2), Some(3)));
    let mut finished = ce_cell(6, 50, 1, 4, true, "base");
    finished.row = 2;
    finished.col = 3;
    assert!(is_verified_locked_bomb_base(&finished, Some(2), Some(3)));
    assert!(!is_verified_locked_bomb_base(&finished, Some(2), Some(4)));
}

#[test]
fn packet_material_plan_selects_exactly_one_same_copy_and_nothing_else() {
    let mut same = ce_cell(1, 10, 1, 0, false, "packet");
    same.same_as_target = true;
    same.same_as_target_score = 0.06;
    let other_one = ce_cell(1, 10, 1, 0, false, "other-one");
    let other_two = ce_cell(1, 15, 2, 0, false, "other-two");
    let locked = ce_cell(1, 10, 1, 0, true, "locked");

    let without_same = [&other_one, &other_two, &locked];
    let planned = plan_packet_materials(&without_same, false);
    assert!(planned.is_empty());

    let with_same = [&other_one, &same, &other_two, &locked];
    let planned = plan_packet_materials(&with_same, false);
    assert_eq!(
        planned
            .iter()
            .map(|cell| cell.art_fingerprint.as_str())
            .collect::<Vec<_>>(),
        vec!["packet"]
    );
    assert!(plan_packet_materials(&with_same, true).is_empty());
}

#[test]
fn packet_feed_plan_matches_the_created_fingerprint_multiset() {
    let cells = vec![
        ce_cell(20, 20, 1, 1, false, "packet-a"),
        ce_cell(18, 20, 1, 1, false, "packet-a"),
        ce_cell(20, 20, 1, 1, false, "unrelated"),
        ce_cell(20, 20, 1, 1, true, "packet-b"),
        ce_cell(19, 20, 1, 1, false, "packet-b"),
    ];
    let wanted = vec![
        "packet-a".to_string(),
        "packet-a".to_string(),
        "packet-b".to_string(),
    ];

    let cell_refs = cells.iter().collect::<Vec<_>>();
    let planned = plan_packet_feed(&cell_refs, &wanted);
    assert_eq!(
        planned
            .iter()
            .map(|cell| cell.art_fingerprint.as_str())
            .collect::<Vec<_>>(),
        vec!["packet-a", "packet-a", "packet-b"]
    );
}

#[test]
fn inventory_packet_feed_accepts_only_unlocked_upgraded_one_star_cards() {
    let cells = vec![
        ce_cell(15, 20, 1, 1, false, "one-break"),
        ce_cell(12, 30, 1, 2, false, "two-break"),
        ce_cell(1, 10, 1, 0, false, "raw"),
        ce_cell(15, 20, 1, 1, true, "locked"),
        ce_cell(15, 25, 2, 1, false, "two-star"),
    ];
    let refs = cells.iter().collect::<Vec<_>>();
    let planned = plan_inventory_packet_feed(&refs);

    assert_eq!(
        planned
            .iter()
            .map(|cell| cell.art_fingerprint.as_str())
            .collect::<Vec<_>>(),
        vec!["one-break", "two-break"]
    );
    assert!(inventory_feed_ready_at_bottom(true, 2, true));
    assert!(!inventory_feed_ready_at_bottom(true, 0, true));
    assert!(!inventory_feed_ready_at_bottom(false, 2, true));
    assert_eq!(
        packet_base_exhaustion_action(0),
        PacketBaseExhaustionAction::ReturnToCurrentBomb
    );
    assert_eq!(
        packet_base_exhaustion_action(1),
        PacketBaseExhaustionAction::ReselectBomb
    );
    assert!(target_selection_descending(StrategyStage::SelectBomb));
    assert!(target_selection_descending(
        StrategyStage::SelectBombForTransfer
    ));
    assert!(!target_selection_descending(
        StrategyStage::SelectPacketBase
    ));
    assert!(!material_selection_descending(
        StrategyStage::BombSelectedForFeed
    ));
    assert_eq!(
        material_batch_click_limit(StrategyStage::PacketSelected, 0, 1),
        1
    );
    assert_eq!(
        material_batch_click_limit(StrategyStage::BombSelectedForFeed, 0, 20),
        20
    );
    assert_eq!(
        material_batch_click_limit(StrategyStage::BombSelectedForFeed, 14, 20),
        6
    );
}
