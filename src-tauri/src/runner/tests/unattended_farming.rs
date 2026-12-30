//! Repeat farming on the production loop, with one recognition fault injected
//! part-way through. The scripted game only advances on the taps it accepts.
use super::*;
use crate::runner::click_firewall;
use crate::sync_util::MutexExt;
use serde_json::json;

const RUNS: u32 = 12;
const FAULT_AFTER: u32 = 5;
const TIMEOUT: &str = "sidecar response timeout (waiting for id=42)";
const QUOTE: &str = "赤铜果实的消耗数：4个，是否执行消耗赤铜果实来回复行动力？决定";
/// The button text is missing, as in the 2026-12-23 23:16 stop.
const CLIPPED: &str = "赤铜果实的消耗数：4个，是否执行消耗赤铜果实来回复行动力？";
/// Read from `battle_result_bond_level_up_cn.jpg`.
const BOND_REWARD: &str = "牵绊等级提 从者 与从者的牵绊加深了 LV. 5 牵绊等级 黄金果实1个 \
    3(+ +4,748 748(+1 从者币（伊阿宋）×5获得 EXT 违占生游戏思面 生命";
const COPPER_ROW: Point = Point::new(0.3, 0.4);
const QUARTZ_ROW: Point = Point::new(0.3, 0.6);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Support,
    Battle,
    Exp,
    Continue,
    ApList,
    ApConfirm,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    None,
    /// The confirmation loses its button text.
    ClippedQuote,
    /// The apple icon is not matched on the list.
    MissedIcon,
    /// The emulator ignores the drag, so the list stays on its first page.
    DroppedDrag,
    /// The row is found and darkened.
    Depleted,
    /// The experience page announces a new master level, which refills AP.
    LevelUp,
    /// A servant's bond level rises and the page names a golden apple as reward.
    BondReward,
    /// The fading result page passes for the card screen at single speed.
    FadingCards,
    /// Battle text beside the HUD's own command spell label.
    BattleWords(&'static str),
    /// The sidecar does not answer the request with this number.
    Timeout(u32),
}

struct Game {
    phase: Phase,
    battles: u32,
    confirmations: u32,
    quartz_taps: u32,
    speed_taps: u32,
    at_bottom: bool,
    drags: u32,
    fault: Fault,
    /// How many consecutive readings the fault spoils.
    faults_left: u32,
    frozen: bool,
    frame: u64,
    requests: u32,
}

impl Game {
    fn spoils(&mut self, fault: Fault) -> bool {
        let hit = self.fault == fault && self.battles == FAULT_AFTER && self.faults_left > 0;
        self.faults_left -= u32::from(hit);
        hit
    }
}

struct Pad(Arc<Mutex<Game>>);

impl TouchBackend for Pad {
    fn name(&self) -> &'static str {
        "farming game"
    }
    fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
        let mut game = self.0.lock_or_recover();
        let hit = |p: Point| (x, y) == p.to_physical(1920, 1080);
        game.quartz_taps += u32::from(hit(QUARTZ_ROW));
        game.speed_taps += u32::from(hit(ATTACK_SCREEN_SPEED_BUTTON));
        game.phase = match game.phase {
            Phase::Support => Phase::Battle,
            Phase::Battle if hit(ATTACK_BUTTON) => Phase::Exp,
            Phase::Exp => {
                game.battles += 1;
                Phase::Continue
            }
            Phase::Continue if hit(BATTLE_RESULT_CONTINUE_REPEAT) => {
                game.at_bottom = false;
                Phase::ApList
            }
            Phase::ApList if hit(COPPER_ROW) => Phase::ApConfirm,
            Phase::ApConfirm if hit(ap_recovery_confirm_point(ApRecoveryItem::Copper)) => {
                game.confirmations += 1;
                Phase::Support
            }
            phase => phase,
        };
        Ok(())
    }
    fn swipe(&mut self, from: (u32, u32), to: (u32, u32), _: u32) -> Result<(), String> {
        let mut game = self.0.lock_or_recover();
        game.drags += u32::from(game.battles == FAULT_AFTER);
        if game.phase == Phase::ApList && !game.spoils(Fault::DroppedDrag) {
            game.at_bottom = to.1 > from.1;
        }
        Ok(())
    }
    fn swipe_with_settle(
        &mut self,
        _: (u32, u32),
        _: (u32, u32),
        _: u32,
        _: u32,
    ) -> Result<(), String> {
        Ok(())
    }
}

