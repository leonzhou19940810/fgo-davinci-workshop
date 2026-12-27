use super::super::tests::{route, task};
use super::*;

fn target(name: &str, current: u32) -> EmberTarget {
    EmberTarget {
        serial: "sim".into(),
        servant: name.into(),
        current,
        cap: 80,
        remaining: 120,
        portrait: vec![2; 360],
        thumbnail: vec![1; 31],
        hp: Some(40),
        attack: Some(30),
    }
}

fn eligible() -> MaintenanceTask {
    let mut s = task();
    s.summary.phase = MaintenancePhase::Running;
    s.route = Some(route(false, "original"));
    s.config.inventory_enhance = true;
    s.config.maintenance_id = Some(s.summary.id.clone());
    s.project.inventory_enhance = Some(InventoryEnhanceSettings {
        enabled: true,
        targets: vec![target("甲", 15)],
        ..Default::default()
    });
    s
}

struct Fake {
    cards: Vec<Vec<u8>>,
    restored: Vec<String>,
    renewed: Vec<usize>,
    submissions: Vec<u8>,
    saved: Option<MaintenanceTask>,
    held: u64,
    stop_at: &'static str,
}
impl Default for Fake {
    fn default() -> Self {
        Self {
            cards: vec![vec![4; 20]; 6],
            held: 5_000_500,
            saved: None,
            stop_at: "",
            restored: vec![],
            renewed: vec![],
            submissions: vec![],
        }
    }
}
impl FeedGame for Fake {
    type Task = MaintenanceTask;
    fn check(&self, task: &MaintenanceTask) -> Result<(), String> {
        if self.stop_at == "stop" && task.pending_digest_batch.is_some() {
            Err("stopped".into())
        } else {
            Ok(())
        }
    }
    fn restore(&mut self, t: &EmberTarget) -> Result<(), String> {
        self.restored.push(t.servant.clone());
        Ok(())
    }
    fn prepare(
        &mut self,
        t: &EmberTarget,
        goal: u32,
        _: bool,
    ) -> Result<Option<EmberBatch>, String> {
        if self.cards.is_empty() {
            return Ok(None);
        }
        let stars = self.cards.remove(0);
        Ok(Some(EmberBatch {
            servant: t.servant.clone(),
            current: t.current,
            cap: t.cap,
            remaining: t.remaining,
            goal,
            experience: 500,
            qp: 100,
            badges: vec![vec![10; 144]; stars.len()],
            stars,
            portrait: if self.stop_at == "wrong" {
                vec![32; 360]
            } else {
                t.portrait.clone()
            },
        }))
    }
    fn balance(&mut self, _: &EmberBatch, _: u64) -> Result<u64, String> {
        Ok(self.held)
    }
    fn withdraw(&mut self, task: &mut MaintenanceTask) -> Result<(), String> {
        withdraw(task);
        self.persist(task)
    }
    fn submit(&mut self, intent: &PendingBatch) -> Result<Submitted, String> {
        let saved = self.saved.as_ref().unwrap();
        assert_eq!(saved.summary.phase, MaintenancePhase::Paused);
        assert!(saved.summary.needs_verification);
        let receipt = saved.pending_digest_batch.as_ref().unwrap();
        assert_eq!(receipt.batch.stars, intent.batch.stars);
        assert_eq!(receipt.held, self.held);
        if self.stop_at == "not sent" {
            return Ok(Submitted::NotSent("未识别按钮".into()));
        }
        self.submissions.push(intent.batch.stars[0]);
        self.held -= intent.batch.qp;
        if self.stop_at == "tap" {
            return Err("uncertain".into());
        }
        Ok(Submitted::Confirmed)
    }
    fn readback(
        &mut self,
        t: &EmberTarget,
        _: u32,
        payment: Payment,
        _: &EmberBatch,
    ) -> Result<EmberReadback, String> {
        let mut next = t.clone();
        if self.stop_at != "no-progress" {
            next.current += 1;
        }
        if self.stop_at == "identity" {
            next.serial = "other".into();
        }
        if self.stop_at == "portrait" {
            next.portrait = vec![150; 360];
        }
        if self.stop_at == "cleared" {
            next.hp = None;
        }
        Ok(EmberReadback {
            target: next,
            spent: payment.spent(self.held, false),
            ready: None,
        })
    }
}
impl Game for Fake {
    fn persist(&mut self, s: &MaintenanceTask) -> Result<(), String> {
        if self.stop_at == "write" || (self.stop_at == "after" && !s.summary.needs_verification) {
            return Err("disk".into());
        }
        let data = serde_json::to_vec(s).unwrap();
        self.saved = Some(serde_json::from_slice(&data).unwrap());
        Ok(())
    }
    fn renew(&mut self, i: usize, _: &EmberTarget, _: &EmberTarget) -> Result<(), String> {
        if self.stop_at == "replace" {
            return Err("project changed".into());
        }
        self.renewed.push(i);
        Ok(())
    }
}

