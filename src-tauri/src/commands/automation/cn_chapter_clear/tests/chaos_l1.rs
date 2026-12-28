//! Cut the worker immediately after a durable save. Only the virtual device
//! and files survive. No access to the old worker's in-memory Saved on reload.
use super::*;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

struct PowerLoss;

struct FaultPlan {
    sim: Simulation,
    cut: Option<usize>,
    saves: Vec<ChapterClearStage>,
    lost_power: bool,
    stop_after_first: bool,
}

#[derive(Debug, PartialEq)]
struct Outcome {
    ledger: HashSet<u32>,
    statuses: Vec<(
        u32,
        ChapterClearQuestStatus,
        Option<ChapterClearSkipReason>,
        u32,
    )>,
    battle_runs: u32,
    calls: u32,
    completed: usize,
    wallet: [u32; 5],
    actual: BTreeMap<u32, u32>,
}

impl FaultPlan {
    fn new(queue: bool, cut: Option<usize>, stop_after_first: bool) -> Self {
        let mut sim = Simulation::new(if queue { 5 } else { 2 });
        if queue {
            let ids = sim.actual.keys().copied().collect::<Vec<_>>();
            sim.actual.get_mut(&ids[1]).unwrap().ap = 21;
            sim.actual.get_mut(&ids[2]).unwrap().progress = sim.actual[&ids[2]].total;
            let chapter = |chapter_id: u32, list: &[u32]| ChapterClearPlan {
                chapter_id,
                chapter_name: format!("章{chapter_id}"),
                quests: list
                    .iter()
                    .map(|&id| ChapterClearQuest {
                        quest_id: id,
                        name: format!("关{id}"),
                        spot: format!("地点{id}"),
                        phase_count: Some(sim.actual[&id].total),
                        reward_count: Some(1),
                        no_battle: false,
                        no_continue: false,
                        recommend_lv: None,
                        battle_intel: None,
                        clear_dependencies: if id == ids[3] { vec![ids[1]] } else { vec![] },
                    })
                    .collect(),
            };
            sim.saved = new_free_queue_saved(
                sim.saved.config.clone(),
                vec![chapter(305, &ids[..4]), chapter(405, &ids[4..])],
                sim.saved.serial.clone(),
                &HashSet::new(),
                false,
            )
            .unwrap();
        }
        Self {
            sim,
            cut,
            saves: Vec::new(),
            lost_power: false,
            stop_after_first,
        }
    }

    fn restart(&mut self) {
        self.sim.release_navigation();
        self.sim.coordinator.require_idle().unwrap();
        self.sim.coordinator = Default::default();
        self.sim.reload();
        self.lost_power = true;
    }

    fn outcome(&self) -> Outcome {
        let sim = &self.sim;
        let w = &sim.saved.workflow;
        assert_eq!(w.stage, ChapterClearStage::Completed);
        sim.coordinator.require_idle().unwrap();
        let path = sim.disk.path().join("first-clear-ledger.json");
        assert!(load_claimed_set_from(&path, Some("other-device")).is_empty());
        Outcome {
            ledger: load_claimed_set_from(&path, sim.saved.serial.as_deref()),
            statuses: w
                .quests
                .iter()
                .map(|q| (q.quest_id, q.status, q.skip_reason, q.completed_runs))
                .collect(),
            battle_runs: w.battle_runs,
            calls: sim.battle_calls,
            completed: w.completed_quests,
            wallet: [sim.ap, sim.quartz, sim.teapots, sim.storm_pods, sim.apples],
            actual: sim.actual.iter().map(|(k, q)| (*k, q.progress)).collect(),
        }
    }
}

