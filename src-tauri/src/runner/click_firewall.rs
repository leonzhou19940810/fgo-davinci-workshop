//! One exit for taps, holds and both swipe types. The transport below this
//! layer retains its existing device-specific gesture and jitter behavior.
use super::*;

use crate::touch::TouchTiming;
use crate::screen::{ConfirmFailure, OcrFragment};

mod network_retry;
mod support_gone;
mod support_unavailable;
pub(super) use network_retry::NetworkRetryAction;

pub(super) const STALE_RECOVERY_LIST: &str = "AP 回复列表已变化或无法确认，重新观察画面";
// Only an ordinary input veto can hand control back to AP recognition.
// Never classify a failed spend, spell, transport or OCR by substring.
pub(super) const AP_VETO: &str = "检测到 AP 回复弹窗，已阻止误触";

pub(super) const DIALOG_AREA: NormRect = NormRect {
    x: 0.12,
    y: 0.10,
    w: 0.76,
    h: 0.80,
};

pub(super) enum Gesture {
    Tap(Point),
    HoldStart(Point, u32),
    Swipe(Point, Point, u32, Option<u32>),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Intent {
    Ordinary,
    Recovery(Option<ApRecoveryItem>),
    ConfirmRecovery(ApRecoveryItem, Option<u32>),
    Spell,
}

pub(super) struct ClickFirewall {
    backend: Box<dyn TouchBackend>,
    holding: bool,
    last_screen: Option<Screen>,
    pub(super) ap_rechecks: u8,
    size: (u32, u32),
    protected: bool,
    allow_story_apple_recovery: bool,
    recovery_items: Vec<ApRecoveryItem>,
    cn: bool,
    /// Brightness of 返回 when the card page was last read in full, and how many
    /// more cards that reading may cover.
    card_page: Option<(f64, u8)>,
}

/// A page-wide dialog darkens 返回 to about half. The button itself never changes.
const CARD_PAGE_CHANGED: f64 = 0.15;
/// Three cards make a turn, and the first one is always read in full.
const CARDS_PER_READING: u8 = 2;

pub(super) const BARE_DEFEAT: &str = "检测到战败画面，已暂停点击";
pub(super) const REVIVE_VETO: &str = "检测到续关或资源消耗确认，已阻止误触";

pub(super) use crate::screen::STALE_CONFIRM;

// Sample the title, icon, quantity control and button independently. Also
// isolate the digits in the actual OCR quote so a tiny change isn't averaged
// over the entire dialog. The confirmation overlay can mask the base screen.
fn confirmation_regions(rows: &[OcrFragment], point: Point) -> Vec<NormRect> {
    let rect = |x, y, w, h| NormRect { x, y, w, h };
    // CN 1920x1080 fixtures: the fixed card (gold/SQ) has no foreground
    // icon. Its cost is at y=300..354. The slider card has an opaque
    // icon at x=475..645, y=165..345 and the actual count at y=536..576.
    let mut regions = if point == AP_RECOVERY_CONFIRM_UPPER {
        vec![
            rect(0.39, 0.278, 0.22, 0.05),
            rect(0.447, 0.278, 0.019, 0.05),
            rect(0.493, 0.278, 0.112, 0.05),
            rect(0.425, 0.382, 0.14, 0.05),
        ]
    } else {
        vec![
            rect(0.26, 0.17, 0.065, 0.12),
            rect(0.355, 0.17, 0.095, 0.045),
            rect(0.386, 0.495, 0.23, 0.04),
            rect(0.57, 0.495, 0.045, 0.04),
            rect(0.316, 0.70, 0.36, 0.045),
        ]
    };
    regions.push(rect(point.x - 0.035, point.y - 0.024, 0.07, 0.048));
    for row in rows {
        let r = row.region;
        // OCR sees inventory counts behind the translucent margins too.
        // Limit only the extra luma samples, never the full danger scan.
        let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
        let in_quote = if point == AP_RECOVERY_CONFIRM_UPPER {
            (0.30..=0.70).contains(&x) && (0.245..=0.62).contains(&y)
        } else {
            (0.18..=0.82).contains(&x) && (0.145..=0.76).contains(&y)
        };
        if !in_quote {
            continue;
        }
        if row.text.contains("消耗") || row.text.contains("果实") || row.text.contains("圣晶石")
        {
            regions.push(r);
        }
        let chars = row.text.chars().count().max(1) as f64;
        for (i, c) in row.text.chars().enumerate() {
            if c.is_ascii_digit() && (row.text.contains("消耗") || chars <= 3.) {
                let w = r.w / chars;
                regions.push(rect(r.x + i as f64 * w, r.y, w, r.h));
            }
        }
    }
    regions
}

fn confirmation_luma(
    frame: &mut dyn io::DialogStream,
    regions: &[NormRect],
) -> io::Reading<Vec<f64>> {
    regions
        .iter()
        .map(|r| {
            let value = frame.luma(*r)?;
            if !(0.0..=255.0).contains(&value) {
                return Err(STALE_CONFIRM.into());
            }
            Ok(value)
        })
        .collect()
}

impl ClickFirewall {
    pub(super) fn new(
        backend: Box<dyn TouchBackend>,
        size: (u32, u32),
        server: Server,
        config: &RunConfig,
    ) -> Self {
        let allow_story_apple_recovery = server == Server::Cn
            && config.story_clear
            && config.story_push_allow_apple_recovery
            && !config.scheduler_zero_spend;
        Self {
            backend,
            holding: false,
            allow_story_apple_recovery,
            last_screen: None,
            ap_rechecks: 0,
            size,
            protected: config.scheduler_zero_spend || config.chapter_clear || config.story_clear,
            recovery_items: if allow_story_apple_recovery {
                apple_only_recovery_items(&config.ap_recovery_items)
            } else {
                config.ap_recovery_items.clone()
            },
            cn: server == Server::Cn,
            card_page: None,
        }
    }

