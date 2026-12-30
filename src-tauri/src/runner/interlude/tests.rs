use super::*;

impl InterludeRuntime {
    /// A battle was entered. `over` is set once its result page was accepted.
    pub(in crate::runner) fn after_battle(over: bool) -> Self {
        let mut runtime = Self::new(InterludeWorkflowConfig::All);
        let mut attempt = Attempt::new(0);
        attempt.battle_seen = true;
        attempt.result_seen = over;
        runtime.phase = InterludePhase::Quest;
        runtime.attempt = Some(attempt);
        runtime
    }
}

#[test]
fn one_matching_unlock_label_is_enough_to_keep_a_candidate_frame() {
    assert_eq!(
        UnlockSample::from_matches(true, true),
        Some(UnlockSample::Confirmed)
    );
    for (notice, button) in [(true, false), (false, true)] {
        assert_eq!(
            UnlockSample::from_matches(notice, button),
            Some(UnlockSample::Candidate)
        );
    }
    assert_eq!(UnlockSample::from_matches(false, false), None);
}

#[test]
fn unlock_samples_keep_the_original_frame_and_avoid_repeated_candidate_copies() {
    let root = tempfile::tempdir().unwrap();
    let frame = root.path().join("interlude.png");
    let original = b"original frame";
    std::fs::write(&frame, original).unwrap();
    let mut samples = UnlockSamples::default();

    for (sample, prefix) in [
        (UnlockSample::Candidate, "candidate-"),
        (UnlockSample::Confirmed, "confirmed-"),
        (UnlockSample::Unrecognized, "unrecognized-"),
    ] {
        assert!(samples.should_save(sample));
        let saved = sample.save(root.path(), &frame).unwrap();
        assert_eq!(
            saved.parent().unwrap(),
            root.path().join("debug/interlude/cn-unlock-notices")
        );
        assert!(saved
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with(prefix));
        assert_eq!(std::fs::read(saved).unwrap(), original);
    }
    assert!(!samples.should_save(UnlockSample::Candidate));
    assert!(!samples.should_save(UnlockSample::Confirmed));
}

fn map_row(identity: InterludeIdentity) -> InterludeRow {
    InterludeRow {
        candidate_id: "map-row".into(),
        region: NormRect {
            x: 0.5,
            y: 0.2,
            w: 0.4,
            h: 0.2,
        },
        kind: InterludeRowKind::Quest,
        identity,
        restricted: false,
        actionable: true,
        progress: Some(0),
    }
}

#[test]
fn quest_entry_retries_at_intervals_on_the_original_page_until_entry_is_seen() {
    let clicked_at = Instant::now();
    for (source, other_page) in [
        (Screen::InterludeList, Screen::InterludeMap),
        (Screen::InterludeMap, Screen::InterludeList),
    ] {
        let mut attempt = Attempt::new(0);
        attempt.schedule_entry_retry(source, clicked_at);

        assert!(!attempt.entry_retry_due(source, clicked_at + Duration::from_millis(500)));
        let retry_at = clicked_at + QUEST_ENTRY_RETRY_INTERVAL;
        attempt.observe_entry_screen(Screen::Unknown);
        assert!(!attempt.entry_retry_due(Screen::Unknown, retry_at));
        assert!(!attempt.entry_retry_due(other_page, retry_at));
        assert!(attempt.entry_retry_due(source, retry_at));

        attempt.schedule_entry_retry(source, retry_at);
        assert!(!attempt.entry_retry_due(source, retry_at));
        let next_retry_at = retry_at + QUEST_ENTRY_RETRY_INTERVAL;
        assert!(attempt.entry_retry_due(source, next_retry_at));

        for entered in [
            Screen::InterludeStory,
            Screen::SupportSelect,
            Screen::TeamConfirm,
            Screen::APRecovery,
            Screen::Battle,
            Screen::InterludeCompletion,
        ] {
            let mut entered_attempt = attempt;
            entered_attempt.observe_entry_screen(entered);
            assert!(!entered_attempt.entry_retry_due(source, next_retry_at));
        }
    }
}

