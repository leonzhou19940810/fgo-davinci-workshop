//! Terminal status when cancellation or post-battle routing ends the main loop.
use super::*;
use crate::runner::io::{ObservationPort, Reading, SkillSample};
use crate::screen::{ElementMatch, OcrRegionResult};

enum TestDevice {
    CancelOnRead(Arc<AtomicBool>),
    Settlement(std::array::IntoIter<Screen, 3>),
    SettlementTap,
}

impl ObservationPort for TestDevice {
    fn screen(&mut self) -> Reading<Screen> {
        match self {
            Self::CancelOnRead(cancel) => {
                cancel.store(true, Ordering::Relaxed);
                Ok(Screen::Battle)
            }
            Self::Settlement(screens) => Ok(screens.next().expect("expected list handoff")),
            Self::SettlementTap => unreachable!(),
        }
    }
    fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
        unreachable!()
    }
    fn label(&mut self) -> Reading<(String, f64)> {
        unreachable!()
    }
    fn element(&mut self, screen: &str, element: &str) -> Reading<ElementMatch> {
        let found = match (screen, element) {
            ("Enhancement", "terminalMenu") => true,
            ("InterludeStory", "dialogue") | ("InterludeCompletion", "reward_continue") => false,
            _ => panic!("unexpected probe {screen}/{element}"),
        };
        Ok(ElementMatch {
            found,
            x: 0.5,
            y: 0.5,
            score: 1.,
            region: None,
        })
    }
    fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
        unreachable!()
    }
    fn ocr(&mut self, _: NormRect) -> Reading<OcrRegionResult> {
        assert!(matches!(self, Self::Settlement(_)));
        Ok(OcrRegionResult {
            fragments: Vec::new(),
            full_text: String::new(),
        })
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

impl TouchBackend for TestDevice {
    fn name(&self) -> &'static str {
        "test-device"
    }
    fn tap(&mut self, _: u32, _: u32) -> Result<(), String> {
        assert!(matches!(self, Self::SettlementTap));
        Ok(())
    }
    fn swipe(&mut self, _: (u32, u32), _: (u32, u32), _: u32) -> Result<(), String> {
        unreachable!()
    }
    fn swipe_with_settle(
        &mut self,
        _: (u32, u32),
        _: (u32, u32),
        _: u32,
        _: u32,
    ) -> Result<(), String> {
        unreachable!()
    }
}

impl Runner {
    pub(crate) fn cancel_on_detection(config: RunConfig, run: &BattleRunHandle) -> Self {
        Runner::offline(
            config,
            vec![],
            run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(TestDevice::CancelOnRead(run.cancel.clone())),
            Box::new(TestDevice::CancelOnRead(run.cancel.clone())),
        )
    }
}

#[test]
fn stop_during_detection_publishes_idle_state() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut events = Vec::new();
    Runner::cancel_on_detection(RunConfig::from_project(&project), &run).run_with_terminal_status(
        |runner, _, message| {
            events.push((runner.state.lock_or_recover().status(), message.to_owned()));
        },
    );
    assert!(run.cancel.load(Ordering::Relaxed));
    assert_eq!(*run.state.lock_or_recover(), RunnerState::Idle);
    assert_eq!(events, [("idle", "自动化已停止".to_owned())]);
}

#[test]
fn cancellation_racing_with_bond_stop_publishes_finished_once() {
    use crate::commands::automation::cn_battle_maintenance::BondHandling;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.stop_on_bond_level_up = true;
    let mut runner = Runner::cancel_on_detection(config, &run);
    assert!(runner.apply_bond_result(None, Ok(BondHandling::Ordinary)));
    run.cancel.store(true, Ordering::Relaxed);
    let mut events = Vec::new();
    runner.finish_run(
        Ok(None),
        &mut SupportSearchTrace::default(),
        |runner, _, message| {
            events.push((runner.state.lock_or_recover().status(), message.to_owned()));
        },
    );
    assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
    assert_eq!(events, [("finished", "自动化已完成".to_owned())]);
}

#[test]
fn run_loop_routes_story_and_free_quest_returns_to_their_own_finished_status() {
    for story in [true, false] {
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.chapter_clear = true;
        config.story_clear = story;
        config.max_mission_runs = Some(1);
        // The first Unknown ends the EXP tap loop. The second is the next main-loop frame.
        let screens = [Screen::BattleResultExp, Screen::Unknown, Screen::Unknown];
        config.stop_on_bond_level_up = true;
        config.stop_on_bond_max_level = true;
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(TestDevice::Settlement(screens.into_iter())),
            Box::new(TestDevice::SettlementTap),
        );
        let read = serde_json::from_value(serde_json::json!({
            "ok": true, "bondLevelAfter": 10, "servantNameMatched": "阿拉什"
        }))
        .unwrap();
        // Even an accidental maintenance decision cannot divert a first clear.
        for handling in [
            crate::commands::automation::cn_battle_maintenance::BondHandling::Ordinary,
            crate::commands::automation::cn_battle_maintenance::BondHandling::Dreamfire(16),
        ] {
            assert!(!runner.apply_bond_result(Some(&read), Ok(handling)));
        }
        assert_eq!(run.progress.lock_or_recover().bond_observations.len(), 1);
        let expected = if story {
            ("StoryClear", "本场剧情战斗已返回关卡列表，交回核对进度")
        } else {
            ("ChapterClear", "本场首通已返回关卡地图，交回核对进度")
        };
        let mut events = Vec::new();
        runner.run_with_terminal_status(|runner, screen, message| {
            events.push((
                runner.state.lock_or_recover().status(),
                screen.to_owned(),
                message.to_owned(),
            ));
        });
        assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
        assert_eq!(
            events,
            [("finished", expected.0.to_owned(), expected.1.to_owned())]
        );
        assert_eq!(run.progress.lock_or_recover().returned_to_map, !story);
        assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
    }
}

#[test]
fn failed_loop_publishes_its_error_without_an_idle_notification() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut runner = Runner::cancel_on_detection(RunConfig::from_project(&project), &run);
    let mut events = Vec::new();
    runner.finish_run(
        Err("识别失败".to_owned().into()),
        &mut SupportSearchTrace::default(),
        |runner, _, message| {
            events.push((runner.state.lock_or_recover().status(), message.to_owned()));
        },
    );
    assert_eq!(events, [("error", "识别失败".to_owned())]);
}
