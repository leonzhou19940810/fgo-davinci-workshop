//! Offline black-box device. Only test builds can instantiate this module.
//! The runner sees CV values and a touch transport. Only the oracle can see
//! both the simulated device and the queue's persisted claims.
#![cfg(test)]

use super::super::workflow;
use super::*;
use crate::automation_error::AutomationResult;
use crate::device_operation::{
    AutomationKind, DeviceOperation, DeviceOperationCoordinator, DeviceOperationLease,
};
use crate::runner::checkpoint::{
    battle_fingerprint, AttemptSession, BattleFrame, CheckpointStore, HUD_AREA, UNPROVEN,
};
use crate::runner::clock::{Clock, VirtualClock};
use crate::runner::io::{ObservationPort, Reading, SkillSample};
use crate::runner::{BattleRunHandle, Runner, RunnerState, ServantSlotConfig};
use crate::screen::{
    CommandCardMatch, CvError, ElementMatch, NormRect, OcrFragment, OcrRegionResult, Point, Screen,
    SkillUseDialogProbe,
};
use crate::sync_util::MutexExt;
use crate::touch::TouchBackend;
use crate::BattleScene;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

mod catalogue;
mod faults;
mod oracle;
mod resume;
mod soak;
mod virtual_game;
mod world;

use catalogue::*;
use faults::*;
use oracle::*;
use virtual_game::*;
use world::*;

#[tokio::test]
async fn chaos_l2_route_oc4_lb5() {
    let mut world = SimWorld::new(FaultInjector::clean());
    let started = Instant::now();
    world.execute().await;
    world.assert_complete();
    eprintln!(
        "OC4 + LB5: {} phases in {:?}, {} CV / device / workflow steps",
        world.saved.workflow.battle_runs,
        started.elapsed(),
        world.rig.lock_or_recover().oracle.steps
    );
    assert!(started.elapsed() <= Duration::from_secs(5));
}

async fn recoverable(plan: FaultInjector) -> SimWorld {
    let mut world = SimWorld::new(plan);
    let started = Instant::now();
    world.execute().await;
    world.assert_complete();
    assert!(
        started.elapsed() <= Duration::from_secs(5),
        "50 fights exceeded the wall budget"
    );
    let expected = world
        .faults
        .events
        .iter()
        .filter(|e| e.fault != Fault::None)
        .count();
    assert_eq!(
        world.rig.lock_or_recover().oracle.observed_incidents,
        expected,
        "unused injected fault"
    );
    world
}

async fn must_pause(plan: FaultInjector, at: usize) -> SimWorld {
    let mut world = SimWorld::new(plan);
    let started = Instant::now();
    world.execute().await;
    assert!(started.elapsed() <= Duration::from_secs(5));
    assert_eq!(
        world.saved.workflow.stage,
        ChapterClearStage::Paused,
        "fault={:?} seed={}",
        world.faults.events[at - 1],
        world.faults.seed
    );
    let w = &world.saved.workflow;
    assert_eq!(
        w.battle_runs as usize,
        at - 1,
        "bad count after fault at {at}"
    );
    {
        let rig = world.rig.lock_or_recover();
        assert_eq!(rig.oracle.won, at - 1);
        assert_eq!(rig.game.spent, 0);
        assert_eq!(
            rig.oracle.observed_incidents,
            world.faults.events[..at]
                .iter()
                .filter(|e| e.fault != Fault::None)
                .count()
        );
        assert_eq!(w.current_quest_id, Some(rig.oracle.route[at - 1]));
        assert_eq!(rig.oracle.claimed, rig.game.rewards);
        assert_eq!(rig.oracle.last_count as usize, rig.oracle.won);
    }
    world
}

#[tokio::test]
async fn chaos_l2_slow_3d_after_loot_and_battle_flicker() {
    let mut plan = FaultInjector::one(14, Fault::Slow3d);
    plan.events[36] = FaultInjector::one(37, Fault::PhantomBattle).events[36];
    recoverable(plan).await;
}

#[tokio::test]
async fn chaos_l2_27th_swallowed_tap_recovers_exactly_once() {
    let world = recoverable(FaultInjector::one(27, Fault::SwallowOnce)).await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.dropped, 1);
    assert_eq!(rig.oracle.accepted[26], [1; 4]);
}

#[tokio::test]
async fn chaos_l2_late_cooldown_never_retaps_accepted_skill() {
    let world = recoverable(FaultInjector::one(1, Fault::LateSkill)).await;
    assert_eq!(world.rig.lock_or_recover().oracle.dropped, 0);
}

#[tokio::test]
async fn chaos_l2_one_bad_cooldown_frame_is_not_a_receipt() {
    let world = recoverable(FaultInjector::one(1, Fault::FalseCooldown)).await;
    assert_eq!(world.rig.lock_or_recover().oracle.dropped, 1);
}

