use super::purchase::{purchase_quantity, transact, ShopGame};
use super::runtime::{
    can_reuse_arrival, claim_activity, prepare_arrived_resume, requires_shop, resumable_phase,
    retry_on_current_party, reuse_arrival, should_reenter_route_on_paused_retry,
};
use super::*;
#[test]
fn failed_initial_navigation_can_retry_but_uncertain_consumption_keeps_journal() {
    let mut task = task();
    task.config.activity_quest = Some(crate::models::ActivityQuestTarget {
        quest_id: 700,
        ap: 40,
        storm_pods: 1,
        free_quest: false,
    });
    assert!(!discard_unentered_activity(&mut task, true));
    assert_ne!(task.summary.phase, MaintenancePhase::Cancelled);
    assert!(discard_unentered_activity(&mut task, false));
    assert_eq!(task.summary.phase, MaintenancePhase::Cancelled);
    task.summary.purchased = 1;
    assert!(!discard_unentered_activity(&mut task, false));
}

#[test]
fn paused_retry_only_reenters_route_when_on_terminal_menu_with_bound_route() {
    use crate::screen::Screen;

    assert!(should_reenter_route_on_paused_retry(Screen::Unknown, true, true));
    assert!(should_reenter_route_on_paused_retry(Screen::InterludeMap, true, true));
    assert!(!should_reenter_route_on_paused_retry(Screen::Unknown, false, true));
    assert!(!should_reenter_route_on_paused_retry(Screen::Unknown, true, false));
    // Never re-navigate away from active battle / setup / repeat / AP recovery screens.
    for screen in [
        Screen::SupportSelect,
        Screen::TeamConfirm,
        Screen::Battle,
        Screen::Attack,
        Screen::BattleResultContinue,
        Screen::APRecovery,
    ] {
        assert!(!should_reenter_route_on_paused_retry(screen, true, true));
    }
}
pub(super) fn task() -> MaintenanceTask {
    let config:RunConfig=serde_json::from_value(serde_json::json!({"projectId":"p","servantSelections":[],"maxSupportScrolls":3,"repeatMission":true,"maxMissionRuns":40})).unwrap();
    let project: Project =
        serde_json::from_value(serde_json::json!({"id":"p","name":"测试","slots":[]})).unwrap();
    MaintenanceTask {
        summary: BattleMaintenanceSummary {
            id: "task".into(),
            phase: MaintenancePhase::RestockPending,
            message: String::new(),
            completed_runs: 0,
            remaining_runs: Some(40),
            purchased: 0,
            mana_prisms_spent: 0,
            purchase_limit: 40,
            mana_prism_limit: 400,
            rotations: 0,
            rotation_advice: Default::default(),
            dreamfires_used: 0,
            dreamfire_limit: 0,
            enhanced_batches: 0,
            enhanced_cards: 0,
            enhanced_qp: 0,
            enhance_triggers: 0,
            pending_enhancement: false,
            needs_verification: false,
            can_retry: false,
        },
        serial: "sim".into(),
        run_id: "run".into(),
        segment_base: 0,
        config,
        project,
        route: None,
        per_run_pods: 1,
        restock_requested: true,
        purchase: None,
        last_enhance_at: None,
        support_gone: None,
        pending_digest_batch: None,
        rotation_record: None,
        pending_successors: BTreeMap::new(),
        retired_servants: BTreeSet::new(),
        dreamfire_usage_by_servant: BTreeMap::new(),
        pending_auto_dreamfire_workflow_id: None,
        active_bond_workflow_id: None,
        resumed_run_id: None,
    }
}
fn quote() -> ShopQuote {
    ShopQuote {
        owned: 0,
        capacity: 9,
        remaining: 40,
        unit_cost: 10,
        mana_prisms: 1000,
        max_quantity: 9,
    }
}
struct Fake {
    quote: ShopQuote,
    submissions: u32,
    fail_after: bool,
    fail_before: bool,
    visible: bool,
    cancelled: bool,
    exits: u32,
}
impl Default for Fake {
    fn default() -> Self {
        Self {
            quote: quote(),
            submissions: 0,
            fail_after: false,
            fail_before: false,
            visible: true,
            cancelled: false,
            exits: 0,
        }
    }
}
impl ShopGame for Fake {
    fn read(&mut self) -> Result<ShopQuote, String> {
        Ok(self.quote.clone())
    }
    fn prepare(&mut self, n: u32) -> Result<PurchaseQuote, String> {
        Ok(PurchaseQuote {
            shop: self.quote.clone(),
            quantity: n,
            total_cost: u64::from(n) * u64::from(self.quote.unit_cost),
        })
    }
    fn confirm(&mut self, q: &PurchaseQuote) -> Result<(), SubmitFailure> {
        if self.fail_before {
            return Err(SubmitFailure::BeforeSend("before".into()));
        }
        self.submissions += 1;
        self.quote.owned += q.quantity;
        self.quote.remaining -= q.quantity;
        self.quote.mana_prisms -= q.total_cost;
        if self.fail_after {
            return Err(SubmitFailure::AfterSend("after".into()));
        }
        Ok(())
    }
    fn verified(&mut self, q: &PurchaseQuote) -> Result<bool, String> {
        Ok(self.visible
            && self.quote.owned == q.shop.owned + q.quantity
            && self.quote.remaining + q.quantity == q.shop.remaining
            && self.quote.mana_prisms + q.total_cost == q.shop.mana_prisms)
    }
    fn exit(&mut self) -> Result<(), String> {
        self.exits += 1;
        Ok(())
    }
    fn check(&self) -> Result<(), String> {
        if self.cancelled {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    }
}
pub(super) fn route(awaiting: bool, token: &str) -> BondRoute {
    serde_json::from_value(serde_json::json!({
        "awaitingEntry":awaiting, "token":token, "questId":94150841,
        "ap":40, "title":"冠位钻研战", "ember":false,
        "serial":"sim", "enteredAt":1,
        "activity":{"stormPods":1,"kind":"grand"}
    }))
    .unwrap()
}
#[test]
fn preview_is_not_a_paid_entry_and_requires_explicit_restock_setting() {
    let mut state = task();
    assert!(preview_entry(&state.config, Some(&route(true, "quote"))).is_err());
    state.config.storm_pod_restock = Some(crate::models::StormPodRestockSettings {
        enabled: true,
        max_purchases: 9,
        max_mana_prisms: 90,
    });
    assert!(preview_entry(&state.config, Some(&route(true, "quote"))).unwrap());
    assert!(!preview_entry(&state.config, Some(&route(false, "entered"))).unwrap());
    let mut json = serde_json::to_value(route(true, "quote")).unwrap();
    json.as_object_mut().unwrap().remove("awaitingEntry");
    let legacy: BondRoute = serde_json::from_value(json).unwrap();
    assert!(!legacy.awaiting_entry);
}
#[test]
fn checked_ingress_cost_is_not_requested_again_on_team_confirm() {
    let mut state = task();
    let route = route(false, "paid-ingress");
    assert_eq!(checkpoint_pods(&state.config, Some(&route), false), 0);
    assert_eq!(checkpoint_pods(&state.config, Some(&route), true), 1);
    state.config.use_storm_pod = true;
    assert_eq!(checkpoint_pods(&state.config, Some(&route), false), 1);
    assert_eq!(checkpoint_pods(&state.config, Some(&route), true), 1);
}
#[test]
fn sufficient_stock_does_not_top_up_and_extreme_demand_does_not_overflow() {
    let mut state = task();
    let mut shop = quote();
    shop.owned = 1;
    shop.max_quantity = 8;
    assert_eq!(purchase_quantity(&state, &shop).unwrap(), 0);
    shop.owned = 0;
    shop.max_quantity = 9;
    state.summary.remaining_runs = Some(u32::MAX);
    state.per_run_pods = u32::MAX;
    assert!(purchase_quantity(&state, &shop).is_err()); // Cannot cover one run with capacity9.
    state.per_run_pods = 1;
    assert_eq!(purchase_quantity(&state, &shop).unwrap(), 9);
}
#[test]
fn positive_stock_never_buys_even_when_a_run_requires_more() {
    let mut state = task();
    for owned in [1, 5, 9] {
        let mut shop = quote();
        shop.owned = owned;
        shop.max_quantity = 9 - owned;
        assert_eq!(purchase_quantity(&state, &shop).unwrap(), 0);
        let mut game = Fake {
            quote: shop.clone(),
            ..Fake::default()
        };
        let mut resumed = state.clone();
        transact(&mut resumed, &mut game, &mut |_| Ok(())).unwrap();
        assert_eq!(game.submissions, 0);
        assert_eq!(game.quote, shop);
        assert_eq!(game.exits, 1);
        assert_eq!(resumed.summary.purchased, 0);
    }
    state.per_run_pods = 2;
    let mut shop = quote();
    shop.owned = 1;
    shop.max_quantity = 8;
    assert!(purchase_quantity(&state, &shop).is_err());
    let mut game = Fake {
        quote: shop,
        ..Fake::default()
    };
    assert!(transact(&mut state, &mut game, &mut |_| Ok(())).is_err());
    assert_eq!(game.submissions, 0);
    assert_eq!(game.exits, 0);
}
#[test]
fn only_fresh_verified_arrival_prevents_duplicate_paid_return() {
    let old = route(false, "old");
    assert!(reuse_arrival(&old, &route(false, "new")));
    assert!(!reuse_arrival(&old, &route(true, "preview")));
    assert!(!reuse_arrival(&old, &old));
    let mut wrong = route(false, "new");
    wrong.quest_id += 1;
    assert!(!reuse_arrival(&old, &wrong));
}
#[test]
fn active_worker_blocks_duplicate_resume_through_lease_gaps() {
    let run = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Finished,
        Some(5),
    ));
    let first = claim_activity(&run).unwrap();
    assert!(claim_activity(&run).is_err());
    drop(first);
    assert!(claim_activity(&run).is_ok());
    // After a process restart, a saved Running journal belongs to the old run.
    let mut task = task();
    task.summary.phase = MaintenancePhase::Running;
    assert!(resumable_phase(&task, "fresh-process"));
    assert!(!resumable_phase(&task, "run"));
}

