use super::readings::{button, canonical, confirmation_point};
use super::*;

fn quote() -> BondQuote {
    BondQuote {
        servant: "水妃摩根".into(),
        level: 10,
        previous_cap: 10,
        next_cap: 11,
        lanterns: 1,
        owned_lanterns: 24,
        qp: 10_000_000,
        owned_qp: 20_000_000,
        portrait: vec![30; 360],
    }
}

#[test]
fn observed_cn_confirmation_uses_bound_preview_not_missing_dialog_name() {
    let dialog: Vec<OcrFragment> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/confirmation.json"
    ))
    .unwrap();
    assert!(confirmation_point(&dialog, 10_000_000, 20_000_000, &quote()).is_some());
}

#[test]
fn confirmation_rejects_wrong_cost_balance_cancel_and_other_dialogs() {
    let dialog: Vec<OcrFragment> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/confirmation.json"
    ))
    .unwrap();
    assert!(confirmation_point(&dialog, 100_000_000, 20_000_000, &quote()).is_none());
    assert!(confirmation_point(&dialog, 10_000_000, 10_000_000, &quote()).is_none());
    for text in [
        "牵绊等级上限开放",
        "是否进行牵绊等级上限开放",
        "取消",
        "决定",
    ] {
        let mut damaged = dialog.clone();
        damaged.retain(|row| canonical(&row.text) != text);
        assert!(confirmation_point(&damaged, 10_000_000, 20_000_000, &quote()).is_none());
    }
    let mut unknown_dialog = dialog.clone();
    unknown_dialog[0].text = "从者强化".into();
    assert!(confirmation_point(&unknown_dialog, 10_000_000, 20_000_000, &quote()).is_none());
}

#[test]
fn low_confidence_decide_is_local_to_the_verified_right_hand_button() {
    let dialog: Vec<OcrFragment> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/confirmation.json"
    ))
    .unwrap();
    assert!(button(&dialog, "决定").is_none());
    assert!(confirmation_point(&dialog, 10_000_000, 20_000_000, &quote()).is_some());
    for (confidence, x) in [(0.69, 0.623), (0.95, 0.15), (0.95, 0.60)] {
        let mut damaged = dialog.clone();
        let decide = damaged.iter_mut().find(|r| r.text == "决定").unwrap();
        decide.ocr_confidence = confidence;
        decide.region.x = x;
        assert!(confirmation_point(&damaged, 10_000_000, 20_000_000, &quote()).is_none());
    }
}

#[test]
fn a_dim_decide_still_needs_every_other_proof() {
    // 2026-12-24 20:36: 决定 read at 0.76 on every frame, all else at 0.98 or more.
    let dialog: Vec<OcrFragment> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/confirmation-dim-decide.json"
    ))
    .unwrap();
    let quote = BondQuote {
        qp: 18_000_000,
        owned_qp: 4_740_965_393,
        ..quote()
    };
    let decide = dialog.iter().find(|r| r.text == "决定").unwrap();
    assert!(decide.ocr_confidence < 0.80);
    let point = confirmation_point(&dialog, 18_000_000, 4_740_965_393, &quote).unwrap();
    assert!((point.x - 0.655).abs() < 0.01 && (point.y - 0.818).abs() < 0.01);
    assert!(confirmation_point(&dialog, 18_000_001, 4_740_965_393, &quote).is_none());
    assert!(confirmation_point(&dialog, 18_000_000, 4_740_965_392, &quote).is_none());
    for change in ["dim cancel", "other line", "not mirrored", "other word"] {
        let mut damaged = dialog.clone();
        let row = |rows: &mut Vec<OcrFragment>, text: &str| {
            rows.iter().position(|r| r.text == text).unwrap()
        };
        let (cancel, decide) = (row(&mut damaged, "取消"), row(&mut damaged, "决定"));
        match change {
            "dim cancel" => damaged[cancel].ocr_confidence = 0.85,
            "other line" => damaged[decide].region.y -= 0.02,
            "not mirrored" => damaged[decide].region.x += 0.03,
            _ => damaged[decide].text = "购买".into(),
        }
        assert!(
            confirmation_point(&damaged, 18_000_000, 4_740_965_393, &quote).is_none(),
            "{change}"
        );
    }
}