#[tokio::test]
async fn chaos_l2_cold_stream_loot_retry_and_reward_across_reset() {
    let mut plan = FaultInjector::one(1, Fault::ColdStream);
    for (n, fault) in [
        (7, Fault::LostLootTap),
        (37, Fault::RewardVariant),
        (50, Fault::RewardVariant),
    ] {
        plan.events[n - 1].fault = fault;
    }
    let world = recoverable(plan).await;
    assert_eq!(world.rig.lock_or_recover().game.day, 1);
}

#[tokio::test]
async fn chaos_l2_late_previous_receipt_cannot_count_again() {
    let world = recoverable(FaultInjector::one(37, Fault::DelayedReceipt)).await;
    assert_eq!(world.stale_rejected, 1);
    assert!(world.delayed.is_none());
}

#[tokio::test]
async fn chaos_l2_terminal_faults_stop_without_another_entry() {
    for fault in [
        Fault::DropTwice,
        Fault::Dark,
        Fault::Disconnected,
        Fault::CancelInOcr,
        Fault::StalledBattle,
        Fault::StalledSpeed,
        Fault::IncompleteCards,
        Fault::UnknownQuest,
        Fault::WrongQuest,
        Fault::OcrOffline,
    ] {
        let world = must_pause(FaultInjector::one(27, fault), 27).await;
        let rig = world.rig.lock_or_recover();
        match fault {
            Fault::CancelInOcr => assert!(rig.game.cancel.load(Ordering::Acquire)),
            Fault::DropTwice => assert_eq!(rig.game.actions, [1, 1, 1, 2]),
            Fault::UnknownQuest | Fault::WrongQuest => assert_eq!(rig.oracle.entered, 26),
            _ => assert_eq!(rig.oracle.entered, 27),
        }
    }
}

#[tokio::test]
async fn chaos_l2_s0_firewall_during_stale_battle_label() {
    for fault in [Fault::Recovery, Fault::Revive, Fault::Spell] {
        let world = must_pause(FaultInjector::one(1, fault), 1).await;
        let rig = world.rig.lock_or_recover();
        assert!(rig.game.dialog);
        assert_eq!(rig.game.actions, [1, 1, 1, 0]);
        assert_eq!(rig.oracle.touches, 3);
    }
}

#[tokio::test]
async fn chaos_l2_mixed_32_by_50() {
    let start = Instant::now();
    let mut longest = Duration::ZERO;
    let mut incidents = 0;
    let mut steps = 0;
    for seed in 0..32 {
        let (plan, stop) = FaultInjector::seeded(seed, Group::Recoverable);
        assert!(stop.is_none());
        let t = Instant::now();
        let world = recoverable(plan).await;
        longest = longest.max(t.elapsed());
        let rig = world.rig.lock_or_recover();
        incidents += rig.oracle.observed_incidents;
        steps += rig.oracle.steps;
        assert!(rig.oracle.dropped > 0);
    }
    eprintln!("PR seeds=32 battles=1600 incidents={incidents} steps={steps} max_50={longest:?} total={:?}",start.elapsed());
}

#[tokio::test]
async fn chaos_l2_seeded_interruptions_are_safe_at_any_phase() {
    for seed in 0..16 {
        for group in [Group::Terminal, Group::Resource] {
            let (plan, at) = FaultInjector::seeded(seed, group);
            let world = must_pause(plan, at.unwrap()).await;
            if group == Group::Resource {
                assert!(world.rig.lock_or_recover().game.dialog);
            }
        }
    }
}

#[tokio::test]
async fn chaos_l2_reset_closes_zero_ap_event_no_paid_reentry() {
    let mut world = SimWorld::new(FaultInjector::clean());
    world.rig.lock_or_recover().game.event_ends_at_reset = true;
    world.execute().await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.game.day, 1);
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert!(world.saved.workflow.paused_by_activity_end);
    assert_eq!(world.saved.consecutive_not_zero_ap, 3);
    assert!((1..PHASES).contains(&rig.oracle.entered));
    assert_eq!(rig.oracle.won, rig.oracle.entered);
    assert_eq!(world.saved.workflow.battle_runs as usize, rig.oracle.won);
    assert_eq!(rig.game.spent, 0);
    assert_eq!(rig.game.rewards, rig.oracle.claimed);
}

