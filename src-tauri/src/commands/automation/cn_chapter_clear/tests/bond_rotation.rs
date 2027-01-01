//! Exercise queue ordering with the persisted chapter journal and a fake selector.
use super::super::{
    rotation::ChapterRotationState,
    workflow::{single_battle_config, single_story_battle_config},
};
use super::*;
use crate::commands::automation::{cn_battle_maintenance, cn_bond_rotation::*};
use crate::models::{BondRotationSettings, Project};
use crate::runner::BondLevelUpObservation;
use std::collections::BTreeSet;

fn party(enabled: bool) -> Project {
    serde_json::from_value(serde_json::json!({
        "id": "team", "name": "首通", "slots": [
            {"id":"a","type":"servant","servantId":2},
            {"id":"b","type":"servant","servantId":16,"craftEssenceId":88},
            {"id":"support","type":"support"}
        ],
        "bondRotation":{"enabled":enabled,"slots":[
            {"slotId":"a","candidates":[4]}, {"slotId":"b","candidates":[6]}
        ]}
    }))
    .unwrap()
}

fn observation(name: Option<&str>) -> BondLevelUpObservation {
    BondLevelUpObservation {
        servant_name: name.map(str::to_owned),
        level: Some(10),
        pause_on_level_up: false,
    }
}

fn state(p: &Project) -> ChapterRotationState {
    ChapterRotationState::new(p.clone(), BTreeSet::new()).unwrap()
}

fn setup(p: &Project) -> Simulation {
    let mut sim = Simulation::new(2);
    sim.saved.workflow.project_id = p.id.clone();
    sim.saved.config = RunConfig::from_project(p);
    sim.saved.bond_rotation = Some(state(p));
    sim.rotation.latest = Some(p.clone());
    sim
}

#[derive(Default)]
pub(super) struct Game {
    pub(super) events: BTreeMap<u32, Vec<BondLevelUpObservation>>,
    latest: Option<Project>,
    scans: Vec<Vec<String>>,
    selections: Vec<u32>,
    verifications: usize,
    mismatch: bool,
    pub(super) full: bool,
    replaced: bool,
    phases: Vec<RotationPhase>,
}
impl RotationGame for Game {
    fn position(&mut self, _: &RotationPlan) -> Result<RotationPosition, String> {
        Ok(if self.replaced {
            RotationPosition::Replaced
        } else {
            RotationPosition::Original
        })
    }
    fn select(&mut self, plan: &RotationPlan) -> Result<(), String> {
        self.selections.push(plan.new_servant_id);
        self.replaced = true;
        self.full = false;
        Ok(())
    }
    fn verify(&mut self, _: &RotationPlan) -> Result<(), String> {
        self.verifications += 1;
        assert!(self.replaced);
        Ok(())
    }
}

fn stage(
    s: &mut ChapterRotationState,
    record: &RotationRecord,
    latest: &Project,
) -> Result<(), String> {
    s.stage(
        record,
        || Ok(latest.clone()),
        |_| Ok(Default::default()),
        |_, _| unreachable!(),
    )
}

fn plan(p: &Project) -> Result<RotationRecord, String> {
    let mut settings = p.bond_rotation.clone().unwrap();
    settings.slots.retain(|s| s.slot_id == "b");
    let gauges = BTreeMap::from([
        (16, BondGauge { level: 10, cap: 10 }),
        (6, BondGauge { level: 10, cap: 10 }),
        (7, BondGauge { level: 3, cap: 10 }),
    ]);
    let mut plan = plan_rotations(p, &settings, &Default::default(), &gauges)?.remove(0);
    plan.equipment_advice = Some("请核对原礼装".into());
    Ok(RotationRecord {
        plan,
        phase: RotationPhase::Planned,
        before_signatures: vec![vec![31; 4]; 12],
    })
}

impl Game {
    pub(super) fn confirm(&mut self, s: &mut ChapterRotationState, config: &RunConfig) {
        assert!(!cn_battle_maintenance::enabled(config));
        let Some(check) = s.check() else { return };
        if self.mismatch {
            assert!(config.skip_team_verification);
            s.block("游戏内编队与所选队伍不一致，无法自动换人".into(), None);
            return;
        }
        let project = s.runtime_project.clone();
        let latest = self.latest.clone().unwrap();
        let mut receipt = if let Some(receipt) = check.record {
            receipt
        } else {
            let slots: Vec<_> = check
                .slots(&project)
                .filter(|(i, _)| {
                    can_rotate_slot(
                        &project,
                        *i,
                        project.bond_rotation.as_ref().unwrap(),
                        &Default::default(),
                    )
                })
                .map(|(_, slot)| slot.id.clone())
                .collect();
            let due = slots.iter().any(|id| id == "b") && self.full;
            self.scans.push(slots);
            if !due {
                s.commit(project, 0).unwrap();
                return;
            }
            let Ok(record) = plan(&project) else {
                s.block("2 号位候补用尽".into(), Some("b".into()));
                return;
            };
            stage(s, &record, &latest).unwrap();
            self.phases.push(record.phase.clone());
            record
        };
        let mut phases = vec![];
        execute_rotation(self, &mut receipt, &mut |r| {
            stage(s, r, &latest)?;
            phases.push(r.phase.clone());
            Ok(())
        })
        .unwrap();
        self.phases.extend(phases);
        s.commit(apply_plan(&project, &receipt.plan).unwrap(), 1)
            .unwrap();
        if s.check().is_some() {
            s.commit(s.runtime_project.clone(), 0).unwrap();
        }
    }
}

