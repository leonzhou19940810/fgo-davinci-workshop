//! Reconcile CN quest consumables before the runner enters the next battle.
use crate::sync_util::MutexExt;
use super::*;
use crate::screen::{NormRect, OcrFragment, TeapotState};

const ROTATION: Duration = Duration::from_secs(8);
const FRESH_WINDOW: Duration = Duration::from_millis(1200);
const POLL: Duration = Duration::from_millis(140);
const DIALOG_APPEAR_GRACE: Duration = Duration::from_secs(2);
const DIALOG_TIMEOUT: Duration = Duration::from_secs(12);
const DIALOG_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const STORY_MODAL_UNKNOWN_SETTLE: Duration = Duration::from_millis(1200);
const DIALOG_PROBE_UNKNOWN_SETTLE: Duration = Duration::from_millis(450);

const ITEM_DIALOG_TITLE_AREA: NormRect = NormRect {
    x: 0.30,
    y: 0.12,
    w: 0.40,
    h: 0.12,
};
const ITEM_DIALOG_CLOSE_AREA: NormRect = NormRect {
    x: 0.38,
    y: 0.72,
    w: 0.24,
    h: 0.13,
};

fn canonical_text(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Confirm the CN "道具自动使用设定" modal that FGO opens when tapping the
/// rotating item button on a quest supporting both storm pods and teapots.
fn quest_items_dialog_close(
    title_rows: &[OcrFragment],
    close_rows: &[OcrFragment],
) -> Option<Point> {
    let has_title = title_rows
        .iter()
        .any(|r| r.ocr_confidence >= 0.90 && canonical_text(&r.text) == "道具自动使用设定");
    if !has_title {
        return None;
    }
    let mut hits = close_rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.90 && canonical_text(&r.text) == "关闭");
    let row = hits.next()?;
    hits.next().is_none().then_some(Point::new(
        row.region.x + row.region.w / 2.,
        row.region.y + row.region.h / 2.,
    ))
}

#[derive(Default)]
struct ItemCheck {
    matched: bool,
    seen: bool,
    uncertain_since: Option<Instant>,
    tapped: bool,
    last_hidden: Option<Instant>,
    visible_since: Option<Instant>,
}

impl ItemCheck {
    fn observe(
        &mut self,
        state: TeapotState,
        wanted: bool,
        fixed: bool,
        now: Instant,
    ) -> Option<Point> {
        let (on, point) = match state {
            TeapotState::Absent => {
                self.last_hidden = Some(now);
                self.visible_since = None;
                return None;
            }
            TeapotState::Unknown => {
                // Rotating teapot/storm-pod icons briefly dip below template
                // threshold during cross-fade transitions. Keep any already-
                // confirmed match intact so alternating items cannot erase each
                // other across cycles.
                // A single ambiguous animation frame is not proof that a
                // locked item exists. Require a new full absence interval.
                self.uncertain_since = Some(now);
                self.visible_since = None;
                return None;
            }
            TeapotState::On { point } => (true, point),
            TeapotState::Off { point } => (false, point),
        };
        self.seen = true;
        self.matched = on == wanted;
        let since = *self.visible_since.get_or_insert(now);
        // A rotating control shares its hit target. Tap at the beginning of its
        // visible interval, or after confirming it stays visible for a full cycle.
        let fresh = self
            .last_hidden
            .is_some_and(|t| now.duration_since(t) < FRESH_WINDOW);
        (!self.matched && !self.tapped && (fixed || fresh || now.duration_since(since) >= ROTATION))
            .then_some(point)
    }

    fn ready(&self, wanted: bool, absent_allowed: bool) -> bool {
        self.matched
            || (!wanted
                && !self.seen
                && !self.tapped
                && absent_allowed
                && self.uncertain_since.is_none())
    }

    fn observe_rotating_absence(&mut self, now: Instant, other_confirmed: bool) {
        if let Some(since) = self.uncertain_since {
            if !other_confirmed {
                self.uncertain_since = Some(now);
            } else if now.duration_since(since) >= ROTATION {
                self.uncertain_since = None;
            }
        }
    }
}

impl Runner {
    fn probe_cn_quest_items_dialog(&mut self) -> AutomationResult<Option<Point>> {
        let title = self
            .sidecar()
            .ocr_region(None, ITEM_DIALOG_TITLE_AREA)?
            .fragments;
        let close = self
            .sidecar()
            .ocr_region(None, ITEM_DIALOG_CLOSE_AREA)?
            .fragments;
        Ok(quest_items_dialog_close(&title, &close))
    }

