use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::commands::automation::cn_chapter_clear) enum ClearRewardOutcome {
    Clear,
    ApRecovery,
}

const AP_RECOVERY_PAUSE_REASON: &str = "出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石";

const BOND_PAGE_PAUSE_REASON: &str =
    "画面停在牵绊结算页，为免漏记升级，没有代点。请在游戏里点到关卡地图，再点「重新核对并继续」";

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

/// The next tap that ends the rewards, and how long its page may take to leave.
///
/// A new essence opens its page between two result pages. The battle runner may
/// have ended on the card before it, which leaves the page and the rest here.
/// Results that this run did not fight for get no tap of their own.
fn reward_tap(
    cv: &mut crate::screen::SidecarClient,
    frame: &std::path::Path,
    after_battle: bool,
) -> Result<Option<(Point, u64)>, String> {
    let screen = cv.detect(Some(frame)).map_err(|e| e.to_string())?;
    // The prompt under a bond level up looks like the one under a reward. Only
    // the battle runner records the level, so the popup must not be tapped here.
    if screen == Screen::BattleResultBond {
        return Err(BOND_PAGE_PAUSE_REASON.into());
    }
    if let Some(point) = story_frame::detect_servant_detail_close_button(cv, frame)? {
        return Ok(Some((point, 600)));
    }
    if after_battle {
        // Another result page may follow, so its fade is waited out.
        if let Some(point) = story_frame::detect_new_essence_close_button(cv, frame)? {
            return Ok(Some((point, 1500)));
        }
        if let Some(point) = story_frame::remaining_result_tap(screen) {
            return Ok(Some((point, 1500)));
        }
    }
    let next = cv.find_element_by_name(Some(frame), "InterludeCompletion", "reward_continue")?;
    let point = if next.found {
        Some(Point::new(next.x, next.y))
    } else {
        let bottom = cv
            .ocr_region(Some(frame), crate::runner::CN_REWARD_CONTINUE_OCR_AREA)
            .map(|r| r.fragments)
            .unwrap_or_default();
        crate::runner::cn_reward_continue_ocr_point(&bottom)
    };
    Ok(point.map(|point| (point, 600)))
}

pub(super) async fn close_clear_reward(
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    after_battle: bool,
) -> Result<(), String> {
    close_clear_reward_in_session(&mut None, app, cancel, false, after_battle).await
}

pub(super) async fn close_clear_reward_checked(
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    after_battle: bool,
) -> Result<ClearRewardOutcome, String> {
    close_clear_reward_in_session_checked(&mut None, app, cancel, false, after_battle).await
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
    after_battle: bool,
) -> Result<(), String> {
    match close_clear_reward_in_session_checked(session, app, cancel, map_confirmed, after_battle).await? {
        ClearRewardOutcome::Clear => Ok(()),
        ClearRewardOutcome::ApRecovery => Err(AP_RECOVERY_PAUSE_REASON.into()),
    }
}

pub(super) async fn close_clear_reward_in_session_checked(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    map_confirmed: bool,
    after_battle: bool,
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
            // Up to 8 reward pages, plus the result pages that may be left behind them.
            for _ in 0..16 {
                cancel.check()?;
                enum RewardStep {
                    Tap((u32, u32), Point, u64),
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
                        if let Some((point, settle)) = reward_tap(cv, frame, after_battle)? {
                            return Ok(RewardStep::Tap(size, point, settle));
                        }
                        Ok(RewardStep::Done)
                    },
                )?;
                let (size, pt, settle) = match step {
                    RewardStep::Tap(size, pt, settle) => (size, pt, settle),
                    RewardStep::ApRecovery => return Ok(ClearRewardOutcome::ApRecovery),
                    RewardStep::Done => return Ok(ClearRewardOutcome::Clear),
                };
                cancel.check()?;
                crate::touch::tap_humanized_with_cv(device, cv, size, pt)?;
                need_fresh = true;
                cancel.wait(Duration::from_millis(settle));
            }
            Err("首通奖励页未退出，请核对后重试".into())
        },
    )
    .await
}

#[cfg(test)]
mod leftover_tests {
    use super::*;
    use crate::screen::SidecarClient;
    use serde_json::json;

    /// `prompt` puts the usual continue prompt on the page as well.
    fn step(
        after_battle: bool,
        screen: &'static str,
        rows: serde_json::Value,
        prompt: bool,
    ) -> Result<Option<Point>, String> {
        let mut cv = SidecarClient::scripted(move |req| {
            Ok(match req["cmd"].as_str().unwrap() {
                "detect" => json!({"screen": screen}),
                "ocr_region" => json!({ "fragments": rows }),
                "find_element_by_name" if req["element"] == "reward_continue" => {
                    json!({"found": prompt, "x": 0.5, "y": 0.93})
                }
                "find_element_by_name" => json!({"found": false}),
                cmd => panic!("unexpected {cmd}"),
            })
        });
        reward_tap(&mut cv, std::path::Path::new("frame.png"), after_battle)
            .map(|tap| tap.map(|(point, _)| point))
    }

    fn row(text: &str, x: f64, y: f64, w: f64) -> serde_json::Value {
        json!({"text": text, "ocrConfidence": 0.99, "region": {"x": x, "y": y, "w": w, "h": 0.035}})
    }

    #[test]
    fn a_first_clear_closes_a_new_essence_and_the_results_behind_it() {
        let close = row("关闭", 0.018, 0.040, 0.034);
        let page = json!([close.clone(), row("概念礼装", 0.909, 0.088, 0.066)]);
        let tap = |own, screen, rows| step(own, screen, rows, false).unwrap();
        assert!(tap(true, "Unknown", page.clone()).is_some_and(|p| p.x < 0.07));
        assert!(tap(true, "BattleResultExp", json!([])).is_some());
        assert!(tap(true, "BattleResultLoot", json!([])).is_some());
        // Pages of a battle fought before this run started are left alone.
        assert!(tap(false, "Unknown", page).is_none());
        assert!(tap(false, "BattleResultLoot", json!([])).is_none());
        // The map and a page that only has a close button end the reward step.
        assert!(tap(true, "Unknown", json!([])).is_none());
        assert!(tap(true, "Unknown", json!([close])).is_none());
        assert!(tap(true, "BattleResultContinue", json!([])).is_none());
    }

    #[test]
    fn a_bond_level_up_is_never_tapped_away_before_it_is_recorded() {
        for screen in ["BattleResultBond", "BattleResultBondLevelUp"] {
            for own in [true, false] {
                let paused = step(own, screen, json!([]), true);
                assert_eq!(paused.err().as_deref(), Some(BOND_PAGE_PAUSE_REASON), "{screen}");
            }
        }
        // An ordinary reward page still goes on by its prompt.
        let reward = step(false, "Unknown", json!([]), true).unwrap();
        assert!(reward.is_some_and(|p| p.y > 0.9));
    }
}