#[tokio::test]
async fn disabled_pauses_after_probe_once_and_accepting_finishes_the_queue() {
    let mut sim = setup(&party(false));
    sim.rotation
        .events
        .insert(1, vec![observation(Some("阿拉什"))]);
    sim.rotation
        .events
        .insert(2, vec![observation(Some("阿拉什"))]);
    sim.execute().await;
    sim.reload();
    let w = &sim.saved.workflow;
    assert_eq!(w.stage, ChapterClearStage::Paused);
    assert_eq!(w.battle_runs, 1);
    assert_eq!(w.quests[0].observed_remaining, Some(1));
    assert!(w
        .message
        .contains("「阿拉什」牵绊升至 Lv.10（本场首通已计入）"));
    assert!(!w.message.contains("本场未正常完成"));
    assert!(w.awaiting_manual_confirmation);
    assert!(prepare_auto_resume(&mut sim.saved).is_err());
    sim.saved.bond_rotation.as_mut().unwrap().accept().unwrap();
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!(sim.saved.workflow.battle_runs, 5);
    assert!(sim.rotation.scans.is_empty());
}

#[tokio::test]
async fn locked_slot_keeps_claimed_ledger_and_last_upgrade_only_adds_a_completion_note() {
    let mut p = party(true);
    p.bond_rotation = Some(BondRotationSettings {
        enabled: true,
        auto_fill: true,
        fixed_slot_ids: vec!["b".into()],
        ..Default::default()
    });
    let mut sim = setup(&p);
    sim.rotation
        .events
        .insert(2, vec![observation(Some("阿拉什"))]);
    sim.execute().await;
    assert_eq!(sim.claimed, [93040401]);
    assert_eq!(
        sim.saved.workflow.quests[0].status,
        ChapterClearQuestStatus::Completed
    );
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert!(sim
        .saved
        .workflow
        .message
        .contains("锁定槽位未启用自动换人"));
    sim.saved.bond_rotation.as_mut().unwrap().accept().unwrap();
    sim.rotation
        .events
        .insert(3, vec![observation(Some("阿拉什"))]);
    sim.rotation
        .events
        .insert(5, vec![observation(Some("阿拉什"))]);
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert!(sim.saved.workflow.message.contains("阿拉什"));
    assert_eq!(sim.claimed, [93040401, 93040402]);
}

#[tokio::test]
async fn target_only_then_zero_selector_calls_and_overlay_survives_reload() {
    let mut p = party(true);
    p.bond_rotation.as_mut().unwrap().slots[1]
        .candidates
        .push(7);
    let mut sim = setup(&p);
    sim.saved.workflow.mode = ChapterClearMode::FreeQueue;
    sim.saved.workflow.allow_natural_ap = true;
    sim.actual.values_mut().for_each(|q| q.ap = 3);
    sim.rotation
        .events
        .insert(1, vec![observation(Some("阿拉什"))]);
    sim.execute().await;
    sim.reload();
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!(sim.rotation.scans, [vec!["a", "b"], vec!["b"]]);
    assert_eq!(sim.rotation.selections, [7]);
    assert_eq!(
        sim.rotation.phases,
        [
            RotationPhase::Planned,
            RotationPhase::Selecting,
            RotationPhase::Verified
        ]
    );
    assert_eq!(sim.saved.workflow.battle_runs, 5);
    let summary = serde_json::to_value(&sim.saved.workflow).unwrap();
    assert_eq!(summary["bondRotation"]["rotations"], 1);
    assert_eq!(summary["bondRotation"]["advice"]["b"], "请核对原礼装");
    assert!(summary["bondRotation"].get("runtimeProject").is_none());
    let r = sim.saved.bond_rotation.as_mut().unwrap();
    assert_eq!(r.runtime_project.slots[1].servant_id, Some(7));
    assert_eq!(p.slots[1].servant_id, Some(16));
    let mut config = single_battle_config(&sim.saved.config);
    cn_battle_maintenance::apply_formation(&mut config, &r.runtime_project);
    assert!(config.servant_selections.iter().any(|s| s.servant_id == 7));
    assert!(!cn_battle_maintenance::enabled(&config));
    r.refresh(state(&p), true).unwrap();
    assert_eq!(r.runtime_project.slots[1].servant_id, Some(7));
    p.slots[1].servant_id = Some(9);
    r.refresh(state(&p), true).unwrap();
    assert_eq!(r.runtime_project.slots[1].servant_id, Some(9));
    assert!(r.full_scan);
}

#[tokio::test]
async fn unknown_name_requests_one_full_scan_and_quiet_runs_open_nothing() {
    for missing in [false, true] {
        let mut p = party(true);
        p.bond_rotation.as_mut().unwrap().target_bond_level = Some(8);
        let mut sim = setup(&p);
        if missing {
            sim.rotation.events.insert(
                1,
                vec![BondLevelUpObservation {
                    level: Some(8),
                    ..observation(None)
                }],
            );
        }
        sim.execute().await;
        assert_eq!(sim.rotation.scans.len(), if missing { 2 } else { 1 });
        assert!(sim.rotation.scans.iter().all(|ids| ids == &["a", "b"]));
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    }
}

#[tokio::test]
async fn candidate_exhaustion_accept_or_refresh_and_newly_enabled_both_recover() {
    for (enabled, accept) in [(true, true), (true, false), (false, false)] {
        let mut p = party(enabled);
        let mut sim = setup(&p);
        sim.rotation
            .events
            .insert(1, vec![observation(Some("阿拉什"))]);
        sim.execute().await;
        sim.reload();
        assert!(sim.saved.workflow.awaiting_manual_confirmation);
        if enabled {
            assert!(sim.saved.workflow.message.contains("候补用尽"));
        }
        assert_eq!(sim.saved.workflow.battle_runs, 1);
        assert!(prepare_auto_resume(&mut sim.saved).is_err());
        let s = sim.saved.bond_rotation.as_mut().unwrap();
        if accept {
            s.accept().unwrap();
            sim.rotation
                .events
                .insert(3, vec![observation(Some("阿拉什"))]);
        } else {
            let settings = p.bond_rotation.as_mut().unwrap();
            settings.enabled = true;
            settings.slots[1].candidates = vec![7];
            sim.rotation.latest = Some(p.clone());
            sim.rotation.full = true;
            s.refresh(state(&p), true).unwrap();
        }
        sim.resume();
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.rotation.selections.len(), usize::from(!accept));
        assert_eq!(sim.saved.workflow.battle_runs, 5);
    }
}