struct Outcome {
    runner: Runner,
    game: Arc<Mutex<Game>>,
}

impl Outcome {
    fn state(&self) -> RunnerState {
        self.runner.state.lock_or_recover().clone()
    }
    fn assert_all_runs_finished(&self) {
        let game = self.game.lock_or_recover();
        assert_eq!(self.state(), RunnerState::Finished);
        assert_eq!(
            (self.runner.completed_mission_runs, game.battles),
            (RUNS, RUNS)
        );
        // One refill between battles. No retry spends or records a second one.
        assert_eq!(game.confirmations, RUNS - 1);
        assert_eq!(self.runner.ap_recovery_usage.copper, 4 * (RUNS - 1));
    }
    fn assert_stopped_without_spending(&self) {
        let game = self.game.lock_or_recover();
        assert_eq!(self.runner.completed_mission_runs, FAULT_AFTER);
        assert_eq!(game.confirmations, FAULT_AFTER - 1);
        assert_eq!(self.runner.ap_recovery_usage.copper, 4 * (FAULT_AFTER - 1));
    }
}

fn farm(fault: Fault, readings: u32) -> Outcome {
    farm_with(vec![ApRecoveryItem::Copper], fault, readings)
}

fn farm_with(items: Vec<ApRecoveryItem>, fault: Fault, readings: u32) -> Outcome {
    farm_configured(items, fault, readings, |_| {})
}

