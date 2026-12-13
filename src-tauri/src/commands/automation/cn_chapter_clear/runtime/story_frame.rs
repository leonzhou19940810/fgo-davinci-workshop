use super::*;

fn detect_card_reveal_tap(cv: &mut SidecarClient, frame: &Path) -> Result<Option<Point>, String> {
    let bottom = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.30,
                y: 0.82,
                w: 0.40,
                h: 0.18,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    if contains_ap_recovery_prompt(&bottom) || contains_defeat_revive_prompt(&bottom) {
        return Ok(None);
    }
    let prompt_visible = bottom.iter().any(|f| {
        if f.ocr_confidence < 0.88 {
            return false;
        }
        let t = f.text.replace(' ', "");
        t.contains("请点击游戏界面") || t.contains("请点击画面") || t.contains("点击游戏界面")
    });
    Ok(prompt_visible.then_some(Point::new(0.50, 0.50)))
}

fn detect_summon_dialogue_tap(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<Point>, String> {
    let terminal_menu_visible = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
    if terminal_menu_visible {
        return Ok(None);
    }
    let lower = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.05,
                y: 0.72,
                w: 0.90,
                h: 0.25,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    Ok(
        crate::runner::is_cn_summon_dialogue_overlay(&lower, terminal_menu_visible)
            .then_some(Point::new(0.50, 0.50)),
    )
}

fn detect_no_skip_dialogue_tap(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<Point>, String> {
    let terminal_menu_visible = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
    let controls = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.91,
                y: 0.74,
                w: 0.08,
                h: 0.19,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    if !crate::runner::is_cn_no_skip_dialogue_overlay(&controls, &[], terminal_menu_visible) {
        return Ok(None);
    }
    let center = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.18,
                y: 0.16,
                w: 0.64,
                h: 0.68,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    Ok(
        crate::runner::is_cn_no_skip_dialogue_overlay(&controls, &center, terminal_menu_visible)
            .then_some(Point::new(0.50, 0.50)),
    )
}

pub(super) fn detect_servant_detail_close_button(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<Point>, String> {
    if find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some() {
        return Ok(None);
    }
    let top_left = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.00,
                y: 0.00,
                w: 0.08,
                h: 0.12,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    let Some(close_frag) = top_left
        .iter()
        .find(|f| f.ocr_confidence >= 0.85 && f.text.replace(' ', "").contains("关闭"))
    else {
        return Ok(None);
    };
    let tabs = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.36,
                y: 0.12,
                w: 0.64,
                h: 0.13,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    let joined: String = tabs
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    let tab_hits = ["能力", "资料", "战斗形象", "语音"]
        .iter()
        .filter(|marker| joined.contains(**marker))
        .count();
    if tab_hits >= 2 {
        Ok(Some(Point::new(
            close_frag.region.x + close_frag.region.w * 0.5,
            close_frag.region.y + close_frag.region.h * 0.5,
        )))
    } else {
        Ok(None)
    }
}

fn has_quest_list_chrome(cv: &mut SidecarClient, frame: &Path) -> Result<bool, String> {
    if find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some() {
        return Ok(true);
    }
    let buttons = cv
        .ocr_region(
            Some(frame),
            NormRect {
                x: 0.01,
                y: 0.006,
                w: 0.126,
                h: 0.106,
            },
        )
        .map_err(|e| e.to_string())?
        .fragments;
    Ok(buttons.iter().any(|f| {
        f.ocr_confidence >= 0.90 && matches!(f.text.replace(' ', "").as_str(), "关闭" | "返回")
    }))
}

pub(super) fn observe_story_frame(
    cv: &mut SidecarClient,
    frame: &Path,
    activity_seen: bool,
) -> Result<StoryPhaseObservation, String> {
    let mut screen = cv.detect(Some(frame)).map_err(|e| e.to_string())?;
    let modal = crate::commands::automation::cn_nav::probe_cn_modal(cv, frame, Some(screen))?;
    let defeat_prompt = match modal {
        crate::commands::automation::cn_nav::CnModalDecision::PauseDanger {
            kind: crate::commands::automation::cn_nav::CnDangerKind::ApRecovery,
            ..
        } => {
            screen = Screen::APRecovery;
            false
        }
        crate::commands::automation::cn_nav::CnModalDecision::PauseDanger {
            kind: crate::commands::automation::cn_nav::CnDangerKind::DefeatOrRevive,
            ..
        } => true,
        crate::commands::automation::cn_nav::CnModalDecision::DismissStrategyTip(_) => {
            screen = Screen::TeamConfirm;
            false
        }
        _ => false,
    };

    if defeat_prompt || screen == Screen::APRecovery {
        return Ok(StoryPhaseObservation {
            screen,
            defeat_prompt,
            start_confirm: None,
            story_skip: None,
            story_skip_yes: None,
            completion_tap: None,
            reward_continue_only: None,
            list_visible: false,
        });
    }

    let start_confirm = if let Some(btn) = find_point(cv, frame, "InterludeList", "start_button")? {
        if find_point(cv, frame, "InterludeList", "start_confirm")?.is_some() {
            Some(btn)
        } else {
            let body = cv
                .ocr_region(
                    Some(frame),
                    NormRect {
                        x: 0.20,
                        y: 0.24,
                        w: 0.60,
                        h: 0.48,
                    },
                )
                .map_err(|e| e.to_string())?
                .fragments;
            (crate::runner::is_cn_story_start_confirm_body(&body)
                || crate::runner::is_cn_story_reward_replacement_body(&body))
            .then_some(btn)
        }
    } else {
        let start_btns = cv
            .ocr_region(
                Some(frame),
                NormRect {
                    x: 0.52,
                    y: 0.70,
                    w: 0.28,
                    h: 0.16,
                },
            )
            .map_err(|e| e.to_string())?
            .fragments;
        if start_btns
            .iter()
            .any(|f| f.ocr_confidence >= 0.90 && f.text.replace(' ', "").contains("开始"))
        {
            let body = cv
                .ocr_region(
                    Some(frame),
                    NormRect {
                        x: 0.20,
                        y: 0.24,
                        w: 0.60,
                        h: 0.40,
                    },
                )
                .map_err(|e| e.to_string())?
                .fragments;
            crate::runner::story_reward_replacement_start_button(&body, &start_btns)
        } else {
            None
        }
    };

    let (story_skip, story_skip_yes) = if screen == Screen::InterludeStory {
        if find_point(cv, frame, "InterludeStory", "skip_confirm")?.is_some() {
            (None, find_point(cv, frame, "InterludeStory", "skip_yes")?)
        } else {
            (find_point(cv, frame, "InterludeStory", "skip")?, None)
        }
    } else {
        (None, None)
    };

    let mut completion_tap: Option<(Point, &'static str)> = None;
    if screen == Screen::BattleResultFriendRequest {
        completion_tap = Some((crate::runner::BATTLE_RESULT_FRIEND_SKIP, "跳过好友申请"));
    }
    if completion_tap.is_none() && matches!(screen, Screen::InterludeCompletion | Screen::Unknown) {
        if find_point(cv, frame, "InterludeCompletion", "rank_up_unlock_title")?.is_some()
            && find_point(cv, frame, "InterludeCompletion", "rank_up_unlock_open")?.is_some()
        {
            if let Some(pt) = find_point(cv, frame, "InterludeCompletion", "rank_up_unlock_close")?
            {
                completion_tap = Some((pt, "关闭强化关卡开放通知"));
            }
        }
        if completion_tap.is_none() {
            for (title, button, message) in [
                ("profile_update", "profile_close", "关闭从者资料更新通知"),
                ("reward_title", "reward_continue", "关闭通关报酬页"),
                ("power_up_title", "reward_continue", "关闭强化展示"),
            ] {
                if find_point(cv, frame, "InterludeCompletion", title)?.is_some() {
                    if let Some(pt) = find_point(cv, frame, "InterludeCompletion", button)? {
                        completion_tap = Some((pt, message));
                        break;
                    }
                }
            }
        }
        if completion_tap.is_none() {
            if let Some(pt) = find_point(cv, frame, "InterludeCompletion", "tutorial_close")? {
                completion_tap = Some((pt, "关闭教学/机制说明弹窗"));
            }
        }
        if completion_tap.is_none() {
            let forward = cv
                .ocr_region(
                    Some(frame),
                    NormRect {
                        x: 0.78,
                        y: 0.88,
                        w: 0.21,
                        h: 0.11,
                    },
                )
                .map_err(|e| e.to_string())?
                .fragments;
            let terminal_menu_visible =
                find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
            if let Some(pt) =
                crate::runner::detect_cn_tutorial_forward_button(&forward, terminal_menu_visible)
            {
                completion_tap = Some((pt, "翻页关闭多页教学说明"));
            }
        }
        if completion_tap.is_none() {
            if let Some(pt) = detect_card_reveal_tap(cv, frame)? {
                completion_tap = Some((pt, "点击推进从者/奖励展示画面"));
            }
        }
        if completion_tap.is_none() {
            if let Some(pt) = detect_no_skip_dialogue_tap(cv, frame)? {
                completion_tap = Some((pt, "点击推进无跳过剧情对话"));
            }
        }
        if completion_tap.is_none() {
            if let Some(pt) = detect_servant_detail_close_button(cv, frame)? {
                completion_tap = Some((pt, "关闭新加入从者详情页"));
            }
        }
        if completion_tap.is_none() && activity_seen && screen == Screen::Unknown {
            if let Some(pt) = detect_summon_dialogue_tap(cv, frame)? {
                completion_tap = Some((pt, "点击推进从者召唤语音"));
            }
        }
    }

    let reward_continue_only =
        if screen == Screen::Unknown && start_confirm.is_none() && completion_tap.is_none() {
            let continue_btn = find_point(cv, frame, "InterludeCompletion", "reward_continue")?;
            if let Some(pt) = continue_btn {
                Some(pt)
            } else {
                let bot_ocr = cv
                    .ocr_region(Some(frame), crate::runner::CN_REWARD_CONTINUE_OCR_AREA)
                    .map(|r| r.fragments)
                    .unwrap_or_default();
                if let Some(pt) = crate::runner::cn_reward_continue_ocr_point(&bot_ocr) {
                    Some(pt)
                } else {
                    match modal {
                    crate::commands::automation::cn_nav::CnModalDecision::DismissInfo {
                        formation_constraint: true,
                        ..
                    } => {
                        screen = Screen::TeamConfirm;
                        None
                    }
                    crate::commands::automation::cn_nav::CnModalDecision::DismissInfo {
                        point,
                        ..
                    }
                    | crate::commands::automation::cn_nav::CnModalDecision::DismissOptionalCancel(
                        point,
                    ) => Some(point),
                    _ => {
                        let auto_btn = cv
                            .ocr_region(
                                Some(frame),
                                crate::runner::STORY_AUTO_FORMATION_BUTTON_AREA,
                            )
                            .map_err(|e| e.to_string())?
                            .fragments;
                        if auto_btn
                            .iter()
                            .any(|f| f.ocr_confidence >= 0.90 && f.text.contains("自动编"))
                        {
                            let title = cv
                                .ocr_region(Some(frame), crate::runner::STORY_INFO_MODAL_TITLE_AREA)
                                .map_err(|e| e.to_string())?
                                .fragments;
                            if crate::runner::story_auto_formation_confirm_button(&title, &auto_btn)
                                .is_some()
                            {
                                screen = Screen::TeamConfirm;
                            }
                        }
                        None
                    }
                }
                }
            }
        } else {
            None
        };

    let list_visible = start_confirm.is_none()
        && completion_tap.is_none()
        && reward_continue_only.is_none()
        && matches!(
            screen,
            Screen::Unknown | Screen::InterludeList | Screen::InterludeMap
        )
        && has_quest_list_chrome(cv, frame)?;

    Ok(StoryPhaseObservation {
        screen,
        defeat_prompt: false,
        start_confirm,
        story_skip,
        story_skip_yes,
        completion_tap,
        reward_continue_only,
        list_visible,
    })
}

/// Unified startup/resume modal & battle classifier used by `inspect_startup_screen`.
/// Delegates to the shared total-order `cn_nav::arbitrate_cn_modal` decision tree
/// so chapter navigation, startup recovery, and story phase loops share the exact
/// same safety rules and never misclassify safe pre-battle `攻略提示` modals as defeat.
pub(super) fn evaluate_story_startup_decision(
    screen: Screen,
    modal: crate::commands::automation::cn_nav::CnModalDecision,
    attack_button_visible: bool,
) -> Result<StoryStartupCheck, String> {
    match modal {
        crate::commands::automation::cn_nav::CnModalDecision::PauseDanger { reason, .. } => {
            Err(reason)
        }
        crate::commands::automation::cn_nav::CnModalDecision::DismissStrategyTip(_) => {
            Ok(StoryStartupCheck::SafeStrategyTip)
        }
        _ => match screen {
            Screen::Attack => Ok(StoryStartupCheck::InProgressBattle),
            Screen::Battle if attack_button_visible => Ok(StoryStartupCheck::InProgressBattle),
            _ => Ok(StoryStartupCheck::Clear),
        },
    }
}

#[cfg(test)]
pub(in crate::commands::automation::cn_chapter_clear) fn evaluate_story_startup_screen(
    screen: Screen,
    body_fragments: &[crate::screen::OcrFragment],
    button_fragments: &[crate::screen::OcrFragment],
    attack_button_visible: bool,
) -> Result<StoryStartupCheck, String> {
    let modal = crate::commands::automation::cn_nav::arbitrate_cn_modal(
        Some(screen),
        body_fragments,
        body_fragments,
        button_fragments,
        &[],
    );
    evaluate_story_startup_decision(screen, modal, attack_button_visible)
}
