//! Free quests cost AP again once the campaign ends. The team's apples may pay for them.
use super::*;
use crate::runner::ApRecoveryItem::{Gold, Rainbow, Silver};

fn paid(ap: u32) -> Simulation {
    let mut sim = Simulation::new(1);
    sim.actual.values_mut().next().unwrap().ap = ap;
    sim.ap = 5;
    sim.saved.workflow.allow_natural_ap = true;
    sim.saved.workflow.allow_apple_recovery = true;
    sim.saved.config.ap_recovery_items = vec![Rainbow, Gold, Silver];
    sim
}

#[tokio::test]
async fn short_on_ap_eats_a_team_apple_and_finishes_both_phases() {
    for (queue, relist) in [(false, false), (true, false), (true, true)] {
        let mut sim = paid(60);
        sim.refill_returns_to_list = relist;
        if queue {
            sim.saved.workflow.mode = ChapterClearMode::FreeQueue;
        }
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        // 5 + 100 - 60 + 100 - 60
        assert_eq!((sim.battle_calls, sim.apples, sim.ap), (2, 1, 85));
        assert_eq!(sim.saved.ap_recovery_usage.gold, 2);
        assert_eq!((sim.quartz, sim.teapots, sim.storm_pods), (13, 4, 6));
        for config in &sim.refills {
            assert_eq!(config.ap_recovery_items, [Gold, Silver]);
            assert!(config.story_push_allow_apple_recovery);
        }
    }
}

#[tokio::test]
async fn nothing_is_eaten_while_ap_lasts_or_without_both_choices() {
    let mut rich = paid(20);
    rich.ap = 40;
    rich.execute().await;
    assert_eq!(rich.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!((rich.apples, rich.refills.len()), (3, 0));

    for (natural, apples) in [(true, false), (false, true)] {
        let mut sim = paid(20);
        sim.saved.workflow.allow_natural_ap = natural;
        sim.saved.workflow.allow_apple_recovery = apples;
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!((sim.battle_calls, sim.apples, sim.refills.len()), (0, 3, 0));
    }
    let mut scheduled = paid(20);
    scheduled.saved.config.scheduler_zero_spend = true;
    assert!(!scheduled.saved.allows_apples());
}

#[tokio::test]
async fn running_out_closes_the_dialog_and_a_retry_continues_the_same_quest() {
    let mut empty = paid(20);
    empty.apples = 0;
    let mut limited = paid(60);
    limited.saved.config.ap_recovery_limits.gold = Some(1);
    limited.saved.config.ap_recovery_limits.silver = Some(0);
    for (mut sim, fought, eaten) in [(empty, 0, 0), (limited, 1, 1)] {
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("苹果已用完或达到上限"));
        assert!(!sim.ap_prompt_open);
        assert_eq!((sim.battle_calls, sim.saved.ap_recovery_usage.gold), (fought, eaten));
        sim.reload();
        assert!(sim.saved.workflow.allow_apple_recovery);
        sim.ap = 200;
        sim.resume();
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!((sim.battle_calls, sim.saved.ap_recovery_usage.gold), (2, eaten));
    }
}