fn farm_configured(
    items: Vec<ApRecoveryItem>,
    fault: Fault,
    readings: u32,
    configure: impl FnOnce(&mut RunConfig),
) -> Outcome {
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.repeat_mission = true;
    config.max_mission_runs = Some(RUNS);
    config.ap_recovery_items = items;
    config.noble_phantasm_detection_mode =
        crate::commands::settings::NoblePhantasmDetectionMode::Card;
    configure(&mut config);
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(RUNS));
    let mut runner = Runner::cancel_on_detection(config, &run);
    let game = Arc::new(Mutex::new(Game {
        phase: Phase::Support,
        battles: 0,
        confirmations: 0,
        quartz_taps: 0,
        speed_taps: 0,
        at_bottom: false,
        drags: 0,
        fault,
        faults_left: readings,
        frozen: false,
        frame: 0,
        requests: 0,
    }));
    runner.touch = click_firewall::ClickFirewall::new(
        Box::new(Pad(game.clone())),
        (1920, 1080),
        Server::Cn,
        &runner.config,
    );
    let shared = game.clone();
    let copper = ap_recovery_template(ApRecoveryItem::Copper).template_key;
    let cv = SidecarClient::scripted_stream(move |req| {
        let mut game = shared.lock_or_recover();
        game.requests += 1;
        if let Fault::Timeout(first) = game.fault {
            if (first..first.saturating_add(game.faults_left)).contains(&game.requests) {
                return Err(TIMEOUT.into());
            }
        }
        let ap = matches!(game.phase, Phase::ApList | Phase::ApConfirm);
        let battle = game.phase == Phase::Battle;
        let fading = game.phase == Phase::ApList
            && game.fault == Fault::FadingCards
            && game.battles == FAULT_AFTER
            && game.faults_left > 0;
        let text = |text: &str| {
            Ok(json!({"fragments":[{"text":text, "region":req["region"], "ocrConfidence":0.99}]}))
        };
        match req["cmd"].as_str().unwrap() {
            "detect" if fading => {
                game.faults_left -= 1;
                Ok(json!({"screen":"Attack"}))
            }
            "detect" => {
                let screen = match game.phase {
                    Phase::Support => "SupportSelect",
                    Phase::Battle => "Battle",
                    Phase::Exp => "BattleResultExp",
                    Phase::Continue => "BattleResultContinue",
                    Phase::ApList | Phase::ApConfirm => "APRecovery",
                };
                let slider = (game.frozen && ap).then_some(copper);
                Ok(json!({"screen":screen, "apSliderTemplate":slider}))
            }
            "read_quest_items" => Ok(json!({"frameId":1,
                "teapot":{"state":"off","point":{"x":0.61,"y":0.65}},
                "stormPod":{"state":"off","point":{"x":0.39,"y":0.65}}})),
            "find_element_by_name" => {
                let one = fading && req["element"] == ATTACK_SCREEN_SPEED_1_ELEMENT;
                Ok(json!({"found":one || battle && req["element"] == ATTACK_BUTTON_ELEMENT}))
            }
            "probe_battle_ready" => {
                Ok(json!({"ok":true, "attackFound":battle, "menuFound":battle}))
            }
            "read_battle_scene" => Ok(json!({"scene":1, "total":1})),
            "find_element" if req["requireApRecoveryEnabled"] == true => {
                let quartz = ap_recovery_template(ApRecoveryItem::Rainbow).template_key;
                if req["templateKey"] == quartz {
                    Ok(json!({"found":true, "x":QUARTZ_ROW.x, "y":QUARTZ_ROW.y}))
                } else if req["templateKey"] != copper
                    || !game.at_bottom
                    || game.spoils(Fault::MissedIcon)
                {
                    Ok(json!({"found":false}))
                } else if game.spoils(Fault::Depleted) {
                    Ok(json!({"found":false, "apRecoveryRow":{"enabled":false,
                        "region":{"x":0.4,"y":0.4,"w":0.3,"h":0.1}}}))
                } else {
                    Ok(json!({"found":true, "x":COPPER_ROW.x, "y":COPPER_ROW.y}))
                }
            }
            "find_element" => Ok(json!({"found":ap, "x":0.3, "y":0.4})),
            "freeze_stream_frame" => {
                game.frozen = true;
                game.frame += 10;
                Ok(json!({"ok":true, "streamAlive":true, "frameId":game.frame,
                    "width":1920, "height":1080}))
            }
            "clear_frozen_frame" => {
                game.frozen = false;
                Ok(json!({"ok":true}))
            }
            "ocr_region" if game.phase == Phase::ApConfirm => {
                text(if game.spoils(Fault::ClippedQuote) {
                    CLIPPED
                } else {
                    QUOTE
                })
            }
            "ocr_region" if ap && !fading => text("行动力回复"),
            "ocr_region" if game.phase == Phase::Exp && game.spoils(Fault::LevelUp) => {
                text("御主等级 Lv.187 188 好友上限 行动力已全部回复 请点击游戏界面")
            }
            "ocr_region" if game.phase == Phase::Exp && game.spoils(Fault::BondReward) => {
                text(BOND_REWARD)
            }
            "ocr_region" if battle && matches!(game.fault, Fault::BattleWords(_)) => {
                let Fault::BattleWords(words) = game.fault else {
                    unreachable!()
                };
                Ok(json!({"fragments":[
                    {"text":"令咒", "ocrConfidence":0.99,
                        "region":{"x":0.806,"y":0.165,"w":0.046,"h":0.034}},
                    {"text":words, "ocrConfidence":0.99,
                        "region":{"x":0.3,"y":0.4,"w":0.3,"h":0.05}},
                ]}))
            }
            "ocr_region" => Ok(json!({"fragments":[]})),
            "read_region_luma" => Ok(json!({"ok":true, "meanLuma":110})),
            "verify_confirmation" => {
                Ok(json!({"ok":true, "frameId":req["afterFrameId"].as_u64().unwrap() + 1}))
            }
            _ => Ok(json!({"ok":true})),
        }
    });
    runner.io = io::RunnerIo::Scripted(Box::new(cv));
    if let Err(error) = runner.run_loop(&mut SupportSearchTrace::default()) {
        runner.transition_lifecycle(RunnerLifecycleEvent::Failed {
            message: error.to_string(),
        });
    }
    Outcome { runner, game }
}

#[test]
fn clean_farming_reaches_the_target() {
    farm(Fault::None, 0).assert_all_runs_finished();
}

#[test]
fn a_master_level_up_does_not_end_the_run() {
    farm(Fault::LevelUp, u32::MAX).assert_all_runs_finished();
}

