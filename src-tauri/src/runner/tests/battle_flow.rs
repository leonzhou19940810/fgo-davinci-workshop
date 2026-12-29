// Battle flow: kept in the parent test module to preserve test names and access.

#[test]
fn battle_state_starts_with_frontline_owner_detection_only() {
    let battle = BattleState::new();

    assert_eq!(battle.flow, BattleFlowState::PreBattle);
    assert_eq!(battle.command_card_owner_failure_count, 0);
    assert!(!battle.command_card_owner_fallback_to_full_party);
}

#[test]
fn battle_flow_runs_full_attack_cycle_through_explicit_states() {
    let mut battle = BattleState::new();
    let started_at = Instant::now();

    let loading = battle.transition(BattleFlowEvent::QuestStartTapped {
        source: BattleLoadSource::TeamConfirm,
        at: started_at,
    });
    assert!(loading.accepted);
    assert_eq!(
        battle.flow,
        BattleFlowState::AwaitingBattleLoad {
            source: BattleLoadSource::TeamConfirm,
            wait: BattleLoadWait::new(started_at),
        }
    );

    let ready = battle.transition(BattleFlowEvent::BattleActionable);
    assert!(ready.accepted);
    assert_eq!(battle.flow, BattleFlowState::BattleReady);

    let waiting = battle.transition(BattleFlowEvent::AttackButtonTapped { at: started_at });
    assert!(waiting.accepted);
    assert_eq!(
        battle.flow,
        BattleFlowState::AwaitingAttackScreen { started_at }
    );
    assert_eq!(battle.attack_screen_wait_started_at(), Some(started_at));

    let attack = battle.transition(BattleFlowEvent::AttackScreenDetected);
    assert!(attack.accepted);
    assert_eq!(battle.flow, BattleFlowState::AttackScreen);

    let submitted = battle.transition(BattleFlowEvent::AttackCardsSubmitted { at: started_at });
    assert!(submitted.accepted);
    assert_eq!(
        battle.flow,
        BattleFlowState::AwaitingAttackResolution { started_at }
    );
    assert!(battle.awaiting_attack_resolution());
    assert_eq!(battle.submitted_cards_stuck_since(), Some(started_at));

    let hud_wait_started_at = started_at + Duration::from_secs(1);
    let hud_wait = battle.transition(BattleFlowEvent::PostAttackHudWaitStarted {
        at: hud_wait_started_at,
    });
    assert!(hud_wait.accepted);
    assert_eq!(
        battle.flow,
        BattleFlowState::AwaitingPostAttackHud {
            started_at: hud_wait_started_at
        }
    );
    assert!(battle.awaiting_attack_resolution());

    let resolved = battle.transition(BattleFlowEvent::PostAttackHudResolved);
    assert!(resolved.accepted);
    assert_eq!(battle.flow, BattleFlowState::BattleReady);
    assert!(!battle.awaiting_attack_resolution());
}

#[test]
fn attack_animation_skip_requires_a_successful_submission_and_one_second_between_taps() {
    let mut battle = BattleState::new();
    let at = Instant::now();
    assert!(!battle.attack_animation_skip_due(Screen::Unknown, false, at));
    assert!(
        !battle
            .transition(BattleFlowEvent::AttackCardsSubmitted { at })
            .accepted
    );
    assert!(!battle.attack_animation_skip_due(Screen::Battle, false, at + Duration::from_secs(2)));

    battle.transition(BattleFlowEvent::AttackScreenDetected);
    battle.transition(BattleFlowEvent::AttackCardsSubmitted { at });
    for (millis, screen, due) in [
        (999, Screen::Battle, false),
        (1000, Screen::Battle, true),
        (1500, Screen::Unknown, false),
        (2000, Screen::Unknown, true),
        (5000, Screen::Battle, true),
        (5000, Screen::Battle, false),
        (5999, Screen::Unknown, false),
        (6000, Screen::Unknown, true),
    ] {
        assert_eq!(
            battle.attack_animation_skip_due(screen, false, at + Duration::from_millis(millis)),
            due,
            "at {millis} ms on {screen:?}"
        );
    }
}

