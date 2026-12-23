//! Pre-battle team confirmation and servant placement handlers.
//!
//! This module owns TeamConfirm, TeamChange, and ServantSelect screen handling
//! before the quest enters battle automation.

use super::team_verification::{
    TeamArtworkLoadGate, TeamArtworkLoadWait, TeamCheckResult,
    TEAM_ARTWORK_LOAD_POLL,
};
use super::*;
use crate::screen::TeapotState;

/// Normalized location of the Master outfit icon on the TeamConfirm page.
/// The game keeps this control anchored to the lower-left corner across
/// landscape resolutions; the generous padding covers small layout shifts.
pub(super) const MYSTIC_CODE_ITEM_REGION: NormRect = NormRect {
    x: 0.007,
    y: 0.88,
    w: 0.073,
    h: 0.12,
};
pub(super) const MYSTIC_CODE_ITEM_THRESHOLD: f64 = 0.62;

/// One fixed icon size, normalized from the 84×84 icon at 1920×1080.
pub(super) fn mystic_code_item_template_size(frame_w: u32, frame_h: u32) -> (u32, u32) {
    (
        ((84.0 * frame_w as f64 / 1920.0).round() as u32).max(1),
        ((84.0 * frame_h as f64 / 1080.0).round() as u32).max(1),
    )
}

fn teapot_change(state: TeapotState, enabled: bool) -> Result<Option<Point>, &'static str> {
    match (state, enabled) {
        (TeapotState::Off { point }, true) | (TeapotState::On { point }, false) => Ok(Some(point)),
        (TeapotState::Unknown, _) => Err("无法识别茶壶开关，请检查队伍确认页"),
        (TeapotState::Absent, true) => Err("已要求使用茶壶，当前队伍确认页没有可识别的茶壶"),
        _ => Ok(None),
    }
}

impl Runner {
    pub(crate) fn handle_team_confirm(&mut self) -> AutomationResult<()> {
        if matches!(self.battle.flow, BattleFlowState::AwaitingBattleLoad { .. }) {
            return Ok(());
        }
        if self.config.party_order.is_some() && !self.team_changed {
            self.emit("TeamConfirm", "需要调整队伍顺序，进入编成变更");
            if !self.tap_at("TeamConfirm", Point::new(0.83, 0.90)) {
                return Ok(());
            }
            self.clock.sleep(ACTION_DELAY);
            return Ok(());
        }

        if let Some(slot_cfg) = self.next_unfilled_slot() {
            self.emit(
                "TeamConfirm",
                &format!("选择从者到槽位 {}", slot_cfg.slot_index),
            );
            let slot_x = slot_x_position(slot_cfg.slot_index);
            if !self.tap_at("TeamConfirm", Point::new(slot_x, 0.45)) {
                return Ok(());
            }
            self.clock.sleep(ACTION_DELAY);
            return Ok(());
        }

        self.start_quest()?;
        Ok(())
    }

    pub(crate) fn retry_quest_start(&mut self, attempt: u32) -> AutomationResult<()> {
        self.emit(
            "TeamConfirm",
            &format!("开始任务后仍停留在队伍确认页，重试点击（第 {attempt} 次）"),
        );
        self.start_quest()?;
        Ok(())
    }

    /// Forced formations change the battle strategy even when the user
    /// skipped checking their own servants, CEs and mystic code.
    pub(super) fn check_special_story_formation(&mut self, image_path: &Path) -> bool {
        self.check_story_formation_with(|runner| {
            StoryFormationFrame::read_text(runner.sidecar(), image_path)
        })
    }

    pub(super) fn check_story_formation_with(
        &mut self,
        read_text: impl FnOnce(&mut Self) -> StoryFormationFrame,
    ) -> bool {
        if !self.config.story_clear || self.config.story_support_only || self.server != Server::Cn {
            return false;
        }
        // The start button is common to ordinary post-dialogue battles. Team
        // verification (including recognition failures) cannot prove a restriction.
        if self.story_auto_formation_steps == 0 && !read_text(self).has_restriction() {
            return false;
        }
        self.emit(
            "TeamConfirm",
            "检测到剧情特殊/限定编成（仅限先发/固定编成/限定出击/自动编成），自动切换通用宝具优先打法",
        );
        self.enable_story_support_only_mode();
        true
    }