    fn card_page_luma(&self, port: &mut dyn io::ObservationPort) -> Option<f64> {
        if self.last_screen != Some(Screen::Attack) || !matches!(port.screen(), Ok(Screen::Attack)) {
            return None;
        }
        port.slot_luma(ATTACK_SCREEN_RETURN).ok().filter(|luma| *luma > 0.)
    }

    /// Reading the whole dialog area before every card costs half a second and more.
    /// The page that was read for the first card answers for the next two, as long as
    /// it is still there and nothing lies over it. Spending never takes this way.
    fn same_card_page(&mut self, port: &mut dyn io::ObservationPort) -> bool {
        let Some((before, left)) = self.card_page.take() else {
            return false;
        };
        if left == 0 || self.ap_rechecks != 0 {
            return false;
        }
        let same = self
            .card_page_luma(port)
            .is_some_and(|luma| (luma - before).abs() <= before * CARD_PAGE_CHANGED);
        if same {
            self.card_page = Some((before, left - 1));
        }
        same
    }

    pub(super) fn observe(&mut self, screen: Screen) {
        self.last_screen = Some(screen);
        self.card_page = None;
    }

    pub(super) fn clear_observation(&mut self) {
        self.last_screen = None;
        self.card_page = None;
    }

    pub(super) fn timing(&self) -> TouchTiming {
        self.backend.timing()
    }

    pub(super) fn supports_continuous_hold(&self) -> bool {
        self.backend.supports_continuous_hold()
    }

    pub(super) fn is_holding(&self) -> bool {
        self.holding
    }

    // UP must get through even if cancellation arrived during a CV read.
    // Keep the contact pending on failure so cleanup can retry an aligned UP.
    pub(super) fn release_hold(&mut self) -> Result<(), String> {
        if self.holding {
            self.backend.hold_end()?;
            self.holding = false;
        }
        Ok(())
    }

    pub(super) fn name(&self) -> &'static str {
        self.backend.name()
    }

    // Friend names can contain defeat words. A stale poll alone can't rule out
    // a transition to battle or an unrecognized overlay.
    fn confirmed_support_or_result<P: io::ObservationPort + ?Sized>(&self, port: &mut P) -> bool {
        let eligible = |screen| screen == Screen::SupportSelect || is_battle_result_screen(screen);
        self.last_screen.is_some_and(eligible) && port.screen().is_ok_and(eligible)
    }