#[test]
fn quest_entry_retry_uses_the_current_row_only_if_the_same_phase_is_actionable() {
    let identity = InterludeIdentity {
        portrait: [1; 4],
        title: [2; 4],
    };
    let attempt = Attempt::new(0);
    let mut current_row = map_row(identity);
    current_row.region.y = 0.55;
    let mut other_row = current_row.clone();
    other_row.identity.title = [u32::MAX; 4];

    let rows = [other_row.clone(), current_row.clone()];
    assert_eq!(
        attempt.entry_retry_row(&rows, identity).unwrap().region.y,
        0.55
    );
    assert!(attempt.entry_retry_row(&[other_row], identity).is_none());
    assert!(attempt
        .entry_retry_row(&[current_row.clone(), current_row.clone()], identity)
        .is_none());

    for changed_row in [
        InterludeRow {
            progress: Some(1),
            ..current_row.clone()
        },
        InterludeRow {
            progress: None,
            ..current_row.clone()
        },
        InterludeRow {
            actionable: false,
            ..current_row.clone()
        },
        InterludeRow {
            restricted: true,
            ..current_row.clone()
        },
        InterludeRow {
            kind: InterludeRowKind::QuickLink,
            ..current_row
        },
    ] {
        assert!(attempt.entry_retry_row(&[changed_row], identity).is_none());
    }
}

#[test]
fn opening_a_shortcut_waits_for_its_map_rows_before_acting_on_the_scroll_edge() {
    let target = InterludeIdentity {
        portrait: [1; 4],
        title: [2; 4],
    };
    let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
    runtime.active = Some(target);
    runtime.transition(InterludePhase::LoadingMapRows);
    let mut view = InterludeRows {
        rows: Vec::new(),
        at_top: false,
        at_bottom: true,
    };

    assert!(runtime.wait_for_map_rows(&view));
    view.rows.push(map_row(target));
    assert!(!runtime.wait_for_map_rows(&view));
    view.rows.clear();
    runtime.waited = MAP_ROWS_LOAD_POLLS;
    assert!(!runtime.wait_for_map_rows(&view));
}

#[test]
fn a_late_map_target_cancels_the_fallback_return_after_two_stable_frames() {
    let target = InterludeIdentity {
        portrait: [1; 4],
        title: [2; 4],
    };
    let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
    runtime.active = Some(target);
    runtime.empty_map_checked = true;
    runtime.transition(InterludePhase::ReturningToList);
    let mut view = InterludeRows {
        rows: Vec::new(),
        at_top: true,
        at_bottom: false,
    };

    assert_eq!(runtime.check_map_return(&view), MapReturnAction::Wait);
    runtime.waited = LIST_RETURN_RETRY_POLLS;
    assert_eq!(
        runtime.check_map_return(&view),
        MapReturnAction::RetryReturn
    );

    view.rows.push(map_row(target));
    assert_eq!(runtime.check_map_return(&view), MapReturnAction::Wait);
    assert_eq!(
        runtime.check_map_return(&view),
        MapReturnAction::ContinueQuest
    );
    assert!(matches!(runtime.phase, InterludePhase::Map));
    assert_eq!(runtime.active, Some(target));
    assert!(!runtime.empty_map_checked);
}

#[test]
fn a_confirmed_return_is_retried_even_when_the_previous_quest_row_is_visible() {
    let target = InterludeIdentity {
        portrait: [1; 4],
        title: [2; 4],
    };
    let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
    runtime.active = Some(target);
    runtime.transition(InterludePhase::ReturningToList);
    runtime.waited = LIST_RETURN_RETRY_POLLS;
    let view = InterludeRows {
        rows: vec![map_row(target)],
        at_top: true,
        at_bottom: false,
    };
    assert_eq!(
        runtime.check_map_return(&view),
        MapReturnAction::RetryReturn
    );
}

