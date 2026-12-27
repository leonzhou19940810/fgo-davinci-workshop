use super::*;
use crate::runner::clock::{Clock, VirtualClock};
use crate::runner::io::{ObservationPort, Reading, SkillSample};
use crate::screen::{ElementMatch, OcrRegionResult};
use std::collections::VecDeque;

fn row(text: &str, x: f64, y: f64, score: f64) -> OcrFragment {
    OcrFragment {
        text: text.into(),
        region: NormRect {
            x: x - 0.04,
            y: y - 0.02,
            w: 0.08,
            h: 0.04,
        },
        ocr_confidence: score,
    }
}

fn body(text: &str) -> OcrFragment {
    row(text, 0.5, 0.35, 0.85)
}

fn button(text: &str, x: f64) -> OcrFragment {
    row(text, x, 0.75, 0.90)
}

fn dialog() -> Vec<OcrFragment> {
    vec![
        body("通信连接失败"),
        button("返回标题", 0.32),
        button("重试", 0.68),
    ]
}

#[test]
fn single_and_paired_dialogs_target_only_the_retry_center() {
    for text in [
        "网络连接失败",
        "通信连接失败",
        "连接服务器失败",
        "服务器连接失败",
        "通信失败",
        "通信超时",
        "通信错误",
        "连接超时",
        "网络错误",
        "网络异常",
        "網絡連接失敗",
        "通信錯誤",
        "伺服器連線中斷",
        "服務器連接已斷開",
        "网络不佳",
        "無法連接服務器",
        "连接不到服务器",
        "網絡請重試",
        "通信請再次嘗試",
    ] {
        assert_eq!(
            network_retry_button(&[body(text), button("重 試", 0.5)]),
            Some(Point::new(0.5, 0.75)),
            "{text}"
        );
    }
    for other in ["返回标题", "回到標題", "取消", "關閉"] {
        let rows = [
            button("重試", 0.68),
            body("網絡"),
            body("連接失敗"),
            button(other, 0.32),
        ];
        assert_eq!(
            network_retry_button(&rows),
            Some(Point::new(0.68, 0.75)),
            "{other}"
        );
    }
}

#[test]
fn even_low_score_and_split_danger_words_veto_the_whole_frame() {
    for word in [
        "圣晶石",
        "令咒",
        "灵脉石",
        "苹果",
        "果实",
        "树苗",
        "ap",
        "体力",
        "行动力",
        "续关",
        "继续战斗",
        "是否继续",
        "繼續戰鬥",
        "是否繼續",
        "复活",
        "败北",
        "战败",
        "全灭",
        "撤退",
        "放弃",
        "购买",
        "消耗",
        "消费",
        "使用道具",
        "自动使用设定",
        "维护",
        "数据更新",
        "版本更新",
        "重新下载",
        "下载数据",
        "更新数据",
        "其他设备",
        "异地登录",
        "账号",
        "封禁",
        "日付",
        "日期变更",
        "日期已变更",
        "返回标题重新登录",
        "新版本",
        "維護",
        "聖晶石",
        "靈脈石",
        "續關",
        "敗北",
        "賬號",
        "帳號",
    ] {
        let mut rows = dialog();
        rows.push(row(word, 0.15, 0.86, 0.25));
        assert_eq!(network_retry_button(&rows), None, "{word}");
    }
    for (a, b, score) in [
        ("數 據", "更新", 0.0),
        ("繼續", "戰鬥", 0.25),
        ("是否繼", "續", 0.25),
    ] {
        let mut rows = dialog();
        rows.extend([row(a, 0.4, 0.2, score), row(b, 0.6, 0.2, score)]);
        assert_eq!(network_retry_button(&rows), None, "{a}{b}");
    }
}

#[test]
fn unexpected_or_ambiguous_controls_never_authorize_a_tap() {
    for label in [
        "决定",
        "使用",
        "確定",
        "确认",
        "开始",
        "開啟",
        "购买",
        "交换",
        "兌換",
        "是",
        "否",
        "继续战斗",
        "任务开始",
        "撤退",
        "其他操作",
    ] {
        assert_eq!(
            network_retry_button(&[
                body("通信失败"),
                button("重试", 0.68),
                row(label, 0.32, 0.75, 0.50)
            ]),
            None,
            "{label}"
        );
    }
    for extra in [
        button("重试", 0.32),
        button("关闭", 0.5),
        row("決定", 0.5, 0.57, 0.99),
        row("「確認」", 0.5, 0.57, 0.99),
    ] {
        let mut rows = dialog();
        rows.push(extra);
        assert_eq!(network_retry_button(&rows), None);
    }
    for invalid in [
        button("请重试", 0.5),
        button("重试？", 0.5),
        button("重试", 0.24),
        button("重试", 0.86),
        row("重试", 0.5, 0.53, 1.),
        row("重试", 0.5, 0.89, 1.),
        row("重试", 0.5, 0.75, 0.899),
    ] {
        assert_eq!(network_retry_button(&[body("通信超时"), invalid]), None);
    }
}

#[test]
fn retry_alone_or_weak_or_misplaced_network_text_is_insufficient() {
    let retry = button("重试", 0.5);
    assert!(network_retry_button(std::slice::from_ref(&retry)).is_none());
    for invalid in [
        body("操作失败"),
        body("请重试"),
        body("网络"),
        body("通信中"),
        row("通信失败", 0.5, 0.35, 0.849),
        row("通信失败", 0.5, 0.15, 1.),
        row("通信失败", 0.5, 0.63, 1.),
    ] {
        assert!(network_retry_button(&[invalid, retry.clone()]).is_none());
    }
    assert_eq!(
        network_retry_button(&[row("连接超时", 0.5, 0.6, 0.85), retry]),
        Some(Point::new(0.5, 0.75))
    );
}

