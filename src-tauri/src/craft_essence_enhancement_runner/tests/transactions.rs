// Transactions: kept in the parent test module to preserve test names and access.

#[test]
fn reconciles_material_counter_before_selecting_or_committing() {
    assert_eq!(
        material_counter_decision(0, 0, false),
        MaterialCounterDecision::Confirmed
    );
    assert_eq!(
        material_counter_decision(0, 17, false),
        MaterialCounterDecision::ClearAutomaticSelection
    );
    assert_eq!(
        material_counter_decision(5, 5, false),
        MaterialCounterDecision::Confirmed
    );
    assert_eq!(
        material_counter_decision(7, 6, true),
        MaterialCounterDecision::AcceptLevelMax
    );
    assert_eq!(
        material_counter_decision(7, 6, false),
        MaterialCounterDecision::Mismatch
    );
    assert_eq!(
        material_counter_decision(5, 17, true),
        MaterialCounterDecision::Mismatch
    );
}

#[test]
fn same_copy_selection_is_confirmed_only_after_the_page_counter_matches() {
    let mut pending = true;
    let mut selected = false;
    assert!(!confirm_pending_same_copy(
        MaterialCounterDecision::Mismatch,
        &mut pending,
        &mut selected,
    ));
    assert!(pending);
    assert!(!selected);

    assert!(confirm_pending_same_copy(
        MaterialCounterDecision::Confirmed,
        &mut pending,
        &mut selected,
    ));
    assert!(!pending);
    assert!(selected);

    let mut automatic_pending = true;
    let mut automatic_selected = false;
    assert!(!confirm_pending_same_copy(
        MaterialCounterDecision::ClearAutomaticSelection,
        &mut automatic_pending,
        &mut automatic_selected,
    ));
    assert!(!automatic_pending);
    assert!(!automatic_selected);
}

#[test]
fn material_commit_waits_for_the_same_copy_counter_confirmation_frame() {
    assert!(!material_selection_ready_to_commit(1, 1, true));
    assert!(material_selection_ready_to_commit(1, 1, false));
    assert!(!material_selection_ready_to_commit(0, 1, false));
    assert!(same_copy_counter_update_pending(true, 1, 0));
    assert!(!same_copy_counter_update_pending(true, 1, 1));
    assert!(!same_copy_counter_update_pending(false, 1, 0));
}

#[test]
fn packet_requires_one_break_enhancement_then_exactly_one_auto_feed_enhancement() {
    assert_eq!(
        next_packet_stage_after_enhancement(StrategyStage::PacketSelected, 0),
        Some(StrategyStage::PacketAutoFeedPending)
    );
    assert_eq!(
        next_packet_stage_after_enhancement(StrategyStage::PacketAutoFeedPending, 1),
        Some(StrategyStage::SelectPacketBase)
    );
    assert_eq!(
        next_packet_stage_after_enhancement(
            StrategyStage::PacketAutoFeedPending,
            usize::from(PACKET_BATCH_SIZE)
        ),
        Some(StrategyStage::SelectBombForTransfer)
    );
    assert_eq!(
        next_packet_stage_after_enhancement(StrategyStage::SelectPacketBase, 0),
        None
    );
    assert!(recommendation_needs_execution(
        false,
        Some(RecommendMaterialProfile::TwoStarOnly),
        RecommendMaterialProfile::TwoStarOnly
    ));
    assert!(!recommendation_needs_execution(
        true,
        Some(RecommendMaterialProfile::TwoStarOnly),
        RecommendMaterialProfile::TwoStarOnly
    ));
    assert!(recommendation_needs_execution(
        true,
        Some(RecommendMaterialProfile::TwoStarOnly),
        RecommendMaterialProfile::OneStarOnly
    ));
}

#[test]
fn enhancement_return_requires_leaving_main_before_accepting_main_again() {
    let main = Screen::Main {
        target_selected: true,
        ready: true,
    };
    assert_eq!(
        enhancement_return_action(main, false),
        EnhancementReturnAction::TapSkip {
            mark_left_main: false
        }
    );
    assert_eq!(
        enhancement_return_action(Screen::Unknown, false),
        EnhancementReturnAction::TapSkip {
            mark_left_main: true
        }
    );
    assert_eq!(
        enhancement_return_action(Screen::EnhancementSuccess, true),
        EnhancementReturnAction::TapSkip {
            mark_left_main: true
        }
    );
    assert_eq!(
        enhancement_return_action(Screen::ExpOverflowDialog, false),
        EnhancementReturnAction::CloseExpOverflow
    );
    assert_eq!(
        enhancement_return_action(main, true),
        EnhancementReturnAction::ObserveReturnedMain
    );
    assert_eq!(
        enhancement_return_action(Screen::EnhancementConfirmDialog, false),
        EnhancementReturnAction::WaitForConfirmationClose
    );
    assert_eq!(
        enhancement_return_action(Screen::RecommendMaterialDialog, true),
        EnhancementReturnAction::Unexpected
    );
    assert!(!enhancement_main_return_confirmed(1));
    assert!(enhancement_main_return_confirmed(2));
}