#[tokio::test]
async fn skipped_team_verification_does_not_bypass_rotation_mismatch_or_loop() {
    let mut sim = setup(&party(true));
    sim.saved.skip_team_verification = true;
    sim.rotation.mismatch = true;
    sim.execute().await;
    assert_eq!(sim.battle_calls, 0);
    assert!(sim
        .saved
        .workflow
        .message
        .contains("游戏内编队与所选队伍不一致"));
    assert!(prepare_auto_resume(&mut sim.saved).is_err());
    sim.saved.bond_rotation.as_mut().unwrap().accept().unwrap();
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert!(sim.rotation.scans.is_empty());
}

#[test]
fn selecting_rechecks_revocation_and_interrupted_receipt_never_reselects() {
    let mut p = party(true);
    p.bond_rotation.as_mut().unwrap().slots[1].candidates = vec![7];
    let mut sim = setup(&p);
    let s = sim.saved.bond_rotation.as_mut().unwrap();
    let mut receipt = plan(&p).unwrap();
    stage(s, &receipt, &p).unwrap();
    let mut revoked = party(true);
    assert!(
        execute_rotation(&mut sim.rotation, &mut receipt, &mut |r| stage(
            s, r, &revoked
        ))
        .is_err()
    );
    assert!(sim.rotation.selections.is_empty());
    let mut receipt = s.check().unwrap().record.unwrap();
    let error = execute_rotation(&mut sim.rotation, &mut receipt, &mut |r| {
        if r.phase == RotationPhase::Verified {
            return Err("power loss".into());
        }
        stage(s, r, &p)
    });
    assert!(error.is_err());
    assert_eq!(sim.rotation.selections, [7]);
    sim.saved.workflow.stage = ChapterClearStage::Battling;
    sim.save(sim.saved.clone()).unwrap();
    sim.reload();
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Interrupted);
    let s = sim.saved.bond_rotation.as_mut().unwrap();
    assert_eq!(
        s.check().unwrap().record.unwrap().phase,
        RotationPhase::Selecting
    );
    revoked.id = "different".into();
    assert!(s.refresh(state(&revoked), true).is_err());
    assert!(s.accept().is_err());
    s.refresh(state(&p), true).unwrap();
    sim.rotation
        .confirm(s, &single_battle_config(&sim.saved.config));
    assert_eq!(sim.rotation.selections, [7]);
    assert_eq!(sim.rotation.verifications, 2);
    assert_eq!(s.runtime_project.slots[1].servant_id, Some(7));
    assert!(s.check().is_none());
}

#[test]
fn free_and_story_are_always_single_zero_spend_segments_even_with_all_maintenance_enabled() {
    let mut config = RunConfig::from_project(&party(true));
    config.maintenance_id = Some("stale".into());
    config.use_storm_pod = true;
    config.use_teapot = true;
    config.ap_recovery_items = vec![
        crate::runner::ApRecoveryItem::Rainbow,
        crate::runner::ApRecoveryItem::Gold,
    ];
    config.auto_dreamfire = Some(crate::models::AutoDreamfireSettings {
        enabled: true,
        ..Default::default()
    });
    config.storm_pod_restock = Some(crate::models::StormPodRestockSettings {
        enabled: true,
        max_purchases: 1,
        max_mana_prisms: 1,
    });
    assert!(cn_battle_maintenance::enabled(&config));
    for c in [
        single_battle_config(&config),
        single_story_battle_config(&config, false),
        single_story_battle_config(&config, true),
    ] {
        assert!(c.chapter_clear && !c.repeat_mission);
        assert_eq!(c.max_mission_runs, Some(1));
        assert!(!crate::runner::command_spell_allowed(&c));
        assert!(c.ap_recovery_items.is_empty() && !c.use_storm_pod && !c.use_teapot);
        assert!(
            c.storm_pod_restock.is_none()
                && c.bond_rotation.is_none()
                && c.auto_dreamfire.is_none()
        );
        assert!(c.maintenance_id.is_none() && !cn_battle_maintenance::enabled(&c));
    }
}

#[tokio::test]
async fn upgrade_only_pause_waits_for_proof_and_does_not_replay_the_attempt() {
    let mut sim = setup(&party(false));
    sim.no_progress = true;
    sim.rotation.events.insert(
        1,
        vec![BondLevelUpObservation {
            level: Some(6),
            pause_on_level_up: true,
            ..observation(Some("阿拉什"))
        }],
    );
    sim.execute().await;
    assert!(sim.saved.workflow.message.contains("尚未读到首通进度变化"));
    assert!(sim.saved.rotation_blocked().is_none());
    sim.reload();
    sim.actual.get_mut(&93040401).unwrap().progress = 1;
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.battle_calls, 1);
    assert_eq!(sim.saved.workflow.battle_runs, 1);
    assert!(sim.saved.workflow.message.contains("Lv.6"));
    assert!(sim.saved.workflow.awaiting_manual_confirmation);
}

