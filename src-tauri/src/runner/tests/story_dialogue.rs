//! Guards the story-clear runner against two stalls reported on CN:
//! a dialogue box without the top-right `跳过` (大奥 maze monologues) left the
//! battle-load wait sitting until it timed out, and a pre-battle branch choice
//! (虚数大海战 buff pick) paused the run because skip stopped responding.
use super::*;
use crate::runner::clock::Clock;
use crate::runner::io::{ObservationPort, Reading, SkillSample};
use crate::screen::{ElementMatch, OcrFragment, OcrRegionResult};
use crate::sync_util::MutexExt;
use std::sync::Mutex;

#[derive(Clone, Copy, Default)]
struct Frame {
    screen: Option<Screen>,
    dialogue: bool,
    skip: bool,
    confirm: bool,
    skip_yes_only: bool,
    terminal_menu: bool,
    controls: &'static str,
    body: &'static str,
}

struct Port(Arc<Mutex<Frame>>);

fn element(found: bool, x: f64, y: f64) -> ElementMatch {
    ElementMatch {
        found,
        x,
        y,
        score: if found { 0.95 } else { 0.2 },
        region: None,
    }
}

impl ObservationPort for Port {
    fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
        let frame = *self.0.lock().unwrap();
        Ok(match (screen, name) {
            ("InterludeStory", "dialogue") => element(frame.dialogue, 0.957, 0.821),
            ("InterludeStory", "skip") => element(frame.skip, 0.93, 0.05),
            ("InterludeStory", "skip_confirm") => element(frame.confirm, 0.5, 0.44),
            ("InterludeStory", "skip_yes") => {
                element(frame.confirm || frame.skip_yes_only, 0.655, 0.785)
            }
            ("Enhancement", "terminalMenu") => element(frame.terminal_menu, 0.9, 0.95),
            other => panic!("unexpected probe {other:?}"),
        })
    }
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        let frame = *self.0.lock().unwrap();
        let text = if area.x >= 0.90 {
            frame.controls
        } else {
            frame.body
        };
        Ok(OcrRegionResult {
            fragments: text
                .split('|')
                .filter(|s| !s.is_empty())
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
        Ok(self.0.lock().unwrap().screen.unwrap_or(Screen::Unknown))
    }
    fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
        unreachable!()
    }
    fn label(&mut self) -> Reading<(String, f64)> {
        unreachable!()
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

struct Taps(Arc<Mutex<Vec<(u32, u32)>>>);
impl TouchBackend for Taps {
    fn name(&self) -> &'static str {
        "record-only"
    }
    fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
        self.0.lock().unwrap().push((x, y));
        Ok(())
    }
    fn swipe(&mut self, _: (u32, u32), _: (u32, u32), _: u32) -> Result<(), String> {
        panic!("story handling must not swipe")
    }
    fn swipe_with_settle(
        &mut self,
        _: (u32, u32),
        _: (u32, u32),
        _: u32,
        _: u32,
    ) -> Result<(), String> {
        panic!("story handling must not swipe")
    }
}

struct Rig {
    runner: Runner,
    frame: Arc<Mutex<Frame>>,
    taps: Arc<Mutex<Vec<(u32, u32)>>>,
    run: BattleRunHandle,
}

fn story_clear_runner(frame: Frame) -> Rig {
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.chapter_clear = true;
    config.story_clear = true;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let frame = Arc::new(Mutex::new(frame));
    let taps = Arc::new(Mutex::new(Vec::new()));
    let runner = Runner::offline(
        config,
        vec![],
        &run,
        Arc::new(clock::VirtualClock::default()),
        Box::new(Port(frame.clone())),
        Box::new(Taps(taps.clone())),
    );
    Rig {
        runner,
        frame,
        taps,
        run,
    }
}

impl Rig {
    fn taps(&self) -> Vec<(u32, u32)> {
        self.taps.lock().unwrap().clone()
    }
    fn paused(&self) -> bool {
        matches!(*self.run.state.lock_or_recover(), RunnerState::Error { .. })
    }
}

fn near(tap: (u32, u32), point: Point) -> bool {
    let (x, y) = point.to_physical(1920, 1080);
    tap.0.abs_diff(x) <= 12 && tap.1.abs_diff(y) <= 12
}

const OOKU_MONOLOGUE: Frame = Frame {
    screen: Some(Screen::Unknown),
    dialogue: true,
    skip: false,
    confirm: false,
    skip_yes_only: false,
    terminal_menu: false,
    controls: "",
    body: "下一个|地板热乎乎的非常舒服。",
};

