use super::transaction::{apply, prepare, BondGame, SubmitFailure};
use super::*;
fn resume(
    state: &mut BondWorkflow,
    game: &mut Game,
    persist: &mut impl FnMut(&BondWorkflow) -> Result<(), String>,
    manual_returned: bool,
) -> Result<(), String> {
    transaction::resume(state, game, persist, manual_returned, |_| {
        panic!("ordinary continuation must not require a scheduler snapshot")
    })
}

struct Game {
    resumed_scheduled: bool,
    quote: BondQuote,
    confirmations: usize,
    previews: usize,
    disconnect_after_send: bool,
    stop_at_decision: Option<bool>,
    change_balance: bool,
    resumes: Vec<(u32, Option<u32>)>,
    resumed_maintenance_ids: Vec<Option<String>>,
    outcome_visible: bool,
    opened: bool,
    changed_after_preview: bool,
    activity_resources: Option<(u32, u32)>,
}
impl BondGame for Game {
    fn preview(&mut self, _: &str, _: u32) -> Result<BondQuote, String> {
        self.previews += 1;
        let mut quote = self.quote.clone();
        if self.change_balance && self.previews > 1 {
            quote.owned_qp += 1;
        }
        if self.changed_after_preview {
            quote.servant = "另一个从者".into();
        }
        Ok(quote)
    }
    fn confirm_once(&mut self, quote: &BondQuote) -> Result<(), SubmitFailure> {
        let submission = transaction::Submission::default();
        let cancel = crate::device_operation::OperationCancellation::default();
        submission.before_input(false, || cancel.check()).unwrap();
        if self.stop_at_decision == Some(false) {
            cancel.cancel();
        }
        submission
            .before_input(true, || cancel.check())
            .map_err(|e| submission.failure(cancel.is_cancelled(), e))?;
        self.confirmations += 1;
        self.quote.owned_lanterns -= quote.lanterns;
        self.quote.owned_qp -= quote.qp;
        self.quote.previous_cap = quote.next_cap;
        self.opened = true;
        if self.stop_at_decision == Some(true) {
            cancel.cancel();
            return Err(submission.failure(cancel.is_cancelled(), "已停止".into()));
        }
        if self.disconnect_after_send {
            return Err(SubmitFailure::AfterSend("发送后断连".into()));
        }
        Ok(())
    }
    fn opened(&mut self, quote: &BondQuote) -> Result<bool, String> {
        Ok(self.outcome_visible && self.opened && self.quote.previous_cap == quote.next_cap)
    }
    fn resume(&mut self, route: Option<&BondRoute>, config: RunConfig) -> Result<(), String> {
        if let Some(route) = route {
            if let (Some(activity), Some(resources)) =
                (&route.activity, &mut self.activity_resources)
            {
                super::super::cn_activity::tests::replay_return(
                    &crate::commands::quest_guide::ActivityQuest {
                        quest_id: route.quest_id,
                        title: route.title.clone(),
                        war: "冠位戴冠战\n弓兵".into(),
                        spot: String::new(),
                        recommend_lv: None,
                        kind: activity.kind.clone(),
                        ap: route.ap,
                        storm_pods: activity.storm_pods,
                    },
                    resources,
                )?;
            }
        }
        self.resumed_scheduled = config.scheduler_zero_spend;
        self.resumed_maintenance_ids
            .push(config.maintenance_id.clone());
        self.resumes.push((
            route.map(|r| r.quest_id).unwrap_or(0),
            config.max_mission_runs,
        ));
        Ok(())
    }
}
fn fixture() -> (BondWorkflow, Game) {
    let config:RunConfig=serde_json::from_value(serde_json::json!({"projectId":"team","servantSelections":[],"maxSupportScrolls":5,"repeatMission":true,"maxMissionRuns":8})).unwrap();
    let quote = BondQuote {
        servant: "测试从者".into(),
        level: 10,
        previous_cap: 10,
        next_cap: 11,
        lanterns: 1,
        owned_lanterns: 23,
        qp: 10000000,
        owned_qp: 20000000,
        portrait: vec![30; 360],
    };
    (
        BondWorkflow {
            executing: false,
            legacy_chapter_suspect: false,
            resume_started: false,
            origin: BondTicketOrigin::Ordinary,
            auto_policy: None,
            servant_id: None,
            prior_used_for_servant: 0,
            prior_used_in_task: 0,
            auto_submitted: false,
            id: "run-1".into(),
            run_id: "battle-1".into(),
            ember_workflow_id: None,
            maintenance_id: None,
            phase: BondPhase::AwaitingPreview,
            servant: quote.servant.clone(),
            level: 10,
            completed_runs: 3,
            remaining_runs: Some(5),
            quote: None,
            message: String::new(),
            route: Some(BondRoute {
                awaiting_entry: false,
                token: "route-test".into(),
                quest_id: 93040504,
                ap: 21,
                title: "禁果之园".into(),
                ember: false,
                activity: None,
                refill_dialog: false,
                serial: "test-device".into(),
                entered_at: 0,
            }),
            scheduled: config.scheduler_zero_spend,
            config,
        },
        Game {
            resumed_scheduled: false,
            quote,
            confirmations: 0,
            previews: 0,
            disconnect_after_send: false,
            stop_at_decision: None,
            change_balance: false,
            resumes: vec![],
            resumed_maintenance_ids: vec![],
            outcome_visible: true,
            opened: false,
            changed_after_preview: false,
            activity_resources: None,
        },
    )
}
#[test]
fn an_unused_submission_can_be_confirmed_again_but_a_spent_one_never() {
    let refused = transaction::Submission::default();
    refused.before_input(false, || Ok(())).unwrap();
    assert!(matches!(
        refused.failure(false, transaction::REFUSED.into()),
        SubmitFailure::BeforeSend(e) if e == transaction::REFUSED
    ));
    refused.before_input(true, || Ok(())).unwrap();
    assert!(matches!(
        refused.failure(false, transaction::REFUSED.into()),
        SubmitFailure::AfterSend(_)
    ));

    for spent in [false, true] {
        let (mut state, mut game) = fixture();
        prepare(&mut state, &mut game, &mut |_| Ok(())).unwrap();
        state.phase = BondPhase::Submitted;
        game.outcome_visible = false;
        if spent {
            game.quote.owned_lanterns -= 1;
        }
        let mut saved = Vec::new();
        let result = transaction::verify(&mut state, &mut game, &mut |s| {
            saved.push(s.phase.clone());
            Ok(())
        });
        assert!(result.is_err(), "neither case continues the run by itself");
        assert_eq!(game.confirmations, 0);
        if spent {
            assert_eq!(state.phase, BondPhase::Submitted);
            assert!(saved.is_empty());
        } else {
            assert_eq!(state.phase, BondPhase::AwaitingApproval);
            assert_eq!(saved, [BondPhase::AwaitingApproval]);
            game.outcome_visible = true;
            // The old check button, clicked again before the page refreshes.
            assert!(transaction::verify(&mut state, &mut game, &mut |_| Ok(())).is_err());
            assert_eq!(game.confirmations, 0);
            assert_eq!(state.phase, BondPhase::AwaitingApproval);
            apply(&mut state, &mut game, &mut |_| Ok(())).unwrap();
            assert_eq!(game.confirmations, 1);
            assert_eq!(state.phase, BondPhase::Opened);
        }
    }
}