    fn check<P: io::ObservationPort + ?Sized>(
        &self,
        port: &mut P,
        intent: Intent,
        gesture: &Gesture,
        snapshot: Option<&[OcrFragment]>,
    ) -> Result<Option<RecoverySpend>, String> {
        if self.ap_rechecks != 0 {
            return Err(AP_VETO.into());
        }
        let story_recovery = self.allow_story_apple_recovery
            && matches!(intent, Intent::Recovery(_) | Intent::ConfirmRecovery(..));
        if self.protected && intent != Intent::Ordinary && !story_recovery {
            return Err("当前任务禁止使用回复道具或令咒".into());
        }
        if matches!(gesture, Gesture::Swipe(from, to, 350, None)
            if (*from == AP_RECOVERY_SCROLL_TO && *to == AP_RECOVERY_SCROLL_FROM)
                || (*from == AP_RECOVERY_SCROLL_FROM && *to == AP_RECOVERY_SCROLL_TO))
            && intent != Intent::Recovery(None)
        {
            return Err("滚动回复道具列表需要 AP 回复操作授权".into());
        }
        let recovery = match intent {
            Intent::Recovery(item) => {
                let configured = match (item, gesture) {
                    (None, Gesture::Swipe(from, to, 350, None)) => {
                        !self.recovery_items.is_empty()
                            && ((*from == AP_RECOVERY_SCROLL_FROM && *to == AP_RECOVERY_SCROLL_TO)
                                || (*from == AP_RECOVERY_SCROLL_TO
                                    && *to == AP_RECOVERY_SCROLL_FROM))
                    }
                    (Some(item), Gesture::Tap(point)) => {
                        let row = AP_RECOVERY_ITEMS_REGION;
                        self.recovery_items.contains(&item)
                            && (row.x..=row.x + row.w).contains(&point.x)
                            && (row.y..=row.y + row.h).contains(&point.y)
                    }
                    _ => false,
                };
                if !configured || self.last_screen != Some(Screen::APRecovery) {
                    return Err("回复道具或画面与当前配置不符，已暂停".into());
                }
                true
            }
            Intent::ConfirmRecovery(item, _) => {
                if self.last_screen != Some(Screen::APRecovery)
                    || !self.recovery_items.contains(&item)
                    || !matches!(gesture, Gesture::Tap(p) if *p == ap_recovery::ap_recovery_confirm_point(item))
                {
                    return Err("未授权当前道具或确认位置，已暂停".into());
                }
                true
            }
            Intent::Spell if self.last_screen != Some(Screen::Battle) => {
                return Err("当前画面未确认处于战斗，已阻止令咒操作".into());
            }
            _ => false,
        };
        if !recovery && self.last_screen == Some(Screen::APRecovery) {
            return Err(AP_VETO.into());
        }
        // On CN the AP overlay can appear over any page. Even a skip, swipe
        // or renewed hold outside its buttons must pass the live dialog check.
        if !self.cn {
            return match intent {
                Intent::ConfirmRecovery(item, budget) => {
                    RecoverySpend::checked(item, budget, None).map(Some)
                }
                _ => Ok(None),
            };
        }

        // Do not trust a Battle label behind a newly opened dialog. Re-read
        // immediately before dispatch, including on retries and long presses.
        let body;
        let rows = if let Some(rows) = snapshot {
            rows
        } else {
            body = if intent == Intent::Ordinary {
                port.ordinary_dialog(DIALOG_AREA)
            } else {
                port.ocr(DIALOG_AREA)
            }
            .map_err(|err| format!("未能核对资源弹窗，已暂停点击：{err}"))?;
            &body.fragments
        };
        if matches!(intent, Intent::Recovery(_)) {
            // Slider captures still match both a list label and a bright fruit
            // icon. Their quantity controls must never receive list gestures.
            let text: String = rows
                .iter()
                .flat_map(|row| row.text.chars())
                .filter(|c| !c.is_whitespace())
                .collect();
            if text.contains("是否执行")
                || text.contains("的消耗数")
                || (text.contains("取消") && (text.contains("决定") || text.contains("決定")))
            {
                return Err("当前已打开回复确认框，已阻止列表操作，请核对后重试".into());
            }
        }
        if matches!(intent, Intent::ConfirmRecovery(item, _) if item != ApRecoveryItem::Rainbow) {
            // A bare inventory label can show through the foreground. A
            // second cost, revive or spell prompt is never an apple quote.
            let text: String = rows
                .iter()
                .flat_map(|r| r.text.chars())
                .filter(|c| !c.is_whitespace())
                .collect();
            if text.contains("令咒")
                || contains_defeat_revive_prompt(rows)
                || ["消耗圣晶石", "使用圣晶石", "个圣晶石", "圣晶石的消耗数"]
                    .iter()
                    .any(|w| text.contains(w))
            {
                return Err("回复确认包含未授权的资源或续关信息，已暂停".into());
            }
        }
        if story_recovery
            && (!contains_ap_recovery_prompt(rows) || contains_defeat_revive_prompt(rows))
        {
            return Err("未能确认主线苹果回复弹窗，已暂停".into());
        }
        if contains_ap_recovery_prompt(rows) && !recovery {
            if contains_defeat_revive_prompt(rows) {
                return Err(REVIVE_VETO.into());
            }
            return Err(AP_VETO.into());
        }
        if contains_explicit_revive_prompt(rows) {
            // Configured normal farming may use an AP refill or a skill
            // spell, but neither intent authorizes a defeat continuation.
            let text: String = rows.iter().map(|row| row.text.replace(' ', "")).collect();
            let revive = [
                "撤退",
                "复活",
                "续关",
                "继续战斗",
                "败北",
                "全灭",
                "战斗失败",
                "战败",
            ]
            .iter()
            .any(|word| text.contains(word));
            let spell_only = intent == Intent::Spell && !text.contains("圣晶石");
            let quartz_refill = matches!(
                intent,
                Intent::Recovery(Some(ApRecoveryItem::Rainbow))
                    | Intent::ConfirmRecovery(ApRecoveryItem::Rainbow, _)
            ) && contains_ap_recovery_prompt(rows)
                && !text.contains("令咒");
            if revive || !(spell_only || quartz_refill) {
                return Err(REVIVE_VETO.into());
            }
        } else if contains_defeat_revive_prompt(rows) && !self.confirmed_support_or_result(port) {
            if !has_strategy_tip_header(rows) {
                return Err(BARE_DEFEAT.into());
            }
            let buttons = port
                .ocr(STORY_INFO_MODAL_BUTTON_AREA)
                .map_err(|e| e.to_string())?;
            if !matches!(
                classify_cn_story_modal(rows, rows, &buttons.fragments),
                CnStoryModalVerdict::SafeStrategyTipClose(_)
            ) {
                return Err(BARE_DEFEAT.into());
            }
        }
        match intent {
            Intent::ConfirmRecovery(item, budget) => {
                let budget = if story_recovery {
                    Some(budget.unwrap_or(1).min(1))
                } else {
                    budget
                };
                RecoverySpend::checked(item, budget, Some(rows)).map(Some)
            }
            _ => Ok(None),
        }
    }

