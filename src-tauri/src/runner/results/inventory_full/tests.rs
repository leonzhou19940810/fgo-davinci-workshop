use super::*;

fn row(text: &str, x: f64, y: f64, w: f64) -> OcrFragment {
    OcrFragment {
        text: text.into(),
        region: NormRect { x, y, w, h: 0.04 },
        ocr_confidence: 0.98,
    }
}
fn close() -> OcrFragment {
    row("关闭", 0.31, 0.76, 0.065)
}
fn example(text: &str) -> Vec<OcrFragment> {
    vec![row(text, 0.25, 0.38, 0.5), close()]
}

fn cn_capacity_dialog() -> Vec<OcrFragment> {
    [
        ("从者数已超上限。", 0.402, 0.200, 0.188, 0.058, 1.000),
        (
            "请至少留1个以上从者空位，",
            0.348,
            0.263,
            0.294,
            0.053,
            1.000,
        ),
        ("否则无法执行任务出击。", 0.367, 0.324, 0.260, 0.053, 1.000),
        ("当前持有数", 0.439, 0.442, 0.129, 0.055, 1.000),
        ("1001/1000", 0.433, 0.503, 0.140, 0.054, 1.000),
        ("变还", 0.245, 0.625, 0.058, 0.060, 1.000),
        ("强化", 0.474, 0.625, 0.058, 0.059, 0.771),
        ("灵基保管室", 0.668, 0.628, 0.126, 0.051, 1.000),
        ("关闭", 0.474, 0.745, 0.057, 0.060, 1.000),
    ]
    .into_iter()
    .map(|(text, x, y, w, h, ocr_confidence)| OcrFragment {
        text: text.into(),
        region: NormRect { x, y, w, h },
        ocr_confidence,
    })
    .collect()
}

#[test]
fn cn_over_limit_dialog_selects_only_the_servant_close() {
    let mut rows = cn_capacity_dialog();
    let warning = classify(&rows).unwrap();
    assert_eq!(warning.kind, Kind::Servant);
    let point = warning.close(true).unwrap();
    assert!((point.x - 0.5025).abs() < 1e-9 && (point.y - 0.775).abs() < 1e-9);
    for (name, kind) in [
        ("概念礼装", Kind::CraftEssence),
        ("指令纹章", Kind::CommandCode),
    ] {
        rows[0].text = format!("{name}数已超上限。");
        let warning = classify(&rows).unwrap();
        assert_eq!(warning.kind, kind);
        assert!(warning.close(true).unwrap_err().contains(name));
    }
}

#[test]
fn only_confident_servant_statement_and_a_unique_located_close_can_proceed() {
    for text in [
        "从者数超上限",
        "从者数已超过上限",
        "从者数超过上限",
        "从者已超上限",
        "从者已超过上限",
        "从者持有数已达上限",
        "所持从者的持有数已超过上限",
        "从者超过持有上限，请先整理。",
        "从者背包已满",
    ] {
        let rows = example(text);
        let warning = classify(&rows).unwrap();
        assert_eq!(warning.kind, Kind::Servant);
        assert_eq!(
            warning.close(true).unwrap(),
            Point::new(0.31 + 0.065 / 2.0, 0.76 + 0.04 / 2.0)
        );
        assert!(warning.close(false).is_err());
    }
    let split = vec![
        row("持有数已达到", 0.38, 0.40, 0.21),
        row("从者", 0.28, 0.399, 0.09),
        row("上限", 0.60, 0.401, 0.08),
        close(),
    ];
    assert!(classify(&split).unwrap().close(true).is_ok());
    let wrap = vec![
        row("从者的持有数", 0.44, 0.32, 0.22),
        row("已达到上限", 0.3, 0.385, 0.18),
        close(),
    ];
    assert!(classify(&wrap).unwrap().close(true).is_ok());
}
#[test]
fn capacity_words_without_a_servant_capacity_statement_never_trigger() {
    // Verbatim OCR fragments from the local CN storm-pod offer and storage tab.
    let storm = OcrFragment {
        text: "风暴罐超过持有上限".into(),
        region: NormRect {
            x: 0.5825,
            y: 0.686717,
            w: 0.23375,
            h: 0.053321,
        },
        ocr_confidence: 1.0,
    };
    let storage = row("灵基保管室", 0.72375, 0.83113, 0.13375);
    assert!(classify(&[storm, storage, close()]).is_none());
    for text in [
        "灵基保管室",
        "风暴罐超过持有上限",
        "持有上限",
        "持有数已达上限",
        "从者持有上限",
        "从者等级已达上限",
        "仓库已满",
        "从者的羁绊等级已满",
        "提升从者持有数上限",
    ] {
        assert!(classify(&example(text)).is_none(), "{text}");
    }
    let distant = vec![
        row("从者", 0.23, 0.21, 0.09),
        row("持有数已达上限", 0.32, 0.52, 0.3),
        close(),
    ];
    assert!(classify(&distant).is_none());
}
#[test]
fn low_confidence_conflicts_multiple_buttons_and_moving_frames_are_blocked() {
    let good = example("从者持有数已达上限");
    let first = classify(&good).unwrap();
    assert!(first.same(first));
    for i in 0..2 {
        let mut rows = good.clone();
        rows[i].ocr_confidence = 0.89;
        assert!(classify(&rows).unwrap().close(true).is_err());
    }
    let mut rows = good.clone();
    rows[1].region.x += 0.04;
    assert!(!first.same(classify(&rows).unwrap()));
    rows[1].region.y = 0.16;
    assert!(classify(&rows).unwrap().close(true).is_err());
    assert!(classify(&good[..1]).unwrap().close(true).is_err());
    for other in [
        "关闭",
        "需消耗圣晶石",
        "AP恢复",
        "令咒",
        "概念礼装",
        "指令纹章",
        "通信错误",
    ] {
        let mut rows = good.clone();
        rows.push(row(other, 0.5, 0.76, 0.12));
        assert!(classify(&rows).unwrap().close(true).is_err(), "{other}");
    }
}
#[test]
fn equipment_capacity_warnings_only_pause() {
    for (name, kind) in [
        ("概念礼装", Kind::CraftEssence),
        ("指令纹章", Kind::CommandCode),
    ] {
        let w = classify(&example(&format!("{name}持有数已达上限"))).unwrap();
        assert_eq!(w.kind, kind);
        assert!(w.close(true).unwrap_err().contains(name));
    }
}

