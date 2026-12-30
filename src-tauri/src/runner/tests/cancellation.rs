//! Terminal status when cancellation or post-battle routing ends the main loop.
use super::*;
use crate::runner::io::{ObservationPort, Reading, SkillSample};
use crate::screen::{ElementMatch, OcrRegionResult};

enum TestDevice {
    CancelOnRead(Arc<AtomicBool>),
    Settlement(std::array::IntoIter<Screen, 3>),
    SettlementTap,
    Raid {
        screens: std::collections::VecDeque<Screen>,
        rows: Vec<crate::screen::OcrFragment>,
        labels: std::collections::VecDeque<&'static str>,
        after_check: Option<Vec<crate::screen::OcrFragment>>,
        on_map_read: Option<Box<dyn FnMut() + Send>>,
        readiness: std::collections::VecDeque<(bool, bool)>,
        sample_id: u64,
        skill_cooldown: bool,
    },
    RaidTouches(Arc<Mutex<Vec<(u32, u32)>>>),
}

impl ObservationPort for TestDevice {
    fn screen(&mut self) -> Reading<Screen> {
        match self {
            Self::CancelOnRead(cancel) => {
                cancel.store(true, Ordering::Relaxed);
                Ok(Screen::Battle)
            }
            Self::Settlement(screens) => Ok(screens.next().expect("expected list handoff")),
            Self::Raid { screens, .. } => Ok(screens.pop_front().unwrap_or(Screen::Unknown)),
            Self::RaidTouches(_) | Self::SettlementTap => unreachable!(),
        }
    }
    fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
        unreachable!()
    }
    fn label(&mut self) -> Reading<(String, f64)> {
        let Self::Raid { labels, .. } = self else {
            unreachable!()
        };
        Ok((labels.pop_front().unwrap_or("Unknown").into(), 1.))
    }
    fn element(&mut self, screen: &str, element: &str) -> Reading<ElementMatch> {
        let found = match (screen, element) {
            // The page of a Craft Essence has a close button but no menu.
            ("Enhancement", "terminalMenu") if matches!(self, Self::Raid { rows, .. }
                if rows.iter().any(|r| r.text == "持有技能")) => false,
            ("Enhancement", "terminalMenu")
            | (BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT | BATTLE_ACTION_MENU_ELEMENT) => true,
            ("InterludeStory", "dialogue") | ("InterludeCompletion", _) => false,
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
        assert!(matches!(self, Self::Raid { .. }));
        Ok(Some((1, 1)))
    }
    fn battle_ready(&mut self) -> Reading<(bool, bool)> {
        let Self::Raid { readiness, .. } = self else {
            unreachable!()
        };
        Ok(readiness.pop_front().unwrap_or((true, true)))
    }
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        if let Self::Raid {
            rows,
            after_check,
            on_map_read,
            ..
        } = self
        {
            if area.w < 1. {
                if let Some(new_rows) = after_check.take() {
                    *rows = new_rows;
                }
            } else if let Some(probe) = on_map_read {
                probe();
            }
            return Ok(OcrRegionResult {
                fragments: if area.w == 1. {
                    rows.clone()
                } else if rows
                    .iter()
                    .any(|r| matches!(r.text.as_str(), "请点击游戏界面" | "关闭"))
                {
                    // The reward card needs its parts read separately.
                    rows.iter()
                        .filter(|r| {
                            let (x, y) = (r.region.x + r.region.w / 2., r.region.y + r.region.h / 2.);
                            (area.x..area.x + area.w).contains(&x)
                                && (area.y..area.y + area.h).contains(&y)
                        })
                        .cloned()
                        .collect()
                } else {
                    vec![]
                },
                full_text: String::new(),
            });
        }
        assert!(matches!(self, Self::Settlement(_)));
        Ok(OcrRegionResult {
            fragments: Vec::new(),
            full_text: String::new(),
        })
    }
    fn slot_luma(&mut self, _: Point) -> Reading<f64> {
        Ok(120.)
    }
    fn skill_frame(
        &mut self,
        slot: Option<Point>,
        _: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<io::SkillFrame> {
        assert_eq!(slot, Some(SERVANT_SKILLS[0][0]));
        let Self::Raid {
            sample_id,
            skill_cooldown,
            ..
        } = self
        else {
            unreachable!()
        };
        *sample_id += 1;
        Ok(io::SkillFrame {
            sample: SkillSample {
                frame_id: Some(*sample_id),
                core: Some(80.),
                menu: Some(true),
                slot: Some(if *skill_cooldown { 42. } else { 120. }),
                ..Default::default()
            },
            dialog_probe: Some(SkillUseDialogProbe {
                found: false,
                score: 0.,
                mean_luma: 0.,
                region: None,
                error: None,
            }),
        })
    }
    fn skill_sample(
        &mut self,
        slot: Option<Point>,
        scratch: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillSample> {
        Ok(self.skill_frame(slot, scratch)?.sample)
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
    fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
        if let Self::RaidTouches(taps) = self {
            taps.lock_or_recover().push((x, y));
            return Ok(());
        }
        assert!(matches!(self, Self::SettlementTap));
        Ok(())
    }
    fn swipe(&mut self, _: (u32, u32), _: (u32, u32), _: u32) -> Result<(), String> {
        unreachable!()
    }
    fn swipe_with_settle(
        &mut self,
        from: (u32, u32),
        _: (u32, u32),
        _: u32,
        _: u32,
    ) -> Result<(), String> {
        let Self::RaidTouches(inputs) = self else {
            unreachable!()
        };
        // Count every map input, including the start of each list swipe.
        inputs.lock_or_recover().push(from);
        Ok(())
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
    use crate::runner::maintenance::BondHandling;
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
    assert_eq!(
        events,
        [(
            "finished",
            "自动化已停止：从者羁绊等级提升，本次完成 1 场".to_owned()
        )]
    );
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
            crate::runner::maintenance::BondHandling::Ordinary,
            crate::runner::maintenance::BondHandling::Dreamfire(16),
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

use crate::commands::automation::cn_activity::{tests::raid_rows, RAID_DEPLETED};

fn raid_runner(
    screens: Vec<Screen>,
    rows: Vec<crate::screen::OcrFragment>,
    cap: u32,
) -> (Runner, BattleRunHandle, Arc<Mutex<Vec<(u32, u32)>>>) {
    let labels = screens
        .iter()
        .filter(|&&s| s == Screen::BattleResultLoot)
        .flat_map(|_| ["BattleResultLoot", "BattleResultLoot", "Unknown"])
        .collect();
    raid_runner_with_labels(screens, rows, cap, labels)
}

fn raid_runner_with_labels(
    screens: Vec<Screen>,
    rows: Vec<crate::screen::OcrFragment>,
    cap: u32,
    labels: std::collections::VecDeque<&'static str>,
) -> (Runner, BattleRunHandle, Arc<Mutex<Vec<(u32, u32)>>>) {
    let project = crate::commands::projects::new_project("raid".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.auto_capture_battle_result_loot = false;
    config.stop_on_five_star_ce_drop = false;
    config.max_mission_runs = Some(cap);
    // Counted projects reach the runner with repeatMission=false even for N > 1.
    config.repeat_mission = false;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(cap));
    let taps = Arc::new(Mutex::new(Vec::new()));
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        Arc::new(clock::VirtualClock::default()),
        Box::new(TestDevice::Raid {
            screens: screens.into(),
            rows,
            labels,
            after_check: None,
            on_map_read: None,
            readiness: Default::default(),
            sample_id: 0,
            skill_cooldown: true,
        }),
        Box::new(TestDevice::RaidTouches(taps.clone())),
    );
    runner.set_bond_route(Some(serde_json::from_value(serde_json::json!({
        "questId": 4000848, "ap": 40, "title": "Ｍ·光谱 追忆战α", "ember": false,
        "serial":"test", "enteredAt":1, "token":"bound", "activity":{"kind":"raid","stormPods":0}
    })).unwrap()));
    (runner, run, taps)
}

fn prepare_first_turn(runner: &mut Runner) {
    runner.config.noble_phantasm_detection_mode =
        crate::commands::settings::NoblePhantasmDetectionMode::Card;
    runner.config.servant_selections = vec![ServantSlotConfig {
        member_id: None,
        slot_index: 0,
        servant_id: 123,
    }];
    runner.scenes = serde_json::from_value(serde_json::json!([{
        "id":"wave1", "turns":[{
            "id":"first",
            "preparationActions":[{"id":"skill", "type":"servant", "servant":"servant_1", "skill":"skill_1"}],
            "attackPriority":[{"id":"np", "card":"servant_1_np"}]
        }]
    }])).unwrap();
}

fn seed_completed_battle(runner: &mut Runner) {
    prepare_first_turn(runner);
    runner.battle.current_scene_index = 2;
    runner.battle.last_screen_scene = Some(3);
    runner.battle.current_turn_index = 3;
    runner.battle.executed_turn_key = Some((2, 3));
    runner.battle.advanced_turn_indices.insert(0, 3);
    runner.team_changed = true;
    runner.servants_placed.push(123);
    runner.ap_recovery_usage.gold = 2;
}

fn assert_first_turn(runner: &Runner, _: &str, _: &str) {
    assert_eq!(runner.battle.executed_turn_key, Some((0, 0)));
    assert!(normal_turn_for_current_scene(
        &runner.scenes,
        runner.battle.current_scene_index,
        runner.battle.current_turn_index
    )
    .is_some_and(battle_turn_requires_np_recognition));
    assert!(runner.battle.advanced_turn_indices.is_empty());
    assert_eq!(runner.ap_recovery_usage.gold, 2);
}

#[test]
fn raid_loot_map_reenters_once_then_support_and_second_settlement_finish_at_cap() {
    use Screen::*;
    let (mut runner, run, taps) = raid_runner(
        vec![
            Battle,
            Battle,
            BattleResultLoot,
            Unknown,
            Unknown,
            Unknown,
            Unknown,
            SupportSelect,
            SupportSelect,
            Battle,
            Battle,
            BattleResultLoot,
            Unknown,
            Unknown,
        ],
        raid_rows("γβα"),
        2,
    );
    prepare_first_turn(&mut runner);
    runner.ap_recovery_usage.gold = 2;
    runner.run_with_terminal_status(assert_first_turn);
    assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
    assert_eq!(run.progress.lock_or_recover().completed_runs, 2);
    let taps = taps.lock_or_recover();
    assert_eq!(
        taps.len(),
        8,
        "two skill/attack pairs and loots, one row and one support"
    );
    for (&(x, y), point) in taps.iter().zip([
        SERVANT_SKILLS[0][0],
        ATTACK_BUTTON,
        BATTLE_RESULT_LOOT_NEXT,
        Point::new(0.67, 0.405),
        Point::new(0.50, 0.35),
        SERVANT_SKILLS[0][0],
        ATTACK_BUTTON,
        BATTLE_RESULT_LOOT_NEXT,
    ]) {
        let (px, py) = point.to_physical(1920, 1080);
        assert!(x.abs_diff(px) < 16 && y.abs_diff(py) < 16);
    }
}

#[test]
fn manual_reentry_after_loot_replays_first_turn_once_and_stops_before_team_at_cap() {
    use Screen::*;
    let (mut runner, run, taps) = raid_runner_with_labels(
        vec![
            BattleResultLoot,
            SupportSelect,
            SupportSelect,
            Battle,
            Battle,
            BattleResultLoot,
            TeamConfirm,
        ],
        vec![],
        2,
        ["BattleResultLoot", "Unknown", "BattleResultLoot", "Unknown"].into(),
    );
    runner.set_bond_route(None);
    seed_completed_battle(&mut runner);
    runner.run_with_terminal_status(assert_first_turn);
    assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
    assert_eq!(run.progress.lock_or_recover().completed_runs, 2);
    let taps = taps.lock_or_recover();
    assert_eq!(taps.len(), 5, "loot, support, skill, attack, loot");
    for (&(x, y), point) in taps[2..4].iter().zip([SERVANT_SKILLS[0][0], ATTACK_BUTTON]) {
        let (px, py) = point.to_physical(1920, 1080);
        assert!(x.abs_diff(px) < 16 && y.abs_diff(py) < 16);
    }
}

#[test]
fn manual_reentry_stops_before_selection_for_single_or_completed_counted_run() {
    use Screen::*;
    for setup in [SupportSelect, TeamConfirm] {
        for cap in [None, Some(1)] {
            let (mut runner, run, taps) = raid_runner_with_labels(
                vec![BattleResultLoot, setup],
                vec![],
                1,
                ["BattleResultLoot", "Unknown"].into(),
            );
            runner.set_bond_route(None);
            runner.config.max_mission_runs = cap;
            runner.config.repeat_mission = cap.is_some();
            runner.run();
            assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
            assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
            assert_eq!(taps.lock_or_recover().len(), 1, "only loot may be tapped");
        }
    }
}

#[test]
fn manual_reentry_consumes_one_pending_result_and_resets_only_per_battle_state() {
    use Screen::*;
    for setup in [SupportSelect, TeamConfirm] {
        for result in [
            BattleResultBond,
            BattleResultExp,
            BattleResultLoot,
            BattleResultFriendRequest,
        ] {
            let (mut runner, run, taps) = raid_runner(vec![], vec![], 2);
            runner.set_bond_route(None);
            runner.config.max_mission_runs = None;
            runner.config.repeat_mission = true;
            seed_completed_battle(&mut runner);
            runner.battle_result_loot_handled = true;
            runner.battle_result_bond_handled = true;
            runner.support_selected = true;
            for screen in [setup, result, result, Unknown, APRecovery] {
                assert_eq!(
                    runner.observe_regular_reentry(screen).unwrap(),
                    GuardedPoll::Proceed
                );
                assert_eq!(runner.completed_mission_runs, 0);
            }
            for screen in [setup, setup, TeamConfirm] {
                assert_eq!(
                    runner.observe_regular_reentry(screen).unwrap(),
                    GuardedPoll::Proceed
                );
                assert_eq!(runner.completed_mission_runs, 1);
            }
            assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
            assert_eq!(runner.battle.current_scene_index, 0);
            assert_eq!(runner.battle.current_turn_index, 0);
            assert_eq!(runner.battle.executed_turn_key, None);
            assert_eq!(runner.battle.last_screen_scene, None);
            assert!(runner.battle.advanced_turn_indices.is_empty());
            assert!(!runner.battle_result_loot_handled && !runner.battle_result_bond_handled);
            assert!(!runner.team_changed && !runner.support_selected);
            assert!(runner.servants_placed.is_empty());
            assert_eq!(runner.ap_recovery_usage.gold, 2);
            assert!(taps.lock_or_recover().is_empty());
        }
    }
}

#[test]
fn reentry_after_continue_or_accounted_raid_map_does_not_count_again() {
    use Screen::*;
    for via_continue in [false, true] {
        let (mut runner, run, taps) = raid_runner(vec![], raid_rows(""), 2);
        seed_completed_battle(&mut runner);
        runner.observe_regular_reentry(BattleResultLoot).unwrap();
        if via_continue {
            runner.server = Server::Jp;
            runner.set_bond_route(None);
            runner
                .observe_regular_reentry(BattleResultContinue)
                .unwrap();
            runner.handle_battle_result_continue().unwrap();
            runner.handle_battle_result_continue().unwrap();
        } else {
            let mut state = RaidReturn::default();
            for _ in 0..2 {
                assert_eq!(
                    runner.poll_raid_return(&mut state, Unknown).unwrap(),
                    GuardedPoll::Reobserve
                );
            }
            // The user selected the row between map accounting and our next poll.
            assert_eq!(
                runner.poll_raid_return(&mut state, SupportSelect).unwrap(),
                GuardedPoll::Proceed
            );
        }
        assert_eq!(runner.completed_mission_runs, 1);
        for setup in [SupportSelect, TeamConfirm] {
            assert_eq!(
                runner.observe_regular_reentry(setup).unwrap(),
                GuardedPoll::Proceed
            );
        }
        assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
        assert_eq!(runner.battle.executed_turn_key, None);
        assert_eq!(runner.ap_recovery_usage.gold, 2);
        assert_eq!(taps.lock_or_recover().len(), usize::from(via_continue));
    }
}

#[test]
fn raid_opening_banner_waits_for_attack_and_menu_twice_before_skill_and_attack() {
    use Screen::*;
    let (mut runner, _run, taps) = raid_runner(vec![], vec![], 2);
    prepare_first_turn(&mut runner);
    runner.io = io::RunnerIo::Offline(Box::new(TestDevice::Raid {
        screens: [Battle, Battle].into(),
        rows: vec![],
        labels: Default::default(),
        after_check: None,
        on_map_read: None,
        readiness: [
            (true, false),
            (false, true),
            (true, true),
            (true, false),
            (true, true),
            (true, true),
        ]
        .into(),
        sample_id: 0,
        skill_cooldown: true,
    }));
    for _ in 0..3 {
        runner.handle_battle().unwrap();
        assert_eq!(runner.battle.executed_turn_key, None);
        assert_eq!(runner.battle.last_screen_scene, None);
        assert!(runner.battle.inactive_since.is_some());
        assert!(taps.lock_or_recover().is_empty());
    }
    runner.handle_battle().unwrap();
    assert!(runner.battle.inactive_since.is_none());
    assert_eq!(runner.battle.executed_turn_key, Some((0, 0)));
    assert_eq!(taps.lock_or_recover().len(), 2);
}

#[test]
fn a_card_screen_misread_while_loading_does_not_time_the_first_attack() {
    for actionable_turn in [None, Some((0, 0))] {
        let (mut runner, run, taps) = raid_runner(vec![], vec![], 2);
        prepare_first_turn(&mut runner);
        runner.io = io::RunnerIo::Offline(Box::new(TestDevice::Raid {
            screens: vec![Screen::Battle; 2].into(),
            rows: vec![],
            labels: Default::default(),
            after_check: None,
            on_map_read: None,
            readiness: [(true, true); 3].into(),
            sample_id: 0,
            skill_cooldown: true,
        }));
        let now = runner.clock.now();
        runner.battle.actionable_turn = actionable_turn;
        runner.battle.speed_check = Some(crate::runner::state::SpeedCheck {
            turn: (0, 0),
            started: now,
            next_tap: now,
            attempts: 0,
        });
        runner.handle_battle().unwrap();
        assert_eq!(runner.battle.executed_turn_key, Some((0, 0)));
        assert_eq!(taps.lock_or_recover().len(), 2);
        // Within the same turn the clock goes on, so a stuck screen still stops.
        assert_eq!(
            runner.battle.speed_check.is_some(),
            actionable_turn.is_some()
        );
        runner.clock.sleep(Duration::from_secs(60));
        runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        runner.ensure_battle_speed_level_two().unwrap();
        assert_eq!(
            matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }),
            actionable_turn.is_some()
        );
    }
}