#[test]
fn defaults_and_limits_preserve_original_route_and_spend_only_approved_batches() {
    let p = InventoryEnhanceSettings::default();
    assert!(!p.enabled && !p.preserve_five_star);
    assert_eq!(
        (p.max_batches, p.max_triggers, p.min_qp_reserve),
        (5, 10, 5_000_000)
    );
    let mut t = eligible();
    stage(&mut t).unwrap();
    assert!(!t.restock_requested);
    let mut t: MaintenanceTask = serde_json::from_slice(&serde_json::to_vec(&t).unwrap()).unwrap();
    assert!(t.config.maintenance_id.is_none());
    let mut game = Fake::default();
    drive(&mut t, &mut game).unwrap();
    assert_eq!(game.submissions, [4; 5]);
    assert_eq!(game.restored, ["甲"]);
    assert_eq!(game.renewed, [0; 5]);
    assert_eq!(game.held, 5_000_000);
    assert_eq!(
        (
            t.summary.enhanced_batches,
            t.summary.enhanced_cards,
            t.summary.enhanced_qp
        ),
        (5, 100, 500)
    );
    assert!(t.pending_digest_batch.is_none() && !t.summary.needs_verification);
    assert_eq!(t.summary.phase, MaintenancePhase::Returning);
    assert_eq!(t.summary.remaining_runs, Some(40));
    assert_eq!(t.route.unwrap().token, "original");
}

#[test]
fn ordered_queue_skips_maxed_target_and_returns_when_stock_depleted() {
    let mut t = eligible();
    t.project.inventory_enhance.as_mut().unwrap().targets =
        vec![target("满", 80), target("甲", 79), target("乙", 22)];
    stage(&mut t).unwrap();
    let mut game = Fake {
        cards: vec![vec![4; 2], vec![5; 9]],
        ..Default::default()
    };
    drive(&mut t, &mut game).unwrap();
    assert_eq!(game.submissions, [4, 5]);
    assert_eq!(game.restored, ["甲", "乙"]);
    assert_eq!(game.renewed, [1, 2]);
    assert_eq!(t.summary.enhanced_cards, 11);
    assert_eq!(t.summary.phase, MaintenancePhase::Returning);
}

#[test]
fn no_stock_no_budget_or_no_eligible_target_never_submits() {
    for reason in [
        "none", "max", "reserve", "wrong", "low", "five", "empty", "mixed", "too many", "write",
    ] {
        let mut t = eligible();
        let mut game = Fake {
            stop_at: reason,
            ..Default::default()
        };
        let p = t.project.inventory_enhance.as_mut().unwrap();
        match reason {
            "none" => game.cards.clear(),
            "max" => p.targets[0].current = 80,
            "reserve" => game.held = 5_000_099,
            "low" => game.cards = vec![vec![3]],
            "empty" => game.cards = vec![vec![]],
            "five" => {
                p.preserve_five_star = true;
                game.cards = vec![vec![5]];
            }
            "mixed" => game.cards = vec![vec![4, 5]],
            "too many" => game.cards = vec![vec![4; 21]],
            _ => (),
        }
        stage(&mut t).unwrap();
        assert!(drive(&mut t, &mut game).is_err(), "{reason}");
        assert!(game.submissions.is_empty(), "{reason}");
    }
}