    pub(super) fn dispatch(
        &mut self,
        port: &mut dyn io::ObservationPort,
        cancel: &AtomicBool,
        gesture: Gesture,
        intent: Intent,
    ) -> Result<Option<RecoverySpend>, String> {
        self.dispatch_checked(port, cancel, None, gesture, intent, |_, submit| submit())
            .map_err(|err| err.to_string())
    }

    pub(super) fn dispatch_checked(
        &mut self,
        port: &mut dyn io::ObservationPort,
        cancel: &AtomicBool,
        stop_repeat: Option<&AtomicBool>,
        gesture: Gesture,
        intent: Intent,
        before_spend: impl FnOnce(
            RecoverySpend,
            &mut dyn FnMut() -> Result<(), ConfirmFailure>,
        ) -> Result<(), ConfirmFailure>,
    ) -> Result<Option<RecoverySpend>, ConfirmFailure> {
        if cancel.load(Ordering::Acquire) {
            return Err("操作已取消".into());
        }
        if intent != Intent::Ordinary {
            port.input_pending();
        }
        if self.cn && matches!(intent, Intent::ConfirmRecovery(..)) {
            if let Some(stream) = port.dialog_stream() {
                let Gesture::Tap(point) = gesture else {
                    return Err("未授权的回复确认手势".into());
                };
                let mut quote = None;
                let mut regions = Vec::new();
                let mut before = Vec::new();
                let mut screen = Screen::Unknown;
                let mut slider = None;
                let mut unreadable = false;
                let id = stream
                    .read_frame(None, &mut |frame| {
                        let body = frame.ocr_with_min_score(DIALOG_AREA, 0.0)?;
                        let checked = self.check(frame, intent, &gesture, Some(&body.fragments));
                        if matches!(&checked, Err(e) if e == UNREADABLE_QUOTE) {
                            // Lost text may be read again, but not over another
                            // page or another item's slider.
                            let (base, icon) = frame.recovery_dialog()?;
                            let own = match intent {
                                Intent::ConfirmRecovery(item, _)
                                    if point == AP_RECOVERY_CONFIRM_LOWER =>
                                {
                                    Some(ap_recovery::ap_recovery_template(item).template_key)
                                }
                                _ => None,
                            };
                            if !matches!(base, Screen::APRecovery | Screen::Unknown)
                                || icon.as_deref().is_some_and(|icon| Some(icon) != own)
                            {
                                return Err(STALE_CONFIRM.into());
                            }
                            unreadable = true;
                        }
                        quote = checked?;
                        let (base, icon) = frame.recovery_dialog()?;
                        screen = base;
                        // A raw Battle label is never a recovery authorization.
                        // A lower button also needs the exact foreground icon.
                        if point == AP_RECOVERY_CONFIRM_LOWER {
                            let item = quote.ok_or(STALE_CONFIRM)?.item;
                            slider = Some(ap_recovery::ap_recovery_template(item).template_key);
                        }
                        if !matches!(screen, Screen::APRecovery | Screen::Unknown)
                            || icon.as_deref() != slider
                            || (slider.is_some() && screen != Screen::APRecovery)
                        {
                            return Err(STALE_CONFIRM.into());
                        }
                        regions = confirmation_regions(&body.fragments, point);
                        before = confirmation_luma(frame, &regions)?;
                        Ok(())
                    })
                    .map_err(|error| match unreadable {
                        true => ConfirmFailure::QuoteUnreadable(error.to_string()),
                        false => error.into(),
                    })?
                    .filter(|id| *id > 0)
                    .ok_or(STALE_CONFIRM)?;
                let spend = quote.ok_or(STALE_CONFIRM)?;
                let mut verified = id;
                let mut recheck = || {
                    verified = stream
                        .verify_confirmation(verified, screen, slider, &regions, &before)
                        .map_err(|failure| match failure {
                            ConfirmFailure::FrameUnstable => failure,
                            _ => STALE_CONFIRM.into(),
                        })?;
                    Ok(())
                };
                recheck()?;
                if cancel.load(Ordering::Acquire) {
                    return Err("操作已取消".into());
                }
                self.submit_confirmation(
                    cancel,
                    stop_repeat,
                    gesture,
                    spend,
                    before_spend,
                    recheck,
                )?;
                return Ok(Some(spend));
            }
        }
        let card_tap = self.cn && intent == Intent::Ordinary && matches!(gesture, Gesture::Tap(_));
        let spend = if card_tap && self.same_card_page(port) {
            None
        } else {
            let spend = self.check(port, intent, &gesture, None).map_err(|error| {
                if error == UNREADABLE_QUOTE {
                    ConfirmFailure::QuoteUnreadable(error)
                } else {
                    error.into()
                }
            })?;
            if card_tap {
                self.card_page = self.card_page_luma(port).map(|luma| (luma, CARDS_PER_READING));
            }
            spend
        };
        // The cached screen authorizes the intent, not the live destination.
        // The list may have closed during the previous page's settle or OCR.
        if intent == Intent::Recovery(None) && !matches!(port.screen(), Ok(Screen::APRecovery)) {
            return Err(STALE_RECOVERY_LIST.into());
        }
        if intent == Intent::Ordinary {
            port.input_pending();
        }
        if let Some(quote) = spend {
            self.submit_confirmation(cancel, stop_repeat, gesture, quote, before_spend, || Ok(()))?;
        } else {
            self.send_if_active(cancel, gesture)?;
        }
        Ok(spend)
    }

