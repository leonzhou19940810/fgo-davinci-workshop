use super::*;
use std::collections::VecDeque;

const MENU: Point = Point::new(0.922, 0.897);
const SUMMON: Point = Point::new(0.495, 0.890);
const FREE: Point = Point::new(0.50, 0.7155);
const DECIDE: Point = Point::new(0.6535, 0.783);
const CLOSE: Point = Point::new(0.085, 0.0565);
const DISMISS: Point = Point::new(0.345, 0.7835);

fn label(text: &str, point: Point, score: f64) -> Label {
    OcrFragment {
        text: text.to_owned(),
        region: cn_nav::rect(point.x - 0.02, point.y - 0.01, 0.04, 0.02),
        ocr_confidence: score,
    }
    .into()
}

fn row(text: &str, x: f64, y: f64) -> Label {
    label(text, Point::new(x, y), 0.998)
}

fn terminal() -> Frame {
    Frame {
        menu: Some(MENU),
        ..Frame::default()
    }
}

fn menu() -> Frame {
    Frame {
        rows: vec![
            row("终端", 0.12, 0.89),
            row("编队", 0.25, 0.89),
            row("强化", 0.37, 0.89),
            label("召唤", SUMMON, 0.992),
            row("商店", 0.62, 0.89),
            row("好友", 0.75, 0.89),
            row("个人空间", 0.88, 0.89),
        ],
        ..Frame::default()
    }
}

fn shell(mut rows: Vec<Label>) -> Frame {
    rows.extend([row("灵基召唤", 0.88, 0.05), label("关闭", CLOSE, 0.9999)]);
    Frame {
        rows,
        shell: true,
        menu: None,
    }
}

fn quartz() -> Frame {
    shell(vec![
        row("圣晶石召唤", 0.5, 0.49),
        row("限时卡池", 0.5, 0.37),
        row("11连召唤", 0.6, 0.6),
        row("召唤×1次", 0.26, 0.7),
        row("召唤×11次", 0.7, 0.7),
        row("消耗付费圣晶石1", 0.26, 0.8),
        row("消耗呼符1", 0.5, 0.8),
        row("消耗圣晶石30", 0.7, 0.8),
        row("友情点召唤", 0.49, 0.86),
    ])
}

fn friend(subtitle: &str, available: bool) -> Frame {
    let mut rows = vec![row("友情点召唤", 0.5, 0.535)];
    if !subtitle.is_empty() {
        rows.push(row(subtitle, 0.5, 0.39));
    }
    if available {
        rows.extend([
            label("免费召唤10次", FREE, 0.996),
            row("消耗友情点", 0.475, 0.81),
        ]);
    } else {
        rows.extend([
            row("召唤×1次", 0.26, 0.71),
            row("召唤×10次", 0.50, 0.71),
            row("召唤x100", 0.74, 0.71),
            row("消耗友情点 200", 0.26, 0.81),
            row("消耗友情点2,000", 0.5, 0.81),
            row("消耗友情点 20,000", 0.74, 0.81),
        ]);
    }
    shell(rows)
}

fn dialog() -> Frame {
    Frame {
        rows: vec![
            row("每日可免费召唤1次。", 0.5, 0.32),
            label("是否开始召唤？", Point::new(0.5, 0.45), 0.962),
            row("AM0：00过后，将可以再次免费召唤。", 0.5, 0.53),
            row("自动变还设定", 0.5, 0.63),
            label("关闭", DISMISS, 0.999),
            label("决定", DECIDE, 0.765),
        ],
        ..Frame::default()
    }
}

fn result() -> Frame {
    Frame {
        rows: vec![
            label("关闭", CLOSE, 0.999),
            row("持有从者", 0.5, 0.64),
            row("编队", 0.15, 0.90),
            row("强化", 0.30, 0.90),
            row("继续进行100次召唤", 0.56, 0.90),
            row("变还", 0.82, 0.90),
        ],
        ..Frame::default()
    }
}

