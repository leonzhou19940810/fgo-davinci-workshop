//! Friend-point screen observations and device input.

use crate::sync_util::MutexExt;
use super::*;

impl FriendPointSummonRunner {
    pub(super) fn observe(&mut self) -> AutomationResult<ObservedScreen> {
        let confirmation = self.probe(CONFIRMATION_ELEMENT)?.found;
        let result_continue_100 = self.probe(CONTINUE_100_ELEMENT)?.found;
        let main = self.probe(MAIN_ELEMENT)?.found;
        let summon_shell = self.probe(SUMMON_SHELL_ELEMENT)?.found;
        Ok(classify_snapshot(ProbeSnapshot {
            confirmation,
            result_continue_100,
            main,
            summon_shell,
        }))
    }

    pub(super) fn observe_start(
        &mut self,
        allow_capture: bool,
    ) -> AutomationResult<ObservedScreen> {
        // Every probe sees the same frame, including the resolution check.
        let current = capture_frame(self.sidecar())?;
        if let Some(reference) = self.home_reference.lock_or_recover().as_ref() {
            reference.validate_size(current.size)?;
        }
        let frame = Some(current.frame.path());
        let mut snapshot = ProbeSnapshot {
            confirmation: self.probe_at(frame, CONFIRMATION_ELEMENT)?.found,
            result_continue_100: self.probe_at(frame, CONTINUE_100_ELEMENT)?.found,
            summon_shell: self.probe_at(frame, SUMMON_SHELL_ELEMENT)?.found,
            main: false,
        };
        if can_record_home(snapshot) {
            let mut home_reference = self.home_reference.lock_or_recover();
            if let Some(reference) = home_reference.as_ref() {
                snapshot.main =
                    reference.matches(self.sidecar.as_mut().unwrap(), current.frame.path())?;
            } else if allow_capture {
                // Do not match the captured frame against itself or replace the
                // reference with an unexpected page later in the task.
                *home_reference = Some(current);
            }
        }
        Ok(classify_snapshot(snapshot))
    }

    pub(super) fn probe(&mut self, element: &str) -> AutomationResult<ElementMatch> {
        Ok(self.probe_at(None, element)?)
    }

    pub(super) fn probe_at(
        &mut self,
        frame: Option<&Path>,
        element: &str,
    ) -> AutomationResult<ElementMatch> {
        Ok(self
            .sidecar()
            .find_element_by_name(frame, SCREEN_NAME, element)
            .context(format!("{SCREEN_NAME}.{element}"))?)
    }

    pub(super) fn continue_button_point(&mut self) -> AutomationResult<Option<Point>> {
        let result = self.probe(CONTINUE_100_ELEMENT)?;
        Ok(result.found.then_some(Point::new(result.x, result.y)))
    }

    pub(super) fn sidecar(&mut self) -> &mut SidecarClient {
        self.sidecar
            .as_mut()
            .expect("friend point summon sidecar missing")
    }

    pub(super) fn tap_at(&mut self, screen: &str, point: Point) -> bool {
        let (px, py) = point.to_physical(self.screen_w, self.screen_h);
        match self.touch.tap(px, py) {
            Ok(()) => true,
            Err(error) => {
                self.fail(screen, format!("点击失败: {error}"));
                false
            }
        }
    }
}
