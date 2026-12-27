//! Battle-result screen constants and handlers.
//!
//! This module owns the post-battle settlement flow: dismissing bond/EXP/loot
//! pages, skipping friend requests, and deciding whether to repeat a quest.

use super::*;
use crate::commands::runtime::resolve_resource_image_path;
use crate::paths::profile_data_dir;
use crate::sync_util::MutexExt;

mod friend_request;
pub(crate) use friend_request::FriendRequestProgress;

// ---------------------------------------------------------------------------
// Battle-result tap targets. Each post-battle page has a single forward
// button; constants are kept here so the debug page (and future overlay)
// can introspect them without crawling the match arm.
// ---------------------------------------------------------------------------

/// "Next" arrow on the bond-points result page.
pub(crate) const BATTLE_RESULT_BOND_NEXT: Point = Point::new(0.041, 0.945);
/// "Next" arrow on the EXP-gain result page (same physical button as bond).
pub(crate) const BATTLE_RESULT_EXP_NEXT: Point = Point::new(0.041, 0.945);
/// "Next" button on the loot/drops summary page.
pub(crate) const BATTLE_RESULT_LOOT_NEXT: Point = Point::new(0.874, 0.890);
/// "Skip / Close" on the optional friend-request prompt that appears
/// after using a non-friend support.
pub(crate) const BATTLE_RESULT_FRIEND_SKIP: Point = Point::new(0.254, 0.854);
pub(crate) const BATTLE_RESULT_FRIEND_REQUEST: Point = Point::new(0.746, 0.854);
/// "Continue / Repeat" button on the final continue page — taps this when
/// `RunConfig::repeat_mission` is true.
pub(crate) const BATTLE_RESULT_CONTINUE_REPEAT: Point = Point::new(0.657, 0.809);
/// "Close / Stop" button on the final continue page — taps this when
/// `RunConfig::repeat_mission` is false. The runner finishes after.
pub(crate) const BATTLE_RESULT_CONTINUE_STOP: Point = Point::new(0.348, 0.809);
/// Generic skip/close target for transient battle-result popups that can
/// obscure the settlement page and make screen detection return Unknown.
/// Same physical position as the battle animation-skip button, but kept as
/// a separate semantic constant so result-popup behavior can be tuned alone.
pub(crate) const BATTLE_RESULT_POPUP_SKIP: Point = Point::new(0.685, 0.095);

/// Cadence used by `tap_until_screen_changes` when dismissing post-battle
/// result pages. Slow enough for the device to register each tap and for
/// `detect()` to read a fresh frame, fast enough that a 3–5 s bond /
/// EXP animation only absorbs a few wasted taps before the page actually
/// transitions.
pub(crate) const BATTLE_RESULT_TAP_INTERVAL: Duration = Duration::from_millis(160);
/// Hard ceiling for how long any single result page is allowed to absorb
/// taps before the runner emits a timeout warning. Comfortably above the
/// longest measured bond / EXP animation (~5 s for a multi-servant
/// level-up cascade).
pub(crate) const BATTLE_RESULT_TAP_TIMEOUT: Duration = Duration::from_secs(10);
const BATTLE_RESULT_BOND_LEVEL_UP_LABEL: &str = "BattleResultBondLevelUp";
const FIVE_STAR_CE_TEMPLATE_FILE_NAME: &str = "stars_5.png";
const FIVE_STAR_CE_THRESHOLD: f64 = 0.55;
const FIVE_STAR_CE_REFERENCE_W: f64 = 1920.0;
const FIVE_STAR_CE_REFERENCE_H: f64 = 1080.0;
const FIVE_STAR_CE_GRID_COLS: usize = 7;
const FIVE_STAR_CE_GRID_ROWS_TO_CHECK: usize = 2;
const FIVE_STAR_CE_CELL_W: f64 = 177.0;
const FIVE_STAR_CE_CELL_H: f64 = 194.0;
const FIVE_STAR_CE_GRID_X0: f64 = 232.0;
const FIVE_STAR_CE_GRID_Y0: f64 = 131.0;
const FIVE_STAR_CE_GRID_X_GAPS: [f64; 6] = [29.0, 29.0, 30.0, 29.0, 29.0, 29.0];
const FIVE_STAR_CE_GRID_Y_GAP: f64 = 19.0;
const FIVE_STAR_CE_SEARCH_IN_CELL: NormRect = NormRect {
    x: 0.435,
    y: 0.737,
    w: 0.548,
    h: 0.160,
};
const FIVE_STAR_CE_TEMPLATE_REFERENCE_SIZE: (u32, u32) = (88, 20);
const FULL_TEMPLATE_CROP: NormRect = NormRect {
    x: 0.0,
    y: 0.0,
    w: 1.0,
    h: 1.0,
};
const LOOT_SCREENSHOT_WAIT_SECONDS: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FiveStarCeDropStopAction {
    Continue,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BondResultStopAction {
    Continue,
    StopOnLevelUp,
    StopOnMaxLevel,
}

impl BattleRunProgressEvent {
    pub(crate) fn observe_battle_screen(&mut self, screen: Screen) {
        self.ap_recovery_seen |= screen == Screen::APRecovery;
        self.reached_settlement |= is_battle_result_screen(screen) || self.completed_runs > 0;
    }
}

pub(crate) fn is_battle_result_screen(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::BattleResultBond
            | Screen::BattleResultExp
            | Screen::BattleResultLoot
            | Screen::BattleResultFriendRequest
            | Screen::BattleResultContinue
    )
}