#[test]
fn battle_text_beside_the_command_spell_label_is_not_a_revive_prompt() {
    for words in ["复活", "撤退时发动", "继续攻击"] {
        farm(Fault::BattleWords(words), 0).assert_all_runs_finished();
    }
}

#[test]
fn a_revive_prompt_over_the_battle_still_stops_the_run() {
    for words in [
        "是否续关",
        "续关",
        "撤退 继续战斗",
        "使用3划令咒复活",
        "圣晶石 撤退",
        "败北 撤退",
        "令咒 撤退",
    ] {
        let outcome = farm(Fault::BattleWords(words), 0);
        assert!(
            matches!(outcome.state(), RunnerState::Error { .. }),
            "{words}"
        );
        assert_eq!(outcome.runner.completed_mission_runs, 0, "{words}");
    }
}

#[test]
fn bench_rotation_accepts_a_battle_entered_without_team_confirm() {
    // Repeat leads from support straight to battle, as after a manual resume.
    let outcome = farm_configured(vec![ApRecoveryItem::Copper], Fault::None, 0, |config| {
        config.maintenance_id = Some("resumed".into());
        config.bond_rotation =
            Some(serde_json::from_value(json!({"enabled":true, "slots":[]})).unwrap());
    });
    outcome.assert_all_runs_finished();
    // The waiver never counts as an inspected formation.
    assert!(!outcome.runner.maintenance_team_checked);
}

#[test]
fn a_single_run_says_which_setting_ended_it() {
    let end = |runs: Option<u32>| {
        let outcome = farm_configured(vec![ApRecoveryItem::Copper], Fault::None, 0, |config| {
            config.repeat_mission = false;
            config.max_mission_runs = runs;
        });
        assert_eq!(outcome.state(), RunnerState::Finished);
        outcome.runner.completed_message()
    };
    assert!(end(None).contains("「重复任务」当前是「不重复」"));
    assert_eq!(end(Some(1)), "自动化已完成");
}

#[test]
fn quote_missing_text_for_up_to_four_readings_recovers() {
    for readings in 1..=4 {
        farm(Fault::ClippedQuote, readings).assert_all_runs_finished();
    }
}

#[test]
fn quote_that_stays_clipped_stops_without_confirming() {
    let outcome = farm(Fault::ClippedQuote, u32::MAX);
    outcome.assert_stopped_without_spending();
    assert!(
        matches!(outcome.state(), RunnerState::Error { message } if message.contains("未认全"))
    );
}

#[test]
fn apple_icon_missed_for_up_to_two_readings_recovers() {
    for readings in 1..=2 {
        farm(Fault::MissedIcon, readings).assert_all_runs_finished();
    }
}

#[test]
fn a_dropped_drag_to_the_copper_apples_is_repeated() {
    for drags in 1..=2 {
        farm(Fault::DroppedDrag, drags).assert_all_runs_finished();
    }
    let outcome = farm(Fault::DroppedDrag, u32::MAX);
    outcome.assert_stopped_without_spending();
    assert!(
        matches!(outcome.state(), RunnerState::Error { message } if message.contains("库存状态"))
    );
}

#[test]
fn both_copper_apples_share_the_repeated_drags() {
    let outcome = farm_with(
        vec![ApRecoveryItem::Bronze, ApRecoveryItem::Copper],
        Fault::DroppedDrag,
        u32::MAX,
    );
    outcome.assert_stopped_without_spending();
    assert_eq!(outcome.game.lock_or_recover().drags, 3);
}

#[test]
fn unseen_apple_is_an_error_and_never_empty_stock() {
    let outcome = farm(Fault::MissedIcon, u32::MAX);
    outcome.assert_stopped_without_spending();
    assert!(
        matches!(outcome.state(), RunnerState::Error { message } if message.contains("库存状态"))
    );
    assert_eq!(outcome.runner.progress.lock_or_recover().stop_reason, None);
}

#[test]
fn darkened_row_is_empty_stock_and_ends_with_a_reason() {
    let outcome = farm(Fault::Depleted, u32::MAX);
    outcome.assert_stopped_without_spending();
    assert_eq!(outcome.state(), RunnerState::Finished);
    assert_eq!(
        outcome.runner.progress.lock_or_recover().stop_reason,
        Some("所有已配置苹果数量不足")
    );
}

