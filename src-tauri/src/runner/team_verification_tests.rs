use super::*;

fn project() -> Project {
    serde_json::from_value(serde_json::json!({"id": "project", "name": "测试"})).unwrap()
}

fn issue() -> TeamCheckIssue {
    TeamCheckIssue {
        slot_index: Some(2),
        kind: TeamCheckKind::Servant,
        grand_ce_slot: None,
        expected_name: "测试从者".into(),
        reason: "未匹配到预期对象".into(),
    }
}

#[test]
fn mystic_code_stops_at_the_first_matching_icon() {
    let templates = [
        PathBuf::from("item-female.png"),
        PathBuf::from("item-male.png"),
    ];
    for (index, matching_template) in templates.iter().enumerate() {
        let mut checked = Vec::new();
        let failure = mystic_code_check_failure(&templates, |path| {
            checked.push(path.to_path_buf());
            Ok(path == matching_template)
        });
        assert_eq!(failure, None);
        assert_eq!(checked, templates[..=index]);
    }

    assert_eq!(
        mystic_code_check_failure(&templates, |_| Ok(false)).as_deref(),
        Some("未匹配到预期御主礼装")
    );
}

#[test]
fn mystic_code_accepts_an_available_match_even_if_the_other_icon_fails() {
    let templates = [
        PathBuf::from("item-female.png"),
        PathBuf::from("item-male.png"),
    ];
    let failed_template = &templates[0];
    assert_eq!(
        mystic_code_check_failure(&templates, |path| {
            if path == failed_template {
                Err("无法读取模板".into())
            } else {
                Ok(true)
            }
        }),
        None
    );
    assert_eq!(
        mystic_code_check_failure(&templates[1..], |_| Ok(true)),
        None
    );
    assert_eq!(
        mystic_code_check_failure(&[], |_| panic!("没有可匹配的图标")).as_deref(),
        Some("缺少御主礼装图片，请更新资源")
    );
}

#[test]
fn empty_and_support_slots_are_skipped_and_unconfigured_ordinary_ce_is_ignored() {
    let mut project = project();
    project.slots[0].craft_essence_id = Some(1);
    project.slots[2].servant_id = Some(1);
    project.slots[2].craft_essence_id = Some(1);
    for server in [Server::Cn, Server::Jp] {
        assert!(build_team_check_targets(&project, None, None, server)
            .unwrap()
            .formation
            .is_empty());
    }
    project.slots[4].servant_id = Some(1);
    for server in [Server::Cn, Server::Jp] {
        let plan = build_team_check_targets(&project, None, None, server).unwrap();
        assert!(plan.owned_grand.is_empty());
        let [target] = plan.formation.as_slice() else {
            panic!("expected only the configured servant target");
        };
        assert_eq!(target.slot_index, 4);
        assert_eq!(target.kind, TeamCheckKind::Servant);
        assert!(target.template_paths.is_empty());
    }
}

#[test]
fn only_grand_members_ce_is_excluded() {
    let mut project = project();
    project.advanced_mode = true;
    for index in [0, 4] {
        project.slots[index].servant_id = Some(1);
        project.slots[index].craft_essence_id = Some(1);
    }
    project.grand_servants = serde_json::from_value(serde_json::json!([{
        "memberId": project.slots[4].id, "slotIndex": 0, "servantId": 1, "isSupport": false
    }]))
    .unwrap();
    // Stable member identity wins over stale position, never servant id alone.
    let targets = build_team_check_targets(&project, None, None, Server::Jp)
        .unwrap()
        .formation;
    assert_eq!(
        targets
            .iter()
            .map(|t| (t.slot_index, t.kind.clone()))
            .collect::<Vec<_>>(),
        vec![
            (0, TeamCheckKind::Servant),
            (0, TeamCheckKind::CraftEssence),
            (4, TeamCheckKind::Servant)
        ]
    );
    project.grand_servants[0].member_id = None;
    project.grand_servants[0].slot_index = 4;
    assert_eq!(
        build_team_check_targets(&project, None, None, Server::Jp)
            .unwrap()
            .formation
            .len(),
        3
    );
    project.advanced_mode = false;
    assert_eq!(
        build_team_check_targets(&project, None, None, Server::Jp)
            .unwrap()
            .formation
            .len(),
        4
    );
}

