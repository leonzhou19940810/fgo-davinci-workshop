//! Return control to the CN scheduler without interacting with quests or dialogs.
use super::readings::{
    archive_number, canonical, chapter_matches, is_main_interlude_archive,
    map_spots_confirm_chapter, unique_label, world_header,
};
use super::map_view::MAP_BODY_AREA;
use super::runtime::is_cn_terminal;
use crate::commands::automation::{
    cn_activity::is_grand_page,
    cn_daily::quest_row,
    cn_enhancement_entry::with_cn_menu_linked,
    cn_nav::{
        fragments_in_rect, input_size_for_frame, probe_cn_modal, rect, refresh_after_input,
        CnModalDecision, STORY_MODAL_UNIFIED_AREA,
    },
};
use crate::commands::quest_guide::QuestGuideCache;
use crate::commands::quest_map::ChapterMap;
use crate::commands::settings::AdbDeviceSettings;
use crate::device_operation::OperationCancellation;
use crate::runner::{is_battle_result_screen, is_cn_story_start_confirm_body};
use crate::scheduler::SchedulerStore;
use crate::screen::{OcrFragment, Point, Screen, SidecarClient};
use crate::sync_util::MutexExt;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use tauri::Manager;

const MAX_WAITS: u8 = 16;
const MAX_BACK_TAPS: u8 = 6;

#[derive(Debug, PartialEq)]
enum Step {
    Done,
    Wait,
    Back(Point),
}

#[derive(Default)]
struct ReturnRoute {
    waits: u8,
    taps: u8,
}

