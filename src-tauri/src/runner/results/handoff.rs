use super::*;
use crate::runner::engine::CompletionMessage;

/// After a transient warning, discard the entire poll, including any other
/// fallback tap or completion candidate derived from the original frame.
#[derive(Debug, PartialEq)]
pub(in crate::runner) enum GuardedPoll {
    Proceed,
    Reobserve,
    Stop(Option<CompletionMessage>),
}

/// Latch the most recent battle-result screen across the post-loot transition
/// so a single false-positive `Screen::Battle` fade frame between
/// `BattleResultLoot` and the returned chapter map / reward screen cannot wipe
/// post-result probes (`chapter_clear_returned_to_map_probe`,
/// `chapter_clear_reward_probe`, `story_clear_post_battle_handoff`,
/// `story_clear_returned_to_list_probe`).
///
/// Resets immediately whenever a genuine pre-battle / active-attack screen is
/// observed (`SupportSelect`, `TeamConfirm`, `TeamChange`, `ServantSelect`,
/// `RankUpQuest`, `APRecovery`, `Attack`), so stale latches from a prior run
/// never trigger post-result probes during mid-battle `Battle -> Unknown`.
pub(crate) fn update_post_result_latch(latched: Option<Screen>, screen: Screen) -> Option<Screen> {
    if is_battle_result_screen(screen) {
        Some(screen)
    } else if matches!(
        screen,
        Screen::SupportSelect
            | Screen::TeamConfirm
            | Screen::TeamChange
            | Screen::ServantSelect
            | Screen::RankUpQuest
            | Screen::APRecovery
            | Screen::Attack
    ) {
        None
    } else {
        latched
    }
}

pub(crate) fn chapter_clear_reward_probe(
    enabled: bool,
    server: Server,
    previous: Screen,
    current: Screen,
    completed: u32,
) -> bool {
    enabled
        && server == Server::Cn
        && completed == 0
        && is_battle_result_screen(previous)
        && matches!(current, Screen::Unknown | Screen::InterludeCompletion)
}

pub(crate) fn story_clear_post_battle_handoff(
    enabled: bool,
    server: Server,
    previous: Screen,
    current: Screen,
    completed: u32,
) -> bool {
    enabled
        && server == Server::Cn
        && completed == 0
        && is_battle_result_screen(previous)
        && matches!(
            current,
            Screen::InterludeStory | Screen::InterludeCompletion
        )
}

pub(crate) fn chapter_clear_returned_to_map_probe(
    enabled: bool,
    server: Server,
    previous: Screen,
    current: Screen,
    completed: u32,
) -> bool {
    enabled
        && server == Server::Cn
        && completed == 0
        && matches!(
            previous,
            Screen::BattleResultLoot | Screen::BattleResultExp | Screen::BattleResultFriendRequest
        )
        && current == Screen::Unknown
}

pub(crate) fn story_clear_returned_to_list_probe(
    enabled: bool,
    server: Server,
    previous: Screen,
    current: Screen,
    completed: u32,
) -> bool {
    enabled
        && server == Server::Cn
        && completed == 0
        && matches!(
            previous,
            Screen::BattleResultLoot | Screen::BattleResultExp | Screen::BattleResultFriendRequest
        )
        && current == Screen::Unknown
}

pub(crate) const CN_REWARD_CONTINUE_OCR_AREA: crate::screen::NormRect = crate::screen::NormRect {
    x: 0.28,
    y: 0.82,
    w: 0.44,
    h: 0.16,
};

/// Detect CN's bottom `"请点击游戏界面"` prompt via OCR when template matching
/// misses (e.g. dimmed, animated, or non-standard chapter/section reward banners).
pub(crate) fn cn_reward_continue_ocr_point(
    bottom_fragments: &[crate::screen::OcrFragment],
) -> Option<Point> {
    if contains_ap_recovery_prompt(bottom_fragments)
        || contains_defeat_revive_prompt(bottom_fragments)
    {
        return None;
    }
    bottom_fragments.iter().find_map(|f| {
        if f.ocr_confidence < 0.88 {
            return None;
        }
        let clean: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        (clean.contains("请点击游戏界面")
            || clean.contains("点击游戏界面")
            || clean.contains("请点击画面")
            || clean.contains("请点击屏幕"))
        .then(|| Point::new(f.region.x + f.region.w / 2.0, f.region.y + f.region.h / 2.0))
    })
}