#[test]
fn post_enhancement_caps_cover_only_committed_stages() {
    assert_eq!(
        expected_post_enhancement_cap(StrategyStage::BombBaseSelected),
        Some(50)
    );
    assert_eq!(
        expected_post_enhancement_cap(StrategyStage::PacketSelected),
        Some(20)
    );
    assert_eq!(
        expected_post_enhancement_cap(StrategyStage::PacketAutoFeedPending),
        Some(20)
    );
    assert_eq!(
        expected_post_enhancement_cap(StrategyStage::BombSelectedForFeed),
        Some(50)
    );
    assert_eq!(
        expected_post_enhancement_cap(StrategyStage::FastAutoFeedPending),
        Some(50)
    );
    assert_eq!(
        expected_post_enhancement_cap(StrategyStage::SelectPacketBase),
        None
    );
    assert!(enhancement_confirm_can_arm(
        StrategyStage::PacketSelected,
        true
    ));
    assert!(enhancement_confirm_can_arm(
        StrategyStage::PacketAutoFeedPending,
        true
    ));
    assert!(enhancement_confirm_can_arm(
        StrategyStage::FastAutoFeedPending,
        true
    ));
    assert!(!enhancement_confirm_can_arm(
        StrategyStage::PacketSelected,
        false
    ));
    assert!(!enhancement_confirm_can_arm(
        StrategyStage::SelectPacketBase,
        true
    ));
}

#[test]
fn enhancement_completion_consumes_pending_stage_exactly_once() {
    let target = ReadCraftEssenceMainTargetResult {
        found: true,
        level: Some(12),
        level_cap: Some(20),
        text: "等级12/20".into(),
        region: None,
    };
    let mut pending = Some(StrategyStage::PacketSelected);
    assert_eq!(
        complete_pending_enhancement(&mut pending, &target),
        Ok(StrategyStage::PacketSelected)
    );
    assert_eq!(pending, None);
    assert_eq!(
        complete_pending_enhancement(&mut pending, &target),
        Err(EnhancementCompletionError::MissingPending)
    );
}

#[test]
fn fast_strategy_requires_a_readable_level_and_finishes_only_at_fifty() {
    let unreadable = ReadCraftEssenceMainTargetResult {
        found: false,
        level: None,
        level_cap: Some(50),
        text: "/50".into(),
        region: None,
    };
    let mut pending = Some(StrategyStage::FastAutoFeedPending);
    assert_eq!(
        complete_pending_enhancement(&mut pending, &unreadable),
        Err(EnhancementCompletionError::TargetUnreadable)
    );
    assert_eq!(pending, Some(StrategyStage::FastAutoFeedPending));

    let level_49 = ReadCraftEssenceMainTargetResult {
        found: true,
        level: Some(49),
        level_cap: Some(50),
        text: "等级49/50".into(),
        region: None,
    };
    let mut pending = Some(StrategyStage::FastAutoFeedPending);
    assert_eq!(
        complete_pending_enhancement(&mut pending, &level_49),
        Ok(StrategyStage::FastAutoFeedPending)
    );
    assert!(!fast_bomb_is_complete(&level_49));

    let level_50 = ReadCraftEssenceMainTargetResult {
        found: true,
        level: Some(50),
        level_cap: Some(50),
        text: "等级50/50".into(),
        region: None,
    };
    assert!(fast_bomb_is_complete(&level_50));
}

#[test]
fn packet_enhancement_completion_requires_level_cap_twenty() {
    let cap_ten = ReadCraftEssenceMainTargetResult {
        found: true,
        level: Some(10),
        level_cap: Some(10),
        text: "等级10/10".into(),
        region: None,
    };
    let cap_twenty = ReadCraftEssenceMainTargetResult {
        found: false,
        level: None,
        level_cap: Some(20),
        text: "31 120".into(),
        region: None,
    };
    let mut pending = Some(StrategyStage::PacketSelected);
    assert_eq!(
        complete_pending_enhancement(&mut pending, &cap_ten),
        Err(EnhancementCompletionError::CapMismatch {
            expected: 20,
            actual: Some(10),
        })
    );
    assert_eq!(pending, Some(StrategyStage::PacketSelected));
    let unreadable = ReadCraftEssenceMainTargetResult {
        found: false,
        level: None,
        level_cap: None,
        text: "garbled".into(),
        region: None,
    };
    assert_eq!(
        complete_pending_enhancement(&mut pending, &unreadable),
        Err(EnhancementCompletionError::TargetUnreadable)
    );
    assert_eq!(pending, Some(StrategyStage::PacketSelected));
    assert_eq!(
        complete_pending_enhancement(&mut pending, &cap_twenty),
        Ok(StrategyStage::PacketSelected)
    );
    assert_eq!(pending, None);

    for cap in [20, 30, 40, 50] {
        let auto_result = ReadCraftEssenceMainTargetResult {
            found: true,
            level: Some(13),
            level_cap: Some(cap),
            text: format!("等级13/{cap}"),
            region: None,
        };
        let mut auto_pending = Some(StrategyStage::PacketAutoFeedPending);
        assert_eq!(
            complete_pending_enhancement(&mut auto_pending, &auto_result),
            Ok(StrategyStage::PacketAutoFeedPending)
        );
        assert_eq!(auto_pending, None);
    }

    let mut invalid_auto_pending = Some(StrategyStage::PacketAutoFeedPending);
    assert_eq!(
        complete_pending_enhancement(&mut invalid_auto_pending, &cap_ten),
        Err(EnhancementCompletionError::CapMismatch {
            expected: 20,
            actual: Some(10),
        })
    );
}

#[test]
fn residual_success_without_pending_commit_is_ignored() {
    assert_eq!(
        unawaited_success_action(None),
        UnawaitedSuccessAction::IgnoreResidual
    );
    assert_eq!(
        unawaited_success_action(Some(StrategyStage::PacketSelected)),
        UnawaitedSuccessAction::ResumePending
    );
}
