use super::*;

#[cfg(test)]
pub(crate) fn check_cn_dangerous_resource_screen(
    screen: Option<Screen>,
    body_fragments: &[crate::screen::OcrFragment],
) -> Result<(), String> {
    if screen == Some(Screen::APRecovery) || contains_ap_recovery_prompt(body_fragments) {
        return Err("出现 AP 恢复弹窗，已安全暂停，绝不消耗苹果或圣晶石".into());
    }
    if contains_explicit_revive_prompt(body_fragments) {
        return Err("检测到战斗败北或续关提示，已安全暂停，绝不消耗圣晶石或令咒".into());
    }
    Ok(())
}

/// Shared pure classifier for bottom-right multi-page tutorial `[前进]` button.
/// Requires `terminalMenu` to be absent, a unique exact `"前进"` fragment at
/// `>= 0.90` confidence, and zero dangerous resource/action keywords nearby.
pub(crate) fn detect_cn_tutorial_forward_button(
    fragments: &[crate::screen::OcrFragment],
    terminal_menu_visible: bool,
) -> Option<Point> {
    if terminal_menu_visible {
        return None;
    }
    if contains_ap_recovery_prompt(fragments) || contains_explicit_revive_prompt(fragments) {
        return None;
    }
    let mut hits = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.90 && f.text.replace(' ', "") == "前进");
    let first = hits.next()?;
    hits.next().is_none().then_some(Point::new(
        first.region.x + first.region.w * 0.5,
        first.region.y + first.region.h * 0.5,
    ))
}

/// Whether the screen body above a story dialogue box is free of any modal,
/// menu or resource prompt, so a tap on the dialogue cannot confirm anything.
/// Short modal button labels (`取消`/`决定`/`确定`/`关闭`) reject standalone button
/// fragments anywhere in the body or any fragment above the bottom dialogue text
/// band (`cy < 0.74`), without false-rejecting spoken story sentences inside the
/// bottom box (e.g. `"我决定先去前方看看。"`).
pub(crate) fn is_cn_dialogue_body_clear_to_advance(
    center_fragments: &[crate::screen::OcrFragment],
    terminal_menu_visible: bool,
) -> bool {
    if terminal_menu_visible
        || contains_ap_recovery_prompt(center_fragments)
        || contains_explicit_revive_prompt(center_fragments)
    {
        return false;
    }
    let confident: Vec<(&crate::screen::OcrFragment, String)> = center_fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| (f, f.text.replace(' ', "")))
        .collect();
    let center_joined: String = confident.iter().map(|(_, t)| t.as_str()).collect();
    if ["撤退", "续关", "是否执行"]
        .iter()
        .any(|w| center_joined.contains(w))
    {
        return false;
    }
    const MODAL_BUTTON_WORDS: [&str; 4] = ["取消", "决定", "确定", "关闭"];
    !confident.iter().any(|(frag, text)| {
        let cy = frag.region.y + frag.region.h * 0.5;
        let is_button_like = text.chars().count() <= 4;
        MODAL_BUTTON_WORDS
            .iter()
            .any(|w| text.contains(w) && (is_button_like || cy < 0.74))
    })
}

/// Pure classifier for no-skip story narration overlays (`记录` + `自动` in the
/// right-hand control column) — rejects when any modal/menu/resource text is present.
pub(crate) fn is_cn_no_skip_dialogue_overlay(
    control_fragments: &[crate::screen::OcrFragment],
    center_fragments: &[crate::screen::OcrFragment],
    terminal_menu_visible: bool,
) -> bool {
    if !is_cn_dialogue_body_clear_to_advance(center_fragments, terminal_menu_visible) {
        return false;
    }
    let controls: String = control_fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    controls.contains("记录") && controls.contains("自动")
}

