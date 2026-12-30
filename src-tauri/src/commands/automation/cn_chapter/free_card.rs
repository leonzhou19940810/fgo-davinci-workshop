//! Find a free quest in an open listing, verify its card and enter it.
use super::map_view::{abort_if_dangerous_resource_screen, check_resource_modal, ocr_timeout, read};
use super::runtime::{open_chapter_spot_listing};
use crate::adb;
use crate::commands::automation::cn_bond_workflow;
use crate::commands::automation::cn_daily::{
    ApReading, ambiguous_ap_digits_region, located, merge_free_quest_ap, quest_row,
    quest_row_reading, quest_row_with_numeric_ap_reading,
};
use crate::commands::automation::cn_enhancement_entry::{CnMenuSession, with_cn_menu_session};
use crate::commands::automation::cn_nav::{
    CnDangerKind, CnModalDecision, observe_file_with_recovery, observe_with_recovery,
    observe_with_recovery_checked, probe_cn_modal,
};
use crate::commands::quest_guide::{QuestGuideCache, chapter_map_for};
use crate::commands::quest_map::ChapterMap;
use crate::device_operation::OperationCancellation;
use crate::runner::clock::{Clock, SystemClock};
use crate::screen::look::{Look, PAGE, Patience, Steady, none_if_absent, watch, watch_page};
use crate::screen::{OcrFragment, Point, Screen, SidecarClient};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use super::{ChapterQuestObservation, NavError};
use super::readings::{
    ChapterCatalog, canonical, resolve_free_card_title, spot_label,
    spot_name_has_distinct_coords, validate_free_entry, validate_free_entry_at,
};
use super::routing::{ListingScroll, ListingScrollAction};

// Right-hand free-quest card title + AP column; starts at 0.596 (strictly right of
// the green 自由关卡 badge) and spans to 0.881 for long titles & slight aspect drift.
const FREE_LISTING_AREA: [f64; 4] = [0.596, 0.13, 0.285, 0.70];

pub(super) async fn chapter_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    enter_at_ap: Option<u32>,
    read_free: bool,
    external_cancel: Option<Arc<AtomicBool>>,
) -> Result<ChapterQuestObservation, String> {
    chapter_quest_typed(
        &mut None,
        app,
        cache,
        quest_id,
        enter_at_ap,
        read_free,
        external_cancel,
        false,
    )
    .await
    .map(|card| card.view)
    .map_err(NavError::into_message)
}

pub(in crate::commands::automation) struct LocatedCard {
    pub(in crate::commands::automation) view: ChapterQuestObservation,
    point: Point,
    size: (u32, u32),
}

fn read_free_card(
    cv: &mut SidecarClient,
    frame: &Path,
    rows: &mut [OcrFragment],
    title_index: usize,
    view: &mut ChapterQuestObservation,
    guard: &FreeCardGuard,
) -> Result<Point, String> {
    // The daily AP readers take the first normalized match at >= 0.90. Anchor them
    // to the exact OCR fragment (or merged same-line title) verified by resolve_free_card_title.
    rows.swap(0, title_index);
    let mut anchored = rows.to_vec();
    anchored[0].ocr_confidence = anchored[0].ocr_confidence.max(0.90);
    let row = &anchored[0];
    let title = &row.text;
    let row_ap = quest_row_reading(&anchored, title)
        .map(|(_, ap)| ap)
        .unwrap_or(ApReading::Missing);
    view.ap = row_ap.confirmed();
    guard.record(&row_ap, None)?;
    let progress = cv.read_cn_free_quest(frame, row.region)?;
    view.progress = progress.progress;
    view.total = progress.total;
    view.reward_claimed = progress.reward_claimed;
    view.first_clear_crystal = progress.first_clear_crystal;
    view.evidence = progress.evidence;
    if progress.reward_conflict {
        guard.record_reward_conflict()?;
    }
    let sidecar_ap =
        ApReading::from_sidecar(progress.ap, progress.ap_conflict, progress.ap_observed);
    let mut ap = merge_free_quest_ap(row_ap, sidecar_ap);
    view.ap = ap.confirmed();
    guard.record(&ap, view.reward_claimed)?;
    if let Some(area) = ambiguous_ap_digits_region(&anchored, title) {
        let digits = cv.ocr_region(Some(frame), area)?.fragments;
        if let Some((_, numeric)) = quest_row_with_numeric_ap_reading(&anchored, title, &digits) {
            ap = merge_free_quest_ap(numeric, ap);
            view.ap = ap.confirmed();
            guard.record(&ap, view.reward_claimed)?;
        }
    }
    Ok(Point::new(
        row.region.x + row.region.w / 2.,
        row.region.y + row.region.h / 2.,
    ))
}

