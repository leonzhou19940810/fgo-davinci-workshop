//! AP recovery item mapping and page candidate ordering.

use super::click_firewall::{Gesture, Intent};
use super::*;
use crate::sync_util::MutexExt;

const AP_RECOVERY_CLOSE_POLL: Duration = Duration::from_millis(300);
const AP_RECOVERY_CLOSE_TIMEOUT: Duration = Duration::from_secs(6);
const AP_RECOVERY_SCROLL_SETTLE: Duration = Duration::from_millis(500);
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
    ) -> AutomationResult<Option<Point>> {
        let story = self.config.story_clear;
        Ok(self.sidecar().find_enabled_ap_recovery_item(
            None,
            item.template_key,
            AP_RECOVERY_ITEMS_REGION,
            AP_RECOVERY_ITEM_THRESHOLD,
            story,
        )?)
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
                return Ok(ApRecoveryUseOutcome::Failed);
            }
            self.clock.sleep(
                deadline
                    .saturating_duration_since(self.clock.now())
                    .min(Duration::from_millis(50)),
            );
        }
        if self.is_cancelled() {
            return Ok(ApRecoveryUseOutcome::Failed);
        }
        let remaining = self
            .config
            .ap_recovery_limits
            .get(item.item)
            .map(|limit| limit.saturating_sub(self.ap_recovery_usage.get(item.item)));
        let gesture = Gesture::Tap(ap_recovery_confirm_point(item.item));
        let intent = Intent::ConfirmRecovery(item.item, remaining);
        let spend = if self.config.story_clear {
            if self.resume_pending() {
                return Err(checkpoint::UNPROVEN.into());
            }
            let app = self.app().clone();
            let mut attempted = None;
            let result = self.touch.dispatch_checked(
                self.io.port(),
                &self.cancel,
                gesture,
                intent,
                |quote, submit| {
                    crate::commands::automation::cn_chapter_clear::reserve_story_apple(
                        &app,
                        &self.cancel,
                        quote.item,
                        submit,
                    )?;
                    attempted = Some(quote);
                    Ok(())
                },
            );
            if let Some(quote) = attempted {
                self.config.story_apple_attempts += 1;
                self.record_ap_recovery_usage(quote);
            }
            result?
        } else {
            self.try_gesture(gesture, intent)?
        }
        .ok_or("未能核对回复道具确认信息")?;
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

    // None means every configured row was checked and disabled. In story
    // mode a missing icon or an unclassified row is a recognition error.
    fn recover_from_visible_list(&mut self) -> AutomationResult<Option<ApRecoveryUseOutcome>> {
        let plan = ap_recovery_plan(
            &self.available_ap_recovery_items(),
            self.config.ap_recovery_order,
        );
        for (item, swipe) in plan {
            if let Some((from, to)) = swipe {
                self.emit(
                    "APRecovery",
                    match item.page {
                        ApRecoveryPage::Bottom => "滚动到下页查找回复道具",
                        ApRecoveryPage::Top => "返回上页查找回复道具",
                    },
                );
                if let Err(err) =
                    self.try_gesture(Gesture::Swipe(from, to, 350, None), Intent::Recovery(None))
                {
                    if err == click_firewall::STALE_RECOVERY_LIST {
                        self.emit("APRecovery", &err);
                        return Ok(Some(ApRecoveryUseOutcome::Failed));
                    }
                    return Err(err.into());
                }
                self.clock.sleep(AP_RECOVERY_SCROLL_SETTLE);
            }
            if let Some(point) = self.find_ap_recovery_item(item)? {
                return self.tap_ap_recovery_item(item, point).map(Some);
            }
        }
        Ok(None)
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
        let clock = self.clock.clone();
        let cancel = self.cancel.clone();
        if !poll_story_list(clock.as_ref(), &cancel, || self.ap_recovery_list_visible())? {
            return Ok(ListNotReady);
        }
        Ok(story_recovery_result(self.recover_from_visible_list()?))
    }

    fn finish_story_ap_attempt(
        &mut self,
        result: AutomationResult<StoryApRecoveryOutcome>,
    ) -> AutomationResult<()> {
        use StoryApRecoveryOutcome::*;
        let outcome = match result {
            Ok(outcome) => outcome,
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

    pub(crate) fn handle_ap_recovery(&mut self) -> AutomationResult<()> {
        if self.config.story_clear {
            let result = self.story_ap_attempt();
            return self.finish_story_ap_attempt(result);
        }
        if self.config.ap_recovery_items.is_empty() {
            self.emit("APRecovery", "行动力不足且未配置自动吃苹果，停止");
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
            return Ok(());
        }

        if self.available_ap_recovery_items().is_empty() {
            self.emit("APRecovery", "所有已配置苹果均已达到使用上限，停止");
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
            return Ok(());
        }

        match self.ap_recovery_list_visible().recoverable()? {
            Ok(true) => {}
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
                self.record_ap_recovery_usage(spend)
            }
            Ok(Some(ApRecoveryUseOutcome::Pending(spend))) => {
                self.pending_ap_recovery_item = Some(spend)
            }
            Ok(Some(ApRecoveryUseOutcome::Failed)) => {}
            Ok(None) => {
                self.emit("APRecovery", "所有已配置苹果数量不足，停止");
                self.transition_lifecycle(RunnerLifecycleEvent::Finished);
            }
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

fn poll_story_list(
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
        let visible = poll_story_list(&clock, &cancel, || {
            polls += 1;
            Ok(Some(polls) == ready)
        })
        .unwrap();
        assert_eq!(visible, ready.is_some());
        assert_eq!(polls, ready.unwrap_or(8));
        assert!(clock.elapsed(start) < Duration::from_secs(4));
    }
    let error = poll_story_list(&VirtualClock::default(), &cancel, || {
        Err("OCR 读取失败".into())
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "OCR 读取失败");
}
