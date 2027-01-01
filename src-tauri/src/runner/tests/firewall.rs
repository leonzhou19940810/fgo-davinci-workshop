use super::*;
use crate::runner::click_firewall::{ClickFirewall, Gesture, Intent};
use crate::runner::io::{ObservationPort, Reading, SkillSample};
use crate::screen::{CvError, ElementMatch, OcrFragment, OcrRegionResult};
use crate::sync_util::MutexExt;
use std::sync::atomic::AtomicUsize;

struct Counter(Arc<AtomicUsize>);
impl TouchBackend for Counter {
    fn name(&self) -> &'static str {
        "count-only"
    }
    fn tap(&mut self, _: u32, _: u32) -> Result<(), String> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn swipe(&mut self, _: (u32, u32), _: (u32, u32), _: u32) -> Result<(), String> {
        self.tap(0, 0)
    }
    fn swipe_with_settle(
        &mut self,
        _: (u32, u32),
        _: (u32, u32),
        _: u32,
        _: u32,
    ) -> Result<(), String> {
        self.tap(0, 0)
    }
}

enum DialogFrame {
    Speed {
        taps: Arc<AtomicUsize>,
        after_tap: Screen,
        succeeds_on: Option<usize>,
        icon_visible: bool,
        visible_screen: Option<Arc<std::sync::atomic::AtomicBool>>,
        late_two: bool,
        ocr_calls: usize,
    },
    Words(&'static str),
    Animation(Screen, std::vec::IntoIter<&'static str>),
    Rechecks(
        std::array::IntoIter<Screen, 2>,
        std::vec::IntoIter<&'static str>,
    ),
    Repeating {
        screen: Screen,
        clock: Arc<dyn clock::Clock>,
        slow_error: bool,
        reads: usize,
    },
    LiveWords(&'static str, Box<dyn FnMut() -> Reading<Screen> + Send>),
}
use DialogFrame::{Animation, LiveWords, Words};

impl ObservationPort for DialogFrame {
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        let text = match *self {
            Self::Speed {
                ref mut ocr_calls,
                late_two,
                ref mut succeeds_on,
                ..
            } => {
                *ocr_calls += 1;
                if late_two && *ocr_calls == 2 {
                    *succeeds_on = Some(1);
                }
                ""
            }
            Words(text) | LiveWords(text, _) => text,
            Animation(_, ref mut frames) | DialogFrame::Rechecks(_, ref mut frames) => {
                frames.next().expect("unexpected OCR after veto")
            }
            DialogFrame::Repeating {
                ref clock,
                slow_error,
                ref mut reads,
                ..
            } => {
                *reads += 1;
                assert!(*reads <= 400, "guard rechecks bypassed the wait deadline");
                if slow_error {
                    clock.sleep(Duration::from_millis(1100));
                    return Err(CvError::Other("temporary OCR failure".into()));
                }
                if *reads % 2 == 1 {
                    "败北"
                } else {
                    ""
                }
            }
        };
        if text == "unavailable" {
            return Err(CvError::Other("offline".into()));
        }
        Ok(OcrRegionResult {
            fragments: text
                .split('|')
                .map(|s| OcrFragment {
                    text: s.into(),
                    region: area,
                    ocr_confidence: 0.99,
                })
                .collect(),
            full_text: text.into(),
        })
    }
    fn screen(&mut self) -> Reading<Screen> {
        match self {
            Self::Speed {
                taps,
                after_tap,
                visible_screen,
                ..
            } => Ok(
                if visible_screen
                    .as_ref()
                    .is_some_and(|visible| visible.load(Ordering::Relaxed))
                    || taps.load(Ordering::Relaxed) == 0
                {
                    Screen::Attack
                } else {
                    *after_tap
                },
            ),
            Words(_) => Ok(Screen::Unknown),
            Animation(screen, _) | DialogFrame::Repeating { screen, .. } => Ok(*screen),
            DialogFrame::Rechecks(screens, _) => Ok(screens.next().expect("unexpected recheck")),
            LiveWords(_, read_screen) => read_screen(),
        }
    }
    fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
        unreachable!()
    }
    fn label(&mut self) -> Reading<(String, f64)> {
        unreachable!()
    }
    fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
        let found = match (screen, name) {
            (ATTACK_SCREEN, ATTACK_SCREEN_SPEED_1_ELEMENT) => matches!(
                self,
                Self::Speed {
                    icon_visible: true,
                    ..
                }
            ),
            (ATTACK_SCREEN, ATTACK_SCREEN_SPEED_2_ELEMENT) => {
                matches!(self, Self::Speed { taps, succeeds_on: Some(n), .. } if taps.load(Ordering::Relaxed) >= *n)
            }
            (BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT) => matches!(self, LiveWords(..)),
            ("InterludeCompletion", "reward_continue" | "reward_title") => true,
            _ => panic!("unexpected element {screen}/{name}"),
        };
        Ok(ElementMatch {
            found,
            x: 0.5,
            y: 0.9,
            score: 1.,
            region: None,
        })
    }
    fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
        unreachable!()
    }
    fn slot_luma(&mut self, _: Point) -> Reading<f64> {
        unreachable!()
    }
    fn skill_sample(
        &mut self,
        _: Option<Point>,
        _: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillSample> {
        unreachable!()
    }
    fn skill_dialog(&mut self, _: Option<&Path>) -> Reading<SkillUseDialogProbe> {
        unreachable!()
    }
    fn cards(
        &mut self,
        _: &[u32],
        _: Option<&Path>,
        _: bool,
        _: bool,
    ) -> Reading<Vec<CommandCardMatch>> {
        unreachable!()
    }
}

fn guard(protected: bool) -> (ClickFirewall, Arc<AtomicUsize>) {
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.chapter_clear = protected;
    config.ap_recovery_items = vec![ApRecoveryItem::Gold, ApRecoveryItem::Rainbow];
    let count = Arc::new(AtomicUsize::new(0));
    (
        ClickFirewall::new(
            Box::new(Counter(count.clone())),
            (1920, 1080),
            Server::Cn,
            &config,
        ),
        count,
    )
}

fn tap_with_dialog(
    last: Option<Screen>,
    live: Option<Screen>,
    text: &'static str,
) -> Result<(), String> {
    let (mut firewall, calls) = guard(false);
    if let Some(screen) = last {
        firewall.observe(screen);
    }
    let mut frame = LiveWords(
        text,
        Box::new(move || live.ok_or_else(|| CvError::Other("screen unavailable".into()))),
    );
    let result = firewall.dispatch(
        &mut frame,
        &AtomicBool::new(false),
        Gesture::Tap(Point::new(0.56, 0.32)),
        Intent::Ordinary,
    );
    assert_eq!(calls.load(Ordering::Relaxed), usize::from(result.is_ok()));
    result.map(|_| ())
}

#[test]
fn firewall_allows_defeat_words_in_names_only_on_confirmed_support_and_results() {
    use Screen::*;
    let screens = [
        SupportSelect,
        BattleResultBond,
        BattleResultExp,
        BattleResultLoot,
        BattleResultFriendRequest,
        BattleResultContinue,
    ];
    for last in screens {
        for live in screens {
            for name in ["败北女主", "从不败北", "全灭", "战败", "战斗失败"] {
                assert_eq!(
                    tap_with_dialog(Some(last), Some(live), name),
                    Ok(()),
                    "{last} → {live}: {name}"
                );
            }
        }
    }
}