impl ReturnRoute {
    fn next(
        &mut self,
        screen: Screen,
        modal: CnModalDecision,
        read_menu: impl FnOnce() -> Result<Step, String>,
    ) -> Result<Step, String> {
        if modal != CnModalDecision::None {
            return Err("存在未处理弹窗，未自动返回终端".into());
        }
        // Result overlays can still show the underlying menu. Conversely the
        // battle detector reports Unknown on real maps and Grand pages too.
        let step = if is_battle_result_screen(screen) {
            Step::Wait
        } else if matches!(
            screen,
            Screen::Unknown
                | Screen::InterludeMap
                | Screen::InterludeList
                | Screen::SupportSelect
                | Screen::TeamConfirm
        ) {
            read_menu()?
        } else {
            return Err(format!("当前位于 {screen}，未自动返回终端"));
        };
        match step {
            Step::Done => {}
            Step::Wait if self.waits < MAX_WAITS => self.waits += 1,
            Step::Back(_) if self.taps < MAX_BACK_TAPS => self.taps += 1,
            Step::Wait => return Err("等待转场超时，未能核实终端或返回按钮".into()),
            Step::Back(_) => return Err("已达到返回次数上限，尚未回到终端".into()),
        }
        Ok(step)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Unverified,
    Navigation,
    Grand,
    /// Support or team page. Nothing is spent before the quest starts.
    Prebattle,
}

// The bottom-right menu and top-left close control are also present in Summon,
// Shop and My Room. They provide no evidence of the page behind those controls.
fn header_page(header: &[OcrFragment], maps: &[ChapterMap]) -> Result<Page, String> {
    let title: String = header
        .iter()
        .filter(|r| r.ocr_confidence >= 0.85)
        .map(|r| canonical(&r.text))
        .collect();
    if ["召唤", "商店", "强化", "达芬奇工房", "个人空间", "我的房间"]
        .iter()
        .any(|word| title.contains(word))
    {
        return Err("当前位于非关卡菜单，未自动返回终端".into());
    }
    if is_grand_page(header) {
        return Ok(Page::Grand);
    }
    if world_header(header)
        || archive_number(header).is_some()
        || ["白纸化地球", "迦勒底之门", "每日任务"]
            .iter()
            .any(|name| unique_label(header, name).is_some())
        || maps
            .iter()
            .any(|map| chapter_matches(header, &map.war, &map.long_name))
    {
        return Ok(Page::Navigation);
    }
    Ok(Page::Unverified)
}

fn body_page(
    header: &[OcrFragment],
    buttons: &[OcrFragment],
    rows: &[OcrFragment],
    maps: &[ChapterMap],
) -> Page {
    if is_grand_page(rows) {
        return Page::Grand;
    }
    let banners = fragments_in_rect(rows, rect(0.5, 0.13, 0.47, 0.82));
    if is_main_interlude_archive(header, buttons, &banners, false) {
        return Page::Navigation;
    }
    // A washed-out title can still leave two catalog locations on a map, or
    // an event/raid quest title and its own AP row on a spot list.
    if unique_label(buttons, "关闭").is_none() {
        let [x, y, w, h] = MAP_BODY_AREA;
        let spots = fragments_in_rect(rows, rect(x, y, w, h));
        // Shared spot names can leave the chapter ambiguous. Every match still
        // identifies a map, and this route never selects a specific location.
        if maps
            .iter()
            .any(|map| map_spots_confirm_chapter(&spots, &map.spots, &[]))
        {
            return Page::Navigation;
        }
    }
    for row in rows {
        if row.ocr_confidence < 0.90
            || !(0.47..0.96).contains(&row.region.x)
            || !(0.12..0.89).contains(&row.region.y)
            || !matches!(quest_row(rows, &row.text), Some((_, Some(_))))
        {
            continue;
        }
        let title = canonical(&row.text);
        if !title.is_empty()
            && maps
                .iter()
                .flat_map(|m| &m.spots)
                .flat_map(|s| &s.quests)
                .any(|q| canonical(&q.name) == title)
        {
            return Page::Navigation;
        }
    }
    Page::Unverified
}

fn read_unknown_page(
    cv: &mut SidecarClient,
    frame: &Path,
    buttons: &[OcrFragment],
    maps: &[ChapterMap],
    check: impl Fn() -> Result<(), String>,
) -> Result<Page, String> {
    check()?;
    let header = cv
        .ocr_region(Some(frame), rect(0.47, 0., 0.53, 0.12))?
        .fragments;
    let page = header_page(&header, maps)?;
    if page != Page::Unverified {
        return Ok(page);
    }
    for key in ["gateTitle", "dailyTitle"] {
        check()?;
        if cv
            .find_element_by_name(Some(frame), "DailyQuestMenu", key)?
            .found
        {
            return Ok(Page::Navigation);
        }
    }
    check()?;
    let narrow = cv
        .ocr_region(Some(frame), rect(0.65, 0., 0.35, 0.12))?
        .fragments;
    let page = header_page(&narrow, maps)?;
    if page != Page::Unverified {
        return Ok(page);
    }
    check()?;
    let rows = cv
        .ocr_activity(Some(frame), rect(0.14, 0., 0.86, 0.88), None)?
        .fragments;
    let page = body_page(&header, buttons, &rows, maps);
    if page != Page::Unverified || unique_label(buttons, "关闭").is_none() {
        return Ok(page);
    }
    check()?;
    let list = cv.read_cn_story_list(frame)?;
    Ok(
        if list.rows.iter().any(|r| {
            !r.title.trim().is_empty()
                && (r.is_free_quest || r.total.is_some() || r.ap.is_some() || r.locked)
        }) {
            Page::Navigation
        } else {
            Page::Unverified
        },
    )
}

fn menu_step(
    screen: Screen,
    title: bool,
    menu: bool,
    buttons: &[OcrFragment],
    identify_unknown: impl FnOnce() -> Result<Page, String>,
) -> Result<Step, String> {
    if is_cn_terminal(title, menu, buttons) {
        return Ok(Step::Done);
    }
    let page = match screen {
        Screen::InterludeList | Screen::InterludeMap => Page::Navigation,
        Screen::SupportSelect | Screen::TeamConfirm => Page::Prebattle,
        Screen::Unknown if !buttons.is_empty() => identify_unknown()?,
        _ => Page::Unverified,
    };
    if page == Page::Unverified || (!menu && page == Page::Navigation) {
        return Ok(Step::Wait);
    }
    // Require a single candidate across all allowed labels, even when OCR
    // reports two different labels during a transition.
    let mut hits = buttons.iter().filter_map(|row| {
        let b = row.region;
        let point = Point::new(b.x + b.w / 2., b.y + b.h / 2.);
        let label = canonical(&row.text);
        (row.ocr_confidence >= if menu { 0.90 } else { 0.85 }
            && (0.0..0.14).contains(&point.x)
            && (0.0..0.12).contains(&point.y)
            && match label.as_str() {
                "返回" => true,
                "关闭" => page != Page::Prebattle,
                "管理室" => page == Page::Navigation,
                _ => false,
            })
            .then_some(point)
    });
    Ok(match (hits.next(), hits.next()) {
        (Some(point), None) => Step::Back(point),
        _ => Step::Wait,
    })
}

// The generic modal arbiter intentionally leaves quest starts and connection
// errors to other flows. Both can expose a fully navigable background.
fn verify_back(
    candidate: Step,
    inspect: impl FnOnce() -> Result<(bool, bool, Vec<OcrFragment>), String>,
) -> Result<Step, String> {
    if !matches!(candidate, Step::Back(_)) {
        return Ok(candidate);
    }
    let (start_confirm, start_button, center) = inspect()?;
    let text: String = center.iter().map(|row| canonical(&row.text)).collect();
    if start_confirm
        || start_button
        || text.is_empty()
        || center.iter().any(|row| {
            let r = row.region;
            (0.20..0.80).contains(&(r.x + r.w / 2.))
                && (0.65..0.84).contains(&r.y)
                && matches!(
                    canonical(&row.text).as_str(),
                    "确认" | "确定" | "决定" | "取消"
                )
        })
        || is_cn_story_start_confirm_body(&center)
        || [
            "是否开始关卡",
            "是否开始任务",
            "任务开始",
            "确认开始",
            "再试一次",
            "重试",
            "连接失败",
            "通信错误",
            "连接超时",
            "无法连接",
            "网络错误",
        ]
        .iter()
        .any(|word| text.contains(word))
    {
        return Err("无法排除确认或网络弹窗，未自动返回终端".into());
    }
    Ok(candidate)
}

type BoundDevice = (Option<String>, u64);

fn same_device(bound: &BoundDevice, settings: &AdbDeviceSettings, actual: Option<&str>) -> bool {
    !settings.selection_closing
        && bound
            .0
            .as_deref()
            .is_some_and(|s| !s.is_empty() && Some(s) == actual)
        && settings.selected_adb_serial == bound.0
        && settings.selection_revision == bound.1
}

fn submit_back(
    store: &SchedulerStore,
    stop: &AtomicBool,
    cancel: &OperationCancellation,
    settings: &Mutex<AdbDeviceSettings>,
    bound: &BoundDevice,
    device: &crate::adb::Adb,
    submit: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    let mut submitted = false;
    store.input_if_active(stop, cancel, || {
        // Keep selection stable through this single touch, just like story input.
        let selection = settings.lock_or_recover();
        if same_device(bound, &selection, device.serial()) {
            submit()?;
            submitted = true;
        }
        Ok(())
    })?;
    Ok(submitted)
}

pub(crate) async fn return_to_terminal(
    app: crate::ProfileApp,
    stop: Arc<AtomicBool>,
    bound: BoundDevice,
) -> Result<(), String> {
    // Only consult the already loaded guide. Grand, Gate and Interlude do not
    // require catalog data, and returning must never trigger a guide download.
    let maps = app
        .global()
        .state::<QuestGuideCache>()
        .with_chapter_maps(<[ChapterMap]>::to_vec)
        .await
        .unwrap_or_default();
    with_cn_menu_linked(
        app.clone(),
        Some(stop.clone()),
        move |cv, frame, device, cancel| {
            let settings = app.state::<Mutex<AdbDeviceSettings>>();
            if !same_device(&bound, &settings.lock_or_recover(), device.serial()) {
                return Ok(());
            }
            let check = || {
                if stop.load(Ordering::Acquire) {
                    return Err("操作已停止".into());
                }
                cancel.check()
            };
            let mut route = ReturnRoute::default();
            loop {
                check()?;
                let screen = cv.detect(Some(frame))?;
                check()?;
                let modal = probe_cn_modal(cv, frame, None)?;
                let step = route.next(screen, modal, || {
                    check()?;
                    let title = cv
                        .find_element_by_name(Some(frame), "Enhancement", "terminalTitle")?
                        .found;
                    if title {
                        return Ok(Step::Done);
                    }
                    check()?;
                    let menu = cv
                        .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
                        .found;
                    check()?;
                    let buttons = cv
                        .ocr_region(Some(frame), rect(0., 0., 0.14, 0.12))?
                        .fragments;
                    let candidate = menu_step(screen, title, menu, &buttons, || {
                        read_unknown_page(cv, frame, &buttons, &maps, check)
                    })?;
                    verify_back(candidate, || {
                        check()?;
                        let confirm = cv
                            .find_element_by_name(Some(frame), "InterludeList", "start_confirm")?
                            .found;
                        check()?;
                        let button = cv
                            .find_element_by_name(Some(frame), "InterludeList", "start_button")?
                            .found;
                        check()?;
                        let center = cv
                            .ocr_region_with_min_score(Some(frame), STORY_MODAL_UNIFIED_AREA, 0.)?
                            .fragments;
                        Ok((confirm, button, center))
                    })
                })?;
                check()?;
                let delay = match step {
                    Step::Done => return Ok(()),
                    Step::Wait => 550,
                    Step::Back(point) => {
                        let size = input_size_for_frame(device, frame)?;
                        let mut touch = crate::touch::build_with_cv(device, cv, size);
                        let (x, y) = point.to_physical(size.0, size.1);
                        if !submit_back(
                            &app.state::<SchedulerStore>(),
                            &stop,
                            cancel,
                            &settings,
                            &bound,
                            device,
                            || touch.tap(x, y),
                        )? {
                            return Ok(());
                        }
                        950
                    }
                };
                check()?;
                refresh_after_input(cv, device, frame, cancel, Duration::from_millis(delay))?;
            }
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::automation::cn_nav::CnDangerKind;

    fn label(text: &str, x: f64, y: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            region: rect(x, y, 0.08, 0.06),
            ocr_confidence: 0.98,
        }
    }

    fn top(text: &str) -> OcrFragment {
        label(text, 0.02, 0.02)
    }

    fn menu_frame(
        route: &mut ReturnRoute,
        menu: bool,
        buttons: &[OcrFragment],
        rows: &[OcrFragment],
    ) -> Result<Step, String> {
        route.next(Screen::Unknown, CnModalDecision::None, || {
            menu_step(Screen::Unknown, false, menu, buttons, || {
                Ok(body_page(&[], buttons, rows, &[]))
            })
        })
    }

    #[test]
    fn terminal_title_or_event_notice_finishes_without_input() {
        assert_eq!(
            menu_step(Screen::Unknown, true, false, &[], || panic!()),
            Ok(Step::Done)
        );
        assert_eq!(
            menu_step(Screen::Unknown, false, true, &[top("< 通知")], || panic!()),
            Ok(Step::Done)
        );
        assert_eq!(
            menu_frame(&mut ReturnRoute::default(), false, &[top("通知")], &[]),
            Ok(Step::Wait)
        );
    }

    #[test]
    fn grand_list_then_carousel_can_back_out_without_terminal_menu() {
        let mut route = ReturnRoute::default();
        for (button, data) in [
            (
                "返回",
                include_str!("../fixtures/activity/grand-archer-list.json"),
            ),
            (
                "关闭",
                include_str!("../fixtures/activity/grand-selector.json"),
            ),
        ] {
            let mut rows = serde_json::from_str::<crate::screen::OcrRegionResult>(data)
                .unwrap()
                .fragments;
            // Require the list itself to suffice when its header has faded.
            if button == "返回" {
                rows.retain(|r| r.region.y >= 0.12);
            }
            assert_eq!(
                menu_frame(&mut route, false, &[top(button)], &rows),
                Ok(Step::Back(Point::new(0.06, 0.05)))
            );
        }
        assert_eq!(
            menu_frame(&mut route, true, &[top("通知")], &[]),
            Ok(Step::Done)
        );
    }

    fn map(war: &str, long_name: &str) -> ChapterMap {
        ChapterMap {
            war: war.into(),
            long_name: long_name.into(),
            spots: vec![],
            image: None,
            width: 0,
            height: 0,
        }
    }

    #[test]
    fn recorded_chapter_list_map_and_bleached_earth_return_to_terminal() {
        #[derive(serde::Deserialize)]
        struct Frame {
            header: Vec<OcrFragment>,
            buttons: Vec<OcrFragment>,
        }
        let mut route = ReturnRoute::default();
        let maps = [map("奏章Ⅲ", "奏章Ⅲ 新灵长后继战 原型肇始")];
        for data in [
            include_str!("../fixtures/chapter-clear/listing-route-ocr.json"),
            include_str!("../fixtures/chapter-clear/map-pan-ocr.json"),
        ] {
            let frame: Frame = serde_json::from_str(data).unwrap();
            let step = route.next(Screen::Unknown, CnModalDecision::None, || {
                menu_step(Screen::Unknown, false, true, &frame.buttons, || {
                    header_page(&frame.header, &maps)
                })
            });
            assert!(matches!(step, Ok(Step::Back(_))), "{step:?}");
        }
        #[derive(serde::Deserialize)]
        struct Read {
            frame: String,
            area: String,
            fragments: Vec<OcrFragment>,
        }
        let reads: Vec<Read> = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/chapter-navigation/ocr.json"
        ))
        .unwrap();
        let globe = &reads
            .iter()
            .find(|r| r.frame == "chapter-map" && r.area == "header")
            .unwrap()
            .fragments;
        for button in ["返回", "管理室", "关闭"] {
            assert!(matches!(
                menu_step(Screen::Unknown, false, true, &[top(button)], || {
                    header_page(globe, &[])
                }),
                Ok(Step::Back(_))
            ));
        }
        assert_eq!(
            menu_frame(&mut route, true, &[top("通知")], &[]),
            Ok(Step::Done)
        );
    }