#[test]
fn invalid_candidates_and_command_references_are_rejected_before_start() {
    let mut p = party(true);
    let protected = referenced_slots(&p, &serde_json::json!([{"servantMemberId":"b"}]));
    assert!(ChapterRotationState::new(p.clone(), protected.clone()).is_err());
    p.bond_rotation.as_mut().unwrap().slots[1]
        .candidates
        .clear();
    assert!(ChapterRotationState::new(p.clone(), Default::default()).is_err());
    p.bond_rotation.as_mut().unwrap().auto_fill = true;
    let mut sim = setup(&p);
    sim.saved.bond_rotation = Some(ChapterRotationState::new(p, protected).unwrap());
    sim.saved.pending_bond_observations = vec![observation(Some("阿拉什"))];
    assert!(sim.saved.after_verified_progress());
    assert!(sim.saved.workflow.message.contains("锁定槽位"));
    let s = sim.saved.bond_rotation.as_mut().unwrap();
    s.accept().unwrap();
    assert!(s
        .check()
        .unwrap()
        .slots(&s.runtime_project)
        .all(|(_, slot)| slot.id != "b"));
}

#[test]
fn ownership_checks_reject_cancelled_and_superseded_chapter_writes() {
    use super::super::{ChapterRotationOwner, Control};
    let mut saved = setup(&party(true)).saved;
    saved.workflow.stage = ChapterClearStage::Battling;
    saved.attempt_id = Some("attempt".into());
    let mut owner = ChapterRotationOwner {
        workflow_id: saved.workflow.id.clone(),
        attempt_id: "attempt".into(),
        scan_before_start: false,
        generation: 7,
    };
    let mut control = Control {
        working: true,
        current: Some(saved),
        generation: 7,
        ..Default::default()
    };
    assert!(owner.current(&control).is_ok());
    owner.attempt_id = "old-attempt".into();
    assert!(owner.current(&control).is_err());
    owner.attempt_id = "attempt".into();
    control.generation += 1;
    assert!(owner.current(&control).is_err());
    control.generation = 7;
    owner.workflow_id.push_str("-old");
    assert!(owner.current(&control).is_err());
    owner.workflow_id = control.current.as_ref().unwrap().workflow.id.clone();
    control
        .cancel
        .store(true, std::sync::atomic::Ordering::Release);
    assert!(owner.current(&control).is_err());
}

#[test]
fn stopped_selection_cannot_be_replaced_by_any_chapter_start_until_explicit_discard() {
    use super::super::{discard_saved, Control};
    let mut p = party(true);
    p.bond_rotation.as_mut().unwrap().slots[1].candidates = vec![7];
    let mut sim = setup(&p);
    let s = sim.saved.bond_rotation.as_mut().unwrap();
    let mut receipt = plan(&p).unwrap();
    stage(s, &receipt, &p).unwrap();
    receipt.phase = RotationPhase::Selecting;
    stage(s, &receipt, &p).unwrap();
    sim.saved.mark_stopped();
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Stopped);
    assert!(sim.saved.workflow.message.contains("核对"));
    let view = serde_json::to_value(&sim.saved.workflow).unwrap();
    assert_eq!(view["bondRotation"]["needsVerification"], true);
    assert_eq!(view["bondRotation"]["canContinueWithoutRotation"], false);
    let file = sim.disk.path().join("chapter-clear-workflow.json");
    write_json_atomic(&file, &sim.saved, "模拟章节").unwrap();
    let before = std::fs::read(&file).unwrap();
    let mut control = Control {
        current: serde_json::from_slice(&before).unwrap(),
        ..Default::default()
    };
    for mode in [
        ChapterClearMode::Free,
        ChapterClearMode::FreeQueue,
        ChapterClearMode::StoryList,
        ChapterClearMode::StoryChapter,
    ] {
        let mut next = Simulation::new(1).saved;
        next.workflow.mode = mode;
        let err = control.begin_new(next, &file).unwrap_err();
        assert!(err.contains("重新核对并继续") && err.contains("取消并清除任务"));
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert!(!control.working);
    }
    discard_saved(&mut control, Some(&sim.saved.workflow.id), &file).unwrap();
    control.begin_new(Simulation::new(1).saved, &file).unwrap();
    assert!(control.working);
}

#[tokio::test]
async fn accepting_one_unnamed_upgrade_does_not_ignore_the_next_one() {
    let mut sim = setup(&party(false));
    for turn in [1, 2] {
        sim.rotation.events.insert(turn, vec![observation(None)]);
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!(sim.saved.workflow.battle_runs, turn);
        assert!(sim.saved.workflow.message.contains("未识别从者"));
        assert!(sim.saved.workflow.message.contains("首通已计入"));
        sim.saved.bond_rotation.as_mut().unwrap().accept().unwrap();
        sim.save(sim.saved.clone()).unwrap();
        sim.reload();
        sim.resume();
    }
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
}

