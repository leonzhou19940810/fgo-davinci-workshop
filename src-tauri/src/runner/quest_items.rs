//! Reconcile CN quest consumables before the runner enters the next battle.
use super::prebattle::StoryFormationFrame;
use super::*;
use crate::commands::automation::cn_nav::capture_original_frame_until;
use crate::commands::settings::storm_pods::{self, PodEvidence, PodSource, PodUnlock};
use crate::screen::{NormRect, OcrFragment, QuestItems, TeapotState};
use crate::sync_util::MutexExt;

const ITEM_CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const ROTATION: Duration = Duration::from_secs(8);
const FIXED_ABSENCE: Duration = Duration::from_secs(1);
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
    icon_seen: bool,
    seen_on: bool,
    uncertain_since: Option<Instant>,
    rotation_since: Option<Instant>,
    fixed_absent_since: Option<Instant>,
    tapped: bool,
    last_hidden: Option<Instant>,
    visible_since: Option<Instant>,
}

impl ItemCheck {
    fn observe_icon(&mut self, controls: &QuestItems) -> Option<PodEvidence> {
        if !pod_visible(controls) {
            return None;
        }
        self.icon_seen = true;
        self.seen_on |= matches!(controls.storm_pod, TeapotState::On { .. });
        Some(PodEvidence::new(
            PodUnlock::Unlocked,
            PodSource::TeamConfirm,
        ))
    }

    fn mark_uncertain(&mut self, now: Instant) {
        // Diagnostics retain the first ambiguity, but rotating evidence must
        // still span a full cycle after the most recent interruption.
        self.uncertain_since.get_or_insert(now);
        self.rotation_since = Some(now);
        self.fixed_absent_since = None;
    }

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
                self.mark_uncertain(now);
                self.visible_since = None;
                return None;
            }
            TeapotState::On { point } => (true, point),
            TeapotState::Off { point } => (false, point),
        };
        self.icon_seen = true;
        self.seen_on |= on;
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

    fn can_recheck_raw(&self) -> bool {
        !self.seen_on && !self.tapped && self.uncertain_since.is_some()
    }

    fn after_modal(&self) -> Self {
        Self {
            icon_seen: self.icon_seen || self.tapped,
            seen_on: self.seen_on,
            ..Default::default()
        }
    }

    fn ready(&self, wanted: bool, absent_allowed: bool) -> bool {
        self.matched
            || (!wanted
                && !self.icon_seen
                && !self.tapped
                && absent_allowed
                && self.uncertain_since.is_none())
    }

    fn observe_rotating_absence(&mut self, now: Instant, other_confirmed: bool) {
        if let Some(since) = self.rotation_since {
            if !other_confirmed {
                self.rotation_since = Some(now);
            } else if now.duration_since(since) >= ROTATION {
                self.rotation_since = None;
                self.uncertain_since = None;
            }
        }
    }

    fn observe_repeat(&mut self, state: TeapotState, wanted: bool, now: Instant) -> Option<Point> {
        // Repeat switches are side by side. A missing switch cannot inherit a
        // previous match. Both icon flags were recorded before reading switches.
        let absent = matches!(state, TeapotState::Absent);
        if absent {
            self.matched = false;
        }
        if absent
            && !wanted
            && !self.icon_seen
            && !self.seen_on
            && !self.tapped
            && self.uncertain_since.is_some()
        {
            let since = *self.fixed_absent_since.get_or_insert(now);
            if now.duration_since(since) >= FIXED_ABSENCE {
                self.uncertain_since = None;
                self.rotation_since = None;
            }
        } else {
            self.fixed_absent_since = None;
        }
        self.observe(state, wanted, true, now)
    }
}

fn observe_item_icons(controls: &QuestItems, checks: &mut [ItemCheck; 2]) -> Option<PodEvidence> {
    checks[0].icon_seen |= controls.teapot_icon_visible;
    checks[1].observe_icon(controls)
}

