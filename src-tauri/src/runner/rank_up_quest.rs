use super::*;
use crate::sync_util::MutexExt;

const TARGET_MATCH_THRESHOLD: f64 = 0.70;
const TARGET_SIGNATURE_WEIGHTS: [f64; 3] = [0.45, 0.40, 0.15];
const REQUIRED_STABLE_ROWS: u8 = 2;
const REQUIRED_MISSING_OBSERVATIONS: u8 = 2;
const MAX_TOP_SWIPES: u8 = 24;
const MAX_FORWARD_SWIPES: u8 = 24;
const QUEST_ROW_TAP_X_RATIO: f64 = 0.58;
const LIST_SCROLL_X: f64 = 0.75;
const LIST_SCROLL_TOP: f64 = 0.32;
const LIST_SCROLL_BOTTOM: f64 = 0.78;

fn rank_up_signature_template_size(frame_w: u32, frame_h: u32) -> (u32, u32) {
    // The reference is a full-screen ADB capture. The sidecar resizes first and
    // applies `templateCrop` second, so this must stay the full current frame
    // size rather than the small signature-region size.
    (frame_w, frame_h)
}

fn rank_up_transition_message(phase: RankUpQuestPhase) -> Option<&'static str> {
    match phase {
        RankUpQuestPhase::AwaitingDeparture => Some("等待进入助战选择页面…"),
        RankUpQuestPhase::AwaitingReturn => Some("等待返回强化任务页面…"),
        RankUpQuestPhase::NeedList | RankUpQuestPhase::InQuest => None,
    }
}

fn rank_up_list_is_return(phase: RankUpQuestPhase) -> bool {
    matches!(
        phase,
        RankUpQuestPhase::InQuest | RankUpQuestPhase::AwaitingReturn
    )
}

fn rank_up_list_return_needs_completion_record(phase: RankUpQuestPhase) -> bool {
    phase == RankUpQuestPhase::InQuest
}

const MAX_IGNORED_POST_RESULT_ATTACK_FLICKERS: u32 = 8;
const MAX_RANK_UP_COMPLETION_TAPS: u32 = 20;
pub(crate) const CN_RANK_UP_DIALOG_SAFETY_OCR_AREA: NormRect = NormRect {
    x: 0.12,
    y: 0.10,
    w: 0.76,
    h: 0.80,
};

