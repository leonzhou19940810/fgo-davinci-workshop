// Lifecycle: kept in the parent test module to preserve test names and access.

#[test]
fn lifecycle_covers_start_finish_stop_and_failure() {
    let running = lifecycle_transition(
        CraftEssenceEnhancementRunnerState::Starting,
        LifecycleEvent::WorkerStarted,
    );
    assert_eq!(running, CraftEssenceEnhancementRunnerState::Running);
    assert_eq!(
        lifecycle_transition(running.clone(), LifecycleEvent::Finished),
        CraftEssenceEnhancementRunnerState::Finished
    );
    assert_eq!(
        lifecycle_transition(running, LifecycleEvent::StopRequested),
        CraftEssenceEnhancementRunnerState::Idle
    );
    assert_eq!(
        lifecycle_transition(
            CraftEssenceEnhancementRunnerState::Idle,
            LifecycleEvent::Failed {
                message: "boom".into()
            }
        ),
        CraftEssenceEnhancementRunnerState::Error {
            message: "boom".into()
        }
    );
}

#[test]
fn only_cn_server_is_supported() {
    assert!(server_supported(Server::Cn));
    assert!(!server_supported(Server::Jp));
}

#[test]
fn automation_modes_deserialize_to_the_two_bomb_strategies() {
    assert_eq!(
        serde_json::from_str::<CraftEssenceEnhancementMode>("\"qpEfficient\"").unwrap(),
        CraftEssenceEnhancementMode::QpEfficient
    );
    assert_eq!(
        serde_json::from_str::<CraftEssenceEnhancementMode>("\"fast\"").unwrap(),
        CraftEssenceEnhancementMode::Fast
    );
    assert!(serde_json::from_str::<CraftEssenceEnhancementMode>("\"feedBombs\"").is_err());
    assert_eq!(
        stage_after_bomb_selection(CraftEssenceEnhancementMode::QpEfficient),
        StrategyStage::BombSelected
    );
    assert_eq!(
        stage_after_bomb_selection(CraftEssenceEnhancementMode::Fast),
        StrategyStage::FastAutoFeedPending
    );
    assert_eq!(
        stage_after_missing_bomb(),
        StrategyStage::SelectBombBase,
        "both strategies must create a new max-limit-break base when no bomb exists"
    );
    assert_eq!(
        recommend_profile_for_mode(CraftEssenceEnhancementMode::Fast),
        RecommendMaterialProfile::OneAndTwoStar
    );
}