#[test]
fn carousel_cannot_establish_or_veto_a_main_banner() {
    assert_eq!(
        classify_banner(&quartz().rows),
        Ok(Banner::NonFriendPointBanner)
    );
    let mut free = friend("", true);
    free.rows.push(row("消耗付费圣晶石1", 0.5, 0.86));
    assert_eq!(classify_banner(&free.rows), Ok(Banner::FreeAvailable(FREE)));
    free.rows[0].center.y = 0.86;
    assert!(classify_banner(&free.rows).is_err());
    assert!(classify_banner(&[row("友情点召唤", 0.5, 0.90)]).is_err());
}

#[test]
fn permanent_and_event_banners_accept_missing_zero_and_identify_paid_only_layout() {
    for subtitle in ["", "限时", "复刻", "联动活动", "限時復刻"] {
        let mut free = friend(subtitle, true);
        assert_eq!(classify_banner(&free.rows), Ok(Banner::FreeAvailable(FREE)));
        free.rows.push(row("０", 0.57, 0.80));
        free.rows[0] = row("友情點召喚", 0.5, 0.53);
        free.rows[1 + usize::from(!subtitle.is_empty())] = label("免費召喚１０次", FREE, 0.996);
        assert_eq!(classify_banner(&free.rows), Ok(Banner::FreeAvailable(FREE)));
        assert_eq!(
            classify_banner(&friend(subtitle, false).rows),
            Ok(Banner::AlreadyUsed)
        );
    }
}

#[test]
fn low_confidence_danger_vetoes_free_and_confirmation_even_outside_button_or_cost() {
    for danger in [
        "圣晶石",
        "聖晶石",
        "呼符",
        "付费",
        "有偿",
        "故事召唤",
        "剧情召唤",
        "劇情召喚",
        "限定卡池",
        "限时卡池",
        "确定召唤",
        "11连",
        "１１連召喚",
        "召唤×11",
        "召唤x11",
        "召唤Ｘ１１",
        "召唤11",
        "200",
        "2000",
        "2,000",
        "２０，０００",
        "购买",
        "苹果",
        "令咒",
        "维护",
        "通信错误",
    ] {
        let low = label(danger, Point::new(0.17, 0.24), 0.20);
        let mut banner = friend("限时", true);
        banner.rows.push(low.clone());
        assert!(classify_banner(&banner.rows).is_err(), "{danger}");
        let mut popup = dialog();
        popup.rows.push(low);
        assert!(confirmation(&popup.rows).is_err(), "{danger}");

        let mut main_replay = Replay::new([page(banner)]);
        assert!(run(&mut main_replay).is_err(), "{danger}");
        main_replay.check_taps(&[]);
        let mut dialog_replay =
            Replay::new([page(friend("复刻", true)), (View::Confirmation, popup)]);
        assert!(run(&mut dialog_replay).is_err(), "{danger}");
        // Only the initial free button was tapped, before the veto arrived.
        dialog_replay.check_taps(&[FREE]);
    }
    let mut popup = dialog();
    popup.rows.push(label("消耗", Point::new(0.80, 0.89), 0.0));
    assert!(confirmation(&popup.rows).is_err());
    let mut page = friend("", true);
    page.rows
        .extend([row("圣", 0.31, 0.33), row("晶石", 0.36, 0.33)]);
    assert!(classify_banner(&page.rows).is_err());
}

#[test]
fn partial_mixed_or_misplaced_evidence_never_enables_a_summon() {
    let free = friend("", true);
    for index in 0..3 {
        let mut rows = free.rows.clone();
        rows.remove(index);
        assert!(classify_banner(&rows).is_err());
        let mut rows = free.rows.clone();
        rows[index].center.x = 0.16;
        assert!(classify_banner(&rows).is_err());
        let mut rows = free.rows.clone();
        rows[index].score = 0.20;
        assert!(classify_banner(&rows).is_err());
    }
    for extra in [
        "1",
        "30",
        "消耗友情点 15",
        "召唤×1次",
        "免费召唤10次",
        "决定",
    ] {
        let mut rows = free.rows.clone();
        rows.push(label(extra, Point::new(0.5, 0.80), 0.2));
        assert!(classify_banner(&rows).is_err(), "{extra}");
    }
    let mut mixed = friend("", false);
    mixed.rows.push(label("免费召唤10次", FREE, 0.996));
    assert!(classify_banner(&mixed.rows).is_err());
}

