use super::*;
use crate::commands::automation::cn_nav::{
    fragments_in_rect, probe_cn_modal_with_fragments,
};
use crate::screen::OcrFragment;

const SHARED_BOTTOM_PROMPT_AREA: NormRect = NormRect {
    x: 0.28,
    y: 0.82,
    w: 0.44,
    h: 0.18,
};

const SHARED_TOP_LEFT_CHROME_AREA: NormRect = NormRect {
    x: 0.00,
    y: 0.00,
    w: 0.136,
    h: 0.12,
};

fn detect_card_reveal_tap_from_bottom(bottom: &[OcrFragment]) -> Option<Point> {
    if contains_ap_recovery_prompt(bottom) || contains_defeat_revive_prompt(bottom) {
        return None;
    }
    let prompt_visible = bottom.iter().any(|f| {
        if f.ocr_confidence < 0.88 {
            return false;
        }
        let t = f.text.replace(' ', "");
        t.contains("请点击游戏界面") || t.contains("请点击画面") || t.contains("点击游戏界面")
    });
    prompt_visible.then_some(Point::new(0.50, 0.50))
}

fn detect_summon_dialogue_tap(
    cv: &mut SidecarClient,
    frame: &Path,
    terminal_menu_visible: bool,
) -> Result<Option<Point>, String> {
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
    unified_frags: &[OcrFragment],
    terminal_menu_visible: bool,
) -> Result<Option<Point>, String> {
    let center = fragments_in_rect(unified_frags, crate::runner::STORY_DIALOGUE_BODY_AREA);
    if !crate::runner::is_cn_dialogue_body_clear_to_advance(&center, terminal_menu_visible) {
        return Ok(None);
    }
    // Prefer the fast 2ms CN control-column template (`InterludeStory/dialogue`),
    // which stays reliable even when PP-OCRv6 misses small `记录`/`自动` glyphs
    // on compressed or low-res frames (e.g. 大奥 corridor monologues).
    if find_point(cv, frame, "InterludeStory", "dialogue")?.is_some() {
        return Ok(Some(crate::runner::STORY_DIALOGUE_ADVANCE));
    }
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
    Ok(
        crate::runner::is_cn_no_skip_dialogue_overlay(&controls, &center, terminal_menu_visible)
            .then_some(crate::runner::STORY_DIALOGUE_ADVANCE),
    )
}