#[test]
fn manual_retry_without_route_after_restart_keeps_its_claim_until_installation() {
    let mut task = bond_task();
    task.summary.phase = MaintenancePhase::Paused;
    task.restock_requested = false;
    task.route = None;
    task.run_id = uuid::Uuid::new_v4().to_string();

    let mut handle = RunnerHandle::new_idle();
    let idle = handle.current.clone();
    let current_id = idle.team_verification.lock_or_recover().run_id().to_owned();
    assert_ne!(current_id, task.run_id);
    assert!(resumable_phase(&task, &current_id));
    assert!(retry_on_current_party(&task));
    let claim = claim_activity(&idle).unwrap();
    let retry = ManualRetry {
        claim: &claim,
        saved_run_id: &task.run_id,
    };
    // The claim prevents another retry without making the fresh idle handle
    // the live owner of the persisted segment.
    let previous = check_continuation(idle.clone(), &task, Some(&retry)).unwrap();
    assert!(previous.is_none());
    assert!(claim_activity(&idle).is_err());
    let mut changed = task.clone();
    changed.run_id = uuid::Uuid::new_v4().to_string();
    assert!(retry.check(&idle, &changed).is_err());
    assert!(retry
        .check(&RunnerHandle::new_idle().current, &task)
        .is_err());
    let next = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Starting,
        task.summary.remaining_runs,
    ));
    next.maintenance_active.store(true, Ordering::Release);
    retry.check(&handle.current, &task).unwrap();
    let installed = battle::install_run(&mut handle, previous, next.clone(), false, || {
        assert!(claim_activity(&idle).is_err());
        Ok(())
    })
    .unwrap();
    assert!(matches!(installed, battle::RunInstallation::Started));
    drop(claim);
    assert!(Arc::ptr_eq(&handle.current, &next));
    assert!(claim_activity(&handle.current).is_err());
    assert!(!idle.maintenance_active.load(Ordering::Acquire));
}

#[test]
fn live_maintenance_continuation_rejects_changed_or_stopped_run() {
    let mut task = bond_task();
    task.summary.phase = MaintenancePhase::Paused;
    task.restock_requested = false;
    let id = uuid::Uuid::new_v4();
    let run = Arc::new(BattleRunHandle::new(id, RunnerState::Starting, Some(2)));
    run.maintenance_active.store(true, Ordering::Release);
    assert!(check_continuation(run.clone(), &task, None).is_err());
    task.run_id = id.to_string();
    let previous = check_continuation(run.clone(), &task, None)
        .unwrap()
        .unwrap();
    assert!(Arc::ptr_eq(&previous, &run));
    run.cancel.store(true, Ordering::Release);
    assert!(check_continuation(run, &task, None).is_err());
}

#[test]
fn rotation_only_failed_return_retries_route_not_a_runner_at_terminal() {
    let mut state = task();
    state.restock_requested = false;
    for phase in [
        MaintenancePhase::RestockPending,
        MaintenancePhase::Returning,
    ] {
        state.summary.phase = phase;
        assert!(!retry_on_current_party(&state));
        assert!(!requires_shop(&state));
    }
    state.summary.phase = MaintenancePhase::Paused;
    assert!(retry_on_current_party(&state));
    state.restock_requested = true;
    state.per_run_pods = 0;
    assert!(!requires_shop(&state)); // A free campaign must never open the shop.
    state.per_run_pods = 1;
    assert!(requires_shop(&state));
}

#[test]
fn a_single_non_repeating_task_only_replenishes_one_run() {
    let mut state = task();
    state.config.max_mission_runs = None;
    state.config.repeat_mission = false;
    state.summary.remaining_runs = state.config.remaining_missions(0);
    assert_eq!(state.summary.remaining_runs, Some(1));
    assert_eq!(purchase_quantity(&state, &quote()).unwrap(), 1);
    assert_eq!(state.config.remaining_missions(1), Some(0));
    state.config.repeat_mission = true;
    assert_eq!(state.config.remaining_missions(1), None);
}