#[test]
fn owned_grand_mode_verifies_only_servant_identity_with_three_configured_ces() {
    let mut project = project();
    project.slots[0].servant_id = Some(1);
    project.slots[0].craft_essence_id = Some(1);
    project.slots[0].owned_grand_mode = true;
    project.slots[0].owned_grand_bond_craft_essence_id = Some(2);
    project.slots[0].owned_grand_craft_essence_id = Some(3);

    let plan = build_team_check_targets(&project, None, None, Server::Jp).unwrap();
    assert!(plan.owned_grand.is_empty());
    assert_eq!(plan.formation.len(), 1);
    assert_eq!(plan.formation[0].slot_index, 0);
    assert_eq!(plan.formation[0].kind, TeamCheckKind::Servant);

    project.slots[0].owned_grand_mode = false;
    let targets = build_team_check_targets(&project, None, None, Server::Jp)
        .unwrap()
        .formation;
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[1].kind, TeamCheckKind::CraftEssence);
}

#[test]
fn cn_owned_grand_preserves_the_positions_of_configured_ces() {
    let mut project = project();
    let slot = &mut project.slots[3];
    slot.servant_id = Some(1);
    slot.owned_grand_mode = true;
    slot.craft_essence_id = Some(1);
    slot.owned_grand_craft_essence_id = Some(3);
    let dir = tempfile::tempdir().unwrap();
    let ce_dir = dir.path().join("1");
    std::fs::create_dir(&ce_dir).unwrap();
    let card = ce_dir.join("card_ce.png");
    std::fs::write(&card, []).unwrap();

    let plan = build_team_check_targets(&project, None, Some(dir.path()), Server::Cn).unwrap();
    assert_eq!(plan.formation.len(), 1);
    assert_eq!(plan.formation[0].kind, TeamCheckKind::Servant);
    let [member] = plan.owned_grand.as_slice() else {
        panic!("expected one owned grand slot");
    };
    assert_eq!(member.servant.slot_index, 3);
    assert_eq!(member.servant.expected_name, plan.formation[0].expected_name);
    assert_eq!(
        member.servant.template_paths,
        plan.formation[0].template_paths
    );
    assert_eq!(
        member.slots.each_ref().map(|slot| slot.id),
        [Some(1), None, Some(3)]
    );
    assert_eq!(member.slots[0].template_path.as_ref(), Some(&card));
    assert_eq!(member.slots[1].name, "空位");
    assert!(member.slots[2].template_path.is_none());
}

#[test]
fn cn_owned_grand_skips_popup_when_all_ce_slots_are_unconfigured() {
    let mut project = project();
    project.slots[3].servant_id = Some(1);
    project.slots[3].owned_grand_mode = true;

    let plan = build_team_check_targets(&project, None, None, Server::Cn).unwrap();
    assert!(plan.owned_grand.is_empty());
    assert_eq!(plan.formation.len(), 1);
    assert_eq!(plan.formation[0].slot_index, 3);
    assert_eq!(plan.formation[0].kind, TeamCheckKind::Servant);
}

#[test]
fn accepts_all_ascensions_and_costumes_and_resolves_configured_ce() {
    let dir = tempfile::tempdir().unwrap();
    let servant_dir = dir.path().join("1");
    std::fs::create_dir(&servant_dir).unwrap();
    for name in [
        "narrow_servant_1.png",
        "narrow_servant_2.png",
        "narrow_servant_800150.png",
        "face_servant_1.png",
        "card_ce.png",
    ] {
        std::fs::write(servant_dir.join(name), []).unwrap();
    }
    let mut project = project();
    project.slots[0].servant_id = Some(1);
    project.slots[0].craft_essence_id = Some(1);
    let targets = build_team_check_targets(&project, Some(dir.path()), Some(dir.path()), Server::Jp)
        .unwrap()
        .formation;
    assert_eq!(targets[0].template_paths.len(), 3);
    assert_eq!(
        targets[1].template_paths,
        vec![servant_dir.join("card_ce.png")]
    );
}