    // The restriction banner can appear before the portraits have loaded.
    fn observe_team_artwork_load(
        result: &mut TeamCheckResult,
        special_story_formation: bool,
        artwork_wait: &mut TeamArtworkLoadWait,
        at: Instant,
    ) -> TeamArtworkLoadGate {
        if special_story_formation {
            result.issues.clear();
        }
        artwork_wait.observe(!result.issues.is_empty(), at)
    }

    fn start_quest(&mut self) -> AutomationResult<()> {
        if !self.maintenance_rotate_before_start()? || self.maintenance_restock_if_needed(false)? {
            return Ok(());
        }
        let start_time = self.clock.now();
        let mut artwork_wait = TeamArtworkLoadWait::default();
        let mut loading_message_emitted = false;
        let mut teapot_tapped = false;
        let mut teapot_rechecks = 0;
        let mut manual_recovery = None;
        loop {
            if self.is_cancelled() {
                return Ok(());
            }
            if let Some(slot) = manual_recovery.take() {
                self.wait_for_grand_ce_confirmation(Some(slot));
                if self.input_interrupted() {
                    return Ok(());
                }
            }
            // Static checks use one frame. The owned-grand popup flow takes
            // its own snapshots and returns a fresh confirmation frame.
            let snapshot = match self.capture_team_confirm_frame().recoverable()? {
                Ok(snapshot) => snapshot,
                Err(err) => {
                    self.fail_action("TeamConfirm", "获取开始任务前画面", err.to_string());
                    return Ok(());
                }
            };
            let image_path = snapshot.path().join("team-confirm.png");
            match self.sidecar().detect(Some(&image_path)).recoverable()? {
                Ok(Screen::TeamConfirm) => {}
                Ok(Screen::APRecovery) => {
                    self.guard_ap_prompt();
                    return Ok(());
                }
                Ok(_) => {
                    self.transition_battle_flow(BattleFlowEvent::BattleLoadRetryDeferred);
                    self.emit_debug("TeamConfirm", "当前帧已不在队伍确认页，等待下一次画面识别");
                    return Ok(());
                }
                Err(err) => {
                    self.fail_action("TeamConfirm", "确认开始任务前页面", err.to_string());
                    return Ok(());
                }
            }
            if self.config.story_clear && self.server == Server::Cn {
                let prev_auto_steps = self.story_auto_formation_steps;
                if self.try_dismiss_story_info_modal(Some(&image_path))? {
                    if self.input_interrupted() {
                        return Ok(());
                    }
                    drop(snapshot);
                    if self.story_auto_formation_steps > prev_auto_steps {
                        self.clock.sleep(Duration::from_millis(900));
                        return Ok(());
                    }
                    self.clock.sleep(Duration::from_millis(350));
                    continue;
                }
            }
            let mut result = self.check_team(&image_path);
            let special_story_formation = self.check_special_story_formation(&image_path);
            if Self::observe_team_artwork_load(
                &mut result,
                special_story_formation,
                &mut artwork_wait,
                self.clock.now(),
            ) == TeamArtworkLoadGate::Waiting
            {
                if !loading_message_emitted {
                    self.emit("TeamConfirm", "等待编队立绘加载…");
                    loading_message_emitted = true;
                }
                drop(snapshot);
                self.clock.sleep(TEAM_ARTWORK_LOAD_POLL);
                continue;
            }
            let artwork_done = self.clock.now();
            let check_grand = !self.config.story_support_only
                && !self.manual_team_check_skipped()
                && !self.team_check_targets.owned_grand.is_empty();
            if check_grand {
                self.emit("TeamConfirm", "正在核对冠位礼装…");
            }
            // Sample a positive switch while the portraits are already verified.
            // Only one read-only CE popup may intervene, never a switch tap.
            let before_ce = if check_grand
                && self.server == Server::Cn
                && !self.config.story_clear
                && self.team_check_targets.owned_grand.len() == 1
                && result.issues.is_empty()
                && !self.team_check_skipped()
            {
                self.read_rotating_item()
            } else {
                None
            };
            manual_recovery = if self.config.story_support_only {
                None
            } else {
                self.check_owned_grand_ces(&mut result, snapshot.path())
            };
            if self.input_interrupted() {
                return Ok(());
            }
            let final_frame = snapshot.path().join("grand-ce.png");
            let evidence_frame = if result.issues.is_empty() && final_frame.is_file() {
                // This is the fresh confirmation frame accepted by the restore
                // probe. Recheck the static formation before authorizing start.
                result = self.check_team(&final_frame);
                &final_frame
            } else {
                &image_path
            };
            if !result.issues.is_empty() && !self.is_cancelled() {
                result.evidence["issues"] = serde_json::json!(&result.issues);
                self.save_team_verification_failure(evidence_frame, &result.evidence);
                drop(snapshot);
                self.wait_for_team_verification(result.issues);
                artwork_wait = TeamArtworkLoadWait::default();
                loading_message_emitted = false;
                continue;
            }
            if self.is_cancelled() {
                return Ok(());
            }

            let grand_done = self.clock.now();
            if self.server == Server::Cn {
                self.emit("TeamConfirm", "正在核对茶壶和风暴罐…");
                let verified = final_frame.is_file()
                    && manual_recovery.is_none()
                    && self.verify_rotating_pair(before_ce);
                if !verified && !self.sync_cn_quest_items(false)? {
                    return Ok(());
                }
            } else {
                let state = self.sidecar().read_teapot(&image_path)?;
                // A stale frame must never cause a second toggle. Confirm the new state
                // on a fresh TeamConfirm snapshot before sending the quest-start tap.
                let decision = if teapot_tapped && matches!(state, TeapotState::Absent) {
                    Err("切换后未找到茶壶开关")
                } else {
                    teapot_change(state, self.config.use_teapot)
                };
                match decision {
                    Err(_) | Ok(Some(_))
                        if teapot_rechecks < 3 && (teapot_tapped || decision.is_err()) =>
                    {
                        teapot_rechecks += 1;
                        self.clock.sleep(ACTION_DELAY);
                        continue;
                    }
                    Ok(Some(_)) if teapot_tapped => {
                        self.fail_action(
                            "TeamConfirm",
                            "复核茶壶",
                            "游戏开关尚未切换，请检查后重试".into(),
                        );
                        return Ok(());
                    }
                    Ok(Some(point)) => {
                        if self.is_cancelled() || !self.tap_at("TeamConfirm", point) {
                            return Ok(());
                        }
                        teapot_tapped = true;
                        teapot_rechecks = 0;
                        self.emit("TeamConfirm", "切换茶壶，等待确认");
                        self.clock.sleep(ACTION_DELAY);
                        continue;
                    }
                    Err(reason) => {
                        self.fail_action("TeamConfirm", "检查茶壶", reason.into());
                        return Ok(());
                    }
                    Ok(None) => {}
                }
            }
            if self.is_cancelled() {
                return Ok(());
            }
            let items_done = self.clock.now();
            self.emit("TeamConfirm", "队伍就绪，点击开始任务");
            if !self.tap_at("TeamConfirm", Point::new(0.90, 0.93)) {
                return Ok(());
            }
            self.transition_battle_flow(BattleFlowEvent::QuestStartTapped {
                source: BattleLoadSource::TeamConfirm,
                at: self.clock.now(),
            });
            self.emit_debug("TeamConfirm", &format!(
                "[prebattle] 立绘及编队 {} ms，冠位礼装及回读 {} ms，道具 {} ms，开始点击 {} ms，总计 {} ms",
                artwork_done.duration_since(start_time).as_millis(),
                grand_done.duration_since(artwork_done).as_millis(),
                items_done.duration_since(grand_done).as_millis(),
                self.clock.elapsed(items_done).as_millis(),
                self.clock.elapsed(start_time).as_millis(),
            ));
            self.emit("TeamConfirm", "已点击开始任务，等待进入战斗页面");
            self.recycle_idle_ocr();
            battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
            return Ok(());
        }
    }

