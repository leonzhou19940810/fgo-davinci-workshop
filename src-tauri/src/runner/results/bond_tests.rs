use super::*;
use crate::commands::automation::cn_bond_workflow::BondRoute;
use crate::runner::io::{ObservationPort, Reading, SkillSample};
use crate::screen::{ElementMatch, OcrRegionResult};

// These tests start on the level-up overlay. No device input is allowed
// when a stop or an unbound return is the expected outcome.
struct NoDevice;
impl TouchBackend for NoDevice {
    fn name(&self) -> &'static str {
        "no-input"
    }
    fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
        panic!("unexpected result tap at {x},{y}")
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
impl ObservationPort for NoDevice {
    fn screen(&mut self) -> Reading<Screen> {
        unreachable!()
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
    fn ocr(&mut self, _: NormRect) -> Reading<OcrRegionResult> {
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

fn offline(config: RunConfig) -> Runner {
    let run = BattleRunHandle::new(
        uuid::Uuid::nil(),
        RunnerState::Running,
        config.max_mission_runs,
    );
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        Arc::new(clock::VirtualClock::default()),
        Box::new(NoDevice),
        Box::new(NoDevice),
    );
    runner.maintenance_team_checked = true;
    runner
}

impl Runner {
    /// Exercise the same count, stop and lifecycle decisions as the live overlay.
    pub(crate) fn test_bond_settlement(
        config: RunConfig,
        route: Option<BondRoute>,
        level: u32,
        observe: impl FnOnce(bool) -> Result<BondHandling, String>,
        restock: impl FnOnce(),
    ) -> (RunnerState, u32) {
        let mut runner = offline(config);
        runner.set_bond_route(route);
        let read = serde_json::from_value(serde_json::json!({
            "ok": true, "bondLevelAfter": level, "servantNameMatched": "阿拉什"
        }))
        .unwrap();
        let handling = observe(runner.may_repeat_after(1));
        let ended = runner.apply_bond_result(Some(&read), handling);
        if !ended && runner.may_repeat_after(1) {
            runner
                .finish_regular_result(
                    |_| {
                        restock();
                        Ok(true)
                    },
                    |_| panic!("zero stock should not reenter directly"),
                )
                .unwrap();
        }
        let state = runner.state.lock_or_recover().clone();
        assert_eq!(ended, !matches!(state, RunnerState::Running));
        let completed = runner.progress.lock_or_recover().completed_runs;
        (state, completed)
    }
}

fn rotation_runner(target: Option<u32>) -> Runner {
    let mut config: RunConfig = serde_json::from_value(serde_json::json!({
        "projectId":"p", "servantSelections":[], "maxSupportScrolls":3,
        "repeatMission":true, "maxMissionRuns":2,
    }))
    .unwrap();
    config.maintenance_id = Some("task".into());
    config.bond_rotation = Some(crate::models::BondRotationSettings {
        enabled: true,
        auto_fill: true,
        target_bond_level: target,
        ..Default::default()
    });
    offline(config)
}

fn bound_quest() -> crate::commands::automation::cn_bond_workflow::BondRoute {
    serde_json::from_value(serde_json::json!({
        "questId": 94150841, "ap": 40, "title": "原关", "ember": false,
        "serial": "sim", "enteredAt": 1, "token": "bound"
    }))
    .unwrap()
}

fn before_coins() -> BondLevelUpReadResult {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../sidecar/cv-code/tests/test_data/cn_bond_level_9_before_coins.json"
    )))
    .unwrap()
}

#[test]
fn nine_without_coins_retries_then_keeps_the_party_without_a_bound_quest() {
    let mut runner = rotation_runner(Some(9));
    let mut calls = 0;
    let read = runner
        .read_bond_reward(|_| {
            calls += 1;
            Ok(before_coins())
        })
        .unwrap()
        .unwrap();
    assert_eq!(calls, 3);
    let handling = runner.maintenance_bond_handling(&read);
    assert_eq!(handling, Ok(BondHandling::RecheckTeam));
    assert!(!runner.apply_bond_result(Some(&read), handling));
    // A manual start has no route back to the formation. Farm on as it is.
    assert!(!runner.maintenance_rotation_due);
    let mut next = 0;
    runner
        .finish_regular_result(
            |_| {
                next += 1;
                Ok(true)
            },
            |_| panic!("there is no quest to return to"),
        )
        .unwrap();
    assert_eq!((runner.completed_mission_runs, next), (1, 1));
    assert_eq!(*runner.state.lock_or_recover(), RunnerState::Running);
}