#[test]
fn attack_animation_skip_stops_when_actionable_even_before_hud_is_readable() {
    let at = Instant::now();
    let mut battle = BattleState::new();
    battle.transition(BattleFlowEvent::AttackScreenDetected);
    battle.transition(BattleFlowEvent::AttackCardsSubmitted { at });
    assert!(!battle.attack_animation_skip_due(Screen::Battle, true, at + Duration::from_secs(1)));
    // Turn progression still waits for the HUD; skips must already be disabled.
    assert!(battle.awaiting_attack_resolution());
    assert!(!battle.attack_animation_skip_due(Screen::Unknown, false, at + Duration::from_secs(2)));
    battle.transition(BattleFlowEvent::PostAttackHudWaitStarted { at });
    assert!(!battle.attack_animation_skip_due(Screen::Battle, false, at + Duration::from_secs(3)));
}

#[test]
fn attack_animation_skip_stays_disabled_after_another_page_until_next_submission() {
    let at = Instant::now();
    for screen in [
        Screen::BattleResultBond,
        Screen::BattleResultExp,
        Screen::BattleResultLoot,
        Screen::BattleResultFriendRequest,
        Screen::BattleResultContinue,
        Screen::SupportSelect,
        Screen::TeamConfirm,
        Screen::TeamChange,
        Screen::ServantSelect,
        Screen::RankUpQuest,
        Screen::APRecovery,
    ] {
        let mut battle = BattleState::new();
        battle.transition(BattleFlowEvent::AttackScreenDetected);
        battle.transition(BattleFlowEvent::AttackCardsSubmitted { at });
        assert!(!battle.attack_animation_skip_due(screen, false, at + Duration::from_secs(1)));
        assert!(!battle.attack_animation_skip_due(
            Screen::Unknown,
            false,
            at + Duration::from_secs(2)
        ));
        assert!(!battle.attack_animation_skip_due(
            Screen::Battle,
            false,
            at + Duration::from_secs(3)
        ));

        battle.transition(BattleFlowEvent::PostAttackHudResolved);
        battle.transition(BattleFlowEvent::AttackScreenDetected);
        let next_at = at + Duration::from_secs(4);
        battle.transition(BattleFlowEvent::AttackCardsSubmitted { at: next_at });
        assert!(!battle.attack_animation_skip_due(Screen::Battle, false, next_at));
        assert!(battle.attack_animation_skip_due(
            Screen::Unknown,
            false,
            next_at + Duration::from_secs(1)
        ));
    }
}

#[test]
fn attack_animation_skip_preserves_lingering_card_screen_recovery() {
    let at = Instant::now();
    let mut battle = BattleState::new();
    battle.transition(BattleFlowEvent::AttackScreenDetected);
    battle.transition(BattleFlowEvent::AttackCardsSubmitted { at });
    assert!(!battle.attack_animation_skip_due(Screen::Attack, false, at + Duration::from_secs(1)));
    assert_eq!(battle.submitted_cards_stuck_since(), Some(at));
    assert!(battle.attack_animation_skip_due(Screen::Battle, false, at + Duration::from_secs(2)));
    battle.transition(BattleFlowEvent::BattleActionable);
    assert!(!battle.attack_animation_skip_due(Screen::Unknown, false, at + Duration::from_secs(3)));
}

#[test]
fn battle_flow_rejects_attack_submission_outside_attack_screen() {
    let mut battle = BattleState::new();

    let rejected = battle.transition(BattleFlowEvent::AttackCardsSubmitted { at: Instant::now() });

    assert!(!rejected.accepted);
    assert_eq!(rejected.previous, BattleFlowState::PreBattle);
    assert_eq!(rejected.next, BattleFlowState::PreBattle);
    assert_eq!(battle.flow, BattleFlowState::PreBattle);
}