#[test]
fn no_skip_dialogue_is_advanced_inside_the_text_box() {
    let mut rig = story_clear_runner(OOKU_MONOLOGUE);
    assert!(rig.runner.advance_story_clear_dialogue().unwrap());
    assert!(rig.runner.advance_story_clear_dialogue().unwrap());
    let taps = rig.taps();
    assert_eq!(taps.len(), 2);
    assert!(taps.iter().all(|&tap| near(tap, STORY_DIALOGUE_ADVANCE)));
    assert!(!rig.paused());
}

#[test]
fn dialogue_controls_behind_a_prompt_are_never_tapped() {
    for frame in [
        Frame {
            body: "是否放弃本次任务|取消|决定",
            ..OOKU_MONOLOGUE
        },
        Frame {
            body: "AP不足|行动力回复",
            ..OOKU_MONOLOGUE
        },
        Frame {
            terminal_menu: true,
            ..OOKU_MONOLOGUE
        },
        Frame {
            dialogue: false,
            ..OOKU_MONOLOGUE
        },
    ] {
        let mut rig = story_clear_runner(frame);
        let ap = frame.body.contains("行动力回复");
        assert_eq!(rig.runner.advance_story_clear_dialogue().unwrap(), ap);
        assert!(rig.taps().is_empty());
        assert_eq!(rig.paused(), ap);
    }
}

#[test]
fn endless_no_skip_dialogue_pauses_after_a_bounded_number_of_taps() {
    let mut rig = story_clear_runner(OOKU_MONOLOGUE);
    for _ in 0..40 {
        assert!(rig.runner.advance_story_clear_dialogue().unwrap());
    }
    assert_eq!(rig.taps().len(), 40);
    assert!(!rig.paused());
    assert!(rig.runner.advance_story_clear_dialogue().unwrap());
    assert_eq!(rig.taps().len(), 40, "the bounded pause must not tap again");
    assert!(rig.paused());
}

#[test]
fn unresponsive_skip_picks_a_branch_option_then_resumes_skipping() {
    let mut rig = story_clear_runner(Frame {
        skip: true,
        ..Frame::default()
    });
    for _ in 0..4 {
        assert!(!rig.runner.handle_story_clear_in_run_story().unwrap());
    }
    let taps = rig.taps();
    assert_eq!(taps.len(), 4);
    let skip = Point::new(0.93, 0.05);
    assert!(taps[..3].iter().all(|&tap| near(tap, skip)));
    assert!(near(taps[3], STORY_CHOICE_POINTS[0]));

    // The choice answered the prompt, so skip now opens its confirmation.
    *rig.frame.lock().unwrap() = Frame {
        confirm: true,
        ..Frame::default()
    };
    assert!(!rig.runner.handle_story_clear_in_run_story().unwrap());
    assert!(near(rig.taps()[4], Point::new(0.655, 0.785)));
    assert!(!rig.paused());
}

#[test]
fn branch_options_are_tried_in_turn_before_a_bounded_pause() {
    let mut rig = story_clear_runner(Frame {
        skip: true,
        ..Frame::default()
    });
    let mut paused_at = None;
    for call in 1..=32 {
        if rig.runner.handle_story_clear_in_run_story().unwrap() {
            paused_at = Some(call);
            break;
        }
    }
    assert_eq!(paused_at, Some(28));
    assert!(rig.paused());
    let choices: Vec<_> = rig
        .taps()
        .into_iter()
        .filter(|&tap| !near(tap, Point::new(0.93, 0.05)))
        .collect();
    assert_eq!(choices.len(), 6);
    for (tap, expected) in choices.iter().zip(STORY_CHOICE_POINTS.iter().cycle()) {
        assert!(near(*tap, *expected));
    }
}

#[test]
fn spoken_dialogue_sentence_containing_jueding_is_not_mistaken_for_a_modal() {
    let bottom_sentence = OcrFragment {
        text: "我已经决定前往深处看看了。".into(),
        region: NormRect {
            x: 0.18,
            y: 0.79,
            w: 0.36,
            h: 0.04,
        },
        ocr_confidence: 0.98,
    };
    assert!(is_cn_dialogue_body_clear_to_advance(&[bottom_sentence], false));

    let modal_button = OcrFragment {
        text: "决定".into(),
        region: NormRect {
            x: 0.56,
            y: 0.78,
            w: 0.10,
            h: 0.05,
        },
        ocr_confidence: 0.98,
    };
    assert!(!is_cn_dialogue_body_clear_to_advance(&[modal_button], false));
}