#[test]
fn a_changed_screen_or_replaced_dialog_invalidates_the_ocr_target() {
    let before = [70., 195., 191.];
    assert!(same_dialog(Screen::Unknown, before, [70., 194., 192.]));
    assert!(!same_dialog(Screen::Battle, before, before));
    assert!(!same_dialog(Screen::APRecovery, before, before));
    for index in 0..3 {
        let mut after = before;
        after[index] += 40.;
        assert!(!same_dialog(Screen::Unknown, before, after));
    }
}

#[derive(Clone, Copy)]
enum Scenario {
    Persistent,
    Story,
    AfterAttack,
    RecoverAfterSix,
    LateOnce,
    LoadingOnce,
    LoadingFlicker,
    CancelDuringOcr,
    OcrError,
    SupportGone,
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Static,
    SameDialog,
    InitialDialog(Screen, Option<&'static str>),
    WrongSliderAfterOcr,
    Screen(Screen),
    OtherDialog,
    QuantityIncreased,
    ChangedToQuartz,
    BeforeSend,
    Jitter,
    LateShift,
    GradualShift,
    AfterWrite,
    DecoderDied,
    CancelBeforeInput,
    LostReceipt,
    Disconnected,
    LumaError,
}

#[derive(Default)]
struct Trace {
    probes: Vec<Duration>,
    after_ids: Vec<Option<u64>>,
    points: Vec<(u32, u32)>,
    taps: Vec<Duration>,
    recovered: bool,
}

#[derive(Clone)]
struct Device {
    scenario: Scenario,
    change: Change,
    pinned: Option<u64>,
    screens: Option<VecDeque<Screen>>,
    reward_visible: bool,
    support_button_x: Option<f64>,
    apple: Option<ApRecoveryItem>,
    captures: Option<(Arc<DialogPixels>, Arc<DialogPixels>)>,
    clock: Arc<VirtualClock>,
    start: Instant,
    cancel: Arc<AtomicBool>,
    trace: Arc<Mutex<Trace>>,
}

impl Device {
    fn new(scenario: Scenario, run: &BattleRunHandle) -> Self {
        let clock = Arc::new(VirtualClock::default());
        Self {
            scenario,
            change: Change::Static,
            pinned: None,
            screens: None,
            reward_visible: false,
            support_button_x: None,
            apple: None,
            captures: None,
            start: clock.now(),
            clock,
            cancel: run.cancel.clone(),
            trace: Arc::default(),
        }
    }
}

impl io::DialogStream for Device {
    fn read_frame(
        &mut self,
        after: Option<u64>,
        inspect: &mut dyn FnMut(&mut dyn io::DialogStream) -> Reading<()>,
    ) -> Reading<Option<u64>> {
        self.trace.lock().unwrap().after_ids.push(after);
        let id = match (after, self.change) {
            (None, _) => 10,
            (Some(10), Change::Static) => return Ok(None),
            (Some(10), _) => 11,
            (
                Some(11),
                Change::BeforeSend
                | Change::LateShift
                | Change::Jitter
                | Change::GradualShift
                | Change::AfterWrite,
            ) => 12,
            (Some(12), Change::BeforeSend | Change::Jitter | Change::AfterWrite) => 13,
            (Some(11), Change::Disconnected) => return Err("stream disconnected".into()),
            (Some(11), _) => return Ok(None),
            _ => panic!("unexpected stream query after {after:?}"),
        };
        self.pinned = Some(id);
        let result = inspect(self);
        self.pinned = None;
        result?;
        Ok(Some(id))
    }

    fn recovery_dialog(&mut self) -> Reading<(Screen, Option<String>)> {
        if let Change::InitialDialog(screen, icon) = self.change {
            return Ok((screen, icon.map(str::to_owned)));
        }
        let base = self.screen()?;
        let Some(item) = self.apple.filter(|item| {
            ap_recovery::ap_recovery_confirm_point(*item) == AP_RECOVERY_CONFIRM_LOWER
        }) else {
            return Ok((base, None));
        };
        let icon = if matches!(self.change, Change::WrongSliderAfterOcr) && self.pinned != Some(10)
        {
            "items/item_apple_bronze"
        } else {
            ap_recovery::ap_recovery_template(item).template_key
        };
        Ok((
            if base == Screen::Unknown {
                Screen::APRecovery
            } else {
                base
            },
            Some(icon.into()),
        ))
    }

    fn verify_confirmation(
        &mut self,
        mut after: u64,
        screen: Screen,
        slider: Option<&str>,
        regions: &[NormRect],
        baseline: &[f64],
    ) -> Result<u64, ConfirmFailure> {
        // Simulate the decoder publishing while the final probe is in flight.
        loop {
            if after == 11 && matches!(self.change, Change::DecoderDied) {
                return Err("decoder stopped".into());
            }
            let next = self
                .read_frame(Some(after), &mut |frame| {
                    let (current, icon) = frame.recovery_dialog()?;
                    if current != screen
                        || icon.as_deref() != slider
                        || confirmation_luma(frame, regions)?
                            .iter()
                            .zip(baseline)
                            .any(|(a, b)| (a - b).abs() > 0.25)
                    {
                        return Err("changed".into());
                    }
                    Ok(())
                })?
                .unwrap_or(after);
            if after == 11 && matches!(self.change, Change::CancelBeforeInput) {
                self.cancel.store(true, Ordering::Release);
            }
            if next != 12
                || !matches!(
                    self.change,
                    Change::BeforeSend | Change::Jitter | Change::AfterWrite
                )
            {
                return Ok(next);
            }
            after = next;
        }
    }