#[test]
fn confirmation_requires_both_daily_prompts_and_one_correct_right_button() {
    let mut popup = dialog();
    assert_eq!(confirmation(&popup.rows), Ok(Confirmation::Decide(DECIDE)));
    for index in [0, 1, 5] {
        let mut rows = popup.rows.clone();
        rows.remove(index);
        assert!(confirmation(&rows).is_err());
    }
    for point in [
        DISMISS,
        Point::new(0.77, 0.80),
        Point::new(0.6, 0.69),
        Point::new(0.6, 0.87),
    ] {
        popup.rows[5].center = point;
        assert!(confirmation(&popup.rows).is_err());
    }
    popup.rows[5] = label("决定", DECIDE, 0.699);
    assert!(confirmation(&popup.rows).is_err());
    popup.rows[5].score = 0.70;
    assert_eq!(confirmation(&popup.rows), Ok(Confirmation::Decide(DECIDE)));
    popup.rows.push(label("决定", DECIDE, 0.86));
    assert!(confirmation(&popup.rows).is_err());
}

#[test]
fn inventory_vetoes_decide_and_result_never_selects_the_repeat_button() {
    for text in FULL {
        let mut popup = dialog();
        popup.rows.push(row(text, 0.5, 0.4));
        assert_eq!(
            confirmation(&popup.rows),
            Ok(Confirmation::InventoryFull(Some(DISMISS)))
        );
    }
    assert_eq!(result_close(&result().rows), Some(CLOSE));
    for anchor in RESULT_ANCHORS {
        let mut rows = [
            label("关闭", CLOSE, 0.90),
            label(anchor, Point::new(0.53, 0.87), 0.85),
        ];
        assert_eq!(result_close(&rows), Some(CLOSE));
        rows[1].score = 0.849;
        assert_eq!(result_close(&rows), None);
        rows[1].score = 0.95;
        rows[0].score = 0.899;
        assert_eq!(result_close(&rows), None);
        rows[0] = label("关闭", DISMISS, 0.99);
        assert_eq!(result_close(&rows), None);
    }
}

struct Replay {
    frames: VecDeque<(View, Frame)>,
    taps: Vec<Point>,
    now: Instant,
    cancel: OperationCancellation,
    scheduler: SchedulerStore,
    scheduler_stop: Arc<AtomicBool>,
    stop_during_read: Option<View>,
    stop_before_tap: Option<Point>,
    stream_sizes: VecDeque<(u32, u32)>,
}

impl Replay {
    fn new(frames: impl IntoIterator<Item = (View, Frame)>) -> Self {
        Self {
            frames: frames.into_iter().collect(),
            taps: Vec::new(),
            now: Instant::now(),
            cancel: OperationCancellation::default(),
            scheduler: SchedulerStore::default(),
            scheduler_stop: Arc::new(AtomicBool::new(false)),
            stop_during_read: None,
            stop_before_tap: None,
            stream_sizes: VecDeque::new(),
        }
    }

    fn check_taps(&self, taps: &[Point]) {
        assert_eq!(self.taps, taps);
        assert!(
            self.frames.is_empty(),
            "{} unread frames",
            self.frames.len()
        );
    }
}

impl Session for Replay {
    fn check_active(&self) -> Result<(), String> {
        if self.scheduler_stop.load(Ordering::Acquire) {
            return Err("操作已停止".into());
        }
        self.cancel.check()
    }

    fn read(&mut self, view: View) -> Result<Frame, String> {
        if let Some((w, h)) = unsupported_stream_size(self.stream_sizes.pop_front()) {
            return Err(crate::stream_resolution_error(w, h));
        }
        let (expected, frame) = self
            .frames
            .pop_front()
            .expect("unexpected extra observation");
        assert_eq!(view, expected);
        if self.stop_during_read == Some(view) {
            self.scheduler_stop.store(true, Ordering::Release);
        }
        Ok(frame)
    }