#[test]
fn both_resume_actions_refresh_support_and_master_preferences_without_losing_the_swap() {
    for recheck in [true, false] {
        let mut p = party(true);
        p.bond_rotation.as_mut().unwrap().slots[1].candidates = vec![7];
        let mut sim = setup(&p);
        sim.rotation.full = true;
        let original = single_battle_config(&sim.saved.config);
        let s = sim.saved.bond_rotation.as_mut().unwrap();
        sim.rotation.confirm(s, &original);
        assert_eq!(s.runtime_project.slots[1].servant_id, Some(7));
        s.block("候补用尽".into(), Some("a".into()));
        sim.saved.skip_team_verification = true;
        p.support_servant_id = Some(10);
        p.mystic_code_id = Some(11);
        p.prefer_higher_critical_chance = true;
        p.slots[2].craft_essence_id = Some(123);
        p.slots[2].craft_essence_ids = vec![123, 456];
        sim.saved.sync_rotation_state(state(&p), recheck).unwrap();
        let config = single_battle_config(&sim.saved.config);
        assert_eq!(config.support_servant_id, Some(10));
        assert_eq!(config.mystic_code_id, Some(11));
        // battle.rs resolves recognition and critical preferences at launch
        // from this project, after RunConfig::from_project creates its defaults.
        assert!(
            sim.saved
                .bond_rotation
                .as_ref()
                .unwrap()
                .runtime_project
                .prefer_higher_critical_chance
        );
        assert_eq!(config.support_craft_essence_id, Some(123));
        assert_eq!(config.support_craft_essence_ids, [123, 456]);
        assert!(config.servant_selections.iter().any(|s| s.servant_id == 7));
        assert!(sim.saved.skip_team_verification);
        let s = sim.saved.bond_rotation.as_mut().unwrap();
        assert!(s.blocked().is_none());
        assert_eq!(s.runtime_project.slots[2].craft_essence_id, Some(123));
        assert_eq!(s.full_scan, recheck);
        s.full_scan = true;
        assert_eq!(
            s.check()
                .unwrap()
                .slots(&s.runtime_project)
                .any(|(_, slot)| slot.id == "a"),
            recheck
        );
    }
}

#[test]
fn without_rotation_adopts_edited_owned_slots_and_drops_the_old_exemption() {
    let mut p = party(true);
    let mut sim = setup(&p);
    sim.saved.skip_team_verification = true;
    sim.saved
        .bond_rotation
        .as_mut()
        .unwrap()
        .block("原队候补用尽".into(), Some("b".into()));
    p.slots[1].servant_id = Some(9);
    sim.saved.sync_rotation_state(state(&p), false).unwrap();
    assert!(!sim.saved.skip_team_verification);
    assert!(sim
        .saved
        .config
        .servant_selections
        .iter()
        .any(|s| s.servant_id == 9));
    let s = sim.saved.bond_rotation.as_ref().unwrap();
    assert!(s.blocked().is_none() && s.full_scan);
    assert_eq!(s.runtime_project.slots[1].servant_id, Some(9));
    assert!(s
        .check()
        .unwrap()
        .slots(&s.runtime_project)
        .any(|(_, slot)| slot.id == "b"));
}

#[tokio::test]
async fn crash_after_bond_tap_before_callback_keeps_the_observation_until_progress_is_proven() {
    use super::super::{ChapterRotationOwner, Control};
    for (enabled, locked) in [(false, false), (true, true), (true, false)] {
        let mut p = party(enabled);
        if locked {
            p.bond_rotation
                .as_mut()
                .unwrap()
                .slots
                .retain(|s| s.slot_id != "b");
        }
        let mut sim = setup(&p);
        let quest = 93040401;
        sim.saved.workflow.current_quest_id = Some(quest);
        sim.saved.workflow.stage = ChapterClearStage::Battling;
        sim.saved.prior = Some(sim.observation(quest));
        sim.saved.attempt_id = Some("attempt-1".into());
        sim.saved.awaiting_verification = true;
        let mut owner = ChapterRotationOwner {
            workflow_id: sim.saved.workflow.id.clone(),
            generation: 3,
            attempt_id: "stale".into(),
            scan_before_start: false,
        };
        let mut control = Control {
            working: true,
            generation: 3,
            current: Some(sim.saved.clone()),
            ..Default::default()
        };
        let file = sim.disk.path().join("state.json");
        let obs = observation(Some("阿拉什"));
        assert!(owner
            .record_observation_at(&mut control, &file, &obs)
            .is_err());
        assert!(!file.exists());
        owner.attempt_id = "attempt-1".into();
        let invalid = sim.disk.path().join("not-a-directory");
        std::fs::write(&invalid, b"file").unwrap();
        assert!(owner
            .record_observation_at(&mut control, &invalid.join("state.json"), &obs)
            .is_err());
        assert!(control
            .current
            .as_ref()
            .unwrap()
            .pending_bond_observations
            .is_empty());
        for _ in 0..2 {
            owner
                .record_observation_at(&mut control, &file, &obs)
                .unwrap();
        }
        drop(control);
        sim.reload();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Interrupted);
        assert_eq!(sim.saved.workflow.battle_runs, 0);
        assert_eq!(sim.saved.pending_bond_observations, [obs]);
        sim.saved.sync_rotation_state(state(&p), true).unwrap();
        sim.resume();
        sim.execute().await;
        assert_eq!(sim.saved.workflow.battle_runs, 0);
        assert!(sim.saved.rotation_blocked().is_none());
        assert_eq!(sim.saved.pending_bond_observations.len(), 1);
        sim.actual.get_mut(&quest).unwrap().progress = 1;
        sim.resume();
        // Stop at the next entry to inspect the decision before TeamConfirm.
        sim.cancel_at_entry = true;
        sim.execute().await;
        assert_eq!(sim.saved.workflow.battle_runs, 1);
        assert!(sim.saved.pending_bond_observations.is_empty());
        assert_eq!(sim.battle_calls, 0);
        if !enabled || locked {
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
            let reason = sim.saved.rotation_blocked().unwrap();
            assert!(reason.contains("首通已计入"));
            assert_eq!(reason.contains("锁定槽位"), locked);
        } else {
            assert!(sim.saved.rotation_blocked().is_none());
            let json = serde_json::to_value(&sim.saved.bond_rotation).unwrap();
            assert_eq!(json["dueSlots"], serde_json::json!(["b"]));
        }
    }
}