#[test]
fn zero_cost_support_confirm_answers_while_cost_confirm_stays_blocked() {
    // 1) Cost-bearing prompt (`消耗圣晶石`) must NOT tap `yes`, even if `跳过` also appears.
    for dangerous_body in ["是否消耗圣晶石发动援护？", "是否消耗圣晶石跳过？"] {
        let mut blocked_rig = story_clear_runner(Frame {
            skip: true,
            skip_yes_only: true,
            body: dangerous_body,
            ..Frame::default()
        });
        assert!(!blocked_rig
            .runner
            .handle_story_clear_in_run_story()
            .unwrap());
        assert!(
            blocked_rig.taps().is_empty(),
            "must not tap skip or yes on {dangerous_body}"
        );
        assert!(blocked_rig.paused());

        // The same prompt may first appear after three clean skips, when
        // the branch-choice fallback is about to check the Yes button.
        let mut late = story_clear_runner(Frame {
            skip: true,
            skip_yes_only: true,
            ..Frame::default()
        });
        for _ in 0..3 {
            assert!(!late.runner.handle_story_clear_in_run_story().unwrap());
        }
        late.frame.lock_or_recover().body = dangerous_body;
        assert!(!late.runner.handle_story_clear_in_run_story().unwrap());
        assert_eq!(late.taps().len(), 3);
        assert!(late
            .taps()
            .iter()
            .all(|&tap| near(tap, Point::new(0.93, 0.05))));
    }

    // 2) Unproven support/buff confirmation (`是否发动援护效果？` without zero-cost proof or verified
    //    free-support chapter) MUST NOT tap `yes` (B1-3).
    {
        let mut unproven_rig = story_clear_runner(Frame {
            skip: true,
            skip_yes_only: true,
            body: "是否发动援护效果？",
            ..Frame::default()
        });
        for _ in 0..4 {
            assert!(!unproven_rig.runner.handle_story_clear_in_run_story().unwrap());
        }
        let unproven_taps = unproven_rig.taps();
        assert_eq!(
            unproven_taps.len(),
            3,
            "unproven support confirmation must not tap yes"
        );
        assert!(unproven_taps
            .iter()
            .all(|&tap| near(tap, Point::new(0.93, 0.05))));
    }

    // 3) Explicitly zero-cost support/buff confirmation (`是否发动援护效果？|无消耗`) taps `yes`.
    {
        let mut ok_rig = story_clear_runner(Frame {
            skip: true,
            skip_yes_only: true,
            body: "是否发动援护效果？|无消耗",
            ..Frame::default()
        });
        for _ in 0..4 {
            assert!(!ok_rig.runner.handle_story_clear_in_run_story().unwrap());
        }
        let ok_taps = ok_rig.taps();
        assert_eq!(ok_taps.len(), 4);
        assert!(near(ok_taps[3], Point::new(0.655, 0.785)));
    }

    // 4) Verified free-support chapter (9145) taps `yes` when clean, but STILL blocks item cost (`×10`).
    {
        let mut verified_rig = story_clear_runner(Frame {
            skip: true,
            skip_yes_only: true,
            body: "是否发动援护效果？",
            ..Frame::default()
        });
        verified_rig.runner.config.story_free_prebattle_support = true;
        for _ in 0..4 {
            assert!(!verified_rig.runner.handle_story_clear_in_run_story().unwrap());
        }
        let taps = verified_rig.taps();
        assert_eq!(taps.len(), 4);
        assert!(near(taps[3], Point::new(0.655, 0.785)));
    }
    {
        let mut paid_verified_rig = story_clear_runner(Frame {
            skip: true,
            skip_yes_only: true,
            body: "是否发动援护效果？|炫彩鱼鳞×10",
            ..Frame::default()
        });
        paid_verified_rig.runner.config.story_free_prebattle_support = true;
        for _ in 0..4 {
            assert!(!paid_verified_rig
                .runner
                .handle_story_clear_in_run_story()
                .unwrap());
        }
        let taps = paid_verified_rig.taps();
        assert_eq!(
            taps.len(),
            3,
            "item-cost confirmation must be blocked even in verified 9145 context"
        );
    }
}

#[test]
fn dialogue_ocr_fallback_advances_when_template_misses_on_scaled_emulators() {
    let mut rig = story_clear_runner(Frame {
        dialogue: false,
        controls: "记录|自动",
        body: "地板热乎乎的非常舒服。",
        ..Frame::default()
    });
    assert!(rig.runner.advance_story_clear_dialogue().unwrap());
    assert_eq!(rig.taps().len(), 1);
    assert!(near(rig.taps()[0], STORY_DIALOGUE_ADVANCE));
}