    fn submit_confirmation(
        &mut self,
        cancel: &AtomicBool,
        stop_repeat: Option<&AtomicBool>,
        gesture: Gesture,
        spend: RecoverySpend,
        transaction: impl FnOnce(
            RecoverySpend,
            &mut dyn FnMut() -> Result<(), ConfirmFailure>,
        ) -> Result<(), ConfirmFailure>,
        mut recheck: impl FnMut() -> Result<(), ConfirmFailure>,
    ) -> Result<(), ConfirmFailure> {
        self.release_hold()?;
        let Gesture::Tap(point) = gesture else {
            return Err("未授权的回复确认手势".into());
        };
        let (x, y) = point.to_physical(self.size.0, self.size.1);
        let mut dispatched = false;
        // Commit exactly once at the final cancellation check. After that
        // decision the backend must be called, even if stop races the receipt.
        transaction(spend, &mut || {
            if dispatched {
                return Err("回复确认已提交".into());
            }
            recheck()?;
            // A stop can arrive during either live frame verification.
            if stop_repeat.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Err("已请求本轮后停止，取消回复".into());
            }
            runtime::input_if_active(cancel, || dispatched = true)
                .ok_or_else(|| "操作已取消".into())
        })?;
        if !dispatched {
            return Err("回复确认未发送".into());
        }
        // No journal lock spans the potentially blocking touch transport.
        self.backend.tap(x, y).map_err(ConfirmFailure::from)
    }

    /// Verification must run after the potentially slow OCR round trip.
    /// A late receipt vetoes the retry without crossing the input boundary.
    pub(super) fn retry_tap_if<P: io::ObservationPort + ?Sized>(
        &mut self,
        port: &mut P,
        cancel: &AtomicBool,
        point: Point,
        still_needed: impl FnOnce(&mut P) -> AutomationResult<bool>,
    ) -> AutomationResult<bool> {
        self.dispatch_if(port, cancel, Gesture::Tap(point), still_needed)
    }

    pub(super) fn dispatch_if<P: io::ObservationPort + ?Sized>(
        &mut self,
        port: &mut P,
        cancel: &AtomicBool,
        gesture: Gesture,
        still_needed: impl FnOnce(&mut P) -> AutomationResult<bool>,
    ) -> AutomationResult<bool> {
        if cancel.load(Ordering::Acquire) {
            return Err("操作已取消".into());
        }
        self.check(port, Intent::Ordinary, &gesture, None)?;
        if cancel.load(Ordering::Acquire) {
            return Err("操作已取消".into());
        }
        if !still_needed(port)? {
            return Ok(false);
        }
        port.input_pending();
        self.send_if_active(cancel, gesture)?;
        Ok(true)
    }

    fn send_if_active(&mut self, cancel: &AtomicBool, gesture: Gesture) -> Result<(), String> {
        self.release_hold()?;
        let (w, h) = self.size;
        // Cancellation may arrive while the OCR request is in flight.
        runtime::input_if_active(cancel, || match gesture {
            Gesture::Tap(point) => {
                let (x, y) = point.to_physical(w, h);
                self.backend.tap(x, y)
            }
            Gesture::HoldStart(point, max_ms) => {
                let (x, y) = point.to_physical(w, h);
                // Even a lost response may mean DOWN reached the device.
                self.holding = true;
                if let Err(err) = self.backend.hold_start(x, y, max_ms) {
                    let _ = self.release_hold();
                    return Err(err);
                }
                Ok(())
            }
            Gesture::Swipe(a, b, ms, settle) => {
                let (a, b) = (a.to_physical(w, h), b.to_physical(w, h));
                match settle {
                    Some(hold) => self.backend.swipe_with_settle(a, b, ms, hold),
                    None => self.backend.swipe(a, b, ms),
                }
            }
        })
        .unwrap_or_else(|| Err("操作已取消".into()))
    }
}

impl Drop for ClickFirewall {
    fn drop(&mut self) {
        let _ = self.release_hold();
    }
}
