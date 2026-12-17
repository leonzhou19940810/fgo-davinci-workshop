//! CN scheduler P50. Only two inputs can advance a summon: the verified free
//! button and the independently verified daily confirmation on the next frame.
// The scheduler is outside commands::stream's visibility. Use the same
// startup validator and diagnostics without exposing that private module.
#[path = "../stream.rs"]
mod stream;

use crate::adb::Adb;
use crate::commands::automation::{cn_enhancement_entry::with_cn_menu_linked, cn_nav};
use crate::device_operation::OperationCancellation;
use crate::scheduler::SchedulerStore;
use crate::screen::{NormRect, OcrFragment, Point, SidecarClient};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

const MAIN: NormRect = NormRect {
    x: 0.0,
    y: 0.22,
    w: 1.0,
    h: 0.63,
};
const DIALOG: NormRect = NormRect {
    x: 0.14,
    y: 0.14,
    w: 0.72,
    h: 0.76,
};
const LEFT: Point = Point::new(0.036, 0.495);
const RIGHT_ARROW: Point = Point::new(0.964, 0.495);
const SKY: Point = Point::new(0.50, 0.20);
const SETTLE: Duration = Duration::from_millis(650);
const SKIP_INTERVAL: Duration = Duration::from_millis(1200);
const RESULT_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_SEARCH: usize = 8;
const MAX_POOLS: usize = 6;
const MAX_CLOSE: usize = 3;
const MAX_PAGE_STEPS: usize = 8;

#[derive(Debug, PartialEq)]
pub(crate) enum DailyResult {
    Completed {
        claimed: usize,
        already_claimed: usize,
    },
    InventoryFull {
        return_error: Option<String>,
    },
}

#[derive(Debug, PartialEq)]
enum Banner {
    NonFriendPointBanner,
    FreeAvailable(Point),
    AlreadyUsed,
}

#[derive(Debug, PartialEq)]
enum Confirmation {
    Decide(Point),
    InventoryFull(Option<Point>),
}

#[derive(Debug, Clone)]
struct Label {
    text: String,
    center: Point,
    score: f64,
}

impl From<OcrFragment> for Label {
    fn from(row: OcrFragment) -> Self {
        let r = row.region;
        let text = cn_nav::normalize_cjk_ocr_variants(&row.text)
            .chars()
            .map(|c| match c {
                '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
                '×' | 'ｘ' | 'Ｘ' => 'X',
                _ => c.to_ascii_uppercase(),
            })
            .filter(|c| c.is_alphanumeric())
            .collect();
        Self {
            text,
            center: Point::new(r.x + r.w / 2., r.y + r.h / 2.),
            score: row.ocr_confidence,
        }
    }
}

impl Label {
    fn inside(&self, area: NormRect) -> bool {
        (area.x..=area.x + area.w).contains(&self.center.x)
            && (area.y..=area.y + area.h).contains(&self.center.y)
    }
}

fn unique(rows: &[Label], text: &str, area: NormRect, score: f64) -> Option<Point> {
    let mut matches = rows.iter().filter(|r| r.inside(area) && r.text == text);
    let row = matches.next()?;
    (matches.next().is_none() && row.score >= score).then_some(row.center)
}

fn upper_close(rows: &[Label]) -> Option<Point> {
    unique(rows, "关闭", cn_nav::rect(0.02, 0.01, 0.12, 0.10), 0.90)
}

fn contains_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.contains(word))
}

const OTHER_BANNER: &[&str] = &[
    "圣晶石召唤",
    "故事召唤",
    "剧情召唤",
    "限定卡池",
    "限时卡池",
    "确定召唤",
    "11连",
    "召唤X11",
    "召唤11",
    "消耗圣晶石",
    "消耗付费圣晶石",
    "消耗呼符",
];
const INTERRUPT: &[&str] = &["购买", "苹果", "令咒", "维护", "通信错误"];
const FULL: &[&str] = &[
    "持有数已达上限",
    "超过持有上限",
    "持有上限",
    "灵基保管室",
    "仓库已满",
];
const RESULT_ANCHORS: &[&str] = &[
    "持有从者",
    "所持概念礼装",
    "所持指令纹章",
    "继续进行100次召唤",
    "设定为自动变还",
    "已变还",
];