#[test]
fn quantity_respects_capacity_remaining_runs_stock_and_two_budgets() {
    let mut s = task();
    let mut q = quote();
    assert_eq!(purchase_quantity(&s, &q).unwrap(), 9);
    q.owned = 8;
    q.max_quantity = 1;
    assert_eq!(purchase_quantity(&s, &q).unwrap(), 0);
    q.owned = 9;
    q.max_quantity = 0;
    assert_eq!(purchase_quantity(&s, &q).unwrap(), 0);
    q = quote();
    s.summary.remaining_runs = Some(1);
    assert_eq!(purchase_quantity(&s, &q).unwrap(), 1);
    s.summary.remaining_runs = Some(40);
    q.remaining = 3;
    assert_eq!(purchase_quantity(&s, &q).unwrap(), 3);
    q = quote();
    s.summary.purchase_limit = 2;
    assert_eq!(purchase_quantity(&s, &q).unwrap(), 2);
    s.summary.purchase_limit = 40;
    s.summary.mana_prism_limit = 15;
    assert_eq!(purchase_quantity(&s, &q).unwrap(), 1);
    s.summary.mana_prism_limit = 400;
    q.mana_prisms = 21;
    assert_eq!(purchase_quantity(&s, &q).unwrap(), 2);
    q.mana_prisms = 9;
    assert!(purchase_quantity(&s, &q).is_err());
}
#[test]
fn free_and_completed_runs_do_not_buy() {
    let mut s = task();
    s.per_run_pods = 0;
    assert_eq!(purchase_quantity(&s, &quote()).unwrap(), 0);
    s.per_run_pods = 1;
    s.summary.remaining_runs = Some(0);
    assert_eq!(purchase_quantity(&s, &quote()).unwrap(), 0);
}
#[test]
fn repeated_replenishments_keep_total_budget_and_remaining_task() {
    let mut s = task();
    let mut g = Fake::default();
    let mut history = Vec::new();
    for _ in 0..5 {
        transact(&mut s, &mut g, &mut |v| {
            history.push(v.clone());
            Ok(())
        })
        .unwrap();
        let bought = g.quote.owned;
        g.quote.owned = 0;
        s.summary.completed_runs += bought;
        s.summary.remaining_runs = s.summary.remaining_runs.map(|n| n - bought);
        s.summary.phase = MaintenancePhase::RestockPending;
        g.quote.max_quantity = g.quote.remaining.min(9);
    }
    assert_eq!(
        (
            s.summary.purchased,
            s.summary.mana_prisms_spent,
            s.summary.completed_runs,
            s.summary.remaining_runs
        ),
        (40, 400, 40, Some(0))
    );
    assert_eq!(
        (g.submissions, g.quote.remaining, g.quote.mana_prisms),
        (5, 0, 600)
    );
    assert!(history
        .iter()
        .filter(|h| h.purchase.is_some())
        .all(|h| h.summary.needs_verification));
}
#[test]
fn result_unknown_and_restart_never_send_a_second_purchase() {
    let mut s = task();
    let mut g = Fake {
        fail_after: true,
        ..Fake::default()
    };
    let mut disk = None;
    assert!(transact(&mut s, &mut g, &mut |v| {
        disk = Some(v.clone());
        Ok(())
    })
    .is_err());
    assert_eq!(g.submissions, 1);
    let bytes = serde_json::to_vec(&disk.unwrap()).unwrap();
    let mut restored: MaintenanceTask = serde_json::from_slice(&bytes).unwrap();
    g.visible = false;
    assert!(transact(&mut restored, &mut g, &mut |_| Ok(())).is_err());
    assert_eq!(g.submissions, 1);
    g.visible = true;
    transact(&mut restored, &mut g, &mut |_| Ok(())).unwrap();
    assert_eq!(
        (
            restored.summary.purchased,
            restored.summary.mana_prisms_spent,
            g.submissions
        ),
        (9, 90, 1)
    );
    transact(&mut restored, &mut g, &mut |_| Ok(())).unwrap();
    assert_eq!(g.submissions, 1);
}
#[test]
fn cancellation_and_persist_failure_precede_purchase() {
    let mut s = task();
    let mut g = Fake {
        cancelled: true,
        ..Fake::default()
    };
    assert!(transact(&mut s, &mut g, &mut |_| Ok(())).is_err());
    assert_eq!(g.submissions, 0);
    g.cancelled = false;
    assert!(transact(&mut s, &mut g, &mut |_| Err("disk".into())).is_err());
    assert_eq!(g.submissions, 0);
}
#[test]
fn failure_before_send_can_be_requoted() {
    let mut s = task();
    let mut g = Fake {
        fail_before: true,
        ..Fake::default()
    };
    assert!(transact(&mut s, &mut g, &mut |_| Ok(())).is_err());
    assert!(s.purchase.is_none());
    assert!(!s.summary.needs_verification);
    g.fail_before = false;
    transact(&mut s, &mut g, &mut |_| Ok(())).unwrap();
    assert_eq!(g.submissions, 1);
}
#[test]
fn recovery_limits_are_reduced_only_by_the_finished_segment() {
    let mut s = task();
    s.config.ap_recovery_limits.gold = Some(5);
    s.config.ap_recovery_limits.silver = Some(1);
    subtract_recovery(
        &mut s.config,
        &crate::runner::BattleRunApRecoveryUsage {
            gold: 2,
            silver: 1,
            ..Default::default()
        },
    );
    assert_eq!(s.config.ap_recovery_limits.gold, Some(3));
    assert_eq!(s.config.ap_recovery_limits.silver, Some(0));
    assert_eq!(s.config.ap_recovery_limits.bronze, None);
}
#[test]
fn resume_status_message_reflects_returning_and_shop_phases() {
    let mut s = task();
    s.summary.phase = MaintenancePhase::Returning;
    assert_eq!(
        runtime::resume_status_message(&s),
        "正在返回终端并核对已绑定关卡"
    );
    s.summary.phase = MaintenancePhase::RestockPending;
    s.restock_requested = true;
    s.per_run_pods = 1;
    assert_eq!(runtime::resume_status_message(&s), "正在核对风暴罐补给");
    s.restock_requested = false;
    s.purchase = None;
    assert_eq!(
        runtime::resume_status_message(&s),
        "正在返回已绑定关卡继续剩余场数"
    );
}

fn bond_task() -> MaintenanceTask {
    let mut t = task();
    t.project.slots = serde_json::from_value(serde_json::json!([
        {"id":"a","type":"servant","servantId":16},
        {"id":"b","type":"servant","servantId":50},
        {"id":"c","type":"servant","servantId":1},
    ]))
    .unwrap();
    t.config.maintenance_id = Some(t.summary.id.clone());
    t.config.auto_dreamfire = Some(crate::models::AutoDreamfireSettings {
        enabled: true,
        whitelist_servant_ids: vec![16, 1],
        ..Default::default()
    });
    t
}

#[test]
fn a_name_two_servants_share_is_resolved_in_the_bound_party() {
    // 2026-12-27 19:19: two servants are called 莫德雷德, only one was on the
    // bench, and the farm stopped. 所罗门 is No.83 and No.152 here.
    let mut t = bond_task();
    t.project.slots = serde_json::from_value(serde_json::json!([
        {"id":"a","type":"servant","servantId":444},
        {"id":"b","type":"servant","servantId":83},
    ]))
    .unwrap();
    t.config.auto_dreamfire.as_mut().unwrap().whitelist_servant_ids = vec![444];
    t.config.bond_rotation = Some(crate::models::BondRotationSettings {
        enabled: true,
        slots: vec![crate::models::BondRotationSlot {
            slot_id: "b".into(),
            candidates: vec![16, 83],
        }],
        ..Default::default()
    });
    let observe = |t: &mut MaintenanceTask| {
        t.observed_bond("所罗门", 10, true, |_| Ok(Default::default()))
    };
    assert_eq!(observe(&mut t), Ok(BondHandling::Rotate));
    // The whitelist names No.83. The other bearer of the name changes nothing.
    t.config.auto_dreamfire.as_mut().unwrap().whitelist_servant_ids = vec![83, 152];
    assert_eq!(observe(&mut t), Ok(BondHandling::Dreamfire(83)));

    // Both in one party. The seats are read by portrait after the fight. A
    // lantern is spent only when the name proves whose bond rose.
    t.project.slots.push(
        serde_json::from_value(serde_json::json!({"id":"c","type":"servant","servantId":152}))
            .unwrap(),
    );
    assert!(observe(&mut t).is_err());
    t.config.auto_dreamfire.as_mut().unwrap().whitelist_servant_ids = vec![152];
    assert!(observe(&mut t).unwrap_err().contains("两位「所罗门」"));
    t.config.auto_dreamfire.as_mut().unwrap().whitelist_servant_ids = vec![444];
    assert_eq!(observe(&mut t), Ok(BondHandling::Rotate));
}

#[test]
fn a_task_remembers_whom_it_swapped_out() {
    let record = |old: u32, new: u32, level: u32| rotation::RotationRecord {
        plan: serde_json::from_value(serde_json::json!({
            "slotId":"b", "slotIndex":1, "oldServantId":old, "newServantId":new,
            "sourceBond":{"level":level,"cap":10}, "candidateBond":{"level":5,"cap":10}
        }))
        .unwrap(),
        phase: rotation::RotationPhase::Verified,
        before_signatures: vec![],
    };
    let mut t = bond_task();
    let settle = |t: &mut MaintenanceTask, new, count| {
        let mut next = t.project.clone();
        next.slots[1].servant_id = Some(new);
        let saved = t.project.clone();
        t.settle_rotation(next, count, || Ok(vec![saved]), |_| Ok(Default::default()), |_| Ok(()))
            .unwrap();
    };
    // At 9 of 10 No.50 still earns, and may be wanted for another seat.
    t.rotation_record = Some(serde_json::to_value(record(50, 83, 9)).unwrap());
    settle(&mut t, 83, 1);
    assert!(t.rotation_check().unwrap().retired.is_empty());
    t.rotation_record = Some(serde_json::to_value(record(83, 2, 10)).unwrap());
    settle(&mut t, 2, 1);
    assert_eq!(t.rotation_check().unwrap().retired, BTreeSet::from([83]));
    // A check without a swap changes nothing, and older journals have no list.
    settle(&mut t, 2, 0);
    let mut saved = serde_json::to_value(&t).unwrap();
    assert_eq!(saved["retiredServants"], serde_json::json!([83]));
    saved.as_object_mut().unwrap().remove("retiredServants");
    let old: MaintenanceTask = serde_json::from_value(saved).unwrap();
    assert!(old.rotation_check().unwrap().retired.is_empty());
}

