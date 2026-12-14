use super::purchase::{purchase_quantity, transact, ShopGame};
use super::runtime::{
    claim_activity, requires_shop, resumable_phase, retry_on_current_party, reuse_arrival,
    should_reenter_route_on_paused_retry,
};
use super::*;
#[test]
fn failed_initial_navigation_can_retry_but_uncertain_consumption_keeps_journal() {
    let mut task = task();
    task.config.activity_quest = Some(crate::models::ActivityQuestTarget {
        quest_id: 700,
        ap: 40,
        storm_pods: 1,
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
fn task() -> MaintenanceTask {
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
            dreamfires_used: 0,
            dreamfire_limit: 0,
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
        rotation_record: None,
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
fn route(awaiting: bool, token: &str) -> BondRoute {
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
    state.summary.remaining_runs = remaining_missions(&state.config, 0);
    assert_eq!(state.summary.remaining_runs, Some(1));
    assert_eq!(purchase_quantity(&state, &quote()).unwrap(), 1);
    assert_eq!(remaining_missions(&state.config, 1), Some(0));
    state.config.repeat_mission = true;
    assert_eq!(remaining_missions(&state.config, 1), None);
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

#[test]
fn dreamfire_precedes_rotation_only_for_authorized_servants_with_both_budgets() {
    use BondHandling::*;
    let mut t = task();
    assert_eq!(t.bond_handling(Some(7), 10, true), Rotate);
    t.config.auto_dreamfire = Some(crate::models::AutoDreamfireSettings {
        enabled: true,
        whitelist_servant_ids: vec![7, 1],
        ..Default::default()
    });
    assert!(enabled(&t.config));
    assert_eq!(t.bond_handling(Some(7), 10, true), Dreamfire(7));
    assert_eq!(t.bond_handling(Some(7), 14, false), Dreamfire(7));
    assert_eq!(t.bond_handling(Some(7), 9, true), Rotate);
    assert_eq!(t.bond_handling(Some(7), 15, true), Rotate);
    assert_eq!(t.bond_handling(Some(1), 10, true), Rotate);
    assert_eq!(t.bond_handling(Some(8), 10, true), Rotate);
    assert_eq!(t.bond_handling(Some(8), 10, false), Ordinary);
    t.dreamfire_usage_by_servant.insert(7, 1);
    assert_eq!(t.bond_handling(Some(7), 10, true), Rotate);
    t.dreamfire_usage_by_servant.clear();
    t.summary.dreamfires_used = 1;
    assert_eq!(t.bond_handling(Some(7), 10, true), Rotate);
    assert_eq!(t.bond_handling(Some(7), 10, false), Ordinary);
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
            let rotate = super::super::cn_bond_rotation::eligible_slot_for_observation(
                &t.project, &rotation, name, level,
            );
            assert_eq!(t.bond_handling(Some(servant.id), level, rotate), expected);
        }
    }
}
