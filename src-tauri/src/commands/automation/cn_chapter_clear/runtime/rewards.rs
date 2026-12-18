use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::commands::automation::cn_chapter_clear) enum ClearRewardOutcome {
    Clear,
    ApRecovery,
}

const AP_RECOVERY_PAUSE_REASON: &str = "出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石";

pub(in crate::commands::automation::cn_chapter_clear) fn classify_clear_reward_danger(
    decision: crate::commands::automation::cn_nav::CnModalDecision,
) -> Result<Option<ClearRewardOutcome>, String> {
    match decision {
        crate::commands::automation::cn_nav::CnModalDecision::PauseDanger { kind, reason } => {
            if kind == crate::commands::automation::cn_nav::CnDangerKind::ApRecovery {
                Ok(Some(ClearRewardOutcome::ApRecovery))
            } else {
                Err(reason)
            }
        }
        _ => Ok(None),
    }
}

pub(super) async fn close_clear_reward(
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    close_clear_reward_in_session(&mut None, app, cancel, false).await
}

pub(super) async fn close_clear_reward_checked(
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
) -> Result<ClearRewardOutcome, String> {
    close_clear_reward_in_session_checked(&mut None, app, cancel, false).await
}

pub(in crate::commands::automation::cn_chapter_clear) fn needs_reward_check(
    map_confirmed: bool,
    quest_id: u32,
    prior: Option<&ChapterQuestObservation>,
) -> bool {
    !map_confirmed
        || !prior
            .filter(|p| p.quest_id == quest_id)
            .and_then(super::super::workflow::remaining)
            .is_some_and(|left| left > 1)
}

pub(super) async fn close_clear_reward_in_session(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    map_confirmed: bool,
) -> Result<(), String> {
    match close_clear_reward_in_session_checked(session, app, cancel, map_confirmed).await? {
        ClearRewardOutcome::Clear => Ok(()),
        ClearRewardOutcome::ApRecovery => Err(AP_RECOVERY_PAUSE_REASON.into()),
    }
}

pub(super) async fn close_clear_reward_in_session_checked(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    map_confirmed: bool,
) -> Result<ClearRewardOutcome, String> {
    let app_for_loop = app.clone();
    with_cn_menu_session(
        session,
        app,
        Some(cancel),
        move |cv, frame, device, cancel| {
            // A first-clear reward can appear after the normal continue dialog. Only
            // dismiss the recognized reward title + its own continue control, always
            // guarding through the shared total-order `probe_cn_modal` first.
            if !map_confirmed {
                cancel.wait(Duration::from_millis(500));
            }
            let mut need_fresh = true;
            for _ in 0..8 {
                cancel.check()?;
                enum RewardStep {
                    Tap((u32, u32), Point),
                    ApRecovery,
                    Done,
                }
                let step = crate::commands::automation::cn_nav::observe_with_recovery(
                    &app_for_loop,
                    cv,
                    device,
                    cancel,
                    frame,
                    need_fresh,
                    |cv, frame, size| {
                        let modal = crate::commands::automation::cn_nav::probe_cn_modal(
                            cv, frame, None,
                        )?;
                        if matches!(
                            classify_clear_reward_danger(modal)?,
                            Some(ClearRewardOutcome::ApRecovery)
                        ) {
                            return Ok(RewardStep::ApRecovery);
                        }
                        if let Some(close_pt) =
                            story_frame::detect_servant_detail_close_button(cv, frame)?
                        {
                            return Ok(RewardStep::Tap(size, close_pt));
                        }
                        let next = cv.find_element_by_name(
                            Some(frame),
                            "InterludeCompletion",
                            "reward_continue",
                        )?;
                        let reward_pt = if next.found {
                            Some(Point::new(next.x, next.y))
                        } else {
                            let bot = cv
                                .ocr_region(Some(frame), crate::runner::CN_REWARD_CONTINUE_OCR_AREA)
                                .map(|r| r.fragments)
                                .unwrap_or_default();
                            crate::runner::cn_reward_continue_ocr_point(&bot)
                        };
                        if let Some(pt) = reward_pt {
                            return Ok(RewardStep::Tap(size, pt));
                        }
                        Ok(RewardStep::Done)
                    },
                )?;
                match step {
                    RewardStep::Tap(size, pt) => {
                        cancel.check()?;
                        crate::touch::tap_humanized_with_cv(device, cv, size, pt)?;
                        need_fresh = true;
                        cancel.wait(Duration::from_millis(600));
                    }
                    RewardStep::ApRecovery => return Ok(ClearRewardOutcome::ApRecovery),
                    RewardStep::Done => return Ok(ClearRewardOutcome::Clear),
                }
            }
            Err("首通奖励页未退出，请核对后重试".into())
        },
    )
    .await
}