#[test]
fn raid_opening_unacknowledged_skill_never_advances_to_attack() {
    for verify in [false, true] {
        let (mut runner, run, taps) = raid_runner(vec![], vec![], 2);
        prepare_first_turn(&mut runner);
        runner.config.verify_skill_activation = verify;
        runner.io = io::RunnerIo::Offline(Box::new(TestDevice::Raid {
            screens: vec![Screen::Battle; 6].into(),
            rows: vec![],
            labels: Default::default(),
            after_check: None,
            on_map_read: None,
            readiness: Default::default(),
            sample_id: 0,
            skill_cooldown: false,
        }));
        runner.handle_battle().unwrap();
        assert!(matches!(
            *run.state.lock_or_recover(),
            RunnerState::Error { .. }
        ));
        assert_eq!(runner.battle.executed_turn_key, None);
        let taps = taps.lock_or_recover();
        assert_eq!(taps.len(), if verify { 2 } else { 1 });
        let (px, py) = SERVANT_SKILLS[0][0].to_physical(1920, 1080);
        assert!(taps
            .iter()
            .all(|&(x, y)| x.abs_diff(px) < 16 && y.abs_diff(py) < 16));
    }
}

#[test]
fn raid_map_cap_and_rotation_never_tap_continue_close_or_reenter() {
    for rotate in [false, true] {
        let (mut runner, run, taps) = raid_runner(
            vec![Screen::BattleResultLoot],
            raid_rows("α"),
            if rotate { 3 } else { 1 },
        );
        runner.maintenance_rotation_due = rotate;
        runner.maintenance_team_checked = true;
        let mut messages = Vec::new();
        runner.run_with_terminal_status(|r, screen, _| {
            assert_eq!(r.maintenance_team_checked, !rotate);
            messages.push(screen.to_string());
        });
        assert_eq!(
            messages,
            [if rotate {
                "BattleMaintenance"
            } else {
                "RaidMap"
            }]
        );
        assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
        assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
        assert_eq!(taps.lock_or_recover().len(), 1, "loot only");
    }
}

