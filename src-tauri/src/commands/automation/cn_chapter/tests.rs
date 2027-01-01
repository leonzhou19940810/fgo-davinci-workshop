use super::readings::{
    banners_at_rest, fold_look_alikes, spot_label, Slide, SlideLook,
    listing_plaque, missed_label_area, resolve_free_card_title, ListingPlaque,
    archive_entry, archive_for, has_unread_archive, terminal_archive_entry, archive_number, banner_match, banner_point, canonical,
    chapter_matches, chapter_suffix, evaluate_banner_clear_status, is_bottom_right_map_hud,
    is_main_interlude_archive, is_map_hud_zone, map_geometry_trust, map_pan_swipe_endpoints,
    map_spots_confirm_chapter, pick_uncompleted_main_interlude_banner, resolve_unique_anchor,
    spot_point, spot_point_disambiguated, spot_tap_point, unique_label, validate_free_entry,
    world_header, BannerClearVerdict, ARCHIVE_MAIN_INTERLUDE,
};
use super::routing::{
    ChapterRoute, ListingAction, ListingRoute, ListingScroll, ListingScrollAction, MenuObservation,
    PanAction, PanPlanner, RouteAction,
};
use super::map_view::{read_chapter_header, verify_map_after_pan, OpenListingOutcome, MAP_BODY_AREA};
use super::{ChapterQuestObservation, NavError};
use crate::commands::quest_map::{ChapterMap, MapQuest, MapSpot};
use crate::screen::{NormRect, OcrFragment, Point, TerminalBannerBadge};
#[test]
fn free_entry_requires_fresh_zero_ap_and_unclaimed_crystal() {
    let mut view = ChapterQuestObservation {
        quest_id: 93040412,
        title: "幻想巡游".into(),
        spot: "千年城游乐园".into(),
        ap: Some(0),
        progress: Some(1),
        total: Some(3),
        reward_claimed: Some(false),
        first_clear_crystal: Some(true),
        evidence: String::new(),
    };
    assert!(validate_free_entry(&view).is_ok());
    view.ap = Some(22);
    assert!(validate_free_entry(&view).is_err());
    view.ap = None;
    assert!(validate_free_entry(&view).is_err());
    view.ap = Some(0);
    view.reward_claimed = Some(true);
    assert!(validate_free_entry(&view).is_err());
    view.reward_claimed = None;
    assert!(validate_free_entry(&view).is_err());
    view.reward_claimed = Some(false);
    view.first_clear_crystal = None;
    assert!(validate_free_entry(&view).is_err());
}
#[test]
fn catalog_spot_aliases_and_unknown_name_match_exactly_without_empty_fallback() {
    let names = vec!["？？？".into(), "千年城游乐园".into()];
    assert!(spot_point(&[fragment("千年城游乐园")], &names, &target_map()).is_some());
    assert!(spot_point(&[fragment("???")], &names, &target_map()).is_some());
    assert!(spot_point(&[fragment("！")], &names, &target_map()).is_none());
    assert!(spot_point(
        &[fragment("千年城游乐园"), fragment("???")],
        &names,
        &target_map()
    )
    .is_none());
}
#[test]
fn cjk_variant_spot_and_chapter_labels_match_simplified_catalog() {
    // Regression for LB6 Salisbury where PP-OCRv6 emits traditional `茲` (`索尔茲伯里`).
    assert!(spot_point(
        &[fragment("索尔茲伯里")],
        &["索尔兹伯里".into()],
        &target_map()
    )
    .is_some());
    assert!(spot_point(
        &[fragment("梅茲蒂特蘭")],
        &["梅兹蒂特兰".into()],
        &target_map()
    )
    .is_some());
    assert!(spot_point(&[fragment("天嶮山脈")], &["天崄山脉".into()], &target_map()).is_some());
    assert!(spot_point(
        &[fragment("特拉特拉烏基")],
        &["特拉特拉乌基".into()],
        &target_map()
    )
    .is_some());
    assert!(chapter_matches(
        &[fragment("妖精圓桌領域阿瓦隆·勒·菲")],
        "Lostbelt No.6",
        "Lostbelt No.6 妖精圆桌领域 阿瓦隆·勒·菲"
    ));
}
#[test]
fn recorded_oc3_terminal_uses_distinct_title_when_place_name_is_obscured() {
    #[derive(serde::Deserialize)]
    struct Replay {
        fragments: Vec<OcrFragment>,
    }
    let frame: Replay = serde_json::from_str(include_str!(
        "../fixtures/chapter-clear/oc3-terminal-ocr.json"
    ))
    .unwrap();
    let full = "奏章Ⅲ 新灵长后继战 原型肇始";
    assert_eq!(chapter_suffix("奏章Ⅲ", full), "原型肇始");
    assert!(frame
        .fragments
        .iter()
        .any(|f| f.text == "新灵长后继战" && f.ocr_confidence > 0.99));
    let point = banner_point(&frame.fragments, "奏章Ⅲ", full).unwrap();
    assert!(point.x > 0.5 && point.y < 0.3);
    assert!(banner_point(
        &frame.fragments,
        "奏章Ⅳ",
        "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯"
    )
    .is_none());
    assert!(banner_point(
        &[fragment("Ordeal Call I"), fragment("Ordeal Call III")],
        "奏章Ⅲ",
        full
    )
    .is_none());
    let mut duplicate = frame.fragments.clone();
    let mut other = duplicate
        .iter()
        .find(|f| f.text == "新灵长后继战")
        .unwrap()
        .clone();
    other.region.y = 0.6;
    duplicate.push(other);
    assert!(banner_point(&duplicate, "奏章Ⅲ", full).is_none());
}
#[test]
fn recorded_old_location_closes_once_before_locating_the_next_quest() {
    #[derive(serde::Deserialize)]
    struct Replay {
        header: Vec<OcrFragment>,
        buttons: Vec<OcrFragment>,
        locations: Vec<OcrFragment>,
    }
    let frame: Replay = serde_json::from_str(include_str!(
        "../fixtures/chapter-clear/listing-route-ocr.json"
    ))
    .unwrap();
    let mut map = target_map();
    map.war = "奏章Ⅲ".into();
    map.long_name = "奏章Ⅲ 新灵长后继战 原型肇始".into();
    map.spots = vec![MapSpot {
        id: 40442,
        name: "？？？".into(),
        aliases: vec!["千年城游乐园".into()],
        x: 0.,
        y: 0.,
        quests: vec![],
    }];
    let current = vec!["？？？".into(), "千年城游乐园".into()];
    let next = vec!["哈利法塔".into()];
    let mut route = ListingRoute::default();
    assert!(matches!(
        route
            .next(
                &frame.header,
                &frame.buttons,
                &frame.locations,
                &[],
                &map,
                &current
            )
            .unwrap(),
        ListingAction::Read
    ));
    assert!(matches!(
        route
            .next(
                &frame.header,
                &frame.buttons,
                &frame.locations,
                &[],
                &map,
                &next
            )
            .unwrap(),
        ListingAction::Close(_)
    ));
    assert!(matches!(
        route
            .next(
                &frame.header,
                &frame.buttons,
                &frame.locations,
                &[],
                &map,
                &next
            )
            .unwrap(),
        ListingAction::Wait
    ));
    assert!(matches!(
        route
            .next(&frame.header, &[fragment("返回")], &[], &[], &map, &next)
            .unwrap(),
        ListingAction::Map
    ));
    let mut unknown = ListingRoute::default();
    for _ in 0..2 {
        assert!(matches!(
            unknown.next(&frame.header, &frame.buttons, &[fragment("未识别地点")], &[], &map, &next),
            Ok(ListingAction::Wait)
        ));
    }
    assert!(matches!(
        unknown.next(&frame.header, &frame.buttons, &[], &[], &map, &next),
        Ok(ListingAction::Close(_))
    ));
    assert!(matches!(
        unknown.next(&frame.header, &[fragment("返回")], &[], &[], &map, &next),
        Ok(ListingAction::Map)
    ));
    assert!(unknown
        .next(
            &[fragment("另一章节")],
            &frame.buttons,
            &[],
            &[],
            &map,
            &next
        )
        .is_err());
    for _ in 0..2 {
        assert!(matches!(
            unknown.next(&frame.header, &frame.buttons, &[], &[], &map, &next),
            Ok(ListingAction::Wait)
        ));
    }
    assert!(unknown
        .next(&frame.header, &frame.buttons, &[], &[], &map, &next)
        .err()
        .unwrap()
        .contains("未能核对当前地点列表"));
}
#[test]
fn closing_an_old_listing_times_out_without_a_second_tap() {
    let mut map = target_map();
    map.spots = vec![MapSpot {
        id: 1,
        name: "旧地点".into(),
        aliases: vec![],
        x: 0.,
        y: 0.,
        quests: vec![],
    }];
    let header = vec![fragment("三位一体·梅塔特洛尼俄斯")];
    let buttons = vec![fragment("关闭")];
    let locations = vec![fragment("旧地点")];
    let names = vec!["新地点".into()];
    let mut route = ListingRoute::default();
    assert!(matches!(
        route
            .next(&header, &buttons, &locations, &[], &map, &names)
            .unwrap(),
        ListingAction::Close(_)
    ));
    for _ in 0..11 {
        assert!(matches!(
            route
                .next(&header, &buttons, &locations, &[], &map, &names)
                .unwrap(),
            ListingAction::Wait
        ));
    }
    assert!(route
        .next(&header, &buttons, &locations, &[], &map, &names)
        .is_err());
}
#[test]
fn recorded_bright_map_header_matches_official_place_and_retries_without_input() {
    #[derive(serde::Deserialize)]
    struct Replay {
        header: Vec<OcrFragment>,
        buttons: Vec<OcrFragment>,
    }
    let frame: Replay =
        serde_json::from_str(include_str!("../fixtures/chapter-clear/map-pan-ocr.json")).unwrap();
    let mut map = target_map();
    map.war = "奏章Ⅲ".into();
    map.long_name = "奏章Ⅲ 新灵长后继战 原型肇始".into();
    assert!(chapter_matches(&frame.header, &map.war, &map.long_name));
    assert!(!chapter_matches(
        &frame.header,
        "奏章Ⅳ",
        "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯"
    ));
    let mut attempts = 0;
    let mut rereads = 0;
    verify_map_after_pan(
        &map,
        &[],
        || {
            attempts += 1;
            Ok((
                if attempts == 1 {
                    vec![]
                } else {
                    frame.header.clone()
                },
                frame.buttons.clone(),
                None,
            ))
        },
        || {
            rereads += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!((attempts, rereads), (2, 1));
    attempts = 0;
    rereads = 0;
    let error = verify_map_after_pan(
        &map,
        &[],
        || {
            attempts += 1;
            Ok((vec![], frame.buttons.clone(), None))
        },
        || {
            rereads += 1;
            Ok(())
        },
    )
    .unwrap_err();
    assert_eq!((attempts, rereads), (3, 2));
    assert!(error.contains("未能读清"));
    assert!(!error.contains("已变化"));
}
#[test]
fn recorded_closed_map_is_confirmed_by_independent_narrow_header_read() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Replay {
        header: Vec<OcrFragment>,
        header_right: Vec<OcrFragment>,
        buttons: Vec<OcrFragment>,
    }
    let frame: Replay = serde_json::from_str(include_str!(
        "../fixtures/chapter-clear/closed-map-header-ocr.json"
    ))
    .unwrap();
    let mut map = target_map();
    map.war = "奏章Ⅲ".into();
    map.long_name = "奏章Ⅲ 新灵长后继战 原型肇始".into();
    assert!(!chapter_matches(&frame.header, &map.war, &map.long_name));
    let mut reads = 0;
    let header = read_chapter_header(&map, |area| {
        reads += 1;
        Ok(if area[0] == 0.47 {
            frame.header.clone()
        } else {
            frame.header_right.clone()
        })
    })
    .unwrap();
    assert_eq!(reads, 2);
    assert!(chapter_matches(&header, &map.war, &map.long_name));
    let mut route = ListingRoute {
        closing: true,
        ..Default::default()
    };
    assert!(matches!(
        route
            .next(&header, &frame.buttons, &[], &[], &map, &[])
            .unwrap(),
        ListingAction::Map
    ));
    // Still unreadable after retries: the return button proves it did close.
    let mut unknown = ListingRoute {
        closing: true,
        ..Default::default()
    };
    for _ in 0..11 {
        assert!(matches!(
            unknown
                .next(&frame.header, &frame.buttons, &[], &[], &map, &[])
                .unwrap(),
            ListingAction::Wait
        ));
    }
    assert!(unknown
        .next(&frame.header, &frame.buttons, &[], &[], &map, &[])
        .err()
        .unwrap()
        .contains("已回到地图"));
    // Fragments from different OCR regions must never be joined into a title.
    let fragments = read_chapter_header(&map, |area| {
        Ok(vec![fragment(if area[0] == 0.47 {
            "原型"
        } else {
            "肇始"
        })])
    })
    .unwrap();
    assert!(!chapter_matches(&fragments, &map.war, &map.long_name));
}
fn fragment(text: &str) -> OcrFragment {
    OcrFragment {
        text: text.into(),
        ocr_confidence: 0.99,
        region: NormRect {
            x: 0.5,
            y: 0.3,
            w: 0.1,
            h: 0.05,
        },
    }
}
fn target_map() -> ChapterMap {
    ChapterMap {
        war: "奏章Ⅳ".into(),
        long_name: "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯".into(),
        image: None,
        width: 1920,
        height: 1080,
        spots: vec![],
    }
}
fn observation(header: &str, button: &str, banners: &[&str], terminal: bool) -> MenuObservation {
    MenuObservation {
        header: vec![fragment(header)],
        buttons: vec![fragment(button)],
        banners: banners.iter().map(|s| fragment(s)).collect(),
        menu: true,
        menu_score: 0.,
        terminal,
        map_spots_confirmed: false,
        terminal_badges: None,
    }
}
#[test]
fn recorded_main_record_one_opens_third_singularity() {
    #[derive(serde::Deserialize)]
    struct Replay {
        frame: String,
        area: String,
        fragments: Vec<OcrFragment>,
    }
    let frames: Vec<Replay> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/chapter-navigation/old-ocr.json"
    ))
    .unwrap();
    let rows = |frame: &str, area: &str| {
        frames
            .iter()
            .find(|r| r.frame == frame && r.area == area)
            .unwrap()
            .fragments
            .clone()
    };
    let mut map = target_map();
    map.war = "第三特异点".into();
    map.long_name = "第三特异点 封锁终局四海 俄刻阿诺斯".into();
    let view = |frame: &str| MenuObservation {
        header: rows(frame, "header"),
        buttons: rows(frame, "back"),
        banners: rows(frame, "banners"),
        terminal: frame == "terminal-old",
        menu: true,
        menu_score: 0.,
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    let mut route = ChapterRoute::default();
    assert!(matches!(
        route.next(&view("terminal-old"), &map, &[]).unwrap(),
        RouteAction::Tap(_)
    ));
    assert!(matches!(
        route.next(&view("old-world"), &map, &[]).unwrap(),
        RouteAction::Scroll { upward: false }
    ));
    assert!(matches!(
        route.next(&view("old-chapters"), &map, &[]).unwrap(),
        RouteAction::Tap(_)
    ));
    assert!(matches!(
        route.next(&view("old-map"), &map, &[]).unwrap(),
        RouteAction::Arrived
    ));
    let first = archive_entry(&rows("terminal-old", "banners"), "1").unwrap();
    let remnants = archive_entry(&rows("terminal-old", "banners"), "1.5").unwrap();
    assert!(first.y > remnants.y);
}

fn oc2_target() -> ChapterMap {
    ChapterMap {
        war: "奏章Ⅱ".into(),
        long_name: "奏章Ⅱ 不可逆废弃孔 伊底".into(),
        ..target_map()
    }
}

#[test]
fn ordeal_oc1_drawer_arrives_or_exits_with_noisy_or_missing_numeral() {
    let oc1 = ChapterMap {
        war: "奏章Ⅰ".into(),
        long_name: "奏章Ⅰ 虚数罗针内界 平面之月".into(),
        ..target_map()
    };
    let oc2 = oc2_target();
    let headers = [(oc1.war.clone(), oc1.long_name.clone())];
    // Feishu #64 / #65, primary header crop with the quest drawer open.
    let mut view = observation("", "关闭", &[], false);
    view.header = [
        ("虚数罗针内界", 0.9983),
        ("平面", 1.0),
        ("之月", 0.9994),
        ("Ordeal", 0.9999),
        ("Call", 1.0),
        ("1I", 0.71),
    ]
    .into_iter()
    .map(|(text, ocr_confidence)| OcrFragment {
        ocr_confidence,
        ..fragment(text)
    })
    .collect();
    for len in [6, 5] {
        view.header.truncate(len);
        view.buttons = vec![fragment("关闭")];
        assert!(!world_header(&view.header));
        assert!(matches!(
            ChapterRoute::default().next_typed(&view, &oc1, &headers),
            Ok(RouteAction::Arrived)
        ));
        let mut route = ChapterRoute::default();
        for label in ["关闭", "返回"] {
            view.buttons = vec![fragment(label)];
            view.buttons[0].region.x = 0.01;
            assert!(matches!(
                route.next_typed(&view, &oc2, &headers),
                Ok(RouteAction::Tap(p)) if p.x < 0.15
            ));
        }
    }
}

#[test]
fn ordeal_weak_oc1_title_vetoes_world_without_confirming_arrival() {
    let mut view = observation("", "关闭", &[], false);
    view.buttons[0].region.x = 0.01;
    view.header = [
        ("虚数罗针内界", 0.89),
        ("平面", 1.00),
        ("之月", 0.89),
        ("Ordeal", 0.9999),
        ("Call", 1.00),
    ]
    .into_iter()
    .map(|(text, ocr_confidence)| OcrFragment {
        ocr_confidence,
        ..fragment(text)
    })
    .collect();
    let oc1 = (
        "奏章Ⅰ".to_string(),
        "奏章Ⅰ 虚数罗针内界 平面之月".to_string(),
    );
    assert!(!chapter_matches(&view.header, &oc1.0, &oc1.1));
    assert!(!world_header(&view.header));
    assert!(matches!(
        ChapterRoute::default().next_typed(&view, &oc2_target(), &[oc1]),
        Ok(RouteAction::Tap(p)) if Some(p) == unique_label(&view.buttons, "关闭")
    ));
}

#[test]
fn ordeal_split_titles_veto_world_at_relaxed_confidence_without_a_numeral() {
    let scored = |text: &str, ocr_confidence| OcrFragment {
        ocr_confidence,
        ..fragment(text)
    };
    for (left, right) in [
        ("虚数", "罗针"),
        ("平面", "之月"),
        ("不可逆", "废弃孔"),
        ("伊", "底"),
        ("新灵长", "后继战"),
        ("原型", "肇始"),
        ("人类裁决", "法庭"),
        ("三位", "一体"),
        ("梅塔特", "洛尼俄斯"),
        ("奏", "章"),
    ] {
        for (a, b) in [(0.50, 0.89), (0.99, 0.50), (0.89, 1.0)] {
            assert!(
                !world_header(&[scored(left, a), scored(right, b), fragment("Ordeal Call")]),
                "{left} ({a}) {right} ({b})"
            );
        }
    }
    // A weak intervening fragment must not hide a title in the high-confidence read.
    assert!(!world_header(&[
        fragment("平面"),
        scored("X", 0.55),
        fragment("之月"),
        fragment("Ordeal Call"),
    ]));
    assert!(world_header(&[
        scored("平面之月", 0.49),
        fragment("Ordeal Call")
    ]));
    for name in ["白纸化地球", "日本", "南美", "北美", "欧亚", "南极"] {
        assert!(
            world_header(&[fragment(name), fragment("Ordeal Call")]),
            "{name}"
        );
    }
}

#[test]
fn ordeal_catalog_match_takes_priority_even_with_only_a_clipped_chapter_suffix() {
    let oc4 = target_map();
    let headers = [(oc4.war.clone(), oc4.long_name.clone())];
    // Only the six-character catalog suffix survives, without the full title or numeral.
    let view = observation("塔特洛尼俄斯 Ordeal Call", "关闭", &[], false);
    assert!(matches!(
        ChapterRoute::default().next_typed(&view, &oc4, &[]),
        Ok(RouteAction::Arrived)
    ));
    assert!(matches!(
        ChapterRoute::default().next_typed(&view, &oc2_target(), &headers),
        Ok(RouteAction::Tap(_))
    ));
}

#[test]
fn ordeal_world_rejects_numbered_or_titled_chapters_independently() {
    for mark in [
        "1I", "I", "II", "III", "IV", "V", "1", "2", "3", "4", "Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ", "l", "|",
    ] {
        let mut noisy = fragment(mark);
        noisy.ocr_confidence = 0.50;
        assert!(
            !world_header(&[fragment("Ordeal Call"), noisy.clone()]),
            "{mark}"
        );
        assert!(
            !world_header(&[fragment("Ordeal"), noisy, fragment("Call")]),
            "{mark}"
        );
        assert!(
            !world_header(&[fragment(&format!("Ordeal Call{mark}"))]),
            "{mark}"
        );
    }
    for title in [
        "虚数罗针",
        "平面之月",
        "不可逆废弃孔",
        "伊底",
        "新灵长后继战",
        "原型肇始",
        "人类裁决法庭",
        "三位一体",
        "梅塔特洛尼俄斯",
        "奏章",
    ] {
        assert!(
            !world_header(&[fragment(title), fragment("Ordeal Call")]),
            "{title}"
        );
    }
    let mut weak_call = fragment("Call");
    weak_call.ocr_confidence = 0.89;
    assert!(!world_header(&[fragment("Ordeal"), weak_call]));
}

#[test]
fn ordeal_named_region_and_globe_keep_separate_click_guards() {
    let map = oc2_target();
    let mut route = ChapterRoute::default();
    for (name, button, banner, back) in [
        ("南美", "返回", "平面之月", true),
        ("白纸化地球", "管理室", "不可逆废弃孔", false),
        ("日本", "返回", "不可逆废弃孔", false),
    ] {
        let mut view = observation(name, button, &[banner], false);
        view.header.push(fragment("Ordeal Call"));
        view.buttons[0].region.x = 0.01;
        assert!(world_header(&view.header));
        assert!(matches!(
            route.next_typed(&view, &map, &[]),
            Ok(RouteAction::Tap(p)) if (p.x < 0.15) == back
        ));
        assert!(matches!(
            route.next_typed(&view, &map, &[]),
            Ok(RouteAction::Wait)
        ));
    }
}

#[test]
fn ordeal_region_back_to_globe_immediately_opens_oc2_and_reaches_map() {
    let map = oc2_target();
    let mut route = ChapterRoute::default();
    let mut egypt = observation("Ordeal Call", "返回", &["平面之月"], false);
    egypt.buttons[0].region.x = 0.01;
    let globe = observation("Ordeal Call", "管理室", &["不可逆废弃孔"], false);
    let mut japan = observation("Ordeal Call", "返回", &["伊底"], false);
    japan.buttons[0].region.x = 0.01;
    assert!(matches!(route.next(&egypt, &map, &[]).unwrap(), RouteAction::Tap(p) if p.x < 0.15));
    assert!(matches!(
        route.next(&egypt, &map, &[]).unwrap(),
        RouteAction::Wait
    ));
    for frame in [&globe, &japan] {
        assert!(matches!(route.next(frame, &map, &[]).unwrap(), RouteAction::Tap(p) if p.x >= 0.5));
    }
    let arrived = observation("奏章Ⅱ 不可逆废弃孔 伊底", "返回", &[], false);
    assert!(matches!(
        route.next(&arrived, &map, &[]).unwrap(),
        RouteAction::Arrived
    ));
}

#[test]
fn ordeal_transition_frames_preserve_region_scroll_and_globe_click_guards() {
    let map = oc2_target();
    let mut region = observation("Ordeal Call", "返回", &["appendix"], false);
    region.buttons[0].region.x = 0.01;
    let globe = observation("Ordeal Call", "管理室", &["不可逆废弃孔"], false);
    for buttons in [vec![], vec![fragment("返回"), fragment("管理室")]] {
        let mut transition = observation("Ordeal Call", "", &["不可逆废弃孔"], false);
        transition.buttons = buttons;
        let mut route = ChapterRoute::default();
        assert!(matches!(
            route.next(&region, &map, &[]).unwrap(),
            RouteAction::Scroll { upward: true }
        ));
        assert!(matches!(
            route.next(&transition, &map, &[]).unwrap(),
            RouteAction::Wait
        ));
        assert!(
            matches!(route.next(&region, &map, &[]).unwrap(), RouteAction::Tap(p) if p.x < 0.15)
        );
        assert!(matches!(
            route.next(&globe, &map, &[]).unwrap(),
            RouteAction::Tap(_)
        ));
        assert!(matches!(
            route.next(&transition, &map, &[]).unwrap(),
            RouteAction::Wait
        ));
        assert!(matches!(
            route.next(&globe, &map, &[]).unwrap(),
            RouteAction::Wait
        ));
        for _ in 0..7 {
            assert!(matches!(
                route.next(&transition, &map, &[]).unwrap(),
                RouteAction::Wait
            ));
        }
        assert!(matches!(
            route.next_typed(&transition, &map, &[]),
            Err(NavError::Uncertain(_))
        ));
    }
}

#[test]
fn ordeal_empty_hud_frames_preserve_click_and_recenter_guards_and_share_wait_cap() {
    let map = oc2_target();
    let mut region = observation("Ordeal Call", "返回", &["appendix"], false);
    region.buttons[0].region.x = 0.01;
    let globe = observation("Ordeal Call", "管理室", &["不可逆废弃孔"], false);
    let empty_hud = MenuObservation {
        header: vec![],
        buttons: vec![],
        banners: vec![],
        menu: true,
        menu_score: 0.,
        terminal: false,
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    let mut missing_control = observation("Ordeal Call", "", &["不可逆废弃孔"], false);
    missing_control.buttons.clear();

    // Region scroll -> empty HUD -> region must NOT scroll a second time; taps 返回 once.
    // Region tap 返回 -> empty HUD -> region must wait instead of double-tapping 返回.
    let mut route = ChapterRoute::default();
    assert!(matches!(
        route.next(&region, &map, &[]).unwrap(),
        RouteAction::Scroll { upward: true }
    ));
    assert!(matches!(
        route.next(&empty_hud, &map, &[]).unwrap(),
        RouteAction::Wait
    ));
    assert!(
        matches!(route.next(&region, &map, &[]).unwrap(), RouteAction::Tap(p) if p.x < 0.15)
    );
    assert!(matches!(
        route.next(&empty_hud, &map, &[]).unwrap(),
        RouteAction::Wait
    ));
    assert!(matches!(
        route.next(&region, &map, &[]).unwrap(),
        RouteAction::Wait
    ));

    // Globe tap target -> empty HUD -> globe must wait instead of double-tapping target.
    assert!(matches!(
        route.next(&globe, &map, &[]).unwrap(),
        RouteAction::Tap(_)
    ));
    assert!(matches!(
        route.next(&empty_hud, &map, &[]).unwrap(),
        RouteAction::Wait
    ));
    assert!(matches!(
        route.next(&globe, &map, &[]).unwrap(),
        RouteAction::Wait
    ));

    // Alternating Ordeal Call missing-control frames and empty-HUD frames share one
    // 8-frame cap and fail closed on the 8th consecutive unsettled frame.
    let alternating = [&missing_control, &empty_hud];
    for i in 0..7 {
        assert!(matches!(
            route.next_typed(alternating[i % 2], &map, &[]),
            Ok(RouteAction::Wait)
        ));
    }
    assert!(matches!(
        route.next_typed(alternating[7 % 2], &map, &[]),
        Err(NavError::Uncertain(_))
    ));
}

#[test]
fn ordeal_region_rechecks_clipped_banner_once_and_never_taps_appendix() {
    let map = oc2_target();
    for labels in [
        vec!["-完成-", "appendix"],
        vec!["完成"],
        vec!["Appendix 伊底"],
    ] {
        let mut route = ChapterRoute::default();
        let mut clipped = observation("Ordeal Call", "返回", &labels, false);
        clipped.buttons[0].region.x = 0.01;
        clipped.banners[0].region.y = 0.15;
        assert!(matches!(
            route.next(&clipped, &map, &[]).unwrap(),
            RouteAction::Scroll { upward: true }
        ));
        assert!(
            matches!(route.next(&clipped, &map, &[]).unwrap(), RouteAction::Tap(p) if p.x < 0.15)
        );
        assert!(matches!(
            route.next(&clipped, &map, &[]).unwrap(),
            RouteAction::Wait
        ));

        let globe = observation("Ordeal Call", "管理室", &["不可逆废弃孔"], false);
        assert!(matches!(
            route.next(&globe, &map, &[]).unwrap(),
            RouteAction::Tap(_)
        ));
        assert!(matches!(
            route.next(&clipped, &map, &[]).unwrap(),
            RouteAction::Scroll { upward: true }
        ));
        let mut visible = observation("Ordeal Call", "返回", &["不可逆废弃孔", "appendix"], false);
        visible.buttons[0].region.x = 0.01;
        visible.banners[1].region.y = 0.6;
        assert!(
            matches!(route.next(&visible, &map, &[]).unwrap(), RouteAction::Tap(p) if p.x >= 0.5 && p.y < 0.4)
        );
    }
}

#[test]
fn navigates_from_another_chapter_through_terminal_and_world_map() {
    let map = target_map();
    let headers = vec![("奏章Ⅲ".into(), "奏章Ⅲ 新灵长后继战".into())];
    let mut route = ChapterRoute::default();
    let sequence = [
        observation("新灵长后继战", "关闭", &[], false),
        observation("新灵长后继战", "返回", &[], false),
        observation("Ordeal Call", "返回", &["新灵长后继战"], false),
        observation("终端", "通知", &["三位一体·梅塔特洛尼俄斯"], true),
        observation("Ordeal Call", "返回", &["三位一体·梅塔特洛尼俄斯"], false),
    ];
    for frame in sequence {
        assert!(matches!(
            route.next(&frame, &map, &headers).unwrap(),
            RouteAction::Tap(_)
        ));
        // During transitions the old frame must not trigger a second tap.
        assert!(matches!(
            route.next(&frame, &map, &headers).unwrap(),
            RouteAction::Wait
        ));
    }
    assert!(matches!(
        route
            .next(
                &observation("三位一体·梅塔特洛尼俄斯", "返回", &[], false),
                &map,
                &headers
            )
            .unwrap(),
        RouteAction::Arrived
    ));
}
#[test]
fn searches_both_terminal_directions_and_stops_for_unavailable_chapter() {
    let map = target_map();
    let frame = observation("终端", "通知", &["迦勒底之门"], true);
    let mut route = ChapterRoute::default();
    assert!(matches!(
        route.next(&frame, &map, &[]).unwrap(),
        RouteAction::Scroll { upward: false }
    ));
    assert!(matches!(
        route.next(&frame, &map, &[]).unwrap(),
        RouteAction::Scroll { upward: true }
    ));
    assert!(route.next(&frame, &map, &[]).is_err());
    // A screen without the fixed top-left 关闭/返回/管理室 button must never be clicked blindly.
    assert!(ChapterRoute::default()
        .next(&observation("战斗", "菜单", &[], false), &map, &[])
        .is_err());
    // Any non-terminal menu screen with the fixed top-left 关闭/返回 button safely steps back.
    assert!(matches!(
        ChapterRoute::default()
            .next(&observation("迦勒底之门", "关闭", &[], false), &map, &[])
            .unwrap(),
        RouteAction::Tap(_)
    ));
}
#[test]
fn chapter_transition_timeout_never_repeats_the_entry_tap() {
    let map = target_map();
    let frame = observation("终端", "通知", &["三位一体·梅塔特洛尼俄斯"], true);
    let mut route = ChapterRoute::default();
    assert!(matches!(
        route.next(&frame, &map, &[]).unwrap(),
        RouteAction::Tap(_)
    ));
    for _ in 0..7 {
        assert!(matches!(
            route.next(&frame, &map, &[]).unwrap(),
            RouteAction::Wait
        ));
    }
    assert!(route.next(&frame, &map, &[]).is_err());
}

#[test]
fn recorded_terminal_and_ordeal_map_route_to_same_chapter() {
    #[derive(serde::Deserialize)]
    struct Replay {
        frame: String,
        area: String,
        fragments: Vec<OcrFragment>,
    }
    let frames: Vec<Replay> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/chapter-navigation/ocr.json"
    ))
    .unwrap();
    let rows = |frame: &str, area: &str| {
        &frames
            .iter()
            .find(|r| r.frame == frame && r.area == area)
            .unwrap()
            .fragments
    };
    let war = "奏章Ⅳ";
    let full = "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯";
    for frame in ["terminal-before-map", "chapter-map"] {
        let point = banner_point(rows(frame, "banners"), war, full).unwrap();
        assert!(point.x > 0.5 && point.y < 0.845);
        assert!(banner_point(
            rows(frame, "banners"),
            "奏章Ⅲ",
            "奏章Ⅲ 新灵长后继战 Archetype Inception"
        )
        .is_none());
    }
    assert!(world_header(rows("chapter-map", "header")));
    assert!(!world_header(rows("chapter-inside", "header")));
    assert!(chapter_matches(rows("chapter-inside", "header"), war, full));
    assert!(!chapter_matches(
        rows("terminal-before-map", "header"),
        war,
        full
    ));
}