#[test]
fn decisions_are_scoped_to_run_and_check_and_consumed_once() {
    let mut control = TeamVerificationControl::default();
    let report = control.block(vec![issue(), issue()]);
    assert_eq!(report.issues.len(), 2);
    assert!(control
        .resolve("old-run", report.check_id, TeamVerificationDecision::Skip)
        .is_err());
    assert!(control
        .resolve(
            &report.run_id,
            report.check_id + 1,
            TeamVerificationDecision::Retry
        )
        .is_err());
    control
        .resolve(
            &report.run_id,
            report.check_id,
            TeamVerificationDecision::Retry,
        )
        .unwrap();
    assert!(control
        .resolve(
            &report.run_id,
            report.check_id,
            TeamVerificationDecision::Skip
        )
        .is_err());
    assert!(matches!(
        control.take_decision(),
        Some(TeamVerificationDecision::Retry)
    ));
    assert!(!control.skipped);
    assert!(control.report.is_none());
    assert!(control.take_decision().is_none());
    let next = control.block(vec![issue()]);
    assert!(control
        .resolve(
            &report.run_id,
            report.check_id,
            TeamVerificationDecision::Skip
        )
        .is_err());
    control
        .resolve(&next.run_id, next.check_id, TeamVerificationDecision::Skip)
        .unwrap();
    control.take_decision();
    assert!(control.skipped); // The same control survives repeated quests.
    assert!(!TeamVerificationControl::default().skipped);
}

#[test]
fn pause_retains_live_state_until_retry_skip_or_stop() {
    let paused = runner_lifecycle_transition(
        RunnerState::Running,
        RunnerLifecycleEvent::VerificationBlocked,
    );
    assert_eq!(paused.next, RunnerState::Paused);
    assert_eq!(paused.next.status(), "paused");
    assert_eq!(
        runner_lifecycle_transition(
            paused.next.clone(),
            RunnerLifecycleEvent::VerificationResolved
        )
        .next,
        RunnerState::Running
    );
    assert_eq!(
        runner_lifecycle_transition(paused.next, RunnerLifecycleEvent::StopRequested).next,
        RunnerState::Idle
    );
}

#[test]
fn resume_resets_load_wait_without_resetting_start_attempts() {
    let start = Instant::now();
    let mut battle = BattleState::new();
    battle.transition(BattleFlowEvent::QuestStartTapped {
        source: BattleLoadSource::TeamConfirm,
        at: start,
    });
    battle.observe_battle_load(Screen::Unknown, start, 3);
    battle.observe_battle_load(Screen::Unknown, start, 3);
    let resumed = start + Duration::from_secs(100);
    battle.resume_after_team_verification(resumed);
    assert_eq!(
        battle.observe_battle_load(Screen::TeamConfirm, resumed, 3),
        BattleLoadGate::Waiting
    );
    assert_eq!(
        battle.observe_battle_load(Screen::TeamConfirm, resumed + Duration::from_secs(3), 10),
        BattleLoadGate::Waiting
    );
    assert_eq!(
        battle.observe_battle_load(Screen::TeamConfirm, resumed + Duration::from_secs(4), 10),
        BattleLoadGate::RetryStart { attempt: 2 }
    );
}

#[test]
fn camel_case_report_aligns_frontend_and_sidecar() {
    let mut control = TeamVerificationControl::default();
    let report = control.block(vec![TeamCheckIssue {
        slot_index: None,
        kind: TeamCheckKind::MysticCode,
        grand_ce_slot: None,
        expected_name: "迦勒底战斗服".into(),
        reason: "未匹配到预期御主礼装".into(),
    }]);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["runId"], report.run_id);
    assert_eq!(json["checkId"], 1);
    assert_eq!(json["issues"][0]["slotIndex"], serde_json::Value::Null);
    assert_eq!(json["issues"][0]["kind"], "mysticCode");
    assert_eq!(json["issues"][0]["expectedName"], "迦勒底战斗服");
    let issue: TeamCheckIssue = serde_json::from_value(serde_json::json!({
        "slotIndex": 4, "kind": "craftEssence", "expectedName": "宝石翁", "reason": "未匹配到预期对象"
    })).unwrap();
    assert_eq!(issue.kind, TeamCheckKind::CraftEssence);
    assert_eq!(issue.slot_index, Some(4));
    assert!(matches!(
        serde_json::from_str::<TeamVerificationDecision>("\"skip\"").unwrap(),
        TeamVerificationDecision::Skip
    ));
}

#[test]
fn failure_evidence_keeps_exact_checked_frame_and_overwrites_previous_record() {
    let directory = tempfile::tempdir().unwrap();
    let frame = directory.path().join("checked.png");
    let output = directory.path().join("evidence");
    std::fs::write(&frame, b"the frame before the dialog").unwrap();
    let evidence = serde_json::json!({"recognition": {"checks": [{"score": 0.74, "threshold": 0.8, "bestTemplate": "narrow_servant_1.png"}]}});
    save_team_check_evidence(&output, &frame, &evidence).unwrap();
    assert_eq!(
        std::fs::read(output.join("last.png")).unwrap(),
        b"the frame before the dialog"
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(output.join("last.json")).unwrap()).unwrap();
    assert_eq!(saved, evidence);
    std::fs::write(&frame, b"the next failed check").unwrap();
    save_team_check_evidence(&output, &frame, &serde_json::json!({"issues": []})).unwrap();
    assert_eq!(
        std::fs::read(output.join("last.png")).unwrap(),
        b"the next failed check"
    );
    assert_eq!(std::fs::read_dir(output).unwrap().count(), 2);
}