    #[test]
    fn friend_summon_and_generic_menu_controls_never_authorize_back() {
        // home_limited.png has these same readings at 1280, 1920 and 2560;
        // the summon template itself misses at 1280. See the offline CV replay.
        let mut route = ReturnRoute::default();
        for name in [
            "灵基召唤",
            "商店",
            "达芬奇工房",
            "从者强化",
            "个人空间",
            "我的房间",
        ] {
            let result = route.next(Screen::Unknown, CnModalDecision::None, || {
                menu_step(Screen::Unknown, false, true, &[top("关闭")], || {
                    header_page(&[label(name, 0.82, 0.02)], &[])
                })
            });
            assert!(result.is_err(), "{name}");
        }
        for button in ["关闭", "返回", "管理室"] {
            for rows in [vec![], vec![label("限时友情点召唤", 0.40, 0.48)]] {
                assert_eq!(
                    menu_frame(&mut route, true, &[top(button)], &rows),
                    Ok(Step::Wait)
                );
            }
        }
        assert_eq!(route.taps, 0);
    }

    #[test]
    fn verified_gate_event_story_and_interlude_pages_can_leave() {
        let maps = [
            map("第三特异点", "第三特异点 封锁终局四海 俄刻阿诺斯"),
            map("名流夏日体验", "幸福累计都市 迪拜"),
            map("终章", "终章 最终物资补给"),
        ];
        for title in [
            "迦勒底之门",
            "每日任务",
            "主线记录1",
            "白纸化地球",
            "俄刻阿诺斯",
            "幸福累计都市",
            "最终物资补给",
        ] {
            for button in ["关闭", "返回"] {
                let header = [label(title, 0.75, 0.02)];
                assert!(
                    matches!(
                        menu_step(Screen::Unknown, false, true, &[top(button)], || {
                            header_page(&header, &maps)
                        }),
                        Ok(Step::Back(_))
                    ),
                    "{title}"
                );
            }
        }
        for screen in [Screen::InterludeMap, Screen::InterludeList] {
            let result = ReturnRoute::default().next(screen, CnModalDecision::None, || {
                let step = menu_step(screen, false, true, &[top("关闭")], || panic!())?;
                verify_back(step, || {
                    Ok((false, false, vec![label("幕间物语", 0.5, 0.25)]))
                })
            });
            assert!(matches!(result, Ok(Step::Back(_))));
        }
    }