#[test]
fn banner_candidates_reject_partial_and_duplicate_chapters() {
    let mut a = fragment("三位一体·梅塔特洛尼俄斯");
    let mut b = a.clone();
    b.region.y = 0.6;
    let full = "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯";
    assert!(banner_point(&[a.clone(), b], "奏章Ⅳ", full).is_none());
    a.region.y = 0.83;
    assert!(banner_point(&[a], "奏章Ⅳ", full).is_none());
    assert!(banner_point(&[fragment("Ordeal Call IV")], "奏章Ⅳ", full).is_none());
}

#[test]
fn requires_chapter_identity_and_one_exact_location() {
    let header = [fragment("人类裁决法庭"), fragment("梅塔特洛尼俄斯")];
    assert!(chapter_matches(
        &header,
        "奏章Ⅳ",
        "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯"
    ));
    assert!(!chapter_matches(&header, "奏章Ⅲ", "奏章Ⅲ 新灵长后继战"));
    assert!(unique_label(&[fragment("暴食区"), fragment("暴食圈的要塞")], "暴食区").is_some());
    assert!(unique_label(&[fragment("暴食区"), fragment("暴食区")], "暴食区").is_none());
}

#[test]
fn seraph_main_interlude_routes_to_main_interlude_archive_not_part_1_5() {
    assert_eq!(
        archive_for("亚种特异点", "深海电脑乐土 SE.RA.PH"),
        Some(ARCHIVE_MAIN_INTERLUDE)
    );
    assert_eq!(
        archive_for("圣诞节2018", "圣诞节2018"),
        Some(ARCHIVE_MAIN_INTERLUDE)
    );
    assert_eq!(
        archive_for("非灵长生存圈 通古斯卡·圣域", "非灵长生存圈 通古斯卡·圣域"),
        Some(ARCHIVE_MAIN_INTERLUDE)
    );
    assert_eq!(
        archive_for("幸福累计都市 迪拜", "幸福累计都市 迪拜"),
        Some(ARCHIVE_MAIN_INTERLUDE)
    );
    assert_eq!(
        archive_for("亚种特异点Ⅰ", "恶性隔绝魔境 新宿"),
        Some("1.5")
    );
    assert_eq!(
        archive_for("第一特异点", "邪龙百年战争 奥尔良"),
        Some("1")
    );
}

#[test]
fn main_interlude_same_war_and_long_name_matches_split_headers_and_banners() {
    let tunguska = "非灵长生存圈 通古斯卡·圣域";
    assert_eq!(chapter_suffix(tunguska, tunguska), "通古斯卡圣域");
    assert!(chapter_matches(&[fragment("通古斯卡·圣域")], tunguska, tunguska));
    assert!(banner_point(&[fragment("非灵长生存圈")], tunguska, tunguska).is_some());
    assert!(banner_point(&[fragment("通古斯卡·圣域")], tunguska, tunguska).is_some());

    let dubai = "幸福累计都市 迪拜";
    assert_eq!(chapter_suffix(dubai, dubai), "迪拜");
    assert!(chapter_matches(&[fragment("幸福累计都市 迪拜")], dubai, dubai));
    assert!(banner_point(&[fragment("幸福累计都市")], dubai, dubai).is_some());
    assert!(banner_point(&[fragment("迪拜")], dubai, dubai).is_some());

    // ASCII-only identical titles must never match a partial number suffix like "No5".
    assert_eq!(chapter_suffix("Lostbelt No.5", "Lostbelt No.5"), "");
    assert!(banner_point(&[fragment("No.5")], "Lostbelt No.5", "Lostbelt No.5").is_none());
}

#[test]
fn event_reward_terminal_without_terminal_title_still_recognized_as_terminal() {
    let notice = fragment("通知");
    let back = fragment("返回");
    assert!(super::runtime::is_cn_terminal(false, true, std::slice::from_ref(&notice)));
    assert!(!super::runtime::is_cn_terminal(false, true, &[back]));
    assert!(!super::runtime::is_cn_terminal(false, false, &[notice]));
    assert!(super::runtime::is_cn_terminal(true, false, &[]));
}

#[test]
fn map_spot_tap_targets_icon_above_plaque_and_stays_below_top_header() {
    // OC3 Burj Khalifa (哈利法塔, y=0.525) sits directly above Fountain Plaza
    // (喷泉广场, y=0.666); tapping 0.075 above the plaque lands on the tower
    // icon (~0.450), clear of the lower spot's icon/badge hitbox (~0.52..0.64).
    let burj = super::readings::spot_tap_point(crate::screen::Point::new(0.500, 0.525));
    assert!((burj.x - 0.500).abs() < 1e-6);
    assert!((burj.y - 0.450).abs() < 1e-6);

    // Top-edge labels clamp cleanly below the 0.115 top bar / back button.
    let top_edge = super::readings::spot_tap_point(crate::screen::Point::new(0.30, 0.14));
    assert!((top_edge.y - 0.12).abs() < 1e-6);
}

fn oc3_sample_map() -> ChapterMap {
    let spot = |id: u32, name: &str, aliases: &[&str]| MapSpot {
        id,
        name: name.into(),
        aliases: aliases.iter().map(|s| (*s).into()).collect(),
        x: 0.,
        y: 0.,
        quests: vec![],
    };
    ChapterMap {
        war: "奏章Ⅲ".into(),
        long_name: "奏章Ⅲ 新灵长后继战 原型肇始".into(),
        image: None,
        width: 1920,
        height: 1080,
        spots: vec![
            spot(40442, "？？？", &["千年城游乐园"]),
            spot(40443, "哈利法塔", &[]),
            spot(40444, "商务区", &[]),
            spot(40445, "喷泉广场", &[]),
            spot(40446, "市中心", &[]),
            spot(40447, "高扬购物中心", &[]),
        ],
    }
}

#[test]
fn washed_headers_accept_distinctive_subtitles_but_exclude_shared_prefixes_and_siblings() {
    for (war, title, visible) in [
        (
            "Lostbelt No.3",
            "Lostbelt No.3\n人智统合真国 SIN",
            "人智统合真国",
        ),
        ("奏章Ⅱ", "奏章Ⅱ 不可逆废弃孔 伊底", "不可逆废弃孔"),
    ] {
        assert!(chapter_matches(&[fragment(visible)], war, title));
    }
    for title in ["冠位戴冠战 弓兵", "冠位戴冠战 魔术师", "永久常夏祭坛 夏日"]
    {
        let prefix = title.split_whitespace().next().unwrap();
        assert!(!chapter_matches(&[fragment(prefix)], title, title));
        assert!(!chapter_matches(&[fragment(prefix)], prefix, title));
    }
    let both = [fragment("神代巨神海洋"), fragment("星间都市山脉")];
    for title in ["神代巨神海洋 亚特兰蒂斯", "星间都市山脉 奥林波斯"] {
        assert!(!chapter_matches(&both, "Lostbelt No.5", title));
    }
}

#[test]
fn short_and_split_names_confirm_the_map_and_locate_the_label_center() {
    let mut map = oc3_sample_map();
    map.spots.truncate(2);
    let at = |text, x, y, confidence| OcrFragment {
        region: NormRect {
            x,
            y,
            w: 0.08,
            h: 0.04,
        },
        ocr_confidence: confidence,
        ..fragment(text)
    };
    let check = |map: &ChapterMap, rows: &[OcrFragment], name: &str, expected: Point| {
        let names = [name.to_owned()];
        for point in [
            spot_point(rows, &names, map),
            spot_point_disambiguated(rows, &names, (0., 0.), map, (960., 540.)),
        ] {
            let point = point.unwrap();
            assert!((point.x - expected.x).abs() < 1e-6 && (point.y - expected.y).abs() < 1e-6);
        }
    };
    map.spots[0].aliases.clear();
    map.spots[1].name = "邻村".into();
    for name in ["咸阳", "锚点"] {
        map.spots[0].name = name.into();
        let rows = [at(name, 0.3, 0.4, 0.85), at("邻村", 0.6, 0.2, 0.84)];
        assert!(map_spots_confirm_chapter(&rows, &map.spots, &[]));
        check(&map, &rows, name, Point::new(0.34, 0.42));
    }
    map.spots[0].name = "雅嘎·瑟乔夫卡".into();
    map.spots[1].name = "风穴冰窟".into();
    let rows = [
        at("瑟乔夫卡", 0.40, 0.41, 0.93),
        at("雅嘎", 0.30, 0.40, 0.85),
        at("风穴冰窟", 0.60, 0.20, 0.97),
    ];
    assert!(!map_spots_confirm_chapter(&rows[..2], &map.spots, &[]));
    assert!(map_spots_confirm_chapter(&rows, &map.spots, &[]));
    check(&map, &rows, "雅嘎·瑟乔夫卡", Point::new(0.39, 0.425));
}

fn map_part(text: &str, x: f64, y: f64) -> OcrFragment {
    OcrFragment {
        region: NormRect {
            x,
            y,
            w: 0.08,
            h: 0.04,
        },
        ..fragment(text)
    }
}

#[test]
fn shared_dubai_spots_need_a_distinctive_oc3_label_before_navigation() {
    use super::readings::{map_identity, ChapterCatalog, MapIdentity};
    let mut oc3 = oc3_sample_map();
    oc3.spots[1].name = "马里昂酒店".into();
    let mut dubai = oc3.clone();
    dubai.war = "幸福累计都市".into();
    dubai.long_name = "幸福累计都市·迪拜".into();
    dubai.spots.remove(0);
    let catalog = ChapterCatalog::new(&[oc3.clone(), dubai], &oc3);
    let others = &catalog.competitors;
    let mut rows = vec![
        map_part("市中心", 0.1, 0.3),
        map_part("马里昂", 0.3, 0.6),
        map_part("酒店", 0.4, 0.6),
    ];
    assert!(matches!(
        map_identity(&rows, &oc3.spots, others),
        MapIdentity::Shared
    ));
    assert!(!map_spots_confirm_chapter(&rows, &oc3.spots, others));
    let mut route = ListingRoute {
        competitors: others,
        ..Default::default()
    };
    assert!(route
        .next(&[], &[fragment("返回")], &[], &rows, &oc3, &[])
        .is_err());
    let mut waits = 0;
    assert!(verify_map_after_pan(
        &oc3,
        others,
        || Ok((vec![], vec![fragment("返回")], Some(rows.clone()))),
        || {
            waits += 1;
            Ok(())
        },
    )
    .is_err());
    assert_eq!(waits, 2);
    rows.push(map_part("千年城游乐园", 0.5, 0.2));
    assert!(map_spots_confirm_chapter(&rows, &oc3.spots, others));
    assert!(matches!(
        route.next(&[], &[fragment("返回")], &[], &rows, &oc3, &[]),
        Ok(ListingAction::Map)
    ));
}

fn lb7_cornfield() -> (ChapterMap, [OcrFragment; 2]) {
    let mut map = target_map();
    map.war = "Lostbelt No.7".into();
    map.long_name = "Lostbelt No.7 黄金树海纪行 纳维·米克特兰".into();
    map.spots = ["玉米地", "烤玉米地"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| MapSpot {
            id: i as u32 + 1,
            name: name.into(),
            aliases: vec![],
            x: 0.,
            y: 0.,
            quests: vec![],
        })
        .collect();
    (
        map,
        [map_part("玉米地", 0.4, 0.4), map_part("烤", 0.3, 0.4)],
    )
}

