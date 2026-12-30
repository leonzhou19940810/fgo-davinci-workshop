use super::*;
use crate::runner::click_firewall::Gesture;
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

use crate::commands::automation::cn_activity::{
    raid_list, raid_map_chrome, RaidList, RAID_DEPLETED,
};

/// The way back to the map, or on to support after the one tap, has loading and
/// map animations of its own. On 2026-12-24 the list needed 17 seconds to show.
/// Nothing is tapped meanwhile, so a long wait costs only time.
const RAID_RETURN_TIMEOUT: Duration = Duration::from_secs(60);
const RAID_REWARD_SETTLE: Duration = Duration::from_millis(1500);
/// The close button on the page of a new Craft Essence. `kind` and `corner` are
/// read from [`ESSENCE_PAGE_KIND_AREA`] and [`ESSENCE_PAGE_CLOSE_AREA`]; rows
/// from outside those areas never count.
pub(crate) fn new_essence_close_button(
    kind: &[crate::screen::OcrFragment],
    corner: &[crate::screen::OcrFragment],
) -> Option<Point> {
    let find = |rows: &[crate::screen::OcrFragment], word: &str, area: crate::screen::NormRect| {
        rows.iter()
            .filter(|f| f.ocr_confidence >= 0.85 && f.text.trim() == word)
            .map(|f| Point::new(f.region.x + f.region.w / 2.0, f.region.y + f.region.h / 2.0))
            .find(|p| {
                (area.x..=area.x + area.w).contains(&p.x)
                    && (area.y..=area.y + area.h).contains(&p.y)
            })
    };
    find(kind, "概念礼装", ESSENCE_PAGE_KIND_AREA)?;
    find(corner, "关闭", ESSENCE_PAGE_CLOSE_AREA)
}

pub(in crate::runner) fn read_new_essence_page(
    port: &mut dyn io::ObservationPort,
) -> io::Reading<Option<Point>> {
    let kind = port.ocr(ESSENCE_PAGE_KIND_AREA)?.fragments;
    if !kind.iter().any(|f| f.text.trim() == "概念礼装") {
        return Ok(None);
    }
    let corner = port.ocr(ESSENCE_PAGE_CLOSE_AREA)?.fragments;
    Ok(new_essence_close_button(&kind, &corner))
}

pub(crate) const ESSENCE_PAGE_CLOSE_AREA: crate::screen::NormRect = crate::screen::NormRect {
    x: 0.0,
    y: 0.0,
    w: 0.07,
    h: 0.12,
};
pub(crate) const ESSENCE_PAGE_KIND_AREA: crate::screen::NormRect = crate::screen::NormRect {
    x: 0.88,
    y: 0.07,
    w: 0.12,
    h: 0.07,
};

/// One settlement owns the map until a single verified row tap reaches support/AP.
/// This is separate from Continue's own latch, which must retain its existing semantics.
#[derive(Default)]
pub(in crate::runner) struct RaidReturn {
    accounted: bool,
    submitted: bool,
    waiting_since: Option<Instant>,
    stable: Option<RaidList>,
    previous_list: Option<String>,
    upward: bool,
}

impl RaidReturn {
    fn same_list(a: &RaidList, b: &RaidList) -> bool {
        match (a, b) {
            (RaidList::Target(a), RaidList::Target(b)) => {
                (a.y - b.y).abs() <= 0.015 && (a.x - b.x).abs() <= 0.015
            }
            _ => a == b,
        }
    }

    fn stable_list(&mut self, list: RaidList) -> Option<RaidList> {
        let stable = self
            .stable
            .as_ref()
            .is_some_and(|a| Self::same_list(a, &list));
        self.stable = Some(list);
        if stable {
            self.stable.take()
        } else {
            None
        }
    }
}

fn read_raid_map(
    port: &mut dyn io::ObservationPort,
    title: &str,
    ap: u32,
) -> io::Reading<RaidList> {
    // Use the same target-aware AP recheck on return as at first ingress.
    let rows = port
        .raid_ocr(
            NormRect {
                x: 0.,
                y: 0.,
                w: 1.,
                h: 1.,
            },
            title,
        )?
        .fragments;
    let list = raid_list(&rows, title, ap);
    if list == RaidList::Unreadable {
        return Ok(list);
    }
    let (close, menu) = raid_map_chrome(&rows);
    // Both anchors can prove a map return without authorizing list input.
    let confirmed = if matches!(list, RaidList::Outside | RaidList::NeedsTierEvidence) {
        close && (menu || port.element("Enhancement", "terminalMenu")?.found)
    } else {
        close || menu || port.element("Enhancement", "terminalMenu")?.found
    };
    Ok(if confirmed {
        list
    } else {
        RaidList::Unreadable
    })
}