#[test]
fn battle_callback_merges_previously_journaled_observations_once() {
    let mut sim = setup(&party(false));
    let first = observation(Some("阿拉什"));
    let second = observation(None);
    sim.saved.pending_bond_observations.push(first.clone());
    sim.saved.attempt_id = Some("current".into());
    let outcome = BattleOutcome {
        ap_recovery_usage: Default::default(),
        story_ap_recovery: None,
        bond_observations: vec![second.clone(), second.clone()],
        team_verification_skipped: false,
        attempt_id: "current".into(),
        finished: true,
        returned_to_map: true,
        reached_settlement: true,
        completed: 1,
        cancelled: false,
        stop_after: false,
        error_message: None,
    };
    assert!(account_battle(&mut sim.saved, &outcome));
    assert_eq!(sim.saved.pending_bond_observations, [first, second]);
    assert!(!account_battle(&mut sim.saved, &outcome));
    assert_eq!(sim.saved.workflow.battle_runs, 1);
}

#[test]
fn verified_but_uncommitted_rotation_requires_explicit_discard_even_if_no_quests_remain() {
    use super::super::{discard_saved, Control};
    let mut p = party(true);
    p.bond_rotation.as_mut().unwrap().slots[1].candidates = vec![7];
    let mut sim = setup(&p);
    let mut receipt = plan(&p).unwrap();
    for phase in [
        RotationPhase::Planned,
        RotationPhase::Selecting,
        RotationPhase::Verified,
    ] {
        receipt.phase = phase;
        stage(sim.saved.bond_rotation.as_mut().unwrap(), &receipt, &p).unwrap();
        sim.saved.mark_stopped();
        assert_eq!(
            sim.saved.needs_rotation_verification(),
            receipt.phase != RotationPhase::Planned
        );
    }
    sim.saved.workflow.stage = ChapterClearStage::Completed;
    let mut control = Control {
        current: Some(sim.saved.clone()),
        ..Default::default()
    };
    assert!(control.ensure_replaceable().is_err());
    let file = sim.disk.path().join("chapter-clear-workflow.json");
    discard_saved(&mut control, Some(&sim.saved.workflow.id), &file).unwrap();
    assert!(control.ensure_replaceable().is_ok());
}

#[tokio::test]
async fn mid_battle_activity_end_counts_advanced_progress_and_preserves_bond_decision() {
    for enabled in [false, true] {
        let p = party(enabled);
        let mut sim = setup(&p);
        sim.saved.workflow.mode = ChapterClearMode::FreeQueue;
        let quest = 93040401;
        sim.saved.workflow.current_quest_id = Some(quest);
        sim.saved.prior = Some(sim.observation(quest));
        sim.saved.attempt_id = Some("a1".into());
        sim.saved.awaiting_verification = true;
        sim.saved.pending_bond_observations = vec![observation(Some("阿拉什"))];
        // Activity ends mid-battle: progress advanced 0/2 -> 1/2, AP flipped 0 -> 21.
        sim.actual.get_mut(&quest).unwrap().progress = 1;
        sim.actual.get_mut(&quest).unwrap().ap = 21;
        sim.cancel_at_entry = true;
        sim.execute().await;
        assert_eq!(sim.saved.workflow.battle_runs, 1);
        assert!(!sim.saved.awaiting_verification);
        assert!(sim.saved.pending_bond_observations.is_empty());
        if !enabled {
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
            assert!(sim.saved.rotation_blocked().unwrap().contains("首通已计入"));
            assert_ne!(
                sim.saved.workflow.quests[0].status,
                ChapterClearQuestStatus::Skipped
            );
        } else {
            assert_eq!(
                sim.saved.workflow.quests[0].skip_reason,
                Some(ChapterClearSkipReason::NotZeroAp)
            );
            let json = serde_json::to_value(&sim.saved.bond_rotation).unwrap();
            assert_eq!(json["dueSlots"], serde_json::json!(["b"]));
        }
    }
}

#[tokio::test]
async fn unproven_progress_with_paid_ap_pauses_without_wiping_pending_bond_observation() {
    let p = party(false);
    let mut sim = setup(&p);
    sim.saved.workflow.mode = ChapterClearMode::FreeQueue;
    let quest = 93040401;
    sim.saved.workflow.current_quest_id = Some(quest);
    sim.saved.prior = Some(sim.observation(quest));
    sim.saved.attempt_id = Some("a1".into());
    sim.saved.awaiting_verification = true;
    sim.saved.pending_bond_observations = vec![observation(Some("阿拉什"))];
    // Progress did NOT advance yet, and AP flipped to 21.
    sim.actual.get_mut(&quest).unwrap().ap = 21;
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert_ne!(
        sim.saved.workflow.quests[0].status,
        ChapterClearQuestStatus::Skipped
    );
    assert_eq!(sim.saved.workflow.battle_runs, 0);
    assert!(sim.saved.awaiting_verification);
    assert_eq!(sim.saved.pending_bond_observations.len(), 1);
    assert_eq!(sim.saved.prior.as_ref().and_then(|o| o.ap), Some(21));
}