#[derive(serde::Deserialize)]
struct ResultRead {
    title: Vec<OcrFragment>,
    previous: Vec<OcrFragment>,
    next: Vec<OcrFragment>,
    footer: Vec<OcrFragment>,
}

#[test]
fn real_result_reports_opened_cap_without_claiming_a_bond_level_gain() {
    let read: ResultRead = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/cn_bond/result.json"
    ))
    .unwrap();
    assert!(result_point(
        &read.title,
        &read.previous,
        &read.next,
        &read.footer,
        &quote()
    )
    .is_some());
    let mut wrong = quote();
    wrong.level = 11;
    assert!(result_point(
        &read.title,
        &read.previous,
        &read.next,
        &read.footer,
        &wrong
    )
    .is_none());
    wrong = quote();
    wrong.next_cap = 12;
    assert!(result_point(
        &read.title,
        &read.previous,
        &read.next,
        &read.footer,
        &wrong
    )
    .is_none());
    assert!(result_point(&[], &read.previous, &read.next, &read.footer, &quote()).is_none());
    assert!(result_point(&read.title, &read.previous, &read.next, &[], &quote()).is_none());
}

#[test]
fn quantity_reads_never_accept_a_matching_substring_or_uncertain_digits() {
    let row = |text: &str, confidence: f64| OcrFragment {
        text: text.into(),
        region: rect(1, 1, 20, 20),
        ocr_confidence: confidence,
    };
    assert_eq!(
        number_from_rows(&[row("10,000,000", 0.99)]).unwrap(),
        10_000_000
    );
    assert!(number_from_rows(&[row("10,000,000", 0.90)]).is_err());
    assert!(number_from_rows(&[row("10,000,000", 0.99), row("100,000,000", 0.99)]).is_err());
    assert_eq!(pair_from_rows(&[row("10/11", 0.99)]).unwrap(), (10, 11));
    assert!(pair_from_rows(&[row("及10/11", 0.99)]).is_err());
}

#[test]
fn a_leading_digit_read_twice_does_not_hide_an_opened_cap() {
    // Read from the page that stopped a run on 2026-12-25 17:15.
    let part = |text: &str, x, y, r, b| OcrFragment {
        text: text.into(),
        region: rect(x, y, r, b),
        ocr_confidence: 0.991,
    };
    let title = [part("牵绊等级上限开放", 390, 106, 842, 166)];
    let previous = [
        part("1", 512, 264, 532, 300),
        part("13/13", 518, 260, 600, 308),
    ];
    let next = [
        part("1", 512, 393, 534, 431),
        part("13/14", 518, 390, 600, 438),
    ];
    let footer = [part("请点击游戏界面", 372, 482, 588, 526)];
    let mut opened = quote();
    (opened.level, opened.previous_cap, opened.next_cap) = (13, 13, 14);
    assert!(result_point(&title, &previous, &next, &footer, &opened).is_some());
    // The order of the two boxes changes from one frame to the next.
    let reversed: Vec<_> = next.iter().rev().cloned().collect();
    assert_eq!(pair_from_rows(&reversed).unwrap(), (13, 14));
    // A digit beside the pair belongs to it, and another digit is a conflict.
    let beside = [part("1", 495, 390, 515, 438), part("3/14", 518, 390, 600, 438)];
    assert_eq!(pair_from_rows(&beside).unwrap(), (13, 14));
    let conflict = [part("7", 512, 393, 534, 431), next[1].clone()];
    assert_ne!(pair_from_rows(&conflict).ok(), Some((13, 14)));
    // Without a complete pair there is nothing to compare the digit with.
    let split = [part("1", 512, 393, 534, 431), part("1/14", 518, 390, 600, 438)];
    assert_eq!(pair_from_rows(&split).unwrap(), (11, 14));
    let below = [part("1", 512, 450, 534, 480), next[1].clone()];
    assert_ne!(pair_from_rows(&below).ok(), Some((13, 14)));
    opened.next_cap = 15;
    assert!(result_point(&title, &previous, &next, &footer, &opened).is_none());
}