#[test]
fn raid_return_uses_the_same_cost_recheck_as_entrance() {
    let title = "大蛇·冻土 追忆战α";
    let mut port = crate::screen::SidecarClient::scripted(move |request| {
        assert_eq!(request["cmd"], "ocr_region");
        assert_eq!(request["completeActivityTitles"], true);
        assert_eq!(request["targetTitle"], title);
        assert_eq!(request["region"]["w"], 1.);
        assert_eq!(request["region"]["h"], 1.);
        Ok(serde_json::json!({"fragments": [
            {"text":"关闭","region":{"x":0.03,"y":0.03,"w":0.06,"h":0.04},"ocrConfidence":1.0},
            {"text":title,"region":{"x":0.607,"y":0.243,"w":0.139,"h":0.036},"ocrConfidence":0.999},
            {"text":"AP 40","region":{"x":0.611,"y":0.346,"w":0.051,"h":0.040},"ocrConfidence":0.97}
        ]}))
    });
    assert!(matches!(
        read_raid_map(&mut port, title, 40).unwrap(),
        RaidList::Target(_)
    ));
    assert_eq!(
        read_raid_map(&mut port, title, 20).unwrap(),
        RaidList::WrongAp
    );
}

impl Runner {
    fn raid_map_observation(
        port: &mut dyn io::ObservationPort,
        title: &str,
        ap: u32,
    ) -> io::Reading<RaidList> {
        if let Some(stream) = port.dialog_stream() {
            // The chrome, absence of a dialog, title, siblings and AP must all
            // describe the same frame, even if the list moves during OCR.
            let mut reading = RaidList::Unreadable;
            stream.read_frame(None, &mut |frame| {
                if frame.screen()? == Screen::Unknown {
                    reading = read_raid_map(frame, title, ap)?;
                }
                Ok(())
            })?;
            Ok(reading)
        } else {
            read_raid_map(port, title, ap)
        }
    }

    fn finish_raid_as_planned(&self) -> GuardedPoll {
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        GuardedPoll::Stop(Some(("RaidMap", self.completed_message())))
    }

    fn send_raid_input(
        &mut self,
        gesture: Gesture,
        expected: &RaidList,
        title: &str,
        ap: u32,
    ) -> AutomationResult<GuardedPoll> {
        if self.resume_pending() {
            return Err(checkpoint::UNPROVEN.into());
        }
        // Accounting, maintenance and the ordinary resource firewall can take
        // time. Recheck the exact list immediately before the one permitted input.
        let stop = &self.stop_after_current;
        let sent = self
            .touch
            .dispatch_if(self.io.port(), &self.cancel, gesture, |port| {
                let live = Self::raid_map_observation(port, title, ap);
                // A stop request can arrive during the final full-frame OCR.
                if stop.load(Ordering::Acquire) {
                    return Ok(false);
                }
                Ok(live
                    .recoverable()?
                    .is_ok_and(|list| RaidReturn::same_list(expected, &list)))
            })?;
        Ok(if sent {
            GuardedPoll::Proceed
        } else if self.should_stop_after_current() {
            self.finish_raid_as_planned()
        } else {
            GuardedPoll::Reobserve
        })
    }

    /// Standard farming can reach setup without a Continue dialog or a
    /// bound route. The accepted result, not a screen change alone, arms it.
    pub(in crate::runner) fn observe_regular_reentry(
        &mut self,
        screen: Screen,
    ) -> AutomationResult<GuardedPoll> {
        if self.config.chapter_clear
            || self.config.story_clear
            || self.interlude.is_some()
            || self.rank_up_quest_active()
        {
            return Ok(GuardedPoll::Proceed);
        }
        if is_battle_result_screen(screen) && !self.battle_result_continue_accounted {
            self.battle.settlement_pending = true;
        }
        if !matches!(screen, Screen::SupportSelect | Screen::TeamConfirm) {
            return Ok(GuardedPoll::Proceed);
        }
        // A refill can lead straight to setup without exposing Continue
        // again. The prior result was counted but its tap never ran.
        let may_repeat = if self.repeat_decision_pending() {
            self.may_repeat_after(self.completed_mission_runs)
        } else if self.battle.settlement_pending {
            self.account_regular_result()?
        } else {
            return Ok(GuardedPoll::Proceed);
        };
        if !may_repeat {
            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
            return Ok(GuardedPoll::Stop(Some((
                "BattleResult",
                "本场已结算，按计划结束任务",
            ))));
        }
        if self.maintenance_rotation_due {
            if self.bond_route.is_none() {
                return Err(
                    "这次没选关卡，不能返回编队换候补。请在「运行设置」选好关卡再开始".into(),
                );
            }
            return self.handoff_after_settlement();
        }
        self.reset_for_next_mission();
        Ok(GuardedPoll::Proceed)
    }