#[test]
fn an_unseen_apple_does_not_block_another_configured_apple() {
    // The gold icon is never matched. Copper still carries the whole run.
    farm_with(
        vec![ApRecoveryItem::Gold, ApRecoveryItem::Copper],
        Fault::None,
        0,
    )
    .assert_all_runs_finished();
}

#[test]
fn quartz_is_not_a_substitute_for_an_unseen_apple() {
    let outcome = farm_with(
        vec![ApRecoveryItem::Rainbow, ApRecoveryItem::Copper],
        Fault::MissedIcon,
        u32::MAX,
    );
    outcome.assert_stopped_without_spending();
    assert_eq!(outcome.runner.ap_recovery_usage.rainbow, 0);
    assert_eq!(outcome.game.lock_or_recover().quartz_taps, 0);
    assert!(
        matches!(outcome.state(), RunnerState::Error { message } if message.contains("库存状态"))
    );
}

#[test]
fn a_golden_apple_as_bond_reward_does_not_end_the_run() {
    farm(Fault::BondReward, u32::MAX).assert_all_runs_finished();
}

#[test]
fn a_real_ap_prompt_over_a_bond_reward_is_still_an_ap_prompt() {
    let ap = |text: &str| {
        contains_ap_recovery_prompt(&[serde_json::from_value(json!({"text":text,
            "region":{"x":0.2,"y":0.2,"w":0.6,"h":0.6}, "ocrConfidence":0.99}))
        .unwrap()])
    };
    assert!(!ap(BOND_REWARD));
    for dialog in ["行动力回复", "是否执行", "使用", "持有数", "取消", "决定", "关闭"] {
        assert!(ap(&format!("{BOND_REWARD} {dialog}")), "{dialog}");
    }
    // The fruit alone, without the page's own wording, stays a prompt.
    assert!(ap("牵绊等级 黄金果实1个"));
}

/// Every request of a whole run is dropped once, in turn.
#[test]
fn one_timed_out_reading_anywhere_never_ends_the_run() {
    let requests = farm(Fault::None, 0).game.lock_or_recover().requests;
    assert!(requests > 100);
    for at in 1..=requests {
        farm(Fault::Timeout(at), 1).assert_all_runs_finished();
    }
}

#[test]
fn a_sidecar_that_stops_answering_still_ends_the_run() {
    let outcome = farm(Fault::Timeout(150), u32::MAX);
    assert!(matches!(outcome.state(), RunnerState::Error { .. }));
    assert!(outcome.runner.completed_mission_runs < RUNS);
}

#[test]
fn a_real_ap_prompt_over_a_level_up_page_is_still_an_ap_prompt() {
    let ap = |text: &str| {
        contains_ap_recovery_prompt(&[serde_json::from_value(json!({"text":text,
            "region":{"x":0.2,"y":0.2,"w":0.6,"h":0.6}, "ocrConfidence":0.99}))
        .unwrap()])
    };
    for notice in [
        "御主等级 187 188 行动力已全部回复",
        "LEVEL UP 行动力回复",
        "好友上限 107 108 行动力恢复",
        // From level 170 on the page also names a gift. Two reports of 2026-12-27.
        "御主等级 169 170 行动力已全部回复 圣晶石 1个",
        // Read from a player's screenshot of 2026-12-30.
        "等级提升 御主等级 等级15 LV.14 行动力上限 35 经验 △ 消耗上限 62 好友上限 迦勒底 56 行动力已全部回复",
    ] {
        assert!(!ap(notice), "{notice}");
        for dialog in [
            "黄金果实",
            "使用圣晶石",
            "圣晶石 1,400个持有",
            "青铜树苗",
            "是否执行",
            "消耗数：4个",
            "取消",
            "关闭",
        ] {
            assert!(ap(&format!("{notice} {dialog}")), "{notice} {dialog}");
        }
    }
    assert!(ap("行动力回复"));
}

#[test]
fn a_fading_result_page_is_not_a_card_screen() {
    let outcome = farm(Fault::FadingCards, 4);
    outcome.assert_all_runs_finished();
    assert_eq!(outcome.game.lock_or_recover().speed_taps, 0);
}