// No confidence filter on negative evidence, including split words / thousands separators.
fn joined<'a>(rows: impl Iterator<Item = &'a Label>) -> String {
    rows.map(|r| r.text.as_str()).collect()
}

#[derive(PartialEq)]
enum Veto {
    Unsafe,
    FriendPrice,
}

// Scan every normalized fragment, including score 0. A price by itself can
// establish the paid-only layout, but can never authorize either summon tap.
fn zero_cost_veto(text: &str) -> Option<Veto> {
    if contains_any(text, &["圣晶石", "呼符", "付费", "有偿"])
        || contains_any(text, OTHER_BANNER)
        || contains_any(text, INTERRUPT)
    {
        Some(Veto::Unsafe)
    } else if text.contains("200") {
        // covers 200, 2,000 and 20,000 after normalization
        Some(Veto::FriendPrice)
    } else {
        None
    }
}

fn in_button_band(row: &Label) -> bool {
    (0.16..=0.84).contains(&row.center.x) && (0.64..=0.78).contains(&row.center.y)
}

fn conflicts_with_free(row: &Label, button: Point) -> bool {
    if row.text.contains("消耗") {
        return !matches!(row.text.as_str(), "消耗友情点" | "消耗友情点0");
    }
    if in_button_band(row) && row.text.contains("召唤") {
        return row.text != "免费召唤10次" || row.center != button;
    }
    // Standalone amounts, prices elsewhere on the banner, and *any* nonzero
    // digit in the control strip override the free label. A date is not a fee.
    row.text.bytes().any(|b| matches!(b, b'1'..=b'9'))
        && (in_button_band(row)
            || row.inside(cn_nav::rect(0.34, 0.76, 0.32, 0.09))
            || row.text.bytes().all(|b| b.is_ascii_digit())
            || contains_any(&row.text, &["价格", "费用", "友情点", "花费", "需要"]))
}

fn classify_banner(rows: &[Label]) -> Result<Banner, String> {
    let main = || rows.iter().filter(|r| r.inside(MAIN));
    let all = joined(main());
    if contains_any(&all, INTERRUPT)
        || contains_any(&all, FULL)
        || contains_any(
            &all,
            &["决定", "是否开始召唤", "自动变还设定", "继续进行100次召唤"],
        )
    {
        return Err("召唤页出现弹窗或异常提示，已停止操作".into());
    }
    let title = cn_nav::rect(0.25, 0.42, 0.50, 0.22);
    if !main().any(|r| r.inside(title) && r.score >= 0.90 && r.text.contains("友情点召唤")) {
        // Only a positively identified other banner permits a left turn or ends a scan.
        if !contains_any(&all, &["友情点召唤", "免费召唤10次", "消耗友情点"])
            && main().any(|r| r.score >= 0.85 && contains_any(&r.text, OTHER_BANNER))
        {
            return Ok(Banner::NonFriendPointBanner);
        }
        return Err("无法核实当前主卡池，未点击召唤".into());
    }
    let veto = zero_cost_veto(&all);
    if veto == Some(Veto::FriendPrice) && !all.contains("免费") {
        let buttons = ["召唤X1", "召唤X10", "召唤X100"];
        let paid_row = || main().filter(|r| r.score >= 0.85 && r.center.y >= 0.64);
        let prices = joined(paid_row().filter(|r| r.center.y >= 0.76));
        if buttons.iter().all(|button| {
            paid_row().any(|r| in_button_band(r) && r.text.trim_end_matches('次') == *button)
        }) && prices.contains("消耗友情点")
            && prices.contains("200")
        {
            return Ok(Banner::AlreadyUsed);
        }
        return Err("未核实免费 10 连或已领取状态，未点击召唤".into());
    }
    if veto.is_some() {
        return Err("友情池混有其他卡池、费用或异常提示，已拒绝召唤".into());
    }
    let cost = cn_nav::rect(0.34, 0.76, 0.32, 0.09);
    let button = unique(
        rows,
        "免费召唤10次",
        cn_nav::rect(0.36, 0.64, 0.28, 0.14),
        0.90,
    )
    .ok_or("免费召唤 10 次按钮缺失、重复或位置异常")?;
    if !main().any(|r| r.inside(cost) && r.score >= 0.85 && r.text.starts_with("消耗友情点")) {
        return Err("未能核实免费召唤的友情点费用".into());
    }
    if main().any(|r| conflicts_with_free(r, button)) {
        return Err("免费召唤与价格或其他按钮冲突，已拒绝召唤".into());
    }
    Ok(Banner::FreeAvailable(button))
}