#[test]
fn raid_pair_without_levels_finishes_at_cap_with_no_map_input() {
    let (runner, run, inputs) = raid_runner(vec![Screen::BattleResultLoot], raid_rows("βα"), 1);
    runner.run();
    assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
    let progress = run.progress.lock_or_recover();
    assert_eq!(progress.completed_runs, 1);
    assert!(!progress.raid_depleted);
    assert_eq!(
        *inputs.lock_or_recover(),
        [BATTLE_RESULT_LOOT_NEXT.to_physical(1920, 1080)]
    );
}

#[test]
fn raid_pair_same_level_without_stars_finishes_at_cap_with_no_map_input() {
    let mut rows = raid_rows("εδ");
    for i in [3, 5] {
        let mut level = rows[i].clone();
        level.region.x = 0.78;
        level.text = "推荐 Lv.100".into();
        rows.push(level);
    }
    let (mut runner, run, inputs) = raid_runner(vec![Screen::BattleResultLoot], rows, 1);
    let route = runner.bond_route.as_mut().unwrap();
    route.quest_id = 4000845;
    route.title = "Ｍ·光谱 追忆战δ".into();
    runner.run();
    assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
    let progress = run.progress.lock_or_recover();
    assert_eq!(progress.completed_runs, 1);
    assert!(!progress.raid_depleted);
    assert_eq!(
        *inputs.lock_or_recover(),
        [BATTLE_RESULT_LOOT_NEXT.to_physical(1920, 1080)]
    );
}