    fn tap(&mut self, point: Point) -> Result<(), String> {
        if self.stop_before_tap == Some(point) {
            self.scheduler_stop.store(true, Ordering::Release);
        }
        self.scheduler
            .input_if_active(&self.scheduler_stop, &self.cancel, || {
                self.taps.push(point);
                Ok(())
            })
    }

    fn wait(&mut self, delay: Duration) -> Result<(), String> {
        self.now += delay;
        self.check_active()
    }

    fn now(&self) -> Instant {
        self.now
    }
}

fn page(frame: Frame) -> (View, Frame) {
    (View::Page, frame)
}

#[test]
fn terminal_round_trip_collects_both_banners_and_stops_at_the_first_quartz() {
    let mut replay = Replay::new([
        page(terminal()),
        page(menu()),
        page(quartz()),
        page(friend("", true)),
        (View::Confirmation, dialog()),
        (View::Result, result()),
        page(friend("", false)),
        page(friend("限时复刻", true)),
        (View::Confirmation, dialog()),
        (View::Result, result()),
        page(friend("限时复刻", false)),
        page(quartz()),
        page(terminal()),
    ]);
    assert_eq!(
        run(&mut replay),
        Ok(DailyResult::Completed {
            claimed: 2,
            already_claimed: 0
        })
    );
    replay.check_taps(&[
        MENU, SUMMON, LEFT, FREE, DECIDE, CLOSE, LEFT, FREE, DECIDE, CLOSE, LEFT, CLOSE,
    ]);
}

#[test]
fn already_used_path_never_summons_and_schedules_the_next_midnight_check() {
    use crate::scheduler::engine::{next_cn_midnight_reset, TaskOutcome};
    use crate::scheduler::runtime::friend_summon_outcome;
    let mut replay = Replay::new([
        page(terminal()),
        page(menu()),
        page(quartz()),
        page(friend("", false)),
        page(friend("复刻", false)),
        page(quartz()),
        page(terminal()),
    ]);
    let result = run(&mut replay);
    assert_eq!(
        result,
        Ok(DailyResult::Completed {
            claimed: 0,
            already_claimed: 2
        })
    );
    replay.check_taps(&[MENU, SUMMON, LEFT, LEFT, LEFT, CLOSE]);
    let now = 1_797_480_800;
    assert!(
        matches!(friend_summon_outcome(result, now), TaskOutcome::Succeeded {
        next_run_at: Some(at), .. } if at == next_cn_midnight_reset(now))
    );
}

#[test]
fn animation_only_taps_sky_and_waits_on_partial_results() {
    let mut partial = result();
    partial.rows.remove(0);
    let mut replay = Replay::new([
        page(friend("", true)),
        (View::Confirmation, dialog()),
        (View::Result, Frame::default()),
        (View::Result, Frame::default()),
        (View::Result, partial),
        (View::Result, result()),
        page(friend("", false)),
        page(quartz()),
        page(friend("", false)),
        page(quartz()),
        page(terminal()),
    ]);
    assert!(matches!(
        run(&mut replay),
        Ok(DailyResult::Completed { claimed: 1, .. })
    ));
    replay.check_taps(&[
        FREE,
        DECIDE,
        SKY,
        SKY,
        CLOSE,
        LEFT,
        RIGHT_ARROW,
        RIGHT_ARROW,
        CLOSE,
    ]);
}