#[test]
fn battle_flow_attack_wait_timeout_returns_to_battle_ready() {
    let mut battle = BattleState::new();
    let started_at = Instant::now();

    battle.transition(BattleFlowEvent::BattleActionable);
    battle.transition(BattleFlowEvent::AttackButtonTapped { at: started_at });
    let timed_out = battle.transition(BattleFlowEvent::AttackScreenWaitTimedOut);

    assert!(timed_out.accepted);
    assert_eq!(battle.flow, BattleFlowState::BattleReady);
}

#[test]
fn battle_flow_accepts_mid_quest_attack_screen_start() {
    let mut battle = BattleState::new();

    let detected = battle.transition(BattleFlowEvent::AttackScreenDetected);

    assert!(detected.accepted);
    assert_eq!(battle.flow, BattleFlowState::AttackScreen);
}

#[test]
fn runner_lifecycle_accepts_normal_start_finish_path() {
    let started =
        runner_lifecycle_transition(RunnerState::Starting, RunnerLifecycleEvent::WorkerStarted);
    assert!(started.accepted);
    assert_eq!(started.next, RunnerState::Running);

    let finished = runner_lifecycle_transition(started.next, RunnerLifecycleEvent::Finished);
    assert!(finished.accepted);
    assert_eq!(finished.next, RunnerState::Finished);
}

#[test]
fn runner_lifecycle_rejects_finish_before_running() {
    let transition =
        runner_lifecycle_transition(RunnerState::Starting, RunnerLifecycleEvent::Finished);

    assert!(!transition.accepted);
    assert_eq!(transition.next, RunnerState::Starting);
}

#[test]
fn runner_lifecycle_allows_failure_from_any_state() {
    let transition = runner_lifecycle_transition(
        RunnerState::Idle,
        RunnerLifecycleEvent::Failed {
            message: "boom".into(),
        },
    );

    assert!(transition.accepted);
    assert_eq!(
        transition.next,
        RunnerState::Error {
            message: "boom".into()
        }
    );
}

// --- tick_scene_state -----------------------------------------------
//
// These cover the full state-transition matrix for the BATTLE m/n
// reading. The previous implementation reset `skills_executed` (and
// therefore re-fired skills) on every iteration where the CV read
// returned `None`, which double-fired skills any time the NP overlay
// covered the strip. The helper now treats failed reads as "stay
// put" so the bug can't come back without breaking these tests.

#[test]
fn tick_scene_state_first_successful_read_snaps_index_to_screen_scene() {
    // First successful read of scene 1 from a fresh runner. The
    // snap takes m=1 → index 0, which matches the runner's default
    // starting index, so behaviour is identical to the legacy
    // "lock in but don't advance" semantics for the m=1 case.
    let tick = tick_scene_state(None, 0, None, Some(1));
    assert_eq!(
        tick,
        SceneTick {
            last_screen_scene: Some(1),
            current_scene_index: 0,
            needs_exec: true,
        }
    );
}

#[test]
fn tick_scene_state_first_successful_read_at_scene_two_snaps_to_index_one() {
    // Mid-quest start: the runner is launched while the screen is
    // already on scene 2/3. The first successful read must snap
    // current_scene_index to 1 so the user's second configured
    // command block runs — without the snap we would execute
    // block 0 for the actual scene 2 and only advance after the
    // *next* on-screen transition (i.e. when the screen moves to
    // 3/3), wasting block 1 entirely.
    let tick = tick_scene_state(None, 0, None, Some(2));
    assert_eq!(
        tick,
        SceneTick {
            last_screen_scene: Some(2),
            current_scene_index: 1,
            needs_exec: true,
        }
    );
}

#[test]
fn tick_scene_state_delayed_first_read_at_scene_two_replaces_default_exec() {
    // First poll's CV read failed (e.g. NP overlay covered the
    // strip), so the runner emitted the default block 0. The next
    // poll succeeds with m=2: we must snap the index to 1 and
    // re-execute, otherwise the user's scene-2 block never fires
    // for the entire scene.
    let tick = tick_scene_state(None, 0, Some(0), Some(2));
    assert_eq!(
        tick,
        SceneTick {
            last_screen_scene: Some(2),
            current_scene_index: 1,
            needs_exec: true,
        }
    );
}