#[test]
fn ordered_mode_takes_over_only_the_current_battle_from_battle_screens() {
    let identity = InterludeIdentity {
        portrait: [1; 4],
        title: [2; 4],
    };
    for screen in [
        Screen::SupportSelect,
        Screen::TeamConfirm,
        Screen::TeamChange,
        Screen::OwnedGrandCePopup,
        Screen::Battle,
        Screen::BattleResultLoot,
        Screen::BattleResultContinue,
    ] {
        let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
        assert!(runtime.start_at(screen), "{screen:?}");
        assert_eq!(
            runtime.observe_battle_takeover(screen),
            Some(BattleTakeoverAction::Continue),
        );

        let mut single = InterludeRuntime::new(InterludeWorkflowConfig::Single(identity));
        assert!(!single.start_at(screen), "{screen:?}");
    }
}

#[test]
fn ordered_mode_starts_batch_selection_only_at_the_interlude_list() {
    let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
    for screen in [
        Screen::InterludeMap,
        Screen::InterludeStory,
        Screen::InterludeCompletion,
        Screen::APRecovery,
        Screen::RankUpQuest,
    ] {
        assert!(!runtime.start_at(screen), "{screen:?}");
        assert_eq!(runtime.pending_start_guidance(), Some(BATCH_START_GUIDANCE));
    }

    assert!(runtime.start_at(Screen::InterludeList));
    assert!(runtime.seek_top);
    assert_eq!(runtime.observe_battle_takeover(Screen::InterludeList), None);
}

#[test]
fn takeover_ends_when_settlement_leaves_the_battle_flow() {
    for destination in [
        Screen::InterludeList,
        Screen::InterludeMap,
        Screen::InterludeStory,
        Screen::InterludeCompletion,
        Screen::SupportSelect,
    ] {
        let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
        assert!(runtime.start_at(Screen::Battle));
        for screen in [Screen::Battle, Screen::BattleResultLoot, Screen::Unknown] {
            assert_eq!(
                runtime.observe_battle_takeover(screen),
                Some(BattleTakeoverAction::Continue)
            );
        }
        assert_eq!(
            runtime.observe_battle_takeover(destination),
            Some(BattleTakeoverAction::Finish)
        );
    }
}

#[test]
fn takeover_leaves_interlude_pages_for_the_player() {
    let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
    assert!(runtime.start_at(Screen::TeamConfirm));
    assert_eq!(
        runtime.observe_battle_takeover(Screen::InterludeStory),
        Some(BattleTakeoverAction::GuideToList)
    );
    assert_eq!(
        runtime.observe_battle_takeover(Screen::Battle),
        Some(BattleTakeoverAction::Continue)
    );
    assert_eq!(
        runtime.observe_battle_takeover(Screen::InterludeCompletion),
        Some(BattleTakeoverAction::Finish)
    );
}

#[test]
fn starting_a_selected_quest_from_the_map_keeps_its_identity() {
    let identity = InterludeIdentity {
        portrait: [1; 4],
        title: [2; 4],
    };
    let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::Single(identity));
    assert!(runtime.start_at(Screen::InterludeMap));
    assert!(matches!(runtime.phase, InterludePhase::Map));
    assert_eq!(runtime.active, Some(identity));
    assert!(runtime.attempt.is_none());
}

#[test]
fn rewards_are_expected_only_once_the_quest_itself_is_over() {
    let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
    assert!(!runtime.settling());
    let mut settling = |set: fn(&mut Attempt)| {
        let mut attempt = Attempt::new(0);
        set(&mut attempt);
        runtime.attempt = Some(attempt);
        runtime.settling()
    };
    assert!(!settling(|_| {}));
    assert!(!settling(|a| a.start_confirmed = true));
    assert!(!settling(|a| {
        a.story_seen = true;
        a.battle_seen = true;
    }));
    // A quest without a battle ends with its story.
    assert!(settling(|a| a.story_seen = true));
    assert!(settling(|a| a.result_seen = true));
    assert!(settling(|a| a.quest_cleared = true));
}

#[test]
fn verifies_progress_after_battle_results_or_a_story_only_phase() {
    let mut attempt = Attempt::new(1);
    assert!(!attempt.progressed(Some(2)));
    attempt.story_seen = true;
    assert!(attempt.progressed(Some(2)));
    assert!(!attempt.progressed(Some(1)));
    attempt.battle_seen = true;
    assert!(!attempt.progressed(Some(2)));
    attempt.result_seen = true;
    assert!(attempt.progressed(Some(2)));
    assert!(!attempt.progressed(None));
}