#[test]
fn inventory_after_either_input_exits_and_never_repeats_the_summon() {
    for after_decide in [false, true] {
        let mut popup = dialog();
        popup.rows.push(row("仓库已满", 0.5, 0.4));
        let mut frames = vec![page(friend("", true))];
        let mut taps = vec![FREE];
        if after_decide {
            frames.push((View::Confirmation, dialog()));
            taps.push(DECIDE);
            frames.push((View::Result, popup));
        } else {
            frames.push((View::Confirmation, popup));
        }
        frames.extend([page(friend("", !after_decide)), page(terminal())]);
        taps.extend([DISMISS, CLOSE]);
        let mut replay = Replay::new(frames);
        assert_eq!(
            run(&mut replay),
            Ok(DailyResult::InventoryFull { return_error: None })
        );
        replay.check_taps(&taps);
    }
    let mut popup = dialog();
    popup.rows.retain(|r| r.text != "关闭");
    popup.rows.push(row("超过持有上限", 0.5, 0.4));
    let mut replay = Replay::new([page(friend("", true)), (View::Confirmation, popup)]);
    assert!(matches!(
        run(&mut replay),
        Ok(DailyResult::InventoryFull {
            return_error: Some(_)
        })
    ));
    replay.check_taps(&[FREE]);
}

#[test]
fn contradictory_or_incomplete_frames_stop_before_the_next_input() {
    let mut unsafe_page = friend("", true);
    unsafe_page
        .rows
        .push(label("圣晶石", Point::new(0.2, 0.25), 0.20));
    let mut replay = Replay::new([page(unsafe_page)]);
    assert!(run(&mut replay).is_err());
    replay.check_taps(&[]);

    let mut unsafe_dialog = dialog();
    unsafe_dialog
        .rows
        .push(label("付费", Point::new(0.78, 0.51), 0.20));
    let mut replay = Replay::new([page(friend("", true)), (View::Confirmation, unsafe_dialog)]);
    assert!(run(&mut replay).is_err());
    replay.check_taps(&[FREE]);

    let mut replay = Replay::new([
        page(friend("", true)),
        (View::Confirmation, dialog()),
        (View::Result, result()),
        page(friend("", true)),
    ]);
    assert!(run(&mut replay).is_err());
    replay.check_taps(&[FREE, DECIDE, CLOSE]);

    let mut replay = Replay::new([
        page(friend("", false)),
        page(shell(vec![row("未知卡池", 0.5, 0.5)])),
    ]);
    assert!(run(&mut replay).is_err());
    replay.check_taps(&[LEFT]);
}

#[test]
fn duplicate_used_banner_is_counted_once_and_stops_after_two_left_turns() {
    let mut replay = Replay::new([
        page(friend("", false)),
        page(friend("", false)),
        page(friend("", false)),
        page(terminal()),
    ]);
    assert_eq!(
        run(&mut replay),
        Ok(DailyResult::Completed {
            claimed: 0,
            already_claimed: 1
        })
    );
    replay.check_taps(&[LEFT, LEFT, CLOSE]);
}

#[test]
fn navigation_search_pool_and_close_budgets_are_bounded() {
    let mut replay = Replay::new(vec![page(Frame::default()); 8]);
    assert!(run(&mut replay).is_err());
    replay.check_taps(&[]);

    let mut frames = vec![page(quartz()); 9];
    frames.push(page(terminal()));
    let mut replay = Replay::new(frames);
    assert!(run(&mut replay).is_err());
    replay.check_taps(&[LEFT, LEFT, LEFT, LEFT, LEFT, LEFT, LEFT, LEFT, CLOSE]);

    let mut frames: Vec<_> = ["常驻", "复刻", "联动", "限时", "活动", "特别"]
        .iter()
        .map(|subtitle| page(friend(subtitle, false)))
        .collect();
    frames.push(page(terminal()));
    let mut replay = Replay::new(frames);
    assert_eq!(
        run(&mut replay),
        Ok(DailyResult::Completed {
            claimed: 0,
            already_claimed: 6
        })
    );
    replay.check_taps(&[LEFT, LEFT, LEFT, LEFT, LEFT, CLOSE]);

    let mut stuck = quartz();
    stuck.menu = Some(MENU);
    let mut frames = vec![page(quartz()), page(friend("", false))];
    frames.extend(vec![page(stuck); 8]);
    let mut replay = Replay::new(frames);
    assert!(run(&mut replay).is_err());
    replay.check_taps(&[LEFT, LEFT, CLOSE, CLOSE, CLOSE]);
}