impl Port for FaultPlan {
    fn read(&self) -> Result<Saved, String> {
        self.sim.read()
    }
    fn save(&mut self, saved: Saved) -> Result<(), String> {
        self.sim.save(saved)?;
        self.saves.push(self.sim.saved.workflow.stage);
        assert!(self.saves.len() < 128, "unbounded queue");
        if self.cut == Some(self.saves.len()) {
            resume_unwind(Box::new(PowerLoss));
        }
        Ok(())
    }
    fn record_claimed(&mut self, id: u32) {
        let q = &self.sim.actual[&id];
        assert_eq!(q.progress, q.total, "unverified claim");
        record_claimed_at(
            &self.sim.disk.path().join("first-clear-ledger.json"),
            self.sim.saved.serial.as_deref(),
            id,
        )
        .unwrap();
    }
    fn release_navigation(&mut self) {
        self.sim.release_navigation()
    }
    async fn in_battle(&mut self) -> Result<bool, String> {
        self.sim.in_battle().await
    }
    async fn probe(&mut self, id: u32, settle: bool) -> Result<ChapterQuestObservation, NavError> {
        self.sim.probe(id, settle).await
    }
    async fn enter(&mut self, id: u32, expected_ap: u32) -> Result<(ChapterQuestObservation, CardEntry), String> {
        self.sim.enter(id, expected_ap).await
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        self.sim.stop_after = self.stop_after_first && self.sim.battle_calls == 0;
        self.sim.battle(config, attempt).await
    }
}

fn run(plan: &mut FaultPlan) -> Outcome {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    for _ in 0..5 {
        match plan.sim.saved.workflow.stage {
            ChapterClearStage::Completed => return plan.outcome(),
            ChapterClearStage::Interrupted | ChapterClearStage::Paused => {
                // The scheduler may re-probe, never assume success. In particular,
                // power loss between saving Battling and starting the worker
                // first produces the real "no progress" pause.
                prepare_auto_resume(&mut plan.sim.saved).unwrap();
            }
            ChapterClearStage::Scanning => {}
            other => panic!("unexpected entry {other:?}"),
        }
        match catch_unwind(AssertUnwindSafe(|| runtime.block_on(drive(plan)))) {
            Ok(result) => result.unwrap(),
            Err(cause) if cause.is::<PowerLoss>() => plan.restart(),
            Err(other) => resume_unwind(other),
        }
    }
    panic!("restart did not converge");
}

fn every_save(queue: bool, stop_after: bool) {
    let mut clean = FaultPlan::new(queue, None, stop_after);
    let baseline = run(&mut clean);
    assert_eq!(baseline.battle_runs, baseline.calls);
    assert_eq!(baseline.completed, 2);
    assert_eq!(baseline.battle_runs, if queue { 4 } else { 5 });
    assert_eq!(baseline.ledger.len(), if queue { 3 } else { 2 });
    if queue {
        assert_eq!(
            baseline.statuses[1].2,
            Some(ChapterClearSkipReason::NotZeroAp)
        );
        assert_eq!(
            baseline.statuses[2].2,
            Some(ChapterClearSkipReason::AlreadyClaimed)
        );
        assert_eq!(baseline.statuses[3].2, Some(ChapterClearSkipReason::Locked));
        assert_eq!(baseline.statuses[4].1, ChapterClearQuestStatus::Completed);
    }
    for stage in [
        ChapterClearStage::Scanning,
        ChapterClearStage::Entering,
        ChapterClearStage::Battling,
        ChapterClearStage::Verifying,
        ChapterClearStage::Completed,
    ] {
        assert!(clean.saves.contains(&stage));
    }
    if stop_after {
        assert!(clean.saves.contains(&ChapterClearStage::Paused));
    }
    for (index, stage) in clean.saves.iter().enumerate() {
        let mut plan = FaultPlan::new(queue, Some(index + 1), stop_after);
        let outcome = run(&mut plan);
        assert!(plan.lost_power);
        assert_eq!(plan.saves[index], *stage);
        assert_eq!(outcome, baseline, "save {} at {stage:?}", index + 1);
    }
    println!("L1 queue={queue} stop_after={stop_after}: {} save cuts; ledger, wallet, claims, runs and leases identical", clean.saves.len());
}

#[test]
fn chaos_l1_every_save_single_chapter() {
    every_save(false, false);
}

#[test]
fn chaos_l1_every_save_cross_chapter_with_paid_locked_and_claimed_rows() {
    every_save(true, false);
}

#[test]
fn chaos_l1_every_save_including_stop_after_current() {
    every_save(true, true);
}