#[test]
fn legacy_workflow_without_bond_rotation_always_clears_skip_team_verification_on_first_migration() {
    let base = party(false);
    // 1. Legacy journal (bond_rotation == None) lacks owned CE snapshots on RunConfig:
    //    even changing ONLY an owned CE (88 -> 89) MUST clear skip_team_verification.
    let mut ce_edited = base.clone();
    ce_edited.slots[1].craft_essence_id = Some(89);
    for target in [base.clone(), ce_edited] {
        let mut legacy = setup(&base);
        legacy.saved.bond_rotation = None;
        legacy.saved.skip_team_verification = true;
        legacy
            .saved
            .sync_rotation_state(state(&target), true)
            .unwrap();
        assert!(!legacy.saved.skip_team_verification);
    }

    // 2. Switched team ID clears skip_team_verification (both Continue & WithoutRotation).
    let mut team_b = base.clone();
    team_b.id = "team-b".into();
    let mut switched = setup(&base);
    switched.saved.bond_rotation = None;
    switched.saved.skip_team_verification = true;
    switched.saved.workflow.project_id = team_b.id.clone();
    switched
        .saved
        .sync_rotation_state(state(&team_b), false)
        .unwrap();
    assert!(!switched.saved.skip_team_verification);
    assert_eq!(switched.saved.config.project_id, "team-b");

    // 3. WithoutRotation with switched team on an existing rotation state drops block & exemption.
    let mut existing = setup(&party(true));
    existing.saved.skip_team_verification = true;
    existing
        .saved
        .bond_rotation
        .as_mut()
        .unwrap()
        .block("候补用尽".into(), Some("b".into()));
    existing.saved.workflow.project_id = team_b.id.clone();
    existing
        .saved
        .sync_rotation_state(state(&team_b), false)
        .unwrap();
    assert!(!existing.saved.skip_team_verification);
    assert!(existing.saved.rotation_blocked().is_none());
    assert_eq!(
        existing.saved.bond_rotation.as_ref().unwrap().runtime_project.id,
        "team-b"
    );
}

#[tokio::test]
async fn navigation_errors_during_pending_verification_pause_and_preserve_bond_observations() {
    for err_kind in ["spot_locked", "chapter_not_found"] {
        let p = party(false);
        let mut sim = setup(&p);
        sim.saved.workflow.mode = ChapterClearMode::FreeQueue;
        let quest = 93040401;
        sim.saved.workflow.current_quest_id = Some(quest);
        sim.saved.prior = Some(sim.observation(quest));
        sim.saved.attempt_id = Some("a1".into());
        sim.saved.awaiting_verification = true;
        sim.saved.pending_bond_observations = vec![observation(Some("阿拉什"))];
        sim.probe_error = Some(if err_kind == "spot_locked" {
            NavError::SpotLocked("瞬态未读到目标关卡标题".into())
        } else {
            NavError::ChapterNotFound("瞬态未读到章节入口".into())
        });

        // Navigation error while verification is pending MUST pause without skipping or wiping evidence.
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused, "{err_kind}");
        assert_ne!(
            sim.saved.workflow.quests[0].status,
            ChapterClearQuestStatus::Skipped,
            "{err_kind}"
        );
        assert_eq!(sim.saved.workflow.battle_runs, 0, "{err_kind}");
        assert!(sim.saved.awaiting_verification, "{err_kind}");
        assert_eq!(sim.saved.pending_bond_observations.len(), 1, "{err_kind}");

        // Recovery after transient navigation error counts the attempt ONCE and triggers bond pause.
        sim.actual.get_mut(&quest).unwrap().progress = 1;
        sim.resume();
        sim.execute().await;
        assert_eq!(sim.saved.workflow.battle_runs, 1, "{err_kind}");
        assert!(!sim.saved.awaiting_verification, "{err_kind}");
        assert!(sim.saved.pending_bond_observations.is_empty(), "{err_kind}");
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused, "{err_kind}");
        assert!(
            sim.saved.rotation_blocked().unwrap().contains("首通已计入"),
            "{err_kind}"
        );
    }
}