fn detect_servant_detail_close_button_with_top_left(
    cv: &mut SidecarClient,
    frame: &Path,
    top_left: &[OcrFragment],
    terminal_menu_visible: bool,
) -> Result<Option<Point>, String> {
    if terminal_menu_visible {
        return Ok(None);
    }
    let Some(close_frag) = top_left.iter().find(|f| {
        f.ocr_confidence >= 0.85
            && f.region.x < 0.08
            && f.text.replace(' ', "").contains("关闭")
    }) else {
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

pub(super) fn detect_servant_detail_close_button(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<Point>, String> {
    let terminal_menu_visible = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
    if terminal_menu_visible {
        return Ok(None);
    }
    let top_left = cv
        .ocr_region(Some(frame), SHARED_TOP_LEFT_CHROME_AREA)
        .map_err(|e| e.to_string())?
        .fragments;
    detect_servant_detail_close_button_with_top_left(cv, frame, &top_left, terminal_menu_visible)
}

/// The page of a new Craft Essence. Its `关闭` sits where a quest list has one,
/// so without this the page would be taken for the list.
fn detect_new_essence_close_button_with_top_left(
    cv: &mut SidecarClient,
    frame: &Path,
    top_left: &[OcrFragment],
) -> Result<Option<Point>, String> {
    if !top_left.iter().any(|f| f.text.trim() == "关闭") {
        return Ok(None);
    }
    let kind = cv
        .ocr_region(Some(frame), crate::runner::ESSENCE_PAGE_KIND_AREA)
        .map_err(|e| e.to_string())?
        .fragments;
    Ok(crate::runner::new_essence_close_button(&kind, top_left))
}

pub(super) fn detect_new_essence_close_button(
    cv: &mut SidecarClient,
    frame: &Path,
) -> Result<Option<Point>, String> {
    let top_left = cv
        .ocr_region(Some(frame), crate::runner::ESSENCE_PAGE_CLOSE_AREA)
        .map_err(|e| e.to_string())?
        .fragments;
    detect_new_essence_close_button_with_top_left(cv, frame, &top_left)
}

/// Result pages left over when a reward card in between already ended the
/// battle runner's part. Only their own `下一步` is tapped. The bond page is not
/// one of them: it comes first, and a level up on it has to be recorded.
pub(super) fn remaining_result_tap(screen: Screen) -> Option<Point> {
    match screen {
        Screen::BattleResultExp => Some(crate::runner::BATTLE_RESULT_EXP_NEXT),
        Screen::BattleResultLoot => Some(crate::runner::BATTLE_RESULT_LOOT_NEXT),
        _ => None,
    }
}

fn has_quest_list_chrome_with_top_left(
    top_left: &[OcrFragment],
    terminal_menu_visible: bool,
) -> bool {
    if terminal_menu_visible {
        return true;
    }
    top_left.iter().any(|f| {
        f.ocr_confidence >= 0.90 && matches!(f.text.replace(' ', "").as_str(), "关闭" | "返回")
    })
}

fn support_only_button(fragments: &[OcrFragment]) -> Option<Point> {
    let candidates = fragments.iter().filter_map(|f| {
        let center = Point::new(f.region.x + f.region.w / 2., f.region.y + f.region.h / 2.);
        if !(f.ocr_confidence >= 0.85
            && (0.35..=0.85).contains(&center.x)
            && (0.68..=0.88).contains(&center.y))
        {
            return None;
        }
        let label: String = f.text.split_whitespace().collect();
        let priority = match label.as_str() {
            "任务开始" | "确认" | "确定" | "决定" => 0,
            "开始" => 1,
            "关闭" => 2,
            _ => return None,
        };
        Some((priority, center))
    });
    let (best, point) = candidates.clone().min_by_key(|(priority, _)| *priority)?;
    (candidates.filter(|(priority, _)| *priority == best).count() == 1).then_some(point)
}

/// The quest list itself can show a 仅限助战可出击 badge. Only take over
/// the frame when the prompt also has a bottom action, even a weak one.
fn support_only_observation(screen: Screen, fragments: &[OcrFragment]) -> Option<StoryPhaseObservation> {
    if !matches!(screen, Screen::Unknown | Screen::InterludeList | Screen::InterludeMap) {
        return None;
    }
    let body = fragments_in_rect(fragments, NormRect { x: 0.16, y: 0.12, w: 0.68, h: 0.56 });
    if !crate::runner::has_cn_story_support_only_text(&body) {
        return None;
    }
    let actions = fragments_in_rect(fragments, NormRect { x: 0.16, y: 0.68, w: 0.70, h: 0.20 });
    if !actions.iter().any(|f| matches!(
        f.text.split_whitespace().collect::<String>().as_str(),
        "任务开始" | "开始" | "确认" | "确定" | "决定" | "关闭" | "取消"
    )) {
        return None;
    }
    let start_confirm = crate::runner::is_cn_story_support_only_confirm_body(fragments)
        .then(|| support_only_button(fragments))
        .flatten();
    Some(StoryPhaseObservation {
        screen,
        defeat_prompt: false,
        start_confirm,
        story_skip: None,
        story_skip_yes: None,
        completion_tap: None,
        safe_modal_dismiss: None,
        reward_continue_only: None,
        list_visible: false,
    })
}

pub(super) fn observe_story_frame(
    cv: &mut SidecarClient,
    frame: &Path,
    activity_seen: bool,
    battle_completed: bool,
    allow_prebattle_support_modal: bool,
    support_modal_ctx: crate::runner::PrebattleSupportModalContext,
) -> Result<(StoryPhaseObservation, Option<crate::runner::PrebattleSupportModalDecision>), String> {
    let mut screen = cv.detect(Some(frame)).map_err(|e| e.to_string())?;
    let (modal, unified_frags) = probe_cn_modal_with_fragments(cv, frame, Some(screen))?;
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
        return Ok((
            StoryPhaseObservation {
                screen,
                defeat_prompt,
                start_confirm: None,
                story_skip: None,
                story_skip_yes: None,
                completion_tap: None,
                safe_modal_dismiss: None,
                reward_continue_only: None,
                list_visible: false,
            },
            None,
        ));
    }

    // Inro and support overlays can leave the underlying list or team screen detectable.
    let request = crate::runner::is_support_request_header(&unified_frags);
    // Resolve it before generic start, dialogue and reward controls.
    if allow_prebattle_support_modal
        && matches!(
            screen,
            Screen::Unknown | Screen::InterludeList | Screen::TeamConfirm
        )
        && (request
            || unified_frags
                .iter()
                .any(|f| f.text.replace(' ', "").replace('籠', "笼").contains("印笼")))
        && crate::runner::has_prebattle_support_modal_candidate(&unified_frags)
    {
        let safety = cv.ocr_region_with_min_score(
            Some(frame),
            crate::commands::automation::cn_nav::STORY_MODAL_UNIFIED_AREA,
            crate::runner::SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE,
        )?;
        let decision = crate::runner::story_prebattle_support_modal_decision(
            &safety.fragments,
            support_modal_ctx,
        )
        .unwrap_or(if request {
            crate::runner::PrebattleSupportModalDecision::WaitForOptions
        } else {
            crate::runner::PrebattleSupportModalDecision::Pause("印笼消耗或选项不明确，请手动核对")
        });
        return Ok((
            StoryPhaseObservation {
                screen,
                defeat_prompt: false,
                start_confirm: None,
                story_skip: None,
                story_skip_yes: None,
                completion_tap: None,
                safe_modal_dismiss: None,
                reward_continue_only: None,
                list_visible: false,
            },
            Some(decision),
        ));
    }

    if let Some(mut observation) = support_only_observation(screen, &unified_frags) {
        if observation.start_confirm.is_some() {
            // The normal OCR pass discards fragments below 0.50. Apply the
            // same low-score spend guard as the support-request modal.
            let safety = cv.ocr_region_with_min_score(
                Some(frame),
                crate::commands::automation::cn_nav::STORY_MODAL_UNIFIED_AREA,
                crate::runner::SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE,
            )?;
            if !crate::runner::is_cn_story_support_only_confirm_body(&safety.fragments) {
                observation.start_confirm = None;
            }
        }
        return Ok((observation, None));
    }

    let start_confirm = if crate::runner::has_cn_story_start_blocker(&unified_frags) {
        None
    } else if let Some(btn) = find_point(cv, frame, "InterludeList", "start_button")? {
        if find_point(cv, frame, "InterludeList", "start_confirm")?.is_some() {
            Some(btn)
        } else {
            let body = fragments_in_rect(
                &unified_frags,
                NormRect {
                    x: 0.20,
                    y: 0.24,
                    w: 0.60,
                    h: 0.48,
                },
            );
            (crate::runner::is_cn_story_start_confirm_body(&body)
                || crate::runner::is_cn_story_reward_replacement_body(&body))
            .then_some(btn)
        }
    } else if matches!(
        screen,
        Screen::InterludeStory
            | Screen::SupportSelect
            | Screen::TeamConfirm
            | Screen::Battle
            | Screen::Attack
            | Screen::BattleResultFriendRequest
    ) {
        None
    } else {
        let start_btns = fragments_in_rect(
            &unified_frags,
            NormRect {
                x: 0.52,
                y: 0.70,
                w: 0.28,
                h: 0.16,
            },
        );
        if start_btns
            .iter()
            .any(|f| f.ocr_confidence >= 0.90 && f.text.replace(' ', "").contains("开始"))
        {
            let body = fragments_in_rect(
                &unified_frags,
                NormRect {
                    x: 0.20,
                    y: 0.24,
                    w: 0.60,
                    h: 0.40,
                },
            );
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

    let mut cached_terminal_menu: Option<bool> = None;
    let mut cached_bottom: Option<Vec<OcrFragment>> = None;
    let mut cached_top_left: Option<Vec<OcrFragment>> = None;

    let mut completion_tap: Option<(Point, &'static str)> = None;
    if screen == Screen::BattleResultFriendRequest {
        completion_tap = Some((crate::runner::BATTLE_RESULT_FRIEND_SKIP, "跳过好友申请"));
    }
    if let Some(point) = remaining_result_tap(screen).filter(|_| battle_completed) {
        completion_tap = Some((point, "继续剩下的战斗结算"));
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
            let terminal_menu_visible = match cached_terminal_menu {
                Some(v) => v,
                None => {
                    let v = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
                    cached_terminal_menu = Some(v);
                    v
                }
            };
            if !terminal_menu_visible {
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
                if let Some(pt) = crate::runner::detect_cn_tutorial_forward_button(
                    &forward,
                    terminal_menu_visible,
                ) {
                    completion_tap = Some((pt, "翻页关闭多页教学说明"));
                }
            }
        }
        if completion_tap.is_none() {
            let bottom = match cached_bottom.as_ref() {
                Some(rows) => rows.as_slice(),
                None => {
                    let rows = cv
                        .ocr_region(Some(frame), SHARED_BOTTOM_PROMPT_AREA)
                        .map_err(|e| e.to_string())?
                        .fragments;
                    cached_bottom = Some(rows);
                    cached_bottom.as_deref().unwrap_or(&[])
                }
            };
            if let Some(pt) = detect_card_reveal_tap_from_bottom(bottom) {
                completion_tap = Some((pt, "点击推进从者/奖励展示画面"));
            }
        }
        if completion_tap.is_none() {
            let terminal_menu_visible = match cached_terminal_menu {
                Some(v) => v,
                None => {
                    let v = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
                    cached_terminal_menu = Some(v);
                    v
                }
            };
            if let Some(pt) =
                detect_no_skip_dialogue_tap(cv, frame, &unified_frags, terminal_menu_visible)?
            {
                completion_tap = Some((pt, "点击推进无跳过剧情对话"));
            }
        }
        if completion_tap.is_none() {
            let terminal_menu_visible = match cached_terminal_menu {
                Some(v) => v,
                None => {
                    let v = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
                    cached_terminal_menu = Some(v);
                    v
                }
            };
            if !terminal_menu_visible {
                let top_left = match cached_top_left.as_ref() {
                    Some(rows) => rows.as_slice(),
                    None => {
                        let rows = cv
                            .ocr_region(Some(frame), SHARED_TOP_LEFT_CHROME_AREA)
                            .map_err(|e| e.to_string())?
                            .fragments;
                        cached_top_left = Some(rows);
                        cached_top_left.as_deref().unwrap_or(&[])
                    }
                };
                if let Some(pt) = detect_servant_detail_close_button_with_top_left(
                    cv,
                    frame,
                    top_left,
                    terminal_menu_visible,
                )? {
                    completion_tap = Some((pt, "关闭新加入从者详情页"));
                } else if activity_seen {
                    if let Some(pt) =
                        detect_new_essence_close_button_with_top_left(cv, frame, top_left)?
                    {
                        completion_tap = Some((pt, "关闭新获得的礼装详情页"));
                    }
                }
            }
        }
        if completion_tap.is_none() && activity_seen && screen == Screen::Unknown {
            let terminal_menu_visible = match cached_terminal_menu {
                Some(v) => v,
                None => {
                    let v = find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some();
                    cached_terminal_menu = Some(v);
                    v
                }
            };
            if let Some(pt) = detect_summon_dialogue_tap(cv, frame, terminal_menu_visible)? {
                completion_tap = Some((pt, "点击推进从者召唤语音"));
            }
        }
    }

    let mut safe_modal_dismiss = None;
    let reward_continue_only =
        if screen == Screen::Unknown && start_confirm.is_none() && completion_tap.is_none() {
            let continue_btn = find_point(cv, frame, "InterludeCompletion", "reward_continue")?;
            if let Some(pt) = continue_btn {
                Some(pt)
            } else {
                let bot_ocr = match cached_bottom.as_ref() {
                    Some(rows) => fragments_in_rect(rows, crate::runner::CN_REWARD_CONTINUE_OCR_AREA),
                    None => cv
                        .ocr_region(Some(frame), crate::runner::CN_REWARD_CONTINUE_OCR_AREA)
                        .map(|r| r.fragments)
                        .unwrap_or_default(),
                };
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
                    } => Some(point),
                    crate::commands::automation::cn_nav::CnModalDecision::DismissSafeNotice(
                        point,
                    )
                    | crate::commands::automation::cn_nav::CnModalDecision::DismissOptionalCancel(
                        point,
                    ) => {
                        safe_modal_dismiss = Some(point);
                        None
                    }
                    _ => {
                        let auto_btn = fragments_in_rect(
                            &unified_frags,
                            crate::runner::STORY_AUTO_FORMATION_BUTTON_AREA,
                        );
                        if auto_btn
                            .iter()
                            .any(|f| f.ocr_confidence >= 0.90 && f.text.contains("自动编"))
                        {
                            let title = fragments_in_rect(
                                &unified_frags,
                                crate::runner::STORY_INFO_MODAL_TITLE_AREA,
                            );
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

    let support_modal = if screen == Screen::Unknown
        && matches!(
            modal,
            crate::commands::automation::cn_nav::CnModalDecision::None
        )
        && start_confirm.is_none()
        && completion_tap.is_none()
        && safe_modal_dismiss.is_none()
        && reward_continue_only.is_none()
        && allow_prebattle_support_modal
        && crate::runner::has_prebattle_support_modal_candidate(&unified_frags)
    {
        // Re-scan the modal region at min_score = 0.30 so RapidOCR's default 0.50
        // filter can never silently drop 0.30..0.49 cost/danger fragments or low-conf
        // confirm button candidates before Rust safety guards evaluate them.
        let safety_frags = cv
            .ocr_region_with_min_score(
                Some(frame),
                crate::commands::automation::cn_nav::STORY_MODAL_UNIFIED_AREA,
                crate::runner::SUPPORT_MODAL_SAFETY_OCR_MIN_SCORE,
            )
            .map_err(|e| e.to_string())?
            .fragments;
        crate::runner::story_prebattle_support_modal_decision(&safety_frags, support_modal_ctx)
    } else {
        None
    };

    let list_visible = if start_confirm.is_none()
        && support_modal.is_none()
        && completion_tap.is_none()
        && safe_modal_dismiss.is_none()
        && reward_continue_only.is_none()
        && matches!(
            screen,
            Screen::Unknown | Screen::InterludeList | Screen::InterludeMap
        ) {
        let terminal_menu_visible = match cached_terminal_menu {
            Some(v) => v,
            None => find_point(cv, frame, "Enhancement", "terminalMenu")?.is_some(),
        };
        if terminal_menu_visible {
            true
        } else {
            let top_left = match cached_top_left.as_ref() {
                Some(rows) => rows.as_slice(),
                None => {
                    let rows = cv
                        .ocr_region(Some(frame), SHARED_TOP_LEFT_CHROME_AREA)
                        .map_err(|e| e.to_string())?
                        .fragments;
                    cached_top_left = Some(rows);
                    cached_top_left.as_deref().unwrap_or(&[])
                }
            };
            has_quest_list_chrome_with_top_left(top_left, terminal_menu_visible)
        }
    } else {
        false
    };

    Ok((
        StoryPhaseObservation {
            screen,
            defeat_prompt: false,
            start_confirm,
            story_skip,
            story_skip_yes,
            completion_tap,
            safe_modal_dismiss,
            reward_continue_only,
            list_visible,
        },
        support_modal,
    ))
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
        crate::commands::automation::cn_nav::CnModalDecision::PauseDanger {
            kind: crate::commands::automation::cn_nav::CnDangerKind::ApRecovery,
            ..
        } => Ok(StoryStartupCheck::ApRecovery),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fragment(text: &str, x: f64, y: f64, score: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            ocr_confidence: score,
            region: NormRect { x, y, w: 0.08, h: 0.04 },
        }
    }

    #[test]
    fn seraph_support_only_uses_the_confirm_button_and_suppresses_list_timeout() {
        for label in ["确 认", "确定", "决定", "任务开始", "开始", "关闭"] {
            let mut rows = vec![
                fragment("只有选中的", 0.30, 0.39, 0.96),
                fragment("支援角色可出击", 0.48, 0.39, 0.95),
                fragment(label, 0.58, 0.76, 0.85),
            ];
            if label != "关闭" {
                rows.push(fragment("取消", 0.32, 0.76, 0.99));
            }
            let obs = support_only_observation(Screen::InterludeList, &rows).unwrap();
            assert!(!obs.list_visible);
            let mut route = StoryPhaseRoute::default();
            let StoryPhaseAction::Tap { point, .. } = route.next(&obs) else {
                panic!("missing {label}")
            };
            assert!((point.x - 0.62).abs() < 1e-6 && (point.y - 0.78).abs() < 1e-6);
        }
    }

    /// Read by the real OCR from a player's screenshot of 29 December.
    fn loss_allowed_notice() -> Vec<OcrFragment> {
        vec![
            fragment("该关卡即便在战斗中败北，", 0.332, 0.307, 0.999),
            fragment("关卡剧情依然会推进。", 0.359, 0.358, 0.973),
            fragment("※撤退是无法推进剧情的。", 0.335, 0.452, 0.999),
            fragment("无论胜负都没有战利品。", 0.335, 0.504, 1.0),
            fragment("取消", 0.309, 0.748, 1.0),
            fragment("开始", 0.622, 0.749, 0.999),
        ]
    }

    fn observe(rows: Vec<OcrFragment>) -> StoryPhaseObservation {
        observe_on("Unknown", rows, false)
    }

    fn observe_on(
        screen: &'static str,
        rows: Vec<OcrFragment>,
        after_battle: bool,
    ) -> StoryPhaseObservation {
        use serde_json::json;
        let mut cv = SidecarClient::scripted(move |req| {
            Ok(match req["cmd"].as_str().unwrap() {
                "detect" => json!({"screen": screen}),
                "ocr_region" => json!({ "fragments": rows }),
                "find_element_by_name" if req["element"] == "start_button" => {
                    json!({"found": true, "x": 0.656, "y": 0.779})
                }
                "find_element_by_name" => json!({"found": false}),
                cmd => panic!("unexpected {cmd}"),
            })
        });
        let frame = Path::new("frame.png");
        observe_story_frame(&mut cv, frame, after_battle, after_battle, false, Default::default())
            .unwrap()
            .0
    }

    /// The frame a run stopped on at 2026-12-27 17:37.
    fn new_essence_page() -> Vec<OcrFragment> {
        let row = |text: &str, x, y, w| OcrFragment {
            text: text.into(),
            ocr_confidence: 0.99,
            region: NormRect { x, y, w, h: 0.035 },
        };
        vec![
            row("关闭", 0.018, 0.040, 0.034),
            row("概念礼装", 0.909, 0.088, 0.066),
            row("持有技能", 0.400, 0.650, 0.070),
        ]
    }

    #[test]
    fn the_page_of_a_new_essence_is_closed_not_taken_for_the_quest_list() {
        let obs = observe_on("Unknown", new_essence_page(), true);
        assert!(!obs.list_visible);
        let mut route = StoryPhaseRoute::default();
        route.mark_battle_completed();
        let StoryPhaseAction::Tap { point, .. } = route.next(&obs) else {
            panic!("the page was left open")
        };
        assert!((point.x - 0.035).abs() < 1e-3 && (point.y - 0.0575).abs() < 1e-3);
        // The same corner button without the essence label is a list, as before.
        let mut list = new_essence_page();
        list.remove(1);
        let obs = observe_on("Unknown", list, true);
        assert!(obs.list_visible && obs.completion_tap.is_none());
        // Before this run has done anything the page is not its own.
        assert!(observe(new_essence_page()).completion_tap.is_none());
    }

    #[test]
    fn result_pages_behind_an_essence_are_finished_unless_the_battle_was_lost() {
        assert!(observe_on("BattleResultBond", vec![], true).completion_tap.is_none());
        for screen in ["BattleResultExp", "BattleResultLoot"] {
            assert!(observe_on(screen, vec![], false).completion_tap.is_none());
            let mut route = StoryPhaseRoute::default();
            route.mark_battle_completed();
            let action = route.next(&observe_on(screen, vec![], true));
            assert!(matches!(action, StoryPhaseAction::Tap { .. }), "{screen}: {action:?}");
            let lost = vec![fragment("是否续关", 0.40, 0.45, 0.95), fragment("使用3划令咒", 0.40, 0.55, 0.95)];
            let action = route.next(&observe_on(screen, lost, true));
            assert!(!matches!(action, StoryPhaseAction::Tap { .. }), "{screen}: {action:?}");
        }
    }

    #[test]
    fn a_notice_that_the_story_goes_on_after_a_loss_is_started_not_taken_for_one() {
        let obs = observe(loss_allowed_notice());
        assert!(!obs.defeat_prompt);
        let StoryPhaseAction::Tap { point, .. } = StoryPhaseRoute::default().next(&obs) else {
            panic!("the quest was not started")
        };
        assert!((point.x - 0.656).abs() < 1e-6 && (point.y - 0.779).abs() < 1e-6);
    }

    #[test]
    fn the_loss_notice_never_covers_for_a_real_defeat_or_a_price() {
        for extra in ["败北", "撤退", "是否续关", "使用3划令咒", "消耗圣晶石", "行动力回复", "消耗AP40"] {
            let mut rows = loss_allowed_notice();
            rows.push(fragment(extra, 0.40, 0.60, 0.95));
            let action = StoryPhaseRoute::default().next(&observe(rows));
            assert!(!matches!(action, StoryPhaseAction::Tap { .. }), "{extra}: {action:?}");
        }
        for missing in 0..4 {
            let mut rows = loss_allowed_notice();
            rows.remove(missing);
            let action = StoryPhaseRoute::default().next(&observe(rows));
            assert!(!matches!(action, StoryPhaseAction::Tap { .. }), "{missing}: {action:?}");
        }
    }

    #[test]
    fn support_only_badge_on_a_regular_quest_row_does_not_hide_the_list() {
        let rows = [
            fragment("仅限助战可出击", 0.505, 0.355, 1.0),
            fragment("AP0", 0.613, 0.335, 0.99),
            fragment("战斗前编队", 0.651, 0.295, 0.99),
        ];
        assert!(support_only_observation(Screen::InterludeList, &rows).is_none());
    }

    #[test]
    fn support_only_requires_a_unique_preferred_exact_button_in_the_bottom_band() {
        let mut rows = vec![
            fragment("仅限所选支援", 0.33, 0.40, 0.96),
            fragment("取消", 0.32, 0.73, 0.99),
            fragment("确认", 0.60, 0.76, 0.849),
            fragment("确认", 0.60, 0.12, 0.99),
            fragment("确认", 0.19, 0.76, 0.99),
            fragment("开始使用", 0.60, 0.76, 0.99),
        ];
        let read = |rows: &[OcrFragment]| support_only_observation(Screen::Unknown, rows).unwrap().start_confirm;
        assert!(read(&rows).is_none());
        rows.push(fragment("关闭", 0.42, 0.76, 0.97));
        rows.push(fragment("决定", 0.62, 0.76, 0.93));
        assert!(read(&rows).unwrap().x > 0.6);
        rows.push(fragment("确定", 0.49, 0.76, 0.99));
        assert!(read(&rows).is_none());
        assert!(support_only_observation(Screen::Battle, &rows).is_none());
        assert!(support_only_observation(Screen::Unknown, &rows[1..]).is_none());
    }

    #[test]
    fn support_only_never_clicks_an_unsafe_prompt_even_with_start_text_or_close() {
        for danger in [
            "圣晶石", "令咒", "苹果", "果实", "败北", "撤退", "恢复", "购买", "消耗",
            "消费", "a p", "无法出击", "出击不可", "编成不足", "人数不足",
            "道具自动使用", "续关", "复活", "虚数道具×2",
        ] {
            let rows = [
                fragment("只有选中的支援角色可出击", 0.28, 0.38, 0.99),
                fragment("是否开始任务", 0.33, 0.49, 0.98),
                fragment(danger, 0.40, 0.55, 0.40),
                fragment("任务开始", 0.58, 0.76, 0.99),
                fragment("关闭", 0.40, 0.76, 0.99),
            ];
            let obs = support_only_observation(Screen::Unknown, &rows).unwrap();
            assert!(obs.start_confirm.is_none(), "{danger}");
            assert!(obs.completion_tap.is_none() && obs.reward_continue_only.is_none());
            assert!(matches!(StoryPhaseRoute::default().next(&obs), StoryPhaseAction::Wait(_)));
        }
    }
}