fn inventory_full(rows: &[Label]) -> Option<Option<Point>> {
    let text = joined(rows.iter().filter(|r| r.inside(DIALOG)));
    contains_any(&text, FULL).then(|| unique(rows, "关闭", DIALOG, 0.90))
}

fn confirmation(rows: &[Label]) -> Result<Confirmation, String> {
    if let Some(close) = inventory_full(rows) {
        return Ok(Confirmation::InventoryFull(close));
    }
    let dialog = || rows.iter().filter(|r| r.inside(DIALOG));
    let all = joined(dialog());
    if zero_cost_veto(&all).is_some() || all.contains("消耗") {
        return Err("确认框出现费用或异常提示，已拒绝点击「决定」".into());
    }
    let body = joined(dialog().filter(|r| r.score >= 0.85 && r.center.y < 0.70));
    if !body.contains("每日可免费召唤1次") || !body.contains("是否开始召唤") {
        return Err("未核实每日免费召唤确认文案，已拒绝点击「决定」".into());
    }
    unique(rows, "决定", cn_nav::rect(0.55, 0.70, 0.21, 0.16), 0.70)
        .map(Confirmation::Decide)
        .ok_or_else(|| "未能唯一定位右侧「决定」，已停止召唤".into())
}

fn result_close(rows: &[Label]) -> Option<Point> {
    let close = upper_close(rows)?;
    rows.iter()
        .any(|r| r.score >= 0.85 && contains_any(&r.text, RESULT_ANCHORS))
        .then_some(close)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Page,
    Confirmation,
    Result,
}

#[derive(Default, Clone)]
struct Frame {
    rows: Vec<Label>,
    shell: bool,
    menu: Option<Point>,
}

impl Frame {
    fn has_summon_title(&self) -> bool {
        unique(
            &self.rows,
            "灵基召唤",
            cn_nav::rect(0.76, 0., 0.24, 0.12),
            0.85,
        )
        .is_some()
    }

    fn obscured_menu(&self) -> bool {
        self.shell
            || self
                .rows
                .iter()
                .any(|r| r.text.contains("灵基召唤") || r.text == "关闭")
    }

    fn summon_entry(&self) -> Option<Point> {
        if self.obscured_menu() {
            return None;
        }
        unique(
            &self.rows,
            "召唤",
            cn_nav::rect(0.461, 0.858, 0.069, 0.063),
            0.90,
        )
    }

    fn terminal(&self) -> Option<Point> {
        if self.obscured_menu() || self.summon_entry().is_some() {
            return None;
        }
        self.menu
    }

    fn key(&self) -> Vec<String> {
        let mut key: Vec<_> = self
            .rows
            .iter()
            .filter(|r| r.inside(MAIN) && !r.text.is_empty())
            .map(|r| r.text.clone())
            .collect();
        key.sort_unstable();
        key
    }
}