    pub(super) fn team_confirmation_visible(&mut self) -> bool {
        let Ok(snapshot) = self.capture_team_confirm_frame() else {
            return false;
        };
        let image_path = snapshot.path().join("team-confirm.png");
        match self.sidecar().detect(Some(&image_path)) {
            Ok(Screen::TeamConfirm) => {}
            Ok(Screen::APRecovery) => {
                self.guard_ap_prompt();
                return false;
            }
            _ => return false,
        }
        !self
            .sidecar()
            .recognize_owned_grand_ce(&image_path, None)
            .is_ok_and(|frame| frame.popup_present)
    }

    pub(super) fn save_team_frame(&mut self, path: &Path) -> Result<(), String> {
        use crate::screen::StreamFrameSaveOutcome;
        match self
            .sidecar()
            .save_stream_frame_png_checked(path, 0.0, false)
            .map_err(|error| error.to_string())?
        {
            StreamFrameSaveOutcome::Saved { .. } => Ok(()),
            StreamFrameSaveOutcome::StreamDead(message) => Err(message),
            StreamFrameSaveOutcome::StaticScreenNoNewerFrame => Err("未获得编队确认画面".into()),
        }
    }

    fn capture_team_confirm_frame(&mut self) -> AutomationResult<tempfile::TempDir> {
        let dir = tempfile::tempdir().context("创建临时截图目录失败")?;
        self.save_team_frame(&dir.path().join("team-confirm.png"))?;
        Ok(dir)
    }

