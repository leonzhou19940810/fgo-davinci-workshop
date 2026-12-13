use super::*;
use crate::screen::{CvError, OcrFragment};

/// All fields refer to the same freshly captured frame. No controller state
/// or simulator truth crosses this observation boundary.
pub(crate) struct BattleFrame {
    pub screen: Screen,
    pub scene: Option<(u32, u32)>,
    pub actionable: bool,
    pub hud: Vec<OcrFragment>,
    pub body: Vec<OcrFragment>,
    pub levels: Vec<f64>,
}

impl BattleFrame {
    pub(crate) fn capture(cv: &mut SidecarClient, points: &[Point]) -> Result<Self, CvError> {
        let dir = tempfile::tempdir().map_err(|err| CvError::Other(err.to_string()))?;
        let frame = dir.path().join("skill-check.png");
        let outcome = cv.save_stream_frame_png_checked(&frame, 0.06, true)?;
        if !matches!(outcome, crate::screen::StreamFrameSaveOutcome::Saved { .. }) {
            return Err(CvError::Other(UNPROVEN.into()));
        }
        let image = Some(frame.as_path());
        let screen = cv.detect(image)?;
        let scene = cv.read_battle_scene(image, BATTLE_SCENE_REGION)?;
        let actionable = cv
            .find_element_by_name(image, BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)?
            .found
            && cv
                .find_element_by_name(image, BATTLE_SCREEN, BATTLE_ACTION_MENU_ELEMENT)?
                .found;
        let hud = cv.ocr_region(image, HUD_AREA)?.fragments;
        let body = cv
            .ocr_region(
                image,
                NormRect {
                    x: 0.12,
                    y: 0.10,
                    w: 0.76,
                    h: 0.80,
                },
            )?
            .fragments;
        let levels = points
            .iter()
            .map(|&p| cv.read_region_luma(image, skill_slot_luma_region(p)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            screen,
            scene,
            actionable,
            hud,
            body,
            levels,
        })
    }

    pub(super) fn proves(&self, data: &AttemptCheckpoint) -> bool {
        let (Some((index, _)), Some(next), Some(anchor)) =
            (data.position, data.next, data.anchor.as_ref())
        else {
            return false;
        };
        self.screen == Screen::Battle
            && self.actionable
            && self
                .scene
                .is_some_and(|(m, n)| m > 0 && m <= n && m as usize - 1 == index)
            && anchor.has_turn()
            && battle_fingerprint(&self.hud).as_ref() == Some(anchor)
            && !contains_ap_recovery_prompt(&self.body)
            && !contains_defeat_revive_prompt(&self.body)
            && !contains_explicit_revive_prompt(&self.body)
            && data.baselines.len() == next + 1
            && self.levels.len() == data.baselines.len()
            && self
                .levels
                .iter()
                .zip(&data.baselines)
                .enumerate()
                .all(|(i, (&now, &pre))| {
                    (35.0..=255.0).contains(&pre)
                        && (0.0..=255.0).contains(&now)
                        && if i < next {
                            skill_luma_indicates_cooldown(pre, now)
                        } else {
                            (pre - now).abs() <= pre * 0.10
                        }
                })
    }
}