#[derive(Clone, Default)]
struct TapLog(Arc<Mutex<Vec<(u32, u32)>>>);
impl TouchBackend for TapLog {
    fn name(&self) -> &'static str {
        "offline capacity test"
    }
    fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
        self.0.lock_or_recover().push((x, y));
        Ok(())
    }
    fn swipe(&mut self, _: (u32, u32), _: (u32, u32), _: u32) -> Result<(), String> {
        panic!("unexpected drag")
    }
    fn swipe_with_settle(
        &mut self,
        _: (u32, u32),
        _: (u32, u32),
        _: u32,
        _: u32,
    ) -> Result<(), String> {
        panic!("unexpected drag")
    }
}

fn simulate(
    trigger: Trigger,
    scenario: &'static str,
) -> (Result<GuardedPoll, String>, Vec<(u32, u32)>) {
    use serde_json::json;
    let project =
        crate::commands::projects::new_project("capacity".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.inventory_enhance = scenario != "off";
    config.maintenance_id = Some("task".into());
    config.scheduler_zero_spend = scenario == "scheduler";
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(6));
    let taps = TapLog::default();
    let state = taps.clone();
    let mut frame = 0;
    let cancel = run.cancel.clone();
    let stop = run.stop_after_current.clone();
    let cv = SidecarClient::scripted_stream(move |request| {
        let n = state.0.lock_or_recover().len();
        match request["cmd"].as_str().unwrap() {
            "detect" if n == 0 && scenario.starts_with("battle") => {
                Ok(json!({"screen":"Battle","score":0.9568}))
            }
            "find_element_by_name" => {
                assert_eq!(request["screen"], BATTLE_SCREEN);
                assert_eq!(request["element"], ATTACK_BUTTON_ELEMENT);
                Ok(
                    json!({"found": scenario == "battle-ready" || (scenario == "battle-changed" && frame >= 2)}),
                )
            }
            "detect" => Ok(
                json!({"screen": if n==1 && scenario!="missing-return" {"BattleResultContinue"} else {"Unknown"}}),
            ),
            "freeze_stream_frame" => {
                if scenario != "same" || frame == 0 {
                    frame += 1;
                }
                Ok(json!({"ok":true,"streamAlive":true,"frameId":frame,"width":1920,"height":1080}))
            }
            "ocr_region" if request["compactDialog"] == true => Ok(json!({"fragments":[]})),
            "ocr_region" => {
                let mut rows = if n == 0 && scenario.starts_with("battle") {
                    cn_capacity_dialog()
                } else if n == 0 {
                    example(if scenario == "ce" {
                        "概念礼装持有数已达上限"
                    } else {
                        "从者持有数已达上限"
                    })
                } else if scenario == "blind" {
                    vec![]
                } else {
                    vec![
                        row("关闭", 0.31, 0.787, 0.075),
                        row("连续出击", 0.59, 0.786, 0.13),
                    ]
                };
                if frame == 2 {
                    if scenario == "moved" {
                        rows[1].region.x += 0.2;
                    }
                    if scenario == "cancel" {
                        cancel.store(true, Ordering::Release);
                    }
                    if scenario == "stop" {
                        stop.store(true, Ordering::Release);
                    }
                }
                Ok(json!({"fragments":rows}))
            }
            "stop_stream" | "clear_frozen_frame" => Ok(json!({"ok":true})),
            other => panic!("unexpected {other}"),
        }
    });
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        Arc::new(clock::VirtualClock::default()),
        Box::new(cv),
        Box::new(taps.clone()),
    );
    let route = serde_json::from_value(
        json!({"questId":700,"ap":40,"title":"测试","token":"token","ember":false,
        "serial":"sim","enteredAt":1,"activity":{"stormPods":0,"kind":"raid"}}),
    )
    .unwrap();
    runner.set_bond_route(Some(route));
    let screen = runner.detect_run_screen().unwrap();
    if scenario == "post-refill" {
        assert_eq!(
            runner.poll_inventory_check(Screen::APRecovery).unwrap(),
            GuardedPoll::Proceed
        );
    } else {
        runner.inventory_check = Some(Probe {
            trigger,
            armed: runner.clock.now(),
            last: None,
        });
    }
    let initial = runner.poll_inventory_check(screen).unwrap();
    if scenario == "battle-ready" {
        assert!(runner.inventory_check.is_none());
        return (Ok(initial), taps.0.lock_or_recover().clone());
    }
    assert_eq!(initial, GuardedPoll::Reobserve);
    assert!(runner.inventory_check.is_some());
    runner.clock.sleep(Duration::from_millis(400));
    let result = runner
        .poll_inventory_check(screen)
        .map_err(|e| e.to_string());
    let events = taps.0.lock_or_recover().clone();
    (result, events)
}