fn contains_rank_up_defeat_or_retreat_prompt(fragments: &[crate::screen::OcrFragment]) -> bool {
    if contains_defeat_revive_prompt(fragments) {
        return true;
    }
    let joined: String = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.75)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    joined.contains("续关")
        || joined.contains("撤退")
        || joined.contains("继续战斗")
        || joined.contains("复活")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PostResultAttackDecision {
    /// Not in RankUpQuest post-result settlement; run normal Attack handling.
    ProceedNormal,
    /// Within the bounded 8-frame post-result flicker window; ignore Attack and probe completion UI.
    IgnoreAndProbeCompletion,
    /// Exhausted 8 frames while still in post-result settlement with no new battle entry;
    /// fail closed and pause safely without issuing any battle input.
    PauseSafely,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RankUpCompletionStep {
    NotHandled,
    Reobserve,
    HandledConfirmed,
    HandledFallback,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RankUpQuestPhase {
    NeedList,
    AwaitingDeparture,
    InQuest,
    AwaitingReturn,
}

pub(crate) struct RankUpQuestRuntime {
    pub(crate) config: RankUpQuestWorkflowConfig,
    pub(crate) phase: RankUpQuestPhase,
    departure_list_since: Option<Instant>,
    pub(crate) post_result_settlement_seen: bool,
    post_result_attack_flickers: u32,
    completion_taps: u32,
    stable_key: Option<String>,
    stable_count: u8,
    missing_count: u8,
    seeking_top: bool,
    top_swipes: u8,
    forward_swipes: u8,
    clicked_in_pass: bool,
}

impl RankUpQuestRuntime {
    pub(crate) fn new(config: RankUpQuestWorkflowConfig) -> Self {
        let seeking_top = config.mode == RankUpQuestMode::All;
        Self {
            config,
            phase: RankUpQuestPhase::NeedList,
            departure_list_since: None,
            post_result_settlement_seen: false,
            post_result_attack_flickers: 0,
            completion_taps: 0,
            stable_key: None,
            stable_count: 0,
            missing_count: 0,
            seeking_top,
            top_swipes: 0,
            forward_swipes: 0,
            clicked_in_pass: false,
        }
    }

    fn reset_stability(&mut self) {
        self.stable_key = None;
        self.stable_count = 0;
    }

    fn observe_row(&mut self, key: String) -> bool {
        if self.stable_key.as_deref() == Some(key.as_str()) {
            self.stable_count = self.stable_count.saturating_add(1);
        } else {
            self.stable_key = Some(key);
            self.stable_count = 1;
        }
        self.stable_count >= REQUIRED_STABLE_ROWS
    }

    fn row_key(row: &crate::screen::RankUpQuestRow) -> String {
        format!("{:.3}:{:.3}", row.region.x, row.region.y)
    }
}

impl Runner {
    pub(crate) fn rank_up_quest_active(&self) -> bool {
        self.rank_up_quest.is_some()
    }

    pub(crate) fn rank_up_quest_transition_message(&self) -> Option<&'static str> {
        rank_up_transition_message(self.rank_up_quest.as_ref()?.phase)
    }

    pub(crate) fn classify_post_result_rank_up_attack(&mut self) -> PostResultAttackDecision {
        let Some(runtime) = self.rank_up_quest.as_mut() else {
            return PostResultAttackDecision::ProceedNormal;
        };
        if !runtime.post_result_settlement_seen
            || !matches!(
                runtime.phase,
                RankUpQuestPhase::InQuest | RankUpQuestPhase::AwaitingReturn
            )
        {
            return PostResultAttackDecision::ProceedNormal;
        }
        if runtime.post_result_attack_flickers < MAX_IGNORED_POST_RESULT_ATTACK_FLICKERS {
            runtime.post_result_attack_flickers += 1;
            PostResultAttackDecision::IgnoreAndProbeCompletion
        } else {
            // Never fall back into card selection / battle speed toggle when still
            // in post-result settlement without a new SupportSelect/TeamConfirm/List entry.
            PostResultAttackDecision::PauseSafely
        }
    }

    pub(crate) fn observe_rank_up_quest_screen(&mut self, screen: Screen) -> bool {
        let Some(runtime) = self.rank_up_quest.as_mut() else {
            return true;
        };
        if screen == Screen::RankUpQuest
            || screen == Screen::Unknown
            || (screen == Screen::APRecovery
                && runtime.phase == RankUpQuestPhase::AwaitingDeparture)
        {
            return true;
        }
        match runtime.phase {
            RankUpQuestPhase::AwaitingDeparture => {
                if screen == Screen::SupportSelect {
                    runtime.phase = RankUpQuestPhase::InQuest;
                    runtime.departure_list_since = None;
                    runtime.post_result_settlement_seen = false;
                    runtime.post_result_attack_flickers = 0;
                    runtime.completion_taps = 0;
                    runtime.reset_stability();
                    true
                } else {
                    self.fail_action(
                        "RankUpQuest",
                        "进入强化任务",
                        format!("点击后进入了非预期页面: {screen}"),
                    );
                    false
                }
            }
            RankUpQuestPhase::InQuest | RankUpQuestPhase::AwaitingReturn => {
                if is_battle_result_screen(screen) {
                    runtime.post_result_settlement_seen = true;
                    runtime.post_result_attack_flickers = 0;
                } else if matches!(screen, Screen::SupportSelect | Screen::TeamConfirm) {
                    runtime.post_result_settlement_seen = false;
                    runtime.post_result_attack_flickers = 0;
                    runtime.completion_taps = 0;
                }
                true
            }
            RankUpQuestPhase::NeedList => {
                self.fail_action(
                    "RankUpQuest",
                    "启动强化任务",
                    "当前不是强化任务页面，请先在游戏中打开强化任务".into(),
                );
                false
            }
        }
    }

    /// Unified post-result completion handler for Rank Up Quest (`InQuest` direct
    /// reward/unlock screens AND `AwaitingReturn` post-continue transitions).
    ///
    /// Every tap — including `reward_continue` (`y > 0.88`), modal close buttons,
    /// CN `请点击游戏界面`, and `AwaitingReturn` popup skip (`y = 0.095`) — passes
    /// the CN full-dialog-body safety OCR check (failing closed on OCR error or
    /// AP-recovery / revive prompts) and shares the single `MAX_RANK_UP_COMPLETION_TAPS` cap.
    pub(crate) fn try_continue_rank_up_quest_completion(
        &mut self,
        screen: Screen,
        unknown_count: u32,
        last_detected_screen: Screen,
        allow_fallback_skip: bool,
    ) -> AutomationResult<RankUpCompletionStep> {
        let Some(phase) = self.rank_up_quest.as_ref().and_then(|runtime| {
            let post_result = runtime.post_result_settlement_seen
                || screen == Screen::InterludeCompletion
                || (runtime.phase == RankUpQuestPhase::AwaitingReturn
                    && is_battle_result_screen(last_detected_screen));
            (matches!(
                runtime.phase,
                RankUpQuestPhase::InQuest | RankUpQuestPhase::AwaitingReturn
            ) && post_result)
                .then_some(runtime.phase)
        }) else {
            return Ok(RankUpCompletionStep::NotHandled);
        };

        let mut tap_target: Option<(Point, &'static str, bool)> = None;
        if let Ok(next) = self
            .observations()
            .element("InterludeCompletion", "reward_continue")
            .recoverable()?
        {
            if next.found {
                tap_target = Some((
                    Point::new(next.x, next.y),
                    "强化任务完成，继续领取报酬画面",
                    true,
                ));
            }
        }
        if tap_target.is_none() {
            if let Ok(title) = self
                .observations()
                .element("InterludeCompletion", "profile_update")
                .recoverable()?
            {
                if title.found {
                    if let Ok(close) = self
                        .observations()
                        .element("InterludeCompletion", "profile_close")
                        .recoverable()?
                    {
                        if close.found {
                            tap_target = Some((
                                Point::new(close.x, close.y),
                                "关闭从者资料更新通知",
                                true,
                            ));
                        }
                    }
                }
            }
        }
        if tap_target.is_none() && self.server == Server::Cn {
            if let Ok(title) = self
                .observations()
                .element("InterludeCompletion", "rank_up_unlock_title")
                .recoverable()?
            {
                if title.found {
                    let open = self
                        .observations()
                        .element("InterludeCompletion", "rank_up_unlock_open")
                        .recoverable()?
                        .is_ok_and(|m| m.found);
                    if open {
                        if let Ok(close) = self
                            .observations()
                            .element("InterludeCompletion", "rank_up_unlock_close")
                            .recoverable()?
                        {
                            if close.found {
                                tap_target = Some((
                                    Point::new(close.x, close.y),
                                    "关闭强化关卡开放通知",
                                    true,
                                ));
                            }
                        }
                    }
                }
            }
        }
        if tap_target.is_none() {
            if let Ok(close) = self
                .observations()
                .element("InterludeCompletion", "tutorial_close")
                .recoverable()?
            {
                if close.found {
                    tap_target = Some((
                        Point::new(close.x, close.y),
                        "关闭教学/机制说明弹窗",
                        true,
                    ));
                }
            }
        }
        // A new essence opens its own page between two result pages.
        if tap_target.is_none() && self.server == Server::Cn && screen == Screen::Unknown {
            if let Ok(Some(close)) = read_new_essence_page(self.observations()).recoverable()? {
                tap_target = Some((close, "关闭新获得的礼装详情页", true));
            }
        }
        if tap_target.is_none()
            && self.server == Server::Cn
            && unknown_count >= 1
            && unknown_count % 2 == 1
        {
            if let Ok(ocr) = self
                .observations()
                .ocr(CN_REWARD_CONTINUE_OCR_AREA)
                .recoverable()?
            {
                if contains_ap_recovery_prompt(&ocr.fragments)
                    && !contains_rank_up_defeat_or_retreat_prompt(&ocr.fragments)
                {
                    return Ok(self.rank_up_ap_prompt());
                }
                if contains_rank_up_defeat_or_retreat_prompt(&ocr.fragments) {
                    self.fail_action(
                        "RankUpQuest",
                        "强化任务结算检查",
                        "检测到战斗败北、撤退或续关提示，已安全暂停，绝不消耗圣晶石或令咒".into(),
                    );
                    return Ok(RankUpCompletionStep::Stopped);
                }
                if let Some(point) = cn_reward_continue_ocr_point(&ocr.fragments) {
                    tap_target = Some((
                        point,
                        "检测到「请点击游戏界面」，继续完成强化任务报酬",
                        true,
                    ));
                }
            }
        }
        if tap_target.is_none()
            && allow_fallback_skip
            && phase == RankUpQuestPhase::AwaitingReturn
            && is_battle_result_screen(last_detected_screen)
        {
            tap_target = Some((
                BATTLE_RESULT_POPUP_SKIP,
                "返回任务列表时可能被结算弹窗遮挡，尝试点击跳过区域",
                false,
            ));
        }

        let Some((point, message, confirmed)) = tap_target else {
            return Ok(RankUpCompletionStep::NotHandled);
        };

        self.checked_rank_up_post_result_tap("RankUpQuest", point, message, confirmed)
    }

    fn rank_up_ap_prompt(&mut self) -> RankUpCompletionStep {
        if self.guard_ap_prompt() == GuardedPoll::Reobserve {
            RankUpCompletionStep::Reobserve
        } else {
            RankUpCompletionStep::Stopped
        }
    }

    /// Single safety-checked & budget-capped tap gate for ALL Rank Up Quest
    /// post-result taps (reward prompts, modal closes, `AwaitingReturn` popup
    /// skips, AND repeated `BattleResultContinue` retries in `AwaitingReturn`).
    pub(crate) fn checked_rank_up_post_result_tap(
        &mut self,
        screen_label: &str,
        point: Point,
        message: &str,
        confirmed: bool,
    ) -> AutomationResult<RankUpCompletionStep> {
        // Check the entire dialog before every reward tap, including standalone
        // retreat labels. The live firewall checks again at dispatch.
        if self.server == Server::Cn {
            let body = match self
                .observations()
                .ocr(CN_RANK_UP_DIALOG_SAFETY_OCR_AREA)
                .recoverable()?
            {
                Ok(body) => body,
                Err(_) => {
                    self.emit_debug(
                        screen_label,
                        "未能核对强化任务结算弹窗主体，暂不点击，等待下一帧确认",
                    );
                    return Ok(RankUpCompletionStep::NotHandled);
                }
            };
            if contains_ap_recovery_prompt(&body.fragments)
                && !contains_rank_up_defeat_or_retreat_prompt(&body.fragments)
            {
                return Ok(self.rank_up_ap_prompt());
            }
            if contains_rank_up_defeat_or_retreat_prompt(&body.fragments) {
                self.fail_action(
                    screen_label,
                    "强化任务结算检查",
                    "检测到战斗败北、撤退或续关提示，已安全暂停，绝不消耗圣晶石或令咒".into(),
                );
                return Ok(RankUpCompletionStep::Stopped);
            }
        }

        let taps = self
            .rank_up_quest
            .as_ref()
            .map(|r| r.completion_taps)
            .unwrap_or(0);
        if taps >= MAX_RANK_UP_COMPLETION_TAPS {
            self.fail_action(
                screen_label,
                "推进强化任务奖励画面",
                "强化任务完成奖励画面连续点击后仍未返回任务列表，已安全暂停".into(),
            );
            return Ok(RankUpCompletionStep::Stopped);
        }
        if confirmed {
            self.emit(screen_label, message);
        } else {
            self.emit_debug(screen_label, message);
        }
        let tapped = self.tap_at(screen_label, point);
        if !tapped && self.touch.ap_rechecks != 0 {
            return Ok(RankUpCompletionStep::Reobserve);
        }
        if !tapped
            || self.is_cancelled()
            || matches!(*self.state.lock_or_recover(), RunnerState::Error { .. })
        {
            return Ok(RankUpCompletionStep::Stopped);
        }
        if let Some(runtime) = self.rank_up_quest.as_mut() {
            runtime.completion_taps = runtime.completion_taps.saturating_add(1);
        }
        self.clock.sleep(ACTION_DELAY);
        Ok(if confirmed {
            RankUpCompletionStep::HandledConfirmed
        } else {
            RankUpCompletionStep::HandledFallback
        })
    }

    pub(crate) fn mark_rank_up_quest_return_pending(&mut self) {
        if let Some(runtime) = self.rank_up_quest.as_mut() {
            runtime.phase = RankUpQuestPhase::AwaitingReturn;
            runtime.reset_stability();
        }
    }

    pub(crate) fn record_quest_battle_completion(&mut self) {
        self.completed_mission_runs += 1;
        self.emit_run_progress();
        self.team_changed = false;
        self.support_selected = false;
        self.support_selected_at = None;
        self.support_scroll_count = 0;
        self.support_refresh_count = 0;
        self.support_class_search = SupportClassSearchProgress::default();
        // Each quest phase opens a fresh support
        // selection page. Reapply CN's second-level EXTRA filter there too;
        // its modal choice may persist in-game, but the new page still needs
        // the configured filter to be explicitly selected for this run.
        self.support_extra_class_filter_configured = false;
        self.support_level_progress = SupportLevelPanelProgress::default();
        self.servants_placed.clear();
        self.battle = BattleState::new();
    }

    pub(crate) fn handle_rank_up_quest(&mut self) -> AutomationResult<()> {
        let Some(mut runtime) = self.rank_up_quest.take() else {
            return Ok(());
        };

        if runtime.phase == RankUpQuestPhase::AwaitingDeparture {
            // List frames reset the generic Unknown timeout. Keep a separate
            // clock from the first list frame after the tap, across AP/Unknown.
            let since = *runtime.departure_list_since.get_or_insert(self.clock.now());
            let budget = engine::unknown_screen_budget(
                self.config.unknown_screen_timeout_count,
                false,
                false,
            );
            if self.clock.elapsed(since) >= budget {
                self.fail_action(
                    "RankUpQuest",
                    "进入强化任务",
                    "仍停留在强化任务列表，等待助战选择超时，已暂停且未重复点击，请核对游戏画面后重试".into(),
                );
            } else {
                self.emit("RankUpQuest", "等待进入助战选择页面…");
            }
            self.rank_up_quest = Some(runtime);
            return Ok(());
        }
        if rank_up_list_is_return(runtime.phase) {
            if rank_up_list_return_needs_completion_record(runtime.phase) {
                // Some rank-up quests return directly to the list without a
                // detectable BattleResultContinue frame. Seeing the list
                // after SupportSelect was reached is the safe completion
                // boundary for that route.
                self.record_quest_battle_completion();
            }
            runtime.phase = RankUpQuestPhase::NeedList;
            runtime.post_result_settlement_seen = false;
            runtime.post_result_attack_flickers = 0;
            runtime.completion_taps = 0;
            runtime.reset_stability();
            self.emit("RankUpQuest", "已返回强化任务页面");
        }
        if runtime.phase != RankUpQuestPhase::NeedList {
            self.rank_up_quest = Some(runtime);
            return Ok(());
        }

        if runtime.config.mode == RankUpQuestMode::All && runtime.seeking_top {
            let at_top = self
                .sidecar()
                .find_element_by_name(None, "RankUpQuest", "scroll_start")
                .recoverable()?
                .map(|result| result.found)
                .unwrap_or(false);
            if at_top || runtime.top_swipes >= MAX_TOP_SWIPES {
                runtime.seeking_top = false;
                runtime.top_swipes = 0;
                runtime.forward_swipes = 0;
                runtime.reset_stability();
                self.emit("RankUpQuest", "从列表顶部开始扫描强化任务");
            } else {
                runtime.top_swipes += 1;
                self.emit_debug("RankUpQuest", "向列表顶部滚动");
                let _ = self.swipe_with_settle_at(
                    "RankUpQuest",
                    Point::new(LIST_SCROLL_X, LIST_SCROLL_TOP),
                    Point::new(LIST_SCROLL_X, LIST_SCROLL_BOTTOM),
                    500,
                    250,
                );
                self.rank_up_quest = Some(runtime);
                self.clock.sleep(ACTION_DELAY);
                return Ok(());
            }
        }

        let rows = match self.sidecar().find_rank_up_quest_rows(None).recoverable()? {
            Ok(result) => result.rows,
            Err(error) => {
                self.fail_action("RankUpQuest", "识别强化任务列表", error.to_string());
                self.rank_up_quest = Some(runtime);
                return Ok(());
            }
        };

        match runtime.config.mode {
            RankUpQuestMode::Single => self.handle_single_rank_up_row(&mut runtime, &rows)?,
            RankUpQuestMode::All => self.handle_all_rank_up_rows(&mut runtime, &rows)?,
        }
        self.rank_up_quest = Some(runtime);
        Ok(())
    }

    fn handle_single_rank_up_row(
        &mut self,
        runtime: &mut RankUpQuestRuntime,
        rows: &[crate::screen::RankUpQuestRow],
    ) -> AutomationResult<()> {
        let Some(target) = runtime.config.target.clone() else {
            self.fail_action("RankUpQuest", "定位所选强化任务", "缺少目标截图".into());
            return Ok(());
        };
        let signature_template_size = rank_up_signature_template_size(self.frame_w, self.frame_h);
        let mut best: Option<(&crate::screen::RankUpQuestRow, f64)> = None;
        for row in rows {
            if row.signature_regions.len() != TARGET_SIGNATURE_WEIGHTS.len()
                || target.signature_regions.len() != TARGET_SIGNATURE_WEIGHTS.len()
            {
                continue;
            }
            let mut weighted_score = 0.0;
            let mut matched = true;
            for ((region, template_crop), weight) in row
                .signature_regions
                .iter()
                .zip(&target.signature_regions)
                .zip(TARGET_SIGNATURE_WEIGHTS)
            {
                let result = self
                    .sidecar()
                    .find_region_with_template_crop_full(
                        None,
                        &target.reference_path,
                        *region,
                        *template_crop,
                        Some(signature_template_size),
                        0.0,
                    )
                    .recoverable()?;
                let Ok(result) = result else {
                    matched = false;
                    break;
                };
                weighted_score += result.score * weight;
            }
            if matched && best.is_none_or(|(_, score)| weighted_score > score) {
                best = Some((row, weighted_score));
            }
        }

        let Some((row, score)) = best.filter(|(_, score)| *score >= TARGET_MATCH_THRESHOLD) else {
            runtime.missing_count = runtime.missing_count.saturating_add(1);
            runtime.reset_stability();
            if runtime.missing_count >= REQUIRED_MISSING_OBSERVATIONS {
                if self.completed_mission_runs > 0 {
                    self.emit("RankUpQuest", "所选强化任务已完成");
                    self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                } else {
                    self.fail_action(
                        "RankUpQuest",
                        "定位所选强化任务",
                        "所选任务不在当前列表位置，请重新截图选择".into(),
                    );
                }
            } else {
                self.emit_debug("RankUpQuest", "等待稳定识别所选强化任务");
            }
            return Ok(());
        };

        if !row.actionable {
            runtime.missing_count = runtime.missing_count.saturating_add(1);
            runtime.reset_stability();
            if runtime.missing_count >= REQUIRED_MISSING_OBSERVATIONS {
                if self.completed_mission_runs > 0 {
                    self.emit("RankUpQuest", "所选强化任务已完成");
                    self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                } else {
                    self.fail_action("RankUpQuest", "开始强化任务", "所选任务当前不可点击".into());
                }
            } else {
                self.emit_debug("RankUpQuest", "等待稳定确认所选强化任务已变暗");
            }
            return Ok(());
        }
        runtime.missing_count = 0;
        self.emit_debug("RankUpQuest", &format!("所选强化任务视觉匹配 {:.3}", score));
        if !runtime.observe_row(RankUpQuestRuntime::row_key(row)) {
            self.emit("RankUpQuest", "确认所选强化任务可点击…");
            return Ok(());
        }
        self.tap_rank_up_quest_row(runtime, row);
        Ok(())
    }

    fn handle_all_rank_up_rows(
        &mut self,
        runtime: &mut RankUpQuestRuntime,
        rows: &[crate::screen::RankUpQuestRow],
    ) -> AutomationResult<()> {
        if let Some(row) = rows.iter().find(|row| row.actionable) {
            if !runtime.observe_row(RankUpQuestRuntime::row_key(row)) {
                self.emit("RankUpQuest", "确认下一项强化任务可点击…");
                return Ok(());
            }
            runtime.clicked_in_pass = true;
            self.tap_rank_up_quest_row(runtime, row);
            return Ok(());
        }

        runtime.reset_stability();
        let at_bottom = self
            .sidecar()
            .find_element_by_name(None, "RankUpQuest", "scroll_end")
            .recoverable()?
            .map(|result| result.found)
            .unwrap_or(false)
            || runtime.forward_swipes >= MAX_FORWARD_SWIPES;
        if at_bottom {
            if runtime.clicked_in_pass {
                runtime.clicked_in_pass = false;
                runtime.seeking_top = true;
                runtime.forward_swipes = 0;
                self.emit("RankUpQuest", "重新从顶部确认是否还有可强化任务");
            } else {
                self.emit("RankUpQuest", "所有可强化任务均已完成");
                self.transition_lifecycle(RunnerLifecycleEvent::Finished);
            }
            return Ok(());
        }

        runtime.forward_swipes += 1;
        self.emit_debug("RankUpQuest", "当前画面没有可强化任务，继续向下扫描");
        let _ = self.swipe_with_settle_at(
            "RankUpQuest",
            Point::new(LIST_SCROLL_X, LIST_SCROLL_BOTTOM),
            Point::new(LIST_SCROLL_X, LIST_SCROLL_TOP),
            500,
            250,
        );
        self.clock.sleep(ACTION_DELAY);
        Ok(())
    }

    fn tap_rank_up_quest_row(
        &mut self,
        runtime: &mut RankUpQuestRuntime,
        row: &crate::screen::RankUpQuestRow,
    ) {
        let point = Point::new(
            row.region.x + row.region.w * QUEST_ROW_TAP_X_RATIO,
            row.region.y + row.region.h * 0.5,
        );
        self.emit("RankUpQuest", "点击强化任务，等待进入助战选择");
        if self.tap_at("RankUpQuest", point) {
            runtime.phase = RankUpQuestPhase::AwaitingDeparture;
            runtime.departure_list_since = None;
            runtime.reset_stability();
            self.clock.sleep(ACTION_DELAY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
use crate::sync_util::MutexExt;

    #[test]
    fn row_click_requires_two_stable_observations() {
        let mut runtime = RankUpQuestRuntime::new(RankUpQuestWorkflowConfig::all());

        assert!(!runtime.observe_row("row-a".into()));
        assert!(runtime.observe_row("row-a".into()));
    }

    #[test]
    fn changing_rows_resets_the_click_guard() {
        let mut runtime = RankUpQuestRuntime::new(RankUpQuestWorkflowConfig::all());

        assert!(!runtime.observe_row("row-a".into()));
        assert!(!runtime.observe_row("row-b".into()));
        assert!(runtime.observe_row("row-b".into()));
    }

    #[test]
    fn all_mode_starts_by_seeking_the_list_top() {
        let runtime = RankUpQuestRuntime::new(RankUpQuestWorkflowConfig::all());

        assert!(runtime.seeking_top);
        assert_eq!(runtime.phase, RankUpQuestPhase::NeedList);
        assert!(!runtime.clicked_in_pass);
    }

    #[test]
    fn signature_reference_is_resized_to_the_full_stream_before_crop() {
        assert_eq!(rank_up_signature_template_size(1920, 1080), (1920, 1080));
        assert_ne!(rank_up_signature_template_size(1920, 1080), (173, 119));
    }

    #[test]
    fn transition_messages_cover_departure_and_return_without_calling_them_unknown() {
        assert_eq!(
            rank_up_transition_message(RankUpQuestPhase::AwaitingDeparture),
            Some("等待进入助战选择页面…")
        );
        assert_eq!(
            rank_up_transition_message(RankUpQuestPhase::AwaitingReturn),
            Some("等待返回强化任务页面…")
        );
        assert_eq!(rank_up_transition_message(RankUpQuestPhase::InQuest), None);
    }

    #[test]
    fn list_arrival_recovers_both_result_routes_without_double_counting() {
        assert!(rank_up_list_is_return(RankUpQuestPhase::InQuest));
        assert!(rank_up_list_return_needs_completion_record(
            RankUpQuestPhase::InQuest
        ));
        assert!(rank_up_list_is_return(RankUpQuestPhase::AwaitingReturn));
        assert!(!rank_up_list_return_needs_completion_record(
            RankUpQuestPhase::AwaitingReturn
        ));
        assert!(!rank_up_list_is_return(RankUpQuestPhase::NeedList));
        assert!(!rank_up_list_is_return(RankUpQuestPhase::AwaitingDeparture));
    }

    #[test]
    fn final_phase_rank_up_completion_advances_cn_ocr_reward_and_caps_retries() {
        use crate::runner::io::{ObservationPort, Reading, SkillSample};
        use crate::screen::{CommandCardMatch, ElementMatch, OcrFragment, OcrRegionResult};
        use crate::touch::TouchBackend;
        use std::sync::{Arc, Mutex};

        struct LocalTaps(Arc<Mutex<Vec<(u32, u32)>>>);
        impl TouchBackend for LocalTaps {
            fn name(&self) -> &'static str {
                "record-only"
            }
            fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
                self.0.lock().unwrap().push((x, y));
                Ok(())
            }
            fn swipe(&mut self, _: (u32, u32), _: (u32, u32), _: u32) -> Result<(), String> {
                panic!("rank-up reward advance must not swipe")
            }
            fn swipe_with_settle(
                &mut self,
                _: (u32, u32),
                _: (u32, u32),
                _: u32,
                _: u32,
            ) -> Result<(), String> {
                panic!("rank-up reward advance must not swipe")
            }
        }

        struct RankUpRewardPort {
            fragments: Arc<Mutex<Vec<OcrFragment>>>,
            template_continue: bool,
        }
        impl ObservationPort for RankUpRewardPort {
            fn screen(&mut self) -> Reading<Screen> {
                Ok(Screen::Unknown)
            }
            fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
                unreachable!()
            }
            fn label(&mut self) -> Reading<(String, f64)> {
                let s = self.screen()?;
                Ok((s.to_string(), 0.99))
            }
            fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
                let found =
                    self.template_continue && screen == "InterludeCompletion" && name == "reward_continue";
                Ok(ElementMatch {
                    found,
                    score: if found { 0.99 } else { 0.0 },
                    x: 0.50,
                    y: 0.90,
                    region: None,
                })
            }
            fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
                unreachable!()
            }
            fn ocr(&mut self, _: NormRect) -> Reading<OcrRegionResult> {
                let frags = self.fragments.lock().unwrap().clone();
                let full_text = frags.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join("\n");
                Ok(OcrRegionResult {
                    fragments: frags,
                    full_text,
                })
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

        let mk = |text: &str, x: f64, y: f64, conf: f64| OcrFragment {
            text: text.into(),
            ocr_confidence: conf,
            region: NormRect {
                x,
                y,
                w: 0.22,
                h: 0.07,
            },
        };
        // Exact PP-OCRv6 reading from real MuMu Rank Up reward screenshot (`获得 圣晶石×2! / 请点击游戏界面`).
        let reward_frags = Arc::new(Mutex::new(vec![
            mk("获得圣晶石×2!", 0.322, 0.721, 0.907),
            mk("请点击游戏界面", 0.391, 0.868, 1.000),
        ]));
        let project = crate::commands::projects::new_project("强化队".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let taps = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::offline(
            config,
            vec![],
            &run,
            Arc::new(clock::VirtualClock::default()),
            Box::new(RankUpRewardPort {
                fragments: reward_frags.clone(),
                template_continue: false,
            }),
            Box::new(LocalTaps(taps.clone())),
        );
        // Simulate entering quest -> finishing BattleResultLoot -> post-result reward screen.
        runner.rank_up_quest.as_mut().unwrap().phase = RankUpQuestPhase::AwaitingDeparture;
        assert!(runner.observe_rank_up_quest_screen(Screen::SupportSelect));
        assert!(runner.observe_rank_up_quest_screen(Screen::BattleResultLoot));
        assert!(runner.rank_up_quest.as_ref().unwrap().post_result_settlement_seen);
        // Transient post-loot Attack flicker is bounded-ignored (never triggers card selection),
        // and the 9th frame fails closed to PauseSafely instead of falling through to handle_attack().
        for _ in 0..8 {
            assert_eq!(
                runner.classify_post_result_rank_up_attack(),
                PostResultAttackDecision::IgnoreAndProbeCompletion
            );
        }
        assert_eq!(
            runner.classify_post_result_rank_up_attack(),
            PostResultAttackDecision::PauseSafely
        );

        // BattleFlowState clears AwaitingAttackResolution as soon as BattleResultObserved fires.
        runner.battle.flow = BattleFlowState::AwaitingAttackResolution {
            started_at: runner.clock.now(),
        };
        runner.transition_battle_flow(BattleFlowEvent::BattleResultObserved);
        assert_eq!(runner.battle.flow, BattleFlowState::PreBattle);
        assert!(!runner.battle.awaiting_attack_resolution());

        // CN OCR fallback detects `请点击游戏界面` and taps it cleanly, capping at 20 taps if stuck.
        for _ in 0..20 {
            assert_eq!(
                runner
                    .try_continue_rank_up_quest_completion(
                        Screen::Unknown,
                        1,
                        Screen::BattleResultLoot,
                        true,
                    )
                    .unwrap(),
                RankUpCompletionStep::HandledConfirmed
            );
        }
        assert_eq!(taps.lock().unwrap().len(), 20);
        // 21st attempt pauses safely instead of looping forever.
        assert_eq!(
            runner
                .try_continue_rank_up_quest_completion(
                    Screen::Unknown,
                    1,
                    Screen::BattleResultLoot,
                    true,
                )
                .unwrap(),
            RankUpCompletionStep::Stopped
        );
        assert!(matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }));
        assert_eq!(taps.lock().unwrap().len(), 20);
        // Phase stayed InQuest so returning to RankUpQuest would record completion exactly once.
        assert_eq!(
            runner.rank_up_quest.as_ref().unwrap().phase,
            RankUpQuestPhase::InQuest
        );
    }

    #[test]
    fn rank_up_main_loop_safety_guards_ninth_attack_danger_modal_skip_bypass_and_idempotent_count() {
        use crate::runner::io::{ObservationPort, Reading, SkillSample};
        use crate::screen::{CommandCardMatch, ElementMatch, OcrFragment, OcrRegionResult};
        use crate::touch::TouchBackend;
        use std::collections::VecDeque;
        use std::sync::{Arc, Mutex};

        struct TapLog(Arc<Mutex<Vec<(u32, u32)>>>);
        impl TouchBackend for TapLog {
            fn name(&self) -> &'static str {
                "record-only"
            }
            fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
                self.0.lock().unwrap().push((x, y));
                Ok(())
            }
            fn swipe(&mut self, _: (u32, u32), _: (u32, u32), _: u32) -> Result<(), String> {
                Ok(())
            }
            fn swipe_with_settle(
                &mut self,
                _: (u32, u32),
                _: (u32, u32),
                _: u32,
                _: u32,
            ) -> Result<(), String> {
                Ok(())
            }
        }

        struct ScriptedPort {
            screens: VecDeque<Screen>,
            body_ocr_queue: VecDeque<Result<Vec<OcrFragment>, String>>,
            reward_ocr_queue: VecDeque<Result<Vec<OcrFragment>, String>>,
            ocr_regions_read: Arc<Mutex<Vec<NormRect>>>,
            reward_template_y: Option<f64>,
            cancel: Arc<std::sync::atomic::AtomicBool>,
        }
        impl ScriptedPort {
            fn pop_ocr(
                queue: &mut VecDeque<Result<Vec<OcrFragment>, String>>,
            ) -> Reading<OcrRegionResult> {
                match queue.pop_front().unwrap_or_else(|| Ok(vec![])) {
                    Ok(frags) => {
                        let full_text = frags
                            .iter()
                            .map(|f| f.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        Ok(OcrRegionResult {
                            fragments: frags,
                            full_text,
                        })
                    }
                    Err(msg) => Err(crate::screen::CvError::Other(msg)),
                }
            }
        }
        impl ObservationPort for ScriptedPort {
            fn screen(&mut self) -> Reading<Screen> {
                if let Some(s) = self.screens.pop_front() {
                    Ok(s)
                } else {
                    self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(Screen::Unknown)
                }
            }
            fn battle_frame(&mut self, _: &[Point]) -> Reading<checkpoint::BattleFrame> {
                unreachable!()
            }
            fn label(&mut self) -> Reading<(String, f64)> {
                let s = self.screen()?;
                Ok((s.to_string(), 0.99))
            }
            fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
                let found = screen == "InterludeCompletion"
                    && name == "reward_continue"
                    && self.reward_template_y.is_some();
                Ok(ElementMatch {
                    found,
                    score: if found { 0.99 } else { 0.0 },
                    x: 0.50,
                    y: self.reward_template_y.unwrap_or(0.90),
                    region: None,
                })
            }
            fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
                unreachable!()
            }
            fn ocr(&mut self, region: NormRect) -> Reading<OcrRegionResult> {
                self.ocr_regions_read.lock().unwrap().push(region);
                if region.x == ESSENCE_PAGE_KIND_AREA.x && region.y == ESSENCE_PAGE_KIND_AREA.y {
                    // None of these frames is the page of a new essence.
                    return Self::pop_ocr(&mut VecDeque::new());
                }
                if (region.y - CN_REWARD_CONTINUE_OCR_AREA.y).abs() < 0.01 {
                    Self::pop_ocr(&mut self.reward_ocr_queue)
                } else {
                    Self::pop_ocr(&mut self.body_ocr_queue)
                }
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
                panic!("post-result Attack flicker must NEVER enter handle_attack / cards")
            }
        }

        let mk = |text: &str, x: f64, y: f64| OcrFragment {
            text: text.into(),
            ocr_confidence: 0.99,
            region: NormRect {
                x,
                y,
                w: 0.22,
                h: 0.06,
            },
        };

        // 1. Main-loop: BattleResultLoot -> 9 consecutive Attack frames pauses safely on frame 9
        //    with ZERO battle/skip taps and NEVER calls cards().
        {
            let project = crate::commands::projects::new_project("强化队".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let taps = Arc::new(Mutex::new(Vec::new()));
            let regions = Arc::new(Mutex::new(Vec::new()));
            let mut screens = VecDeque::from([
                Screen::BattleResultLoot,
                Screen::BattleResultLoot,
                Screen::Unknown,
            ]);
            for _ in 0..9 {
                screens.push_back(Screen::Attack);
            }
            let mut runner = Runner::offline(
                config,
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(ScriptedPort {
                    screens,
                    body_ocr_queue: VecDeque::new(),
                    reward_ocr_queue: VecDeque::new(),
                    ocr_regions_read: regions,
                    reward_template_y: None,
                    cancel: run.cancel.clone(),
                }),
                Box::new(TapLog(taps.clone())),
            );
            runner.rank_up_quest.as_mut().unwrap().phase = RankUpQuestPhase::InQuest;
            runner.run();
            assert!(matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }));
            // Only the single BattleResultLoot tap is allowed; 0 taps on Attack frames 1..9.
            assert_eq!(taps.lock().unwrap().len(), 1);
        }

        // 2. Main-loop: reward_continue template at y=0.93 (> 0.88 firewall boundary) MUST STILL
        //    run CN dialog-body safety OCR and pause with 0 reward taps if AP recovery, defeat
        //    (`败北`), or standalone `撤退` appears.
        for danger_text in [
            "AP恢复",
            "败北",
            "撤退",
            "续关",
            "是否使用3划令咒或1个圣晶石续关？",
        ] {
            let project = crate::commands::projects::new_project("强化队".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let taps = Arc::new(Mutex::new(Vec::new()));
            let regions = Arc::new(Mutex::new(Vec::new()));
            let mut runner = Runner::offline(
                config,
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(ScriptedPort {
                    screens: VecDeque::from([
                        Screen::BattleResultLoot,
                        Screen::BattleResultLoot,
                        Screen::Unknown,
                        Screen::Unknown,
                    ]),
                    body_ocr_queue: VecDeque::from([
                        Ok(vec![]), // live firewall before Loot Next
                        Ok(vec![mk(danger_text, 0.42, 0.22)]),
                    ]),
                    reward_ocr_queue: VecDeque::new(),
                    ocr_regions_read: regions.clone(),
                    reward_template_y: Some(0.93),
                    cancel: run.cancel.clone(),
                }),
                Box::new(TapLog(taps.clone())),
            );
            runner.rank_up_quest.as_mut().unwrap().phase = RankUpQuestPhase::InQuest;
            runner.run();
            assert!(
                matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }),
                "expected safe pause for {danger_text}"
            );
            // Only BattleResultLoot tap (1), ZERO tap on reward_continue at y=0.93!
            assert_eq!(taps.lock().unwrap().len(), 1, "unexpected tap for {danger_text}");
            assert!(regions
                .lock()
                .unwrap()
                .iter()
                .any(|r| (r.y - CN_RANK_UP_DIALOG_SAFETY_OCR_AREA.y).abs() < 0.001));
        }

        // 3. Main-loop per-frame OCR queue:
        //    - Attack flicker #1 with empty reward OCR -> 0 taps
        //    - Unknown #1 with empty reward OCR -> 0 taps (no blind BATTLE_RESULT_POPUP_SKIP!)
        //    - Unknown #2 (even unknown_count=2, no OCR) -> 0 taps
        //    - Unknown #3 with `请点击游戏界面` BUT safety-body OCR fails -> 0 taps (fail closed!)
        //    - Unknown #4 (even unknown_count=4) -> 0 taps
        //    - Unknown #5 with `请点击游戏界面` AND clean safety-body OCR -> EXACTLY 1 reward tap!
        {
            let project = crate::commands::projects::new_project("强化队".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let taps = Arc::new(Mutex::new(Vec::new()));
            let regions = Arc::new(Mutex::new(Vec::new()));
            let reward_ok = vec![
                mk("获得圣晶石×2!", 0.32, 0.72),
                mk("请点击游戏界面", 0.39, 0.87),
            ];
            let mut runner = Runner::offline(
                config,
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(ScriptedPort {
                    screens: VecDeque::from([
                        Screen::BattleResultLoot,
                        Screen::BattleResultLoot,
                        Screen::Unknown, // consumed by tap_until_screen_label_changes
                        Screen::Attack,  // flicker #1 -> reward_ocr #1 (empty) -> 0 taps
                        Screen::Unknown, // unknown_count=1 -> reward_ocr #2 (empty) -> 0 taps
                        Screen::Unknown, // unknown_count=2 -> 0 taps
                        Screen::Unknown, // unknown_count=3 -> reward_ocr #3 (hit), body_ocr #1 (Err) -> 0 taps
                        Screen::Unknown, // unknown_count=4 -> 0 taps
                        Screen::Unknown, // unknown_count=5 -> reward_ocr #4 (hit), body_ocr #2 (clean) -> 1 tap
                    ]),
                    reward_ocr_queue: VecDeque::from([
                        Ok(vec![]),
                        Ok(vec![]),
                        Ok(reward_ok.clone()),
                        Ok(reward_ok),
                    ]),
                    body_ocr_queue: VecDeque::from([
                        Ok(vec![]), // live firewall before Loot Next
                        Err("simulated ocr timeout".into()),
                        Ok(vec![mk("获得圣晶石×2!", 0.32, 0.72)]),
                    ]),
                    ocr_regions_read: regions.clone(),
                    reward_template_y: None,
                    cancel: run.cancel.clone(),
                }),
                Box::new(TapLog(taps.clone())),
            );
            runner.rank_up_quest.as_mut().unwrap().phase = RankUpQuestPhase::InQuest;
            runner.run();
            // Exactly 2 taps total: Tap 1 = BattleResultLoot, Tap 2 = confirmed `请点击游戏界面`.
            let recorded = taps.lock().unwrap().clone();
            assert_eq!(recorded.len(), 2, "expected loot + 1 confirmed reward tap, got {recorded:?}");
            assert!(recorded.iter().all(|&(_, y)| y > 200), "unexpected skip tap: {recorded:?}");
            assert!(regions
                .lock()
                .unwrap()
                .iter()
                .any(|r| (r.y - CN_REWARD_CONTINUE_OCR_AREA.y).abs() < 0.001));
            assert!(regions
                .lock()
                .unwrap()
                .iter()
                .any(|r| (r.y - CN_RANK_UP_DIALOG_SAFETY_OCR_AREA.y).abs() < 0.001));
        }

        // 4. Idempotent counting AND unified 20-tap cap on oscillating
        //    BattleResultContinue <-> Unknown: `completed_mission_runs` increments ONCE,
        //    every post-continue tap passes CN safety OCR, and total taps cap strictly
        //    at 1 initial continue + 20 post-result retries (never unbounded).
        {
            let project = crate::commands::projects::new_project("强化队".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let taps = Arc::new(Mutex::new(Vec::new()));
            let regions = Arc::new(Mutex::new(Vec::new()));
            let mut screens = VecDeque::new();
            for _ in 0..25 {
                screens.push_back(Screen::BattleResultContinue);
                screens.push_back(Screen::Unknown);
            }
            let mut runner = Runner::offline(
                config,
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(ScriptedPort {
                    screens,
                    body_ocr_queue: VecDeque::new(),
                    reward_ocr_queue: VecDeque::new(),
                    ocr_regions_read: regions.clone(),
                    reward_template_y: None,
                    cancel: run.cancel.clone(),
                }),
                Box::new(TapLog(taps.clone())),
            );
            runner.rank_up_quest.as_mut().unwrap().phase = RankUpQuestPhase::InQuest;
            runner.run_loop(&mut SupportSearchTrace::default()).unwrap();
            assert_eq!(runner.completed_mission_runs, 1);
            assert!(matches!(*run.state.lock_or_recover(), RunnerState::Error { .. }));
            assert_eq!(
                runner.rank_up_quest.as_ref().unwrap().phase,
                RankUpQuestPhase::AwaitingReturn
            );
            assert_eq!(
                runner.rank_up_quest.as_ref().unwrap().completion_taps,
                MAX_RANK_UP_COMPLETION_TAPS
            );
            // 1 initial BattleResultContinue tap + exactly 20 capped AwaitingReturn taps = 21.
            assert_eq!(
                taps.lock().unwrap().len(),
                1 + MAX_RANK_UP_COMPLETION_TAPS as usize
            );
            assert!(regions
                .lock()
                .unwrap()
                .iter()
                .any(|r| (r.y - CN_RANK_UP_DIALOG_SAFETY_OCR_AREA.y).abs() < 0.001));
        }

        // 4b. Continue -> Attack -> Continue (transient OCR error => 0 tap & clears
        //     `battle_result_continue_handled`) -> Continue (OCR recovers => taps cleanly,
        //     completion count stays 1).
        {
            let project = crate::commands::projects::new_project("强化队".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let taps = Arc::new(Mutex::new(Vec::new()));
            let regions = Arc::new(Mutex::new(Vec::new()));
            let mut runner = Runner::offline(
                config,
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(ScriptedPort {
                    screens: VecDeque::from([
                        Screen::BattleResultContinue,
                        Screen::Attack,
                        Screen::BattleResultContinue,
                        Screen::BattleResultContinue,
                    ]),
                    body_ocr_queue: VecDeque::from([
                        Ok(vec![]),                        // Frame 1: ClickFirewall check on initial Continue tap
                        Err("transient ocr error".into()), // Frame 3: safety OCR fails -> NotHandled, clears handled flag
                        Ok(vec![]),                        // Frame 4: safety OCR recovers -> proceeds to tap
                        Ok(vec![]),                        // Frame 4: ClickFirewall check on recovered Continue tap
                    ]),
                    reward_ocr_queue: VecDeque::from([Ok(vec![])]),
                    ocr_regions_read: regions,
                    reward_template_y: None,
                    cancel: run.cancel.clone(),
                }),
                Box::new(TapLog(taps.clone())),
            );
            runner.rank_up_quest.as_mut().unwrap().phase = RankUpQuestPhase::InQuest;
            runner.run_loop(&mut SupportSearchTrace::default()).unwrap();
            assert_eq!(runner.completed_mission_runs, 1);
            assert_eq!(runner.rank_up_quest.as_ref().unwrap().completion_taps, 1);
            // Tap 1 = initial BattleResultContinue; 0 taps on Attack & OCR-error Continue;
            // Tap 2 = recovered BattleResultContinue!
            assert_eq!(taps.lock().unwrap().len(), 2);
            assert!(runner.battle_result_continue_handled);
        }

        // 5. Loading-screen guard: a transient BattleResultLoot observed during BattleLoad
        //    must NOT arm `post_result_settlement_seen`.
        {
            let project = crate::commands::projects::new_project("强化队".into(), false, Default::default());
            let mut config = RunConfig::from_project(&project);
            config.rank_up_quest = Some(RankUpQuestWorkflowConfig::all());
            let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
            let taps = Arc::new(Mutex::new(Vec::new()));
            let regions = Arc::new(Mutex::new(Vec::new()));
            let mut runner = Runner::offline(
                config,
                vec![],
                &run,
                Arc::new(clock::VirtualClock::default()),
                Box::new(ScriptedPort {
                    screens: VecDeque::from([Screen::BattleResultLoot]),
                    body_ocr_queue: VecDeque::new(),
                    reward_ocr_queue: VecDeque::new(),
                    ocr_regions_read: regions,
                    reward_template_y: None,
                    cancel: run.cancel.clone(),
                }),
                Box::new(TapLog(taps)),
            );
            runner.rank_up_quest.as_mut().unwrap().phase = RankUpQuestPhase::InQuest;
            runner.transition_battle_flow(BattleFlowEvent::QuestStartTapped {
                source: BattleLoadSource::TeamConfirm,
                at: runner.clock.now(),
            });
            runner.run_loop(&mut SupportSearchTrace::default()).unwrap();
            assert!(!runner.rank_up_quest.as_ref().unwrap().post_result_settlement_seen);
        }
    }
}