#[test]
fn raid_pair_needs_both_anchors_to_count_and_new_evidence_to_reenter() {
    use Screen::*;
    let map = |rows| {
        io::RunnerIo::Offline(Box::new(TestDevice::Raid {
            screens: Default::default(),
            rows,
            labels: Default::default(),
            after_check: None,
            on_map_read: None,
            readiness: Default::default(),
            sample_id: 0,
            skill_cooldown: true,
        }))
    };
    let mut rows = raid_rows("βα");
    rows.remove(0); // Menu alone cannot prove the map for this pair.
    let (mut runner, run, inputs) = raid_runner(vec![], rows, 2);
    let mut state = RaidReturn::default();
    runner.observe_regular_reentry(BattleResultLoot).unwrap();
    for _ in 0..2 {
        assert_eq!(
            runner.poll_raid_return(&mut state, Unknown).unwrap(),
            GuardedPoll::Reobserve
        );
    }
    assert_eq!(runner.completed_mission_runs, 0);
    let mut pair = raid_rows("βα");
    runner.io = map(pair.clone());
    for expected in [0, 1, 1, 1] {
        assert_eq!(
            runner.poll_raid_return(&mut state, Unknown).unwrap(),
            GuardedPoll::Reobserve
        );
        assert_eq!(runner.completed_mission_runs, expected);
        assert!(inputs.lock_or_recover().is_empty());
        assert!(!run.progress.lock_or_recover().raid_depleted);
    }
    let mut level = pair[5].clone();
    level.region.x = 0.78;
    level.text = "Lv.120★★★".into();
    pair.push(level);
    runner.io = map(pair);
    for count in [0, 1] {
        assert_eq!(
            runner.poll_raid_return(&mut state, Unknown).unwrap(),
            GuardedPoll::Reobserve
        );
        assert_eq!(inputs.lock_or_recover().len(), count);
    }
    assert_eq!(
        runner.poll_raid_return(&mut state, SupportSelect).unwrap(),
        GuardedPoll::Proceed
    );
    assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
}

