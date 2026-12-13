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
        assert!(!rig.runner.advance_story_clear_dialogue().unwrap());
        assert!(rig.taps().is_empty());
        assert!(!rig.paused());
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
        for _ in 0..4 {
            assert!(!blocked_rig.runner.handle_story_clear_in_run_story().unwrap());
        }
        let blocked_taps = blocked_rig.taps();
        assert_eq!(blocked_taps.len(), 3, "must not tap yes on {dangerous_body}");
        assert!(blocked_taps.iter().all(|&tap| near(tap, Point::new(0.93, 0.05))));
    }

    // 2) Zero-cost support/buff confirmation (`是否发动援护效果？`) taps `yes`.
    let mut ok_rig = story_clear_runner(Frame {
        skip: true,
        skip_yes_only: true,
        body: "是否发动援护效果？",
        ..Frame::default()
    });
    for _ in 0..4 {
        assert!(!ok_rig.runner.handle_story_clear_in_run_story().unwrap());
    }
    let ok_taps = ok_rig.taps();
    assert_eq!(ok_taps.len(), 4);
    assert!(near(ok_taps[3], Point::new(0.655, 0.785)));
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
