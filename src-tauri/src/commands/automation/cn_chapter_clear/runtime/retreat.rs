use super::*;

pub(in crate::commands::automation::cn_chapter_clear) fn diagnostic_screen(
    detection: Result<Screen, crate::screen::CvError>,
) -> Result<Option<Screen>, String> {
    Ok(detection.recoverable().map_err(|err| err.to_string())?.ok())
}

pub(in crate::commands::automation::cn_chapter_clear) use crate::runner::checkpoint::{
    battle_fingerprint, BattleFingerprint,
};

pub(super) fn read_battle_fingerprint(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<BattleFingerprint>, String> {
    let rows = cv
        .ocr_region(Some(frame), crate::runner::checkpoint::HUD_AREA)
        .recoverable()
        .map_err(|err| err.to_string())?;
    Ok(rows
        .ok()
        .and_then(|rows| battle_fingerprint(&rows.fragments)))
}

pub(in crate::commands::automation::cn_chapter_clear) fn battle_fingerprint_matches(
    expected: &BattleFingerprint,
    observed: &BattleFingerprint,
) -> bool {
    expected == observed
}

const BATTLE_CHANGED: &str =
    "检测到战斗画面已变化（非原暂停的 0 AP 场次），已取消自动撤退，请手动处理后再点重新核对并继续";

pub(in crate::commands::automation::cn_chapter_clear) fn verify_retreat_screen(
    auth: &RetreatAuthorization,
    serial: Option<&str>,
    selection_revision: u64,
    generation: u64,
    screen: Screen,
    observed: Option<&BattleFingerprint>,
) -> Result<(), String> {
    if serial != Some(auth.serial.as_str())
        || selection_revision != auth.selection_revision
        || generation != auth.game_generation.wrapping_add(1)
        || screen != Screen::Battle
        || !observed.is_some_and(|fp| battle_fingerprint_matches(&auth.fingerprint, fp))
    {
        return Err(BATTLE_CHANGED.into());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::commands::automation::cn_chapter_clear) enum RetreatStep {
    Start,
    Retreat,
    Confirm,
    Return,
    WaitMap,
}

fn retreat_button(rows: &[OcrFragment], labels: &[&str]) -> Option<Point> {
    let mut candidates = rows.iter().filter(|row| {
        row.ocr_confidence >= 0.90 && labels.contains(&row.text.replace(' ', "").as_str())
    });
    let r = candidates.next()?.region;
    candidates
        .next()
        .is_none()
        .then(|| Point::new(r.x + r.w / 2., r.y + r.h / 2.))
}

/// Only accept the expected control for this step. Never use a bare yes/close
/// match, and never replay a tap while the previous screen is fading out.
pub(in crate::commands::automation::cn_chapter_clear) fn retreat_control(
    step: RetreatStep,
    rows: &[OcrFragment],
) -> Result<Option<(Point, RetreatStep)>, String> {
    let text = rows
        .iter()
        .map(|r| r.text.replace(' ', ""))
        .collect::<String>();
    if contains_ap_recovery_prompt(rows)
        || contains_defeat_revive_prompt(rows)
        || ["圣晶石", "令咒", "续关", "复活", "继续战斗", "购买", "果实"]
            .iter()
            .any(|word| text.contains(word))
    {
        return Err("撤退时检测到资源或续关提示，已暂停，请手动核对".into());
    }
    // A menu label behind a different dialog must never authorize its Yes button.
    let asks_to_retreat = rows.iter().any(|row| {
        let line = row.text.replace(' ', "");
        row.ocr_confidence >= 0.90
            && line.contains("撤退")
            && (line.contains("是否")
                || line.contains("确定要")
                || line.contains("撤退吗")
                || line.contains("确认撤退")
                || line.contains("要撤退"))
    });
    Ok(match step {
        RetreatStep::Retreat => {
            retreat_button(rows, &["撤退"]).map(|point| (point, RetreatStep::Confirm))
        }
        RetreatStep::Confirm if asks_to_retreat => {
            let cancel = retreat_button(rows, &["取消", "否"]);
            retreat_button(rows, &["决定", "确定", "是"])
                .filter(|yes| {
                    cancel.is_some_and(|no| {
                        no.x < 0.5 && yes.x > 0.5 && yes.y > 0.5 && (no.y - yes.y).abs() < 0.06
                    })
                })
                .map(|point| (point, RetreatStep::Return))
        }
        RetreatStep::Return if !asks_to_retreat && !text.contains("是否") => {
            let buttons: &[&str] = if text.contains("撤退") {
                &["关闭", "返回地图"]
            } else {
                &["返回地图"]
            };
            retreat_button(rows, buttons).map(|point| (point, RetreatStep::WaitMap))
        }
        _ => None,
    })
}

impl DevicePort {
    pub(super) async fn retreat(&mut self, auth: RetreatAuthorization) -> Result<(), String> {
        use crate::commands::automation::cn_nav::{
            probe_cn_modal, tap_and_refresh, CnModalDecision,
        };
        let saved = self.checked()?;
        if !matches!(
            saved.workflow.mode,
            ChapterClearMode::Free | ChapterClearMode::FreeQueue
        ) || !auth.matches_attempt(&saved)
            || self
                .app
                .state::<DeviceOperationCoordinator>()
                .game_generation()
                != auth.game_generation
        {
            return Err("关卡身份或 0 AP 记录已变化，已取消撤退".into());
        }
        let stop = self.cancel_handle();
        let app = self.app.clone();
        with_cn_menu_session(
            &mut self.session,
            self.app.clone(),
            Some(stop.clone()),
            move |cv, frame, device, cancel| {
                crate::commands::automation::cn_nav::capture_fresh_frame(
                    cv, device, frame, cancel,
                )?;
                let mut step = RetreatStep::Start;
                let deadline = std::time::Instant::now() + Duration::from_secs(45);
                while std::time::Instant::now() < deadline {
                    cancel.check()?;
                    let screen = cv.detect(Some(frame))?;
                    if step == RetreatStep::Start {
                        let observed = if screen == Screen::Battle {
                            read_battle_fingerprint(cv, frame)?
                        } else {
                            None
                        };
                        let generation =
                            app.state::<DeviceOperationCoordinator>().game_generation();
                        let revision = app
                            .state::<Mutex<AdbDeviceSettings>>()
                            .lock_or_recover()
                            .selection_revision;
                        verify_retreat_screen(
                            &auth,
                            device.serial(),
                            revision,
                            generation,
                            screen,
                            observed.as_ref(),
                        )?;
                    }
                    match probe_cn_modal(cv, frame, Some(screen))? {
                        CnModalDecision::PauseDanger { reason, .. } => return Err(reason),
                        CnModalDecision::None => {}
                        _ => return Err("撤退时出现其他弹窗，请手动核对后继续".into()),
                    }
                    if matches!(step, RetreatStep::Return | RetreatStep::WaitMap)
                        && !matches!(screen, Screen::Battle | Screen::Attack)
                        && find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some()
                    {
                        return Ok(());
                    }
                    let action = match step {
                        RetreatStep::Start => {
                            find_point(cv, frame, "Battle", "battle_action_menu")?
                                .map(|point| (point, RetreatStep::Retreat))
                        }
                        RetreatStep::WaitMap => None,
                        _ => {
                            let rows = cv
                                .ocr_region(
                                    Some(frame),
                                    NormRect {
                                        x: 0.04,
                                        y: 0.05,
                                        w: 0.92,
                                        h: 0.92,
                                    },
                                )?
                                .fragments;
                            retreat_control(step, &rows)?
                        }
                    };
                    if let Some((point, next)) = action {
                        let size = tap_size(device, frame)?;
                        if stop.load(Ordering::Acquire) {
                            return Err("章节清理已停止".into());
                        }
                        tap_and_refresh(cv, device, frame, cancel, size, point, 600)?;
                        step = next;
                    } else {
                        cancel.wait(Duration::from_millis(450));
                        crate::commands::automation::cn_nav::capture_frame(
                            cv, device, frame, cancel,
                        )?;
                    }
                }
                Err("未能确认撤退按钮或返回地图，请手动回到地图后再继续".into())
            },
        )
        .await?;
        self.checked()?;
        self.returned_to_map = true;
        Ok(())
    }
}