// Preserve the last observation without formatting every frame or logging tap coordinates.
struct ItemSnapshot {
    teapot: &'static str,
    storm_pod: &'static str,
    teapot_icon_visible: bool,
    storm_pod_icon_visible: bool,
}

impl ItemSnapshot {
    fn from_controls(controls: &QuestItems) -> Self {
        let name = |state: &TeapotState| match state {
            TeapotState::On { .. } => "On",
            TeapotState::Off { .. } => "Off",
            TeapotState::Unknown => "Unknown",
            TeapotState::Absent => "Absent",
        };
        Self {
            teapot: name(&controls.teapot),
            storm_pod: name(&controls.storm_pod),
            teapot_icon_visible: controls.teapot_icon_visible,
            storm_pod_icon_visible: controls.storm_pod_icon_visible,
        }
    }

    fn timeout(
        &self,
        checks: &[ItemCheck; 2],
        now: Instant,
        layout: &str,
        wanted: [bool; 2],
    ) -> String {
        let repeat = layout == "repeat";
        let icon_seen = checks.each_ref().map(|c| c.icon_seen);
        let uncertain_ms = checks.each_ref().map(|c| {
            c.uncertain_since
                .map(|t| now.saturating_duration_since(t).as_millis())
        });
        format!(
            "道具核对超时 layout={layout} teapot={} storm_pod={} teapot_icon_visible={} storm_pod_icon_visible={} \
             icon_seen={icon_seen:?} uncertain_since_ms_ago={uncertain_ms:?} repeat={repeat} wanted={wanted:?}",
            self.teapot, self.storm_pod, self.teapot_icon_visible, self.storm_pod_icon_visible,
        )
    }
}

#[derive(Default)]
struct SingleTeapot {
    off_since: Option<(Point, Instant)>,
    absent_since: Option<Instant>,
}

impl SingleTeapot {
    // Do not use the age of the page as the age of an observation. A fade,
    // an icon, or a switch transition starts a new window.
    fn confirmed_absence(&mut self, controls: &QuestItems, now: Instant) -> bool {
        if pod_visible(controls)
            || !matches!(controls.storm_pod, TeapotState::Absent)
            || !matches!(
                controls.teapot,
                TeapotState::Absent | TeapotState::On { .. }
            )
        {
            self.absent_since = None;
            return false;
        }
        now.duration_since(*self.absent_since.get_or_insert(now)) >= ROTATION
    }

    fn observe(&mut self, controls: &QuestItems, now: Instant) -> bool {
        let TeapotState::Off { point } = controls.teapot else {
            self.off_since = None;
            return false;
        };
        if pod_visible(controls) {
            self.off_since = None;
            return false;
        }
        if let Some((anchor, since)) = self.off_since {
            if (point.x - anchor.x).abs() < 0.008 && (point.y - anchor.y).abs() < 0.012 {
                return now.duration_since(since) > 2 * ROTATION;
            }
        }
        self.off_since = Some((point, now));
        false
    }
}

fn pod_visible(raw: &QuestItems) -> bool {
    raw.storm_pod_icon_visible
        || matches!(
            raw.storm_pod,
            TeapotState::On { .. } | TeapotState::Off { .. }
        )
}

fn can_omit_pod(pod: &ItemCheck, wanted: bool, tea_ready: bool, proof: bool) -> bool {
    !wanted && tea_ready && !pod.icon_seen && !pod.tapped && proof
}

fn allows_raw_story_item_recheck(config: &RunConfig, repeat: bool, wanted: [bool; 2]) -> bool {
    !repeat && config.chapter_clear && config.story_clear && wanted == [false, false]
}

fn story_pod_verified(raw: &QuestItems, pod: &ItemCheck, proof: bool) -> bool {
    if pod.seen_on
        || pod.tapped
        || !matches!(raw.teapot, TeapotState::Absent | TeapotState::Off { .. })
    {
        return false;
    }
    // A dimmed icon rules out absence, but a fresh explicit Off is conclusive.
    matches!(raw.storm_pod, TeapotState::Off { .. })
        || can_omit_pod(pod, false, true, !pod_visible(raw) && proof)
}