#[test]
fn dreamfire_precedes_rotation_only_for_authorized_servants_with_both_budgets() {
    use BondHandling::*;
    let mut t = bond_task();
    let observe = |t: &mut MaintenanceTask, name, level| {
        t.observed_bond(name, level, true, |_| Ok(Default::default()))
            .unwrap()
    };
    assert!(enabled(&t.config));
    assert_eq!(observe(&mut t, "斯巴达克斯", 10), Ordinary);
    t.config.bond_rotation = Some(crate::models::BondRotationSettings {
        enabled: true,
        auto_fill: true,
        target_bond_level: Some(9),
        ..Default::default()
    });
    assert_eq!(observe(&mut t, "阿拉什", 10), Dreamfire(16));
    assert_eq!(observe(&mut t, "阿拉什", 14), Dreamfire(16));
    assert_eq!(observe(&mut t, "阿拉什", 9), Rotate);
    assert_eq!(observe(&mut t, "玛修·基列莱特", 14), Dreamfire(1));
    assert_eq!(observe(&mut t, "斯巴达克斯", 10), Rotate);
    t.dreamfire_usage_by_servant.insert(16, 1);
    assert_eq!(observe(&mut t, "阿拉什", 10), Rotate);
    t.dreamfire_usage_by_servant.clear();
    t.summary.dreamfires_used = 1;
    assert_eq!(observe(&mut t, "阿拉什", 10), Rotate);
    t.config.bond_rotation = None;
    assert_eq!(observe(&mut t, "阿拉什", 10), Ordinary);
    // Below 10 the story opens Mash's cap. At 15 she stays, without a successor.
    t.summary.dreamfires_used = 0;
    for level in [9, 15] {
        assert_eq!(observe(&mut t, "玛修·基列莱特", level), Ordinary);
        assert!(t.pending_successors.is_empty());
    }
    // Without her own tick she is left alone.
    let policy = t.config.auto_dreamfire.as_mut().unwrap();
    policy.whitelist_servant_ids.retain(|id| *id != 1);
    assert_eq!(observe(&mut t, "玛修·基列莱特", 14), Ordinary);
}

#[test]
fn opened_receipt_accounts_exactly_once_across_both_crash_windows() {
    let mut t = task();
    t.summary.phase = MaintenancePhase::Paused;
    t.summary.dreamfire_limit = 3;
    t.summary.dreamfires_used = 1;
    t.dreamfire_usage_by_servant.insert(7, 1);
    t.pending_auto_dreamfire_workflow_id = Some("ticket".into());
    t.summary.needs_verification = true;
    let mut receipt: BondWorkflow = serde_json::from_value(serde_json::json!({
        "id":"ticket","phase":"submitted","runId":"run","maintenanceId":"task",
        "servant":"从者甲","servantId":7,"level":11,"autoSubmitted":true,
        "autoPolicy":{"enabled":true,"whitelistServantIds":[7],"maxPerTask":3,"maxPerServant":2},
        "priorUsedInTask":1,"priorUsedForServant":1,"completedRuns":3,"message":"",
        "config":t.config,
        "quote":{"servant":"从者甲","level":11,"previousCap":11,"nextCap":12,"lanterns":1,
        "ownedLanterns":10,"qp":10000000,"ownedQp":100000000,"portrait":[123]}
    }))
    .unwrap();
    let restore = |task: &MaintenanceTask| -> MaintenanceTask {
        serde_json::from_slice(&serde_json::to_vec(task).unwrap()).unwrap()
    };
    let mut t = restore(&t);
    assert!(!resumable_phase(&t, "restarted"));
    assert!(t.record_opened(&receipt).is_err());
    assert_eq!(t.dreamfire_counts(7), (1, 1));
    receipt.phase = BondPhase::Opened;
    assert!(t.record_opened(&receipt).unwrap());
    let mut restored = restore(&t);
    assert!(!restored.record_opened(&receipt).unwrap());
    assert_eq!(restored.dreamfire_counts(7), (2, 2));
    assert_eq!(restored.dreamfire_counts(8), (0, 2));
    assert!(restored.pending_auto_dreamfire_workflow_id.is_none());
    assert!(restored.summary.message.contains("10000000 QP"));
    receipt.phase = BondPhase::Resuming;
    assert!(!restored.resumed_after(&receipt, None));
    assert!(!restored.resumed_after(&receipt, Some("unrelated")));
    assert!(!restored.record_opened(&receipt).unwrap());
    assert_eq!(restored.dreamfire_counts(7), (2, 2));
    restored.summary.phase = MaintenancePhase::Running;
    assert!(!restored.resumed_after(&receipt, None));
    restored.summary.phase = MaintenancePhase::Paused;
    restored.run_id = "next".into();
    assert!(!restored.resumed_after(&receipt, Some("next")));
    assert!(!restored.record_opened(&receipt).unwrap());
    assert_eq!(restored.dreamfire_counts(7), (2, 2));
    restored.active_bond_workflow_id = Some(receipt.id.clone());
    restored.resumed_run_id = Some("next".into());
    assert!(restored.resumed_after(&receipt, Some("next")));
    assert!(restored.resumed_after(&receipt, None));
    assert!(!restored.resumed_after(&receipt, Some("unrelated")));
    restored.summary.dreamfires_used = 1;
    assert!(restored.record_opened(&receipt).is_err());
    assert!(!restored.resumed_after(&receipt, None));
    assert!(!restored.resumed_after(&receipt, Some("next")));
    let mut legacy = serde_json::to_value(task()).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("dreamfireUsageByServant");
    legacy
        .as_object_mut()
        .unwrap()
        .remove("pendingAutoDreamfireWorkflowId");
    legacy["summary"]
        .as_object_mut()
        .unwrap()
        .remove("dreamfiresUsed");
    legacy["summary"]
        .as_object_mut()
        .unwrap()
        .remove("dreamfireLimit");
    let old: MaintenanceTask = serde_json::from_value(legacy).unwrap();
    assert_eq!(old.dreamfire_counts(7), (0, 0));
    assert_eq!(old.summary.dreamfire_limit, 0);
}

#[test]
fn only_current_finished_uncancelled_battle_segment_can_start_auto_dreamfire() {
    use super::runtime::ready_for_auto_dreamfire;
    let run = BattleRunHandle::new(uuid::Uuid::new_v4(), RunnerState::Finished, Some(5));
    let mut t = task();
    t.summary.phase = MaintenancePhase::Running;
    t.pending_auto_dreamfire_workflow_id = Some("auto".into());
    assert!(!ready_for_auto_dreamfire(&t, &run, true, false));
    t.run_id = run.team_verification.lock_or_recover().run_id().to_string();
    assert!(ready_for_auto_dreamfire(&t, &run, true, false));
    assert!(!ready_for_auto_dreamfire(&t, &run, true, true));
    assert!(!ready_for_auto_dreamfire(&t, &run, false, false));
    run.stop_after_current.store(true, Ordering::Release);
    assert!(!ready_for_auto_dreamfire(&t, &run, true, false));
    run.stop_after_current.store(false, Ordering::Release);
    run.cancel.store(true, Ordering::Release);
    assert!(!ready_for_auto_dreamfire(&t, &run, true, false));
    run.cancel.store(false, Ordering::Release);
    *run.state.lock_or_recover() = RunnerState::Error {
        message: "识别失败".into(),
    };
    assert!(!ready_for_auto_dreamfire(&t, &run, true, false));
}

#[test]
fn both_dreamfire_inputs_require_the_same_active_uncancelled_segment() {
    let run = BattleRunHandle::new(uuid::Uuid::new_v4(), RunnerState::Finished, Some(2));
    let id = run.team_verification.lock_or_recover().run_id().to_string();
    assert!(!active_dreamfire_run(&run, &id));
    run.maintenance_active.store(true, Ordering::Release);
    assert!(active_dreamfire_run(&run, &id));
    assert!(!active_dreamfire_run(&run, "replaced"));
    run.cancel.store(true, Ordering::Release);
    assert!(!active_dreamfire_run(&run, &id));
    run.cancel.store(false, Ordering::Release);
    run.stop_after_current.store(true, Ordering::Release);
    assert!(!active_dreamfire_run(&run, &id));
}