#[test]
fn tick_scene_state_first_successful_read_at_scene_three_snaps_to_index_two() {
    // Same as the scene-2 case but proves the snap is general,
    // not a special-case of m=2.
    let tick = tick_scene_state(None, 0, None, Some(3));
    assert_eq!(
        tick,
        SceneTick {
            last_screen_scene: Some(3),
            current_scene_index: 2,
            needs_exec: true,
        }
    );
}

#[test]
fn tick_scene_state_failed_read_after_lockin_holds_state_and_skips_exec() {
    // We executed scene 0 last iteration; the CV now fails (NP
    // overlay). Index must not advance, last_screen_scene must
    // stay at the previously locked value, and needs_exec must be
    // false so we don't double-fire skills.
    let tick = tick_scene_state(Some(1), 0, Some(0), None);
    assert_eq!(
        tick,
        SceneTick {
            last_screen_scene: Some(1),
            current_scene_index: 0,
            needs_exec: false,
        }
    );
}

#[test]
fn tick_scene_state_same_scene_read_skips_exec() {
    let tick = tick_scene_state(Some(1), 0, Some(0), Some(1));
    assert_eq!(
        tick,
        SceneTick {
            last_screen_scene: Some(1),
            current_scene_index: 0,
            needs_exec: false,
        }
    );
}

#[test]
fn tick_scene_state_real_transition_advances_and_triggers_exec() {
    let tick = tick_scene_state(Some(1), 0, Some(0), Some(2));
    assert_eq!(
        tick,
        SceneTick {
            last_screen_scene: Some(2),
            current_scene_index: 1,
            needs_exec: true,
        }
    );
}

#[test]
fn a_wave_that_ended_unseen_does_not_lend_its_commands_to_the_next_one() {
    let tick = tick_scene_state(Some(1), 0, Some(0), Some(3));
    assert_eq!(
        tick,
        SceneTick {
            last_screen_scene: Some(3),
            current_scene_index: 2,
            needs_exec: true,
        }
    );
    // A smaller number is one step, as before.
    let tick = tick_scene_state(Some(2), 1, Some(1), Some(1));
    assert_eq!(tick.current_scene_index, 2);
}

#[test]
fn a_jump_over_a_wave_is_dropped_when_the_next_reading_disagrees() {
    let mut battle = BattleState::new();
    let at = Instant::now();
    let (one, two, three) = (Some((1, 3)), Some((2, 3)), Some((3, 3)));
    assert_eq!(battle.settle_wave_jump(three, at), Some(three)); // Taken over in wave 3.
    battle.last_screen_scene = Some(1);
    assert_eq!(battle.settle_wave_jump(two, at), Some(two));
    assert_eq!(battle.settle_wave_jump(None, at), Some(None));
    assert_eq!(battle.settle_wave_jump(three, at), None);
    assert_eq!(battle.settle_wave_jump(one, at), Some(one));
    assert_eq!(battle.settle_wave_jump(three, at), None);
    assert_eq!(battle.settle_wave_jump(three, at), Some(three));
    // An unreadable HUD keeps the jump, but not for ever.
    assert_eq!(battle.settle_wave_jump(three, at), None);
    assert_eq!(battle.settle_wave_jump(None, at), None);
    let late = at + BATTLE_HUD_READ_TIMEOUT;
    assert_eq!(battle.settle_wave_jump(None, late), Some(three));
    assert_eq!(battle.settle_wave_jump(None, late), Some(None));
}

#[test]
fn only_an_unbroken_card_screen_counts_as_a_failed_submission() {
    let at = Instant::now();
    let after = |s: u64| at + Duration::from_secs(s);
    let gate = |battle: &BattleState, now| {
        attack_submission_wait_gate(
            battle.submitted_cards_stuck_since(),
            now,
            ATTACK_SUBMISSION_STUCK_TIMEOUT,
        )
    };
    let mut battle = BattleState::new();
    battle.transition(BattleFlowEvent::AttackScreenDetected);
    battle.transition(BattleFlowEvent::AttackCardsSubmitted { at });
    battle.observe_submitted_cards(Screen::Attack, after(5));
    assert_eq!(gate(&battle, after(5)), AttackSubmissionWaitGate::TimedOut);

    battle.observe_submitted_cards(Screen::Battle, after(6));
    battle.observe_submitted_cards(Screen::Attack, after(19));
    assert_eq!(gate(&battle, after(19)), AttackSubmissionWaitGate::Waiting);
    // Cards that really stay open are still recovered.
    battle.observe_submitted_cards(Screen::Attack, after(24));
    assert_eq!(gate(&battle, after(24)), AttackSubmissionWaitGate::TimedOut);
}