#[test]
fn unloaded_artwork_gets_fresh_attempts_and_continues_as_soon_as_ready() {
    let start = Instant::now();
    let mut wait = TeamArtworkLoadWait::default();
    assert_eq!(wait.observe(true, start), TeamArtworkLoadGate::Waiting);
    assert_eq!(
        wait.observe(true, start + Duration::from_millis(300)),
        TeamArtworkLoadGate::Waiting
    );
    assert_eq!(
        wait.observe(false, start + Duration::from_millis(600)),
        TeamArtworkLoadGate::Ready
    );
    // A successful check resets the grace window for the next entry.
    assert_eq!(
        wait.observe(true, start + Duration::from_secs(20)),
        TeamArtworkLoadGate::Waiting
    );
}

#[test]
fn persistent_mismatch_pauses_after_a_bounded_wait_without_lowering_thresholds() {
    let start = Instant::now();
    let mut wait = TeamArtworkLoadWait::default();
    assert_eq!(wait.observe(true, start), TeamArtworkLoadGate::Waiting);
    assert_eq!(
        wait.observe(true, start + Duration::from_millis(2999)),
        TeamArtworkLoadGate::Waiting
    );
    assert_eq!(
        wait.observe(true, start + Duration::from_secs(3)),
        TeamArtworkLoadGate::Blocked
    );
    assert_eq!(
        wait.observe(true, start + Duration::from_secs(30)),
        TeamArtworkLoadGate::Blocked
    );
    // Matching at the deadline still passes; the timeout never overrides evidence.
    assert_eq!(
        wait.observe(false, start + Duration::from_secs(30)),
        TeamArtworkLoadGate::Ready
    );
    // The user's Retry gets a new bounded waiting window.
    let mut retried = TeamArtworkLoadWait::default();
    assert_eq!(
        retried.observe(true, start + Duration::from_secs(60)),
        TeamArtworkLoadGate::Waiting
    );
}

#[test]
fn team_verification_skip_is_internal_but_part_of_the_checkpoint_digest() {
    let mut config = RunConfig::from_project(&project());
    let original = serde_json::to_value(&config).unwrap();
    assert!(original.get("skipTeamVerification").is_none());
    config.skip_team_verification = true;
    let internal = serde_json::to_value(&config).unwrap();
    assert_eq!(internal["skipTeamVerification"], true);
    let incoming: RunConfig = serde_json::from_value(internal).unwrap();
    assert!(!incoming.skip_team_verification);
    assert_eq!(serde_json::to_value(incoming).unwrap(), original);
}

#[test]
fn static_team_verification_skip_is_internal_and_omitted_by_default() {
    let mut config = RunConfig::from_project(&project());
    let original = serde_json::to_value(&config).unwrap();
    assert!(!config.skip_static_team_verification);
    assert!(original.get("skipStaticTeamVerification").is_none());
    config.skip_static_team_verification = true;
    let internal = serde_json::to_value(&config).unwrap();
    assert_eq!(internal["skipStaticTeamVerification"], true);
    assert!(internal.get("skipTeamVerification").is_none());
    let incoming: RunConfig = serde_json::from_value(internal).unwrap();
    assert!(!incoming.skip_static_team_verification);
    assert_eq!(serde_json::to_value(incoming).unwrap(), original);
}