    fn sync_cn_quest_items_dialog(
        &mut self,
        close_point: Point,
        wanted: [bool; 2],
    ) -> AutomationResult<bool> {
        let names = ["茶壶", "风暴罐"];
        let mut checks: [ItemCheck; 2] = Default::default();
        let dialog_start = self.clock.now();
        let mut last_tap = dialog_start;
        self.emit("TeamConfirm", "已打开道具自动使用设定弹窗，核对开关状态…");
        while !self.is_cancelled() {
            // The settings modal lays out storm pod and teapot side-by-side in the
            // exact same center band used by the BattleResultContinue dialog.
            let controls = self.sidecar().read_quest_items(None, true)?;
            let now = self.clock.now();
            let mut change = None;
            let mut ready = [false; 2];
            for (i, state) in [controls.teapot, controls.storm_pod]
                .into_iter()
                .enumerate()
            {
                let absent = matches!(state, TeapotState::Absent);
                let unknown = matches!(state, TeapotState::Unknown);
                if let Some(point) = checks[i].observe(state, wanted[i], true, now) {
                    change.get_or_insert((i, point));
                }
                let stable = now.duration_since(last_tap) >= Duration::from_secs(1);
                ready[i] = !unknown && checks[i].ready(wanted[i], absent && stable);
            }
            if let Some((i, point)) = change {
                if self.is_cancelled() || !self.tap_at("TeamConfirm", point) {
                    self.release_support_ocr()?;
                    return Ok(false);
                }
                checks[i].tapped = true;
                checks[i].matched = false;
                last_tap = now;
                self.emit(
                    "TeamConfirm",
                    &format!("道具设定弹窗：已切换{}开关，等待确认", names[i]),
                );
                self.clock.sleep(Duration::from_millis(220));
                continue;
            }
            if ready.into_iter().all(|v| v) {
                self.emit("TeamConfirm", "道具自动使用设定核对完成，关闭弹窗");
                if self.is_cancelled() || !self.tap_at("TeamConfirm", close_point) {
                    self.release_support_ocr()?;
                    return Ok(false);
                }
                self.clock.sleep(Duration::from_millis(220));
                let close_deadline = self.clock.now() + DIALOG_CLOSE_TIMEOUT;
                while !self.is_cancelled() && self.clock.now() < close_deadline {
                    self.clock.sleep(POLL);
                    if self.sidecar().detect(None)? == Screen::TeamConfirm
                        && self.probe_cn_quest_items_dialog()?.is_none()
                    {
                        self.release_support_ocr()?;
                        return Ok(true);
                    }
                }
                self.release_support_ocr()?;
                if !self.is_cancelled() {
                    self.fail_action(
                        "TeamConfirm",
                        "关闭道具设定弹窗",
                        "关闭道具自动使用设定后未返回队伍确认页，请核对当前画面".into(),
                    );
                }
                return Ok(false);
            }
            if now.duration_since(dialog_start) >= DIALOG_TIMEOUT {
                let pending = (0..2)
                    .filter(|&i| !ready[i])
                    .map(|i| names[i])
                    .collect::<Vec<_>>()
                    .join("、");
                self.release_support_ocr()?;
                self.fail_action(
                    "TeamConfirm",
                    "核对出击道具",
                    format!("道具设定弹窗未能确认{pending}的开关，请核对游戏设置后重试"),
                );
                return Ok(false);
            }
            self.clock.sleep(POLL);
        }
        self.release_support_ocr()?;
        Ok(false)
    }