#[test]
fn raid_pair_missing_evidence_times_out_without_input_or_depletion() {
    let (runner, run, inputs) = raid_runner(vec![Screen::BattleResultLoot], raid_rows("βα"), 2);
    runner.run();
    assert!(matches!(
        *run.state.lock_or_recover(),
        RunnerState::Error { .. }
    ));
    let progress = run.progress.lock_or_recover();
    assert_eq!(progress.completed_runs, 1);
    assert!(!progress.raid_depleted);
    assert_eq!(
        *inputs.lock_or_recover(),
        [BATTLE_RESULT_LOOT_NEXT.to_physical(1920, 1080)]
    );
}

#[test]
fn raid_stop_after_current_during_final_map_ocr_vetoes_tap_and_scroll() {
    for tiers in ["γβα", "γβ"] {
        let (mut runner, run, inputs) = raid_runner(vec![], vec![], 2);
        seed_completed_battle(&mut runner);
        let stop = run.stop_after_current.clone();
        let mut reads = 0;
        runner.io = io::RunnerIo::Offline(Box::new(TestDevice::Raid {
            screens: [Screen::BattleResultLoot].into(),
            rows: raid_rows(tiers),
            labels: ["Unknown"].into(), // Loot already advanced manually.
            after_check: None,
            on_map_read: Some(Box::new(move || {
                reads += 1;
                match reads {
                    1 | 2 => {} // Stable map before dispatch.
                    3 => stop.store(true, Ordering::Release),
                    _ => panic!("must finish on the vetoed input"),
                }
            })),
            readiness: Default::default(),
            sample_id: 0,
            skill_cooldown: true,
        }));
        runner.run_with_terminal_status(|r, screen, _| {
            assert_eq!(screen, "RaidMap");
            assert_eq!(r.completed_mission_runs, 1);
            assert_eq!(
                r.battle.executed_turn_key,
                Some((2, 3)),
                "no next-run reset"
            );
        });
        assert!(run.stop_after_current.load(Ordering::Acquire));
        assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
        let progress = run.progress.lock_or_recover();
        assert_eq!(progress.completed_runs, 1);
        assert!(!progress.raid_depleted);
        assert!(inputs.lock_or_recover().is_empty(), "{tiers}");
    }
}

#[test]
fn raid_depleted_at_cap_still_reports_defeat_once_without_reentry() {
    let mut rows = raid_rows("α");
    rows[2].text = "Ｍ·光谱 决断战".into();
    rows[3].text = "AP 26".into();
    let (runner, run, taps) = raid_runner(vec![Screen::BattleResultLoot], rows, 1);
    let mut messages = Vec::new();
    runner.run_with_terminal_status(|_, _, message| messages.push(message.to_owned()));
    assert_eq!(messages, [RAID_DEPLETED]);
    let progress = run.progress.lock_or_recover();
    assert!(progress.raid_depleted);
    assert_eq!(progress.completed_runs, 1);
    assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
    assert_eq!(taps.lock_or_recover().len(), 1, "loot only");
}

#[test]
fn raid_loading_flicker_cannot_arm_settlement_or_intercept_the_real_battle() {
    use Screen::*;
    let (mut runner, run, taps) = raid_runner(
        vec![
            BattleResultLoot,
            Battle,
            Battle,
            BattleResultLoot,
            Unknown,
            Unknown,
        ],
        raid_rows("γβα"),
        1,
    );
    prepare_first_turn(&mut runner);
    runner.transition_battle_flow(BattleFlowEvent::QuestStartTapped {
        source: BattleLoadSource::TeamConfirm,
        at: runner.clock.now(),
    });
    runner.run();
    assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
    assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
    let taps = taps.lock_or_recover();
    assert_eq!(taps.len(), 3, "first skill, attack, real loot");
    let (x, y) = SERVANT_SKILLS[0][0].to_physical(1920, 1080);
    assert!(taps[0].0.abs_diff(x) < 16 && taps[0].1.abs_diff(y) < 16);
}

#[test]
fn raid_fast_settlement_or_page_changed_during_loot_never_taps_the_map_or_support() {
    use Screen::*;
    for (result, next, raw) in [
        (BattleResultBond, Unknown, "Unknown"),
        (BattleResultExp, Unknown, "Unknown"),
        (BattleResultLoot, Unknown, "Unknown"),
        (BattleResultLoot, SupportSelect, "SupportSelect"),
        (BattleResultLoot, TeamConfirm, "TeamConfirm"),
    ] {
        let (runner, run, taps) = raid_runner_with_labels(
            vec![result, next, next, next],
            raid_rows("γβα"),
            1,
            [raw].into(),
        );
        runner.run();
        assert_eq!(
            *run.state.lock_or_recover(),
            RunnerState::Finished,
            "{result:?} -> {next:?}"
        );
        assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
        assert!(taps.lock_or_recover().is_empty());
    }
    for label in ["BattleResultLoot", "BattleResultLootEvent"] {
        let (runner, run, taps) = raid_runner_with_labels(
            vec![BattleResultLoot, Unknown, Unknown],
            raid_rows("α"),
            1,
            [label, "Unknown"].into(),
        );
        runner.run();
        assert_eq!(run.progress.lock_or_recover().completed_runs, 1);
        assert!(
            taps.lock_or_recover().is_empty(),
            "changed during firewall OCR"
        );
    }
}

