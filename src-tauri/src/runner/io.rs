//! Observations consumed by the battle loop. A port reports pixels and CV
//! readings only. It cannot decide that an action, turn or quest succeeded.
use super::*;
use crate::screen::{ConfirmFailure, CvError, ElementMatch, OcrRegionResult};

pub(crate) type Reading<T> = Result<T, CvError>;

#[derive(Default)]
pub(crate) struct SkillSample {
    pub frame_id: Option<u64>,
    pub static_frame: bool,
    pub core: Option<f64>,
    pub menu: Option<bool>,
    pub slot: Option<f64>,
    pub image: Option<PathBuf>,
}

#[derive(Default)]
pub(crate) struct SkillFrame {
    pub sample: SkillSample,
    pub dialog_probe: Option<SkillUseDialogProbe>,
}

/// Read-only stream access for a dialog whose target must still be current
/// after OCR. None is a live, unchanged stream head, never a failed read.
pub(crate) trait DialogStream: ObservationPort {
    fn read_frame(
        &mut self,
        after: Option<u64>,
        inspect: &mut dyn FnMut(&mut dyn DialogStream) -> Reading<()>,
    ) -> Reading<Option<u64>>;
    fn luma(&mut self, area: NormRect) -> Reading<f64>;
    fn recovery_dialog(&mut self) -> Reading<(Screen, Option<String>)>;
    fn verify_confirmation(
        &mut self,
        after: u64,
        screen: Screen,
        slider: Option<&str>,
        regions: &[NormRect],
        baseline: &[f64],
    ) -> Result<u64, ConfirmFailure>;
}

pub(crate) trait ObservationPort: Send {
    fn dialog_stream(&mut self) -> Option<&mut dyn DialogStream> {
        None
    }
    // None indicates a live stream with no newer frame. A stale 1x icon
    // cannot authorize another tap or a fallback to card selection.
    fn speed_frame(&mut self, after: Option<u64>) -> Reading<Option<(u64, Screen, bool, bool)>> {
        fn inspect(port: &mut (impl ObservationPort + ?Sized)) -> Reading<(Screen, bool, bool)> {
            let screen = port.screen()?;
            if screen != Screen::Attack {
                return Ok((screen, false, false));
            }
            let two = port
                .element(ATTACK_SCREEN, ATTACK_SCREEN_SPEED_2_ELEMENT)?
                .found;
            let one = !two
                && port
                    .element(ATTACK_SCREEN, ATTACK_SCREEN_SPEED_1_ELEMENT)?
                    .found;
            Ok((screen, two, one))
        }
        if let Some(stream) = self.dialog_stream() {
            let mut sample = None;
            let id = stream.read_frame(after, &mut |frame| {
                sample = Some(inspect(frame)?);
                Ok(())
            })?;
            return match (id, sample) {
                (Some(id), Some((screen, two, one))) if id > after.unwrap_or(0) => {
                    Ok(Some((id, screen, two, one)))
                }
                (None, None) if after.is_some() => Ok(None),
                _ => Err("战斗速度画面帧号无效".into()),
            };
        }
        let (screen, two, one) = inspect(self)?;
        Ok(Some((after.unwrap_or(0) + 1, screen, two, one)))
    }