mod defeat_guard;
mod handoff;
pub(crate) mod inventory_full;
mod modals;

pub(crate) use defeat_guard::*;
pub(crate) use handoff::*;
pub(crate) use modals::*;

impl Runner {
    pub(super) fn repeat_decision_pending(&self) -> bool {
        self.battle_result_continue_accounted && !self.battle_result_continue_handled
    }

    pub(super) fn may_repeat_after(&self, completed: u32) -> bool {
        crate::commands::automation::cn_battle_maintenance::remaining_missions(
            &self.config,
            completed,
        ) != Some(0)
            && !self.should_stop_after_current()
            && !self.is_cancelled()
    }

    pub(crate) fn handle_battle_result_exp(&mut self) -> AutomationResult<()> {
        self.emit("BattleResultExp", "经验结算，前往下一画面");
        self.tap_until_screen_changes(
            "BattleResultExp",
            Screen::BattleResultExp,
            BATTLE_RESULT_EXP_NEXT,
            BATTLE_RESULT_TAP_INTERVAL,
            BATTLE_RESULT_TAP_TIMEOUT,
        )?;
        Ok(())
    }

    /// Final continue page. Branches on `RunConfig::repeat_mission`:
    ///
    /// * `true` — tap "Next" so FGO re-queues the same quest. Per-run
    ///   bookkeeping (team-change flag, battle turn counters, placed-
    ///   servant set) is reset so the next loop reuses pre-battle handlers
    ///   from a clean slate. The pinned support metadata is intentionally
    ///   kept since the same servant is still desired.
    /// * `false` — tap "Close" and transition to `Finished`. The main
    ///   loop's post-handler check exits cleanly so the user sees the
    ///   "已完成" toast.
    pub(crate) fn handle_battle_result_continue(&mut self) -> AutomationResult<()> {
        if self.interlude.is_some() {
            let screen = "BattleResultContinue";
            self.emit(screen, "关闭战斗结算");
            if self.tap_until_screen_changes(
                screen,
                Screen::BattleResultContinue,
                BATTLE_RESULT_CONTINUE_STOP,
                BATTLE_RESULT_TAP_INTERVAL,
                BATTLE_RESULT_TAP_TIMEOUT,
            )? {
                self.finish_interlude_takeover_after_settlement();
            } else if !self.input_interrupted() {
                self.fail_action(screen, "关闭战斗结算", "请在游戏内手动关闭结算页".into());
            }
            return Ok(());
        }

        if self.battle_result_continue_handled {
            if !self.rank_up_quest_active() {
                let since = *self
                    .battle_result_continue_waiting_since
                    .get_or_insert(self.clock.now());
                if self.clock.elapsed(since) >= BATTLE_RESULT_TAP_TIMEOUT {
                    self.fail_action(
                        "BattleResultContinue",
                        "等待结算页切换",
                        "结算页长时间未切换，请核对当前游戏画面后重试".into(),
                    );
                    return Ok(());
                }
            }
            self.emit("BattleResultContinue", "等待结算页切换…");
            self.clock.sleep(ACTION_DELAY);
            return Ok(());
        }
        if self.rank_up_quest_active() {
            let already_returning = self
                .rank_up_quest
                .as_ref()
                .is_some_and(|r| r.phase == RankUpQuestPhase::AwaitingReturn);
            if already_returning {
                // Repeated BattleResultContinue in AwaitingReturn shares the exact same
                // CN dialog-body safety OCR check and unified 20-tap post-result budget.
                let step = self.checked_rank_up_post_result_tap(
                    "BattleResultContinue",
                    BATTLE_RESULT_CONTINUE_STOP,
                    "重试结束当前强化关卡，返回任务列表",
                    true,
                )?;
                self.battle_result_continue_handled =
                    matches!(step, RankUpCompletionStep::HandledConfirmed);
                return Ok(());
            }
            self.emit("BattleResultContinue", "结束当前强化关卡，返回任务列表");
            if !self.tap_at("BattleResultContinue", BATTLE_RESULT_CONTINUE_STOP) {
                return Ok(());
            }
            self.battle_result_continue_handled = true;
            self.record_quest_battle_completion();
            self.mark_rank_up_quest_return_pending();
            self.clock.sleep(ACTION_DELAY);
            return Ok(());
        }

        self.finish_regular_result(
            |runner| runner.maintenance_restock_if_needed(true),
            Self::maintenance_return_for_rotation,
        )
    }