#[test]
fn target_twelve_routes_ten_cap_when_unauthorized_or_out_of_budget() {
    let mut t = task();
    let catalog = crate::commands::catalog::servants_data().unwrap();
    let servant = catalog.iter().find(|s| s.id > 1).unwrap();
    t.project.slots = serde_json::from_value(
        serde_json::json!([{"id":"own","type":"servant","servantId":servant.id}]),
    )
    .unwrap();
    let mut rotation = crate::models::BondRotationSettings {
        enabled: true,
        target_bond_level: Some(12),
        slots: vec![crate::models::BondRotationSlot {
            slot_id: "own".into(),
            candidates: vec![6],
        }],
        ..Default::default()
    };
    let name = &servant.name_cn;
    for (whitelist, used) in [(vec![servant.id + 1], 0), (vec![servant.id], 1)] {
        t.summary.dreamfires_used = used;
        t.config.auto_dreamfire = Some(crate::models::AutoDreamfireSettings {
            enabled: true,
            whitelist_servant_ids: whitelist,
            ..Default::default()
        });
        for (target, level, expected) in [
            (12, 10, BondHandling::Rotate),
            (12, 9, BondHandling::Ordinary),
            (9, 9, BondHandling::Rotate),
        ] {
            rotation.target_bond_level = Some(target);
            t.config.bond_rotation = Some(rotation.clone());
            assert_eq!(
                t.observed_bond(name, level, true, |_| Ok(Default::default()))
                    .unwrap(),
                expected
            );
        }
    }
}

#[test]
fn dreamfire_without_replacements_only_checks_bond_after_battle() {
    let mut t = bond_task();
    t.config
        .auto_dreamfire
        .as_mut()
        .unwrap()
        .whitelist_servant_ids = vec![426, 450];
    t.config.bond_rotation = Some(Default::default());
    assert!(!t.config.rotates_bond_slots());
    assert!(t.config.handles_post_battle_bond());

    // Use a servant present in the bundled test catalog for name resolution.
    t.config
        .auto_dreamfire
        .as_mut()
        .unwrap()
        .whitelist_servant_ids = vec![16];
    for level in 10..=14 {
        assert_eq!(
            t.observed_bond("阿拉什", level, true, |_| Ok(Default::default()))
                .unwrap(),
            BondHandling::Dreamfire(16)
        );
    }
    assert!(t
        .observed_bond("阿拉什", 15, true, |_| Ok(Default::default()))
        .unwrap_err()
        .contains("候补"));
}

#[test]
fn whitelisted_fifteen_routes_to_formation_even_without_regular_rotation() {
    let mut t = bond_task();
    t.config.auto_dreamfire.as_mut().unwrap().replacements = vec![2];
    assert!(t.config.rotates_bond_slots());
    let mut observe = |name, level| {
        t.observed_bond(name, level, true, |_| Ok(Default::default()))
            .unwrap()
    };
    assert_eq!(observe("阿拉什", 15), BondHandling::Successor);
    assert_eq!(observe("阿拉什", 14), BondHandling::Dreamfire(16));
    assert_eq!(observe("斯巴达克斯", 14), BondHandling::Ordinary);
}

#[test]
fn fifteen_preflight_stops_before_zero_pod_exchange_or_grand_reentry() {
    for (replacements, command, grand, allowed) in [
        (vec![], false, false, false),
        (vec![0, 1, 16, 50, u32::MAX], false, false, false),
        (vec![2], true, false, false),
        (vec![2], false, true, false),
        (vec![50, 2], false, false, true),
    ] {
        let mut t = bond_task();
        t.route = Some(route(false, "grand"));
        t.config.storm_pod_restock = Some(crate::models::StormPodRestockSettings {
            enabled: true,
            max_purchases: 40,
            max_mana_prisms: 400,
        });
        t.config.auto_dreamfire.as_mut().unwrap().replacements = replacements;
        t.project.slots[0].owned_grand_mode = grand;
        let mut game = Fake::default();
        assert_eq!(game.quote.owned, 0);
        assert_eq!(checkpoint_pods(&t.config, t.route.as_ref(), true), 1);
        assert!(purchase_quantity(&t, &game.quote).unwrap() > 0);
        let mut reentries = 0;
        let mut shop_task = t.clone();
        let (state, completed) = crate::runner::Runner::test_bond_settlement(
            t.config.clone(),
            t.route.clone(),
            15,
            |may_repeat| {
                t.observed_bond("阿拉什", 15, may_repeat, |project| {
                    Ok(if command {
                        rotation::referenced_slots(
                            project,
                            &serde_json::json!({"servantMemberId":"a"}),
                        )
                    } else {
                        Default::default()
                    })
                })
            },
            || {
                transact(&mut shop_task, &mut game, &mut |_| Ok(())).unwrap();
                assert_eq!(shop_task.summary.phase, MaintenancePhase::Returning);
                reentries += 1;
            },
        );
        assert_eq!(completed, 1);
        if allowed {
            assert_eq!((game.submissions, reentries), (1, 1));
        } else {
            assert!(matches!(state, RunnerState::Error { message } if message.contains("15 绊")));
            assert_eq!(
                (
                    game.submissions,
                    reentries,
                    shop_task.summary.mana_prisms_spent
                ),
                (0, 0, 0)
            );
        }
    }
}

#[test]
fn paused_fifteen_terminal_retry_rechecks_before_shop_or_reentry() {
    let mut task = bond_task();
    task.route = Some(route(false, "grand"));
    task.restock_requested = false;
    task.summary.phase = MaintenancePhase::Running;
    task.config.max_mission_runs = Some(2);
    task.config.storm_pod_restock = Some(crate::models::StormPodRestockSettings {
        enabled: true,
        max_purchases: 40,
        max_mana_prisms: 400,
    });
    let old = serde_json::to_value(&task).unwrap();
    assert!(old.get("pendingSuccessors").is_none());
    let mut task: MaintenanceTask = serde_json::from_value(old).unwrap();
    let config = task.config.clone();
    let (state, completed) = crate::runner::Runner::test_bond_settlement(
        config.clone(),
        task.route.clone(),
        15,
        |again| task.observed_bond("阿拉什", 15, again, |_| Ok(Default::default())),
        || panic!("no initial exchange"),
    );
    assert!(matches!(state, RunnerState::Error { .. }));
    task.record_progress(&config, completed, &Default::default());
    assert_eq!(task.summary.phase, MaintenancePhase::Paused);
    let mut disk = serde_json::to_vec(&task).unwrap();
    let mut game = Fake::default();
    let mut reentries = 0;
    for restock in [false, true] {
        let mut retry: MaintenanceTask = serde_json::from_slice(&disk).unwrap();
        assert_eq!(retry.pending_successors.get("a"), Some(&16));
        assert!(resumable_phase(&retry, "new-run"));
        retry.restock_requested = restock;
        if !restock {
            assert!(retry_on_current_party(&retry));
            assert!(should_reenter_route_on_paused_retry(
                crate::screen::Screen::Unknown,
                true,
                retry.route.is_some()
            ));
        }
        assert!(purchase_quantity(&retry, &game.quote).unwrap() > 0);
        let result = runtime::prepare_return(
            &mut retry,
            || Ok(vec![task.project.clone()]),
            |_| Ok(Default::default()),
            |s| transact(s, &mut game, &mut |_| Ok(())),
            |s| {
                disk = serde_json::to_vec(s).unwrap();
                Ok(())
            },
        )
        .map(|()| reentries += 1);
        assert!(result.unwrap_err().contains("15 绊候补"));
        let paused: MaintenanceTask = serde_json::from_slice(&disk).unwrap();
        assert_eq!(paused.summary.phase, MaintenancePhase::Paused);
        assert!(paused.summary.message.contains("15 绊候补"));
        assert_eq!(paused.summary.completed_runs, 1);
        assert_eq!(paused.summary.remaining_runs, Some(1));
        assert_eq!((game.submissions, game.exits, reentries), (0, 0, 0));
    }
}