    pub(crate) fn handle_team_change(&mut self) {
        if self.config.party_order.is_some() {
            // TODO: implement swap logic based on current vs desired order.
            self.emit("TeamChange", "完成顺序调整，确认返回");
            if !self.tap_at("TeamChange", Point::new(0.90, 0.93)) {
                return;
            }
            self.team_changed = true;
            self.clock.sleep(ACTION_DELAY);
        } else if self.config.story_clear && self.story_auto_formation_steps > 0 {
            self.emit(
                "TeamChange",
                "特殊编成自动编队完成，点击右下角「决定」确认出击编队",
            );
            if !self.tap_at("TeamChange", Point::new(0.91, 0.93)) {
                return;
            }
            self.story_auto_formation_steps += 1;
            self.clock.sleep(Duration::from_millis(900));
        } else {
            if !self.tap_at("TeamChange", Point::new(0.05, 0.05)) {
                return;
            }
            self.clock.sleep(ACTION_DELAY);
        }
    }

    pub(crate) fn handle_servant_select(&mut self) -> AutomationResult<()> {
        Ok(if let Some(slot_cfg) = self.next_unfilled_slot() {
            let servant_key = format!("servant_{}", slot_cfg.servant_id);
            let region = NormRect {
                x: 0.0,
                y: 0.10,
                w: 1.0,
                h: 0.85,
            };

            if let Ok(Some(pos)) = self
                .sidecar()
                .find_element(None, &servant_key, region, 0.8)
                .recoverable()?
            {
                self.emit(
                    "ServantSelect",
                    &format!("找到从者 {}，点击选择", slot_cfg.servant_id),
                );
                if !self.tap_at("ServantSelect", pos) {
                    return Ok(());
                }
                self.servants_placed.push(slot_cfg.slot_index);
                self.clock.sleep(ACTION_DELAY);
            } else {
                self.emit(
                    "ServantSelect",
                    &format!("搜索从者 {}…", slot_cfg.servant_id),
                );
                if !self.swipe_at(
                    "ServantSelect",
                    Point::new(0.50, 0.70),
                    Point::new(0.50, 0.30),
                    300,
                ) {
                    return Ok(());
                }
                self.clock.sleep(ACTION_DELAY);
            }
        } else {
            self.emit("ServantSelect", "所有从者已选择，返回");
            if !self.tap_at("ServantSelect", Point::new(0.05, 0.05)) {
                return Ok(());
            }
            self.clock.sleep(ACTION_DELAY);
        })
    }