fn failure_hint(pending: &str, requested: bool) -> String {
    if pending.contains("风暴罐") {
        let action = if requested {
            "请先关闭风暴罐消耗，再"
        } else {
            "可"
        };
        format!("未能确认{pending}的开关，请核对游戏设置。若尚未解锁风暴罐，{action}在基础设置中手动确认后重试")
    } else {
        format!("未能确认{pending}的开关，请核对游戏中的设置后重试")
    }
}

impl Runner {
    fn record_pod(&mut self, evidence: PodEvidence) {
        if let Some(host) = self.io.desktop() {
            if let Some(serial) = host.adb.serial() {
                storm_pods::observe(&host.app, serial, evidence);
            }
        }
    }

    pub(super) fn record_visible_pod(&mut self) {
        self.record_pod(PodEvidence::new(
            PodUnlock::Unlocked,
            PodSource::TeamConfirm,
        ));
    }

    fn record_item_icons(&mut self, controls: &QuestItems, checks: &mut [ItemCheck; 2]) {
        if let Some(evidence) = observe_item_icons(controls, checks) {
            self.record_pod(evidence);
        }
    }

    // Use the same icon, colour and glyph checks on an uncompressed frame.
    // The stream can lose the glyph on a translucent story control.
    fn read_special_story_items(
        &mut self,
        deadline: Instant,
    ) -> AutomationResult<Option<QuestItems>> {
        let Some(host) = self.io.desktop() else {
            return Ok(None);
        };
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("story-team.png");
        capture_original_frame_until(&host.adb, &path, &self.cancel, deadline)?;
        if self.is_cancelled()
            || self.clock.now() >= deadline
            || self.sidecar().detect(Some(&path))? != Screen::TeamConfirm
        {
            return Ok(None);
        }
        let formation = StoryFormationFrame::read(self.sidecar(), &path);
        self.read_items_on_story_frame(&path, deadline, formation)
    }