#[test]
fn skip_current_chapter_advances_multi_chapter_queue_and_enforces_safety_guards() {
    use super::super::{workflow::skip_current_chapter, ChapterClearQuestProgress};
    let p = party(true);
    let mut sim = setup(&p);
    sim.saved.workflow.mode = ChapterClearMode::FreeQueue;
    sim.saved.workflow.stage = ChapterClearStage::Paused;
    sim.saved.workflow.paused_by_activity_end = true;
    sim.saved.consecutive_not_zero_ap = 3;
    sim.saved.workflow.quests = vec![
        ChapterClearQuestProgress {
            catalog_ap: None,
            catalog_phases: None,
            special_reason: None,
            clear_dependencies: vec![],
            quest_id: 30701,
            chapter_id: 307,
            chapter_name: "平安京".into(),
            title: "侍从池领".into(),
            spot: "七条四坊".into(),
            status: ChapterClearQuestStatus::Skipped,
            skip_reason: Some(ChapterClearSkipReason::NotZeroAp),
            completed_runs: 0,
            observed_remaining: None,
            message: "当前消耗 21 AP".into(),
            special_quest: false,
            assigned_team_name: None,
        },
        ChapterClearQuestProgress {
            catalog_ap: None,
            catalog_phases: None,
            special_reason: None,
            clear_dependencies: vec![],
            quest_id: 30702,
            chapter_id: 307,
            chapter_name: "平安京".into(),
            title: "中川附近".into(),
            spot: "贵族宅邸".into(),
            status: ChapterClearQuestStatus::Pending,
            skip_reason: None,
            completed_runs: 0,
            observed_remaining: None,
            message: "待读取".into(),
            special_quest: false,
            assigned_team_name: None,
        },
        ChapterClearQuestProgress {
            catalog_ap: None,
            catalog_phases: None,
            special_reason: None,
            clear_dependencies: vec![],
            quest_id: 30703,
            chapter_id: 307,
            chapter_name: "平安京".into(),
            title: "天子南面".into(),
            spot: "朱雀门".into(),
            status: ChapterClearQuestStatus::Pending,
            skip_reason: None,
            completed_runs: 0,
            observed_remaining: None,
            message: "待读取".into(),
            special_quest: false,
            assigned_team_name: None,
        },
        ChapterClearQuestProgress {
            catalog_ap: None,
            catalog_phases: None,
            special_reason: None,
            clear_dependencies: vec![],
            quest_id: 30801,
            chapter_id: 308,
            chapter_name: "阿瓦隆".into(),
            title: "康沃尔".into(),
            spot: "康沃尔".into(),
            status: ChapterClearQuestStatus::Pending,
            skip_reason: None,
            completed_runs: 0,
            observed_remaining: None,
            message: "待读取".into(),
            special_quest: false,
            assigned_team_name: None,
        },
    ];
    sim.saved.workflow.current_quest_id = Some(30702);

    // Reject single-chapter Free mode, paused_in_battle, awaiting_verification, pending bond obs,
    // and unreconciled rotation verification receipt — and verify can_skip_current_chapter mirrors every guard.
    assert!(super::super::workflow::can_skip_current_chapter(&sim.saved));

    let mut single = sim.saved.clone();
    single.workflow.mode = ChapterClearMode::Free;
    assert!(!super::super::workflow::can_skip_current_chapter(&single));
    assert!(skip_current_chapter(&mut single).is_err());

    let mut in_battle = sim.saved.clone();
    in_battle.workflow.paused_in_battle = true;
    assert!(!super::super::workflow::can_skip_current_chapter(&in_battle));
    assert!(skip_current_chapter(&mut in_battle).is_err());

    let mut pending_verify = sim.saved.clone();
    pending_verify.awaiting_verification = true;
    assert!(!super::super::workflow::can_skip_current_chapter(&pending_verify));
    assert!(skip_current_chapter(&mut pending_verify).is_err());

    let mut pending_bond = sim.saved.clone();
    pending_bond.pending_bond_observations = vec![observation(Some("阿拉什"))];
    assert!(!super::super::workflow::can_skip_current_chapter(&pending_bond));
    assert!(skip_current_chapter(&mut pending_bond).is_err());

    let mut pending_rotation = sim.saved.clone();
    let mut rot_party = party(true);
    rot_party.bond_rotation.as_mut().unwrap().slots[1].candidates = vec![7];
    let mut rot_state = ChapterRotationState::new(rot_party.clone(), Default::default()).unwrap();
    let mut receipt = plan(&rot_party).unwrap();
    stage(&mut rot_state, &receipt, &rot_party).unwrap();
    receipt.phase = RotationPhase::Selecting;
    stage(&mut rot_state, &receipt, &rot_party).unwrap();
    pending_rotation.bond_rotation = Some(rot_state);
    assert!(pending_rotation.needs_rotation_verification());
    assert!(!super::super::workflow::can_skip_current_chapter(&pending_rotation));
    assert!(skip_current_chapter(&mut pending_rotation).is_err());

    // Valid skip on Chapter 307 skips ONLY remaining quests in 307 and leaves 308 untouched.
    let skipped = skip_current_chapter(&mut sim.saved).unwrap();
    assert_eq!(skipped, 2);
    assert_eq!(
        sim.saved.workflow.quests[0].skip_reason,
        Some(ChapterClearSkipReason::NotZeroAp)
    );
    assert_eq!(
        sim.saved.workflow.quests[1].skip_reason,
        Some(ChapterClearSkipReason::UserSkipped)
    );
    assert_eq!(
        sim.saved.workflow.quests[2].skip_reason,
        Some(ChapterClearSkipReason::UserSkipped)
    );
    assert_eq!(
        sim.saved.workflow.quests[3].status,
        ChapterClearQuestStatus::Pending
    );
    assert_eq!(sim.saved.workflow.current_quest_id, None);
    assert!(!sim.saved.workflow.paused_by_activity_end);
    assert_eq!(sim.saved.consecutive_not_zero_ap, 0);
}

/// The saved team as the next read of projects.json returns it.
fn saved_after(p: &Project, swaps: &[(Project, Project)]) -> Project {
    use crate::commands::projects::{follow_seats, read_projects_from_path, write_projects_to_path};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("projects.json");
    let mut saved = p.clone();
    for (before, after) in swaps {
        assert!(follow_seats(&mut saved, before, after));
    }
    write_projects_to_path(&path, &[saved]).unwrap();
    read_projects_from_path(&path).unwrap().remove(0)
}

#[test]
fn a_swap_written_to_the_saved_team_is_not_taken_for_an_edit_by_the_player() {
    let mut p = party(true);
    p.bond_rotation.as_mut().unwrap().slots[1].candidates = vec![7];
    let p = saved_after(&p, &[]);
    let mut sim = setup(&p);
    sim.rotation.full = true;
    let config = single_battle_config(&sim.saved.config);
    let s = sim.saved.bond_rotation.as_mut().unwrap();
    sim.rotation.confirm(s, &config);
    let after = s.runtime_project.clone();
    assert_eq!(after.slots[1].servant_id, Some(7));
    let followed = saved_after(&p, &[(p.clone(), after)]);
    assert_eq!(followed.slots[1].servant_id, Some(7));
    // Closed right after the swap, with the workflow saved but not yet the team,
    // or with both saved but not yet settled.
    let closed: ChapterRotationState =
        serde_json::from_value(serde_json::to_value(&*s).unwrap()).unwrap();
    for saved in [&p, &followed] {
        let mut resumed = closed.clone();
        assert!(!resumed.refresh(state(saved), true).unwrap());
        assert_eq!(resumed.runtime_project.slots[1].servant_id, Some(7));
        // The next swap is checked against the same team.
        resumed.followed();
        assert!(!resumed.refresh(state(&followed), true).unwrap());
    }

    let mut settled = closed.clone();
    settled.followed();
    let record = serde_json::to_value(&settled).unwrap();
    assert!(record.get("unfollowed").is_none());
    // From here on the old servant in that seat is the player's own choice.
    assert!(settled.clone().refresh(state(&p), true).unwrap());
    let mut edited = followed.clone();
    edited.slots[0].servant_id = Some(9);
    for mut open in [closed, settled] {
        assert!(open.refresh(state(&edited), true).unwrap());
        assert_eq!(open.runtime_project.slots[0].servant_id, Some(9));
    }
}