    #[test]
    fn catalog_spots_and_event_quest_rows_require_independent_evidence() {
        use crate::commands::quest_map::{MapQuest, MapSpot};
        let mut raid = map("终章", "最终物资补给");
        for (i, name) in ["罪人的战场", "永恒的冰狱"].into_iter().enumerate() {
            raid.spots.push(MapSpot {
                name: name.into(),
                id: i as u32,
                aliases: vec![],
                x: 50.,
                y: 50.,
                quests: vec![MapQuest {
                    id: 4000801,
                    kind: "raid".into(),
                    name: "Ｍ·光谱 追忆战α".into(),
                }],
            });
        }
        let maps = [raid];
        let spots = [
            label("罪人的战场", 0.31, 0.28),
            label("永恒的冰狱", 0.63, 0.58),
        ];
        let list = [
            label("Ｍ·光谱 追忆战α", 0.58, 0.22),
            label("AP40", 0.59, 0.31),
        ];
        for (button, rows) in [("返回", spots), ("关闭", list)] {
            let buttons = [top(button)];
            assert_eq!(
                body_page(&[], &buttons, &rows[..1], &maps),
                Page::Unverified
            );
            assert!(
                matches!(
                    menu_step(Screen::Unknown, false, true, &buttons, || {
                        Ok(body_page(&[], &buttons, &rows, &maps))
                    }),
                    Ok(Step::Back(_))
                ),
                "{button}"
            );
        }
    }