#[test]
fn name_punctuation_does_not_bypass_owned_identity_binding() {
    assert_eq!(
        canonical("阿尔托莉雅 潘德拉贡"),
        canonical("阿尔托莉雅·潘德拉贡")
    );
    assert!(!matched_name("未知角色", "未知角色", &[]));
    assert!(!matched_name("未知角色", "阿尔托莉雅·潘德拉贡", &[]));
}

#[test]
fn the_name_is_taken_from_either_box_without_the_numbers_beside_it() {
    let row = |text: &str, sure: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: sure,
        region: rect(55, 466, 253, 485),
    };
    // Readings of 2026-12-27 of the narrow and the wide box.
    let narrow = super::name_in(&[row("U-奥尔加玛丽", 0.913)]);
    let wide = super::name_in(&[row("U-奧尔加玛丽", 0.974), row("65", 0.95)]);
    assert_eq!(narrow, "U-奥尔加玛丽");
    assert_eq!(wide, narrow);
    assert!(matched_name(&wide, "奥尔加玛丽·阿尼姆斯菲亚", &[444]));
    assert_eq!(super::name_in(&[row("U-奥尔加玛丽", 0.89)]), "");
}

#[test]
fn the_animation_is_skipped_with_single_taps_that_spare_the_result() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut skip = super::AnimationSkip::default();
    // One frame without the title can be a misreading.
    assert!(!skip.due(true, at(0)));
    assert!(!skip.due(false, at(450)));
    assert!(!skip.due(true, at(900)));
    assert!(skip.due(true, at(1350)));
    // The result needs a moment to appear and must not be tapped away.
    assert!(!skip.due(true, at(1800)) && !skip.due(true, at(5000)));
    // A lost tap is repeated, but not without end.
    assert!(skip.due(true, at(5400)));
    assert!(skip.due(true, at(9500)));
    assert!(!skip.due(true, at(20_000)));
}

fn settlement_point(screen: Screen, rows: &[OcrFragment]) -> Option<Point> {
    super::settlement_action(screen, rows, false).map(|(_, p)| p)
}

fn label(text: &str, x: f64, y: f64) -> OcrFragment {
    OcrFragment {
        text: text.into(),
        ocr_confidence: 0.99,
        region: NormRect {
            x: x - 0.04,
            y: y - 0.02,
            w: 0.08,
            h: 0.04,
        },
    }
}

