//! AP recovery item mapping and page candidate ordering.

use super::click_firewall::{Gesture, Intent};
use super::*;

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
enum ApRecoveryUseOutcome {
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

pub(crate) fn ap_recovery_candidates_for_page(
    configured: &[ApRecoveryItem],
    page: ApRecoveryPage,
) -> Vec<ApRecoveryTemplate> {
    [
        ApRecoveryItem::Gold,
        ApRecoveryItem::Silver,
        ApRecoveryItem::Bronze,
        ApRecoveryItem::Copper,
        ApRecoveryItem::Rainbow,
    ]
    .into_iter()
    .filter(|item| configured.contains(item))
    .map(ap_recovery_template)
    .filter(|template| template.page == page)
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

    pub(crate) fn ap_recovery_candidates(&self, page: ApRecoveryPage) -> Vec<ApRecoveryTemplate> {
        ap_recovery_candidates_for_page(&self.available_ap_recovery_items(), page)
    }

    pub(crate) fn find_ap_recovery_item(
        &mut self,
        item: ApRecoveryTemplate,
    ) -> AutomationResult<Option<Point>> {
        Ok(self.sidecar().find_enabled_ap_recovery_item(
            None,
            item.template_key,
            AP_RECOVERY_ITEMS_REGION,
            AP_RECOVERY_ITEM_THRESHOLD,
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
        if !self.send_gesture(
            "APRecovery",
            "点击",
            Gesture::Tap(point),
            Intent::Recovery(Some(item.item)),
        ) {
            return Ok(ApRecoveryUseOutcome::Failed);
        }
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
        let spend = self
            .try_gesture(
                Gesture::Tap(ap_recovery_confirm_point(item.item)),
                Intent::ConfirmRecovery(item.item, remaining),
            )?
            .ok_or("未能核对回复道具确认信息")?;
        self.clock.sleep(AP_RECOVERY_TAP_SETTLE);
        self.wait_for_ap_recovery_to_close(spend)
    }

    fn wait_for_ap_recovery_to_close(
        &mut self,
        spend: RecoverySpend,
    ) -> AutomationResult<ApRecoveryUseOutcome> {
        let start = self.clock.now();
        loop {
            if self.is_cancelled() {
                return Ok(ApRecoveryUseOutcome::Failed);
            }
            match self.sidecar().detect(None).recoverable()? {
                Ok(screen) => match classify_ap_recovery_close_observation(screen) {
                    ApRecoveryCloseObservation::StillOpen => {}
                    ApRecoveryCloseObservation::Closed => {
                        return Ok(ApRecoveryUseOutcome::Confirmed(spend))
                    }
                    ApRecoveryCloseObservation::Obscured => {
                        self.emit_debug("APRecovery", "确认后画面暂时无法识别，交回主循环处理");
                        return Ok(ApRecoveryUseOutcome::Pending(spend));
                    }
                },
                Err(err) => {
                    eprintln!("[runner] APRecovery close wait detect failed: {err}");
                }
            }
            if self.clock.elapsed(start) >= AP_RECOVERY_CLOSE_TIMEOUT {
                self.emit_warn("APRecovery", "等待行动力回复页面关闭超时，返回主循环重试");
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

    fn finish_ap_recovery_attempt(&mut self, outcome: ApRecoveryUseOutcome) {
        match outcome {
            ApRecoveryUseOutcome::Confirmed(spend) => self.record_ap_recovery_usage(spend),
            ApRecoveryUseOutcome::Pending(spend) => self.pending_ap_recovery_item = Some(spend),
            ApRecoveryUseOutcome::Failed => {}
        }
    }

    pub(crate) fn handle_ap_recovery(&mut self) -> AutomationResult<()> {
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

        for item in self.ap_recovery_candidates(ApRecoveryPage::Top) {
            match self.find_ap_recovery_item(item).recoverable()? {
                Ok(Some(point)) => {
                    let outcome = self.tap_ap_recovery_item(item, point)?;
                    self.finish_ap_recovery_attempt(outcome);
                    return Ok(());
                }
                Ok(None) => {}
                Err(err) => {
                    self.fail_action(
                        "APRecovery",
                        &format!("识别{}", item.label),
                        err.to_string(),
                    );
                    return Ok(());
                }
            }
        }

        let bottom_items = self.ap_recovery_candidates(ApRecoveryPage::Bottom);
        if bottom_items.is_empty() {
            self.emit("APRecovery", "已配置苹果数量不足，停止");
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
            return Ok(());
        }

        self.emit("APRecovery", "上半页未找到可用道具，滚动到底部继续查找");
        if !self.send_gesture(
            "APRecovery",
            "滑动",
            Gesture::Swipe(AP_RECOVERY_SCROLL_FROM, AP_RECOVERY_SCROLL_TO, 350, None),
            Intent::Recovery(None),
        ) {
            return Ok(());
        }
        self.clock.sleep(AP_RECOVERY_SCROLL_SETTLE);

        for item in bottom_items {
            match self.find_ap_recovery_item(item).recoverable()? {
                Ok(Some(point)) => {
                    let outcome = self.tap_ap_recovery_item(item, point)?;
                    self.finish_ap_recovery_attempt(outcome);
                    return Ok(());
                }
                Ok(None) => {}
                Err(err) => {
                    self.fail_action(
                        "APRecovery",
                        &format!("识别{}", item.label),
                        err.to_string(),
                    );
                    return Ok(());
                }
            }
        }

        self.emit("APRecovery", "所有已配置苹果数量不足，停止");
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(())
    }
}