#[test]
fn animation_timeout_and_cancellation_do_not_issue_any_further_inputs() {
    let mut frames = vec![page(friend("", true)), (View::Confirmation, dialog())];
    frames.extend(vec![(View::Result, Frame::default()); 37]);
    let mut replay = Replay::new(frames);
    let start = replay.now;
    assert!(run(&mut replay).unwrap_err().contains("45 秒"));
    assert_eq!(replay.now - start, SETTLE + Duration::from_secs(45));
    assert_eq!(&replay.taps[..2], &[FREE, DECIDE]);
    assert_eq!(&replay.taps[2..], &[SKY; 37]);

    let mut replay = Replay::new([page(friend("", true))]);
    replay.cancel.cancel();
    assert_eq!(run(&mut replay).unwrap_err(), "操作已停止");
    replay.check_taps(&[]);
}

#[test]
fn different_revisited_banners_do_not_hide_an_unprocessed_event_pool() {
    let mut replay = Replay::new([
        page(friend("", false)),
        page(friend("限时", false)),
        page(friend("", false)),
        page(friend("限时", false)),
        page(friend("复刻", true)),
        (View::Confirmation, dialog()),
        (View::Result, result()),
        page(friend("复刻", false)),
        page(quartz()),
        page(friend("复刻", false)),
        page(terminal()),
    ]);
    assert_eq!(
        run(&mut replay),
        Ok(DailyResult::Completed {
            claimed: 1,
            already_claimed: 2
        })
    );
    replay.check_taps(&[
        LEFT,
        LEFT,
        LEFT,
        LEFT,
        FREE,
        DECIDE,
        CLOSE,
        LEFT,
        RIGHT_ARROW,
        CLOSE,
    ]);
}

#[test]
fn ambiguous_shell_never_counts_as_an_open_menu_or_a_terminal_return() {
    let mut frame = menu();
    frame.menu = Some(MENU);
    frame.rows.push(row("灵基召唤", 0.88, 0.05));
    assert!(frame.has_summon_title());
    frame.rows.last_mut().unwrap().score = 0.2;
    assert!(!frame.has_summon_title());
    assert!(frame.summon_entry().is_none());
    assert!(frame.terminal().is_none());
    let mut replay = Replay::new(vec![page(frame); 8]);
    assert!(run(&mut replay).is_err());
    replay.check_taps(&[]);

    let mut page = friend("", true);
    page.rows.push(label("价格30", Point::new(0.17, 0.3), 0.2));
    assert!(classify_banner(&page.rows).is_err());
}

#[test]
fn sampled_summon_list_and_left_notes_are_not_summon_buttons() {
    for subtitle in ["", "限时复刻"] {
        let mut sample = friend(subtitle, true);
        sample.rows.push(row("0", 0.56, 0.81));
        sample.rows.push(
            OcrFragment {
                text: "召唤一览".into(),
                region: cn_nav::rect(0.8867, 0.7583, 0.078, 0.047),
                ocr_confidence: 0.99,
            }
            .into(),
        );
        sample
            .rows
            .extend([row("召唤一览", 0.887, 0.758), row("召唤说明", 0.12, 0.72)]);
        assert_eq!(
            classify_banner(&sample.rows),
            Ok(Banner::FreeAvailable(FREE))
        );
        for point in [Point::new(0.16, 0.64), Point::new(0.84, 0.78)] {
            let mut conflict = sample.clone();
            conflict.rows.push(label("召唤", point, 0.20));
            assert!(classify_banner(&conflict.rows).is_err());
        }
        sample.rows.push(label("呼符", Point::new(0.91, 0.7), 0.0));
        assert!(classify_banner(&sample.rows).is_err());
    }
}