    fn battle_ready(&mut self) -> Reading<(bool, bool)> {
        Ok((
            self.element(BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)?.found,
            self.element(BATTLE_SCREEN, BATTLE_ACTION_MENU_ELEMENT)?
                .found,
        ))
    }
    fn screen(&mut self) -> Reading<Screen>;
    fn battle_frame(&mut self, points: &[Point]) -> Reading<checkpoint::BattleFrame>;
    fn label(&mut self) -> Reading<(String, f64)>;
    fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch>;
    fn template_found(
        &mut self,
        _template: &str,
        _region: NormRect,
        _threshold: f64,
    ) -> Reading<bool> {
        Ok(false)
    }
    fn scene(&mut self) -> Reading<Option<(u32, u32)>>;
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult>;
    fn ordinary_dialog(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        self.ocr(area)
    }
    fn input_pending(&mut self) {}
    fn raid_ocr(&mut self, area: NormRect, _title: &str) -> Reading<OcrRegionResult> {
        self.ocr(area)
    }
    fn ocr_with_min_score(&mut self, area: NormRect, _min_score: f64) -> Reading<OcrRegionResult> {
        self.ocr(area)
    }
    fn slot_luma(&mut self, point: Point) -> Reading<f64>;
    /// Icon frames of these skill slots, 0 to 1, all read from one frame.
    fn skill_icon_edges(&mut self, points: &[Point]) -> Reading<Vec<f64>> {
        Ok(vec![1.0; points.len()])
    }
    fn skill_sample(
        &mut self,
        slot: Option<Point>,
        scratch: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillSample>;
    fn skill_frame(
        &mut self,
        slot: Option<Point>,
        scratch: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillFrame> {
        Ok(SkillFrame {
            sample: self.skill_sample(slot, scratch)?,
            dialog_probe: None,
        })
    }
    fn skill_dialog(&mut self, image: Option<&Path>) -> Reading<SkillUseDialogProbe>;
    fn cards(
        &mut self,
        ids: &[u32],
        assets: Option<&Path>,
        wait: bool,
        crit: bool,
    ) -> Reading<Vec<CommandCardMatch>>;
}

fn save_skill_png(
    mut save: impl FnMut(bool) -> Reading<crate::screen::StreamFrameSaveOutcome>,
) -> AutomationResult<bool> {
    use crate::screen::StreamFrameSaveOutcome::*;
    match save(true)? {
        Saved { .. } => Ok(false),
        StreamDead(reason) => Err(reason.into()),
        // Re-encode the latest live frame, never use a previously saved file.
        StaticScreenNoNewerFrame => match save(false)? {
            Saved { .. } => Ok(true),
            StreamDead(reason) => Err(reason.into()),
            StaticScreenNoNewerFrame => Err("无法获取当前技能画面".into()),
        },
    }
}

#[cfg(test)]
#[test]
fn debug_capture_propagates_dead_stream_including_after_static_frame() {
    use crate::screen::StreamFrameSaveOutcome::*;
    for static_first in [true, false] {
        let error = save_skill_png(|newer| {
            Ok(if static_first && newer {
                StaticScreenNoNewerFrame
            } else {
                StreamDead("decoder stopped".into())
            })
        })
        .unwrap_err();
        assert!(error.to_string().contains("decoder stopped"));
    }
    assert!(save_skill_png(|newer| Ok(if newer {
        StaticScreenNoNewerFrame
    } else {
        Saved { size: (1920, 1080) }
    }))
    .unwrap());
}

impl DialogStream for SidecarClient {
    fn read_frame(
        &mut self,
        after: Option<u64>,
        inspect: &mut dyn FnMut(&mut dyn DialogStream) -> Reading<()>,
    ) -> Reading<Option<u64>> {
        use crate::screen::StreamFrameSaveOutcome::*;
        if !self.is_healthy()
            || self.stream_size().is_none()
            || (after.is_some() && self.stream_frame_id() != after)
        {
            return Err("无法确认弹窗画面所属的视频帧".into());
        }
        // The sidecar checks the decoder head under its frame lock. In
        // particular, stream_frame_id() alone is only our last cached ID.
        match self.freeze_stream_frame(None, 0.0, after.is_some())? {
            StaticScreenNoNewerFrame if after.is_some() => Ok(None),
            StaticScreenNoNewerFrame => Err("没有可用的弹窗画面".into()),
            StreamDead(reason) => Err(reason.into()),
            Saved { .. } => {
                let id = self.read_frozen(|cv| -> Reading<u64> {
                    let id = cv.stream_frame_id().ok_or("弹窗画面缺少帧号")?;
                    inspect(cv)?;
                    Ok(id)
                })?;
                if !self.is_healthy() {
                    return Err("释放弹窗快照失败".into());
                }
                Ok(Some(id))
            }
        }
    }

    fn recovery_dialog(&mut self) -> Reading<(Screen, Option<String>)> {
        self.detect_recovery_dialog()
    }

    fn verify_confirmation(
        &mut self,
        after: u64,
        screen: Screen,
        slider: Option<&str>,
        regions: &[NormRect],
        baseline: &[f64],
    ) -> Result<u64, ConfirmFailure> {
        self.verify_confirmation_head(after, screen, slider, regions, baseline)
    }

    fn luma(&mut self, area: NormRect) -> Reading<f64> {
        self.read_region_luma(None, area)
    }
}

impl ObservationPort for SidecarClient {
    fn dialog_stream(&mut self) -> Option<&mut dyn DialogStream> {
        Some(self)
    }

    fn battle_ready(&mut self) -> Reading<(bool, bool)> {
        self.probe_battle_ready()
    }
    fn battle_frame(&mut self, points: &[Point]) -> Reading<checkpoint::BattleFrame> {
        checkpoint::BattleFrame::capture(self, points)
    }
    fn screen(&mut self) -> Reading<Screen> {
        self.detect(None)
    }
    fn label(&mut self) -> Reading<(String, f64)> {
        self.detect_label_full(None)
    }
    fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
        self.find_element_by_name(None, screen, name)
    }
    fn template_found(
        &mut self,
        template: &str,
        region: NormRect,
        threshold: f64,
    ) -> Reading<bool> {
        Ok(self
            .find_element(None, template, region, threshold)?
            .is_some())
    }
    fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
        self.read_battle_scene(None, BATTLE_SCENE_REGION)
    }
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        self.ocr_region(None, area)
    }
    fn ordinary_dialog(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        self.compact_dialog(area)
    }
    fn input_pending(&mut self) {
        self.invalidate_dialog_read();
    }
    fn raid_ocr(&mut self, area: NormRect, title: &str) -> Reading<OcrRegionResult> {
        self.ocr_activity(None, area, Some(title))
    }
    fn ocr_with_min_score(&mut self, area: NormRect, min_score: f64) -> Reading<OcrRegionResult> {
        self.ocr_region_with_min_score(None, area, min_score)
    }
    fn slot_luma(&mut self, point: Point) -> Reading<f64> {
        self.read_region_luma(None, skill_slot_luma_region(point))
    }
    fn skill_icon_edges(&mut self, points: &[Point]) -> Reading<Vec<f64>> {
        self.read_skill_icon_edges(points)
    }

    fn skill_sample(
        &mut self,
        slot: Option<Point>,
        scratch: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillSample> {
        Ok(self.skill_frame(slot, scratch)?.sample)
    }

    fn skill_frame(
        &mut self,
        slot: Option<Point>,
        scratch: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillFrame> {
        let Some(dir) = scratch else {
            let Some(state) = self.sample_skill_state(slot.map(skill_slot_luma_region))? else {
                return Ok(SkillFrame::default());
            };
            return Ok(SkillFrame {
                sample: SkillSample {
                    frame_id: Some(state.frame_id),
                    static_frame: state.static_frame,
                    core: Some(state.core_luma),
                    menu: Some(state.menu_found),
                    slot: state.slot_luma,
                    image: None,
                },
                dialog_probe: Some(state.dialog_probe),
            });
        };

        // Only diagnostic captures need a PNG. Do not read a stale debug file.
        let frame = dir.path().join("activation.png");
        let previous = self.stream_frame_id();
        let reused =
            save_skill_png(|newer| self.save_stream_frame_png_checked(&frame, 0.06, newer))?;
        let frame_id = self.stream_frame_id();
        let static_frame = reused && frame_id == previous;
        let core = self
            .read_region_luma(
                Some(&frame),
                NormRect {
                    x: 0.1,
                    y: 0.1,
                    w: 0.8,
                    h: 0.8,
                },
            )
            .recoverable()?
            .ok();
        if !core.is_some_and(|v| v >= 12.0) {
            return Ok(SkillFrame {
                sample: SkillSample {
                    core,
                    frame_id,
                    static_frame,
                    image: Some(frame),
                    ..Default::default()
                },
                dialog_probe: None,
            });
        }
        let menu = self
            .find_element_by_name(Some(&frame), BATTLE_SCREEN, BATTLE_ACTION_MENU_ELEMENT)
            .recoverable()?
            .ok()
            .map(|m| m.found);
        let slot = match (menu, slot) {
            (Some(true), Some(pos)) => self
                .read_region_luma(Some(&frame), skill_slot_luma_region(pos))
                .recoverable()?
                .ok(),
            _ => None,
        };
        Ok(SkillFrame {
            sample: SkillSample {
                core,
                frame_id,
                static_frame,
                menu,
                slot,
                image: Some(frame),
            },
            dialog_probe: None,
        })
    }
    fn skill_dialog(&mut self, image: Option<&Path>) -> Reading<SkillUseDialogProbe> {
        self.probe_skill_use_dialog(
            image,
            SKILL_USE_DIALOG_TEMPLATE,
            SKILL_USE_DIALOG_REGION,
            SKILL_USE_DIALOG_THRESHOLD,
            SKILL_USE_CONFIRM_REGION,
        )
    }
    fn cards(
        &mut self,
        ids: &[u32],
        assets: Option<&Path>,
        wait: bool,
        crit: bool,
    ) -> Reading<Vec<CommandCardMatch>> {
        self.find_command_cards(None, None, ids, assets, wait, crit)
    }
}

pub(super) struct Desktop {
    pub app: crate::ProfileApp,
    pub adb: Adb,
    pub cv: Option<SidecarClient>,
}

pub(super) enum RunnerIo {
    Device(Box<Desktop>),
    #[cfg(test)]
    Scripted(Box<SidecarClient>),
    #[cfg(test)]
    Offline(Box<dyn ObservationPort>),
}

impl RunnerIo {
    pub(super) fn desktop(&mut self) -> Option<&mut Desktop> {
        match self {
            Self::Device(host) => Some(host),
            #[cfg(test)]
            Self::Offline(_) | Self::Scripted(_) => None,
        }
    }

    pub(super) fn app(&self) -> Option<&crate::ProfileApp> {
        match self {
            Self::Device(host) => Some(&host.app),
            #[cfg(test)]
            Self::Offline(_) | Self::Scripted(_) => None,
        }
    }

    pub(super) fn port(&mut self) -> &mut dyn ObservationPort {
        match self {
            Self::Device(host) => host.cv.as_mut().expect("runner sidecar missing"),
            #[cfg(test)]
            Self::Scripted(cv) => cv.as_mut(),
            #[cfg(test)]
            Self::Offline(port) => port.as_mut(),
        }
    }

    fn client(&mut self) -> Option<&mut SidecarClient> {
        match self {
            Self::Device(host) => host.cv.as_mut(),
            #[cfg(test)]
            Self::Scripted(cv) => Some(cv),
            #[cfg(test)]
            Self::Offline(_) => None,
        }
    }
}

impl Runner {
    pub(super) fn start_ocr_metrics(&mut self) {
        if let Some(cv) = self.io.desktop().and_then(|host| host.cv.as_mut()) {
            cv.begin_battle_ocr_stats();
        }
    }

    pub(super) fn report_ocr_metrics(&mut self) {
        if let Some(summary) = self
            .io
            .desktop()
            .and_then(|host| host.cv.as_mut())
            .and_then(|cv| cv.take_battle_ocr_stats())
        {
            self.emit_debug("Battle", &summary);
        }
    }

    pub(super) fn recycle_idle_ocr(&mut self) {
        if let Some(cv) = self.io.desktop().and_then(|host| host.cv.as_mut()) {
            if let Err(error) = cv.recycle_ocr_if_due() {
                self.emit_debug(
                    "Battle",
                    &format!("[ocr] 空档预热未完成，下一次识别会按需启动 {error}"),
                );
            }
        }
    }

    pub(super) fn app(&self) -> &crate::ProfileApp {
        self.io.app().expect("desktop-only operation")
    }

    pub(super) fn observations(&mut self) -> &mut dyn ObservationPort {
        self.io.port()
    }

    pub(crate) fn sidecar(&mut self) -> &mut SidecarClient {
        self.io.client().expect("desktop-only CV operation")
    }

    /// Only a healthy client can turn a transient observation failure into a
    /// miss. Keep the original error (including template metadata) on failure.
    pub(super) fn recoverable_probe<T>(
        &mut self,
        reading: Reading<T>,
    ) -> AutomationResult<AutomationResult<T>> {
        let result = reading.recoverable()?;
        if self.io.client().is_some_and(|cv| !cv.is_healthy()) {
            return Err(result.err().unwrap_or_else(|| "识别进程已不可用".into()));
        }
        Ok(result)
    }
}