trait Session {
    fn check_active(&self) -> Result<(), String>;
    fn read(&mut self, view: View) -> Result<Frame, String>;
    fn tap(&mut self, point: Point) -> Result<(), String>;
    fn wait(&mut self, delay: Duration) -> Result<(), String>;
    fn now(&self) -> Instant {
        Instant::now()
    }
}

fn read_frame(cv: &mut SidecarClient, path: &Path, view: View) -> Result<Frame, String> {
    let scan = |cv: &mut SidecarClient, rect| -> Result<Vec<Label>, String> {
        cv.ocr_region_with_min_score(Some(path), rect, 0.0)
            .map(|r| r.fragments.into_iter().map(Label::from).collect())
            .map_err(|e| e.to_string())
    };
    let mut frame = Frame::default();
    match view {
        View::Confirmation => frame.rows = scan(cv, DIALOG)?,
        View::Result => frame.rows = scan(cv, cn_nav::rect(0., 0., 1., 1.))?,
        View::Page => {
            // Header and main body are disjoint, pinned to the same image.
            // Never include the carousel in the single main-body scan.
            frame.rows = scan(cv, cn_nav::rect(0., 0., 1., 0.12))?;
            frame.shell = frame.has_summon_title()
                || cv
                    .find_element_by_name(Some(path), "FriendPointSummon", "screen_grand_summon")
                    .map_err(|e| e.to_string())?
                    .found;
            if frame.shell {
                frame.rows.extend(scan(cv, MAIN)?);
            } else {
                frame
                    .rows
                    .extend(scan(cv, cn_nav::rect(0., 0.80, 1., 0.20))?);
                let menu = cv
                    .find_element_by_name(Some(path), "Enhancement", "terminalMenu")
                    .map_err(|e| e.to_string())?;
                frame.menu = menu.found.then_some(Point::new(menu.x, menu.y));
            }
        }
    }
    Ok(frame)
}

struct LiveSession<'a> {
    app: &'a crate::ProfileApp,
    cv: &'a mut SidecarClient,
    device: &'a Adb,
    path: &'a Path,
    cancel: &'a OperationCancellation,
    scheduler_stop: Arc<AtomicBool>,
    size: (u32, u32),
}

// cn_nav passes the mapped *input* size to the observation callback. Only
// the negotiated video size can establish that a stream is below 1080p.
fn unsupported_stream_size(size: Option<(u32, u32)>) -> Option<(u32, u32)> {
    size.filter(|&(w, h)| !crate::stream_meets_minimum_resolution(w, h))
}

impl Session for LiveSession<'_> {
    fn check_active(&self) -> Result<(), String> {
        if self.scheduler_stop.load(Ordering::Acquire) {
            return Err("操作已停止".into());
        }
        self.cancel.check()
    }

    fn read(&mut self, view: View) -> Result<Frame, String> {
        self.check_active()?;
        let mut observed = false;
        let observation = cn_nav::observe_with_recovery(
            self.app,
            self.cv,
            self.device,
            self.cancel,
            self.path,
            true,
            |cv, path, size| {
                // Recovery can retry a failed read. If releasing an already read
                // frame failed, a later OCR pass must never erase a possible veto.
                if observed {
                    return Err("识别后画面连接中断，已停止本次友情点召唤".into());
                }
                // Recovery can replace the client between observation attempts.
                // Never OCR a rejected stream. Diagnose after unpinning the frame.
                if let Some(dimensions) = unsupported_stream_size(cv.stream_size()) {
                    observed = true;
                    return Ok(Err(dimensions));
                }
                let frame = read_frame(cv, path, view)?;
                observed = true;
                Ok(Ok((frame, size)))
            },
        )?;
        let (frame, size) = match observation {
            Ok(accepted) => accepted,
            Err(dimensions) => {
                stream::validate_stream_resolution(self.app, self.cv, self.device, dimensions)?;
                return Err(crate::stream_resolution_error(dimensions.0, dimensions.1));
            }
        };
        self.check_active()?;
        self.size = size;
        Ok(frame)
    }

    fn tap(&mut self, point: Point) -> Result<(), String> {
        // Resolve the humanized backend outside the stop lock. Only one
        // gesture may be in flight, and it cannot be replayed by CV recovery.
        let mut touch = crate::touch::build_with_cv(self.device, self.cv, self.size);
        let (x, y) = point.to_physical(self.size.0, self.size.1);
        self.app.state::<SchedulerStore>().input_if_active(
            &self.scheduler_stop,
            self.cancel,
            || touch.tap(x, y),
        )
    }

    fn wait(&mut self, delay: Duration) -> Result<(), String> {
        self.cancel.wait(delay);
        self.check_active()
    }
}