#[test]
fn raid_decisive_or_exhausted_list_finishes_and_signals_notification() {
    for decisive in [false, true] {
        let mut rows = raid_rows("β");
        if decisive {
            rows[2].text = "Ｍ·光谱 决断战".into();
            rows[3].text = "AP 26".into();
        }
        let (runner, run, taps) = raid_runner(vec![Screen::BattleResultLoot], rows, 4);
        let mut messages = Vec::new();
        runner.run_with_terminal_status(|_, _, message| messages.push(message.to_owned()));
        assert_eq!(messages, [RAID_DEPLETED]);
        assert_eq!(*run.state.lock_or_recover(), RunnerState::Finished);
        let progress = run.progress.lock_or_recover();
        assert_eq!(progress.completed_runs, 1);
        assert!(progress.raid_depleted);
        let inputs = taps.lock_or_recover();
        assert_eq!(inputs[0], BATTLE_RESULT_LOOT_NEXT.to_physical(1920, 1080));
        if decisive {
            assert_eq!(inputs.len(), 1, "loot only");
        } else {
            assert_eq!(
                &inputs[1..],
                &[
                    Point::new(0.75, 0.72).to_physical(1920, 1080),
                    Point::new(0.75, 0.34).to_physical(1920, 1080)
                ]
            );
        }
    }
}

#[test]
fn raid_friend_return_danger_bad_ap_swapped_tiers_and_stale_submission_never_blind_tap() {
    use Screen::*;
    for case in ["ap", "swapped", "danger", "modal", "empty", "stale"] {
        let mut rows = raid_rows("γβα");
        match case {
            "ap" => rows[7].text = "AP 26".into(),
            "swapped" => rows = raid_rows("γαβ"),
            "danger" => rows[1].text = "使用圣晶石复活".into(),
            "modal" => rows[1].text = "确认".into(),
            "empty" => rows.clear(),
            _ => {}
        }
        let (mut runner, _, taps) = raid_runner(vec![], rows, 3);
        let mut state = RaidReturn::default();
        runner
            .observe_regular_reentry(BattleResultFriendRequest)
            .unwrap();
        let mut failed = false;
        for _ in 0..36 {
            runner.clock.sleep(Duration::from_secs(2));
            match runner.poll_raid_return(&mut state, Unknown) {
                Ok(GuardedPoll::Reobserve) => {}
                Err(_) => {
                    failed = true;
                    break;
                }
                _ => panic!("{case} escaped the result guard"),
            }
        }
        assert!(failed);
        assert_eq!(taps.lock_or_recover().len(), usize::from(case == "stale"));
        assert!(runner.completed_mission_runs <= 1);
    }
}

#[test]
fn a_continued_raid_may_start_from_the_refill_dialog_only_with_chosen_items() {
    use Screen::*;
    // 2026-12-24 20:48: after a dream lantern the way back met this dialog at
    // 18 AP. Gold fruit was selected, yet the run could not go on from there.
    for (items, zero_spend, handed_over, accepted) in [
        (vec![ApRecoveryItem::Gold], false, true, true),
        (vec![], false, true, false),
        (vec![ApRecoveryItem::Gold], true, true, false),
        (vec![ApRecoveryItem::Gold], false, false, false),
    ] {
        let (mut runner, run, taps) = raid_runner(vec![], vec![], 3);
        runner.config.ap_recovery_items = items;
        runner.config.scheduler_zero_spend = zero_spend;
        // The route stays bound in every case: alone it proves nothing.
        runner.require_maintenance_start_page(true, handed_over);
        assert_eq!(runner.maintenance_accept_resume_screen(APRecovery), accepted);
        assert_eq!(
            matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }),
            !accepted
        );
        assert!(taps.lock_or_recover().is_empty());
        if accepted {
            // Answering the dialog does not lift the requirement by itself.
            assert!(!runner.maintenance_accept_resume_screen(BattleResultLoot));
        }
    }
}

/// The frame saved when a run stopped on 2026-12-25 02:22, after bond 10.
fn bond_reward_rows() -> Vec<crate::screen::OcrFragment> {
    [
        ("胡姆巴巴之花", 0.419, 0.750, 0.173, 0.085),
        ("+1009YC+100", 0.370, 0.846, 0.252, 0.082),
        ("概念礼装", 0.463, 0.832, 0.076, 0.036),
        ("请点击游戏界面", 0.391, 0.925, 0.217, 0.064),
    ]
    .map(|(text, x, y, w, h)| crate::screen::OcrFragment {
        text: text.into(),
        region: NormRect { x, y, w, h },
        ocr_confidence: 0.99,
    })
    .into()
}

#[test]
fn a_bond_reward_card_before_the_raid_map_is_tapped_away() {
    let skip = crate::runner::BATTLE_RESULT_POPUP_SKIP.to_physical(1920, 1080);
    let (mut runner, _, taps) = raid_runner(vec![], bond_reward_rows(), 3);
    let mut state = RaidReturn::default();
    // Before a settled battle the same words never permit a tap.
    let _ = runner.poll_raid_return(&mut state, Screen::Unknown).unwrap();
    assert!(taps.lock_or_recover().is_empty());

    runner
        .observe_regular_reentry(Screen::BattleResultBond)
        .unwrap();
    assert_eq!(
        runner
            .poll_raid_return(&mut state, Screen::Unknown)
            .unwrap(),
        GuardedPoll::Reobserve
    );
    assert_eq!(*taps.lock_or_recover(), [skip]);
    // A tap the game ignored is repeated, never faster than the card can close.
    let tapped = runner.clock.now();
    let _ = runner.poll_raid_return(&mut state, Screen::Unknown).unwrap();
    assert_eq!(*taps.lock_or_recover(), [skip, skip]);
    assert!(runner.clock.elapsed(tapped) >= Duration::from_millis(1500));
    // The map follows, and the original row is entered exactly once.
    let (mut ready, _, _) = raid_runner(vec![], raid_rows("α"), 3);
    std::mem::swap(&mut runner.io, &mut ready.io);
    for _ in 0..2 {
        runner
            .poll_raid_return(&mut state, Screen::Unknown)
            .unwrap();
    }
    assert_eq!(taps.lock_or_recover().len(), 3);
    assert_eq!(runner.completed_mission_runs, 1);
}