    fn luma(&mut self, area: NormRect) -> Reading<f64> {
        assert!(self.pinned.is_some());
        if let Some((before, after)) = &self.captures {
            let pixels = if self.pinned == Some(10) {
                before
            } else {
                after
            };
            return Ok(pixels.luma(area));
        }
        match self.change {
            Change::QuantityIncreased if self.pinned == Some(11) && area.x == 0.57 => Ok(111.),
            Change::ChangedToQuartz
                if self.pinned == Some(11) && (area.x == 0.493 || area.x == 0.26) =>
            {
                Ok(98.)
            }
            Change::OtherDialog if self.pinned == Some(11) && area.y > 0.6 => Ok(180.),
            Change::Jitter if self.pinned != Some(10) => Ok(110.001),
            Change::GradualShift if area.x == 0.493 => {
                Ok(110. + (self.pinned.unwrap() - 10) as f64 * 0.2)
            }
            Change::AfterWrite if self.pinned == Some(13) && area.y > 0.7 => Ok(109.),
            Change::LateShift if self.pinned == Some(12) && area.y > 0.7 => Ok(111.),
            Change::LumaError => Err("luma unavailable".into()),
            _ => Ok(110.),
        }
    }
}

impl ObservationPort for Device {
    fn dialog_stream(&mut self) -> Option<&mut dyn io::DialogStream> {
        Some(self)
    }