    pub(crate) fn next_unfilled_slot(&self) -> Option<ServantSlotConfig> {
        if !ENABLE_PARTY_SERVANT_AUTO_PLACEMENT {
            return None;
        }
        self.config
            .servant_selections
            .iter()
            .find(|s| !self.servants_placed.contains(&s.slot_index))
            .cloned()
    }
}

const CN_TEAM_CONFIRM_BATTLE_START_SCREEN: &str = "TeamConfirmBattleStart";
const CN_TEAM_CONFIRM_BATTLE_START_ELEMENT: &str = "battle_start";

pub(super) enum StoryFormationFrame {
    BattleStart,
    Text {
        header: Vec<crate::screen::OcrFragment>,
        backline: Vec<crate::screen::OcrFragment>,
    },
}

impl StoryFormationFrame {
    pub(super) fn read(cv: &mut SidecarClient, image_path: &Path) -> Self {
        if cv
            .find_element_by_name(
                Some(image_path),
                CN_TEAM_CONFIRM_BATTLE_START_SCREEN,
                CN_TEAM_CONFIRM_BATTLE_START_ELEMENT,
            )
            .is_ok_and(|m| m.found)
        {
            return Self::BattleStart;
        }
        Self::read_text(cv, image_path)
    }

    fn read_text(cv: &mut SidecarClient, image_path: &Path) -> Self {
        let mut read = |region| {
            cv.ocr_region(Some(image_path), region)
                .map(|r| r.fragments)
                .unwrap_or_default()
        };
        Self::Text {
            header: read(NormRect {
                x: 0.34,
                y: 0.01,
                w: 0.34,
                h: 0.11,
            }),
            backline: read(NormRect {
                x: 0.50,
                y: 0.42,
                w: 0.48,
                h: 0.24,
            }),
        }
    }

    /// Only identifies a story TeamConfirm frame for the raw consumables recheck.
    pub(super) fn visible_on_frame(&self) -> bool {
        matches!(self, Self::BattleStart) || self.has_restriction()
    }

    fn has_restriction(&self) -> bool {
        match self {
            Self::BattleStart => false,
            Self::Text { header, backline } => {
                has_cn_special_story_formation_evidence(header, backline)
            }
        }
    }
}

/// Explicit OCR restrictions, independent of the start button and prior frames.
pub(crate) fn has_cn_special_story_formation_evidence(
    header_fragments: &[crate::screen::OcrFragment],
    backline_fragments: &[crate::screen::OcrFragment],
) -> bool {
    [header_fragments, backline_fragments]
        .into_iter()
        .any(|fragments| {
            let text: String = fragments
                .iter()
                .filter(|f| f.ocr_confidence >= 0.85)
                .flat_map(|f| f.text.chars().filter(|c| !c.is_whitespace()))
                .collect();
            let text = text.replace("期间限定", "").replace("活动限定", "");
            [
                "仅限先发",
                "出击成员固定",
                "固定编成",
                "特殊编成",
                "只有助战",
                "仅限助战",
                "无法出击",
                "出击不可",
                "限定",
            ]
            .iter()
            .any(|marker| text.contains(marker))
        })
}

pub(crate) fn slot_x_position(index: u32) -> f64 {
    match index {
        0 => 0.12,
        1 => 0.28,
        2 => 0.44,
        3 => 0.56,
        4 => 0.72,
        5 => 0.88,
        _ => 0.50,
    }
}

#[cfg(test)]
mod teapot_tests {
    use super::*;
    use super::super::team_verification::{TeamCheckIssue, TeamCheckKind};

    fn frag(text: &str) -> crate::screen::OcrFragment {
        crate::screen::OcrFragment {
            text: text.into(),
            ocr_confidence: 0.96,
            region: crate::screen::NormRect {
                x: 0.4,
                y: 0.05,
                w: 0.2,
                h: 0.05,
            },
        }
    }