#[test]
fn interrupted_or_unverified_click_always_retains_non_replayable_receipt() {
    for reason in [
        "stop",
        "tap",
        "no-progress",
        "identity",
        "portrait",
        "cleared",
        "replace",
        "after",
    ] {
        let mut t = eligible();
        stage(&mut t).unwrap();
        let mut game = Fake {
            stop_at: reason,
            ..Default::default()
        };
        assert!(drive(&mut t, &mut game).is_err(), "{reason}");
        let mut disk = game.saved.clone().unwrap();
        assert!(disk.pending_digest_batch.is_some() && disk.summary.needs_verification);
        assert!(!resumable_phase(&disk, "new-run"));
        assert!(stage(&mut disk).is_err());
        assert!(drive(&mut disk, &mut game).is_err());
        assert_eq!(game.submissions.len(), usize::from(reason != "stop"));
    }
}

#[test]
fn no_trigger_without_positive_desktop_authorization_route_and_policy() {
    for reason in [
        "scheduler",
        "off",
        "ember",
        "unbound",
        "other",
        "disabled",
        "blank",
        "duplicate",
        "limit",
        "replay",
        "done",
        "other-id",
        "quest",
        "receipt",
    ] {
        let mut t = eligible();
        let p = t.project.inventory_enhance.as_mut().unwrap();
        match reason {
            "scheduler" => t.config.scheduler_zero_spend = true,
            "off" => t.config.inventory_enhance = false,
            "ember" => t.route.as_mut().unwrap().ember = true,
            "unbound" => t.route = None,
            "other" => t.serial = "sim2".into(),
            "disabled" => p.enabled = false,
            "blank" => p.targets.clear(),
            "duplicate" => p.targets.push(p.targets[0].clone()),
            "limit" => t.summary.enhance_triggers = p.max_triggers,
            "replay" => t.last_enhance_at = Some(0),
            "done" => t.summary.remaining_runs = Some(0),
            "other-id" => t.config.maintenance_id = None,
            "quest" => t.config.story_clear = true,
            "receipt" => t.summary.needs_verification = true,
            _ => unreachable!(),
        }
        assert!(stage(&mut t).is_err(), "{reason}");
        assert_eq!(t.summary.phase, MaintenancePhase::Running);
    }
}

#[test]
fn same_progress_is_fused_even_across_restart_but_next_battle_can_trigger() {
    let mut t = eligible();
    stage(&mut t).unwrap();
    let mut game = Fake::default();
    drive(&mut t, &mut game).unwrap();
    let mut disk = game.saved.unwrap();
    disk.summary.phase = MaintenancePhase::Running;
    disk.config.maintenance_id = Some(disk.summary.id.clone());
    assert!(stage(&mut disk).unwrap_err().contains("未完成新战斗"));
    disk.summary.completed_runs += 1;
    assert!(stage(&mut disk).is_ok());
    assert_eq!(disk.summary.enhance_triggers, 2);
}

#[test]
fn a_batch_that_was_not_confirmed_leaves_no_receipt() {
    let mut t = eligible();
    stage(&mut t).unwrap();
    let mut game = Fake {
        stop_at: "not sent",
        ..Default::default()
    };
    assert!(drive(&mut t, &mut game).is_err());
    let disk = game.saved.clone().unwrap();
    assert!(game.submissions.is_empty());
    assert!(disk.pending_digest_batch.is_none() && !disk.summary.needs_verification);
    assert_eq!(disk.summary.enhanced_batches, 0);
}