    #[test]
    fn center_dialog_actions_veto_verified_interlude_back() {
        let mut route = ReturnRoute::default();
        for word in ["确认", "确定", "决定", "取消"] {
            for x in [0.27, 0.46, 0.62] {
                let result = route.next(Screen::InterludeMap, CnModalDecision::None, || {
                    let step = menu_step(
                        Screen::InterludeMap,
                        false,
                        true,
                        &[top("关闭")],
                        || panic!(),
                    )?;
                    verify_back(step, || Ok((false, false, vec![label(word, x, 0.73)])))
                });
                assert!(result.is_err(), "{word} at {x}");
            }
        }
        assert_eq!(route.taps, 0);
    }

    #[test]
    fn loading_and_results_consume_only_waits_even_between_back_taps() {
        let mut route = ReturnRoute::default();
        let grand = [label("冠位戴冠战", 0.78, 0.02)];
        for screen in [
            Screen::BattleResultLoot,
            Screen::BattleResultBond,
            Screen::BattleResultExp,
            Screen::BattleResultFriendRequest,
            Screen::BattleResultContinue,
        ] {
            assert_eq!(
                route.next(screen, CnModalDecision::None, || panic!("result overlay")),
                Ok(Step::Wait)
            );
        }
        for _ in 0..MAX_BACK_TAPS {
            assert_eq!(menu_frame(&mut route, false, &[], &[]), Ok(Step::Wait));
            assert!(matches!(
                menu_frame(&mut route, true, &[top("返回")], &grand),
                Ok(Step::Back(_))
            ));
        }
        assert_eq!(
            menu_frame(&mut route, true, &[top("通知")], &[]),
            Ok(Step::Done)
        );
    }