pub(crate) async fn run_daily_free_friend_summon(
    app: &crate::ProfileApp,
    cancel: Arc<AtomicBool>,
) -> Result<DailyResult, String> {
    // One linked CN menu session owns the device lease and CnSidecarGuard
    // through the final terminal verification, including inventory recovery.
    let app = app.clone();
    with_cn_menu_linked(
        app.clone(),
        Some(cancel.clone()),
        move |cv, path, device, lease_cancel| {
            // Covers both a newly started stream and a matching cached stream.
            if let Some(dimensions) = cv.stream_size() {
                stream::validate_stream_resolution(&app, cv, device, dimensions)?;
            }
            run(&mut LiveSession {
                app: &app,
                cv,
                device,
                path,
                cancel: lease_cancel,
                scheduler_stop: cancel,
                size: (0, 0),
            })
        },
    )
    .await
}

fn reach_banner(session: &mut impl Session, entering: bool) -> Result<(Frame, Banner), String> {
    let mut opened = false;
    let mut selected = false;
    for step in 0..MAX_PAGE_STEPS {
        if step > 0 || !entering {
            session.wait(SETTLE)?;
        }
        let frame = session.read(View::Page)?;
        if frame.shell {
            if !frame.rows.iter().any(|r| r.inside(MAIN)) {
                continue;
            }
            let banner = classify_banner(&frame.rows)?;
            return Ok((frame, banner));
        }
        if entering && !selected {
            if let Some(point) = frame.summon_entry() {
                session.tap(point)?;
                selected = true;
            } else if !opened {
                if let Some(menu) = frame.terminal() {
                    session.tap(menu)?;
                    opened = true;
                }
            }
        }
    }
    Err("未能进入国服灵基召唤，请确认游戏位于终端或召唤页".into())
}

fn return_to_terminal(
    session: &mut impl Session,
    mut current: Option<Frame>,
) -> Result<(), String> {
    let mut closes = 0;
    for _ in 0..MAX_PAGE_STEPS {
        let frame = match current.take() {
            Some(frame) => frame,
            None => {
                session.wait(SETTLE)?;
                session.read(View::Page)?
            }
        };
        if frame.terminal().is_some() {
            return Ok(());
        }
        if frame.shell && closes < MAX_CLOSE && inventory_full(&frame.rows).is_none() {
            if let Some(point) = upper_close(&frame.rows) {
                session.tap(point)?;
                closes += 1;
            }
        }
    }
    Err("未确认已从灵基召唤返回终端，请检查游戏画面".into())
}

fn leave_full(
    session: &mut impl Session,
    close: Option<Point>,
) -> Result<Option<DailyResult>, String> {
    let exit = close
        .ok_or_else(|| "未能定位仓库提示的「关闭」".to_owned())
        .and_then(|point| session.tap(point))
        .and_then(|()| return_to_terminal(session, None));
    session.check_active()?;
    Ok(Some(DailyResult::InventoryFull {
        return_error: exit.err(),
    }))
}