#[test]
fn split_lb7_map_prefers_the_longer_name_over_its_whole_suffix() {
    let (map, rows) = lb7_cornfield();
    for name in ["玉米地", "烤玉米地"] {
        let names = [name.to_owned()];
        for point in [
            spot_point(&rows, &names, &map),
            spot_point_disambiguated(&rows, &names, (0., 0.), &map, (960., 540.)),
        ] {
            if name == "玉米地" {
                assert!(point.is_none());
            } else {
                let point = point.unwrap();
                assert!((point.x - 0.39).abs() < 1e-6 && (point.y - 0.42).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn split_lb7_drawer_does_not_match_a_shorter_target() {
    use super::readings::{listing_plaque, ListingPlaque};
    let (map, rows) = lb7_cornfield();
    let names = ["玉米地".into()];
    assert_eq!(
        listing_plaque(&rows, &map, &names),
        ListingPlaque::Unique(false)
    );
    assert!(matches!(
        ListingRoute::default().next(
            &[fragment("黄金树海纪行")],
            &[fragment("关闭")],
            &rows,
            &[],
            &map,
            &names
        ),
        Ok(ListingAction::Close(_))
    ));
}

#[test]
fn split_lb7_post_tap_verification_reports_the_wrong_spot() {
    let (map, rows) = lb7_cornfield();
    let close = Point::new(0.06, 0.04);
    assert_eq!(
        super::map_view::verify_open_listing(
            &map,
            "玉米地",
            &["玉米地".into()],
            |_| Ok(Some((close, rows.to_vec()))),
            || panic!("wrong spot was confirmed"),
        )
        .unwrap(),
        OpenListingOutcome::WrongSpot(close)
    );
}

#[test]
fn longer_prefix_extensions_win_but_equal_overlapping_names_are_ambiguous() {
    use super::readings::{listing_plaque, ListingPlaque};
    let (mut map, _) = lb7_cornfield();
    let names = ["玉米地".into()];
    map.spots[1].name = "玉米地村".into();
    let rows = [map_part("玉米地", 0.2, 0.3), map_part("村", 0.3, 0.3)];
    assert_eq!(
        listing_plaque(&rows, &map, &names),
        ListingPlaque::Unique(false)
    );
    let rows = [map_part("烤", 0.1, 0.3), rows[0].clone(), rows[1].clone()];
    map.spots[0].name = "烤玉米地".into();
    assert_eq!(
        listing_plaque(&rows, &map, &names),
        ListingPlaque::Ambiguous
    );
    assert!(spot_point(&rows, &["烤玉米地".into()], &map).is_none());
}

#[test]
fn map_spots_confirm_chapter_requires_two_distinct_catalog_spots() {
    let map = oc3_sample_map();
    // Bright OC3 skyscraper capture (`oc3_pan.png`) shows 5 canonical spots at 0.9998+.
    let bright_spots = vec![
        fragment("哈利法塔"),
        fragment("商务区"),
        fragment("喷泉广场"),
        fragment("市中心"),
        fragment("高扬购物中心"),
    ];
    assert!(map_spots_confirm_chapter(&bright_spots, &map.spots, &[]));

    // Single spot, duplicate identical spot, placeholder `???`, or low confidence must not confirm.
    assert!(!map_spots_confirm_chapter(
        &[fragment("哈利法塔")],
        &map.spots,
        &[]
    ));
    assert!(!map_spots_confirm_chapter(
        &[fragment("哈利法塔"), fragment("哈利法塔")],
        &map.spots,
        &[]
    ));
    assert!(!map_spots_confirm_chapter(
        &[fragment("？？？"), fragment("千年城游乐园")],
        &map.spots,
        &[]
    ));
    let mut low_conf = fragment("商务区");
    low_conf.ocr_confidence = 0.85;
    assert!(!map_spots_confirm_chapter(
        &[fragment("哈利法塔"), low_conf],
        &map.spots,
        &[]
    ));
    assert!(!map_spots_confirm_chapter(
        &[fragment("暴食区"), fragment("怠惰区")],
        &map.spots,
        &[]
    ));
}

#[test]
fn bright_background_washed_header_still_confirms_map_in_listing_route_and_pan() {
    let map = oc3_sample_map();
    let mut washed_header = fragment("Ordeal Caflme");
    washed_header.ocr_confidence = 0.77;
    let map_spots = vec![
        fragment("哈利法塔"),
        fragment("商务区"),
        fragment("市中心"),
    ];

    // ListingRoute closing an old spot listing returns to bright map without failing.
    let mut closing = ListingRoute {
        closing: true,
        ..Default::default()
    };
    assert!(matches!(
        closing
            .next(
                std::slice::from_ref(&washed_header),
                &[fragment("返回")],
                &[],
                &map_spots,
                &map,
                &["商务区".into()],
            )
            .unwrap(),
        ListingAction::Map
    ));

    // ListingRoute already on bright map also proceeds straight to map locating.
    let mut already_open = ListingRoute::default();
    assert!(matches!(
        already_open
            .next(
                std::slice::from_ref(&washed_header),
                &[fragment("返回")],
                &[],
                &map_spots,
                &map,
                &["商务区".into()],
            )
            .unwrap(),
        ListingAction::Map
    ));

    // Spot listing (`关闭`) cannot bypass chapter header via map_spots.
    let mut inside_listing = ListingRoute::default();
    assert!(inside_listing
        .next(
            std::slice::from_ref(&washed_header),
            &[fragment("关闭")],
            &[fragment("商务区")],
            &map_spots,
            &map,
            &["商务区".into()],
        )
        .is_err());

    // verify_map_after_pan succeeds on first attempt via map spots and returns prefetched rows.
    let mut rereads = 0;
    let cached = verify_map_after_pan(
        &map,
        &[],
        || {
            Ok((
                vec![washed_header.clone()],
                vec![fragment("返回")],
                Some(map_spots.clone()),
            ))
        },
        || {
            rereads += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(rereads, 0);
    assert_eq!(cached.unwrap().len(), 3);
}

#[test]
fn chapter_route_arrives_on_bright_map_even_with_partial_ordeal_call_header() {
    let map = oc3_sample_map();
    let mut route = ChapterRoute::default();
    // First tap OC3 from Ordeal Call World Map (`previous_click = Some("ordeal-world:region")`).
    let world_view = observation("Ordeal Call", "返回", &["新灵长后继战"], false);
    assert!(matches!(
        route.next(&world_view, &map, &[]).unwrap(),
        RouteAction::Tap(_)
    ));
    // Landing on bright OC3 skyscrapers can leave only "Ordeal Call" readable;
    // map_spots_confirmed must mark arrival instead of treating the page as unchanged
    // Ordeal Call world map or tapping 返回 back out of OC3.
    let arrived_view = MenuObservation {
        header: vec![fragment("Ordeal Call")],
        buttons: vec![fragment("返回")],
        banners: vec![],
        menu: true,
        menu_score: 0.,
        terminal: false,
        map_spots_confirmed: true,
        terminal_badges: None,
    };
    assert!(matches!(
        route.next(&arrived_view, &map, &[]).unwrap(),
        RouteAction::Arrived
    ));
}

#[test]
fn main_interlude_archive_entry_stays_clear_of_menu_and_routes_christmas_2018() {
    // Mirrors terminal-old.png OCR: 主线物语 sits at bottom y=0.852..0.922 beside 菜单 (x>=0.855).
    let mut interlude_banner = fragment("主线物语");
    interlude_banner.region = NormRect {
        x: 0.669,
        y: 0.852,
        w: 0.130,
        h: 0.070,
    };
    let tap = archive_entry(std::slice::from_ref(&interlude_banner), ARCHIVE_MAIN_INTERLUDE)
        .expect("主线物语 banner must be tappable");
    assert!(tap.x >= 0.55 && tap.x <= 0.80);
    assert!(tap.y > 0.85 && tap.y < 0.93);
    assert_eq!(
        archive_number(&[fragment("主线物语")]),
        Some(ARCHIVE_MAIN_INTERLUDE)
    );

    // Christmas 2018 matches both catalog war name and CN title 冥界的圣诞快乐.
    assert!(chapter_matches(
        &[fragment("冥界的圣诞快乐")],
        "圣诞节2018",
        "圣诞节2018"
    ));
    assert!(banner_point(&[fragment("冥界的圣诞快乐")], "圣诞节2018", "圣诞节2018").is_some());

    // From any arbitrary sub-page (e.g. OC3 Free Quest list with 关闭), ChapterRoute backs out
    // to Terminal, taps 主线物语, taps 冥界的圣诞快乐, and arrives.
    let mut map = target_map();
    map.war = "圣诞节2018".into();
    map.long_name = "圣诞节2018".into();
    let mut route = ChapterRoute::default();
    assert!(matches!(
        route
            .next(&observation("旧迪拜", "关闭", &[], false), &map, &[])
            .unwrap(),
        RouteAction::Tap(_)
    ));
    assert!(matches!(
        route
            .next(&observation("新灵长后继战", "返回", &[], false), &map, &[])
            .unwrap(),
        RouteAction::Tap(_)
    ));
    let terminal_with_interlude = MenuObservation {
        header: vec![fragment("终端")],
        buttons: vec![fragment("通知")],
        banners: vec![interlude_banner],
        menu: true,
        menu_score: 0.,
        terminal: true,
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    assert!(matches!(
        route.next(&terminal_with_interlude, &map, &[]).unwrap(),
        RouteAction::Tap(_)
    ));
    assert!(matches!(
        route
            .next(
                &observation("主线物语", "关闭", &["冥界的圣诞快乐"], false),
                &map,
                &[]
            )
            .unwrap(),
        RouteAction::Tap(_)
    ));
    assert!(matches!(
        route
            .next(&observation("冥界的圣诞快乐", "关闭", &[], false), &map, &[])
            .unwrap(),
        RouteAction::Arrived
    ));
}

#[test]
fn uncompleted_main_interlude_banner_picker_skips_completed_rows() {
    let at = |text: &str, x: f64, y: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.99,
        region: NormRect {
            x,
            y,
            w: 0.18,
            h: 0.05,
        },
    };
    let rows = vec![
        at("冥界的圣诞快乐", 0.62, 0.22),
        at("-完成-", 0.82, 0.29),
        at("非灵长生存圈", 0.62, 0.48),
        at("通古斯卡·圣域", 0.62, 0.54),
    ];
    let (label, pt) = pick_uncompleted_main_interlude_banner(&rows).unwrap();
    assert!(label.contains("非灵长生存圈") || label.contains("通古斯卡"));
    assert!(pt.y > 0.45 && pt.x <= 0.82);

    // If all visible banners carry -完成-, return None so caller scrolls instead of re-entering.
    let all_done = vec![
        at("冥界的圣诞快乐", 0.62, 0.22),
        at("-完成-", 0.82, 0.29),
        at("通古斯卡·圣域", 0.62, 0.48),
        at("-完成-", 0.82, 0.55),
    ];
    assert!(pick_uncompleted_main_interlude_banner(&all_done).is_none());
}

#[test]
fn real_main_interlude_screen_with_empty_header_is_recognized_and_routes_dubai_and_tunguska() {
    let at = |text: &str, x: f64, y: f64, h: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.999,
        region: NormRect { x, y, w: 0.16, h },
    };
    // Exact OCR observations from CN live capture of 主线物语 (empty top-right header,
    // top-left 关闭, and "主线物语" tags printed above every chapter banner).
    let banners = vec![
        at("主线物语", 0.53, 0.159, 0.047),
        at("名流", 0.58, 0.221, 0.065),
        at("夏日体验！", 0.58, 0.271, 0.064),
        at("主线物语", 0.53, 0.405, 0.046),
        at("Traum", 0.78, 0.485, 0.077),
        at("死想显现界域", 0.53, 0.497, 0.056),
        at("-完成-", 0.83, 0.584, 0.050),
        at("主线物语", 0.53, 0.679, 0.047),
        at("通古斯卡", 0.57, 0.745, 0.068),
        at("菜单", 0.89, 0.876, 0.058),
    ];
    let close = vec![fragment("关闭")];

    use super::interlude_list::{interlude_page, InterludePage};
    assert_eq!(
        interlude_page(&[], &close, &banners, false, || panic!(
            "archive must bypass spot scan"
        )),
        Ok(InterludePage::Archive)
    );
    assert!(is_main_interlude_archive(&[], &close, &banners, false));
    assert!(!is_main_interlude_archive(&[], &close, &banners, true));
    assert!(!is_main_interlude_archive(&[], &[fragment("通知")], &banners, false));

    // Uncompleted picker picks 夏日体验！ (Dubai) and skips -完成- Traum.
    let (label, pt) = pick_uncompleted_main_interlude_banner(&banners).unwrap();
    assert!(label.contains("夏日体验"));
    assert!(pt.y > 0.25 && pt.y < 0.35);

    // ChapterRoute targeting 幸福累计都市 迪拜 or 非灵长生存圈 通古斯卡·圣域 taps the
    // banner directly instead of tapping 关闭 back out to Terminal.
    for (war, full, expected_y_min, expected_y_max) in [
        ("幸福累计都市 迪拜", "幸福累计都市 迪拜", 0.25, 0.35),
        (
            "非灵长生存圈 通古斯卡·圣域",
            "非灵长生存圈 通古斯卡·圣域",
            0.73,
            0.82,
        ),
    ] {
        let mut map = target_map();
        map.war = war.into();
        map.long_name = full.into();
        let view = MenuObservation {
            header: vec![],
            buttons: close.clone(),
            banners: banners.clone(),
            menu: true,
            menu_score: 0.,
            terminal: false,
            map_spots_confirmed: false,
            terminal_badges: None,
        };
        let mut route = ChapterRoute::default();
        match route.next(&view, &map, &[]).unwrap() {
            RouteAction::Tap(point) => {
                assert!(
                    point.y >= expected_y_min && point.y <= expected_y_max,
                    "expected tap inside banner for {war}, got y={:.3}",
                    point.y
                );
            }
            _ => panic!("expected ChapterRoute to tap {war} banner inside 主线物语"),
        }
    }
}

#[test]
fn war_dash_chapters_never_match_empty_or_unrelated_headers_and_support_fallback_archive() {
    for (war, full, good_header, good_banner) in [
        ("-", "地狱界曼荼罗 平安京", "地狱界曼荼罗 平安京", "平安京"),
        ("-", "死想显现界域 Traum", "死想显现界域 Traum", "Traum"),
    ] {
        assert!(!chapter_matches(&[], war, full));
        assert!(!chapter_matches(&[fragment("-")], war, full));
        assert!(!chapter_matches(&[fragment("终端")], war, full));
        assert!(!chapter_matches(&[fragment("奏章Ⅳ 人类裁决法庭")], war, full));
        assert!(!chapter_matches(&[fragment("Lostbelt No.6")], war, full));
        assert!(chapter_matches(&[fragment(good_header)], war, full));

        assert!(banner_point(&[fragment("-")], war, full).is_none());
        assert!(banner_point(&[fragment("・")], war, full).is_none());
        assert!(banner_point(&[fragment("终端")], war, full).is_none());
        assert!(banner_point(&[fragment(good_banner)], war, full).is_some());
    }

    // Cleared Traum inside 主线物语: Terminal direct scan misses, then fallback enters 主线物语 and taps Traum.
    let mut traum_map = target_map();
    traum_map.war = "-".into();
    traum_map.long_name = "死想显现界域 Traum".into();
    let mut route = ChapterRoute::default();
    let term_only_interlude = observation("终端", "通知", &["主线物语"], true);
    // Downward scan hits duplicate state -> flips upward -> hits duplicate again -> switches to seeking_fallback_archive and taps 主线物语!
    let mut entered_interlude = false;
    for _ in 0..8 {
        match route.next_typed(&term_only_interlude, &traum_map, &[]).unwrap() {
            RouteAction::Tap(_) => {
                entered_interlude = true;
                break;
            }
            RouteAction::Scroll { .. } => {}
            other => panic!("unexpected action while scanning Terminal for Traum: {:?}", matches!(other, RouteAction::Arrived)),
        }
    }
    assert!(entered_interlude, "must fall back to tapping 主线物语 for Traum");

    // Once inside 主线物语, finds and taps Traum directly.
    let interlude_screen = MenuObservation {
        header: vec![],
        buttons: vec![fragment("关闭")],
        banners: vec![
            OcrFragment {
                text: "主线物语".into(),
                ocr_confidence: 0.99,
                region: NormRect { x: 0.53, y: 0.40, w: 0.16, h: 0.04 },
            },
            OcrFragment {
                text: "Traum".into(),
                ocr_confidence: 0.99,
                region: NormRect { x: 0.78, y: 0.48, w: 0.12, h: 0.06 },
            },
        ],
        menu: true,
        menu_score: 0.,
        terminal: false,
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    assert!(matches!(
        route.next_typed(&interlude_screen, &traum_map, &[]).unwrap(),
        RouteAction::Tap(_)
    ));
}

#[test]
fn lostbelt_5_atlantis_and_olympus_never_cross_match() {
    let atl_full = "Lostbelt No.5\n神代巨神海洋 亚特兰蒂斯";
    let oly_full = "Lostbelt No.5\n星间都市山脉 奥林波斯";
    let bare = [fragment("Lostbelt No.5")];
    assert!(!chapter_matches(&bare, "Lostbelt No.5", atl_full));
    assert!(!chapter_matches(&bare, "Lostbelt No.5", oly_full));
    assert!(banner_point(&bare, "Lostbelt No.5", atl_full).is_none());
    assert!(banner_point(&bare, "Lostbelt No.5", oly_full).is_none());

    let atl_header = [fragment("Lostbelt No.5"), fragment("神代巨神海洋 亚特兰蒂斯")];
    let oly_header = [fragment("Lostbelt No.5"), fragment("星间都市山脉 奥林波斯")];
    assert!(chapter_matches(&atl_header, "Lostbelt No.5", atl_full));
    assert!(!chapter_matches(&atl_header, "Lostbelt No.5", oly_full));
    assert!(chapter_matches(&oly_header, "Lostbelt No.5", oly_full));
    assert!(!chapter_matches(&oly_header, "Lostbelt No.5", atl_full));

    let both_banners = vec![
        OcrFragment {
            text: "Lostbelt No.5".into(),
            ocr_confidence: 0.99,
            region: NormRect { x: 0.62, y: 0.20, w: 0.20, h: 0.04 },
        },
        OcrFragment {
            text: "神代巨神海洋 亚特兰蒂斯".into(),
            ocr_confidence: 0.99,
            region: NormRect { x: 0.60, y: 0.25, w: 0.26, h: 0.05 },
        },
        OcrFragment {
            text: "Lostbelt No.5".into(),
            ocr_confidence: 0.99,
            region: NormRect { x: 0.62, y: 0.55, w: 0.20, h: 0.04 },
        },
        OcrFragment {
            text: "星间都市山脉 奥林波斯".into(),
            ocr_confidence: 0.99,
            region: NormRect { x: 0.60, y: 0.60, w: 0.26, h: 0.05 },
        },
    ];
    let p_atl = banner_point(&both_banners, "Lostbelt No.5", atl_full).unwrap();
    let p_oly = banner_point(&both_banners, "Lostbelt No.5", oly_full).unwrap();
    assert!(p_atl.y < 0.35 && p_oly.y > 0.55);
}

#[test]
fn ordeal_call_roman_numerals_normalize_without_prefix_collision() {
    let oc1 = ("奏章Ⅰ", "奏章Ⅰ 虚数罗针内界 平面之月");
    let oc2 = ("奏章Ⅱ", "奏章Ⅱ 不可逆废弃孔 伊底");
    let oc3 = ("奏章Ⅲ", "奏章Ⅲ 新灵长后继战 原型肇始");
    let oc4 = ("奏章Ⅳ", "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯");
    assert!(chapter_matches(&[fragment("奏章I")], oc1.0, oc1.1));
    assert!(!chapter_matches(&[fragment("奏章II")], oc1.0, oc1.1));
    assert!(!chapter_matches(&[fragment("奏章III")], oc1.0, oc1.1));
    assert!(!chapter_matches(&[fragment("奏章IV")], oc1.0, oc1.1));
    assert!(!chapter_matches(&[fragment("奏章Ⅱ")], oc1.0, oc1.1));
    assert!(chapter_matches(&[fragment("奏章IV")], oc4.0, oc4.1));
    assert!(!chapter_matches(&[fragment("奏章IV")], oc2.0, oc2.1));
    assert!(!chapter_matches(&[fragment("奏章IV")], oc3.0, oc3.1));
}

#[test]
fn duplicate_spot_disambiguation_bottom_left_recentering_and_lb7_serpentine_sweep() {
    let mk_spot = |id, name: &str, x, y, kind: &str| MapSpot {
        id,
        name: name.into(),
        aliases: vec![],
        x,
        y,
        quests: vec![MapQuest {
            id: id * 100,
            name: "q".into(),
            kind: kind.into(),
        }],
    };
    let map = ChapterMap {
        war: "奏章Ⅰ".into(),
        long_name: "奏章Ⅰ 虚数罗针内界 平面之月".into(),
        image: None,
        width: 2048,
        height: 2048,
        spots: vec![
            mk_spot(40208, "外围部", 775.0, 869.0, "main"),
            mk_spot(40250, "外围部", 1552.0, 979.0, "main"),
            mk_spot(40273, "外围部", 723.0, 852.0, "free"),
            mk_spot(40269, "生产部农地", 847.0, 947.0, "free"),
            mk_spot(40267, "修理部本部", 1040.0, 1483.0, "free"),
        ],
    };
    // Duplicate spot names at distinct catalog coordinates NEVER resolve as unique anchors.
    assert_eq!(resolve_unique_anchor(&map.spots, "外围部"), None);
    assert_eq!(
        resolve_unique_anchor(&map.spots, "生产部农地"),
        Some((847.0, 947.0))
    );

    // Two `外围部` visible on screen + unique anchor `生产部农地` -> disambiguates cleanly to the free-quest one.
    let at = |text: &str, cx: f64, cy: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.99,
        region: NormRect {
            x: cx - 0.04,
            y: cy - 0.02,
            w: 0.08,
            h: 0.04,
        },
    };
    let anchor_screen = (0.50, 0.50);
    let expected_free_x = anchor_screen.0 + (723.0 - 847.0) / 960.0;
    let expected_free_y = anchor_screen.1 + (852.0 - 947.0) / 540.0;
    let rows_with_anchor = vec![
        at("生产部农地", anchor_screen.0, anchor_screen.1),
        at("外围部", expected_free_x, expected_free_y),
        at("外围部", 0.85, 0.55),
    ];
    // Use the REAL unmodified OC1 bundled coordinates (`40208` at 775,869 is only 54.7px / 0.063
    // screen units from `40273` at 723,852, while `40250` is far away at 1552,979).
    // Two `外围部` visible on screen + unique anchor `生产部农地` -> disambiguates cleanly to `40273`!
    let picked = spot_point_disambiguated(
        &rows_with_anchor,
        &["外围部".into()],
        (723.0, 852.0),
        &map,
        (960.0, 540.0),
    )
    .expect("must pick the disambiguated free-quest 外围部 using real unmodified OC1 coordinates");
    assert!((picked.x - expected_free_x).abs() < 1e-6);

    // Lone real `40273` plaque visible on screen with anchor `生产部农地` MUST also succeed at default scale!
    let lone_target_rows = vec![
        at("生产部农地", anchor_screen.0, anchor_screen.1),
        at("外围部", expected_free_x, expected_free_y),
    ];
    assert!(
        spot_point_disambiguated(
            &lone_target_rows,
            &["外围部".into()],
            (723.0, 852.0),
            &map,
            (960.0, 540.0),
        )
        .is_some(),
        "real OC1 40273 must pass lone-copy disambiguation despite close story overlay 40208"
    );

    // Without a unique sibling anchor, duplicate spots MUST return None (never guess).
    let rows_no_anchor = vec![at("外围部", expected_free_x, expected_free_y), at("外围部", 0.85, 0.55)];
    assert!(spot_point_disambiguated(
        &rows_no_anchor,
        &["外围部".into()],
        (723.0, 852.0),
        &map,
        (960.0, 540.0),
    )
    .is_none());

    // Blocking #4: OC4 `格拉纳托` (`40509` story vs `40525` free at distinct coordinates).
    // When ONLY the wrong copy `40509` is visible on screen, must NOT tap it; instead pan toward `40525`!
    let oc4_dup_map = ChapterMap {
        war: "奏章Ⅳ".into(),
        long_name: "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯".into(),
        image: None,
        width: 2048,
        height: 3440,
        spots: vec![
            mk_spot(40509, "格拉纳托", 600.0, 900.0, "main"),
            mk_spot(40525, "格拉纳托", 1400.0, 1700.0, "free"),
            mk_spot(40520, "暴食区", 750.0, 980.0, "free"),
        ],
    };
    let anchor_pos = (0.50, 0.50);
    let wrong_copy_x = anchor_pos.0 + (600.0 - 750.0) / 960.0;
    let wrong_copy_y = anchor_pos.1 + (900.0 - 980.0) / 540.0;
    let wrong_only_rows = vec![
        at("暴食区", anchor_pos.0, anchor_pos.1),
        at("格拉纳托", wrong_copy_x, wrong_copy_y),
    ];
    assert!(
        spot_point_disambiguated(
            &wrong_only_rows,
            &["格拉纳托".into()],
            (1400.0, 1700.0),
            &oc4_dup_map,
            (960.0, 540.0),
        )
        .is_none(),
        "must reject lone wrong copy 40509 when targeting 40525"
    );
    let mut dup_planner = PanPlanner::new(&oc4_dup_map);
    assert!(
        matches!(
            dup_planner
                .next(&wrong_only_rows, &oc4_dup_map, "格拉纳托", &["格拉纳托".into()], (1400.0, 1700.0), "err")
                .unwrap(),
            PanAction::Drag(dx, dy) if dx < 0.0 && dy < 0.0
        ),
        "must pan toward 40525 instead of tapping lone wrong copy 40509"
    );
    // And if a duplicate-named spot listing (`格拉纳托`) is ALREADY open, ListingRoute MUST close it
    // instead of reusing it blindly!
    let mut dup_listing = ListingRoute::default();
    let header_oc4 = vec![fragment("奏章Ⅳ")];
    let close_btn = vec![fragment("关闭")];
    let loc_granato = vec![fragment("格拉纳托")];
    assert!(
        matches!(
            dup_listing
                .next(&header_oc4, &close_btn, &loc_granato, &[], &oc4_dup_map, &["格拉纳托".into()])
                .unwrap(),
            ListingAction::Close(_)
        ),
        "must close already-open ambiguous spot listing to verify exact map coordinate"
    );

    // Bottom-left target triggers up to 2 automatic recenter drags before failing.
    let mut planner = PanPlanner::new(&map);
    let bl_rows = vec![at("生产部农地", 0.20, 0.80)];
    assert!(matches!(
        planner
            .next(&bl_rows, &map, "生产部农地", &["生产部农地".into()], (847.0, 947.0), "err")
            .unwrap(),
        PanAction::Drag(dx, dy) if dx > 0.0 && dy < 0.0
    ));
    assert!(matches!(
        planner
            .next(&bl_rows, &map, "生产部农地", &["生产部农地".into()], (847.0, 947.0), "err")
            .unwrap(),
        PanAction::Drag(dx, dy) if dx > 0.0 && dy < 0.0
    ));
    assert!(matches!(
        planner.next(&bl_rows, &map, "生产部农地", &["生产部农地".into()], (847.0, 947.0), "err"),
        Err(NavError::Uncertain(_))
    ));

    // Live-verified LB7 (9-layer 3D vertical pit with right-edge layer jump tabs):
    // 1. Right-edge layer tab fragment `奇琴伊察` at x=0.92 MUST be ignored (NEVER tapped as a map spot!).
    // 2. Jumps directly via PanAction::TapLayer to Layer 3 (y ≈ 0.628) first, then finds `奇琴伊察` in map body.
    // 3. Exhausting all 9 layers without finding target terminates cleanly as NavError::Uncertain.
    let lb7_map = ChapterMap {
        war: "Lostbelt No.7".into(),
        long_name: "Lostbelt No.7\n黄金树海纪行 纳维·米克特兰".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![
            mk_spot(31102, "奇科莫斯托克", 215.0, -1099.0, "free"),
            mk_spot(31109, "奇琴伊察", -5.0, -1149.0, "free"),
        ],
    };
    assert!(!map_geometry_trust(&lb7_map));
    let mut lb7_planner = PanPlanner::new(&lb7_map);
    let lb7_sidebar_rows = vec![
        at("卡拉克穆尔", 0.50, 0.72),
        OcrFragment {
            text: "奇琴伊察".into(),
            ocr_confidence: 0.99,
            region: NormRect { x: 0.90, y: 0.62, w: 0.08, h: 0.03 },
        },
    ];
    let jump_act = lb7_planner
        .next(
            &lb7_sidebar_rows,
            &lb7_map,
            "奇琴伊察",
            &["奇琴伊察".into()],
            (-5.0, -1149.0),
            "unreachable",
        )
        .unwrap();
    match jump_act {
        PanAction::TapLayer(pt) => {
            assert!(pt.x >= 0.90, "expected right-edge LB7 layer tab tap, got {pt:?}");
            assert!((pt.y - 0.628).abs() < 0.03, "expected Layer 3 tab y≈0.628, got {pt:?}");
        }
        other => panic!("LB7 must ignore right-edge tab as spot and TapLayer(3), got {other:?}"),
    }
    let found_lb7 = lb7_planner
        .next(
            &[at("奇琴伊察", 0.50, 0.53)],
            &lb7_map,
            "奇琴伊察",
            &["奇琴伊察".into()],
            (-5.0, -1149.0),
            "unreachable",
        )
        .unwrap();
    assert!(matches!(found_lb7, PanAction::Found(_)));

    // Non-LB7 untrusted negative coordinates -> full 18-step deterministic serpentine sweep!
    let untrusted_map = ChapterMap {
        war: "Lostbelt No.X".into(),
        long_name: "Lostbelt No.X\n测试不可信坐标图".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![
            mk_spot(99901, "起点", 215.0, -1099.0, "free"),
            mk_spot(99902, "终点", -5.0, -1149.0, "free"),
        ],
    };
    assert!(!map_geometry_trust(&untrusted_map));
    let mut sweep_planner = PanPlanner::new(&untrusted_map);
    for step_idx in 0..18 {
        let act = sweep_planner
            .next(
                &[at("起点", 0.5, 0.5)],
                &untrusted_map,
                "终点",
                &["终点".into()],
                (-5.0, -1149.0),
                "unreachable",
            )
            .unwrap_or_else(|e| panic!("serpentine sweep truncated prematurely at step {step_idx}: {e:?}"));
        assert!(matches!(act, PanAction::Drag(_, _)));
    }
    let found_final = sweep_planner
        .next(
            &[at("终点", 0.5, 0.5)],
            &untrusted_map,
            "终点",
            &["终点".into()],
            (-5.0, -1149.0),
            "unreachable",
        )
        .unwrap();
    assert!(matches!(found_final, PanAction::Found(_)));

    // Live-verified LB5 奥林波斯 initial view (no unique anchor readable yet):
    // performs up to 3 bounded exploratory drags before failing with Uncertain.
    let mut explore_planner = PanPlanner::new(&map);
    for _ in 0..3 {
        let act = explore_planner
            .next(&[], &map, "修理部本部", &["修理部本部".into()], (1040.0, 1483.0), "err")
            .unwrap();
        assert!(matches!(act, PanAction::Drag(_, _)));
    }
    assert!(matches!(
        explore_planner.next(&[], &map, "修理部本部", &["修理部本部".into()], (1040.0, 1483.0), "err"),
        Err(NavError::Uncertain(_))
    ));
}

#[test]
fn listing_scroll_finds_deep_free_quest_and_detects_locked_spot() {
    let row = |title: &str, y: f64, ap: &str| -> Vec<OcrFragment> {
        vec![
            OcrFragment {
                text: title.into(),
                ocr_confidence: 0.99,
                region: NormRect { x: 0.62, y, w: 0.20, h: 0.04 },
            },
            OcrFragment {
                text: ap.into(),
                ocr_confidence: 0.99,
                region: NormRect { x: 0.62, y: y + 0.05, w: 0.06, h: 0.03 },
            },
        ]
    };
    let mut scroller = ListingScroll::default();
    let page1 = [row("宁静的放学后", 0.20, "AP 0"), row("调查七大不可思议", 0.45, "AP 0")].concat();
    let page2 = [row("突然叫出", 0.20, "AP 0"), row("留校特训", 0.45, "AP 0")].concat();
    assert_eq!(
        scroller.next(&page1, &[], "学校", "留校特训"),
        ListingScrollAction::Scroll { upward: false }
    );
    assert!(matches!(
        scroller.next(&page2, &[], "学校", "留校特训"),
        ListingScrollAction::Found(_, Some(0))
    ));

    // Fast-fail on 没有相关任务
    let mut locked_scroller = ListingScroll::default();
    assert!(matches!(
        locked_scroller.next(&[], &[fragment("没有相关任务")], "学校", "留校特训"),
        ListingScrollAction::Locked(_)
    ));

    // Absent quest exhausts downward + upward pass cleanly and returns Locked.
    let mut absent_scroller = ListingScroll::default();
    let mut saw_upward = false;
    let mut locked = false;
    for _ in 0..14 {
        match absent_scroller.next(&page1, &[], "学校", "不存在的任务") {
            ListingScrollAction::Scroll { upward } => {
                if upward {
                    saw_upward = true;
                }
            }
            ListingScrollAction::Locked(_) => {
                locked = true;
                break;
            }
            ListingScrollAction::Wait | ListingScrollAction::Uncertain(_) => {
                panic!("readable bounded list must terminate as Locked, not Wait/Uncertain")
            }
            ListingScrollAction::Found(_, _) => panic!("must not find absent quest"),
        }
    }
    assert!(saw_upward && locked);

    // Read from the game on 2026-12-31: the class icon pulses and is taken for an X now
    // and then, while the only card of 未确认坐标Ｘ－Ｇ stands still.
    let mut pulsing = ListingScroll::default();
    let at = |text: &str, x, y, conf| OcrFragment {
        text: text.into(),
        ocr_confidence: conf,
        region: NormRect { x, y, w: 0.02, h: 0.03 },
    };
    // Read at 公众集会堂: two notices take turns below the card and 新！ comes and goes.
    let mut notices = ListingScroll::default();
    let mut end = None;
    for look in 0..20 {
        let mut rows = vec![
            at("西游记「独角兕大王之战」", 0.61, 0.175, 1.0),
            at("新！", 0.614, 0.14, if look % 2 == 0 { 0.94 } else { 0.88 }),
            at("MainQuest", 0.61, 0.21, 1.0),
            at(
                ["消耗失败时无消耗", "失败时无消耗", "消耗失败时无消"][(look % 3) as usize],
                0.61,
                0.238,
                if look % 5 == 0 { 0.88 } else { 0.98 },
            ),
            at("AP12", 0.62, 0.28, 1.0),
            at("码头", 0.75, 0.53, if look % 3 == 0 { 0.99 } else { 0.80 }),
        ];
        rows.push(match look % 3 {
            0 => at("友情点获得量2倍！举办其", 0.68, 0.33, 0.94),
            1 => at("亚种AP消耗永久减半举办期间", 0.66, 0.33, 1.0),
            _ => at("可使用续关道具！", 0.617, 0.33, 1.0),
        });
        match notices.next(&rows, &[], "公众集会堂", "审判房间") {
            ListingScrollAction::Scroll { .. } => {}
            other => {
                end = Some(other);
                break;
            }
        }
    }
    assert!(matches!(end, Some(ListingScrollAction::Locked(_))), "{end:?}");
    let mut end = None;
    for look in 0..20 {
        let rows = [
            at("熊熊燃烧的森林", 0.61, 0.174 + 0.004 * f64::from(look % 3), 1.0),
            at("AP15", 0.63, 0.28, 1.0),
            at("友情点获得量2倍！举办期间6日", 0.80, 0.34, 1.0),
            at("X", 0.93, 0.17, if look % 2 == 0 { 0.97 } else { 0.89 }),
            at("倾向", 0.92, 0.18, if look % 3 == 0 { 0.91 } else { 0.75 }),
        ];
        match pulsing.next(&rows, &[], "未确认坐标Ｘ－Ｇ", "危险地带") {
            ListingScrollAction::Scroll { .. } => {}
            other => {
                end = Some(other);
                break;
            }
        }
    }
    assert!(matches!(end, Some(ListingScrollAction::Locked(_))), "{end:?}");

    // Blocking #3: Empty OCR rows (without 没有相关任务) MUST return Wait then Uncertain, NEVER Locked!
    let mut empty_scroller = ListingScroll::default();
    for _ in 0..3 {
        assert_eq!(
            empty_scroller.next(&[], &[], "学校", "留校特训"),
            ListingScrollAction::Wait
        );
    }
    assert!(matches!(
        empty_scroller.next(&[], &[], "学校", "留校特训"),
        ListingScrollAction::Uncertain(_)
    ));

    // Blocking #3 / Round 2 #1: Non-empty AP-only / boilerplate frames (title OCR below threshold)
    // MUST return Wait then Uncertain, NEVER Locked!
    let mut ap_only_scroller = ListingScroll::default();
    let ap_only_rows = vec![
        OcrFragment {
            text: "AP 0".into(),
            ocr_confidence: 0.99,
            region: NormRect { x: 0.62, y: 0.25, w: 0.06, h: 0.03 },
        },
        OcrFragment {
            text: "推荐等级 80".into(),
            ocr_confidence: 0.99,
            region: NormRect { x: 0.62, y: 0.29, w: 0.12, h: 0.03 },
        },
    ];
    for _ in 0..3 {
        assert_eq!(
            ap_only_scroller.next(&ap_only_rows, &[], "学校", "留校特训"),
            ListingScrollAction::Wait
        );
    }
    assert!(matches!(
        ap_only_scroller.next(&ap_only_rows, &[], "学校", "留校特训"),
        ListingScrollAction::Uncertain(_)
    ));

    // Blocking #3: Exhausting swipe budget without seeing repeated end-of-list MUST return Uncertain, NEVER Locked!
    let mut endless_scroller = ListingScroll::default();
    let mut outcome = None;
    for i in 0..30 {
        let changing = row(&format!("关卡{i}"), 0.20, "AP 0");
        match endless_scroller.next(&changing, &[], "学校", "目标关卡") {
            ListingScrollAction::Scroll { .. } => {}
            other => {
                outcome = Some(other);
                break;
            }
        }
    }
    assert!(matches!(outcome, Some(ListingScrollAction::Uncertain(_))));
}

#[test]
fn empty_terminal_banners_and_scroll_budget_exhaustion_return_uncertain_not_chapter_not_found() {
    let lb1 = ChapterMap {
        war: "Lostbelt No.1".into(),
        long_name: "Lostbelt No.1\n永久冻土帝国 阿纳斯塔西娅".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![],
    };
    // Empty OCR banners on terminal -> Wait then NavError::Uncertain (NEVER ChapterNotFound!).
    let mut route = ChapterRoute::default();
    let empty_term = MenuObservation {
        header: vec![],
        buttons: vec![],
        banners: vec![],
        menu: true,
        menu_score: 0.,
        terminal: true,
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    for _ in 0..3 {
        assert!(matches!(
            route.next_typed(&empty_term, &lb1, &[]),
            Ok(RouteAction::Wait)
        ));
    }
    assert!(matches!(
        route.next_typed(&empty_term, &lb1, &[]),
        Err(NavError::Uncertain(_))
    ));

    // Round 2 #1: Non-empty chrome/AP-only fragments on terminal MUST also return Wait -> Uncertain, NEVER ChapterNotFound!
    let mut chrome_route = ChapterRoute::default();
    let chrome_term = MenuObservation {
        header: vec![],
        buttons: vec![],
        banners: vec![fragment("AP 0"), fragment("剩余 3 天"), fragment("CLEAR")],
        menu: true,
        menu_score: 0.,
        terminal: true,
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    for _ in 0..3 {
        assert!(matches!(
            chrome_route.next_typed(&chrome_term, &lb1, &[]),
            Ok(RouteAction::Wait)
        ));
    }
    assert!(matches!(
        chrome_route.next_typed(&chrome_term, &lb1, &[]),
        Err(NavError::Uncertain(_))
    ));

    // Scroll budget exhausted with constantly changing banners -> NavError::Uncertain (NEVER ChapterNotFound!).
    let mut route2 = ChapterRoute::default();
    let mut err = None;
    for i in 0..30 {
        let view = MenuObservation {
            header: vec![],
            buttons: vec![],
            banners: vec![fragment(&format!("其他横幅{i}"))],
            menu: true,
            menu_score: 0.,
            terminal: true,
            map_spots_confirmed: false,
            terminal_badges: None,
        };
        match route2.next_typed(&view, &lb1, &[]) {
            Ok(RouteAction::Scroll { .. }) => {}
            Err(e) => {
                err = Some(e);
                break;
            }
            Ok(_) => panic!("unexpected action"),
        }
    }
    assert!(matches!(err, Some(NavError::Uncertain(_))));
}

#[test]
fn validate_free_entry_rejects_missing_or_completed_phase_progress_before_tap() {
    let base = ChapterQuestObservation {
        quest_id: 93040501,
        title: "禁果之园".into(),
        spot: "暴食区".into(),
        ap: Some(0),
        progress: Some(0),
        total: Some(3),
        reward_claimed: Some(false),
        first_clear_crystal: Some(true),
        evidence: "AP 0".into(),
    };
    assert!(validate_free_entry(&base).is_ok());

    let mut missing_progress = base.clone();
    missing_progress.progress = None;
    assert!(validate_free_entry(&missing_progress).is_err());

    let mut missing_total = base.clone();
    missing_total.total = None;
    assert!(validate_free_entry(&missing_total).is_err());

    let mut zero_left = base.clone();
    zero_left.progress = Some(3);
    assert!(validate_free_entry(&zero_left).is_err());
}

#[test]
fn part2_to_oc4_bundled_data_pack_integrity_and_mutual_exclusion() {
    use flate2::read::GzDecoder;
    use std::io::Read;

    let pack_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources/data-pack/cn-v1.json.gz");
    let raw = std::fs::read(&pack_path).expect("bundled cn-v1.json.gz must exist");
    let mut gz = GzDecoder::new(raw.as_slice());
    let mut json = String::new();
    gz.read_to_string(&mut json).unwrap();
    let data: serde_json::Value = serde_json::from_str(&json).unwrap();

    let maps: Vec<ChapterMap> = serde_json::from_value(data["maps"].clone()).unwrap();
    let quests = data["quests"].as_array().unwrap();

    let expected_counts: &[(u32, usize)] = &[
        (301, 14),
        (302, 11),
        (303, 11),
        (304, 10),
        (305, 9),
        (306, 11),
        (307, 13),
        (308, 16),
        (310, 16),
        (311, 16),
        (402, 11),
        (403, 12),
        (404, 15),
        (405, 13),
    ];

    let mut chapter_maps: Vec<(u32, &ChapterMap)> = Vec::new();
    let mut total_free = 0usize;
    for &(cid, expected) in expected_counts {
        let ch_quests: Vec<&serde_json::Value> = quests
            .iter()
            .filter(|q| {
                q["chapterId"].as_u64() == Some(cid as u64)
                    && q["kind"].as_str() == Some("free")
                    && q["rewardCount"].is_number()
            })
            .collect();
        assert_eq!(
            ch_quests.len(),
            expected,
            "chapter {cid} free-quest count changed — review 14-chapter routing"
        );
        total_free += ch_quests.len();
        let first_qid = ch_quests[0]["id"].as_u64().unwrap() as u32;
        let map = maps
            .iter()
            .find(|m| m.spots.iter().any(|s| s.quests.iter().any(|q| q.id == first_qid)))
            .unwrap_or_else(|| panic!("chapter {cid} missing map for quest {first_qid}"));
        if cid == 311 {
            assert!(!map_geometry_trust(map), "LB7 negative/collapsed coords must be marked untrusted");
        } else {
            assert!(map_geometry_trust(map), "chapter {cid} 2D map geometry must be trusted");
        }
        chapter_maps.push((cid, map));
    }
    assert_eq!(total_free, 178);

    // Full 14 × 14 mutual exclusion matrix: every chapter's real long_name matches
    // itself and NEVER matches any of the other 13 chapters.
    for (cid_a, map_a) in &chapter_maps {
        let header_frags: Vec<OcrFragment> = map_a
            .long_name
            .split_whitespace()
            .map(fragment)
            .collect();
        let banner_frags: Vec<OcrFragment> = map_a
            .long_name
            .split_whitespace()
            .enumerate()
            .map(|(i, s)| OcrFragment {
                text: s.into(),
                ocr_confidence: 0.99,
                region: NormRect {
                    x: 0.60,
                    y: 0.25 + (i as f64) * 0.04,
                    w: 0.25,
                    h: 0.04,
                },
            })
            .collect();
        for (cid_b, map_b) in &chapter_maps {
            let matched = chapter_matches(&header_frags, &map_b.war, &map_b.long_name);
            assert_eq!(
                matched,
                cid_a == cid_b,
                "chapter_matches mismatch: header of {cid_a} ({}) vs target {cid_b} ({})",
                map_a.long_name,
                map_b.long_name
            );
            let banner_hit = banner_point(&banner_frags, &map_b.war, &map_b.long_name).is_some();
            assert_eq!(
                banner_hit,
                cid_a == cid_b,
                "banner_point mismatch: banner of {cid_a} ({}) vs target {cid_b} ({})",
                map_a.long_name,
                map_b.long_name
            );
        }
    }

    // Round 2 #2 guard on real unmodified bundled catalog coordinates:
    // Every free-quest spot across all trusted-geometry chapters (including LB5
    // `30607 破神同盟基地`, OC1 `40273 外围部` near `40208`, and OC4 `40525 格拉纳托`
    // vs `40509`) MUST pass `spot_point_disambiguated` when paired with any unique
    // sibling anchor at default scale `(960, 540)`.
    let at = |text: &str, cx: f64, cy: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.99,
        region: NormRect {
            x: cx - 0.04,
            y: cy - 0.02,
            w: 0.08,
            h: 0.04,
        },
    };
    for (cid, map) in &chapter_maps {
        if !map_geometry_trust(map) {
            continue;
        }
        for s in &map.spots {
            if !s.quests.iter().any(|q| q.kind == "free") {
                continue;
            }
            let target_lbl = super::readings::spot_label(&s.name);
            let Some(anchor) = map.spots.iter().find(|cand| {
                let lbl = super::readings::spot_label(&cand.name);
                lbl != target_lbl && resolve_unique_anchor(&map.spots, &lbl).is_some()
            }) else {
                continue;
            };
            let names: Vec<String> = std::iter::once(s.name.clone())
                .chain(s.aliases.iter().cloned())
                .collect();
            let tx = 0.50 + (s.x - anchor.x) / 960.0;
            let ty = 0.50 + (s.y - anchor.y) / 540.0;
            let rows = vec![at(&anchor.name, 0.50, 0.50), at(&s.name, tx, ty)];
            assert!(
                spot_point_disambiguated(&rows, &names, (s.x, s.y), map, (960.0, 540.0)).is_some(),
                "chapter {cid} real free spot {} ({}) at ({}, {}) failed disambiguation at default scale",
                s.id,
                s.name,
                s.x,
                s.y
            );
        }
    }
}

mod prop_tests {
    use super::*;
    use crate::commands::automation::cn_chapter::readings::spot_tap_point;
    use crate::screen::Point;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        /// P2/P5 (ad021101, 9da164ab, cad949a7):
        /// `spot_tap_point` ALWAYS preserves x and shifts y upward above the label
        /// plaque (clamped >= 0.12) so closely stacked spots never mistap the lower spot.
        /// Bright-header chapter maps confirm via >=2 catalog spots and never confirm
        /// with <=1 catalog spot.
        #[test]
        fn prop_p2_spot_tap_offset_and_bright_map_spot_confirmation_invariants(
            x in 0.10f64..0.90f64,
            y in 0.05f64..0.95f64,
            visible_count in 0usize..=3usize,
        ) {
            let label_pt = Point::new(x, y);
            let tap_pt = spot_tap_point(label_pt);
            prop_assert!((tap_pt.x - x).abs() < 1e-12);
            prop_assert!(tap_pt.y >= 0.12 - 1e-12);
            if y > 0.195 {
                prop_assert!(tap_pt.y < y, "tap must shift strictly above label plaque");
            }

            let map = oc3_sample_map();
            let spot_names = ["哈利法塔", "喷泉广场", "商务区"];
            let rows: Vec<OcrFragment> = spot_names
                .iter()
                .take(visible_count)
                .map(|name| fragment(name))
                .collect();
            prop_assert_eq!(map_spots_confirm_chapter(&rows, &map.spots, &[]), visible_count >= 2);
        }

        /// P2 (14-chapter LB1..OC4 identity mutual exclusion):
        /// Any of the 14 chapters rendered with arbitrary Roman variant (Unicode/ASCII)
        /// and punctuation jitter MUST match itself and MUST NEVER match any of the
        /// other 13 chapters (including war="-" and shared Lostbelt No.5).
        #[test]
        fn prop_p2_part2_to_oc4_chapter_identity_mutual_exclusion(
            idx in 0usize..14usize,
            use_ascii_roman in any::<bool>(),
            sep in prop_oneof![Just(" "), Just("·"), Just("  "), Just("\n")],
        ) {
            let chapters: &[(&str, &str)] = &[
                ("Lostbelt No.1", "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅"),
                ("Lostbelt No.2", "Lostbelt No.2 无间冰焰世纪 诸神黄昏"),
                ("Lostbelt No.3", "Lostbelt No.3 人智统合真国 SIN"),
                ("Lostbelt No.4", "Lostbelt No.4 创世灭亡轮回 由伽·刹多罗"),
                ("Lostbelt No.5", "Lostbelt No.5 神代巨神海洋 亚特兰蒂斯"),
                ("Lostbelt No.5", "Lostbelt No.5 星间都市山脉 奥林波斯"),
                ("-", "地狱界曼荼罗 平安京"),
                ("Lostbelt No.6", "Lostbelt No.6 妖精圆桌领域 阿瓦隆·勒·菲"),
                ("-", "死想显现界域 Traum"),
                ("Lostbelt No.7", "Lostbelt No.7 黄金树海纪行 纳维·米克特兰"),
                ("奏章Ⅰ", "奏章Ⅰ 虚数罗针内界 平面之月"),
                ("奏章Ⅱ", "奏章Ⅱ 不可逆废弃孔 伊底"),
                ("奏章Ⅲ", "奏章Ⅲ 新灵长后继战 原型肇始"),
                ("奏章Ⅳ", "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯"),
            ];
            let (_, src_full) = chapters[idx];
            let rendered = if use_ascii_roman {
                src_full
                    .replace('Ⅰ', "I")
                    .replace('Ⅱ', "II")
                    .replace('Ⅲ', "III")
                    .replace('Ⅳ', "IV")
            } else {
                src_full.to_string()
            };
            let frags: Vec<OcrFragment> = rendered
                .replace(' ', sep)
                .split('\n')
                .map(fragment)
                .collect();
            for (other_idx, (war, full)) in chapters.iter().enumerate() {
                prop_assert_eq!(
                    chapter_matches(&frags, war, full),
                    other_idx == idx,
                    "idx={} rendered={:?} vs other={} ({}, {})",
                    idx,
                    rendered,
                    other_idx,
                    war,
                    full
                );
            }
        }

        /// P2 (OC4 tall-map convergence & PanPlanner bounds):
        /// Starting anywhere on OC4's 2048×3440 tall map, `PanPlanner` MUST converge
        /// to any target spot within its dynamic drag budget with finite clamped drags.
        #[test]
        fn prop_p2_pan_planner_converges_on_oc4_tall_map(
            start_y in 680.0f64..3050.0f64,
            target_y in 680.0f64..3050.0f64,
        ) {
            let mk = |id, name: &str, x, y| MapSpot {
                id,
                name: name.into(),
                aliases: vec![],
                x,
                y,
                quests: vec![MapQuest {
                    id: id * 10,
                    name: "free".into(),
                    kind: "free".into(),
                }],
            };
            // Place evenly spaced anchor landmarks every 280px vertically across OC4's 3440px height.
            let mut spots: Vec<MapSpot> = (0..10)
                .map(|i| mk(40500 + i, &format!("地标{i}"), 1024.0, 500.0 + (i as f64) * 280.0))
                .collect();
            spots.push(mk(40590, "目标法庭", 1024.0, target_y));
            let map = ChapterMap {
                war: "奏章Ⅳ".into(),
                long_name: "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯".into(),
                image: None,
                width: 2048,
                height: 3440,
                spots,
            };
            let mut planner = PanPlanner::new(&map);
            let mut cam_x = 1024.0f64;
            let mut cam_y = start_y;
            let mut found = false;
            for _ in 0..24 {
                let rows: Vec<OcrFragment> = map
                    .spots
                    .iter()
                    .filter_map(|s| {
                        let sx = 0.5 + (s.x - cam_x) / 960.0;
                        let sy = 0.45 + (s.y - cam_y) / 540.0;
                        (sx >= 0.08 && sx <= 0.92 && sy >= 0.16 && sy <= 0.80).then(|| OcrFragment {
                            text: s.name.clone(),
                            ocr_confidence: 0.99,
                            region: NormRect { x: sx - 0.04, y: sy - 0.02, w: 0.08, h: 0.04 },
                        })
                    })
                    .collect();
                match planner
                    .next(&rows, &map, "目标法庭", &["目标法庭".into()], (1024.0, target_y), "err")
                    .unwrap()
                {
                    PanAction::Found(_) => {
                        found = true;
                        break;
                    }
                    PanAction::Drag(dx, dy) => {
                        prop_assert!(dx.is_finite() && dy.is_finite());
                        prop_assert!(dx.abs() <= 0.35 && dy.abs() <= 0.38);
                        cam_x = (cam_x - dx * 960.0).clamp(200.0, 1848.0);
                        cam_y = (cam_y - dy * 540.0).clamp(300.0, 3140.0);
                    }
                    PanAction::TapLayer(_) => {
                        prop_assert!(false, "OC4 2D map must not emit LB7 TapLayer");
                    }
                }
            }
            prop_assert!(
                found,
                "OC4 PanPlanner failed to converge from y={} to y={}",
                start_y,
                target_y
            );
        }

        /// P2 (Spot list bidirectional scroll):
        /// On an n-item quest list with viewport k and arbitrary initial offset,
        /// `ListingScroll` ALWAYS finds an existing exact title and ALWAYS terminates
        /// with `Locked` when absent without false-matching any sibling title.
        #[test]
        fn prop_p2_listing_scroll_finds_or_terminates_cleanly(
            total in 1usize..=10usize,
            window in 2usize..=4usize,
            start_offset in 0usize..=10usize,
            target_idx in 0usize..=11usize,
        ) {
            let max_offset = total.saturating_sub(window);
            let mut offset = start_offset.min(max_offset);
            let target_title = if target_idx < total {
                format!("自由关卡{target_idx}")
            } else {
                "未开放关卡".to_string()
            };
            let mut scroller = ListingScroll::default();
            let mut outcome_found = false;
            let mut outcome_locked = false;
            for _ in 0..28 {
                let mut rows = Vec::new();
                for (slot, idx) in (offset..(offset + window).min(total)).enumerate() {
                    let y = 0.18 + (slot as f64) * 0.18;
                    rows.push(OcrFragment {
                        text: format!("自由关卡{idx}"),
                        ocr_confidence: 0.99,
                        region: NormRect { x: 0.62, y, w: 0.20, h: 0.04 },
                    });
                    rows.push(OcrFragment {
                        text: "AP 0".into(),
                        ocr_confidence: 0.99,
                        region: NormRect { x: 0.62, y: y + 0.05, w: 0.06, h: 0.03 },
                    });
                }
                match scroller.next(&rows, &[], "学校", &target_title) {
                    ListingScrollAction::Found(_, Some(0)) => {
                        outcome_found = true;
                        break;
                    }
                    ListingScrollAction::Found(_, _) => {
                        prop_assert!(false, "expected AP 0 on matched row");
                    }
                    ListingScrollAction::Locked(_) => {
                        outcome_locked = true;
                        break;
                    }
                    ListingScrollAction::Wait | ListingScrollAction::Uncertain(_) => {
                        prop_assert!(false, "readable finite list must not return Wait/Uncertain");
                    }
                    ListingScrollAction::Scroll { upward } => {
                        if upward {
                            offset = offset.saturating_sub(window.saturating_sub(1).max(1));
                        } else {
                            offset = (offset + window.saturating_sub(1).max(1)).min(max_offset);
                        }
                    }
                }
            }
            if target_idx < total {
                prop_assert!(
                    outcome_found,
                    "expected to find existing quest {}/{}",
                    target_idx,
                    total
                );
            } else {
                prop_assert!(outcome_locked, "expected absent quest to terminate as Locked");
            }
        }

        #[test]
        fn prop_cleared_banner_never_skips_when_any_badge_or_missing_complete_or_clipped(
            banner_top_y in 0.14f64..0.64f64,
            has_cv_badge in any::<bool>(),
            cv_suspect in any::<bool>(),
            has_ocr_digit in any::<bool>(),
            has_complete_below in any::<bool>(),
            has_complete_above in any::<bool>(),
            cv_available in any::<bool>(),
        ) {
            let at = |text: &str, x: f64, y: f64, w: f64, h: f64| OcrFragment {
                text: text.into(),
                ocr_confidence: 0.99,
                region: NormRect { x, y, w, h },
            };
            let war = "Lostbelt No.1";
            let full = "Lostbelt No.1\n永久冻土帝国 阿纳斯塔西娅";
            let mut banners = vec![
                at("Lostbelt No.1", 0.526, banner_top_y, 0.142, 0.040),
                at("永久冻土帝国", 0.597, banner_top_y + 0.051, 0.151, 0.056),
                at("阿纳斯塔西娅", 0.574, banner_top_y + 0.099, 0.196, 0.074),
            ];
            let hy = banner_top_y + 0.020;
            if has_complete_above && hy > 0.10 {
                banners.push(at("-完成-", 0.535, (hy - 0.09).max(0.01), 0.080, 0.048));
            }
            if has_complete_below {
                banners.push(at("-完成-", 0.835, hy + 0.145, 0.080, 0.048));
            }
            let badge_y = hy + 0.028;
            if has_ocr_digit {
                banners.push(at("4", 0.928, badge_y - 0.022, 0.024, 0.044));
            }
            let cv_badges_vec = if has_cv_badge {
                vec![TerminalBannerBadge {
                    x: 0.942,
                    y: badge_y,
                    w: 0.031,
                    h: 0.054,
                    circularity: if cv_suspect { 0.0 } else { 0.88 },
                    suspect: cv_suspect,
                }]
            } else {
                vec![]
            };
            let cv_opt = cv_available.then_some(cv_badges_vec.as_slice());
            let hit = banner_match(&banners, war, full).unwrap();
            let verdict = evaluate_banner_clear_status(&hit, &banners, cv_opt);

            // Hard safety invariant: NEVER return ConfirmedCleared if CV is missing,
            // ANY badge (normal, suspect, or OCR digit) exists, or `-完成-` below is absent!
            if !cv_available || has_cv_badge || has_ocr_digit || !has_complete_below {
                prop_assert_ne!(verdict, BannerClearVerdict::ConfirmedCleared);
            }
            if cv_available && (has_cv_badge || has_ocr_digit) {
                prop_assert_eq!(verdict, BannerClearVerdict::HasUnread);
            }
            if cv_available && !has_cv_badge && !has_ocr_digit && has_complete_below && hy + 0.028 - 0.055 >= 0.130 {
                prop_assert_eq!(verdict, BannerClearVerdict::ConfirmedCleared);
            }
        }
    }
}

#[test]
fn transition_frame_with_menu_and_empty_hud_waits_instead_of_aborting() {
    // Reproduces live BlueStacks back_t17.png: returning to Terminal shows 菜单
    // 0.3-0.6s before 通知 / 活动报酬 / banners finish sliding in.
    let lb1 = ChapterMap {
        war: "Lostbelt No.1".into(),
        long_name: "Lostbelt No.1\n永久冻土帝国 阿纳斯塔西娅".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![],
    };
    let mut route = ChapterRoute::with_skip_cleared_banner(true);
    let fade_in_frame = MenuObservation {
        header: vec![],
        buttons: vec![],
        banners: vec![],
        menu: true,
        menu_score: 0.,
        terminal: false,
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    // Up to 7 consecutive empty-HUD frames wait cleanly without error.
    for _ in 0..7 {
        assert!(matches!(
            route.next_typed(&fade_in_frame, &lb1, &[]),
            Ok(RouteAction::Wait)
        ));
    }
    // Once Terminal settles with event-active 活动报酬 + 通知, route recovers immediately!
    let settled_terminal = MenuObservation {
        header: vec![fragment("活动报酬"), fragment("Reward")],
        buttons: vec![fragment("< 通知")],
        banners: vec![fragment("Ordeal Call III")],
        menu: true,
        menu_score: 0.,
        terminal: super::runtime::is_cn_terminal(false, true, &[fragment("< 通知")]),
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    assert!(settled_terminal.terminal);
    assert!(matches!(
        route.next_typed(&settled_terminal, &lb1, &[]),
        Ok(RouteAction::Scroll { upward: false })
    ));

    // Sustained empty HUD (>= 8 frames) still aborts safely rather than spinning forever.
    let mut route_stuck = ChapterRoute::default();
    for _ in 0..7 {
        assert!(matches!(
            route_stuck.next_typed(&fade_in_frame, &lb1, &[]),
            Ok(RouteAction::Wait)
        ));
    }
    assert!(matches!(
        route_stuck.next_typed(&fade_in_frame, &lb1, &[]),
        Err(NavError::Uncertain(msg)) if msg.contains("请从国服终端或章节地图开始定位")
    ));
}

#[test]
fn terminal_cleared_chapter_auto_skip_handles_live_lb1_lb4_lb5_and_recenter_safely() {
    let at = |text: &str, x: f64, y: f64, w: f64, h: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.99,
        region: NormRect { x, y, w, h },
    };
    let lb1 = ChapterMap {
        war: "Lostbelt No.1".into(),
        long_name: "Lostbelt No.1\n永久冻土帝国 阿纳斯塔西娅".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![],
    };
    // 1. Live bs_bug_now.png layout: LB1 near bottom (y=0.704..0.878), `-完成-` hidden behind 菜单.
    let bs_bug_now_banners = vec![
        at("Lostbelt No.1", 0.527, 0.704, 0.141, 0.037),
        at("永久冻土帝国", 0.597, 0.752, 0.150, 0.056),
        at("阿纳斯塔西娅", 0.573, 0.798, 0.197, 0.080),
        at("菜单", 0.896, 0.876, 0.054, 0.058),
    ];
    // Tap point must prefer the banner body (`永久冻土帝国` cy=0.780) over the outside header (`Lostbelt No.1` cy=0.722)!
    let hit = banner_match(&bs_bug_now_banners, &lb1.war, &lb1.long_name).unwrap();
    assert!(
        (hit.tap.y - 0.780).abs() < 0.005,
        "expected tap inside banner body, got y={:.3}",
        hit.tap.y
    );

    // With skip_cleared_banner=false (normal farming), taps LB1 immediately instead of skipping!
    let mut normal_route = ChapterRoute::default();
    let obs_bug_now = MenuObservation {
        header: vec![fragment("活动报酬")],
        buttons: vec![fragment("通知")],
        banners: bs_bug_now_banners.clone(),
        menu: true,
        menu_score: 0.,
        terminal: true,
        map_spots_confirmed: false,
        terminal_badges: Some(vec![]),
    };
    assert!(matches!(
        normal_route.next_typed(&obs_bug_now, &lb1, &[]),
        Ok(RouteAction::Tap(_))
    ));

    // With skip_cleared_banner=true (0 AP queue): first scrolls once to lift LB1 clear of 菜单,
    // then on term_0_now.png (`-完成-` visible, 0 orange badges) returns ChapterAlreadyCleared!
    let mut clear_route = ChapterRoute::with_skip_cleared_banner(true);
    assert!(matches!(
        clear_route.next_typed(&obs_bug_now, &lb1, &[]),
        Ok(RouteAction::Scroll { upward: false })
    ));
    let term_0_now_obs = MenuObservation {
        header: vec![fragment("活动报酬")],
        buttons: vec![fragment("通知")],
        banners: vec![
            at("-完成-", 0.536, 0.136, 0.080, 0.047), // LB2 above
            at("Lostbelt No.1", 0.526, 0.210, 0.142, 0.040),
            at("永久冻土帝国", 0.597, 0.261, 0.151, 0.056),
            at("阿纳斯塔西娅", 0.574, 0.309, 0.196, 0.074),
            at("-完成-", 0.839, 0.370, 0.076, 0.048), // LB1 own -完成-
        ],
        menu: true,
        menu_score: 0.,
        terminal: true,
        map_spots_confirmed: false,
        terminal_badges: Some(vec![]),
    };
    assert!(matches!(
        clear_route.next_typed(&term_0_now_obs, &lb1, &[]),
        Err(NavError::ChapterAlreadyCleared(_))
    ));

    // 2. If scrolling once didn't expose `-完成-` (e.g. already at list bottom), recentering
    // does NOT loop — it falls back safely to tapping the banner!
    let mut no_loop_route = ChapterRoute::with_skip_cleared_banner(true);
    assert!(matches!(
        no_loop_route.next_typed(&obs_bug_now, &lb1, &[]),
        Ok(RouteAction::Scroll { upward: false })
    ));
    assert!(matches!(
        no_loop_route.next_typed(&obs_bug_now, &lb1, &[]),
        Ok(RouteAction::Tap(_))
    ));

    // 3. Live term_1_up1.png layout: LB4 top-clipped (only line 2 `由伽·刹多罗` at cy=0.197 + `-完成-` at 0.250).
    // Its badge zone could be clipped off-screen above 0.130 -> MUST scroll upward to verify, NEVER false-skip!
    let lb4 = ChapterMap {
        war: "Lostbelt No.4".into(),
        long_name: "Lostbelt No.4\n创世灭亡轮回 由伽·刹多罗".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![],
    };
    let lb4_clipped_obs = MenuObservation {
        header: vec![fragment("活动报酬")],
        buttons: vec![fragment("通知")],
        banners: vec![
            at("由伽·刹多罗", 0.687, 0.158, 0.190, 0.077),
            at("-完成-", 0.535, 0.227, 0.081, 0.047),
        ],
        menu: true,
        menu_score: 0.,
        terminal: true,
        map_spots_confirmed: false,
        terminal_badges: Some(vec![]),
    };
    let mut lb4_route = ChapterRoute::with_skip_cleared_banner(true);
    assert!(matches!(
        lb4_route.next_typed(&lb4_clipped_obs, &lb4, &[]),
        Ok(RouteAction::Scroll { upward: true })
    ));

    // 4. Live term_2_up2.png layout: LB5 Atlantis with orange `(4)` badge at y=0.433 -> MUST enter immediately!
    let lb5_atl = ChapterMap {
        war: "Lostbelt No.5".into(),
        long_name: "Lostbelt No.5\n神代巨神海洋 亚特兰蒂斯".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![],
    };
    let lb5_atl_obs = MenuObservation {
        header: vec![fragment("活动报酬")],
        buttons: vec![fragment("通知")],
        banners: vec![
            at("Lostbelt No.5", 0.527, 0.386, 0.144, 0.039),
            at("4", 0.932, 0.413, 0.017, 0.040),
            at("神代巨神海洋", 0.602, 0.437, 0.151, 0.056),
            at("亚特兰蒂斯", 0.597, 0.486, 0.159, 0.069),
            at("-完成-", 0.831, 0.557, 0.087, 0.050),
        ],
        menu: true,
        menu_score: 0.,
        terminal: true,
        map_spots_confirmed: false,
        terminal_badges: Some(vec![TerminalBannerBadge {
            x: 0.942,
            y: 0.433,
            w: 0.031,
            h: 0.054,
            circularity: 0.888,
            suspect: false,
        }]),
    };
    let mut atl_route = ChapterRoute::with_skip_cleared_banner(true);
    assert!(matches!(
        atl_route.next_typed(&lb5_atl_obs, &lb5_atl, &[]),
        Ok(RouteAction::Tap(_))
    ));

    // 5. Adjacent `-完成-` ABOVE target banner (LB4's -完成- above LB3) MUST NOT satisfy LB3!
    let lb3 = ChapterMap {
        war: "Lostbelt No.3".into(),
        long_name: "Lostbelt No.3\n人智统合真国 SIN".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![],
    };
    let lb3_only_above_complete = MenuObservation {
        header: vec![fragment("活动报酬")],
        buttons: vec![fragment("通知")],
        banners: vec![
            at("-完成-", 0.535, 0.227, 0.081, 0.047), // LB4's -完成- above LB3!
            at("Lostbelt No.3", 0.528, 0.294, 0.144, 0.040),
            at("人智统合真国", 0.604, 0.344, 0.143, 0.058),
            at("SIN", 0.627, 0.394, 0.096, 0.072),
        ],
        menu: true,
        menu_score: 0.,
        terminal: true,
        map_spots_confirmed: false,
        terminal_badges: Some(vec![]),
    };
    let mut lb3_route = ChapterRoute::with_skip_cleared_banner(true);
    assert!(matches!(
        lb3_route.next_typed(&lb3_only_above_complete, &lb3, &[]),
        Ok(RouteAction::Tap(_))
    ));
}

#[test]
fn lb5_bottom_band_spot_hud_filtering_and_sunken_locked_island() {
    let mk_spot = |id, name: &str, x, y| MapSpot {
        id,
        name: name.into(),
        aliases: vec![],
        x,
        y,
        quests: vec![MapQuest {
            id: 93030600 + (id % 100),
            name: format!("{name}自由关"),
            kind: "free".into(),
        }],
    };
    let frag = |text: &str, conf: f64, cx: f64, cy: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: conf,
        region: NormRect {
            x: cx - 0.04,
            y: cy - 0.02,
            w: 0.08,
            h: 0.04,
        },
    };
    let lb5_map = ChapterMap {
        war: "Lostbelt No.5".into(),
        long_name: "Lostbelt No.5\n神代巨神海洋 亚特兰蒂斯".into(),
        image: None,
        width: 2048,
        height: 1440,
        spots: vec![
            mk_spot(30560, "起航点", 1759.0, 816.0),
            mk_spot(30561, "赫斯提亚岛", 1526.0, 754.0),
            mk_spot(30562, "赫卡忒岛", 1263.0, 406.0),
            mk_spot(30564, "阿斯特赖亚岛", 592.0, 484.0),
            mk_spot(30567, "涅墨西斯岛", 1025.0, 930.0),
            mk_spot(30570, "塔那托斯岛", 709.0, 724.0),
        ],
    };

    // 1. Live LB5 起航点 sits at (0.778, 0.878): MUST be inside MAP_BODY_AREA,
    // clear of both Master HUD and 菜单, and returned directly as PanAction::Found.
    let [_, map_y, _, map_h] = MAP_BODY_AREA;
    assert!(
        map_y + map_h >= 0.94,
        "MAP_BODY_AREA must include open bottom-band spots like 起航点 (y≈0.878)"
    );
    let qihang_rows = vec![
        frag("赫卡忒岛", 0.998, 0.294, 0.160),
        frag("赫斯提亚岛", 0.999, 0.551, 0.765),
        frag("起航点", 1.000, 0.778, 0.878),
        frag("802", 1.000, 0.212, 0.811),
        frag("菜单", 0.997, 0.927, 0.906),
    ];
    let mut planner = PanPlanner::new(&lb5_map);
    let found = planner
        .next(
            &qihang_rows,
            &lb5_map,
            "起航点",
            &["起航点".into()],
            (1759.0, 816.0),
            "unreachable",
        )
        .unwrap();
    assert!(
        matches!(found, PanAction::Found(pt) if !is_map_hud_zone(pt) && (pt.y - 0.878).abs() < 0.01),
        "expected immediate Found for unobstructed bottom-band 起航点, got {found:?}"
    );

    // 2. Spot behind bottom-right 菜单 (e.g. 涅墨西斯岛 at 0.88, 0.92) MUST recenter
    // up-left (dx < 0, dy < 0) up to 2 times and NEVER tap 菜单.
    let br_rows = vec![frag("涅墨西斯岛", 0.99, 0.88, 0.92)];
    assert!(is_bottom_right_map_hud(crate::screen::Point::new(0.88, 0.92)));
    let mut br_planner = PanPlanner::new(&lb5_map);
    for _ in 0..2 {
        let act = br_planner
            .next(
                &br_rows,
                &lb5_map,
                "涅墨西斯岛",
                &["涅墨西斯岛".into()],
                (1025.0, 930.0),
                "unreachable",
            )
            .unwrap();
        assert!(
            matches!(act, PanAction::Drag(dx, dy) if dx < 0.0 && dy < 0.0),
            "bottom-right HUD spot must recenter up-left, got {act:?}"
        );
    }
    assert!(matches!(
        br_planner.next(
            &br_rows,
            &lb5_map,
            "涅墨西斯岛",
            &["涅墨西斯岛".into()],
            (1025.0, 930.0),
            "unreachable",
        ),
        Err(NavError::Uncertain(_))
    ));

    // 3. Static Master HUD & 菜单 text over empty ocean MUST NOT falsely trigger
    // visited-state stall before EXPLORE_DRAGS run.
    let hud_only_rows = vec![
        frag("802", 1.000, 0.212, 0.811),
        frag("111", 1.000, 0.276, 0.811),
        frag("等级186/190", 0.999, 0.229, 0.872),
        frag("菜单", 0.998, 0.927, 0.905),
    ];
    let mut hud_planner = PanPlanner::new(&lb5_map);
    for step in 0..3 {
        let act = hud_planner
            .next(
                &hud_only_rows,
                &lb5_map,
                "起航点",
                &["起航点".into()],
                (1759.0, 816.0),
                "unreachable",
            )
            .unwrap_or_else(|e| panic!("HUD-only frame stalled prematurely at step {step}: {e:?}"));
        assert!(matches!(act, PanAction::Drag(_, _)));
    }

    // 4. Stalled pan regression: even when frame 1 has a low-conf fragment near the
    // projected target and frame 2 drops it while the anchor stays put, PanPlanner
    // tries ONE bounded boosted drag and then terminates with NavError::Uncertain
    // (NEVER SpotLocked — map projection absence must never auto-skip a quest).
    let stall_frame_1 = vec![
        frag("赫斯提亚岛", 0.999, 0.50, 0.42),
        frag("起航", 0.72, 0.743, 0.535),
    ];
    let stall_frame_2 = vec![frag("赫斯提亚岛", 0.999, 0.50, 0.42)];
    let mut stall_planner = PanPlanner::new(&lb5_map);
    let first_drag = stall_planner
        .next(
            &stall_frame_1,
            &lb5_map,
            "起航点",
            &["起航点".into()],
            (1759.0, 816.0),
            "unreachable",
        )
        .unwrap();
    let boosted_drag = stall_planner
        .next(
            &stall_frame_2,
            &lb5_map,
            "起航点",
            &["起航点".into()],
            (1759.0, 816.0),
            "unreachable",
        )
        .unwrap();
    match (first_drag, boosted_drag) {
        (PanAction::Drag(dx1, dy1), PanAction::Drag(dx2, dy2)) => {
            assert!(dx2.abs() >= dx1.abs() && dx2.abs() <= 0.34);
            assert!(dy2.abs() >= dy1.abs() && dy2.abs() <= 0.34);
        }
        other => panic!("expected normal drag then boosted retry drag, got {other:?}"),
    }
    let stall_verdict = stall_planner.next(
        &stall_frame_2,
        &lb5_map,
        "起航点",
        &["起航点".into()],
        (1759.0, 816.0),
        "unreachable",
    );
    assert!(
        matches!(stall_verdict, Err(NavError::Uncertain(_))),
        "exhausted stall retry must return Uncertain (never SpotLocked), got {stall_verdict:?}"
    );

    // 5. Unseen/hidden island at map center (e.g. 塔那托斯岛) must remain fail-closed
    // Uncertain (never infer SpotLocked from map projection alone), AND total drags
    // issued including stall retries must stay strictly <= max_pans.
    let centered_empty = vec![frag("涅墨西斯岛", 0.998, 0.829, 0.831)];
    let mut absent_planner = PanPlanner::new(&lb5_map);
    let mut issued = 0usize;
    let final_err = loop {
        match absent_planner.next(
            &centered_empty,
            &lb5_map,
            "塔那托斯岛",
            &["塔那托斯岛".into()],
            (709.0, 724.0),
            "unreachable",
        ) {
            Ok(PanAction::Drag(_, _)) => {
                issued += 1;
                assert!(issued <= 18, "LB5 drags_issued exceeded max_pans=18");
            }
            Ok(other) => panic!("unexpected action on empty center: {other:?}"),
            Err(err) => break err,
        }
    };
    assert!(
        matches!(final_err, NavError::Uncertain(_)),
        "map-projection absence must fail closed as Uncertain, got {final_err:?}"
    );

    // 5b. Full-budget enforcement: mixing recenter, normal drags, and a boosted stall
    // retry across distinct anchor positions MUST cap total drags strictly at max_pans=18.
    let mut budget_planner = PanPlanner::new(&lb5_map);
    let mut total_drags = 0usize;
    let budget_err = loop {
        let rows = if total_drags == 0 {
            vec![frag("起航点", 0.999, 0.88, 0.92)] // triggers bottom-right recenter drag
        } else {
            // Repeat step 2's exact position on step 3 to exercise boosted stall retry;
            // keep 赫卡忒岛 (1263,406) far from 起航点 (1759,816) so every step wants a drag.
            let step = if total_drags == 3 { 2 } else { total_drags };
            let x = 0.14 + ((step % 6) as f64) * 0.07;
            let y = 0.20 + ((step / 6) as f64) * 0.14;
            vec![frag("赫卡忒岛", 0.999, x, y)]
        };
        match budget_planner.next(
            &rows,
            &lb5_map,
            "起航点",
            &["起航点".into()],
            (1759.0, 816.0),
            "unreachable",
        ) {
            Ok(PanAction::Drag(_, _)) => total_drags += 1,
            Ok(other) => panic!("expected Drag or budget Uncertain, got {other:?}"),
            Err(err) => break err,
        }
    };
    assert_eq!(total_drags, 18, "total drags including recenter & stall retry must equal max_pans=18");
    assert!(matches!(budget_err, NavError::Uncertain(_)));

    // 6. Swipe endpoints & live 起航点 tap stay clear of all HUD zones even under ±6px
    // humanized touch jitter across 1280×720 and 1920×1080 resolutions.
    let qihang_plaque = crate::screen::Point::new(0.778, 0.878);
    let qihang_icon = spot_tap_point(qihang_plaque);
    for (w, h) in [(1280.0f64, 720.0f64), (1920.0, 1080.0)] {
        let jx = 6.0 / w;
        let jy = 6.0 / h;
        for sx in [-1.0, 0.0, 1.0] {
            for sy in [-1.0, 0.0, 1.0] {
                for base in [qihang_plaque, qihang_icon] {
                    let jittered = crate::screen::Point::new(base.x + sx * jx, base.y + sy * jy);
                    assert!(
                        !is_map_hud_zone(jittered),
                        "jittered 起航点 tap {jittered:?} hit HUD at {w}x{h}"
                    );
                }
            }
        }
        for dx in [-0.34, -0.20, 0.0, 0.20, 0.34] {
            for dy in [-0.34, -0.20, 0.0, 0.20, 0.34] {
                let (from, to) = map_pan_swipe_endpoints(dx, dy);
                for base in [from, to] {
                    for sx in [-1.0, 1.0] {
                        for sy in [-1.0, 1.0] {
                            let pt = crate::screen::Point::new(base.x + sx * jx, base.y + sy * jy);
                            assert!(!is_map_hud_zone(pt), "jittered swipe {pt:?} hit HUD for ({dx},{dy})");
                            assert!(pt.x >= 0.12 && pt.x < 0.85, "jittered swipe x out of interior: {pt:?}");
                            assert!(pt.y >= 0.14 && pt.y <= 0.80, "jittered swipe y out of interior: {pt:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn fresh_resource_dialog_blocks_even_an_unchanged_zero_ap_card() {
    use super::free_card::same_zero_ap_card;
    use super::map_view::check_resource_modal;
    use crate::commands::automation::cn_nav::arbitrate_cn_modal;
    use crate::screen::{Point, Screen};
    let point = Point::new(0.70, 0.31);
    let unchanged = Some((point, Some(0)));
    let can_enter = |screen, body: &[OcrFragment]| {
        check_resource_modal(arbitrate_cn_modal(screen, body, &[], &[], &[]))?;
        Ok::<_, String>(same_zero_ap_card(point, unchanged))
    };
    assert!(can_enter(None, &[]).unwrap());
    assert!(can_enter(Some(Screen::APRecovery), &[]).is_err());
    assert!(can_enter(None, &[fragment("使用圣晶石继续战斗")]).is_err());
}

#[test]
fn probed_card_reuse_rejects_changed_position_price_and_unknown_price() {
    use super::free_card::{same_ap_card, same_zero_ap_card};
    use crate::screen::Point;
    let point = Point::new(0.70, 0.31);
    assert!(same_zero_ap_card(point, Some((point, Some(0)))));
    assert!(same_ap_card(point, 21, Some((point, Some(21)))));
    assert!(!same_ap_card(point, 21, Some((point, Some(22)))));
    assert!(!same_ap_card(point, 21, Some((point, None))));
    for row in [
        None,
        Some((point, None)),
        Some((point, Some(20))),
        Some((Point::new(0.70, 0.55), Some(0))),
        Some((Point::new(0.50, 0.31), Some(0))),
    ] {
        assert!(!same_zero_ap_card(point, row));
    }
}

#[test]
fn imaginary_voyage_alias_resolves_both_archive_and_legacy_chapter() {
    assert_eq!(archive_for("幻想急航", ""), Some(ARCHIVE_MAIN_INTERLUDE));
    let banner = [fragment("虚数大海战 幻想急航 ～上浮吧鹦鹉螺号～")];
    assert!(pick_uncompleted_main_interlude_banner(&banner).is_some());
    assert!(banner_match(&[fragment("幻想急航")], "凹型虚数怪理", "幻想海沟").is_some());
}

#[test]
fn menu_obscures_tunguska_badge_until_the_third_row_scrolls_up() {
    let at = |text: &str, x, y, h| OcrFragment {
        text: text.into(),
        ocr_confidence: 0.99,
        region: NormRect { x, y, w: 0.16, h },
    };
    let clipped = [
        at("死想显现界域", 0.53, 0.497, 0.056),
        at("-完成-", 0.83, 0.584, 0.050),
        at("非灵长生存圈", 0.57, 0.720, 0.048),
        at("通古斯卡·圣域", 0.57, 0.775, 0.065),
        at("菜单", 0.89, 0.876, 0.058),
    ];
    assert!(pick_uncompleted_main_interlude_banner(&clipped).is_none());
    let visible = [
        at("通古斯卡·圣域", 0.57, 0.475, 0.065),
        at("-完成-", 0.83, 0.55, 0.050),
    ];
    assert!(pick_uncompleted_main_interlude_banner(&visible).is_none());
    assert!(pick_uncompleted_main_interlude_banner(&visible[..1]).is_some());
}

#[test]
fn short_location_requires_a_unique_name_on_a_confirmed_listing() {
    let close = Point::new(0.05, 0.06);
    use super::map_view::verify_open_listing;
    let mut map = target_map();
    map.spots = vec![MapSpot {
        id: 1,
        name: "学校".into(),
        aliases: vec![],
        x: 0.,
        y: 0.,
        quests: vec![],
    }];
    let at = |s, conf| OcrFragment {
        ocr_confidence: conf,
        ..fragment(s)
    };
    for name in ["锚点", "自家", "学校"] {
        let names = [name.to_owned()];
        let mut observations = 0;
        let mut waits = 0;
        let found = verify_open_listing(
            &map,
            name,
            &names,
            |_| {
                observations += 1;
                Ok(match observations {
                    1 => None,
                    2 => Some((close, vec![at(name, 0.81)])),
                    _ => Some((close, vec![at(name, 0.82)])),
                })
            },
            || {
                waits += 1;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(found, OpenListingOutcome::Matched);
        assert_eq!((observations, waits), (3, 2));
        assert!(spot_point(&[at(name, 0.81)], &names, &map).is_none());
        let header = [fragment("三位一体·梅塔特洛尼俄斯")];
        let close = [fragment("关闭")];
        assert!(matches!(
            ListingRoute::default().next(&header, &close, &[at(name, 0.85)], &[], &map, &names),
            Ok(ListingAction::Read)
        ));
        assert!(matches!(
            ListingRoute::default().next(
                &header,
                &close,
                &[at("学校", 0.83)],
                &[],
                &map,
                &["锚点".into()]
            ),
            Ok(ListingAction::Close(_))
        ));
    }
    for (name, rows) in [
        ("自家", vec![at("自家附近", 0.99)]),
        ("自家", vec![at("自家", 0.85), at("学校", 0.98)]),
        ("学校", vec![at("学校", 0.819)]),
        ("旧校舍", vec![at("旧校舍", 0.89)]),
    ] {
        let mut frames = 0;
        assert!(verify_open_listing(
            &map,
            name,
            &[name.to_owned()],
            |_| {
                frames += 1;
                Ok(Some((close, rows.clone())))
            },
            || Ok(())
        )
        .is_err());
        assert_eq!(frames, 3);
    }
    assert!(verify_open_listing(
        &map,
        "学校",
        &["学校".into()],
        |_| Ok(None),
        || Err("已停止".into())
    )
    .is_err());
}

#[test]
fn split_plaque_requires_adjacent_confident_fragments_and_one_known_spot() {
    use super::readings::listing_spot_matches;
    let mut map = target_map();
    map.spots.push(MapSpot {
        id: 1,
        name: "雅嘎·莫斯科".into(),
        aliases: vec![],
        x: 0.,
        y: 0.,
        quests: vec![],
    });
    let names = ["雅嘎·瑟乔夫卡".to_owned()];
    let part = |text, x, y, confidence| OcrFragment {
        region: NormRect {
            x,
            y,
            w: 0.08,
            h: 0.04,
        },
        ocr_confidence: confidence,
        ..fragment(text)
    };
    let read = |rows: &[OcrFragment]| listing_spot_matches(rows, &map, &names);
    for x in [0.17, 0.21] {
        assert_eq!(
            read(&[
                part("瑟乔夫卡", x, 0.41, 0.85),
                part("雅嘎", 0.10, 0.40, 0.91),
            ]),
            Some(true)
        );
    }
    for (x, y, confidence) in [
        (0.25, 0.4, 0.99),
        (0.15, 0.4, 0.99),
        (0.20, 0.43, 0.99),
        (0.20, 0.4, 0.84),
    ] {
        assert_eq!(
            read(&[
                part("雅嘎", 0.10, 0.4, 0.99),
                part("瑟乔夫卡", x, y, confidence),
            ]),
            None
        );
    }
    let mut rows = vec![
        part("雅嘎", 0.10, 0.60, 0.99),
        part("莫斯科", 0.20, 0.60, 0.99),
    ];
    assert_eq!(read(&rows), Some(false));
    rows.extend([
        part("雅嘎", 0.10, 0.4, 0.99),
        part("瑟乔夫卡", 0.20, 0.4, 0.99),
    ]);
    assert_eq!(read(&rows), None);

    let mixed = [
        part("雅嘎·瑟乔夫卡", 0.08, 0.4, 0.99),
        part("雅嘎", 0.10, 0.6, 0.99),
        part("·", 0.18, 0.6, 0.21),
        part("莫斯科", 0.27, 0.6, 0.99),
    ];
    assert_eq!(read(&mixed[1..]), Some(false));
    assert!(matches!(
        super::readings::listing_plaque(&mixed, &map, &names),
        super::readings::ListingPlaque::Ambiguous
    ));
}

#[test]
fn listing_deduplicates_the_same_plaque_and_stops_at_the_first_readable_crop() {
    use super::readings::{listing_plaque, ListingPlaque};
    use super::map_view::read_listing_plaque;
    let mut map = oc3_sample_map();
    map.spots[0].name = "风穴冰窟".into();
    let names = ["锚点".to_owned()];
    let foreground = fragment("锚点");
    let mut background = foreground.clone();
    background.region.y = 0.59;
    assert_eq!(
        listing_plaque(&[foreground.clone(), background], &map, &names),
        ListingPlaque::Unique(true)
    );
    assert_eq!(
        listing_plaque(&[foreground.clone(), fragment("风穴冰窟")], &map, &names),
        ListingPlaque::Ambiguous
    );
    let core = [0.14, 0.63, 0.27, 0.10];
    let normal = [0.11, 0.565, 0.33, 0.215];
    for expected in [vec![core], vec![core, normal]] {
        let mut areas = vec![];
        let rows = read_listing_plaque(&map, &names, true, |area| {
            areas.push(area);
            Ok(if areas.len() == expected.len() {
                vec![foreground.clone()]
            } else {
                vec![]
            })
        })
        .unwrap();
        assert_eq!(areas, expected);
        assert_eq!(
            listing_plaque(&rows, &map, &names),
            ListingPlaque::Unique(true)
        );
    }
}

#[test]
fn wrong_icon_drawer_closes_once_before_one_verified_label_tap() {
    use super::map_view::{open_spot_at, verify_open_listing};
    let mut map = oc3_sample_map();
    map.spots[0].name = "风穴冰窟".into();
    let target = Point::new(0.45, 0.56);
    let close = Point::new(0.07, 0.05);
    for (button, second) in [
        ("返回", "锚点"),
        ("返回", "风穴冰窟"),
        ("返回", ""),
        ("关闭", "锚点"),
    ] {
        let mut taps = vec![];
        let result = open_spot_at(
            &mut taps,
            "锚点",
            target,
            |taps, point| {
                taps.push(point);
                let plaque = if point == target {
                    second
                } else {
                    "风穴冰窟"
                };
                verify_open_listing(
                    &map,
                    "锚点",
                    &["锚点".into()],
                    |_| Ok(Some((close, vec![fragment(plaque)]))),
                    || Ok(()),
                )
            },
            |taps, point| {
                taps.push(point);
                Ok(vec![fragment(button)])
            },
        );
        let mut expected = vec![spot_tap_point(target), close];
        if button == "返回" {
            expected.push(target);
        }
        assert_eq!(taps, expected);
        if button == "返回" && second == "锚点" {
            assert!(result.unwrap());
        } else {
            assert_eq!(
                result.unwrap_err().into_message(),
                "未能核对「锚点」的关卡列表，请查看模拟器"
            );
        }
    }
    for unsafe_target in [Point::new(0.12, 0.88), Point::new(0.50, 0.12)] {
        assert!(open_spot_at(
            &mut (),
            "锚点",
            unsafe_target,
            |_, _| Ok(OpenListingOutcome::WrongSpot(close)),
            |_, _| panic!("unsafe fallback"),
        )
        .is_err());
    }
}

#[test]
fn only_last_confirmed_drawer_read_can_widen_the_plaque_area() {
    use super::map_view::{read_listing_plaque, verify_open_listing};
    let mut map = target_map();
    map.spots.push(MapSpot {
        id: 2,
        name: "其他地点".into(),
        aliases: vec![],
        x: 0.,
        y: 0.,
        quests: vec![],
    });
    let name = "雅嘎·瑟乔夫卡";
    let names = [name.to_string()];
    for ambiguous in [false, true] {
        let mut areas = Vec::new();
        let result = verify_open_listing(
            &map,
            name,
            &names,
            |last| {
                read_listing_plaque(&map, &names, last, |area| {
                    areas.push(area);
                    if area == [0.04, 0.24, 0.44, 0.60] {
                        let mut hits = vec![fragment(name)];
                        if ambiguous {
                            hits.push(fragment("其他地点"));
                        }
                        return Ok(hits);
                    }
                    Ok(vec![])
                })
                .map(|rows| Some((Point::new(0.05, 0.06), rows)))
            },
            || Ok(()),
        );
        assert_eq!(areas.len(), 7);
        assert_eq!(
            areas[..6],
            [[0.14, 0.63, 0.27, 0.10], [0.11, 0.565, 0.33, 0.215]].repeat(3)
        );
        assert_eq!(areas[6], [0.04, 0.24, 0.44, 0.60]);
        if ambiguous {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap(), OpenListingOutcome::Matched);
        }
    }
    for narrow in [
        vec![fragment("其他地点")],
        vec![fragment(name), fragment("其他地点")],
    ] {
        let mut reads = 0;
        read_listing_plaque(&map, &names, true, |_| {
            reads += 1;
            Ok(narrow.clone())
        })
        .unwrap();
        assert_eq!(reads, 1);
    }
    assert_eq!(
        verify_open_listing(&map, name, &names, |_| Ok(None), || Ok(())).unwrap(),
        OpenListingOutcome::NotOpened
    );
}

#[test]
fn already_open_listing_checks_wide_plaque_only_on_last_wait_before_closing() {
    let map = target_map();
    let names = ["雅嘎·瑟乔夫卡".to_string()];
    let header = [fragment(&map.long_name)];
    let close = [fragment("关闭")];
    let mut route = ListingRoute::default();
    for attempt in 0..3 {
        let mut areas = Vec::new();
        let rows = route
            .read_plaque(&map, &names, |area| {
                areas.push(area);
                if area == [0.04, 0.24, 0.44, 0.60] {
                    Ok(vec![fragment(&names[0])])
                } else {
                    Ok(vec![])
                }
            })
            .unwrap();
        let action = route
            .next(&header, &close, &rows, &[], &map, &names)
            .unwrap();
        if attempt < 2 {
            assert_eq!(areas.len(), 2);
            assert!(matches!(action, ListingAction::Wait));
        } else {
            assert_eq!(areas.len(), 3);
            assert!(matches!(action, ListingAction::Read));
        }
        assert!(!route.closing);
    }
}

#[test]
fn free_card_requires_one_confident_canonical_title() {
    use super::readings::resolve_free_card_title;
    let mut rows = vec![fragment("关卡II"), fragment("关卡Ⅲ"), fragment("关卡III")];
    rows[1].ocr_confidence = 0.90;
    rows[2].ocr_confidence = 0.89;
    assert_eq!(resolve_free_card_title(&mut rows, "关卡III").unwrap(), Some(1));
    rows[2].ocr_confidence = 0.90;
    assert!(resolve_free_card_title(&mut rows, "关卡III")
        .unwrap_err()
        .contains("不唯一"));
    assert_eq!(resolve_free_card_title(&mut rows, "关卡IV").unwrap(), None);
}

fn probed_free_quest() -> ChapterQuestObservation {
    ChapterQuestObservation {
        quest_id: 1,
        title: "原关卡".into(),
        spot: "原地点".into(),
        ap: Some(0),
        progress: Some(1),
        total: Some(3),
        reward_claimed: Some(false),
        first_clear_crystal: Some(true),
        evidence: String::new(),
    }
}

fn measured_card(
    live: ChapterQuestObservation,
    previous: Point,
    point: Result<Point, String>,
    expected_ap: u32,
) -> super::free_card::LiveCardCheck {
    use super::free_card::{same_ap_card, same_zero_ap_card, LiveCardCheck};
    let measurement = point.map(|point| {
        let row = Some((point, live.ap));
        let settled = if expected_ap == 0 {
            same_zero_ap_card(previous, row)
        } else {
            same_ap_card(previous, expected_ap, row)
        };
        (point, settled)
    });
    LiveCardCheck { live, measurement }
}

#[test]
fn live_entry_uses_latest_verified_center_after_the_drawer_settles() {
    use super::free_card::verify_probed_card;
    let probe = Point::new(0.78, 0.45);
    for ap in [0, 21] {
        let mut view = probed_free_quest();
        view.ap = Some(ap);
        for frames in [
            vec![Point::new(0.775, 0.453)],
            vec![Point::new(0.68, 0.48), Point::new(0.684, 0.476)],
            vec![
                Point::new(0.74, 0.45),
                Point::new(0.71, 0.47),
                Point::new(0.708, 0.475),
            ],
        ] {
            let mut reads = 0;
            let mut waits = 0;
            let point = verify_probed_card(
                &view,
                probe,
                ap,
                |_, previous| {
                    let point = frames[reads];
                    reads += 1;
                    Ok(measured_card(view.clone(), previous, Ok(point), ap))
                },
                || {
                    waits += 1;
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(point, *frames.last().unwrap());
            assert_eq!((reads, waits), (frames.len(), frames.len() - 1));
        }
    }
}

#[test]
fn live_entry_rejects_unsettled_or_out_of_bounds_drawer_even_on_matching_ap() {
    use super::free_card::verify_probed_card;
    let view = probed_free_quest();
    let probe = Point::new(0.74, 0.45);
    for frames in [
        [
            Point::new(0.71, 0.45),
            Point::new(0.68, 0.45),
            Point::new(0.65, 0.45),
        ],
        // Moving back to the probe is not evidence of two stationary frames.
        [Point::new(0.68, 0.45), probe, Point::new(0.71, 0.45)],
        [Point::new(0.74, 0.486); 3],
        [Point::new(0.619, 0.45); 3],
        // Tiny final motion must not bypass the original probe's row limit.
        [
            Point::new(0.74, 0.484),
            Point::new(0.74, 0.487),
            Point::new(0.74, 0.487),
        ],
    ] {
        let mut frames = frames.into_iter();
        let error = verify_probed_card(
            &view,
            probe,
            0,
            |_, previous| {
                Ok(measured_card(
                    view.clone(),
                    previous,
                    Ok(frames.next().unwrap()),
                    0,
                ))
            },
            || Ok(()),
        )
        .unwrap_err();
        assert!(error.contains("当前关卡列表或 AP 已变化"));
    }
}

#[test]
fn live_entry_stops_immediately_on_unsafe_evidence_while_settling() {
    use super::free_card::verify_probed_card;
    use crate::commands::automation::cn_daily::ApReading;
    let view = probed_free_quest();
    for (danger, reason) in [
        ("price", "22 AP"),
        ("conflict", "AP 读数冲突"),
        ("claimed", "已领取"),
        ("missing_ap", "未确认 0 AP"),
        ("reward", "首通圣晶石"),
        ("crystal", "首通圣晶石"),
        ("progress", "列表或 AP 已变化"),
        ("total", "列表或 AP 已变化"),
        ("title", "标题"),
    ] {
        let (mut reads, mut waits) = (0, 0);
        let error = verify_probed_card(
            &view,
            Point::new(0.78, 0.45),
            0,
            |guard, previous| {
                reads += 1;
                let mut live = view.clone();
                let mut point = Ok(Point::new(0.71, 0.47));
                if reads == 2 {
                    match danger {
                        "price" => guard.record(&ApReading::Unique(22), Some(false))?,
                        "conflict" => guard.record(&ApReading::Conflict, Some(false))?,
                        "claimed" => guard.record(&ApReading::Unique(0), Some(true))?,
                        "missing_ap" => live.ap = None,
                        "reward" => live.reward_claimed = None,
                        "crystal" => live.first_clear_crystal = Some(false),
                        "progress" => live.progress = Some(2),
                        "total" => live.total = Some(4),
                        "title" => point = Err("未能核对自由关标题".into()),
                        _ => unreachable!(),
                    }
                }
                Ok(measured_card(live, previous, point, 0))
            },
            || {
                waits += 1;
                Ok(())
            },
        )
        .unwrap_err();
        assert!(error.contains(reason), "{danger}: {error}");
        assert_eq!((reads, waits), (2, 1), "{danger}");
    }
}

#[test]
fn live_entry_retries_only_read_failures_and_layout_or_progress_jitter() {
    use super::free_card::verify_probed_card;
    use super::map_view::check_resource_modal;
    use crate::commands::automation::cn_nav::{CnDangerKind, CnModalDecision};
    let view = probed_free_quest();
    let probe = Point::new(0.72, 0.45);
    for jitter in [
        "ocr",
        "layout",
        "progress",
        "total",
        "missing_ap",
        "persistent",
    ] {
        let (mut attempts, mut waits) = (0, 0);
        let result = verify_probed_card(
            &view,
            probe,
            0,
            |_, previous| {
                attempts += 1;
                let mut live = view.clone();
                let mut point = Ok(probe);
                match jitter {
                    "layout" => {
                        point = Ok(Point::new(if attempts == 1 { 0.78 } else { 0.74 }, probe.y))
                    }
                    "ocr" if attempts < 3 => point = Err("无法核对标题".into()),
                    "progress" if attempts < 3 => live.progress = Some(0),
                    "total" if attempts < 3 => live.total = Some(4),
                    "missing_ap" if attempts < 3 => live.ap = None,
                    "persistent" => live.ap = None,
                    _ => {}
                }
                Ok(measured_card(live, previous, point, 0))
            },
            || {
                waits += 1;
                Ok(())
            },
        );
        assert_eq!(result.is_ok(), jitter != "persistent");
        assert_eq!((attempts, waits), (3, 2));
    }

    for danger in ["modal", "price", "claimed", "claimed_during_ocr_failure"] {
        let mut reads = 0;
        let result = verify_probed_card(
            &view,
            probe,
            0,
            |_, previous| {
                reads += 1;
                let mut live = view.clone();
                match danger {
                    "modal" => check_resource_modal(CnModalDecision::PauseDanger {
                        kind: CnDangerKind::ApRecovery,
                        reason: "行动力回复".into(),
                    })?,
                    "price" => live.ap = Some(21),
                    _ => live.reward_claimed = Some(true),
                }
                let point = if danger == "claimed_during_ocr_failure" {
                    Err("数字识别失败".into())
                } else {
                    Ok(probe)
                };
                Ok(measured_card(live, previous, point, 0))
            },
            || panic!("must stop on confirmed danger"),
        );
        assert!(result.is_err());
        assert_eq!(reads, 1);
    }
}

#[test]
fn free_card_probe_rereads_transient_missing_crystal_or_reward_and_stops_on_confirmed_rejection() {
    use super::free_card::{settle_probed_free_card, FreeCardGuard};
    use crate::commands::automation::cn_daily::ApReading;

    // 1. Transient missing crystal glint / reward on frame 1 settles on frame 2.
    let mut first = probed_free_quest();
    first.first_clear_crystal = None;
    let guard = FreeCardGuard::new(None);
    let (mut reads, mut waits) = (0, 0);
    let settled = settle_probed_free_card(
        first,
        &guard,
        |v| v,
        |_| {
            reads += 1;
            Ok(Some(probed_free_quest()))
        },
        || {
            waits += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(settled.first_clear_crystal, Some(true));
    assert_eq!(settled.reward_claimed, Some(false));
    assert_eq!((reads, waits), (1, 1));

    // 2. Complete card or claimed card never triggers an extra wait.
    for complete in [
        probed_free_quest(),
        ChapterQuestObservation {
            reward_claimed: Some(true),
            first_clear_crystal: None,
            ..probed_free_quest()
        },
    ] {
        let guard = FreeCardGuard::new(None);
        let res = settle_probed_free_card(
            complete,
            &guard,
            |v| v,
            |_| panic!("must not reread complete or claimed card"),
            || panic!("must not wait"),
        )
        .unwrap();
        assert!(res.reward_claimed.is_some());
    }

    // 3. Confirmed paid AP or conflict stops immediately without retrying away the rejection.
    let mut paid = probed_free_quest();
    paid.ap = Some(21);
    paid.first_clear_crystal = None;
    let guard = FreeCardGuard::new(None);
    guard.record(&ApReading::Unique(21), Some(false)).unwrap();
    let res = settle_probed_free_card(
        paid,
        &guard,
        |v| v,
        |_| panic!("must not retry away confirmed paid AP"),
        || panic!("must not wait"),
    )
    .unwrap();
    assert_eq!(res.ap, Some(21));

    // 4. Conflict discovered during reread aborts immediately.
    let mut missing = probed_free_quest();
    missing.reward_claimed = None;
    let guard = FreeCardGuard::new(None);
    let mut waits = 0;
    let err = settle_probed_free_card(
        missing,
        &guard,
        |v| v,
        |g| {
            g.record(&ApReading::Conflict, None)?;
            Ok(Some(probed_free_quest()))
        },
        || {
            waits += 1;
            Ok(())
        },
    )
    .unwrap_err();
    assert!(err.contains("AP 读数冲突"), "{err}");
    assert_eq!(waits, 1);

    // 5. Persistent missing crystal gives up after at most 3 rereads and stays incomplete.
    let mut persistent = probed_free_quest();
    persistent.first_clear_crystal = None;
    let guard = FreeCardGuard::new(None);
    let (mut reads, mut waits) = (0, 0);
    let res = settle_probed_free_card(
        persistent.clone(),
        &guard,
        |v| v,
        |_| {
            reads += 1;
            Ok(Some(persistent.clone()))
        },
        || {
            waits += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(res.first_clear_crystal, None);
    assert_eq!((reads, waits), (3, 3));

    // 6. Danger modal or reward conflict with simultaneous unfreeze failure aborts with 0 restarts/retries.
    use crate::commands::automation::cn_nav::observe_with_recovery_core;
    use std::cell::Cell;
    for kind in ["danger", "rewardConflict"] {
        let mut missing = probed_free_quest();
        missing.first_clear_crystal = None;
        let guard = FreeCardGuard::new(None);
        let healthy = Cell::new(true);
        let (mut reads, mut restarts, mut waits) = (0, 0, 0);
        let err = settle_probed_free_card(
            missing,
            &guard,
            |v| v,
            |g| {
                observe_with_recovery_core(
                    || healthy.get(),
                    || {
                        restarts += 1;
                        healthy.set(true);
                        Ok(true)
                    },
                    |complete| g.check(complete),
                    || {
                        reads += 1;
                        let _ = if kind == "danger" {
                            g.record_danger(Err("检测到消耗圣晶石弹窗，已暂停".into()))
                        } else {
                            g.record_reward_conflict()
                        };
                        healthy.set(false);
                        Err("冻结帧释放失败".into())
                    },
                )
            },
            || {
                waits += 1;
                Ok(())
            },
        )
        .unwrap_err();
        if kind == "danger" {
            assert!(err.contains("圣晶石弹窗"), "{err}");
        } else {
            assert!(err.contains("首次报酬与已完成读数冲突"), "{err}");
        }
        assert_eq!((reads, restarts, waits), (1, 0, 1), "{kind}");
    }
}

#[test]
fn live_entry_never_retries_or_taps_after_conflicting_ap() {
    use super::free_card::verify_probed_card;
    use crate::commands::automation::cn_daily::{merge_free_quest_ap, ApReading};
    use crate::commands::automation::cn_nav::observe_with_recovery_core;
    use std::cell::Cell;
    let view = ChapterQuestObservation {
        quest_id: 1,
        title: "原关卡".into(),
        spot: "原地点".into(),
        ap: Some(0),
        progress: Some(1),
        total: Some(3),
        reward_claimed: Some(false),
        first_clear_crystal: Some(true),
        evidence: String::new(),
    };
    for sidecar in [
        ApReading::from_sidecar(Some(0), true, vec![]),
        ApReading::from_sidecar(Some(22), false, vec![22]),
        ApReading::from_sidecar(None, false, vec![22]),
    ] {
        for unfreeze_fails in [false, true] {
            let healthy = Cell::new(true);
            let (mut reads, mut restarts, mut waits, mut taps) = (0, 0, 0, 0);
            let result = verify_probed_card(
                &view,
                Point::new(0.72, 0.45),
                0,
                |guard, previous| {
                    observe_with_recovery_core(
                        || healthy.get(),
                        || {
                            restarts += 1;
                            healthy.set(true);
                            Ok(true)
                        },
                        |complete| guard.check(complete),
                        || {
                            reads += 1;
                            let ap = if reads == 1 {
                                merge_free_quest_ap(ApReading::Unique(0), sidecar.clone())
                            } else {
                                ApReading::Unique(0)
                            };
                            let decision = guard.record(&ap, Some(false));
                            if unfreeze_fails && reads == 1 {
                                healthy.set(false);
                                return Err("冻结帧释放失败".into());
                            }
                            decision?;
                            let mut live = view.clone();
                            live.ap = ap.confirmed();
                            Ok(measured_card(live, previous, Ok(Point::new(0.72, 0.45)), 0))
                        },
                    )
                },
                || {
                    waits += 1;
                    Ok(())
                },
            )
            .map(|_| taps += 1);
            assert!(result.unwrap_err().contains("AP 读数冲突"));
            assert_eq!((reads, restarts, waits, taps), (1, 0, 0, 0));
            assert_eq!(healthy.get(), !unfreeze_fails);
        }
    }
}

#[test]
fn confirmed_free_card_rejections_survive_unfreeze_failure_without_recovery_or_clicks() {
    use super::free_card::{verify_probed_card, FreeCardGuard, LiveCardCheck};
    use crate::commands::automation::cn_daily::ApReading;
    use crate::commands::automation::cn_nav::observe_with_recovery_core;
    use std::cell::Cell;

    let view = ChapterQuestObservation {
        quest_id: 1,
        title: "原关卡".into(),
        spot: "原地点".into(),
        ap: Some(0),
        progress: Some(1),
        total: Some(3),
        reward_claimed: Some(false),
        first_clear_crystal: Some(true),
        evidence: String::new(),
    };
    for (reading, claimed, reason) in [
        (ApReading::Conflict, false, "AP 读数冲突"),
        (ApReading::Unique(22), false, "22 AP"),
        (ApReading::Unique(0), true, "已领取"),
    ] {
        for recovery_would_fail in [false, true] {
            for stage in ["probe", "direct_entry", "recheck"] {
                let (mut reads, mut restarts, mut waits, mut clicks) = (0, 0, 0, 0);
                let healthy = Cell::new(true);
                let mut observe = |guard: &FreeCardGuard| {
                    observe_with_recovery_core(
                        || healthy.get(),
                        || {
                            restarts += 1;
                            if recovery_would_fail {
                                return Err("无法重启".into());
                            }
                            healthy.set(true);
                            Ok(true)
                        },
                        |complete| guard.check(complete),
                        || {
                            reads += 1;
                            if reads == 1 {
                                // read_frozen loses both Ok and Err on a failed release.
                                let _result = guard.record(&reading, Some(claimed));
                                healthy.set(false);
                                return Err("冻结帧释放失败".into());
                            }
                            guard.record(&ApReading::Unique(0), Some(false))?;
                            Ok(LiveCardCheck {
                                live: view.clone(),
                                measurement: Ok((Point::new(0.72, 0.45), true)),
                            })
                        },
                    )
                };
                let result = match stage {
                    "probe" => observe(&FreeCardGuard::new(None)).map(|_| ()),
                    "direct_entry" => observe(&FreeCardGuard::new(Some(0))).map(|_| ()),
                    _ => verify_probed_card(
                        &view,
                        Point::new(0.72, 0.45),
                        0,
                        |guard, _| observe(guard),
                        || {
                            waits += 1;
                            Ok(())
                        },
                    )
                    .map(|_| ()),
                }
                .map(|()| clicks += 1);
                assert!(result.unwrap_err().contains(reason), "{stage}");
                assert_eq!((reads, restarts, waits, clicks), (1, 0, 0, 0), "{stage}");
            }
        }
    }
}

#[test]
fn intact_probe_preserves_claimed_or_paid_evidence_for_queue_accounting() {
    use super::free_card::FreeCardGuard;
    use crate::commands::automation::cn_daily::ApReading;
    for (ap, claimed) in [(22, false), (0, true)] {
        let guard = FreeCardGuard::new(None);
        guard.record(&ApReading::Unique(ap), Some(claimed)).unwrap();
        assert!(guard.check(true).is_ok());
        assert!(guard.check(false).is_err());
    }
    let authorized = FreeCardGuard::new(Some(22));
    authorized
        .record(&ApReading::Unique(22), Some(false))
        .unwrap();
    assert!(authorized.check(false).is_ok());
}

#[test]
fn danger_modal_and_reward_conflict_survive_unfreeze_failure_without_sidecar_recovery() {
    use super::free_card::{verify_probed_card, FreeCardGuard, LiveCardCheck};
    use crate::commands::automation::cn_nav::observe_with_recovery_core;
    use std::cell::Cell;

    let view = ChapterQuestObservation {
        quest_id: 1,
        title: "原关卡".into(),
        spot: "原地点".into(),
        ap: Some(0),
        progress: Some(1),
        total: Some(3),
        reward_claimed: Some(false),
        first_clear_crystal: Some(true),
        evidence: String::new(),
    };
    for (is_danger, expected_msg) in [
        (true, "检测到高危资源弹窗"),
        (false, "首次报酬与已完成读数冲突"),
    ] {
        for stage in ["probe", "direct_entry", "recheck"] {
            let (mut reads, mut restarts, mut waits, mut clicks) = (0, 0, 0, 0);
            let healthy = Cell::new(true);
            let mut observe = |guard: &FreeCardGuard| {
                observe_with_recovery_core(
                    || healthy.get(),
                    || {
                        restarts += 1;
                        healthy.set(true);
                        Ok(true)
                    },
                    |complete| guard.check(complete),
                    || {
                        reads += 1;
                        let _ = if is_danger {
                            guard.record_danger(Err("检测到高危资源弹窗".into()))
                        } else {
                            guard.record_reward_conflict()
                        };
                        healthy.set(false);
                        Err::<LiveCardCheck, String>("冻结帧释放失败".into())
                    },
                )
            };
            let result = match stage {
                "probe" => observe(&FreeCardGuard::new(None)).map(|_| ()),
                "direct_entry" => observe(&FreeCardGuard::new(Some(0))).map(|_| ()),
                _ => verify_probed_card(
                    &view,
                    Point::new(0.72, 0.45),
                    0,
                    |guard, _| observe(guard),
                    || {
                        waits += 1;
                        Ok(())
                    },
                )
                .map(|_| ()),
            }
            .map(|()| clicks += 1);
            assert!(result.unwrap_err().contains(expected_msg), "{stage}");
            assert_eq!((reads, restarts, waits, clicks), (1, 0, 0, 0), "{stage}");
        }
    }
}

#[test]
fn chapter_entry_waits_for_top_left_control_slide_in_before_arriving_or_failing() {
    let mut map = target_map();
    map.war = "Lostbelt No.6".into();
    map.long_name = "Lostbelt No.6 妖精圆桌领域 阿瓦隆·勒·菲".into();
    let header = vec![fragment("妖精圆桌领域"), fragment("阿瓦隆勒"), fragment("菲")];
    let sliding_in = MenuObservation {
        header: header.clone(),
        buttons: vec![],
        banners: vec![],
        menu: true,
        menu_score: 0.,
        terminal: false,
        map_spots_confirmed: false,
        terminal_badges: None,
    };
    let settled = MenuObservation {
        header: header.clone(),
        buttons: vec![fragment("管理室")],
        banners: vec![],
        menu: true,
        menu_score: 0.,
        terminal: false,
        map_spots_confirmed: false,
        terminal_badges: None,
    };

    // ChapterRoute waits while top-left control is still sliding in, then arrives cleanly.
    let mut route = ChapterRoute::default();
    for _ in 0..3 {
        assert!(matches!(
            route.next(&sliding_in, &map, &[]).unwrap(),
            RouteAction::Wait
        ));
    }
    assert!(matches!(
        route.next(&settled, &map, &[]).unwrap(),
        RouteAction::Arrived
    ));

    // ChapterRoute fails closed if the top-left control never appears across 8 frames.
    let mut stuck_route = ChapterRoute::default();
    for _ in 0..7 {
        assert!(matches!(
            stuck_route.next(&sliding_in, &map, &[]).unwrap(),
            RouteAction::Wait
        ));
    }
    match stuck_route.next(&sliding_in, &map, &[]) {
        Err(msg) => assert!(msg.contains("未能核对章节地图或地点列表")),
        Ok(_) => panic!("expected ChapterRoute to fail closed after 8 missing-button frames"),
    }

    // ListingRoute independently waits up to 5 frames for the top-left button to settle,
    // proceeds immediately once `管理室` appears, and fails closed on the 6th empty frame.
    let target = vec!["雾之海岸".into()];
    let mut listing = ListingRoute::default();
    for _ in 0..3 {
        assert!(matches!(
            listing
                .next(&header, &[], &[], &[], &map, &target)
                .unwrap(),
            ListingAction::Wait
        ));
    }
    assert!(matches!(
        listing
            .next(&header, &[fragment("管理室")], &[], &[], &map, &target)
            .unwrap(),
        ListingAction::Map
    ));

    let mut stuck_listing = ListingRoute::default();
    for _ in 0..5 {
        assert!(matches!(
            stuck_listing
                .next(&header, &[], &[], &[], &map, &target)
                .unwrap(),
            ListingAction::Wait
        ));
    }
    match stuck_listing.next(&header, &[], &[], &[], &map, &target) {
        Err(msg) => assert!(msg.contains("未能核对章节地图或地点列表")),
        Ok(_) => panic!("expected ListingRoute to fail closed after 6 missing-button frames"),
    }
}

#[test]
fn free_card_title_merges_same_line_splits_and_aligns_with_listing_scroll() {
    use super::readings::resolve_free_card_title;
    let frag = |text: &str, x: f64, y: f64, w: f64, conf: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: conf,
        region: NormRect { x, y, w, h: 0.032 },
    };

    // 1. Same-line horizontal split of 8-char LB3 title (`不入虎穴` + `焉得虎子`) merges cleanly
    //    and matches both resolve_free_card_title and ListingScroll::next.
    let mut split_rows = vec![
        frag("不入虎穴", 0.606, 0.220, 0.062, 0.96),
        frag("焉得虎子", 0.674, 0.221, 0.062, 0.87),
        frag("AP0", 0.612, 0.285, 0.042, 0.99),
    ];
    let idx = resolve_free_card_title(&mut split_rows, "不入虎穴焉得虎子")
        .unwrap()
        .expect("split same-line title must match");
    assert_eq!(split_rows[idx].text, "不入虎穴焉得虎子");
    assert!((split_rows[idx].region.x - 0.606).abs() < 1e-6);
    assert!((split_rows[idx].region.w - (0.674 + 0.062 - 0.606)).abs() < 1e-6);

    let mut scroller = ListingScroll::default();
    assert!(matches!(
        scroller.next(&split_rows[..3], &[], "冰冷窟", "不入虎穴焉得虎子"),
        ListingScrollAction::Found(_, Some(0))
    ));

    // 2. Exact match of 4+ CJK characters accepts >= 0.84 (and CJK variant `毀 -> 毁`),
    //    while titles of up to 3 still strictly enforce >= 0.90.
    let mut variant_rows = vec![
        frag("埋入雪中的烧毀废墟", 0.606, 0.220, 0.14, 0.86),
        frag("AP0", 0.612, 0.285, 0.042, 0.99),
    ];
    assert_eq!(
        resolve_free_card_title(&mut variant_rows, "埋入雪中的烧毁废墟").unwrap(),
        Some(0)
    );
    let mut variant_scroller = ListingScroll::default();
    assert!(matches!(
        variant_scroller.next(&variant_rows, &[], "烧光的村庄", "埋入雪中的烧毁废墟"),
        ListingScrollAction::Found(_, Some(0))
    ));

    let mut short_low = vec![frag("大桥头", 0.606, 0.220, 0.08, 0.88)];
    assert_eq!(
        resolve_free_card_title(&mut short_low, "大桥头").unwrap(),
        None
    );

    // 3. Fragments on different rows never merge.
    let mut different_lines = vec![
        frag("不入虎穴", 0.606, 0.220, 0.062, 0.99),
        frag("焉得虎子", 0.674, 0.440, 0.062, 0.99),
    ];
    assert_eq!(
        resolve_free_card_title(&mut different_lines, "不入虎穴焉得虎子").unwrap(),
        None
    );

    // 4. Duplicate card (one single + one split on another row) is rejected as non-unique.
    let mut duplicate = vec![
        frag("不入虎穴焉得虎子", 0.606, 0.200, 0.13, 0.99),
        frag("不入虎穴", 0.606, 0.450, 0.062, 0.99),
        frag("焉得虎子", 0.674, 0.451, 0.062, 0.99),
    ];
    assert!(resolve_free_card_title(&mut duplicate, "不入虎穴焉得虎子")
        .unwrap_err()
        .contains("不唯一"));

    // 5. Mixed digit / ASCII / Roman titles with >=6 CJK chars must stay at >= 0.90 (never 0.84).
    for (mixed_title, mixed_ocr) in [
        ("太阳王的晚餐（1/2）", "太阳王的晚餐（1/2）"),
        ("奥尔加玛丽关卡_１", "奥尔加玛丽关卡_１"),
        ("不入虎穴焉得虎子II", "不入虎穴焉得虎子Ⅱ"),
        ("测试纯中文标题ABC", "测试纯中文标题ABC"),
    ] {
        let mut low_mixed = vec![frag(mixed_ocr, 0.606, 0.220, 0.16, 0.89)];
        assert_eq!(
            resolve_free_card_title(&mut low_mixed, mixed_title).unwrap(),
            None,
            "mixed title {mixed_title} must reject 0.89"
        );
        let mut high_mixed = vec![frag(mixed_ocr, 0.606, 0.220, 0.16, 0.90)];
        assert_eq!(
            resolve_free_card_title(&mut high_mixed, mixed_title).unwrap(),
            Some(0),
            "mixed title {mixed_title} must accept 0.90"
        );
    }

    // 6. Intervening text on the same horizontal line must NEVER be skipped over
    //    (even if the intervening fragment is short or lower confidence).
    for intervening_conf in [0.99, 0.65] {
        let mut gapped_with_middle = vec![
            frag("不入虎穴", 0.606, 0.220, 0.050, 0.99),
            frag("改", 0.658, 0.220, 0.015, intervening_conf),
            frag("焉得虎子", 0.675, 0.220, 0.050, 0.99),
        ];
        assert_eq!(
            resolve_free_card_title(&mut gapped_with_middle, "不入虎穴焉得虎子").unwrap(),
            None
        );
    }

    // 7. `杀` never silently aliases `暗` inside ListingScroll (`杀戮剧场` vs `暗戮剧场`).
    let mut kill_scroller = ListingScroll::default();
    let kill_rows = vec![
        frag("暗戮剧场", 0.606, 0.220, 0.08, 0.99),
        frag("AP0", 0.612, 0.285, 0.042, 0.99),
    ];
    assert_eq!(
        kill_scroller.next(&kill_rows, &[], "新达灵顿", "杀戮剧场"),
        ListingScrollAction::Scroll { upward: false }
    );
}

fn bundled_chapter_maps() -> Vec<ChapterMap> {
    let file = std::fs::File::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/data-pack/cn-v1.json.gz"),
    )
    .unwrap();
    let mut data: serde_json::Value =
        serde_json::from_reader(flate2::read::GzDecoder::new(file)).unwrap();
    serde_json::from_value(data["maps"].take()).unwrap()
}

fn final_chapter_header() -> [OcrFragment; 2] {
    [
        OcrFragment {
            region: NormRect {
                x: 0.507,
                y: 0.,
                w: 0.490,
                h: 0.069,
            },
            ..fragment("人理诈称天球马里斯·迦勒底亚斯")
        },
        OcrFragment {
            region: NormRect {
                x: 0.861,
                y: 0.072,
                w: 0.132,
                h: 0.040,
            },
            ..fragment("Lostbelt No.0")
        },
    ]
}

#[test]
fn raid_final_chapter_header_identifies_the_map_without_spot_evidence() {
    use super::readings::ChapterCatalog;
    use super::map_view::other_chapter_visible;
    let maps = bundled_chapter_maps();
    let map = maps
        .iter()
        .find(|m| m.spots.iter().any(|s| s.id == 40712))
        .unwrap();
    assert_eq!((map.war.as_str(), map.long_name.as_str()), ("终章", "终章"));
    let catalog = ChapterCatalog::new(&maps, map);
    let header = final_chapter_header();
    for rows in [&header[..], &header[..1], &header[1..]] {
        assert!(chapter_matches(rows, &map.war, &map.long_name));
        assert!(!other_chapter_visible(rows, map, &catalog));
        assert!(verify_map_after_pan(
            map,
            &catalog.competitors,
            || Ok((rows.to_vec(), vec![fragment("返回")], None)),
            || panic!("clear final chapter header should suffice"),
        )
        .unwrap()
        .is_none());
    }
    for i in 1..=7 {
        let other = format!("Lostbelt No.{i}");
        assert!(!chapter_matches(&[fragment(&other)], "终章", "终章"));
    }
    assert!(!chapter_matches(&[fragment("终局特异点")], "终章", "终章"));
    assert!(!chapter_matches(
        &[fragment("活动关卡 终章")],
        "终章",
        "终章"
    ));
    assert!(!chapter_matches(&header, "终局特异点", "终局特异点"));
    assert!(!chapter_matches(&header, "活动终章", "活动终章"));
}

#[test]
fn raid_terminal_to_map_relocates_hud_plaques_before_targeting_each_lostbelt() {
    use super::runtime::raid_spot_target;
    use crate::commands::automation::cn_activity::{raid_list, RaidList};
    let maps = bundled_chapter_maps();
    let map = maps
        .iter()
        .find(|m| m.spots.iter().any(|s| s.id == 40712))
        .unwrap();
    let mut route = ChapterRoute::default();
    let terminal = observation("终端", "通知", &["第2部 终章"], true);
    assert!(matches!(
        route.next(&terminal, map, &[]),
        Ok(RouteAction::Tap(_))
    ));
    assert!(matches!(
        route.next(&terminal, map, &[]),
        Ok(RouteAction::Wait)
    ));
    let mut outer = observation("", "返回", &[], false);
    outer.header = final_chapter_header().to_vec();
    assert!(matches!(
        route.next(&outer, map, &[]),
        Ok(RouteAction::Arrived)
    ));

    for id in 40712..=40719 {
        let spot = map.spots.iter().find(|s| s.id == id).unwrap();
        let quest = spot.quests.iter().find(|q| q.kind == "raid").unwrap();
        let target = raid_spot_target(map, quest.id, &quest.name).unwrap();
        assert_eq!(target.id, id);
        let names = std::slice::from_ref(&target.name);
        let mut planner = PanPlanner::new(map);
        let mut plan = |x, y| {
            let rows = [map_part(&spot.name, x, y)];
            assert_eq!(raid_list(&rows, &quest.name, 40), RaidList::Outside);
            planner.next_safe(
                &rows,
                map,
                &target.name,
                names,
                (target.x, target.y),
                "missing",
            )
        };
        assert!(matches!(plan(0.385, 0.799), Ok(PanAction::Drag(_, _))));
        assert!(matches!(plan(0.35, 0.67), Ok(PanAction::Found(p)) if !is_map_hud_zone(p)));
    }
}

#[test]
fn raid_final_chapter_listing_reads_only_the_requested_lostbelt() {
    let maps = bundled_chapter_maps();
    let map = maps
        .iter()
        .find(|m| m.spots.iter().any(|s| s.id == 40712))
        .unwrap();
    let header = final_chapter_header();
    let buttons = [map_part("关闭", 0.058, 0.025)];
    let target = ["Lostbelt-No.1".into()];
    let action = |plaque| {
        ListingRoute::default()
            .next(
                &header,
                &buttons,
                &[map_part(plaque, 0.2, 0.66)],
                &[],
                map,
                &target,
            )
            .unwrap()
    };
    assert!(matches!(action("Lostbelt-No.1"), ListingAction::Read));
    assert!(
        matches!(action("Lostbelt-No.2"), ListingAction::Close(point)
        if Some(point) == unique_label(&buttons, "关闭"))
    );
}

#[test]
fn raid_final_chapter_banner_accepts_the_live_labels_only_for_the_final_chapter() {
    for text in [
        "终章",
        "第2部 终章",
        "人理诈称天球",
        "马里斯·迦勒底亚斯",
        "人理诈称天球马里斯·迦勒底亚斯",
        "Lostbelt No.0",
    ] {
        assert!(
            banner_match(&[fragment(text)], "终章", "终章").is_some(),
            "{text}"
        );
    }
    for text in ["终局特异点", "Lostbelt No.1", "活动关卡 终章"] {
        assert!(
            banner_match(&[fragment(text)], "终章", "终章").is_none(),
            "{text}"
        );
    }
    assert!(banner_match(&[fragment("人理诈称天球")], "活动终章", "活动终章").is_none());
}

#[test]
fn final_chapter_banner_offsets_a_lone_lostbelt_header_into_the_card() {
    let header = map_part("Lostbelt No.0", 0.60, 0.30);
    let hit = banner_match(&[header], "终章", "终章").unwrap();
    assert_eq!(hit.header_y, Some(0.32));
    assert_eq!(hit.top_body_y, None);
    assert_eq!(hit.bot_body_y, None);
    assert_eq!(hit.tap, Point::new(0.64, 0.32 + 0.050));
}

#[test]
fn final_chapter_banner_prefers_the_chinese_body_below_the_lostbelt_header() {
    for title in ["人理诈称天球", "马里斯·迦勒底亚斯", "终章"] {
        let rows = [
            map_part("Lostbelt No.0", 0.60, 0.30),
            map_part(title, 0.70, 0.39),
        ];
        let hit = banner_match(&rows, "终章", "终章").unwrap();
        assert_eq!(hit.header_y, Some(0.32), "{title}");
        assert_eq!(hit.top_body_y, Some(0.39 + 0.02));
        assert_eq!(hit.bot_body_y, hit.top_body_y);
        assert_eq!(hit.tap, Point::new(0.74, 0.39 + 0.02), "{title}");
    }
}

#[test]
fn raid_navigation_ends_at_verified_spot_even_when_only_decisive_battle_remains() {
    use super::map_view::verify_open_listing;
    use super::runtime::raid_spot_target;
    use crate::commands::automation::cn_activity::{raid_list, RaidList};
    let maps = bundled_chapter_maps();
    let map = maps
        .iter()
        .find(|m| m.spots.iter().any(|s| s.id == 40712))
        .unwrap();
    let title = "大蛇·冻土 追忆战α";
    let spot = raid_spot_target(map, 4000806, title).unwrap();
    assert_eq!(spot.id, 40712);
    assert!(raid_spot_target(map, 4000801, title).is_err());
    assert!(raid_spot_target(map, 4000741, title).is_err());
    let outcome = verify_open_listing(
        map,
        &spot.name,
        std::slice::from_ref(&spot.name),
        |_| Ok(Some((Point::new(0.05, 0.05), vec![fragment(&spot.name)]))),
        || Ok(()),
    )
    .unwrap();
    assert!(matches!(outcome, OpenListingOutcome::Matched));
    let mut rows = [fragment("大蛇·冻土 决断战"), fragment("AP 26")];
    for (i, row) in rows.iter_mut().enumerate() {
        row.region.x = 0.6;
        row.region.y = 0.2 + i as f64 * 0.08;
    }
    assert_eq!(raid_list(&rows, title, 40), RaidList::Defeated);
}

#[test]
fn bundled_pseudo_singularities_distinguish_seraph_from_numbered_chapters() {
    use super::readings::ChapterCatalog;
    use super::map_view::other_chapter_visible;
    let maps = bundled_chapter_maps();
    let seraph = maps
        .iter()
        .find(|map| map.long_name.contains("SE.RA.PH"))
        .unwrap();
    let seraph_catalog = ChapterCatalog::new(&maps, seraph);
    for (spot_id, place) in [(20101, "新宿"), (20201, "雅戈泰"), (20401, "塞勒姆")] {
        let map = maps
            .iter()
            .find(|map| map.spots.iter().any(|spot| spot.id == spot_id))
            .unwrap();
        assert!(map.long_name.contains(place));
        let catalog = ChapterCatalog::new(&maps, map);
        let header = [fragment(&map.long_name)];
        assert!(chapter_matches(&header, &map.war, &map.long_name));
        assert!(!other_chapter_visible(&header, map, &catalog), "{place}");
        assert!(
            other_chapter_visible(&header, seraph, &seraph_catalog),
            "{place}"
        );
        for label in ["深海电脑乐土", "SE.RA.PH"] {
            let rows = [fragment(label)];
            assert!(chapter_matches(&rows, &seraph.war, &seraph.long_name));
            assert!(
                other_chapter_visible(&rows, map, &catalog),
                "{place}: {label}"
            );
            let mixed = [fragment(&map.long_name), fragment(label)];
            assert!(other_chapter_visible(&mixed, map, &catalog));
        }
    }
    let generic = [fragment("亚种特异点")];
    assert!(!chapter_matches(&generic, &seraph.war, &seraph.long_name));
    assert!(banner_match(&generic, &seraph.war, &seraph.long_name).is_none());
}

#[test]
fn bundled_chapter_headers_never_reject_their_own_map() {
    use super::readings::ChapterCatalog;
    use super::map_view::other_chapter_visible;
    let maps = bundled_chapter_maps();
    // Only the competitor spot sets depend on the target. All maps share the headers.
    let catalog = ChapterCatalog::new(&maps, &maps[0]);
    for map in &maps {
        let header = [fragment(&map.war), fragment(&map.long_name)];
        for rows in [&header[..], &header[1..]] {
            assert!(
                !other_chapter_visible(rows, map, &catalog),
                "rejected own title: {:?} / {:?}",
                map.war,
                map.long_name
            );
        }
    }
}

#[test]
fn top_band_plaque_never_reaches_an_icon_or_label_tap() {
    for (y, expected) in [(MAP_BODY_AREA[1] - 0.001, 0), (MAP_BODY_AREA[1], 1)] {
        let mut taps = 0;
        let result = super::map_view::open_spot_at(
            &mut taps,
            "迪拜云溪港",
            Point::new(0.49, y),
            |taps, _| {
                *taps += 1;
                Ok(OpenListingOutcome::Matched)
            },
            |_, _| panic!("no listing to close"),
        );
        assert_eq!(taps, expected);
        assert_eq!(result.is_ok(), expected == 1);
    }
}

const WORKER_TIMEOUT: &str =
    "sidecar internal error (RuntimeError): OCR worker failed after retry: OCR worker did not answer within 22s";
const FIRST_TIMEOUT: &str =
    "sidecar internal error (TimeoutError): OCR worker did not answer within 22s";

#[test]
fn story_activity_probe_timeout_stops_before_any_more_frame_reads_or_input() {
    use super::story_map::is_non_story_activity_chrome;

    // Both the initial map check and the archive approach can have an
    // inconclusive header. Only a successful list read can rule out an activity.
    for (header, next_marker) in [
        (vec![], Some(Point::new(0.52, 0.44))),
        (vec![fragment("通古斯卡")], None),
    ] {
        let mut list_reads = 0;
        let mut further_reads = 0;
        let mut taps = 0;
        let mut drags = 0;
        let mut read_marker = || {
            further_reads += 1;
            next_marker
        };
        let result = is_non_story_activity_chrome(&header, || {
            list_reads += 1;
            Err(FIRST_TIMEOUT.into())
        })
        .map(|non_story| {
            if !non_story {
                // Model the two next-spot outcomes: tap a marker or pan to search.
                match read_marker() {
                    Some(_) => taps += 1,
                    None => drags += 1,
                }
            }
        });
        assert_eq!((list_reads, further_reads, taps, drags), (1, 0, 0, 0));
        assert_eq!(result.unwrap_err(), FIRST_TIMEOUT);
    }
    assert!(is_non_story_activity_chrome(&[fragment("每日任务")], || {
        panic!("a conclusive activity header needs no list OCR")
    })
    .unwrap());
}

#[test]
fn lb2_map_timeout_discards_the_failed_frame_and_rechecks_the_chapter() {
    use super::readings::ChapterCatalog;
    use super::map_view::{reread_map_spots, retry_map_frame};
    let maps = bundled_chapter_maps();
    let map = maps.iter().find(|m| m.war == "Lostbelt No.2").unwrap();
    let catalog = ChapterCatalog::new(&maps, map);
    let mut frames = Vec::new();
    let rows = retry_map_frame(
        |fresh| {
            frames.push(fresh);
            if !fresh {
                return Err(format!("章节地图 OCR: {WORKER_TIMEOUT}"));
            }
            reread_map_spots(map, &catalog, |area| {
                Ok(vec![if area == MAP_BODY_AREA {
                    map_part("炎之馆", 0.52, 0.44)
                } else if area[1] == 0. {
                    fragment(&map.long_name)
                } else {
                    fragment("返回")
                }])
            })
        },
        || Ok(()),
    )
    .unwrap();
    assert_eq!(frames, [false, true]);
    assert!(spot_point(&rows, &["炎之馆".into()], map).is_some());

    for (title, button) in [
        ("Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅", "返回"),
        (map.long_name.as_str(), "关闭"),
        ("", "返回"),
    ] {
        let result = reread_map_spots(map, &catalog, |area| {
            Ok(vec![if area == MAP_BODY_AREA {
                map_part("炎之馆", 0.52, 0.44)
            } else {
                fragment(if area[1] == 0. { title } else { button })
            }])
        });
        assert!(result.is_err(), "{title} {button}");
    }
}

#[test]
fn map_timeout_retries_once_without_swallowing_cancellation_or_modal_failures() {
    use super::map_view::retry_map_frame;
    let timeout = format!("章节地图 OCR: {WORKER_TIMEOUT}");
    let current_timeout = format!("章节地图 OCR: {FIRST_TIMEOUT}");
    for (error, expected) in [
        (timeout.as_str(), 2),
        (current_timeout.as_str(), 2),
        (FIRST_TIMEOUT, 1),
        (
            "章节地图 OCR: sidecar response timeout (waiting for id=42)",
            2,
        ),
        (
            "章节地图 OCR: OCR worker failed after retry: OCR worker exhausted 50s total budget",
            2,
        ),
        (WORKER_TIMEOUT, 1), // modal guard, not a map read
        (
            "章节地图 OCR: OCR worker failed after retry: missing model",
            1,
        ),
        (
            "章节地图 OCR: sidecar response timeout: channel disconnected",
            1,
        ),
        ("模板加载失败", 1),
        ("出现 AP 恢复弹窗", 1),
    ] {
        let mut frames = Vec::new();
        let failure = retry_map_frame::<()>(
            |fresh| {
                frames.push(fresh);
                Err(error.into())
            },
            || Ok(()),
        );
        assert_eq!(failure.unwrap_err(), error);
        assert_eq!(frames, [false, true][..expected]);
    }
    let stopped = retry_map_frame::<()>(
        |fresh| {
            assert!(!fresh);
            Err(timeout.clone())
        },
        || Err("操作已停止".into()),
    );
    assert_eq!(stopped.unwrap_err(), "操作已停止");
}

#[test]
fn live_ap_timeout_never_authorizes_entry_even_if_probe_was_zero() {
    use super::free_card::verify_probed_card;
    let card = probed_free_quest();
    for error in [
        WORKER_TIMEOUT,
        FIRST_TIMEOUT,
        "sidecar internal error (TimeoutError): OCR worker exhausted 50s total budget",
        "sidecar response timeout (waiting for id=42)",
    ] {
        let result = verify_probed_card(
            &card,
            Point::new(0.72, 0.45),
            0,
            |_, previous| Ok(measured_card(card.clone(), previous, Err(error.into()), 0)),
            || panic!("an AP timeout must not enter the layout retry loop"),
        );
        assert_eq!(result.unwrap_err(), error);
    }
}

#[test]
fn map_recapture_compares_pixels_live_display_and_input_mapping_separately() {
    use super::map_view::MapFrames;
    use crate::commands::automation::cn_nav::{
        CnModalDecision,
        FrameCapture::{Adb, Scrcpy},
    };
    let clear = || Ok(CnModalDecision::None);
    let hd = (1920, 1080);
    let small = (1280, 720);
    for (capture, display, control, valid) in [
        (Scrcpy(hd), Some(hd), Some(hd), true),
        (Scrcpy(small), Some(hd), Some(hd), false),
        (Scrcpy(hd), Some(small), Some(hd), false),
        (Scrcpy(hd), Some((1080, 1920)), Some(hd), false),
        (Scrcpy(hd), None, Some(hd), false),
        (Scrcpy(hd), Some(hd), Some(small), false),
        (Adb(small), Some(hd), None, false),
        (Adb(hd), Some(hd), Some(hd), false),
    ] {
        let mut frames = MapFrames::default();
        let mut queries = Vec::new();
        let mut lookup = |fresh| {
            queries.push(fresh);
            if fresh {
                display
            } else {
                Some(hd)
            }
        };
        assert_eq!(
            frames
                .check(Scrcpy(hd), Some(hd), false, &mut lookup, clear)
                .unwrap(),
            (hd, false)
        );
        let result = frames.check(capture, control, false, &mut lookup, clear);
        assert_eq!(queries, [false, true]);
        assert_eq!(result.is_ok(), valid, "{capture:?} {display:?} {control:?}");
        if valid {
            assert_eq!(result.unwrap(), (hd, true));
        }
    }

    let mut adb_frames = MapFrames::default();
    adb_frames
        .check(Adb(hd), None, false, |_| Some(hd), clear)
        .unwrap();
    assert!(adb_frames
        .check(Adb(small), None, false, |_| Some(hd), clear)
        .is_err());

    // A failed freeze can force a restart before the first image was decoded.
    let mut after_restart = MapFrames::default();
    let (_, retry) = after_restart
        .check(
            Scrcpy(hd),
            Some(hd),
            true,
            |fresh| fresh.then_some(hd),
            clear,
        )
        .unwrap();
    assert!(retry);
}

#[test]
fn map_timeout_then_unfreeze_failure_checks_restarted_frame_before_any_input() {
    use super::readings::ChapterCatalog;
    use super::map_view::{retry_map_frame, scan_map_spots, MapFrames};
    use super::story_map::story_spot_fallback;
    use crate::commands::automation::cn_nav::{
        observe_with_recovery_core, CnDangerKind, CnModalDecision, FrameCapture,
    };
    use std::cell::Cell;

    let maps = bundled_chapter_maps();
    let map = maps.iter().find(|m| m.war == "Lostbelt No.2").unwrap();
    let other = maps.iter().find(|m| m.war == "Lostbelt No.1").unwrap();
    let catalog = ChapterCatalog::new(&maps, map);
    let point = Point::new(0.5, 0.75);
    for modal in [
        CnModalDecision::None,
        CnModalDecision::PauseDanger {
            kind: CnDangerKind::ApRecovery,
            reason: "资源弹窗".into(),
        },
        CnModalDecision::PauseDanger {
            kind: CnDangerKind::DefeatOrRevive,
            reason: "续关弹窗".into(),
        },
        CnModalDecision::DismissInfo {
            point,
            formation_constraint: false,
        },
        CnModalDecision::DismissInfo {
            point,
            formation_constraint: true,
        },
        CnModalDecision::DismissStrategyTip(point),
        CnModalDecision::DismissSafeNotice(point),
        CnModalDecision::DismissOptionalCancel(point),
    ] {
        let healthy = Cell::new(true);
        let restarts = Cell::new(0);
        let mut frames = MapFrames::default();
        let mut checks = 0;
        let mut retry_body_reads = 0;
        let mut retry_map_reads = 0;
        let mut inputs = Vec::new();
        let result = retry_map_frame(
            |outer_retry| {
                assert!(!outer_retry, "recovery happens inside the observation");
                observe_with_recovery_core(
                    || healthy.get(),
                    || {
                        restarts.set(restarts.get() + 1);
                        healthy.set(true);
                        Ok(true)
                    },
                    |_| Ok(()),
                    || {
                        let restarted = restarts.get() > 0;
                        let size = (1920, 1080);
                        let (_, retry) = frames.check(
                            FrameCapture::Scrcpy(size),
                            Some(size),
                            restarted,
                            |fresh| {
                                assert_eq!(fresh, restarted);
                                Some(size)
                            },
                            || {
                                checks += 1;
                                Ok(modal.clone())
                            },
                        )?;
                        let rows = scan_map_spots(map, &catalog, retry, |area| {
                            if restarted {
                                retry_map_reads += 1;
                            }
                            if area == MAP_BODY_AREA {
                                if !restarted {
                                    return Err(format!("章节地图 OCR: {FIRST_TIMEOUT}"));
                                }
                                retry_body_reads += 1;
                                return Ok(vec![map_part("炎之馆", 0.52, 0.44)]);
                            }
                            // Closable overlays can leave matching chapter controls visible.
                            let visible = if modal == CnModalDecision::None {
                                other
                            } else {
                                map
                            };
                            Ok(vec![fragment(if area[1] == 0. {
                                &visible.long_name
                            } else {
                                "返回"
                            })])
                        });
                        if !restarted {
                            assert!(rows.unwrap_err().contains(FIRST_TIMEOUT));
                            healthy.set(false);
                            return Err("冻结帧释放失败".into());
                        }
                        rows
                    },
                )
            },
            || Ok(()),
        );
        if let Ok(rows) = &result {
            let action = PanPlanner::new(map)
                .next_safe(
                    rows,
                    map,
                    "炎之馆",
                    &["炎之馆".into()],
                    (494., 282.),
                    "不可达",
                )
                .unwrap();
            inputs.push(action);
        }
        assert_eq!((restarts.get(), checks), (1, 1));
        assert_eq!((retry_body_reads, inputs.len()), (0, 0), "{modal:?}");
        let error = result.unwrap_err();
        if modal != CnModalDecision::None {
            assert_eq!(retry_map_reads, 0, "{modal:?}");
            let stopped = story_spot_fallback(error.clone().into(), true, || {
                panic!("must not search for the next spot through {modal:?}")
            });
            assert_eq!(stopped.unwrap_err(), error);
        }
        let expected = match &modal {
            CnModalDecision::None => "其他章节",
            CnModalDecision::PauseDanger { reason, .. } => reason.as_str(),
            _ => "弹窗",
        };
        assert!(error.contains(expected), "{modal:?}");
    }
}

#[test]
fn story_push_stops_when_restarted_map_modal_rescan_fails() {
    use super::map_view::{read_map_body, MapFrames};
    use super::story_map::story_spot_fallback;
    use crate::commands::automation::cn_nav::{resolve_cn_modal_with_safety_rescan, FrameCapture};

    let map = target_map();
    let size = (1920, 1080);
    let notice = [
        map_part("玩法说明", 0.46, 0.15),
        map_part("可随时查看规则", 0.38, 0.43),
        map_part("关闭", 0.46, 0.79),
    ];
    for failure in [
        FIRST_TIMEOUT,
        WORKER_TIMEOUT,
        "sidecar response timeout (waiting for id=42)",
        "sidecar response timeout: timed out waiting on channel",
        "弹窗识别结果无效",
    ] {
        let mut frames = MapFrames::default();
        let (mut rescans, mut rereads, mut body_reads) = (0, 0, 0);
        let result = verify_map_after_pan(
            &map,
            &[],
            || {
                frames.check(
                    FrameCapture::Scrcpy(size),
                    Some(size),
                    true,
                    |_| Some(size),
                    || {
                        // The default pass suggests a safe notice. The minScore=0
                        // safety rescan must succeed before trusting that result.
                        resolve_cn_modal_with_safety_rescan(None, &notice, || {
                            rescans += 1;
                            Err(failure.into())
                        })
                    },
                )?;
                let rows = read_map_body(&map, |_| {
                    body_reads += 1;
                    Ok(Vec::new())
                })?;
                Ok((
                    vec![fragment(&map.long_name)],
                    vec![fragment("返回")],
                    Some(rows),
                ))
            },
            || {
                rereads += 1;
                Ok(())
            },
        );
        let error = result.unwrap_err();
        let (mut searches, mut taps, mut drags) = (0, 0, 0);
        let stopped = story_spot_fallback(error.clone().into(), true, || {
            searches += 1;
            // A fallback could pan to reveal the next marker and then tap it.
            drags += 1;
            taps += 1;
            Ok(None)
        });
        assert_eq!((rescans, rereads, body_reads), (1, 0, 0), "{failure}");
        assert_eq!((searches, taps, drags), (0, 0, 0), "{failure}");
        assert!(error.contains(failure));
        assert_eq!(stopped.unwrap_err(), error);
    }
}

#[test]
fn ordinary_story_map_miss_still_tries_the_next_spot_only_in_story_push() {
    for story_push in [true, false] {
        let mut searches = 0;
        let result =
            super::story_map::story_spot_fallback("找不到地点".into(), story_push, || {
                searches += 1;
                Ok(None)
            });
        assert_eq!(searches, usize::from(story_push));
        assert!(result.unwrap_err().contains("找不到地点"));
    }
}

#[test]
fn after_pan_retries_only_transient_ocr_errors_and_stops_on_cancel() {
    for (error, expected) in [
        ("OCR worker failed after retry: timeout", 3),
        ("sidecar response timeout (waiting for id=42)", 3),
        ("sidecar response timeout: timed out waiting on channel", 3),
        ("sidecar response timeout: channel disconnected", 1),
        ("sidecar response timeout: broken pipe", 1),
        (
            "OCR worker failed after retry: sidecar response timeout: channel disconnected",
            1,
        ),
        ("capture timeout", 1),
        ("操作已停止", 1),
        ("无法读取模板", 1),
    ] {
        let mut reads = 0;
        let mut waits = 0;
        let result = verify_map_after_pan(
            &target_map(),
            &[],
            || {
                reads += 1;
                Err(error.into())
            },
            || {
                waits += 1;
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err(), error);
        assert_eq!((reads, waits), (expected, expected - 1));
    }
    let mut reads = 0;
    let result = verify_map_after_pan(
        &target_map(),
        &[],
        || {
            reads += 1;
            Err("OCR worker failed after retry".into())
        },
        || Err("操作已停止".into()),
    );
    assert_eq!(result.unwrap_err(), "操作已停止");
    assert_eq!(reads, 1);
}

#[test]
fn after_pan_recovers_on_the_first_clear_frame_after_recv_timeout() {
    let map = target_map();
    let mut reads = 0;
    let mut waits = 0;
    let result = verify_map_after_pan(
        &map,
        &[],
        || {
            reads += 1;
            if reads == 1 {
                return Err("sidecar response timeout: timed out waiting on channel".into());
            }
            Ok((vec![fragment(&map.long_name)], vec![fragment("返回")], None))
        },
        || {
            waits += 1;
            Ok(())
        },
    );
    assert!(result.unwrap().is_none());
    assert_eq!((reads, waits), (2, 1));
}

#[test]
fn tunguska_9135_after_pan_accepts_its_own_title_but_rejects_another_chapter() {
    use super::readings::ChapterCatalog;
    use super::map_view::observe_map_after_pan;
    let maps = bundled_chapter_maps();
    let map = maps
        .iter()
        .find(|m| m.spots.iter().any(|s| s.id == 913503))
        .unwrap();
    let catalog = ChapterCatalog::new(&maps, map);
    assert!(catalog
        .headers
        .iter()
        .any(|(war, full)| war != &map.war && full == &map.long_name));
    let buttons = [0.01, 0.006, 0.126, 0.106];
    let verify = |title: &str| {
        verify_map_after_pan(
            map,
            &catalog.competitors,
            || {
                observe_map_after_pan(map, &catalog, buttons, |area| {
                    Ok(vec![fragment(if area == buttons {
                        "返回"
                    } else {
                        title
                    })])
                })
            },
            || panic!("a clear chapter title needs no reread"),
        )
    };
    assert!(verify(&map.long_name).unwrap().is_none());
    assert!(verify("奏章Ⅱ 不可逆废弃孔 伊底")
        .unwrap_err()
        .contains("其他章节"));
    let mut normalized = map.clone();
    normalized.long_name = "非灵长生存圈 通古斯卡圣域".into();
    assert!(!super::map_view::other_chapter_visible(
        &[fragment(&map.long_name)],
        &normalized,
        &catalog
    ));
}

#[test]
fn oc3_after_pan_recovers_full_edge_anchors_and_pans_away_from_master_hud() {
    use super::readings::ChapterCatalog;
    use super::map_view::{other_chapter_visible, read_map_body};
    let maps = bundled_chapter_maps();
    let map = maps
        .iter()
        .find(|m| m.war == "奏章Ⅲ" && m.spots.iter().any(|s| s.id == 40416))
        .unwrap();
    let catalog = ChapterCatalog::new(&maps, map);
    assert!(!other_chapter_visible(
        &[fragment(&map.long_name)],
        map,
        &catalog
    ));
    assert!(other_chapter_visible(
        &[fragment("奏章Ⅱ 不可逆废弃孔 伊底")],
        map,
        &catalog
    ));
    let rows = read_map_body(map, |[x, y, w, h]| {
        assert!(y <= 0.076 && x + w >= 1.0 && y + h >= 0.95);
        Ok(vec![
            map_part("新灵长后继战原型肇始", 0.72, 0.02),
            OcrFragment {
                region: NormRect {
                    x: 0.4417,
                    y: 0.0756,
                    w: 0.1044,
                    h: 0.0474,
                },
                ..fragment("迪拜云溪港")
            },
            OcrFragment {
                region: NormRect {
                    x: 0.8781,
                    y: 0.1244,
                    w: 0.1211,
                    h: 0.0514,
                },
                ..fragment("高扬购物中心")
            },
            map_part("行动力150/150", 0.18, 0.90),
        ])
    })
    .unwrap();
    assert_eq!(rows.len(), 3);
    let mut clipped = rows.clone();
    clipped[1].text = "高扬购物中".into();
    assert!(!map_spots_confirm_chapter(&clipped, &map.spots, &[]));
    let mut reads = 0;
    let spots = verify_map_after_pan(
        map,
        &catalog.competitors,
        || {
            reads += 1;
            match reads {
                1 => Err("OCR worker failed after retry: timeout".into()),
                2 => Ok((vec![], vec![fragment("返回")], Some(clipped.clone()))),
                _ => Ok((
                    vec![fragment("Ordeal Call")],
                    vec![fragment("返回")],
                    Some(rows.clone()),
                )),
            }
        },
        || Ok(()),
    )
    .unwrap()
    .unwrap();
    assert_eq!(reads, 3);
    let mut planner = PanPlanner::new(map);
    let next = |planner: &mut PanPlanner, rows: &[OcrFragment]| {
        planner
            .next(
                rows,
                map,
                "环形山中心区",
                &["环形山中心区".into()],
                (305., 1470.),
                "不可达",
            )
            .unwrap()
    };
    assert!(matches!(next(&mut planner, &spots), PanAction::Drag(x, y) if x > 0. && y < 0.));
    assert!(matches!(
        next(&mut planner, &[map_part("环形山中心区", 0.43, 0.42)]),
        PanAction::Found(_)
    ));
    let port = ["迪拜云溪港".to_string()];
    assert!(spot_point_disambiguated(&spots, &port, (568., 1072.), map, (960., 540.)).is_some());
    let pan = PanPlanner::new(map)
        .next_safe(&spots, map, "迪拜云溪港", &port, (568., 1072.), "不可达")
        .unwrap();
    assert!(matches!(pan, PanAction::Drag(_, dy) if dy > 0.));
    // With two copies spot_point cannot pick one, but the planner can use
    // 高扬购物中心 to resolve the upper one. It still must not be tapped.
    let mut duplicate = spots.clone();
    duplicate.push(map_part("迪拜云溪港", 0.27, 0.61));
    assert!(spot_point(&duplicate, &port, map).is_none());
    let plan = |safe: bool| {
        let mut planner = PanPlanner::new(map);
        if safe {
            planner.next_safe(
                &duplicate,
                map,
                "迪拜云溪港",
                &port,
                (568., 1072.),
                "不可达",
            )
        } else {
            planner.next(
                &duplicate,
                map,
                "迪拜云溪港",
                &port,
                (568., 1072.),
                "不可达",
            )
        }
    };
    assert!(matches!(plan(false), Ok(PanAction::Found(p)) if p.y < MAP_BODY_AREA[1]));
    assert!(matches!(plan(true), Ok(PanAction::Drag(_, dy)) if dy > 0.));
    for buttons in [vec![], vec![fragment("关闭"), fragment("返回")]] {
        assert!(verify_map_after_pan(
            map,
            &[],
            || Ok((vec![], buttons.clone(), Some(rows.clone()))),
            || Ok(())
        )
        .is_err());
    }
    let other = ["迪拜云溪港".to_string(), "高扬购物中心".to_string()]
        .into_iter()
        .collect();
    assert!(verify_map_after_pan(
        map,
        &[other],
        || Ok((vec![], vec![fragment("返回")], Some(rows.clone()))),
        || Ok(())
    )
    .is_err());
}

fn story_spot_page(
    title: &str,
    free: bool,
    cleared: bool,
    ap: u32,
    item_cost: bool,
) -> crate::screen::StoryQuestListView {
    use crate::screen::{StoryQuestListView, StoryQuestRow};
    StoryQuestListView {
        rows: vec![StoryQuestRow {
            title: title.into(),
            ap_conflict: false,
            ap_observed: vec![],
            is_free_quest: free,
            cleared: Some(cleared),
            ap: Some(ap),
            progress: Some(if cleared { 7 } else { 6 }),
            total: Some(7),
            restricted: false,
            pre_battle_formation: false,
            support_only: false,
            locked: false,
            tap: Point::new(0.7, 0.25),
            row_top: 180,
            item_cost,
            evidence: String::new(),
        }],
        at_top: false,
        at_bottom: false,
        chapter_header: "妖精圆桌领域".into(),
        map_action: None,
        point_gate_text: String::new(),
    }
}

#[test]
fn prebattle_return_scans_the_second_page_and_requires_confirmed_close() {
    use super::interlude_list::{interlude_page, InterludePage};
    use super::story_map::{search_spot_pages, verify_spot_closed, SpotSearch};
    let close = [fragment("关闭")];
    for mut first in [
        story_spot_page("自由关卡", true, false, 15, false),
        story_spot_page("已完成", false, true, 0, false),
    ] {
        assert_eq!(
            interlude_page(&[], &close, &[], false, || Ok(first.clone())).unwrap(),
            InterludePage::Spot
        );
        let mut second = story_spot_page("第15节 散热大公", false, false, 0, false);
        second.at_bottom = true;
        let found = search_spot_pages(first.clone(), SpotSearch::Interlude(0), || {
            Ok(Some(second.clone()))
        })
        .unwrap()
        .unwrap();
        assert_eq!(found.rows, second.rows);
        second.rows[0].cleared = Some(true);
        assert!(
            search_spot_pages(first.clone(), SpotSearch::Interlude(0), || Ok(Some(
                second.clone()
            )))
            .unwrap()
            .is_none()
        );
        assert!(verify_spot_closed(|| Ok(false)).is_err());
        first.rows.clear();
        assert_eq!(
            interlude_page(&[], &close, &[], false, || Ok(first.clone())).unwrap(),
            InterludePage::Spot
        );
        assert!(search_spot_pages(first, SpotSearch::Interlude(0), || panic!("unreadable")).is_err());
    }
    assert_eq!(
        interlude_page(&[fragment("御主任务")], &close, &[], false, || panic!(
            "known subpage"
        ))
        .unwrap(),
        InterludePage::Other
    );
}

#[test]
fn unknown_ap_on_last_page_is_returned_before_exhaustion() {
    use super::story_map::{search_spot_pages, SpotSearch};
    let first = story_spot_page("上一节", false, true, 0, false);
    let mut unknown = story_spot_page("费用不明", false, false, 0, false);
    unknown.rows[0].ap = None;
    unknown.at_bottom = true;
    let result = search_spot_pages(first, SpotSearch::Interlude(0), || Ok(Some(unknown.clone())))
        .unwrap()
        .unwrap();
    assert_eq!(result.rows, unknown.rows);
}

#[test]
fn unknown_ap_before_a_free_quest_page_is_never_scrolled_past() {
    use super::story_map::{search_spot_pages, SpotSearch};
    let mut unknown = story_spot_page("费用不明", false, false, 0, false);
    unknown.rows[0].ap = None;
    let mut last = story_spot_page("自由关卡", true, false, 15, false);
    last.at_bottom = true;
    let mut swipes = 0;
    let page = search_spot_pages(unknown.clone(), SpotSearch::Interlude(0), || {
        swipes += 1;
        Ok(Some(last.clone()))
    })
    .unwrap()
    .unwrap();
    assert_eq!(swipes, 0);
    assert_eq!(page.rows, unknown.rows);
}

#[test]
fn next_spot_search_scrolls_mixed_pages_and_never_reopens_exhausted_coordinates() {
    use super::story_map::{search_spot_pages, SpotSearch};
    let page = story_spot_page;
    let free = page("自由关卡", true, false, 15, false);
    let cleared = page("上一节", false, true, 0, false);
    let titles = ["第15节 散热大公".to_owned()];
    for (search, ap) in [
        (SpotSearch::Interlude(0), 0),
        (SpotSearch::CurrentMap, 15),
        (SpotSearch::Catalog(&titles), 15),
    ] {
        for second_page in [true, false] {
            let mut pending = page(&titles[0], false, false, ap, false);
            pending.at_bottom = true;
            let mut pages = vec![pending];
            if !second_page {
                pages.push(cleared.clone());
            }
            let result = search_spot_pages(free.clone(), search, || Ok(pages.pop()))
                .unwrap()
                .unwrap();
            assert_eq!(result.rows[0].title, titles[0]);
            assert!(pages.is_empty());
        }
    }
    let paid = page("收费关卡", false, false, 20, false);
    let item = page("道具关卡", false, false, 0, true);
    let guarded = search_spot_pages(paid, SpotSearch::Interlude(0), || Ok(Some(item.clone())))
        .unwrap()
        .unwrap();
    assert!(guarded.rows[0].item_cost);
    let mut attempts = 0;
    assert!(search_spot_pages(free.clone(), SpotSearch::Interlude(0), || {
        attempts += 1;
        Ok(Some(free.clone()))
    })
    .is_err());
    assert_eq!(attempts, 2);
    let mut cycle = [cleared.clone(), free.clone()].into_iter();
    assert!(search_spot_pages(free.clone(), SpotSearch::Interlude(0), || {
        Ok(Some(
            cycle
                .next()
                .expect("should stop on returning to the first page"),
        ))
    })
    .is_err());
    let mut swipes = 0;
    assert!(search_spot_pages(free.clone(), SpotSearch::Interlude(0), || {
        swipes += 1;
        assert!(swipes <= 10);
        Ok(Some(page(
            &format!("已完成{swipes}"),
            false,
            true,
            0,
            false,
        )))
    })
    .is_err());
    assert_eq!(swipes, 10);
    let mut blocked = free.clone();
    blocked.chapter_header = "LB7".into();
    assert!(
        search_spot_pages(blocked, SpotSearch::CurrentMap, || panic!("blocked map"))
            .unwrap()
            .is_some()
    );
    assert_eq!(
        search_spot_pages(cleared, SpotSearch::CurrentMap, || Err("续关".into())).unwrap_err(),
        "续关"
    );
    let mut bottom = free.clone();
    bottom.at_bottom = true;
    assert!(
        search_spot_pages(bottom.clone(), SpotSearch::Interlude(0), || panic!("at bottom"))
            .unwrap()
            .is_none()
    );
    bottom.rows.clear();
    assert!(search_spot_pages(bottom, SpotSearch::Interlude(0), || panic!("unreadable")).is_err());
    assert!(search_spot_pages(free, SpotSearch::Interlude(0), || Ok(None)).is_err());
}

#[test]
fn same_screen_coordinates_are_unique_only_within_a_map_viewport() {
    use super::story_map::ViewportProbes;
    for x in [0.35, 0.351] {
        let mut viewport = ViewportProbes::default();
        assert!(viewport.unprobed("橙标地点", x, 0.45));
        viewport.record("橙标地点", x, 0.45);
        assert!(!viewport.unprobed("橙标地点", 0.351, 0.45));
        assert!(viewport.unprobed("橙标地点", 0.55, 0.45));
    }
}

#[test]
fn swallowed_close_or_modal_never_confirms_map_return() {
    use super::story_map::{returned_to_story_map, verify_spot_closed};
    let back = [fragment("返回")];
    assert!(returned_to_story_map(&back, true, false, false));
    assert!(!returned_to_story_map(&back, true, false, true));
    assert!(!returned_to_story_map(&back, true, true, false));
    assert!(!returned_to_story_map(&[], true, false, false));
    assert!(!returned_to_story_map(
        &[fragment("关闭"), fragment("返回")],
        true,
        false,
        false
    ));
    let mut reads = 0;
    assert!(verify_spot_closed(|| {
        reads += 1;
        Ok(false)
    })
    .is_err());
    assert_eq!(reads, 3);
    assert_eq!(
        verify_spot_closed(|| Err("续关".into())).unwrap_err(),
        "续关"
    );
    let mut animation = [false, true].into_iter();
    verify_spot_closed(|| Ok(animation.next().unwrap())).unwrap();
}

#[test]
fn chapter_full_width_ascii_preserves_greek_tier_identity() {
    assert_eq!(canonical("Ｍ·光谱　追忆战ζ"), canonical("M·光谱 追忆战ζ"));
    assert_eq!(canonical("Ｌｏｓｔｂｅｌｔ－Ｎｏ．１"), "LostbeltNo1");
    assert_ne!(canonical("追忆战α"), canonical("追忆战ａ"));
}

fn next_marker(point: Point, fallback_y: f64) -> crate::screen::MapNextMarkerResult {
    crate::screen::MapNextMarkerResult {
        found: true,
        score: 0.99,
        marker_x: point.x,
        marker_y: point.y - 0.05,
        tap_x: point.x,
        tap_y: point.y,
        fallback_tap_y: fallback_y,
        spot_badges: vec![],
    }
}

fn stable_probe_point(probe: super::story_map::SpotProbe, target: Point) -> Result<Option<Point>, String> {
    probe.resolve("下一个", target, || Ok(next_marker(target, 0.77)))
}

#[test]
fn globe_fallback_rechecks_the_last_frame_before_a_second_tap() {
    use super::story_map::probe_map_spot_candidate;
    let globe = vec![fragment("管理室")];
    let original = Point::new(0.35, 0.43);
    for (found, fresh_x, may_tap) in [(false, 0.35, false), (true, 0.72, false), (true, 0.355, true)] {
        let mut taps = vec![];
        let mut refreshes = 0;
        let mut observations = 0;
        let result = probe_map_spot_candidate(&globe, false, |probe| {
            let tap = probe.resolve("下一个", original, || {
                assert_eq!(observations, 9);
                refreshes += 1;
                let mut marker = next_marker(Point::new(fresh_x, original.y), 0.62);
                marker.found = found;
                Ok(marker)
            })?;
            observations += 1;
            taps.extend(tap);
            if taps.len() == 2 {
                return Ok((vec![fragment("返回")], true));
            }
            Ok((globe.clone(), true))
        });
        assert_eq!(refreshes, 1);
        if may_tap {
            assert!(result.unwrap());
            assert_eq!(taps, [original, Point::new(fresh_x, 0.62)]);
        } else {
            assert!(result.unwrap_err().contains("标记已变化"));
            assert_eq!(taps, [original]);
        }
    }
}

#[test]
fn ordeal_call_one_is_not_the_imaginary_sea() {
    use super::story_map::is_imaginary_sea;
    let header = |texts: &[&str]| texts.iter().map(|t| fragment(t)).collect::<Vec<_>>();
    for map in [
        &["虚数罗针内界", "平面之月"][..],
        &["虚数罗针内界"],
        &["虚数罗計内界"],
        &["奏章Ⅰ", "虚数", "平面之月"],
        &["幸福累计都市 迪拜"],
        &[],
    ] {
        assert!(!is_imaginary_sea(&header(map)), "{map:?}");
    }
    for sea in [
        &["凹型虚数怪理", "幻想海沟"][..],
        &["虚数大海战 幻想急航"],
        &["幻想急航"],
        &["凹型虚数"],
    ] {
        assert!(is_imaginary_sea(&header(sea)), "{sea:?}");
    }
}

#[test]
fn globe_child_timeout_is_not_an_empty_search() {
    use super::story_map::{search_map_layers, MapPass};
    let result = search_map_layers(|child| {
        Ok(if child { MapPass::Unsettled } else { MapPass::Descend })
    });
    assert!(result.unwrap_err().contains("转场未稳定"));
    assert!(search_map_layers(|child| {
        Ok(if child { MapPass::Finished(None) } else { MapPass::Descend })
    }).unwrap().is_none());
}

#[test]
fn zero_ap_map_tutorial_restores_close_and_guarded_forward_only() {
    use super::story_map::{map_tutorial_allowed, map_tutorial_target, SpotSearch};
    assert!(map_tutorial_allowed(SpotSearch::Interlude(0), &[]));
    assert!(!map_tutorial_allowed(SpotSearch::CurrentMap, &[]));
    assert!(!map_tutorial_allowed(SpotSearch::Catalog(&[]), &[]));
    for labels in [vec![fragment("管理室"), fragment("返回")], vec![fragment("关闭")]] {
        assert!(!map_tutorial_allowed(SpotSearch::Interlude(0), &labels));
    }
    let close = Point::new(0.96, 0.06);
    let forward = fragment("前进");
    assert_eq!(map_tutorial_target(Some(close), &[], false), Some((close, 750)));
    assert_eq!(map_tutorial_target(None, &[forward.clone()], false).unwrap().1, 650);
    assert!(map_tutorial_target(None, &[forward.clone()], true).is_none());
    assert!(map_tutorial_target(None, &[forward.clone(), forward.clone()], false).is_none());
    assert!(map_tutorial_target(None, &[forward, fragment("使用圣晶石继续战斗")], false).is_none());
}

#[test]
fn globe_next_descends_once_and_uses_only_the_child_marker_after_loading() {
    use super::story_map::{probe_map_spot_candidate, search_map_layers, search_spot_pages, MapPass, SpotSearch};
    let mut taps = Vec::new();
    let mut frames = [
        vec![fragment("管理室")],
        vec![],
        vec![fragment("管理室"), fragment("返回")],
        vec![fragment("返回")],
        vec![fragment("关闭")],
    ]
    .into_iter();
    let mut layers = Vec::new();
    let found = search_map_layers(|child| {
        layers.push(child);
        let marker = if child {
            Point::new(0.71, 0.51)
        } else {
            Point::new(0.35, 0.43)
        };
        let buttons = [fragment(if child { "返回" } else { "管理室" })];
        if probe_map_spot_candidate(&buttons, child, |probe| {
            let tap = stable_probe_point(probe, marker)?;
            taps.extend(tap);
            Ok((frames.next().unwrap(), true))
        })? {
            return Ok(MapPass::Descend);
        }
        assert!(child);
        let mut view = story_spot_page("第1节 平面之月", false, false, 24, false);
        view.chapter_header = "罗针内界 平面之月".into();
        search_spot_pages(view, SpotSearch::CurrentMap, || panic!("unexpected scroll"))
            .map(MapPass::Finished)
    })
    .unwrap()
    .unwrap();
    assert_eq!(found.rows[0].ap, Some(24));
    assert_eq!(layers, [false, true]);
    assert_eq!(taps, [Point::new(0.35, 0.43), Point::new(0.71, 0.51)]);
    assert!(frames.next().is_none());
}

#[test]
fn globe_next_stalls_or_returns_to_globe_without_replaying_child_coordinates() {
    use super::story_map::{probe_map_spot_candidate, search_map_layers, MapPass};
    let globe = [fragment("管理室")];
    let back = [fragment("返回")];
    let point = Point::new(0.35, 0.43);
    let mut passes = 0;
    assert!(search_map_layers(|_| {
        passes += 1;
        Ok(MapPass::Descend)
    })
    .is_err());
    assert_eq!(passes, 2);
    for (from, child, to, expected) in [
        (&globe, false, globe.to_vec(), 2),
        (&globe, false, vec![], 1),
        (&globe, true, globe.to_vec(), 0),
        (&back, true, globe.to_vec(), 1),
    ] {
        let mut taps = Vec::new();
        let mut reads = 0;
        assert!(probe_map_spot_candidate(from, child, |probe| {
            let tap = stable_probe_point(probe, point)?;
            reads += 1;
            taps.extend(tap);
            Ok((to.clone(), true))
        })
        .is_err());
        assert_eq!(taps.len(), expected);
        // In-memory frames involve no waits. A stable globe exhausts both
        // nine-frame windows, a missing HUD only the first.
        assert_eq!(reads, match (expected, to.is_empty()) {
            (2, _) => 18,
            (1, true) => 9,
            _ => expected,
        });
    }
}

#[test]
fn globe_next_guards_every_poll_and_keeps_direct_list_and_ordinary_map_routes() {
    use super::map_view::check_resource_modal;
    use super::story_map::probe_map_spot_candidate;
    use crate::commands::automation::cn_nav::arbitrate_cn_modal;
    let globe = [fragment("管理室")];
    let back = [fragment("返回")];
    let point = Point::new(0.35, 0.43);
    for cancel in [true, false] {
        let mut taps = Vec::new();
        let err = probe_map_spot_candidate(&globe, false, |probe| {
            let tap = stable_probe_point(probe, point)?;
            taps.extend(tap);
            if tap.is_none() {
                if cancel {
                    return Err("已停止".into());
                }
                check_resource_modal(arbitrate_cn_modal(
                    None,
                    &[fragment("使用圣晶石继续战斗")],
                    &[],
                    &[],
                    &[],
                ))?;
            }
            Ok((vec![], false))
        })
        .unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(taps, [point]);
    }
    for (from, fallback, descend) in [
        (&globe, false, false),
        (&globe, true, true),
        (&back, true, false),
    ] {
        let mut taps = Vec::new();
        let child = probe_map_spot_candidate(from, false, |probe| {
            let tap = stable_probe_point(probe, point)?;
            taps.extend(tap);
            Ok((
                if fallback && taps.len() == 1 {
                    from.to_vec()
                } else if descend {
                    back.to_vec()
                } else {
                    vec![fragment("关闭")]
                },
                true,
            ))
        })
        .unwrap();
        assert_eq!(child, descend);
        assert_eq!(
            taps,
            if fallback {
                vec![point, Point::new(point.x, 0.77)]
            } else {
                vec![point]
            }
        );
    }
}

#[test]
fn globe_next_unstable_hud_waits_for_fresh_marker_and_never_reuses_fallback() {
    use super::story_map::{map_hud, probe_map_spot_candidate, settle_map_buttons, MapHud};
    let back = vec![fragment("返回")];
    let globe = vec![fragment("管理室")];
    let overlap = vec![fragment("管理室"), fragment("返回")];
    let stale = Point::new(0.35, 0.43);
    let fresh = Point::new(0.71, 0.51);
    for initial in [overlap.clone(), vec![], vec![fragment("返回"), fragment("管理室"), fragment("管理室")]] {
        assert_eq!(map_hud(&initial), MapHud::Transition);
        assert!(probe_map_spot_candidate(&initial, false, |_| {
            panic!("no probe or tap from an unsettled frame")
        }).is_err());
        let mut frames = [vec![], overlap.clone(), back.clone()].into_iter();
        let ready = settle_map_buttons(initial.clone(), 8, || Ok(frames.next().unwrap())).unwrap();
        assert_eq!(map_hud(&ready), MapHud::Chapter);
        let mut taps = Vec::new();
        let mut opened = [initial.clone(), back.clone()].into_iter();
        assert!(!probe_map_spot_candidate(&ready, false, |probe| {
            let tap = stable_probe_point(probe, fresh)?;
            taps.extend(tap);
            Ok((opened.next().unwrap(), true))
        }).unwrap());
        assert_eq!(taps, [fresh]);
        let mut reads = 0;
        let timed_out = settle_map_buttons(initial.clone(), 8, || {
            reads += 1;
            Ok(initial.clone())
        }).unwrap();
        assert_eq!(reads, 7);
        assert_eq!(map_hud(&timed_out), MapHud::Transition);

        let mut taps = Vec::new();
        let mut frames = [initial, globe.clone()].into_iter();
        assert!(probe_map_spot_candidate(&globe, false, |probe| {
            let tap = stable_probe_point(probe, stale)?;
            taps.extend(tap);
            Ok((frames.next().unwrap_or_else(|| globe.clone()), true))
        }).is_err());
        assert_eq!(taps, [stale]);
    }
    assert!(settle_map_buttons(overlap, 8, || Err("危险弹窗".into())).is_err());
}

#[test]
fn ordinary_map_fallback_requires_the_same_fresh_marker() {
    use super::story_map::refreshed_fallback;
    let point = Point::new(0.71, 0.51);
    let mut marker: crate::screen::MapNextMarkerResult = serde_json::from_value(serde_json::json!({
        "found": true, "score": 0.99, "markerX": 0.71, "markerY": 0.48,
        "tapX": 0.712, "tapY": 0.51, "fallbackTapY": 0.61,
        "spotBadges": [{"badgeX": 0.71, "badgeY": 0.48, "tapX": 0.71, "tapY": 0.51, "fallbackTapY": 0.62, "circularity": 0.92}]
    })).unwrap();
    assert_eq!(refreshed_fallback(&marker, "下一个", point), Some(Point::new(0.712, 0.61)));
    assert_eq!(refreshed_fallback(&marker, "橙标地点", point), Some(Point::new(0.71, 0.62)));
    marker.tap_x = 0.35;
    assert_eq!(refreshed_fallback(&marker, "下一个", point), None);
    marker.spot_badges.push(marker.spot_badges[0].clone());
    assert_eq!(refreshed_fallback(&marker, "橙标地点", point), None);
}

#[test]
fn a_missing_menu_says_what_was_on_screen_and_how_close_it_came() {
    let mut view = observation("战斗结果", "返回", &[], false);
    (view.menu, view.menu_score) = (false, 0.84);
    let (map, headers) = (target_map(), Vec::new());
    let mut route = ChapterRoute::default();
    let error = (0..8).find_map(|_| route.next(&view, &map, &headers).err()).unwrap();
    assert!(error.contains("只读到「战斗结果、返回」，菜单按钮相似度 0.84"), "{error}");
    assert_eq!(super::routing::without_menu(0., &[]), "没有读到菜单文字，菜单按钮相似度 0.00");
}

#[test]
fn a_return_after_a_battle_waits_for_the_map_instead_of_eight_empty_looks() {
    use super::map_view::MapReload;
    use std::time::Duration;
    // The run of 2026-12-26 22:49 gave up after 13 seconds without any text.
    let mut reload = MapReload::default();
    assert!(!reload.over(false, true, Duration::ZERO));
    for look in 1..40 {
        assert!(!reload.over(false, false, Duration::from_millis(500 * look)));
    }
    assert!(reload.over(true, true, Duration::from_secs(20)));

    // A support or team page stays readable and has its own way back.
    let mut page = MapReload::default();
    let over: Vec<_> = (0..3)
        .map(|_| page.over(false, true, Duration::ZERO))
        .collect();
    assert_eq!(over, [false, false, true]);
    assert!(MapReload::default().over(false, false, Duration::from_secs(60)));

    // 2026-12-27 10:04: a refused start loads for 50 seconds and shows tips.
    let mut relogin = MapReload::new(true);
    for look in 0..7 {
        assert!(!relogin.over(false, look % 2 == 0, Duration::from_secs(look)));
    }
    // Time to look for a bonus that covers the page. Nothing is handed over.
    assert!(relogin.over(false, false, Duration::from_secs(8)));
    let mut terminal = MapReload::new(true);
    for _ in 0..3 {
        assert!(!terminal.over(true, true, Duration::from_secs(91)));
    }
    assert!(terminal.over(true, true, Duration::from_secs(92)));
    assert!(MapReload::new(true).over(false, false, Duration::from_secs(150)));
}

#[test]
fn entry_reports_a_shortage_only_after_two_dialog_frames() {
    use super::free_card::{CardEntry, EntryWatch};
    use crate::commands::automation::cn_nav::{CnDangerKind, CnModalDecision};
    let short = || CnModalDecision::PauseDanger {
        kind: CnDangerKind::ApRecovery,
        reason: "出现 AP 恢复弹窗".into(),
    };
    let mut watch = EntryWatch::default();
    assert_eq!(watch.next(CnModalDecision::None, false), Ok(None));
    assert_eq!(watch.next(short(), false), Ok(None));
    // A refill dialog fading out over the support list.
    assert_eq!(watch.next(CnModalDecision::None, true), Ok(Some(CardEntry::Arrived)));
    assert_eq!(watch.next(short(), false), Ok(None));
    assert_eq!(watch.next(short(), false), Ok(Some(CardEntry::OutOfAp)));
    let revive = CnModalDecision::PauseDanger {
        kind: CnDangerKind::DefeatOrRevive,
        reason: "败北".into(),
    };
    assert_eq!(EntryWatch::default().next(revive, true), Err("败北".into()));
}

#[test]
fn interlude_search_finds_five_ap_stories_but_not_forty_ap_raids() {
    use super::story_map::{search_spot_pages, SpotSearch};
    for (ap, max_ap, found) in [(5, 0, false), (0, 0, true), (5, 5, true), (40, 5, false)] {
        let mut page = story_spot_page("第1节", false, false, ap, false);
        page.at_bottom = true;
        let result = search_spot_pages(page, SpotSearch::Interlude(max_ap), || panic!("at bottom"));
        assert_eq!(result.unwrap().is_some(), found, "{ap} AP, ceiling {max_ap}");
    }
}

#[test]
fn a_quest_to_repeat_is_entered_only_after_two_equal_prices_on_a_card_at_rest() {
    use super::free_card::settled_price;
    use crate::commands::automation::cn_daily::ApReading::{Conflict, Missing, Unconfirmed, Unique};
    use crate::runner::clock::VirtualClock;
    let at = |y| Point::new(0.7, y);
    let run = |frames: Vec<Result<Result<(Point, _), String>, String>>| {
        let mut frames = frames.into_iter();
        let mut looks = 0;
        let result = settled_price(&VirtualClock::default(), "幻想巡游", || {
            looks += 1;
            frames.next().unwrap_or_else(|| Ok(Err("未能核对自由关标题，未进入关卡".into())))
        });
        (result.map(|(point, ap)| (point.y, ap)), looks)
    };
    assert_eq!(run(vec![Ok(Ok((at(0.4), Unique(21)))), Ok(Ok((at(0.4), Unique(21))))]), (Ok((0.4, 21)), 2));
    // The drawer still slides, a digit is read wrong once, or a frame is unreadable in between.
    let (result, looks) = run(vec![
        Ok(Ok((at(0.6), Unique(21)))),
        Ok(Ok((at(0.4), Unique(21)))),
        Ok(Ok((at(0.4), Unique(2)))),
        Ok(Ok((at(0.4), Unique(21)))),
        Ok(Ok((at(0.4), Missing))),
        Ok(Ok((at(0.4), Unique(21)))),
        Ok(Err("模糊".into())),
        Ok(Ok((at(0.4), Unique(21)))),
        Ok(Ok((at(0.4), Unique(21)))),
    ]);
    assert_eq!((result, looks), (Ok((0.4, 21)), 9));
    // Without a confirmed price there is no entry, however long it is looked at.
    for unclear in [|| Missing, || Conflict, || Unconfirmed(vec![21])] {
        let (result, _) = run((0..40).map(|_| Ok(Ok((at(0.4), unclear())))).collect());
        assert!(result.unwrap_err().contains("未读清"));
    }
    // A stop or a resource dialog ends the check at once.
    assert_eq!(run(vec![Ok(Ok((at(0.4), Unique(21)))), Err("已停止".into())]), (Err("已停止".into()), 2));
}

#[test]
fn a_quest_to_repeat_may_become_cheaper_but_never_dearer_than_picked() {
    use super::free_card::check_run_price;
    for ap in [0, 10, 21] {
        assert!(check_run_price("幻想巡游", ap, 21).is_ok());
    }
    let error = check_run_price("幻想巡游", 22, 21).unwrap_err();
    assert!(error.contains("22 AP") && error.contains("21 AP"));
}

/// 新宿 as the game shows it: one screen is 584 of the map, and the emulator of
/// 2026-12-31 moved it by half of a drag. 塔顶楼 was given up one drag too early.
#[test]
fn far_spots_are_reached_when_the_map_follows_only_part_of_a_drag() {
    let spots: Vec<MapSpot> = [
        ("代代木二丁目", 408., 1122.), ("国道20号", 620., 890.), ("居所", 806., 1116.),
        ("新宿站", 1078., 867.), ("新宿四丁目", 1651., 1008.), ("歌舞伎町", 1494., 655.),
        ("枪身塔", 570., 678.), ("舞会会场", 317., 846.), ("塔顶楼", 490., 198.),
        ("新宿御苑", 1792., 1183.), ("新宿二丁目", 1831., 899.), ("塔下层", 546., 538.),
    ]
    .iter()
    .zip(20101..)
    .map(|(&(name, x, y), id)| MapSpot {
        id,
        name: name.into(),
        aliases: vec![],
        x,
        y,
        quests: vec![MapQuest { id: id * 10, name: "free".into(), kind: "free".into() }],
    })
    .collect();
    let map = ChapterMap {
        war: "亚种特异点Ⅰ".into(),
        long_name: "亚种特异点Ⅰ 恶性隔绝魔境 新宿".into(),
        image: None,
        width: 2048,
        height: 1434,
        spots,
    };
    // The game hides the name of a passed story spot.
    let shown = |s: &&MapSpot| s.name != "塔下层";
    for gain in [0.4, 0.5, 0.7, 1.0, 1.2] {
        for from in map.spots.iter().filter(shown) {
            for to in map.spots.iter().filter(shown) {
                let mut cam = (from.x.clamp(520., 1528.), from.y.clamp(260., 1160.));
                let mut planner = PanPlanner::new(&map);
                let mut found = false;
                for _ in 0..24 {
                    let rows: Vec<OcrFragment> = map
                        .spots
                        .iter()
                        .filter(shown)
                        .filter_map(|s| {
                            let x = 0.5 + (s.x - cam.0) / 1040.;
                            let y = 0.45 + (s.y - cam.1) / 584.;
                            ((0.06..=0.94).contains(&x) && (0.115..=0.93).contains(&y)).then(|| OcrFragment {
                                text: s.name.clone(),
                                ocr_confidence: 0.99,
                                region: NormRect { x: x - 0.04, y: y - 0.02, w: 0.08, h: 0.04 },
                            })
                        })
                        .collect();
                    match planner.next(&rows, &map, &to.name, &[to.name.clone()], (to.x, to.y), "到不了") {
                        Ok(PanAction::Found(_)) => {
                            found = true;
                            break;
                        }
                        Ok(PanAction::Drag(dx, dy)) => {
                            cam.0 = (cam.0 - dx * gain * 1040.).clamp(520., 1528.);
                            cam.1 = (cam.1 - dy * gain * 584.).clamp(260., 1160.);
                        }
                        other => panic!("{gain} {} -> {}: {other:?}", from.name, to.name),
                    }
                }
                assert!(found, "{gain} {} -> {}", from.name, to.name);
            }
        }
    }
}

/// Read from the game on 2026-12-31 with 公众集会堂 right behind the chapter title.
#[test]
fn a_spot_name_behind_the_title_does_not_hide_the_chapter() {
    let row = |text: &str, conf| OcrFragment { ocr_confidence: conf, ..fragment(text) };
    let header = [
        row("禁忌降临庭园", 0.705),
        row("塞勒姆", 0.999),
        row("公众集会堂", 1.0),
        row("亚种特异点IV", 0.941),
        row("A.D.1692", 1.0),
    ];
    let is = |war: &str, title: &str| chapter_matches(&header, war, &format!("{war}\n{title}"));
    assert!(is("亚种特异点Ⅳ", "禁忌降临庭园 塞勒姆"));
    assert!(!is("亚种特异点Ⅰ", "恶性隔绝魔境 新宿"));
    assert!(!is("亚种特异点Ⅱ", "传承地底世界 雅戈泰"));
    assert!(!is("第四特异点", "死界魔雾都市 伦敦"));
    let doubtful = header.map(|r| OcrFragment { ocr_confidence: r.ocr_confidence.min(0.85), ..r });
    assert!(!chapter_matches(&doubtful, "亚种特异点Ⅳ", "亚种特异点Ⅳ\n禁忌降临庭园 塞勒姆"));
}

/// Terminal rows as read from the game on 2026-12-31. The lone 1 is missing.
fn terminal_archives(first: Option<(&str, f64)>) -> Vec<OcrFragment> {
    let row = |text: &str, conf, x, w, y| OcrFragment {
        text: text.into(),
        ocr_confidence: conf,
        region: NormRect { x, y, w, h: 0.05 },
    };
    let mut rows = vec![
        row("Ordeal Call", 0.99, 0.61, 0.21, 0.28),
        row("主线记录 1.5", 0.94, 0.646, 0.21, 0.523),
        row("主线记录", 1.0, 0.646, 0.13, 0.756),
        row("完成", 1.0, 0.85, 0.05, 0.60),
        row("菜单", 1.0, 0.895, 0.055, 0.88),
    ];
    rows.extend(first.map(|(text, conf)| row(text, conf, 0.835, 0.012, 0.757)));
    rows
}

#[test]
fn the_first_archive_is_found_although_its_thin_number_is_not_read() {
    for first in [None, Some(("1", 0.97))] {
        let rows = terminal_archives(first);
        let tap = terminal_archive_entry(&rows, "1").unwrap();
        assert!((tap.y - 0.781).abs() < 1e-6 && (tap.x - 0.711).abs() < 1e-6);
        assert!((terminal_archive_entry(&rows, "1.5").unwrap().y - 0.548).abs() < 1e-6);
        assert!(terminal_archive_entry(&rows, "2").is_none());
        assert!(!has_unread_archive(&rows));
    }
    // Cut off at the bottom, where 菜单 hides the 1.5 as well, it proves nothing.
    let mut cut = terminal_archives(None);
    cut.retain(|r| r.text == "主线记录" || r.text == "菜单");
    cut[0].region.y = 0.90;
    assert!(terminal_archive_entry(&cut, "1").is_none() && !has_unread_archive(&cut));
    // Something stands there but is not a number: neither taken for the first one nor ignored.
    let rows = terminal_archives(Some(("l", 0.55)));
    assert!(terminal_archive_entry(&rows, "1").is_none() && has_unread_archive(&rows));
}

#[test]
fn a_chapter_behind_an_unread_archive_is_never_called_closed() {
    let map = ChapterMap {
        war: "特异点F".into(),
        long_name: "特异点F\n燃烧污染都市 冬木".into(),
        image: None,
        width: 2048,
        height: 2048,
        spots: vec![],
    };
    let end = |rows: Vec<OcrFragment>| {
        let mut route = ChapterRoute::default();
        let view = MenuObservation { banners: rows, ..observation("终端", "通知", &[], true) };
        (0..12).find_map(|_| route.next_typed(&view, &map, &[]).err())
    };
    assert!(matches!(end(terminal_archives(Some(("l", 0.55)))), Some(NavError::Uncertain(_))));
    // One bad look on the way down is made good on the way up.
    let mut route = ChapterRoute::default();
    let looks = [Some(("l", 0.55)), None];
    let result = (0..14).find_map(|i| {
        let mut banners = terminal_archives(looks[usize::from(i > 0)]);
        banners.retain(|r| i == 0 || r.text != "主线记录");
        let view = MenuObservation { banners, ..observation("终端", "通知", &[], true) };
        route.next_typed(&view, &map, &[]).err()
    });
    assert!(matches!(result, Some(NavError::ChapterNotFound(_))));
    // But one that is still not read at the bottom has not passed since.
    let mut route = ChapterRoute::default();
    let result = (0..14).find_map(|i| {
        let mut banners = terminal_archives(Some(("l", 0.55)));
        banners.retain(|r| i < 3 || !(r.text == "主线记录" || r.text == "l"));
        let view = MenuObservation { banners, ..observation("终端", "通知", &[], true) };
        route.next_typed(&view, &map, &[]).err()
    });
    assert!(matches!(result, Some(NavError::Uncertain(_))));
    // A new account has no archive at all, and its later chapters really are closed.
    let mut fresh = terminal_archives(None);
    fresh.retain(|r| !r.text.contains("主线记录"));
    assert!(matches!(end(fresh), Some(NavError::ChapterNotFound(_))));
}

/// 新宿 from the terminal, as reported for v0.43.1: 1.5 opened and closed without end.
fn shinjuku() -> ChapterMap {
    ChapterMap {
        war: "亚种特异点Ⅰ".into(),
        long_name: "亚种特异点Ⅰ\n恶性隔绝魔境 新宿".into(),
        ..target_map()
    }
}

fn archive_terminal() -> MenuObservation {
    MenuObservation { banners: terminal_archives(None), ..observation("终端", "通知", &[], true) }
}

fn opened_archive(header: &[(&str, f64)], banners: &[&str]) -> MenuObservation {
    MenuObservation {
        header: header
            .iter()
            .map(|&(text, ocr_confidence)| OcrFragment { ocr_confidence, ..fragment(text) })
            .collect(),
        ..observation("", "关闭", banners, false)
    }
}

#[test]
fn an_archive_stays_open_while_its_title_is_still_coming() {
    let map = shinjuku();
    let mut route = ChapterRoute::default();
    assert!(matches!(route.next(&archive_terminal(), &map, &[]), Ok(RouteAction::Tap(_))));
    for header in [&[][..], &[("Main", 0.99)][..], &[("主线记", 0.6)][..]] {
        let view = opened_archive(header, &[]);
        assert!(matches!(route.next(&view, &map, &[]), Ok(RouteAction::Wait)));
    }
    let view = opened_archive(&[("主线记录 1.5", 0.95)], &["恶性隔绝魔境 新宿"]);
    assert!(matches!(route.next(&view, &map, &[]), Ok(RouteAction::Tap(_))));
}

#[test]
fn an_archive_without_a_readable_number_is_the_one_just_opened() {
    let map = shinjuku();
    let number_lost = opened_archive(&[("主线记录", 1.0), ("1.", 0.7)], &["恶性隔绝魔境 新宿"]);
    let mut route = ChapterRoute::default();
    // Without a tap before, nothing tells which archive it is.
    assert_eq!(route.archive_here(&number_lost.header, &number_lost.buttons), None);
    assert!(matches!(route.next(&archive_terminal(), &map, &[]), Ok(RouteAction::Tap(_))));
    assert_eq!(route.archive_here(&number_lost.header, &number_lost.buttons), Some("1.5"));
    // A number that is read counts more than the tap.
    let other = [fragment("主线记录 2")];
    assert_eq!(route.archive_here(&other, &number_lost.buttons), Some("2"));
    let RouteAction::Tap(tap) = route.next(&number_lost, &map, &[]).unwrap() else {
        panic!("the chapter is on this page");
    };
    let chapter = banner_match(&number_lost.banners, &map.war, &map.long_name).unwrap().tap;
    assert_eq!((tap.x, tap.y), (chapter.x, chapter.y));
}

#[test]
fn a_chapter_is_not_tapped_again_while_its_archive_fades() {
    let map = shinjuku();
    let mut route = ChapterRoute::default();
    assert!(matches!(route.next(&archive_terminal(), &map, &[]), Ok(RouteAction::Tap(_))));
    let archive = opened_archive(&[("主线记录 1.5", 0.95)], &["恶性隔绝魔境 新宿"]);
    assert!(matches!(route.next(&archive, &map, &[]), Ok(RouteAction::Tap(_))));
    let fading = opened_archive(&[("Main", 0.99)], &[]);
    for view in [&fading, &archive, &fading, &archive] {
        assert!(matches!(route.next(view, &map, &[]), Ok(RouteAction::Wait)));
    }
}

#[test]
fn the_fallback_archive_is_also_known_without_its_number() {
    let map = ChapterMap {
        war: "Lostbelt No.1".into(),
        long_name: "Lostbelt No.1\n永久冻土帝国 阿纳斯塔西娅".into(),
        ..target_map()
    };
    let mut terminal = archive_terminal();
    terminal.banners.retain(|r| !r.text.contains("主线记录"));
    terminal.banners.push(OcrFragment {
        region: NormRect { x: 0.646, y: 0.523, w: 0.21, h: 0.05 },
        ..fragment("主线记录 2")
    });
    let mut route = ChapterRoute::default();
    let tapped = (0..12).any(|_| matches!(route.next(&terminal, &map, &[]), Ok(RouteAction::Tap(_))));
    assert!(tapped);
    let opened = opened_archive(&[("主线记录", 1.0)], &["永久冻土帝国 阿纳斯塔西娅"]);
    assert_eq!(route.archive_here(&opened.header, &opened.buttons), Some("2"));
    assert!(matches!(route.next(&opened, &map, &[]), Ok(RouteAction::Tap(_))));
}

#[test]
fn an_archive_that_is_never_recognised_ends_with_a_clear_message() {
    let map = shinjuku();
    for header in [&[][..], &[("主线记录 1", 0.99)][..]] {
        let mut route = ChapterRoute::default();
        let (mut terminal, mut opened, mut error) = (true, 0, None);
        for _ in 0..96 {
            let view = if terminal { archive_terminal() } else { opened_archive(header, &["A"]) };
            match route.next(&view, &map, &[]) {
                Ok(RouteAction::Tap(_)) => {
                    opened += usize::from(terminal);
                    terminal = !terminal;
                }
                Ok(_) => {}
                Err(message) => {
                    error = Some(message);
                    break;
                }
            }
        }
        assert_eq!(opened, 3);
        assert!(error.unwrap().contains("主线记录 1.5"));
    }
}

/// Read from the game on 2026-12-31 with 卡尼 of 第五特异点 open.
#[test]
fn a_neighbour_shining_through_does_not_hide_which_place_is_open() {
    let spot = |id, name: &str| MapSpot {
        id,
        name: name.into(),
        aliases: vec![],
        x: 100.0 * id as f64,
        y: 100.0,
        quests: vec![],
    };
    let map = ChapterMap {
        war: "第五特异点".into(),
        long_name: "第五特异点\n北美神话大战 合众为一".into(),
        image: None,
        width: 2048,
        height: 2048,
        spots: vec![spot(1, "卡尼"), spot(2, "丹佛"), spot(3, "里弗顿")],
    };
    let row = |text: &str, x: f64, y: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 1.0,
        region: NormRect { x: x - 0.02, y: y - 0.02, w: 0.04, h: 0.04 },
    };
    let read = |rows: &[OcrFragment], target: &str| listing_plaque(rows, &map, &[target.into()]);
    let open = [row("丹佛", 0.405, 0.656), row("卡尼", 0.276, 0.675)];
    assert_eq!(read(&open, "卡尼"), ListingPlaque::Unique(true));
    assert_eq!(read(&open, "丹佛"), ListingPlaque::Unique(false));
    // Without the plaque in its place two names still prove nothing.
    let map_only = [row("丹佛", 0.405, 0.656), row("里弗顿", 0.30, 0.61)];
    assert_eq!(read(&map_only, "丹佛"), ListingPlaque::Ambiguous);
    assert_eq!(read(&[], "丹佛"), ListingPlaque::Missing);
}

/// 下总国 as read from the game on 2026-12-31, with 后山 in plain sight above 草庵.
#[test]
fn a_small_name_missed_on_the_whole_map_is_looked_for_in_a_close_up() {
    let spot = |id, name: &str, x, y| MapSpot {
        id,
        name: name.into(),
        aliases: vec![],
        x,
        y,
        quests: vec![MapQuest { id: id * 10, name: "free".into(), kind: "free".into() }],
    };
    let map = ChapterMap {
        war: "亚种平行世界".into(),
        long_name: "亚种平行世界\n尸山血河舞台 下总国".into(),
        image: None,
        width: 2048,
        height: 1434,
        spots: vec![
            spot(20306, "草庵", 1156., 421.),
            spot(20314, "后山", 1035., 258.),
            spot(20316, "荒川之原", 382., 662.),
        ],
    };
    let row = |text: &str, x: f64, y: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 1.0,
        region: NormRect { x: x - 0.02, y: y - 0.02, w: 0.04, h: 0.04 },
    };
    let area = |rows: &[OcrFragment], name: &str, at| {
        missed_label_area(rows, &map, &[name.into()], at, (960., 540.))
    };
    let seen = [row("草庵", 0.63, 0.692)];
    let [x, y, w, h] = area(&seen, "后山", (1035., 258.)).unwrap();
    assert!(x < 0.48 && x + w > 0.54 && y < 0.38 && y + h > 0.44, "{x} {y}");
    // Off the screen, or already read: nothing to look for.
    assert!(area(&seen, "荒川之原", (382., 662.)).is_none());
    assert!(area(&[seen[0].clone(), row("后山", 0.51, 0.41)], "后山", (1035., 258.)).is_none());
    assert!(area(&[], "后山", (1035., 258.)).is_none());
    // Two characters read with 0.85 are enough to be tapped, so nothing is missing.
    let faint = OcrFragment { ocr_confidence: 0.85, ..row("后山", 0.51, 0.41) };
    assert!(area(&[seen[0].clone(), faint], "后山", (1035., 258.)).is_none());
}

#[test]
fn a_short_title_read_right_but_faintly_is_not_called_closed() {
    let card = |text: &str, conf| OcrFragment { ocr_confidence: conf, ..fragment(text) };
    let find = |text: &str, conf, title: &str| {
        resolve_free_card_title(&mut vec![card(text, conf), card("自由关卡", 1.0)], title).unwrap()
    };
    assert_eq!(find("千手千眼", 0.884, "千手千眼"), Some(0));
    assert_eq!(find("千手干眼", 0.864, "千手千眼"), Some(0));
    assert_eq!(find("千手千眼", 0.80, "千手千眼"), None);
    assert_eq!(find("无名灵峰", 0.99, "千手千眼"), None);
}

#[test]
fn a_list_that_still_slides_is_not_tapped() {
    let at = |text: &str, y: f64| OcrFragment {
        text: text.into(),
        ocr_confidence: 1.0,
        region: NormRect { x: 0.6, y, w: 0.1, h: 0.05 },
    };
    // After 关闭 the terminal showed 主线记录1.5 at 0.309, a moment later 主线记录 1.
    let sliding = [at("主线记录1.5", 0.309), at("主线记录", 0.54), at("菜单", 0.88)];
    let resting = [at("主线记录", 0.309), at("主线物语", 0.54), at("菜单", 0.88)];
    assert!(!banners_at_rest(&[], &sliding));
    assert!(!banners_at_rest(&sliding, &resting));
    assert!(banners_at_rest(&resting, &resting));
    // An advertisement above it may change, a barely moving list may not.
    let mut advert = resting.to_vec();
    advert.push(at("圣晶石召唤", 0.2));
    assert!(banners_at_rest(&resting, &advert));
    let creeping = [at("主线记录", 0.33), at("主线物语", 0.56), at("菜单", 0.88)];
    assert!(!banners_at_rest(&creeping, &resting));
    // A blank page in between does not make a sliding list safe.
    let mut slide = Slide::default();
    assert!(matches!(slide.look(&[]), SlideLook::AtRest));
    assert!(matches!(slide.look(&sliding), SlideLook::Again));
    assert!(matches!(slide.look(&[]), SlideLook::AtRest));
    assert!(matches!(slide.look(&sliding), SlideLook::Again));
    assert!(matches!(slide.look(&resting), SlideLook::Again));
    assert!(matches!(slide.look(&resting), SlideLook::AtRest));
    // From then on the route scrolls by itself, and a list that never rests ends it.
    assert!(matches!(slide.look(&sliding), SlideLook::AtRest));
    // The old page stood still, then the new one slides in.
    for blank in [true, false] {
        let mut slide = Slide::default();
        assert!(matches!(slide.look(&advert), SlideLook::Again));
        assert!(matches!(slide.look(&advert), SlideLook::AtRest));
        slide.expect_page();
        assert!(matches!(slide.look(&advert), SlideLook::AtRest));
        slide.expect_page();
        if blank {
            assert!(matches!(slide.look(&[]), SlideLook::AtRest));
        }
        assert!(matches!(slide.look(&sliding), SlideLook::Again));
        assert!(matches!(slide.look(&resting), SlideLook::Again));
        assert!(matches!(slide.look(&resting), SlideLook::AtRest));
    }
    let mut slide = Slide::default();
    let end = (0..40).find(|i| {
        let moved = [at("主线记录", 0.2 + f64::from(i % 5) * 0.1)];
        matches!(slide.look(&moved), SlideLook::NeverRests)
    });
    assert_eq!(end, Some(11));
    // Nothing but 菜单 in common says nothing.
    assert!(!banners_at_rest(&[at("菜单", 0.88)], &[at("菜单", 0.88)]));
}

#[test]
fn look_alike_characters_find_the_quest_and_never_mix_up_two() {
    // Read on the terminal of a real account: 入 came back as 人 with 0.949.
    let mut rows = vec![OcrFragment {
        text: "寂静的人海口".into(),
        ocr_confidence: 0.949,
        region: NormRect { x: 0.607, y: 0.19, w: 0.1, h: 0.03 },
    }];
    assert_eq!(resolve_free_card_title(&mut rows, "寂静的入海口"), Ok(Some(0)));
    assert_eq!(spot_label("入海口"), spot_label("人海口"));

    let packed = include_bytes!("../../../../resources/data-pack/cn-v1.json.gz");
    let mut text = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&packed[..]), &mut text).unwrap();
    let data: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut quests = std::collections::HashMap::new();
    let mut spots = std::collections::HashMap::new();
    let mut open = vec![&data];
    let mut seen = 0;
    while let Some(value) = open.pop() {
        if let Some(list) = value.as_array() {
            open.extend(list);
        }
        let Some(fields) = value.as_object() else { continue };
        open.extend(fields.values());
        let text = |key: &str| fields.get(key).and_then(|v| v.as_str());
        let (Some(title), Some(spot)) = (text("title").or(text("name")), text("spot")) else {
            continue;
        };
        let chapter = fields.get("chapterId").and_then(|v| v.as_i64());
        seen += 1;
        let place = canonical(spot);
        let other = spots.entry((chapter, fold_look_alikes(&place))).or_insert(place.clone());
        assert_eq!(*other, place, "two places of chapter {chapter:?}");
        let title = canonical(title);
        let other = quests
            .entry((chapter, place, fold_look_alikes(&title)))
            .or_insert(title.clone());
        assert_eq!(*other, title, "two quests of {spot} in chapter {chapter:?}");
    }
    assert!(seen > 10_000, "{seen}");
}

#[test]
fn a_title_that_two_chapters_share_does_not_prove_which_list_is_open() {
    use super::story_map::titles_of_this_chapter_only;
    let maps = bundled_chapter_maps();
    for (name, quest, shared) in [("迪拜", 94141200, vec!["序幕"]), ("通古斯卡", 94071014, vec![])] {
        let map = maps
            .iter()
            .find(|m| m.spots.iter().any(|s| s.quests.iter().any(|q| q.id == quest)))
            .unwrap();
        assert!(map.long_name.contains(name));
        let titles: Vec<String> = map
            .spots
            .iter()
            .flat_map(|s| s.quests.iter())
            .filter(|q| q.kind == "main")
            .map(|q| q.name.clone())
            .collect();
        let own = titles_of_this_chapter_only(&maps, map, &titles);
        let missing: Vec<&str> =
            titles.iter().filter(|t| !own.contains(t)).map(String::as_str).collect();
        assert_eq!(missing, shared, "{name}");
    }
}

/// The 主线物语 archive of 2027-01-01: text, height of its middle and confidence.
fn archive_page(rows: &[(&str, f64, f64)], badges: &[f64]) -> MenuObservation {
    let banners = rows
        .iter()
        .map(|&(text, y, confidence)| OcrFragment {
            text: text.into(),
            region: crate::screen::NormRect {
                x: if text.chars().all(|c| c.is_ascii_digit()) { 0.93 } else { 0.62 },
                y: y - 0.02,
                w: 0.03,
                h: 0.04,
            },
            ocr_confidence: confidence,
        })
        .collect();
    let badges = badges
        .iter()
        .map(|&y| TerminalBannerBadge { x: 0.942, y, w: 0.031, h: 0.054, circularity: 0.88, suspect: false })
        .collect();
    MenuObservation {
        header: vec![],
        buttons: vec![fragment("关闭")],
        banners,
        menu: true,
        menu_score: 1.,
        terminal: false,
        map_spots_confirmed: false,
        terminal_badges: Some(badges),
    }
}

#[test]
fn a_finished_main_interlude_is_recognised_in_the_archive_by_what_its_banner_says() {
    let top = [
        ("主线物语", 0.19, 0.999), ("名流", 0.262, 0.826), ("复日体验！", 0.312, 0.978),
        ("-完成-", 0.358, 0.976), ("主线物语", 0.437, 1.0), ("15", 0.47, 1.0),
        ("死想显现界域", 0.534, 0.999), ("Traum", 0.534, 1.0), ("-完成-", 0.619, 0.972),
        ("主线物语", 0.712, 1.0), ("通古斯卡", 0.789, 1.0), ("圣域", 0.848, 0.999),
    ];
    let middle = [
        ("-完成-", 0.175, 0.966), ("主线物语", 0.269, 1.0), ("通古斯卡", 0.346, 1.0),
        ("-完成-", 0.437, 0.97), ("主线物语", 0.519, 1.0), ("13", 0.549, 1.0),
        ("平安京", 0.613, 1.0), ("地狱界曼茶罗", 0.612, 0.935), ("-完成-", 0.696, 0.957),
        ("主线物语", 0.79, 1.0), ("幻想", 0.856, 0.964),
    ];
    let bottom = [
        ("主线物语", 0.362, 0.999), ("2", 0.382, 1.0), ("深海电脑乐土", 0.421, 0.923),
        ("SE.RA.PH", 0.471, 0.974), ("主线物语", 0.624, 0.998), ("冥界", 0.662, 0.998),
        ("圣诞快乐", 0.733, 1.0), ("一完成-", 0.791, 0.86),
    ];
    let maps = bundled_chapter_maps();
    for (quest, rows, badges, finished) in [
        (94141201, &top[..], vec![0.47], true),
        (94071002, &middle[..], vec![0.548], true),
        (94046901, &bottom[..], vec![0.3815], true),
        // The ribbon stands there too, but free quests are still waiting.
        (93001001, &middle[..], vec![0.548], false),
        // Every story is done once a number is missing, never before.
        (94071002, &middle[..], vec![0.30, 0.548], false),
    ] {
        let named = if quest == 93001001 {
            maps.iter().find(|m| m.long_name.contains("平安京"))
        } else {
            maps.iter().find(|m| m.spots.iter().any(|s| s.quests.iter().any(|q| q.id == quest)))
        };
        let map = named.unwrap();
        let page = archive_page(rows, &badges);
        let mut route = ChapterRoute::with_skip_cleared_banner(true);
        let action = route.next_typed(&page, map, &[]);
        if finished {
            assert!(matches!(&action, Err(NavError::ChapterAlreadyCleared(_))), "{} {action:?}", map.war);
        } else {
            assert!(matches!(&action, Ok(RouteAction::Tap(_))), "{} {action:?}", map.war);
        }
        // Story pushing has not asked, so it opens the chapter as before.
        let mut route = ChapterRoute::with_skip_cleared_banner(false);
        assert!(matches!(route.next_typed(&page, map, &[]), Ok(RouteAction::Tap(_))), "{}", map.war);
    }
}

/// Recorded on 2027-01-01 at 23:16: the list opens a little scrolled, and the label of
/// its first banner is above the page. A tap on a finished banner does nothing.
#[test]
fn a_first_banner_whose_label_is_hidden_is_scrolled_back_before_it_is_judged() {
    let hidden = [
        ("名流", 0.19, 0.94), ("夏日体验！", 0.238, 0.92), ("-完成-", 0.285, 0.94),
        ("主线物语", 0.363, 1.0), ("15", 0.397, 1.0), ("死想显现界域", 0.46, 1.0),
        ("Traum", 0.461, 1.0), ("-完成-", 0.546, 0.95), ("主线物语", 0.638, 0.93),
        ("通古斯卡", 0.716, 1.0), ("圣域", 0.771, 1.0), ("-完成-", 0.806, 0.93),
    ];
    let shown = [
        ("主线物语", 0.19, 0.999), ("名流", 0.262, 0.826), ("复日体验！", 0.312, 0.978),
        ("-完成-", 0.358, 0.976), ("主线物语", 0.437, 1.0), ("15", 0.47, 1.0),
        ("死想显现界域", 0.534, 0.999), ("Traum", 0.534, 1.0), ("-完成-", 0.619, 0.972),
    ];
    let maps = bundled_chapter_maps();
    let dubai = maps
        .iter()
        .find(|m| m.spots.iter().any(|s| s.quests.iter().any(|q| q.id == 94141201)))
        .unwrap();
    let hidden = archive_page(&hidden, &[0.397]);
    let mut route = ChapterRoute::with_skip_cleared_banner(true);
    let action = route.next_typed(&hidden, dubai, &[]);
    assert!(matches!(action, Ok(RouteAction::Scroll { upward: true })), "{action:?}");
    let action = route.next_typed(&archive_page(&shown, &[0.47]), dubai, &[]);
    assert!(matches!(action, Err(NavError::ChapterAlreadyCleared(_))), "{action:?}");
    // Only once, and never for a caller that does not ask whether it is finished.
    let mut route = ChapterRoute::with_skip_cleared_banner(true);
    route.next_typed(&hidden, dubai, &[]).unwrap();
    assert!(matches!(route.next_typed(&hidden, dubai, &[]), Ok(RouteAction::Tap(_))));
    let mut route = ChapterRoute::with_skip_cleared_banner(false);
    assert!(matches!(route.next_typed(&hidden, dubai, &[]), Ok(RouteAction::Tap(_))));
}