    fn screen(&mut self) -> Reading<Screen> {
        if let Some(id) = self.pinned {
            return Ok(match (id, self.change) {
                (11, Change::Screen(screen)) => screen,
                _ => Screen::Unknown,
            });
        }
        if let Some(screens) = self.screens.as_mut() {
            let Some(screen) = screens.pop_front() else {
                self.cancel.store(true, Ordering::Release);
                return Ok(Screen::Unknown);
            };
            self.reward_visible = screen == Screen::InterludeCompletion;
            return Ok(screen);
        }
        let mut trace = self.trace.lock().unwrap();
        if matches!(self.scenario, Scenario::LoadingFlicker) {
            let elapsed = self.clock.elapsed(self.start);
            assert!(elapsed <= Duration::from_secs(30), "retry budget bypassed");
            if elapsed.subsec_millis() == 500 {
                return Ok(Screen::TeamConfirm);
            }
        }
        if matches!(self.scenario, Scenario::RecoverAfterSix)
            && trace.taps.len() == 6
            && !trace.recovered
        {
            trace.recovered = true;
            return Ok(Screen::Battle);
        }
        Ok(Screen::Unknown)
    }
    fn ocr_with_min_score(&mut self, area: NormRect, min_score: f64) -> Reading<OcrRegionResult> {
        if matches!(self.scenario, Scenario::Story) && min_score == 0.30 {
            return Ok(OcrRegionResult {
                fragments: dialog(),
                full_text: String::new(),
            });
        }
        assert_eq!(min_score, 0.0);
        assert_eq!(self.pinned, Some(10), "only OCR the first frozen frame");
        if self.screens.is_some() && matches!(self.scenario, Scenario::AfterAttack) {
            // A skip becomes due while OCR is in flight.
            self.clock.sleep(POLL_INTERVAL);
        }
        assert!(
            area.x <= 0.14 && area.y <= 0.16 && area.x + area.w >= 0.86 && area.y + area.h >= 0.88
        );
        let elapsed = self.clock.elapsed(self.start);
        let mut trace = self.trace.lock().unwrap();
        trace.probes.push(elapsed);
        let visible = match self.scenario {
            Scenario::OcrError => return Err("temporary OCR failure".into()),
            Scenario::CancelDuringOcr => {
                self.cancel.store(true, Ordering::Release);
                true
            }
            Scenario::LateOnce => trace.taps.is_empty() && elapsed >= Duration::from_secs(24),
            Scenario::LoadingOnce => trace.taps.is_empty(),
            Scenario::Persistent
            | Scenario::LoadingFlicker
            | Scenario::Story
            | Scenario::AfterAttack
            | Scenario::SupportGone
            | Scenario::RecoverAfterSix => true,
        };
        Ok(OcrRegionResult {
            fragments: if let Some(item) = self.apple {
                self.clock.sleep(Duration::from_secs(3));
                let text = match item {
                    ApRecoveryItem::Gold => "消耗1个黄金果实，回复行动力，是否执行？决定",
                    ApRecoveryItem::Silver => {
                        "白银果实的消耗数：1个，是否执行消耗白银果实来回复行动力？决定"
                    }
                    ApRecoveryItem::Bronze => {
                        "青铜果实的消耗数：1个，是否执行消耗青铜果实来回复行动力？决定"
                    }
                    ApRecoveryItem::Copper => {
                        "赤铜果实的消耗数：2个，是否执行消耗赤铜果实来回复行动力？決定"
                    }
                    _ => unreachable!(),
                };
                vec![body(text)]
            } else if let Some(x) = self.support_button_x {
                vec![body("助战信息已更新"), button("确认", x)]
            } else if matches!(self.scenario, Scenario::SupportGone) {
                support_gone::real_notice()
            } else if visible {
                dialog()
            } else {
                vec![]
            },
            full_text: String::new(),
        })
    }
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        assert!(self.pinned.is_none(), "retry must not request a second OCR");
        if area.x == 0.0 && area.y == 0.86 {
            // No download is shown beside the progress bar's place.
            return Ok(OcrRegionResult {
                fragments: vec![],
                full_text: String::new(),
            });
        }
        if self.screens.is_some() || (matches!(self.scenario, Scenario::Story) && area.x > 0.90) {
            return Ok(OcrRegionResult {
                fragments: vec![],
                full_text: String::new(),
            });
        }
        panic!("retry must not read a second OCR frame")
    }
    fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
        if self.screens.is_some() && screen == "InterludeCompletion" {
            return Ok(ElementMatch {
                found: self.reward_visible && matches!(name, "reward_continue" | "reward_title"),
                score: 1.,
                x: 0.5,
                y: 0.90,
                region: None,
            });
        }
        assert!(matches!(
            (screen, name),
            ("Battle", "attack_button")
                | ("InterludeStory", "dialogue")
                | ("Enhancement", "terminalMenu")
        ));
        Ok(ElementMatch {
            found: false,
            score: 0.,
            x: 0.,
            y: 0.,
            region: None,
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

impl TouchBackend for Device {
    fn name(&self) -> &'static str {
        "network-retry-test"
    }
    fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
        if let Some(item) = self.apple {
            assert_eq!(
                (x, y),
                ap_recovery::ap_recovery_confirm_point(item).to_physical(
                    self.captures.as_ref().map_or(1920, |(p, _)| p.width as u32),
                    self.captures
                        .as_ref()
                        .map_or(1080, |(p, _)| p.height as u32),
                )
            );
        } else if matches!(self.scenario, Scenario::SupportGone) {
            assert_eq!((x, y), Point::new(0.4995, 0.783).to_physical(1920, 1080));
        } else if self.screens.is_none() {
            assert_eq!(
                (x, y),
                Point::new(self.support_button_x.unwrap_or(0.68), 0.75).to_physical(1920, 1080)
            );
        }
        let mut trace = self.trace.lock().unwrap();
        trace.points.push((x, y));
        trace.taps.push(self.clock.elapsed(self.start));
        if matches!(self.change, Change::LostReceipt) {
            return Err("lost receipt".into());
        }
        Ok(())
    }
    fn swipe(&mut self, from: (u32, u32), to: (u32, u32), ms: u32) -> Result<(), String> {
        assert_eq!(ms, 350);
        self.trace.lock().unwrap().points.extend([from, to]);
        Ok(())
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

fn run_scenario(
    scenario: Scenario,
    server: Server,
    loading: bool,
) -> (RunnerState, Trace, Duration) {
    run_prepared(scenario, server, loading, |_| {})
}

fn run_prepared(
    scenario: Scenario,
    server: Server,
    loading: bool,
    prepare: impl FnOnce(&mut Runner),
) -> (RunnerState, Trace, Duration) {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.unknown_screen_timeout_count = 50; // 25 seconds, 90 during entry
    if matches!(scenario, Scenario::Story) {
        config.chapter_clear = true;
        config.story_clear = true;
    }
    let device = Device::new(scenario, &run);
    let start = device.start;
    let clock = device.clock.clone();
    let trace = device.trace.clone();
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        clock.clone(),
        Box::new(device.clone()),
        Box::new(device),
    );
    runner.server = server;
    if matches!(scenario, Scenario::AfterAttack) {
        runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        runner.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted { at: start });
    }
    if loading {
        runner.transition_battle_flow(BattleFlowEvent::QuestStartTapped {
            source: BattleLoadSource::TeamConfirm,
            at: start,
        });
    }
    prepare(&mut runner);
    runner.run();
    let state = run.state.lock().unwrap().clone();
    let observations = Arc::into_inner(trace).unwrap().into_inner().unwrap();
    (state, observations, clock.elapsed(start))
}

#[test]
fn unknown_retry_renews_timeout_but_ocr_errors_do_not() {
    let (state, trace, elapsed) = run_scenario(Scenario::LateOnce, Server::Cn, false);
    assert!(
        matches!(state, RunnerState::Error { message } if message.contains("无法识别当前画面"))
    );
    assert_eq!(trace.probes[0], POLL_INTERVAL);
    assert_eq!(trace.taps, [Duration::from_millis(24500)]);
    assert_eq!(elapsed, Duration::from_secs(50));
    let (state, trace, elapsed) = run_scenario(Scenario::OcrError, Server::Cn, false);
    assert!(
        matches!(state, RunnerState::Error { message } if message.contains("无法识别当前画面"))
    );
    assert!(trace.taps.is_empty());
    assert_eq!(elapsed, Duration::from_secs(25));
}

#[test]
fn seventh_detection_fails_only_after_all_six_cooldowns() {
    for (scenario, loading) in [
        (Scenario::Persistent, false),
        (Scenario::Persistent, true),
        (Scenario::LoadingFlicker, true),
    ] {
        let (state, trace, elapsed) = run_scenario(scenario, Server::Cn, loading);
        let first = if loading {
            Duration::from_secs(3)
        } else {
            POLL_INTERVAL
        };
        assert_eq!(
            trace.taps,
            [0, 3, 6, 9, 14, 19].map(|s| first + Duration::from_secs(s))
        );
        assert_eq!(trace.probes.len(), 7);
        assert_eq!(elapsed, first + Duration::from_secs(24));
        assert_eq!(
            state,
            RunnerState::Error {
                message: "连续检测到网络连接失败弹窗（已自动重试 6 次仍未恢复），请检查网络后继续"
                    .into(),
            }
        );
    }
}

#[test]
fn network_dialog_takes_priority_over_animation_skips_after_attack() {
    let (_, trace, _) = run_scenario(Scenario::AfterAttack, Server::Cn, false);
    // Device::tap rejects every other coordinate, including the skip area.
    assert_eq!(trace.taps.len(), 6);
    assert_eq!(trace.probes.len(), 7);
}

#[test]
fn story_clear_waits_for_network_without_dismissing_or_advancing() {
    for loading in [false, true] {
        let (state, trace, _) = run_scenario(Scenario::Story, Server::Cn, loading);
        assert_eq!(trace.taps.len(), 6);
        assert_eq!(trace.probes.len(), 7);
        assert!(
            matches!(state, RunnerState::Error { message } if message.contains("请检查网络后继续"))
        );
    }
}

#[test]
fn a_normal_battle_screen_immediately_restores_all_six_attempts() {
    for loading in [false, true] {
        let (_, trace, _) = run_scenario(Scenario::RecoverAfterSix, Server::Cn, loading);
        assert_eq!(trace.taps.len(), 12);
        assert!(trace.taps[6] - trace.taps[5] < Duration::from_secs(3));
    }
}

#[test]
fn loading_waits_three_seconds_and_restarts_its_own_deadline() {
    let (state, trace, elapsed) = run_scenario(Scenario::LoadingOnce, Server::Cn, true);
    assert_eq!(trace.probes[0], Duration::from_secs(3));
    assert_eq!(trace.taps, [Duration::from_secs(3)]);
    assert_eq!(elapsed, Duration::from_secs(183));
    assert_eq!(
        state,
        RunnerState::Error {
            message: "等待进入战斗超时".into()
        }
    );
}

#[test]
fn cancellation_during_ocr_and_non_cn_servers_never_tap() {
    for loading in [false, true] {
        let (state, trace, _) = run_scenario(Scenario::CancelDuringOcr, Server::Cn, loading);
        assert_eq!(state, RunnerState::Idle);
        assert_eq!(trace.probes.len(), 1);
        assert!(trace.taps.is_empty());
        for server in [Server::Jp, Server::Tw] {
            let (_, trace, _) = run_scenario(Scenario::Persistent, server, loading);
            assert!(trace.probes.is_empty() && trace.taps.is_empty());
        }
    }
}

#[test]
fn dispatch_requires_a_live_head_matching_the_last_verified_frame() {
    use NetworkRetryAction::*;
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let config = RunConfig::from_project(&project);
    for (change, expected) in [
        (Change::Static, Tapped),
        (Change::SameDialog, Tapped),
        (Change::Screen(Screen::Battle), Reobserve),
        (Change::Screen(Screen::TeamConfirm), Reobserve),
        (Change::Screen(Screen::APRecovery), Reobserve),
        (Change::OtherDialog, Reobserve),
        (Change::LumaError, Reobserve),
        (Change::BeforeSend, Reobserve),
        (Change::Disconnected, Reobserve),
    ] {
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
        let mut device = Device::new(Scenario::Persistent, &run);
        device.change = change;
        let mut firewall =
            ClickFirewall::new(Box::new(device.clone()), (1920, 1080), Server::Cn, &config);
        firewall.observe(Screen::Unknown);
        let action = firewall
            .try_network_retry(&mut device, &run.cancel, false)
            .unwrap();
        assert_eq!(action, expected, "{change:?}");
        let trace = device.trace.lock().unwrap();
        assert_eq!(trace.probes.len(), 1);
        assert_eq!(trace.taps.len(), usize::from(expected == Tapped));
        match change {
            Change::Static => assert_eq!(trace.after_ids, [None, Some(10)]),
            Change::SameDialog | Change::BeforeSend | Change::Disconnected => {
                assert_eq!(trace.after_ids, [None, Some(10), Some(11)])
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Route {
    Animation,
    Results,
    RankUp,
    Chapter,
}

fn run_scripted(route: Route, change: Change, recover: bool) -> (u32, Trace) {
    use Screen::*;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    let mut device = Device::new(Scenario::Persistent, &run);
    device.change = change;
    let mut screens = VecDeque::new();
    match route {
        Route::Animation => device.scenario = Scenario::AfterAttack,
        Route::RankUp => {
            config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
            screens.push_back(BattleResultContinue);
        }
        Route::Results | Route::Chapter => {
            config.chapter_clear = matches!(route, Route::Chapter);
            config.max_mission_runs = Some(1);
            // The EXP handler observes the transition immediately after its tap.
            screens.extend([BattleResultExp, Unknown]);
        }
    }
    screens.extend([Unknown, Unknown]);
    if recover {
        screens.extend([Unknown, InterludeCompletion]);
    }
    device.screens = Some(screens);
    let trace = device.trace.clone();
    let start = device.start;
    let mut runner = Runner::offline(
        config,
        vec![],
        &run,
        device.clock.clone(),
        Box::new(device.clone()),
        Box::new(device),
    );
    if let Some(runtime) = runner.rank_up_quest.as_mut() {
        runtime.phase = RankUpQuestPhase::InQuest;
    }
    if matches!(route, Route::Animation) {
        runner.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        runner.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted { at: start });
    }
    runner.run_loop(&mut SupportSearchTrace::default()).unwrap();
    let count = runner.completed_mission_runs;
    drop(runner);
    (count, Arc::into_inner(trace).unwrap().into_inner().unwrap())
}

fn physical(point: Point) -> (u32, u32) {
    point.to_physical(1920, 1080)
}

#[test]
fn stale_candidates_discard_the_whole_poll_including_all_fallback_taps() {
    for change in [
        Change::Screen(Screen::Battle),
        Change::Screen(Screen::TeamConfirm),
        Change::Screen(Screen::APRecovery),
        Change::BeforeSend,
        Change::Disconnected,
    ] {
        for route in [Route::Animation, Route::Results, Route::RankUp] {
            let (_, trace) = run_scripted(route, change, false);
            assert_eq!(trace.probes.len(), 1, "{route:?} {change:?}");
            // Results can skip on the first Unknown. The second one saw a
            // stale dialog, so neither a retry nor another skip is allowed.
            let expected = match route {
                Route::Animation => vec![],
                Route::Results => vec![BATTLE_RESULT_EXP_NEXT, BATTLE_RESULT_POPUP_SKIP],
                Route::RankUp => vec![BATTLE_RESULT_CONTINUE_STOP, BATTLE_RESULT_POPUP_SKIP],
                Route::Chapter => unreachable!(),
            };
            assert_eq!(
                trace.points,
                expected.into_iter().map(physical).collect::<Vec<_>>(),
                "{route:?} {change:?}"
            );
            assert!(trace.taps.iter().all(|&at| at < trace.probes[0]));
        }
    }
}

#[test]
fn reward_during_cooldown_is_accepted_once_without_extra_skips() {
    for route in [Route::RankUp, Route::Chapter] {
        let (completed, trace) = run_scripted(route, Change::SameDialog, true);
        assert_eq!(completed, 1, "{route:?}");
        assert_eq!(trace.probes.len(), 1);
        let mut expected = match route {
            Route::RankUp => vec![BATTLE_RESULT_CONTINUE_STOP, BATTLE_RESULT_POPUP_SKIP],
            Route::Chapter => vec![BATTLE_RESULT_EXP_NEXT],
            _ => unreachable!(),
        };
        expected.extend([Point::new(0.68, 0.75), Point::new(0.5, 0.90)]);
        assert_eq!(
            trace.points,
            expected.into_iter().map(physical).collect::<Vec<_>>(),
            "{route:?}"
        );
        assert!(
            trace.taps.last().unwrap().saturating_sub(trace.probes[0]) < Duration::from_secs(3)
        );
    }
}

#[test]
fn support_notice_rechecks_before_tapping_and_stops_at_five() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut device = Device::new(Scenario::Persistent, &run);
    device.support_button_x = Some(0.68);
    let mut blocked = Runner::offline(
        RunConfig::from_project(&project),
        vec![],
        &run,
        device.clock.clone(),
        Box::new(device.clone()),
        Box::new(device.clone()),
    );
    blocked.server = Server::Cn;
    blocked.touch.observe(Screen::Unknown);
    assert_eq!(
        blocked
            .handle_support_unavailable(Screen::Unknown, Screen::SupportSelect, 2, &mut 0)
            .unwrap(),
        NetworkRetryAction::NoMatch
    );
    assert!(device.trace.lock().unwrap().taps.is_empty());
    device.support_button_x = Some(0.50);
    let trace = device.trace.clone();
    let mut runner = Runner::offline(
        RunConfig::from_project(&project),
        vec![],
        &run,
        device.clock.clone(),
        Box::new(device.clone()),
        Box::new(device),
    );
    runner.server = Server::Cn;
    runner.touch.observe(Screen::Unknown);
    let mut count = 0;
    for _ in 0..5 {
        runner.support_selected = true;
        runner.support_selected_at = Some(Instant::now());
        runner.support_scroll_count = 3;
        assert_eq!(
            runner
                .handle_support_unavailable(Screen::Unknown, Screen::SupportSelect, 2, &mut count)
                .unwrap(),
            NetworkRetryAction::Tapped
        );
        assert!(!runner.support_selected && runner.support_selected_at.is_none());
        assert_eq!(runner.support_scroll_count, 0);
    }
    assert!(runner
        .handle_support_unavailable(Screen::Unknown, Screen::SupportSelect, 2, &mut count)
        .is_err());
    assert_eq!(trace.lock().unwrap().taps.len(), 5);
}

/// 2026-12-27 10:03: the team page had been open since the day before. The run
/// looked at this notice for 90 seconds and then reported a loading timeout.
#[test]
fn an_expired_support_is_closed_once_and_never_waits_for_the_battle() {
    for loading in [false, true] {
        let (state, trace, elapsed) =
            run_prepared(Scenario::SupportGone, Server::Cn, loading, |r| {
                r.support_selected = true;
            });
        assert_eq!(trace.taps.len(), 1, "{loading}");
        assert!(elapsed < Duration::from_secs(6), "{loading} {elapsed:?}");
        assert!(
            matches!(&state, RunnerState::Error { message }
                if message.contains("助战已失效") && message.contains("重新进入关卡")),
            "{state:?}"
        );
        let (_, trace, _) = run_prepared(Scenario::SupportGone, Server::Jp, loading, |r| {
            r.support_selected = true;
        });
        assert!(trace.taps.is_empty());
    }
}

#[test]
fn an_expired_support_hands_a_bound_task_back_instead_of_failing() {
    for stop in [false, true] {
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.maintenance_id = Some("task".into());
        let device = Device::new(Scenario::SupportGone, &run);
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            device.clock.clone(),
            Box::new(device.clone()),
            Box::new(device),
        );
        runner.server = Server::Cn;
        runner.set_bond_route(Some(
            serde_json::from_value(serde_json::json!({
                "questId": 701, "ap": 40, "title": "测试", "token": "bound", "ember": false,
                "serial": "sim", "enteredAt": 1
            }))
            .unwrap(),
        ));
        run.stop_after_current.store(stop, Ordering::Relaxed);
        runner.touch.observe(Screen::Unknown);
        assert_eq!(
            runner.handle_support_gone(Screen::Unknown, &mut None).unwrap(),
            NetworkRetryAction::Tapped
        );
        let state = run.state.lock().unwrap().clone();
        assert_eq!(state == RunnerState::Finished, !stop, "{state:?}");
    }
}

/// 2026-12-27 08:53, v0.40.8: a slow PC was still showing the loading tip and
/// the raid opening 52 seconds after the support had been picked.
#[test]
fn a_battle_entered_from_the_support_page_gets_the_full_loading_time() {
    for (selected, seconds) in [(false, 25), (true, 180)] {
        let (state, _, elapsed) = run_prepared(Scenario::OcrError, Server::Cn, false, |r| {
            r.support_selected = selected;
        });
        assert!(matches!(state, RunnerState::Error { .. }));
        assert_eq!(elapsed, Duration::from_secs(seconds), "{selected}");
    }
}

#[test]
fn apple_luma_excludes_background_inventory_but_keeps_the_quote_digits() {
    let inventory = row("123", 0.5, 0.12, 0.99);
    let cost = row("1", 0.456, 0.3, 0.99);
    for point in [AP_RECOVERY_CONFIRM_UPPER, AP_RECOVERY_CONFIRM_LOWER] {
        let fixed = confirmation_regions(&[], point);
        let regions = confirmation_regions(&[inventory.clone(), cost.clone()], point);
        assert_eq!(regions.len(), fixed.len() + 1);
        assert_eq!(regions.last().unwrap().x, cost.region.x);
    }
}

#[test]
fn apple_confirmation_rechecks_item_quantity_and_post_reservation_head() {
    use ApRecoveryItem::*;
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    for (item, change, expected_reservation, tapped) in [
        (Silver, Change::QuantityIncreased, false, false),
        (
            Silver,
            Change::InitialDialog(Screen::Battle, Some("items/item_apple_silver")),
            false,
            false,
        ),
        (
            Silver,
            Change::InitialDialog(Screen::APRecovery, None),
            false,
            false,
        ),
        (
            Silver,
            Change::InitialDialog(Screen::APRecovery, Some("items/item_apple_bronze")),
            false,
            false,
        ),
        (
            Gold,
            Change::InitialDialog(Screen::APRecovery, Some("items/item_apple_silver")),
            false,
            false,
        ),
        (Silver, Change::WrongSliderAfterOcr, false, false),
        (Bronze, Change::Screen(Screen::Battle), false, false),
        (Gold, Change::ChangedToQuartz, false, false),
        (Silver, Change::ChangedToQuartz, false, false),
        (Gold, Change::Screen(Screen::Battle), false, false),
        (Gold, Change::OtherDialog, false, false),
        (Gold, Change::LateShift, true, false),
        (Gold, Change::GradualShift, true, false),
        (Gold, Change::AfterWrite, true, false),
        (Gold, Change::DecoderDied, true, false),
        (Gold, Change::CancelBeforeInput, true, false),
        (Gold, Change::LostReceipt, true, true),
        (Gold, Change::BeforeSend, true, true),
        (Gold, Change::Jitter, true, true),
        (Gold, Change::Disconnected, true, false),
        (Gold, Change::Static, true, true),
        (Silver, Change::SameDialog, true, true),
    ] {
        let mut config = RunConfig::from_project(&project);
        config.story_clear = true;
        config.story_push_allow_apple_recovery = true;
        config.ap_recovery_items = vec![item, Rainbow];
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
        let mut device = Device::new(Scenario::Persistent, &run);
        device.change = change;
        device.apple = Some(item);
        let mut firewall =
            ClickFirewall::new(Box::new(device.clone()), (1920, 1080), Server::Cn, &config);
        firewall.observe(Screen::APRecovery);
        let mut reserved = false;
        let mut committed = false;
        let trace = device.trace.clone();
        let result = firewall.dispatch_checked(
            &mut device,
            &run.cancel,
            None,
            Gesture::Tap(ap_recovery::ap_recovery_confirm_point(item)),
            Intent::ConfirmRecovery(item, Some(1)),
            |spend, submit| {
                assert_eq!((spend.item, spend.quantity), (item, 1));
                assert_eq!(trace.lock().unwrap().after_ids.len(), 2);
                assert!(!reserved);
                reserved = true;
                submit()?;
                assert!(
                    trace.lock().unwrap().taps.is_empty(),
                    "transport ran under the journal lock"
                );
                committed = true;
                Ok(())
            },
        );
        assert_eq!(reserved, expected_reservation, "{change:?}");
        assert_eq!(committed, tapped, "{change:?}");
        if matches!(change, Change::LostReceipt) {
            assert_eq!(
                result.unwrap_err(),
                ConfirmFailure::Rejected("lost receipt".into())
            );
        } else if tapped {
            assert!(result.unwrap().is_some());
        } else {
            let expected = if matches!(change, Change::CancelBeforeInput) {
                "操作已取消"
            } else {
                STALE_CONFIRM
            };
            assert_eq!(
                result.unwrap_err(),
                ConfirmFailure::Rejected(expected.into())
            );
        }
        let trace = trace.lock().unwrap();
        assert_eq!(trace.taps.len(), usize::from(tapped));
        assert_eq!(trace.probes.len(), 1);
        assert!(trace.after_ids.len() <= 4);
    }
}

// Use the actual CN pixels for the firewall's independent region checks.
// The Python fixture tests exercise the classifier and its template keys.
struct DialogPixels {
    width: usize,
    height: usize,
    gray: Vec<u8>,
}

impl DialogPixels {
    fn load(name: &str, width: usize) -> Arc<Self> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../sidecar/cv-code/tests/test_data/screenshots")
            .join(name);
        let mut decoder = png::Decoder::new(std::fs::File::open(path).unwrap())
            .read_info()
            .unwrap();
        let mut data = vec![0; decoder.output_buffer_size()];
        let info = decoder.next_frame(&mut data).unwrap();
        let channels = info.color_type.samples();
        assert!(matches!(channels, 3 | 4));
        let height = width * 9 / 16;
        let mut gray = Vec::with_capacity(width * height);
        for y in 0..height {
            let sy = y * info.height as usize / height;
            for x in 0..width {
                let sx = x * info.width as usize / width;
                let i = (sy * info.width as usize + sx) * channels;
                gray.push(
                    ((299 * u32::from(data[i])
                        + 587 * u32::from(data[i + 1])
                        + 114 * u32::from(data[i + 2])
                        + 500)
                        / 1000) as u8,
                );
            }
        }
        Arc::new(Self {
            width,
            height,
            gray,
        })
    }

    fn luma(&self, area: NormRect) -> f64 {
        let x = (area.x * self.width as f64).round() as usize;
        let y = (area.y * self.height as f64).round() as usize;
        let w = ((area.w * self.width as f64).round() as usize).max(1);
        let h = ((area.h * self.height as f64).round() as usize).max(1);
        let mut sum = 0u64;
        for row in y..y + h {
            let start = row * self.width + x;
            sum += self.gray[start..start + w]
                .iter()
                .copied()
                .map(u64::from)
                .sum::<u64>();
        }
        sum as f64 / (w * h) as f64
    }
}

#[test]
fn apple_slider_real_cn_frames_reject_battle_quartz_and_other_fruit_at_both_sizes() {
    use ApRecoveryItem::*;
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.ap_recovery_items = vec![Gold, Silver, Bronze, Copper];
    for width in [1920, 1280] {
        let captures = [
            ("ap_recovery_cn_silver_dialog.png", Some(Silver)),
            ("ap_recovery_cn_bronze_dialog.png", Some(Bronze)),
            ("ap_recovery_cn_copper_dialog.png", Some(Copper)),
            ("ap_recovery_cn_gold_dialog.png", Some(Gold)),
            ("ap_recovery_cn_saint_quartz_dialog.png", None),
            ("battle_scene_cn.png", None),
        ]
        .map(|(name, item)| (DialogPixels::load(name, width), item));
        for (before, requested) in &captures {
            let Some(item) = *requested else { continue };
            for (after, actual) in &captures {
                let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
                let mut device = Device::new(Scenario::Persistent, &run);
                device.apple = Some(item);
                device.change = Change::SameDialog;
                // Even if the classifier still reports the authorized item,
                // a changed foreground or real battle must veto dispatch.
                device.captures = Some((before.clone(), after.clone()));
                let mut firewall = ClickFirewall::new(
                    Box::new(device.clone()),
                    (width as u32, before.height as u32),
                    Server::Cn,
                    &config,
                );
                firewall.observe(Screen::APRecovery);
                let result = firewall.dispatch(
                    &mut device,
                    &run.cancel,
                    Gesture::Tap(ap_recovery::ap_recovery_confirm_point(item)),
                    Intent::ConfirmRecovery(item, Some(2)),
                );
                let expected = *actual == Some(item);
                assert_eq!(
                    result.is_ok(),
                    expected,
                    "{width}: {item:?} -> {actual:?}: {result:?}"
                );
                assert_eq!(
                    device.trace.lock().unwrap().taps.len(),
                    usize::from(expected)
                );
                if expected {
                    assert_eq!(
                        result.unwrap().unwrap().quantity,
                        if item == Copper { 2 } else { 1 }
                    );
                }
            }
        }
    }
}

#[test]
fn ap_recovery_swipes_recheck_live_screen_after_settle_and_never_swipe_underneath() {
    let mut project =
        crate::commands::projects::new_project("order".into(), false, Default::default());
    project.ap_recovery_items = vec![ApRecoveryItem::Copper, ApRecoveryItem::Silver];
    let config = RunConfig::from_project(&project);
    for changed in [Screen::SupportSelect, Screen::Battle, Screen::Unknown] {
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut device = Device::new(Scenario::Persistent, &run);
        device.screens = Some([changed, Screen::APRecovery, changed, Screen::APRecovery].into());
        let mut firewall =
            ClickFirewall::new(Box::new(device.clone()), (1920, 1080), Server::Cn, &config);
        firewall.observe(Screen::APRecovery);
        let down = || Gesture::Swipe(AP_RECOVERY_SCROLL_FROM, AP_RECOVERY_SCROLL_TO, 350, None);
        let up = || Gesture::Swipe(AP_RECOVERY_SCROLL_TO, AP_RECOVERY_SCROLL_FROM, 350, None);
        let mut send = |device: &mut Device, gesture| {
            firewall.dispatch(device, &run.cancel, gesture, Intent::Recovery(None))
        };
        assert_eq!(send(&mut device, down()).unwrap_err(), STALE_RECOVERY_LIST);
        assert!(device.trace.lock().unwrap().points.is_empty());
        send(&mut device, down()).unwrap();
        device.clock.sleep(Duration::from_millis(500));
        let before = device.trace.lock().unwrap().points.clone();
        assert_eq!(before.len(), 2);
        assert_eq!(send(&mut device, up()).unwrap_err(), STALE_RECOVERY_LIST);
        assert_eq!(device.trace.lock().unwrap().points, before);
        send(&mut device, up()).unwrap();
        assert_eq!(device.trace.lock().unwrap().points.len(), 4);
    }
}

#[test]
fn ap_recovery_reverse_swipe_requires_exact_gesture_intent_and_screen() {
    let project = crate::commands::projects::new_project("order".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.ap_recovery_items = vec![ApRecoveryItem::Copper, ApRecoveryItem::Silver];
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut device = Device::new(Scenario::Persistent, &run);
    let mut firewall =
        ClickFirewall::new(Box::new(device.clone()), (1920, 1080), Server::Cn, &config);
    let back = Gesture::Swipe(AP_RECOVERY_SCROLL_TO, AP_RECOVERY_SCROLL_FROM, 350, None);
    let check = |fw: &ClickFirewall, d: &mut Device, intent, gesture: &Gesture| {
        fw.check(d, intent, gesture, Some(&[])).is_ok()
    };
    assert!(!check(
        &firewall,
        &mut device,
        Intent::Recovery(None),
        &back
    ));
    firewall.observe(Screen::APRecovery);
    assert!(check(&firewall, &mut device, Intent::Recovery(None), &back));
    assert!(!check(&firewall, &mut device, Intent::Ordinary, &back));
    for bad in [
        Gesture::Swipe(AP_RECOVERY_SCROLL_TO, AP_RECOVERY_SCROLL_FROM, 351, None),
        Gesture::Swipe(AP_RECOVERY_SCROLL_TO, Point::new(0.4, 0.4), 350, None),
    ] {
        assert!(!check(&firewall, &mut device, Intent::Recovery(None), &bad));
    }
    firewall.observe(Screen::Unknown);
    assert!(!check(
        &firewall,
        &mut device,
        Intent::Recovery(None),
        &back
    ));
    assert!(!check(&firewall, &mut device, Intent::Ordinary, &back));
}