#[test]
fn final_reward_counts_a_played_battle_even_when_the_standard_result_was_skipped() {
    let mut attempt = Attempt::new(2);
    attempt.quest_cleared = true;
    assert!(!attempt.completed_battle());
    attempt.battle_seen = true;
    assert!(attempt.completed_battle());
}

#[test]
fn unclassified_settlement_requires_confirmed_result_or_quest_clear() {
    let mut attempt = Attempt::new(0);
    assert!(!attempt.can_continue_unclassified_settlement());
    attempt.story_seen = true;
    assert!(!attempt.can_continue_unclassified_settlement());
    attempt.battle_seen = true;
    assert!(!attempt.can_continue_unclassified_settlement());
    attempt.result_seen = true;
    assert!(attempt.can_continue_unclassified_settlement());
    let mut cleared = Attempt::new(0);
    cleared.quest_cleared = true;
    assert!(cleared.can_continue_unclassified_settlement());
}

#[test]
fn cn_story_only_phase_can_handle_completion_notices_but_not_a_generic_prompt() {
    let mut attempt = Attempt::new(0);
    assert!(!attempt.can_probe_localized_completion(Server::Cn));
    attempt.story_seen = true;
    assert!(attempt.can_probe_localized_completion(Server::Cn));
    assert!(!attempt.can_continue_unclassified_settlement());
    attempt.battle_seen = true;
    assert!(!attempt.can_probe_localized_completion(Server::Cn));
    attempt.result_seen = true;
    assert!(attempt.can_probe_localized_completion(Server::Cn));
}

#[test]
fn map_match_requires_both_title_and_portrait_and_rejects_ambiguous_rows() {
    let target = InterludeIdentity {
        portrait: [30, 0, 1, 2],
        title: [235, 2, 3, 4],
    };
    let row = InterludeRow {
        candidate_id: "map-row".into(),
        region: NormRect {
            x: 0.5,
            y: 0.2,
            w: 0.4,
            h: 0.2,
        },
        kind: InterludeRowKind::Quest,
        identity: InterludeIdentity {
            title: [234, 2, 3, 4],
            ..target
        },
        restricted: false,
        actionable: true,
        progress: Some(1),
    };
    let same_servant = InterludeRow {
        identity: InterludeIdentity {
            title: [u32::MAX; 4],
            ..target
        },
        ..row.clone()
    };
    assert!(unique_target(&[same_servant], target).is_none());
    assert!(unique_target(std::slice::from_ref(&row), target).is_some());
    assert!(unique_target(&[row.clone(), row], target).is_none());
}

#[test]
fn batch_selects_the_next_available_quest_after_restricted_map_entries() {
    let mut runtime = InterludeRuntime::new(InterludeWorkflowConfig::All);
    let identity = InterludeIdentity {
        portrait: [0; 4],
        title: [0; 4],
    };
    let shortcut = InterludeRow {
        candidate_id: "visited-map".into(),
        region: NormRect {
            x: 0.5,
            y: 0.2,
            w: 0.4,
            h: 0.2,
        },
        kind: InterludeRowKind::QuickLink,
        identity,
        restricted: false,
        actionable: true,
        progress: None,
    };
    let available = InterludeRow {
        candidate_id: "next-quest".into(),
        kind: InterludeRowKind::Quest,
        identity: InterludeIdentity {
            portrait: [u32::MAX; 4],
            title: [u32::MAX; 4],
        },
        progress: Some(0),
        ..shortcut.clone()
    };
    let restricted = InterludeRow {
        candidate_id: "restricted-quest".into(),
        restricted: true,
        actionable: false,
        ..available.clone()
    };
    runtime.skipped.push(shortcut.identity);
    let rows = [shortcut, restricted, available];
    assert_eq!(
        runtime.list_candidate(&rows).unwrap().candidate_id,
        "next-quest"
    );
    assert!(runtime.start_at(Screen::InterludeList));
    runtime.start_list_scan(None);
    assert!(runtime.seek_top);
    assert!(runtime.attempt.is_none());
    assert_eq!(
        runtime.list_candidate(&rows).unwrap().candidate_id,
        "next-quest"
    );
}