/// Pure classifier for welfare-servant summon voice dialogue overlays shown
/// immediately after the gold card reveal. Requires `terminalMenu` absent,
/// zero modal/menu/resource keywords, AND explicit servant summon greeting cues
/// (not an arbitrary 4-character sentence with punctuation).
pub(crate) fn is_cn_summon_dialogue_overlay(
    lower_fragments: &[crate::screen::OcrFragment],
    terminal_menu_visible: bool,
) -> bool {
    if terminal_menu_visible
        || lower_fragments.is_empty()
        || contains_ap_recovery_prompt(lower_fragments)
        || contains_defeat_revive_prompt(lower_fragments)
    {
        return false;
    }
    let joined: String = lower_fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    const FORBIDDEN_DIALOG_WORDS: [&str; 15] = [
        "取消",
        "决定",
        "确定",
        "关闭",
        "返回",
        "使用",
        "撤退",
        "续关",
        "圣晶石",
        "令咒",
        "果实",
        "苹果",
        "AP",
        "进行度",
        "任务",
    ];
    let upper = joined.to_uppercase();
    if FORBIDDEN_DIALOG_WORDS.iter().any(|w| upper.contains(w)) {
        return false;
    }
    const SUMMON_CUES: [&str; 12] = [
        "从者",
        "Servant",
        "SERVANT",
        "职阶",
        "响应召唤",
        "应召唤",
        "御主",
        "Master",
        "MASTER",
        "请多关照",
        "多多指教",
        "真名",
    ];
    let has_summon_cue = SUMMON_CUES
        .iter()
        .any(|cue| joined.contains(cue) || upper.contains(cue));
    let has_punctuation = joined.contains('。')
        || joined.contains('！')
        || joined.contains('？')
        || joined.contains("……");
    joined.chars().count() >= 6 && has_summon_cue && has_punctuation
}

/// The master level-up notice says AP was refilled, but it is not a dialog and
/// spends nothing. From level 170 on it also names 圣晶石 as a gift. Any item, cost
/// or button of a real prompt keeps the veto. Lower levels also raise the party
/// cost, and that row (`消耗上限 62 63`) is not a price.
fn is_master_level_up_notice(text: &str) -> bool {
    let text = text.replace("消耗上限", "");
    ["御主等级", "好友上限", "LEVELUP"]
        .iter()
        .any(|word| text.contains(word))
        && ![
            "果实",
            "树苗",
            "令咒",
            "消耗",
            "使用",
            "持有",
            "是否",
            "续关",
            "继续",
            "复活",
            "购买",
            "取消",
            "决定",
            "确定",
            "关闭",
        ]
        .iter()
        .any(|word| text.contains(word))
}

/// The same notice, read from the whole screen.
pub(crate) fn shows_master_level_up(fragments: &[crate::screen::OcrFragment]) -> bool {
    let text: String = fragments
        .iter()
        .map(|f| f.text.replace(' ', "").to_uppercase())
        .collect();
    is_master_level_up_notice(&text)
}

/// The bond level-up page names its reward, for example `黄金果实1个`. That is a
/// gift. Any wording or button of a real prompt keeps the veto.
fn is_bond_level_up_notice(text: &str) -> bool {
    text.contains("牵绊加深了")
        && text.contains("牵绊等级")
        && ![
            "回复", "恢复", "行动力", "树苗", "令咒", "消耗", "使用", "持有", "是否", "取消",
            "决定", "确定", "关闭",
        ]
        .iter()
        .any(|word| text.contains(word))
}

/// The same page, read from the whole screen.
pub(crate) fn shows_bond_level_up(fragments: &[crate::screen::OcrFragment]) -> bool {
    let text: String = fragments.iter().map(|f| f.text.replace(' ', "")).collect();
    is_bond_level_up_notice(&text)
}

