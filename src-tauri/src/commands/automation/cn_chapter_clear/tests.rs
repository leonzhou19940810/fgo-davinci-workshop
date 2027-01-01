use super::ledger::{load_claimed_set_from, record_claimed_at};
use super::workflow::{
    account_battle, drive, eligible, new_free_queue_saved, new_saved, pause, prepare_auto_resume,
    prepare_retry_skipped, refresh_counts, BattleOutcome, Port,
};
use super::{
    interrupted, ChapterClearMode, ChapterClearQuestStatus, ChapterClearSkipReason,
    ChapterClearStage, Saved,
};
use crate::commands::automation::cn_chapter::{CardEntry, ChapterQuestObservation, NavError};
use crate::commands::quest_guide::ChapterClearPlan;
use crate::commands::quest_guide::ChapterClearQuest;
use crate::runner::RunConfig;
use crate::storage::{read_json_or_default, write_json_atomic};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone)]
struct SimQuest {
    total: u32,
    progress: u32,
    ap: u32,
    unknown: bool,
}
mod bond_rotation;
mod free_apples;

/// Two free quests, neither started.
pub(super) fn queue_saved_for_recheck() -> Saved {
    Simulation::new(2).saved
}

struct Simulation {
    /// AP from one apple, in the order they are eaten. The last one repeats.
    apple_ap: Vec<u32>,
    refill_returns_to_list: bool,
    refill_error: Option<String>,
    /// The runner could not name the page behind the dialog.
    refill_unnamed: bool,
    refill_stays_open: bool,
    refills: Vec<RunConfig>,
    ap_prompt_open: bool,
    rotation: bond_rotation::Game,
    claimed: Vec<u32>,
    coordinator: crate::device_operation::DeviceOperationCoordinator,
    navigation: Option<crate::device_operation::DeviceOperationLease>,
    in_battle: bool,
    saved: Saved,
    disk: tempfile::TempDir,
    actual: BTreeMap<u32, SimQuest>,
    battle_calls: u32,
    ap: u32,
    quartz: u32,
    teapots: u32,
    storm_pods: u32,
    apples: u32,
    cancelled: bool,
    cancel_at_entry: bool,
    fail_battle: bool,
    cancel_child: bool,
    paused_by_manual_stop: bool,
    skip_first_check: bool,
    failed_settlement: Option<u32>,
    fatal_diagnosis_after: Option<u32>,
    stop_after: bool,
    no_progress: bool,
    /// Looks after each battle that still show the card from before it.
    late_card: u32,
    /// The late card has no readable progress at all.
    late_card_blank: bool,
    late_looks: u32,
    card_waits: u32,
    disconnect_after_win: bool,
    probe_error: Option<NavError>,
    entered_ap: Option<u32>,
    configs: Vec<serde_json::Value>,
    skipped_checks: Vec<bool>,
}
impl Simulation {
    fn new(count: u32) -> Self {
        let project =
            crate::commands::projects::new_project("首通队伍".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.repeat_mission = true;
        config.max_mission_runs = Some(99);
        config.use_teapot = true;
        config.use_storm_pod = true;
        config.ap_recovery_items = vec![crate::runner::ApRecoveryItem::Rainbow];
        let plan = ChapterClearPlan {
            chapter_id: 404,
            chapter_name: "奏章Ⅲ".into(),
            quests: (0..count)
                .map(|n| ChapterClearQuest {
                    clear_dependencies: Vec::new(),
                    quest_id: 93040401 + n,
                    name: format!("自由关卡{}", n + 1),
                    spot: format!("地点{}", n + 1),
                    phase_count: Some(if n % 2 == 0 { 2 } else { 3 }),
                    reward_count: Some(1),
                    recommend_lv: None,
                    no_battle: false,
                    no_continue: false,
                    battle_intel: None,
                })
                .collect(),
        };
        let actual = plan
            .quests
            .iter()
            .map(|q| {
                (
                    q.quest_id,
                    SimQuest {
                        total: q.phase_count.unwrap(),
                        progress: 0,
                        ap: 0,
                        unknown: false,
                    },
                )
            })
            .collect();
        let saved = new_saved(config, plan, Some("test-device".into()));
        Self {
            apple_ap: vec![100],
            refill_returns_to_list: false,
            refill_error: None,
            refill_unnamed: false,
            refill_stays_open: false,
            refills: vec![],
            ap_prompt_open: false,
            rotation: Default::default(),
            claimed: vec![],
            coordinator: Default::default(),
            navigation: None,
            in_battle: false,
            saved,
            disk: tempfile::tempdir().unwrap(),
            actual,
            battle_calls: 0,
            ap: 100,
            quartz: 12,
            teapots: 4,
            storm_pods: 6,
            apples: 3,
            cancelled: false,
            cancel_at_entry: false,
            fail_battle: false,
            cancel_child: false,
            paused_by_manual_stop: false,
            skip_first_check: false,
            failed_settlement: None,
            fatal_diagnosis_after: None,
            stop_after: false,
            no_progress: false,
            late_card: 0,
            late_card_blank: false,
            late_looks: 0,
            card_waits: 0,
            disconnect_after_win: false,
            probe_error: None,
            entered_ap: None,
            configs: Vec::new(),
            skipped_checks: Vec::new(),
        }
    }
    fn observation(&self, id: u32) -> ChapterQuestObservation {
        let q = &self.actual[&id];
        ChapterQuestObservation {
            quest_id: id,
            title: format!("关卡{id}"),
            spot: "模拟地点".into(),
            ap: Some(q.ap),
            progress: (!q.unknown).then_some(q.progress),
            total: (!q.unknown).then_some(q.total),
            reward_claimed: (!q.unknown).then_some(q.progress >= q.total),
            first_clear_crystal: (!q.unknown).then_some(true),
            evidence: "隔离模拟关卡画面".into(),
        }
    }
    async fn execute(&mut self) {
        if let Err(error) = drive(self).await {
            if !self.cancelled {
                let mut saved = self.saved.clone();
                pause(&mut saved, error);
                self.save(saved).unwrap();
            }
        }
    }
    fn reload(&mut self) {
        let mut saved: Saved =
            read_json_or_default::<Option<Saved>>(&self.disk.path().join("state.json"), "模拟状态")
                .unwrap()
                .unwrap();
        interrupted(&mut saved);
        self.saved = saved;
    }
    fn resume(&mut self) {
        self.cancelled = false;
        self.saved.workflow.stage = ChapterClearStage::Scanning;
    }
}
impl Port for Simulation {
    fn record_claimed(&mut self, id: u32) {
        self.claimed.push(id);
    }
    fn read(&self) -> Result<Saved, String> {
        if self.cancelled {
            Err("模拟停止".into())
        } else {
            Ok(self.saved.clone())
        }
    }
    fn save(&mut self, mut saved: Saved) -> Result<(), String> {
        if self.cancelled {
            return Err("模拟停止".into());
        }
        refresh_counts(&mut saved.workflow);
        super::workflow::sync_workflow_flags(&mut saved);
        write_json_atomic(
            &self.disk.path().join("state.json"),
            &Some(&saved),
            "模拟状态",
        )?;
        self.saved = saved;
        Ok(())
    }
    fn release_navigation(&mut self) {
        self.navigation = None;
    }
    async fn in_battle(&mut self) -> Result<bool, String> {
        if self.fatal_diagnosis_after == Some(self.battle_calls) {
            super::runtime::diagnostic_screen(Err(crate::screen::CvError::TemplateLoad {
                message: "unreadable template".into(),
                key: Some("battle/attack".into()),
                path: Some("/tmp/attack.png".into()),
            }))?;
        }
        Ok(self.in_battle)
    }
    async fn probe(&mut self, id: u32, _settle: bool) -> Result<ChapterQuestObservation, NavError> {
        if let Some(err) = self.probe_error.take() {
            return Err(err);
        }
        if self.navigation.is_none() {
            if self.in_battle().await? && self.battle_calls > 0 {
                return Err(NavError::InBattle);
            }
            self.navigation = Some(self.coordinator.reserve(
                crate::device_operation::DeviceOperation::NavigateMenus)?);
        }
        let mut view = self.observation(id);
        if self.late_looks > 0 {
            self.late_looks -= 1;
            view.progress = view.progress.map(|n| n - 1).filter(|_| !self.late_card_blank);
            view.total = view.total.filter(|_| !self.late_card_blank);
            view.reward_claimed = Some(false);
        }
        Ok(view)
    }
    async fn wait_for_card(&mut self) {
        self.card_waits += 1;
    }
    async fn enter(&mut self, id: u32, expected_ap: u32) -> Result<(ChapterQuestObservation, CardEntry), String> {
        assert!(self.navigation.is_some(), "probe and entry must share ownership");
        if let Some(ap) = self.entered_ap {
            self.actual.get_mut(&id).unwrap().ap = ap;
        }
        if self.cancel_at_entry {
            self.cancelled = true;
            self.saved.workflow.stage = ChapterClearStage::Stopped;
            write_json_atomic(
                &self.disk.path().join("state.json"),
                &Some(&self.saved),
                "模拟停止",
            )?;
            return Err("模拟停止".into());
        }
        let observation = self.observation(id);
        eligible(&observation, self.saved.workflow.allow_natural_ap)?;
        if observation.ap != Some(expected_ap) {
            return Err("AP 已变化".into());
        }
        assert!(!self.ap_prompt_open, "the AP dialog still covers the list");
        self.ap_prompt_open = self.ap < expected_ap;
        let entry = if self.ap_prompt_open { CardEntry::OutOfAp } else { CardEntry::Arrived };
        Ok((observation, entry))
    }
    async fn refill(&mut self, config: RunConfig) -> Result<BattleOutcome, String> {
        use crate::runner::StoryApRecoveryOutcome::*;
        self.coordinator.require_idle().expect("the refill needs the device");
        assert!(self.ap_prompt_open && config.story_recovery_only && config.story_clear);
        self.refills.push(config);
        let mut usage = crate::runner::BattleRunApRecoveryUsage::default();
        let spent = self.apples > 0 && self.refill_error.is_none();
        if spent {
            let index = (self.refills.len() - 1).min(self.apple_ap.len() - 1);
            self.apples -= 1;
            self.ap += self.apple_ap[index];
            self.ap_prompt_open = false;
            usage.gold = 1;
        }
        Ok(BattleOutcome {
            ap_recovery_usage: usage,
            story_ap_recovery: match (&self.refill_error, spent) {
                (None, true) if self.refill_unnamed => Some(UncertainOutcome),
                (Some(_), _) => None,
                (None, true) => Some(ConsumedAndClosed),
                (None, false) => Some(DepletedOrLimitReached),
            },
            bond_observations: vec![],
            team_verification_skipped: false,
            returned_to_map: false,
            reached_settlement: false,
            attempt_id: "refill".into(),
            finished: self.refill_error.is_none() && !self.refill_unnamed,
            completed: 0,
            cancelled: false,
            stop_after: false,
            error_message: self.refill_error.clone().or_else(|| {
                self.refill_unnamed.then(|| UncertainOutcome.pause_reason().unwrap().into())
            }),
        })
    }
    async fn after_refill(
        &mut self,
        _view: &ChapterQuestObservation,
        ap: u32,
    ) -> Result<Option<CardEntry>, String> {
        if self.refill_returns_to_list {
            return Ok(None);
        }
        self.ap_prompt_open = self.ap < ap || self.refill_stays_open;
        Ok(Some(if self.ap_prompt_open { CardEntry::OutOfAp } else { CardEntry::Arrived }))
    }
    async fn dismiss_ap_prompt(&mut self) -> Result<(), String> {
        self.ap_prompt_open = false;
        Ok(())
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        self.coordinator.require_idle().expect("battle cannot start under a navigation lease");
        assert_eq!(config.max_mission_runs, Some(1));
        assert!(!config.repeat_mission);
        assert_eq!(config.use_teapot, self.saved.workflow.use_teapot);
        assert!(!config.use_storm_pod);
        assert!(config.ap_recovery_items.is_empty());
        assert!(config.chapter_clear);
        if let Some(state) = &mut self.saved.bond_rotation {
            self.rotation.confirm(state, &config);
            if state.blocked().is_some() {
                return Ok(BattleOutcome {
                    ap_recovery_usage: Default::default(),
                    story_ap_recovery: None,
                    bond_observations: vec![],
                    team_verification_skipped: config.skip_team_verification,
                    returned_to_map: false,
                    reached_settlement: false,
                    attempt_id: attempt,
                    finished: false,
                    completed: 0,
                    cancelled: false,
                    stop_after: false,
                    error_message: Some("编队确认失败".into()),
                });
            }
        }
        self.skipped_checks.push(config.skip_team_verification);
        self.configs.push(serde_json::to_value(&config).unwrap());
        self.battle_calls += 1;
        if !self.fail_battle && !self.no_progress {
            let q = self
                .actual
                .get_mut(&self.saved.workflow.current_quest_id.unwrap())
                .unwrap();
            assert!(self.saved.workflow.allow_natural_ap || q.ap == 0);
            self.ap -= q.ap;
            assert!(q.progress < q.total);
            q.progress += 1;
            self.late_looks = self.late_card;
            if q.progress == q.total {
                self.quartz += 1;
            }
        }
        if self.disconnect_after_win {
            self.disconnect_after_win = false;
            return Err("模拟结算返回前断线".into());
        }
        let bond_observations = self
            .rotation
            .events
            .remove(&self.battle_calls)
            .unwrap_or_default();
        self.rotation.full |= bond_observations
            .iter()
            .any(|o| o.servant_name.as_deref() == Some("阿拉什") && o.level == Some(10));
        let outcome = BattleOutcome {
            ap_recovery_usage: Default::default(),
            story_ap_recovery: None,
            bond_observations,
            team_verification_skipped: self.skip_first_check && self.battle_calls == 1,
            returned_to_map: false,
            reached_settlement: self.failed_settlement.is_some(),
            attempt_id: attempt,
            finished: !self.fail_battle && self.failed_settlement.is_none(),
            completed: self.failed_settlement.unwrap_or(if self.fail_battle { 0 } else { 1 }),
            cancelled: self.cancel_child,
            stop_after: self.stop_after,
            error_message: None,
        };
        self.paused_by_manual_stop = outcome.manually_stopped();
        Ok(outcome)
    }
}

#[test]
fn saved_team_verification_decision_round_trips_independently_of_battle_config() {
    let mut saved = Simulation::new(1).saved;
    saved.skip_team_verification = true;
    saved.config.skip_team_verification = true;
    let restored: Saved = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
    assert!(restored.skip_team_verification);
    assert!(!restored.config.skip_team_verification);
}

mod cn_active_workflows {
    use super::super::{journal_path, load_at, ChapterClearWorkflow, ChapterClearWorkflowStore};
    use super::*;
    use crate::commands::automation::{
        CnActiveWorkflows, DismissWorkflowDockItem, WorkflowDockDismissalStore,
    };

    fn dock_chapter(
        store: &WorkflowDockDismissalStore,
        root: &std::path::Path,
        items: &[DismissWorkflowDockItem],
    ) -> Option<ChapterClearWorkflow> {
        store
            .snapshot(
                root,
                || {
                    let mut state = super::super::Control::default();
                    load_at(&journal_path(root), &mut state)?;
                    Ok(CnActiveWorkflows {
                        chapter_clear: state.view(),
                        ..Default::default()
                    })
                },
                items,
                false,
            )
            .unwrap()
            .chapter_clear
    }

    #[tokio::test]
    async fn early_shutdown_after_read_only_seed_preserves_recoverable_journals() {
        for stage in [ChapterClearStage::Paused, ChapterClearStage::Interrupted] {
            let mut sim = Simulation::new(1);
            sim.saved.workflow.stage = stage;
            let root = sim.disk.path();
            let file = journal_path(root);
            write_json_atomic(&file, &sim.saved, "test").unwrap();
            let before = std::fs::read(&file).unwrap();
            let runtime = ChapterClearWorkflowStore::default();
            let dock = WorkflowDockDismissalStore::default();
            dock.seed_workflow_dock(root).await.unwrap();
            assert!(!runtime.0.lock().unwrap().loaded);
            assert!(runtime.stop_for_profile(&file).is_none());
            assert_eq!(std::fs::read(&file).unwrap(), before);
            assert!(!root.join("workflow-dock-dismissals.json").exists());

            let restarted = WorkflowDockDismissalStore::default();
            let restored = dock_chapter(&restarted, root, &[]).unwrap();
            assert_eq!(restored.stage, stage);
            assert_eq!(restored.id, sim.saved.workflow.id);
            assert_eq!(std::fs::read(&file).unwrap(), before);
        }
    }

    #[tokio::test]
    async fn retry_finishing_between_polls_rejects_the_previous_execution_token() {
        let mut sim = Simulation::new(1);
        let root = sim.disk.path().to_owned();
        let file = journal_path(&root);
        sim.saved.workflow.stage = ChapterClearStage::Completed;
        sim.saved.workflow.quests[0].status = ChapterClearQuestStatus::Skipped;
        sim.saved.workflow.quests[0].skip_reason = Some(ChapterClearSkipReason::Locked);
        let mut legacy = serde_json::to_value(&sim.saved).unwrap();
        legacy["workflow"]
            .as_object_mut()
            .unwrap()
            .remove("dockRevision");
        write_json_atomic(&file, &legacy, "test").unwrap();
        let dock = WorkflowDockDismissalStore::default();
        dock.seed_workflow_dock(&root).await.unwrap();
        assert!(dock_chapter(&dock, &root, &[]).is_none());

        sim.saved = read_json_or_default::<Option<Saved>>(&file, "test")
            .unwrap()
            .unwrap();
        let id = sim.saved.workflow.id.clone();
        assert_eq!(sim.saved.workflow.dock_token(), format!("{id}:0"));
        sim.saved.begin_skipped_retry().unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Scanning);
        assert_eq!(sim.saved.workflow.dock_revision, 1);
        // No dock read between starting the retry and persisting its completion.
        sim.execute().await;
        sim.reload();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        write_json_atomic(&file, &sim.saved, "test").unwrap();
        let completed = dock_chapter(&dock, &root, &[]).unwrap();
        assert_eq!(completed.dock_token(), format!("{id}:1"));
        assert_eq!(serde_json::json!(completed)["dockRevision"], 1);
        let click = |revision| {
            serde_json::from_value(serde_json::json!({
                "kind": "chapterClear", "token": format!("{id}:{revision}")
            }))
            .unwrap()
        };
        assert!(dock_chapter(&dock, &root, &[click(0)]).is_some());
        assert!(dock_chapter(&dock, &root, &[click(1)]).is_none());
        assert_eq!(
            read_json_or_default::<Option<Saved>>(&file, "test")
                .unwrap()
                .unwrap()
                .workflow
                .stage,
            ChapterClearStage::Completed
        );
    }

    #[test]
    fn resuming_a_stopped_journal_changes_the_dock_token() {
        let mut workflow = Simulation::new(1).saved.workflow;
        let original = workflow.dock_token();
        workflow.stage = ChapterClearStage::Stopped;
        workflow.restart_scanning();
        assert_ne!(workflow.dock_token(), original);
        assert_eq!(workflow.stage, ChapterClearStage::Scanning);
    }
}

#[tokio::test]
async fn skipping_team_check_survives_battles_and_resume_but_not_a_new_workflow() {
    let mut sim = Simulation::new(2);
    sim.skip_first_check = true;
    sim.stop_after = true;
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(sim.skipped_checks, [false]);
    sim.reload();
    assert!(sim.saved.skip_team_verification);
    sim.stop_after = false;
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!(sim.skipped_checks, [false, true, true, true, true]);

    let mut fresh = Simulation::new(1);
    assert!(!fresh.saved.skip_team_verification);
    fresh.execute().await;
    assert_eq!(fresh.skipped_checks, [false, false]);
}

#[tokio::test]
async fn failed_first_battle_still_remembers_skipped_team_check() {
    let mut sim = Simulation::new(1);
    sim.skip_first_check = true;
    sim.fail_battle = true;
    sim.execute().await;
    sim.reload();
    assert!(sim.saved.skip_team_verification);
    assert_eq!(sim.saved.workflow.battle_runs, 0);
}

#[test]
fn effective_verification_matrix_includes_real_free_story_and_farming_configs() {
    use crate::commands::automation::{
        battle::resolve_effective_verify_skill_activation, effective_recognition_settings,
    };
    use crate::commands::settings::RecognitionSettings;
    use crate::models::ProjectRecognitionSettings;
    let base = Simulation::new(1).saved.config;
    for global in [false, true] {
        for project in [None, Some(false), Some(true)] {
            let settings = effective_recognition_settings(
                RecognitionSettings {
                    verify_skill_activation: global,
                    ..Default::default()
                },
                project.map(|v| ProjectRecognitionSettings {
                    verify_skill_activation: Some(v),
                    ..Default::default()
                }),
            );
            for (config, expected) in [
                (base.clone(), project.unwrap_or(global)),
                (super::workflow::single_battle_config(&base), true),
                (
                    super::workflow::single_story_battle_config(&base, false),
                    true,
                ),
                (
                    super::workflow::single_story_battle_config(&base, true),
                    true,
                ),
            ] {
                let verify =
                    resolve_effective_verify_skill_activation(config.chapter_clear, &settings);
                assert_eq!(verify, expected);
                use crate::runner::{decide_unavailable_skill_action, SkillUnavailableAction::*};
                let action =
                    |attempt| decide_unavailable_skill_action(config.story_clear, attempt, verify);
                assert_eq!(
                    action(0),
                    if config.story_clear {
                        SkipAndContinue
                    } else if verify {
                        RetryTap
                    } else {
                        FailBattle
                    }
                );
                assert_eq!(
                    action(1),
                    if config.story_clear {
                        SkipAndContinue
                    } else {
                        FailBattle
                    }
                );
            }
        }
    }
}

#[tokio::test]
async fn natural_ap_is_opt_in_and_checks_the_live_price() {
    let mut sim = Simulation::new(1);
    let mut legacy = serde_json::to_value(&sim.saved.workflow).unwrap();
    legacy.as_object_mut().unwrap().remove("allowNaturalAp");
    assert!(
        !serde_json::from_value::<super::ChapterClearWorkflow>(legacy)
            .unwrap()
            .allow_natural_ap
    );
    for q in sim.actual.values_mut() {
        q.ap = 20;
    }
    sim.saved.workflow.allow_natural_ap = true;
    sim.execute().await;
    assert_eq!((sim.battle_calls, sim.ap, sim.apples), (2, 60, 3));
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    let mut changed = Simulation::new(1);
    changed.saved.workflow.allow_natural_ap = true;
    changed.entered_ap = Some(19);
    changed.execute().await;
    assert_eq!(changed.battle_calls, 0);
}

#[tokio::test]
async fn natural_ap_pauses_on_recovery_and_keeps_the_policy_across_reload() {
    let mut sim = Simulation::new(1);
    sim.saved.workflow.allow_natural_ap = true;
    sim.actual.values_mut().next().unwrap().ap = 20;
    sim.ap = 25;
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert!(sim.saved.workflow.message.contains("体力不足"));
    assert!(sim.refills.is_empty() && !sim.ap_prompt_open);
    assert_eq!(
        (
            sim.battle_calls,
            sim.ap,
            sim.apples,
            sim.quartz,
            sim.teapots,
            sim.storm_pods
        ),
        (1, 5, 3, 12, 4, 6)
    );
    sim.reload();
    assert!(sim.saved.workflow.allow_natural_ap);
    assert!(!sim.saved.workflow.can_safe_retreat_zero_ap);
    sim.ap = 20;
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!((sim.battle_calls, sim.ap, sim.apples), (2, 0, 3));
}

#[tokio::test]
async fn single_manual_skip_does_not_report_a_claim_or_start_a_battle() {
    let mut sim = Simulation::new(1);
    sim.saved.workflow.current_quest_id = Some(sim.saved.workflow.quests[0].quest_id);
    pause(&mut sim.saved, "未确认".into());
    super::workflow::skip_current(&mut sim.saved).unwrap();
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!(sim.saved.workflow.completed_quests, 0);
    assert_eq!(sim.saved.workflow.skipped_quests, 1);
    assert!(!sim.saved.workflow.message.contains("已领取"));
    assert_eq!((sim.battle_calls, sim.quartz), (0, 12));
}

#[test]
fn only_an_explicit_wait_releases_the_menu_for_ap_cleanup() {
    use crate::device_operation::DeviceOperation::NavigateMenus;
    for (stage, manual, cleanup) in [
        (ChapterClearStage::Scanning, false, false),
        (ChapterClearStage::WaitingAp, false, true),
        (ChapterClearStage::Paused, false, false),
        (ChapterClearStage::WaitingAp, true, false),
    ] {
        let mut sim = Simulation::new(1);
        sim.saved.workflow.mode = ChapterClearMode::StoryPush;
        sim.saved.workflow.stage = stage;
        sim.saved.workflow.awaiting_manual_confirmation = manual;
        sim.navigation = Some(sim.coordinator.reserve(NavigateMenus).unwrap());
        assert!(sim.coordinator.reserve(NavigateMenus).is_err());
        assert_eq!(
            super::runtime::finish_drive(&mut sim, Ok(())),
            Ok(cleanup)
        );
        let _fresh = sim.coordinator.reserve(NavigateMenus).unwrap();
    }
}

#[test]
fn outer_recheck_never_converts_apple_failure_or_uncertainty_into_natural_wait() {
    let mut sim = Simulation::new(1);
    sim.saved.config.story_push_allow_apple_recovery = true;
    sim.saved.enable_story_push(None, None);
    pause(&mut sim.saved, "识别失败".into());
    assert_eq!(
        super::runtime::finish_drive(&mut sim, Ok(())),
        Ok(false)
    );
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(sim.saved.workflow.message, "识别失败");
}

#[test]
fn p10_defers_during_manual_chapter_even_between_device_leases() {
    use crate::sync_util::MutexExt;
    use std::sync::{atomic::AtomicBool, Arc};
    let scheduler = Arc::new(AtomicBool::new(false));
    let store = super::ChapterClearWorkflowStore::default();
    let sim = Simulation::new(1);
    let file = sim.disk.path().join("workflow.json");
    let id = sim.saved.workflow.id.clone();
    store
        .0
        .lock_or_recover()
        .begin_new(sim.saved, &file)
        .unwrap();
    assert!(sim.coordinator.require_idle().is_ok());
    assert!(store.should_defer_terminal_check(&scheduler));
    store.0.lock_or_recover().scheduler_binding = Some((id, scheduler.clone()));
    assert!(!store.should_defer_terminal_check(&scheduler));
    assert!(store.should_defer_terminal_check(&Arc::new(AtomicBool::new(false))));
    store.0.lock_or_recover().working = false;
    assert!(!store.should_defer_terminal_check(&scheduler));
}

#[tokio::test]
async fn navigation_lease_is_released_on_success_pause_error_and_cancellation() {
    use crate::device_operation::DeviceOperation;
    for mode in 0..4 {
        let mut sim = Simulation::new(2);
        match mode {
            1 => sim.actual.values_mut().next().unwrap().unknown = true,
            2 => sim.entered_ap = Some(20),
            3 => sim.cancel_at_entry = true,
            _ => {}
        }
        let result = drive(&mut sim).await;
        assert_eq!(result.is_err(), mode >= 2);
        assert_eq!(sim.battle_calls, if mode == 0 { 5 } else { 0 });
        let _next = sim
            .coordinator
            .reserve(DeviceOperation::NavigateMenus)
            .unwrap();
    }
}

#[tokio::test]
async fn failed_battle_diagnosis_survives_reload_and_resume_requires_live_zero_ap() {
    let mut sim = Simulation::new(1);
    sim.fail_battle = true;
    sim.in_battle = true;
    sim.execute().await;
    sim.reload();
    assert!(sim.saved.workflow.paused_in_battle && !sim.saved.workflow.can_safe_retreat_zero_ap);
    assert!(sim.saved.workflow.message.contains("战斗局内"));
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.battle_calls, 1);
    assert!(!sim.saved.workflow.can_safe_retreat_zero_ap);
    sim.in_battle = false;
    sim.actual.values_mut().next().unwrap().ap = 21;
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.battle_calls, 1);
    assert!(!sim.saved.workflow.can_safe_retreat_zero_ap);
}

#[test]
fn retreat_requires_matching_persisted_free_zero_ap_and_battle_pause_even_with_a_stale_true_flag() {
    use super::workflow::{safe_retreat_target, skip_current, sync_workflow_flags};
    let sim = Simulation::new(1);
    let id = sim.saved.workflow.quests[0].quest_id;
    let mut saved = sim.saved.clone();
    saved.workflow.current_quest_id = Some(id);
    saved.workflow.paused_in_battle = true;
    saved.attempt_id = Some("original".into());
    saved.prior = Some(sim.observation(id));
    pause(&mut saved, "局内".into());
    let mut old = serde_json::to_value(&saved).unwrap();
    let w = old["workflow"].as_object_mut().unwrap();
    w.remove("pausedInBattle");
    w.remove("canSafeRetreatZeroAp");
    w.get_mut("quests").unwrap()[0]
        .as_object_mut()
        .unwrap()
        .remove("clearDependencies");
    let legacy: Saved = serde_json::from_value(old).unwrap();
    assert_eq!(safe_retreat_target(&legacy), None);
    assert!(legacy.workflow.quests[0].clear_dependencies.is_empty());
    for mode in [
        ChapterClearMode::Free,
        ChapterClearMode::FreeQueue,
        ChapterClearMode::StoryList,
        ChapterClearMode::StoryChapter,
        ChapterClearMode::StoryPush,
    ] {
        for stage in [
            ChapterClearStage::WaitingAp,
            ChapterClearStage::Paused,
            ChapterClearStage::Stopped,
            ChapterClearStage::Interrupted,
            ChapterClearStage::Battling,
        ] {
            for in_battle in [true, false] {
                for prior in [
                    None,
                    Some((id, None)),
                    Some((id, Some(21))),
                    Some((id + 1, Some(0))),
                    Some((id, Some(0))),
                ] {
                    let mut candidate = saved.clone();
                    candidate.workflow.mode = mode;
                    candidate.workflow.stage = stage;
                    candidate.workflow.paused_in_battle = in_battle;
                    candidate.workflow.can_safe_retreat_zero_ap = true;
                    candidate.prior = prior.map(|(quest_id, ap)| ChapterQuestObservation {
                        quest_id,
                        ap,
                        ..sim.observation(id)
                    });
                    let paused_free = stage == ChapterClearStage::Paused
                        && matches!(mode, ChapterClearMode::Free | ChapterClearMode::FreeQueue);
                    let allowed = paused_free && in_battle && prior == Some((id, Some(0)));
                    assert_eq!(safe_retreat_target(&candidate), allowed.then_some(id));
                    sync_workflow_flags(&mut candidate);
                    assert!(!candidate.workflow.can_safe_retreat_zero_ap);
                    assert_eq!(skip_current(&mut candidate).is_ok(), paused_free);
                }
            }
        }
    }
    for status in [
        ChapterClearQuestStatus::Completed,
        ChapterClearQuestStatus::Skipped,
    ] {
        saved.workflow.quests[0].status = status;
        assert!(skip_current(&mut saved).is_err());
        assert_eq!(safe_retreat_target(&saved), None);
    }
}

#[test]
fn retreat_authorization_is_live_single_use_and_bound_to_the_original_battle() {
    use super::{Control, RetreatAuthorization};
    use super::runtime::{battle_fingerprint, battle_fingerprint_matches, verify_retreat_screen};
    use crate::device_operation::{AutomationKind, DeviceOperation};
    use crate::screen::{NormRect, OcrFragment, Screen};
    let row = |text: &str, x| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.98,
        region: NormRect {
            x,
            y: 0.04,
            w: 0.08,
            h: 0.03,
        },
    };
    let fp = |name: &str, wave: &str| {
        battle_fingerprint(&[
            row(name, 0.12),
            row("Lv.50", 0.18),
            row("12,350", 0.20),
            row(wave, 0.70),
        ])
    };
    let original = fp("魔 神 柱", "BATTLE 1/3").unwrap();
    assert!(battle_fingerprint_matches(
        &original,
        &fp("魔神柱", "battle1/3").unwrap()
    ));
    assert!(fp("HP", "1/3").is_none());
    assert!(fp("等级52", "1/3").is_none());
    assert!(fp("充能", "1/3").is_none());
    assert!(fp("开采巨人", "0/0").is_none());
    assert!(fp("开采巨人", "1/3").is_some());
    assert!(fp("魔神柱", "BATTLE").is_none());
    assert!(battle_fingerprint(&[]).is_none());
    let sim = Simulation::new(1);
    let mut saved = sim.saved.clone();
    let id = saved.workflow.quests[0].quest_id;
    saved.workflow.current_quest_id = Some(id);
    saved.attempt_id = Some("a".into());
    saved.prior = Some(sim.observation(id));
    saved.workflow.paused_in_battle = true;
    pause(&mut saved, "局内".into());
    let serial = saved.serial.as_deref();
    let generation = sim.coordinator.game_generation();
    let control = || Control {
        current: Some(saved.clone()),
        retreat_authorization: Some(RetreatAuthorization {
            workflow_id: saved.workflow.id.clone(),
            attempt_id: "a".into(),
            serial: serial.unwrap().into(),
            quest_id: id,
            game_generation: generation,
            selection_revision: 5,
            fingerprint: fp("魔神柱", "BATTLE 1/3").unwrap(),
        }),
        ..Control::default()
    };
    let view = |state: &mut Control, revision, generation| {
        state.validate_retreat(serial, revision, generation);
        state.view().unwrap().can_safe_retreat_zero_ap
    };
    assert!(!view(&mut control(), 7, generation));
    let mut live = control();
    assert!(view(&mut live, 5, generation));
    let mut disk = serde_json::to_value(&saved).unwrap();
    disk["workflow"]["canSafeRetreatZeroAp"] = true.into();
    let mut restarted = Control {
        current: Some(serde_json::from_value(disk).unwrap()),
        ..Control::default()
    };
    assert!(!view(&mut restarted, 5, generation));
    for change in 0..7 {
        let mut state = control();
        let s = state.current.as_mut().unwrap();
        match change {
            0 => s.workflow.id.push('B'),
            1 => s.attempt_id = Some("b".into()),
            2 => s.workflow.current_quest_id = Some(id + 1),
            3 => s.serial = Some("other".into()),
            4 => s.awaiting_verification = true,
            5 => s.counted_attempt = s.attempt_id.clone(),
            _ => s.workflow.stage = ChapterClearStage::Stopped,
        }
        assert!(!view(&mut state, 5, generation));
        assert!(state.retreat_authorization.is_none());
    }
    for operation in [
        DeviceOperation::NavigateMenus,
        DeviceOperation::Automation(AutomationKind::Battle),
    ] {
        drop(sim.coordinator.reserve(operation).unwrap());
        assert!(!view(&mut control(), 5, sim.coordinator.game_generation()));
    }
    let auth = live.retreat_authorization.take().unwrap();
    assert!(!view(&mut live, 5, generation));
    let mut clicks = 0;
    for (screen, device, epoch, observed) in [
        (Screen::Attack, serial, generation + 1, Some(&original)),
        (Screen::Battle, serial, generation + 1, None),
        (
            Screen::Battle,
            Some("other"),
            generation + 1,
            Some(&original),
        ),
        (Screen::Battle, serial, generation + 2, Some(&original)),
        (
            Screen::Battle,
            serial,
            generation + 1,
            fp("奇美拉", "BATTLE 1/3").as_ref(),
        ),
        (
            Screen::Battle,
            serial,
            generation + 1,
            fp("魔神柱", "BATTLE 2/3").as_ref(),
        ),
    ] {
        let refusal = verify_retreat_screen(&auth, device, 5, epoch, screen, observed)
            .map(|_| clicks += 1)
            .unwrap_err();
        assert!(refusal.contains("画面已变化"));
    }
    verify_retreat_screen(
        &auth,
        serial,
        7,
        generation + 1,
        Screen::Battle,
        Some(&original),
    )
    .map(|_| clicks += 1)
    .unwrap_err();
    assert_eq!(clicks, 0);
    verify_retreat_screen(
        &auth,
        serial,
        5,
        generation + 1,
        Screen::Battle,
        Some(&original),
    )
    .unwrap();
}

#[test]
fn reward_probe_only_skips_verified_intermediate_phases() {
    use super::runtime::needs_reward_check;
    let sim = Simulation::new(1);
    let id = sim.saved.workflow.quests[0].quest_id;
    let mut prior = sim.observation(id);
    assert!(!needs_reward_check(true, id, Some(&prior)));
    assert!(needs_reward_check(false, id, Some(&prior)));
    assert!(needs_reward_check(true, id + 1, Some(&prior)));
    assert!(needs_reward_check(true, id, None));
    prior.progress = Some(1);
    assert!(needs_reward_check(true, id, Some(&prior)));
    prior.progress = None;
    assert!(needs_reward_check(true, id, Some(&prior)));
}

#[test]
fn retreat_only_confirms_an_explicit_unambiguous_non_spending_retreat_dialog() {
    use super::runtime::{retreat_control, RetreatStep::*};
    use crate::screen::{NormRect, OcrFragment};
    let row = |text: &str, x, y| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.98,
        region: NormRect {
            x,
            y,
            w: 0.06,
            h: 0.04,
        },
    };
    let labels = [row("撤退", 0.4, 0.6)];
    assert_eq!(
        retreat_control(Retreat, &labels).unwrap().unwrap().1,
        Confirm
    );
    let mut rows = vec![
        row("是否撤退？", 0.28, 0.34),
        row("取消", 0.3, 0.72),
        row("确定", 0.65, 0.72),
    ];
    assert_eq!(retreat_control(Confirm, &rows).unwrap().unwrap().1, Return);
    rows[2].text = "决定".into();
    assert_eq!(retreat_control(Confirm, &rows).unwrap().unwrap().1, Return);
    assert_eq!(retreat_control(Confirm, &rows[1..]).unwrap(), None);
    let mut unrelated = rows[1..].to_vec();
    unrelated.push(row("撤退", 0.73, 0.16));
    unrelated.push(row("是否改变设置？", 0.28, 0.34));
    assert_eq!(retreat_control(Confirm, &unrelated).unwrap(), None);
    rows[0].ocr_confidence = 0.45;
    assert_eq!(retreat_control(Confirm, &rows).unwrap(), None);
    rows[0].ocr_confidence = 0.98;
    let yes = [
        row("要从战斗中撤退吗？", 0.3, 0.3),
        row("否", 0.32, 0.68),
        row("是", 0.64, 0.68),
    ];
    assert_eq!(retreat_control(Confirm, &yes).unwrap().unwrap().1, Return);
    assert_eq!(retreat_control(Return, &rows).unwrap(), None);
    rows.push(row("是", 0.60, 0.72));
    assert_eq!(retreat_control(Confirm, &rows).unwrap(), None);
    rows.pop();
    for danger in [
        "圣晶石",
        "使用令咒",
        "续关",
        "复活",
        "战斗失败",
        "行动力回复",
        "果实",
    ] {
        rows.push(row(danger, 0.22, 0.4));
        for step in [Retreat, Confirm, Return] {
            assert!(retreat_control(step, &rows).is_err(), "{danger}");
        }
        rows.pop();
    }
    let closed = [row("已从任务中撤退", 0.3, 0.3), row("关闭", 0.45, 0.7)];
    assert_eq!(
        retreat_control(Return, &closed).unwrap().unwrap().1,
        WaitMap
    );
    assert!(retreat_control(WaitMap, &closed).unwrap().is_none());
}

#[tokio::test]
async fn simulated_fifteen_quests_skip_claimed_and_verify_each_remaining_phase() {
    let mut sim = Simulation::new(15);
    for q in sim.actual.values_mut().take(3) {
        q.progress = q.total;
    }
    let config_snapshot = serde_json::to_value(&sim.saved.config).unwrap();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!(
        (
            sim.saved.workflow.completed_quests,
            sim.saved.workflow.skipped_quests,
            sim.saved.workflow.total_quests
        ),
        (12, 3, 15)
    );
    assert_eq!(sim.battle_calls, 30);
    assert_eq!(
        (sim.ap, sim.quartz, sim.teapots, sim.storm_pods, sim.apples),
        (100, 24, 4, 6, 3)
    );
    assert!(sim.configs.windows(2).all(|pair| pair[0] == pair[1]));
    assert_eq!(
        serde_json::to_value(&sim.saved.config).unwrap(),
        config_snapshot
    );
    assert_eq!(sim.saved.workflow.battle_runs, 30);
    sim.reload();
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert!(sim
        .saved
        .workflow
        .quests
        .iter()
        .all(|q| q.observed_remaining == Some(0)));
}
#[tokio::test]
async fn positive_ap_or_unknown_progress_does_not_start_a_battle() {
    for unknown in [false, true] {
        let mut sim = Simulation::new(1);
        let q = sim.actual.values_mut().next().unwrap();
        q.ap = if unknown { 0 } else { 21 };
        q.unknown = unknown;
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!(sim.battle_calls, 0);
        assert_eq!(sim.ap, 100);
    }
}
#[tokio::test]
async fn fee_change_between_scan_and_entry_pauses_without_starting() {
    let mut sim = Simulation::new(1);
    sim.entered_ap = Some(21);
    sim.execute().await;
    assert_eq!(sim.battle_calls, 0);
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
}
#[tokio::test]
async fn failed_battle_resumes_by_reading_progress_before_any_retry() {
    let mut sim = Simulation::new(1);
    sim.fail_battle = true;
    sim.execute().await;
    assert_eq!(sim.battle_calls, 1);
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert!(!sim.saved.awaiting_verification);
    sim.fail_battle = false;
    sim.reload();
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!(sim.battle_calls, 3);
    assert_eq!(sim.quartz, 13);
}
#[tokio::test]
async fn failed_result_exit_preserves_progress_guard_and_counts_each_attempt_once() {
    for completed in [0, 1] {
        for advanced in [false, true] {
            let mut sim = Simulation::new(1);
            sim.failed_settlement = Some(completed);
            sim.no_progress = !advanced;
            sim.execute().await;
            sim.reload();
            assert_eq!(sim.saved.workflow.battle_runs, completed);
            assert!(sim.saved.awaiting_verification);
            assert!(super::workflow::safe_retreat_target(&sim.saved).is_none());
            sim.failed_settlement = None;
            sim.resume();
            sim.execute().await;
            if advanced {
                assert_eq!(sim.saved.workflow.battle_runs, 2);
                assert_eq!(sim.saved.workflow.quests[0].completed_runs, 2);
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
            } else {
                assert_eq!(sim.battle_calls, 1);
                assert_eq!(sim.saved.workflow.battle_runs, completed);
                assert!(sim.saved.workflow.message.contains("尚未读到首通进度变化"));
            }
        }
    }
}

#[tokio::test]
async fn fatal_battle_diagnosis_propagates_without_any_subsequent_navigation() {
    let mut sim = Simulation::new(1);
    sim.fatal_diagnosis_after = Some(0);
    let initial = drive(&mut sim).await.unwrap_err();
    assert!(initial.contains("unreadable template"), "{initial}");
    assert_eq!(sim.coordinator.game_generation(), 0);
    assert_eq!(sim.battle_calls, 0);
    sim.fatal_diagnosis_after = Some(1);
    sim.fail_battle = true;
    let err = drive(&mut sim).await.unwrap_err();
    assert!(err.contains("unreadable template"), "{err}");
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(sim.battle_calls, 1);
    assert_eq!(sim.coordinator.game_generation(), 1);
    assert!(!sim.saved.workflow.can_safe_retreat_zero_ap);
    sim.coordinator.require_idle().unwrap();
}

#[tokio::test]
async fn disconnected_reward_and_restart_do_not_replay_the_finished_quest() {
    let mut sim = Simulation::new(1);
    sim.actual.values_mut().next().unwrap().progress = 1;
    sim.disconnect_after_win = true;
    sim.execute().await;
    assert_eq!(sim.quartz, 13);
    assert_eq!(sim.battle_calls, 1);
    sim.reload();
    assert_eq!(sim.battle_calls, 1);
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    assert_eq!(sim.battle_calls, 1);
    assert_eq!(sim.quartz, 13);
}
#[tokio::test]
async fn a_card_that_shows_the_last_battle_late_does_not_stop_the_quest() {
    for (late, blank) in [(1, false), (2, false), (1, true), (2, true)] {
        let mut sim = Simulation::new(2);
        (sim.late_card, sim.late_card_blank) = (late, blank);
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed, "{late} {blank}");
        // Two parts and three parts: each one fought once and counted once.
        assert_eq!((sim.battle_calls, sim.saved.workflow.battle_runs), (5, 5));
        assert_eq!(sim.card_waits, 5 * late);
    }
}

#[tokio::test]
async fn a_card_that_never_shows_the_last_battle_still_stops_before_another() {
    for blank in [false, true] {
        let mut sim = Simulation::new(1);
        (sim.late_card, sim.late_card_blank) = (99, blank);
        sim.execute().await;
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!((sim.battle_calls, sim.card_waits), (1, 2), "{blank}");
    }
}

#[tokio::test]
async fn no_progress_after_reported_success_pauses_instead_of_looping() {
    let mut sim = Simulation::new(1);
    sim.no_progress = true;
    sim.execute().await;
    assert_eq!(sim.battle_calls, 1);
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(sim.quartz, 12);
}
#[tokio::test]
async fn cancellation_during_navigation_prevents_battle_and_survives_reload() {
    let mut sim = Simulation::new(1);
    sim.cancel_at_entry = true;
    sim.execute().await;
    assert_eq!(sim.battle_calls, 0);
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Stopped);
    sim.reload();
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Stopped);
    assert_eq!(sim.ap, 100);
}
#[tokio::test]
async fn stop_after_current_counts_once_then_verifies_before_next_battle() {
    let mut sim = Simulation::new(1);
    sim.stop_after = true;
    sim.execute().await;
    assert_eq!(sim.saved.workflow.battle_runs, 1);
    assert_eq!(sim.battle_calls, 1);
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    sim.stop_after = false;
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.battle_runs, 2);
    assert_eq!(sim.battle_calls, 2);
    assert_eq!(sim.quartz, 13);
}
#[test]
fn duplicate_and_stale_completion_cannot_advance_the_queue() {
    let mut sim = Simulation::new(1);
    sim.saved.workflow.current_quest_id = Some(93040401);
    sim.saved.attempt_id = Some("attempt-a".into());
    let mut outcome = BattleOutcome {
        ap_recovery_usage: Default::default(),
        story_ap_recovery: None,
        bond_observations: vec![],
        team_verification_skipped: false,
        returned_to_map: false,
        reached_settlement: false,
        attempt_id: "old-attempt".into(),
        finished: true,
        completed: 1,
        cancelled: false,
        stop_after: false,
        error_message: None,
    };
    assert!(!account_battle(&mut sim.saved, &outcome));
    outcome.attempt_id = "attempt-a".into();
    assert!(account_battle(&mut sim.saved, &outcome));
    assert!(!account_battle(&mut sim.saved, &outcome));
    assert_eq!(sim.saved.workflow.battle_runs, 1);
}
#[test]
fn interrupted_active_work_is_not_automatically_relaunched() {
    let mut sim = Simulation::new(1);
    sim.saved.workflow.stage = ChapterClearStage::Battling;
    sim.saved.awaiting_verification = true;
    assert!(interrupted(&mut sim.saved));
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Interrupted);
    assert!(sim.saved.awaiting_verification);
    assert_eq!(sim.battle_calls, 0);
    assert!(!interrupted(&mut sim.saved));
}

#[cfg(test)]
mod story_mode_tests {
    use super::super::story_phase::{
        drive_story_list, match_story_row, select_next_story_row, verify_story_progress_advanced,
        PhaseSegmentOutcome, StoryListDecision, StoryListScan, StoryPhaseAction, StoryPhaseObservation,
        StoryPhaseRoute, StoryPort, StoryRowMatch, StoryStartupCheck,
    };
    use super::super::workflow::{new_story_list_saved, pause, refresh_counts, BattleOutcome};
    use super::super::{ChapterClearMode, ChapterClearStage, Saved};
    use crate::runner::RunConfig;
    use crate::screen::{ConfirmFailure, Point, Screen, StoryQuestListView, StoryQuestRow};

    fn make_row(
        title: &str,
        ap: Option<u32>,
        progress: u32,
        total: u32,
        is_free_quest: bool,
        restricted: bool,
    ) -> StoryQuestRow {
        StoryQuestRow {
            title: title.into(),
            ap_conflict: false,
            ap_observed: vec![],
            ap,
            item_cost: false,
            progress: Some(progress),
            total: Some(total),
            cleared: Some(progress >= total),
            is_free_quest,
            restricted,
            pre_battle_formation: false,
            support_only: false,
            locked: false,
            tap: Point::new(0.70, 0.25),
            row_top: 180,
            evidence: format!("AP {ap:?}；任务进度 {progress}/{total}"),
        }
    }

    struct StorySim {
        confirmation_scans: usize,
        saved: Saved,
        stalled_scroll: bool,
        scroll_attempts: usize,
        rows: Vec<StoryQuestRow>,
        battles_per_phase: Vec<bool>,
        battle_calls: u32,
        taps: u32,
        quartz: u32,
        ap: u32,
        apples: u32,
        inject_defeat: bool,
        inject_ap_recovery: bool,
        repeat_recovery: bool,
        list_after_refill: bool,
        pre_tap_rows: Option<Vec<StoryQuestRow>>,
        post_tap_error: Option<String>,
        recovery_error: Option<crate::runner::StoryApRecoveryOutcome>,
        fail_battle: bool,
        cancel_child: bool,
        relocated_batches: Vec<Vec<StoryQuestRow>>,
        auto_locate_calls: usize,
        startup: StoryStartupCheck,
        inject_scan_error: Option<String>,
        inject_locate_error: Option<String>,
        after_phase_override: Option<Vec<StoryQuestRow>>,
        last_battle_config: Option<RunConfig>,
        last_battle_message: String,
        chapter_header: String,
        point_gate_text: String,
        map_action: Option<crate::screen::StoryMapAction>,
        relocated_headers: Vec<String>,
        observed_route_free_support: Vec<bool>,
        skip_first_check: bool,
        skipped_checks: Vec<bool>,
        observed_battle_free_support: Vec<bool>,
    }

    impl StorySim {
        fn new(rows: Vec<StoryQuestRow>, battles_per_phase: Vec<bool>) -> Self {
            let project = crate::commands::projects::new_project(
                "剧情队伍".into(),
                false,
                Default::default(),
            );
            let mut config = RunConfig::from_project(&project);
            config.repeat_mission = true;
            config.max_mission_runs = Some(99);
            config.use_teapot = true;
            config.use_storm_pod = true;
            config.ap_recovery_items = vec![crate::runner::ApRecoveryItem::Rainbow];
            let saved = new_story_list_saved(
                config,
                8354,
                "圣诞节2018（冥界的圣诞快乐）".into(),
                Some("test-device".into()),
            );
            Self {
                confirmation_scans: 0,
                saved,
                rows,
                stalled_scroll: false,
                scroll_attempts: 0,
                battles_per_phase,
                battle_calls: 0,
                taps: 0,
                quartz: 50,
                ap: 140,
                apples: 10,
                inject_defeat: false,
                inject_ap_recovery: false,
                repeat_recovery: false,
                list_after_refill: false,
                pre_tap_rows: None,
                post_tap_error: None,
                recovery_error: None,
                fail_battle: false,
                cancel_child: false,
                relocated_batches: Vec::new(),
                auto_locate_calls: 0,
                startup: StoryStartupCheck::Clear,
                inject_scan_error: None,
                inject_locate_error: None,
                after_phase_override: None,
                last_battle_config: None,
                last_battle_message: String::new(),
                chapter_header: String::new(),
                point_gate_text: String::new(),
                map_action: None,
                relocated_headers: Vec::new(),
                observed_route_free_support: Vec::new(),
                skip_first_check: false,
                skipped_checks: Vec::new(),
                observed_battle_free_support: Vec::new(),
            }
        }

        fn view(&self) -> StoryQuestListView {
            StoryQuestListView {
                rows: self.rows.clone(),
                at_top: true,
                at_bottom: !self.stalled_scroll,
                chapter_header: self.chapter_header.clone(),
                point_gate_text: self.point_gate_text.clone(),
                map_action: self.map_action.clone(),
            }
        }
    }

    fn bundled_story_quests() -> &'static [(u32, String)] {
        static QUESTS: std::sync::OnceLock<Vec<(u32, String)>> = std::sync::OnceLock::new();
        QUESTS.get_or_init(|| {
            let file = std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/data-pack/cn-v1.json.gz")).unwrap();
            let guide: serde_json::Value = serde_json::from_reader(flate2::read::GzDecoder::new(file)).unwrap();
            guide["quests"].as_array().unwrap().iter()
                .filter(|q| q["kind"] == "main" && q["chapterId"].as_u64().is_some_and(|id| id <= 405))
                .map(|q| (q["id"].as_u64().unwrap() as u32, q["name"].as_str().unwrap().to_owned()))
                .collect()
        })
    }

    impl StoryPort for StorySim {
        async fn unique_main_story_id(&self, title: &str) -> Option<u32> {
            super::super::story_phase::unique_story_id(
                title, bundled_story_quests().iter().map(|(id, name)| (*id, name.as_str())),
            )
        }

        fn read(&self) -> Result<Saved, String> {
            Ok(self.saved.clone())
        }
        fn save(&mut self, mut saved: Saved) -> Result<(), String> {
            refresh_counts(&mut saved.workflow);
            self.saved = saved;
            Ok(())
        }
        async fn inspect_startup_screen(&mut self) -> Result<StoryStartupCheck, String> {
            Ok(self.startup)
        }
        async fn advance_map(
            &mut self,
            _: &crate::screen::StoryMapAction,
        ) -> Result<StoryQuestListView, String> {
            self.taps += 1;
            self.map_action = None;
            self.point_gate_text.clear();
            self.rows = self.relocated_batches.remove(0);
            Ok(self.view())
        }
        async fn scan_list(&mut self, scan: StoryListScan) -> Result<StoryQuestListView, String> {
            self.confirmation_scans += usize::from(scan == StoryListScan::ConfirmUnreadAp);
            if let Some(err) = self.inject_scan_error.clone() {
                return Err(err);
            }
            Ok(self.view())
        }
        async fn auto_locate_story_list(&mut self) -> Result<Option<StoryQuestListView>, String> {
            self.auto_locate_calls += 1;
            if let Some(err) = self.inject_locate_error.clone() {
                return Err(err);
            }
            if !self.relocated_batches.is_empty() {
                self.rows = self.relocated_batches.remove(0);
                if !self.relocated_headers.is_empty() {
                    self.chapter_header = self.relocated_headers.remove(0);
                } else {
                    self.chapter_header.clear();
                }
                return Ok(Some(self.view()));
            }
            Ok(None)
        }
        async fn scroll_list_down(&mut self) -> Result<(), String> {
            self.scroll_attempts += 1;
            Ok(())
        }
        async fn drive_phase_segment(
            &mut self,
            row_to_tap: Option<&StoryQuestRow>,
            route: &mut StoryPhaseRoute,
            _label: &str,
        ) -> Result<PhaseSegmentOutcome, String> {
            if let Some(target) = row_to_tap {
                let live = StoryQuestListView {
                    rows: self
                        .pre_tap_rows
                        .take()
                        .unwrap_or_else(|| self.rows.clone()),
                    ..self.view()
                };
                let confirmed = route.confirmed_unread_ap.take();
                if self.saved.workflow.mode == ChapterClearMode::StoryPush {
                    assert!(
                        target.ap.is_some_and(|ap| ap <= 40)
                            || (target.ap.is_none() && confirmed.is_some()),
                        "quick map must respect its AP cap"
                    );
                } else {
                    let ceiling = self.saved.workflow.interlude_ap_ceiling();
                    assert!(
                        target.ap.is_some_and(|ap| ap <= ceiling),
                        "must never tap above the chosen AP ceiling"
                    );
                }
                assert!(!target.item_cost, "must never tap an item-cost row");
                assert!(!target.is_free_quest, "must never tap Free Quest row");
                let policy = self.saved.workflow.story_policy();
                let debit = super::super::runtime::verified_story_entry(
                    target, &live, &self.saved.workflow, None, confirmed.as_ref(),
                ).and_then(|(_, ap)| super::super::runtime::entry_debit(ap, confirmed, policy, None));
                match debit {
                    Err(outcome) => return Ok(outcome),
                    Ok(ap) if Some(ap) != target.ap && !self.saved.reprice_story_entry(ap) => {
                        return Ok(PhaseSegmentOutcome::Paused("实测体力不足".into()));
                    }
                    Ok(_) => {}
                }
                self.taps += 1;
                route.begin_entry();
                if let Some(reason) = self.post_tap_error.take() {
                    return Err(reason);
                }
                self.observed_route_free_support
                    .push(route.support_modal_context().verified_free_support_context);
            }
            if self.inject_defeat {
                let obs = StoryPhaseObservation {
                    screen: Screen::Unknown,
                    defeat_prompt: true,
                    start_confirm: None,
                    story_skip: None,
                    story_skip_yes: None,
                    completion_tap: Some((Point::new(0.5, 0.9), "不应该点")),
                    safe_modal_dismiss: None,
                    reward_continue_only: Some(Point::new(0.5, 0.9)),
                    list_visible: false,
                };
                match route.next(&obs) {
                    StoryPhaseAction::Pause(reason) => return Ok(PhaseSegmentOutcome::Paused(reason)),
                    other => panic!("defeat prompt must always pause, got {other:?}"),
                }
            }
            if self.inject_ap_recovery {
                let obs = StoryPhaseObservation {
                    screen: Screen::APRecovery,
                    defeat_prompt: false,
                    start_confirm: None,
                    story_skip: None,
                    story_skip_yes: None,
                    completion_tap: None,
                    safe_modal_dismiss: None,
                    reward_continue_only: None,
                    list_visible: false,
                };
                match route.next(&obs) {
                    StoryPhaseAction::Pause(reason) => {
                        return Ok(PhaseSegmentOutcome::Paused(reason))
                    }
                    StoryPhaseAction::ApRecovery => return Ok(PhaseSegmentOutcome::ApRecovery),
                    StoryPhaseAction::RecoverApWithApples => {
                        self.inject_ap_recovery = self.repeat_recovery;
                        return Ok(PhaseSegmentOutcome::RecoverApWithApples);
                    }
                    other => panic!("unsafe APRecovery decision: {other:?}"),
                }
            }

            if row_to_tap.is_none() && std::mem::take(&mut self.list_after_refill) {
                let list = StoryPhaseObservation {
                    screen: Screen::Unknown,
                    defeat_prompt: false,
                    start_confirm: None,
                    story_skip: None,
                    story_skip_yes: None,
                    completion_tap: None,
                    safe_modal_dismiss: None,
                    reward_continue_only: None,
                    list_visible: true,
                };
                // The list also shows for a moment while the quest opens.
                for _ in 0..7 {
                    assert!(matches!(route.next(&list), StoryPhaseAction::Wait(_)));
                }
                assert_eq!(route.next(&list), StoryPhaseAction::EnterAgain);
                return Ok(PhaseSegmentOutcome::EnterAgain);
            }

            if row_to_tap.is_some() {
                // Start-confirm -> Pre-battle story skip -> skip_yes
                for obs in [
                    StoryPhaseObservation {
                        screen: Screen::Unknown,
                        defeat_prompt: false,
                        start_confirm: Some(Point::new(0.65, 0.78)),
                        story_skip: None,
                        story_skip_yes: None,
                        completion_tap: None,
                        safe_modal_dismiss: None,
                        reward_continue_only: None,
                        list_visible: false,
                    },
                    StoryPhaseObservation {
                        screen: Screen::InterludeStory,
                        defeat_prompt: false,
                        start_confirm: None,
                        story_skip: Some(Point::new(0.93, 0.05)),
                        story_skip_yes: None,
                        completion_tap: None,
                        safe_modal_dismiss: None,
                        reward_continue_only: None,
                        list_visible: false,
                    },
                    StoryPhaseObservation {
                        screen: Screen::InterludeStory,
                        defeat_prompt: false,
                        start_confirm: None,
                        story_skip: None,
                        story_skip_yes: Some(Point::new(0.65, 0.78)),
                        completion_tap: None,
                        safe_modal_dismiss: None,
                        reward_continue_only: None,
                        list_visible: false,
                    },
                ] {
                    assert!(matches!(route.next(&obs), StoryPhaseAction::Tap { .. }));
                }
                let has_battle = self.battles_per_phase.first().copied().unwrap_or(false);
                if has_battle {
                    self.battles_per_phase.remove(0);
                    let support = StoryPhaseObservation {
                        screen: Screen::SupportSelect,
                        defeat_prompt: false,
                        start_confirm: None,
                        story_skip: None,
                        story_skip_yes: None,
                        completion_tap: None,
                        safe_modal_dismiss: None,
                        reward_continue_only: None,
                        list_visible: false,
                    };
                    assert_eq!(
                        route.next(&support),
                        StoryPhaseAction::HandOffBattle {
                            direct_battle: false
                        }
                    );
                    return Ok(PhaseSegmentOutcome::HandOffBattle {
                        direct_battle: false,
                    });
                } else if !self.battles_per_phase.is_empty() {
                    self.battles_per_phase.remove(0);
                }
            } else {
                // Post-battle story skip
                let post_story = StoryPhaseObservation {
                    screen: Screen::InterludeStory,
                    defeat_prompt: false,
                    start_confirm: None,
                    story_skip: Some(Point::new(0.93, 0.05)),
                    story_skip_yes: None,
                    completion_tap: None,
                    safe_modal_dismiss: None,
                    reward_continue_only: None,
                    list_visible: false,
                };
                assert!(matches!(route.next(&post_story), StoryPhaseAction::Tap { .. }));
            }

            // Advance the active non-free uncleared row by 1 phase and settle reward -> list.
            if let Some(override_rows) = self.after_phase_override.take() {
                self.rows = override_rows;
            } else if let Some(row) = self
                .rows
                .iter_mut()
                .find(|r| !r.is_free_quest && !r.item_cost && r.cleared == Some(false))
            {
                let next = row.progress.unwrap() + 1;
                row.progress = Some(next);
                if next >= row.total.unwrap() {
                    row.cleared = Some(true);
                    let reward = StoryPhaseObservation {
                        screen: Screen::InterludeCompletion,
                        defeat_prompt: false,
                        start_confirm: None,
                        story_skip: None,
                        story_skip_yes: None,
                        completion_tap: Some((Point::new(0.5, 0.9), "关闭通关报酬页")),
                        safe_modal_dismiss: None,
                        reward_continue_only: None,
                        list_visible: false,
                    };
                    assert!(matches!(route.next(&reward), StoryPhaseAction::Tap { .. }));
                }
            }

            let list = StoryPhaseObservation {
                screen: Screen::Unknown,
                defeat_prompt: false,
                start_confirm: None,
                story_skip: None,
                story_skip_yes: None,
                completion_tap: None,
                safe_modal_dismiss: None,
                reward_continue_only: None,
                list_visible: true,
            };
            assert_eq!(route.next(&list), StoryPhaseAction::Settled);
            Ok(PhaseSegmentOutcome::Settled(self.view()))
        }
        async fn battle(
            &mut self,
            config: RunConfig,
            attempt: String,
        ) -> Result<BattleOutcome, String> {
            assert_eq!(config.max_mission_runs, Some(1));
            assert!(!config.repeat_mission);
            assert!(!config.use_teapot);
            assert!(!config.use_storm_pod);
            let mut usage = crate::runner::BattleRunApRecoveryUsage::default();
            let mut waiting_ap = false;
            if config.story_push_allow_apple_recovery {
                use crate::runner::ApRecoveryItem::Gold;
                assert_eq!(
                    config.ap_recovery_limits.gold,
                    self.saved
                        .config
                        .ap_recovery_limits
                        .gold
                        .map(|n| n.saturating_sub(self.saved.ap_recovery_usage.gold))
                );
                let submitted = self.recovery_error.as_ref().is_none_or(|e|
                    matches!(e, crate::runner::StoryApRecoveryOutcome::UncertainOutcome));
                if submitted && self.apples > 0 && config.ap_recovery_items.contains(&Gold) {
                    assert_eq!(config.ap_recovery_items, vec![Gold]);
                    usage.increment(Gold);
                    if config.story_recovery_only {
                        // Simulate the pre-tap journal as well as the runner receipt.
                        self.saved.ap_recovery_usage.increment(Gold);
                        let key = self.saved.story_phase_apple_key.unwrap();
                        let used = self.saved.story_apple_count(key);
                        assert_eq!(config.story_apple_attempts, used);
                        assert!(used < crate::runner::STORY_APPLE_ATTEMPT_LIMIT);
                        self.saved.record_story_apples(key, used + 1);
                    }
                    self.apples -= 1;
                } else if submitted {
                    waiting_ap = true;
                }
            } else {
                assert!(config.ap_recovery_items.is_empty());
            }
            assert!(config.chapter_clear);
            assert!(config.story_clear);
            assert!(config.auto_dreamfire.is_none() && config.bond_rotation.is_none());
            self.skipped_checks.push(config.skip_team_verification);
            self.observed_battle_free_support
                .push(config.story_free_prebattle_support);
            let recovery_only = config.story_recovery_only;
            self.last_battle_config = Some(config);
            self.last_battle_message = self.saved.workflow.message.clone();
            self.battle_calls += 1;
            Ok(BattleOutcome {
                story_ap_recovery: if self.recovery_error.is_some() {
                    self.recovery_error.clone()
                } else if waiting_ap {
                    Some(crate::runner::StoryApRecoveryOutcome::DepletedOrLimitReached)
                } else if usage.apples() > 0 {
                    Some(crate::runner::StoryApRecoveryOutcome::ConsumedAndClosed)
                } else {
                    None
                },
                ap_recovery_usage: usage,
                bond_observations: vec![crate::runner::BondLevelUpObservation {
                    servant_name: Some("阿拉什".into()),
                    level: Some(10),
                    pause_on_level_up: true,
                }],
                team_verification_skipped: self.skip_first_check && self.battle_calls == 1,
                returned_to_map: false,
                reached_settlement: false,
                attempt_id: attempt,
                finished: self.recovery_error.is_none() && !self.fail_battle && !self.cancel_child,
                completed: u32::from(
                    self.recovery_error.is_none() && !recovery_only && !waiting_ap && !self.fail_battle && !self.cancel_child,
                ),
                cancelled: self.cancel_child,
                stop_after: false,
                error_message: self.recovery_error.as_ref().and_then(|r| r.pause_reason()).map(str::to_owned),
            })
        }
    }

    #[tokio::test]
    async fn map_and_exhausted_list_resume_at_item_costs_without_tapping_or_completing() {
        let items: Vec<StoryQuestRow> = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../sidecar/cv-code/tests/test_data/cn_story_item_cost_rows.json"
        ))).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].ap, items[1].ap), (Some(0), None));
        let cleared = make_row("上一节", Some(0), 1, 1, false, false);
        for item in items {
            assert!(item.item_cost);
            let map_view = StorySim::new(vec![item.clone()], vec![]).view();
            assert!(map_view.point_gate_text.is_empty());
            // The same handoff runs after probing 下一个 / an orange badge and
            // when the spot is already open during the map settling polls.
            let kept = map_view.clone().into_story_map_list(0).expect("must keep item list");
            for initial in [vec![], vec![cleared.clone()]] {
                let mut sim = StorySim::new(initial, vec![]);
                sim.relocated_batches = vec![kept.rows.clone()];
                drive_story_list(&mut sim).await.unwrap();
                assert_eq!(sim.auto_locate_calls, 1);
                assert_eq!((sim.taps, sim.battle_calls), (0, 0));
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
                assert_eq!(sim.saved.workflow.completed_quests, 0);
                assert!(sim.saved.workflow.quests.is_empty());
                assert!(sim.saved.workflow.message.contains(&item.title));
                assert!(sim.saved.workflow.message.contains("活动专属道具"));
            }
            let mut done = map_view.clone();
            done.rows[0].cleared = Some(true);
            assert!(done.into_story_map_list(0).is_none());
            let mut free = map_view;
            free.rows[0].is_free_quest = true;
            assert!(free.into_story_map_list(0).is_none());
            let mut mixed = StorySim::new(vec![
                make_row("另一关", Some(5), 0, 1, false, false), item.clone()
            ], vec![]);
            drive_story_list(&mut mixed).await.unwrap();
            assert_eq!(mixed.taps, 0);
            assert!(mixed.saved.workflow.message.contains("活动专属道具"));
        }
    }

    #[tokio::test]
    async fn item_cost_rows_wait_for_manual_progress_after_other_zero_ap_rows() {
        let mut item = make_row("冰冷的走廊", None, 0, 1, false, false);
        item.item_cost = true;
        let normal = make_row("天鹅湖归来", Some(0), 0, 1, false, false);
        let mut sim = StorySim::new(vec![item.clone(), normal.clone()], vec![false]);
        assert_eq!(
            select_next_story_row(&sim.view(), Some("冰冷的走廊"), &[]),
            StoryListDecision::Enter(normal)
        );
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.taps, 1);
        assert_eq!(sim.saved.workflow.completed_quests, 1);
        assert_eq!(sim.saved.workflow.quests[0].title, "天鹅湖归来");
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!(sim.saved.workflow.message,
            "关卡「冰冷的走廊」需消耗活动专属道具（非 0 AP），已安全暂停以防误耗；请确认并手动推进该关后点「重新核对并继续」");
        assert_eq!(sim.auto_locate_calls, 0);
        assert_eq!(sim.rows[0], item);
        let mut only_item = StorySim::new(vec![item.clone()], vec![]);
        only_item.point_gate_text = "虚数探查点数达8,000以上后开放".into();
        drive_story_list(&mut only_item).await.unwrap();
        assert_eq!(only_item.taps, 0);
        assert_eq!(only_item.saved.workflow.completed_quests, 0);
        assert!(only_item.saved.workflow.message.contains("活动专属道具"));
        let previous = make_row("冰冷的走廊", Some(0), 0, 1, false, false);
        assert!(verify_story_progress_advanced(
            &previous,
            &only_item.view(),
            super::super::StoryApPolicy::ZeroOnly,
            None
        )
        .is_err());
    }

    #[tokio::test]
    async fn unknown_ap_from_map_pauses_without_scrolling_or_completing() {
        for at_bottom in [true, false] {
            let mut sim = StorySim::new(vec![], vec![]);
            let row = make_row("第15节 散热大公", None, 0, 1, false, false);
            let mut view = StorySim::new(vec![row], vec![]).view();
            let mut mixed = view.clone();
            mixed
                .rows
                .insert(0, make_row("相邻关卡", Some(0), 0, 1, false, false));
            assert!(
                matches!(select_next_story_row(&mixed, Some("相邻关卡"), &[]),
                StoryListDecision::Pause(reason) if reason.contains("当前 AP"))
            );
            view.at_bottom = at_bottom;
            sim.stalled_scroll = !at_bottom;
            sim.relocated_batches = vec![view.into_story_map_list(0).unwrap().rows];
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
            assert!(sim.saved.workflow.message.contains("当前 AP"));
            assert_eq!(
                (sim.auto_locate_calls, sim.scroll_attempts, sim.taps),
                (1, 0, 0)
            );
        }
    }

    #[test]
    fn an_unclear_price_names_the_numbers_and_never_lets_the_quest_start() {
        use super::super::{story_phase::validate_story_row_eligible, StoryApPolicy};
        let policy = StoryApPolicy::NaturalAp { max_ap_per_phase: Some(40), reserve: 0 };
        for (ap, conflict, observed, parts) in [
            (None, true, vec![10, 5], ["费用没读准", "读到 5、10", "上限 40 AP"]),
            (Some(5), false, vec![5, 10], ["费用没读准", "读到 5、10", "诊断包"]),
            (None, true, vec![], ["费用没读准", "没有读到完整数字", "没有进入关卡"]),
            (Some(41), false, vec![41], ["读到 41 AP", "超过上限 40 AP", "请核对关卡"]),
        ] {
            let mut row = make_row("龙之魔女", ap, 0, 2, false, false);
            row.ap_conflict = conflict;
            row.ap_observed = observed;
            let reason = validate_story_row_eligible(&row, policy, None).unwrap_err();
            for part in parts {
                assert!(reason.contains(part), "{reason}");
            }
        }
    }

    #[test]
    fn item_cost_wire_defaults_and_unknown_ap_stay_distinct() {
        let row = make_row("未知关卡", None, 0, 1, false, false);
        let mut json = serde_json::to_value(&row).unwrap();
        assert_eq!(json["itemCost"], false);
        json.as_object_mut().unwrap().remove("itemCost");
        assert_eq!(serde_json::from_value::<StoryQuestRow>(json.clone()).unwrap(), row);
        let reason = super::super::story_phase::validate_story_row_eligible(&row, Default::default(), None).unwrap_err();
        assert!(reason.contains("未能读清") && !reason.contains("道具"));
        json["itemCost"] = true.into();
        json["ap"] = 0.into();
        let inconsistent: StoryQuestRow = serde_json::from_value(json).unwrap();
        assert!(super::super::story_phase::validate_story_row_eligible(
            &inconsistent,
            Default::default(),
            None
        )
        .is_err());
    }

    #[tokio::test]
    async fn map_actions_recheck_cost_and_only_enter_confirmed_story_rows() {
        use super::super::story_phase::{map_target, verified_map_tap};
        use crate::screen::{StoryMapAction, StoryMapKind};
        for kind in [StoryMapKind::OokuRoom, StoryMapKind::SonarCell] {
            let mut sim = StorySim::new(vec![], vec![false]);
            if kind == StoryMapKind::SonarCell {
                sim.point_gate_text = "虚数探查点数达8,000以上后开放".into();
            }
            let action = StoryMapAction {
                kind,
                label: "房间".into(),
                tap: Some(Point::new(0.41, 0.35)),
                ap: Some(0),
                no_item_cost: true,
            };
            sim.map_action = Some(action.clone());
            let mut fresh = sim.view();
            assert_eq!(
                verified_map_tap(&action, &fresh).unwrap(),
                action.tap.unwrap()
            );
            for (ap, no_items) in [(None, true), (Some(1), true), (Some(0), false)] {
                fresh.map_action = Some(StoryMapAction {
                    ap,
                    no_item_cost: no_items,
                    ..action.clone()
                });
                assert!(verified_map_tap(&action, &fresh).is_err());
            }
            fresh.map_action = Some(StoryMapAction {
                kind: StoryMapKind::SonarConfirm,
                tap: Some(Point::new(0.62, 0.75)),
                ..action.clone()
            });
            assert!(map_target(&fresh, false).is_err());
            assert!(map_target(&fresh, true).is_ok());
            fresh.map_action.as_mut().unwrap().no_item_cost = false;
            assert!(map_target(&fresh, true).is_err());
            sim.relocated_batches = vec![vec![make_row("未清房间", Some(0), 0, 1, false, false)]];
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.taps, 2);
            assert_eq!(sim.saved.workflow.completed_quests, 1);
        }
        let mut sim = StorySim::new(vec![], vec![]);
        sim.map_action = Some(StoryMapAction {
            kind: StoryMapKind::OokuRoom,
            label: "大奥房间".into(),
            tap: Some(Point::new(0.4, 0.4)),
            ap: Some(0),
            no_item_cost: true,
        });
        let mut paid = make_row("御铃行灯", Some(0), 0, 1, false, false);
        paid.item_cost = true;
        sim.relocated_batches = vec![vec![paid]];
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.taps, 1);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("御铃行灯"));
    }

    #[test]
    fn map_modal_hiding_the_previous_card_is_not_a_clear_receipt() {
        use super::super::story_phase::verify_story_progress_advanced;
        use crate::screen::{StoryMapAction, StoryMapKind};
        let prior = make_row("未清房间", Some(0), 0, 1, false, false);
        let mut view = StorySim::new(vec![], vec![]).view();
        for kind in [StoryMapKind::Blocked, StoryMapKind::SonarConfirm] {
            view.map_action = Some(StoryMapAction {
                kind,
                label: "待确认消耗".into(),
                tap: None,
                ap: None,
                no_item_cost: false,
            });
            assert!(verify_story_progress_advanced(
                &prior,
                &view,
                super::super::StoryApPolicy::ZeroOnly,
                None
            )
            .is_err());
        }
    }

    #[tokio::test]
    async fn sonar_does_not_relocate_or_claim_completion_after_an_unproven_scan() {
        use crate::screen::{StoryMapAction, StoryMapKind};
        let mut sim = StorySim::new(vec![], vec![]);
        sim.point_gate_text = "虚数探查点数达8,000以上后开放".into();
        sim.map_action = Some(StoryMapAction {
            kind: StoryMapKind::SonarCell,
            label: "声呐探查格".into(),
            tap: Some(Point::new(0.4, 0.4)),
            ap: Some(0),
            no_item_cost: true,
        });
        sim.relocated_batches = vec![vec![make_row("已清", Some(0), 1, 1, false, false)]];
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.taps, 1);
        assert_eq!(sim.auto_locate_calls, 0);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    }

    #[test]
    fn inro_buff_restarts_for_each_room_and_never_inherits_sonar_authority() {
        use crate::runner::{
            story_prebattle_support_modal_decision as decide, PrebattleSupportModalDecision as D,
        };
        let item = |text: &str, y: f64| crate::screen::OcrFragment {
            text: text.into(),
            ocr_confidence: 0.97,
            region: crate::screen::NormRect {
                x: 0.55,
                y,
                w: 0.12,
                h: 0.04,
            },
        };
        for _ in 0..2 {
            let mut route = StoryPhaseRoute::for_chapter(true);
            let mut rows = vec![
                item("选择印笼技能", 0.12),
                item("推荐", 0.39),
                item("决定", 0.78),
            ];
            assert!(decide(&rows, route.support_modal_context()).is_none());
            rows.push(item("无消耗", 0.30));
            let d = decide(&rows, route.support_modal_context()).unwrap();
            assert!(matches!(d, D::SelectRecommended { .. }));
            route.advance_support_modal(d);
            rows.push(item("已选择", 0.56));
            assert!(matches!(
                decide(&rows, route.support_modal_context()),
                Some(D::Confirm(_))
            ));
            rows.push(item("御铃行灯", 0.44));
            assert!(decide(&rows, route.support_modal_context()).is_none());
        }
    }

    #[tokio::test]
    async fn imaginary_points_pause_before_completion_or_cross_chapter_search() {
        for text in [
            "虚数探查点数：达8,000以上后开放",
            "虚数探查点数 : 达8,000以上后开放",
            "虚数探查点数达8,000以上后开放",
            "到达下个局面所需点数 ８，０００",
        ] {
            let mut locked = make_row("下一个", Some(0), 0, 1, false, false);
            locked.locked = true;
            for rows in [
                vec![],
                vec![locked.clone()],
                vec![make_row("探查", Some(1), 0, 1, false, false)],
            ] {
                let mut sim = StorySim::new(rows, vec![]);
                sim.saved.workflow.chapter_id = 9145;
                sim.point_gate_text = text.into();
                drive_story_list(&mut sim).await.unwrap();
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
                assert!(sim.saved.workflow.message.contains("8,000"));
                assert!(sim.saved.workflow.message.contains("声呐"));
                assert_eq!(sim.saved.workflow.chapter_id, 9145);
                assert!(sim.observed_battle_free_support.is_empty());
            }
            let mut sim = StorySim::new(
                vec![locked, make_row("攻击敌舰", Some(0), 0, 1, false, false)],
                vec![],
            );
            sim.point_gate_text = text.into();
            assert!(
                matches!(select_next_story_row(&sim.view(), None, &[]), StoryListDecision::Enter(r) if r.title == "攻击敌舰")
            );
        }
    }

    #[tokio::test]
    async fn story_list_workflow_authorizes_9145_imaginary_scramble_and_revokes_after_cross_chapter_relocation() {
        // Real B1-1 production entry (`drive_story_list` for ListOnly 9145):
        // Phase 1 runs inside verified 9145 (虚数大海战), then auto-relocates to 大奥,
        // which MUST revoke free-support authorization on BOTH StoryPhaseRoute and Battle RunConfig.
        let mut sim = StorySim::new(
            vec![make_row(
                "【强敌】攻击敌舰(虚数属性：γ)",
                Some(0),
                0,
                1,
                false,
                false,
            )],
            vec![true, true],
        );
        sim.saved.workflow.chapter_id = 9145;
        sim.saved.workflow.chapter_name = "凹型虚数怪理 幻想海沟（虚数大海战）".into();
        sim.chapter_header = "凹型虚数怪理 幻想海沟".into();
        sim.relocated_batches = vec![vec![make_row("温暖的走廊", Some(0), 0, 1, false, false)]];
        sim.relocated_headers = vec!["德川回天迷宫 大奥".into()];

        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.observed_route_free_support, vec![true, false]);
        assert_eq!(sim.observed_battle_free_support, vec![true, false]);
        assert_eq!(
            sim.saved.workflow.chapter_id, 0,
            "cross-chapter relocation must clear stale persisted chapter_id"
        );

        // Contradicting live screen header MUST override even positive 9145 title evidence
        // and saved_chapter_id == 9145.
        let mut mismatch = StorySim::new(
            vec![make_row(
                "【强敌】攻击敌舰(虚数属性：γ)",
                Some(0),
                0,
                1,
                false,
                false,
            )],
            vec![true],
        );
        mismatch.saved.workflow.chapter_id = 9145;
        mismatch.chapter_header = "德川回天迷宫 大奥".into();
        drive_story_list(&mut mismatch).await.unwrap();
        assert_eq!(mismatch.observed_route_free_support, vec![false]);
        assert_eq!(mismatch.observed_battle_free_support, vec![false]);

        // B1-1 error-recovery path: if `auto_locate_story_list` fails AFTER leaving 9145
        // (e.g. opened another chapter map but could not find a spot), persisted `chapter_id`
        // MUST already be cleared to 0 BEFORE `.await?` returns Err, so resuming on a generic
        // row (`攻击？？？`) NEVER resurrects stale 9145 free-support authorization.
        let mut err_sim = StorySim::new(vec![], vec![true]);
        err_sim.saved.workflow.chapter_id = 9145;
        err_sim.inject_locate_error = Some("已进入大奥地图但未找到可推进地点".into());
        assert!(drive_story_list(&mut err_sim).await.is_err());
        assert_eq!(
            err_sim.saved.workflow.chapter_id, 0,
            "stale 9145 chapter_id must be revoked and persisted BEFORE auto_locate_story_list can fail"
        );
        // Simulate pause -> user resume in a new drive_story_list invocation (fresh relocated_cross_chapter=false).
        err_sim.inject_locate_error = None;
        err_sim.rows = vec![make_row("攻击？？？", Some(0), 0, 1, false, false)];
        err_sim.chapter_header.clear();
        drive_story_list(&mut err_sim).await.unwrap();
        assert_eq!(err_sim.observed_route_free_support, vec![false]);
        assert_eq!(err_sim.observed_battle_free_support, vec![false]);
        assert_eq!(err_sim.saved.workflow.quests[0].chapter_id, 0);
    }

    #[tokio::test]
    async fn story_list_preserves_manual_child_stop_as_a_resumable_pause() {
        let mut sim = StorySim::new(
            vec![make_row("第1节 雪降冥界", Some(0), 0, 1, false, false)],
            vec![true],
        );
        sim.cancel_child = true;
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.battle_calls, 1);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!(sim.saved.workflow.battle_runs, 0);
        let state = super::super::Control {
            current: Some(sim.saved),
            ..Default::default()
        };
        assert!(super::super::runtime::standalone_notification(&state, sim.cancel_child).is_none());
    }

    #[tokio::test]
    async fn story_list_clears_pure_story_and_multi_phase_battle_quests_with_zero_spending() {
        let mut sim = StorySim::new(
            vec![
                make_row("自由关跳过", Some(0), 0, 3, true, false),
                make_row("第1节 雪降冥界", Some(0), 0, 1, false, false),
                make_row("第2节 花映深渊", Some(0), 0, 2, false, false),
            ],
            // 第1节 phase 1: pure story (false); 第2节 phase 1: battle (true), phase 2: battle (true)
            vec![false, true, true],
        );
        sim.skip_first_check = true;
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.mode, ChapterClearMode::StoryList);
        assert_eq!(sim.saved.workflow.completed_quests, 2);
        assert!(sim.saved.skip_team_verification);
        assert_eq!(sim.skipped_checks, [false, true]);
        assert_eq!(sim.battle_calls, 2);
        assert_eq!(sim.taps, 3);
        // Once the initial list finishes, checks auto_locate_story_list once for a next map spot.
        assert_eq!(sim.auto_locate_calls, 1);
        assert_eq!((sim.ap, sim.quartz, sim.apples), (140, 50, 10));
    }

    #[tokio::test]
    async fn current_map_relocation_timeout_pauses_and_retries_without_spending() {
        // A cleared row at the bottom takes the Done branch. An empty first
        // screen is a separate recovery route, never evidence of completion.
        let mut sim = StorySim::new(
            vec![make_row("第1节 平面之月", Some(0), 1, 1, false, false)],
            vec![],
        );
        sim.saved.workflow.mode = ChapterClearMode::StoryPush;
        sim.saved.workflow.ap_policy = super::super::StoryApPolicy::NaturalAp {
            max_ap_per_phase: None,
            reserve: 0,
        };
        sim.chapter_header = "虚数罗针内界 平面之月".into();
        sim.inject_locate_error = Some("奏章子地图转场未稳定，请重新核对并继续".into());
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("转场未稳定"));
        assert_eq!(sim.auto_locate_calls, 1);
        assert_eq!((sim.taps, sim.battle_calls), (0, 0));
        assert_eq!((sim.ap, sim.quartz, sim.apples), (140, 50, 10));

        sim.inject_locate_error = None;
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.auto_locate_calls, 2);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
    }

    #[tokio::test]
    async fn story_list_auto_locates_and_chains_across_multiple_spots_hands_free() {
        let mut sim = StorySim::new(
            // Start on an empty chapter map (like 幸福累计都市 迪拜) — 0 rows initially.
            vec![],
            vec![false, true],
        );
        sim.relocated_batches = vec![
            vec![make_row("第1节 市中心剧情", Some(0), 0, 1, false, false)],
            vec![make_row("第2节 下一地点剧情", Some(0), 0, 1, false, false)],
        ];
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.auto_locate_calls, 3);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.completed_quests, 2);
        assert_eq!(sim.battle_calls, 1);
        assert_eq!(sim.taps, 2);
    }

    #[tokio::test]
    async fn stalled_story_scroll_never_completes_or_relocates_a_partial_list() {
        for push in [false, true] {
            let mut sim =
                StorySim::new(vec![make_row("已清", Some(0), 1, 1, false, false)], vec![]);
            sim.chapter_header = "妖精圆桌领域".into();
            sim.stalled_scroll = true;
            if push {
                sim.saved.enable_story_push(Some(false), Some((60, 3)));
            }
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
            assert!(sim.saved.workflow.message.contains("未确认到底"));
            assert_eq!(
                (sim.scroll_attempts, sim.auto_locate_calls, sim.taps),
                (2, 0, 0)
            );
        }
    }

    #[tokio::test]
    async fn story_list_pauses_on_non_zero_ap_and_runs_restricted_zero_ap_with_auto_party() {
        let mut sim_ap = StorySim::new(
            vec![make_row("非零AP关", Some(5), 0, 1, false, false)],
            vec![false],
        );
        drive_story_list(&mut sim_ap).await.unwrap();
        assert_eq!(sim_ap.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim_ap.saved.workflow.message.contains("5 AP"));
        assert_eq!(sim_ap.taps, 0);

        let mut sim_restricted_ap = StorySim::new(
            vec![make_row("非零AP编成限制关", Some(5), 0, 1, false, true)],
            vec![true],
        );
        drive_story_list(&mut sim_restricted_ap).await.unwrap();
        assert_eq!(sim_restricted_ap.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim_restricted_ap.saved.workflow.message.contains("5 AP"));
        assert_eq!(sim_restricted_ap.taps, 0);

        let mut sim_restricted = StorySim::new(
            vec![make_row("固定编成0AP关", Some(0), 0, 1, false, true)],
            vec![true],
        );
        sim_restricted.saved.config.support_servant_id = Some(314);
        drive_story_list(&mut sim_restricted).await.unwrap();
        assert_eq!(sim_restricted.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim_restricted.battle_calls, 1);
        assert_eq!(sim_restricted.taps, 1);
        // Restricted badge (`编制需符合要求`) must preserve the user's pinned support servant
        // (e.g. Koyanskaya) instead of clearing it and falling back to row 1 (e.g. Ibuki).
        let restricted_cfg = sim_restricted.last_battle_config.as_ref().unwrap();
        assert!(!restricted_cfg.story_support_only);
        assert_eq!(restricted_cfg.support_servant_id, Some(314));

        // Explicit `仅限助战可出击` (`support_only = true`) still enables story_support_only mode.
        let mut support_only_row = make_row("仅限助战0AP关", Some(0), 0, 1, false, true);
        support_only_row.support_only = true;
        let mut sim_support_only = StorySim::new(vec![support_only_row], vec![true]);
        sim_support_only.saved.config.support_servant_id = Some(314);
        drive_story_list(&mut sim_support_only).await.unwrap();
        assert_eq!(sim_support_only.saved.workflow.stage, ChapterClearStage::Completed);
        let sup_cfg = sim_support_only.last_battle_config.as_ref().unwrap();
        assert!(sup_cfg.story_support_only);
        assert_eq!(sup_cfg.support_servant_id, None);
    }

    #[tokio::test]
    async fn story_phase_immediately_pauses_on_defeat_or_ap_recovery_without_spending() {
        let mut sim_defeat = StorySim::new(
            vec![make_row("高难首领战", Some(0), 0, 1, false, false)],
            vec![true],
        );
        sim_defeat.inject_defeat = true;
        drive_story_list(&mut sim_defeat).await.unwrap();
        assert_eq!(sim_defeat.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim_defeat.saved.workflow.message.contains("败北"));
        assert_eq!((sim_defeat.quartz, sim_defeat.apples), (50, 10));

        let mut sim_ap = StorySim::new(
            vec![make_row("活动结束变非0", Some(0), 0, 1, false, false)],
            vec![false],
        );
        sim_ap.inject_ap_recovery = true;
        drive_story_list(&mut sim_ap).await.unwrap();
        assert_eq!(sim_ap.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim_ap.saved.workflow.message.contains("AP 恢复"));
        assert_eq!((sim_ap.quartz, sim_ap.apples), (50, 10));
    }

    #[test]
    fn legacy_free_workflow_json_without_mode_deserializes_as_free_mode() {
        let legacy = serde_json::json!({
            "id": "old-1",
            "chapterId": 404,
            "chapterName": "奏章Ⅲ",
            "projectId": "team-1",
            "stage": "paused",
            "quests": [],
            "currentQuestId": null,
            "completedQuests": 0,
            "skippedQuests": 0,
            "totalQuests": 0,
            "battleRuns": 0,
            "message": "旧工单"
        });
        let wf: super::super::ChapterClearWorkflow = serde_json::from_value(legacy).unwrap();
        assert_eq!(wf.mode, ChapterClearMode::Free);
        // Empty screen with no quest list pauses cleanly rather than claiming completed.
        let empty = StoryQuestListView {
            rows: vec![],
            at_top: true,
            at_bottom: true,
            chapter_header: String::new(),
            point_gate_text: String::new(),
            map_action: None,
        };
        assert!(matches!(
            select_next_story_row(&empty, None, &[]),
            StoryListDecision::Pause(_)
        ));
        let mut dummy = StorySim::new(vec![], vec![]);
        pause(&mut dummy.saved, "人工暂停".into());
        assert_eq!(dummy.saved.workflow.stage, ChapterClearStage::Paused);
    }

    struct StoryChapterSim {
        confirmation_scans: usize,
        completed_chapters: Vec<u32>,
        interrupt_on_switch: bool,
        stop_after_battle: bool,
        gold_limits: Vec<Option<u32>>,
        saved: Saved,
        spot_rows: std::collections::BTreeMap<u32, Vec<StoryQuestRow>>,
        active_spot_quest: Option<u32>,
        pages: std::collections::VecDeque<Vec<StoryQuestRow>>,
        phase_battles: std::collections::VecDeque<bool>,
        empty_after_first_phase: bool,
        lose_card_after_phase: bool,
        after_phase_override: Option<Vec<StoryQuestRow>>,
        located_ids: Vec<u32>,
        battle_calls: u32,
        skip_first_check: bool,
        skipped_checks: Vec<bool>,
        battle_project_ids: Vec<String>,
        battle_modes: Vec<(bool, String)>,
        override_configs: std::collections::BTreeMap<String, RunConfig>,
        taps: u32,
        ap: u32,
        quartz: u32,
        apples: u32,
        startup: Result<StoryStartupCheck, String>,
        locate_override: Option<Result<super::super::story_phase::StoryChapterLocateOutcome, String>>,
    }

    impl StoryChapterSim {
        fn sample_plan(mode: crate::commands::quest_guide::MainInterludeRouteMode) -> crate::commands::quest_guide::MainInterludePlan {
            crate::commands::quest_guide::MainInterludePlan {
                chapter_id: 9135,
                chapter_name: "非灵长生存圈 通古斯卡·圣域".into(),
                auto_route_mode: mode,
                gimmick_note: "单图多地点".into(),
                quartz_total: 3,
                quests: vec![
                    crate::commands::quest_guide::ChapterClearQuest {
                        clear_dependencies: Vec::new(),
                        quest_id: 94071002,
                        name: "第1节 Beyond the walls of the world".into(),
                        spot: "Storm Border".into(),
                        phase_count: Some(1),
                        reward_count: Some(1),
                        recommend_lv: Some(1),
                        no_battle: true,
                        no_continue: false,
                        battle_intel: None,
                    },
                    crate::commands::quest_guide::ChapterClearQuest {
                        clear_dependencies: vec![94071002],
                        quest_id: 94071003,
                        name: "第2节 大碰撞".into(),
                        spot: "Storm Border".into(),
                        phase_count: Some(2),
                        reward_count: Some(1),
                        recommend_lv: Some(90),
                        no_battle: false,
                        no_continue: false,
                        battle_intel: None,
                    },
                    crate::commands::quest_guide::ChapterClearQuest {
                        clear_dependencies: vec![94071003],
                        quest_id: 94071004,
                        name: "第3节 追求永恒者".into(),
                        spot: "深邃的森林".into(),
                        phase_count: Some(1),
                        reward_count: Some(1),
                        recommend_lv: Some(90),
                        no_battle: false,
                        no_continue: true,
                        battle_intel: None,
                    },
                ],
            }
        }

        fn new(
            spot_rows: std::collections::BTreeMap<u32, Vec<StoryQuestRow>>,
            phase_battles: Vec<bool>,
            start_from: Option<u32>,
        ) -> Self {
            Self::new_with_overrides(
                spot_rows,
                phase_battles,
                start_from,
                std::collections::BTreeMap::new(),
                &std::collections::BTreeMap::new(),
            )
        }

        fn new_with_overrides(
            spot_rows: std::collections::BTreeMap<u32, Vec<StoryQuestRow>>,
            phase_battles: Vec<bool>,
            start_from: Option<u32>,
            overrides: std::collections::BTreeMap<u32, String>,
            team_names: &std::collections::BTreeMap<String, String>,
        ) -> Self {
            let project = crate::commands::projects::new_project(
                "主线物语自动队伍".into(),
                false,
                Default::default(),
            );
            let mut config = RunConfig::from_project(&project);
            config.repeat_mission = true;
            config.use_teapot = true;
            config.use_storm_pod = true;
            config.ap_recovery_items = vec![crate::runner::ApRecoveryItem::Gold];
            let plan = Self::sample_plan(crate::commands::quest_guide::MainInterludeRouteMode::SingleMap);
            let saved = super::super::workflow::new_story_chapter_saved(
                config,
                plan,
                start_from,
                Some("sim-device".into()),
                overrides,
                team_names,
            )
            .unwrap();
            Self {
                confirmation_scans: 0,
                completed_chapters: Vec::new(),
                interrupt_on_switch: false,
                stop_after_battle: false,
                gold_limits: Vec::new(),
                saved,
                spot_rows,
                active_spot_quest: None,
                pages: Default::default(),
                phase_battles: phase_battles.into(),
                empty_after_first_phase: false,
                lose_card_after_phase: false,
                after_phase_override: None,
                located_ids: Vec::new(),
                battle_calls: 0,
                skip_first_check: false,
                skipped_checks: Vec::new(),
                battle_project_ids: Vec::new(),
                battle_modes: Vec::new(),
                override_configs: std::collections::BTreeMap::new(),
                taps: 0,
                ap: 140,
                quartz: 50,
                apples: 10,
                startup: Ok(StoryStartupCheck::Clear),
                locate_override: None,
            }
        }

        fn current_view(&self) -> StoryQuestListView {
            let rows = self
                .active_spot_quest
                .and_then(|id| self.spot_rows.get(&id))
                .cloned()
                .unwrap_or_default();
            StoryQuestListView {
                rows,
                at_top: true,
                at_bottom: self.pages.is_empty(),
                chapter_header: String::new(),
                point_gate_text: String::new(),
                map_action: None,
            }
        }
    }

    impl super::super::story_phase::StoryChapterPort for StoryChapterSim {
        fn read(&self) -> Result<Saved, String> {
            Ok(self.saved.clone())
        }
        fn save(&mut self, mut saved: Saved) -> Result<(), String> {
            refresh_counts(&mut saved.workflow);
            super::super::sync_workflow_flags(&mut saved);
            if saved.workflow.stage == ChapterClearStage::Completed {
                self.completed_chapters.push(saved.workflow.chapter_id);
            }
            let switched = self.saved.workflow.chapter_id != saved.workflow.chapter_id;
            self.saved = saved;
            if switched && std::mem::take(&mut self.interrupt_on_switch) {
                return Err("模拟换章落盘后退出".into());
            }
            Ok(())
        }
        fn resolve_project_config(&self, project_id: &str) -> Result<RunConfig, String> {
            self.override_configs
                .get(project_id)
                .cloned()
                .ok_or_else(|| format!("missing mock project {project_id}"))
        }
        async fn inspect_startup_screen(&mut self) -> Result<StoryStartupCheck, String> {
            self.startup.clone()
        }
        async fn locate_quest_list(
            &mut self,
            quest_id: u32,
            _chapter_quest_titles: &[String],
            _settle_rewards: bool,
        ) -> Result<super::super::story_phase::StoryChapterLocateOutcome, String> {
            if let Some(outcome) = self.locate_override.take() {
                return outcome;
            }
            self.located_ids.push(quest_id);
            self.active_spot_quest = Some(quest_id);
            Ok(super::super::story_phase::StoryChapterLocateOutcome::List(
                self.current_view(),
            ))
        }
        async fn scan_current_list(&mut self, scan: StoryListScan) -> Result<StoryQuestListView, String> {
            self.confirmation_scans += usize::from(scan == StoryListScan::ConfirmUnreadAp);
            Ok(self.current_view())
        }
        async fn scroll_list_down(&mut self) -> Result<(), String> {
            let rows = self.pages.pop_front().expect("scroll past list end");
            self.spot_rows.insert(self.active_spot_quest.unwrap(), rows);
            Ok(())
        }
        async fn drive_phase_segment(
            &mut self,
            row_to_tap: Option<&StoryQuestRow>,
            route: &mut StoryPhaseRoute,
            _label: &str,
        ) -> Result<PhaseSegmentOutcome, String> {
            if let Some(target) = row_to_tap {
                if let Some(offer) = route.confirmed_unread_ap.take() {
                    let catalog_ap = self
                        .saved
                        .workflow
                        .quests
                        .iter()
                        .find(|q| Some(q.quest_id) == self.saved.workflow.current_quest_id)
                        .and_then(|q| q.catalog_ap);
                    if let Err(outcome) = super::super::runtime::verified_story_entry(
                        target,
                        &self.current_view(),
                        &self.saved.workflow,
                        catalog_ap,
                        Some(&offer),
                    ) {
                        return Ok(outcome);
                    }
                }
                self.taps += 1;
                let has_battle = self.phase_battles.pop_front().unwrap_or(false);
                if has_battle {
                    let obs = StoryPhaseObservation {
                        screen: Screen::SupportSelect,
                        defeat_prompt: false,
                        start_confirm: None,
                        story_skip: None,
                        story_skip_yes: None,
                        completion_tap: None,
                        safe_modal_dismiss: None,
                        reward_continue_only: None,
                        list_visible: false,
                    };
                    assert_eq!(
                        route.next(&obs),
                        StoryPhaseAction::HandOffBattle {
                            direct_battle: false
                        }
                    );
                    return Ok(PhaseSegmentOutcome::HandOffBattle {
                        direct_battle: false,
                    });
                }
                let story_obs = StoryPhaseObservation {
                    screen: Screen::InterludeStory,
                    defeat_prompt: false,
                    start_confirm: None,
                    story_skip: Some(Point::new(0.9, 0.08)),
                    story_skip_yes: None,
                    completion_tap: None,
                    safe_modal_dismiss: None,
                    reward_continue_only: None,
                    list_visible: false,
                };
                assert!(matches!(route.next(&story_obs), StoryPhaseAction::Tap { .. }));
                if let Some(spot_id) = self.active_spot_quest {
                    if let Some(rows) = self.spot_rows.get_mut(&spot_id) {
                        if let Some(r) = rows.iter_mut().find(|r| r.title == target.title) {
                            let next = r.progress.unwrap_or(0) + 1;
                            if next >= r.total.unwrap_or(1) {
                                rows.retain(|x| x.title != target.title);
                            } else {
                                r.progress = Some(next);
                            }
                        }
                    }
                }
            } else {
                // Post-battle progress update for currently running quest.
                if let Some(spot_id) = self.active_spot_quest {
                    if let Some(rows) = self.spot_rows.get_mut(&spot_id) {
                        if let Some(r) = rows.iter_mut().find(|r| !r.is_free_quest) {
                            let next = r.progress.unwrap_or(0) + 1;
                            if next >= r.total.unwrap_or(1) {
                                let done_title = r.title.clone();
                                rows.retain(|x| x.title != done_title);
                            } else {
                                r.progress = Some(next);
                            }
                        }
                    }
                }
            }
            if self.lose_card_after_phase {
                for rows in self.spot_rows.values_mut() {
                    rows.clear();
                }
            }
            if let Some(rows) = self.after_phase_override.take() {
                return Ok(PhaseSegmentOutcome::Settled(StoryQuestListView {
                    rows,
                    ..self.current_view()
                }));
            }
            if self.empty_after_first_phase {
                self.empty_after_first_phase = false;
                return Ok(PhaseSegmentOutcome::Settled(StoryQuestListView {
                    rows: vec![],
                    at_top: true,
                    at_bottom: true,
                    chapter_header: String::new(),
                    point_gate_text: String::new(),
                    map_action: None,
                }));
            }
            Ok(PhaseSegmentOutcome::Settled(self.current_view()))
        }
        async fn battle(
            &mut self,
            config: RunConfig,
            attempt: String,
        ) -> Result<BattleOutcome, String> {
            assert_eq!(config.max_mission_runs, Some(1));
            assert!(!config.repeat_mission);
            assert!(!config.use_teapot);
            assert!(!config.use_storm_pod);
            let mut usage = crate::runner::BattleRunApRecoveryUsage::default();
            if config.story_push_allow_apple_recovery {
                self.gold_limits.push(config.ap_recovery_limits.gold);
                if config.ap_recovery_items.contains(&crate::runner::ApRecoveryItem::Gold) {
                    usage.gold = 1;
                    self.apples -= 1;
                }
            } else {
                assert!(config.ap_recovery_items.is_empty());
            }
            assert!(config.chapter_clear);
            assert!(config.story_clear);
            assert!(config.auto_dreamfire.is_none() && config.bond_rotation.is_none());
            self.skipped_checks.push(config.skip_team_verification);
            self.battle_project_ids.push(config.project_id.clone());
            self.battle_modes.push((
                config.story_universal_auto,
                self.saved.workflow.message.clone(),
            ));
            self.battle_calls += 1;
            Ok(BattleOutcome {
                ap_recovery_usage: usage,
                story_ap_recovery: None,
                bond_observations: vec![crate::runner::BondLevelUpObservation {
                    servant_name: Some("阿拉什".into()),
                    level: Some(10),
                    pause_on_level_up: true,
                }],
                team_verification_skipped: self.skip_first_check && self.battle_calls == 1,
                returned_to_map: false,
                reached_settlement: false,
                attempt_id: attempt,
                finished: true,
                completed: 1,
                cancelled: false,
                stop_after: self.stop_after_battle,
                error_message: None,
            })
        }
    }

    proptest::proptest! {
        #[test]
        fn prop_story_push_live_ap_never_exceeds_catalog_or_quick_map_cap(
            actual in 0u32..=1100, catalog in 0u32..999,
        ) {
            use super::super::{story_phase::validate_story_row_eligible, StoryApPolicy};
            let mut row = make_row("主线测试", Some(actual), 0, 1, false, false);
            let natural = StoryApPolicy::NaturalAp { max_ap_per_phase: None, reserve: 0 };
            proptest::prop_assert_eq!(validate_story_row_eligible(&row, natural, Some(catalog)).is_ok(), actual <= catalog);
            proptest::prop_assert_eq!(validate_story_row_eligible(&row, natural, None).is_ok(), actual <= 40);
            proptest::prop_assert_eq!(validate_story_row_eligible(&row, StoryApPolicy::ZeroOnly, Some(catalog)).is_ok(), actual == 0);
            row.item_cost = true;
            proptest::prop_assert!(validate_story_row_eligible(&row, natural, Some(catalog)).is_err());
        }
    }

    fn unread_story() -> StorySim {
        let mut sim = StorySim::new(
            vec![make_row("格洛斯特（Ⅱ）", None, 0, 2, false, false)],
            vec![],
        );
        sim.saved.workflow.chapter_id = 0;
        sim.saved.enable_story_push(Some(false), None);
        sim.chapter_header = "妖精圆桌领域".into();
        sim
    }

    fn pause_id(saved: &Saved) -> String {
        let json = serde_json::to_value(&saved.workflow).unwrap();
        assert_eq!(json["stage"], "paused");
        assert_eq!(json["canForceEnterUnreadAp"], true);
        json["unreadApPause"]["id"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn unread_ap_cost_evidence_vetoes_offer_and_both_live_frames() {
        use super::super::story_phase::drive_story_list_with_confirmation;
        for (conflict, observed) in [
            (true, vec![24, 50]),
            (true, vec![24, 99]),
            (false, vec![50]),
            (true, vec![24]), // 失败时无消耗 on the retry
            (true, vec![]),
            (false, vec![24]), // incomplete verification is not a missing quote
        ] {
            for step in ["offer", "live", "tap"] {
                let mut sim = unread_story();
                let mut wire = serde_json::to_value(&sim.rows[0]).unwrap();
                wire["apConflict"] = conflict.into();
                wire["apObserved"] = serde_json::json!(observed);
                let veto: StoryQuestRow = serde_json::from_value(wire).unwrap();
                assert_eq!(veto.ap_observed, observed);
                assert_eq!(veto.ap_conflict, conflict);
                if step == "offer" {
                    sim.rows[0] = veto;
                    drive_story_list(&mut sim).await.unwrap();
                } else {
                    drive_story_list(&mut sim).await.unwrap();
                    let id = pause_id(&sim.saved);
                    let confirmed = sim.saved.take_unread_ap_pause(Some(&id)).unwrap();
                    if step == "live" {
                        sim.rows[0] = veto;
                    } else {
                        sim.pre_tap_rows = Some(vec![veto]);
                    }
                    drive_story_list_with_confirmation(&mut sim, confirmed).await.unwrap();
                }
                assert_eq!(sim.taps, 0, "{step} {observed:?}");
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
                assert!(!sim.saved.workflow.can_force_enter_unread_ap);
                assert!(sim.saved.workflow.unread_ap_pause.is_none());
            }
        }
    }

    #[test]
    fn story_price_evidence_defaults_for_legacy_rows_and_vetoes_conflicting_known_ap() {
        use super::super::story_phase::validate_story_row_eligible;
        let sim = unread_story();
        let policy = sim.saved.workflow.story_policy();
        let mut wire = serde_json::to_value(&sim.rows[0]).unwrap();
        wire.as_object_mut().unwrap().remove("apConflict");
        wire.as_object_mut().unwrap().remove("apObserved");
        let mut row: StoryQuestRow = serde_json::from_value(wire).unwrap();
        assert!(!row.ap_conflict && row.ap_observed.is_empty());
        for ap in [0, 24] {
            row.ap = Some(ap);
            row.ap_observed = vec![ap];
            assert!(validate_story_row_eligible(&row, policy, Some(24)).is_ok());
            row.ap_conflict = true;
            assert!(validate_story_row_eligible(&row, policy, Some(24)).is_err());
            row.ap_conflict = false;
            row.ap_observed.push(50);
            assert!(validate_story_row_eligible(&row, policy, Some(24)).is_err());
        }
    }

    #[tokio::test]
    async fn unread_ap_zero_ceiling_requires_an_explicit_zero_at_every_step() {
        use super::super::{runtime::entry_debit, story_phase::drive_story_chapter, StoryApPolicy};
        for catalog in [Some(0), None] {
            let mut sim = unread_story();
            drive_story_list(&mut sim).await.unwrap();
            let id = pause_id(&sim.saved);
            let offer = sim.saved.take_unread_ap_pause(Some(&id)).unwrap().unwrap();
            let policy = StoryApPolicy::NaturalAp {
                max_ap_per_phase: if catalog.is_none() { Some(0) } else { Some(40) },
                reserve: 0,
            };
            sim.saved.workflow.ap_policy = policy;
            assert!(offer.verify_bound(&sim.view(), &sim.saved.workflow, catalog).is_err());
            assert!(entry_debit(None, Some(offer), policy, catalog).is_err());
            assert!(matches!(entry_debit(Some(0), None, policy, catalog), Ok(0)));
            if catalog.is_none() {
                drive_story_list(&mut sim).await.unwrap();
                assert!(sim.saved.workflow.unread_ap_pause.is_none());
                assert_eq!(sim.taps, 0);
            }
        }
        for price in [None, Some(0), Some(1)] {
            let row = make_row("第3节 追求永恒者", price, 0, 1, false, false);
            let mut sim = StoryChapterSim::new([(94071004, vec![row])].into(), vec![], Some(94071004));
            sim.saved.enable_story_push(Some(false), None);
            sim.saved.workflow.quests.last_mut().unwrap().catalog_ap = Some(0);
            drive_story_chapter(&mut sim).await.unwrap();
            assert_eq!(sim.taps, u32::from(price == Some(0)));
            assert!(!sim.saved.workflow.can_force_enter_unread_ap);
            assert!(sim.saved.workflow.unread_ap_pause.is_none());
        }
    }

    #[tokio::test]
    async fn unread_ap_rejects_duplicate_catalog_successors_in_both_modes() {
        use super::super::story_phase::{drive_story_chapter, drive_story_list_with_confirmation};
        for (name, first, second, total) in [("火酒", 3000109, 3000110, 1), ("未来", 1000819, 1000825, 2)] {
            for id in [first, second] {
                assert!(bundled_story_quests().iter().any(|(qid, title)| *qid == id && title == name));
            }
            let mut quick = unread_story();
            let row = make_row(name, None, 0, total, false, false);
            quick.rows = vec![row.clone()];
            drive_story_list(&mut quick).await.unwrap();
            assert!(quick.saved.workflow.unread_ap_pause.is_none());
            assert!(!quick.saved.workflow.can_force_enter_unread_ap);
            // A stale journal from a different catalog still needs a fresh lookup.
            let mut old = unread_story();
            drive_story_list(&mut old).await.unwrap();
            let mut wire = serde_json::to_value(old.saved.workflow.unread_ap_pause.take()).unwrap();
            wire["title"] = name.into();
            wire["questId"] = first.into();
            wire["total"] = total.into();
            drive_story_list_with_confirmation(&mut quick, serde_json::from_value(wire).unwrap()).await.unwrap();
            assert_eq!(quick.taps, 0);

            for active in [first, second] {
                let start = if active == first { 94071003 } else { 94071004 };
                let mut chapter = StoryChapterSim::new([(active, vec![row.clone()])].into(), vec![], Some(start));
                chapter.saved.enable_story_push(Some(false), None);
                for (q, id) in chapter.saved.workflow.quests[1..].iter_mut().zip([first, second]) {
                    q.quest_id = id;
                    q.title = if id == first { format!("「{name}」") } else { name.into() };
                    q.catalog_ap = Some(24);
                }
                drive_story_chapter(&mut chapter).await.unwrap();
                assert_eq!(chapter.located_ids, [active]);
                assert_eq!(chapter.taps, 0);
                assert!(chapter.saved.workflow.unread_ap_pause.is_none());
                assert!(!chapter.saved.workflow.can_force_enter_unread_ap);
            }
        }
        let mut unknown = unread_story();
        unknown.rows[0].title = "目录无法定位的剧情标题".into();
        drive_story_list(&mut unknown).await.unwrap();
        assert!(!unknown.saved.workflow.can_force_enter_unread_ap);
    }

    #[tokio::test]
    async fn unread_ap_chapter_id_binding_survives_reload_and_rejects_replacement() {
        use super::super::story_phase::{drive_story_chapter, drive_story_chapter_with_confirmation};
        let row = make_row("第3节 追求永恒者", None, 0, 1, false, false);
        let mut sim = StoryChapterSim::new([(94071004, vec![row])].into(), vec![], Some(94071004));
        sim.saved.enable_story_push(Some(false), None);
        drive_story_chapter(&mut sim).await.unwrap();
        let id = pause_id(&sim.saved);
        let mut wire = serde_json::to_value(&sim.saved).unwrap();
        assert_eq!(wire["workflow"]["unreadApPause"]["questId"], 94071004);
        let mut old = wire.clone();
        old["workflow"]["unreadApPause"].as_object_mut().unwrap().remove("questId");
        let mut legacy: Saved = serde_json::from_value(old).unwrap();
        assert!(legacy.take_unread_ap_pause(Some(&id)).is_err());
        wire["workflow"]["currentQuestId"] = 94071005.into();
        let mut changed: Saved = serde_json::from_value(wire).unwrap();
        assert!(changed.take_unread_ap_pause(Some(&id)).is_err());
        let offer = sim.saved.take_unread_ap_pause(Some(&id)).unwrap();
        sim.saved.workflow.quests.last_mut().unwrap().quest_id = 94071005;
        drive_story_chapter_with_confirmation(&mut sim, offer).await.unwrap();
        assert_eq!(sim.taps, 0);
        assert_eq!(sim.located_ids, [94071004]);
    }

    #[tokio::test]
    async fn quick_special_quest_precedes_unread_ap_and_does_not_consume_it() {
        use super::super::story_phase::drive_story_list_with_confirmation;
        let mut sim = unread_story();
        sim.rows = vec![make_row("决战的狼烟", None, 0, 1, false, false)];
        sim.saved.pause_on_special_quests = true;
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.taps, 0);
        assert!(sim.saved.workflow.message.contains("特殊关卡"));
        assert!(sim.saved.workflow.unread_ap_pause.is_none());
        let title = sim.saved.pending_special_title.take().unwrap();
        sim.saved.confirmed_special_titles.push(title);
        super::super::sync_workflow_flags(&mut sim.saved);
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.taps, 0);
        let id = pause_id(&sim.saved);
        let offer = sim.saved.take_unread_ap_pause(Some(&id)).unwrap();
        drive_story_list_with_confirmation(&mut sim, offer).await.unwrap();
        assert_eq!(sim.taps, 1);
        assert!(sim.saved.pending_special_title.is_none());
    }

    #[tokio::test]
    async fn unread_ap_confirmation_is_bound_to_one_pause_and_one_phase() {
        use super::super::story_phase::drive_story_list_with_confirmation;
        for next_quest in [false, true] {
            let mut sim = unread_story();
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.taps, 0);
            assert!(sim
                .saved
                .workflow
                .message
                .contains("未能读清关卡「格洛斯特（Ⅱ）」的当前 AP"));
            sim.saved = serde_json::from_slice(&serde_json::to_vec(&sim.saved).unwrap()).unwrap();
            super::super::sync_workflow_flags(&mut sim.saved);
            let id = pause_id(&sim.saved);
            assert!(sim.saved.take_unread_ap_pause(Some("obsolete")).is_err());
            let confirmed = sim.saved.take_unread_ap_pause(Some(&id)).unwrap();
            assert!(sim.saved.take_unread_ap_pause(Some(&id)).is_err());
            assert!(!sim.saved.workflow.can_force_enter_unread_ap);
            assert!(sim.saved.workflow.unread_ap_pause.is_none());
            if next_quest {
                sim.after_phase_override = Some(vec![make_row("决战的狼烟", None, 0, 1, false, false)]);
            }
            drive_story_list_with_confirmation(&mut sim, confirmed)
                .await
                .unwrap();
            assert_eq!(sim.confirmation_scans, 1);
            assert_eq!((sim.taps, sim.battle_calls), (1, 0));
            assert!(sim.saved.workflow.message.contains(if next_quest {
                "决战的狼烟"
            } else {
                "格洛斯特"
            }));
            assert_ne!(pause_id(&sim.saved), id);
            assert!(sim.saved.take_unread_ap_pause(Some(&id)).is_err());
            assert_eq!((sim.apples, sim.quartz), (10, 50));
        }
    }

    #[tokio::test]
    async fn unread_ap_normal_retry_stop_and_zero_only_cannot_reuse_confirmation() {
        use super::super::StoryApPolicy;
        let mut sim = unread_story();
        drive_story_list(&mut sim).await.unwrap();
        let id = pause_id(&sim.saved);
        let mut stopped = sim.saved.clone();
        stopped.mark_stopped();
        assert!(stopped.workflow.unread_ap_pause.is_none());
        assert!(!stopped.workflow.can_force_enter_unread_ap);
        assert!(stopped.take_unread_ap_pause(Some(&id)).is_err());
        for stage in [
            ChapterClearStage::Scanning,
            ChapterClearStage::Entering,
            ChapterClearStage::Completed,
        ] {
            let mut saved = sim.saved.clone();
            saved.workflow.stage = stage;
            super::super::sync_workflow_flags(&mut saved);
            assert!(saved.workflow.unread_ap_pause.is_none());
        }
        let mut zero = sim.saved.clone();
        zero.workflow.ap_policy = StoryApPolicy::ZeroOnly;
        assert!(zero.take_unread_ap_pause(Some(&id)).is_err());
        assert!(sim.saved.take_unread_ap_pause(None).unwrap().is_none());
        assert!(sim.saved.workflow.unread_ap_pause.is_none());
        drive_story_list(&mut sim).await.unwrap();
        assert_ne!(pause_id(&sim.saved), id);
        assert_eq!(sim.taps, 0);
        sim.saved.workflow.mode = ChapterClearMode::StoryList;
        drive_story_list(&mut sim).await.unwrap();
        assert!(!sim.saved.workflow.can_force_enter_unread_ap);
        assert!(sim.saved.take_unread_ap_pause(Some(&id)).is_err());
        assert_eq!(sim.taps, 0);
    }

    #[tokio::test]
    async fn unread_ap_never_offered_for_other_pause_reasons() {
        for case in [
            "item",
            "restricted",
            "gate",
            "cost",
            "progress",
            "cleared",
            "locked",
            "free",
            "empty",
            "ambiguous",
            "mechanism",
            "lb7",
        ] {
            let mut sim = unread_story();
            let row = &mut sim.rows[0];
            match case {
                "item" => row.item_cost = true,
                "restricted" => row.restricted = true,
                "gate" => sim.point_gate_text = "虚数探查点数达100".into(),
                "cost" => row.ap = Some(41),
                "progress" => row.progress = None,
                "cleared" => row.cleared = None,
                "locked" => row.locked = true,
                "free" => row.is_free_quest = true,
                "empty" => row.title.clear(),
                "ambiguous" => sim.rows.push(sim.rows[0].clone()),
                "mechanism" => row.title = "不明机关".into(),
                "lb7" => sim.chapter_header = "黄金树海纪行".into(),
                _ => unreachable!(),
            }
            drive_story_list(&mut sim).await.unwrap();
            assert!(!sim.saved.workflow.can_force_enter_unread_ap, "{case}");
            assert!(sim.saved.take_unread_ap_pause(Some("fake")).is_err());
            assert_eq!(sim.taps, 0);
        }
    }

    #[tokio::test]
    async fn unread_ap_rechecks_both_live_frames_without_navigating_or_tapping_on_change() {
        use super::super::story_phase::drive_story_list_with_confirmation;
        for last_frame in [true, false] {
            for case in [
                "item",
                "cost",
                "title",
                "numeral",
                "progress",
                "total",
                "locked",
                "cleared",
                "free",
                "restricted",
                "missing",
                "duplicate",
                "paid",
            ] {
                let mut sim = unread_story();
                drive_story_list(&mut sim).await.unwrap();
                let id = pause_id(&sim.saved);
                let confirmed = sim.saved.take_unread_ap_pause(Some(&id)).unwrap();
                let mut rows = sim.rows.clone();
                let row = &mut rows[0];
                match case {
                    "item" => row.item_cost = true,
                    "cost" => row.ap = Some(41),
                    "title" => row.title = "另一关".into(),
                    "numeral" => row.title = "格洛斯特（Ⅲ）".into(),
                    "progress" => row.progress = Some(1),
                    "total" => row.total = Some(3),
                    "locked" => row.locked = true,
                    "cleared" => row.cleared = Some(true),
                    "free" => row.is_free_quest = true,
                    "restricted" => row.restricted = true,
                    "missing" => rows.clear(),
                    "duplicate" => rows.push(rows[0].clone()),
                    "paid" => row.ap = Some(24),
                    _ => unreachable!(),
                }
                if last_frame {
                    sim.pre_tap_rows = Some(rows);
                } else {
                    sim.rows = rows;
                }
                if case == "paid" {
                    // The recovered 24 applies only to this phase. Make the next
                    // phase unreadable, otherwise normal auto-play should continue.
                    sim.after_phase_override =
                        Some(vec![make_row("格洛斯特（Ⅱ）", None, 1, 2, false, false)]);
                }
                drive_story_list_with_confirmation(&mut sim, confirmed)
                    .await
                    .unwrap();
                assert_eq!(
                    sim.taps,
                    u32::from(case == "paid"),
                    "{case}, final={last_frame}"
                );
                assert_eq!((sim.auto_locate_calls, sim.scroll_attempts), (0, 0));
                if case != "paid" {
                    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
                    assert!(!sim.saved.workflow.can_force_enter_unread_ap);
                }
            }
        }
    }

    #[tokio::test]
    async fn unread_ap_pre_tap_loss_and_recovery_modal_keep_resource_guards() {
        use super::super::story_phase::drive_story_list_with_confirmation;
        for case in ["startup", "after", "gate", "header", "defeat"] {
            let mut sim = unread_story();
            sim.pre_tap_rows = Some(sim.rows.clone());
            sim.rows[0].ap = Some(24);
            drive_story_list(&mut sim).await.unwrap();
            let id = pause_id(&sim.saved);
            assert_eq!(sim.taps, 0);
            let confirmed = sim.saved.take_unread_ap_pause(Some(&id)).unwrap();
            sim.rows[0].ap = None;
            match case {
                "startup" => sim.startup = StoryStartupCheck::ApRecovery,
                "after" => sim.inject_ap_recovery = true,
                "gate" => sim.point_gate_text = "点数不足".into(),
                "header" => sim.chapter_header = "另一章".into(),
                "defeat" => sim.inject_defeat = true,
                _ => unreachable!(),
            }
            drive_story_list_with_confirmation(&mut sim, confirmed)
                .await
                .unwrap();
            assert_eq!(sim.taps, u32::from(matches!(case, "after" | "defeat")));
            assert_eq!((sim.battle_calls, sim.apples, sim.quartz), (0, 10, 50));
            assert!(!sim.saved.workflow.can_force_enter_unread_ap);
            assert_eq!(
                sim.saved.workflow.stage,
                if case == "after" {
                    ChapterClearStage::WaitingAp
                } else {
                    ChapterClearStage::Paused
                }
            );
        }
    }

    #[tokio::test]
    async fn unread_ap_reserves_the_ceiling_unless_the_live_price_is_known() {
        use super::super::story_phase::drive_story_list_with_confirmation;
        for (actual, balance, taps) in [
            (None, 42, 0),
            (None, 43, 1),
            (Some(24), 27, 1),
            (Some(24), 26, 0),
        ] {
            let mut sim = unread_story();
            sim.saved.enable_story_push(Some(false), Some((balance, 3)));
            drive_story_list(&mut sim).await.unwrap();
            let id = pause_id(&sim.saved);
            let confirmed = sim.saved.take_unread_ap_pause(Some(&id)).unwrap();
            let mut fresh = sim.rows.clone();
            fresh[0].ap = actual;
            sim.pre_tap_rows = Some(fresh);
            drive_story_list_with_confirmation(&mut sim, confirmed)
                .await
                .unwrap();
            assert_eq!(sim.taps, taps);
            if taps == 0 {
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::WaitingAp);
                assert_eq!(sim.saved.story_ap_balance, Some(balance));
            } else {
                assert_eq!(sim.saved.story_ap_balance, Some(3));
            }
        }
    }

    #[tokio::test]
    async fn unread_ap_chapter_confirmation_never_relocates_or_overrides_catalog() {
        use super::super::story_phase::{
            drive_story_chapter, drive_story_chapter_with_confirmation,
        };
        for case in ["unread", "paid", "expensive", "missing", "restricted"] {
            let row = make_row("第3节 追求永恒者", None, 0, 1, false, false);
            let mut sim =
                StoryChapterSim::new([(94071004, vec![row])].into(), vec![], Some(94071004));
            sim.saved.enable_story_push(Some(false), None);
            sim.saved.workflow.quests.last_mut().unwrap().catalog_ap = Some(24);
            drive_story_chapter(&mut sim).await.unwrap();
            let id = pause_id(&sim.saved);
            let confirmed = sim.saved.take_unread_ap_pause(Some(&id)).unwrap();
            let rows = sim.spot_rows.get_mut(&94071004).unwrap();
            match case {
                "paid" => rows[0].ap = Some(24),
                "expensive" => rows[0].ap = Some(25),
                "missing" => rows.clear(),
                "restricted" => rows[0].restricted = true,
                _ => {}
            }
            drive_story_chapter_with_confirmation(&mut sim, confirmed)
                .await
                .unwrap();
            assert_eq!(sim.confirmation_scans, 1);
            assert_eq!(sim.located_ids, [94071004]);
            assert_eq!(
                sim.taps,
                u32::from(matches!(case, "unread" | "paid")),
                "{case}"
            );
        }
    }

    #[tokio::test]
    async fn quick_story_never_enters_lb7_with_partial_or_filtered_header() {
        // Same wire contract as read_cn_story_list: low confidence text is omitted.
        for (title, confidence) in [
            ("", 1.0),
            ("黄金树海纪行", 0.84),
            ("主线", 0.96),
            ("返回 黄金", 0.98),
            ("返回 主线关卡", 0.99),
            ("黄金树", 0.98),
            ("纳维·米", 0.99),
            ("纪行 纳维", 0.99),
            ("树海纪行", 0.98),
            ("米克特", 0.99),
            ("Lostbelt No.", 0.99),
            ("Lostbelt No.７", 0.98),
            ("LB7", 1.0),
        ] {
            let mut sim = StorySim::new(
                vec![make_row("第1节", Some(12), 0, 1, false, false)],
                vec![],
            );
            sim.saved.workflow.chapter_id = 0;
            sim.saved.enable_story_push(None, None);
            sim.chapter_header = if confidence >= 0.85 {
                title.into()
            } else {
                String::new()
            };
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!((sim.taps, sim.battle_calls), (0, 0), "{title}");
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        }
    }

    #[test]
    fn reserved_story_hud_failure_preserves_manual_pause_and_team_choice() {
        use crate::scheduler::{apply_chapter_pause, SchedulerPhase, SchedulerState};
        for special in [true, false] {
            let mut saved = StorySim::new(vec![], vec![]).saved;
            saved.enable_story_push(Some(true), Some((30, 5)));
            saved.workflow.current_quest_id = Some(10802);
            saved.pending_special_quest_id = special.then_some(10802);
            saved.quest_team_overrides.insert(10802, "original".into());
            pause(
                &mut saved,
                if special {
                    "高难待确认"
                } else {
                    "战败，禁止续关"
                }
                .into(),
            );
            let before = serde_json::to_value(&saved).unwrap();
            for changing_team in [false, true] {
                for balance in [None, Some(4)] {
                    let error = saved
                        .recheck_story_balance(balance, 5, changing_team)
                        .unwrap_err();
                    assert!(error.contains("重试"));
                    assert_eq!(serde_json::to_value(&saved).unwrap(), before);
                    assert_eq!(saved.workflow.stage, ChapterClearStage::Paused);
                    assert_eq!(saved.workflow.awaiting_manual_confirmation, special);
                }
            }
            // An old waiting record must not mask a pending special-quest decision.
            if special {
                saved.wait_for_ap(None);
                saved.workflow.awaiting_manual_confirmation = false;
                assert!(saved.recheck_story_balance(None, 5, false).is_err());
            }
            let mut scheduler = SchedulerState::default();
            apply_chapter_pause(
                &mut scheduler,
                "main_story_push",
                &saved.scheduled_view().workflow,
                1,
            );
            assert_eq!(scheduler.phase, SchedulerPhase::CircuitBroken);
            assert_eq!(scheduler.next_wake_at, None);
            assert_eq!(scheduler.consecutive_global_failures, 0);
        }
    }

    #[test]
    fn overdue_reserved_story_requires_a_measured_balance_before_resuming() {
        for balance in [None, Some(0), Some(19), Some(20)] {
            let mut saved = StorySim::new(vec![], vec![]).saved;
            saved.enable_story_push(None, Some((4, 5)));
            saved.story_phase_ap = Some(15);
            saved.wait_for_ap(Some(4));
            saved.workflow.waiting_ap.as_mut().unwrap().wake_at = Some(1);
            let mut saved: Saved =
                serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
            let ready = saved.recheck_story_balance(balance, 5, false).unwrap();
            assert_eq!(ready, balance == Some(20));
            if ready {
                super::super::prepare_auto_resume(&mut saved).unwrap();
                assert!(saved.reprice_story_entry(15));
                assert_eq!(saved.story_ap_balance, Some(5));
            } else {
                assert_eq!(saved.workflow.stage, ChapterClearStage::WaitingAp);
                let wait = saved.workflow.waiting_ap.unwrap();
                assert_eq!((wait.needed_ap, wait.observed_ap), (15, balance));
                assert!(wait.wake_at.unwrap() > 1);
            }
        }
        let mut saved = StorySim::new(vec![], vec![]).saved;
        saved.enable_story_push(None, Some((4, 5)));
        assert!(!saved.reprice_story_entry(0));
        saved.story_ap_balance = None;
        assert!(!saved.reprice_story_entry(15));
    }

    fn apple_sim(phases: u32, limit: Option<u32>) -> StorySim {
        use crate::runner::ApRecoveryItem::*;
        let mut sim = StorySim::new(
            vec![make_row("第1节", Some(17), 0, phases, false, false)],
            vec![true; phases as usize],
        );
        sim.saved.workflow.chapter_id = 0;
        sim.chapter_header = "终局特异点".into();
        sim.saved.config.ap_recovery_items = vec![Rainbow, Gold];
        sim.saved.config.ap_recovery_limits.gold = limit;
        sim.saved.config.story_push_allow_apple_recovery = true;
        super::super::prepare_story_apples(&mut sim.saved.config, false).unwrap();
        sim.saved.enable_story_push(None, None);
        sim
    }

    fn interlude(ap: u32, spend: bool, apples: bool) -> StorySim {
        use crate::runner::ApRecoveryItem::*;
        let mut sim = StorySim::new(
            vec![make_row("第1节 雪降冥界", Some(ap), 0, 2, false, false)],
            vec![true; 2],
        );
        sim.saved.config.ap_recovery_items = vec![Rainbow, Gold];
        sim.saved.config.story_push_allow_apple_recovery = apples;
        super::super::prepare_story_apples(&mut sim.saved.config, false).unwrap();
        sim.saved.choose_interlude_spending(spend);
        sim
    }

    #[tokio::test]
    async fn main_interlude_spends_its_five_ap_only_when_chosen() {
        let mut paid = interlude(5, true, false);
        drive_story_list(&mut paid).await.unwrap();
        assert_eq!(paid.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!((paid.battle_calls, paid.apples, paid.quartz), (2, 10, 50));

        let mut zero = interlude(5, false, true);
        assert!(!zero.saved.allows_apples());
        drive_story_list(&mut zero).await.unwrap();
        assert_eq!(zero.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!((zero.taps, zero.battle_calls), (0, 0));

        // The 40 AP raids share the map with the story.
        let mut raid = interlude(40, true, true);
        drive_story_list(&mut raid).await.unwrap();
        assert_eq!(raid.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!((raid.taps, raid.battle_calls, raid.apples), (0, 0, 10));
    }

    #[tokio::test]
    async fn main_interlude_short_on_ap_eats_an_apple_or_waits() {
        for apples in [true, false] {
            let mut sim = interlude(5, true, apples);
            sim.inject_ap_recovery = true;
            drive_story_list(&mut sim).await.unwrap();
            // The simulated runner also eats one when a battle starts.
            let eaten = 10 - sim.apples;
            assert_eq!(sim.saved.ap_recovery_usage.gold, eaten);
            assert_eq!(eaten > 0, apples);
            if apples {
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
            } else {
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::WaitingAp);
                assert_eq!(sim.saved.workflow.waiting_ap.as_ref().unwrap().needed_ap, 5);
            }
        }
    }

    #[tokio::test]
    async fn main_interlude_opened_on_the_ap_dialog_waits_for_five_ap() {
        let mut list = interlude(5, true, false);
        list.startup = StoryStartupCheck::ApRecovery;
        drive_story_list(&mut list).await.unwrap();
        let mut chapter = StoryChapterSim::new(Default::default(), vec![], Some(94071004));
        chapter.saved.choose_interlude_spending(true);
        chapter.startup = Ok(StoryStartupCheck::ApRecovery);
        super::super::story_phase::drive_story_chapter(&mut chapter)
            .await
            .unwrap();
        for saved in [list.saved, chapter.saved] {
            assert_eq!(saved.workflow.stage, ChapterClearStage::WaitingAp);
            assert_eq!(saved.workflow.waiting_ap.unwrap().needed_ap, 5);
        }
    }

    #[tokio::test]
    async fn main_interlude_chapter_spends_ap_and_never_offers_a_forced_entry() {
        let row = |ap| make_row("第3节 追求永恒者", ap, 0, 1, false, false);
        let mut sim =
            StoryChapterSim::new([(94071004, vec![row(Some(5))])].into(), vec![], Some(94071004));
        sim.saved.choose_interlude_spending(true);
        super::super::story_phase::drive_story_chapter(&mut sim)
            .await
            .unwrap();
        assert_eq!(sim.taps, 1);

        let mut unread =
            StoryChapterSim::new([(94071004, vec![row(None)])].into(), vec![], Some(94071004));
        unread.saved.choose_interlude_spending(true);
        super::super::story_phase::drive_story_chapter(&mut unread)
            .await
            .unwrap();
        assert_eq!(unread.taps, 0);
        assert_eq!(unread.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(!unread.saved.can_confirm_unread_ap());
    }

    #[test]
    fn apple_entry_rejects_empty_and_quartz_and_scheduler_cannot_inherit_permission() {
        use crate::runner::{apple_only_recovery_items, ApRecoveryItem::*};
        assert_eq!(
            apple_only_recovery_items(&[Gold, Rainbow, Silver, Bronze, Copper]),
            vec![Gold, Silver, Bronze, Copper]
        );
        for items in [vec![], vec![Rainbow]] {
            let mut config = apple_sim(1, None).saved.config;
            config.ap_recovery_items = items;
            assert!(super::super::prepare_story_apples(&mut config, false)
                .unwrap_err()
                .contains("未配置可用的苹果"));
        }
        for scheduled in [false, true] {
            let mut config = apple_sim(1, None).saved.config;
            config.scheduler_zero_spend = !scheduled;
            super::super::prepare_story_apples(&mut config, scheduled).unwrap();
            assert!(!config.story_push_allow_apple_recovery && config.ap_recovery_items.is_empty());
        }
    }

    #[test]
    fn cancelled_after_verification_restores_both_apple_counts_on_restart() {
        check_apple_reservation_cancel(false);
    }

    #[test]
    fn profile_shutdown_vetoes_apple_before_waiting_for_the_journal() {
        check_apple_reservation_cancel(true);
    }

    fn check_apple_reservation_cancel(profile_close: bool) {
        use super::super::Control;
        use crate::device_operation::DeviceOperationCoordinator;
        use crate::runner::{ApRecoveryItem::Gold, BattleRunHandle, RunnerHandle, RunnerState};
        use std::sync::{atomic::Ordering, Arc, Mutex};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("story.json");
        let run = Arc::new(BattleRunHandle::new(
            uuid::Uuid::nil(),
            RunnerState::Running,
            Some(1),
        ));
        let mut saved = apple_sim(1, Some(1)).saved;
        saved.workflow.current_quest_id = Some(42);
        saved.story_phase_apple_key = Some((42, 0, 1));
        let id = saved.workflow.id.clone();
        let store = super::super::ChapterClearWorkflowStore::default();
        *store.0.lock().unwrap() = Control {
            working: true,
            current: Some(saved),
            ..Default::default()
        };
        let binding = store.bind_battle(&id, 0, run.clone()).unwrap();
        assert!(store.stop_workflow("stale-id", &file, |_| Ok(())).is_err());
        assert!(!run.cancel.load(Ordering::Acquire));
        let (closing_tx, closing_rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let (verified_tx, verified_rx) = std::sync::mpsc::channel();
            let stop = scope.spawn(|| {
                let rx = verified_rx;
                rx.recv().unwrap();
                if profile_close {
                    let mut handle = RunnerHandle::new_idle();
                    handle.replace_current(run.clone(), false);
                    assert!(crate::profiles::shutdown::begin_profile_close(
                        &DeviceOperationCoordinator::default(),
                        &store,
                        &Mutex::new(handle),
                    ));
                    closing_tx.send(()).unwrap();
                    // Scheduler shutdown takes the journal even for a manual
                    // battle. It cannot signal this workflow on its own.
                    assert!(!store.0.lock().unwrap().cancel_bound(&Arc::default()));
                }
                store.stop_workflow(&id, &file, |_| Ok(())).unwrap()
            });
            let mut taps = 0;
            let mut cancelled_before_dispatch = false;
            let decision =
                store
                    .0
                    .lock()
                    .unwrap()
                    .reserve_story_apple_at(&file, &run.cancel, Gold, || {
                        let pending: Saved =
                            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
                        assert_eq!(pending.ap_recovery_usage.gold, 1);
                        assert_eq!(pending.story_apple_count((42, 0, 1)), 1);
                        verified_tx.send(()).unwrap();
                        if profile_close {
                            closing_rx
                                .recv_timeout(std::time::Duration::from_secs(3))
                                .unwrap();
                            cancelled_before_dispatch = run.cancel.load(Ordering::Acquire)
                                && binding.workflow.load(Ordering::Acquire);
                            return Ok(());
                        }
                        // The real stop handler has to signal before acquiring the
                        // journal lock. The sidecar itself reports a valid frame.
                        let start = std::time::Instant::now();
                        while !run.cancel.load(Ordering::Acquire)
                            || !binding.workflow.load(Ordering::Acquire)
                        {
                            assert!(
                                start.elapsed() < std::time::Duration::from_secs(3),
                                "stop blocked on journal"
                            );
                            std::thread::yield_now();
                        }
                        Ok(())
                    });
            if decision.is_ok() {
                taps += 1;
                run.progress.lock().unwrap().ap_recovery_usage.increment(Gold);
            }
            assert_eq!(taps, 0, "a touch must not be dispatched");
            if profile_close {
                assert!(cancelled_before_dispatch);
            }
            assert_eq!(
                decision.unwrap_err(),
                ConfirmFailure::Rejected("推图已停止".into())
            );
            assert_eq!(stop.join().unwrap().stage, ChapterClearStage::Stopped);
        });
        let restarted: Saved = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(restarted.workflow.stage, ChapterClearStage::Stopped);
        let control = store.0.lock().unwrap();
        for saved in [control.current.as_ref().unwrap(), &restarted] {
            assert_eq!(saved.ap_recovery_usage.gold, 0);
            assert_eq!(saved.story_apple_count((42, 0, 1)), 0);
        }
        assert_eq!(run.progress.lock().unwrap().ap_recovery_usage.gold, 0);
    }

    #[test]
    fn apple_stop_binding_tracks_only_the_live_battle_and_workflow() {
        use super::super::ChapterClearWorkflowStore;
        use crate::runner::{BattleRunHandle, RunnerState};
        use std::sync::{atomic::Ordering, Arc};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("story.json");
        let store = ChapterClearWorkflowStore::default();
        let saved = apple_sim(1, Some(1)).saved;
        let id = saved.workflow.id.clone();
        let new_run = || {
            Arc::new(BattleRunHandle::new(
                uuid::Uuid::new_v4(),
                RunnerState::Running,
                Some(1),
            ))
        };
        let old = new_run();
        let current = new_run();
        {
            let mut control = store.0.lock().unwrap();
            control.current = Some(saved);
            control.working = true;
            control.generation = 3;
        }
        let previous_binding = store.bind_battle(&id, 3, old.clone()).unwrap();
        drop(previous_binding);
        let binding = store.bind_battle(&id, 3, current.clone()).unwrap();
        let stale = new_run();
        assert!(store.bind_battle(&id, 2, stale.clone()).is_none());
        assert!(stale.cancel.load(Ordering::Acquire));
        store.stop_workflow(&id, &file, |_| Ok(())).unwrap();
        assert!(!old.cancel.load(Ordering::Acquire));
        assert!(current.cancel.load(Ordering::Acquire));
        assert!(binding.workflow.load(Ordering::Acquire));
    }

    #[test]
    fn apple_journal_survives_stop_before_callback_and_rejects_another_run() {
        use super::super::Control;
        use crate::runner::{ApRecoveryItem::*, BattleRunHandle, RunnerState};
        use std::sync::{atomic::AtomicBool, Arc};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("story.json");
        let run = Arc::new(BattleRunHandle::new(
            uuid::Uuid::nil(),
            RunnerState::Starting,
            Some(1),
        ));
        let mut saved = apple_sim(1, Some(1)).saved;
        saved.workflow.current_quest_id = Some(42);
        saved.story_phase_apple_key = Some((42, 0, 1));
        let mut state = Control {
            working: true,
            current: Some(saved),
            battle: Some(run.clone()),
            ..Default::default()
        };
        assert!(state
            .reserve_story_apple_at(&file, &Arc::new(AtomicBool::new(false)), Gold, || Ok(()))
            .is_err());
        assert!(state
            .reserve_story_apple_at(&file, &run.cancel, Rainbow, || Ok(()))
            .is_err());
        let veto = state.reserve_story_apple_at(&file, &run.cancel, Gold, || {
            let written: Saved = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            assert_eq!(written.ap_recovery_usage.gold, 1);
            Err("late veto".into())
        });
        assert_eq!(
            veto.unwrap_err(),
            ConfirmFailure::Rejected("late veto".into())
        );
        let jitter = state.reserve_story_apple_at(&file, &run.cancel, Gold, || {
            Err(ConfirmFailure::FrameUnstable)
        });
        assert_eq!(jitter, Err(ConfirmFailure::FrameUnstable));
        let restored: Saved = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(restored.ap_recovery_usage.gold, 0);
        assert_eq!(restored.story_apple_count((42, 0, 1)), 0);
        state
            .reserve_story_apple_at(&file, &run.cancel, Gold, || Ok(()))
            .unwrap();
        assert!(state
            .reserve_story_apple_at(&file, &run.cancel, Gold, || Ok(()))
            .is_err());
        let saved: Saved = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved.ap_recovery_usage.gold, 1);
        assert_eq!(saved.story_apple_count((42, 0, 1)), 1);
        assert_eq!(saved.ap_recovery_usage.rainbow, 0);
    }

    #[tokio::test]
    async fn entry_and_battle_share_the_saved_limit_and_resume_without_reentering() {
        let mut sim = apple_sim(3, Some(2));
        sim.inject_ap_recovery = true;
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!((sim.taps, sim.apples, sim.quartz), (3, 8, 50));
        assert_eq!(sim.saved.workflow.battle_runs, 1);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::WaitingAp);
        assert!(sim
            .saved
            .workflow
            .message
            .contains("已配置苹果已用完或达到上限"));
        let persisted: Saved =
            serde_json::from_value(serde_json::to_value(&sim.saved).unwrap()).unwrap();
        assert!(persisted.workflow.allow_apple_recovery);
        assert_eq!(persisted.ap_recovery_usage.gold, 2);
    }

    #[tokio::test]
    async fn repeated_entry_caps_at_three_and_empty_stock_or_scheduler_waits() {
        for (stock, scheduled, expected) in [(10, false, 3), (0, false, 0), (10, true, 0)] {
            let mut sim = apple_sim(1, None);
            sim.inject_ap_recovery = true;
            sim.repeat_recovery = true;
            sim.apples = stock;
            if scheduled {
                sim.saved.enable_story_push(None, Some((50, 1)));
            }
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::WaitingAp);
            assert_eq!(
                (sim.taps, sim.apples, sim.quartz),
                (1, stock - expected, 50)
            );
            assert_eq!(sim.saved.ap_recovery_usage.gold, expected);
        }
    }

    #[tokio::test]
    async fn same_phase_after_restart_keeps_apple_cap_until_progress_advances() {
        let mut sim = apple_sim(3, None);
        sim.inject_ap_recovery = true;
        sim.repeat_recovery = true;
        for (phase, total) in [(0, 3), (0, 3), (1, 6)] {
            sim.rows[0].progress = Some(phase);
            // Reload the same durable record as manual recheck and continue.
            sim.saved = serde_json::from_slice(&serde_json::to_vec(&sim.saved).unwrap()).unwrap();
            sim.saved.workflow.waiting_ap = None;
            sim.saved.workflow.stage = ChapterClearStage::Scanning;
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::WaitingAp);
            assert_eq!(
                sim.saved
                    .story_apple_count(sim.saved.story_phase_apple_key.unwrap()),
                3
            );
            assert_eq!(sim.saved.ap_recovery_usage.gold, total);
            assert_eq!(sim.battle_calls, total);
        }
    }

    #[tokio::test]
    async fn failed_entry_on_another_quest_cannot_reset_the_phase_budget() {
        use super::super::Control;
        use crate::runner::{ApRecoveryItem::Gold, BattleRunHandle, RunnerState};
        use std::sync::Arc;

        fn resume(sim: &mut StorySim, row: StoryQuestRow) {
            sim.saved = serde_json::from_slice(&serde_json::to_vec(&sim.saved).unwrap()).unwrap();
            sim.saved.workflow.waiting_ap = None;
            sim.saved.workflow.stage = ChapterClearStage::Scanning;
            sim.rows = vec![row];
        }

        for legacy in [false, true] {
            let mut sim = apple_sim(3, None);
            let a = sim.rows[0].clone();
            sim.inject_ap_recovery = true;
            sim.repeat_recovery = true;
            drive_story_list(&mut sim).await.unwrap();
            let key = sim.saved.story_phase_apple_key.unwrap();
            assert_eq!(sim.saved.story_apple_count(key), 3);
            if legacy {
                let mut raw = serde_json::to_value(&sim.saved).unwrap();
                raw.as_object_mut().unwrap().remove("storyPhaseAppleCounts");
                raw["storyPhaseApplesUsed"] = 3.into();
                sim.saved = serde_json::from_value(raw).unwrap();
            }

            let b = make_row("第2节 北方要塞", Some(17), 0, 3, false, false);
            resume(&mut sim, b.clone());
            sim.pre_tap_rows = Some(vec![StoryQuestRow {
                progress: Some(1),
                ..b
            }]);
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
            assert!(sim.saved.workflow.message.contains("主线阶段已变化"));
            assert_ne!(sim.saved.workflow.current_quest_id, Some(key.0));
            assert_eq!(sim.saved.story_phase_apple_key, Some(key));
            assert_eq!((sim.taps, sim.battle_calls), (1, 3));

            resume(&mut sim, a.clone());
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::WaitingAp);
            assert_eq!(sim.saved.workflow.current_quest_id, Some(key.0));
            assert_eq!(sim.saved.story_apple_count(key), 3);
            assert_eq!(sim.battle_calls, 3);

            // Also try to bypass the route guard at the actual pre-spend journal.
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("story.json");
            let run = Arc::new(BattleRunHandle::new(
                uuid::Uuid::nil(),
                RunnerState::Starting,
                Some(1),
            ));
            let mut control = Control {
                working: true,
                current: Some(sim.saved.clone()),
                battle: Some(run.clone()),
                ..Default::default()
            };
            assert!(control
                .reserve_story_apple_at(&file, &run.cancel, Gold, || Ok(()))
                .unwrap_err()
                .to_string()
                .contains("上限"));
            assert!(!file.exists());

            resume(
                &mut sim,
                StoryQuestRow {
                    progress: Some(1),
                    ..a
                },
            );
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.story_apple_count((key.0, 1, 3)), 3);
            assert_eq!(sim.saved.ap_recovery_usage.gold, 6);
            assert_eq!(sim.battle_calls, 6);
        }
    }

    #[tokio::test]
    async fn two_entered_quests_keep_independent_budgets_until_verified_progress() {
        let mut sim = apple_sim(3, None);
        sim.inject_ap_recovery = true;
        sim.repeat_recovery = true;
        let a = sim.rows[0].clone();
        let b = make_row("第2节 北方要塞", Some(17), 0, 3, false, false);
        let b_key = (super::super::story_phase::story_quest_key(&b.title), 0, 3);
        for (row, spent) in [(a.clone(), 3), (b, 6), (a, 6)] {
            sim.saved = serde_json::from_slice(&serde_json::to_vec(&sim.saved).unwrap()).unwrap();
            sim.saved.workflow.waiting_ap = None;
            sim.saved.workflow.stage = ChapterClearStage::Scanning;
            sim.rows = vec![row];
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::WaitingAp);
            assert_eq!(sim.saved.ap_recovery_usage.gold, spent);
        }
        assert_eq!(sim.saved.story_phase_apple_counts.len(), 2);
        assert_eq!(sim.saved.story_apple_count(b_key), 3);

        // After natural recovery, genuinely advance A through its cutscenes.
        sim.inject_ap_recovery = false;
        sim.battles_per_phase.clear();
        sim.saved.workflow.waiting_ap = None;
        sim.saved.workflow.stage = ChapterClearStage::Scanning;
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.rows[0].progress, Some(3));
        assert_eq!(sim.saved.story_phase_apple_counts.len(), 1);
        assert_eq!(sim.saved.story_apple_count(b_key), 3);
        assert_eq!(sim.saved.ap_recovery_usage.gold, 6);
    }

    #[tokio::test]
    async fn startup_ap_dialog_never_spends_or_hands_off_an_unverified_quest() {
        for (allow, scheduled, stage) in [
            (false, false, ChapterClearStage::WaitingAp),
            (false, true, ChapterClearStage::WaitingAp),
            (true, false, ChapterClearStage::Paused),
        ] {
            let mut sim = apple_sim(1, None);
            sim.saved.config.story_push_allow_apple_recovery = allow;
            sim.saved.config.scheduler_zero_spend = scheduled;
            sim.saved
                .enable_story_push(None, scheduled.then_some((50, 1)));
            sim.startup = StoryStartupCheck::ApRecovery;
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, stage);
            assert_eq!(
                (sim.taps, sim.battle_calls, sim.apples, sim.quartz),
                (0, 0, 10, 50)
            );
        }
    }

    #[tokio::test]
    async fn later_ap_dialog_never_replaces_manual_or_scheduled_story_driver_error() {
        use super::super::runtime::{evaluate_story_startup_screen, finish_drive};
        for scheduled in [false, true] {
            for message in [
                "OCR 读取失败",
                "detect: sidecar response timeout",
                "输入发送失败",
            ] {
                let mut sim = apple_sim(1, None);
                sim.saved.config.story_push_allow_apple_recovery = false;
                sim.saved.config.scheduler_zero_spend = scheduled;
                sim.saved
                    .enable_story_push(None, scheduled.then_some((50, 1)));
                assert!(!sim.saved.allows_apples());
                sim.post_tap_error = Some(message.into());
                let result = drive_story_list(&mut sim).await;
                assert_eq!(sim.taps, 1);
                let mut port = super::Simulation::new(1);
                port.saved = sim.saved;
                // The very next frame would match an AP dialog if polled.
                assert_eq!(
                    evaluate_story_startup_screen(Screen::APRecovery, &[], &[], false),
                    Ok(StoryStartupCheck::ApRecovery)
                );
                let reason =
                    finish_drive(&mut port, result).unwrap_err();
                pause(&mut port.saved, reason);
                assert_eq!(port.saved.workflow.stage, ChapterClearStage::Paused);
                assert_eq!(port.saved.workflow.message, message);
                assert!(port.saved.workflow.waiting_ap.is_none());
            }
        }
    }

    #[tokio::test]
    async fn specified_story_chapter_handles_ap_recovery_and_preserves_driver_errors() {
        use super::super::runtime::{
            classify_clear_reward_danger, finish_drive, ClearRewardOutcome,
        };
        use super::super::story_phase::{drive_story_chapter, StoryChapterLocateOutcome};
        use crate::commands::automation::cn_nav::{CnDangerKind, CnModalDecision};

        assert_eq!(
            classify_clear_reward_danger(CnModalDecision::PauseDanger {
                kind: CnDangerKind::ApRecovery,
                reason: "AP 恢复".into(),
            }),
            Ok(Some(ClearRewardOutcome::ApRecovery))
        );
        assert_eq!(
            classify_clear_reward_danger(CnModalDecision::PauseDanger {
                kind: CnDangerKind::DefeatOrRevive,
                reason: "战斗败北".into(),
            }),
            Err("战斗败北".into())
        );

        for (from_startup, allow, scheduled, expected_stage) in [
            (true, false, false, ChapterClearStage::WaitingAp),
            (true, false, true, ChapterClearStage::WaitingAp),
            (true, true, false, ChapterClearStage::Paused),
            (false, false, false, ChapterClearStage::WaitingAp),
            (false, false, true, ChapterClearStage::WaitingAp),
            (false, true, false, ChapterClearStage::Paused),
        ] {
            let mut sim = StoryChapterSim::new(std::collections::BTreeMap::new(), vec![], None);
            sim.saved.config.story_push_allow_apple_recovery = allow;
            sim.saved.config.scheduler_zero_spend = scheduled;
            sim.saved
                .enable_story_push(None, scheduled.then_some((50, 1)));
            if from_startup {
                sim.startup = Ok(StoryStartupCheck::ApRecovery);
            } else {
                sim.locate_override = Some(Ok(StoryChapterLocateOutcome::ApRecovery));
            }
            drive_story_chapter(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, expected_stage);
            assert_eq!(
                (sim.taps, sim.battle_calls, sim.apples, sim.quartz),
                (0, 0, 10, 50)
            );
        }

        for scheduled in [false, true] {
            for message in ["OCR 读取失败", "detect: sidecar response timeout"] {
                let mut sim = StoryChapterSim::new(std::collections::BTreeMap::new(), vec![], None);
                sim.saved.config.story_push_allow_apple_recovery = false;
                sim.saved.config.scheduler_zero_spend = scheduled;
                sim.saved
                    .enable_story_push(None, scheduled.then_some((50, 1)));
                sim.locate_override = Some(Err(message.into()));
                let result = drive_story_chapter(&mut sim).await;
                let mut port = super::Simulation::new(1);
                port.saved = sim.saved;
                let reason =
                    finish_drive(&mut port, result).unwrap_err();
                pause(&mut port.saved, reason);
                assert_eq!(port.saved.workflow.stage, ChapterClearStage::Paused);
                assert_eq!(port.saved.workflow.message, message);
                assert!(port.saved.workflow.waiting_ap.is_none());
            }
        }
    }

    #[tokio::test]
    async fn story_entry_and_battle_pause_on_ambiguous_recovery_without_losing_the_error() {
        use crate::runner::StoryApRecoveryOutcome::*;
        for entry in [true, false] {
            for outcome in [ListNotReady, UncertainOutcome,
                FirewallOrRecognitionError("确认弹窗画面在点击前发生变化，已取消本次点击并暂停核对".into()),
                FirewallOrRecognitionError("OCR 读取失败".into())] {
                let mut sim = apple_sim(1, None);
                sim.inject_ap_recovery = entry;
                sim.recovery_error = Some(outcome.clone());
                // Still the same dialog after a confirmation nobody saw land.
                sim.repeat_recovery = entry;
                drive_story_list(&mut sim).await.unwrap();
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
                assert_eq!(sim.saved.workflow.message, outcome.pause_reason().unwrap());
                assert!(sim.saved.workflow.waiting_ap.is_none());
                assert_eq!(sim.saved.ap_recovery_usage.gold, u32::from(outcome == UncertainOutcome));
                assert_eq!(sim.saved.story_apple_count(sim.saved.story_phase_apple_key.unwrap()), u8::from(outcome == UncertainOutcome));
            }
        }
    }

    /// The quest list of a chapter has no name in the runner, so it cannot tell
    /// that the apple dialog closed. The story looks for itself and goes on.
    #[tokio::test]
    async fn one_apple_carries_on_into_the_quest_or_from_the_list() {
        use crate::runner::StoryApRecoveryOutcome::UncertainOutcome;
        for back_on_list in [false, true] {
            for seen_closed in [false, true] {
                let mut sim = apple_sim(1, None);
                sim.battles_per_phase = vec![false];
                sim.inject_ap_recovery = true;
                sim.list_after_refill = back_on_list;
                sim.recovery_error = (!seen_closed).then_some(UncertainOutcome);
                drive_story_list(&mut sim).await.unwrap();
                let case = format!("list {back_on_list}, closed {seen_closed}");
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed, "{case}");
                assert_eq!((sim.apples, sim.quartz), (9, 50), "{case}");
                assert_eq!(sim.saved.ap_recovery_usage.gold, 1, "{case}");
                assert_eq!(sim.taps, 1 + u32::from(back_on_list), "{case}");
            }
        }
    }

    #[tokio::test]
    async fn story_push_ap_recovery_waits_without_spending_and_defeat_never_resumes() {
        for defeat in [false, true] {
            let mut sim = StorySim::new(
                vec![make_row("第1节", Some(17), 0, 1, false, false)],
                vec![],
            );
            sim.saved.workflow.chapter_id = 0;
            sim.chapter_header = "终局特异点".into();
            sim.saved.enable_story_push(None, None);
            sim.inject_ap_recovery = !defeat;
            sim.inject_defeat = defeat;
            let now = chrono::Utc::now().timestamp();
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!((sim.taps, sim.apples, sim.quartz), (1, 10, 50));
            assert!(!sim.saved.workflow.can_safe_retreat_zero_ap);
            assert_eq!(
                super::super::workflow::safe_retreat_target(&sim.saved),
                None
            );
            if defeat {
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
                assert!(super::super::prepare_auto_resume(&mut sim.saved).is_err());
            } else {
                assert_eq!(sim.saved.workflow.stage, ChapterClearStage::WaitingAp);
                let wait = sim.saved.workflow.waiting_ap.as_ref().unwrap();
                assert_eq!(wait.needed_ap, 17);
                assert_eq!(wait.observed_ap, None);
                assert!(wait.wake_at.unwrap() >= now + 17 * 300);
                let raw = serde_json::to_value(&sim.saved).unwrap();
                assert_eq!(raw["workflow"]["apPolicy"]["kind"], "naturalAp");
                assert_eq!(raw["workflow"]["apPolicy"]["maxApPerPhase"], 40);
                let mut loaded: Saved = serde_json::from_value(raw).unwrap();
                super::super::prepare_auto_resume(&mut loaded).unwrap();
                assert!(loaded.workflow.waiting_ap.is_none());
            }
        }
    }

    #[tokio::test]
    async fn unreadable_or_stalled_catalog_list_never_skips_to_a_later_quest() {
        for unreadable in [false, true] {
            let later = make_row("第2节 大碰撞", Some(0), 0, 1, false, false);
            let mut sim =
                StoryChapterSim::new([(94071002, vec![later.clone()])].into(), vec![], None);
            let stalled = if unreadable { vec![] } else { vec![later] };
            sim.pages = [stalled.clone(), stalled.clone(), stalled].into();
            super::super::story_phase::drive_story_chapter(&mut sim)
                .await
                .unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
            assert_eq!((sim.saved.workflow.skipped_quests, sim.taps), (0, 0));
            assert_eq!(sim.located_ids, [94071002]);
        }
    }

    #[tokio::test]
    async fn story_chapter_scroll_recovers_a_dropped_drag_before_section_15_in_both_modes() {
        use super::super::story_phase::drive_story_chapter;
        for push in [false, true] {
            let free = make_row("自由关卡", Some(18), 0, 3, true, false);
            let cleared = make_row("前一节", Some(0), 1, 1, false, false);
            let title = "第15节 散热大公";
            let target = make_row(title, Some(if push { 15 } else { 0 }), 6, 7, false, false);
            let mut sim = StoryChapterSim::new(
                [(94071004, vec![free.clone()])].into(),
                vec![false],
                Some(94071004),
            );
            sim.saved.workflow.quests.last_mut().unwrap().title = title.into();
            if push {
                sim.saved.enable_story_push(Some(false), Some((60, 3)));
                sim.saved.workflow.quests.last_mut().unwrap().catalog_ap = Some(15);
            }
            sim.pages = [vec![free], vec![cleared], vec![target]].into();
            drive_story_chapter(&mut sim).await.unwrap();
            assert_eq!(sim.taps, 1, "{}", sim.saved.workflow.message);
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
            assert!(sim.pages.is_empty());
            assert_eq!(sim.located_ids, [94071004]);
        }
    }

    #[tokio::test]
    async fn story_push_catalog_guards_boss_cost_and_reserve_before_tap() {
        use super::super::story_phase::drive_story_chapter;
        for (actual, pause, balance, expected) in [
            (15, None, 40, ChapterClearStage::Paused),
            (31, Some(false), 40, ChapterClearStage::Paused),
            (15, Some(false), 17, ChapterClearStage::WaitingAp),
            (15, Some(false), 18, ChapterClearStage::Completed),
            (0, Some(false), 3, ChapterClearStage::Completed),
        ] {
            let row = make_row("第3节 追求永恒者", Some(actual), 0, 1, false, false);
            let mut sim =
                StoryChapterSim::new([(94071004, vec![row])].into(), vec![false], Some(94071004));
            let plan = StoryChapterSim::sample_plan(
                crate::commands::quest_guide::MainInterludeRouteMode::SingleMap,
            );
            sim.saved = super::super::workflow::new_story_queue(
                sim.saved.config,
                crate::commands::quest_guide::ChapterClearPlan {
                    chapter_id: 108,
                    chapter_name: "终局特异点".into(),
                    quests: plan.quests,
                },
                Some(94071004),
                sim.saved.serial,
                Default::default(),
                &Default::default(),
                Some(&[(94071004, Some(30))].into()),
            )
            .unwrap();
            sim.saved.enable_story_push(pause, Some((balance, 3)));
            drive_story_chapter(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, expected);
            assert_eq!(
                sim.taps,
                u32::from(expected == ChapterClearStage::Completed)
            );
            if pause.is_none() {
                assert!(sim.saved.workflow.message.contains("追求永恒者"));
                assert!(sim.saved.workflow.message.contains("禁续关"));
                assert_eq!(sim.saved.pending_special_quest_id, Some(94071004));
                assert!(super::super::prepare_auto_resume(&mut sim.saved).is_err());
            }
            if expected == ChapterClearStage::WaitingAp {
                let wait = sim.saved.workflow.waiting_ap.unwrap();
                assert_eq!((wait.needed_ap, wait.observed_ap), (15, Some(17)));
            }
        }
    }

    #[test]
    fn story_push_applies_final_quoted_price_once_and_preserves_reserve() {
        let mut saved = StorySim::new(vec![], vec![]).saved;
        saved.enable_story_push(None, Some((20, 5)));
        assert!(saved.reprice_story_entry(12));
        assert_eq!(saved.story_ap_balance, Some(8));
        assert!(saved.reprice_story_entry(15));
        assert_eq!(saved.story_ap_balance, Some(5));
        assert!(saved.reprice_story_entry(0));
        assert_eq!(saved.story_ap_balance, Some(20));
        assert!(!saved.reprice_story_entry(16));
        assert_eq!(saved.workflow.waiting_ap.unwrap().observed_ap, Some(20));
    }

    #[test]
    fn story_push_rechecks_cost_when_zero_ap_story_unlocks_paid_phase() {
        use super::super::StoryApPolicy;
        let before = make_row("第2节 大碰撞", Some(0), 0, 2, false, false);
        let after = StorySim::new(
            vec![make_row("第2节 大碰撞", Some(12), 1, 2, false, false)],
            vec![],
        )
        .view();
        let natural = StoryApPolicy::NaturalAp {
            max_ap_per_phase: None,
            reserve: 0,
        };
        assert_eq!(
            verify_story_progress_advanced(&before, &after, natural, Some(15)),
            Ok(false)
        );
        assert!(verify_story_progress_advanced(&before, &after, natural, Some(10)).is_err());
        assert!(
            verify_story_progress_advanced(&before, &after, StoryApPolicy::ZeroOnly, None).is_err()
        );
    }

    #[tokio::test]
    async fn story_push_skips_absent_target_only_for_open_later_section() {
        for locked in [true, false] {
            let mut later = make_row("第3节 追求永恒者", Some(15), 0, 1, false, false);
            later.locked = locked;
            let mut sim = StoryChapterSim::new(
                [(94071003, vec![later.clone()]), (94071004, vec![later])].into(),
                vec![],
                Some(94071003),
            );
            sim.saved.enable_story_push(None, None);
            super::super::story_phase::drive_story_chapter(&mut sim)
                .await
                .unwrap();
            assert_eq!(sim.taps, 0);
            assert_eq!(
                sim.saved.workflow.quests[1].status == super::super::ChapterClearQuestStatus::Skipped,
                !locked
            );
            assert_eq!(
                sim.saved.workflow.current_quest_id,
                Some(if locked { 94071003 } else { 94071004 })
            );
        }
    }

    #[tokio::test]
    async fn legacy_story_journals_cannot_opt_into_paid_taps_even_with_stale_flags() {
        let row = make_row("第3节 追求永恒者", Some(1), 0, 1, false, false);
        let mut list = StorySim::new(vec![row.clone()], vec![]);
        let mut old = serde_json::to_value(&list.saved).unwrap();
        old["workflow"].as_object_mut().unwrap().remove("apPolicy");
        list.saved = serde_json::from_value(old).unwrap();
        assert_eq!(
            list.saved.workflow.ap_policy,
            super::super::StoryApPolicy::ZeroOnly
        );
        drive_story_list(&mut list).await.unwrap();
        assert_eq!(list.taps, 0);
        let mut chapter =
            StoryChapterSim::new([(94071004, vec![row])].into(), vec![], Some(94071004));
        chapter.saved.workflow.allow_natural_ap = true;
        super::super::story_phase::drive_story_chapter(&mut chapter)
            .await
            .unwrap();
        assert_eq!(chapter.taps, 0);
        assert_eq!(chapter.saved.workflow.stage, ChapterClearStage::Paused);
    }

    #[test]
    fn scheduled_stop_is_synchronous_and_specific_to_the_bound_run_and_id() {
        use super::super::{ChapterDispatch, Control};
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("chapter-clear-workflow.json");
        let mut store = Control::default();
        let saved = StorySim::new(vec![], vec![]).saved;
        let dispatch = ChapterDispatch {
            cancel: Default::default(),
            serial: saved.serial.clone(),
            revision: 1,
            own_id: None,
            peer_id: None,
        };
        store
            .begin_bound(saved, &file, Some(&dispatch), false)
            .unwrap();
        let chapter = store.cancel.clone();
        assert!(!store.cancel_bound(&Default::default()));
        assert!(!chapter.load(Ordering::Acquire));
        let bound = store.current.take().unwrap();
        store.current = Some(StorySim::new(vec![], vec![]).saved);
        assert!(!store.cancel_bound(&dispatch.cancel));
        assert!(!chapter.load(Ordering::Acquire));
        store.current = Some(bound);
        dispatch.cancel.store(true, Ordering::Release);
        assert!(store.cancel_bound(&dispatch.cancel));
        assert!(chapter.load(Ordering::Acquire));
        let scheduler = crate::scheduler::SchedulerStore::default();
        let lease = crate::device_operation::OperationCancellation::default();
        assert!(scheduler
            .input_if_active(&chapter, &lease, || panic!("late tap"))
            .is_err());
        assert!(!lease.is_cancelled());
        store.working = false;
        store.current.as_mut().unwrap().mark_stopped();
        store
            .begin_new(StorySim::new(vec![], vec![]).saved, &file)
            .unwrap();
        assert!(!store.cancel_bound(&dispatch.cancel));
        assert!(!store.cancel.load(Ordering::Acquire));
    }

    #[test]
    fn waiting_push_can_replace_its_start_or_return_after_the_peer_finishes() {
        use super::super::{ChapterDispatch, Control, CHAPTER_BUSY};
        for stage in [
            ChapterClearStage::Completed,
            ChapterClearStage::Stopped,
            ChapterClearStage::Paused,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("chapter-clear-workflow.json");
            let mut old = StorySim::new(vec![], vec![]).saved;
            old.enable_story_push(None, Some((3, 1)));
            old.start_from_quest_id = Some(10801);
            old.story_phase_ap = Some(15);
            old.wait_for_ap(Some(3));
            let mut peer = StorySim::new(vec![], vec![]).saved;
            peer.workflow.stage = stage;
            peer.suspended = Some(Box::new(old.clone()));
            let dispatch = ChapterDispatch {
                cancel: Default::default(),
                serial: old.serial.clone(),
                revision: 0,
                own_id: Some(old.workflow.id.clone()),
                peer_id: Some(peer.workflow.id.clone()),
            };
            let mut store = Control {
                current: Some(peer),
                ..Default::default()
            };
            let mut returning = old.clone();
            assert!(returning.recheck_story_balance(Some(16), 1, false).unwrap());
            super::super::prepare_auto_resume(&mut returning).unwrap();
            let result = store.begin_bound(returning, &file, Some(&dispatch), true);
            if stage == ChapterClearStage::Paused {
                assert_eq!(result.unwrap_err(), CHAPTER_BUSY);
                assert_eq!(
                    store.find_bound(&old.workflow.id).unwrap().workflow.stage,
                    ChapterClearStage::WaitingAp
                );
                continue;
            }
            result.unwrap();
            assert_eq!(store.view().unwrap().id, old.workflow.id);
            store.current = Some(old);
            store.working = false;
            let mut replacement = StorySim::new(vec![], vec![]).saved;
            replacement.start_from_quest_id = Some(10802);
            replacement.enable_story_push(None, Some((30, 1)));
            let new_id = replacement.workflow.id.clone();
            store
                .begin_bound(replacement, &file, Some(&dispatch), false)
                .unwrap();
            assert_eq!(store.view().unwrap().id, new_id);
            assert_eq!(store.current.unwrap().start_from_quest_id, Some(10802));
        }
    }

    #[test]
    fn full_reset_clears_both_chapter_slots_and_scheduler_ids_on_disk() {
        use super::super::{discard_saved, Control};
        use crate::scheduler::{reset_chapter_journals, SchedulerState};
        use crate::storage::{read_json_or_default, write_json_atomic};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("chapter-clear-workflow.json");
        let schedule = dir.path().join("scheduler.json");
        for completed in [false, true] {
            let mut story = StorySim::new(vec![], vec![]).saved;
            story.enable_story_push(None, Some((5, 1)));
            story.wait_for_ap(Some(5));
            let mut free = StorySim::new(vec![], vec![]).saved;
            free.workflow.stage = ChapterClearStage::Paused;
            free.workflow.paused_by_activity_end = true;
            let mut scheduler = SchedulerState::default();
            scheduler.tasks[2].active_workflow_id = Some(story.workflow.id.clone());
            scheduler.tasks[4].active_workflow_id = Some(free.workflow.id.clone());
            scheduler.tasks[2].story_next_ap = Some(15);
            let current = if completed {
                story.workflow.stage = ChapterClearStage::Completed;
                story.workflow.waiting_ap = None;
                story.suspended = Some(Box::new(free));
                story
            } else {
                free.suspended = Some(Box::new(story));
                free
            };
            write_json_atomic(&file, &current, "test").unwrap();
            write_json_atomic(&schedule, &scheduler, "test").unwrap();
            let mut control = Control {
                current: read_json_or_default(&file, "test").unwrap(),
                ..Default::default()
            };
            assert!(control.current.as_ref().unwrap().suspended.is_some());
            reset_chapter_journals(
                &mut scheduler,
                || discard_saved(&mut control, None, &file),
                |state| write_json_atomic(&schedule, state, "test"),
            )
            .unwrap();
            assert!(control.current.is_none());
            assert!(read_json_or_default::<Option<Saved>>(&file, "test")
                .unwrap()
                .is_none());
            assert!(scheduler.tasks[2].story_next_ap.is_none());
            let disk: SchedulerState =
                serde_json::from_slice(&std::fs::read(&schedule).unwrap()).unwrap();
            for state in [&disk, &scheduler] {
                assert!(state.tasks[2].active_workflow_id.is_none());
                assert!(state.tasks[4].active_workflow_id.is_none());
            }
        }
    }

    #[test]
    fn p40_can_borrow_the_slot_without_losing_waiting_story_identity() {
        use super::super::{Control, discard_saved};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chapter-clear-workflow.json");
        let mut story = StorySim::new(vec![], vec![]).saved;
        story.enable_story_push(None, Some((5, 1)));
        story.story_phase_ap = Some(18);
        story.wait_for_ap(Some(5));
        let id = story.workflow.id.clone();
        let mut store = Control {
            current: Some(story),
            ..Default::default()
        };
        let mut filler = StorySim::new(vec![], vec![]).saved;
        assert!(store.begin_new(filler.clone(), &path).is_err());
        filler.config.scheduler_zero_spend = true;
        let filler_id = filler.workflow.id.clone();
        let dispatch = super::super::ChapterDispatch {
            cancel: Default::default(),
            own_id: None,
            peer_id: Some(id.clone()),
            serial: filler.serial.clone(),
            revision: 0,
        };
        store
            .begin_bound(filler, &path, Some(&dispatch), false)
            .unwrap();
        let restored: Saved = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(restored.suspended.as_ref().unwrap().workflow.id, id);
        store.working = false;
        store.current.as_mut().unwrap().workflow.stage = ChapterClearStage::Paused;
        discard_saved(&mut store, Some(&filler_id), &path).unwrap();
        assert_eq!(store.view().unwrap().id, id);
        assert_eq!(store.view().unwrap().next_story_ap(), Some(18));
    }

    fn queued_interlude(id: u32) -> crate::commands::quest_guide::MainInterludePlan {
        use crate::commands::quest_guide::MainInterludeRouteMode;
        let mut plan = StoryChapterSim::sample_plan(MainInterludeRouteMode::SingleMap);
        plan.chapter_id = id;
        plan.chapter_name = format!("物语 {id}");
        plan.quests.truncate(1);
        plan.quests[0].quest_id = id * 100 + 1;
        plan.quests[0].name = "第1节 新的旅程".into();
        plan.quests[0].no_battle = false;
        plan.quests[0].recommend_lv = Some(90);
        plan
    }

    fn interlude_queue(later: &[u32]) -> StoryChapterSim {
        use crate::commands::quest_guide::MainInterludeRouteMode;
        let mut first = queued_interlude(8354);
        first.auto_route_mode = MainInterludeRouteMode::GateList;
        let plans: Vec<_> = later.iter().copied().map(queued_interlude).collect();
        let spots = std::iter::once(&first).chain(&plans).map(|plan| {
            let q = &plan.quests[0];
            (q.quest_id, vec![make_row(&q.name, Some(5), 0, 1, false, false)])
        }).collect();
        let mut sim = StoryChapterSim::new(spots, vec![true; 1 + later.len()], None);
        sim.saved = super::super::new_story_chapter_saved(
            sim.saved.config,
            first,
            Some(835401),
            sim.saved.serial,
            Default::default(),
            &Default::default(),
        ).unwrap();
        sim.saved.queue_story_chapters(plans, &Default::default()).unwrap();
        sim.saved.config.ap_recovery_limits.gold = Some(1);
        sim.saved.config.story_push_allow_apple_recovery = true;
        super::super::prepare_story_apples(&mut sim.saved.config, false).unwrap();
        sim.saved.choose_interlude_spending(true);
        sim
    }

    #[tokio::test]
    async fn interlude_queue_completes_only_at_the_end_with_one_team_and_apple_budget() {
        use super::super::{runtime::finish_launch, story_phase::drive_story_chapter, Control};
        let mut sim = interlude_queue(&[9189]);
        let id = sim.saved.workflow.id.clone();
        let team = sim.saved.config.project_id.clone();
        drive_story_chapter(&mut sim).await.unwrap();
        assert_eq!(sim.located_ids, [835401, 918901]);
        assert_eq!(sim.completed_chapters, [9189]);
        assert_eq!(sim.saved.workflow.id, id);
        assert_eq!(sim.saved.serial.as_deref(), Some("sim-device"));
        assert_eq!(sim.battle_project_ids, [team.clone(), team]);
        assert_eq!(sim.saved.workflow.battle_runs, 2);
        assert_eq!(sim.saved.workflow.interlude_ap_ceiling(), 5);
        assert!(sim.saved.workflow.queued_chapter_ids.is_empty());
        assert_eq!(sim.saved.workflow.story_chapter_count, Some(2));
        assert_eq!(sim.gold_limits, [Some(1), Some(0)]);
        assert_eq!(sim.saved.ap_recovery_usage.gold, 1);
        assert_eq!(sim.apples, 9);
        let mut state = Control { current: Some(sim.saved), ..Default::default() };
        let (event, _, message) = finish_launch(&mut state, false).unwrap();
        assert_eq!(event, "chapter_clear_completed");
        assert!(message.contains("2 章") && message.contains("2 场"));
    }

    #[tokio::test]
    async fn interlude_queue_pauses_or_stops_in_the_first_chapter_without_advancing() {
        use super::super::story_phase::drive_story_chapter;
        for reason in ["unread", "special", "locked", "missing", "stop"] {
            let mut sim = interlude_queue(&[9189]);
            let rows = sim.spot_rows.get_mut(&835401).unwrap();
            match reason {
                "unread" => rows[0].ap = None,
                "special" => sim.saved.pause_on_special_quests = true,
                "locked" => rows[0].locked = true,
                "missing" => rows.clear(),
                "stop" => sim.stop_after_battle = true,
                _ => unreachable!(),
            }
            drive_story_chapter(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused, "{reason}");
            assert_eq!(sim.saved.workflow.chapter_id, 8354);
            assert_eq!(sim.saved.workflow.queued_chapter_ids, [9189]);
            assert_eq!(sim.located_ids, [835401]);
            assert_eq!(sim.taps, u32::from(reason == "stop"));
            assert_eq!(sim.saved.workflow.awaiting_manual_confirmation, reason == "special");
            assert!(sim.completed_chapters.is_empty());
        }
    }

    #[tokio::test]
    async fn interlude_queue_checks_special_quests_and_ap_again_in_the_next_chapter() {
        use super::super::story_phase::drive_story_chapter;
        for special in [true, false] {
            let mut sim = interlude_queue(&[9135, 9189]);
            sim.saved.pause_on_special_quests = special;
            if special {
                let config = sim.saved.config.clone();
                let team = config.project_id.clone();
                sim.override_configs.insert(team.clone(), config);
                sim.saved.quest_team_overrides.insert(835401, team);
            } else {
                sim.spot_rows.get_mut(&913501).unwrap()[0].ap = Some(40);
            }
            drive_story_chapter(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
            assert_eq!(sim.saved.workflow.chapter_id, 9135);
            assert_eq!(sim.saved.workflow.queued_chapter_ids, [9189]);
            assert_eq!(sim.saved.workflow.current_quest_id, Some(913501));
            assert_eq!(sim.saved.pending_special_quest_id, special.then_some(913501));
            assert_eq!(sim.taps, 1);
            assert_eq!(sim.saved.workflow.battle_runs, 1);
            assert!(sim.completed_chapters.is_empty());
        }
    }

    #[tokio::test]
    async fn interlude_queue_restarts_from_saved_chapter_before_navigation_with_remaining_plans() {
        use super::super::{load_at, story_phase::drive_story_chapter, Control};
        let mut sim = interlude_queue(&[9135, 9189]);
        let id = sim.saved.workflow.id.clone();
        sim.interrupt_on_switch = true;
        assert!(drive_story_chapter(&mut sim).await.unwrap_err().contains("落盘"));
        assert_eq!(sim.located_ids, [835401]);
        assert!(sim.completed_chapters.is_empty());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("chapter-clear-workflow.json");
        super::write_json_atomic(&file, &Some(&sim.saved), "物语连推").unwrap();
        let mut state = Control::default();
        load_at(&file, &mut state).unwrap();
        sim.saved = state.current.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Interrupted);
        assert_eq!(sim.saved.workflow.chapter_id, 9135);
        assert_eq!(sim.saved.workflow.current_quest_id, None);
        assert_eq!(sim.saved.workflow.queued_chapter_ids, [9189]);
        assert_eq!(sim.saved.workflow.battle_runs, 1);
        assert!(sim.saved.allows_apples());
        sim.saved.workflow.restart_scanning();
        drive_story_chapter(&mut sim).await.unwrap();
        assert_eq!(sim.located_ids, [835401, 913501, 918901]);
        assert_eq!(sim.completed_chapters, [9189]);
        assert_eq!(sim.saved.workflow.id, id);
        assert_eq!(sim.saved.workflow.battle_runs, 3);
        assert_eq!(sim.gold_limits, [Some(1), Some(0), Some(0)]);
        assert_eq!(sim.saved.ap_recovery_usage.gold, 1);
    }

    #[test]
    fn interlude_queue_preflights_the_whole_selection_in_catalog_order() {
        use super::super::ordered_story_chapters;
        use crate::commands::quest_guide::MainInterludeRouteMode;
        let catalog = [8354, 9189, 9135, 9136];
        let ids = ordered_story_chapters(8354, vec![9135, 8354, 9189, 9135], catalog.into_iter());
        assert_eq!(ids.unwrap(), [9189, 9135]);
        assert!(ordered_story_chapters(8354, vec![9999], catalog.into_iter()).is_err());
        let mut sim = StoryChapterSim::new(Default::default(), vec![], None);
        let mut invalid = queued_interlude(9136);
        invalid.auto_route_mode = MainInterludeRouteMode::ListOnly;
        let err = sim.saved
            .queue_story_chapters(vec![queued_interlude(9189), invalid], &Default::default())
            .unwrap_err();
        assert!(err.contains("不支持全自动"));
        assert!(sim.saved.workflow.queued_chapter_ids.is_empty());
        let mut empty = queued_interlude(9189);
        empty.quests.clear();
        assert!(sim.saved.queue_story_chapters(vec![empty], &Default::default()).is_err());
    }

    #[tokio::test]
    async fn interlude_without_options_keeps_legacy_single_chapter_behavior() {
        let mut sim = StoryChapterSim::new(
            [(94071004, vec![make_row("第3节 追求永恒者", Some(0), 0, 1, false, false)])].into(),
            vec![true],
            Some(94071004),
        );
        let mut old = serde_json::to_value(&sim.saved).unwrap();
        old.as_object_mut().unwrap().remove("pauseOnSpecialQuests");
        old["workflow"].as_object_mut().unwrap().remove("queuedChapterIds");
        sim.saved = serde_json::from_value(old).unwrap();
        assert_eq!(sim.saved.workflow.story_chapter_count, None);
        assert!(sim.saved.workflow.queued_chapter_ids.is_empty());
        assert_eq!(sim.saved.workflow.interlude_ap_ceiling(), 0);
        super::super::story_phase::drive_story_chapter(&mut sim).await.unwrap();
        assert_eq!(sim.completed_chapters, [9135]);
        assert_eq!(sim.battle_calls, 1);
        assert_eq!(sim.apples, 10);
    }

    #[tokio::test]
    async fn story_chapter_routes_across_spots_and_clears_all_quests_with_zero_spending() {
        let mut spots = std::collections::BTreeMap::new();
        spots.insert(
            94071002,
            vec![make_row("第1节 Beyond the walls of the world", Some(0), 0, 1, false, false)],
        );
        spots.insert(
            94071003,
            vec![make_row("第2节 大碰撞", Some(0), 0, 2, false, false)],
        );
        spots.insert(
            94071004,
            vec![make_row("第3节 追求永恒者", Some(0), 0, 1, false, false)],
        );
        // Q1 pure story, Q2 two battles, Q3 one battle.
        let mut sim = StoryChapterSim::new(spots, vec![false, true, true, true], None);
        sim.skip_first_check = true;
        super::super::story_phase::drive_story_chapter(&mut sim)
            .await
            .unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.mode, ChapterClearMode::StoryChapter);
        assert_eq!(sim.saved.workflow.completed_quests, 3);
        assert_eq!(sim.saved.workflow.skipped_quests, 0);
        assert!(sim.saved.skip_team_verification);
        assert_eq!(sim.skipped_checks, [false, true, true]);
        assert_eq!(sim.battle_calls, 3);
        assert_eq!(sim.located_ids, vec![94071002, 94071003, 94071004]);
        assert_eq!((sim.ap, sim.quartz, sim.apples), (140, 50, 10));
    }

    #[tokio::test]
    async fn story_chapter_auto_skips_vanished_quest_only_when_later_quest_is_visible() {
        // Quest 1 vanished from Storm Border, but Quest 2 IS visibly shown -> pixel-proof auto-skip!
        let mut spots = std::collections::BTreeMap::new();
        let q2_row = make_row("第2节 大碰撞", Some(0), 0, 1, false, false);
        spots.insert(94071002, vec![q2_row.clone()]);
        spots.insert(94071003, vec![q2_row]);
        spots.insert(
            94071004,
            vec![make_row("第3节 追求永恒者", Some(0), 0, 1, false, false)],
        );
        let mut sim = StoryChapterSim::new(spots, vec![false, false], None);
        super::super::story_phase::drive_story_chapter(&mut sim)
            .await
            .unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.skipped_quests, 1);
        assert_eq!(sim.saved.workflow.completed_quests, 2);
        assert!(sim.saved.workflow.quests[0].message.contains("自动跳过"));

        // When Quest 1 is missing AND NO later quest is visible, must PAUSE instead of guessing.
        let mut empty_spots = std::collections::BTreeMap::new();
        empty_spots.insert(94071002, vec![]);
        let mut sim_pause = StoryChapterSim::new(empty_spots, vec![], None);
        super::super::story_phase::drive_story_chapter(&mut sim_pause)
            .await
            .unwrap();
        assert_eq!(sim_pause.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim_pause.saved.workflow.message.contains("未找到"));
        assert_eq!(sim_pause.saved.workflow.skipped_quests, 0);
    }

    #[tokio::test]
    async fn a_missing_side_story_is_not_skipped_because_an_unrelated_quest_is_open() {
        let second = make_row("第2节 大碰撞", Some(0), 0, 1, false, false);
        // 第3节 stands for a side story: it opens without 第1节.
        for (dependencies, locked, skipped) in
            [(vec![94071002], false, 1), (vec![94071002], true, 0), (vec![], false, 0)]
        {
            let mut row = second.clone();
            row.locked = locked;
            let spots = [(94071002, vec![row.clone()]), (94071003, vec![row])].into();
            let mut sim = StoryChapterSim::new(spots, vec![false], None);
            sim.saved.workflow.quests.truncate(2);
            sim.saved.workflow.quests[1].clear_dependencies = dependencies.clone();
            super::super::story_phase::drive_story_chapter(&mut sim).await.unwrap();
            assert_eq!(sim.saved.workflow.skipped_quests, skipped, "{dependencies:?} {locked}");
            let stage = sim.saved.workflow.stage;
            let expected = if skipped == 1 { ChapterClearStage::Completed } else { ChapterClearStage::Paused };
            assert_eq!(stage, expected, "{dependencies:?} {locked}");
        }
    }

    #[tokio::test]
    async fn a_quest_without_a_place_or_proof_is_named_at_the_end() {
        use super::super::{runtime::standalone_notification, story_phase::*, Control};
        // The only quest of 8354 has neither. 9189 still gets its turn.
        let mut sim = interlude_queue(&[9189]);
        sim.locate_override = Some(Ok(StoryChapterLocateOutcome::NothingNext));
        drive_story_chapter(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.located_ids, [918901]);
        assert_eq!(sim.saved.workflow.battle_runs, 1);
        let named = |text: &str| text.contains("没能确认打过没有") && text.contains("新的旅程");
        assert!(named(&sim.saved.workflow.message), "{}", sim.saved.workflow.message);
        let state = Control { current: Some(sim.saved), ..Default::default() };
        assert!(named(&standalone_notification(&state, false).unwrap().2));

        // The quest before it was won in this run: the marker has to be there.
        let mut sim = interlude_queue(&[9189]);
        let mut played = sim.saved.workflow.quests[0].clone();
        played.quest_id = 1;
        played.status = super::super::ChapterClearQuestStatus::Completed;
        sim.saved.workflow.quests.insert(0, played);
        sim.locate_override = Some(Ok(StoryChapterLocateOutcome::NothingNext));
        drive_story_chapter(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!(sim.saved.workflow.chapter_id, 8354);
        assert_eq!(sim.taps, 0);

        // A map that could not be read is no answer at all.
        let mut sim = interlude_queue(&[9189]);
        sim.locate_override = Some(Err("没能核实当前是不是这一章的地图".into()));
        assert!(drive_story_chapter(&mut sim).await.is_err());
        assert!(!sim.saved.workflow.quests[0].status.done());
    }

    #[tokio::test]
    async fn a_chapter_the_game_marks_finished_is_passed_over_as_a_whole() {
        use super::super::story_phase::{drive_story_chapter, StoryChapterLocateOutcome};
        let mut sim = interlude_queue(&[9189]);
        sim.locate_override = Some(Ok(StoryChapterLocateOutcome::ChapterCleared("整章已清完".into())));
        drive_story_chapter(&mut sim).await.unwrap();
        assert_eq!(sim.located_ids, [918901]);
        assert_eq!(sim.saved.workflow.battle_runs, 1);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert!(!sim.saved.workflow.message.contains("没能确认"));

        let mut sim = StoryChapterSim::new(Default::default(), vec![], None);
        sim.locate_override = Some(Ok(StoryChapterLocateOutcome::ChapterCleared("整章已清完".into())));
        drive_story_chapter(&mut sim).await.unwrap();
        let workflow = &sim.saved.workflow;
        assert_eq!((workflow.stage, workflow.skipped_quests), (ChapterClearStage::Completed, 3));
        assert!(workflow.quests.iter().all(|q| q.message == "整章已清完"));
        assert_eq!(sim.taps, 0);
    }

    #[tokio::test]
    async fn a_prologue_without_a_marker_waits_for_the_quest_that_needs_it() {
        use super::super::story_phase::{drive_story_chapter, StoryChapterLocateOutcome};
        for open in [true, false] {
            let mut second = make_row("第2节 大碰撞", Some(0), 0, 1, false, false);
            second.locked = !open;
            let mut sim =
                StoryChapterSim::new([(94071003, vec![second])].into(), vec![false], None);
            sim.saved.workflow.quests.truncate(2);
            sim.locate_override = Some(Ok(StoryChapterLocateOutcome::NothingNext));
            drive_story_chapter(&mut sim).await.unwrap();
            let workflow = &sim.saved.workflow;
            if open {
                assert_eq!(workflow.stage, ChapterClearStage::Completed);
                assert!(workflow.quests[0].message.contains("后面的关已经开放"));
                assert!(!workflow.message.contains("没能确认"));
            } else {
                assert_eq!(workflow.stage, ChapterClearStage::Paused);
                assert!(!workflow.quests[0].status.done());
            }
        }
    }

    #[tokio::test]
    async fn story_chapter_supports_mid_chapter_start_and_reopens_spot_when_multi_phase_panel_closes() {
        let mut spots = std::collections::BTreeMap::new();
        spots.insert(
            94071003,
            vec![make_row("第2节 大碰撞", Some(0), 0, 2, false, false)],
        );
        spots.insert(
            94071004,
            vec![make_row("第3节 追求永恒者", Some(0), 0, 1, false, false)],
        );
        // Start from quest 2 (94071003) and simulate spot panel closing to empty map after phase 1 of 2!
        let mut sim = StoryChapterSim::new(spots, vec![true, true, false], Some(94071003));
        sim.empty_after_first_phase = true;
        super::super::story_phase::drive_story_chapter(&mut sim)
            .await
            .unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.skipped_quests, 1);
        assert_eq!(sim.saved.workflow.completed_quests, 2);
        // 94071003 located twice (initial + re-open after empty map return), then 94071004 once.
        assert_eq!(sim.located_ids, vec![94071003, 94071003, 94071004]);
        assert_eq!(sim.battle_calls, 2);
    }

    #[test]
    fn story_chapter_rejects_list_only_chapters() {
        let project =
            crate::commands::projects::new_project("测试队".into(), false, Default::default());
        let config = RunConfig::from_project(&project);
        let plan = StoryChapterSim::sample_plan(
            crate::commands::quest_guide::MainInterludeRouteMode::ListOnly,
        );
        let err = super::super::workflow::new_story_chapter_saved(
            config,
            plan,
            None,
            None,
            std::collections::BTreeMap::new(),
            &std::collections::BTreeMap::new(),
        )
        .err()
        .unwrap();
        assert!(err.contains("不支持全自动跨地点寻路"));
    }

    #[tokio::test]
    async fn story_push_uses_the_override_script_then_restores_the_default_battle_mode() {
        let boss = crate::commands::projects::new_project("专队".into(), false, Default::default());
        for universal in [true, false] {
            let mut sim = StoryChapterSim::new_with_overrides(
                [
                    (
                        94071003,
                        vec![make_row("第2节 大碰撞", Some(0), 1, 2, false, false)],
                    ),
                    (
                        94071004,
                        vec![make_row("第3节 追求永恒者", Some(0), 0, 1, false, false)],
                    ),
                ]
                .into(),
                vec![true, true],
                Some(94071003),
                [(94071003, boss.id.clone())].into(),
                &[(boss.id.clone(), boss.name.clone())].into(),
            );
            sim.override_configs
                .insert(boss.id.clone(), RunConfig::from_project(&boss));
            let default_id = sim.saved.config.project_id.clone();
            sim.saved.config.story_universal_auto = universal;
            sim.saved.enable_story_push(Some(false), None);
            super::super::story_phase::drive_story_chapter(&mut sim)
                .await
                .unwrap();
            assert_eq!(sim.battle_project_ids, [boss.id.clone(), default_id]);
            let (boss_auto, boss_message) = &sim.battle_modes[0];
            assert!(!boss_auto);
            assert!(boss_message.starts_with("特殊关卡「第2节 大碰撞」使用自选队伍「专队」"));
            assert!(boss_message.contains("专队") && boss_message.contains("流程"));
            assert!(!boss_message.contains("忽略队伍指令"));
            let (default_auto, message) = &sim.battle_modes[1];
            assert_eq!(*default_auto, universal);
            assert_eq!(
                message.contains("主线通用自动打法（忽略队伍指令）"),
                universal
            );
            assert_eq!(message.contains("按已配置队伍流程出击"), !universal);
            assert_eq!(message.contains("自动兜底"), !universal);
        }
    }

    #[tokio::test]
    async fn ordinary_story_quest_resumed_with_an_override_is_not_labeled_special() {
        let team =
            crate::commands::projects::new_project("替补队".into(), false, Default::default());
        let mut sim = StoryChapterSim::new(
            [(
                94071004,
                vec![make_row("第3节 追求永恒者", Some(0), 0, 1, false, false)],
            )]
            .into(),
            vec![true],
            Some(94071004),
        );
        sim.saved.config.story_universal_auto = true;
        sim.saved.enable_story_push(Some(true), None);
        // A manual resume can bind a team to the current ordinary section, too.
        let quest = &mut sim.saved.workflow.quests[2];
        quest.special_quest = false;
        quest.assigned_team_name = Some(team.name.clone());
        sim.saved
            .quest_team_overrides
            .insert(quest.quest_id, team.id.clone());
        sim.override_configs
            .insert(team.id.clone(), RunConfig::from_project(&team));
        super::super::story_phase::drive_story_chapter(&mut sim)
            .await
            .unwrap();
        assert_eq!(sim.battle_project_ids, [team.id]);
        let (auto, message) = &sim.battle_modes[0];
        assert!(!auto);
        assert!(message.starts_with("「第3节 追求永恒者」使用自选队伍「替补队」"));
        assert!(message.contains("按已配置队伍流程出击"));
    }

    #[tokio::test]
    async fn quick_story_push_reports_the_effective_mode_with_formation_restrictions() {
        for universal in [true, false] {
            let mut sim = StorySim::new(
                vec![make_row("第1节 序幕", Some(0), 0, 1, false, true)],
                vec![true],
            );
            sim.saved.workflow.chapter_id = 0;
            sim.chapter_header = "终局特异点".into();
            sim.saved.config.story_universal_auto = universal;
            sim.saved.enable_story_push(Some(false), None);
            drive_story_list(&mut sim).await.unwrap();
            assert_eq!(
                sim.last_battle_config.unwrap().story_universal_auto,
                universal
            );
            assert!(sim.last_battle_message.contains("编成限制"));
            assert_eq!(
                sim.last_battle_message
                    .contains("主线通用自动打法（忽略队伍指令）"),
                universal
            );
            assert_eq!(
                sim.last_battle_message.contains("按已配置队伍流程出击"),
                !universal
            );
        }
    }

    #[tokio::test]
    async fn story_chapter_applies_special_quest_team_override_and_pause_option() {
        // Quest 94071004 (`第3节 追求永恒者`, Lv.90, no_continue=true) is a special quest.
        let mut spots = std::collections::BTreeMap::new();
        spots.insert(
            94071004,
            vec![make_row("第3节 追求永恒者", Some(0), 0, 1, false, false)],
        );

        // Case 1: user picks `__pause__` -> pauses right BEFORE entering special quest (0 taps/battles),
        // then once confirmed on resume, enters cleanly.
        let mut pause_overrides = std::collections::BTreeMap::new();
        pause_overrides.insert(94071004, super::super::SPECIAL_QUEST_PAUSE_TOKEN.into());
        let mut sim_pause = StoryChapterSim::new_with_overrides(
            spots.clone(),
            vec![true],
            Some(94071004),
            pause_overrides,
            &std::collections::BTreeMap::new(),
        );
        assert!(sim_pause.saved.workflow.quests[2].special_quest);
        assert_eq!(
            sim_pause.saved.workflow.quests[2].assigned_team_name.as_deref(),
            Some("到本关暂停选队")
        );
        super::super::story_phase::drive_story_chapter(&mut sim_pause)
            .await
            .unwrap();
        assert_eq!(sim_pause.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim_pause.saved.workflow.message.contains("特殊关卡"));
        assert_eq!(sim_pause.taps, 0);
        assert_eq!(sim_pause.battle_calls, 0);

        // Simulate user confirming & switching to a dedicated Boss team on resume:
        let boss_project = crate::commands::projects::new_project(
            "单体克制Boss队".into(),
            false,
            Default::default(),
        );
        let boss_id = boss_project.id.clone();
        let boss_cfg = RunConfig::from_project(&boss_project);
        sim_pause.override_configs.insert(boss_id.clone(), boss_cfg);
        sim_pause.saved.confirmed_special_quests.push(94071004);
        sim_pause.saved.quest_team_overrides.insert(94071004, boss_id.clone());
        sim_pause.saved.workflow.stage = ChapterClearStage::Scanning;
        sim_pause.saved.workflow.quests[2].status = super::super::ChapterClearQuestStatus::Pending;
        super::super::story_phase::drive_story_chapter(&mut sim_pause)
            .await
            .unwrap();
        assert_eq!(sim_pause.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim_pause.battle_calls, 1);
        assert_eq!(sim_pause.battle_project_ids, vec![boss_id]);
    }

    #[tokio::test]
    async fn story_list_pauses_before_special_boss_quest_when_enabled() {
        let mut sim = StorySim::new(
            vec![make_row("R-36M2-Voevoda 攻略战", Some(0), 0, 1, false, false)],
            vec![true],
        );
        sim.saved.pause_on_special_quests = true;
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("特殊关卡"));
        assert!(sim.saved.workflow.quests[0].special_quest);
        assert_eq!(sim.taps, 0);
        assert_eq!(sim.battle_calls, 0);
    }

    #[tokio::test]
    async fn story_list_relocates_away_from_grand_duel_list_to_main_interlude() {
        let mut sim = StorySim::new(
            vec![make_row("冠位认定战[魔术师]", Some(5), 0, 1, false, false)],
            vec![false],
        );
        sim.relocated_batches
            .push(vec![make_row("第6节 来自杀戮的荒野", Some(0), 0, 1, false, false)]);
        drive_story_list(&mut sim).await.unwrap();
        // First auto-locate leaves the Grand Duel list; second checks for a next chapter after clearing 第6节.
        assert_eq!(sim.auto_locate_calls, 2);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.completed_quests, 1);
        assert_eq!(sim.taps, 1);
    }

    #[tokio::test]
    async fn story_list_pauses_cleanly_when_grand_duel_relocation_finds_nothing() {
        let mut sim = StorySim::new(
            vec![make_row("冠位认定战[魔术师]", Some(5), 0, 1, false, false)],
            vec![false],
        );
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.auto_locate_calls, 1);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("戴冠战/日常"));
        assert_eq!(sim.taps, 0);
        assert_eq!(sim.battle_calls, 0);
    }

    #[test]
    fn support_only_story_config_clears_support_and_party_constraints() {
        let mut project =
            crate::commands::projects::new_project("所长通刷队".into(), false, Default::default());
        project.support_class_filter = Some("caster".into());
        project.mystic_code_id = Some(200);
        project.prefer_higher_critical_chance = true;
        let mut base = RunConfig::from_project(&project);
        base.support_craft_essence_ids = vec![910];
        base.support_servant_id = Some(100100);
        base.use_teapot = true;
        base.use_storm_pod = true;

        let normal = super::super::workflow::single_story_battle_config(&base, false);
        assert!(normal.story_clear);
        assert!(!normal.story_support_only);
        assert_eq!(normal.support_craft_essence_ids, vec![910]);
        assert_eq!(normal.support_class_filter.as_deref(), Some("caster"));
        assert!(!normal.use_teapot);
        assert!(!normal.use_storm_pod);

        base.story_universal_auto = true;
        let universal = super::super::workflow::single_story_battle_config(&base, false);
        assert!(universal.story_auto_battle() && !universal.story_support_only);
        assert!(!universal.skip_team_verification);
        assert_eq!(universal.support_servant_id, base.support_servant_id);
        assert_eq!(universal.support_class_filter, base.support_class_filter);
        assert_eq!(
            universal.support_craft_essence_ids,
            base.support_craft_essence_ids
        );
        assert_eq!(universal.mystic_code_id, base.mystic_code_id);
        assert!(universal.ap_recovery_items.is_empty());
        let npc_only = super::super::workflow::single_story_battle_config(&base, true);
        assert!(!npc_only.story_universal_auto);
        assert!(npc_only.story_clear);
        assert!(npc_only.story_support_only);
        assert!(npc_only.support_craft_essence_ids.is_empty());
        assert!(npc_only.support_servant_id.is_none());
        assert!(npc_only.support_class_filter.is_none());
        assert!(npc_only.mystic_code_id.is_none());
        assert!(npc_only.servant_selections.is_empty());
        assert!(!npc_only.prefer_higher_critical_chance);
        assert!(!npc_only.use_teapot);
        assert!(!npc_only.use_storm_pod);
    }

    #[test]
    fn story_start_confirm_pauses_before_a_fourth_tap_and_resets_on_exit() {
        let mut route = StoryPhaseRoute::default();
        let mut obs = StoryPhaseObservation {
            screen: Screen::InterludeList,
            defeat_prompt: false,
            start_confirm: Some(Point::new(0.65, 0.78)),
            story_skip: None,
            story_skip_yes: None,
            completion_tap: None,
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: false,
        };
        for _ in 0..3 {
            assert!(matches!(route.next(&obs), StoryPhaseAction::Tap { .. }));
        }
        obs.start_confirm = None;
        assert!(matches!(route.next(&obs), StoryPhaseAction::Wait(_)));
        obs.start_confirm = Some(Point::new(0.66, 0.78));
        for _ in 0..3 {
            assert!(matches!(route.next(&obs), StoryPhaseAction::Tap { .. }));
        }
        assert!(matches!(route.next(&obs), StoryPhaseAction::Pause(reason)
            if reason.contains("确认弹窗") && reason.contains("3 次")));
        obs.screen = Screen::APRecovery;
        assert_eq!(route.next(&obs), StoryPhaseAction::ApRecovery);
    }

    #[test]
    fn story_phase_route_hands_off_direct_battle_and_guards_reentry() {
        let mut route = StoryPhaseRoute::default();
        let battle_obs = StoryPhaseObservation {
            screen: Screen::Battle,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: None,
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: false,
        };
        assert_eq!(
            route.next(&battle_obs),
            StoryPhaseAction::HandOffBattle {
                direct_battle: true
            }
        );
        route.mark_battle_completed();
        assert!(matches!(route.next(&battle_obs), StoryPhaseAction::Pause(_)));
    }

    #[test]
    fn story_phase_route_picks_dialogue_choice_when_skip_stays_disabled() {
        let mut route = StoryPhaseRoute::default();
        let choice_obs = StoryPhaseObservation {
            screen: Screen::InterludeStory,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: Some(Point::new(0.94, 0.05)),
            story_skip_yes: None,
            completion_tap: None,
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: false,
        };
        for _ in 0..3 {
            assert_eq!(
                route.next(&choice_obs),
                StoryPhaseAction::Tap {
                    point: Point::new(0.94, 0.05),
                    message: "跳过剧情",
                }
            );
        }
        assert_eq!(
            route.next(&choice_obs),
            StoryPhaseAction::Tap {
                point: Point::new(0.50, 0.30),
                message: "检测到剧情分支选项，自动选择后继续跳过",
            }
        );
        // After tapping the choice, resumes trying skip again.
        assert_eq!(
            route.next(&choice_obs),
            StoryPhaseAction::Tap {
                point: Point::new(0.94, 0.05),
                message: "跳过剧情",
            }
        );
    }

    #[test]
    fn find_matching_story_row_tolerates_trailing_bracket_ocr_jitter() {
        let before = make_row(
            "第11节 「 Old Dubai( II )/ Spicy Dish and...",
            Some(0),
            1,
            3,
            false,
            false,
        );
        let live = vec![make_row(
            "第11节 「 Old Dubai( II )/ Spicy Dish and... I",
            Some(0),
            2,
            3,
            false,
            false,
        )];
        assert!(super::super::story_phase::find_matching_story_row(&live, &before).is_some());
        let unrelated = vec![make_row(
            "第12节 「 Old Dubai( III )/ Other",
            Some(0),
            0,
            2,
            false,
            false,
        )];
        assert!(super::super::story_phase::find_matching_story_row(&unrelated, &before).is_none());
    }

    #[tokio::test]
    async fn story_list_never_hijacks_in_progress_battle_even_after_team_confirm_stop() {
        // Codex Blocking #3 exact scenario:
        // 1) Workflow previously stopped/paused during SupportSelect/TeamConfirm handoff
        //    leaving an outstanding attempt_id on disk.
        // 2) User manually enters a completely unrelated Free Quest battle on the same device.
        // 3) User clicks Resume -> MUST NEVER hijack or credit battle_runs; must pause with 0 taps.
        let mut sim = StorySim::new(
            vec![
                make_row("第6节 战斗中断恢复", Some(0), 0, 1, false, false),
                make_row("第7节 后续剧情", Some(0), 0, 1, false, false),
            ],
            vec![false],
        );
        sim.saved.attempt_id = Some("pre-battle-handoff-attempt".into());
        sim.startup = StoryStartupCheck::InProgressBattle;
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!(sim.saved.attempt_id, None);
        assert_eq!(sim.battle_calls, 0);
        assert_eq!(sim.saved.workflow.battle_runs, 0);
        assert_eq!(sim.taps, 0);
        assert_eq!((sim.ap, sim.quartz, sim.apples), (140, 50, 10));
    }

    #[test]
    fn story_guard_handles_strategy_tip_consistently_on_first_entry_and_resume() {
        // Codex Blocking #9 exact scenario: safe `攻略提示` modal whose body contains
        // `"视为败北"` MUST NOT be misclassified as defeat on EITHER first-entry OR resume.
        let mk = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
            text: text.into(),
            ocr_confidence: 0.96,
            region: crate::screen::NormRect { x, y, w: 0.16, h: 0.05 },
        };
        let tip_body = vec![
            mk("攻略提示", 0.44, 0.14),
            mk("如果不在8回合内击败所有敌人就视为败北", 0.28, 0.45),
        ];
        let close_btn = vec![mk("关闭", 0.45, 0.80)];

        // First-entry modal classifier:
        assert!(matches!(
            crate::runner::classify_cn_story_modal(&tip_body, &tip_body, &close_btn),
            crate::runner::CnStoryModalVerdict::SafeStrategyTipClose(_)
        ));
        // Resume startup classifier:
        assert_eq!(
            super::super::runtime::evaluate_story_startup_screen(
                Screen::Unknown,
                &tip_body,
                &close_btn,
                false,
            )
            .unwrap(),
            StoryStartupCheck::SafeStrategyTip
        );

        // Real defeat/continue dialog MUST error on resume too:
        let defeat_body = vec![
            mk("续关", 0.46, 0.16),
            mk("是否继续战斗？", 0.35, 0.35),
            mk("撤退", 0.25, 0.50),
        ];
        assert!(super::super::runtime::evaluate_story_startup_screen(
            Screen::Unknown,
            &defeat_body,
            &close_btn,
            false,
        )
        .is_err());

        // An observed AP dialog has its own outcome, distinct from recognition failure.
        let silver_apple_body = vec![
            mk("白银果实214个持有", 0.30, 0.25),
            mk("消耗1个，回复行动力50%", 0.30, 0.40),
        ];
        assert_eq!(
            super::super::runtime::evaluate_story_startup_screen(
                Screen::Battle,
                &silver_apple_body,
                &[],
                false,
            ),
            Ok(StoryStartupCheck::ApRecovery)
        );
    }

    #[tokio::test]
    async fn story_list_new_workflow_never_hijacks_unrelated_battle() {
        // Fresh workflow has attempt_id == None: even if the device is currently inside
        // some unrelated battle (e.g. Grand Duel or AP quest), StoryList MUST NOT hijack it.
        let mut sim = StorySim::new(vec![], vec![]);
        sim.startup = StoryStartupCheck::InProgressBattle;
        assert_eq!(sim.saved.attempt_id, None);
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.battle_calls, 0);
        assert_eq!(sim.taps, 0);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    }

    #[tokio::test]
    async fn story_list_pauses_zero_taps_on_ap_recovery_error() {
        let mut sim_scan = StorySim::new(
            vec![make_row("第1节", Some(0), 0, 1, false, false)],
            vec![false],
        );
        sim_scan.inject_scan_error =
            Some("出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石".into());
        let err = drive_story_list(&mut sim_scan).await.unwrap_err();
        assert!(err.contains("AP 恢复"));
        assert_eq!(sim_scan.taps, 0);
        assert_eq!(sim_scan.battle_calls, 0);

        let mut sim_locate = StorySim::new(vec![], vec![]);
        sim_locate.inject_locate_error =
            Some("出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石".into());
        let err = drive_story_list(&mut sim_locate).await.unwrap_err();
        assert!(err.contains("AP 恢复"));
        assert_eq!(sim_locate.taps, 0);
        assert_eq!(sim_locate.battle_calls, 0);
    }

    #[tokio::test]
    async fn story_titles_fuzzy_same_rejects_distinct_greek_or_cjk_suffixes_and_ambiguous_never_completes() {
        // Real CN Imaginary Scramble quests 94075137 vs 94075163 MUST NEVER fuzzy-merge.
        let q1 = make_row("【强敌】攻击敌舰(虚数属性：ε)", Some(0), 0, 1, false, false);
        let q2 = make_row(
            "【强敌】攻击敌舰(虚数属性：ε、γ、β)",
            Some(0),
            0,
            1,
            false,
            false,
        );
        assert_eq!(match_story_row(&[q2.clone()], &q1), StoryRowMatch::Absent);
        assert_eq!(match_story_row(&[q1.clone()], &q2), StoryRowMatch::Absent);

        // Ambiguous multiple fuzzy candidates MUST return Ambiguous, NEVER Absent/Completed!
        let base = make_row("第11节 「 Old Dubai( II )/ Spicy Dish and...", Some(0), 1, 3, false, false);
        let mut cand_a = make_row("第11节 「 Old Dubai( II )/ Spicy Dish and... I", Some(0), 2, 3, false, false);
        let mut cand_b = make_row("第11节 「 Old Dubai( II )/ Spicy Dish and... 1", Some(0), 2, 3, false, false);
        cand_a.row_top = 180;
        cand_b.row_top = 340;
        assert_eq!(
            match_story_row(&[cand_a.clone(), cand_b.clone()], &base),
            StoryRowMatch::Ambiguous
        );
        let ambig_view = StoryQuestListView {
            rows: vec![cand_a.clone(), cand_b.clone()],
            at_top: true,
            at_bottom: true,
            chapter_header: String::new(),
            point_gate_text: String::new(),
            map_action: None,
        };
        assert!(verify_story_progress_advanced(
            &base,
            &ambig_view,
            super::super::StoryApPolicy::ZeroOnly,
            None
        )
        .is_err());

        // End-to-end persistence check: ambiguous post-phase list MUST PAUSE and NEVER mark Completed.
        let mut sim = StorySim::new(vec![base], vec![false]);
        sim.after_phase_override = Some(vec![cand_a, cand_b]);
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("匹配歧义"));
        assert_eq!(sim.saved.workflow.completed_quests, 0);
        assert_ne!(sim.saved.workflow.quests[0].observed_remaining, Some(0));
    }

    #[tokio::test]
    async fn story_list_pauses_on_unknown_ap_after_final_phase() {
        let title = "末节剧情";
        let before = make_row(title, Some(0), 0, 1, false, false);
        let mut sim = StorySim::new(vec![before], vec![false]);
        sim.after_phase_override = Some(vec![make_row(title, None, 0, 1, false, false)]);
        drive_story_list(&mut sim).await.unwrap();
        assert_eq!(sim.taps, 1);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("当前 AP"));
        assert_eq!(sim.saved.workflow.completed_quests, 0);
        let quest = &sim.saved.workflow.quests[0];
        assert_ne!(quest.status, super::super::ChapterClearQuestStatus::Completed);
        assert_ne!(quest.observed_remaining, Some(0));
    }

    #[tokio::test]
    async fn story_chapter_pauses_on_unknown_ap_after_final_phase() {
        let title = "第3节 追求永恒者";
        let before = make_row(title, Some(0), 0, 1, false, false);
        let mut sim =
            StoryChapterSim::new([(94071004, vec![before])].into(), vec![true], Some(94071004));
        sim.after_phase_override = Some(vec![make_row(title, None, 0, 1, false, false)]);
        super::super::story_phase::drive_story_chapter(&mut sim)
            .await
            .unwrap();
        assert_eq!(sim.taps, 1);
        assert_eq!(sim.battle_calls, 1);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("当前 AP"));
        let quest = sim.saved.workflow.quests.last().unwrap();
        assert_eq!(quest.quest_id, 94071004);
        assert_ne!(quest.status, super::super::ChapterClearQuestStatus::Completed);
        assert_ne!(quest.observed_remaining, Some(0));
    }

    /// One arrow missed on a long card once hid the whole card.
    #[tokio::test]
    async fn a_card_that_vanishes_before_its_last_phase_is_not_finished() {
        let title = "第3节 追求永恒者";
        let running = || make_row(title, Some(0), 3, 9, false, false);
        let neighbour = || make_row("第4节 另一关", Some(0), 0, 1, false, true);
        for after in [vec![], vec![neighbour()]] {
            // Read again after going back in: play on to the real end.
            let mut seen = StoryChapterSim::new(
                [(94071004, vec![running()])].into(), vec![true; 6], Some(94071004),
            );
            seen.after_phase_override = Some(after.clone());
            super::super::story_phase::drive_story_chapter(&mut seen).await.unwrap();
            assert_eq!((seen.taps, seen.saved.workflow.stage), (6, ChapterClearStage::Completed));
            // Never read again: stop and say so.
            let mut list = StorySim::new(vec![running()], vec![false]);
            list.after_phase_override = Some(after.clone());
            drive_story_list(&mut list).await.unwrap();
            let mut chapter = StoryChapterSim::new(
                [(94071004, vec![running()])].into(), vec![true], Some(94071004),
            );
            chapter.after_phase_override = Some(after);
            chapter.lose_card_after_phase = true;
            super::super::story_phase::drive_story_chapter(&mut chapter).await.unwrap();
            for saved in [&list.saved, &chapter.saved] {
                assert_eq!(saved.workflow.stage, ChapterClearStage::Paused);
                let quest = saved.workflow.quests.iter().find(|q| q.title == title).unwrap();
                assert_ne!(quest.status, super::super::ChapterClearQuestStatus::Completed);
                assert_ne!(quest.observed_remaining, Some(0));
            }
        }
    }

    /// A covered ninth arrow leaves eight, and the quest would end one phase early.
    #[tokio::test]
    async fn a_quest_read_one_phase_short_is_never_entered_or_finished() {
        let title = "第3节 追求永恒者";
        for (catalog, taps, stage) in [
            (Some(9), 0, ChapterClearStage::Paused),
            (Some(8), 1, ChapterClearStage::Completed),
            (None, 1, ChapterClearStage::Completed),
        ] {
            let row = make_row(title, Some(0), 7, 8, false, false);
            let mut sim = StoryChapterSim::new([(94071004, vec![row])].into(), vec![true], Some(94071004));
            let quest = sim.saved.workflow.quests.iter_mut().find(|q| q.quest_id == 94071004).unwrap();
            quest.catalog_phases = catalog;
            super::super::story_phase::drive_story_chapter(&mut sim).await.unwrap();
            assert_eq!((sim.taps, sim.saved.workflow.stage), (taps, stage), "{catalog:?}");
            if catalog == Some(9) {
                assert!(sim.saved.workflow.message.contains("共 9 段"));
                let quest = sim.saved.workflow.quests.iter().find(|q| q.quest_id == 94071004).unwrap();
                assert_ne!(quest.status, super::super::ChapterClearQuestStatus::Completed);
            }
        }
    }

    #[tokio::test]
    async fn story_list_distinguishes_adjacent_ordinary_same_title_quests_and_pauses_on_5ap() {
        let q1 = make_row("同名普通剧情", Some(0), 0, 1, false, false);
        let q2_5ap = make_row("同名普通剧情", Some(5), 0, 1, false, false);
        let mut sim = StorySim::new(vec![q1], vec![false]);
        sim.after_phase_override = Some(vec![q2_5ap]);
        drive_story_list(&mut sim).await.unwrap();
        // q1 completed with 1 tap, then q2 (5 AP) immediately paused with ZERO additional taps.
        assert_eq!(sim.taps, 1);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.message.contains("5 AP"));
        assert_eq!(sim.saved.workflow.completed_quests, 1);
        assert_eq!(sim.saved.workflow.quests.len(), 1);
        assert_eq!(sim.saved.workflow.quests[0].status, super::super::ChapterClearQuestStatus::Completed);
        assert_eq!(sim.ap, 140);
    }

    #[test]
    fn story_phase_route_advances_welfare_servant_summon_sequence() {
        let mut route = StoryPhaseRoute::default();
        let card_reveal = StoryPhaseObservation {
            screen: Screen::Unknown,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: Some((Point::new(0.50, 0.50), "点击推进从者/奖励展示画面")),
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: false,
        };
        assert_eq!(
            route.next(&card_reveal),
            StoryPhaseAction::Tap {
                point: Point::new(0.50, 0.50),
                message: "点击推进从者/奖励展示画面",
            }
        );

        // An empty Unknown frame MUST ONLY wait — NEVER blind-tap (0.50, 0.50).
        let blank_unknown = StoryPhaseObservation {
            screen: Screen::Unknown,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: None,
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: false,
        };
        assert!(matches!(
            route.next(&blank_unknown),
            StoryPhaseAction::Wait(_)
        ));

        // Summon dialogue advances ONLY when grounded by current-frame detection.
        let dialogue = StoryPhaseObservation {
            screen: Screen::Unknown,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: Some((Point::new(0.50, 0.50), "点击推进从者召唤语音")),
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: false,
        };
        assert_eq!(
            route.next(&dialogue),
            StoryPhaseAction::Tap {
                point: Point::new(0.50, 0.50),
                message: "点击推进从者召唤语音",
            }
        );

        let detail_close = StoryPhaseObservation {
            screen: Screen::Unknown,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: Some((Point::new(0.032, 0.055), "关闭新加入从者详情页")),
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: false,
        };
        assert_eq!(
            route.next(&detail_close),
            StoryPhaseAction::Tap {
                point: Point::new(0.032, 0.055),
                message: "关闭新加入从者详情页",
            }
        );

        let settled = StoryPhaseObservation {
            screen: Screen::Unknown,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: None,
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: true,
        };
        assert_eq!(route.next(&settled), StoryPhaseAction::Settled);
    }

    mod prop_tests {
        use super::*;
        use crate::commands::automation::cn_chapter_clear::story_phase::story_titles_fuzzy_same;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(48))]

            /// P1/P2/P4 (a15094e3, 21772d4e, 7b423532, e387f3e4, b610b747):
            /// Across arbitrary mixtures of 0-AP story quests, paid (5..40 AP) quests,
            /// Free Quests, and Grand Duel/Daily rows, `drive_story_list`:
            /// 1) NEVER taps any non-0 AP or Free Quest row (`StorySim` asserts on every tap);
            /// 2) NEVER spends quartz or apples;
            /// 3) Always relocates via `auto_locate_story_list` when only Grand/Daily activity rows exist;
            /// 4) Always pauses safely on defeat/AP recovery without hanging.
            #[test]
            fn prop_p2_story_port_state_machine_never_enters_paid_quest_and_relocates_activities(
                paid_ap in 1u32..=40u32,
                has_free_quest in any::<bool>(),
                has_paid_story in any::<bool>(),
                only_grand_duel in any::<bool>(),
                inject_defeat in any::<bool>(),
                inject_ap in any::<bool>(),
            ) {
                let mut rows = Vec::new();
                if only_grand_duel {
                    rows.push(make_row("冠位认定战[魔术师]", Some(5), 0, 1, false, false));
                    rows.push(make_row("冠位钻研战〔魔术师〕 Ⅶ", Some(40), 0, 1, false, false));
                } else {
                    if has_free_quest {
                        rows.push(make_row("自由关卡·测试", Some(0), 0, 3, true, false));
                    }
                    if has_paid_story {
                        rows.push(make_row("第2节 收费关", Some(paid_ap), 0, 1, false, false));
                    } else {
                        rows.push(make_row("第1节 免费剧情", Some(0), 0, 1, false, false));
                    }
                }
                let mut sim = StorySim::new(rows, vec![false]);
                sim.inject_defeat = inject_defeat;
                sim.inject_ap_recovery = inject_ap;

                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                let _ = rt.block_on(drive_story_list(&mut sim));

                prop_assert_eq!(sim.quartz, 50, "must never spend quartz");
                prop_assert_eq!(sim.apples, 10, "must never spend apples");
                if only_grand_duel {
                    prop_assert!(
                        sim.auto_locate_calls >= 1,
                        "non-story Grand Duel list must trigger auto_locate_story_list"
                    );
                    prop_assert_eq!(sim.taps, 0);
                } else if has_paid_story {
                    prop_assert_eq!(sim.taps, 0, "paid story quest ({} AP) must never be tapped", paid_ap);
                    prop_assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
                } else if inject_defeat || inject_ap {
                    prop_assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
                }
            }

            /// P5 (d3725c8f, b610b747):
            /// `story_titles_fuzzy_same` tolerates 1-2 trailing ASCII OCR jitter chars on
            /// long story titles (>= 5 chars), is symmetric, and NEVER merges distinct
            /// CJK/Greek suffixes or short section titles.
            #[test]
            fn prop_p5_story_title_matching_tolerates_trailing_ocr_jitter(
                base in prop_oneof![
                    Just("白色墙壁与冷漠的黑色比基尼"),
                    Just("异闻眷属群攻略战"),
                    Just("终幕赏玩降临"),
                    Just("黄金树海纪行纳维米克特兰"),
                ],
                jitter in "[0-9a-zA-Z]{0,2}",
                distinct_suffix in prop_oneof![Just("ε"), Just("β"), Just("甲"), Just("乙")],
            ) {
                let noisy = format!("{base}{jitter}");
                prop_assert!(
                    story_titles_fuzzy_same(base, &noisy) && story_titles_fuzzy_same(&noisy, base),
                    "expected symmetric fuzzy match between '{}' and '{}'",
                    base,
                    noisy
                );
                let distinct = format!("{base}{distinct_suffix}");
                prop_assert!(
                    !story_titles_fuzzy_same(base, &distinct),
                    "distinct CJK/Greek suffix '{}' must never fuzzy-match '{}'",
                    distinct,
                    base
                );
                prop_assert!(
                    !story_titles_fuzzy_same("第1节", "第2节"),
                    "distinct short section titles must never fuzzy-match"
                );
            }

            /// P4 (7b423532):
            /// 1) `evaluate_story_startup_screen` classifies live Battle/Attack screens
            ///    as `InProgressBattle` only when zero danger prompts appear, and rejects
            ///    any AP recovery/revive prompt immediately;
            /// 2) `drive_story_list` NEVER hijacks an in-progress battle (with or without
            ///    a prior `attempt_id`) — pausing safely with 0 taps and 0 spend;
            /// 3) Multi-phase story quests with mixed battle/cutscene phases hand off
            ///    exact battle counts and complete cleanly with zero spending.
            #[test]
            fn prop_p4_story_in_progress_startup_and_multi_battle_invariants(
                has_attempt_id in any::<bool>(),
                in_progress_screen in prop_oneof![Just(Screen::Battle), Just(Screen::Attack)],
                attack_button_visible in any::<bool>(),
                inject_danger_on_startup in any::<bool>(),
                phase_battles in prop::collection::vec(any::<bool>(), 1..=3),
            ) {
                let startup_body = if inject_danger_on_startup {
                    vec![crate::screen::OcrFragment {
                        text: "行动力回复".into(),
                        ocr_confidence: 0.96,
                        region: crate::screen::NormRect { x: 0.30, y: 0.35, w: 0.30, h: 0.06 },
                    }]
                } else {
                    vec![]
                };
                let startup = super::super::super::runtime::evaluate_story_startup_screen(
                    in_progress_screen,
                    &startup_body,
                    &[],
                    attack_button_visible,
                );
                if inject_danger_on_startup {
                    prop_assert_eq!(startup, Ok(StoryStartupCheck::ApRecovery));
                } else if in_progress_screen == Screen::Attack || attack_button_visible {
                    prop_assert_eq!(startup.unwrap(), StoryStartupCheck::InProgressBattle);
                } else {
                    prop_assert_eq!(startup.unwrap(), StoryStartupCheck::Clear);
                }

                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();

                // In-progress battle on startup MUST pause with zero taps/battles/spend.
                let mut hijack_sim = StorySim::new(
                    vec![make_row("第1节 恢复核对", Some(0), 0, 1, false, false)],
                    vec![true],
                );
                if has_attempt_id {
                    hijack_sim.saved.attempt_id = Some("stale-attempt".into());
                }
                hijack_sim.startup = StoryStartupCheck::InProgressBattle;
                rt.block_on(drive_story_list(&mut hijack_sim)).unwrap();
                prop_assert_eq!(hijack_sim.saved.workflow.stage, ChapterClearStage::Paused);
                prop_assert_eq!(hijack_sim.battle_calls, 0);
                prop_assert_eq!(hijack_sim.taps, 0);
                prop_assert_eq!((hijack_sim.ap, hijack_sim.quartz, hijack_sim.apples), (140, 50, 10));

                // Multi-phase story quest with arbitrary battle/cutscene sequence completes cleanly.
                let total_phases = phase_battles.len() as u32;
                let expected_battles = phase_battles.iter().filter(|&&b| b).count() as u32;
                let mut clear_sim = StorySim::new(
                    vec![make_row("第2节 多阶段剧情战", Some(0), 0, total_phases, false, false)],
                    phase_battles,
                );
                rt.block_on(drive_story_list(&mut clear_sim)).unwrap();
                prop_assert_eq!(clear_sim.saved.workflow.stage, ChapterClearStage::Completed);
                prop_assert_eq!(clear_sim.battle_calls, expected_battles);
                prop_assert_eq!((clear_sim.ap, clear_sim.quartz, clear_sim.apples), (140, 50, 10));
            }
        }
    }
}

mod free_queue_tests {
    use super::*;
    use proptest::prelude::*;

    #[derive(Clone, Debug)]
    enum QuestBehavior {
        OneTime,
        ZeroAp { phases: u32 },
        AlreadyClaimed,
        NonZeroAp(u32),
        Locked,
        ChapterMissing,
        ChapterAlreadyCleared,
        UncertainAp,
    }

    struct QueueSim {
        saved: Saved,
        behaviors: BTreeMap<u32, QuestBehavior>,
        progress: BTreeMap<u32, u32>,
        recorded_claimed: Vec<u32>,
        probed_ids: Vec<u32>,
        entered_ids: Vec<u32>,
        battle_calls: u32,
        ap: u32,
        quartz: u32,
        apples: u32,
        teapots: u32,
        storm_pods: u32,
    }

    impl QueueSim {
        fn new(
            plans: Vec<ChapterClearPlan>,
            behaviors: BTreeMap<u32, QuestBehavior>,
            claimed_ledger: &HashSet<u32>,
            ignore_ledger: bool,
        ) -> Self {
            let project = crate::commands::projects::new_project(
                "多章通刷队".into(),
                false,
                Default::default(),
            );
            let mut config = RunConfig::from_project(&project);
            config.use_teapot = true;
            config.use_storm_pod = true;
            config.ap_recovery_items = vec![crate::runner::ApRecoveryItem::Rainbow];
            let saved = new_free_queue_saved(
                config,
                plans,
                Some("127.0.0.1:5555".into()),
                claimed_ledger,
                ignore_ledger,
            )
            .unwrap();
            Self {
                saved,
                behaviors,
                progress: BTreeMap::new(),
                recorded_claimed: Vec::new(),
                probed_ids: Vec::new(),
                entered_ids: Vec::new(),
                battle_calls: 0,
                ap: 140,
                quartz: 50,
                apples: 10,
                teapots: 5,
                storm_pods: 9,
            }
        }

        fn obs_for(&self, id: u32) -> Result<ChapterQuestObservation, NavError> {
            let row = self
                .saved
                .workflow
                .quests
                .iter()
                .find(|q| q.quest_id == id)
                .unwrap();
            match self
                .behaviors
                .get(&id)
                .cloned()
                .unwrap_or(QuestBehavior::ZeroAp { phases: 1 })
            {
                QuestBehavior::ChapterMissing => {
                    Err(NavError::ChapterNotFound("终端未找到该章".into()))
                }
                QuestBehavior::ChapterAlreadyCleared => Err(NavError::ChapterAlreadyCleared(
                    "终端核对本章已「完成」且无未通角标，整章自由关已清完，自动跳过".into(),
                )),
                QuestBehavior::Locked => Err(NavError::SpotLocked("前置未解锁".into())),
                // Shown until it is cleared once, then gone from the list.
                QuestBehavior::OneTime if self.progress.contains_key(&id) => {
                    Err(NavError::SpotLocked("已完整扫描列表，未显示".into()))
                }
                QuestBehavior::OneTime => Ok(ChapterQuestObservation {
                    quest_id: id,
                    title: row.title.clone(),
                    spot: row.spot.clone(),
                    ap: Some(0),
                    progress: Some(0),
                    total: Some(1),
                    reward_claimed: Some(false),
                    first_clear_crystal: Some(true),
                    evidence: "0 AP 0/1".into(),
                }),
                QuestBehavior::AlreadyClaimed => Ok(ChapterQuestObservation {
                    quest_id: id,
                    title: row.title.clone(),
                    spot: row.spot.clone(),
                    ap: Some(21),
                    progress: Some(3),
                    total: Some(3),
                    reward_claimed: Some(true),
                    first_clear_crystal: Some(false),
                    evidence: "已领".into(),
                }),
                QuestBehavior::NonZeroAp(ap) => Ok(ChapterQuestObservation {
                    quest_id: id,
                    title: row.title.clone(),
                    spot: row.spot.clone(),
                    ap: Some(ap),
                    progress: Some(self.progress.get(&id).copied().unwrap_or_default()),
                    total: Some(3),
                    reward_claimed: Some(self.progress.get(&id).copied().unwrap_or_default() >= 3),
                    first_clear_crystal: Some(true),
                    evidence: format!("AP {ap}"),
                }),
                QuestBehavior::UncertainAp => Ok(ChapterQuestObservation {
                    quest_id: id,
                    title: row.title.clone(),
                    spot: row.spot.clone(),
                    ap: None,
                    progress: Some(0),
                    total: Some(3),
                    reward_claimed: Some(false),
                    first_clear_crystal: Some(true),
                    evidence: "AP 模糊".into(),
                }),
                QuestBehavior::ZeroAp { phases } => {
                    let done = self.progress.get(&id).copied().unwrap_or(0);
                    let claimed = done >= phases;
                    Ok(ChapterQuestObservation {
                        quest_id: id,
                        title: row.title.clone(),
                        spot: row.spot.clone(),
                        ap: Some(if claimed { 21 } else { 0 }),
                        progress: Some(done),
                        total: Some(phases),
                        reward_claimed: Some(claimed),
                        first_clear_crystal: Some(!claimed),
                        evidence: format!("0 AP {done}/{phases}"),
                    })
                }
            }
        }
    }

    impl Port for QueueSim {
        fn read(&self) -> Result<Saved, String> {
            Ok(self.saved.clone())
        }
        fn save(&mut self, saved: Saved) -> Result<(), String> {
            self.saved = saved;
            Ok(())
        }
        fn record_claimed(&mut self, quest_id: u32) {
            self.recorded_claimed.push(quest_id);
        }
        async fn probe(
            &mut self,
            quest_id: u32,
            _settle: bool,
        ) -> Result<ChapterQuestObservation, NavError> {
            self.probed_ids.push(quest_id);
            self.obs_for(quest_id)
        }
        async fn enter(&mut self, quest_id: u32, expected_ap: u32) -> Result<(ChapterQuestObservation, CardEntry), String> {
            let obs = self.obs_for(quest_id).map_err(NavError::into_message)?;
            eligible(&obs, self.saved.workflow.allow_natural_ap)?;
            assert_eq!(obs.ap, Some(expected_ap));
            self.entered_ids.push(quest_id);
            Ok((obs, CardEntry::Arrived))
        }
        async fn battle(
            &mut self,
            config: RunConfig,
            attempt: String,
        ) -> Result<BattleOutcome, String> {
            assert!(!config.use_teapot);
            assert!(!config.use_storm_pod);
            assert!(config.ap_recovery_items.is_empty());
            assert_eq!(config.max_mission_runs, Some(1));
            assert!(config.chapter_clear);
            assert!(!crate::runner::command_spell_allowed(&config));
            self.battle_calls += 1;
            let qid = self.saved.workflow.current_quest_id.unwrap();
            *self.progress.entry(qid).or_default() += 1;
            Ok(BattleOutcome {
                ap_recovery_usage: Default::default(),
                story_ap_recovery: None,
                bond_observations: vec![],
                team_verification_skipped: false,
                returned_to_map: false,
                reached_settlement: false,
                attempt_id: attempt,
                finished: true,
                completed: 1,
                cancelled: false,
                stop_after: false,
                error_message: None,
            })
        }
    }

    fn mk_plan(cid: u32, name: &str, items: &[(u32, &str, &str)]) -> ChapterClearPlan {
        ChapterClearPlan {
            chapter_id: cid,
            chapter_name: name.into(),
            quests: items
                .iter()
                .map(|&(id, title, spot)| ChapterClearQuest {
                    clear_dependencies: Vec::new(),
                    quest_id: id,
                    name: title.into(),
                    spot: spot.into(),
                    phase_count: Some(3),
                    reward_count: Some(1),
                    recommend_lv: None,
                    no_battle: false,
                    no_continue: false,
                    battle_intel: None,
                })
                .collect(),
        }
    }

    #[tokio::test]
    async fn snapshot_locked_queue_is_not_probed_until_an_explicit_retry() {
        use crate::chaldea_account::{AccountCatalog, AccountStore, ImportMetadata};
        let dir = tempfile::tempdir().unwrap();
        let snapshot = AccountStore::new(dir.path().into()).import_snapshot(
            r#"{"cache":{"replaced":{"userGame":[{"userId":1}],"userQuest":[{"questId":101,"clearNum":1}]}}}"#,
            crate::Server::Cn,
            ImportMetadata { capture_id: "local".into(), captured_at: 1 },
            &AccountCatalog::default(),
        ).unwrap();
        let mut plan = mk_plan(1, "甲", &[(1, "未解锁", "城"), (2, "已领", "村")]);
        for q in &mut plan.quests {
            q.clear_dependencies = vec![102];
        }
        let mut sim = QueueSim::new(vec![plan], Default::default(), &HashSet::from([2]), false);
        super::super::predict_locked(&mut sim.saved.workflow, &snapshot, &HashSet::from([101, 102]), 2);
        drive(&mut sim).await.unwrap();
        assert!(sim.probed_ids.is_empty());
        assert_eq!(sim.saved.workflow.chapters[0].skipped_locked, 1);
        assert_eq!(sim.saved.workflow.chapters[0].skipped_claimed, 1);
        assert_eq!(prepare_retry_skipped(&mut sim.saved).unwrap(), 1);
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.entered_ids, [1]);
        assert_eq!(sim.saved.workflow.completed_quests, 1);
        assert_eq!(sim.saved.workflow.quests[1].skip_reason, Some(ChapterClearSkipReason::ClaimedLedger));
    }

    /// 危险地带 of 特异点F leaves the list for good when it is cleared, and
    /// 熊熊燃烧的森林 in the same place depends on it.
    #[tokio::test]
    async fn a_quest_that_vanishes_once_cleared_never_holds_up_the_next_one() {
        const GONE: u32 = 93000009;
        const NEXT: u32 = 93000007;
        for cleared_before in [true, false] {
            let mut plan = mk_plan(100, "特异点F", &[(GONE, "危险地带", "Ｘ－Ｇ"), (NEXT, "熊熊燃烧的森林", "Ｘ－Ｇ")]);
            plan.quests[1].clear_dependencies = vec![GONE];
            let mut sim = QueueSim::new(vec![plan], [(GONE, QuestBehavior::OneTime)].into(), &HashSet::new(), false);
            if cleared_before {
                sim.progress.insert(GONE, 1);
            }
            drive(&mut sim).await.unwrap();
            let w = &sim.saved.workflow;
            assert_eq!(w.stage, ChapterClearStage::Completed, "{}", w.message);
            assert_eq!(w.quests[1].status, ChapterClearQuestStatus::Completed);
            let gone = &w.quests[0];
            if cleared_before {
                assert_eq!(sim.entered_ids, [NEXT]);
                assert_eq!(gone.skip_reason, Some(ChapterClearSkipReason::AlreadyClaimed));
            } else {
                assert_eq!(sim.entered_ids, [GONE, NEXT]);
                assert_eq!((gone.status, gone.completed_runs), (ChapterClearQuestStatus::Completed, 1));
            }
            // Only a reward that was read as claimed goes into the ledger.
            assert!(!sim.recorded_claimed.contains(&GONE));
        }
    }

    /// 大江山盗贼团 opens after 颤抖的灵峰. While that one is skipped it is missing
    /// because it is closed, and a retry must find it again later.
    #[tokio::test]
    async fn a_one_time_quest_behind_a_skipped_one_stays_locked() {
        const PEAK: u32 = 93000713;
        const BAND: u32 = 93000715;
        let mut plan = mk_plan(107, "第七特异点", &[(PEAK, "颤抖的灵峰", "艾比夫山"), (BAND, "大江山盗贼团", "艾比夫山")]);
        plan.quests[1].clear_dependencies = vec![PEAK];
        let mut sim = QueueSim::new(vec![plan], [(BAND, QuestBehavior::Locked)].into(), &HashSet::new(), false);
        sim.saved.workflow.quests[0].status = ChapterClearQuestStatus::Skipped;
        sim.saved.workflow.quests[0].skip_reason = Some(ChapterClearSkipReason::UserSkipped);
        drive(&mut sim).await.unwrap();
        for _ in 0..2 {
            assert_eq!(sim.saved.workflow.quests[1].skip_reason, Some(ChapterClearSkipReason::Locked));
            assert_eq!(prepare_retry_skipped(&mut sim.saved).unwrap(), 1);
            drive(&mut sim).await.unwrap();
        }
        assert!(sim.probed_ids.contains(&BAND) && sim.entered_ids.is_empty());
    }

    #[tokio::test]
    async fn single_free_retry_reopens_locked_quests_and_preserves_claimed_rewards() {
        let plan = mk_plan(1, "甲", &[(1, "未开放", "城"), (2, "已领", "村")]);
        let mut sim = QueueSim::new(
            vec![plan],
            [(1, QuestBehavior::Locked), (2, QuestBehavior::AlreadyClaimed)].into(),
            &HashSet::new(),
            false,
        );
        sim.saved.workflow.mode = ChapterClearMode::Free;
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.skipped_quests, 2);
        sim.behaviors.clear();
        sim.probed_ids.clear();
        assert_eq!(prepare_retry_skipped(&mut sim.saved).unwrap(), 1);
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.entered_ids, [1]);
        assert!(!sim.probed_ids.contains(&2));
        assert_eq!(sim.saved.workflow.quests[1].skip_reason, Some(ChapterClearSkipReason::AlreadyClaimed));
    }

    #[tokio::test]
    async fn locked_spot_skips_only_its_own_chapter_and_preserves_retry_scope() {
        let mut sim = QueueSim::new(
            vec![
                mk_plan(1, "甲", &[(1, "一", "城"), (2, "二", "城")]),
                mk_plan(2, "乙", &[(3, "三", "城")]),
            ],
            BTreeMap::from([(1, QuestBehavior::Locked)]),
            &HashSet::new(),
            false,
        );
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.entered_ids, vec![3]);
        assert!(!sim.probed_ids.contains(&2));
        assert_eq!(sim.saved.workflow.skipped_quests, 2);
        assert_eq!(
            sim.saved.workflow.quests[1].skip_reason,
            Some(ChapterClearSkipReason::Locked)
        );
        sim.behaviors.clear();
        assert_eq!(prepare_retry_skipped(&mut sim.saved).unwrap(), 2);
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.entered_ids, vec![3, 1, 2]);
    }

    #[tokio::test]
    async fn three_distinct_locked_spots_finish_single_chapter_or_advance_queue() {
        for queue in [false, true] {
            let mut plans = vec![mk_plan(
                1,
                "Traum",
                &[
                    (1, "一", "A"),
                    (2, "二", "A"),
                    (3, "三", "B"),
                    (4, "四", "C"),
                    (5, "五", "D"),
                ],
            )];
            if queue {
                plans.push(mk_plan(2, "下一章", &[(6, "六", "D")]));
            }
            let mut sim = QueueSim::new(
                plans,
                [1, 3, 4].map(|i| (i, QuestBehavior::Locked)).into(),
                &HashSet::new(),
                false,
            );
            if !queue {
                sim.saved.workflow.mode = ChapterClearMode::Free;
            }
            drive(&mut sim).await.unwrap();
            let w = &sim.saved.workflow;
            assert_eq!(w.stage, ChapterClearStage::Completed);
            assert_eq!(w.skipped_quests, 5);
            assert!(w.quests[..5]
                .iter()
                .all(|q| q.skip_reason == Some(ChapterClearSkipReason::Locked)));
            assert_eq!(&sim.probed_ids[..3], &[1, 3, 4]);
            assert!(!sim.probed_ids.contains(&5));
            if queue {
                assert_eq!(sim.entered_ids, vec![6]);
                assert!(w.quests[4].message.contains("已跳过本章剩余自由关"));
            } else {
                assert!(w
                    .message
                    .contains("请先在「主线物语 0 AP 剧情」推进主线后再重试"));
            }
        }
    }

    #[tokio::test]
    async fn available_quest_prevents_chapter_skip_even_after_more_locks() {
        for available in [
            QuestBehavior::ZeroAp { phases: 1 },
            QuestBehavior::AlreadyClaimed,
            QuestBehavior::NonZeroAp(20),
        ] {
            let plan = mk_plan(
                1,
                "Traum",
                &[
                    (1, "一", "A"),
                    (2, "二", "B"),
                    (3, "三", "C"),
                    (4, "四", "D"),
                    (5, "五", "E"),
                    (6, "六", "F"),
                    (7, "七", "G"),
                ],
            );
            let mut behaviors = BTreeMap::from([1, 2, 4, 5, 6].map(|i| (i, QuestBehavior::Locked)));
            behaviors.insert(3, available);
            let mut sim = QueueSim::new(vec![plan], behaviors, &HashSet::new(), false);
            drive(&mut sim).await.unwrap();
            assert!(sim.entered_ids.contains(&7));
        }
    }

    #[tokio::test]
    async fn locked_dependencies_and_manual_skip_never_claim_or_block_other_chapters() {
        for reason in [
            ChapterClearSkipReason::NotZeroAp,
            ChapterClearSkipReason::Locked,
            ChapterClearSkipReason::UserSkipped,
        ] {
            let mut plan = mk_plan(
                305,
                "亚特兰蒂斯",
                &[
                    (1, "正义神殿", "阿斯特赖亚岛"),
                    (2, "死之祭坛", "塔那托斯岛"),
                    (3, "独立关", "地点"),
                ],
            );
            plan.quests[1].clear_dependencies = vec![1];
            let plans = vec![plan, mk_plan(306, "奥林波斯", &[(4, "跨章", "地点")])];
            let mut sim = QueueSim::new(plans, Default::default(), &HashSet::new(), false);
            match reason {
                ChapterClearSkipReason::UserSkipped => {
                    sim.saved.workflow.current_quest_id = Some(1);
                    sim.saved.awaiting_verification = true;
                    sim.saved.prior = Some(sim.obs_for(1).unwrap());
                    pause(&mut sim.saved, "人工确认".into());
                    super::super::workflow::skip_current(&mut sim.saved).unwrap();
                    assert!(!sim.saved.awaiting_verification && sim.saved.prior.is_none());
                }
                ChapterClearSkipReason::NotZeroAp => {
                    sim.behaviors.insert(1, QuestBehavior::NonZeroAp(21));
                }
                _ => {
                    sim.behaviors.insert(1, QuestBehavior::Locked);
                }
            }
            drive(&mut sim).await.unwrap();
            let w = &sim.saved.workflow;
            assert_eq!(w.stage, ChapterClearStage::Completed);
            assert_eq!(w.quests[0].skip_reason, Some(reason));
            assert_eq!(
                w.quests[1].skip_reason,
                Some(ChapterClearSkipReason::Locked)
            );
            assert!(w.quests[1].message.contains("正义神殿"));
            assert!(!sim.probed_ids.contains(&2));
            assert_eq!(sim.entered_ids, vec![3, 4]);
            assert_eq!(sim.recorded_claimed, vec![3, 4]);
            assert_eq!(w.chapters[0].skipped_claimed, 0);
        }
    }

    #[tokio::test]
    async fn retry_reprobes_hidden_quest_after_user_skips_then_manually_clears_prerequisite() {
        for open in [true, false] {
            let mut plan = mk_plan(
                305,
                "亚特兰蒂斯",
                &[
                    (1, "正义神殿", "阿斯特赖亚岛"),
                    (2, "死之祭坛", "塔那托斯岛"),
                ],
            );
            plan.quests[1].clear_dependencies = vec![1];
            let mut sim = QueueSim::new(vec![plan], Default::default(), &HashSet::new(), false);
            sim.saved.workflow.current_quest_id = Some(1);
            pause(&mut sim.saved, "人工确认".into());
            super::super::workflow::skip_current(&mut sim.saved).unwrap();
            drive(&mut sim).await.unwrap();
            assert!(sim.probed_ids.is_empty());
            assert_eq!(
                sim.saved.workflow.quests[1].skip_reason,
                Some(ChapterClearSkipReason::Locked)
            );
            if open {
                sim.behaviors.insert(1, QuestBehavior::AlreadyClaimed);
            } else {
                sim.behaviors.insert(2, QuestBehavior::Locked);
            }
            assert_eq!(prepare_retry_skipped(&mut sim.saved).unwrap(), 1);
            drive(&mut sim).await.unwrap();
            assert_eq!(sim.probed_ids.first(), Some(&2));
            assert!(!sim.probed_ids.contains(&1));
            assert_eq!(
                sim.saved.workflow.quests[0].skip_reason,
                Some(ChapterClearSkipReason::UserSkipped)
            );
            if open {
                assert_eq!(sim.entered_ids, vec![2]);
                assert_eq!(sim.recorded_claimed, vec![2]);
                assert_eq!(
                    sim.saved.workflow.quests[1].status,
                    ChapterClearQuestStatus::Completed
                );
            } else {
                assert!(sim.entered_ids.is_empty() && sim.recorded_claimed.is_empty());
                assert_eq!(
                    sim.saved.workflow.quests[1].skip_reason,
                    Some(ChapterClearSkipReason::Locked)
                );
            }
        }
    }

    #[tokio::test]
    async fn completed_and_ledger_dependencies_unlock_but_missing_evidence_is_not_a_lock() {
        for ledger in [HashSet::new(), HashSet::from([1])] {
            let mut plan = mk_plan(305, "亚特兰蒂斯", &[(1, "前置", "岛"), (2, "隐藏", "岛")]);
            plan.quests[1].clear_dependencies = vec![1, 99];
            let mut sim = QueueSim::new(vec![plan], Default::default(), &ledger, false);
            drive(&mut sim).await.unwrap();
            assert!(sim.entered_ids.contains(&2));
            assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        }
    }

    #[tokio::test]
    async fn free_queue_clears_across_chapters_uses_ledger_and_skips_locked_and_missing_chapters() {
        let plans = vec![
            mk_plan(
                301,
                "Lostbelt No.1 永久冻土帝国",
                &[
                    (30101, "冰原", "地点A"),
                    (30102, "冻土", "地点B"),
                    (30103, "锁关", "地点C"),
                ],
            ),
            mk_plan(
                307,
                "第2部 第5.5章 平安京",
                &[(30701, "朱雀门", "地点D"), (30702, "大江山", "地点E")],
            ),
            mk_plan(
                405,
                "奏章Ⅳ 人类裁决法庭",
                &[(40501, "禁果之园", "暴食区"), (40502, "非零关", "怠惰区")],
            ),
        ];
        let mut behaviors = BTreeMap::new();
        behaviors.insert(30102, QuestBehavior::ZeroAp { phases: 2 });
        behaviors.insert(30103, QuestBehavior::Locked);
        behaviors.insert(30701, QuestBehavior::ChapterMissing);
        behaviors.insert(30702, QuestBehavior::ChapterMissing);
        behaviors.insert(40501, QuestBehavior::AlreadyClaimed);
        behaviors.insert(40502, QuestBehavior::NonZeroAp(21));

        // 30101 is already in the claimed ledger -> pre-skipped without probing!
        let mut ledger = HashSet::new();
        ledger.insert(30101);

        let mut sim = QueueSim::new(plans, behaviors, &ledger, false);
        drive(&mut sim).await.unwrap();

        let wf = &sim.saved.workflow;
        assert_eq!(wf.mode, ChapterClearMode::FreeQueue);
        assert_eq!(wf.stage, ChapterClearStage::Completed);
        assert!(!sim.probed_ids.contains(&30101), "ledger-claimed quest must skip without probing");
        // Chapter 307 failed ChapterNotFound on 30701 -> 30702 skipped automatically without probing!
        assert!(!sim.probed_ids.contains(&30702), "whole chapter must skip on ChapterNotFound");
        assert_eq!(sim.battle_calls, 2);
        assert_eq!(wf.completed_quests, 1);
        assert_eq!(wf.skipped_quests, 6);
        assert_eq!(wf.total_quests, 7);
        assert_eq!(wf.chapters.len(), 3);
        assert_eq!(wf.chapters[0].completed_quests, 1);
        assert_eq!(wf.chapters[0].skipped_claimed, 1);
        assert_eq!(wf.chapters[0].skipped_locked, 1);
        assert_eq!(wf.chapters[1].skipped_not_found, 2);
        assert_eq!(wf.chapters[2].skipped_claimed, 1);
        assert_eq!(wf.chapters[2].skipped_not_zero_ap, 1);
        assert!(sim.recorded_claimed.contains(&30102));
        assert!(sim.recorded_claimed.contains(&40501));
        assert_eq!((sim.ap, sim.quartz, sim.apples, sim.teapots, sim.storm_pods), (140, 50, 10, 5, 9));
    }

    #[tokio::test]
    async fn natural_ap_queue_runs_paid_stages_skips_claimed_and_pauses_on_unknown() {
        let plans = vec![mk_plan(
            405,
            "章节",
            &[
                (1, "一", "甲"),
                (2, "二", "乙"),
                (3, "三", "丙"),
                (4, "四", "丁"),
                (5, "五", "戊"),
            ],
        )];
        let mut sim = QueueSim::new(
            plans,
            BTreeMap::from([
                (1, QuestBehavior::NonZeroAp(20)),
                (2, QuestBehavior::NonZeroAp(21)),
                (3, QuestBehavior::NonZeroAp(22)),
                (4, QuestBehavior::AlreadyClaimed),
                (5, QuestBehavior::UncertainAp),
            ]),
            &HashSet::new(),
            false,
        );
        sim.saved.workflow.allow_natural_ap = true;
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.entered_ids, vec![1, 1, 1, 2, 2, 2, 3, 3, 3]);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(!sim.saved.workflow.paused_by_activity_end);
        assert!(sim.saved.workflow.message.contains("AP"));
    }

    #[tokio::test]
    async fn changed_p40_replaces_its_activity_end_slot_after_p25_completes() {
        use super::super::{ChapterDispatch, Control, CHAPTER_BUSY};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("chapter-clear-workflow.json");
        let mut queue = QueueSim::new(
            vec![mk_plan(
                405,
                "奏章",
                &[
                    (1, "关1", "点A"),
                    (2, "关2", "点B"),
                    (3, "关3", "点C"),
                    (4, "关4", "点D"),
                ],
            )],
            (1..=3)
                .map(|id| (id, QuestBehavior::NonZeroAp(21)))
                .collect(),
            &HashSet::new(),
            false,
        );
        drive(&mut queue).await.unwrap();
        assert_eq!(queue.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(queue.saved.workflow.paused_by_activity_end);
        let old_id = queue.saved.workflow.id.clone();
        let mut story = super::super::workflow::new_story_queue(
            queue.saved.config.clone(),
            mk_plan(108, "终局", &[(10801, "第1节", "点A")]),
            None,
            queue.saved.serial.clone(),
            Default::default(),
            &Default::default(),
            None,
        )
        .unwrap();
        story.enable_story_push(None, Some((20, 5)));
        story.workflow.stage = ChapterClearStage::Completed;
        story.workflow.quests[0].status = ChapterClearQuestStatus::Completed;
        story.workflow.completed_quests = 1;
        let story_id = story.workflow.id.clone();
        story.suspended = Some(Box::new(queue.saved));
        let mut dispatch = ChapterDispatch {
            serial: story.serial.clone(),
            revision: 1,
            cancel: Default::default(),
            own_id: None,
            peer_id: None,
        };
        let next = QueueSim::new(
            vec![mk_plan(406, "新章", &[(5, "新关", "点E")])],
            BTreeMap::new(),
            &HashSet::from([5]),
            true,
        )
        .saved;
        let mut control = Control {
            current: Some(story),
            ..Default::default()
        };
        assert_eq!(
            control
                .begin_bound(next.clone(), &file, Some(&dispatch), false)
                .unwrap_err(),
            CHAPTER_BUSY
        );
        dispatch.own_id = Some(old_id.clone());
        let mut rotation = super::super::test_rotation_journal(
            crate::commands::projects::new_project("原队".into(), false, Default::default()),
        );
        rotation["record"] = serde_json::json!({
            "phase":"selecting",
            "plan":{
                "slotId":"a", "slotIndex":0, "oldServantId":1, "newServantId":2,
                "sourceBond":{"level":10,"cap":10}, "candidateBond":{"level":1,"cap":10}
            }
        });
        let mut blocked = control.current.clone().unwrap();
        blocked.suspended.as_mut().unwrap().bond_rotation =
            Some(serde_json::from_value(rotation).unwrap());
        let mut pending = Control {
            current: Some(blocked),
            ..Default::default()
        };
        assert_eq!(
            pending
                .begin_bound(next.clone(), &file, Some(&dispatch), false)
                .unwrap_err(),
            CHAPTER_BUSY
        );
        assert!(pending
            .find_bound(&old_id)
            .unwrap()
            .needs_rotation_verification());
        control
            .begin_bound(next.clone(), &file, Some(&dispatch), false)
            .unwrap();
        let restored: Saved = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(restored.workflow.id, next.workflow.id);
        assert_eq!(restored.workflow.queued_chapter_ids, [406]);
        assert_eq!(restored.workflow.project_id, next.workflow.project_id);
        assert!(restored.ignore_ledger);
        assert_eq!(
            restored.workflow.quests[0].status,
            ChapterClearQuestStatus::Pending
        );
        assert!(control.find_bound(&old_id).is_none());
        let peer = restored.suspended.unwrap();
        assert_eq!(peer.workflow.id, story_id);
        assert_eq!(peer.workflow.completed_quests, 1);
        assert!(peer.suspended.is_none());
    }

    #[tokio::test]
    async fn p25_and_p40_swap_durable_slots_after_activity_end_without_a_failure() {
        use super::super::{ChapterDispatch, Control};
        use crate::scheduler::{apply_chapter_pause, SchedulerState};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("chapter-clear-workflow.json");
        let mut queue = QueueSim::new(
            vec![mk_plan(
                405,
                "奏章Ⅳ",
                &[
                    (1, "关1", "点A"),
                    (2, "关2", "点B"),
                    (3, "关3", "点C"),
                    (4, "关4", "点D"),
                ],
            )],
            (1..=3)
                .map(|id| (id, QuestBehavior::NonZeroAp(21)))
                .collect(),
            &HashSet::new(),
            false,
        );
        let mut story = super::super::workflow::new_story_queue(
            queue.saved.config.clone(),
            mk_plan(108, "终局特异点", &[(10801, "第1节", "点A")]),
            Some(10801),
            queue.saved.serial.clone(),
            Default::default(),
            &Default::default(),
            Some(&[(10801, Some(15))].into()),
        )
        .unwrap();
        story.enable_story_push(Some(false), Some((10, 5)));
        assert!(!story.reprice_story_entry(15));
        let p25_id = story.workflow.id.clone();
        let p40_id = queue.saved.workflow.id.clone();
        let mut scheduler = SchedulerState::default();
        let wake = story.workflow.waiting_ap.as_ref().unwrap().wake_at.unwrap();
        apply_chapter_pause(
            &mut scheduler,
            "main_story_push",
            &story.workflow,
            wake - 3000,
        );
        assert_eq!(scheduler.tasks[2].next_run_at, Some(wake));
        let mut store = Control {
            current: Some(story),
            ..Default::default()
        };
        let mut dispatch = ChapterDispatch {
            cancel: Default::default(),
            own_id: None,
            peer_id: Some(p25_id.clone()),
            serial: queue.saved.serial.clone(),
            revision: 1,
        };
        store
            .begin_bound(queue.saved, &file, Some(&dispatch), false)
            .unwrap();
        queue.saved = store.current.take().unwrap();
        drive(&mut queue).await.unwrap();
        assert!(queue.saved.workflow.paused_by_activity_end);
        assert_eq!(queue.saved.workflow.stage, ChapterClearStage::Paused);
        apply_chapter_pause(
            &mut scheduler,
            "zero_ap_chapter_clear",
            &queue.saved.workflow,
            wake - 2800,
        );
        write_json_atomic(&file, &Some(&queue.saved), "test").unwrap();
        store.current = read_json_or_default(&file, "test").unwrap();
        store.working = false;
        dispatch.own_id = Some(p25_id.clone());
        dispatch.peer_id = Some(p40_id.clone());
        let mut resumed = store.find_bound(&p25_id).unwrap().clone();
        assert_eq!(resumed.start_from_quest_id, Some(10801));
        assert!(resumed.recheck_story_balance(Some(20), 5, false).unwrap());
        prepare_auto_resume(&mut resumed).unwrap();
        store
            .begin_bound(resumed, &file, Some(&dispatch), true)
            .unwrap();
        assert_eq!(store.view().unwrap().stage, ChapterClearStage::Scanning);
        assert_eq!(store.view().unwrap().id, p25_id);
        assert!(store.current.as_mut().unwrap().reprice_story_entry(15));
        assert_eq!(store.current.as_ref().unwrap().story_ap_balance, Some(5));
        assert_eq!(scheduler.tasks[2].consecutive_failures, 0);
        assert_eq!(scheduler.tasks[4].consecutive_failures, 0);
        assert_eq!(scheduler.consecutive_global_failures, 0);

        // P40 keeps its exact cursor and can take the slot again.
        store.current.as_mut().unwrap().wait_for_ap(Some(5));
        store.working = false;
        std::mem::swap(&mut dispatch.own_id, &mut dispatch.peer_id);
        let mut resumed = store.find_bound(&p40_id).unwrap().clone();
        assert!(resumed.workflow.paused_by_activity_end);
        assert_eq!(resumed.workflow.current_quest_id, Some(4));
        prepare_auto_resume(&mut resumed).unwrap();
        store
            .begin_bound(resumed, &file, Some(&dispatch), true)
            .unwrap();
        let on_disk: Saved = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(on_disk.workflow.id, p40_id);
        let peer = on_disk.suspended.unwrap();
        assert_eq!(peer.workflow.id, p25_id);
        assert!(peer.suspended.is_none());
    }

    #[tokio::test]
    async fn free_queue_trips_activity_end_pause_after_three_consecutive_not_zero_ap_and_pauses_on_uncertain() {
        let plans = vec![mk_plan(
            405,
            "奏章Ⅳ 人类裁决法庭",
            &[
                (40501, "关1", "点A"),
                (40502, "关2", "点B"),
                (40503, "关3", "点C"),
                (40504, "关4", "点D"),
            ],
        )];
        let mut behaviors = BTreeMap::new();
        behaviors.insert(40501, QuestBehavior::NonZeroAp(21));
        behaviors.insert(40502, QuestBehavior::NonZeroAp(22));
        behaviors.insert(40503, QuestBehavior::NonZeroAp(21));
        behaviors.insert(40504, QuestBehavior::ZeroAp { phases: 1 });

        let mut sim = QueueSim::new(plans.clone(), behaviors, &HashSet::new(), false);
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim.saved.workflow.paused_by_activity_end);
        assert_eq!(sim.battle_calls, 0);
        // 40504 was NOT blindly marked skipped after 3 consecutive non-0-AP hits.
        assert_eq!(sim.saved.workflow.quests[3].status, ChapterClearQuestStatus::Pending);

        // Uncertain AP (None) pauses immediately on quest 1 (never skipped!).
        let mut uncertain_behaviors = BTreeMap::new();
        uncertain_behaviors.insert(40501, QuestBehavior::UncertainAp);
        let mut sim_uncertain = QueueSim::new(plans, uncertain_behaviors, &HashSet::new(), false);
        drive(&mut sim_uncertain).await.unwrap();
        assert_eq!(sim_uncertain.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(!sim_uncertain.saved.workflow.paused_by_activity_end);
        assert_eq!(sim_uncertain.saved.workflow.quests[0].skip_reason, None);
        assert_eq!(sim_uncertain.battle_calls, 0);
    }

    #[test]
    fn first_clear_ledger_scopes_by_serial_and_deduplicates_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("first-clear-ledger.json");
        record_claimed_at(&p, Some("127.0.0.1:5555"), 93030101).unwrap();
        record_claimed_at(&p, Some("127.0.0.1:5555"), 93030101).unwrap();
        record_claimed_at(&p, Some("127.0.0.1:5555"), 93040501).unwrap();
        record_claimed_at(&p, Some("emulator-5556"), 93030201).unwrap();
        // Blocking #5: serial=None or blank NEVER writes to any shared bucket and loads empty.
        record_claimed_at(&p, None, 93030999).unwrap();
        record_claimed_at(&p, Some("   "), 93030998).unwrap();
        assert!(load_claimed_set_from(&p, None).is_empty());
        assert!(load_claimed_set_from(&p, Some("")).is_empty());

        let s1 = load_claimed_set_from(&p, Some("127.0.0.1:5555"));
        let s2 = load_claimed_set_from(&p, Some("emulator-5556"));
        assert_eq!(s1.len(), 2);
        assert!(s1.contains(&93030101) && s1.contains(&93040501));
        assert_eq!(s2.len(), 1);
        assert!(s2.contains(&93030201));

        // Blocking #6: Corrupt ledger JSON falls back to empty set on read, and
        // refuses to overwrite the corrupt file on write (preserving original bytes).
        let corrupt = dir.path().join("corrupt-ledger.json");
        std::fs::write(&corrupt, b"{not valid json!!!").unwrap();
        assert!(load_claimed_set_from(&corrupt, Some("127.0.0.1:5555")).is_empty());
        assert!(record_claimed_at(&corrupt, Some("127.0.0.1:5555"), 93030101).is_err());
        assert_eq!(std::fs::read(&corrupt).unwrap(), b"{not valid json!!!");
    }

    #[tokio::test]
    async fn free_queue_resets_not_zero_ap_streak_on_locked_or_missing_and_pauses_when_final_three_non_zero_ap() {
        // Blocking #9 part 1: [NotZeroAp(A), NotZeroAp(B), SpotLocked, NotZeroAp(C)] must NOT trip breaker.
        let plans = vec![
            mk_plan(
                301,
                "Lostbelt No.1",
                &[
                    (30101, "关1", "点A"),
                    (30102, "关2", "点B"),
                    (30103, "锁关", "点C"),
                    (30104, "关4", "点D"),
                ],
            ),
            mk_plan(302, "Lostbelt No.2", &[(30201, "欠章", "点E")]),
            mk_plan(303, "Lostbelt No.3", &[(30301, "关5", "点F")]),
        ];
        let mut behaviors = BTreeMap::new();
        behaviors.insert(30101, QuestBehavior::NonZeroAp(21));
        behaviors.insert(30102, QuestBehavior::NonZeroAp(21));
        behaviors.insert(30103, QuestBehavior::Locked);
        behaviors.insert(30104, QuestBehavior::NonZeroAp(21));
        behaviors.insert(30201, QuestBehavior::ChapterMissing);
        behaviors.insert(30301, QuestBehavior::NonZeroAp(21));
        let mut sim = QueueSim::new(plans, behaviors, &HashSet::new(), false);
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert!(!sim.saved.workflow.paused_by_activity_end);

        // Blocking #9 part 2: final 3 quests in the entire queue are consecutive NotZeroAp across >=2 spots
        // -> MUST pause with paused_by_activity_end=true (not falsely report Completed!).
        let tail_plans = vec![mk_plan(
            405,
            "奏章Ⅳ",
            &[
                (40501, "关1", "点A"),
                (40502, "关2", "点B"),
                (40503, "关3", "点C"),
            ],
        )];
        let mut tail_behaviors = BTreeMap::new();
        tail_behaviors.insert(40501, QuestBehavior::NonZeroAp(21));
        tail_behaviors.insert(40502, QuestBehavior::NonZeroAp(22));
        tail_behaviors.insert(40503, QuestBehavior::NonZeroAp(21));
        let mut sim_tail = QueueSim::new(tail_plans, tail_behaviors, &HashSet::new(), false);
        drive(&mut sim_tail).await.unwrap();
        assert_eq!(sim_tail.saved.workflow.stage, ChapterClearStage::Paused);
        assert!(sim_tail.saved.workflow.paused_by_activity_end);
        assert_eq!(sim_tail.battle_calls, 0);
    }

    #[tokio::test]
    async fn retry_skipped_only_runs_skipped_subset_and_preserves_pending_verification_snapshot() {
        // Blocking #10 + Sugg #2:
        // q1 = Skipped(NotZeroAp), q2 = Paused with awaiting_verification=true + prior + attempt_id, q3 = Pending.
        // Retrying skipped must ONLY probe/run q1, leave q3 untouched, and restore q2's verification state.
        let plans = vec![mk_plan(
            405,
            "奏章Ⅳ",
            &[
                (40501, "跳过关", "点A"),
                (40502, "待核验关", "点B"),
                (40503, "后续待办", "点C"),
            ],
        )];
        let mut behaviors = BTreeMap::new();
        behaviors.insert(40501, QuestBehavior::ZeroAp { phases: 1 });
        behaviors.insert(40502, QuestBehavior::ZeroAp { phases: 1 });
        behaviors.insert(40503, QuestBehavior::ZeroAp { phases: 1 });
        let mut sim = QueueSim::new(plans, behaviors, &HashSet::new(), false);
        sim.saved.workflow.quests[0].status = ChapterClearQuestStatus::Skipped;
        sim.saved.workflow.quests[0].skip_reason = Some(ChapterClearSkipReason::NotZeroAp);
        sim.saved.workflow.quests[1].status = ChapterClearQuestStatus::Running;
        sim.saved.workflow.current_quest_id = Some(40502);
        sim.saved.awaiting_verification = true;
        sim.saved.attempt_id = Some("att-40502".into());
        sim.saved.prior = Some(ChapterQuestObservation {
            quest_id: 40502,
            title: "待核验关".into(),
            spot: "点B".into(),
            ap: Some(0),
            progress: Some(0),
            total: Some(1),
            reward_claimed: Some(false),
            first_clear_crystal: Some(true),
            evidence: "AP 0".into(),
        });
        pause(&mut sim.saved, "等待核验 40502".into());
        // Sugg #2 check: pause() immediately refreshes chapter summary status to Paused (not stale Running).
        assert_eq!(sim.saved.workflow.chapters[0].status, ChapterClearQuestStatus::Paused);

        let reopened = prepare_retry_skipped(&mut sim.saved).unwrap();
        assert_eq!(reopened, 1);
        assert_eq!(sim.saved.retry_only_quest_ids, vec![40501]);
        drive(&mut sim).await.unwrap();

        assert!(sim.probed_ids.iter().all(|&id| id == 40501));
        assert_eq!(sim.saved.workflow.quests[0].status, ChapterClearQuestStatus::Completed);
        assert_eq!(sim.saved.workflow.quests[1].status, ChapterClearQuestStatus::Paused);
        assert_eq!(sim.saved.workflow.quests[2].status, ChapterClearQuestStatus::Pending);
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!(sim.saved.workflow.current_quest_id, Some(40502));
        assert!(sim.saved.awaiting_verification);
        assert_eq!(sim.saved.attempt_id.as_deref(), Some("att-40502"));
        assert_eq!(sim.saved.prior.as_ref().map(|p| p.quest_id), Some(40502));
        assert!(sim.saved.retry_only_quest_ids.is_empty());
    }

    #[tokio::test]
    async fn retry_skipped_preserves_counted_attempt_so_resumed_verification_never_double_counts() {
        let plans = vec![mk_plan(
            405,
            "奏章Ⅳ",
            &[(40501, "跳过关B", "点B"), (40502, "原关A", "点A")],
        )];
        let mut behaviors = BTreeMap::new();
        behaviors.insert(40501, QuestBehavior::ZeroAp { phases: 1 });
        // Quest A already finished its final phase on the emulator and now shows reward claimed.
        behaviors.insert(40502, QuestBehavior::AlreadyClaimed);
        let mut sim = QueueSim::new(plans, behaviors, &HashSet::new(), false);
        sim.saved.workflow.quests[0].status = ChapterClearQuestStatus::Skipped;
        sim.saved.workflow.quests[0].skip_reason = Some(ChapterClearSkipReason::NotZeroAp);
        sim.saved.workflow.quests[1].status = ChapterClearQuestStatus::Running;
        sim.saved.workflow.quests[1].completed_runs = 1;
        sim.saved.workflow.battle_runs = 1;
        sim.saved.workflow.current_quest_id = Some(40502);
        sim.saved.awaiting_verification = true;
        sim.saved.attempt_id = Some("att-A".into());
        sim.saved.counted_attempt = Some("att-A".into());
        sim.saved.prior = Some(ChapterQuestObservation {
            quest_id: 40502,
            title: "原关A".into(),
            spot: "点A".into(),
            ap: Some(0),
            progress: Some(0),
            total: Some(1),
            reward_claimed: Some(false),
            first_clear_crystal: Some(true),
            evidence: "AP 0".into(),
        });
        pause(&mut sim.saved, "等待核验原关A".into());

        // Step 1: Retry skipped quest B; B runs a battle and overwrites `counted_attempt`.
        assert_eq!(prepare_retry_skipped(&mut sim.saved).unwrap(), 1);
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
        assert_eq!(sim.saved.workflow.quests[0].status, ChapterClearQuestStatus::Completed);
        assert_eq!(sim.saved.workflow.quests[0].completed_runs, 1);
        assert_eq!(sim.saved.workflow.quests[1].completed_runs, 1);
        assert_eq!(sim.saved.workflow.battle_runs, 2);
        assert_eq!(sim.saved.attempt_id.as_deref(), Some("att-A"));
        assert_eq!(sim.saved.counted_attempt.as_deref(), Some("att-A"));

        // Step 2: Resume original quest A verification; `att-A` was ALREADY counted, so
        // verifying A's claimed reward must NOT double-count A or `battle_runs`.
        sim.saved.workflow.stage = ChapterClearStage::Scanning;
        drive(&mut sim).await.unwrap();
        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.quests[1].status, ChapterClearQuestStatus::Completed);
        assert_eq!(sim.saved.workflow.quests[1].completed_runs, 1);
        assert_eq!(sim.saved.workflow.battle_runs, 2);

        // Legacy snapshots without `countedAttempt` must still deserialize cleanly.
        let legacy: super::super::RetryResumeSnapshot = serde_json::from_value(serde_json::json!({
            "stage": "paused",
            "message": "legacy",
            "currentQuestId": 40502,
            "pausedByActivityEnd": false,
            "awaitingVerification": true,
            "prior": null,
            "attemptId": "att-A"
        }))
        .unwrap();
        assert_eq!(legacy.counted_attempt, None);
    }

    #[tokio::test]
    async fn nested_retry_skipped_preserves_inner_verification_and_stopped_retry_restores_stopped_stage() {
        // Round 2 #3: A & B skipped, C paused awaiting_verification.
        // 1st retry enters [A, B]; A skips again, B completes 1 battle & pauses awaiting_verification.
        // 2nd retry MUST NOT clear B's verification or replace C's snapshot; B verifies first, then A runs, then C restores.
        let plans = vec![mk_plan(
            405,
            "奏章Ⅳ",
            &[
                (40501, "关A", "点A"),
                (40502, "关B", "点B"),
                (40503, "关C", "点C"),
            ],
        )];
        let mut behaviors = BTreeMap::new();
        behaviors.insert(40501, QuestBehavior::ZeroAp { phases: 1 });
        behaviors.insert(40502, QuestBehavior::ZeroAp { phases: 2 });
        behaviors.insert(40503, QuestBehavior::ZeroAp { phases: 2 });
        let mut sim = QueueSim::new(plans.clone(), behaviors, &HashSet::new(), false);
        sim.saved.workflow.quests[0].status = ChapterClearQuestStatus::Skipped;
        sim.saved.workflow.quests[0].skip_reason = Some(ChapterClearSkipReason::NotZeroAp);
        sim.saved.workflow.quests[1].status = ChapterClearQuestStatus::Skipped;
        sim.saved.workflow.quests[1].skip_reason = Some(ChapterClearSkipReason::NotZeroAp);
        sim.saved.workflow.quests[2].status = ChapterClearQuestStatus::Paused;
        sim.saved.workflow.current_quest_id = Some(40503);
        sim.saved.awaiting_verification = true;
        sim.saved.attempt_id = Some("att-C".into());
        sim.saved.prior = Some(ChapterQuestObservation {
            quest_id: 40503,
            title: "关C".into(),
            spot: "点C".into(),
            ap: Some(0),
            progress: Some(0),
            total: Some(2),
            reward_claimed: Some(false),
            first_clear_crystal: Some(true),
            evidence: "AP 0".into(),
        });
        pause(&mut sim.saved, "等待核验 C".into());

        // First retry click: stashes C, scopes to [A, B].
        assert_eq!(prepare_retry_skipped(&mut sim.saved).unwrap(), 2);
        // Simulate mid-retry state: A skipped again (NotZeroAp), B finished 1 battle and paused awaiting verification.
        sim.saved.workflow.quests[0].status = ChapterClearQuestStatus::Skipped;
        sim.saved.workflow.quests[0].skip_reason = Some(ChapterClearSkipReason::NotZeroAp);
        sim.saved.workflow.quests[1].status = ChapterClearQuestStatus::Paused;
        sim.saved.workflow.quests[1].completed_runs = 1;
        sim.progress.insert(40502, 1);
        sim.saved.workflow.current_quest_id = Some(40502);
        sim.saved.awaiting_verification = true;
        sim.saved.attempt_id = Some("att-B".into());
        sim.saved.prior = Some(ChapterQuestObservation {
            quest_id: 40502,
            title: "关B".into(),
            spot: "点B".into(),
            ap: Some(0),
            progress: Some(0),
            total: Some(2),
            reward_claimed: Some(false),
            first_clear_crystal: Some(true),
            evidence: "AP 0".into(),
        });
        pause(&mut sim.saved, "B 暂停待核验".into());

        // Second retry click while already in retry: MUST keep B's verification intact AND keep C in snapshot!
        assert_eq!(prepare_retry_skipped(&mut sim.saved).unwrap(), 1);
        assert!(sim.saved.awaiting_verification);
        assert_eq!(sim.saved.prior.as_ref().map(|p| p.quest_id), Some(40502));
        assert_eq!(sim.saved.attempt_id.as_deref(), Some("att-B"));
        assert!(sim.saved.retry_only_quest_ids.contains(&40501));
        assert!(sim.saved.retry_only_quest_ids.contains(&40502));

        drive(&mut sim).await.unwrap();
        // B must be probed FIRST to verify its pending battle, then A runs, and C is NEVER touched while its snapshot restores!
        assert_eq!(sim.probed_ids.first().copied(), Some(40502));
        assert!(!sim.probed_ids.contains(&40503));
        assert_eq!(sim.saved.workflow.quests[0].status, ChapterClearQuestStatus::Completed);
        assert_eq!(sim.saved.workflow.quests[1].status, ChapterClearQuestStatus::Completed);
        assert_eq!(sim.saved.workflow.quests[2].status, ChapterClearQuestStatus::Paused);
        assert_eq!(sim.saved.workflow.current_quest_id, Some(40503));
        assert!(sim.saved.awaiting_verification);
        assert_eq!(sim.saved.attempt_id.as_deref(), Some("att-C"));
        assert_eq!(sim.saved.prior.as_ref().map(|p| p.quest_id), Some(40503));

        // Round 2 #6: Retrying skipped quest from a `Stopped` queue restores `Stopped` (not `Paused`)!
        let mut stopped_behaviors = BTreeMap::new();
        stopped_behaviors.insert(40501, QuestBehavior::ZeroAp { phases: 1 });
        let mut stopped_sim = QueueSim::new(plans, stopped_behaviors, &HashSet::new(), false);
        stopped_sim.saved.workflow.quests[0].status = ChapterClearQuestStatus::Skipped;
        stopped_sim.saved.workflow.quests[0].skip_reason = Some(ChapterClearSkipReason::NotZeroAp);
        stopped_sim.saved.workflow.stage = ChapterClearStage::Stopped;
        stopped_sim.saved.workflow.message = "已停止章节清理".into();
        assert_eq!(prepare_retry_skipped(&mut stopped_sim.saved).unwrap(), 1);
        drive(&mut stopped_sim).await.unwrap();
        assert_eq!(stopped_sim.saved.workflow.quests[0].status, ChapterClearQuestStatus::Completed);
        assert_eq!(stopped_sim.saved.workflow.quests[1].status, ChapterClearQuestStatus::Pending);
        assert_eq!(stopped_sim.saved.workflow.stage, ChapterClearStage::Stopped);

        // Round 2 #5: Scheduler auto-resume under lock MUST refuse `Stopped` and pending manual confirmation!
        let mut stopped_guard = stopped_sim.saved.clone();
        assert!(prepare_auto_resume(&mut stopped_guard).is_err());
        assert_eq!(stopped_guard.workflow.stage, ChapterClearStage::Stopped);

        let mut special_guard = stopped_sim.saved.clone();
        special_guard.workflow.stage = ChapterClearStage::Paused;
        special_guard.pending_special_quest_id = Some(94071004);
        assert!(prepare_auto_resume(&mut special_guard).is_err());
        assert_eq!(special_guard.pending_special_quest_id, Some(94071004));
        assert!(special_guard.confirmed_special_quests.is_empty());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        /// P4 (Multi-chapter 0-AP FreeQueue safety & accounting invariants):
        /// Under arbitrary mixes of 0-AP, already-claimed, ledger-claimed, non-0-AP,
        /// locked, missing-chapter, and unreadable quests:
        /// 1. Zero non-0-AP or ineligible quest is ever entered.
        /// 2. Zero AP/SQ/apples/teapots/storm pods are spent.
        /// 3. `completed + skipped` and per-chapter `chapters` summaries always
        ///    reconcile identically with `quests` and `battle_runs == sum(completed_runs)`.
        #[test]
        fn prop_p4_free_queue_never_spends_and_preserves_counts_and_chapter_summaries(
            kinds in prop::collection::vec(0u8..7u8, 2..10),
            ignore_ledger in any::<bool>(),
        ) {
            let mut ch1_items = Vec::new();
            let mut ch2_items = Vec::new();
            let mut behaviors = BTreeMap::new();
            let mut ledger = HashSet::new();
            let split = kinds.len() / 2;

            for (i, &code) in kinds.iter().enumerate() {
                let is_ch1 = i < split;
                let qid = if is_ch1 { 30100 + i as u32 } else { 40500 + i as u32 };
                let title = format!("关{i}");
                let spot = format!("点{i}");
                if is_ch1 {
                    ch1_items.push((qid, title, spot));
                } else {
                    ch2_items.push((qid, title, spot));
                }
                match code {
                    0 => { behaviors.insert(qid, QuestBehavior::ZeroAp { phases: 1 }); }
                    1 => { behaviors.insert(qid, QuestBehavior::AlreadyClaimed); }
                    2 => {
                        ledger.insert(qid);
                        behaviors.insert(qid, QuestBehavior::ZeroAp { phases: 1 });
                    }
                    3 => { behaviors.insert(qid, QuestBehavior::NonZeroAp(21)); }
                    4 => { behaviors.insert(qid, QuestBehavior::Locked); }
                    5 => { behaviors.insert(qid, QuestBehavior::ChapterMissing); }
                    _ => { behaviors.insert(qid, QuestBehavior::UncertainAp); }
                }
            }

            let to_plan = |cid: u32, name: &str, list: Vec<(u32, String, String)>| ChapterClearPlan {
                chapter_id: cid,
                chapter_name: name.into(),
                quests: list
                    .into_iter()
                    .map(|(id, title, spot)| ChapterClearQuest {
                        clear_dependencies: Vec::new(),
                        quest_id: id,
                        name: title,
                        spot,
                        phase_count: Some(3),
                        reward_count: Some(1),
                        recommend_lv: None,
                        no_battle: false,
                        no_continue: false,
                        battle_intel: None,
                    })
                    .collect(),
            };
            let mut plans = Vec::new();
            if !ch1_items.is_empty() {
                plans.push(to_plan(301, "第2部 第1章", ch1_items));
            }
            if !ch2_items.is_empty() {
                plans.push(to_plan(405, "奏章Ⅳ", ch2_items));
            }

            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let mut sim = QueueSim::new(plans, behaviors.clone(), &ledger, ignore_ledger);
            rt.block_on(drive(&mut sim)).unwrap();

            let wf = &sim.saved.workflow;
            // Invariant 1 & 2: zero spending, and never entered any non-ZeroAp quest.
            prop_assert_eq!((sim.ap, sim.quartz, sim.apples, sim.teapots, sim.storm_pods), (140, 50, 10, 5, 9));
            for qid in &sim.entered_ids {
                let is_zero_ap = matches!(behaviors.get(qid), Some(QuestBehavior::ZeroAp { .. }));
                prop_assert!(is_zero_ap, "entered non-zero-AP quest {}", qid);
            }
            // Invariant 3: counts and chapter summaries strictly reconcile.
            let actual_completed = wf.quests.iter().filter(|q| q.status == ChapterClearQuestStatus::Completed).count();
            let actual_skipped = wf.quests.iter().filter(|q| q.status == ChapterClearQuestStatus::Skipped).count();
            let actual_running = wf.quests.iter().filter(|q| q.status == ChapterClearQuestStatus::Running).count();
            let sum_runs: u32 = wf.quests.iter().map(|q| q.completed_runs).sum();
            prop_assert_eq!(wf.completed_quests, actual_completed);
            prop_assert_eq!(wf.skipped_quests, actual_skipped);
            prop_assert_eq!(wf.total_quests, wf.quests.len());
            prop_assert_eq!(wf.battle_runs, sum_runs);
            prop_assert_eq!(wf.battle_runs, sim.battle_calls);
            prop_assert!(actual_running <= 1);
            let sum_ch_total: usize = wf.chapters.iter().map(|c| c.total_quests).sum();
            let sum_ch_completed: usize = wf.chapters.iter().map(|c| c.completed_quests).sum();
            let sum_ch_skipped: usize = wf.chapters.iter().map(|c| c.skipped_quests).sum();
            prop_assert_eq!(sum_ch_total, wf.total_quests);
            prop_assert_eq!(sum_ch_completed, wf.completed_quests);
            prop_assert_eq!(sum_ch_skipped, wf.skipped_quests);
            if wf.stage == ChapterClearStage::Completed {
                prop_assert!(wf.quests.iter().all(|q| q.status.done()));
            }
        }
    }

    #[test]
    fn free_queue_fast_skips_terminal_cleared_chapters_and_advances_to_uncleared() {
        let plans = vec![
            mk_plan(
                301,
                "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅",
                &[(30101, "中俄罗斯高地", "锚点"), (30102, "兽镇", "雅嘎·斯摩棱斯克")],
            ),
            mk_plan(
                302,
                "Lostbelt No.2 无间冰焰世纪 诸神黄昏",
                &[(30201, "无尽雪原", "第67号集落")],
            ),
            mk_plan(
                305,
                "Lostbelt No.5 神代巨神海洋 亚特兰蒂斯",
                &[(30501, "神殿遗迹", "赫卡忒神殿")],
            ),
        ];
        let mut behaviors = BTreeMap::new();
        behaviors.insert(30101, QuestBehavior::ChapterAlreadyCleared);
        behaviors.insert(30102, QuestBehavior::ChapterAlreadyCleared);
        behaviors.insert(30201, QuestBehavior::ChapterAlreadyCleared);
        behaviors.insert(30501, QuestBehavior::ZeroAp { phases: 1 });

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut sim = QueueSim::new(plans, behaviors, &HashSet::new(), false);
        rt.block_on(drive(&mut sim)).unwrap();

        let wf = &sim.saved.workflow;
        assert_eq!(wf.stage, ChapterClearStage::Completed);
        assert_eq!(wf.completed_quests, 1);
        assert_eq!(wf.skipped_quests, 3);
        // Each cleared chapter was probed ONLY ONCE on Terminal (not per-quest!)
        assert_eq!(sim.probed_ids, vec![30101, 30201, 30501, 30501]);
        assert_eq!(sim.entered_ids, vec![30501]);
        // Only the battle-verified quest writes to permanent ledger; Terminal-skipped
        // chapters stay dynamically verifiable on future runs.
        assert_eq!(sim.recorded_claimed, vec![30501]);
        assert_eq!(wf.chapters[0].status, ChapterClearQuestStatus::Skipped);
        assert_eq!(wf.chapters[0].skipped_claimed, 2);
        assert_eq!(wf.chapters[1].status, ChapterClearQuestStatus::Skipped);
        assert_eq!(wf.chapters[1].skipped_claimed, 1);
        assert_eq!(wf.chapters[2].status, ChapterClearQuestStatus::Completed);
        assert_eq!(wf.chapters[2].completed_quests, 1);
    }

    #[test]
    fn single_chapter_free_mode_also_fast_skips_terminal_cleared_chapter() {
        let project = crate::commands::projects::new_project("通刷队".into(), false, Default::default());
        let config = RunConfig::from_project(&project);
        let plan = mk_plan(
            301,
            "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅",
            &[(30101, "中俄罗斯高地", "锚点"), (30102, "兽镇", "雅嘎·斯摩棱斯克")],
        );
        let mut behaviors = BTreeMap::new();
        behaviors.insert(30101, QuestBehavior::ChapterAlreadyCleared);
        behaviors.insert(30102, QuestBehavior::ChapterAlreadyCleared);
        let mut sim = QueueSim {
            saved: new_saved(config, plan, Some("127.0.0.1:5555".into())),
            behaviors,
            progress: BTreeMap::new(),
            recorded_claimed: Vec::new(),
            probed_ids: Vec::new(),
            entered_ids: Vec::new(),
            battle_calls: 0,
            ap: 140,
            quartz: 50,
            apples: 10,
            teapots: 5,
            storm_pods: 9,
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(drive(&mut sim)).unwrap();

        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.skipped_quests, 2);
        assert_eq!(sim.probed_ids, vec![30101]);
        assert!(sim.entered_ids.is_empty());
        assert!(sim.recorded_claimed.is_empty());
    }

    #[test]
    fn terminal_chapter_already_cleared_never_writes_permanent_ledger_even_after_partial_runs() {
        let plans = vec![mk_plan(
            301,
            "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅",
            &[(30101, "中俄罗斯高地", "锚点"), (30102, "兽镇", "雅嘎·斯摩棱斯克")],
        )];
        let mut behaviors = BTreeMap::new();
        behaviors.insert(30101, QuestBehavior::ChapterAlreadyCleared);
        behaviors.insert(30102, QuestBehavior::ChapterAlreadyCleared);
        let mut sim = QueueSim::new(plans, behaviors, &HashSet::new(), false);
        // Simulate an interrupted 3-phase quest where 1 run already completed earlier,
        // then resumed from Terminal and received ChapterAlreadyCleared.
        sim.saved.workflow.quests[0].completed_runs = 1;
        sim.saved.workflow.battle_runs = 1;
        sim.saved.workflow.current_quest_id = Some(30101);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(drive(&mut sim)).unwrap();

        assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
        assert_eq!(sim.saved.workflow.quests[0].status, ChapterClearQuestStatus::Completed);
        assert_eq!(sim.saved.workflow.quests[1].status, ChapterClearQuestStatus::Skipped);
        // Hard ledger boundary: Terminal banner skip MUST NEVER write to permanent ledger.
        assert!(
            sim.recorded_claimed.is_empty(),
            "Terminal-level skip must never pollute permanent claimed ledger: {:?}",
            sim.recorded_claimed
        );
    }

    #[test]
    fn terminal_banner_badges_deserialization_rejects_missing_badges_field() {
        let missing: Result<crate::screen::TerminalBannerBadges, _> =
            serde_json::from_value(serde_json::json!({}));
        assert!(
            missing.is_err(),
            "missing `badges` field must error instead of silently defaulting to empty"
        );
        let valid: crate::screen::TerminalBannerBadges =
            serde_json::from_value(serde_json::json!({ "badges": [] })).unwrap();
        assert!(valid.badges.is_empty());
    }

    #[test]
    fn single_battle_config_enables_skill_retry_and_zero_spending_for_unattended_clear() {
        let project =
            crate::commands::projects::new_project("首通队伍".into(), false, Default::default());
        let mut base = crate::runner::RunConfig::from_project(&project);
        base.verify_skill_activation = false;
        base.use_teapot = true;
        base.use_storm_pod = true;
        base.repeat_mission = true;
        let single = super::super::workflow::single_battle_config(&base);
        assert!(single.chapter_clear);
        assert!(!single.story_clear);
        assert!(
            single.verify_skill_activation,
            "unattended chapter clearing must enable single-tap retry on dropped Turn-1 skill taps"
        );
        assert!(!single.use_teapot);
        assert!(!single.use_storm_pod);
        assert!(!single.repeat_mission);
        assert!(single.ap_recovery_items.is_empty());
        assert_eq!(single.max_mission_runs, Some(1));
        assert!(!single.story_free_prebattle_support);
    }

    #[test]
    fn story_phase_route_support_modal_survives_prebattle_story_verifies_receipt_and_resets_after_battle() {
        use super::super::story_phase::{StoryPhaseAction, StoryPhaseObservation, StoryPhaseRoute};
        use crate::runner::{
            chapter_has_verified_free_prebattle_support, story_prebattle_support_modal_decision,
            PrebattleSupportSelectionState,
        };
        use crate::screen::{Point, Screen};
        assert!(chapter_has_verified_free_prebattle_support(9145));
        assert!(!chapter_has_verified_free_prebattle_support(9136));
        assert!(!chapter_has_verified_free_prebattle_support(0));

        let mk = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
            text: text.into(),
            ocr_confidence: 0.98,
            region: crate::screen::NormRect {
                x,
                y,
                w: 0.10,
                h: 0.05,
            },
        };
        let list_frags = vec![
            mk("支援请求", 0.44, 0.12),
            mk("推荐", 0.28, 0.42),
            mk("决定", 0.64, 0.80),
        ];
        let confirm_frags = vec![
            mk("是否发动支援请求？", 0.35, 0.40),
            mk("取消", 0.30, 0.78),
            mk("是", 0.65, 0.78),
        ];

        // 1) Pre-battle story skip -> support modal -> confirm -> battle -> post-battle lock.
        let mut route = StoryPhaseRoute::for_chapter(true);
        let story_obs = StoryPhaseObservation {
            screen: Screen::InterludeStory,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: Some(Point::new(0.92, 0.08)),
            story_skip_yes: None,
            completion_tap: None,
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: false,
        };
        assert!(matches!(route.next(&story_obs), StoryPhaseAction::Tap { .. }));
        assert!(
            route.allow_prebattle_support_modal(),
            "pre-battle cutscene must still allow pre-battle support modal before battle"
        );
        let d1 = story_prebattle_support_modal_decision(&list_frags, route.support_modal_context())
            .unwrap();
        assert!(matches!(
            route.advance_support_modal(d1),
            StoryPhaseAction::Tap { .. }
        ));
        assert!(matches!(
            route.support_modal_context().selection_state,
            PrebattleSupportSelectionState::SelectionSent {
                select_attempts: 1,
                ..
            }
        ));
        let d2 =
            story_prebattle_support_modal_decision(&confirm_frags, route.support_modal_context())
                .unwrap();
        assert!(matches!(
            route.advance_support_modal(d2),
            StoryPhaseAction::Tap { .. }
        ));
        assert_eq!(
            route.support_modal_context().selection_state,
            PrebattleSupportSelectionState::SelectionVerified
        );
        // Once battle completes, support modal is locked out and state is reset.
        route.mark_battle_completed();
        assert!(!route.allow_prebattle_support_modal());
        assert_eq!(
            route.support_modal_context().selection_state,
            PrebattleSupportSelectionState::Idle
        );

        // 2) Dropped selection tap in StoryPhaseRoute retries once then pauses (zero confirm taps,
        // and never marks activity_seen/completion_seen).
        let mut dropped = StoryPhaseRoute::for_chapter(true);
        let s1 =
            story_prebattle_support_modal_decision(&list_frags, dropped.support_modal_context())
                .unwrap();
        assert!(matches!(
            dropped.advance_support_modal(s1),
            StoryPhaseAction::Tap { point, .. } if point.x < 0.45
        ));
        let s2 =
            story_prebattle_support_modal_decision(&list_frags, dropped.support_modal_context())
                .unwrap();
        assert!(matches!(
            dropped.advance_support_modal(s2),
            StoryPhaseAction::Tap { point, .. } if point.x < 0.45
        ));
        let s3 =
            story_prebattle_support_modal_decision(&list_frags, dropped.support_modal_context())
                .unwrap();
        assert!(matches!(
            dropped.advance_support_modal(s3),
            StoryPhaseAction::Pause(_)
        ));
        assert!(!dropped.activity_seen());

        // 3) Stuck confirm popup caps at 4 taps and pauses cleanly.
        let mut stuck = StoryPhaseRoute::for_chapter(true);
        let p1 = story_prebattle_support_modal_decision(&list_frags, stuck.support_modal_context())
            .unwrap();
        assert!(matches!(
            stuck.advance_support_modal(p1),
            StoryPhaseAction::Tap { .. }
        ));
        for _ in 0..3 {
            let dc = story_prebattle_support_modal_decision(
                &confirm_frags,
                stuck.support_modal_context(),
            )
            .unwrap();
            assert!(matches!(
                stuck.advance_support_modal(dc),
                StoryPhaseAction::Tap { .. }
            ));
        }
        let dc_cap =
            story_prebattle_support_modal_decision(&confirm_frags, stuck.support_modal_context())
                .unwrap();
        assert!(matches!(
            stuck.advance_support_modal(dc_cap),
            StoryPhaseAction::Pause(_)
        ));
        assert!(!stuck.activity_seen());

        // 4) B2-1 StoryPhaseRoute path: confirm button confidence jitter (0.887 -> 0.929)
        //    must NEVER forge a selection receipt or tap right-side `决定`.
        let mk_conf = |text: &str, x: f64, y: f64, conf: f64| crate::screen::OcrFragment {
            text: text.into(),
            ocr_confidence: conf,
            region: crate::screen::NormRect {
                x,
                y,
                w: 0.10,
                h: 0.05,
            },
        };
        let jitter_before = vec![
            mk_conf("支援请求", 0.44, 0.12, 0.98),
            mk_conf("推荐", 0.28, 0.42, 0.96),
            mk_conf("决定", 0.64, 0.80, 0.887),
        ];
        let jitter_after = vec![
            mk_conf("支援请求", 0.44, 0.12, 0.98),
            mk_conf("推荐", 0.28, 0.42, 0.96),
            mk_conf("决定", 0.64, 0.80, 0.929),
        ];
        let mut jitter_route = StoryPhaseRoute::for_chapter(true);
        let j1 =
            story_prebattle_support_modal_decision(&jitter_before, jitter_route.support_modal_context())
                .unwrap();
        assert!(matches!(
            jitter_route.advance_support_modal(j1),
            StoryPhaseAction::Tap { point, .. } if point.x < 0.45
        ));
        let j2 =
            story_prebattle_support_modal_decision(&jitter_after, jitter_route.support_modal_context())
                .unwrap();
        assert!(matches!(
            jitter_route.advance_support_modal(j2),
            StoryPhaseAction::Tap { point, .. } if point.x < 0.45
        ));
        let j3 =
            story_prebattle_support_modal_decision(&jitter_after, jitter_route.support_modal_context())
                .unwrap();
        assert!(matches!(
            jitter_route.advance_support_modal(j3),
            StoryPhaseAction::Pause(_)
        ));
    }

    #[test]
    fn safe_modal_dismiss_never_marks_completion_or_blocks_prebattle_support() {
        use super::super::story_phase::{StoryPhaseAction, StoryPhaseObservation, StoryPhaseRoute};
        use crate::screen::{Point, Screen};

        let mut route = StoryPhaseRoute::for_chapter(true);
        let notice_obs = StoryPhaseObservation {
            screen: Screen::Unknown,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: None,
            safe_modal_dismiss: Some(Point::new(0.50, 0.80)),
            reward_continue_only: None,
            list_visible: false,
        };
        assert_eq!(
            route.next(&notice_obs),
            StoryPhaseAction::Tap {
                point: Point::new(0.50, 0.80),
                message: "关闭安全提示弹窗",
            }
        );
        assert!(
            !route.activity_seen(),
            "dismissing an ordinary safe notice must never mark completion_seen/activity_seen"
        );
        assert!(
            route.allow_prebattle_support_modal(),
            "dismissing an ordinary safe notice must never disable pre-battle support modal handling"
        );

        let list_obs = StoryPhaseObservation {
            screen: Screen::InterludeList,
            defeat_prompt: false,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: None,
            safe_modal_dismiss: None,
            reward_continue_only: None,
            list_visible: true,
        };
        assert_eq!(
            route.next(&list_obs),
            StoryPhaseAction::Wait("等待剧情关卡打开"),
            "seeing list immediately after a safe notice must NOT prematurely settle as completed"
        );
    }
}

mod chaos_l1;

#[cfg(test)]
#[path = "../../../automation_sim/mod.rs"]
mod automation_sim;

#[test]
fn undated_quest_delta_invalidates_preflight_until_the_next_trusted_replacement() {
    use crate::chaldea_account::{AccountCatalog, AccountStore, ImportMetadata};
    let dir = tempfile::tempdir().unwrap();
    let store = AccountStore::new(dir.path().into());
    let catalog = AccountCatalog::default();
    let full = r#"{"cache":{"replaced":{"userGame":[{"userId":1}],"userQuest":[{"questId":101,"clearNum":1}]}}}"#;
    let delta = r#"{"cache":{"updated":{"userGame":[{"userId":1}],"userQuest":[{"questId":102,"clearNum":0}]}}}"#;
    let other = r#"{"cache":{"updated":{"userGame":[{"userId":1}]}}}"#;
    let import = |raw, time: u64, trusted| {
        let metadata = ImportMetadata {
            capture_id: time.to_string(),
            captured_at: time,
        };
        store
            .import_with_source(raw, crate::Server::Cn, &catalog, |_, _| {
                Ok(Some((metadata, trusted)))
            })
            .unwrap()
            .unwrap();
        store.snapshot().unwrap().unwrap()
    };
    let main = HashSet::from([101, 102]);
    for (raw, time, trusted, complete_at) in [
        (full, 10, true, Some(10)),
        (delta, 11, false, None),
        (other, 12, true, None),
        (delta, 13, true, None),
        (full, 14, true, Some(14)),
    ] {
        let snapshot = import(raw, time, trusted);
        let quests = snapshot
            .sections
            .iter()
            .find(|s| s.name == "userQuest")
            .unwrap();
        assert!(quests.complete);
        assert_eq!(quests.complete_captured_at, complete_at);
        assert_eq!(quests.trusted_timestamp, complete_at.is_some());
        let disk: serde_json::Value =
            read_json_or_default(&dir.path().join("chaldea-account.json"), "快照").unwrap();
        let table = &disk["tables"]["userQuest"];
        assert_eq!(table["completeTrusted"], complete_at.is_some());
        assert_eq!(table["lastCompleteAt"].as_u64(), complete_at);
        assert_eq!(
            table["lastCompleteRevision"].as_u64(),
            complete_at.map(|_| snapshot.revision)
        );
        let mut workflow = Simulation::new(1).saved.workflow;
        workflow.quests[0].clear_dependencies = vec![102];
        super::predict_locked(&mut workflow, &snapshot, &main, 15);
        assert_eq!(
            workflow.quests[0].status,
            if complete_at.is_some() {
                ChapterClearQuestStatus::Skipped
            } else {
                ChapterClearQuestStatus::Pending
            }
        );
    }
}

#[test]
fn legacy_quest_delta_time_never_skips_live_verification() {
    use crate::chaldea_account::{AccountCatalog, AccountStore, ImportMetadata};
    let dir = tempfile::tempdir().unwrap();
    let store = AccountStore::new(dir.path().into());
    store.import_snapshot(
        r#"{"cache":{"replaced":{"userGame":[{"userId":1}],"userQuest":[{"questId":101,"clearNum":1}]}}}"#,
        crate::Server::Cn,
        ImportMetadata { capture_id: "legacy".into(), captured_at: 100 },
        &AccountCatalog::default(),
    ).unwrap();
    let file = dir.path().join("chaldea-account.json");
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let table = saved["tables"]["userQuest"].as_object_mut().unwrap();
    for field in ["lastCompleteAt", "completeTrusted", "lastCompleteRevision"] {
        table.remove(field);
    }
    std::fs::write(file, serde_json::to_vec(&saved).unwrap()).unwrap();
    let snapshot = store.snapshot().unwrap().unwrap();
    let mut workflow = Simulation::new(1).saved.workflow;
    workflow.quests[0].clear_dependencies = vec![102];
    super::predict_locked(&mut workflow, &snapshot, &HashSet::from([101, 102]), 101);
    assert_eq!(workflow.quests[0].status, ChapterClearQuestStatus::Pending);
    assert_eq!(workflow.skipped_quests, 0);
}

#[test]
fn fresh_complete_story_evidence_predicts_only_locked_free_quests_and_retry_reopens() {
    use crate::chaldea_account::{AccountCatalog, AccountStore, ImportMetadata};
    let dir = tempfile::tempdir().unwrap();
    let now = 200_000_000;
    let snapshot = AccountStore::new(dir.path().into()).import_snapshot(
        r#"{"cache":{"replaced":{"userGame":[{"userId":1}],"userQuest":[{"questId":101,"clearNum":1},{"questId":102,"clearNum":0}]}}}"#,
        crate::Server::Cn,
        ImportMetadata { capture_id: "test".into(), captured_at: now - 86_400_000 },
        &AccountCatalog::default(),
    ).unwrap();
    let main = HashSet::from([101, 102]);
    let mut saved = Simulation::new(3).saved;
    saved.workflow.quests[0].clear_dependencies = vec![101];
    saved.workflow.quests[1].clear_dependencies = vec![102];
    saved.workflow.quests[2].clear_dependencies = vec![93040402];
    for case in 0..5 {
        let mut sample = snapshot.clone();
        match case {
            0 => sample.server = crate::Server::Jp,
            1 => {
                sample
                    .sections
                    .iter_mut()
                    .find(|s| s.name == "userQuest")
                    .unwrap()
                    .complete = false
            }
            2 => sample.quests[0].quest_id = 999,
            3 => {
                sample
                    .sections
                    .iter_mut()
                    .find(|s| s.name == "userQuest")
                    .unwrap()
                    .complete_captured_at = Some(1)
            }
            _ => {}
        }
        super::predict_locked(
            &mut saved.workflow,
            &sample,
            &main,
            now + u64::from(case == 4),
        );
        assert_eq!(saved.workflow.skipped_quests, 0);
    }
    let store = AccountStore::new(dir.path().into());
    let delta = store.import_snapshot(
        r#"{"cache":{"updated":{"userGame":[{"userId":1}],"userQuest":[{"questId":102,"clearNum":0}]}}}"#,
        crate::Server::Cn,
        ImportMetadata { capture_id: "delta".into(), captured_at: now },
        &AccountCatalog::default(),
    ).unwrap();
    assert_eq!(
        delta
            .sections
            .iter()
            .find(|s| s.name == "userQuest")
            .unwrap()
            .complete_captured_at,
        Some(now - 86_400_000)
    );
    super::predict_locked(&mut saved.workflow, &delta, &main, now + 1);
    assert_eq!(saved.workflow.skipped_quests, 0);
    let manual_dir = tempfile::tempdir().unwrap();
    let manual_store = AccountStore::new(manual_dir.path().into());
    let manual = crate::packet_capture::manual_import::parse(
        r#"{"cache":{"replaced":{"userGame":[{"userId":1}],"userQuest":[{"questId":101,"clearNum":1},{"questId":102,"clearNum":0}]}}}"#,
        crate::Server::Cn,
    ).unwrap().commit(&manual_store, &crate::packet_capture::HistoryStore::new(manual_dir.path().join("history")), &AccountCatalog::default(), None, now).unwrap().snapshot.unwrap();
    assert!(!manual.source.captured_at_trusted);
    super::predict_locked(&mut saved.workflow, &manual, &main, now);
    assert_eq!(saved.workflow.skipped_quests, 0);
    let after_delta = manual_store.import_snapshot(
        r#"{"cache":{"updated":{"userGame":[{"userId":1}],"userQuest":[{"questId":102,"clearNum":0}]}}}"#,
        crate::Server::Cn,
        ImportMetadata { capture_id: "new".into(), captured_at: now + 1 },
        &AccountCatalog::default(),
    ).unwrap();
    assert!(after_delta.source.captured_at_trusted);
    let reloaded = manual_store.snapshot().unwrap().unwrap();
    assert!(reloaded
        .sections
        .iter()
        .find(|s| s.name == "userQuest")
        .unwrap()
        .complete_captured_at
        .is_none());
    super::predict_locked(&mut saved.workflow, &reloaded, &main, now + 1);
    assert_eq!(saved.workflow.skipped_quests, 0);
    super::predict_locked(&mut saved.workflow, &snapshot, &main, now);
    assert_eq!(saved.workflow.skipped_quests, 1);
    assert_eq!(
        saved.workflow.quests[1].skip_reason,
        Some(ChapterClearSkipReason::Locked)
    );
    assert!(saved.workflow.quests[1].message.contains("本地账号快照"));
    saved.workflow.stage = ChapterClearStage::Completed;
    assert_eq!(prepare_retry_skipped(&mut saved).unwrap(), 1);
    assert_eq!(
        saved.workflow.quests[1].status,
        ChapterClearQuestStatus::Pending
    );
    assert_eq!(saved.workflow.quests[1].skip_reason, None);
}

#[test]
fn offline_cancel_removes_only_unfinished_work_and_attempt_across_restarts() {
    for stage in [
        ChapterClearStage::Paused,
        ChapterClearStage::Interrupted,
        ChapterClearStage::Stopped,
    ] {
        let sim = Simulation::new(1);
        let file = sim.disk.path().join("chapter-clear-workflow.json");
        let attempt = file.with_file_name("chapter-clear-attempt.json");
        let ledger = file.with_file_name("chapter-clear-claimed.json");
        let mut saved = sim.saved;
        saved.workflow.stage = stage;
        let id = saved.workflow.id.clone();
        write_json_atomic(&file, &Some(&saved), "test").unwrap();
        std::fs::write(&attempt, "attempt").unwrap();
        std::fs::write(&ledger, "keep").unwrap();
        let mut state = super::Control {
            current: Some(saved),
            ..Default::default()
        };
        assert!(super::discard_saved(&mut state, Some("outdated"), &file).is_err());
        state.working = true;
        assert!(super::discard_saved(&mut state, Some(&id), &file).is_err());
        state.working = false;
        super::discard_saved(&mut state, Some(&id), &file).unwrap();
        assert!(state.current.is_none() && !attempt.exists());
        assert!(read_json_or_default::<Option<Saved>>(&file, "test")
            .unwrap()
            .is_none());
        assert_eq!(std::fs::read_to_string(ledger).unwrap(), "keep");
    }
}

#[test]
fn missing_support_options_wait_then_pause_without_a_tap() {
    use super::story_phase::{StoryPhaseAction, StoryPhaseRoute};
    for title in ["支援请求", "援护请求"] {
        let mut route = StoryPhaseRoute::for_chapter(false);
        let rows = [crate::screen::OcrFragment {
            text: title.into(),
            ocr_confidence: 0.98,
            region: crate::screen::NormRect {
                x: 0.4,
                y: 0.12,
                w: 0.16,
                h: 0.04,
            },
        }];
        for poll in 1..=3 {
            let decision = crate::runner::story_prebattle_support_modal_decision(
                &rows,
                route.support_modal_context(),
            )
            .unwrap();
            let action = route.advance_support_modal(decision);
            if poll < 3 {
                assert!(matches!(action, StoryPhaseAction::Wait(_)));
            } else {
                assert!(matches!(action, StoryPhaseAction::Pause(msg) if msg.contains("援护请求")));
            }
        }
    }
}

#[test]
fn standalone_chapter_webhooks_only_cover_uncancelled_terminal_stages() {
    use super::runtime::standalone_notification;
    use std::sync::atomic::Ordering;
    use ChapterClearStage::*;
    let mut state = super::Control {
        current: Some(Simulation::new(2).saved),
        ..Default::default()
    };
    for (stage, event) in [
        (Paused, "chapter_clear_paused"),
        (WaitingAp, "chapter_clear_waiting_ap"),
        (Completed, "chapter_clear_completed"),
    ] {
        let workflow = &mut state.current.as_mut().unwrap().workflow;
        workflow.stage = stage;
        workflow.completed_quests = 2;
        workflow.battle_runs = 5;
        workflow.message = "等待确认".into();
        let (actual, _, message) = standalone_notification(&state, false).unwrap();
        assert_eq!(actual, event);
        assert!(message.contains("奏章Ⅲ"));
        if stage == Completed {
            assert!(message.contains("2 关") && message.contains("5 场"));
        } else if stage == WaitingAp {
            assert!(message.contains("等待自然回体"));
        } else {
            assert!(message.contains("等待确认"));
        }
        state.scheduler_binding = Some(("scheduler".into(), Default::default()));
        assert!(standalone_notification(&state, false).is_none());
        state.scheduler_binding = None;
        state.cancel.store(true, Ordering::Relaxed);
        assert!(standalone_notification(&state, false).is_none());
        state.cancel.store(false, Ordering::Relaxed);
    }
    for stage in [
        Scanning,
        Entering,
        Battling,
        Verifying,
        Stopped,
        Interrupted,
    ] {
        state.current.as_mut().unwrap().workflow.stage = stage;
        assert!(standalone_notification(&state, false).is_none());
    }
}

#[tokio::test]
async fn stopping_only_the_child_saves_a_resumable_pause_without_notifying() {
    let mut sim = Simulation::new(1);
    sim.fail_battle = true;
    sim.cancel_child = true;
    sim.execute().await;
    assert!(!sim.cancelled && sim.paused_by_manual_stop);
    sim.reload();
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    let state = super::Control {
        current: Some(sim.saved.clone()),
        ..Default::default()
    };
    assert!(super::runtime::standalone_notification(&state, sim.paused_by_manual_stop).is_none());
    // A fresh launch has no suppression flag.
    assert!(super::runtime::standalone_notification(&state, false).is_some());
    sim.fail_battle = false;
    sim.cancel_child = false;
    sim.resume();
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Completed);
}

#[test]
fn chapter_alert_does_not_forward_subprocess_arguments_or_external_drives() {
    let mut state = super::Control {
        current: Some(Simulation::new(1).saved),
        ..Default::default()
    };
    for error in [
        "Command '['adb', '-s', 'USB_XY7', 'shell']' timed out after 10 seconds",
        "打不开 /Volumes/Backup Drive/私人目录/scene.png",
        "未知错误：['--serial', 'USB_XY7'] /mnt/external/scene.png",
    ] {
        let wf = &mut state.current.as_mut().unwrap().workflow;
        wf.stage = ChapterClearStage::Paused;
        wf.message = error.into();
        let (event, title, message) =
            super::runtime::standalone_notification(&state, false).unwrap();
        let payload = crate::webhook::build_webhook_payload(event, title, &message).to_string();
        assert!(payload.contains("推图已暂停"));
        for secret in ["USB_XY7", "Volumes", "私人目录", "scene.png", "--serial"] {
            assert!(!payload.contains(secret), "{payload}");
        }
        assert_eq!(state.current.as_ref().unwrap().workflow.message, error);
    }
}

#[tokio::test]
async fn scheduled_child_stop_is_visible_only_to_its_dispatch_and_clears_on_resume() {
    use super::{ChapterClearWorkflowStore, ChapterDispatch};
    use crate::sync_util::MutexExt;
    let mut sim = Simulation::new(1);
    sim.fail_battle = true;
    sim.cancel_child = true;
    sim.execute().await;
    assert_eq!(sim.saved.workflow.stage, ChapterClearStage::Paused);
    let store = ChapterClearWorkflowStore::default();
    let id = sim.saved.workflow.id.clone();
    let scheduler = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut state = store.0.lock_or_recover();
        state.scheduler_binding = Some((id.clone(), scheduler.clone()));
        state.current = Some(sim.saved.clone());
        state.working = true;
        assert!(super::runtime::finish_launch(&mut state, sim.paused_by_manual_stop).is_none());
    }
    assert!(store.stopped_manually(&id, &scheduler));
    assert!(!store.stopped_manually("other", &scheduler));
    assert!(!store.stopped_manually(&id, &Default::default()));
    let dir = tempfile::tempdir().unwrap();
    let dispatch = ChapterDispatch {
        cancel: scheduler.clone(),
        serial: sim.saved.serial.clone(),
        revision: 1,
        own_id: Some(id.clone()),
        peer_id: None,
    };
    {
        let mut state = store.0.lock_or_recover();
        state
            .begin_bound(
                sim.saved,
                &dir.path().join("resume.json"),
                Some(&dispatch),
                true,
            )
            .unwrap();
        state.working = false;
    }
    assert!(!store.stopped_manually(&id, &scheduler));
}

#[test]
fn scheduled_dock_stop_before_battle_is_manual_but_device_changes_are_not() {
    use super::ChapterClearWorkflowStore;
    use crate::sync_util::MutexExt;
    use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

    let store = ChapterClearWorkflowStore::default();
    let scheduler = Arc::new(AtomicBool::new(false));
    let mut saved = Simulation::new(1).saved;
    let id = saved.workflow.id.clone();
    {
        let mut state = store.0.lock_or_recover();
        state.scheduler_binding = Some((id.clone(), scheduler.clone()));
        state.working = true;
        state.cancel.store(true, Ordering::Release);
        saved.mark_stopped();
        state.current = Some(saved.clone());
        // No battle callback has run at the time of this explicit dock stop.
        assert!(super::runtime::finish_launch(&mut state, false).is_none());
    }
    assert!(store.stopped_manually(&id, &scheduler));
    {
        let mut state = store.0.lock_or_recover();
        state.working = true;
        super::workflow::pause(&mut saved, super::DEVICE_CHANGED.into());
        state.current = Some(saved);
        // A device change also cancels the child, but remains a safety pause.
        assert!(super::runtime::finish_launch(&mut state, true).is_none());
    }
    assert!(!store.stopped_manually(&id, &scheduler));
}

#[test]
fn story_safety_documentation_links_executable_regressions() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    let ledger = read("docs/bug-invariants.md");
    let battle = read("docs/state-machines/battle-automation.md");
    let chapter = read("docs/state-machines/chapter-navigation.md");
    let workflow = "src-tauri/src/commands/automation/cn_chapter_clear/tests.rs";
    let navigation = "src-tauri/src/commands/automation/cn_chapter/tests.rs";
    for (machine, file, regression) in [
        (&battle, "sidecar/cv-code/tests/test_cv_screen_detection.py", "test_cn_apple_slider_over_battle_requires_the_same_foreground_item"),
        (&battle, "src-tauri/src/runner/click_firewall/network_retry_tests.rs", "apple_slider_real_cn_frames_reject_battle_quartz_and_other_fruit_at_both_sizes"),
        (&battle, "src-tauri/src/screen/operations.rs", "apple_slider_detection_preserves_item_identity_and_rejects_missing_screen"),
        (&chapter, workflow, "apple_stop_binding_tracks_only_the_live_battle_and_workflow"),
        (&chapter, workflow, "unknown_ap_from_map_pauses_without_scrolling_or_completing"),
        (&chapter, workflow, "unread_ap_confirmation_is_bound_to_one_pause_and_one_phase"),
        (&chapter, workflow, "unread_ap_rechecks_both_live_frames_without_navigating_or_tapping_on_change"),
        (&chapter, workflow, "unread_ap_cost_evidence_vetoes_offer_and_both_live_frames"),
        (&chapter, workflow, "unread_ap_zero_ceiling_requires_an_explicit_zero_at_every_step"),
        (&chapter, workflow, "unread_ap_rejects_duplicate_catalog_successors_in_both_modes"),
        (&chapter, workflow, "quick_special_quest_precedes_unread_ap_and_does_not_consume_it"),
        (&chapter, navigation, "globe_next_unstable_hud_waits_for_fresh_marker_and_never_reuses_fallback"),
        (&chapter, navigation, "ordinary_map_fallback_requires_the_same_fresh_marker"),
        (&chapter, "sidecar/cv-code/tests/test_cn_story_quest.py", "test_broken_tens_cannot_authorize_weak_leading_digit"),
        (&chapter, "sidecar/cv-code/tests/test_cn_story_quest.py", "test_standalone_item_multiplier_in_price_retry_vetoes_paid_quote"),
        (&chapter, "sidecar/cv-code/tests/test_cn_story_quest.py", "test_story_row_exports_cost_vetoes_for_manual_confirmation"),
        (&chapter, "sidecar/cv-code/tests/test_cn_story_quest.py", "test_dim_free_label_without_infinity_excludes_paid_story_quote"),
        (&chapter, navigation, "globe_next_descends_once_and_uses_only_the_child_marker_after_loading"),
        (&chapter, "sidecar/cv-code/tests/test_cn_story_quest.py", "test_explicit_paid_story_price_on_dim_card"),
        (&battle, "src-tauri/src/commands/automation/cn_chapter_clear/runtime/story_port.rs", "unread_ap_live_modal_vetoes_submission_before_any_tap"),
        (&chapter, navigation, "unknown_ap_on_last_page_is_returned_before_exhaustion"),
        (&chapter, navigation, "unknown_ap_before_a_free_quest_page_is_never_scrolled_past"),
        (&chapter, navigation, "real_main_interlude_screen_with_empty_header_is_recognized_and_routes_dubai_and_tunguska"),
        (&chapter, navigation, "prebattle_return_scans_the_second_page_and_requires_confirmed_close"),
        (
            &battle,
            "sidecar/cv-code/tests/test_stream.py",
            "test_confirmation_uses_live_head_after_probes_not_pinned_ocr",
        ),
        (
            &battle,
            "src-tauri/src/runner/tests/firewall.rs",
            "speed_budget_survives_unknown_and_late_double_arrow_vetoes_the_retry",
        ),
        (
            &chapter,
            workflow,
            "cancelled_after_verification_restores_both_apple_counts_on_restart",
        ),
        (
            &chapter,
            workflow,
            "stalled_story_scroll_never_completes_or_relocates_a_partial_list",
        ),
        (
            &chapter,
            navigation,
            "same_screen_coordinates_are_unique_only_within_a_map_viewport",
        ),
        (
            &chapter,
            navigation,
            "swallowed_close_or_modal_never_confirms_map_return",
        ),
    ] {
        let reference = format!("`{regression}`");
        assert!(
            ledger.contains(&reference) && machine.contains(&reference),
            "{regression}"
        );
        let keyword = if file.ends_with(".py") { "def" } else { "fn" };
        assert!(
            read(file).contains(&format!("{keyword} {regression}(")),
            "{file}: {regression}"
        );
    }
}

#[test]
fn a_price_in_passing_light_is_read_again_and_a_lasting_doubt_still_pauses() {
    let seen = |ap: serde_json::Value, conflict: bool, observed: &[u32]| -> crate::screen::StoryQuestListView {
        serde_json::from_value(serde_json::json!({"atTop":true, "atBottom":false,
            "chapterHeader":"永续疯狂帝国七丘之城", "pointGateText":"", "mapAction":null,
            "rows":[{"title":"前往高卢", "ap":ap, "apConflict":conflict,
                "apObserved":observed,
                "itemCost":false, "progress":0, "total":2, "cleared":false,
                "isFreeQuest":false, "restricted":false, "preBattleFormation":false,
                "supportOnly":false, "locked":false, "tap":{"x":0.7,"y":0.25}, "rowTop":176,
                "evidence":""}]}))
        .unwrap()
    };
    let view = |ap, conflict| seen(ap, conflict, &[0]);
    let run = |frames: Vec<crate::screen::StoryQuestListView>| {
        let (mut frames, mut reads) = (frames.into_iter(), 0);
        let last = super::story_phase::read_until_priced(|| {
            reads += 1;
            Ok(frames.next().unwrap())
        })
        .unwrap();
        (last.rows[0].ap, last.rows[0].ap_conflict, reads)
    };
    let doubt = || view(serde_json::Value::Null, true);
    assert_eq!(run(vec![view(0.into(), false)]), (Some(0), false, 1));
    assert_eq!(run(vec![doubt(), doubt(), view(0.into(), false)]), (Some(0), false, 3));
    assert_eq!(run((0..6).map(|_| doubt()).collect()), (None, true, 6));
    // A number seen once is evidence of a price. Empty readings do not erase it.
    let unread = || seen(serde_json::Value::Null, false, &[]);
    let paid = || seen(serde_json::Value::Null, true, &[24, 50]);
    assert_eq!(run(vec![paid(), unread(), view(0.into(), false)]), (None, true, 1));
    assert_eq!(run(vec![doubt(), paid(), view(0.into(), false)]), (None, true, 2));
    // One doubt among readings of nothing is kept, whichever look it was.
    for at in 0..6 {
        let frames = (0..6).map(|i| if i == at { doubt() } else { unread() });
        assert_eq!(run(frames.collect()), (None, true, 6), "{at}");
    }
    assert_eq!(run((0..6).map(|_| unread()).collect()), (None, false, 6));
}