    #[test]
    fn support_and_team_pages_leave_only_through_their_own_back_button() {
        for screen in [Screen::SupportSelect, Screen::TeamConfirm] {
            let step = |buttons: &[OcrFragment]| {
                ReturnRoute::default().next(screen, CnModalDecision::None, || {
                    menu_step(screen, false, false, buttons, || panic!("known page"))
                })
            };
            assert!(matches!(step(&[top("返回")]), Ok(Step::Back(_))));
            // Without the page's own label, or with two, nothing is tapped.
            assert_eq!(step(&[top("关闭")]), Ok(Step::Wait));
            assert_eq!(step(&[top("返回"), top("返回")]), Ok(Step::Wait));
            assert_eq!(step(&[]), Ok(Step::Wait));
        }
    }

    #[test]
    fn combat_or_any_modal_stops_before_reading_underlying_buttons() {
        use CnModalDecision::*;
        let p = Point::new(0.5, 0.8);
        for (screen, modal) in [
            (Screen::Battle, None),
            (Screen::Attack, None),
            (Screen::TeamChange, None),
            (Screen::OwnedGrandCePopup, None),
            (Screen::APRecovery, None),
            (Screen::ServantSelect, None),
            (Screen::InterludeStory, None),
            (Screen::InterludeCompletion, None),
            (Screen::RankUpQuest, None),
            (
                Screen::Unknown,
                PauseDanger {
                    kind: CnDangerKind::ApRecovery,
                    reason: "恢复".into(),
                },
            ),
            (Screen::Unknown, DismissStrategyTip(p)),
            (Screen::SupportSelect, DismissStrategyTip(p)),
            (
                Screen::TeamConfirm,
                PauseDanger {
                    kind: CnDangerKind::ApRecovery,
                    reason: "恢复".into(),
                },
            ),
            (
                Screen::Unknown,
                DismissInfo {
                    point: p,
                    formation_constraint: false,
                },
            ),
            (Screen::Unknown, DismissSafeNotice(p)),
            (Screen::BattleResultContinue, DismissOptionalCancel(p)),
        ] {
            assert!(ReturnRoute::default()
                .next(screen, modal, || panic!("unsafe menu read"))
                .is_err());
        }
    }