    pub(super) fn sync_cn_quest_items(&mut self, repeat: bool) -> AutomationResult<bool> {
        let screen = if repeat {
            Screen::BattleResultContinue
        } else {
            Screen::TeamConfirm
        };
        let tag = if repeat {
            "BattleResultContinue"
        } else {
            "TeamConfirm"
        };
        let wanted = [self.config.use_teapot, self.config.use_storm_pod];
        let names = ["茶壶", "风暴罐"];
        let mut checks: [ItemCheck; 2] = Default::default();
        let mut start = self.clock.now();
        let mut last_tap = start;
        let mut last_dialog_probe = start;
        let mut last_story_modal_probe = start;
        let mut unknown_since: Option<Instant> = None;
        let mut tapped_any = false;
        let mut probed_dialog_ocr = false;
        while !self.is_cancelled() {
            let detected = self.sidecar().detect(None)?;
            if detected != screen {
                if self.config.story_clear
                    && !repeat
                    && (detected == Screen::TeamChange
                        || (detected == Screen::Unknown && self.story_auto_formation_steps > 0))
                {
                    if probed_dialog_ocr {
                        self.release_support_ocr()?;
                    }
                    self.emit(tag, "特殊编成自动编队切页中，交回主循环处理队伍编制");
                    return Ok(false);
                }
                if !repeat {
                    probed_dialog_ocr = true;
                    if let Some(close_point) = self.probe_cn_quest_items_dialog()? {
                        return self.sync_cn_quest_items_dialog(close_point, wanted);
                    }
                    if tapped_any && self.clock.now().duration_since(last_tap) < DIALOG_APPEAR_GRACE {
                        self.clock.sleep(POLL);
                        continue;
                    }
                }
                if probed_dialog_ocr {
                    self.release_support_ocr()?;
                }
                self.fail_action(tag, "核对出击道具", "页面已变化，请核对当前游戏画面".into());
                return Ok(false);
            }
            let controls = self.sidecar().read_quest_items(None, repeat)?;
            let now = self.clock.now();
            // On TeamConfirm, tapping the rotating item button can open the translucent
            // `道具自动使用设定` modal while `战斗开始` still matches `Screen::TeamConfirm`,
            // darkening the bottom bar so `read_quest_items` sees `Unknown`. Probe the
            // quest-items settings modal FIRST before ever considering a story info modal,
            // and require sustained `Unknown` so brief teapot/storm-pod crossfades never
            // stall on OCR and starve the `FRESH_WINDOW` tap opportunity.
            let any_unknown = matches!(controls.teapot, TeapotState::Unknown)
                || matches!(controls.storm_pod, TeapotState::Unknown);
            let unknown_elapsed = if any_unknown {
                let since = *unknown_since.get_or_insert(now);
                now.duration_since(since)
            } else {
                unknown_since = None;
                Duration::ZERO
            };
            let should_probe_dialog = (tapped_any
                && now.duration_since(last_tap) >= Duration::from_millis(220))
                || (any_unknown && unknown_elapsed >= DIALOG_PROBE_UNKNOWN_SETTLE);
            if !repeat
                && should_probe_dialog
                && now.duration_since(last_dialog_probe) >= Duration::from_millis(600)
            {
                last_dialog_probe = now;
                probed_dialog_ocr = true;
                if let Some(close_point) = self.probe_cn_quest_items_dialog()? {
                    return self.sync_cn_quest_items_dialog(close_point, wanted);
                }
            }
            if self.config.story_clear
                && !repeat
                && unknown_elapsed >= STORY_MODAL_UNKNOWN_SETTLE
                && now.duration_since(last_story_modal_probe) >= Duration::from_millis(900)
            {
                last_story_modal_probe = now;
                let prev_auto_steps = self.story_auto_formation_steps;
                if self.try_dismiss_story_info_modal(None)? {
                    if matches!(*self.state.lock_or_recover(), RunnerState::Error { .. }) {
                        return Ok(false);
                    }
                    if self.story_auto_formation_steps > prev_auto_steps {
                        if probed_dialog_ocr {
                            self.release_support_ocr()?;
                        }
                        self.clock.sleep(Duration::from_millis(900));
                        return Ok(false);
                    }
                    checks = Default::default();
                    start = self.clock.now();
                    last_tap = start;
                    last_dialog_probe = start;
                    last_story_modal_probe = start;
                    unknown_since = None;
                    tapped_any = false;
                    self.clock.sleep(Duration::from_millis(350));
                    continue;
                }
            }
            if !repeat {
                let confirmed = |state: &TeapotState| matches!(state,
                    TeapotState::On { .. } | TeapotState::Off { .. });
                if matches!(controls.storm_pod, TeapotState::Absent) {
                    checks[1].observe_rotating_absence(now, confirmed(&controls.teapot));
                }
                if matches!(controls.teapot, TeapotState::Absent) {
                    checks[0].observe_rotating_absence(now, confirmed(&controls.storm_pod));
                }
            }
            let mut change = None;
            let mut ready = [false; 2];
            for (i, state) in [controls.teapot, controls.storm_pod]
                .into_iter()
                .enumerate()
            {
                let absent = matches!(state, TeapotState::Absent);
                let unknown = matches!(state, TeapotState::Unknown);
                if let Some(point) = checks[i].observe(state, wanted[i], repeat, now) {
                    change.get_or_insert((i, point));
                }
                let stable = now.duration_since(last_tap)
                    >= if repeat {
                        Duration::from_secs(1)
                    } else {
                        ROTATION
                    };
                ready[i] = !unknown && checks[i].ready(wanted[i], absent && stable);
            }
            if let Some((i, point)) = change {
                if self.is_cancelled() || !self.tap_at(tag, point) {
                    if probed_dialog_ocr {
                        self.release_support_ocr()?;
                    }
                    return Ok(false);
                }
                // Verify both items again: the first page reuses one button.
                for check in &mut checks {
                    check.matched = false;
                }
                checks[i].tapped = true;
                tapped_any = true;
                last_tap = now;
                self.emit(
                    tag,
                    &format!("已点击{}开关，等待游戏重新显示状态", names[i]),
                );
            } else if ready.into_iter().all(|v| v) {
                if probed_dialog_ocr {
                    self.release_support_ocr()?;
                }
                return Ok(true);
            } else if now.duration_since(start) >= Duration::from_secs(30) {
                let pending = (0..2)
                    .filter(|&i| !ready[i])
                    .map(|i| names[i])
                    .collect::<Vec<_>>()
                    .join("、");
                if probed_dialog_ocr {
                    self.release_support_ocr()?;
                }
                self.fail_action(
                    tag,
                    "核对出击道具",
                    format!("未能确认{pending}的开关，请核对游戏中的设置后重试"),
                );
                return Ok(false);
            }
            self.clock.sleep(POLL);
        }
        if probed_dialog_ocr {
            self.release_support_ocr()?;
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotating_item_waits_for_its_turn_and_verifies_without_a_second_tap() {
        let t = Instant::now();
        let mut check = ItemCheck::default();
        let p = Point::new(0.7, 0.95);
        assert!(check
            .observe(TeapotState::On { point: p }, false, false, t)
            .is_none());
        check.observe(TeapotState::Absent, false, false, t + POLL);
        assert!(!check.ready(false, true));
        assert!(check
            .observe(TeapotState::On { point: p }, false, false, t + 2 * POLL)
            .is_some());
        check.tapped = true;
        assert!(check
            .observe(TeapotState::On { point: p }, false, false, t + 3 * POLL)
            .is_none());
        assert!(!check.ready(false, true));
        check.observe(TeapotState::Off { point: p }, false, false, t + 4 * POLL);
        assert!(check.ready(false, false));
    }

    #[test]
    fn teapot_only_recovers_after_a_full_rotation_but_never_forgets_a_live_pod() {
        let t = Instant::now();
        let p = Point::new(0.69, 0.94);
        let mut pod = ItemCheck::default();
        pod.observe(TeapotState::Unknown, false, false, t);
        pod.observe(TeapotState::Absent, false, false, t + POLL);
        pod.observe_rotating_absence(t + POLL, true);
        assert!(!pod.ready(false, true));
        pod.observe_rotating_absence(t + ROTATION, true);
        assert!(pod.ready(false, true));
        assert!(!pod.ready(true, true));
        pod.observe(TeapotState::Absent, false, false, t + ROTATION);
        assert!(pod
            .observe(
                TeapotState::On { point: p },
                false,
                false,
                t + ROTATION + POLL
            )
            .is_some());
        pod.observe(TeapotState::Unknown, false, false, t + ROTATION + 2 * POLL);
        pod.observe_rotating_absence(t + 3 * ROTATION, true);
        assert!(!pod.ready(false, true));
        pod.observe(
            TeapotState::Off { point: p },
            false,
            false,
            t + 3 * ROTATION,
        );
        assert!(pod.ready(false, false));
    }

    #[test]
    fn cross_fade_unknown_frame_preserves_confirmed_item_state() {
        let t = Instant::now();
        let p = Point::new(0.7, 0.95);
        let mut storm = ItemCheck::default();
        assert!(storm.observe(TeapotState::On { point: p }, true, false, t).is_none());
        assert!(storm.ready(true, false));

        // Cross-fade out produces a transient Unknown frame before Absent.
        assert!(storm.observe(TeapotState::Unknown, true, false, t + POLL).is_none());
        // Once Absent (teapot is now visible), storm pod remains confirmed!
        assert!(storm.observe(TeapotState::Absent, true, false, t + 2 * POLL).is_none());
        assert!(storm.ready(true, false));
    }

    #[test]
    fn quest_items_settings_dialog_requires_exact_title_and_unique_close_button() {
        let frag = |text: &str, conf: f64, x: f64, y: f64| OcrFragment {
            text: text.into(),
            region: NormRect {
                x,
                y,
                w: 0.07,
                h: 0.08,
            },
            ocr_confidence: conf,
        };
        let title = [frag("道具自动使用设定", 0.999, 0.37, 0.13)];
        let close = [
            frag("关闭", 0.999, 0.464, 0.744),
            frag("confirmation", 0.95, 0.42, 0.83),
        ];
        let pt = quest_items_dialog_close(&title, &close).expect("expected dialog close point");
        assert!((pt.x - 0.499).abs() < 0.01 && (pt.y - 0.784).abs() < 0.01);

        // Wrong title, low confidence, or missing close button must be rejected.
        assert!(quest_items_dialog_close(&[frag("编队确认", 0.999, 0.37, 0.13)], &close).is_none());
        assert!(
            quest_items_dialog_close(&[frag("道具自动使用设定", 0.85, 0.37, 0.13)], &close)
                .is_none()
        );
        assert!(quest_items_dialog_close(&title, &[frag("确认", 0.999, 0.46, 0.74)]).is_none());
    }
}
