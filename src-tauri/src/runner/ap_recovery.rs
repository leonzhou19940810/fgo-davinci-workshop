//! AP recovery item mapping and page candidate ordering.

use super::click_firewall::{Gesture, Intent};
use super::*;
use crate::screen::{ApRecoveryRow, ConfirmFailure};
use crate::sync_util::MutexExt;

const AP_RECOVERY_CLOSE_POLL: Duration = Duration::from_millis(300);
const AP_RECOVERY_CLOSE_TIMEOUT: Duration = Duration::from_secs(6);
const AP_RECOVERY_SCROLL_SETTLE: Duration = Duration::from_millis(500);
const CONFIRM_RETRIES: u8 = 2;
/// Five readings in total. Nothing has been tapped while a quote is unread.
const QUOTE_REREADS: u8 = 4;
const ROW_READS: u8 = 3;
/// Shared by both copper apples while one list is open.
const BOTTOM_PAGE_RETRIES: u8 = 2;
const UNVERIFIED_STOCK: &str = "未能识别已配置苹果的库存状态，已暂停核对";
const CONFIRM_RETRY_SETTLE: Duration = Duration::from_millis(400);
const MAX_AP_RECHECKS: u8 = 6;
pub(crate) const AP_RECOVERY_TAP_SETTLE: Duration = Duration::from_millis(500);