#[test]
fn interlude_formation_needs_an_actual_error_not_a_heading() {
    let row = |s: &str| crate::screen::OcrFragment {
        text: s.into(),
        ocr_confidence: 0.98,
        region: crate::screen::NormRect {
            x: 0.2,
            y: 0.3,
            w: 0.3,
            h: 0.06,
        },
    };
    assert!(super::requires_manual_formation(&[
        row("编成限制"),
        row("不满足出击条件")
    ]));
    assert!(super::requires_manual_formation(&[row(
        "編成条件を満たしていません"
    )]));
    assert!(!super::requires_manual_formation(&[
        row("编成限制"),
        row("固定助战")
    ]));
}

#[test]
fn interlude_story_recovers_dropped_confirm_ocr_skip_yes_and_branch_choices_safely() {
    use super::settlement::{
        decide_interlude_story_step, should_probe_interlude_skip_yes, InterludeSettlementStep,
        InterludeStoryAction, INTERLUDE_SKIPS_BEFORE_FALLBACK, INTERLUDE_SKIP_CONFIRM_RETRY_WAITS,
        MAX_INTERLUDE_CHOICE_TAPS, MAX_INTERLUDE_SKIP_CONFIRM_TAPS,
    };
    let skip_pt = Point::new(0.93, 0.05);
    let yes_pt = Point::new(0.66, 0.78);

    // 1. Continuous unresponsive skip_confirm + skip_yes taps at most MAX_INTERLUDE_SKIP_CONFIRM_TAPS
    //    times, then stays Wait so wait_for_interlude times out cleanly instead of looping forever.
    let mut rt = InterludeRuntime::new(InterludeWorkflowConfig::All);
    let mut confirm_taps = 0u32;
    for _ in 0..25 {
        let probed = should_probe_interlude_skip_yes(&rt, true).then_some(Some(yes_pt));
        match decide_interlude_story_step(&mut rt, true, probed, None, None) {
            InterludeStoryAction::TapConfirmYes { point, .. } => {
                assert_eq!(point, yes_pt);
                confirm_taps += 1;
                rt.skip_confirm_sent = true;
                rt.skip_confirm_waits = 0;
                rt.skip_confirm_attempts += 1;
                rt.story_skip_stalls = 0;
            }
            InterludeStoryAction::Wait => {}
            other => panic!("unexpected action on skip_confirm: {other:?}"),
        }
    }
    assert_eq!(confirm_taps, MAX_INTERLUDE_SKIP_CONFIRM_TAPS);
    let mut spaced = InterludeRuntime::new(InterludeWorkflowConfig::All);
    assert!(matches!(
        decide_interlude_story_step(&mut spaced, true, Some(Some(yes_pt)), None, None),
        InterludeStoryAction::TapConfirmYes { .. }
    ));
    spaced.skip_confirm_sent = true;
    spaced.skip_confirm_attempts = 1;
    for _ in 0..INTERLUDE_SKIP_CONFIRM_RETRY_WAITS {
        assert_eq!(
            decide_interlude_story_step(&mut spaced, true, Some(Some(yes_pt)), None, None),
            InterludeStoryAction::Wait
        );
    }
    assert!(matches!(
        decide_interlude_story_step(&mut spaced, true, Some(Some(yes_pt)), None, None),
        InterludeStoryAction::TapConfirmYes { .. }
    ));

    // 2. Realistic 24-frame simulation where skip_confirm template misses (e.g. 1920x1200)
    //    while skip, skip_yes, and OCR=SkipCutscene stay visible every frame:
    //    production probing condition MUST keep probing skip_yes after attempt #1 and cap at 3 taps!
    let mut ocr_rt = InterludeRuntime::new(InterludeWorkflowConfig::All);
    let mut ocr_confirm_taps = 0u32;
    let mut ocr_skip_taps = 0u32;
    let mut first_tap_waited_resets = 0u32;
    for _ in 0..24 {
        let probed = should_probe_interlude_skip_yes(&ocr_rt, false).then_some(Some(yes_pt));
        let yes_found = matches!(probed, Some(Some(_)));
        let prompt = yes_found.then_some(InRunStoryYesPrompt::SkipCutscene);
        let skip_btn = (!yes_found).then_some(skip_pt);
        match decide_interlude_story_step(&mut ocr_rt, false, probed, prompt, skip_btn) {
            InterludeStoryAction::TapConfirmYes { point, .. } => {
                assert_eq!(point, yes_pt);
                if ocr_rt.skip_confirm_attempts == 0 {
                    first_tap_waited_resets += 1;
                }
                ocr_confirm_taps += 1;
                ocr_rt.skip_confirm_sent = true;
                ocr_rt.skip_confirm_waits = 0;
                ocr_rt.skip_confirm_attempts += 1;
                ocr_rt.story_skip_stalls = 0;
                ocr_rt.story_choice_taps = 0;
            }
            InterludeStoryAction::TapSkip(point) => {
                assert_eq!(point, skip_pt);
                ocr_skip_taps += 1;
                ocr_rt.story_skip_stalls += 1;
            }
            InterludeStoryAction::Wait => {}
            other => panic!("unexpected action during OCR confirm simulation: {other:?}"),
        }
    }
    assert_eq!(ocr_skip_taps, INTERLUDE_SKIPS_BEFORE_FALLBACK);
    assert_eq!(ocr_confirm_taps, MAX_INTERLUDE_SKIP_CONFIRM_TAPS);
    assert_eq!(first_tap_waited_resets, 1);

    // Once skip_yes genuinely disappears (probed Some(None)), confirm attempts reset cleanly.
    assert!(should_probe_interlude_skip_yes(&ocr_rt, false));
    assert_eq!(
        decide_interlude_story_step(&mut ocr_rt, false, Some(None), None, Some(skip_pt)),
        InterludeStoryAction::TapSkip(skip_pt)
    );
    assert_eq!(ocr_rt.skip_confirm_attempts, 0);
    assert!(!ocr_rt.skip_confirm_sent);

    // Blocked / non-cutscene OCR prompts are NEVER tapped.
    let mut blocked_rt = InterludeRuntime::new(InterludeWorkflowConfig::All);
    blocked_rt.story_skip_stalls = INTERLUDE_SKIPS_BEFORE_FALLBACK;
    for prompt in [
        InRunStoryYesPrompt::Blocked,
        InRunStoryYesPrompt::ZeroCostSupportConfirm,
    ] {
        assert_eq!(
            decide_interlude_story_step(
                &mut blocked_rt,
                false,
                Some(Some(yes_pt)),
                Some(prompt),
                None,
            ),
            InterludeStoryAction::Wait
        );
    }

    // 3. Branch choice blocking skip cycles bounded STORY_CHOICE_POINTS then stops picking choices.
    let mut choice_rt = InterludeRuntime::new(InterludeWorkflowConfig::All);
    for idx in 0..MAX_INTERLUDE_CHOICE_TAPS {
        choice_rt.story_skip_stalls = INTERLUDE_SKIPS_BEFORE_FALLBACK;
        assert_eq!(
            decide_interlude_story_step(&mut choice_rt, false, Some(None), None, Some(skip_pt)),
            InterludeStoryAction::TapChoice(
                STORY_CHOICE_POINTS[idx as usize % STORY_CHOICE_POINTS.len()]
            )
        );
        choice_rt.story_choice_taps += 1;
    }
    choice_rt.story_skip_stalls = INTERLUDE_SKIPS_BEFORE_FALLBACK;
    assert_eq!(
        decide_interlude_story_step(&mut choice_rt, false, Some(None), None, Some(skip_pt)),
        InterludeStoryAction::TapSkip(skip_pt)
    );

    // 4. PromptTapped and DialogueAdvanced remain distinct so static reward_continue prompts
    //    never reset the Unknown-screen timeout budget in engine.rs.
    assert_ne!(
        InterludeSettlementStep::PromptTapped,
        InterludeSettlementStep::DialogueAdvanced
    );
}