#[test]
fn direct_event_start_sweeps_through_origin_to_right_permanent_pool() {
    let story = shell(vec![row("剧情召唤", 0.5, 0.51)]);
    let mut replay = Replay::new([
        page(friend("限时复刻", true)),
        (View::Confirmation, dialog()),
        (View::Result, result()),
        page(friend("限时复刻", false)),
        page(story),
        page(friend("限时复刻", false)),
        page(friend("", true)),
        (View::Confirmation, dialog()),
        (View::Result, result()),
        page(friend("", false)),
        page(quartz()),
        page(terminal()),
    ]);
    assert_eq!(
        run(&mut replay),
        Ok(DailyResult::Completed {
            claimed: 2,
            already_claimed: 0
        })
    );
    let right = Point::new(0.964, 0.495);
    replay.check_taps(&[
        FREE, DECIDE, CLOSE, LEFT, right, right, FREE, DECIDE, CLOSE, right, CLOSE,
    ]);
}

#[test]
fn raw_scheduler_stop_vetoes_ocr_and_decide_input_before_the_lease_signal_arrives() {
    let mut replay = Replay::new([page(friend("", true))]);
    replay.stop_during_read = Some(View::Page);
    assert_eq!(run(&mut replay).unwrap_err(), "操作已停止");
    assert!(!replay.cancel.is_cancelled());
    replay.check_taps(&[]);

    let mut replay = Replay::new([page(friend("", true)), (View::Confirmation, dialog())]);
    replay.stop_before_tap = Some(DECIDE);
    assert_eq!(run(&mut replay).unwrap_err(), "操作已停止");
    assert!(!replay.cancel.is_cancelled());
    replay.check_taps(&[FREE]);
}

#[test]
fn scheduler_stop_during_inventory_exit_cannot_dismiss_or_leave_the_banner() {
    for stop_at in [DISMISS, CLOSE] {
        let mut popup = dialog();
        popup.rows.push(row("仓库已满", 0.5, 0.4));
        let mut frames = vec![page(friend("", true)), (View::Confirmation, popup)];
        let mut expected = vec![FREE];
        if stop_at == CLOSE {
            frames.push(page(friend("", true)));
            expected.push(DISMISS);
        }
        let mut replay = Replay::new(frames);
        replay.stop_before_tap = Some(stop_at);
        assert_eq!(run(&mut replay).unwrap_err(), "操作已停止");
        assert!(!replay.cancel.is_cancelled());
        replay.check_taps(&expected);
    }
}

#[test]
fn direct_start_reverse_pass_shares_the_scan_budget_and_never_reclaims_seen_pools() {
    let mut replay = Replay::new([
        page(friend("复刻", false)),
        page(friend("联动", false)),
        page(shell(vec![row("故事召唤", 0.5, 0.51)])),
        page(friend("联动", false)),
        page(friend("复刻", false)),
        page(friend("限时", false)),
        page(friend("", false)),
        page(terminal()),
    ]);
    assert_eq!(
        run(&mut replay),
        Ok(DailyResult::Completed {
            claimed: 0,
            already_claimed: 4
        })
    );
    replay.check_taps(&[
        LEFT,
        LEFT,
        RIGHT_ARROW,
        RIGHT_ARROW,
        RIGHT_ARROW,
        RIGHT_ARROW,
        CLOSE,
    ]);
}

#[test]
fn low_resolution_at_entry_or_after_recovery_prevents_the_next_observation_and_tap() {
    for (w, h) in [(1280, 720), (1919, 1080), (1920, 1079), (900, 1600)] {
        let mut replay = Replay::new([]);
        replay.stream_sizes.push_back((w, h));
        let error = run(&mut replay).unwrap_err();
        assert_eq!(error, crate::stream_resolution_error(w, h));
        assert!(error.contains("1920x1080"));
        replay.check_taps(&[]);

        // The first client passed. A recovered one must be checked again
        // before the confirmation OCR, even with the same ADB input size.
        let mut replay = Replay::new([page(friend("", true))]);
        replay.stream_sizes.extend([(1920, 1080), (w, h)]);
        assert_eq!(run(&mut replay).unwrap_err(), error);
        replay.check_taps(&[FREE]);
    }
    assert_eq!(unsupported_stream_size(Some((1080, 1920))), None);
    assert_eq!(unsupported_stream_size(Some((2560, 1440))), None);
}
