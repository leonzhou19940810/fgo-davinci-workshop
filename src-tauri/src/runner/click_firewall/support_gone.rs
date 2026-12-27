//! The chosen support no longer exists, for example after the daily reset. The
//! game then refuses the start and offers only 退出, which leads to the terminal.
use super::*;
use crate::commands::automation::cn_nav::normalize_cjk_ocr_variants;
use crate::screen::OcrFragment;

/// The dialog is translucent, so the loading tip behind it is read as well. Its
/// text is arbitrary and may name AP or quartz. The exact notice and the only
/// button decide instead of the usual list of forbidden words.
fn exit_button(rows: &[OcrFragment]) -> Option<Point> {
    let mut notice = false;
    let mut button = None;
    for row in rows {
        let text = normalize_cjk_ocr_variants(&row.text);
        // The decorative "confirmation" under the button is not a label.
        let word: String = text
            .chars()
            .filter(|c| c.is_alphanumeric() && !c.is_ascii())
            .collect();
        if word.is_empty() {
            continue;
        }
        let r = row.region;
        let p = Point::new(r.x + r.w / 2., r.y + r.h / 2.);
        if word == "该支援角色不存在" {
            if notice || row.ocr_confidence < 0.90 || !(0.38..=0.58).contains(&p.y) {
                return None;
            }
            notice = true;
        } else if (0.66..=0.90).contains(&p.y) && (0.14..=0.86).contains(&p.x) {
            // Any second label there, even an uncertain one, vetoes the tap.
            if button.is_some()
                || word != "退出"
                || row.ocr_confidence < 0.90
                || !(0.42..=0.58).contains(&p.x)
            {
                return None;
            }
            button = Some(p);
        }
    }
    button.filter(|_| notice)
}

impl Runner {
    /// Closes the notice and ends this segment. A task with a bound quest is
    /// handed back to the route, which enters the quest again and picks another
    /// support. Without one the run stops and says what to do.
    pub(in crate::runner) fn handle_support_gone(
        &mut self,
        screen: Screen,
        probe_at: &mut Option<Instant>,
    ) -> AutomationResult<NetworkRetryAction> {
        let now = self.clock.now();
        if self.server != Server::Cn
            || screen != Screen::Unknown
            || self.is_cancelled()
            || self.resume_pending()
            || probe_at.is_some_and(|at| now < at)
        {
            return Ok(NetworkRetryAction::NoMatch);
        }
        let action = self
            .touch
            .try_dialog(self.io.port(), &self.cancel, false, |frame| {
                Ok(exit_button(
                    &frame.ocr_with_min_score(DIALOG_AREA, 0.0)?.fragments,
                ))
            })?;
        match action {
            NetworkRetryAction::NoMatch => *probe_at = Some(now + SUPPORT_GONE_PROBE),
            NetworkRetryAction::Tapped => self.leave_after_support_gone(),
            _ => {}
        }
        Ok(action)
    }

    fn leave_after_support_gone(&mut self) {
        const GONE: &str = "所选助战已失效（可能刚跨天），游戏已退回终端";
        let bound = self.config.maintenance_id.is_some() && self.bond_route.is_some();
        if !bound || self.should_stop_after_current() {
            self.fail_action(
                "SupportSelect",
                "进入战斗",
                format!("{GONE}；请重新进入关卡后开始"),
            );
            return;
        }
        if let Some(app) = self.io.app() {
            if let Err(error) =
                crate::commands::automation::cn_battle_maintenance::request_reentry(
                    app,
                    &self.config,
                    self.completed_mission_runs,
                    &self.ap_recovery_usage,
                )
            {
                self.fail_action("SupportSelect", "重新进入关卡", format!("{GONE}；{error}"));
                return;
            }
        }
        self.emit(
            "BattleMaintenance",
            &format!("{GONE}，正在重新进入原关卡并另选助战"),
        );
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
    }
}

/// Each look reads the whole dialog area, so do not repeat it on every poll.
const SUPPORT_GONE_PROBE: Duration = Duration::from_secs(4);

/// Read from the game on 2026-12-27, including the loading tip behind it.
#[cfg(test)]
pub(super) fn real_notice() -> Vec<OcrFragment> {
    [
        ("小贴士", 1.0, 0.441, 0.236, 0.118, 0.068),
        ("该支援角色不存在。", 1.0, 0.365, 0.439, 0.255, 0.067),
        ("长按敌方生命槽，", 1.0, 0.421, 0.5, 0.148, 0.036),
        ("可以对敌方详情进行确认。", 1.0, 0.381, 0.537, 0.226, 0.041),
        ("退出", 1.0, 0.465, 0.75, 0.069, 0.066),
        ("a ti o n", 0.855, 0.515, 0.831, 0.067, 0.021),
    ]
    .into_iter()
    .map(|(text, ocr_confidence, x, y, w, h)| OcrFragment {
        text: text.into(),
        ocr_confidence,
        region: NormRect { x, y, w, h },
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_notice_with_its_single_button_is_closed() {
        let rows = real_notice();
        let point = exit_button(&rows).unwrap();
        assert!((point.x - 0.4995).abs() < 1e-9 && (point.y - 0.783).abs() < 1e-9);
        // The tip behind the dialog changes and may name any resource.
        let mut tip = rows.clone();
        tip[3].text = "使用圣晶石可以回复AP。".into();
        assert!(exit_button(&tip).is_some());

        for (index, text) in [
            (1, "是否退出当前关卡？"),
            (1, "该支援角色"),
            (4, "决定"),
            (4, "撤退"),
            (5, "取消"),
            (5, "退出"),
        ] {
            let mut other = rows.clone();
            other[index].text = text.into();
            assert!(exit_button(&other).is_none(), "{text}");
        }
        for index in [1, 4] {
            let mut weak = rows.clone();
            weak[index].ocr_confidence = 0.89;
            assert!(exit_button(&weak).is_none());
            let mut missing = rows.clone();
            missing.remove(index);
            assert!(exit_button(&missing).is_none());
        }
    }
}