#[test]
fn the_page_of_a_new_bond_essence_is_closed_between_results() {
    // The frame a run stopped on at 2026-12-27 17:37.
    let page = |words: &[(&str, f64, f64, f64, f64)]| -> Vec<_> {
        words
            .iter()
            .map(|&(text, x, y, w, h)| crate::screen::OcrFragment {
                text: text.into(),
                region: NormRect { x, y, w, h },
                ocr_confidence: 0.99,
            })
            .collect()
    };
    let close = ("关闭", 0.018, 0.040, 0.034, 0.036);
    let kind = ("概念礼装", 0.909, 0.088, 0.066, 0.034);
    let skill = ("持有技能", 0.400, 0.650, 0.070, 0.034);
    for (words, taps_expected) in [
        (vec![close, kind, skill], 1),
        // Another page with a close button is not this one.
        (vec![close, skill], 0),
        (vec![kind, skill], 0),
    ] {
        let (mut runner, _, taps) = raid_runner(vec![], page(&words), 3);
        let mut state = RaidReturn::default();
        runner
            .observe_regular_reentry(Screen::BattleResultBond)
            .unwrap();
        assert_eq!(
            runner.poll_raid_return(&mut state, Screen::Unknown).unwrap(),
            GuardedPoll::Reobserve
        );
        let sent = taps.lock_or_recover().clone();
        assert_eq!(sent.len(), taps_expected);
        let button = Point::new(0.035, 0.058).to_physical(1920, 1080);
        assert!(sent.iter().all(|tap| *tap == button));
    }
}

#[test]
fn an_interlude_closes_the_page_of_a_new_essence_only_after_its_battle() {
    let row = |text: &str, x, y, w| crate::screen::OcrFragment {
        text: text.into(),
        region: NormRect { x, y, w, h: 0.036 },
        ocr_confidence: 0.99,
    };
    for over in [true, false] {
        let rows = vec![
            row("关闭", 0.018, 0.040, 0.034),
            row("概念礼装", 0.909, 0.088, 0.066),
            row("持有技能", 0.400, 0.650, 0.070),
        ];
        let (mut runner, run, taps) = raid_runner(vec![], rows, 3);
        runner.set_bond_route(None);
        runner.interlude = Some(InterludeRuntime::after_battle(over));
        assert!(!runner.battle.settlement_pending, "interludes never set it");
        // The page never leaves here, so the main loop must still end by itself.
        runner.run();
        assert!(matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }));
        let sent = taps.lock_or_recover().clone();
        assert_eq!(!sent.is_empty(), over);
        let button = Point::new(0.035, 0.058).to_physical(1920, 1080);
        assert!(sent.iter().all(|tap| *tap == button));
    }
}

/// The parts of the page that were read on 2026-12-27.
fn new_essence_rows() -> Vec<crate::screen::OcrFragment> {
    [
        ("关闭", 0.018, 0.040, 0.034),
        ("持有技能", 0.400, 0.650, 0.070),
        ("概念礼装", 0.909, 0.088, 0.066),
    ]
    .map(|(text, x, y, w)| crate::screen::OcrFragment {
        text: text.into(),
        region: NormRect { x, y, w, h: 0.036 },
        ocr_confidence: 0.99,
    })
    .into()
}

#[test]
fn a_strengthening_quest_closes_a_new_essence_within_its_tap_limit() {
    let button = Point::new(0.035, 0.058).to_physical(1920, 1080);
    let attempt = |rows, settled: bool, polls: usize| {
        let (mut runner, run, taps) = raid_runner(vec![], rows, 3);
        runner.set_bond_route(None);
        let mut quest = RankUpQuestRuntime::new(RankUpQuestWorkflowConfig::all());
        quest.phase = RankUpQuestPhase::InQuest;
        quest.post_result_settlement_seen = settled;
        runner.rank_up_quest = Some(quest);
        for _ in 0..polls {
            runner
                .try_continue_rank_up_quest_completion(
                    Screen::Unknown,
                    2,
                    Screen::BattleResultBond,
                    true,
                )
                .unwrap();
        }
        let failed = matches!(*run.state.lock_or_recover(), RunnerState::Error { .. });
        let sent = taps.lock_or_recover().clone();
        (sent, failed)
    };
    assert_eq!(attempt(new_essence_rows(), true, 1), (vec![button], false));
    // A page that never leaves ends the run instead of being tapped forever.
    assert_eq!(attempt(new_essence_rows(), true, 21), (vec![button; 20], true));
    assert_eq!(attempt(new_essence_rows(), false, 1), (vec![], false));
    // Another page with a close button is not this one.
    let other_page = new_essence_rows()[..2].to_vec();
    assert!(!attempt(other_page, true, 1).0.contains(&button));
}