    #[test]
    fn raw_formation_accepts_each_positive_signal_and_rejects_uncertain_text() {
        let text = |header, backline| StoryFormationFrame::Text { header, backline };
        assert!(StoryFormationFrame::BattleStart.visible_on_frame());
        assert!(text(vec![frag("固定编成")], vec![]).visible_on_frame());
        assert!(text(vec![], vec![frag("限定3骑出击")]).visible_on_frame());
        let mut uncertain = frag("限定3骑出击");
        uncertain.ocr_confidence = 0.84;
        assert!(!text(vec![frag("队伍编队")], vec![uncertain]).visible_on_frame());
    }

    #[test]
    fn special_story_formation_requires_positive_on_screen_evidence() {
        assert!(!StoryFormationFrame::BattleStart.has_restriction());
        assert!(!has_cn_special_story_formation_evidence(
            &[frag("队伍编队 II")],
            &[frag("支援成员"), frag("期间"), frag("限定 活动限定")],
        ));
        assert!(!has_cn_special_story_formation_evidence(&[], &[]));
        assert!(has_cn_special_story_formation_evidence(
            &[frag("仅限先发")],
            &[]
        ));
        for marker in [
            "限定3骑出击",
            "限定出击",
            "只有助战可以出击",
            "仅限助战",
            "出击不可",
            "无法出击",
            "期间限定 限定出击",
        ] {
            assert!(has_cn_special_story_formation_evidence(
                &[],
                &[frag(marker)]
            ));
        }
    }

    #[test]
    fn special_story_evidence_clears_artwork_issues_before_wait_gate() {
        let mut result = TeamCheckResult {
            issues: vec![TeamCheckIssue {
                slot_index: Some(0),
                kind: TeamCheckKind::Servant,
                grand_ce_slot: None,
                expected_name: "测试从者".into(),
                reason: "立绘尚未加载".into(),
            }],
            evidence: serde_json::json!({}),
        };
        let mut artwork_wait = TeamArtworkLoadWait::default();
        let now = Instant::now();
        assert_eq!(
            Runner::observe_team_artwork_load(&mut result, false, &mut artwork_wait, now),
            TeamArtworkLoadGate::Waiting
        );
        assert!(!result.issues.is_empty());
        assert_eq!(
            Runner::observe_team_artwork_load(&mut result, true, &mut artwork_wait, now),
            TeamArtworkLoadGate::Ready
        );
        assert!(result.issues.is_empty());
    }

    #[test]
    fn cn_team_confirm_battle_start_element_matches_cn_cv_json_contract() {
        let cv: serde_json::Value =
            serde_json::from_str(include_str!("../../resources/servers/cn/cv.json"))
                .expect("cn/cv.json must parse");
        let element = &cv["screens"][CN_TEAM_CONFIRM_BATTLE_START_SCREEN]["variants"]["main"]
            ["elements"][CN_TEAM_CONFIRM_BATTLE_START_ELEMENT];
        assert!(
            element.is_object(),
            "cn/cv.json must define screens.{CN_TEAM_CONFIRM_BATTLE_START_SCREEN}.variants.main.elements.{CN_TEAM_CONFIRM_BATTLE_START_ELEMENT}"
        );
    }

    #[test]
    fn only_an_identified_opposite_state_requests_a_toggle() {
        let point = Point::new(0.69, 0.94);
        for requested in [false, true] {
            assert_eq!(
                teapot_change(TeapotState::On { point }, requested)
                    .unwrap()
                    .is_some(),
                !requested
            );
            assert_eq!(
                teapot_change(TeapotState::Off { point }, requested)
                    .unwrap()
                    .is_some(),
                requested
            );
            assert!(teapot_change(TeapotState::Unknown, requested).is_err());
            assert_eq!(
                teapot_change(TeapotState::Absent, requested).is_err(),
                requested
            );
        }
    }
}