/// What the game showed after the quest card was tapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::commands::automation) enum CardEntry {
    Arrived,
    OutOfAp,
}

const ENTRY: Patience = Patience {
    time: Duration::from_secs(12),
    looks: 1,
    pause: Duration::from_millis(450),
};
const OUT_OF_AP: &str = "体力不足，已停在 AP 恢复弹窗，未使用苹果或圣晶石";
const NO_SUPPORT_LIST: &str = "已点选一次原关卡，未读到助战列表。请核对游戏画面及自然 AP";

fn enter_card(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    card: &LocatedCard,
    external_cancel: Option<&AtomicBool>,
) -> Result<CardEntry, String> {
    cancel.check()?;
    if external_cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err("章节清理已停止".into());
    }
    crate::touch::tap_humanized_with_cv(device, cv, card.size, card.point)?;
    wait_for_entry(app, cv, frame, device, cancel)?.ok_or_else(|| NO_SUPPORT_LIST.into())
}

/// One frame of a closing dialog is not evidence of a new shortage.
#[derive(Default)]
pub(super) struct EntryWatch {
    ap_dialog_seen: bool,
}

impl EntryWatch {
    pub(super) fn next(
        &mut self,
        modal: CnModalDecision,
        support_list: bool,
    ) -> Result<Option<CardEntry>, String> {
        if matches!(
            modal,
            CnModalDecision::PauseDanger { kind: CnDangerKind::ApRecovery, .. }
        ) {
            return Ok(std::mem::replace(&mut self.ap_dialog_seen, true)
                .then_some(CardEntry::OutOfAp));
        }
        self.ap_dialog_seen = false;
        check_resource_modal(modal)?;
        Ok(support_list.then_some(CardEntry::Arrived))
    }
}