#[test]
fn manual_resume_without_return_route_rechecks_saved_fifteen_seat_before_launch() {
    let mut task = bond_task();
    task.route = None;
    task.restock_requested = false;
    task.run_id = uuid::Uuid::new_v4().to_string();
    assert!(task
        .observed_bond("阿拉什", 15, true, |_| Ok(BTreeSet::new()))
        .is_err());
    assert_eq!(task.summary.phase, MaintenancePhase::Paused);
    let saved = serde_json::to_vec(&task).unwrap();
    for (replacements, protected, allowed) in [
        (vec![], false, false),
        (vec![2], true, false),
        (vec![2], false, true),
    ] {
        let mut retry: MaintenanceTask = serde_json::from_slice(&saved).unwrap();
        assert!(resumable_phase(&retry, "after-restart"));
        assert!(retry_on_current_party(&retry));
        assert!(!retry.config.rotates_bond_slots());
        let mut edited = retry.project.clone();
        edited.auto_dreamfire = Some(crate::models::AutoDreamfireSettings {
            replacements,
            ..Default::default()
        });
        let mut launches = 0;
        let mut disk = Vec::new();
        let result = retry
            .prepare_successors_for_retry(
                || Ok(vec![edited]),
                |_| {
                    Ok(if protected {
                        BTreeSet::from(["a".into()])
                    } else {
                        BTreeSet::new()
                    })
                },
                |task| {
                    disk = serde_json::to_vec(task).unwrap();
                    Ok(())
                },
            )
            .map(|()| {
                launches += 1;
                assert!(retry.config.rotates_bond_slots());
            });
        let persisted: MaintenanceTask = serde_json::from_slice(&disk).unwrap();
        assert_eq!(persisted.pending_successors.get("a"), Some(&16));
        assert_eq!(launches, usize::from(allowed));
        if allowed {
            assert!(persisted.config.rotates_bond_slots());
            assert_eq!(persisted.config.auto_dreamfire.unwrap().replacements, [2]);
        } else {
            assert_eq!(persisted.summary.phase, MaintenancePhase::Paused);
            assert_eq!(result.unwrap_err(), persisted.summary.message);
            assert!(persisted.summary.message.contains(if protected {
                "战斗指令"
            } else {
                "候补"
            }));
        }
    }
}

#[test]
fn manual_retry_reconciles_outstanding_receipts_before_rechecking_successors() {
    for purchase in [true, false] {
        let mut task = bond_task();
        task.summary.phase = MaintenancePhase::Paused;
        task.pending_successors.insert("a".into(), 16);
        task.restock_requested = false;
        task.summary.needs_verification = true;
        if purchase {
            task.purchase = Some(Fake::default().prepare(1).unwrap());
        } else {
            task.rotation_record = Some(serde_json::json!({"phase":"planned"}));
        }
        task.prepare_successors_for_retry(
            || panic!("do not replace settings while verifying a receipt"),
            |_| panic!("receipt must be verified first"),
            |_| panic!("do not overwrite an outstanding receipt"),
        )
        .unwrap();
        assert_eq!(task.purchase.is_some(), purchase);
        assert_eq!(task.rotation_record.is_some(), !purchase);
        assert_eq!(task.pending_successors.get("a"), Some(&16));
    }
}

#[derive(Default)]
struct RotationScreen {
    replaced: bool,
    selections: usize,
    verifications: usize,
}

impl rotation::RotationGame for RotationScreen {
    fn position(
        &mut self,
        _: &rotation::RotationPlan,
    ) -> Result<rotation::RotationPosition, String> {
        Ok(if self.replaced {
            rotation::RotationPosition::Replaced
        } else {
            rotation::RotationPosition::Original
        })
    }

    fn select(&mut self, _: &rotation::RotationPlan) -> Result<(), String> {
        self.selections += 1;
        self.replaced = true;
        Ok(())
    }

    fn verify(&mut self, _: &rotation::RotationPlan) -> Result<(), String> {
        assert!(self.replaced);
        self.verifications += 1;
        Ok(())
    }
}

fn planned_successor() -> MaintenanceTask {
    let mut task = bond_task();
    task.summary.phase = MaintenancePhase::Running;
    task.restock_requested = false;
    task.config.auto_dreamfire.as_mut().unwrap().replacements = vec![2];
    task.pending_successors.insert("a".into(), 16);
    let record = rotation::RotationRecord {
        phase: rotation::RotationPhase::Planned,
        plan: rotation::RotationPlan {
            target_bond_level: Some(15),
            slot_id: "a".into(),
            slot_index: 0,
            old_servant_id: 16,
            new_servant_id: 2,
            source_bond: rotation::BondGauge { level: 15, cap: 15 },
            candidate_bond: rotation::BondGauge { level: 9, cap: 10 },
            equipment_advice: None,
            drop_essence: false,
            candidate_cost: None,
            spare_after: None,
        },
        before_signatures: vec![vec![0]; 12],
    };
    task.rotation_record = Some(serde_json::to_value(record).unwrap());
    task.summary.needs_verification = true;
    serde_json::from_slice(&serde_json::to_vec(&task).unwrap()).unwrap()
}

fn resume_rotation(
    task: &mut MaintenanceTask,
    screen: &mut RotationScreen,
    saved: &Project,
    commands: serde_json::Value,
) -> Result<(), String> {
    let mut record = task.saved_rotation()?.unwrap();
    let projects = || Ok(vec![saved.clone()]);
    let protected = |project: &Project| Ok(rotation::referenced_slots(project, &commands));
    let mut disk = serde_json::to_vec(task).unwrap();
    let mut persist = |task: &MaintenanceTask| {
        disk = serde_json::to_vec(task).unwrap();
        Ok(())
    };
    let result = rotation::execute_rotation(screen, &mut record, &mut |record| {
        task.stage_rotation(
            record,
            projects,
            protected,
            |_, _| panic!("not autofill"),
            &mut persist,
        )
    })
    .and_then(|()| {
        let project = rotation::apply_plan(&task.project, &record.plan)?;
        task.settle_rotation(project, 1, projects, protected, &mut persist)
    });
    *task = serde_json::from_slice(&disk).unwrap();
    result
}

#[test]
fn original_team_never_selects_a_revoked_planned_successor_after_restart() {
    let mut task = planned_successor();
    task.pending_successors.clear(); // Discovered on the first TeamConfirm.
    let runner = task.config.clone();
    let mut saved = task.project.clone();
    saved.auto_dreamfire = Some(crate::models::AutoDreamfireSettings {
        replacements: vec![3],
        ..Default::default()
    });
    let mut screen = RotationScreen::default();
    let error = resume_rotation(&mut task, &mut screen, &saved, serde_json::json!([])).unwrap_err();
    assert!(error.contains("候补"));
    assert_eq!((screen.selections, screen.verifications), (0, 0));
    assert_eq!(task.summary.phase, MaintenancePhase::Paused);
    assert!(!task.summary.needs_verification);
    assert!(task.rotation_record.is_none());
    assert_eq!(task.pending_successors.get("a"), Some(&16));
    task.record_progress(&runner, 0, &Default::default());
    assert_eq!(task.config.auto_dreamfire.unwrap().replacements, [3]);
    assert_eq!(task.project.slots[0].servant_id, Some(16));
}

#[test]
fn original_team_never_selects_a_newly_command_locked_slot_after_restart() {
    let mut task = planned_successor();
    let mut saved = task.project.clone();
    saved.auto_dreamfire = task.config.auto_dreamfire.clone();
    let mut screen = RotationScreen::default();
    let commands = serde_json::json!([{"servantMemberId":"a"}]);
    let error = resume_rotation(&mut task, &mut screen, &saved, commands).unwrap_err();
    assert!(error.contains("战斗指令"));
    assert_eq!((screen.selections, screen.verifications), (0, 0));
    assert!(task.rotation_record.is_none());
    assert!(!task.summary.needs_verification);
    assert_eq!(task.summary.phase, MaintenancePhase::Paused);
}