    #[test]
    fn start_confirm_and_network_overlays_veto_an_otherwise_verified_close() {
        // Same observations as interlude-cn/start-confirm.jpg, independently
        // replayed by test_cn_start_confirmation_overlays_a_navigable_list_and_close_button.
        let close = || {
            menu_step(
                Screen::InterludeList,
                false,
                true,
                &[top("关闭")],
                || panic!(),
            )
            .unwrap()
        };
        assert!(matches!(close(), Step::Back(_)));
        let row = |text| label(text, 0.40, 0.46);
        for (confirm, button, words) in [
            (true, true, "是否开始关卡？"),
            (true, false, "关卡"),
            (false, true, "关卡"),
            (false, false, "是否开始关卡？"),
            (false, false, "任务开始"),
            (false, false, "确认开始"),
            (false, false, "再试一次"),
            (false, false, "重试"),
            (false, false, "网络连接失败"),
            (false, false, "通信错误"),
        ] {
            for screen in [Screen::Unknown, Screen::InterludeList, Screen::InterludeMap] {
                let step = ReturnRoute::default().next(screen, CnModalDecision::None, || {
                    verify_back(close(), || Ok((confirm, button, vec![row(words)])))
                });
                assert!(step.is_err(), "{screen:?} {words}");
            }
        }
        assert!(verify_back(close(), || Ok((
            false,
            false,
            vec![row("通 信"), row("错误")]
        )))
        .is_err());
        assert!(verify_back(close(), || Ok((false, false, vec![]))).is_err());
        assert!(verify_back(close(), || Err("OCR unavailable".into())).is_err());
        assert_eq!(
            verify_back(close(), || Ok((false, false, vec![row("冠位钻研战")]))),
            Ok(close())
        );
    }