/// Only watches. None means neither page appeared in time.
fn wait_for_entry(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<Option<CardEntry>, String> {
    let mut watch = EntryWatch::default();
    cancel.wait(ENTRY.pause);
    none_if_absent(watch_page(ENTRY, |_| {
        cancel.check()?;
        let (modal, support_list) =
            observe_with_recovery(app, cv, device, cancel, frame, true, |cv, frame, _| {
                let modal = probe_cn_modal(cv, frame, None)?;
                Ok((modal, cv.detect(Some(frame))? == Screen::SupportSelect))
            })?;
        cancel.check()?;
        Ok(watch
            .next(modal, support_list)?
            .map_or_else(|| Look::NotYet(String::new()), Look::Seen))
    }))
}

/// The game continues into the tapped quest once the refill dialog closes.
/// None hands control back to the quest list for a fresh check.
pub(in crate::commands::automation) async fn entry_after_refill(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    view: &ChapterQuestObservation,
    ap: u32,
    stop: Arc<AtomicBool>,
) -> Result<Option<CardEntry>, String> {
    let nav_app = app.clone();
    let entry = with_cn_menu_session(session, app.clone(), Some(stop), move |cv, frame, device, cancel| {
        wait_for_entry(&nav_app, cv, frame, device, cancel)
    })
    .await?;
    if entry == Some(CardEntry::Arrived) {
        cn_bond_workflow::remember_route(&app, view.quest_id, ap, &view.title, false)?;
    }
    Ok(entry)
}

pub(super) struct LiveCardCheck {
    pub(super) live: ChapterQuestObservation,
    /// Verified title center and whether it matches the preceding position.
    pub(super) measurement: Result<(Point, bool), String>,
}

#[derive(Clone)]
enum FreeCardRejection {
    Danger(String),
    RewardConflict,
    Conflict,
    Price(u32),
    Claimed,
}

/// Evidence outlives the frozen frame, including errors from a later digit
/// read or unfreeze. None means a read-only probe with no entry authorization.
pub(super) struct FreeCardGuard {
    expected_ap: Option<u32>,
    confirmed_rejection: std::cell::RefCell<Option<FreeCardRejection>>,
}

impl FreeCardGuard {
    pub(super) fn new(expected_ap: Option<u32>) -> Self {
        Self {
            expected_ap,
            confirmed_rejection: std::cell::RefCell::new(None),
        }
    }

    pub(super) fn record_danger(&self, result: Result<(), String>) -> Result<(), String> {
        if let Err(reason) = result {
            *self.confirmed_rejection.borrow_mut() = Some(FreeCardRejection::Danger(reason.clone()));
            return Err(reason);
        }
        Ok(())
    }

    pub(super) fn record_reward_conflict(&self) -> Result<(), String> {
        *self.confirmed_rejection.borrow_mut() = Some(FreeCardRejection::RewardConflict);
        self.check(true)
    }

    pub(super) fn record(&self, reading: &ApReading, claimed: Option<bool>) -> Result<(), String> {
        let rejection = match reading {
            ApReading::Conflict => FreeCardRejection::Conflict,
            ApReading::Unique(actual) if *actual != self.expected_ap.unwrap_or(0) => {
                FreeCardRejection::Price(*actual)
            }
            _ if claimed == Some(true) => FreeCardRejection::Claimed,
            _ => return Ok(()),
        };
        *self.confirmed_rejection.borrow_mut() = Some(rejection);
        self.check(true)
    }

    pub(super) fn has_rejection(&self) -> bool {
        self.confirmed_rejection.borrow().is_some()
    }

    pub(super) fn check(&self, complete: bool) -> Result<(), String> {
        match self.confirmed_rejection.borrow().as_ref() {
            None => Ok(()),
            Some(FreeCardRejection::Danger(reason)) => Err(reason.clone()),
            Some(FreeCardRejection::RewardConflict) => {
                Err("首次报酬与已完成读数冲突，请重新核对".into())
            }
            Some(FreeCardRejection::Conflict) => {
                Err("当前关卡 AP 读数冲突，请重新核对 AP 后继续".into())
            }
            // Only a complete read-only probe may pass the original evidence
            // to the queue for reward accounting and natural-AP policy.
            Some(_) if complete && self.expected_ap.is_none() => Ok(()),
            Some(FreeCardRejection::Price(ap)) => {
                Err(format!("当前关卡消耗 {ap} AP，请重新核对后继续"))
            }
            Some(FreeCardRejection::Claimed) => {
                Err("当前关卡首通奖励已领取，请重新核对进度".into())
            }
        }
    }
}

pub(super) fn free_card_incomplete(view: &ChapterQuestObservation) -> bool {
    view.reward_claimed != Some(true)
        && view.first_clear_crystal != Some(false)
        && (view.reward_claimed.is_none()
            || view.first_clear_crystal.is_none()
            || view.ap.is_none()
            || view.progress.is_none()
            || view.total.is_none())
}

/// Bounded read-only reread when a freshly returned or animating free-quest
/// card has a transiently missing reward/crystal/progress/AP field (e.g.
/// drawer slide-in or Saint Quartz glint). Confirmed rejections (paid AP,
/// AP conflict, reward conflict, reward claimed) and danger modals stop immediately.
pub(super) fn settle_probed_free_card<T>(
    first: T,
    guard: &FreeCardGuard,
    view_of: impl Fn(&T) -> &ChapterQuestObservation,
    mut observe_again: impl FnMut(&FreeCardGuard) -> Result<Option<T>, String>,
    mut wait: impl FnMut() -> Result<(), String>,
) -> Result<T, String> {
    let mut current = first;
    for _ in 0..3 {
        guard.check(true)?;
        if guard.has_rejection() || !free_card_incomplete(view_of(&current)) {
            return Ok(current);
        }
        wait()?;
        let next = observe_again(guard);
        guard.check(next.is_ok())?;
        if let Some(card) = next? {
            current = card;
        }
    }
    guard.check(true)?;
    Ok(current)
}

/// Only the read-only check may repeat. Modal and capture failures propagate
/// immediately, as do confirmed changes to the reward or entry price.
pub(super) fn verify_probed_card(
    expected: &ChapterQuestObservation,
    probe: Point,
    expected_ap: u32,
    mut observe: impl FnMut(&FreeCardGuard, Point) -> Result<LiveCardCheck, String>,
    mut wait: impl FnMut() -> Result<(), String>,
) -> Result<Point, String> {
    const CHANGED: &str = "当前关卡列表或 AP 已变化，请重新核对 AP 后继续";
    validate_free_entry_at(expected, expected_ap)?;
    let guard = FreeCardGuard::new(Some(expected_ap));
    let mut retries = 0;
    let mut settled_candidate = None;
    loop {
        let observed = observe(&guard, settled_candidate.unwrap_or(probe));
        guard.check(observed.is_ok())?;
        let LiveCardCheck { live, measurement } = observed?;
        if live.reward_claimed == Some(true) || live.ap.is_some_and(|ap| ap != expected_ap) {
            validate_free_entry_at(&live, expected_ap)?;
        }
        let check = measurement.and_then(|reading| {
            validate_free_entry_at(&live, expected_ap)?;
            if (live.progress, live.total) != (expected.progress, expected.total) {
                return Err(CHANGED.into());
            }
            Ok(reading)
        });
        match check {
            Ok((point, settled)) => {
                // Bound every frame against the probe, even as the drawer decelerates.
                if (point.y - probe.y).abs() > 0.035 || (point.x - probe.x).abs() > 0.12 {
                    return Err(CHANGED.into());
                }
                if settled {
                    return Ok(point);
                }
                if retries == 2 {
                    return Err(CHANGED.into());
                }
                settled_candidate = Some(point);
            }
            // read_free_card also returns worker/transport failures through
            // measurement. Never accept a cached price after a failed check.
            Err(error) if ocr_timeout(&error) => return Err(error),
            Err(error) if settled_candidate.is_some() || retries == 2 => return Err(error),
            Err(_) => {}
        }
        retries += 1;
        wait()?;
    }
}

pub(in crate::commands::automation) async fn enter_probed_card(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    mut card: LocatedCard,
    expected_ap: u32,
    stop: Arc<AtomicBool>,
) -> Result<(ChapterQuestObservation, CardEntry), String> {
    if session.is_none() {
        return Err("本次定位会话已结束，请重新核对关卡".into());
    }
    let nav_app = app.clone();
    let (view, entry) = with_cn_menu_session(
        session,
        app.clone(),
        Some(stop.clone()),
        move |cv, frame, device, cancel| {
            card.point = verify_probed_card(
                &card.view,
                card.point,
                expected_ap,
                |guard, previous| {
                    observe_with_recovery_checked(
                        &nav_app,
                        cv,
                        device,
                        cancel,
                        frame,
                        true,
                        |complete| guard.check(complete),
                        |cv, frame, size| {
                            guard.record_danger(abort_if_dangerous_resource_screen(cv, frame))?;
                            if size != card.size {
                                return Err("当前关卡列表或 AP 已变化，请重新核对 AP 后继续".into());
                            }
                            let mut rows = read(cv, frame, FREE_LISTING_AREA)?;
                            let mut live = card.view.clone();
                            let measurement =
                                resolve_free_card_title(&mut rows, &live.title).and_then(|index| {
                                    let Some(index) = index else {
                                        eprintln!(
                                            "[cn_chapter] enter_free_card title miss target={:?} rows={:?}",
                                            live.title,
                                            rows.iter()
                                                .map(|r| (&r.text, (r.ocr_confidence * 1000.0).round() / 1000.0, (r.region.x * 1000.0).round() / 1000.0, (r.region.y * 1000.0).round() / 1000.0))
                                                .collect::<Vec<_>>()
                                        );
                                        return Err("未能核对自由关标题".into());
                                    };
                                    let point = read_free_card(
                                        cv, frame, &mut rows, index, &mut live, guard,
                                    )?;
                                    let row = Some((point, live.ap));
                                    let settled = if expected_ap == 0 {
                                        validate_free_entry(&live)?;
                                        same_zero_ap_card(previous, row)
                                    } else {
                                        validate_free_entry_at(&live, expected_ap)?;
                                        same_ap_card(previous, expected_ap, row)
                                    };
                                    Ok((point, settled))
                                });
                            Ok(LiveCardCheck { live, measurement })
                        },
                    )
                },
                || {
                    cancel.wait(Duration::from_millis(350));
                    cancel.check()
                },
            )?;
            let entry = enter_card(&nav_app, cv, frame, device, cancel, &card, Some(&stop))?;
            Ok((card.view, entry))
        },
    )
    .await?;
    if entry == CardEntry::Arrived {
        cn_bond_workflow::remember_route(&app, view.quest_id, expected_ap, &view.title, false)?;
    }
    Ok((view, entry))
}

pub(super) fn same_zero_ap_card(point: Point, row: Option<(Point, Option<u32>)>) -> bool {
    same_ap_card(point, 0, row)
}

pub(super) fn same_ap_card(
    point: Point,
    expected_ap: u32,
    row: Option<(Point, Option<u32>)>,
) -> bool {
    matches!(row, Some((live, Some(ap))) if ap == expected_ap && (live.x - point.x).abs() <= 0.01
        && (live.y - point.y).abs() <= 0.01)
}

/// Where a quest stands: its chapter, the place on that map and the title on its card.
struct QuestPlace {
    quest_id: u32,
    map: ChapterMap,
    catalog: ChapterCatalog,
    spot: String,
    spot_names: Vec<String>,
    title: String,
    target: (f64, f64),
}

impl QuestPlace {
    async fn load(
        app: &crate::ProfileApp,
        cache: tauri::State<'_, QuestGuideCache>,
        quest_id: u32,
        free_only: bool,
    ) -> Result<Self, NavError> {
        let map = chapter_map_for(app.clone(), cache.clone(), quest_id, true).await?;
        let catalog = cache
            .with_chapter_maps(|maps| ChapterCatalog::new(maps, &map))
            .await?;
        let (spot, spot_names, title, target) = map
            .spots
            .iter()
            .find_map(|s| {
                s.quests
                    .iter()
                    .find(|q| {
                        q.id == quest_id
                            && if free_only {
                                q.kind == "free"
                            } else {
                                matches!(q.kind.as_str(), "free" | "main" | "raid")
                            }
                    })
                    .map(|q| {
                        (
                            s.name.clone(),
                            std::iter::once(s.name.clone())
                                .chain(s.aliases.iter().cloned())
                                .collect::<Vec<_>>(),
                            q.name.clone(),
                            (s.x, s.y),
                        )
                    })
            })
            .filter(|(_, names, t, _)| {
                names.iter().any(|s| !spot_label(s).is_empty()) && !canonical(t).is_empty()
            })
            .ok_or_else(|| NavError::Uncertain("此关卡缺少可定位的地点或名称".into()))?;
        Ok(Self { quest_id, map, catalog, spot, spot_names, title, target })
    }

    /// Opens the listing of the place and finds the card. Never enters a quest.
    #[allow(clippy::too_many_arguments)]
    fn find_card(
        &self,
        app: &crate::ProfileApp,
        cv: &mut SidecarClient,
        frame: &Path,
        device: &adb::Adb,
        cancel: &OperationCancellation,
        guard: &FreeCardGuard,
        read_free: bool,
        skip_cleared_banner: bool,
    ) -> Result<Result<LocatedCard, NavError>, String> {
        let Self { map, catalog, spot, spot_names, title, .. } = self;
        let (quest_id, target) = (self.quest_id, self.target);
        let size = match open_chapter_spot_listing(
            app,
            cv,
            frame,
            device,
            cancel,
            map,
            catalog,
            spot,
            spot_names,
            target,
            format!("当前地图无法继续定位，请将「{spot}」移至画面中央或核对开放进度"),
            skip_cleared_banner,
        ) {
            Ok(size) => size,
            Err(nav_err) => return Ok(Err(nav_err)),
        };

        let spot_is_ambiguous = spot_name_has_distinct_coords(map, spot_names);
        let mut scroller = ListingScroll::default();
        let mut fresh = true;
        let card = loop {
            cancel.check()?;
            let (rows, empty_banner, observed) = observe_with_recovery_checked(
                app, cv, device, cancel, frame, fresh,
                |complete| guard.check(complete),
                |cv, frame, size| {
                    guard.record_danger(abort_if_dangerous_resource_screen(cv, frame))?;
                    let mut rows = read(cv, frame, FREE_LISTING_AREA)?;
                    let mut view = ChapterQuestObservation {
                        quest_id,
                        title: title.clone(),
                        spot: spot.clone(),
                        ap: None,
                        progress: None,
                        total: None,
                        reward_claimed: None,
                        first_clear_crystal: None,
                        evidence: String::new(),
                    };
                    let point = if read_free {
                        resolve_free_card_title(&mut rows, title)?
                            .map(|index| read_free_card(cv, frame, &mut rows, index, &mut view, guard))
                            .transpose()?
                    } else {
                        resolve_free_card_title(&mut rows, title)?.and_then(|index| {
                            rows.swap(0, index);
                            let mut anchored = rows.clone();
                            anchored[0].ocr_confidence = anchored[0].ocr_confidence.max(0.90);
                            let anchor_title = anchored[0].text.clone();
                            located(&anchored, &anchor_title).and_then(|(message, ap)| {
                                view.evidence = message;
                                view.ap = ap;
                                quest_row(&anchored, &anchor_title).map(|(point, _)| point)
                            })
                        })
                    };
                    let Some(point) = point else {
                        let empty = read(cv, frame, [0.52, 0.40, 0.44, 0.2])?;
                        return Ok((rows, empty, None));
                    };
                    Ok((rows, Vec::new(), Some(LocatedCard { view, point, size })))
                },
            )?;
            fresh = true;
            if let Some(card) = observed {
                let card = if read_free {
                    settle_probed_free_card(
                        card,
                        guard,
                        |c| &c.view,
                        |guard| {
                            observe_with_recovery_checked(
                                app,
                                cv,
                                device,
                                cancel,
                                frame,
                                true,
                                |complete| guard.check(complete),
                                |cv, frame, size| {
                                    guard.record_danger(abort_if_dangerous_resource_screen(
                                        cv, frame,
                                    ))?;
                                    let mut rows = read(cv, frame, FREE_LISTING_AREA)?;
                                    let mut view = ChapterQuestObservation {
                                        quest_id,
                                        title: title.clone(),
                                        spot: spot.clone(),
                                        ap: None,
                                        progress: None,
                                        total: None,
                                        reward_claimed: None,
                                        first_clear_crystal: None,
                                        evidence: String::new(),
                                    };
                                    let point = resolve_free_card_title(&mut rows, title)?
                                        .map(|index| {
                                            read_free_card(
                                                cv, frame, &mut rows, index, &mut view, guard,
                                            )
                                        })
                                        .transpose()?;
                                    Ok(point.map(|point| LocatedCard { view, point, size }))
                                },
                            )
                        },
                        || {
                            cancel.wait(Duration::from_millis(350));
                            cancel.check()
                        },
                    )?
                } else {
                    card
                };
                break card;
            }
            match scroller.next(&rows, &empty_banner, spot, title) {
                ListingScrollAction::Found(_, _) => {
                    eprintln!(
                        "[cn_chapter] scroller matched title while probe missed target={:?} rows={:?}",
                        title,
                        rows.iter()
                            .map(|r| (&r.text, (r.ocr_confidence * 1000.0).round() / 1000.0, (r.region.x * 1000.0).round() / 1000.0, (r.region.y * 1000.0).round() / 1000.0))
                            .collect::<Vec<_>>()
                    );
                    return Ok(Err(NavError::Uncertain("未能核对自由关标题".into())));
                }
                ListingScrollAction::Locked(msg) => {
                    eprintln!(
                        "[cn_chapter] listing scroll locked spot={spot:?} target={title:?} rows={:?}",
                        rows.iter()
                            .map(|r| (&r.text, (r.ocr_confidence * 1000.0).round() / 1000.0, (r.region.x * 1000.0).round() / 1000.0, (r.region.y * 1000.0).round() / 1000.0))
                            .collect::<Vec<_>>()
                    );
                    if spot_is_ambiguous {
                        return Ok(Err(NavError::Uncertain(format!(
                            "同名地点「{spot}」列表中未见「{title}」，无法确认是否进入对应地点或尚未开放，请核对模拟器"
                        ))));
                    }
                    return Ok(Err(NavError::SpotLocked(msg)));
                }
                ListingScrollAction::Uncertain(msg) => {
                    eprintln!(
                        "[cn_chapter] listing scroll uncertain spot={spot:?} target={title:?} msg={msg:?} rows={:?}",
                        rows.iter()
                            .map(|r| (&r.text, (r.ocr_confidence * 1000.0).round() / 1000.0, (r.region.x * 1000.0).round() / 1000.0, (r.region.y * 1000.0).round() / 1000.0))
                            .collect::<Vec<_>>()
                    );
                    return Ok(Err(NavError::Uncertain(msg)));
                }
                ListingScrollAction::Wait => {
                    cancel.wait(Duration::from_millis(450));
                }
                ListingScrollAction::Scroll { upward } => {
                    let top = Point::new(0.74, 0.28).to_physical(size.0, size.1);
                    let bottom = Point::new(0.74, 0.74).to_physical(size.0, size.1);
                    let (from, to) = if upward { (top, bottom) } else { (bottom, top) };
                    cancel.check()?;
                    crate::touch::swipe_settled_with_cv(device, cv, size, from, to, 380, 220)?;
                    cancel.wait(Duration::from_millis(450));
                }
            }
        };
        Ok(Ok(card))
    }
}

pub(super) async fn chapter_quest_typed(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    enter_at_ap: Option<u32>,
    read_free: bool,
    external_cancel: Option<Arc<AtomicBool>>,
    skip_cleared_banner: bool,
) -> Result<LocatedCard, NavError> {
    let place = QuestPlace::load(&app, cache, quest_id, read_free).await?;
    let remember_app = app.clone();
    let nav_app = app.clone();
    let remember_title = place.title.clone();
    let inner = with_cn_menu_session(
        session,
        app,
        external_cancel.clone(),
        move |cv, frame, device, cancel| -> Result<Result<LocatedCard, NavError>, String> {
            let guard = FreeCardGuard::new(enter_at_ap);
            let card = match place.find_card(
                &nav_app, cv, frame, device, cancel, &guard, read_free, skip_cleared_banner,
            )? {
                Ok(card) => card,
                Err(nav_err) => return Ok(Err(nav_err)),
            };

            if let Some(expected) = enter_at_ap {
                if read_free {
                    validate_free_entry_at(&card.view, expected)?;
                }
                if card.view.ap != Some(expected) {
                    return Ok(Err(NavError::Uncertain(
                        "游戏中的 AP 与原关卡记录不一致，请重新核对后运行".into(),
                    )));
                }
                if enter_card(&nav_app, cv, frame, device, cancel, &card, external_cancel.as_deref())?
                    == CardEntry::OutOfAp
                {
                    return Err(OUT_OF_AP.into());
                }
            }
            Ok(Ok(card))
        },
    )
    .await
    .map_err(NavError::Uncertain)?;
    let result = inner?;
    if let Some(ap) = enter_at_ap {
        cn_bond_workflow::remember_route(&remember_app, quest_id, ap, &remember_title, false)?;
    }
    Ok(result)
}

/// Reads title and price of one card. A quest to be repeated has no reward left,
/// so nothing about the reward may decide here.
fn read_card_price(
    cv: &mut SidecarClient,
    frame: &Path,
    rows: &mut [OcrFragment],
    title_index: usize,
) -> Result<(Point, ApReading), String> {
    rows.swap(0, title_index);
    let mut anchored = rows.to_vec();
    anchored[0].ocr_confidence = anchored[0].ocr_confidence.max(0.90);
    let (title, region) = (anchored[0].text.clone(), anchored[0].region);
    let listed = quest_row_reading(&anchored, &title).map_or(ApReading::Missing, |(_, ap)| ap);
    let card = cv.read_cn_free_quest(frame, region)?;
    let mut ap = merge_free_quest_ap(
        listed,
        ApReading::from_sidecar(card.ap, card.ap_conflict, card.ap_observed),
    );
    if let Some(area) = ambiguous_ap_digits_region(&anchored, &title) {
        let digits = cv.ocr_region(Some(frame), area)?.fragments;
        if let Some((_, numeric)) = quest_row_with_numeric_ap_reading(&anchored, &title, &digits) {
            ap = merge_free_quest_ap(numeric, ap);
        }
    }
    let center = Point::new(region.x + region.w / 2., region.y + region.h / 2.);
    Ok((center, ap))
}

/// The card stands still and shows the same price twice in a row. `Ok(Err(_))` from
/// `read_card` is a frame that could not be read, `Err(_)` ends the check.
pub(super) fn settled_price(
    clock: &dyn Clock,
    title: &str,
    mut read_card: impl FnMut() -> Result<Result<(Point, ApReading), String>, String>,
) -> Result<(Point, u32), String> {
    let mut steady = Steady::default();
    watch(clock, PAGE, |_| {
        Ok(match read_card()? {
            Ok((point, ApReading::Unique(ap))) => steady.accept(
                (point, ap),
                |last, now| same_ap_card(last.0, last.1, Some((now.0, Some(now.1)))),
                "关卡列表还在移动，未进入关卡",
            ),
            Ok(_) => {
                steady.forget();
                Look::NotYet(format!("未读清「{title}」的体力消耗，未进入关卡"))
            }
            Err(reason) => {
                steady.forget();
                Look::NotYet(reason)
            }
        })
    })
}

pub(super) fn check_run_price(title: &str, ap: u32, limit: u32) -> Result<(), String> {
    if ap > limit {
        return Err(format!(
            "「{title}」现在要 {ap} AP，超过选关时的 {limit} AP，未进入。请在运行设置里重新选择这个关卡"
        ));
    }
    Ok(())
}

/// A free quest entered for repeated runs, with the price the game showed.
pub(in crate::commands::automation) struct FreeArrival {
    pub(in crate::commands::automation) title: String,
    pub(in crate::commands::automation) ap: u32,
    pub(in crate::commands::automation) entry: CardEntry,
}

/// Runs inside the session of the battle that follows, so that the stop button and
/// the device lease cover the way there. `limit` is the price the user agreed to.
#[allow(clippy::too_many_arguments)]
pub(in crate::commands::automation) fn enter_free_quest_in_battle_session(
    app: &crate::ProfileApp,
    quest_id: u32,
    limit: u32,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    refill_follows: bool,
) -> Result<FreeArrival, String> {
    cancel.check()?;
    let cache = tauri::Manager::state::<QuestGuideCache>(app.global());
    let place = tauri::async_runtime::block_on(QuestPlace::load(app, cache, quest_id, true))
        .map_err(NavError::into_message)?;
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let frame = temp.path().join("free.png");
    // The way to the chapter reads the size of the picture from the file.
    observe_file_with_recovery(app, cv, device, cancel, &frame, false, |_, _, _| Ok(()))?;
    let guard = FreeCardGuard::new(None);
    let mut card = place
        .find_card(app, cv, &frame, device, cancel, &guard, false, false)?
        .map_err(NavError::into_message)?;
    let (point, ap) = settled_price(&SystemClock::default(), &place.title, || {
        cancel.check()?;
        observe_with_recovery_checked(
            app, cv, device, cancel, &frame, true,
            |complete| guard.check(complete),
            |cv, frame, size| {
                guard.record_danger(abort_if_dangerous_resource_screen(cv, frame))?;
                if size != card.size {
                    return Err("游戏画面尺寸已变化，未进入关卡".into());
                }
                let mut rows = read(cv, frame, FREE_LISTING_AREA)?;
                match resolve_free_card_title(&mut rows, &place.title) {
                    Ok(Some(index)) => read_card_price(cv, frame, &mut rows, index).map(Ok),
                    Ok(None) => Ok(Err("未能核对自由关标题，未进入关卡".into())),
                    Err(reason) => Ok(Err(reason)),
                }
            },
        )
    })?;
    check_run_price(&place.title, ap, limit)?;
    card.point = point;
    let entry = enter_card(app, cv, &frame, device, cancel, &card, None)?;
    if entry == CardEntry::OutOfAp && !refill_follows {
        return Err(OUT_OF_AP.into());
    }
    cn_bond_workflow::remember_route(app, quest_id, ap, &place.title, false)?;
    Ok(FreeArrival { title: place.title, ap, entry })
}