#[tokio::test]
async fn chaos_l2_accepted_skill_then_blackout_never_blindly_repeats() {
    let world = must_pause(FaultInjector::one(1, Fault::SkillStreamLoss), 1).await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.accepted[0], [1; 4]);
    assert_eq!(rig.oracle.presses[0], [1; 4]);
    assert_eq!(rig.game.page, Page::Battle);
    assert!(world.saved.workflow.paused_in_battle);
    drop(rig);
    let recovered = recoverable(FaultInjector::one(27, Fault::TransientBlack)).await;
    assert_eq!(recovered.rig.lock_or_recover().oracle.presses[26], [1; 4]);
}

#[tokio::test]
async fn chaos_l2_lost_settlement_receipt_then_late_delivery_counts_once() {
    let mut world = SimWorld::new(FaultInjector::one(27, Fault::MissingReceipt));
    world.execute().await;
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert!(world.saved.awaiting_verification);
    assert_eq!(world.saved.workflow.battle_runs, 26);
    assert_eq!(world.rig.lock_or_recover().oracle.won, 27);
    prepare_auto_resume(&mut world.saved).unwrap();
    world.execute().await;
    world.assert_complete();
    assert_eq!(world.stale_rejected, 1);
    assert_eq!(world.workers, PHASES);
}

#[tokio::test]
async fn chaos_l2_normal_run_preserves_failed_skill_instead_of_attacking() {
    for verify in [false, true] {
        let mut world = SimWorld::new(FaultInjector::one(1, Fault::DropTwice));
        let id = world.saved.workflow.quests[0].quest_id;
        world.probe(id, false).await.unwrap();
        world.enter(id, 0).await.unwrap();
        world.release_navigation();
        let lease = world
            .coordinator
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();
        let mut config = party();
        config.verify_skill_activation = verify;
        assert!(!config.chapter_clear && !config.story_clear);
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
        let clock = {
            let mut rig = world.rig.lock_or_recover();
            rig.game.cancel = run.cancel.clone();
            rig.clock.clone()
        };
        Runner::offline(
            config,
            scene(),
            &run,
            clock,
            Box::new(VirtualCamera(world.rig.clone())),
            Box::new(VirtualTouch(world.rig.clone())),
        )
        .run();
        drop(lease);
        world.assert_idle();
        assert!(matches!(
            *run.state.lock_or_recover(),
            RunnerState::Error { .. }
        ));
        let rig = world.rig.lock_or_recover();
        assert_eq!(rig.game.page, Page::Battle);
        assert_eq!(rig.oracle.presses[0], [1, 1, 1, if verify { 2 } else { 1 }]);
        assert_eq!(rig.oracle.accepted[0], [1, 1, 1, 0]);
        assert_eq!(rig.oracle.won, 0);
    }
}

#[tokio::test]
async fn chaos_l2_repeatedly_swallowed_attack_button_is_bounded() {
    let world = must_pause(FaultInjector::one(1, Fault::StalledAttack), 1).await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.presses[0], [1; 4]);
    assert_eq!(rig.game.page, Page::Battle);
    assert!(world.saved.workflow.paused_in_battle);
}

#[tokio::test]
async fn chaos_l2_frozen_loot_page_stops_without_claiming_victory() {
    let mut world = SimWorld::new(FaultInjector::one(1, Fault::StalledLoot));
    world.execute().await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(rig.game.page, Page::Loot);
    assert!(rig.game.loot_taps > 1);
    assert_eq!(rig.oracle.won, 1);
    assert!(world.saved.awaiting_verification);
    assert_eq!(world.saved.workflow.battle_runs, 0);
    assert!(rig.oracle.claimed.is_empty());
}

#[tokio::test]
async fn chaos_l2_one_false_used_popup_cannot_skip_a_ready_skill() {
    let world = recoverable(FaultInjector::one(1, Fault::FalseUsedDialog)).await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.presses[0], [1, 1, 1, 2]);
    assert_eq!(rig.oracle.accepted[0], [1; 4]);
}

#[tokio::test]
async fn chaos_l2_lit_animation_hides_menu_without_a_second_tap() {
    let world = recoverable(FaultInjector::one(27, Fault::SkillAnimation)).await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.presses[26], [1; 4]);
    assert_eq!(rig.oracle.accepted[26], [1; 4]);
}

#[tokio::test]
async fn chaos_l2_receipt_arriving_during_final_ocr_does_not_replay_skill() {
    let world = recoverable(FaultInjector::one(1, Fault::LateInOcr)).await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.presses[0], [1; 4]);
    assert_eq!(rig.oracle.accepted[0], [1; 4]);
}

#[tokio::test]
async fn chaos_l2_stream_lost_during_retry_ocr_aborts_before_input() {
    let world = must_pause(FaultInjector::one(1, Fault::BlackOnRetry), 1).await;
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.presses[0], [1; 4]);
    assert_eq!(rig.oracle.accepted[0], [1, 1, 1, 0]);
    assert!(!rig.game.hud_visible);
}