#[test]
fn tick_scene_state_failed_first_read_executes_default_index_zero() {
    // CV fails before we ever locked in a scene → we still want to
    // execute the configured first block so the runner doesn't
    // stall on a missing read. Subsequent successful reads must
    // not re-trigger execution for the same index.
    let first = tick_scene_state(None, 0, None, None);
    assert_eq!(
        first,
        SceneTick {
            last_screen_scene: None,
            current_scene_index: 0,
            needs_exec: true,
        }
    );
    // Caller would then mark executed_scene_index = Some(0). Next
    // iteration: still no successful read.
    let second = tick_scene_state(None, 0, Some(0), None);
    assert_eq!(second.needs_exec, false);
    // First successful read of scene 1: locks in but does NOT
    // advance the index (we never observed a transition), and
    // does NOT re-execute (executed already at index 0).
    let third = tick_scene_state(None, 0, Some(0), Some(1));
    assert_eq!(
        third,
        SceneTick {
            last_screen_scene: Some(1),
            current_scene_index: 0,
            needs_exec: false,
        }
    );
}

#[test]
fn initial_hud_read_waits_and_uses_the_second_wave_once_confirmed() {
    let mut battle = BattleState::new();
    let started_at = Instant::now();
    assert_eq!(
        battle.initial_hud_read_gate(true, None, started_at),
        HudReadGate::Waiting { started_at }
    );

    let scene = Some((2, 2));
    let next_poll = started_at + Duration::from_millis(300);
    assert_eq!(
        battle.initial_hud_read_gate(true, scene, next_poll),
        HudReadGate::Ready
    );
    let tick = tick_scene_state(
        battle.last_screen_scene,
        battle.current_scene_index,
        battle.executed_scene_index,
        scene.map(|(current, _)| current),
    );
    assert_eq!(tick.current_scene_index, 1);
    assert!(tick.needs_exec);

    battle.last_screen_scene = tick.last_screen_scene;
    assert_eq!(
        battle.initial_hud_read_gate(true, None, next_poll),
        HudReadGate::Ready
    );
}

#[test]
fn initial_hud_read_with_config_times_out_if_the_wave_is_still_unknown() {
    let mut battle = BattleState::new();
    let started_at = Instant::now();
    battle.initial_hud_read_gate(true, None, started_at);

    assert_eq!(
        battle.initial_hud_read_gate(true, None, started_at + BATTLE_HUD_READ_TIMEOUT),
        HudReadGate::TimedOut
    );
}

#[test]
fn initial_hud_read_does_not_wait_when_scene_is_not_required() {
    let mut battle = BattleState::new();
    assert_eq!(
        battle.initial_hud_read_gate(false, None, Instant::now()),
        HudReadGate::Ready
    );
}

#[test]
fn post_attack_hud_read_gate_continues_when_hud_read_succeeds() {
    let now = Instant::now();
    let gate = post_attack_hud_read_gate(
        false,
        true,
        Some((2, 3)),
        None,
        now,
        BATTLE_HUD_READ_TIMEOUT,
    );

    assert_eq!(gate, HudReadGate::Ready);
}

#[test]
fn post_attack_hud_read_gate_waits_before_timeout() {
    let now = Instant::now();
    let gate = post_attack_hud_read_gate(false, true, None, None, now, BATTLE_HUD_READ_TIMEOUT);

    assert_eq!(gate, HudReadGate::Waiting { started_at: now });
}