#[test]
fn a_first_clear_closes_a_new_essence_only_behind_its_results() {
    let button = Point::new(0.035, 0.058).to_physical(1920, 1080);
    for (chapter, story) in [(true, false), (false, true), (true, true)] {
        for after_results in [true, false] {
            if story && !after_results {
                // Before its battle a story reads other dialogs from the device.
                continue;
            }
            let screens = if after_results {
                vec![Screen::BattleResultExp]
            } else {
                vec![]
            };
            let (mut runner, run, taps) = raid_runner(screens, new_essence_rows(), 1);
            runner.set_bond_route(None);
            runner.config.chapter_clear = chapter;
            runner.config.story_clear = story;
            runner.run();
            assert!(!matches!(*run.state.lock_or_recover(), RunnerState::Running));
            assert_eq!(
                taps.lock_or_recover().contains(&button),
                after_results,
                "chapter {chapter}, story {story}"
            );
        }
    }
}

#[test]
fn a_reward_prompt_under_a_dangerous_dialog_is_never_tapped() {
    for danger in ["是否使用圣晶石复活", "使用令咒续关", "行动力回复"] {
        let mut rows = bond_reward_rows();
        rows.push(crate::screen::OcrFragment {
            text: danger.into(),
            region: NormRect {
                x: 0.35,
                y: 0.40,
                w: 0.30,
                h: 0.05,
            },
            ocr_confidence: 0.99,
        });
        let (mut runner, _, taps) = raid_runner(vec![], rows, 3);
        let mut state = RaidReturn::default();
        runner
            .observe_regular_reentry(Screen::BattleResultBond)
            .unwrap();
        assert!(
            runner
                .poll_raid_return(&mut state, Screen::Unknown)
                .is_err(),
            "{danger}"
        );
        assert!(taps.lock_or_recover().is_empty(), "{danger}");
    }
}

#[test]
fn raid_return_outlasts_a_slow_map_animation() {
    // 2026-12-24 17:50: the list came up 17 seconds after the last result page,
    // just as the former limit of 32 looks ran out.
    let (mut runner, _, taps) = raid_runner(vec![], vec![], 3);
    let mut state = RaidReturn::default();
    runner
        .observe_regular_reentry(Screen::BattleResultLoot)
        .unwrap();
    for _ in 0..80 {
        runner.clock.sleep(Duration::from_millis(500));
        assert_eq!(
            runner
                .poll_raid_return(&mut state, Screen::Unknown)
                .unwrap(),
            GuardedPoll::Reobserve
        );
    }
    assert!(taps.lock_or_recover().is_empty());
    let (mut ready, _, _) = raid_runner(vec![], raid_rows("α"), 3);
    std::mem::swap(&mut runner.io, &mut ready.io);
    for _ in 0..2 {
        runner
            .poll_raid_return(&mut state, Screen::Unknown)
            .unwrap();
    }
    assert_eq!(taps.lock_or_recover().len(), 1, "the original row, once");
    assert_eq!(runner.completed_mission_runs, 1);
}

#[test]
fn raid_ap_after_submission_rejoins_runner_and_continue_and_non_raid_are_untouched() {
    use Screen::*;
    let (mut runner, _, taps) = raid_runner(vec![], raid_rows("α"), 2);
    let mut state = RaidReturn::default();
    runner.observe_regular_reentry(BattleResultLoot).unwrap();
    assert_eq!(
        runner
            .poll_raid_return(&mut state, BattleResultContinue)
            .unwrap(),
        GuardedPoll::Proceed
    );
    for _ in 0..2 {
        assert_eq!(
            runner.poll_raid_return(&mut state, Unknown).unwrap(),
            GuardedPoll::Reobserve
        );
    }
    assert_eq!(
        runner.poll_raid_return(&mut state, APRecovery).unwrap(),
        GuardedPoll::Proceed
    );
    assert_eq!(taps.lock_or_recover().len(), 1);
    runner
        .bond_route
        .as_mut()
        .unwrap()
        .activity
        .as_mut()
        .unwrap()
        .kind = "grand".into();
    assert_eq!(
        runner.poll_raid_return(&mut state, Unknown).unwrap(),
        GuardedPoll::Proceed
    );
    assert_eq!(runner.completed_mission_runs, 1);
}

#[test]
fn raid_transition_retains_guard_and_rechecks_after_a_late_modal_or_list_change() {
    use Screen::*;
    let (mut runner, _, taps) = raid_runner(vec![], raid_rows("α"), 3);
    let mut state = RaidReturn::default();
    runner.observe_regular_reentry(BattleResultLoot).unwrap();
    assert_eq!(
        runner.poll_raid_return(&mut state, Attack).unwrap(),
        GuardedPoll::Reobserve
    );
    assert_eq!(
        runner.poll_raid_return(&mut state, Unknown).unwrap(),
        GuardedPoll::Reobserve
    );
    let mut late = raid_rows("α");
    late[1].text = "确认".into();
    runner.io = io::RunnerIo::Offline(Box::new(TestDevice::Raid {
        screens: Default::default(),
        rows: raid_rows("α"),
        labels: Default::default(),
        after_check: Some(late),
        on_map_read: None,
        readiness: Default::default(),
        sample_id: 0,
        skill_cooldown: true,
    }));
    assert_eq!(
        runner.poll_raid_return(&mut state, Unknown).unwrap(),
        GuardedPoll::Reobserve
    );
    assert_eq!(runner.completed_mission_runs, 1);
    assert!(taps.lock_or_recover().is_empty());
    runner.cancel.store(true, Ordering::Release);
    assert_eq!(
        runner.poll_raid_return(&mut state, Unknown).unwrap(),
        GuardedPoll::Stop(None)
    );
    assert!(taps.lock_or_recover().is_empty());
}

#[test]
fn raid_confirmed_map_without_readable_list_counts_once_but_never_assumes_depletion() {
    let (runner, run, taps) = raid_runner(vec![Screen::BattleResultLoot], raid_rows(""), 3);
    runner.run();
    assert!(matches!(
        *run.state.lock_or_recover(),
        RunnerState::Error { .. }
    ));
    let progress = run.progress.lock_or_recover();
    assert_eq!(progress.completed_runs, 1);
    assert!(!progress.raid_depleted);
    assert_eq!(taps.lock_or_recover().len(), 1);
}
