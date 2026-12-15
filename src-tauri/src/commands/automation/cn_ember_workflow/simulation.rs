use super::bond::{linked_workflow, pause_for_bond, resume_after_bond};
use super::engine::{apply_batch, continue_farming, Continuation, FarmOutcome};
use super::{has_pending_work, interrupt_on_reload, EmberBudget, EmberStage, EmberWorkflow};
use crate::commands::automation::{EmberBatch, EmberTarget};
use crate::storage::write_json_atomic;
struct Game {
    workflow: EmberWorkflow,
    actual: EmberTarget,
    disk: tempfile::TempDir,
    cards: usize,
    ap: u32,
    qp: u64,
    total_exp: u64,
    spent_cards: usize,
    apply_count: usize,
    farmed: u32,
    restored: Vec<EmberTarget>,
    cancelled: bool,
    cancel_after_prepare: bool,
    stop_after_apply: bool,
    disconnect_apply: bool,
    disconnect_readback: bool,
    cancel_after_readback: bool,
    wrong_batch: bool,
    bond_on_refill: bool,
    drops_per_run: usize,
    multiplier: u64,
    working: bool,
}
fn target() -> EmberTarget {
    serde_json::from_value(serde_json::json!({"servant":"水妃摩根","current":100,"cap":120,"remaining":1000,"portrait":vec![40;360],"thumbnail":[100],"hp":15000,"attack":14000,"serial":"test-device"})).unwrap()
}
impl Game {
    fn new() -> Self {
        Self {
            workflow: EmberWorkflow {
                id: "test-run".into(),
                stage: EmberStage::Farming,
                target: target(),
                goal: 105,
                quest_id: 94061630,
                expected_ap: 20,
                runs: 2,
                completed_runs: 0,
                budget: Some(EmberBudget {
                    max_cards: 60,
                    max_qp: 60000,
                }),
                batch: None,
                message: String::new(),
                serial: Some("test-device".into()),
                bond_ticket: None,
                spent_cards: 0,
                spent_qp: 0,
                batches: 0,
                batches_since_farm: 0,
                refill_runs: 2,
                scheduled: false,
                config: None,
            },
            actual: target(),
            disk: tempfile::tempdir().unwrap(),
            cards: 0,
            ap: 200,
            qp: 100000,
            total_exp: 0,
            spent_cards: 0,
            apply_count: 0,
            farmed: 0,
            restored: vec![],
            cancelled: false,
            cancel_after_prepare: false,
            stop_after_apply: false,
            disconnect_apply: false,
            disconnect_readback: false,
            cancel_after_readback: false,
            wrong_batch: false,
            bond_on_refill: false,
            drops_per_run: 10,
            multiplier: 1,
            working: true,
        }
    }
    fn farm(&mut self, runs: u32) -> Result<(), String> {
        for _ in 0..runs {
            if self.ap < 20 {
                return Err("自然 AP 不足，已停止补刷".into());
            }
            self.ap -= 20;
            self.cards += self.drops_per_run;
            self.farmed += 1;
        }
        Ok(())
    }
    fn restart(&mut self) {
        self.workflow =
            serde_json::from_slice(&std::fs::read(self.disk.path().join("workflow.json")).unwrap())
                .unwrap();
        interrupt_on_reload(&mut self.workflow);
        self.cancelled = false;
    }
}
impl Continuation for Game {
    fn snapshot(&self) -> Result<EmberWorkflow, String> {
        if self.cancelled {
            Err("已停止".into())
        } else {
            Ok(self.workflow.clone())
        }
    }
    fn save(&mut self, expected: EmberStage, workflow: EmberWorkflow) -> Result<(), String> {
        if self.cancelled || self.workflow.stage != expected {
            return Err("流程已变化".into());
        }
        write_json_atomic(
            &self.disk.path().join("workflow.json"),
            &workflow,
            "模拟流程",
        )?;
        self.working = workflow.stage.active();
        self.workflow = workflow;
        Ok(())
    }
    fn apply_finished(&mut self) {
        if self.workflow.stage == EmberStage::Stopped {
            self.working = false;
        }
    }
    fn failed(&mut self, error: &str) {
        self.working = false;
        if self.workflow.stage.active() {
            self.workflow.stage = EmberStage::Failed;
        }
        self.workflow.message = error.into();
        write_json_atomic(
            &self.disk.path().join("workflow.json"),
            &self.workflow,
            "模拟流程",
        )
        .unwrap();
    }
    async fn restore(&mut self, target: EmberTarget) -> Result<(), String> {
        if target.servant != self.actual.servant
            || target.current != self.actual.current
            || target.remaining != self.actual.remaining
            || target.thumbnail != self.actual.thumbnail
        {
            return Err("未能恢复同一从者的最新指纹".into());
        }
        self.restored.push(target);
        Ok(())
    }
    async fn prepare(&mut self, goal: u32, max_cards: usize) -> Result<Option<EmberBatch>, String> {
        if self.cards == 0 {
            return Ok(None);
        }
        let need = (u64::from(goal - self.actual.current - 1) * 1000 + self.actual.remaining)
            .div_ceil(100) as usize;
        let count = self.cards.min(max_cards).min(20).min(need);
        let qp = count as u64 * 1000;
        if self.qp < qp {
            return Err("QP不足，请补充后核对".into());
        }
        if self.cancel_after_prepare {
            self.cancelled = true;
            self.workflow.stage = EmberStage::Stopped;
        }
        let mut portrait = self.actual.portrait.clone();
        if self.wrong_batch {
            portrait = vec![220; 360];
        }
        Ok(Some(EmberBatch {
            servant: self.actual.servant.clone(),
            current: self.actual.current,
            cap: self.actual.cap,
            remaining: self.actual.remaining,
            goal,
            experience: count as u64 * 100,
            qp,
            stars: vec![5; count],
            portrait,
            badges: vec![vec![1; 144]; count],
        }))
    }
    async fn apply(&mut self, batch: EmberBatch) -> Result<String, String> {
        let stored: EmberWorkflow =
            serde_json::from_slice(&std::fs::read(self.disk.path().join("workflow.json")).unwrap())
                .unwrap();
        assert!(stored.stage == EmberStage::Applying);
        self.apply_count += 1;
        self.cards -= batch.stars.len();
        self.spent_cards += batch.stars.len();
        self.qp -= batch.qp;
        self.total_exp += batch.experience * self.multiplier;
        self.actual.current = (100 + self.total_exp / 1000) as u32;
        self.actual.current = self.actual.current.min(self.actual.cap);
        self.actual.remaining = if self.actual.current >= self.actual.cap {
            0
        } else {
            1000 - self.total_exp % 1000
        };
        self.actual.thumbnail = vec![self.actual.current as u8];
        self.actual.hp = Some(15000 + self.total_exp / 10);
        self.actual.attack = Some(14000 + self.total_exp / 10);
        if self.stop_after_apply {
            self.cancelled = true;
            self.workflow.stage = EmberStage::Stopped;
        }
        if self.disconnect_apply {
            return Err("确认已发送，结果断线".into());
        }
        Ok("已确认强化结果".into())
    }
    async fn readback(&mut self, _: EmberTarget, _: u32) -> Result<EmberTarget, String> {
        if self.disconnect_readback {
            return Err("实际等级回读断线".into());
        }
        if self.cancel_after_readback {
            self.cancelled = true;
            self.workflow.stage = EmberStage::Stopped;
        }
        Ok(self.actual.clone())
    }
    async fn refill(&mut self, w: EmberWorkflow) -> Result<FarmOutcome, String> {
        if self.bond_on_refill {
            self.bond_on_refill = false;
            self.farm(1)?;
            return Ok(FarmOutcome::Bond("bond-1".into(), 1));
        }
        self.farm(w.refill_runs)?;
        Ok(FarmOutcome::Finished(self.farmed))
    }
}
#[tokio::test]
async fn multiple_batches_and_refills_reach_target_with_one_cumulative_ledger() {
    let mut g = Game::new();
    g.farm(2).unwrap();
    continue_farming(&mut g, 2).await.unwrap();
    assert!(g.workflow.stage == EmberStage::Completed);
    assert_eq!(
        (
            g.workflow.target.current,
            g.apply_count,
            g.spent_cards,
            g.farmed,
            g.ap,
            g.qp
        ),
        (105, 3, 50, 6, 80, 50000)
    );
    assert_eq!(
        (
            g.workflow.spent_cards,
            g.workflow.spent_qp,
            g.workflow.batches
        ),
        (50, 50000, 3)
    );
    assert_eq!(
        g.restored.iter().map(|t| t.current).collect::<Vec<_>>(),
        vec![100, 102, 104]
    );
    assert_eq!(g.workflow.completed_runs, 6);
    assert!(apply_batch(&mut g).await.is_err());
    assert!(continue_farming(&mut g, 6).await.is_err());
    assert_eq!(g.apply_count, 3);
}
#[tokio::test]
async fn a_large_existing_inventory_uses_more_than_twenty_cards_without_more_battles() {
    let mut g = Game::new();
    g.farm(2).unwrap();
    g.cards = 60;
    continue_farming(&mut g, 2).await.unwrap();
    assert_eq!(
        (g.apply_count, g.spent_cards, g.cards, g.farmed),
        (3, 50, 10, 2)
    );
}
#[tokio::test]
async fn great_success_reaches_goal_early_and_never_selects_another_batch() {
    for multiplier in [2, 3] {
        let mut g = Game::new();
        g.workflow.goal = 103;
        g.multiplier = multiplier;
        g.farm(2).unwrap();
        continue_farming(&mut g, 2).await.unwrap();
        assert!(g.workflow.stage == EmberStage::Completed);
        assert_eq!((g.apply_count, g.spent_cards, g.farmed), (1, 20, 2));
        assert!(g.workflow.target.current >= 103);
    }
}
#[tokio::test]
async fn budget_is_cumulative_and_explicit_approval_only_extends_one_batch() {
    let mut g = Game::new();
    g.workflow.budget = Some(EmberBudget {
        max_cards: 25,
        max_qp: 25000,
    });
    g.farm(2).unwrap();
    g.cards = 60;
    continue_farming(&mut g, 2).await.unwrap();
    assert!(g.workflow.stage == EmberStage::AwaitingApproval);
    assert_eq!(
        (g.apply_count, g.spent_cards, g.workflow.spent_qp),
        (2, 25, 25000)
    );
    apply_batch(&mut g).await.unwrap();
    assert!(g.workflow.stage == EmberStage::AwaitingApproval);
    assert_eq!((g.spent_cards, g.workflow.spent_qp), (45, 45000));
    apply_batch(&mut g).await.unwrap();
    assert!(g.workflow.stage == EmberStage::Completed);
    assert_eq!((g.spent_cards, g.workflow.spent_qp), (50, 50000));
}
#[tokio::test]
async fn missing_budget_waits_for_each_batch_and_qp_cap_does_not_reset() {
    let mut g = Game::new();
    g.workflow.budget = None;
    g.farm(2).unwrap();
    g.cards = 60;
    continue_farming(&mut g, 2).await.unwrap();
    assert_eq!(g.apply_count, 0);
    apply_batch(&mut g).await.unwrap();
    assert_eq!(g.apply_count, 1);
    assert!(g.workflow.stage == EmberStage::AwaitingApproval);
    let mut g = Game::new();
    g.workflow.budget.as_mut().unwrap().max_qp = 20000;
    g.farm(2).unwrap();
    g.cards = 60;
    continue_farming(&mut g, 2).await.unwrap();
    assert_eq!(g.apply_count, 1);
    assert!(g.workflow.stage == EmberStage::AwaitingApproval);
}
#[tokio::test]
async fn refill_bond_pause_preserves_new_target_and_only_resumes_remaining_round() {
    let mut g = Game::new();
    g.bond_on_refill = true;
    g.farm(2).unwrap();
    continue_farming(&mut g, 2).await.unwrap();
    assert!(g.workflow.stage == EmberStage::AwaitingBond);
    assert_eq!(
        (
            g.workflow.target.current,
            g.workflow.completed_runs,
            g.workflow.runs,
            g.apply_count
        ),
        (102, 3, 4, 1)
    );
    let resumed = resume_after_bond(g.workflow.clone(), "bond-1", Some(1)).unwrap();
    g.save(EmberStage::AwaitingBond, resumed).unwrap();
    g.farm(1).unwrap();
    continue_farming(&mut g, 4).await.unwrap();
    assert!(g.workflow.stage == EmberStage::Completed);
    assert_eq!(
        (
            g.farmed,
            g.apply_count,
            g.spent_cards,
            g.workflow.completed_runs
        ),
        (6, 3, 50, 6)
    );
}
#[tokio::test]
async fn cancel_and_disconnect_never_replay_a_consumed_batch() {
    for disconnect_readback in [false, true] {
        let mut g = Game::new();
        g.disconnect_apply = !disconnect_readback;
        g.disconnect_readback = disconnect_readback;
        g.farm(2).unwrap();
        assert!(continue_farming(&mut g, 2).await.is_err());
        g.restart();
        assert!(g.workflow.stage == EmberStage::Failed);
        assert!(apply_batch(&mut g).await.is_err());
        assert_eq!((g.apply_count, g.spent_cards), (1, 20));
        if disconnect_readback {
            assert_eq!(g.workflow.spent_cards, 20);
        }
    }
    for after_readback in [false, true] {
        let mut g = Game::new();
        g.stop_after_apply = !after_readback;
        g.cancel_after_readback = after_readback;
        g.farm(2).unwrap();
        assert!(continue_farming(&mut g, 2).await.is_err());
        assert!(g.workflow.stage == EmberStage::Stopped);
        assert!(apply_batch(&mut g).await.is_err());
        assert_eq!(g.apply_count, 1);
    }
}
#[tokio::test]
async fn manual_approval_cancelled_in_next_batch_releases_work_for_a_new_start() {
    let mut g = Game::new();
    g.workflow.budget = None;
    g.farm(2).unwrap();
    g.cards += 30;
    continue_farming(&mut g, 2).await.unwrap();
    assert!(g.workflow.stage == EmberStage::AwaitingApproval);
    g.cancel_after_prepare = true;
    assert!(apply_batch(&mut g).await.is_err());
    assert_eq!(g.apply_count, 1);
    assert_eq!(g.spent_cards, 20);
    assert!(g.workflow.stage == EmberStage::Stopped);
    assert!(!g.working);
    assert!(!has_pending_work(g.working, Some(&g.workflow)));
    // A fresh run is now allowed without restarting Mash; no old batch replays.
    g.cancelled = false;
    g.cancel_after_prepare = false;
    g.workflow.id = "new-run".into();
    g.workflow.stage = EmberStage::Farming;
    continue_farming(&mut g, 2).await.unwrap();
    assert!(g.workflow.stage == EmberStage::AwaitingApproval);
    assert_eq!(g.apply_count, 1);
}