#[test]
fn verified_upgrade_and_reward_only_dismiss_the_dialog_in_the_current_frame() {
    // PP-OCRv6 centres from battle_result_bond_level_up_cn_level_{10,11}.
    for (title, body, prize, footer) in [
        (0.6770, 0.6375, "愿望啊，维系星辰吧1张", 0.8958),
        (0.6762, 0.6492, "圣晶石30个", 0.8979),
    ] {
        let rows = [
            label("牵绊等级提升", title, 0.2132),
            label("与从者的牵绊加深了", body, 0.4771),
            label(prize, 0.61, 0.65),
            label("请点击游戏界面", 0.4996, footer),
        ];
        for screen in [Screen::Unknown, Screen::Battle, Screen::BattleResultBond] {
            assert_eq!(
                settlement_point(screen, &rows),
                Some(Point::new(0.4996, footer))
            );
            assert!(settlement_point(screen, &rows[..3]).is_none());
        }
        assert!(settlement_point(Screen::Unknown, &rows[1..]).is_none());
    }
    for title in [
        "获得概念礼装",
        "牵绊礼装获得",
        "获得圣晶石",
        "牵绊等级提升奖励",
    ] {
        for (action, y) in [("关闭", 0.80), ("请点击游戏界面", 0.90)] {
            let mut rows = vec![label(title, 0.5, 0.2), label(action, 0.5, y)];
            if !title.contains("牵绊") {
                assert!(settlement_point(Screen::Unknown, &rows).is_none());
                assert!(super::settlement_action(Screen::Unknown, &rows, true).is_some());
                let mut weak = label("战斗结果", 0.5, 0.075);
                weak.ocr_confidence = 0.48;
                rows.push(weak);
                assert!(settlement_point(Screen::Unknown, &rows).is_none());
                rows.pop();
            }
            rows.push(label("战斗结果", 0.50, 0.075));
            assert_eq!(
                settlement_point(Screen::Unknown, &rows),
                Some(Point::new(0.5, y))
            );
            rows.push(rows[1].clone());
            assert_eq!(settlement_point(Screen::Unknown, &rows), None);
            rows.pop();
            rows[1].ocr_confidence = 0.91;
            assert_eq!(settlement_point(Screen::Battle, &rows), None);
        }
    }
}

#[test]
fn repeat_dialog_never_selects_repeat_and_mixed_spend_prompts_always_veto() {
    let close = label("关闭", 0.348, 0.809);
    let repeat = label("连续出击", 0.657, 0.809);
    for screen in [
        Screen::Unknown,
        Screen::Battle,
        Screen::BattleResultContinue,
        Screen::BattleResultLoot,
    ] {
        let mut rows = vec![close.clone(), repeat.clone()];
        assert_eq!(
            settlement_point(screen, &rows),
            Some(crate::runner::BATTLE_RESULT_CONTINUE_STOP)
        );
        rows[0].region.x = 0.60;
        assert!(settlement_point(screen, &rows).is_none());
        rows[0] = close.clone();
        for marker in [
            "行动力回复",
            "AP恢复",
            "消耗1个圣晶石",
            "使用令咒",
            "购买",
            "是否执行",
            "商店",
            "召唤",
            "抽卡",
            "兑换",
            "重试",
            "決定",
            "取消",
            "牵绊等级上限开放",
        ] {
            let mut veto = label(marker, 0.5, 0.52);
            veto.ocr_confidence = 0.4;
            rows.push(veto.clone());
            assert_eq!(settlement_point(screen, &rows), None, "{marker}");
            assert_eq!(
                settlement_point(
                    screen,
                    &[
                        label("战斗结果", 0.5, 0.075),
                        label("获得圣晶石", 0.5, 0.15),
                        label("关闭", 0.5, 0.8),
                        veto
                    ]
                ),
                None,
                "{marker}"
            );
            rows.pop();
        }
    }
    for screen in [
        Screen::Unknown,
        Screen::Battle,
        Screen::Attack,
        Screen::APRecovery,
    ] {
        assert!(settlement_point(screen, &[]).is_none());
        assert!(settlement_point(screen, &[close.clone()]).is_none());
        assert!(settlement_point(screen, &[repeat.clone()]).is_none());
        assert!(settlement_point(screen, &[label("请点击游戏界面", 0.5, 0.9)]).is_none());
    }
    assert!(settlement_point(Screen::APRecovery, &[close, repeat]).is_none());
}

#[test]
fn ordinary_settlement_templates_keep_their_forward_or_skip_destinations() {
    use crate::runner::*;
    for (screen, point) in [
        (Screen::BattleResultBond, BATTLE_RESULT_BOND_NEXT),
        (Screen::BattleResultExp, BATTLE_RESULT_EXP_NEXT),
        (Screen::BattleResultLoot, BATTLE_RESULT_LOOT_NEXT),
        (Screen::BattleResultFriendRequest, BATTLE_RESULT_FRIEND_SKIP),
    ] {
        assert_eq!(settlement_point(screen, &[]), Some(point));
        assert_eq!(
            settlement_point(screen, &[label("行动力回复", 0.5, 0.5)]),
            None
        );
    }
}