#[test]
fn raid_preview_token_survives_failed_preflight_and_only_arrival_is_consumed() {
    let (mut state, _) = fixture();
    state.config.storm_pod_restock = None;
    let mut quote = state.route.take().unwrap();
    quote.awaiting_entry = true;
    quote.activity = Some(ActivityReturn {
        kind: "raid".into(),
        storm_pods: 0,
    });
    quote.quest_id = 4000806;
    quote.title = "大蛇·冻土 追忆战α".into();
    quote.ap = 40;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("last-quest.json");
    let read =
        |token, device| read_bound_route(&path, Some(device), Some(token), Some(&state.config));
    write_json_atomic(&path, &Some(&quote), "test").unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(read("stale", "test-device").is_err());
    assert!(read("route-test", "other-device").is_err());
    for _ in 0..2 {
        let preview = read("route-test", "test-device").unwrap().unwrap();
        assert!(!preview.is_raid());
        let mut config = state.config.clone();
        assert!(cn_activity_start::select_raid_preview(&mut config, &preview, Server::Jp).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    let preview = read("route-test", "test-device").unwrap().unwrap();
    let mut config = state.config.clone();
    let target = cn_activity_start::select_raid_preview(&mut config, &preview, Server::Cn).unwrap();
    assert_eq!(
        (target.quest_id, target.ap, target.storm_pods),
        (4000806, 40, 0)
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    quote.awaiting_entry = false;
    quote.token = "arrival".into();
    write_json_atomic(&path, &Some(&quote), "test").unwrap();
    assert!(read("route-test", "test-device").is_err());
    assert!(
        read_bound_route(&path, Some("test-device"), Some("arrival"), None)
            .unwrap()
            .unwrap()
            .is_raid()
    );
    assert!(read("arrival", "test-device").is_err());
}

#[test]
fn only_explicit_matching_one_time_route_can_bind_a_battle() {
    let (state, _) = fixture();
    assert!(bind_route(state.route.clone(), Some("test-device"), None)
        .unwrap()
        .is_none());
    assert!(bind_route(
        state.route.clone(),
        Some("test-device"),
        Some("old-or-other-quest-token")
    )
    .is_err());
    assert!(bind_route(
        state.route.clone(),
        Some("another-device"),
        Some("route-test")
    )
    .is_err());
    assert_eq!(
        bind_route(state.route.clone(), Some("test-device"), Some("route-test"))
            .unwrap()
            .unwrap()
            .quest_id,
        93040504
    );
    assert!(bind_route(None, Some("test-device"), Some("route-test")).is_err());
}
#[test]
fn maintenance_identity_survives_lantern_restart_without_public_config_authorization() {
    let (mut state, mut game) = fixture();
    state.maintenance_id = Some("maintenance-task-1".into());
    state.config.maintenance_id = state.maintenance_id.clone();
    prepare(&mut state, &mut game, &mut |_| Ok(())).unwrap();
    apply(&mut state, &mut game, &mut |_| Ok(())).unwrap();
    let serialized = serde_json::to_value(&state).unwrap();
    assert!(serialized["config"].get("maintenanceId").is_none());
    let mut reopened: BondWorkflow = serde_json::from_value(serialized.clone()).unwrap();
    assert!(reopened.config.maintenance_id.is_none());
    resume(&mut reopened, &mut game, &mut |_| Ok(()), false).unwrap();
    assert_eq!(
        game.resumed_maintenance_ids,
        vec![Some("maintenance-task-1".into())]
    );
    assert_eq!(game.resumes, vec![(93040504, Some(5))]);
    let mut legacy = serialized;
    legacy.as_object_mut().unwrap().remove("maintenanceId");
    let legacy: BondWorkflow = serde_json::from_value(legacy).unwrap();
    assert!(legacy.maintenance_id.is_none());
}

#[test]
fn activity_identity_and_remaining_runs_survive_lantern_and_restart() {
    for (kind, id, pods) in [("grand", 94150841, 1), ("raid", 1000850, 0)] {
        let (mut state, mut game) = fixture();
        let route = state.route.as_mut().unwrap();
        route.quest_id = id;
        route.title = "冠位钻研战〔弓兵〕 Ⅰ".into();
        route.ap = 40;
        game.activity_resources = Some((130, 9));
        route.activity = Some(ActivityReturn {
            kind: kind.into(),
            storm_pods: pods,
        });
        prepare(&mut state, &mut game, &mut |_| Ok(())).unwrap();
        apply(&mut state, &mut game, &mut |_| Ok(())).unwrap();
        let mut restored: BondWorkflow =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(
            restored
                .route
                .as_ref()
                .unwrap()
                .activity
                .as_ref()
                .unwrap()
                .kind,
            kind
        );
        resume(&mut restored, &mut game, &mut |_| Ok(()), false).unwrap();
        assert_eq!(game.resumes, [(id, Some(5))]);
        assert_eq!(game.activity_resources, Some((90, 9 - pods)));
        assert_eq!(
            (game.quote.owned_lanterns, game.quote.owned_qp),
            (22, 10000000)
        );
        assert_eq!(game.confirmations, 1);
    }
}
#[test]
fn simulated_bond_resources_open_same_servant_and_resume_only_remaining_runs() {
    let (mut state, mut game) = fixture();
    let mut history = vec![];
    let mut persist = |s: &BondWorkflow| {
        history.push(s.phase.clone());
        Ok(())
    };
    prepare(&mut state, &mut game, &mut persist).unwrap();
    assert_eq!(game.quote.owned_lanterns, 23);
    apply(&mut state, &mut game, &mut persist).unwrap();
    resume(&mut state, &mut game, &mut persist, false).unwrap();
    assert_eq!(game.quote.owned_lanterns, 22);
    assert_eq!(game.quote.owned_qp, 10000000);
    assert_eq!(game.quote.previous_cap, 11);
    assert_eq!(game.resumes, [(93040504, Some(5))]);
    assert_eq!(
        history,
        [
            BondPhase::AwaitingApproval,
            BondPhase::Submitted,
            BondPhase::Opened,
            BondPhase::Resuming,
            BondPhase::Finished
        ]
    );
    assert!(apply(&mut state, &mut game, &mut |_| Ok(())).is_err());
    assert!(resume(&mut state, &mut game, &mut |_| Ok(()), false).is_err());
    assert_eq!(game.confirmations, 1);
}
#[test]
fn lost_result_and_restart_do_not_consume_a_second_lantern() {
    let (mut state, mut game) = fixture();
    let mut saved = vec![];
    let mut persist = |s: &BondWorkflow| {
        saved.push(serde_json::to_vec(s).unwrap());
        Ok(())
    };
    prepare(&mut state, &mut game, &mut persist).unwrap();
    game.outcome_visible = false;
    assert!(apply(&mut state, &mut game, &mut persist).is_err());
    let mut restarted: BondWorkflow = serde_json::from_slice(saved.last().unwrap()).unwrap();
    game.outcome_visible = true;
    apply(&mut restarted, &mut game, &mut |_| Ok(())).unwrap();
    resume(&mut restarted, &mut game, &mut |_| Ok(()), false).unwrap();
    assert_eq!(game.confirmations, 1);
    assert_eq!(game.quote.owned_lanterns, 22);
    assert_eq!(game.resumes.len(), 1);
}
#[test]
fn verified_result_is_persisted_before_leaving_it_or_resuming() {
    let (mut state, mut game) = fixture();
    prepare(&mut state, &mut game, &mut |_| Ok(())).unwrap();
    let mut saved = Vec::new();
    let error = apply(&mut state, &mut game, &mut |s| {
        if s.phase == BondPhase::Opened {
            return Err("result receipt write failed".into());
        }
        saved = serde_json::to_vec(s).unwrap();
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error, "result receipt write failed");
    assert_eq!(game.confirmations, 1);
    assert!(game.resumes.is_empty());

    let mut restored: BondWorkflow = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.phase, BondPhase::Submitted);
    // A fresh adapter can verify a manually selected matching target page;
    // it must not submit another lantern while retrying a saved receipt.
    apply(&mut restored, &mut game, &mut |_| Ok(())).unwrap();
    assert_eq!(restored.phase, BondPhase::Opened);
    assert_eq!(game.confirmations, 1);
    assert_eq!(game.quote.owned_lanterns, 22);
    assert!(game.resumes.is_empty());
}
#[test]
fn changed_target_or_failed_receipt_write_prevents_resource_consumption() {
    let (mut state, mut game) = fixture();
    prepare(&mut state, &mut game, &mut |_| Ok(())).unwrap();
    game.changed_after_preview = true;
    assert!(apply(&mut state, &mut game, &mut |_| Ok(())).is_err());
    game.changed_after_preview = false;
    assert!(apply(&mut state, &mut game, &mut |_| Err("disk full".into())).is_err());
    assert_eq!(game.confirmations, 0);
    assert_eq!(game.quote.owned_lanterns, 23);
}
#[test]
fn resume_preserves_remaining_ap_item_budget() {
    let (mut state, _) = fixture();
    state.config.ap_recovery_limits.gold = Some(2);
    state.config.ap_recovery_limits.rainbow = Some(0);
    preserve_recovery_budget(
        &mut state.config,
        &crate::runner::BattleRunApRecoveryUsage {
            gold: 1,
            ..Default::default()
        },
    );
    assert_eq!(state.config.ap_recovery_limits.gold, Some(1));
    assert_eq!(state.config.ap_recovery_limits.rainbow, Some(0));
    assert_eq!(state.config.ap_recovery_limits.silver, None);
}
#[test]
fn manual_return_preserves_remaining_runs_without_claiming_an_automatic_route() {
    let (mut state, mut game) = fixture();
    state.route = None;
    prepare(&mut state, &mut game, &mut |_| Ok(())).unwrap();
    apply(&mut state, &mut game, &mut |_| Ok(())).unwrap();
    resume(&mut state, &mut game, &mut |_| Ok(()), false).unwrap();
    assert_eq!(state.phase, BondPhase::Opened);
    assert!(game.resumes.is_empty());
    assert!(state.message.contains("手动"));
    resume(&mut state, &mut game, &mut |_| Ok(()), true).unwrap();
    assert_eq!(game.resumes, [(0, Some(5))]);
    assert_eq!(game.confirmations, 1);
}

#[test]
fn final_completed_run_does_not_add_an_extra_battle() {
    let (mut state, mut game) = fixture();
    state.remaining_runs = Some(0);
    prepare(&mut state, &mut game, &mut |_| Ok(())).unwrap();
    apply(&mut state, &mut game, &mut |_| Ok(())).unwrap();
    resume(&mut state, &mut game, &mut |_| Ok(()), false).unwrap();
    assert!(game.resumes.is_empty());
}

fn auto_fixture() -> (BondWorkflow, Game) {
    let (mut state, mut game) = fixture();
    state.auto_policy = Some(AutoDreamfireSettings {
        enabled: true,
        whitelist_servant_ids: vec![7],
        ..Default::default()
    });
    state.servant_id = Some(7);
    state.maintenance_id = Some("task".into());
    game.quote.owned_qp = 60_000_000;
    game.quote.owned_lanterns = 6;
    (state, game)
}

fn rejected(mut state: BondWorkflow, mut game: Game) -> String {
    let error = transaction::auto_apply(&mut state, &mut game, &mut |_| Ok(())).unwrap_err();
    assert_eq!(game.confirmations, 0);
    assert!(game.resumes.is_empty());
    assert!(matches!(
        state.phase,
        BondPhase::AwaitingPreview | BondPhase::AwaitingApproval
    ));
    error
}

#[test]
fn auto_requires_explicit_nonempty_whitelist_and_enabled_policy() {
    for (enabled, ids) in [(true, vec![]), (false, vec![7]), (true, vec![8])] {
        let (mut s, game) = auto_fixture();
        let policy = s.auto_policy.as_mut().unwrap();
        policy.enabled = enabled;
        policy.whitelist_servant_ids = ids;
        rejected(s, game);
    }
}

#[test]
fn auto_opens_mash_only_when_she_is_ticked_herself() {
    let (mut s, game) = auto_fixture();
    s.servant_id = Some(1);
    assert!(rejected(s, game).contains("白名单"));

    let (mut s, mut game) = auto_fixture();
    s.servant_id = Some(1);
    s.auto_policy.as_mut().unwrap().whitelist_servant_ids = vec![1];
    transaction::auto_apply(&mut s, &mut game, &mut |_| Ok(())).unwrap();
    assert_eq!(game.confirmations, 1);
}

#[test]
fn auto_rejects_exhausted_or_malformed_limits() {
    for (one, total, used_one, used_total) in [
        (1, 10, 1, 1),
        (5, 1, 0, 1),
        (0, 1, 0, 0),
        (6, 10, 0, 0),
        (5, 11, 0, 0),
        (1, 0, 0, 0),
    ] {
        let (mut s, game) = auto_fixture();
        let policy = s.auto_policy.as_mut().unwrap();
        policy.max_per_servant = one;
        policy.max_per_task = total;
        s.prior_used_for_servant = used_one;
        s.prior_used_in_task = used_total;
        rejected(s, game);
    }
}

#[test]
fn auto_checks_lantern_reserve_after_exactly_one_lantern() {
    for (cost, owned, reserve) in [(1, 5, 5), (0, 10, 5), (2, 10, 5), (1, 0, 0)] {
        let (mut s, mut game) = auto_fixture();
        game.quote.lanterns = cost;
        game.quote.owned_lanterns = owned;
        s.auto_policy.as_mut().unwrap().min_lanterns_reserve = reserve;
        rejected(s, game);
    }
}

#[test]
fn auto_checks_positive_qp_cost_affordability_and_balance_after_debit() {
    for (cost, balance) in [(10_000_000, 59_999_999), (0, 60_000_000), (u64::MAX, 1)] {
        let (s, mut game) = auto_fixture();
        game.quote.qp = cost;
        game.quote.owned_qp = balance;
        rejected(s, game);
    }
}

#[test]
fn auto_requires_matching_servant_and_current_cap_plus_one_at_ten_through_fourteen() {
    for (level, cap, next) in [(9, 9, 10), (15, 15, 16), (10, 11, 12), (10, 10, 12)] {
        let (mut s, mut game) = auto_fixture();
        s.level = level;
        game.quote.level = level;
        game.quote.previous_cap = cap;
        game.quote.next_cap = next;
        rejected(s, game);
    }
    let (s, mut game) = auto_fixture();
    game.changed_after_preview = true;
    rejected(s, game);
}

#[test]
fn auto_rejects_a_second_read_change_even_when_both_balances_are_sufficient() {
    let (s, mut game) = auto_fixture();
    game.change_balance = true;
    assert!(rejected(s, game).contains("已变化"));
}

#[test]
fn auto_submission_requires_a_successful_write_ahead_receipt() {
    let (mut s, mut game) = auto_fixture();
    let error = transaction::auto_apply(&mut s, &mut game, &mut |s| {
        if s.phase == BondPhase::Submitted {
            Err("磁盘已满".into())
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert_eq!(error, "磁盘已满");
    assert_eq!((game.previews, game.confirmations), (2, 0));
}

#[test]
fn auto_after_send_disconnect_survives_restart_and_can_only_verify() {
    let (mut s, mut game) = auto_fixture();
    game.disconnect_after_send = true;
    let mut disk = Vec::new();
    let error = transaction::auto_apply(&mut s, &mut game, &mut |s| {
        disk = serde_json::to_vec(s).unwrap();
        Ok(())
    })
    .unwrap_err();
    assert!(error.contains("断连"));
    let mut s: BondWorkflow = serde_json::from_slice(&disk).unwrap();
    assert_eq!(s.phase, BondPhase::Submitted);
    assert!(s.auto_submitted);
    assert!(transaction::auto_apply(&mut s, &mut game, &mut |_| Ok(())).is_err());
    assert!(prepare(&mut s, &mut game, &mut |_| Ok(())).is_err());
    game.outcome_visible = false;
    assert!(apply(&mut s, &mut game, &mut |_| Ok(())).is_err());
    game.outcome_visible = true;
    apply(&mut s, &mut game, &mut |_| Ok(())).unwrap();
    assert_eq!(s.phase, BondPhase::Opened);
    // The third read only compared the balances. It never confirms again.
    assert_eq!((game.previews, game.confirmations), (3, 1));
    assert_eq!(
        (game.quote.owned_lanterns, game.quote.owned_qp),
        (5, 50_000_000)
    );
}

#[test]
fn auto_at_both_reserve_boundaries_opens_once_and_resumes_remaining_runs() {
    let (mut s, mut game) = auto_fixture();
    let mut phases = Vec::new();
    transaction::auto_apply(&mut s, &mut game, &mut |s| {
        phases.push(s.phase.clone());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        phases,
        [
            BondPhase::AwaitingApproval,
            BondPhase::Submitted,
            BondPhase::Opened
        ]
    );
    resume(&mut s, &mut game, &mut |_| Ok(()), false).unwrap();
    assert_eq!(game.resumes, [(93040504, Some(5))]);
    assert_eq!(game.resumed_maintenance_ids, [Some("task".into())]);
    assert_eq!((game.previews, game.confirmations), (2, 1));
}

#[test]
fn cancellation_before_and_after_decision_never_continues_the_run() {
    for sent in [false, true] {
        let (mut state, mut game) = auto_fixture();
        game.stop_at_decision = Some(sent);
        let mut disk = Vec::new();
        let error = transaction::auto_apply(&mut state, &mut game, &mut |s| {
            disk = serde_json::to_vec(s).unwrap();
            Ok(())
        })
        .unwrap_err();
        let mut saved: BondWorkflow = serde_json::from_slice(&disk).unwrap();
        assert_eq!(game.previews, 2);
        assert_eq!(game.confirmations, usize::from(sent));
        assert_eq!(saved.auto_submitted, sent);
        if sent {
            assert_eq!(saved.phase, BondPhase::Submitted);
            assert!(transaction::close(&mut saved, |_| panic!("unverified receipt")).is_err());
        } else {
            assert_eq!(error, transaction::STOPPED);
            assert_eq!(saved.phase, BondPhase::AwaitingApproval);
        }
        assert!(resume(&mut saved, &mut game, &mut |_| Ok(()), false).is_err());
        assert!(game.resumes.is_empty());
    }
}

fn interrupted_return(file: &Path) -> (BondWorkflow, Game) {
    let (mut state, mut game) = auto_fixture();
    transaction::auto_apply(&mut state, &mut game, &mut |s| save(file, s)).unwrap();
    resume(
        &mut state,
        &mut game,
        &mut |s| {
            save(file, s)?;
            Err("interrupted before navigation".into())
        },
        false,
    )
    .unwrap_err();
    let saved = read_json_or_default::<Option<BondWorkflow>>(file, "梦火续刷")
        .unwrap()
        .unwrap();
    assert_eq!(saved.phase, BondPhase::Resuming);
    (saved, game)
}

fn maintenance_journal(file: &Path, state: &BondWorkflow, run_id: &str) -> serde_json::Value {
    let task = serde_json::json!({
        "summary": { "id":"task", "phase":"running", "message":"继续原任务",
            "completedRuns":3, "remainingRuns":5, "purchased":0, "manaPrismsSpent":0,
            "purchaseLimit":0, "manaPrismLimit":0, "rotations":0, "needsVerification":false,
            "dreamfiresUsed":1 },
        "serial":"test-device", "runId":run_id, "segmentBase":3, "config":state.config,
        "project":{"id":"team","name":"测试","slots":[]}, "perRunPods":0,
        "dreamfireUsageByServant":{"7":1}
    });
    write_json_atomic(
        &file.with_file_name("battle-maintenance.json"),
        &task,
        "维护任务",
    )
    .unwrap();
    task
}

#[test]
fn unrelated_battle_or_its_result_cannot_finish_a_resuming_dreamfire() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bond.json");
    let (mut saved, mut game) = interrupted_return(&file);
    let other_id = uuid::Uuid::new_v4();
    let other = BattleRunHandle::new(other_id, RunnerState::Running, None);
    assert!(!reconcile_return(&file, &mut saved, &other, false, &LegacyBondTicketSuspects::default()).unwrap());
    let maintenance = dir.path().join("battle-maintenance.json");
    let close = |s: &BondWorkflow| {
        super::super::cn_battle_maintenance::cancel_dreamfire_at(&maintenance, s)
    };
    let mut orphan = saved.clone();
    transaction::close(&mut orphan, close).unwrap();
    assert_eq!(orphan.phase, BondPhase::Cancelled);
    assert!(!maintenance.exists());
    let mut task = maintenance_journal(&file, &saved, &other_id.to_string());
    task["activeBondWorkflowId"] = "another-ticket".into();
    task["resumedRunId"] = other_id.to_string().into();
    write_json_atomic(
        &dir.path().join("battle-maintenance.json"),
        &task,
        "维护任务",
    )
    .unwrap();
    for capture in [false, true] {
        assert!(!reconcile_return(&file, &mut saved, &other, capture, &LegacyBondTicketSuspects::default()).unwrap());
        assert_eq!(saved.phase, BondPhase::Resuming);
        assert!(saved.auto_submitted && saved.quote.is_some());
    }
    assert!(apply(&mut saved, &mut game, &mut |_| Ok(())).is_err());
    assert!(transaction::auto_apply(&mut saved, &mut game, &mut |_| Ok(())).is_err());
    transaction::close(&mut saved, close).unwrap();
    assert_eq!(saved.phase, BondPhase::Cancelled);
    assert_eq!(
        read_json_or_default::<serde_json::Value>(&maintenance, "维护任务").unwrap(),
        task
    );
    assert_eq!(game.confirmations, 1);
}

#[test]
fn successful_bound_segment_receipt_recovers_if_final_bond_write_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bond.json");
    let (mut saved, mut game) = interrupted_return(&file);
    let next_id = uuid::Uuid::new_v4();
    let next = BattleRunHandle::new(next_id, RunnerState::Running, None);
    let before = std::fs::read(&file).unwrap();
    maintenance_journal(&file, &saved, &next_id.to_string());
    // Even a new bound ID is not evidence that this ticket started it.
    assert!(!reconcile_return(&file, &mut saved, &next, false, &LegacyBondTicketSuspects::default()).unwrap());
    resume(&mut saved, &mut game, &mut |s| save(&file, s), true).unwrap();
    assert_eq!(saved.phase, BondPhase::Finished);
    for run in [&next, &*RunnerHandle::new_idle().current] {
        std::fs::write(&file, &before).unwrap();
        let mut restored = serde_json::from_slice(&before).unwrap();
        assert!(reconcile_return(&file, &mut restored, run, false, &LegacyBondTicketSuspects::default()).unwrap());
        assert_eq!(restored.phase, BondPhase::Finished);
        assert!(resume(&mut restored, &mut game, &mut |_| Ok(()), true).is_err());
    }
    assert_eq!(game.confirmations, 1);
    assert_eq!(game.resumes, [(0, Some(5))]);
}

#[test]
fn crash_before_binding_retries_or_closes_without_replaying_a_spend() {
    for manual in [None, Some(false), Some(true)] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bond.json");
        let (mut saved, mut game) = interrupted_return(&file);
        let task = maintenance_journal(&file, &saved, &saved.run_id);
        assert!(
            !reconcile_return(
                &file,
                &mut saved,
                &RunnerHandle::new_idle().current,
                false,
                &LegacyBondTicketSuspects::default(),
            )
            .unwrap()
        );
        assert_eq!(saved.phase, BondPhase::Resuming);
        assert!(prepare(&mut saved, &mut game, &mut |_| Ok(())).is_err());
        assert!(apply(&mut saved, &mut game, &mut |_| Ok(())).is_err());
        assert!(transaction::auto_apply(&mut saved, &mut game, &mut |_| Ok(())).is_err());
        if let Some(manual) = manual {
            resume(&mut saved, &mut game, &mut |_| Ok(()), manual).unwrap();
            assert_eq!(game.resumes, [(if manual { 0 } else { 93040504 }, Some(5))]);
            assert_eq!(saved.phase, BondPhase::Finished);
        } else {
            transaction::close(&mut saved, |s| {
                assert_eq!(s.phase, BondPhase::Resuming);
                assert!(s.auto_submitted);
                super::super::cn_battle_maintenance::cancel_dreamfire_at(
                    &dir.path().join("battle-maintenance.json"),
                    s,
                )
            })
            .unwrap();
            assert_eq!(saved.phase, BondPhase::Cancelled);
            assert!(game.resumes.is_empty());
        }
        assert!(saved.auto_submitted && saved.quote.is_some());
        assert_eq!(game.confirmations, 1);
        assert_eq!(game.quote.owned_lanterns, 5);
        let current: serde_json::Value =
            read_json_or_default(&dir.path().join("battle-maintenance.json"), "维护任务").unwrap();
        assert_eq!(
            current["dreamfireUsageByServant"],
            task["dreamfireUsageByServant"]
        );
        assert_eq!(current["summary"]["dreamfiresUsed"], 1);
    }
}

#[test]
fn stopped_before_opening_does_not_send_either_input() {
    let submission = transaction::Submission::default();
    let cancel = crate::device_operation::OperationCancellation::default();
    cancel.cancel();
    let error = submission
        .before_input(false, || cancel.check())
        .unwrap_err();
    assert!(
        matches!(submission.failure(true, error), SubmitFailure::BeforeSend(e) if e == transaction::STOPPED)
    );
}

#[test]
fn scheduler_dreamfire_reloads_provenance_and_rejects_edited_spells_before_return() {
    use crate::commands::projects::ConfigExportEntry;
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("bond.json");
    let (mut ticket, mut game) = fixture();
    ticket.scheduled = true;
    ticket.config.scheduler_zero_spend = true;
    ticket.phase = BondPhase::Opened;
    save(&journal, &ticket).unwrap();
    let mut restored = read_json_or_default::<Option<BondWorkflow>>(&journal, "梦火续刷")
        .unwrap()
        .unwrap();
    assert!(!restored.config.scheduler_zero_spend);
    let mut team = json!({"project":{"id":"team","name":"普通"},
        "battleScenes":[{"id":"scene","turns":[{"id":"1","preparationActions":[]}]}]});
    let spell = json!({"id":"cs","type":"commandSpell","spell":"restore","target":"servant_1"});
    team["battleScenes"][0]["turns"][0]["preparationActions"] = json!([spell]);
    let read = |v: &serde_json::Value| -> Result<ConfigExportEntry, String> {
        Ok(serde_json::from_value(v.clone()).unwrap())
    };
    for manual in [false, true] {
        let err = transaction::resume(&mut restored, &mut game, &mut |_| Ok(()), manual, |id| {
            assert_eq!(id, "team");
            read(&team)
        })
        .unwrap_err();
        assert!(err.contains("令咒"));
        assert_eq!(restored.phase, BondPhase::Opened);
        assert!(game.resumes.is_empty());
    }
    let edited = team.clone();
    team["battleScenes"][0]["turns"][0]["preparationActions"] = json!([]);
    transaction::resume(&mut restored, &mut game, &mut |_| Ok(()), false, |_| {
        read(&team)
    })
    .unwrap();
    assert!(game.resumed_scheduled);
    assert_eq!(game.resumes, [(93040504, Some(5))]);
    let mut config = restored.config;
    config.scheduler_zero_spend = game.resumed_scheduled;
    use super::super::cn_ember_workflow::continuation_start;
    assert!(
        matches!(continuation_start(config.clone(), |_| read(&edited)), Err(e) if e.contains("令咒"))
    );
    let start = continuation_start(config, |_| read(&team)).unwrap();
    assert!(matches!(start, BattleStart::Scheduled { config, .. } if config.scheduler_zero_spend));
}

#[test]
fn fifteen_and_replacements_never_authorize_dreamfire() {
    let (mut state, game) = auto_fixture();
    state.auto_policy.as_mut().unwrap().replacements = vec![8];
    assert!(transaction::auto_eligible(state.auto_policy.as_ref().unwrap(), 8, 0, 0).is_err());
    state.level = 15;
    assert!(rejected(state, game).contains("10～14"));
}

#[test]
fn chapter_journal_closes_only_unsubmitted_inactive_tickets_and_cannot_authorize_ipc() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bond.json");
    for phase in [
        BondPhase::AwaitingPreview,
        BondPhase::AwaitingApproval,
        BondPhase::Submitted,
        BondPhase::Opened,
        BondPhase::Resuming,
        BondPhase::Finished,
        BondPhase::Cancelled,
    ] {
        let (mut ticket, _) = fixture();
        assert!(ensure_capture_allowed(&ticket.config).is_ok());
        ticket.config.chapter_clear = true;
        assert!(ensure_capture_allowed(&ticket.config).is_err());
        ticket.phase = phase.clone();
        save(&file, &ticket).unwrap();
        let original = std::fs::read(&file).unwrap();
        let raw: serde_json::Value = serde_json::from_slice(&original).unwrap();
        let ipc: RunConfig = serde_json::from_value(raw["config"].clone()).unwrap();
        assert!(!ipc.chapter_clear);
        let mut restored: BondWorkflow = serde_json::from_slice(&original).unwrap();
        assert!(restored.config.chapter_clear);
        let suspects = LegacyBondTicketSuspects::default();
        restored.executing = true;
        assert!(!reconcile_chapter_ticket(&file, &mut restored, &suspects).unwrap());
        restored.executing = false;
        let closed = reconcile_chapter_ticket(&file, &mut restored, &suspects).unwrap();
        if matches!(
            phase,
            BondPhase::AwaitingPreview | BondPhase::AwaitingApproval
        ) {
            assert!(closed);
            let saved: BondWorkflow =
                serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            assert_eq!(saved.phase, BondPhase::Cancelled);
            assert_eq!(saved.message, "0 AP 首通清理不使用梦火续刷，已自动关闭");
            assert!(!reconcile_chapter_ticket(&file, &mut restored, &suspects).unwrap());
        } else {
            assert!(!closed);
            assert_eq!(std::fs::read(&file).unwrap(), original);
        }
    }
    let suspects = LegacyBondTicketSuspects::default();
    let (mut ticket, _) = fixture();
    ticket.origin = BondTicketOrigin::ChapterClear;
    ticket.config.chapter_clear = false;
    ticket.phase = BondPhase::AwaitingPreview;
    save(&file, &ticket).unwrap();
    let mut restored: BondWorkflow = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(restored.origin, BondTicketOrigin::ChapterClear);
    assert!(reconcile_chapter_ticket(&file, &mut restored, &suspects).unwrap());
    assert_eq!(restored.phase, BondPhase::Cancelled);
}

#[test]
fn legacy_markerless_ticket_flags_suspect_without_cancelling_ordinary_or_legacy_disk_state() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("workflows/bond.json");
    let suspects = LegacyBondTicketSuspects::default();
    let (mut ticket, _) = fixture();
    ticket.completed_runs = 1;
    ticket.remaining_runs = Some(0);
    ticket.config.max_mission_runs = Some(1);
    ticket.config.repeat_mission = false;
    ticket.config.verify_skill_activation = true;
    ticket.config.stop_on_bond_max_level = true;
    ticket.route.as_mut().unwrap().ap = 0;
    assert!(!reconcile_chapter_ticket(&file, &mut ticket, &suspects).unwrap());
    assert!(!ticket.legacy_chapter_suspect);
    let mut chapter = serde_json::json!({
        "serial":"test-device", "config":ticket.config, "attemptId":"attempt",
        "awaitingVerification":true,
        "workflow":{"id":"clear","chapterId":405,"chapterName":"章节","projectId":"team",
            "stage":"paused","quests":[],"currentQuestId":93040504,"completedQuests":0,
            "skippedQuests":0,"totalQuests":1,"battleRuns":0,"message":"待核对"},
        "prior":{"questId":93040504,"ap":0,"title":"禁果之园","spot":"地点","progress":0,
            "total":2,"rewardClaimed":false,"firstClearCrystal":true,"evidence":"已确认"}
    });
    let journal = dir.path().join("chapter-clear-workflow.json");
    chapter["serial"] = "other-device".into();
    write_json_atomic(&journal, &chapter, "模拟章节").unwrap();
    assert!(!reconcile_chapter_ticket(&file, &mut ticket, &suspects).unwrap());
    assert!(!ticket.legacy_chapter_suspect);
    chapter["serial"] = "test-device".into();

    // 1. An explicit Ordinary 1-run ticket coexisting with a matching legacy chapter
    // workflow is NEVER cancelled and NEVER flagged as a legacy chapter suspect.
    chapter["workflow"]["stage"] = "interrupted".into();
    chapter["bondRotation"] = serde_json::Value::Null;
    write_json_atomic(&journal, &chapter, "模拟章节").unwrap();
    save(&file, &ticket).unwrap();
    let ordinary_bytes = std::fs::read(&file).unwrap();
    let mut ordinary_restored: BondWorkflow = serde_json::from_slice(&ordinary_bytes).unwrap();
    assert_eq!(ordinary_restored.origin, BondTicketOrigin::Ordinary);
    assert!(!reconcile_chapter_ticket(&file, &mut ordinary_restored, &suspects).unwrap());
    assert!(!ordinary_restored.legacy_chapter_suspect);
    assert_eq!(ordinary_restored.phase, BondPhase::AwaitingPreview);
    assert_eq!(std::fs::read(&file).unwrap(), ordinary_bytes);

    // 2. A pre-v0.38.5 ticket without an explicit origin deserializes as LegacyUnknown.
    let mut legacy_json = serde_json::to_value(&ticket).unwrap();
    legacy_json.as_object_mut().unwrap().remove("origin");
    let legacy_bytes = serde_json::to_vec(&legacy_json).unwrap();
    std::fs::write(&file, &legacy_bytes).unwrap();
    let project = crate::commands::projects::new_project("队伍".into(), false, Default::default());
    let rotation = super::super::cn_chapter_clear::test_rotation_journal(project);
    for (stage, state) in [
        ("battling", serde_json::Value::Null),
        ("stopped", serde_json::Value::Null),
        ("battling", rotation.clone()),
        ("paused", rotation.clone()),
        ("interrupted", rotation.clone()),
    ] {
        chapter["workflow"]["stage"] = stage.into();
        chapter["bondRotation"] = state;
        write_json_atomic(&journal, &chapter, "模拟章节").unwrap();
        let mut legacy: BondWorkflow = serde_json::from_slice(&legacy_bytes).unwrap();
        assert_eq!(legacy.origin, BondTicketOrigin::LegacyUnknown);
        assert!(!reconcile_chapter_ticket(&file, &mut legacy, &suspects).unwrap(), "{stage}");
        assert!(!legacy.legacy_chapter_suspect, "{stage}");
        assert_eq!(std::fs::read(&file).unwrap(), legacy_bytes);
    }

    // Matching legacy paused/interrupted chapter workflow sets legacy_chapter_suspect
    // in memory only, stays sticky across chapter stop/resume, keeps suppression on failed
    // writes, and never writes legacyChapterSuspect to bond.json when saved/cancelled.
    for stage in ["paused", "interrupted"] {
        chapter["workflow"]["stage"] = stage.into();
        chapter["bondRotation"] = serde_json::Value::Null;
        write_json_atomic(&journal, &chapter, "模拟章节").unwrap();
        let mut legacy: BondWorkflow = serde_json::from_slice(&legacy_bytes).unwrap();
        assert!(!reconcile_chapter_ticket(&file, &mut legacy, &suspects).unwrap(), "{stage}");
        assert!(legacy.legacy_chapter_suspect, "{stage}");
        assert_eq!(legacy.phase, BondPhase::AwaitingPreview);
        assert_eq!(std::fs::read(&file).unwrap(), legacy_bytes);
        let ipc_val = serde_json::to_value(&legacy).unwrap();
        assert_eq!(ipc_val.get("legacyChapterSuspect"), Some(&serde_json::json!(true)));

        for changed in ["stopped", "battling"] {
            chapter["workflow"]["stage"] = changed.into();
            write_json_atomic(&journal, &chapter, "模拟章节").unwrap();
            let mut reread: BondWorkflow = serde_json::from_slice(&legacy_bytes).unwrap();
            assert!(!reconcile_chapter_ticket(&file, &mut reread, &suspects).unwrap());
            assert!(reread.legacy_chapter_suspect, "sticky after {changed}");
        }

        // Failed atomic write must NOT clear the sticky suspect marker.
        let blocked_dir = dir.path().join("blocked-dir");
        std::fs::write(&blocked_dir, b"not-a-dir").unwrap();
        let bad_path = blocked_dir.join("bond.json");
        suspects.insert(&bad_path, &legacy.id);
        let mut failing = legacy.clone();
        failing.phase = BondPhase::Cancelled;
        assert!(save_with_suspects(&bad_path, &failing, &suspects).is_err());
        assert!(suspects.contains(&bad_path, &legacy.id));

        // Manually cancelling/saving MUST NOT persist legacyChapterSuspect to bond.json
        // and clears the sticky marker once persisted.
        legacy.phase = BondPhase::Cancelled;
        save_with_suspects(&file, &legacy, &suspects).unwrap();
        assert!(!suspects.contains(&file, &legacy.id));
        let saved_raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert!(saved_raw.get("legacyChapterSuspect").is_none());
        std::fs::write(&file, &legacy_bytes).unwrap();
    }
}

#[test]
fn ordinary_opened_receipt_survives_another_manual_bond_capture() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bond.json");
    let (mut prior, game) = fixture();
    prior.quote = Some(game.quote);
    for phase in [BondPhase::Submitted, BondPhase::Opened, BondPhase::Resuming] {
        prior.phase = phase;
        save(&file, &prior).unwrap();
        let before = std::fs::read(&file).unwrap();
        let (mut new, _) = fixture();
        new.id = "later-run".into();
        let result = store_capture(&file, |_| Ok(()), || save(&file, &new));
        assert!(result.unwrap_err().contains("待核对"));
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }
    prior.phase = BondPhase::Cancelled;
    save(&file, &prior).unwrap();
    let (new, _) = fixture();
    store_capture(&file, |_| Ok(()), || save(&file, &new)).unwrap();
}