pub(crate) fn ap_recovery_confirm_wait_duration(wait_ms: u32) -> Duration {
    Duration::from_millis(u64::from(
        wait_ms.max(crate::commands::settings::AP_RECOVERY_CONFIRM_WAIT_MS_MIN),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApRecoveryPage {
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ApRecoveryTemplate {
    pub(crate) item: ApRecoveryItem,
    pub(crate) page: ApRecoveryPage,
    pub(crate) label: &'static str,
    pub(crate) template_key: &'static str,
}

pub(crate) fn ap_recovery_list_label_probes(
    server: Server,
) -> &'static [(&'static str, Option<f64>)] {
    const JP_PROBES: &[(&str, Option<f64>)] = &[(AP_RECOVERY_LIST_LABEL_TEMPLATE, None)];
    const CN_PROBES: &[(&str, Option<f64>)] = &[
        (AP_RECOVERY_LIST_LABEL_TEMPLATE, None),
        (
            AP_RECOVERY_LIST_LABEL_NEW_TEMPLATE,
            Some(AP_RECOVERY_LIST_LABEL_NEW_REFERENCE_WIDTH),
        ),
    ];

    match server {
        Server::Jp => JP_PROBES,
        Server::Cn => CN_PROBES,
        Server::Tw => &[(AP_RECOVERY_LIST_LABEL_TEMPLATE, Some(1920.0))],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApRecoveryCloseObservation {
    StillOpen,
    Closed,
    Obscured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ApRecoveryUseOutcome {
    Confirmed(RecoverySpend),
    Pending(RecoverySpend),
    Failed,
}

pub(crate) fn resolve_pending_ap_recovery_item<T>(
    pending: Option<T>,
    screen: Screen,
) -> (Option<T>, Option<T>) {
    let Some(item) = pending else {
        return (None, None);
    };
    match screen {
        Screen::Unknown => (Some(item), None),
        Screen::APRecovery => (None, None),
        _ => (None, Some(item)),
    }
}

pub(crate) fn classify_ap_recovery_close_observation(screen: Screen) -> ApRecoveryCloseObservation {
    match screen {
        Screen::APRecovery => ApRecoveryCloseObservation::StillOpen,
        Screen::Unknown => ApRecoveryCloseObservation::Obscured,
        _ => ApRecoveryCloseObservation::Closed,
    }
}

pub(crate) fn ap_recovery_confirm_point(item: ApRecoveryItem) -> Point {
    match item {
        ApRecoveryItem::Rainbow | ApRecoveryItem::Gold => AP_RECOVERY_CONFIRM_UPPER,
        ApRecoveryItem::Silver | ApRecoveryItem::Bronze | ApRecoveryItem::Copper => {
            AP_RECOVERY_CONFIRM_LOWER
        }
    }
}

pub(crate) fn ap_recovery_template(item: ApRecoveryItem) -> ApRecoveryTemplate {
    match item {
        // Frontend `Rainbow` maps to the premium Saint Quartz recovery option.
        ApRecoveryItem::Rainbow => ApRecoveryTemplate {
            item,
            page: ApRecoveryPage::Top,
            label: "圣晶石",
            template_key: "items/item_saint_quartz",
        },
        ApRecoveryItem::Gold => ApRecoveryTemplate {
            item,
            page: ApRecoveryPage::Top,
            label: "黄金苹果",
            template_key: "items/item_apple_gold",
        },
        ApRecoveryItem::Silver => ApRecoveryTemplate {
            item,
            page: ApRecoveryPage::Top,
            label: "白银苹果",
            template_key: "items/item_apple_silver",
        },
        ApRecoveryItem::Bronze => ApRecoveryTemplate {
            item,
            page: ApRecoveryPage::Bottom,
            label: "青铜苹果",
            template_key: "items/item_apple_bronzed_cobalt",
        },
        ApRecoveryItem::Copper => ApRecoveryTemplate {
            item,
            page: ApRecoveryPage::Bottom,
            label: "赤铜苹果",
            template_key: "items/item_apple_bronze",
        },
    }
}

/// Plan in spending order, not page order. Quartz may require a second visit to Top.
pub(crate) fn ap_recovery_plan(
    available: &[ApRecoveryItem],
    order: ApRecoveryOrder,
) -> Vec<(ApRecoveryTemplate, Option<(Point, Point)>)> {
    use ApRecoveryItem::*;
    let priority = match order {
        ApRecoveryOrder::LargeFirst => [Gold, Silver, Bronze, Copper, Rainbow],
        ApRecoveryOrder::SmallFirst => [Copper, Bronze, Silver, Gold, Rainbow],
    };
    let mut page = ApRecoveryPage::Top;
    priority
        .into_iter()
        .filter(|item| available.contains(item))
        .map(|item| {
            let template = ap_recovery_template(item);
            let swipe = (template.page != page).then_some(match template.page {
                ApRecoveryPage::Bottom => (AP_RECOVERY_SCROLL_FROM, AP_RECOVERY_SCROLL_TO),
                ApRecoveryPage::Top => (AP_RECOVERY_SCROLL_TO, AP_RECOVERY_SCROLL_FROM),
            });
            page = template.page;
            (template, swipe)
        })
        .collect()
}

pub(crate) fn available_ap_recovery_items(
    configured: &[ApRecoveryItem],
    limits: ApRecoveryLimits,
    usage: &BattleRunApRecoveryUsage,
) -> Vec<ApRecoveryItem> {
    configured
        .iter()
        .copied()
        .filter(|item| {
            limits
                .get(*item)
                .is_none_or(|limit| usage.get(*item) < limit)
        })
        .collect()
}

impl Runner {
    // Only an unsent repeat belongs to the already settled battle. Once
    // Repeat has been sent, a stop request applies to the new battle.
    fn finish_if_no_repeat_due(&self) -> bool {
        if !self.repeat_decision_pending() || self.may_repeat_after(self.completed_mission_runs) {
            return false;
        }
        if !self.is_cancelled() {
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
            self.emit(
                "APRecovery",
                "本场已结算，无需再次出击，已结束任务并保留回复弹窗",
            );
        }
        true
    }

    fn can_defer_to_ap_recovery(&self) -> bool {
        let mode_allows = if self.config.story_clear {
            self.server == Server::Cn
                && self.config.story_push_allow_apple_recovery
                && self.config.story_apple_attempts < STORY_APPLE_ATTEMPT_LIMIT
        } else {
            !self.config.chapter_clear
        };
        mode_allows
            && !self.config.scheduler_zero_spend
            && !apple_only_recovery_items(&self.available_ap_recovery_items()).is_empty()
    }

    /// Discard the interrupted action. A veto never authorizes a recovery tap:
    /// only the main loop can accept a fresh APRecovery observation.
    pub(super) fn guard_ap_prompt(&mut self) -> GuardedPoll {
        if self.is_cancelled() || self.finish_if_no_repeat_due() {
            return GuardedPoll::Stop(None);
        }
        if !self.can_defer_to_ap_recovery() {
            self.progress.lock_or_recover().ap_recovery_seen = true;
            self.fail_action(
                "APRecovery",
                "操作",
                "检测到 AP 恢复弹窗，未授权或苹果额度已用完，已安全暂停，绝不消耗苹果或圣晶石"
                    .into(),
            );
            return GuardedPoll::Stop(None);
        }
        if self.touch.ap_rechecks >= MAX_AP_RECHECKS {
            self.fail_action(
                "APRecovery",
                "核对行动力回复画面",
                "连续识别到 AP 回复提示，但无法确认回复页面，已停止点击，请核对游戏画面".into(),
            );
            return GuardedPoll::Stop(None);
        }
        self.touch.ap_rechecks += 1;
        if self.touch.ap_rechecks == 1 {
            self.emit(
                "APRecovery",
                "检测到 AP 回复弹窗，已拦截普通操作，等待重新识别后按配置使用苹果",
            );
        }
        GuardedPoll::Reobserve
    }

    pub(super) fn recheck_ap_prompt(&mut self, screen: Screen) -> AutomationResult<GuardedPoll> {
        if self.touch.ap_rechecks == 0 || screen == Screen::APRecovery {
            self.touch.ap_rechecks = 0;
            return Ok(GuardedPoll::Proceed);
        }
        // A still-visible background label alone cannot end a veto. Re-read
        // the dialog even when that page would otherwise wait without tapping.
        let body = self
            .observations()
            .ordinary_dialog(click_firewall::DIALOG_AREA)
            .recoverable()?;
        if let Ok(body) = body {
            let ap = contains_ap_recovery_prompt(&body.fragments);
            if contains_explicit_revive_prompt(&body.fragments)
                || (ap && contains_defeat_revive_prompt(&body.fragments))
            {
                return Err(click_firewall::REVIVE_VETO.into());
            }
            if screen != Screen::Unknown && !ap {
                self.touch.ap_rechecks = 0;
                return Ok(GuardedPoll::Proceed);
            }
        }
        Ok(self.guard_ap_prompt())
    }

    pub(crate) fn available_ap_recovery_items(&self) -> Vec<ApRecoveryItem> {
        available_ap_recovery_items(
            &self.config.ap_recovery_items,
            self.config.ap_recovery_limits,
            &self.ap_recovery_usage,
        )
    }

    pub(crate) fn find_ap_recovery_item(
        &mut self,
        item: ApRecoveryTemplate,
    ) -> AutomationResult<ApRecoveryRow> {
        Ok(self.sidecar().find_enabled_ap_recovery_item(
            None,
            item.template_key,
            AP_RECOVERY_ITEMS_REGION,
            AP_RECOVERY_ITEM_THRESHOLD,
        )?)
    }

    /// A missing icon says nothing about stock, so read a few more frames
    /// before giving up on the row.
    fn read_ap_recovery_row(
        &mut self,
        item: ApRecoveryTemplate,
    ) -> AutomationResult<ApRecoveryRow> {
        for read in 0..ROW_READS {
            if read > 0 {
                self.clock.sleep(AP_RECOVERY_SCROLL_SETTLE);
            }
            if self.is_cancelled() {
                return Err("操作已取消".into());
            }
            let row = self.find_ap_recovery_item(item)?;
            if row != ApRecoveryRow::Unverified {
                return Ok(row);
            }
        }
        Ok(ApRecoveryRow::Unverified)
    }

    pub(crate) fn ap_recovery_list_visible(&mut self) -> AutomationResult<bool> {
        for &(template_key, reference_width) in ap_recovery_list_label_probes(self.server) {
            let found = match reference_width {
                Some(reference_width) => self.sidecar().find_element_with_reference_width(
                    None,
                    template_key,
                    AP_RECOVERY_ITEMS_REGION,
                    0.8,
                    reference_width,
                )?,
                None => self.sidecar().find_element(
                    None,
                    template_key,
                    AP_RECOVERY_ITEMS_REGION,
                    0.8,
                )?,
            };
            if found.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn tap_ap_recovery_item(
        &mut self,
        item: ApRecoveryTemplate,
        point: Point,
    ) -> AutomationResult<ApRecoveryUseOutcome> {
        self.emit("APRecovery", &format!("行动力不足，使用{}", item.label));
        self.try_gesture(Gesture::Tap(point), Intent::Recovery(Some(item.item)))?;
        // The quantity dialog is not a separately recognized base screen.
        // Wait for its animation. The firewall still checks for a conflicting prompt.
        let deadline = self.clock.now()
            + ap_recovery_confirm_wait_duration(self.config.ap_recovery_confirm_wait_ms);
        while self.clock.now() < deadline {
            if self.is_cancelled() {
                return Err("操作已取消".into());
            }
            self.clock.sleep(
                deadline
                    .saturating_duration_since(self.clock.now())
                    .min(Duration::from_millis(50)),
            );
        }
        if self.is_cancelled() {
            return Err("操作已取消".into());
        }
        let story = self
            .config
            .story_clear
            .then(|| (self.app().clone(), self.cancel.clone()));
        self.confirm_ap_recovery_item(item.item, |quote, submit| {
            if let Some((app, cancel)) = &story {
                crate::commands::automation::cn_chapter_clear::reserve_story_apple(
                    app, cancel, quote.item, submit,
                )
            } else {
                submit()
            }
        })
    }

    fn confirm_ap_recovery_item(
        &mut self,
        item: ApRecoveryItem,
        mut authorize: impl FnMut(
            RecoverySpend,
            &mut dyn FnMut() -> Result<(), ConfirmFailure>,
        ) -> Result<(), ConfirmFailure>,
    ) -> AutomationResult<ApRecoveryUseOutcome> {
        let remaining = self
            .config
            .ap_recovery_limits
            .get(item)
            .map(|limit| limit.saturating_sub(self.ap_recovery_usage.get(item)));
        let mut retries = 0;
        let mut rereads = 0;
        let spend = loop {
            if self.is_cancelled() {
                return Err("操作已取消".into());
            }
            if self.finish_if_no_repeat_due() {
                return Ok(ApRecoveryUseOutcome::Failed);
            }
            if self.resume_pending() {
                return Err(checkpoint::UNPROVEN.into());
            }
            let stop_repeat = self
                .repeat_decision_pending()
                .then_some(self.stop_after_current.as_ref());
            let mut attempted = None;
            let result = self.touch.dispatch_checked(
                self.io.port(),
                &self.cancel,
                stop_repeat,
                Gesture::Tap(ap_recovery_confirm_point(item)),
                Intent::ConfirmRecovery(item, remaining),
                |quote, submit| {
                    authorize(quote, submit)?;
                    // Both paths commit here, before transport can lose its receipt.
                    attempted = Some(quote);
                    Ok(())
                },
            );
            if attempted.is_none() && self.finish_if_no_repeat_due() {
                return Ok(ApRecoveryUseOutcome::Failed);
            }
            if let Some(quote) = attempted.filter(|_| self.config.story_clear) {
                self.config.story_apple_attempts += 1;
                self.record_ap_recovery_usage(quote);
            }
            if attempted.is_none()
                && retries < CONFIRM_RETRIES
                && matches!(&result, Err(ConfirmFailure::FrameUnstable))
                && !self.is_cancelled()
            {
                retries += 1;
                self.emit(
                    "APRecovery",
                    &format!(
                        "确认弹窗仍在变化，稍候重新核对（第 {retries}/{CONFIRM_RETRIES} 次重试）…"
                    ),
                );
                self.clock.sleep(CONFIRM_RETRY_SETTLE);
                continue;
            }
            if attempted.is_none()
                && rereads < QUOTE_REREADS
                && matches!(&result, Err(ConfirmFailure::QuoteUnreadable(_)))
                && !self.is_cancelled()
            {
                rereads += 1;
                self.emit(
                    "APRecovery",
                    &format!("确认框文字未认全，未点击决定，换新画面重读（第 {rereads}/{QUOTE_REREADS} 次）…"),
                );
                self.clock.sleep(CONFIRM_RETRY_SETTLE);
                continue;
            }
            break result
                .map_err(|failure| failure.to_string())?
                .ok_or("未能核对回复道具确认信息")?;
        };
        self.clock.sleep(AP_RECOVERY_TAP_SETTLE);
        self.wait_for_ap_recovery_to_close(spend)
    }

    pub(super) fn wait_for_ap_recovery_to_close(
        &mut self,
        spend: RecoverySpend,
    ) -> AutomationResult<ApRecoveryUseOutcome> {
        let start = self.clock.now();
        loop {
            if self.is_cancelled() {
                return Ok(ApRecoveryUseOutcome::Failed);
            }
            match self.observations().screen().recoverable()? {
                Ok(screen) => match classify_ap_recovery_close_observation(screen) {
                    ApRecoveryCloseObservation::StillOpen => {}
                    ApRecoveryCloseObservation::Closed => {
                        return Ok(ApRecoveryUseOutcome::Confirmed(spend))
                    }
                    ApRecoveryCloseObservation::Obscured if self.config.story_clear => {}
                    ApRecoveryCloseObservation::Obscured => {
                        self.emit_debug("APRecovery", "确认后画面暂时无法识别，交回主循环处理");
                        return Ok(ApRecoveryUseOutcome::Pending(spend));
                    }
                },
                Err(err) if self.config.story_clear => return Err(err),
                Err(err) => {
                    eprintln!("[runner] APRecovery close wait detect failed: {err}");
                }
            }
            if self.clock.elapsed(start) >= AP_RECOVERY_CLOSE_TIMEOUT {
                if !self.config.story_clear {
                    self.emit_warn("APRecovery", "等待行动力回复页面关闭超时，返回主循环重试");
                }
                return Ok(ApRecoveryUseOutcome::Failed);
            }
            self.clock.sleep(AP_RECOVERY_CLOSE_POLL);
        }
    }

    pub(crate) fn resolve_pending_ap_recovery(&mut self, screen: Screen) {
        let (pending, confirmed) =
            resolve_pending_ap_recovery_item(self.pending_ap_recovery_item, screen);
        self.pending_ap_recovery_item = pending;
        if let Some(item) = confirmed {
            self.record_ap_recovery_usage(item);
        }
    }

    /// False means the list is gone and the main loop has to look again.
    fn drag_ap_recovery_list(
        &mut self,
        (from, to): (Point, Point),
    ) -> AutomationResult<bool> {
        let drag = Gesture::Swipe(from, to, 350, None);
        if let Err(err) = self.try_gesture(drag, Intent::Recovery(None)) {
            if err == click_firewall::STALE_RECOVERY_LIST {
                self.emit("APRecovery", &err);
                return Ok(false);
            }
            return Err(err.into());
        }
        self.clock.sleep(AP_RECOVERY_SCROLL_SETTLE);
        Ok(true)
    }

    // None means every configured row was checked and disabled. A missing
    // icon or an unclassified row is a recognition error, never empty stock.
    fn recover_from_visible_list(&mut self) -> AutomationResult<Option<ApRecoveryUseOutcome>> {
        let plan = ap_recovery_plan(
            &self.available_ap_recovery_items(),
            self.config.ap_recovery_order,
        );
        let mut unverified = false;
        let mut drags_left = BOTTOM_PAGE_RETRIES;
        for (item, swipe) in plan {
            // Quartz is the last resort after apples run out, not after a misread.
            if unverified && item.item == ApRecoveryItem::Rainbow {
                break;
            }
            if self.finish_if_no_repeat_due() {
                return Ok(Some(ApRecoveryUseOutcome::Failed));
            }
            if let Some(drag) = swipe {
                self.emit(
                    "APRecovery",
                    match item.page {
                        ApRecoveryPage::Bottom => "滚动到下页查找回复道具",
                        ApRecoveryPage::Top => "返回上页查找回复道具",
                    },
                );
                if !self.drag_ap_recovery_list(drag)? {
                    return Ok(Some(ApRecoveryUseOutcome::Failed));
                }
            }
            let mut row = self.read_ap_recovery_row(item)?;
            // A busy emulator can drop the drag, leaving the list on the first
            // page where neither copper apple exists. Dragging a list that did
            // reach the bottom moves nothing, so repeating it is safe.
            while row == ApRecoveryRow::Unverified
                && item.page == ApRecoveryPage::Bottom
                && drags_left > 0
            {
                drags_left -= 1;
                if self.finish_if_no_repeat_due() {
                    return Ok(Some(ApRecoveryUseOutcome::Failed));
                }
                self.emit(
                    "APRecovery",
                    &format!("下页没有看到{}，重新滚动到底部", item.label),
                );
                let drag = (AP_RECOVERY_SCROLL_FROM, AP_RECOVERY_SCROLL_TO);
                if !self.drag_ap_recovery_list(drag)? {
                    return Ok(Some(ApRecoveryUseOutcome::Failed));
                }
                row = self.read_ap_recovery_row(item)?;
            }
            match row {
                ApRecoveryRow::Enabled(point) => {
                    if self.finish_if_no_repeat_due() {
                        return Ok(Some(ApRecoveryUseOutcome::Failed));
                    }
                    return self.tap_ap_recovery_item(item, point).map(Some);
                }
                ApRecoveryRow::Depleted => {}
                ApRecoveryRow::Unverified if self.config.story_clear => {
                    return Err(UNVERIFIED_STOCK.into());
                }
                ApRecoveryRow::Unverified => {
                    unverified = true;
                    self.emit_warn(
                        "APRecovery",
                        &format!("未能识别{}的库存状态，继续核对其他已配置道具", item.label),
                    );
                }
            }
        }
        if unverified {
            return Err(UNVERIFIED_STOCK.into());
        }
        Ok(None)
    }

    fn wait_for_ap_list(&mut self) -> AutomationResult<bool> {
        let clock = self.clock.clone();
        let cancel = self.cancel.clone();
        let mut delayed = false;
        let visible = poll_ap_list(clock.as_ref(), &cancel, || {
            let found = self.ap_recovery_list_visible()?;
            delayed |= !found;
            Ok(found)
        })?;
        // A label found after an animation wait cannot reuse the screen
        // authorization from before the wait. The player may have left AP.
        if delayed && self.observations().screen()? != Screen::APRecovery {
            return Ok(false);
        }
        if !visible && !self.config.story_clear {
            // The fixed confirmation can match APRecovery but hide every
            // list label. Never confirm a selection we did not make.
            return Err("未能确认回复列表，请核对是否已有打开的确认框".into());
        }
        Ok(visible)
    }

    fn story_ap_attempt(&mut self) -> AutomationResult<StoryApRecoveryOutcome> {
        use StoryApRecoveryOutcome::*;
        if !self.config.story_push_allow_apple_recovery || self.config.scheduler_zero_spend {
            return Ok(Disabled);
        }
        if self.config.story_apple_attempts >= STORY_APPLE_ATTEMPT_LIMIT
            || self.available_ap_recovery_items().is_empty()
        {
            return Ok(DepletedOrLimitReached);
        }
        if !self.wait_for_ap_list()? {
            return Ok(ListNotReady);
        }
        Ok(story_recovery_result(self.recover_from_visible_list()?))
    }

    fn finish_story_ap_attempt(
        &mut self,
        result: AutomationResult<StoryApRecoveryOutcome>,
        attempts_before: u8,
    ) -> AutomationResult<()> {
        use StoryApRecoveryOutcome::*;
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) if self.is_cancelled() => {
                // Only a commit in this attempt counts. Earlier apples can
                // already be on the ledger when a pre-submit stop arrives.
                if self.config.story_apple_attempts == attempts_before {
                    return Err(error);
                }
                UncertainOutcome
            }
            Err(error) => {
                self.progress.lock_or_recover().story_ap_recovery =
                    Some(FirewallOrRecognitionError(error.to_string()));
                return Err(error);
            }
        };
        {
            let mut progress = self.progress.lock_or_recover();
            progress.ap_recovery_seen = outcome != ConsumedAndClosed;
            progress.story_ap_recovery = Some(outcome.clone());
        }
        if let Some(message) = outcome.pause_reason() {
            return Err(message.into());
        }
        if outcome != ConsumedAndClosed || self.config.story_recovery_only {
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        }
        Ok(())
    }

    fn finish_out_of_ap(&self, reason: &'static str) {
        self.progress.lock_or_recover().stop_reason = Some(reason);
        self.emit("APRecovery", &format!("{reason}，停止"));
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
    }

    pub(crate) fn handle_ap_recovery(&mut self) -> AutomationResult<()> {
        // The stop flag can change between the veto and this fresh AP frame.
        if self.finish_if_no_repeat_due() {
            return Ok(());
        }
        if self.config.story_clear {
            let attempts_before = self.config.story_apple_attempts;
            let result = self.story_ap_attempt();
            return self.finish_story_ap_attempt(result, attempts_before);
        }
        if self.config.ap_recovery_items.is_empty() {
            self.finish_out_of_ap("行动力不足且未配置自动吃苹果");
            return Ok(());
        }

        if self.available_ap_recovery_items().is_empty() {
            self.finish_out_of_ap("所有已配置苹果均已达到使用上限");
            return Ok(());
        }

        if self.config.scheduler_zero_spend || self.config.chapter_clear {
            self.fail_action(
                "APRecovery",
                "回复行动力",
                "当前任务禁止使用回复道具，已安全暂停".into(),
            );
            return Ok(());
        }

        let list = if self.server == Server::Cn {
            self.wait_for_ap_list()
        } else {
            self.ap_recovery_list_visible()
        };
        match list.recoverable()? {
            Ok(true) => {}
            Ok(false) if self.server == Server::Cn => return Ok(()),
            Ok(false) => {
                self.emit("APRecovery", "未定位到道具列表，等待重试…");
                self.clock.sleep(ACTION_DELAY);
                return Ok(());
            }
            Err(err) => {
                self.fail_action("APRecovery", "定位道具列表", err.to_string());
                return Ok(());
            }
        }

        match self.recover_from_visible_list().recoverable()? {
            Ok(Some(ApRecoveryUseOutcome::Confirmed(spend))) => {
                self.battle_result_continue_waiting_since = None;
                self.record_ap_recovery_usage(spend)
            }
            Ok(Some(ApRecoveryUseOutcome::Pending(spend))) => {
                self.battle_result_continue_waiting_since = None;
                self.pending_ap_recovery_item = Some(spend)
            }
            Ok(Some(ApRecoveryUseOutcome::Failed)) => {}
            Ok(None) => self.finish_out_of_ap("所有已配置苹果数量不足"),
            Err(error) => self.fail_action("APRecovery", "回复行动力", error.to_string()),
        }
        Ok(())
    }
}

pub(super) fn story_recovery_result(
    result: Option<ApRecoveryUseOutcome>,
) -> StoryApRecoveryOutcome {
    match result {
        Some(ApRecoveryUseOutcome::Confirmed(_)) => StoryApRecoveryOutcome::ConsumedAndClosed,
        Some(_) => StoryApRecoveryOutcome::UncertainOutcome,
        None => StoryApRecoveryOutcome::DepletedOrLimitReached,
    }
}

fn poll_ap_list(
    clock: &dyn clock::Clock,
    cancel: &AtomicBool,
    mut visible: impl FnMut() -> AutomationResult<bool>,
) -> AutomationResult<bool> {
    for poll in 0..8 {
        if poll > 0 {
            clock.sleep(Duration::from_millis(500));
        }
        if cancel.load(Ordering::Acquire) {
            return Err("操作已取消".into());
        }
        if visible()? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[test]
fn animated_apple_list_has_bounded_retries_and_preserves_recognition_errors() {
    use crate::runner::clock::{Clock, VirtualClock};
    let cancel = AtomicBool::new(false);
    for ready in [Some(3), Some(8), None] {
        let clock = VirtualClock::default();
        let start = clock.now();
        let mut polls = 0;
        let visible = poll_ap_list(&clock, &cancel, || {
            polls += 1;
            Ok(Some(polls) == ready)
        })
        .unwrap();
        assert_eq!(visible, ready.is_some());
        assert_eq!(polls, ready.unwrap_or(8));
        assert!(clock.elapsed(start) < Duration::from_secs(4));
    }
    let error = poll_ap_list(&VirtualClock::default(), &cancel, || {
        Err("OCR 读取失败".into())
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "OCR 读取失败");
}

#[cfg(test)]
mod confirmation_tests {
    use super::*;
    use crate::runner::clock::{Clock, VirtualClock};
    use serde_json::json;

    const GOLD: ApRecoveryItem = ApRecoveryItem::Gold;
    const QUOTE: &str = "消耗1个黄金果实，回复行动力，是否执行？决定";
    const ROW: Point = Point::new(0.3, 0.4);

    #[derive(Default)]
    struct Trace {
        selections: usize,
        attempts: usize,
        verifications: usize,
        taps: usize,
        lost_receipt: bool,
        cancel_on_tap: Option<Arc<AtomicBool>>,
        stop_on_second_check: Option<Arc<AtomicBool>>,
    }

    const SILVER: ApRecoveryItem = ApRecoveryItem::Silver;
    const SILVER_QUOTE: &str = "白银果实的消耗数：1个，是否执行消耗白银果实来回复行动力？决定";

    struct Touch(Arc<Mutex<Trace>>, Point);

    impl TouchBackend for Touch {
        fn name(&self) -> &'static str {
            "AP test"
        }
        fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
            let mut trace = self.0.lock().unwrap();
            if (x, y) == ROW.to_physical(1920, 1080) {
                trace.selections += 1;
                return Ok(());
            }
            assert_eq!((x, y), self.1.to_physical(1920, 1080));
            trace.taps += 1;
            if let Some(cancel) = &trace.cancel_on_tap {
                cancel.store(true, Ordering::Release);
            }
            // Even an identical transport error must not replay a submitted tap.
            if trace.lost_receipt {
                return Err(click_firewall::STALE_CONFIRM.into());
            }
            Ok(())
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

    fn runner(
        story: bool,
        stale: usize,
        late: bool,
        text: &'static str,
    ) -> (Runner, Arc<Mutex<Trace>>) {
        scripted_runner(story, GOLD, stale, late, text, "frame_unstable")
    }

    fn scripted_runner(
        story: bool,
        item: ApRecoveryItem,
        vetoes: usize,
        late: bool,
        text: &'static str,
        reason: &'static str,
    ) -> (Runner, Arc<Mutex<Trace>>) {
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.ap_recovery_items = vec![item];
        config.ap_recovery_confirm_wait_ms = 1000;
        config.story_clear = story;
        config.chapter_clear = story;
        config.story_push_allow_apple_recovery = story;
        let trace = Arc::new(Mutex::new(Trace::default()));
        let log = trace.clone();
        let icon = (item == SILVER).then_some(ap_recovery_template(item).template_key);
        let cv = SidecarClient::scripted_stream(move |req| {
            let mut trace = log.lock().unwrap();
            let attempt = trace.attempts;
            match req["cmd"].as_str().unwrap() {
                "freeze_stream_frame" => {
                    trace.attempts += 1;
                    Ok(
                        json!({"ok":true, "streamAlive":true, "frameId":trace.attempts * 10,
                              "width":1920, "height":1080}),
                    )
                }
                "clear_frozen_frame" | "stop_stream" => Ok(json!({"ok":true})),
                "detect" if trace.taps == 1 => Ok(json!({"screen":"TeamConfirm"})),
                "detect" if reason == "initial_screen" => Ok(json!({"screen":"Battle"})),
                "detect" if reason == "initial_icon" => Ok(json!({
                    "screen":"APRecovery", "apSliderTemplate":ap_recovery_template(ApRecoveryItem::Bronze).template_key
                })),
                "detect" => Ok(json!({"screen":"APRecovery", "apSliderTemplate":icon})),
                "ocr_region" => {
                    let text = if attempt == 0 {
                        "行动力回复"
                    } else {
                        text
                    };
                    if text.is_empty() {
                        return Err("OCR 读取失败".into());
                    }
                    Ok(
                        json!({"fragments":[{"text":text, "region":req["region"], "ocrConfidence":0.99}]}),
                    )
                }
                "read_region_luma" => Ok(json!({"ok":true,
                    "meanLuma":if reason == "invalid_luma" { 256 } else { 110 }})),
                "verify_confirmation" => {
                    trace.verifications += 1;
                    if trace.verifications == 2 {
                        if let Some(flag) = &trace.stop_on_second_check {
                            flag.store(true, Ordering::Release);
                        }
                    }
                    assert_eq!(req["screen"], "APRecovery");
                    assert_eq!(req["apSliderTemplate"], json!(icon));
                    let after = req["afterFrameId"].as_u64().unwrap();
                    if attempt <= vetoes && after % 10 == u64::from(late) {
                        return match reason {
                            "decoder" => Err("decoder stopped".into()),
                            "legacy" => Ok(json!({"ok":false, "error":"stale confirmation"})),
                            _ => Ok(
                                json!({"ok":false, "error":"stale confirmation", "reason":reason}),
                            ),
                        };
                    }
                    Ok(json!({"ok":true, "frameId":after + 1}))
                }
                cmd => panic!("unexpected command {cmd}"),
            }
        });
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(VirtualClock::default()),
            Box::new(cv),
            Box::new(Touch(trace.clone(), ap_recovery_confirm_point(item))),
        );
        runner.touch.observe(Screen::APRecovery);
        (runner, trace)
    }

    #[test]
    fn stop_on_final_ap_check_only_blocks_an_unsent_repeat() {
        for sent in [false, true] {
            let (mut r, trace) = runner(false, 0, false, QUOTE);
            r.config.repeat_mission = true;
            r.config.max_mission_runs = Some(2);
            r.completed_mission_runs = 1;
            r.battle_result_continue_accounted = true;
            r.battle_result_continue_handled = sent;
            trace.lock().unwrap().stop_on_second_check = Some(r.stop_after_current.clone());
            let outcome = r
                .tap_ap_recovery_item(ap_recovery_template(GOLD), ROW)
                .unwrap();
            let trace = trace.lock().unwrap();
            assert_eq!((trace.selections, trace.verifications), (1, 2));
            assert_eq!(trace.taps, usize::from(sent));
            if sent {
                assert!(matches!(outcome, ApRecoveryUseOutcome::Confirmed(_)));
                assert_eq!(*r.state.lock_or_recover(), RunnerState::Running);
            } else {
                assert_eq!(outcome, ApRecoveryUseOutcome::Failed);
                assert_eq!(*r.state.lock_or_recover(), RunnerState::Finished);
                assert_eq!(r.ap_recovery_usage.gold, 0);
            }
        }
    }

    #[test]
    fn transient_stale_confirmation_rechecks_without_reselecting_or_double_counting() {
        for stale in 0..=2 {
            let (mut r, trace) = runner(false, stale, false, QUOTE);
            let start = r.clock.now();
            let outcome = r
                .tap_ap_recovery_item(ap_recovery_template(GOLD), ROW)
                .unwrap();
            let ApRecoveryUseOutcome::Confirmed(spend) = outcome else {
                panic!("expected closure")
            };
            assert_eq!(r.ap_recovery_usage.gold, 0);
            r.record_ap_recovery_usage(spend);
            assert_eq!(r.ap_recovery_usage.gold, 1);
            let trace = trace.lock().unwrap();
            assert_eq!(
                (trace.selections, trace.attempts, trace.taps),
                (1, stale + 1, 1)
            );
            assert_eq!(
                r.clock.elapsed(start),
                Duration::from_millis(1500 + 400 * stale as u64)
            );
        }
    }

    #[test]
    fn same_silver_slider_can_stabilize_on_the_third_check() {
        let (mut r, trace) =
            scripted_runner(false, SILVER, 2, false, SILVER_QUOTE, "frame_unstable");
        let start = r.clock.now();
        let result = r
            .confirm_ap_recovery_item(SILVER, |_, submit| submit())
            .unwrap();
        assert_eq!(
            result,
            ApRecoveryUseOutcome::Confirmed(RecoverySpend {
                item: SILVER,
                quantity: 1,
            })
        );
        assert_eq!(r.clock.elapsed(start), Duration::from_millis(1300));
        let trace = trace.lock().unwrap();
        assert_eq!((trace.attempts, trace.verifications, trace.taps), (3, 4, 1));
    }

    #[test]
    fn confirmation_rejects_initial_conflicts_and_hard_decoder_vetoes_without_retry() {
        for (item, reason) in [
            (SILVER, "initial_screen"),
            (SILVER, "initial_icon"),
            (GOLD, "invalid_luma"),
            (SILVER, "item_mismatch"),  // Silver to bronze
            (SILVER, "screen_changed"), // Silver to battle
            (GOLD, "item_mismatch"),    // Gold to Saint Quartz
            (GOLD, "detect_error"),
            (GOLD, "stream_error"),
            (SILVER, "churn_unverified"),
            (GOLD, "decoder"),
            (GOLD, "legacy"),
            (GOLD, "unknown_reason"),
        ] {
            let text = if item == SILVER { SILVER_QUOTE } else { QUOTE };
            for late in [false, true] {
                let (mut r, trace) = scripted_runner(true, item, 1, late, text, reason);
                let start = r.clock.now();
                let error = r
                    .confirm_ap_recovery_item(item, |_, submit| submit())
                    .unwrap_err();
                assert_eq!(error.to_string(), click_firewall::STALE_CONFIRM, "{reason}");
                assert_eq!(r.clock.elapsed(start), Duration::ZERO);
                assert_eq!(
                    (r.config.story_apple_attempts, r.ap_recovery_usage.apples()),
                    (0, 0)
                );
                let trace = trace.lock().unwrap();
                assert_eq!((trace.attempts, trace.taps), (1, 0), "{reason}");
                let initial = matches!(reason, "initial_screen" | "initial_icon" | "invalid_luma");
                assert_eq!(
                    trace.verifications,
                    if initial { 0 } else { 1 + usize::from(late) }
                );
            }
        }
    }

    #[test]
    fn persistent_stale_confirmation_stops_after_three_checks_without_a_tap() {
        for story in [false, true] {
            let (mut r, trace) = runner(story, 3, true, QUOTE);
            let start = r.clock.now();
            let error = r
                .confirm_ap_recovery_item(GOLD, |_, submit| submit())
                .unwrap_err();
            assert_eq!(error.to_string(), click_firewall::STALE_CONFIRM);
            assert_eq!(r.clock.elapsed(start), Duration::from_millis(800));
            let trace = trace.lock().unwrap();
            assert_eq!((trace.attempts, trace.taps), (3, 0));
            assert_eq!(
                (r.ap_recovery_usage.gold, r.config.story_apple_attempts),
                (0, 0)
            );
        }
    }

    #[test]
    fn unsafe_unreadable_or_over_budget_confirmation_never_retries() {
        for text in [
            "消耗1个圣晶石",
            "令咒",
            "是否续关",
            "消耗1个白银果实，回复行动力，是否执行？决定",
            "",
            QUOTE,
        ] {
            let (mut r, trace) = runner(false, 0, false, text);
            if text == QUOTE {
                r.config.ap_recovery_limits.gold = Some(0);
            }
            let start = r.clock.now();
            let error = r
                .confirm_ap_recovery_item(GOLD, |_, _| panic!("unexpected submission"))
                .unwrap_err();
            assert_ne!(error.to_string(), click_firewall::STALE_CONFIRM);
            assert_eq!(r.clock.elapsed(start), Duration::ZERO);
            let trace = trace.lock().unwrap();
            assert_eq!((trace.attempts, trace.taps), (1, 0));
        }
    }

    #[test]
    fn clipped_quote_over_another_page_or_item_is_not_read_again() {
        const CLIPPED: &str = "白银果实的消耗数：1个，是否执行消耗白银果实来回复行动力？";
        for (reason, readings) in [
            ("initial_screen", 1),
            ("initial_icon", 1),
            ("frame_unstable", 5),
        ] {
            let (mut r, trace) = scripted_runner(false, SILVER, 0, false, CLIPPED, reason);
            assert!(r
                .confirm_ap_recovery_item(SILVER, |_, _| panic!("unexpected submission"))
                .is_err());
            let trace = trace.lock().unwrap();
            assert_eq!((trace.attempts, trace.taps), (readings, 0), "{reason}");
        }
    }

    #[test]
    fn story_rechecks_before_reservation_or_after_clean_rollback_and_commits_once() {
        for late in [false, true] {
            let (mut r, trace) = runner(true, 2, late, QUOTE);
            let mut reservations = 0;
            let mut committed = 0;
            let outcome = r
                .confirm_ap_recovery_item(GOLD, |quote, submit| {
                    assert_eq!((quote.item, quote.quantity), (GOLD, 1));
                    reservations += 1;
                    submit()?;
                    committed += 1;
                    Ok(())
                })
                .unwrap();
            assert_eq!(
                story_recovery_result(Some(outcome)),
                StoryApRecoveryOutcome::ConsumedAndClosed
            );
            assert_eq!((reservations, committed), (if late { 3 } else { 1 }, 1));
            assert_eq!(
                (r.ap_recovery_usage.gold, r.config.story_apple_attempts),
                (1, 1)
            );
            let trace = trace.lock().unwrap();
            assert_eq!((trace.attempts, trace.taps), (3, 1));
        }
    }

    #[test]
    fn failed_rollback_or_lost_touch_receipt_never_retries() {
        for story in [true, false] {
            let (mut r, trace) = runner(story, 0, false, QUOTE);
            trace.lock().unwrap().lost_receipt = true;
            let error = r
                .confirm_ap_recovery_item(GOLD, |_, submit| submit())
                .unwrap_err();
            assert_eq!(error.to_string(), click_firewall::STALE_CONFIRM);
            let trace = trace.lock().unwrap();
            assert_eq!((trace.attempts, trace.taps), (1, 1));
            assert_eq!(r.config.story_apple_attempts, u8::from(story));
            assert_eq!(r.ap_recovery_usage.gold, u32::from(story));
        }
        let (mut r, trace) = runner(true, 1, true, QUOTE);
        let error = r
            .confirm_ap_recovery_item(GOLD, |_, submit| {
                submit().map_err(|err| format!("{err}；撤回失败，已保留本次额度占用").into())
            })
            .unwrap_err();
        assert!(error.to_string().contains("撤回失败"));
        let trace = trace.lock().unwrap();
        assert_eq!((trace.attempts, trace.taps), (1, 0));
    }

    #[test]
    fn cancellation_after_dispatch_still_preserves_the_uncertain_story_charge() {
        let (mut r, trace) = runner(true, 0, false, QUOTE);
        let attempts_before = r.config.story_apple_attempts;
        trace.lock().unwrap().cancel_on_tap = Some(r.cancel.clone());
        let outcome = r
            .confirm_ap_recovery_item(GOLD, |_, submit| submit())
            .unwrap();
        let result = story_recovery_result(Some(outcome));
        assert_eq!(result, StoryApRecoveryOutcome::UncertainOutcome);
        assert!(r
            .finish_story_ap_attempt(Ok(result), attempts_before)
            .is_err());
        assert_eq!(
            r.progress.lock().unwrap().story_ap_recovery,
            Some(StoryApRecoveryOutcome::UncertainOutcome)
        );
        assert_eq!(r.ap_recovery_usage.gold, 1);
        assert_eq!(trace.lock().unwrap().taps, 1);
    }

    #[test]
    fn cancellation_with_lost_receipt_preserves_the_uncertain_story_charge() {
        let (mut r, trace) = runner(true, 0, false, QUOTE);
        let attempts_before = r.config.story_apple_attempts;
        {
            let mut trace = trace.lock().unwrap();
            trace.cancel_on_tap = Some(r.cancel.clone());
            trace.lost_receipt = true;
        }
        let result = r
            .confirm_ap_recovery_item(GOLD, |_, submit| submit())
            .map(|outcome| story_recovery_result(Some(outcome)));
        let error = r
            .finish_story_ap_attempt(result, attempts_before)
            .unwrap_err();
        let uncertain = StoryApRecoveryOutcome::UncertainOutcome;
        assert_eq!(
            r.progress.lock().unwrap().story_ap_recovery,
            Some(uncertain.clone())
        );
        assert_eq!(error.to_string(), uncertain.pause_reason().unwrap());
        assert_eq!(
            (r.ap_recovery_usage.gold, r.config.story_apple_attempts),
            (1, 1)
        );
        let trace = trace.lock().unwrap();
        assert_eq!((trace.attempts, trace.taps), (1, 1));
    }

    #[test]
    fn pre_submit_stop_does_not_mistake_an_earlier_story_apple_for_a_new_charge() {
        let (mut r, trace) = runner(true, 0, false, QUOTE);
        r.config.story_apple_attempts = 1;
        r.cancel.store(true, Ordering::Release);
        assert_eq!(
            r.handle_ap_recovery().unwrap_err().to_string(),
            "操作已取消"
        );
        assert_eq!(r.progress.lock().unwrap().story_ap_recovery, None);
        assert_eq!(r.config.story_apple_attempts, 1);
        assert_eq!(r.ap_recovery_usage.gold, 0);
        assert_eq!(trace.lock().unwrap().taps, 0);
    }

    #[test]
    fn cancellation_during_either_wait_does_not_report_an_uncertain_submission() {
        struct StopDuringWait(VirtualClock, Arc<AtomicBool>);
        impl Clock for StopDuringWait {
            fn now(&self) -> Instant {
                self.0.now()
            }
            fn sleep(&self, duration: Duration) {
                assert!(matches!(duration.as_millis(), 50 | 400));
                self.0.sleep(Duration::from_millis(50));
                self.1.store(true, Ordering::Release);
            }
        }
        for (story, initial) in [(false, false), (true, false), (true, true)] {
            let (mut r, trace) = runner(story, 1, false, QUOTE);
            let attempts_before = r.config.story_apple_attempts;
            r.clock = Arc::new(StopDuringWait(VirtualClock::default(), r.cancel.clone()));
            let start = r.clock.now();
            let result = if initial {
                r.tap_ap_recovery_item(ap_recovery_template(GOLD), ROW)
            } else {
                r.confirm_ap_recovery_item(GOLD, |_, _| panic!("unexpected submission"))
            };
            assert_eq!(result.as_ref().unwrap_err().to_string(), "操作已取消");
            if story {
                let attempt = result.map(|outcome| story_recovery_result(Some(outcome)));
                assert!(r.finish_story_ap_attempt(attempt, attempts_before).is_err());
                assert_eq!(r.progress.lock().unwrap().story_ap_recovery, None);
            }
            assert_eq!(r.clock.elapsed(start), Duration::from_millis(50));
            assert_eq!(
                (r.ap_recovery_usage.gold, r.config.story_apple_attempts),
                (0, 0)
            );
            let trace = trace.lock().unwrap();
            assert_eq!(
                (trace.selections, trace.attempts, trace.taps),
                (usize::from(initial), usize::from(!initial), 0)
            );
        }
    }
}