use crate::commands::automation::cn_enhancement_entry::{
    bond_navigation_captures, dangerous_menu_frames, scripted_bond_frames,
};
use serde_json::json;

fn run_settlement(
    frames: Vec<serde_json::Value>,
    taps: &mut Vec<Point>,
    budget: Duration,
) -> Result<SettlementStep, String> {
    let mut cv = scripted_bond_frames(frames);
    settlement_cycle(
        &mut cv,
        Path::new("settlement.png"),
        Instant::now() + budget,
        false,
        |_| Ok(()),
        |point| {
            taps.push(point);
            Ok(())
        },
    )
}

#[test]
fn real_bond_terminal_settlement_only_arrives_on_safe_pages() {
    for (name, frame) in bond_navigation_captures() {
        let mut taps = Vec::new();
        let result = run_settlement(vec![frame.clone()], &mut taps, Duration::from_secs(35));
        if frame["expect"] == "reject" {
            assert!(result.is_err(), "{name}");
        } else {
            assert_eq!(
                result.unwrap_or_else(|e| panic!("{name}: {e}")),
                SettlementStep::Arrived,
                "{name}"
            );
        }
        assert!(taps.is_empty(), "{name}");
    }
}

#[test]
fn settlement_never_hands_a_dangerous_foreground_to_navigation() {
    let mut taps = Vec::new();
    for page in dangerous_menu_frames() {
        for sequence in [
            vec![page.clone()],
            vec![json!({"screen":"BattleResultLoot"}), page],
        ] {
            assert!(run_settlement(sequence, &mut taps, Duration::from_secs(35)).is_err());
        }
    }
    for key in ["terminalMenu", "terminalEnhance"] {
        assert_eq!(
            run_settlement(
                vec![json!({"screen":"Unknown",key:1.0})],
                &mut taps,
                Duration::from_secs(35)
            )
            .unwrap(),
            SettlementStep::Wait
        );
    }
    let terminal = json!({"screen":"Unknown","terminalTitle":1.0,"terminalMenu":1.0});
    assert_eq!(
        run_settlement(vec![terminal], &mut taps, Duration::from_secs(35)).unwrap(),
        SettlementStep::Arrived
    );
    assert!(taps.is_empty());
}

#[test]
fn settlement_expiry_during_either_ocr_cannot_send_the_recognized_point() {
    for first in [true, false] {
        let mut taps = Vec::new();
        let mut frames = vec![json!({"screen":"BattleResultExp","delay":60})];
        if !first {
            frames.insert(0, json!({"screen":"BattleResultExp"}));
        }
        assert_eq!(
            run_settlement(frames, &mut taps, Duration::from_millis(30)).unwrap_err(),
            SETTLE_TIMEOUT
        );
        assert!(taps.is_empty());
    }
}

#[test]
fn settlement_requires_the_same_action_on_a_second_fresh_frame() {
    let loot = json!({"screen":"BattleResultLoot"});
    let mut taps = Vec::new();
    for next in [
        json!({"screen":"BattleResultExp"}),
        json!({"screen":"Battle"}),
        json!({"screen":"Unknown","terminalTitle":1.0,"terminalMenu":1.0}),
    ] {
        assert_eq!(
            run_settlement(vec![loot.clone(), next], &mut taps, Duration::from_secs(35)).unwrap(),
            SettlementStep::Wait
        );
    }
    let reward = |name| {
        json!({"screen":"Unknown","rows":[label(name,0.5,0.2),
        label("战斗结果",0.50,0.075),label("关闭",0.5,0.8)]})
    };
    assert_eq!(
        run_settlement(
            vec![reward("获得概念礼装"), reward("获得圣晶石")],
            &mut taps,
            Duration::from_secs(35)
        )
        .unwrap(),
        SettlementStep::Wait
    );
    assert!(taps.is_empty());
    run_settlement(vec![loot.clone(), loot], &mut taps, Duration::from_secs(35)).unwrap();
    assert_eq!(taps, [crate::runner::BATTLE_RESULT_LOOT_NEXT]);
}

