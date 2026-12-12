use super::transaction::{apply, prepare, resume, BondGame, SubmitFailure};
use super::*;
struct Game {
    quote: BondQuote,
    confirmations: usize,
    resumes: Vec<(u32, Option<u32>)>,
    resumed_maintenance_ids: Vec<Option<String>>,
    outcome_visible: bool,
    opened: bool,
    changed_after_preview: bool,
    activity_resources: Option<(u32, u32)>,
}
impl BondGame for Game {
    fn preview(&mut self, _: &str, _: u32) -> Result<BondQuote, String> {
        let mut quote = self.quote.clone();
        if self.changed_after_preview {
            quote.servant = "另一个从者".into();
        }
        Ok(quote)
    }
    fn confirm_once(&mut self, quote: &BondQuote) -> Result<(), SubmitFailure> {
        self.confirmations += 1;
        self.quote.owned_lanterns -= quote.lanterns;
        self.quote.owned_qp -= quote.qp;
        self.quote.previous_cap = quote.next_cap;
        self.opened = true;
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
                        kind: activity.kind.clone(),
                        ap: route.ap,
                        storm_pods: activity.storm_pods,
                    },
                    resources,
                )?;
            }
        }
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
                serial: "test-device".into(),
                entered_at: 0,
            }),
            config,
        },
        Game {
            quote,
            confirmations: 0,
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