#[test]
fn already_replaced_team_settles_before_checking_remaining_successors() {
    for other_pending in [false, true] {
        let mut task = planned_successor();
        if other_pending {
            task.pending_successors.insert("b".into(), 50);
            task.config
                .auto_dreamfire
                .as_mut()
                .unwrap()
                .whitelist_servant_ids
                .push(50);
        }
        let saved = task.project.clone(); // The saved successor policy was removed.
        let mut screen = RotationScreen {
            replaced: true,
            ..Default::default()
        };
        let result = resume_rotation(
            &mut task,
            &mut screen,
            &saved,
            serde_json::json!([{"servantMemberId":"a"}]),
        );
        assert_eq!((screen.selections, screen.verifications), (0, 1));
        assert_eq!(task.project.slots[0].servant_id, Some(2));
        assert_eq!(task.summary.rotations, 1);
        assert!(task.rotation_record.is_none());
        assert!(!task.summary.needs_verification);
        assert!(!task.pending_successors.contains_key("a"));
        assert!(task.config.auto_dreamfire.unwrap().replacements.is_empty());
        if other_pending {
            assert_eq!(task.pending_successors.get("b"), Some(&50));
            assert!(result.unwrap_err().contains("15 绊候补"));
            assert_eq!(task.summary.phase, MaintenancePhase::Paused);
        } else {
            result.unwrap();
        }
    }
}

#[test]
fn still_authorized_plan_selects_once_and_validates_the_replacement() {
    let mut task = planned_successor();
    let mut saved = task.project.clone();
    saved.auto_dreamfire = task.config.auto_dreamfire.clone();
    let mut screen = RotationScreen::default();
    resume_rotation(&mut task, &mut screen, &saved, serde_json::json!([])).unwrap();
    assert_eq!((screen.selections, screen.verifications), (1, 1));
    assert!(task.rotation_record.is_none());
    assert!(task.pending_successors.is_empty());
    assert_eq!(task.summary.rotations, 1);
}

#[test]
fn edited_successors_keep_original_authorization_until_verified_replacement() {
    let mut t = bond_task();
    assert!(t
        .observed_bond("阿拉什", 15, true, |_| Ok(Default::default()))
        .is_err());
    let mut edited = t.project.clone();
    edited.auto_dreamfire = Some(crate::models::AutoDreamfireSettings {
        enabled: true,
        whitelist_servant_ids: vec![2],
        replacements: vec![2],
        max_per_task: 5,
        ..Default::default()
    });
    t.refresh_successor_list(std::slice::from_ref(&edited))
        .unwrap();
    let policy = t.config.auto_dreamfire.as_ref().unwrap();
    assert_eq!(policy.whitelist_servant_ids, vec![16, 1]);
    assert_eq!(policy.max_per_task, 1);
    assert_eq!(policy.replacements, vec![2]);
    t.restock_requested = false;
    let retry = |t: &mut MaintenanceTask, locked: BTreeSet<String>| {
        runtime::prepare_return(
            t,
            || Ok(vec![edited.clone()]),
            |_| Ok(locked),
            |_| panic!("no shop"),
            |_| Ok(()),
        )
    };
    assert!(retry(&mut t, BTreeSet::from(["a".into()]))
        .unwrap_err()
        .contains("战斗指令"));
    retry(&mut t, Default::default()).unwrap();
    assert_eq!(t.summary.phase, MaintenancePhase::Returning);
    let mut party = t.project.clone();
    party.slots[1].servant_id = Some(3);
    t.accept_formation(party.clone());
    assert_eq!(t.pending_successors.get("a"), Some(&16));
    party.slots[0].servant_id = Some(2);
    t.accept_formation(party);
    assert!(t.pending_successors.is_empty());
}