#[test]
fn runtime_skip_waives_owned_grand_checks_without_a_frame_or_tap() {
    let mut project = project();
    project.slots[0].servant_id = Some(1);
    project.slots[0].owned_grand_mode = true;
    project.slots[0].craft_essence_id = Some(1);
    for static_skip in [false, true] {
        let run = BattleRunHandle::new(uuid::Uuid::new_v4(), RunnerState::Paused, Some(1));
        let mut config = RunConfig::from_project(&project);
        config.skip_static_team_verification = static_skip;
        let mut runner = Runner::cancel_on_detection(config, &run);
        runner.team_check_targets =
            build_team_check_targets(&project, None, None, Server::Cn).unwrap();
        assert_eq!(runner.team_check_targets.owned_grand.len(), 1);
        let report = run.team_verification.lock_or_recover().block(vec![issue()]);
        run.team_verification
            .lock_or_recover()
            .resolve(
                &report.run_id,
                report.check_id,
                TeamVerificationDecision::Skip,
            )
            .unwrap();
        assert!(matches!(
            runner.take_team_verification_decision(),
            Some(TeamVerificationDecision::Skip)
        ));
        assert!(!runner.config.skip_team_verification);
        let mut result = runner.check_team(Path::new("unused"));
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(runner.check_owned_grand_ces(&mut result, dir.path()), None);
        assert!(result.issues.is_empty());
        assert!(!runner.is_cancelled());
    }
}

#[test]
fn new_runner_honors_inherited_skip_without_marking_a_new_decision() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
    let mut config = RunConfig::from_project(&project());
    assert!(!config.skip_team_verification);
    config.skip_team_verification = true;
    config.mystic_code_id = Some(1);
    let mut runner = Runner::cancel_on_detection(config, &run);
    assert!(runner.team_check_skipped());
    assert!(runner.check_team(Path::new("unused")).issues.is_empty());
    assert!(!run.team_verification.lock_or_recover().is_skipped());
}

#[test]
fn stop_during_team_verification_clears_report_and_emits_idle_status() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Paused, Some(1));
    let runner = Runner::cancel_on_detection(RunConfig::from_project(&project()), &run);
    run.team_verification.lock_or_recover().block(vec![issue()]);
    // stop_automation signals the shared cancellation flag while paused.
    run.cancel.store(true, Ordering::Relaxed);
    let mut events = Vec::new();
    runner.run_with_terminal_status(|runner, _, _| {
        assert!(runner.team_verification.lock_or_recover().report.is_none());
        events.push(runner.state.lock_or_recover().status());
    });
    assert_eq!(events, ["idle"]);
    assert!(run.team_verification.lock_or_recover().report.is_none());
    assert_eq!(run.state.lock_or_recover().status(), "idle");
}

#[test]
fn chapter_skip_keeps_skill_checkpoint_config_stable_when_resuming() {
    let mut config = RunConfig::from_project(&project());
    config.chapter_clear = true;
    assert!(serde_json::to_value(&config)
        .unwrap()
        .get("skipTeamVerification")
        .is_none());
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Paused, Some(1));
    let mut runner = Runner::cancel_on_detection(config.clone(), &run);
    let report = run.team_verification.lock_or_recover().block(vec![issue()]);
    run.team_verification
        .lock_or_recover()
        .resolve(
            &report.run_id,
            report.check_id,
            TeamVerificationDecision::Skip,
        )
        .unwrap();
    runner.take_team_verification_decision().unwrap();
    config.skip_team_verification = run.team_verification.lock_or_recover().is_skipped();
    assert!(config.skip_team_verification);
    assert_eq!(
        serde_json::to_vec(&runner.config).unwrap(),
        serde_json::to_vec(&config).unwrap()
    );
}

#[test]
fn skipped_story_team_check_still_switches_to_generic_strategy_on_auto_formation() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
    let mut config = RunConfig::from_project(&project());
    config.story_clear = true;
    config.skip_team_verification = true;
    config.mystic_code_id = Some(1);
    let mut runner = Runner::cancel_on_detection(config, &run);
    runner.server = Server::Cn;
    let frame = Path::new("unused");
    // Without the inherited decision the absent outfit template would pause the run.
    runner.config.skip_team_verification = false;
    assert_eq!(runner.check_team(frame).issues.len(), 1);
    runner.config.skip_team_verification = true;
    assert!(runner.check_team(frame).issues.is_empty());
    assert!(!runner.config.story_support_only);
    runner.story_auto_formation_steps = 1;
    assert!(runner.check_special_story_formation(frame));
    assert!(runner.config.story_support_only);
    assert!(!runner.advanced_mode);
    assert_eq!(
        runner.scenes[0].turns[0].attack_priority[0].card.as_deref(),
        Some("servant_1_np")
    );
    assert!(run.team_verification.lock_or_recover().report.is_none());
}