    #[test]
    fn raw_stop_prevents_back_before_lease_cancellation_propagates() {
        let settings = Mutex::new(AdbDeviceSettings {
            selected_adb_serial: Some("A".into()),
            selection_revision: 1,
            ..Default::default()
        });
        let lease = OperationCancellation::default();
        let result = submit_back(
            &SchedulerStore::default(),
            &AtomicBool::new(true),
            &lease,
            &settings,
            &(Some("A".into()), 1),
            &crate::adb::Adb::test_device("A"),
            || panic!("late touch"),
        );
        assert!(result.is_err());
        assert!(!lease.is_cancelled());
    }

    #[test]
    fn device_switch_reselection_and_wrong_lease_all_reject_back() {
        let bound = (Some("A".into()), 1);
        let store = SchedulerStore::default();
        let stop = AtomicBool::new(false);
        let lease = OperationCancellation::default();
        for (selected, revision, actual, allowed) in [
            ("A", 1, "A", true),
            ("B", 2, "B", false),
            ("B", 2, "A", false),
            ("A", 3, "A", false),
            ("A", 1, "B", false),
        ] {
            let settings = Mutex::new(AdbDeviceSettings {
                selected_adb_serial: Some(selected.into()),
                selection_revision: revision,
                ..Default::default()
            });
            let device = crate::adb::Adb::test_device(actual);
            assert_eq!(
                same_device(&bound, &settings.lock_or_recover(), device.serial()),
                allowed
            );
            let mut taps = 0;
            let submitted = submit_back(&store, &stop, &lease, &settings, &bound, &device, || {
                taps += 1;
                Ok(())
            })
            .unwrap();
            assert_eq!(submitted, allowed);
            assert_eq!(taps, usize::from(allowed));
        }
    }

    #[test]
    fn unidentified_or_ambiguous_controls_never_authorize_a_tap() {
        let grand = [label("冠位戴冠战", 0.78, 0.02)];
        let banner = [label("冠位戴冠战", 0.59, 0.25)];
        assert_eq!(
            menu_frame(&mut ReturnRoute::default(), false, &[top("返回")], &banner),
            Ok(Step::Wait)
        );
        assert_eq!(
            menu_frame(&mut ReturnRoute::default(), false, &[top("管理室")], &grand),
            Ok(Step::Wait)
        );
        assert_eq!(
            menu_frame(
                &mut ReturnRoute::default(),
                false,
                &[label("返回", 0.34, 0.02)],
                &grand
            ),
            Ok(Step::Wait)
        );
        for menu in [false, true] {
            for buttons in [
                vec![],
                vec![top("关闭"), top("返回")],
                vec![top("返回"), top("返回")],
            ] {
                assert_eq!(
                    menu_frame(&mut ReturnRoute::default(), menu, &buttons, &grand),
                    Ok(Step::Wait)
                );
            }
        }
        let mut route = ReturnRoute::default();
        for _ in 0..MAX_WAITS {
            assert_eq!(
                menu_frame(&mut route, false, &[top("返回")], &[]),
                Ok(Step::Wait)
            );
        }
        assert!(menu_frame(&mut route, false, &[top("返回")], &[]).is_err());
    }

    #[test]
    fn stuck_verified_menu_never_receives_a_seventh_tap() {
        let mut route = ReturnRoute::default();
        let grand = [label("冠位戴冠战", 0.78, 0.02)];
        for _ in 0..6 {
            assert!(matches!(
                menu_frame(&mut route, true, &[top("返回")], &grand),
                Ok(Step::Back(_))
            ));
        }
        assert!(menu_frame(&mut route, true, &[top("返回")], &grand).is_err());
    }
}