#[test]
fn submitted_exchange_is_reconciled_before_fifteen_retry_without_repurchase() {
    let mut t = bond_task();
    t.pending_successors.insert("a".into(), 16);
    let mut game = Fake {
        fail_after: true,
        ..Fake::default()
    };
    assert!(transact(&mut t, &mut game, &mut |_| Ok(())).is_err());
    assert_eq!(t.summary.phase, MaintenancePhase::Submitted);
    let mut verified = None;
    let saved = t.project.clone();
    for visible in [false, true, true] {
        game.visible = visible;
        let error = runtime::prepare_return(
            &mut t,
            || Ok(vec![saved.clone()]),
            |_| Ok(Default::default()),
            |s| {
                transact(s, &mut game, &mut |receipt| {
                    verified = Some(receipt.clone());
                    Ok(())
                })
            },
            |_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(game.submissions, 1);
        if visible {
            assert!(error.contains("15 绊候补"));
            assert_eq!(t.summary.phase, MaintenancePhase::Paused);
            assert!(t.purchase.is_none());
            assert!(!t.restock_requested);
            assert_eq!((t.summary.purchased, t.summary.mana_prisms_spent), (9, 90));
        } else {
            assert!(error.contains("尚未确认到账"));
            assert!(t.purchase.is_some());
            assert!(t.summary.needs_verification);
            assert_eq!(t.summary.phase, MaintenancePhase::Submitted);
        }
    }
    // Restart after the receipt was saved but before the shop closed.
    let mut returning = verified.unwrap();
    assert_eq!(returning.summary.phase, MaintenancePhase::Returning);
    assert!(runtime::prepare_return(
        &mut returning,
        || Ok(vec![saved]),
        |_| Ok(Default::default()),
        |s| transact(s, &mut game, &mut |_| Ok(())),
        |_| Ok(()),
    )
    .is_err());
    assert_eq!(returning.summary.phase, MaintenancePhase::Paused);
    assert!(!returning.restock_requested);
    assert_eq!((game.submissions, game.exits), (1, 2));
}

#[test]
fn revoked_successor_is_persisted_only_after_the_submitted_purchase_is_settled() {
    let mut task = bond_task();
    task.pending_successors.insert("a".into(), 16);
    task.config.auto_dreamfire.as_mut().unwrap().replacements = vec![2];
    let mut game = Fake {
        fail_after: true,
        ..Default::default()
    };
    assert!(transact(&mut task, &mut game, &mut |_| Ok(())).is_err());
    let mut disk = serde_json::to_vec(&task).unwrap();
    let mut retry: MaintenanceTask = serde_json::from_slice(&disk).unwrap();
    let mut edited = retry.project.clone();
    edited.auto_dreamfire = Some(Default::default());
    let settled = std::cell::Cell::new(false);
    let error = runtime::prepare_return(
        &mut retry,
        || {
            assert!(settled.get());
            Ok(vec![edited])
        },
        |_| Ok(Default::default()),
        |task| {
            transact(task, &mut game, &mut |_| Ok(()))?;
            assert!(task.purchase.is_none());
            assert_eq!(task.summary.purchased, 9);
            settled.set(true);
            Ok(())
        },
        |task| {
            disk = serde_json::to_vec(task).unwrap();
            Ok(())
        },
    )
    .unwrap_err();
    assert!(error.contains("15 绊候补"));
    assert_eq!((game.submissions, game.exits), (1, 1));
    let paused: MaintenanceTask = serde_json::from_slice(&disk).unwrap();
    assert_eq!(paused.summary.phase, MaintenancePhase::Paused);
    assert_eq!(paused.summary.message, error);
    assert!(!paused.restock_requested && !paused.summary.needs_verification);
    assert!(paused.purchase.is_none());
    assert_eq!(paused.summary.purchased, 9);
    assert!(paused
        .config
        .auto_dreamfire
        .unwrap()
        .replacements
        .is_empty());
    assert_eq!(paused.pending_successors.get("a"), Some(&16));
}

#[test]
fn last_fight_needs_no_fifteen_successor() {
    let mut t = bond_task();
    t.config.max_mission_runs = Some(1);
    let (state, _) = crate::runner::Runner::test_bond_settlement(
        t.config.clone(),
        t.route.clone(),
        15,
        |may_repeat| {
            assert!(!may_repeat);
            t.observed_bond("阿拉什", 15, may_repeat, |_| panic!("no next team"))
        },
        || panic!("last fight must not restock"),
    );
    assert!(
        matches!(state, RunnerState::Running),
        "finish normal settlement"
    );
}

#[test]
fn autofill_keeps_max_bond_stop_for_command_grand_and_fixed_slots() {
    check_protected_bond_stop(10, false);
}

#[test]
fn protected_level_up_stop_records_one_completed_and_one_remaining() {
    check_protected_bond_stop(9, true);
}

fn check_protected_bond_stop(level: u32, stop_on_level_up: bool) {
    for lock in ["command", "grand", "fixed"] {
        let mut t = bond_task();
        t.config.auto_dreamfire = None;
        t.config.max_mission_runs = Some(2);
        t.config.stop_on_bond_level_up = stop_on_level_up;
        t.config.stop_on_bond_max_level = !stop_on_level_up;
        t.config.bond_rotation = Some(crate::models::BondRotationSettings {
            enabled: true,
            auto_fill: true,
            target_bond_level: Some(level),
            fixed_slot_ids: if lock == "fixed" {
                vec!["a".into()]
            } else {
                vec![]
            },
            ..Default::default()
        });
        t.project.slots[0].owned_grand_mode = lock == "grand";
        let (state, completed) = crate::runner::Runner::test_bond_settlement(
            t.config.clone(),
            t.route.clone(),
            level,
            |may_repeat| {
                assert!(may_repeat);
                let handling = t.observed_bond("阿拉什", level, may_repeat, |project| {
                    Ok(if lock == "command" {
                        rotation::referenced_slots(project, &serde_json::json!([
                            {"turns":[{"actions":[{"servantMemberId":"a","servantIsSupport":false}]}]}
                        ]))
                    } else {
                        Default::default()
                    })
                });
                assert_eq!(handling, Ok(BondHandling::Ordinary));
                handling
            },
            || panic!("protected servant must stop before repeat"),
        );
        assert!(matches!(state, RunnerState::Finished), "{lock}");
        assert_eq!(completed, 1);
        let config = t.config.clone();
        t.record_progress(&config, completed, &Default::default());
        assert_eq!(t.summary.completed_runs, 1);
        assert_eq!(t.summary.remaining_runs, Some(1));
        assert_eq!(t.config.max_mission_runs, Some(1));
    }
}

#[test]
fn returning_arrived_receipt_rechecks_refreshed_successors_and_preserves_arrival_on_pause() {
    for (label, revoke_replacements, lock_slot) in [
        ("command_lock", false, true),
        ("revoked_replacements", true, false),
    ] {
        let mut task = bond_task();
        task.route = Some(route(false, "old-ingress"));
        task.restock_requested = false;
        task.summary.phase = MaintenancePhase::Returning;
        task.config.auto_dreamfire.as_mut().unwrap().replacements = vec![2];
        task.pending_successors.insert("a".into(), 16);
        // Simulate crash + restart persistence round-trip before next runner starts.
        let mut task: MaintenanceTask =
            serde_json::from_slice(&serde_json::to_vec(&task).unwrap()).unwrap();
        let arrived_route = route(false, "fresh-support-token");
        assert!(can_reuse_arrival(&task, &arrived_route), "{label}");
        // Left at a refill dialog, the game may show another quest's by now.
        let mut at_dialog = arrived_route.clone();
        at_dialog.refill_dialog = true;
        assert!(!can_reuse_arrival(&task, &at_dialog), "{label}");

        let mut edited = task.project.clone();
        edited.auto_dreamfire = task.config.auto_dreamfire.clone();
        edited.auto_dreamfire.as_mut().unwrap().replacements = if revoke_replacements {
            vec![]
        } else {
            vec![2]
        };
        let commands = if lock_slot {
            serde_json::json!([
                {"turns":[{"actions":[{"servantMemberId":"a","servantIsSupport":false}]}]}
            ])
        } else {
            serde_json::json!([])
        };
        let mut persisted: Option<MaintenanceTask> = None;
        let err = prepare_arrived_resume(
            &mut task,
            || Ok(vec![edited.clone()]),
            |project| Ok(rotation::referenced_slots(project, &commands)),
            |saved| {
                persisted = Some(saved.clone());
                Ok(())
            },
        )
        .unwrap_err();
        if lock_slot {
            assert!(err.contains("战斗指令"), "{label}: {err}");
        } else {
            assert!(err.contains("候补"), "{label}: {err}");
        }
        let saved = persisted.expect("pause reason and refreshed settings must persist");
        assert_eq!(saved.summary.phase, MaintenancePhase::Returning, "{label}");
        assert_eq!(saved.summary.message, err, "{label}");
        assert_eq!(
            saved.config.auto_dreamfire.as_ref().unwrap().replacements,
            edited.auto_dreamfire.as_ref().unwrap().replacements,
            "{label}"
        );
        // Arrived support-page token stays reusable once the user fixes settings.
        assert!(can_reuse_arrival(&saved, &arrived_route), "{label}");
        assert!(resumable_phase(&saved, "fresh-run-after-restart"), "{label}");

        // Retry after fixing project settings succeeds and picks up refreshed replacements.
        let mut repaired = saved.clone();
        let mut fixed_project = edited;
        fixed_project.auto_dreamfire.as_mut().unwrap().replacements = vec![244];
        let mut persisted_ok: Option<MaintenanceTask> = None;
        prepare_arrived_resume(
            &mut repaired,
            || Ok(vec![fixed_project.clone()]),
            |_| Ok(Default::default()),
            |saved| {
                persisted_ok = Some(saved.clone());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            persisted_ok
                .unwrap()
                .config
                .auto_dreamfire
                .as_ref()
                .unwrap()
                .replacements,
            vec![244],
            "{label}"
        );
    }
}

#[test]
fn arrived_resume_preserves_outstanding_purchase_and_rotation_receipt_priority() {
    let arrived_route = route(false, "fresh-support-token");

    let mut purchase_task = bond_task();
    purchase_task.route = Some(route(false, "old-ingress"));
    purchase_task.summary.phase = MaintenancePhase::Submitted;
    purchase_task.purchase = Some(Fake::default().prepare(1).unwrap());
    purchase_task.pending_successors.insert("a".into(), 16);
    assert!(!can_reuse_arrival(&purchase_task, &arrived_route));
    assert!(prepare_arrived_resume(
        &mut purchase_task,
        || panic!("must not skip purchase receipt"),
        |_| panic!("must not skip purchase receipt"),
        |_| panic!("must not overwrite purchase receipt"),
    )
    .is_err());

    let mut rotation_task = planned_successor();
    rotation_task.route = Some(route(false, "old-ingress"));
    rotation_task.summary.phase = MaintenancePhase::Returning;
    assert!(can_reuse_arrival(&rotation_task, &arrived_route));
    prepare_arrived_resume(
        &mut rotation_task,
        || panic!("must reconcile outstanding rotation receipt first"),
        |_| panic!("must reconcile outstanding rotation receipt first"),
        |_| panic!("must not overwrite outstanding rotation receipt"),
    )
    .unwrap();
    assert!(rotation_task.rotation_record.is_some());
}

#[test]
fn raid_zero_pods_does_not_inherit_optional_chapter_restock() {
    let mut config = task().config;
    config.use_storm_pod = true;
    let mut raid = route(false, "raid");
    let activity = raid.activity.as_mut().unwrap();
    activity.kind = "raid".into();
    activity.storm_pods = 0;
    assert_eq!(required_pods(&config, Some(&raid)), 0);
    for repeat in [false, true] {
        assert_eq!(checkpoint_pods(&config, Some(&raid), repeat), 0);
    }
    assert_eq!(required_pods(&config, None), 1);
}

#[test]
fn an_expired_support_returns_to_the_quest_a_limited_number_of_times() {
    let mut s = task();
    s.summary.completed_runs = 15;
    assert!(!s.returns_from_refused_start());
    for _ in 0..3 {
        s.count_support_gone().unwrap();
        assert!(s.returns_from_refused_start());
    }
    assert!(s.count_support_gone().unwrap_err().contains("失效助战"));
    // A finished battle in between proves that the way back works.
    s.summary.completed_runs = 16;
    assert!(!s.returns_from_refused_start());
    s.count_support_gone().unwrap();
    assert!(s.returns_from_refused_start());

    let saved = serde_json::to_value(&s).unwrap();
    let restored: MaintenanceTask = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(restored.support_gone, s.support_gone);
    let mut old = saved;
    old.as_object_mut().unwrap().remove("supportGone");
    let old: MaintenanceTask = serde_json::from_value(old).unwrap();
    assert!(old.support_gone.is_none());
}