pub(crate) fn contains_ap_recovery_prompt(fragments: &[crate::screen::OcrFragment]) -> bool {
    let joined: String = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.70)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    let upper = joined.to_uppercase();
    if is_master_level_up_notice(&upper) || is_bond_level_up_notice(&upper) {
        return false;
    }
    upper.contains("行动力回复")
        || upper.contains("回复行动力")
        || upper.contains("恢复行动力")
        || upper.contains("行动力恢复")
        || upper.contains("AP恢复")
        || upper.contains("恢复AP")
        || upper.contains("黄金果实")
        || upper.contains("白银果实")
        || upper.contains("赤铜果实")
        || upper.contains("青铜果实")
        || upper.contains("青铜树苗")
        || upper.contains("使用果实")
        || ((upper.contains("果实") || upper.contains("圣晶石") || upper.contains("行动力"))
            && (upper.contains("回复") || upper.contains("恢复")))
}

/// Every battle page shows a bare `令咒` under the master portrait.
fn is_command_spell_hud_label(fragment: &crate::screen::OcrFragment) -> bool {
    let region = &fragment.region;
    let (x, y) = (region.x + region.w * 0.5, region.y + region.h * 0.5);
    fragment.text.replace(' ', "") == "令咒"
        && (0.79..=0.87).contains(&x)
        && (0.15..=0.22).contains(&y)
}

/// Some quests say on the battle page that they cannot be continued. Together with
/// the HUD's own label that line used to look like an offer.
fn offers_continue(text: &str) -> bool {
    ["禁止", "无法", "不可", "不能"]
        .iter()
        .fold(text.to_owned(), |text, no| text.replace(&format!("{no}续关"), ""))
        .contains("续关")
}

pub(crate) fn contains_explicit_revive_prompt(fragments: &[crate::screen::OcrFragment]) -> bool {
    let joined: String = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.75)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    // Beside ordinary battle text, the HUD's own label is not a revive cost.
    let names_cost = joined.contains("圣晶石")
        || fragments.iter().any(|f| {
            f.ocr_confidence >= 0.75
                && f.text.replace(' ', "").contains("令咒")
                && !is_command_spell_hud_label(f)
        });
    let has_revive_cost = joined.contains("使用圣晶石")
        || joined.contains("消耗1个圣晶石")
        || joined.contains("使用1个圣晶石")
        || joined.contains("使用3划令咒")
        || joined.contains("使用三划令咒")
        || joined.contains("消耗3划令咒")
        || joined.contains("消耗三划令咒")
        || joined.contains("使用令咒")
        || joined.contains("消耗圣晶石")
        || joined.contains("消耗令咒")
        || (names_cost
            && (joined.contains("继续") || joined.contains("复活") || joined.contains("撤退")))
        || (names_cost && joined.contains("续关"))
        || (joined.contains("令咒") && offers_continue(&joined));
    let has_continue_retreat = joined.contains("是否续关")
        || joined.contains("是否继续战斗")
        || ((joined.contains("继续战斗") || joined.contains("续关")) && joined.contains("撤退"))
        || (has_defeat_word(&joined)
            && ["撤退", "续关", "继续战斗", "复活"]
                .iter()
                .any(|word| joined.contains(word)));
    has_revive_cost || has_continue_retreat
}

fn has_defeat_word(text: &str) -> bool {
    ["败北", "战斗失败", "全灭", "战败"]
        .iter()
        .any(|word| text.contains(word))
}

pub(crate) fn contains_defeat_revive_prompt(fragments: &[crate::screen::OcrFragment]) -> bool {
    let joined: String = fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.75)
        .map(|f| f.text.replace(' ', ""))
        .collect();
    if joined.is_empty() {
        return false;
    }
    has_defeat_word(&joined) || contains_explicit_revive_prompt(fragments)
}

/// Some story battles go on after a loss, and the game says so before they start.
/// That notice names 败北 and 撤退, but nothing was lost and nothing is spent.
const LOSS_ALLOWED_NOTICE: [&str; 4] = [
    "该关卡即便在战斗中败北",
    "关卡剧情依然会推进",
    "撤退是无法推进剧情的",
    "无论胜负都没有战利品",
];