    pub(in crate::runner) fn bound_cn_raid(&self) -> bool {
        self.server == Server::Cn && self.bond_route.as_ref().is_some_and(|r| r.is_raid())
    }

    pub(in crate::runner) fn poll_raid_return(
        &mut self,
        state: &mut RaidReturn,
        screen: Screen,
    ) -> AutomationResult<GuardedPoll> {
        if !self.bound_cn_raid() {
            return Ok(GuardedPoll::Proceed);
        }
        if matches!(screen, Screen::SupportSelect | Screen::TeamConfirm)
            || (state.submitted && screen == Screen::APRecovery)
        {
            // The user can also select the row while we are inspecting the map.
            // If accounting already happened, only the per-battle reset is owed.
            if state.accounted && !state.submitted {
                self.reset_for_next_mission();
            }
            *state = RaidReturn::default();
            return Ok(GuardedPoll::Proceed);
        }
        if !state.accounted {
            // Only results accepted after the battle-load gate can arm a
            // return. A raw Loot label during loading is not settlement.
            if !self.battle.settlement_pending || is_battle_result_screen(screen) {
                *state = RaidReturn::default();
                return Ok(GuardedPoll::Proceed);
            }
            if screen == Screen::APRecovery {
                return Err("柱子战尚未确认返回地图，出现 AP 回复弹窗，已安全暂停".into());
            }
        }
        if self.is_cancelled() {
            return Ok(GuardedPoll::Stop(None));
        }
        let now = self.clock.now();
        let since = *state.waiting_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= RAID_RETURN_TIMEOUT {
            return Err(if state.submitted {
                "柱子战关卡已点击一次，未能核对助战或 AP 回复页，已停止，未重复点击"
            } else {
                "无法核对柱子战地图、弹窗、难度顺序或 AP，已安全停止，请检查关卡列表"
            }
            .into());
        }
        if state.submitted || screen != Screen::Unknown {
            state.stable = None;
            return Ok(GuardedPoll::Reobserve);
        }
        let route = self.bond_route.as_ref().unwrap();
        let (title, ap) = (route.title.clone(), route.ap);
        let reading = Self::raid_map_observation(self.observations(), &title, ap)
            .recoverable()?
            .unwrap_or(RaidList::Unreadable);
        if reading == RaidList::Unreadable {
            state.stable = None;
            if !state.accounted {
                self.continue_past_bond_reward()?;
            }
            return Ok(GuardedPoll::Reobserve);
        }
        if reading == RaidList::NeedsTierEvidence {
            // The target is visible. Discard any earlier missing-row scroll proof.
            state.previous_list = None;
            state.upward = false;
        }
        let Some(list) = state.stable_list(reading) else {
            return Ok(GuardedPoll::Reobserve);
        };
        let may_repeat = if state.accounted {
            self.may_repeat_after(self.completed_mission_runs)
        } else {
            state.accounted = true;
            self.account_regular_result()?
        };
        // An already verified defeat is terminal even on the very last run.
        // Never scroll to investigate a missing row after reaching the cap.
        if matches!(list, RaidList::Defeated) {
            return Ok(self.finish_depleted_raid());
        }
        if !may_repeat || self.is_cancelled() || self.should_stop_after_current() {
            return Ok(self.finish_raid_as_planned());
        }
        if list == RaidList::NeedsTierEvidence {
            return Ok(GuardedPoll::Reobserve);
        }
        if self.maintenance_rotation_due {
            return self.handoff_after_settlement();
        }
        match list {
            RaidList::Target(point) => {
                self.emit("RaidMap", "已核对原柱子战关卡与 AP，重新出击");
                let input = self.send_raid_input(Gesture::Tap(point), &list, &title, ap)?;
                if input != GuardedPoll::Proceed {
                    return Ok(input);
                }
                state.submitted = true;
                self.arm_inventory_check(inventory_full::Trigger::Raid);
                state.waiting_since = None;
                self.battle_result_continue_accounted = false;
                self.battle_result_continue_handled = false;
                self.reset_for_next_mission();
            }
            RaidList::Siblings(ref key) => {
                if state.previous_list.as_ref() == Some(key) {
                    if state.upward {
                        return Ok(self.finish_depleted_raid());
                    }
                    state.upward = true;
                }
                let top = Point::new(0.75, 0.34);
                let bottom = Point::new(0.75, 0.72);
                let (from, to) = if state.upward {
                    (top, bottom)
                } else {
                    (bottom, top)
                };
                let input = self.send_raid_input(
                    Gesture::Swipe(from, to, 420, Some(260)),
                    &list,
                    &title,
                    ap,
                )?;
                if input != GuardedPoll::Proceed {
                    state.previous_list = None;
                    return Ok(input);
                }
                state.previous_list = Some(key.clone());
            }
            RaidList::Outside => return Ok(GuardedPoll::Reobserve),
            RaidList::WrongAp => return Err("柱子战 AP 与原关不符，已停止，未点击其他关卡".into()),
            _ => unreachable!(),
        }
        Ok(GuardedPoll::Reobserve)
    }

