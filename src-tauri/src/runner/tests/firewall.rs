use super::*;
use crate::runner::click_firewall::{ClickFirewall, Gesture, Intent};
use crate::runner::io::{ObservationPort, Reading, SkillSample};
use crate::screen::{CvError, ElementMatch, OcrFragment, OcrRegionResult};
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
    Words(&'static str),
    LiveWords(&'static str, Box<dyn FnMut() -> Reading<Screen> + Send>),
}
use DialogFrame::{LiveWords, Words};

impl ObservationPort for DialogFrame {
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        let text = match *self {
            Words(text) | LiveWords(text, _) => text,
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
            Words(_) => Ok(Screen::Unknown),
            LiveWords(_, read_screen) => read_screen(),
        }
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
        "戴冠关卡",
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