#[test]
fn a_recorded_successor_pauses_without_a_bound_quest() {
    let mut runner = rotation_runner(None);
    let read = BondLevelUpReadResult {
        bond_level_after: Some(15),
        servant_name_matched: Some("阿拉什".into()),
        ..before_coins()
    };
    assert!(!runner.apply_bond_result(Some(&read), Ok(BondHandling::Successor)));
    assert!(runner.maintenance_rotation_due);
    runner
        .finish_regular_result(
            |_| panic!("the seat has not been checked"),
            |_| panic!("there is no quest to return to"),
        )
        .unwrap();
    assert_eq!(runner.completed_mission_runs, 1);
    assert!(
        matches!(&*runner.state.lock_or_recover(), RunnerState::Error { message }
        if message.contains("没选关卡"))
    );
}

#[test]
fn a_full_bond_without_a_bound_quest_follows_the_stop_setting() {
    // The run of 2026-12-26: battle 18 ended in an error at bond 11.
    for (stop, bound) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut runner = rotation_runner(None);
        runner.config.stop_on_bond_max_level = stop;
        if bound {
            runner.set_bond_route(Some(bound_quest()));
        }
        let read = BondLevelUpReadResult {
            bond_level_after: Some(11),
            servant_name_matched: Some("阿拉什".into()),
            ..before_coins()
        };
        let ended = runner.apply_bond_result(Some(&read), Ok(BondHandling::Rotate));
        assert_eq!(ended, stop && !bound);
        assert_eq!(runner.maintenance_rotation_due, bound);
        let reason = runner.progress.lock_or_recover().stop_reason;
        assert_eq!(reason.is_some_and(|r| r.contains("没选关卡")), ended);
        let expected = if ended {
            RunnerState::Finished
        } else {
            RunnerState::Running
        };
        assert_eq!(*runner.state.lock_or_recover(), expected);
    }
}

#[test]
fn nine_without_coins_returns_to_bound_formation_without_repeating() {
    let mut runner = rotation_runner(Some(9));
    runner.set_bond_route(Some(bound_quest()));
    let read = runner
        .read_bond_reward(|_| Ok(before_coins()))
        .unwrap()
        .unwrap();
    let handling = runner.maintenance_bond_handling(&read);
    assert!(!runner.apply_bond_result(Some(&read), handling));
    let mut returns = 0;
    runner
        .finish_regular_result(
            |_| Ok(false),
            |r| {
                assert!(!r.maintenance_team_checked);
                assert_eq!(r.bond_route.as_ref().unwrap().quest_id, 94150841);
                returns += 1;
                Ok(())
            },
        )
        .unwrap();
    assert_eq!((runner.completed_mission_runs, returns), (1, 1));
}

#[test]
fn delayed_name_requires_the_same_level_and_retries_are_bounded() {
    let mut runner = rotation_runner(Some(9));
    let mut named = before_coins();
    named.servant_name_matched = Some("阿拉什".into());
    let mut other = named.clone();
    other.bond_level_after = Some(10);
    let mut frames = [before_coins(), other, named].into_iter();
    let read = runner
        .read_bond_reward(|_| Ok(frames.next().unwrap()))
        .unwrap()
        .unwrap();
    assert_eq!(read.servant_name_matched.as_deref(), Some("阿拉什"));
    assert_eq!(read.bond_level_after, Some(9));

    let mut reads = 0;
    let read = runner
        .read_bond_reward(|_| {
            reads += 1;
            if reads == 1 {
                Ok(before_coins())
            } else {
                Err(crate::screen::CvError::Other("transition".into()))
            }
        })
        .unwrap()
        .unwrap();
    assert_eq!(reads, 3);
    assert_eq!(
        runner.maintenance_bond_handling(&read),
        Ok(BondHandling::RecheckTeam)
    );
}

#[test]
fn missing_name_respects_custom_targets_caps_and_stop_settings() {
    for (target, level, due) in [
        (Some(7), 7, true),
        (Some(12), 9, false),
        (Some(12), 10, true),
        (Some(12), 12, true),
        (None, 9, false),
        (None, 10, true),
    ] {
        let mut runner = rotation_runner(target);
        runner.set_bond_route(Some(bound_quest()));
        runner.config.stop_on_bond_max_level = true;
        let mut calls = 0;
        let read = runner
            .read_bond_reward(|_| {
                calls += 1;
                Ok(BondLevelUpReadResult {
                    bond_level_after: Some(level),
                    ..before_coins()
                })
            })
            .unwrap()
            .unwrap();
        assert_eq!(calls, if due { 3 } else { 1 });
        let handling = runner.maintenance_bond_handling(&read);
        assert_eq!(runner.apply_bond_result(Some(&read), handling), level >= 10);
        assert_eq!(runner.maintenance_rotation_due, due && level < 10);
    }
}