#[test]
fn friend_limit_modal_has_priority_over_the_underlying_skip() {
    let mut taps = Vec::new();
    let prompt = json!({"screen":"BattleResultFriendRequest","friend_limit_reached":1.0,
        "friend_limit_close":1.0,"rows":[label("已达上限。",0.4926,0.465),label("关闭",0.504,0.781)]});
    let bare = json!({"screen":"BattleResultFriendRequest"});
    for key in ["friend_limit_close", "friend_limit_reached"] {
        let mut partial = prompt.clone();
        partial[key] = json!(0.0);
        assert_eq!(
            run_settlement(vec![partial], &mut taps, Duration::from_secs(35)).unwrap(),
            SettlementStep::Wait
        );
    }
    run_settlement(
        vec![prompt.clone(), bare.clone()],
        &mut taps,
        Duration::from_secs(35),
    )
    .unwrap();
    assert!(taps.is_empty());
    run_settlement(
        vec![prompt.clone(), prompt],
        &mut taps,
        Duration::from_secs(35),
    )
    .unwrap();
    assert_eq!(taps, [Point::new(0.502, 0.779)]);
    run_settlement(vec![bare.clone(), bare], &mut taps, Duration::from_secs(35)).unwrap();
    assert_eq!(taps[1], crate::runner::BATTLE_RESULT_FRIEND_SKIP);
}

#[test]
fn a_bond_essence_card_and_its_new_page_lead_back_from_settlement() {
    use super::{settlement_action, SettlementAction};
    // Saved on 2026-12-25 02:22 and 2026-12-27 17:37.
    let card = [
        label("胡姆巴巴之花", 0.505, 0.792),
        label("概念礼装", 0.501, 0.850),
        label("请点击游戏界面", 0.4995, 0.957),
    ];
    assert_eq!(
        settlement_action(Screen::Unknown, &card, true),
        Some((SettlementAction::Reward("牵绊礼装"), Point::new(0.4995, 0.957)))
    );
    assert!(settlement_action(Screen::Unknown, &card, false).is_none());
    assert!(settlement_action(Screen::Unknown, &card[..2], true).is_none());
    // The first tap can be lost. The same card is then answered again.
    let mut after_bond = super::still_after_bond(Screen::Unknown, SettlementAction::Upgrade);
    for _ in 0..3 {
        let (action, _) = settlement_action(Screen::Unknown, &card, after_bond).unwrap();
        after_bond = super::still_after_bond(Screen::Unknown, action);
    }
    assert!(!super::still_after_bond(Screen::BattleResultExp, SettlementAction::Next));
    let page = [
        label("关闭", 0.035, 0.058),
        label("概念礼装", 0.942, 0.105),
        label("持有技能", 0.435, 0.667),
    ];
    for after_bond in [false, true] {
        let (action, point) = settlement_action(Screen::Unknown, &page, after_bond).unwrap();
        assert_eq!(action, SettlementAction::CloseNewEssence);
        assert!((point.x - 0.035).abs() < 1e-9 && (point.y - 0.058).abs() < 1e-9);
    }
    // A close button alone may belong to any list or shop.
    assert!(settlement_action(Screen::Unknown, &page[..1], true).is_none());
    let mut danger = page.to_vec();
    danger.push(label("是否使用圣晶石", 0.5, 0.4));
    assert!(settlement_action(Screen::Unknown, &danger, true).is_none());
}