fn claim(session: &mut impl Session, button: Point) -> Result<Option<DailyResult>, String> {
    session.tap(button)?;
    session.wait(SETTLE)?;
    let frame = session.read(View::Confirmation)?;
    match confirmation(&frame.rows)? {
        Confirmation::InventoryFull(close) => return leave_full(session, close),
        Confirmation::Decide(point) => session.tap(point)?,
    }

    let deadline = session.now() + RESULT_TIMEOUT;
    while session.now() < deadline {
        session.wait(SKIP_INTERVAL.min(deadline.saturating_duration_since(session.now())))?;
        if session.now() >= deadline {
            break;
        }
        let frame = session.read(View::Result)?;
        if session.now() >= deadline {
            break;
        }
        let rows = &frame.rows;
        if let Some(close) = inventory_full(rows) {
            return leave_full(session, close);
        }
        if let Some(close) = result_close(rows) {
            session.tap(close)?;
            return Ok(None);
        }
        // During a partial result, lingering confirmation or banner, wait without input.
        let all = joined(rows.iter());
        if contains_any(&all, INTERRUPT) {
            return Err("召唤动画期间出现异常提示，请检查游戏画面".into());
        }
        if !contains_any(&all, &["关闭", "决定", "召唤", "消耗"])
            && zero_cost_veto(&all).is_none()
            && !contains_any(&all, RESULT_ANCHORS)
        {
            session.tap(SKY)?;
        }
    }
    Err("等待免费友情点召唤结果超过 45 秒，未重复召唤".into())
}

fn run(session: &mut impl Session) -> Result<DailyResult, String> {
    let (mut frame, mut banner) = reach_banner(session, true)?;
    // Left-entry from a known non-friend banner already establishes the
    // right edge. A direct start can be anywhere inside the friend group.
    let started_in_group = banner != Banner::NonFriendPointBanner;
    for _ in 0..MAX_SEARCH {
        if banner != Banner::NonFriendPointBanner {
            break;
        }
        session.tap(LEFT)?;
        (frame, banner) = reach_banner(session, false)?;
    }
    if banner == Banner::NonFriendPointBanner {
        return_to_terminal(session, Some(frame))?;
        return Err("左翻 8 次仍未找到友情点召唤池，已返回终端".into());
    }

    let mut claimed = 0;
    let mut already_claimed = 0;
    let mut processed = Vec::new();
    let mut last_repeat = None;
    let mut direction = LEFT;
    for index in 0..MAX_POOLS {
        if banner == Banner::NonFriendPointBanner {
            if !started_in_group || direction == RIGHT_ARROW {
                break;
            }
            // Turn only once. Revisited pools share both the original
            // six-observation budget and the before/after claim keys.
            direction = RIGHT_ARROW;
            last_repeat = None;
            session.tap(direction)?;
            (frame, banner) = reach_banner(session, false)?;
            if banner == Banner::NonFriendPointBanner {
                break;
            }
        }
        let key = frame.key();
        if processed.contains(&key) {
            if last_repeat.as_ref() == Some(&key) {
                break;
            }
            last_repeat = Some(key);
        } else {
            last_repeat = None;
            processed.push(key);
            match banner {
                Banner::FreeAvailable(button) => {
                    if let Some(full) = claim(session, button)? {
                        return Ok(full);
                    }
                    let (home, after) = reach_banner(session, false)?;
                    if after != Banner::AlreadyUsed {
                        return Err("结果页关闭后未核实友情池已领取，已停止翻页".into());
                    }
                    frame = home;
                    processed.push(frame.key());
                    claimed += 1;
                }
                Banner::AlreadyUsed => already_claimed += 1,
                Banner::NonFriendPointBanner => unreachable!(),
            }
        }
        if index + 1 < MAX_POOLS {
            session.tap(direction)?;
            (frame, banner) = reach_banner(session, false)?;
        }
    }
    return_to_terminal(session, Some(frame))?;
    Ok(DailyResult::Completed {
        claimed,
        already_claimed,
    })
}

#[cfg(test)]
#[path = "cn_daily_friend_summon/tests.rs"]
mod tests;