fn story_runner(skip: bool, configured: bool) -> Runner {
    let mut project = project();
    if configured {
        project.slots[0].servant_id = Some(1);
    }
    let mut config = RunConfig::from_project(&project);
    config.story_clear = true;
    config.chapter_clear = true;
    config.story_universal_auto = false;
    config.skip_team_verification = skip;
    let run = BattleRunHandle::new(uuid::Uuid::new_v4(), RunnerState::Running, Some(1));
    let mut runner = Runner::cancel_on_detection(config, &run);
    runner.server = Server::Cn;
    runner.team_check_targets = build_team_check_targets(&project, None, None, Server::Cn).unwrap();
    runner.scenes = crate::commands::projects::load_test_editor_waves();
    runner.scenes[0].turns[0].enemy_target = Some("enemy_2".into());
    runner
}

#[test]
fn auto_formation_takes_priority_over_a_match_only_for_cn_story() {
    let mut runner = story_runner(false, true);
    runner.story_auto_formation_steps = 1;
    let frame = Path::new("unused");
    runner.server = Server::Jp;
    assert!(!runner.check_special_story_formation(frame));
    runner.server = Server::Cn;
    runner.config.story_clear = false;
    assert!(!runner.check_special_story_formation(frame));
    runner.config.story_clear = true;
    assert!(runner.check_special_story_formation(frame));
    assert!(runner.config.story_support_only);
    assert!(!runner.check_special_story_formation(frame));
}

#[test]
fn battle_start_never_bypasses_team_verification_or_changes_commands() {
    use crate::runner::prebattle::StoryFormationFrame;
    let ce = TeamCheckIssue {
        kind: TeamCheckKind::CraftEssence,
        ..issue()
    };
    let outfit = TeamCheckIssue {
        kind: TeamCheckKind::MysticCode,
        ..issue()
    };
    for (skip, configured, mut issues) in [
        (true, true, vec![]),
        (false, false, vec![]),
        (false, true, vec![]),
        (false, true, vec![ce.clone()]),
        (false, true, vec![outfit.clone()]),
        (false, true, vec![issue()]),
        (
            false,
            true,
            vec![
                TeamCheckIssue {
                    reason: "无法识别：缺少从者图片".into(),
                    ..issue()
                },
                ce,
                outfit,
            ],
        ),
    ] {
        let mut runner = story_runner(skip, configured);
        let before = serde_json::to_value((&runner.scenes, &issues)).unwrap();
        if runner.check_story_formation_with(|_| StoryFormationFrame::BattleStart) {
            issues.clear();
        }
        assert!(!runner.config.story_support_only);
        assert_eq!(
            serde_json::to_value((&runner.scenes, &issues)).unwrap(),
            before
        );
    }
}

#[test]
fn both_matched_frontline_and_skipped_checks_still_read_story_restrictions() {
    use crate::runner::prebattle::StoryFormationFrame;
    for skip in [false, true] {
        for (header, backline, forced) in [
            ("仅限先发", "", true),
            ("固定编成", "", true),
            ("", "限定3骑出击", true),
            ("", "无法出击", true),
            ("", "期间限定", false),
            ("", "活动限定", false),
            ("", "", false),
        ] {
            let mut runner = story_runner(skip, true);
            let fragments = |text: &str| {
                vec![crate::screen::OcrFragment {
                    text: text.into(),
                    ocr_confidence: 0.96,
                    region: NormRect {
                        x: 0.5,
                        y: 0.45,
                        w: 0.2,
                        h: 0.1,
                    },
                }]
            };
            assert_eq!(
                runner.check_story_formation_with(|_| StoryFormationFrame::Text {
                    header: fragments(header),
                    backline: fragments(backline),
                }),
                forced
            );
            assert_eq!(runner.config.story_support_only, forced);
        }
    }
}

#[test]
fn nested_battles_notify_once_per_active_run_and_check() {
    let mut previous = None;
    for scheduler in [false, true] {
        let mut runner = story_runner(false, true);
        runner.config.scheduler_zero_spend = scheduler;
        assert!(runner.config.chapter_clear);
        let mut control = runner.team_verification.lock_or_recover();
        let first = control.block(vec![issue()]);
        if let Some(stale) = previous {
            assert!(!control.take_pause_notification(&stale, false));
        }
        assert!(control.take_pause_notification(&first, false));
        assert!(!control.take_pause_notification(&first, false));
        let retry = control.block(vec![issue()]);
        assert!(!control.take_pause_notification(&first, false));
        assert!(control.take_pause_notification(&retry, false));
        let cancelled = control.block(vec![issue()]);
        assert!(!control.take_pause_notification(&cancelled, true));
        previous = Some(first);
    }
}