#[test]
fn firewall_bare_defeat_words_still_stop_on_unconfirmed_or_unsafe_screens() {
    use Screen::*;
    for other in [
        None,
        Some(Unknown),
        Some(Battle),
        Some(Attack),
        Some(TeamConfirm),
        Some(TeamChange),
        Some(InterludeList),
        Some(InterludeMap),
        Some(InterludeStory),
        Some(InterludeCompletion),
        Some(RankUpQuest),
        Some(ServantSelect),
        Some(OwnedGrandCePopup),
    ] {
        for (last, live) in [
            (Some(SupportSelect), other),
            (other, Some(SupportSelect)),
            (other, other),
        ] {
            for word in ["败北", "战斗失败", "全灭", "战败"] {
                assert_eq!(
                    tap_with_dialog(last, live, word),
                    Err("检测到战败画面，已暂停点击".into()),
                    "{last:?} → {live:?}: {word}"
                );
            }
        }
    }
    assert!(tap_with_dialog(Some(APRecovery), Some(SupportSelect), "败北").is_err());
    assert!(tap_with_dialog(Some(SupportSelect), Some(APRecovery), "败北").is_err());
}

#[test]
fn bare_defeat_blocks_even_the_skip_tap_outside_the_dialog() {
    for screen in [
        Screen::Battle,
        Screen::Attack,
        Screen::Unknown,
        Screen::TeamConfirm,
    ] {
        let (mut firewall, calls) = guard(true);
        firewall.observe(screen);
        for text in [
            "败北",
            "战败",
            "全灭",
            "战斗失败",
            "败北|撤退",
            "行动力回复",
        ] {
            assert!(
                firewall
                    .dispatch(
                        &mut Words(text),
                        &AtomicBool::new(false),
                        Gesture::Tap(SKIP_ANIMATION_BUTTON),
                        Intent::Ordinary,
                    )
                    .is_err(),
                "{screen} {text}"
            );
        }
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn skill_speedup_holds_above_the_dialog_require_a_clean_frame_each_time() {
    let point = SKIP_ANIMATION_BUTTON;
    assert_eq!(point.y, 0.095);
    for screen in [
        Screen::Battle,
        Screen::Attack,
        Screen::TeamConfirm,
        Screen::Unknown,
    ] {
        let (mut firewall, calls) = guard(true);
        firewall.observe(screen);
        let mut hold = |text| {
            firewall.dispatch(
                &mut Words(text),
                &AtomicBool::new(false),
                Gesture::Swipe(point, point, 0, Some(420)),
                Intent::Ordinary,
            )
        };
        for text in [
            "败北",
            "战败",
            "全灭",
            "败北|撤退",
            "使用圣晶石",
            "使用令咒",
            "是否续关",
            "行动力回复",
            "unavailable",
        ] {
            assert!(hold(text).is_err(), "{screen} {text}");
        }
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        hold("技能发动").unwrap();
        assert!(hold("是否续关").is_err());
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}

fn animation_runner(
    screen: Screen,
    frames: Vec<&'static str>,
    story: bool,
) -> (Runner, Arc<AtomicUsize>) {
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.chapter_clear = true;
    config.story_clear = story;
    animation_runner_with_config(screen, frames, config)
}

fn animation_runner_with_config(
    screen: Screen,
    frames: Vec<&'static str>,
    config: RunConfig,
) -> (Runner, Arc<AtomicUsize>) {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let calls = Arc::new(AtomicUsize::new(0));
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        Arc::new(clock::VirtualClock::default()),
        Box::new(Animation(screen, frames.into_iter())),
        Box::new(Counter(calls.clone())),
    );
    assert_eq!(runner.detect_run_screen().unwrap(), screen);
    runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
    runner.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted {
        at: runner.clock.now(),
    });
    runner.clock.sleep(Duration::from_secs(1));
    (runner, calls)
}

#[test]
fn transient_defeat_discards_the_skip_then_a_fresh_clean_poll_can_tap() {
    for screen in [Screen::Unknown, Screen::Battle] {
        for frames in [
            vec!["败北", "", "", ""],
            vec!["战败", "全灭", "", "", ""],
            // The live firewall observes a subtitle after the initial guard.
            vec!["", "战斗失败", "", "", ""],
        ] {
            let (mut runner, calls) = animation_runner(screen, frames, true);
            if screen == Screen::Battle {
                runner.handle_battle().unwrap();
            } else {
                assert_eq!(
                    runner.skip_attack_animation_if_due(screen, false).unwrap(),
                    GuardedPoll::Reobserve
                );
            }
            assert_eq!(calls.load(Ordering::Relaxed), 0);
            assert!(matches!(
                *runner.state.lock().unwrap(),
                RunnerState::Running
            ));
            runner.clock.sleep(Duration::from_secs(1));
            runner.detect_run_screen().unwrap();
            assert_eq!(
                runner.skip_attack_animation_if_due(screen, false).unwrap(),
                GuardedPoll::Proceed
            );
            assert_eq!(calls.load(Ordering::Relaxed), 1);
        }
    }
}

#[test]
fn periodic_inactive_battle_probe_confirms_defeat_even_without_an_armed_skip() {
    for sustained in [false, true] {
        let frames = if sustained {
            vec!["战败"; 3]
        } else {
            vec!["战败", ""]
        };
        let (mut runner, calls) = animation_runner(Screen::Battle, frames, false);
        runner.battle = BattleState::new();
        for _ in 0..4 {
            runner.handle_battle().unwrap();
        }
        assert_eq!(
            matches!(*runner.state.lock().unwrap(), RunnerState::Error { .. }),
            sustained
        );
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn sustained_defeat_first_seen_by_the_live_firewall_stops_without_a_tap() {
    for screen in [Screen::Unknown, Screen::Battle] {
        let (mut runner, calls) =
            animation_runner(screen, vec!["", "败北", "战斗败北", "战斗败北"], true);
        let start = runner.clock.now();
        assert_eq!(
            runner.skip_attack_animation_if_due(screen, false).unwrap(),
            GuardedPoll::Stop(None)
        );
        assert_eq!(runner.clock.elapsed(start), Duration::from_millis(2500));
        assert!(matches!(
            *runner.state.lock().unwrap(),
            RunnerState::Error { .. }
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn sustained_bare_defeat_requires_three_observations_and_never_taps() {
    for screen in [Screen::Unknown, Screen::Battle] {
        for text in ["败北", "战斗败北", "全灭", "战斗失败"] {
            let (mut runner, calls) = animation_runner(screen, vec![text; 3], false);
            let start = runner.clock.now();
            assert_eq!(
                runner.skip_attack_animation_if_due(screen, false).unwrap(),
                GuardedPoll::Stop(None)
            );
            assert_eq!(runner.clock.elapsed(start), Duration::from_millis(2500));
            assert!(
                matches!(&*runner.state.lock().unwrap(), RunnerState::Error { message } if message.contains("战斗败北"))
            );
            assert_eq!(calls.load(Ordering::Relaxed), 0);
        }
    }
}

#[test]
fn explicit_revive_and_ap_recovery_stop_on_first_observation_even_during_recheck() {
    for text in [
        "使用圣晶石",
        "使用令咒",
        "是否续关",
        "是否继续战斗",
        "败北|撤退",
        "撤退|续关",
        "是否使用3划令咒或1个圣晶石续关？",
        "行动力回复",
    ] {
        for delayed in [false, true] {
            let frames = if delayed {
                vec!["败北", text]
            } else {
                vec![text]
            };
            let (mut runner, calls) = animation_runner(Screen::Unknown, frames, true);
            let start = runner.clock.now();
            assert_eq!(
                runner
                    .skip_attack_animation_if_due(Screen::Unknown, false)
                    .unwrap(),
                GuardedPoll::Stop(None)
            );
            assert_eq!(
                runner.clock.elapsed(start),
                Duration::from_millis(if delayed { 1250 } else { 0 })
            );
            assert_eq!(
                runner.progress.lock().unwrap().ap_recovery_seen,
                text == "行动力回复"
            );
            assert!(matches!(
                *runner.state.lock().unwrap(),
                RunnerState::Error { .. }
            ));
            assert_eq!(calls.load(Ordering::Relaxed), 0);
        }
    }
}

#[test]
fn transient_defeat_discards_both_reward_tap_and_story_handoff_candidates() {
    for story in [true, false] {
        let (mut runner, calls) = animation_runner(Screen::Unknown, vec!["战败", ""], story);
        let decision = if story {
            runner.probe_story_clear_post_battle_completion(Screen::Unknown, true, 2)
        } else {
            runner.handle_chapter_clear_reward(Screen::Unknown)
        };
        assert_eq!(decision.unwrap(), GuardedPoll::Reobserve);
        assert_eq!(runner.completed_mission_runs, 0);
        assert!(matches!(
            *runner.state.lock().unwrap(),
            RunnerState::Running
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn defeat_guard_does_not_carry_bare_words_between_battle_and_unknown() {
    use Screen::{Battle, Unknown};
    for (initial, delayed, elapsed_ms) in [
        (Battle, [Unknown, Unknown], 1250),
        (Unknown, [Battle, Battle], 1250),
        (Battle, [Battle, Unknown], 2500),
        (Unknown, [Unknown, Battle], 2500),
    ] {
        // Cover both the pre-check and a first hit at the dispatch firewall.
        for late in [false, true] {
            let (mut runner, calls) = animation_runner(initial, vec![], false);
            let mut words = vec!["败北"; 3];
            if late {
                words.insert(0, "");
            }
            runner.io = io::RunnerIo::Offline(Box::new(DialogFrame::Rechecks(
                delayed.into_iter(),
                words.into_iter(),
            )));
            let start = runner.clock.now();
            assert_eq!(
                runner.skip_attack_animation_if_due(initial, false).unwrap(),
                GuardedPoll::Reobserve,
                "{initial} -> {delayed:?}, late={late}"
            );
            assert_eq!(
                runner.clock.elapsed(start),
                Duration::from_millis(elapsed_ms)
            );
            assert!(matches!(
                *runner.state.lock().unwrap(),
                RunnerState::Running
            ));
            assert_eq!(calls.load(Ordering::Relaxed), 0);
        }
    }
}

#[test]
fn defeat_guard_prioritizes_explicit_danger_over_a_changed_screen() {
    for (live, text, ap) in [
        (Screen::Unknown, "使用令咒", false),
        (Screen::Unknown, "行动力回复", true),
        (Screen::APRecovery, "败北", true),
    ] {
        let (mut runner, calls) = animation_runner(Screen::Battle, vec![], false);
        runner.io =
            io::RunnerIo::Offline(Box::new(Animation(live, vec!["败北", text].into_iter())));
        let start = runner.clock.now();
        assert_eq!(
            runner
                .skip_attack_animation_if_due(Screen::Battle, false)
                .unwrap(),
            GuardedPoll::Stop(None)
        );
        assert_eq!(runner.clock.elapsed(start), Duration::from_millis(1250));
        assert_eq!(runner.progress.lock().unwrap().ap_recovery_seen, ap);
        assert!(matches!(
            *runner.state.lock().unwrap(),
            RunnerState::Error { .. }
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn defeat_guard_rechecks_actionability_even_when_battle_does_not_change() {
    let (mut runner, calls) = animation_runner(Screen::Battle, vec![], false);
    // LiveWords reports the attack button as present at the delayed probe.
    runner.io = io::RunnerIo::Offline(Box::new(LiveWords("败北", Box::new(|| Ok(Screen::Battle)))));
    let start = runner.clock.now();
    assert_eq!(
        runner
            .skip_attack_animation_if_due(Screen::Battle, false)
            .unwrap(),
        GuardedPoll::Reobserve
    );
    assert_eq!(runner.clock.elapsed(start), Duration::from_millis(1250));
    assert!(matches!(
        *runner.state.lock().unwrap(),
        RunnerState::Running
    ));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn defeat_guard_discards_bare_words_after_a_screen_change_or_actionable_battle() {
    for next in [
        Screen::SupportSelect,
        Screen::BattleResultLoot,
        Screen::Attack,
        Screen::Battle,
    ] {
        for change_on in [1, 2] {
            let (mut runner, calls) = animation_runner(Screen::Unknown, vec![], false);
            let mut reads = 0;
            runner.io = io::RunnerIo::Offline(Box::new(LiveWords(
                "败北",
                Box::new(move || {
                    reads += 1;
                    Ok(if reads < change_on {
                        Screen::Unknown
                    } else {
                        next
                    })
                }),
            )));
            let start = runner.clock.now();
            assert_eq!(
                runner
                    .check_chapter_clear_defeat_guard(Screen::Unknown)
                    .unwrap(),
                GuardedPoll::Reobserve,
                "{next}"
            );
            assert_eq!(
                runner.clock.elapsed(start),
                Duration::from_millis(1250 * change_on)
            );
            assert!(matches!(
                *runner.state.lock().unwrap(),
                RunnerState::Running
            ));
            assert_eq!(calls.load(Ordering::Relaxed), 0);
        }
    }
}

#[test]
fn defeat_guard_never_confirms_bare_words_from_an_unreadable_live_screen() {
    let (mut runner, calls) = animation_runner(Screen::Unknown, vec![], false);
    runner.io = io::RunnerIo::Offline(Box::new(LiveWords(
        "战败",
        Box::new(|| Err(CvError::Other("screen missing".into()))),
    )));
    assert_eq!(
        runner
            .check_chapter_clear_defeat_guard(Screen::Unknown)
            .unwrap(),
        GuardedPoll::Reobserve
    );
    assert!(matches!(
        *runner.state.lock().unwrap(),
        RunnerState::Running
    ));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn defeat_guard_reobservations_do_not_renew_battle_or_unknown_deadlines() {
    for screen in [Screen::Battle, Screen::Unknown] {
        for slow_error in [false, true] {
            let (mut runner, calls) = animation_runner(screen, vec![], false);
            // Cards were submitted, so both wait for the whole attack animation.
            runner.config.unknown_screen_timeout_count = 10;
            let clock = runner.clock.clone();
            let state = runner.state.clone();
            runner.io = io::RunnerIo::Offline(Box::new(DialogFrame::Repeating {
                screen,
                clock: clock.clone(),
                slow_error,
                reads: 0,
            }));
            let start = clock.now();
            runner.run();
            let elapsed = clock.elapsed(start);
            let budget = Duration::from_secs(180);
            let message = if screen == Screen::Battle {
                "战斗画面长时间未恢复"
            } else {
                "无法识别当前画面"
            };
            let state = state.lock().unwrap();
            assert!(
                matches!(&*state, RunnerState::Error { message: reason } if reason.contains(message)),
                "{screen} slow={slow_error} {state:?}"
            );
            // A read already in flight can straddle the deadline, never a new budget.
            assert!(
                elapsed >= budget && elapsed < budget + Duration::from_millis(1750),
                "{screen} slow={slow_error} elapsed={elapsed:?}"
            );
            assert_eq!(calls.load(Ordering::Relaxed), 0);
        }
    }
}

#[test]
fn reward_dispatch_drops_a_late_bare_word_and_only_taps_a_fresh_reward() {
    for screen in [Screen::Unknown, Screen::InterludeCompletion] {
        let (mut runner, calls) = animation_runner(screen, vec!["", "败北", "", "", ""], false);
        assert_eq!(
            runner.handle_chapter_clear_reward(screen).unwrap(),
            GuardedPoll::Reobserve
        );
        assert_eq!(runner.completed_mission_runs, 0);
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        assert!(matches!(
            *runner.state.lock().unwrap(),
            RunnerState::Running
        ));
        runner.detect_run_screen().unwrap();
        assert!(matches!(
            runner.handle_chapter_clear_reward(screen).unwrap(),
            GuardedPoll::Stop(Some(_))
        ));
        assert_eq!(runner.completed_mission_runs, 1);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(matches!(
            *runner.state.lock().unwrap(),
            RunnerState::Finished
        ));
    }
}

#[test]
fn reward_dispatch_stops_immediately_on_late_explicit_danger() {
    for screen in [Screen::Unknown, Screen::InterludeCompletion] {
        for danger in ["使用圣晶石", "是否续关", "行动力回复"] {
            let (mut runner, calls) = animation_runner(screen, vec!["", danger], false);
            let start = runner.clock.now();
            assert_eq!(
                runner.handle_chapter_clear_reward(screen).unwrap(),
                GuardedPoll::Stop(None)
            );
            assert_eq!(runner.clock.elapsed(start), Duration::ZERO);
            assert_eq!(calls.load(Ordering::Relaxed), 0);
            assert_eq!(runner.completed_mission_runs, 0);
            assert!(matches!(
                *runner.state.lock().unwrap(),
                RunnerState::Error { .. }
            ));
        }
    }
}

#[test]
fn firewall_failed_runner_poll_invalidates_the_previous_support_or_result_screen() {
    for (screen, point) in [
        (Screen::BattleResultContinue, BATTLE_RESULT_CONTINUE_STOP),
        (Screen::SupportSelect, Point::new(0.56, 0.32)),
    ] {
        let mut polls = [Ok(screen), Err(CvError::Other("poll failed".into()))].into_iter();
        // After the failed poll, even a live recheck would see an eligible page.
        let frame = LiveWords("败北", Box::new(move || polls.next().unwrap_or(Ok(screen))));
        let calls = Arc::new(AtomicUsize::new(0));
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut runner = Runner::offline(
            serde_json::from_value(minimal_run_config_json()).unwrap(),
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(frame),
            Box::new(Counter(calls.clone())),
        );
        assert_eq!(runner.detect_run_screen().unwrap(), screen);
        assert!(matches!(
            runner.detect_run_screen(),
            Err(CvError::Other(message)) if message == "poll failed"
        ));
        assert_eq!(
            runner.try_tap_at(point),
            Err("检测到战败画面，已暂停点击".into()),
            "{screen}"
        );
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        // A later successful poll restores eligibility for a fresh check.
        assert_eq!(runner.detect_run_screen().unwrap(), screen);
        runner.try_tap_at(point).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn firewall_resource_and_continue_text_blocks_even_without_a_retreat_button() {
    for screen in [Screen::SupportSelect, Screen::BattleResultContinue] {
        for text in [
            "败北|是否使用3划令咒或1个圣晶石续关？",
            "3划令咒|续关",
            "1个圣晶石|续关",
        ] {
            assert_eq!(
                tap_with_dialog(Some(screen), Some(screen), text),
                Err("检测到续关或资源消耗确认，已阻止误触".into()),
                "{screen}: {text}"
            );
        }
    }
}

#[test]
fn firewall_cancellation_during_live_screen_check_sends_no_touch() {
    let (mut firewall, calls) = guard(false);
    firewall.observe(Screen::SupportSelect);
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let mut frame = LiveWords(
        "败北",
        Box::new(move || {
            stop.store(true, Ordering::Release);
            Ok(Screen::SupportSelect)
        }),
    );
    assert_eq!(
        firewall.dispatch(
            &mut frame,
            &cancel,
            Gesture::Tap(Point::new(0.56, 0.32)),
            Intent::Ordinary,
        ),
        Err("操作已取消".into())
    );
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn firewall_confirmed_support_and_results_never_exempt_recovery_or_revive_prompts() {
    for screen in [Screen::SupportSelect, Screen::BattleResultFriendRequest] {
        for text in [
            "使用圣晶石|继续战斗",
            "使用令咒",
            "行动力回复",
            "是否续关",
            "是否继续战斗",
            "败北女主|使用圣晶石",
            "全灭|行动力回复",
            "战败|是否续关",
        ] {
            assert!(
                tap_with_dialog(Some(screen), Some(screen), text).is_err(),
                "{screen}: {text}"
            );
        }
    }
}

#[test]
fn scheduler_blocks_runtime_spells_and_resource_taps_even_if_recovery_items_are_present() {
    let mut json = minimal_run_config_json();
    json["schedulerZeroSpend"] = serde_json::json!(true);
    let mut config: RunConfig = serde_json::from_value(json).unwrap();
    assert!(!config.scheduler_zero_spend);
    assert!(command_spell_allowed(&config));
    config.scheduler_zero_spend = true;
    config.ap_recovery_items = vec![ApRecoveryItem::Gold, ApRecoveryItem::Rainbow];
    assert!(serde_json::to_value(&config)
        .unwrap()
        .get("schedulerZeroSpend")
        .is_none());
    assert!(!command_spell_allowed(&config));
    let calls = Arc::new(AtomicUsize::new(0));
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut runner = Runner::offline(
        config.clone(),
        vec![],
        &run,
        Arc::new(clock::VirtualClock::default()),
        Box::new(Words("使用令咒")),
        Box::new(Counter(calls.clone())),
    );
    let turn = serde_json::from_value(serde_json::json!({
        "id": "test", "preparationActions": [
            {"id":"spell", "type":"commandSpell", "spell":"restore", "target":"servant_1"}
        ]
    }))
    .unwrap();
    assert!(runner.execute_turn_skills(&turn).unwrap());
    let mut firewall = ClickFirewall::new(
        Box::new(Counter(calls.clone())),
        (1920, 1080),
        Server::Cn,
        &config,
    );
    let cancel = AtomicBool::new(false);
    for (screen, words, intent, point) in [
        (
            Screen::Battle,
            "使用令咒",
            Intent::Spell,
            Point::new(0.66, 0.78),
        ),
        (
            Screen::APRecovery,
            "使用黄金果实回复行动力",
            Intent::Recovery(Some(ApRecoveryItem::Gold)),
            Point::new(0.29, 0.45),
        ),
        (
            Screen::APRecovery,
            "使用圣晶石回复行动力",
            Intent::Recovery(Some(ApRecoveryItem::Rainbow)),
            Point::new(0.29, 0.45),
        ),
    ] {
        firewall.observe(screen);
        assert!(firewall
            .dispatch(&mut Words(words), &cancel, Gesture::Tap(point), intent)
            .is_err());
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn ap_veto_requires_an_available_apple_and_never_authorizes_a_regular_tap() {
    use ApRecoveryItem::{Gold, Rainbow};
    for mode in [
        "normal",
        "none",
        "scheduled",
        "chapter",
        "exhausted",
        "quartz",
        "story",
        "story-off",
        "story-limit",
        "story-scheduled",
        "story-quartz",
        "revive",
    ] {
        for entry in [
            Screen::Battle,
            Screen::TeamConfirm,
            Screen::BattleResultContinue,
            Screen::SupportSelect,
            Screen::APRecovery,
        ] {
            // The cached AP screen vetoes before OCR. Mixed prompts are
            // tested where the live dialog check is actually reached.
            if mode == "revive" && entry == Screen::APRecovery {
                continue;
            }
            let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
            config.ap_recovery_items = match mode {
                "none" => vec![],
                "quartz" | "story-quartz" => vec![Rainbow],
                _ => vec![Gold],
            };
            config.scheduler_zero_spend = mode.ends_with("scheduled");
            config.story_clear = mode.starts_with("story");
            config.chapter_clear = mode == "chapter" || config.story_clear;
            config.story_push_allow_apple_recovery = config.story_clear && mode != "story-off";
            if mode == "story-limit" {
                config.story_apple_attempts = STORY_APPLE_ATTEMPT_LIMIT;
            }
            config.ap_recovery_limits.gold = Some(1);
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let calls = Arc::new(AtomicUsize::new(0));
            let words = if mode == "revive" {
                "行动力回复|使用圣晶石续关"
            } else {
                "行动力回复"
            };
            let mut runner = Runner::offline(
                config,
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(Words(words)),
                Box::new(Counter(calls.clone())),
            );
            runner.ap_recovery_usage.gold = u32::from(mode == "exhausted");
            runner.touch.observe(entry);
            assert!(!runner.tap_at("test", Point::new(0.9, 0.93)));
            if matches!(mode, "normal" | "story") {
                assert_eq!(*run.state.lock_or_recover(), RunnerState::Running);
                assert_eq!(runner.touch.ap_rechecks, 1);
            } else {
                assert!(
                    matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }),
                    "{entry:?} {mode}"
                );
                assert_eq!(runner.touch.ap_rechecks, 0);
            }
            assert_eq!(calls.load(Ordering::Relaxed), 0);
            assert!(!runner.battle_result_continue_handled);
            assert!(matches!(runner.battle.flow, BattleFlowState::PreBattle));
        }
    }
}

#[test]
fn ap_veto_is_bounded_across_flickering_backgrounds_and_resets_on_clear_or_ap() {
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.ap_recovery_items = vec![ApRecoveryItem::Gold];
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let calls = Arc::new(AtomicUsize::new(0));
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        Arc::new(clock::VirtualClock::default()),
        Box::new(Words("行动力回复")),
        Box::new(Counter(calls.clone())),
    );
    for destination in [Screen::APRecovery, Screen::TeamConfirm] {
        runner.touch.observe(Screen::Battle);
        runner.io = io::RunnerIo::Offline(Box::new(Words("行动力回复")));
        assert!(!runner.tap_at("Battle", SKIP_ANIMATION_BUTTON));
        for screen in [
            Screen::Battle,
            Screen::TeamConfirm,
            Screen::Unknown,
            Screen::BattleResultContinue,
        ] {
            assert_eq!(
                runner.recheck_ap_prompt(screen).unwrap(),
                GuardedPoll::Reobserve
            );
        }
        runner.io = io::RunnerIo::Offline(Box::new(Words("")));
        assert_eq!(
            runner.recheck_ap_prompt(destination).unwrap(),
            GuardedPoll::Proceed
        );
        assert_eq!(runner.touch.ap_rechecks, 0);
    }
    runner.io = io::RunnerIo::Offline(Box::new(Words("行动力回复")));
    assert!(!runner.tap_at("Battle", SKIP_ANIMATION_BUTTON));
    for _ in 0..5 {
        assert_eq!(
            runner.recheck_ap_prompt(Screen::Battle).unwrap(),
            GuardedPoll::Reobserve
        );
    }
    assert_eq!(
        runner.recheck_ap_prompt(Screen::Unknown).unwrap(),
        GuardedPoll::Stop(None)
    );
    assert!(
        matches!(&*run.state.lock_or_recover(), RunnerState::Error { message } if message.contains("无法确认回复页面"))
    );
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn story_ap_discovered_by_defeat_or_support_guard_uses_the_same_authorization() {
    for (enabled, scheduled, attempts, allowed) in [
        (true, false, 0, true),
        (false, false, 0, false),
        (true, true, 0, false),
        (true, false, STORY_APPLE_ATTEMPT_LIMIT, false),
    ] {
        for support in [false, true] {
            let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
            config.chapter_clear = true;
            config.story_clear = true;
            config.ap_recovery_items = vec![ApRecoveryItem::Gold];
            config.story_push_allow_apple_recovery = enabled;
            config.story_apple_attempts = attempts;
            config.scheduler_zero_spend = scheduled;
            let (mut r, taps) =
                animation_runner_with_config(Screen::Unknown, vec!["行动力回复"], config);
            if support {
                assert!(r.handle_story_clear_prebattle_support_modal().unwrap());
                assert_eq!(r.battle.story_in_run_support_modal_taps, 0);
            } else {
                let decision = r
                    .skip_attack_animation_if_due(Screen::Unknown, false)
                    .unwrap();
                assert_eq!(
                    decision,
                    if allowed {
                        GuardedPoll::Reobserve
                    } else {
                        GuardedPoll::Stop(None)
                    }
                );
            }
            assert_eq!(
                matches!(*r.state.lock_or_recover(), RunnerState::Running),
                allowed
            );
            assert_eq!(r.config.story_apple_attempts, attempts);
            assert_eq!(taps.load(Ordering::Relaxed), 0);
        }
    }
}

#[test]
fn firewall_covers_taps_holds_swipes_and_drags_before_the_transport() {
    let p = Point::new(0.66, 0.78);
    let a = Point::new(0.04, 0.46);
    let b = Point::new(0.98, 0.46);
    let cancel = AtomicBool::new(false);
    let (mut firewall, calls) = guard(true);
    firewall.observe(Screen::Battle);
    for words in [
        "使用|圣晶石|继续战斗",
        "行动力|回复",
        "战斗失败",
        "unavailable",
    ] {
        for gesture in [
            Gesture::Tap(p),
            Gesture::Swipe(p, p, 420, None),
            Gesture::Swipe(a, b, 140, None),
            Gesture::Swipe(b, a, 340, Some(60)),
        ] {
            assert!(firewall
                .dispatch(&mut Words(words), &cancel, gesture, Intent::Ordinary)
                .is_err());
        }
    }
    for intent in [Intent::Spell, Intent::Recovery(Some(ApRecoveryItem::Gold))] {
        assert!(firewall
            .dispatch(&mut Words(""), &cancel, Gesture::Tap(p), intent)
            .is_err());
    }
    firewall.observe(Screen::APRecovery);
    assert!(firewall
        .dispatch(&mut Words(""), &cancel, Gesture::Tap(p), Intent::Ordinary)
        .is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn firewall_normal_farming_requires_matching_intent_and_rejects_revive() {
    use ApRecoveryItem::*;
    use Intent::*;
    let (mut firewall, calls) = guard(false);
    let cancel = AtomicBool::new(false);
    let mut attempt = |screen, text, intent| {
        firewall.observe(screen);
        firewall.dispatch(
            &mut Words(text),
            &cancel,
            Gesture::Tap(match intent {
                Recovery(_) => Point::new(0.29, 0.45),
                _ => Point::new(0.66, 0.78),
            }),
            intent,
        )
    };
    assert!(attempt(Screen::Battle, "使用令咒", Spell).is_ok());
    assert!(attempt(Screen::Battle, "使用令咒|继续战斗", Spell).is_err());
    assert!(attempt(Screen::Battle, "使用令咒|全体复活", Ordinary).is_err());
    assert!(attempt(Screen::Battle, "行动力回复", Recovery(Some(Gold))).is_err());
    assert!(attempt(
        Screen::APRecovery,
        "使用黄金果实回复行动力",
        Recovery(Some(Gold))
    )
    .is_ok());
    assert!(attempt(Screen::APRecovery, "行动力回复", Recovery(Some(Bronze))).is_err());
    assert!(attempt(
        Screen::APRecovery,
        "使用圣晶石回复行动力",
        Recovery(Some(Gold))
    )
    .is_err());
    assert!(attempt(
        Screen::APRecovery,
        "使用圣晶石回复行动力",
        Recovery(Some(Rainbow))
    )
    .is_ok());
    assert!(attempt(
        Screen::APRecovery,
        "使用圣晶石|继续战斗",
        Recovery(Some(Rainbow))
    )
    .is_err());
    cancel.store(true, Ordering::Release);
    assert!(attempt(Screen::Battle, "", Ordinary).is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}

// Foreground strings from the shipped ap_recovery_cn_*_dialog.png captures,
// including inventory labels visible behind a translucent confirmation.
const GOLD_DIALOG: &str =
    "圣晶石|消耗1个黄金果实|回复行动力100%(+140)|黄金果是否执行？|白银果实|取消|决定";
const QUARTZ_DIALOG: &str = "消耗1个圣晶石|回复行动力100%(+140)|是否执行？|确认后，将立刻回复行动力并消耗圣晶石。|确认后将无法取消。|取消|决定";
const SILVER_DIALOG: &str = "自银果实|消耗1个，回复行动力50%(+70)|白银果实的消耗数：1个|是否执行消耗白银果实来回复行动力？|取消|决定";
const BRONZE_DIALOG: &str = "青铜果实|消耗1个，回复行动力+40|青铜果实的消耗数：1个|是否执行消耗青铜果实来回复行动力？|取消|决定";
const COPPER_DIALOG: &str = "赤铜果实|消耗1个，回复行动力+10|赤铜果实的消耗数：2个|是否执行消耗赤铜果实来回复行动力？|取消|決定";

fn recovery_guard() -> (ClickFirewall, Arc<AtomicUsize>) {
    use ApRecoveryItem::*;
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.ap_recovery_items = vec![Rainbow, Gold, Silver, Bronze, Copper];
    let count = Arc::new(AtomicUsize::new(0));
    let mut firewall = ClickFirewall::new(
        Box::new(Counter(count.clone())),
        (1920, 1080),
        Server::Cn,
        &config,
    );
    firewall.observe(Screen::APRecovery);
    (firewall, count)
}

#[test]
fn ap_confirmation_overlay_never_accepts_list_selection_or_scroll() {
    let (mut firewall, calls) = recovery_guard();
    let cancel = AtomicBool::new(false);
    for text in [
        GOLD_DIALOG,
        SILVER_DIALOG,
        BRONZE_DIALOG,
        COPPER_DIALOG,
        QUARTZ_DIALOG,
    ] {
        for (gesture, item) in [
            (
                Gesture::Tap(Point::new(0.3, 0.4)),
                Some(ApRecoveryItem::Gold),
            ),
            (
                Gesture::Swipe(AP_RECOVERY_SCROLL_FROM, AP_RECOVERY_SCROLL_TO, 350, None),
                None,
            ),
            (
                Gesture::Swipe(AP_RECOVERY_SCROLL_TO, AP_RECOVERY_SCROLL_FROM, 350, None),
                None,
            ),
        ] {
            let mut frame = LiveWords(text, Box::new(|| Ok(Screen::APRecovery)));
            assert!(firewall
                .dispatch(&mut frame, &cancel, gesture, Intent::Recovery(item))
                .is_err());
        }
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn firewall_recovery_verifies_each_cn_dialog_and_accounts_quoted_units_once() {
    use ApRecoveryItem::*;
    let (mut firewall, calls) = recovery_guard();
    let cancel = AtomicBool::new(false);
    let mut usage = BattleRunApRecoveryUsage::default();
    for (wanted, text, count) in [
        (Gold, GOLD_DIALOG, 1),
        (Rainbow, QUARTZ_DIALOG, 1),
        (Silver, SILVER_DIALOG, 1),
        (Bronze, BRONZE_DIALOG, 1),
        (Copper, COPPER_DIALOG, 2),
    ] {
        for requested in [Rainbow, Gold, Silver, Bronze, Copper] {
            let response = firewall.dispatch(
                &mut Words(text),
                &cancel,
                Gesture::Tap(ap_recovery_confirm_point(requested)),
                Intent::ConfirmRecovery(requested, Some(count)),
            );
            if wanted != requested {
                assert!(
                    response.is_err(),
                    "wrong confirmation {requested:?} on {wanted:?}"
                );
                continue;
            }
            let spend = response.unwrap().unwrap();
            assert_eq!(spend.item, wanted);
            assert_eq!(u32::from(spend.quantity), count);
            let (pending, closed) = resolve_pending_ap_recovery_item(Some(spend), Screen::Unknown);
            assert_eq!(pending, Some(spend));
            assert_eq!(closed, None);
            let (pending, closed) = resolve_pending_ap_recovery_item(pending, Screen::TeamConfirm);
            assert_eq!(pending, None);
            closed.unwrap().record(&mut usage);
            assert_eq!(usage.get(wanted), count);
        }
    }
    assert_eq!(calls.load(Ordering::Relaxed), 5);
}

#[test]
fn firewall_recovery_requires_a_unique_affordable_quote_at_the_confirm_button() {
    use ApRecoveryItem::*;
    let (mut firewall, calls) = recovery_guard();
    let cancel = AtomicBool::new(false);
    for (item, text, budget) in [
        (Copper, COPPER_DIALOG, Some(1)),
        (Rainbow, QUARTZ_DIALOG, Some(0)),
        (Gold, "", None),
        (Gold, "行动力回复|圣晶石|黄金果实|白银果实|关闭", None),
        (
            Gold,
            "消耗1个圣晶石|消耗1个黄金果实|回复行动力|是否执行|决定",
            None,
        ),
        (
            Gold,
            "消耗1个黄金果实|回复行动力|是否执行|决定|使用令咒",
            None,
        ),
        (Gold, "消耗1个黄金果实|回复行动力|是否执行|决定|战败", None),
        (Gold, "消耗1个黄金果实|回复行动力|是否执行", None),
        (Gold, "消耗2个黄金果实|回复行动力|是否执行|决定", None),
        (
            Copper,
            "赤铜果实的消耗数：0个|是否执行消耗赤铜果实来回复行动力？|决定",
            None,
        ),
        (
            Copper,
            "赤铜果实的消耗数：1个|是否执行消耗白银果实来回复行动力？|决定",
            None,
        ),
    ] {
        assert!(
            firewall
                .dispatch(
                    &mut Words(text),
                    &cancel,
                    Gesture::Tap(ap_recovery_confirm_point(item)),
                    Intent::ConfirmRecovery(item, budget)
                )
                .is_err(),
            "{text}"
        );
    }
    assert!(firewall
        .dispatch(
            &mut Words(GOLD_DIALOG),
            &cancel,
            Gesture::Tap(AP_RECOVERY_CONFIRM_LOWER),
            Intent::ConfirmRecovery(Gold, None)
        )
        .is_err());
    assert!(firewall
        .dispatch(
            &mut Words(QUARTZ_DIALOG),
            &cancel,
            Gesture::Tap(AP_RECOVERY_CONFIRM_UPPER),
            Intent::Recovery(Some(Rainbow))
        )
        .is_err());
    assert!(firewall
        .dispatch(
            &mut Words(GOLD_DIALOG),
            &cancel,
            Gesture::Swipe(
                AP_RECOVERY_CONFIRM_UPPER,
                AP_RECOVERY_CONFIRM_LOWER,
                100,
                None
            ),
            Intent::Recovery(None)
        )
        .is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn firewall_stop_interrupts_an_in_flight_battle_wait() {
    use crate::runner::clock::{Clock, SystemClock};
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let clock = SystemClock(run.cancel.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        clock.sleep(Duration::from_secs(5));
        tx.send(()).unwrap();
    });
    std::thread::sleep(Duration::from_millis(80));
    run.cancel.store(true, Ordering::Relaxed);
    rx.recv_timeout(Duration::from_millis(500))
        .expect("停止应打断长等待");
    worker.join().unwrap();
}

#[test]
fn firewall_single_quest_start_timeout_explains_terminal_without_tapping() {
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.unknown_screen_timeout_count = 2;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let calls = Arc::new(AtomicUsize::new(0));
    Runner::offline(
        config,
        vec![],
        &run,
        Arc::new(clock::VirtualClock::default()),
        Box::new(Words("终端")),
        Box::new(Counter(calls.clone())),
    )
    .run();
    let state = run.state.lock().unwrap();
    let RunnerState::Error { message } = &*state else {
        panic!("expected start timeout")
    };
    for hint in [
        "无法识别当前画面，已停止",
        "终端主页",
        "助战",
        "编队",
        "推图",
        "运行设置",
    ] {
        assert!(message.contains(hint), "{message}");
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn manual_story_only_allows_configured_single_apples_on_the_recovery_screen() {
    use ApRecoveryItem::*;
    let cancel = AtomicBool::new(false);
    for (enabled, scheduled, story) in [
        (true, false, true),
        (true, true, true),
        (false, false, true),
        (true, false, false),
    ] {
        let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
        assert!(!config.story_push_allow_apple_recovery);
        config.chapter_clear = true;
        config.story_clear = story;
        config.story_push_allow_apple_recovery = enabled;
        config.scheduler_zero_spend = scheduled;
        config.ap_recovery_items = vec![Rainbow, Gold, Silver, Bronze, Copper];
        let count = Arc::new(AtomicUsize::new(0));
        let mut firewall = ClickFirewall::new(
            Box::new(Counter(count.clone())),
            (1920, 1080),
            Server::Cn,
            &config,
        );
        let allowed = enabled && !scheduled && story;
        firewall.observe(Screen::Battle);
        assert!(firewall
            .dispatch(
                &mut Words(""),
                &cancel,
                Gesture::Tap(Point::new(0.3, 0.4)),
                Intent::Spell
            )
            .is_err());
        assert!(firewall
            .dispatch(
                &mut Words(GOLD_DIALOG),
                &cancel,
                Gesture::Tap(Point::new(0.3, 0.4)),
                Intent::Recovery(Some(Gold))
            )
            .is_err());
        firewall.observe(Screen::APRecovery);
        for (item, dialog) in [
            (Gold, GOLD_DIALOG),
            (Silver, SILVER_DIALOG),
            (Bronze, BRONZE_DIALOG),
            (
                Copper,
                "赤铜果实的消耗数：1个|是否执行消耗赤铜果实来回复行动力？|决定",
            ),
            (Rainbow, QUARTZ_DIALOG),
        ] {
            let expected = allowed && item != Rainbow;
            assert_eq!(
                firewall
                    .dispatch(
                        &mut Words("行动力回复"),
                        &cancel,
                        Gesture::Tap(Point::new(0.3, 0.4)),
                        Intent::Recovery(Some(item))
                    )
                    .is_ok(),
                expected
            );
            assert_eq!(
                firewall
                    .dispatch(
                        &mut Words(dialog),
                        &cancel,
                        Gesture::Tap(ap_recovery_confirm_point(item)),
                        Intent::ConfirmRecovery(item, None)
                    )
                    .is_ok(),
                expected
            );
        }
        for danger in [
            "回复行动力|战败",
            "回复行动力|是否续关",
            "消耗1个圣晶石|回复行动力",
            "unavailable",
        ] {
            assert!(firewall
                .dispatch(
                    &mut Words(danger),
                    &cancel,
                    Gesture::Tap(Point::new(0.3, 0.4)),
                    Intent::Recovery(Some(Gold))
                )
                .is_err());
        }
        assert!(firewall
            .dispatch(
                &mut Words(COPPER_DIALOG),
                &cancel,
                Gesture::Tap(ap_recovery_confirm_point(Copper)),
                Intent::ConfirmRecovery(Copper, None)
            )
            .is_err());
        assert_eq!(count.load(Ordering::Relaxed), if allowed { 8 } else { 0 });
    }
}

#[test]
fn submitted_story_apple_does_not_retry_or_release_quota_after_six_seconds_of_unknown() {
    use crate::runner::clock::{Clock, VirtualClock};
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.story_clear = true;
    config.story_push_allow_apple_recovery = true;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let clock = Arc::new(VirtualClock::default());
    let count = Arc::new(AtomicUsize::new(0));
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        clock.clone(),
        Box::new(Words("")),
        Box::new(Counter(count.clone())),
    );
    let spend = RecoverySpend {
        item: ApRecoveryItem::Gold,
        quantity: 1,
    };
    runner.record_ap_recovery_usage(spend);
    let start = clock.now();
    let result = runner.wait_for_ap_recovery_to_close(spend).unwrap();
    assert_eq!(clock.elapsed(start), Duration::from_secs(6));
    let outcome = story_recovery_result(Some(result));
    assert_eq!(outcome, StoryApRecoveryOutcome::UncertainOutcome);
    assert_eq!(
        outcome.pause_reason(),
        Some("已提交苹果确认但未能确认弹窗关闭，已保留额度记录并暂停核对")
    );
    assert_eq!(count.load(Ordering::Relaxed), 0);
    assert_eq!(run.progress.lock().unwrap().ap_recovery_usage.gold, 1);
}

#[test]
fn speed_check_yields_to_results_retries_lost_taps_and_bounds_live_misses() {
    use crate::sync_util::MutexExt;
    for (screen, succeeds_on, visible, expected_taps, proceed) in [
        (Screen::BattleResultBond, None, true, 1, false),
        (Screen::Battle, None, true, 1, false),
        (Screen::APRecovery, None, true, 1, false),
        (Screen::Unknown, None, true, 1, false),
        (Screen::Attack, Some(2), true, 2, true),
        (Screen::Attack, None, true, 3, true),
        (Screen::Attack, None, false, 0, true),
    ] {
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(AtomicUsize::new(0));
        let mut runner = Runner::offline(
            serde_json::from_value(minimal_run_config_json()).unwrap(),
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(DialogFrame::Speed {
                taps: taps.clone(),
                after_tap: screen,
                succeeds_on,
                icon_visible: visible,
                visible_screen: None,
                late_two: false,
                ocr_calls: 0,
            }),
            Box::new(Counter(taps.clone())),
        );
        runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        let start = runner.clock.now();
        if proceed {
            assert!(runner.ensure_battle_speed_level_two().unwrap());
        } else {
            runner.handle_attack().unwrap();
            assert!(!runner.battle.awaiting_attack_resolution());
            let event = if screen == Screen::Battle {
                BattleFlowEvent::BattleActionable
            } else {
                BattleFlowEvent::BattleResultObserved
            };
            assert!(runner.battle.transition(event).accepted);
        }
        assert_eq!(*run.state.lock_or_recover(), RunnerState::Running);
        assert_eq!(taps.load(Ordering::Relaxed), expected_taps);
        let elapsed = runner.clock.elapsed(start);
        assert!(elapsed < Duration::from_secs(5));
        if expected_taps >= 2 {
            assert!(elapsed >= Duration::from_millis(1200));
        }
        if succeeds_on.is_some() {
            assert!(elapsed < Duration::from_millis(2400));
        }
    }
}

#[test]
fn speed_budget_survives_unknown_and_late_double_arrow_vetoes_the_retry() {
    for late_two in [false, true] {
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(AtomicUsize::new(0));
        let visible = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut runner = Runner::offline(
            serde_json::from_value(minimal_run_config_json()).unwrap(),
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(DialogFrame::Speed {
                taps: taps.clone(),
                after_tap: Screen::Unknown,
                succeeds_on: None,
                icon_visible: true,
                visible_screen: Some(visible.clone()),
                late_two,
                ocr_calls: 0,
            }),
            Box::new(Counter(taps.clone())),
        );
        runner.touch.observe(Screen::Attack);
        runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        let start = runner.clock.now();
        assert!(!runner.ensure_battle_speed_level_two().unwrap());
        assert_eq!(taps.load(Ordering::Relaxed), 1);
        assert!(runner.clock.elapsed(start) < Duration::from_millis(1200));
        visible.store(true, Ordering::Relaxed);
        runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        assert!(runner.ensure_battle_speed_level_two().unwrap());
        assert_eq!(taps.load(Ordering::Relaxed), if late_two { 1 } else { 3 });
        assert!(runner.clock.elapsed(start) >= Duration::from_millis(1200));
        assert!(
            runner.clock.elapsed(start) < Duration::from_millis(if late_two { 1500 } else { 4000 })
        );
        if !late_two {
            for _ in 0..4 {
                visible.store(false, Ordering::Relaxed);
                assert!(!runner.ensure_battle_speed_level_two().unwrap());
                visible.store(true, Ordering::Relaxed);
                runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
                assert!(runner.ensure_battle_speed_level_two().unwrap());
            }
            assert_eq!(taps.load(Ordering::Relaxed), 3);
            runner.transition_battle_flow(BattleFlowEvent::BattleActionable);
            runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
            assert!(runner.ensure_battle_speed_level_two().unwrap());
            assert_eq!(taps.load(Ordering::Relaxed), 3);
            runner.battle.current_turn_index += 1;
            assert!(runner.ensure_battle_speed_level_two().unwrap());
            assert_eq!(taps.load(Ordering::Relaxed), 6);
        }
        runner.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted {
            at: runner.clock.now(),
        });
        assert!(runner.battle.speed_check.is_none());
    }
}

#[test]
fn only_ordinary_dispatch_uses_compact_ocr_and_every_input_changes_the_epoch() {
    let (mut firewall, calls) = guard(false);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    let mut cv = crate::screen::SidecarClient::scripted(move |req| {
        assert_eq!(req["cmd"], "ocr_region");
        assert_eq!(
            req["region"],
            serde_json::json!(click_firewall::DIALOG_AREA)
        );
        let epoch = req.get("inputEpoch").and_then(|v| v.as_u64());
        assert_eq!(req["compactDialog"] == true, epoch.is_some());
        log.lock().unwrap().push(epoch);
        Ok(serde_json::json!({"fragments": []}))
    });
    firewall.observe(Screen::Battle);
    for intent in [
        Intent::Ordinary,
        Intent::Ordinary,
        Intent::Spell,
        Intent::Ordinary,
    ] {
        firewall
            .dispatch(
                &mut cv,
                &AtomicBool::new(false),
                Gesture::Tap(Point::new(0.5, 0.5)),
                intent,
            )
            .unwrap();
    }
    assert_eq!(*seen.lock().unwrap(), [Some(0), Some(1), None, Some(3)]);
    assert_eq!(calls.load(Ordering::Relaxed), 4);
}

/// The card page of CN: what each tap has to look at before it goes out.
struct CardPage {
    screen: Screen,
    luma: f64,
    text: &'static str,
    readings: u32,
}

impl io::ObservationPort for CardPage {
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        self.readings += 1;
        Words(self.text).ocr(area)
    }
    fn screen(&mut self) -> Reading<Screen> {
        Ok(self.screen)
    }
    fn slot_luma(&mut self, point: Point) -> Reading<f64> {
        assert_eq!(point, ATTACK_SCREEN_RETURN);
        Ok(self.luma)
    }
    fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
        unreachable!()
    }
    fn label(&mut self) -> Reading<(String, f64)> {
        unreachable!()
    }
    fn element(&mut self, _: &str, _: &str) -> Reading<ElementMatch> {
        unreachable!()
    }
    fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
        unreachable!()
    }
    fn skill_sample(
        &mut self,
        _: Option<Point>,
        _: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillSample> {
        unreachable!()
    }
    fn skill_dialog(&mut self, _: Option<&Path>) -> Reading<SkillUseDialogProbe> {
        unreachable!()
    }
    fn cards(
        &mut self,
        _: &[u32],
        _: Option<&Path>,
        _: bool,
        _: bool,
    ) -> Reading<Vec<CommandCardMatch>> {
        unreachable!()
    }
}

fn open_card_page() -> (ClickFirewall, CardPage) {
    let (mut firewall, _) = guard(false);
    firewall.observe(Screen::Attack);
    let page = CardPage { screen: Screen::Attack, luma: 120., text: "技击", readings: 0 };
    (firewall, page)
}

fn tap_card(firewall: &mut ClickFirewall, page: &mut CardPage) -> Result<(), String> {
    let card = Gesture::Tap(Point::new(0.5, 0.7));
    firewall
        .dispatch(page, &AtomicBool::new(false), card, Intent::Ordinary)
        .map(|_| ())
}

#[test]
fn one_full_reading_of_the_card_page_covers_the_three_cards_of_a_turn() {
    let (mut firewall, mut page) = open_card_page();
    for card in 0..3 {
        tap_card(&mut firewall, &mut page).unwrap();
        assert_eq!(page.readings, 1, "card {card}");
    }
    // The next turn, or a fourth tap, is read again.
    tap_card(&mut firewall, &mut page).unwrap();
    assert_eq!(page.readings, 2);
    firewall.observe(Screen::Attack);
    tap_card(&mut firewall, &mut page).unwrap();
    assert_eq!(page.readings, 3);
}

#[test]
fn a_dialog_over_the_card_page_is_read_before_the_next_card() {
    type Change = fn(&mut CardPage);
    let changes: [Change; 3] = [
        |page| page.luma = 60.,
        |page| page.luma = 139.,
        |page| page.screen = Screen::Unknown,
    ];
    for change in changes {
        let (mut firewall, mut page) = open_card_page();
        tap_card(&mut firewall, &mut page).unwrap();
        change(&mut page);
        page.text = "行动力回复|黄金果实";
        assert_eq!(tap_card(&mut firewall, &mut page).unwrap_err(), crate::runner::click_firewall::AP_VETO);
        assert_eq!(page.readings, 2);
        // A refused tap leaves nothing behind for the next one.
        assert!(tap_card(&mut firewall, &mut page).is_err());
        assert_eq!(page.readings, 3);
    }
}

#[test]
fn spending_and_other_pages_never_reuse_the_card_reading() {
    let (mut firewall, mut page) = open_card_page();
    tap_card(&mut firewall, &mut page).unwrap();
    let spell = firewall.dispatch(
        &mut page,
        &AtomicBool::new(false),
        Gesture::Tap(Point::new(0.5, 0.7)),
        Intent::Spell,
    );
    assert!(spell.is_err());
    for screen in [Screen::Battle, Screen::Unknown, Screen::SupportSelect] {
        firewall.observe(screen);
        page.screen = screen;
        page.readings = 0;
        for _ in 0..3 {
            tap_card(&mut firewall, &mut page).unwrap();
        }
        assert_eq!(page.readings, 3, "{screen}");
    }
}