#[test]
fn battle_load_wait_triggers_ocr_dialogue_fallback_through_runner_loop() {
    struct ScriptedPort {
        polls: usize,
        taps: Arc<Mutex<Vec<(u32, u32)>>>,
        cancel: Arc<std::sync::atomic::AtomicBool>,
    }
    impl ObservationPort for ScriptedPort {
        fn screen(&mut self) -> Reading<Screen> {
            self.polls += 1;
            if !self.taps.lock().unwrap().is_empty() {
                self.cancel
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Ok(Screen::Unknown)
        }
        fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
            match (screen, name) {
                ("InterludeStory", "dialogue") => Ok(element(false, 0.0, 0.0)),
                ("Enhancement", "terminalMenu") => Ok(element(false, 0.0, 0.0)),
                ("InterludeCompletion", "reward_continue") => Ok(element(false, 0.0, 0.0)),
                ("InterludeCompletion", "tutorial_close") => Ok(element(false, 0.0, 0.0)),
                other => panic!("unexpected probe {other:?}"),
            }
        }
        fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
            let text = if area.x >= 0.90 {
                "记录|自动"
            } else {
                "地板热乎乎的非常舒服。"
            };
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
        fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
            unreachable!()
        }
        fn label(&mut self) -> Reading<(String, f64)> {
            unreachable!()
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

    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.chapter_clear = true;
    config.story_clear = true;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let taps = Arc::new(Mutex::new(Vec::new()));
    let clock = Arc::new(clock::VirtualClock::default());
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        clock.clone(),
        Box::new(ScriptedPort {
            polls: 0,
            taps: taps.clone(),
            cancel: run.cancel.clone(),
        }),
        Box::new(Taps(taps.clone())),
    );
    // Enter AwaitingBattleLoad exactly as TeamConfirm Start Quest tap does.
    runner.transition_battle_flow(BattleFlowEvent::QuestStartTapped {
        source: BattleLoadSource::TeamConfirm,
        at: clock.now(),
    });
    runner.run();
    let recorded = taps.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1, "OCR fallback must fire during AwaitingBattleLoad");
    assert!(near(recorded[0], STORY_DIALOGUE_ADVANCE));
    assert!(
        !matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }),
        "must advance dialogue instead of timing out battle load"
    );
}