    /// Reaching bond 10 shows the new Craft Essence between the results and the
    /// map, and it stays until tapped. On 2026-12-25 a run waited there until it
    /// timed out. Only the game's own prompt, read twice, permits the tap.
    /// A Craft Essence new to the account then opens its own page.
    fn continue_past_bond_reward(&mut self) -> AutomationResult<()> {
        if self.close_new_essence_page()? {
            return Ok(());
        }
        fn prompted(port: &mut dyn io::ObservationPort) -> io::Reading<bool> {
            let rows = port.ocr(CN_REWARD_CONTINUE_OCR_AREA)?.fragments;
            Ok(cn_reward_continue_ocr_point(&rows).is_some())
        }
        if !prompted(self.observations())
            .recoverable()?
            .unwrap_or(false)
        {
            return Ok(());
        }
        let sent = self.touch.dispatch_if(
            self.io.port(),
            &self.cancel,
            Gesture::Tap(BATTLE_RESULT_POPUP_SKIP),
            |port| Ok(prompted(port).recoverable()?.unwrap_or(false)),
        )?;
        if sent {
            self.emit("BattleResult", "获得羁绊奖励，点击继续");
            // Let the card leave before looking again. A lost tap is repeated
            // only while the same prompt stays, within the return timeout.
            self.clock.sleep(RAID_REWARD_SETTLE);
        }
        Ok(())
    }

    /// On 2026-12-27 the page of a first bond essence stood between two result
    /// pages until the run stopped. It has `关闭` in one corner and `概念礼装`
    /// under the name in the other. Both are read again before the tap.
    pub(in crate::runner) fn close_new_essence_page(&mut self) -> AutomationResult<bool> {
        let Some(point) = read_new_essence_page(self.observations())
            .recoverable()?
            .unwrap_or(None)
        else {
            return Ok(false);
        };
        let sent = self.touch.dispatch_if(
            self.io.port(),
            &self.cancel,
            Gesture::Tap(point),
            |port| {
                Ok(read_new_essence_page(port)
                    .recoverable()?
                    .unwrap_or(None)
                    .is_some())
            },
        )?;
        if sent {
            self.emit("BattleResult", "关闭新获得的羁绊礼装详情页");
            self.clock.sleep(RAID_REWARD_SETTLE);
        }
        Ok(sent)
    }

    fn handoff_after_settlement(&mut self) -> AutomationResult<GuardedPoll> {
        self.maintenance_team_checked = false;
        // The game has already left settlement. Request the same durable
        // rotation handoff without clicking Continue's close button.
        self.hand_over(crate::runner::maintenance::Handover::Rotation)?;
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(GuardedPoll::Stop(Some((
            "BattleMaintenance",
            "已结算本场，返回原关编队核对羁绊与候补",
        ))))
    }

    fn finish_depleted_raid(&self) -> GuardedPoll {
        self.progress.lock_or_recover().raid_depleted = true;
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        GuardedPoll::Stop(Some(("RaidMap", RAID_DEPLETED)))
    }
}