/// The rows beside that notice, or `None` when it is not fully readable. Only its
/// own complete lines are left out, so every other word keeps its veto.
pub(crate) fn beside_loss_allowed_notice(
    fragments: &[crate::screen::OcrFragment],
) -> Option<Vec<crate::screen::OcrFragment>> {
    let line_of = |f: &crate::screen::OcrFragment| {
        let text: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        LOSS_ALLOWED_NOTICE
            .iter()
            .position(|line| f.ocr_confidence >= 0.85 && *line == text)
    };
    let mut seen = [false; LOSS_ALLOWED_NOTICE.len()];
    let rest = fragments
        .iter()
        .filter(|f| match line_of(f) {
            Some(line) => {
                seen[line] = true;
                false
            }
            None => true,
        })
        .cloned()
        .collect();
    seen.iter().all(|line| *line).then_some(rest)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CnStoryModalVerdict {
    DangerousPrompt,
    SafeStrategyTipClose(Point),
    SafeInfoClose(Point),
    None,
}

/// Unified priority classifier for CN Unknown-screen overlays:
/// 1. Explicit revive (`续关`/`使用令咒`/`使用圣晶石`) or AP recovery (`行动力回复`/`果实`)
///    ALWAYS pauses immediately with zero taps.
/// 2. Verified pre-battle strategy tips (`攻略提示`/`战斗提示`/`关卡提示`/`关卡情报` header
///    at y < 0.22 + single centered `关闭` button, zero resource words) are allowed even if
///    their gimmick body mentions `"视为败北"`.
/// 3. Any other defeat wording vetoes input. The battle guard separately
///    confirms persistence before treating bare words as a terminal defeat.
/// 4. Safe informational modals (`编成限制`/`编成条件`/`新地点开放` etc.) return their close button.
pub(crate) fn classify_cn_story_modal(
    body_fragments: &[crate::screen::OcrFragment],
    title_fragments: &[crate::screen::OcrFragment],
    button_fragments: &[crate::screen::OcrFragment],
) -> CnStoryModalVerdict {
    if contains_explicit_revive_prompt(body_fragments)
        || contains_ap_recovery_prompt(body_fragments)
        || contains_explicit_revive_prompt(title_fragments)
        || contains_ap_recovery_prompt(title_fragments)
    {
        return CnStoryModalVerdict::DangerousPrompt;
    }

    if has_strategy_tip_header(title_fragments) {
        if let Some(close_pt) = story_info_modal_close_button(title_fragments, button_fragments) {
            return CnStoryModalVerdict::SafeStrategyTipClose(close_pt);
        }
    }

    if contains_defeat_revive_prompt(body_fragments)
        || contains_defeat_revive_prompt(title_fragments)
    {
        return CnStoryModalVerdict::DangerousPrompt;
    }

    if let Some(close_pt) = story_info_modal_close_button(title_fragments, button_fragments) {
        return CnStoryModalVerdict::SafeInfoClose(close_pt);
    }

    CnStoryModalVerdict::None
}

pub(in crate::runner) fn has_strategy_tip_header(
    title_fragments: &[crate::screen::OcrFragment],
) -> bool {
    title_fragments.iter().any(|f| {
        if f.ocr_confidence < 0.90 || f.region.y >= 0.22 {
            return false;
        }
        let canon: String = f.text.chars().filter(|c| c.is_alphanumeric()).collect();
        matches!(
            canon.as_str(),
            "攻略提示" | "战斗提示" | "关卡提示" | "关卡情报" | "特攻情报" | "活动加成"
        )
    })
}

impl Runner {
    pub(in crate::runner) fn check_chapter_clear_defeat_guard(
        &mut self,
        initial: Screen,
    ) -> AutomationResult<GuardedPoll> {
        self.observe_defeat_prompt(
            initial,
            NormRect {
                x: 0.16,
                y: 0.12,
                w: 0.68,
                h: 0.76,
            },
            0,
        )
    }

    pub(in crate::runner) fn tap_with_defeat_guard(
        &mut self,
        initial: Screen,
        context: &str,
        point: Point,
    ) -> AutomationResult<GuardedPoll> {
        match self.try_tap_at(point) {
            Ok(()) => Ok(GuardedPoll::Proceed),
            Err(err) if err == click_firewall::AP_VETO => Ok(self.guard_ap_prompt()),
            // Dispatch observed the first hit after the pre-check. Re-read
            // the same area and never reuse the vetoed tap.
            Err(err) if err == click_firewall::BARE_DEFEAT => {
                self.observe_defeat_prompt(initial, click_firewall::DIALOG_AREA, 1)
            }
            Err(err) => {
                self.fail_action(context, "点击", err);
                Ok(GuardedPoll::Stop(None))
            }
        }
    }

    fn observe_defeat_prompt(
        &mut self,
        initial: Screen,
        area: NormRect,
        mut bare_hits: u8,
    ) -> AutomationResult<GuardedPoll> {
        // Never shrink the scan to exclude subtitles: real prompts can overlap
        // them. A clean recheck invalidates the old tap or handoff as well.
        let message = loop {
            if bare_hits > 0 {
                self.clock.sleep(Duration::from_millis(1250));
            }
            if self.is_cancelled() {
                return Ok(GuardedPoll::Stop(None));
            }
            let body = match self.observations().ocr(area).recoverable()? {
                Ok(body) => body,
                Err(err) => {
                    self.emit_debug(
                        "Battle",
                        &format!("败北守卫识别失败，本拍仅观察不点击: {err}"),
                    );
                    return Ok(GuardedPoll::Reobserve);
                }
            };
            let rows = &body.fragments;
            let mut ap = contains_ap_recovery_prompt(rows);
            let revive = contains_explicit_revive_prompt(rows);
            if bare_hits > 0 && !ap && !revive {
                // A transition in either direction breaks the sequence, even
                // if the animation contains the same word on both screens.
                match self.observations().screen().recoverable()? {
                    Ok(Screen::APRecovery) => ap = true,
                    Ok(Screen::Unknown) if initial == Screen::Unknown => {}
                    Ok(Screen::Battle) if initial == Screen::Battle => {
                        let attack = self
                            .observations()
                            .element(BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)
                            .recoverable()?;
                        if !matches!(attack, Ok(button) if !button.found) {
                            return Ok(GuardedPoll::Reobserve);
                        }
                    }
                    _ => return Ok(GuardedPoll::Reobserve),
                }
            }
            if ap {
                if !contains_defeat_revive_prompt(rows) {
                    return Ok(self.guard_ap_prompt());
                }
                self.progress.lock_or_recover().ap_recovery_seen = true;
            }
            if !ap && !revive {
                let bare = contains_defeat_revive_prompt(rows);
                let safe_tip = bare
                    && has_strategy_tip_header(rows)
                    && self
                        .observations()
                        .ocr(STORY_INFO_MODAL_BUTTON_AREA)
                        .is_ok_and(|buttons| {
                            matches!(
                                classify_cn_story_modal(rows, rows, &buttons.fragments),
                                CnStoryModalVerdict::SafeStrategyTipClose(_)
                            )
                        });
                if !bare || safe_tip {
                    return Ok(if bare_hits == 0 {
                        GuardedPoll::Proceed
                    } else {
                        GuardedPoll::Reobserve
                    });
                }
                bare_hits += 1;
                if bare_hits < 3 {
                    continue;
                }
            }
            break "检测到战斗败北或续关提示，已安全暂停，绝不消耗圣晶石或令咒";
        };
        self.transition_lifecycle(RunnerLifecycleEvent::Failed {
            message: message.into(),
        });
        self.emit("Unknown", message);
        Ok(GuardedPoll::Stop(None))
    }
}
