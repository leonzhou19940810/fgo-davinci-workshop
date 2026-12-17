//! One exit for taps, holds and both swipe types. The transport below this
//! layer retains its existing device-specific gesture and jitter behavior.
use super::*;
use crate::touch::TouchTiming;

mod network_retry;
pub(super) use network_retry::NetworkRetryAction;

const DIALOG_AREA: NormRect = NormRect {
    x: 0.12,
    y: 0.10,
    w: 0.76,
    h: 0.80,
};

pub(super) enum Gesture {
    Tap(Point),
    Swipe(Point, Point, u32, Option<u32>),
}

impl Gesture {
    // Dialog choice rows, target row and confirmation controls, including
    // a margin for device rounding and touch jitter. A drag can cross a
    // button even when its endpoints are outside the dialog.
    fn intersects_dialog(&self) -> bool {
        let (a, b) = match *self {
            Self::Tap(p) => (p, p),
            Self::Swipe(a, b, ..) => (a, b),
        };
        a.x.max(b.x) >= 0.18 && a.x.min(b.x) <= 0.86 && a.y.max(b.y) >= 0.14 && a.y.min(b.y) <= 0.88
    }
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
    last_screen: Option<Screen>,
    size: (u32, u32),
    protected: bool,
    recovery_items: Vec<ApRecoveryItem>,
    cn: bool,
}

impl ClickFirewall {
    pub(super) fn new(
        backend: Box<dyn TouchBackend>,
        size: (u32, u32),
        server: Server,
        config: &RunConfig,
    ) -> Self {
        Self {
            backend,
            last_screen: None,
            size,
            protected: config.scheduler_zero_spend || config.chapter_clear || config.story_clear,
            recovery_items: config.ap_recovery_items.clone(),
            cn: server == Server::Cn,
        }
    }

    pub(super) fn observe(&mut self, screen: Screen) {
        self.last_screen = Some(screen);
    }

    pub(super) fn timing(&self) -> TouchTiming {
        self.backend.timing()
    }

    pub(super) fn name(&self) -> &'static str {
        self.backend.name()
    }

    fn check<P: io::ObservationPort + ?Sized>(
        &self,
        port: &mut P,
        intent: Intent,
        gesture: &Gesture,
    ) -> Result<Option<RecoverySpend>, String> {
        if self.protected && intent != Intent::Ordinary {
            return Err("当前任务禁止使用回复道具或令咒".into());
        }
        let recovery = match intent {
            Intent::Recovery(item) => {
                let configured = match (item, gesture) {
                    (None, Gesture::Swipe(from, to, _, None)) => {
                        !self.recovery_items.is_empty()
                            && *from == AP_RECOVERY_SCROLL_FROM
                            && *to == AP_RECOVERY_SCROLL_TO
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
            return Err("检测到 AP 回复弹窗，已阻止非回复操作".into());
        }
        if !self.cn || !gesture.intersects_dialog() {
            return match intent {
                Intent::ConfirmRecovery(item, budget) => {
                    RecoverySpend::checked(item, budget, None).map(Some)
                }
                _ => Ok(None),
            };
        }

        // Do not trust a Battle label behind a newly opened dialog. Re-read
        // immediately before dispatch, including on retries and long presses.
        let body = port
            .ocr(DIALOG_AREA)
            .map_err(|err| format!("未能核对资源弹窗，已暂停点击：{err}"))?;
        let rows = &body.fragments;
        if contains_ap_recovery_prompt(rows) && !recovery {
            return Err("检测到 AP 回复弹窗，已阻止误触".into());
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
                return Err("检测到续关或资源消耗确认，已阻止误触".into());
            }
        } else if contains_defeat_revive_prompt(rows) {
            let buttons = port
                .ocr(STORY_INFO_MODAL_BUTTON_AREA)
                .map_err(|e| e.to_string())?;
            if !matches!(
                classify_cn_story_modal(rows, rows, &buttons.fragments),
                CnStoryModalVerdict::SafeStrategyTipClose(_)
            ) {
                return Err("检测到战败画面，已暂停点击".into());
            }
        }
        match intent {
            Intent::ConfirmRecovery(item, budget) => {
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
        if cancel.load(Ordering::Acquire) {
            return Err("操作已取消".into());
        }
        let spend = self.check(port, intent, &gesture)?;
        self.send_if_active(cancel, gesture)?;
        Ok(spend)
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
        if cancel.load(Ordering::Acquire) {
            return Err("操作已取消".into());
        }
        let gesture = Gesture::Tap(point);
        self.check(port, Intent::Ordinary, &gesture)?;
        if cancel.load(Ordering::Acquire) {
            return Err("操作已取消".into());
        }
        if !still_needed(port)? {
            return Ok(false);
        }
        self.send_if_active(cancel, gesture)?;
        Ok(true)
    }

    fn send_if_active(&mut self, cancel: &AtomicBool, gesture: Gesture) -> Result<(), String> {
        let (w, h) = self.size;
        // Cancellation may arrive while the OCR request is in flight.
        runtime::input_if_active(cancel, || match gesture {
            Gesture::Tap(point) => {
                let (x, y) = point.to_physical(w, h);
                self.backend.tap(x, y)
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