    fn account_regular_result(&mut self) -> AutomationResult<bool> {
        self.battle.settlement_pending = false;
        self.completed_mission_runs += 1;
        self.report_ocr_metrics();
        self.start_ocr_metrics();
        self.emit_run_progress();
        self.maintenance_checkpoint()?;
        Ok(self.may_repeat_after(self.completed_mission_runs))
    }

    fn reset_for_next_mission(&mut self) {
        self.recycle_idle_ocr();
        // Run-level AP usage, drop counters and maintenance ownership survive.
        // Keep Continue's own tap latch until we actually leave that dialog.
        self.battle_result_continue_waiting_since = None;
        self.last_attack_plan = None;
        self.battle_result_loot_handled = false;
        self.battle_result_bond_handled = false;
        self.friend_request = FriendRequestProgress::default();
        self.support_selected = false;
        self.support_selected_at = None;
        self.support_scroll_count = 0;
        self.support_refresh_count = 0;
        self.support_scroll_end_progress = SupportScrollEndProgress::default();
        self.support_class_search = SupportClassSearchProgress::default();
        self.support_level_progress = SupportLevelPanelProgress::default();
        self.team_changed = false;
        self.servants_placed.clear();
        self.battle = BattleState::new();
    }

    fn finish_regular_result(
        &mut self,
        restock: impl FnOnce(&mut Self) -> AutomationResult<bool>,
        return_to_team: impl FnOnce(&mut Self) -> AutomationResult<()>,
    ) -> AutomationResult<()> {
        let may_repeat = if self.battle_result_continue_accounted {
            self.may_repeat_after(self.completed_mission_runs)
        } else {
            let may_repeat = self.account_regular_result()?;
            self.battle_result_continue_accounted = true;
            may_repeat
        };
        if may_repeat && self.maintenance_rotation_due {
            self.maintenance_team_checked = false;
            if self.bond_route.is_none() {
                self.fail_action(
                    "BattleMaintenance",
                    "返回编队核对候补",
                    "这次没选关卡，不能返回编队换候补。请在「运行设置」选好关卡再开始".into(),
                );
                return Ok(());
            }
        }
        if may_repeat && restock(self)? {
            return Ok(());
        }
        if may_repeat && self.maintenance_rotation_due && !self.should_stop_after_current() {
            return return_to_team(self);
        }
        if may_repeat
            && !self.should_stop_after_current()
            && self.server == Server::Cn
            && !self.sync_cn_quest_items(true)?
        {
            return Ok(());
        }
        if self.is_cancelled() {
            return Ok(());
        }
        if may_repeat && !self.should_stop_after_current() {
            self.emit("BattleResultContinue", "继续重复任务");
            if !self.tap_at("BattleResultContinue", BATTLE_RESULT_CONTINUE_REPEAT) {
                return Ok(());
            }
            self.battle_result_continue_handled = true;
            self.reset_for_next_mission();
            self.battle.expect_direct_battle_after_support = true;
            self.arm_inventory_check(inventory_full::Trigger::Repeat);
            self.clock.sleep(ACTION_DELAY);
        } else {
            self.emit(
                "BattleResultContinue",
                &format!("结束任务（已完成 {} 轮）", self.completed_mission_runs),
            );
            if !self.tap_at("BattleResultContinue", BATTLE_RESULT_CONTINUE_STOP) {
                return Ok(());
            }
            self.battle_result_continue_handled = true;
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        }
        Ok(())
    }
}

#[cfg(test)]
mod chapter_clear_reward_tests;

mod bond;
pub(crate) use bond::*;
mod loot;
// Retain the original result-policy API for callers and domain regression tests.
#[allow(unused_imports)]
pub(crate) use loot::*;