#[test]
fn post_attack_hud_read_gate_times_out_to_legacy_progression() {
    let started_at = Instant::now();
    let now = started_at + BATTLE_HUD_READ_TIMEOUT + Duration::from_millis(1);
    let gate = post_attack_hud_read_gate(
        false,
        true,
        None,
        Some(started_at),
        now,
        BATTLE_HUD_READ_TIMEOUT,
    );

    assert_eq!(gate, HudReadGate::TimedOut);
}

#[test]
fn post_attack_hud_read_gate_does_not_delay_advanced_mode() {
    let now = Instant::now();
    let gate = post_attack_hud_read_gate(true, true, None, None, now, BATTLE_HUD_READ_TIMEOUT);

    assert_eq!(gate, HudReadGate::Ready);
}

#[test]
fn attack_screen_wait_gate_allows_normal_battle_when_not_waiting() {
    let now = Instant::now();
    let gate = attack_screen_wait_gate(None, now, ATTACK_SCREEN_WAIT_TIMEOUT);

    assert_eq!(gate, AttackScreenWaitGate::NotWaiting);
}

#[test]
fn attack_screen_wait_gate_suppresses_duplicate_attack_tap_before_timeout() {
    let started_at = Instant::now();
    let now = started_at + ATTACK_SCREEN_WAIT_TIMEOUT - Duration::from_millis(1);
    let gate = attack_screen_wait_gate(Some(started_at), now, ATTACK_SCREEN_WAIT_TIMEOUT);

    assert_eq!(gate, AttackScreenWaitGate::Waiting);
}

#[test]
fn attack_screen_wait_gate_recovers_after_timeout() {
    let started_at = Instant::now();
    let now = started_at + ATTACK_SCREEN_WAIT_TIMEOUT;
    let gate = attack_screen_wait_gate(Some(started_at), now, ATTACK_SCREEN_WAIT_TIMEOUT);

    assert_eq!(gate, AttackScreenWaitGate::TimedOut);
}

#[test]
fn attack_submission_wait_gate_ignores_non_submission_states() {
    let now = Instant::now();
    let gate = attack_submission_wait_gate(None, now, ATTACK_SUBMISSION_STUCK_TIMEOUT);

    assert_eq!(gate, AttackSubmissionWaitGate::NotWaiting);
}

#[test]
fn attack_submission_wait_gate_keeps_waiting_before_stuck_timeout() {
    let started_at = Instant::now();
    let now = started_at + ATTACK_SUBMISSION_STUCK_TIMEOUT - Duration::from_millis(1);
    let gate = attack_submission_wait_gate(Some(started_at), now, ATTACK_SUBMISSION_STUCK_TIMEOUT);

    assert_eq!(gate, AttackSubmissionWaitGate::Waiting);
}

#[test]
fn attack_submission_wait_gate_recovers_when_attack_screen_stays_visible() {
    let started_at = Instant::now();
    let now = started_at + ATTACK_SUBMISSION_STUCK_TIMEOUT;
    let gate = attack_submission_wait_gate(Some(started_at), now, ATTACK_SUBMISSION_STUCK_TIMEOUT);

    assert_eq!(gate, AttackSubmissionWaitGate::TimedOut);
}

#[test]
fn story_support_only_scenes_never_replay_order_change_or_command_spells() {
    let scenes = story_support_only_scenes();
    assert!(!scenes.is_empty());
    let has_order_change_or_cs = scenes.iter().any(|scene| {
        scene.turns.iter().any(|turn| {
            turn_preparation_actions(turn).any(|action| {
                matches!(
                    action,
                    Action::Equipment {
                        order_change: Some(_),
                        ..
                    } | Action::CommandSpell { .. }
                )
            })
        })
    });
    assert!(
        !has_order_change_or_cs,
        "fallback story_support_only_scenes must never contain OrderChange or CommandSpell"
    );
    let ids = [Some(100), Some(200), Some(300), Some(400), Some(500), Some(600)];
    assert_eq!(
        normal_current_party_ids_from(ids, &scenes, 0, 0, Some((0, 0))),
        [Some(100), Some(200), Some(300)]
    );
}