#[test]
fn a_gauge_behind_the_prompt_does_not_hold_up_a_bond_level_up() {
    use super::{settlement_action, SettlementAction};
    // A report of 2026-12-27: level 12 with 圣晶石 as its reward, 35 seconds long.
    let page = |prompt: &str| {
        [
            label("牵绊等级提升", 0.679, 0.215),
            label("与从者的牵绊加深了", 0.639, 0.478),
            label("牵绊等级", 0.556, 0.577),
            label("圣晶石30个", 0.612, 0.65),
            label("从者币（歌果）×60获得", 0.679, 0.726),
            label(prompt, 0.477, 0.896),
        ]
    };
    for prompt in ["请点击游戏界面", "一请点击游戏界面"] {
        let action = settlement_action(Screen::BattleResultBond, &page(prompt), false);
        assert_eq!(action.unwrap().0, SettlementAction::Upgrade, "{prompt}");
    }
    let action = settlement_action(Screen::BattleResultBond, &page("点击游戏界面确认购买"), false);
    assert!(action.is_none());
    let mut spend = page("一请点击游戏界面").to_vec();
    spend.push(label("使用圣晶石", 0.5, 0.5));
    assert!(settlement_action(Screen::BattleResultBond, &spend, false).is_none());
}

#[test]
fn a_golden_apple_given_for_a_bond_level_does_not_stop_the_settlement() {
    use super::{settlement_action, SettlementAction};
    // Read from `battle_result_bond_level_up_cn.jpg`: another servant of the same
    // battle reaches level 5 after the one that waits for a 梦火.
    let page = [
        label("牵绊等级提升", 0.679, 0.215),
        label("与从者的牵绊加深了", 0.639, 0.478),
        label("牵绊等级", 0.556, 0.577),
        label("黄金果实1个", 0.612, 0.65),
        label("从者币（伊阿宋）×5获得", 0.679, 0.726),
        label("请点击游戏界面", 0.4996, 0.8958),
    ];
    let action = settlement_action(Screen::BattleResultBond, &page, true);
    assert_eq!(action.unwrap().0, SettlementAction::Upgrade);
    let frame = json!({"screen":"BattleResultBond", "rows": page});
    let mut taps = Vec::new();
    let step = run_settlement(vec![frame.clone(), frame], &mut taps, Duration::from_secs(35));
    assert!(step.is_ok(), "{step:?}");
    assert_eq!(taps, [Point::new(0.4996, 0.8958)]);
    // An offer to eat one still stops it, in front of that page or alone.
    for text in ["行动力回复", "消耗1个黄金果实", "使用黄金果实", "决定", "取消"] {
        let mut offer = page.to_vec();
        offer.push(label(text, 0.5, 0.4));
        assert!(settlement_action(Screen::BattleResultBond, &offer, true).is_none(), "{text}");
    }
    assert!(settlement_action(Screen::BattleResultBond, &page[3..], true).is_none());
}

#[test]
fn a_partly_read_result_page_is_not_taken_for_the_animation() {
    use std::cell::Cell;
    let frame = std::path::Path::new("frame.png");
    for (title, prompt, showing) in [
        ("", "", false),
        ("牵绊等级上限开放", "", true),
        ("等级上限开", "", true),
        ("", "请点击游戏界面", true),
    ] {
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Cell::new(0)));
        let mut cv = crate::screen::SidecarClient::scripted(move |request| {
            assert_eq!(request["cmd"], "ocr_region");
            let calls = calls.lock().unwrap();
            let text = if calls.replace(1) == 0 { title } else { prompt };
            Ok(serde_json::json!({"fragments": if text.is_empty() { vec![] } else {
                vec![serde_json::json!({"text": text, "ocrConfidence": 0.6,
                    "region": {"x": 0.4, "y": 0.2, "w": 0.2, "h": 0.05}})]
            }}))
        });
        assert_eq!(super::result_showing(&mut cv, frame).unwrap(), showing);
    }
}