#[tokio::test]
async fn cancellation_before_submission_spends_nothing_and_reloaded_inflight_never_retries() {
    let mut g = Game::new();
    g.cancel_after_prepare = true;
    g.farm(2).unwrap();
    assert!(continue_farming(&mut g, 2).await.is_err());
    assert_eq!((g.apply_count, g.spent_cards, g.qp), (0, 0, 100000));
    let mut interrupted = Game::new().workflow;
    interrupted.stage = EmberStage::Applying;
    assert!(interrupt_on_reload(&mut interrupted));
    assert!(interrupted.stage == EmberStage::Interrupted);
    let mut g = Game::new();
    g.workflow = interrupted;
    assert!(apply_batch(&mut g).await.is_err());
    assert_eq!(g.apply_count, 0);
}
#[tokio::test]
async fn wrong_target_empty_drops_and_insufficient_ap_or_qp_stop_without_extra_consumption() {
    let mut g = Game::new();
    g.wrong_batch = true;
    g.farm(2).unwrap();
    assert!(continue_farming(&mut g, 2).await.is_err());
    assert_eq!(g.apply_count, 0);
    let mut g = Game::new();
    g.drops_per_run = 0;
    g.farm(2).unwrap();
    continue_farming(&mut g, 2).await.unwrap();
    assert!(g.workflow.stage == EmberStage::AwaitingResources);
    assert_eq!((g.farmed, g.apply_count), (2, 0));
    let mut g = Game::new();
    g.ap = 40;
    g.farm(2).unwrap();
    assert!(continue_farming(&mut g, 2).await.is_err());
    assert_eq!((g.farmed, g.apply_count), (2, 1));
    let mut g = Game::new();
    g.qp = 0;
    g.farm(2).unwrap();
    assert!(continue_farming(&mut g, 2).await.is_err());
    assert_eq!(g.apply_count, 0);
}
#[tokio::test]
async fn current_level_cap_ends_feeding_and_spent_budget_does_not_trigger_more_farming() {
    let mut g = Game::new();
    g.workflow.target.cap = 102;
    g.actual.cap = 102;
    g.workflow.goal = 105;
    g.farm(2).unwrap();
    continue_farming(&mut g, 2).await.unwrap();
    assert!(g.workflow.stage == EmberStage::Completed);
    assert_eq!(g.apply_count, 1);
    let mut g = Game::new();
    g.workflow.budget.as_mut().unwrap().max_cards = 20;
    g.farm(2).unwrap();
    continue_farming(&mut g, 2).await.unwrap();
    assert!(g.workflow.stage == EmberStage::AwaitingResources);
    assert_eq!(g.farmed, 2);
}
#[test]
fn old_bond_ticket_cannot_resume_replaced_or_cancelled_workflow() {
    let mut paused = pause_for_bond(Game::new().workflow, "bond-1".into(), 1).unwrap();
    paused.stage = EmberStage::Stopped;
    assert!(resume_after_bond(paused.clone(), "bond-1", Some(1)).is_err());
    paused.id = "new-run".into();
    assert!(linked_workflow(Some(paused), "bond-1", Some("test-run")).is_err());
}

#[test]
fn scheduler_ember_refill_restores_zero_spend_only_from_the_workflow_journal() {
    let mut workflow = Game::new().workflow;
    workflow.scheduled = true;
    workflow.config = Some(
        serde_json::from_value(serde_json::json!({
            "projectId":"team", "servantSelections":[], "maxSupportScrolls":5,
            "useTeapot":true, "useStormPod":true
        }))
        .unwrap(),
    );
    let mut saved = serde_json::to_value(&workflow).unwrap();
    assert!(saved["config"].get("schedulerZeroSpend").is_none());
    let restored: EmberWorkflow = serde_json::from_value(saved.clone()).unwrap();
    let config = restored.refill_config().unwrap();
    assert!(config.scheduler_zero_spend);
    assert!(!config.use_teapot && !config.use_storm_pod);
    assert_eq!(config.max_mission_runs, Some(workflow.refill_runs));
    saved.as_object_mut().unwrap().remove("scheduled");
    saved["config"]["schedulerZeroSpend"] = serde_json::json!(true);
    let legacy: EmberWorkflow = serde_json::from_value(saved).unwrap();
    assert!(!legacy.refill_config().unwrap().scheduler_zero_spend);
}
