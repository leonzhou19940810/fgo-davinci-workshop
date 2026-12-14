//! Observations consumed by the battle loop. A port reports pixels and CV
//! readings only. It cannot decide that an action, turn or quest succeeded.
use super::*;
use crate::screen::{CvError, ElementMatch, OcrRegionResult};

pub(crate) type Reading<T> = Result<T, CvError>;

#[derive(Default)]
pub(crate) struct SkillSample {
    pub core: Option<f64>,
    pub menu: Option<bool>,
    pub slot: Option<f64>,
    pub image: Option<PathBuf>,
}

pub(crate) trait ObservationPort: Send {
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
    fn ocr_with_min_score(&mut self, area: NormRect, _min_score: f64) -> Reading<OcrRegionResult> {
        self.ocr(area)
    }
    fn slot_luma(&mut self, point: Point) -> Reading<f64>;
    fn skill_sample(
        &mut self,
        slot: Option<Point>,
        scratch: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillSample>;
    fn skill_dialog(&mut self, image: Option<&Path>) -> Reading<SkillUseDialogProbe>;
    fn cards(
        &mut self,
        ids: &[u32],
        assets: Option<&Path>,
        wait: bool,
        crit: bool,
    ) -> Reading<Vec<CommandCardMatch>>;
}

impl ObservationPort for SidecarClient {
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
        Ok(self.find_element(None, template, region, threshold)?.is_some())
    }
    fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
        self.read_battle_scene(None, BATTLE_SCENE_REGION)
    }
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        self.ocr_region(None, area)
    }
    fn ocr_with_min_score(&mut self, area: NormRect, min_score: f64) -> Reading<OcrRegionResult> {
        self.ocr_region_with_min_score(None, area, min_score)
    }
    fn slot_luma(&mut self, point: Point) -> Reading<f64> {
        self.read_region_luma(None, skill_slot_luma_region(point))
    }

    // All three readings must describe one fresh frame. Never reuse the PNG
    // after a stalled stream, even if the previous image looked actionable.
    fn skill_sample(
        &mut self,
        slot: Option<Point>,
        scratch: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillSample> {
        if scratch.is_none() {
            *scratch = Some(tempfile::tempdir()?);
        }
        let frame = scratch.as_ref().unwrap().path().join("activation.png");
        let saved = self
            .save_stream_frame_png_checked(&frame, 0.06, true)
            .recoverable()?;
        if !matches!(
            saved,
            Ok(crate::screen::StreamFrameSaveOutcome::Saved { .. })
        ) {
            return Ok(SkillSample::default());
        }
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
            return Ok(SkillSample {
                core,
                ..Default::default()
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
        Ok(SkillSample {
            core,
            menu,
            slot,
            image: Some(frame),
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
    Offline(Box<dyn ObservationPort>),
}

impl RunnerIo {
    pub(super) fn desktop(&mut self) -> Option<&mut Desktop> {
        match self {
            Self::Device(host) => Some(host),
            #[cfg(test)]
            Self::Offline(_) => None,
        }
    }

    pub(super) fn app(&self) -> Option<&crate::ProfileApp> {
        match self {
            Self::Device(host) => Some(&host.app),
            #[cfg(test)]
            Self::Offline(_) => None,
        }
    }

    pub(super) fn port(&mut self) -> &mut dyn ObservationPort {
        match self {
            Self::Device(host) => host.cv.as_mut().expect("runner sidecar missing"),
            #[cfg(test)]
            Self::Offline(port) => port.as_mut(),
        }
    }
}

impl Runner {
    pub(super) fn app(&self) -> &crate::ProfileApp {
        self.io.app().expect("desktop-only operation")
    }

    pub(super) fn observations(&mut self) -> &mut dyn ObservationPort {
        self.io.port()
    }

    pub(crate) fn sidecar(&mut self) -> &mut SidecarClient {
        self.io
            .desktop()
            .and_then(|host| host.cv.as_mut())
            .expect("desktop-only CV operation")
    }
}