#[test]
fn prebattle_support_modal_selects_recommended_confirms_and_caps_retries() {
    struct SupportModalPort {
        fragments: Arc<Mutex<Vec<OcrFragment>>>,
    }
    impl ObservationPort for SupportModalPort {
        fn element(&mut self, _: &str, _: &str) -> Reading<ElementMatch> {
            Ok(element(false, 0.0, 0.0))
        }
        fn ocr(&mut self, _: NormRect) -> Reading<OcrRegionResult> {
            let frags = self.fragments.lock().unwrap().clone();
            Ok(OcrRegionResult {
                full_text: frags.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join(" "),
                fragments: frags,
            })
        }
        fn screen(&mut self) -> Reading<Screen> {
            Ok(Screen::Unknown)
        }
        fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
            unreachable!()
        }
        fn label(&mut self) -> Reading<(String, f64)> {
            unreachable!()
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

    let mk = |text: &str, x: f64, y: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.98,
        region: NormRect {
            x,
            y,
            w: 0.10,
            h: 0.05,
        },
    };
    let list_screen = vec![
        mk("支援请求", 0.44, 0.12),
        mk("推荐", 0.28, 0.42),
        mk("决定", 0.64, 0.80),
    ];
    let confirm_screen = vec![
        mk("是否发动支援请求？", 0.35, 0.40),
        mk("取消", 0.30, 0.78),
        mk("是", 0.65, 0.78),
    ];

    // 1) Unverified chapter without explicit zero-cost text MUST NOT tap anything.
    {
        let frags = Arc::new(Mutex::new(list_screen.clone()));
        let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
        config.chapter_clear = true;
        config.story_clear = true;
        config.story_free_prebattle_support = false;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(SupportModalPort { fragments: frags }),
            Box::new(Taps(taps.clone())),
        );
        assert!(!runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(taps.lock().unwrap().is_empty());
    }

    // A confirmed request with no safe option must not idle or tap a start label.
    for detail in ["战斗开始", "消耗10个炫彩鱼鳞"] {
        let fragments = Arc::new(Mutex::new(vec![
            mk("援护请求", 0.44, 0.12),
            mk(detail, 0.65, 0.78),
        ]));
        let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
        config.chapter_clear = true;
        config.story_clear = true;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(SupportModalPort { fragments }),
            Box::new(Taps(taps.clone())),
        );
        for poll in 1..=3 {
            assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
            assert_eq!(
                matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }),
                poll == 3
            );
        }
        assert!(taps.lock().unwrap().is_empty());
    }

    // 2) Dropped selection tap (screen stays identical): retries selection once, NEVER taps
    // `决定`, and safely pauses on the third poll.
    {
        let frags = Arc::new(Mutex::new(list_screen.clone()));
        let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
        config.chapter_clear = true;
        config.story_clear = true;
        config.story_free_prebattle_support = true;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(SupportModalPort { fragments: frags }),
            Box::new(Taps(taps.clone())),
        );
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(matches!(
            runner.battle.story_in_run_support_modal_state,
            PrebattleSupportSelectionState::SelectionSent {
                select_attempts: 1,
                ..
            }
        ));
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(matches!(
            runner.battle.story_in_run_support_modal_state,
            PrebattleSupportSelectionState::SelectionSent {
                select_attempts: 2,
                ..
            }
        ));
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }));
        let recorded = taps.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert!(
            recorded.iter().all(|p| p.0 < 864),
            "identical list screen must never tap the right-side Confirm button: {recorded:?}"
        );
    }

    // 3) Verified chapter: select `推荐` -> confirm popup appears -> taps `是`, then caps at 4
    // total taps if the confirm popup remains stuck.
    {
        let frags = Arc::new(Mutex::new(list_screen));
        let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
        config.chapter_clear = true;
        config.story_clear = true;
        config.story_free_prebattle_support = true;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(SupportModalPort {
                fragments: frags.clone(),
            }),
            Box::new(Taps(taps.clone())),
        );
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        *frags.lock().unwrap() = confirm_screen;
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert_eq!(
            runner.battle.story_in_run_support_modal_state,
            PrebattleSupportSelectionState::SelectionVerified
        );
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }));
        assert_eq!(taps.lock().unwrap().len(), 4);
    }

    // 4) Safe `攻略提示` mentioning `"视为败北"` must NOT false-pause inside support modal probe.
    {
        let gimmick_tip = vec![
            mk("攻略提示", 0.44, 0.14),
            mk("如果不在8回合内击败所有敌人就视为败北", 0.32, 0.45),
            mk("关闭", 0.46, 0.78),
        ];
        let frags = Arc::new(Mutex::new(gimmick_tip));
        let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
        config.chapter_clear = true;
        config.story_clear = true;
        config.story_free_prebattle_support = true;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(SupportModalPort { fragments: frags }),
            Box::new(Taps(taps.clone())),
        );
        assert!(!runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(matches!(*run.state.lock_or_recover(), RunnerState::Running));
        assert!(taps.lock().unwrap().is_empty());
    }

    // 5) B2-1 Runner path: confirm button confidence jitter (0.887 -> 0.929) on an unselected
    //    list MUST NOT forge a selection receipt; retries selection once then pauses cleanly.
    {
        let mk_conf = |text: &str, x: f64, y: f64, conf: f64| OcrFragment {
            text: text.into(),
            ocr_confidence: conf,
            region: NormRect {
                x,
                y,
                w: 0.10,
                h: 0.05,
            },
        };
        let frags = Arc::new(Mutex::new(vec![
            mk_conf("支援请求", 0.44, 0.12, 0.98),
            mk_conf("推荐", 0.28, 0.42, 0.96),
            mk_conf("决定", 0.64, 0.80, 0.887),
        ]));
        let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
        config.chapter_clear = true;
        config.story_clear = true;
        config.story_free_prebattle_support = true;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(SupportModalPort {
                fragments: frags.clone(),
            }),
            Box::new(Taps(taps.clone())),
        );
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        *frags.lock().unwrap() = vec![
            mk_conf("支援请求", 0.44, 0.12, 0.98),
            mk_conf("推荐", 0.28, 0.42, 0.96),
            mk_conf("决定", 0.64, 0.80, 0.929),
        ];
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(runner.handle_story_clear_prebattle_support_modal().unwrap());
        assert!(matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }));
        let recorded = taps.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert!(
            recorded.iter().all(|p| p.0 < 864),
            "confidence jitter 0.887 -> 0.929 must never tap right-side Confirm button: {recorded:?}"
        );
    }
}