    fn read_items_on_story_frame(
        &mut self,
        path: &Path,
        deadline: Instant,
        formation: StoryFormationFrame,
    ) -> AutomationResult<Option<QuestItems>> {
        if !formation.visible_on_frame() || self.is_cancelled() || self.clock.now() >= deadline {
            return Ok(None);
        }
        Ok(Some(self.sidecar().read_quest_items(Some(path), false)?))
    }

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
        prior: &[ItemCheck; 2],
    ) -> AutomationResult<bool> {
        let names = ["茶壶", "风暴罐"];
        let mut checks = prior.each_ref().map(ItemCheck::after_modal);
        let dialog_start = self.clock.now();
        let mut last_tap = dialog_start;
        self.emit("TeamConfirm", "已打开道具自动使用设定弹窗，核对开关状态…");
        while !self.is_cancelled() {
            // The settings modal lays out storm pod and teapot side-by-side in the
            // exact same center band used by the BattleResultContinue dialog.
            let controls = self.sidecar().read_quest_items(None, true)?;
            self.record_item_icons(&controls, &mut checks);
            let last = ItemSnapshot::from_controls(&controls);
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
                self.emit_debug("TeamConfirm", &last.timeout(&checks, now, "dialog", wanted));
                let pending = (0..2)
                    .filter(|&i| !ready[i])
                    .map(|i| names[i])
                    .collect::<Vec<_>>()
                    .join("、");
                self.release_support_ocr()?;
                self.fail_action(
                    "TeamConfirm",
                    "核对出击道具",
                    failure_hint(&pending, wanted[1]),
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
        let raw_story_recheck = allows_raw_story_item_recheck(&self.config, repeat, wanted);
        let mut empty_since = None;
        let mut last_raw_probe = start;
        let mut tea = SingleTeapot::default();
        while !self.is_cancelled() {
            let detected = self.sidecar().detect(None)?;
            if detected != screen {
                tea = SingleTeapot::default();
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
                        return self.sync_cn_quest_items_dialog(close_point, wanted, &checks);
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
            self.record_item_icons(&controls, &mut checks);
            let mut last = ItemSnapshot::from_controls(&controls);
            let now = self.clock.now();
            let non_rotating = !repeat && tea.observe(&controls, now);
            let pod_absent = !repeat && tea.confirmed_absence(&controls, now);
            // On TeamConfirm, tapping the rotating item button can open the translucent
            // `道具自动使用设定` modal while `战斗开始` still matches `Screen::TeamConfirm`,
            // darkening the bottom bar so `read_quest_items` sees `Unknown`. Probe the
            // quest-items settings modal FIRST before ever considering a story info modal,
            // and require sustained `Unknown` so brief teapot/storm-pod crossfades never
            // stall on OCR and starve the `FRESH_WINDOW` tap opportunity.
            // A full empty cycle may trigger a raw recheck, never clearance.
            let empty_for = if matches!(controls.teapot, TeapotState::Absent)
                && matches!(controls.storm_pod, TeapotState::Absent)
            {
                now.duration_since(*empty_since.get_or_insert(now))
            } else {
                empty_since = None;
                Duration::ZERO
            };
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
                    return self.sync_cn_quest_items_dialog(close_point, wanted, &checks);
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
                    checks = checks.each_ref().map(ItemCheck::after_modal);
                    tea = SingleTeapot::default();
                    start = self.clock.now();
                    last_tap = start;
                    last_dialog_probe = start;
                    last_story_modal_probe = start;
                    last_raw_probe = start;
                    empty_since = None;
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
                let point = if repeat {
                    checks[i].observe_repeat(state, wanted[i], now)
                } else {
                    checks[i].observe(state, wanted[i], false, now)
                };
                if let Some(point) = point {
                    change.get_or_insert((i, point));
                }
                let stable =
                    now.duration_since(last_tap) >= if repeat { FIXED_ABSENCE } else { ROTATION };
                let allow_absence = absent && stable && (repeat || i != 1 || pod_absent);
                ready[i] = !unknown && checks[i].ready(wanted[i], allow_absence);
            }
            // A saved lock describes an older frame. Only this visit can prove absence.
            if !ready[1] && can_omit_pod(&checks[1], wanted[1], ready[0], non_rotating) {
                self.record_pod(PodEvidence::new(
                    PodUnlock::Locked,
                    PodSource::TeamConfirmNonRotating,
                ));
                ready[1] = true;
            }
            if raw_story_recheck
                && !tapped_any
                && ready == [true, false]
                && checks[1].can_recheck_raw()
                && (any_unknown || empty_for >= ROTATION)
                && now.duration_since(last_raw_probe) >= ROTATION
                && !self.is_cancelled()
            {
                last_raw_probe = now;
                probed_dialog_ocr = true;
                let deadline = start + ITEM_CHECK_TIMEOUT;
                match self.read_special_story_items(deadline).recoverable()? {
                    Ok(Some(raw)) => {
                        last = ItemSnapshot::from_controls(&raw);
                        self.emit_debug(
                            tag,
                            &format!(
                                "剧情编队原图复核：茶壶 {:?}，风暴罐 {:?}",
                                raw.teapot, raw.storm_pod
                            ),
                        );
                        let still_off = tea.observe(&raw, self.clock.now());
                        ready[1] = self.clock.now() < deadline
                            && story_pod_verified(&raw, &checks[1], still_off);
                        self.record_item_icons(&raw, &mut checks);
                        if ready[1] && still_off {
                            self.record_pod(PodEvidence::new(
                                PodUnlock::Locked,
                                PodSource::TeamConfirmNonRotating,
                            ));
                        }
                        // A live ON seen on either input must never disappear
                        // into a later sequence of absent frames.
                        for (check, state) in checks.iter_mut().zip([raw.teapot, raw.storm_pod]) {
                            match state {
                                TeapotState::On { .. } => {
                                    check.icon_seen = true;
                                    check.seen_on = true;
                                    check.matched = false;
                                }
                                TeapotState::Unknown => {
                                    check.mark_uncertain(now);
                                    empty_since = None;
                                }
                                _ => {}
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(err) => self.emit_debug(tag, &format!("剧情编队原图复核失败：{err}")),
                }
                if self.is_cancelled() {
                    break;
                }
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
            } else if self.clock.elapsed(start) >= ITEM_CHECK_TIMEOUT {
                let layout = if repeat { "repeat" } else { "team_confirm" };
                self.emit_debug(tag, &last.timeout(&checks, self.clock.now(), layout, wanted));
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
                    failure_hint(&pending, wanted[1]),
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
    fn repeat_visible_unknown_teapot_cannot_be_omitted_or_unlock_a_pod() {
        let dimmed: QuestItems = serde_json::from_str(
            r#"{"teapot":{"state":"unknown"},"teapotIconVisible":true,"stormPod":{"state":"absent"}}"#,
        ).unwrap();
        assert!(dimmed.teapot_icon_visible && !dimmed.storm_pod_icon_visible);
        let mut checks: [ItemCheck; 2] = Default::default();
        let start = Instant::now();
        assert!(observe_item_icons(&dimmed, &mut checks).is_none());
        checks[0].observe_repeat(dimmed.teapot, false, start);
        for elapsed in [POLL, POLL + FIXED_ABSENCE, ITEM_CHECK_TIMEOUT] {
            let absent: QuestItems = serde_json::from_str(
                r#"{"teapot":{"state":"absent"},"stormPod":{"state":"absent"}}"#,
            ).unwrap();
            assert!(!absent.teapot_icon_visible);
            assert!(observe_item_icons(&absent, &mut checks).is_none());
            checks[0].observe_repeat(absent.teapot, false, start + elapsed);
            assert!(!checks[0].ready(false, true));
            assert!(checks[0].uncertain_since.is_some());
            assert!(!checks[1].icon_seen);
        }
        assert!(!checks[0].after_modal().ready(false, true));
    }

    #[test]
    fn rotating_check_still_needs_a_full_cycle_after_the_last_unknown() {
        let mut check = ItemCheck::default();
        let t = Instant::now();
        check.observe(TeapotState::Unknown, false, false, t);
        check.observe(TeapotState::Unknown, false, false, t + ROTATION - POLL);
        check.observe_rotating_absence(t + ROTATION, true);
        assert!(!check.ready(false, true));
        assert_eq!(check.uncertain_since, Some(t));
        check.observe_rotating_absence(t + 2 * ROTATION, true);
        assert!(check.ready(false, true));
    }

    #[test]
    fn timeout_reports_current_readings_and_elapsed_uncertainty_in_item_order() {
        let start = Instant::now();
        let controls = QuestItems {
            teapot: TeapotState::Absent,
            storm_pod: TeapotState::Unknown,
            teapot_icon_visible: false,
            storm_pod_icon_visible: true,
        };
        let last = ItemSnapshot::from_controls(&controls);
        let mut checks: [ItemCheck; 2] = Default::default();
        checks[1].observe_icon(&controls);
        checks[1].observe_repeat(controls.storm_pod, false, start);
        let now = start + Duration::from_millis(140);
        checks[1].observe_repeat(TeapotState::Unknown, false, now);
        let log = last.timeout(&checks, now, "repeat", [true, false]);
        assert!(log.contains("layout=repeat teapot=Absent storm_pod=Unknown teapot_icon_visible=false storm_pod_icon_visible=true"));
        assert!(log.contains("icon_seen=[false, true]"));
        assert!(log.contains("uncertain_since_ms_ago=[None, Some(140)]"));
        assert!(log.contains("repeat=true wanted=[true, false]"));
        for layout in ["team_confirm", "dialog"] {
            let log = last.timeout(&checks, now, layout, [true, false]);
            assert!(log.contains(&format!("layout={layout} ")));
            assert!(log.contains("repeat=false"));
        }
    }

    fn repeat_pod(
        pod: &mut ItemCheck,
        now: Instant,
        storm_pod: TeapotState,
        storm_pod_icon_visible: bool,
        wanted: bool,
    ) -> bool {
        let controls = QuestItems {
            teapot: TeapotState::Absent,
            storm_pod,
            teapot_icon_visible: false,
            storm_pod_icon_visible,
        };
        pod.observe_icon(&controls);
        let absent = matches!(controls.storm_pod, TeapotState::Absent);
        let unknown = matches!(controls.storm_pod, TeapotState::Unknown);
        pod.observe_repeat(controls.storm_pod, wanted, now);
        !unknown && pod.ready(wanted, absent)
    }

    #[test]
    fn repeat_unknown_recovers_only_after_a_second_of_continuous_absence() {
        use TeapotState::*;
        let t = Instant::now();
        let mut pod = ItemCheck::default();
        assert!(!repeat_pod(&mut pod, t, Unknown, false, false));
        let mut absent = |ms| {
            let now = t + POLL + Duration::from_millis(ms);
            repeat_pod(&mut pod, now, Absent, false, false)
        };
        assert!(!absent(0));
        assert!(!absent(999));
        assert!(absent(1000));
    }

    #[test]
    fn repeat_another_unknown_restarts_absence() {
        use TeapotState::*;
        let t = Instant::now();
        let mut pod = ItemCheck::default();
        let mut frame = |ms, state| {
            let now = t + Duration::from_millis(ms);
            repeat_pod(&mut pod, now, state, false, false)
        };
        assert!(!frame(0, Unknown));
        assert!(!frame(100, Absent));
        assert!(!frame(950, Unknown));
        assert!(!frame(1100, Absent));
        assert!(!frame(2099, Absent));
        assert!(frame(2100, Absent));
    }

    #[test]
    fn repeat_dimmed_icon_or_prior_switch_evidence_prevents_absence_recovery() {
        use TeapotState::*;
        let t = Instant::now();
        for (visible, tapped, seen_on) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let mut pod = ItemCheck {
                tapped,
                seen_on,
                ..Default::default()
            };
            assert!(!repeat_pod(&mut pod, t, Unknown, false, false));
            assert!(!repeat_pod(&mut pod, t + POLL, Absent, visible, false));
            for now in [t + ROTATION, t + 2 * ROTATION] {
                assert!(!repeat_pod(&mut pod, now, Absent, false, false));
            }
            assert!(pod.uncertain_since.is_some());
        }
    }

    #[test]
    fn repeat_requested_pod_needs_an_explicit_on() {
        use TeapotState::*;
        let t = Instant::now();
        let mut pod = ItemCheck::default();
        assert!(!repeat_pod(&mut pod, t, Unknown, false, true));
        assert!(!repeat_pod(&mut pod, t + POLL, Absent, false, true));
        assert!(!repeat_pod(&mut pod, t + ROTATION, Absent, false, true));
        let on = On {
            point: Point::new(0.6, 0.5),
        };
        assert!(repeat_pod(&mut pod, t + ROTATION + POLL, on, true, true));
        assert!(!repeat_pod(&mut pod, t + 2 * ROTATION, Absent, false, true));
    }

    #[test]
    fn dimmed_pod_raw_recheck_allows_battle_start_with_custom_story_commands() {
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.chapter_clear = true;
        assert!(!allows_raw_story_item_recheck(
            &config,
            false,
            [false, false]
        ));
        config.story_clear = true;
        assert!(!config.story_support_only);
        assert!(allows_raw_story_item_recheck(
            &config,
            false,
            [false, false]
        ));
        assert!(!allows_raw_story_item_recheck(
            &config,
            true,
            [false, false]
        ));
        for wanted in [[true, false], [false, true], [true, true]] {
            assert!(!allows_raw_story_item_recheck(&config, false, wanted));
        }
        assert!(StoryFormationFrame::BattleStart.visible_on_frame());
        let mut pod = ItemCheck::default();
        pod.observe(TeapotState::Unknown, false, false, Instant::now());
        let raw = QuestItems {
            teapot: TeapotState::Off {
                point: Point::new(0.65, 0.94),
            },
            storm_pod: TeapotState::Off {
                point: Point::new(0.69, 0.94),
            },
            teapot_icon_visible: false,
            storm_pod_icon_visible: true,
        };
        assert!(story_pod_verified(&raw, &pod, false));
    }

    #[test]
    fn visible_dimmed_pod_requires_raw_off_and_never_forgets_a_live_on() {
        use TeapotState::*;
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut runner = Runner::cancel_on_detection(RunConfig::from_project(&project), &run);
        let mut checks: [ItemCheck; 2] = Default::default();
        let point = Point::new(0.69, 0.94);
        let frame = |storm_pod, storm_pod_icon_visible| QuestItems {
            teapot: Off { point },
            storm_pod,
            teapot_icon_visible: false,
            storm_pod_icon_visible,
        };
        let dimmed = frame(Unknown, true);
        runner.record_item_icons(&dimmed, &mut checks);
        let pod = &mut checks[1];
        pod.observe(Unknown, false, false, Instant::now());
        assert!(pod.icon_seen && !pod.seen_on);
        assert!(!pod.ready(false, true));
        assert!(!can_omit_pod(pod, false, true, true));
        assert!(pod.can_recheck_raw());
        assert!(!story_pod_verified(&frame(Absent, false), pod, true));
        assert!(!story_pod_verified(&dimmed, pod, true));
        let off = frame(Off { point }, true);
        assert!(story_pod_verified(&off, pod, false));
        runner.record_item_icons(&frame(On { point }, true), &mut checks);
        let pod = &checks[1];
        assert!(pod.seen_on);
        assert!(!pod.can_recheck_raw());
        assert!(!can_omit_pod(pod, false, true, true));
        assert!(!story_pod_verified(&off, pod, false));
        let mut next = pod.after_modal();
        next.observe(Unknown, false, false, Instant::now());
        assert!(!next.can_recheck_raw());
        assert!(!next.ready(false, true));
    }

    #[test]
    fn raw_story_items_reject_an_unrestricted_frame_after_auto_formation() {
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.chapter_clear = true;
        config.story_clear = true;
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
        let mut runner = Runner::cancel_on_detection(config, &run);
        runner.story_auto_formation_steps = 1;
        let path = Path::new("story-team.png");
        assert!(runner.check_special_story_formation(path));
        assert!(runner.config.story_support_only);
        assert!(runner.story_auto_formation_steps > 0);
        assert!(!runner.is_cancelled());
        let deadline = runner.clock.now() + ITEM_CHECK_TIMEOUT;
        let frame = StoryFormationFrame::Text {
            header: vec![],
            backline: vec![],
        };
        // An offline runner has no sidecar. Reading items here would also fail the test.
        assert!(runner
            .read_items_on_story_frame(path, deadline, frame)
            .unwrap()
            .is_none());
    }

    #[test]
    fn limited_story_requires_explicit_pod_off_even_after_a_full_empty_cycle() {
        use TeapotState::*;
        let point = Point::new(0.69, 0.94);
        let now = Instant::now();
        let mut pod = ItemCheck::default();
        pod.observe(Unknown, false, false, now);
        pod.observe(Absent, false, false, now + POLL);
        pod.observe_rotating_absence(now + ROTATION, false);
        assert!(!pod.ready(false, true)); // ordinary quest remains blocked
        let raw = |storm_pod| QuestItems {
            teapot: Absent,
            storm_pod,
            teapot_icon_visible: false,
            storm_pod_icon_visible: false,
        };
        assert!(story_pod_verified(&raw(Off { point }), &pod, false));
        for state in [Absent, Unknown, On { point }] {
            assert!(!story_pod_verified(&raw(state), &pod, false));
        }
        for teapot in [Unknown, On { point }] {
            assert!(!story_pod_verified(
                &QuestItems {
                    teapot,
                    teapot_icon_visible: false,
                    storm_pod_icon_visible: false,
                    storm_pod: Off { point }
                },
                &pod,
                false
            ));
        }
        pod.tapped = true;
        assert!(!story_pod_verified(&raw(Off { point }), &pod, false));
        pod.tapped = false;
        pod.observe(On { point }, false, false, now + ROTATION);
        assert!(!story_pod_verified(&raw(Off { point }), &pod, false));
    }

    #[test]
    fn old_lock_then_tea_off_then_rotating_pod_on_requires_an_explicit_off() {
        use TeapotState::*;
        let point = Point::new(0.69, 0.94);
        for first in [Absent, Unknown] {
            let start = Instant::now();
            let mut tea = SingleTeapot::default();
            let mut pod = ItemCheck::default();
            let mut evidence = PodEvidence::new(PodUnlock::Locked, PodSource::ManualConfirmed);
            let mut frame = |state, elapsed| {
                let now = start + elapsed;
                let items = QuestItems {
                    teapot: Off { point },
                    storm_pod: state,
                    teapot_icon_visible: false,
                    storm_pod_icon_visible: false,
                };
                if let Some(live) = pod.observe_icon(&items) {
                    evidence = live;
                }
                let quiet = tea.observe(&items, now);
                let absent = tea.confirmed_absence(&items, now);
                let tap = pod.observe(items.storm_pod, false, false, now);
                (
                    pod.ready(false, absent) || can_omit_pod(&pod, false, true, quiet),
                    evidence.state,
                    tap.is_some(),
                )
            };
            assert_eq!(
                frame(first, Duration::ZERO),
                (false, PodUnlock::Locked, false)
            );
            assert!(!frame(Absent, POLL).0);
            assert!(!frame(Absent, ROTATION).0);
            assert_eq!(
                frame(On { point }, ROTATION + POLL),
                (false, PodUnlock::Unlocked, true)
            );
            assert!(!frame(Absent, ROTATION + 2 * POLL).0);
            assert!(!frame(Absent, 3 * ROTATION).0);
            assert_eq!(
                frame(Off { point }, 3 * ROTATION + POLL),
                (true, PodUnlock::Unlocked, false)
            );
        }
    }

    #[test]
    fn locked_or_non_rotating_pod_never_bypasses_a_request_or_a_seen_switch() {
        use TeapotState::*;
        let point = Point::new(0.6906, 0.9417);
        let mut tea = SingleTeapot::default();
        let mut controls = QuestItems {
            teapot: Off { point },
            storm_pod: Unknown,
            teapot_icon_visible: false,
            storm_pod_icon_visible: false,
        };
        let start = Instant::now();
        assert!(!tea.observe(&controls, start));
        assert!(!tea.observe(&controls, start + 2 * ROTATION));
        assert!(tea.observe(&controls, start + 2 * ROTATION + POLL));
        let mut pod = ItemCheck::default();
        assert!(can_omit_pod(&pod, false, true, true));
        assert!(story_pod_verified(&controls, &pod, true));
        assert!(!can_omit_pod(&pod, true, true, true));
        assert!(!can_omit_pod(&pod, false, false, true));
        assert!(!can_omit_pod(&pod, false, true, false));
        controls.teapot = Unknown;
        assert!(!tea.observe(&controls, start + 3 * ROTATION));
        controls.teapot = Off { point };
        assert!(!tea.observe(&controls, start + 4 * ROTATION));
        controls.storm_pod_icon_visible = true;
        assert!(!tea.observe(&controls, start + 7 * ROTATION));
        assert!(!story_pod_verified(&controls, &pod, true));
        controls.storm_pod_icon_visible = false;
        controls.storm_pod = On { point };
        assert!(!story_pod_verified(&controls, &pod, true));
        pod.tapped = true;
        assert!(!can_omit_pod(&pod, false, true, true));
        pod.tapped = false;
        pod.observe(On { point }, false, false, start);
        pod.observe(Unknown, false, false, start + POLL);
        assert!(!can_omit_pod(&pod, false, true, true));
        assert!(failure_hint("风暴罐", false).contains("基础设置"));
    }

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