#[tokio::test]
async fn one_phase_eats_at_most_three_small_apples_even_after_a_restart() {
    let mut enough = paid(20);
    enough.ap = 0;
    enough.apple_ap = vec![10, 10, 100];
    enough.execute().await;
    assert_eq!(enough.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!(enough.apples, 0);

    let mut short = paid(100);
    short.apples = 9;
    short.apple_ap = vec![10];
    short.execute().await;
    assert_eq!(short.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!((short.battle_calls, short.apples), (0, 6));
    short.reload();
    short.resume();
    short.execute().await;
    assert_eq!((short.battle_calls, short.apples), (0, 6));
}

#[tokio::test]
async fn an_unconfirmed_refill_pauses_without_another_apple() {
    let mut sim = paid(20);
    sim.refill_error = Some("确认画面已变化".into());
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(sim.saved.workflow.message, "确认画面已变化");
    assert_eq!((sim.refills.len(), sim.battle_calls, sim.apples), (1, 0, 3));
}

#[test]
fn a_free_quest_apple_is_journaled_against_its_own_phase() {
    use crate::runner::{BattleRunHandle, RunnerState};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("free.json");
    let run = std::sync::Arc::new(BattleRunHandle::new(
        uuid::Uuid::nil(),
        RunnerState::Starting,
        Some(1),
    ));
    let mut saved = paid(20).saved;
    let quest = saved.workflow.quests[0].quest_id;
    saved.workflow.current_quest_id = Some(quest);
    saved.story_phase_apple_key = Some((quest, 0, 2));
    let mut state = super::super::Control {
        working: true,
        current: Some(saved),
        battle: Some(run.clone()),
        ..Default::default()
    };
    state
        .reserve_story_apple_at(&file, &run.cancel, Gold, || Ok(()))
        .unwrap();
    assert!(state
        .reserve_story_apple_at(&file, &run.cancel, Rainbow, || Ok(()))
        .is_err());
    let saved: Saved = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved.ap_recovery_usage.gold, 1);
    assert_eq!(saved.story_apple_count((quest, 0, 2)), 1);
    state.current.as_mut().unwrap().workflow.allow_apple_recovery = false;
    assert!(state
        .reserve_story_apple_at(&file, &run.cancel, Gold, || Ok(()))
        .is_err());
}

#[tokio::test]
async fn a_refill_that_lands_on_the_unnamed_quest_list_checks_the_card_again() {
    for relist in [false, true] {
        let mut sim = paid(60);
        sim.refill_unnamed = true;
        sim.refill_returns_to_list = relist;
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!((sim.battle_calls, sim.apples), (2, 1));
        assert_eq!(sim.saved.ap_recovery_usage.gold, 2);
    }
    let mut stuck = paid(60);
    stuck.refill_unnamed = true;
    stuck.refill_stays_open = true;
    stuck.execute().await;
    assert_eq!(stuck.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!((stuck.refills.len(), stuck.apples, stuck.battle_calls), (1, 2, 0));
    assert_eq!(stuck.saved.ap_recovery_usage.gold, 1);
}

#[test]
fn another_or_edited_team_keeps_the_apples_this_run_was_started_with() {
    let team = |items: Vec<crate::runner::ApRecoveryItem>, limit| {
        let mut p =
            crate::commands::projects::new_project("换队".into(), false, Default::default());
        p.ap_recovery_items = items;
        p.ap_recovery_limits.gold = limit;
        super::super::rotation::ChapterRotationState::new(p, Default::default()).unwrap()
    };
    let mut sim = paid(20);
    sim.saved.config.ap_recovery_items = vec![Silver];
    sim.saved.config.ap_recovery_limits.silver = Some(1);
    sim.saved.sync_rotation_state(team(vec![Gold], None), true).unwrap();
    assert_eq!(sim.saved.config.ap_recovery_items, [Silver]);
    assert_eq!(sim.saved.config.ap_recovery_limits.silver, Some(1));
}

#[test]
fn a_retry_follows_the_visible_switches_and_never_adds_apples() {
    for (old, natural, apples, expected) in [
        (true, true, true, true),
        (true, true, false, false),
        (true, false, true, false),
        (false, true, true, false),
    ] {
        let mut saved = paid(20).saved;
        saved.workflow.allow_apple_recovery = old;
        saved.choose_retry_spending(natural, apples, apples);
        assert_eq!(saved.workflow.use_teapot, apples);
        assert_eq!(saved.workflow.allow_natural_ap, natural);
        assert_eq!(saved.allows_apples(), expected);
    }
}

#[test]
fn a_device_selected_during_the_last_look_takes_the_apple_back() {
    use crate::commands::settings::AdbDeviceSettings;
    use crate::runner::{BattleRunHandle, RunnerState};
    use std::sync::{Arc, Mutex};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("free.json");
    let run = Arc::new(BattleRunHandle::new(
        uuid::Uuid::nil(),
        RunnerState::Running,
        Some(1),
    ));
    let mut saved = paid(20).saved;
    saved.serial = Some("A".into());
    let quest = saved.workflow.quests[0].quest_id;
    saved.workflow.current_quest_id = Some(quest);
    saved.story_phase_apple_key = Some((quest, 0, 2));
    let settings = Mutex::new(AdbDeviceSettings {
        selected_adb_serial: Some("A".into()),
        selection_revision: 7,
        ..Default::default()
    });
    let device = super::super::StoryDevice::manual(&saved, 7, &settings.lock().unwrap()).unwrap();
    let mut state = super::super::Control {
        working: true,
        current: Some(saved),
        battle: Some(run.clone()),
        story_device: Some(device),
        ..Default::default()
    };
    let refused = state.reserve_story_apple_on_device(&file, &settings, &run.cancel, Gold, || {
        let mut settings = settings.lock().unwrap();
        settings.selected_adb_serial = Some("B".into());
        settings.selection_revision = 8;
        Ok(())
    });
    assert!(refused.is_err());
    let disk: Saved = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for saved in [state.current.as_ref().unwrap(), &disk] {
        assert_eq!(saved.ap_recovery_usage.gold, 0);
        assert_eq!(saved.story_apple_count((quest, 0, 2)), 0);
    }
    *settings.lock().unwrap() = AdbDeviceSettings {
        selected_adb_serial: Some("A".into()),
        selection_revision: 7,
        ..Default::default()
    };
    state
        .reserve_story_apple_on_device(&file, &settings, &run.cancel, Gold, || Ok(()))
        .unwrap();
}

#[tokio::test]
async fn teapots_are_only_used_when_this_run_asked_for_them() {
    // The team itself is set to use teapots in every one of these runs.
    for (asked, scheduled) in [(false, false), (true, false), (true, true)] {
        let mut sim = paid(5);
        sim.ap = 100;
        sim.saved.workflow.use_teapot = asked && !scheduled;
        sim.saved.config.use_teapot = true;
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    }
    // Retried by hand with a teapot, then picked up again by the scheduler.
    let mut sim = paid(5);
    sim.ap = 100;
    sim.saved.config.use_teapot = true;
    sim.saved.choose_retry_spending(true, false, true);
    assert!(sim.saved.workflow.use_teapot);
    sim.saved.workflow.stage = ChapterClearStage::Paused;
    prepare_auto_resume(&mut sim.saved).unwrap();
    assert!(!sim.saved.workflow.use_teapot);
    sim.execute().await;
    assert!(sim.battle_calls > 0);
    // Older saved runs know nothing of the switch.
    let mut old = serde_json::to_value(&paid(5).saved.workflow).unwrap();
    old.as_object_mut().unwrap().remove("useTeapot");
    assert!(!serde_json::from_value::<super::super::ChapterClearWorkflow>(old).unwrap().use_teapot);
}