impl Runner {
    /// Only chapter-clear runs recognize this reward page. The queue still
    /// verifies the actual node state before calling its reward completed.
    pub(in crate::runner) fn handle_chapter_clear_reward(
        &mut self,
        screen: Screen,
    ) -> AutomationResult<GuardedPoll> {
        let next = self
            .observations()
            .element("InterludeCompletion", "reward_continue")?;
        let tap_point = if next.found {
            let guard = self.check_chapter_clear_defeat_guard(screen)?;
            if guard != GuardedPoll::Proceed {
                return Ok(guard);
            }
            let title = self
                .observations()
                .element("InterludeCompletion", "reward_title")?;
            if title.found {
                Some(Point::new(next.x, next.y))
            } else {
                // Section / chapter reward variants (e.g. `获得小节 通关报酬`) have
                // different header layouts whose template scores below 0.82 even
                // when `reward_continue` (`请点击游戏界面`) matches at >0.99.
                let bot = self
                    .observations()
                    .ocr(CN_REWARD_CONTINUE_OCR_AREA)
                    .map(|r| r.fragments)
                    .unwrap_or_default();
                cn_reward_continue_ocr_point(&bot).map(|_| Point::new(next.x, next.y))
            }
        } else {
            None
        };
        let Some(point) = tap_point else {
            return Ok(GuardedPoll::Proceed);
        };
        let dispatch = self.tap_with_defeat_guard(screen, "ChapterClearReward", point)?;
        if dispatch != GuardedPoll::Proceed {
            return Ok(dispatch);
        }
        // The hook is gated to a single run whose count is still zero. The
        // ordinary continue handler has already ended any counted run.
        self.completed_mission_runs = 1;
        self.emit_run_progress();
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(GuardedPoll::Stop(Some((
            "",
            "本场首通奖励已确认，返回核对关卡进度",
        ))))
    }

    /// Hand control back to `cn_chapter_clear::story_phase` once a story battle
    /// has clearly moved past battle results into a reward/cutscene/unlock screen
    /// (`请点击游戏界面`, `获得小节 通关报酬`, holy grail, welfare servant reveal,
    /// credits, map unlock, etc.) instead of timing out 100 ticks in `Unknown`.
    pub(in crate::runner) fn probe_story_clear_post_battle_completion(
        &mut self,
        screen: Screen,
        after_battle_result: bool,
        unknown_count: u32,
    ) -> AutomationResult<GuardedPoll> {
        let has_reward_continue = self
            .observations()
            .element("InterludeCompletion", "reward_continue")
            .is_ok_and(|m| m.found);
        let has_tutorial_close = !has_reward_continue
            && self
                .observations()
                .element("InterludeCompletion", "tutorial_close")
                .is_ok_and(|m| m.found);
        let has_ocr_continue = !has_reward_continue
            && !has_tutorial_close
            && after_battle_result
            && unknown_count >= 2
            && unknown_count % 3 == 2
            && self
                .observations()
                .ocr(CN_REWARD_CONTINUE_OCR_AREA)
                .is_ok_and(|r| cn_reward_continue_ocr_point(&r.fragments).is_some());
        let sustained_post_result_unknown = after_battle_result && unknown_count >= 12;

        if !(has_reward_continue
            || has_tutorial_close
            || has_ocr_continue
            || sustained_post_result_unknown)
        {
            return Ok(GuardedPoll::Proceed);
        }
        let guard = self.check_chapter_clear_defeat_guard(screen)?;
        if guard != GuardedPoll::Proceed {
            return Ok(guard);
        }
        let reason = if has_reward_continue || has_ocr_continue {
            "本场剧情战斗已进入通关报酬/继续画面，交回主线物语流程处理"
        } else if has_tutorial_close {
            "本场剧情战斗已进入战后说明弹窗，交回主线物语流程处理"
        } else {
            "本场剧情战斗已结算并离开结算页，交回主线物语流程继续处理后续过场与奖励"
        };
        Ok(GuardedPoll::Stop(Some(
            self.finish_story_clear_post_battle_handoff(reason),
        )))
    }

    /// Free Quest first-clear stages 1/3 and 2/3 return straight from battle
    /// results to the chapter map without a repeat dialog or crystal popup.
    pub(crate) fn probe_chapter_clear_map_return(
        &mut self,
    ) -> AutomationResult<Option<CompletionMessage>> {
        let menu = self
            .observations()
            .element("Enhancement", "terminalMenu")?
            .found;
        if !menu {
            return Ok(None);
        }
        self.completed_mission_runs = 1;
        self.emit_run_progress();
        self.progress.lock_or_recover().returned_to_map = true;
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(Some((
            "ChapterClear",
            "本场首通已返回关卡地图，交回核对进度",
        )))
    }

    pub(crate) fn finish_story_clear_post_battle_handoff(
        &mut self,
        reason: &'static str,
    ) -> CompletionMessage {
        self.completed_mission_runs = 1;
        self.emit_run_progress();
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        ("StoryClear", reason)
    }

    pub(crate) fn probe_story_clear_list_return(
        &mut self,
    ) -> AutomationResult<Option<CompletionMessage>> {
        let menu = self
            .observations()
            .element("Enhancement", "terminalMenu")?
            .found;
        if !menu {
            return Ok(None);
        }
        Ok(Some(self.finish_story_clear_post_battle_handoff(
            "本场剧情战斗已返回关卡列表，交回核对进度",
        )))
    }
}