#[test]
fn repeat_checks_masked_battle_twice_then_exits_continue_for_maintenance() {
    let (result, taps) = simulate(Trigger::Repeat, "battle-masked");
    assert!(matches!(
        result,
        Ok(GuardedPoll::Stop(Some(("BattleMaintenance", _))))
    ));
    assert_eq!(
        taps,
        [
            Point::new(0.5025, 0.775).to_physical(1920, 1080),
            BATTLE_RESULT_CONTINUE_STOP.to_physical(1920, 1080),
        ]
    );
    let (result, taps) = simulate(Trigger::Repeat, "battle-changed");
    assert!(result.is_err() && taps.is_empty());
}

#[test]
fn actionable_battle_disarms_repeat_inventory_check_immediately() {
    let (result, taps) = simulate(Trigger::Repeat, "battle-ready");
    assert_eq!(result.unwrap(), GuardedPoll::Proceed);
    assert!(taps.is_empty());
}

#[test]
fn raid_reentry_or_refill_only_closes_a_twice_verified_capacity_warning() {
    let point = Point::new(0.31 + 0.065 / 2.0, 0.76 + 0.04 / 2.0).to_physical(1920, 1080);
    for scenario in ["ok", "post-refill"] {
        let (result, taps) = simulate(Trigger::Raid, scenario);
        assert!(
            matches!(
                result,
                Ok(GuardedPoll::Stop(Some(("BattleMaintenance", _))))
            ),
            "{result:?}"
        );
        assert_eq!(taps, [point]);
    }
    for scenario in ["off", "scheduler", "ce", "moved", "cancel", "stop", "same"] {
        let (result, taps) = simulate(Trigger::Raid, scenario);
        assert!(result.is_err(), "{scenario}: {result:?}");
        assert!(taps.is_empty(), "{scenario}");
    }
}

#[test]
fn repeat_requires_an_independent_confirmed_continue_page_before_exit() {
    let (result, events) = simulate(Trigger::Repeat, "ok");
    assert!(
        matches!(
            result,
            Ok(GuardedPoll::Stop(Some(("BattleMaintenance", _))))
        ),
        "{result:?}"
    );
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[1],
        BATTLE_RESULT_CONTINUE_STOP.to_physical(1920, 1080)
    );
    for scenario in ["blind", "missing-return"] {
        let (result, events) = simulate(Trigger::Repeat, scenario);
        assert!(result.is_err());
        assert_eq!(events.len(), 1);
    }
}
