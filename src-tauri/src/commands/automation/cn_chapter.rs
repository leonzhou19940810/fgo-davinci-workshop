//! Navigate chapter menus, then verify a quest listing without entering the quest.
use crate::commands::quest_guide::QuestGuideCache;
use std::sync::{atomic::AtomicBool, Arc};

mod free_card;
mod interlude_list;
mod map_view;
mod next_chapter;
mod readings;
mod routing;
mod runtime;
mod story_map;
mod terminal_return;
#[cfg(test)]
mod tests;

use free_card::{chapter_quest, chapter_quest_typed};
use interlude_list::open_main_interlude_story_list;
use story_map::locate_story_chapter_quest;
pub(crate) use story_map::StoryQuestPlace;
pub(super) use free_card::{
    enter_free_quest_in_battle_session, enter_probed_card, entry_after_refill, CardEntry,
    LocatedCard,
};
pub(super) use map_view::wait_for_map_after_battle;
pub(crate) use terminal_return::return_to_terminal;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NavError {
    /// Terminal (and any fallback archive) was fully scanned without finding the target chapter.
    ChapterNotFound(String),
    /// Confirmed directly on CN Terminal that the target chapter banner displays
    /// `-完成-` with an unobstructed badge zone and zero unread orange badge
    /// (both CV pixel detection and OCR agree), so all Free Quests in this chapter
    /// are already cleared.
    ChapterAlreadyCleared(String),
    /// Confirmed inside the chapter/spot listing that the quest is locked or absent.
    SpotLocked(String),
    /// Transient, OCR-ambiguous, or device error — callers must pause rather than skip.
    Uncertain(String),
    InBattle,
}

impl NavError {
    pub(crate) fn into_message(self) -> String {
        match self {
            Self::InBattle => "当前模拟器仍停在战斗局内，请打完或撤退回到地图后再继续".into(),
            Self::ChapterNotFound(m)
            | Self::ChapterAlreadyCleared(m)
            | Self::SpotLocked(m)
            | Self::Uncertain(m) => m,
        }
    }
}

impl From<String> for NavError {
    fn from(message: String) -> Self {
        Self::Uncertain(message)
    }
}

impl From<&str> for NavError {
    fn from(message: &str) -> Self {
        Self::Uncertain(message.to_string())
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChapterQuestObservation {
    pub quest_id: u32,
    pub title: String,
    pub spot: String,
    pub ap: Option<u32>,
    pub progress: Option<u32>,
    pub total: Option<u32>,
    pub reward_claimed: Option<bool>,
    pub first_clear_crystal: Option<bool>,
    pub evidence: String,
}

#[tauri::command]
pub(crate) async fn probe_cn_chapter_quest(
    app: crate::ProfileApp,
    quest_id: u32,
) -> Result<ChapterQuestObservation, String> {
    let global = app.global().clone();
    let cache = tauri::Manager::state::<QuestGuideCache>(&global);
    chapter_quest(app, cache, quest_id, None, true, None).await
}

pub(super) async fn probe_cn_chapter_quest_typed(
    session: &mut Option<super::cn_enhancement_entry::CnMenuSession>,
    app: crate::ProfileApp,
    quest_id: u32,
    cancel: Option<Arc<AtomicBool>>,
    skip_cleared_banner: bool,
) -> Result<LocatedCard, NavError> {
    let global = app.global().clone();
    let cache = tauri::Manager::state::<QuestGuideCache>(&global);
    chapter_quest_typed(
        session,
        app,
        cache,
        quest_id,
        None,
        true,
        cancel,
        skip_cleared_banner,
    )
    .await
}

pub(crate) async fn enter_cn_chapter_clear_quest(
    app: crate::ProfileApp,
    quest_id: u32,
    expected_ap: u32,
    cancel: Arc<AtomicBool>,
) -> Result<ChapterQuestObservation, String> {
    let global = app.global().clone();
    let cache = tauri::Manager::state::<QuestGuideCache>(&global);
    chapter_quest(app, cache, quest_id, Some(expected_ap), true, Some(cancel)).await
}

#[tauri::command]
pub(crate) async fn locate_cn_chapter_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
) -> Result<super::cn_daily::QuestLocationResult, String> {
    let view = chapter_quest(app, cache, quest_id, None, false, None).await?;
    Ok(super::cn_daily::QuestLocationResult {
        quest_id: Some(view.quest_id),
        message: format!("{} · {}", view.spot, view.evidence),
        displayed_ap: view.ap,
    })
}

#[tauri::command]
pub(crate) async fn enter_cn_chapter_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    expected_ap: u32,
) -> Result<String, String> {
    let view = chapter_quest(app, cache, quest_id, Some(expected_ap), false, None).await?;
    Ok(format!("已到达「{}」的助战列表", view.title))
}

pub(crate) async fn return_to_cn_chapter_quest(
    app: crate::ProfileApp,
    quest_id: u32,
    expected_ap: u32,
) -> Result<String, String> {
    let global = app.global().clone();
    let cache = tauri::Manager::state::<QuestGuideCache>(&global);
    let view = chapter_quest(app, cache, quest_id, Some(expected_ap), false, None).await?;
    Ok(format!("已到达「{}」的助战列表", view.title))
}

pub(crate) async fn return_to_cn_chapter_quest_controlled(
    app: crate::ProfileApp,
    quest_id: u32,
    expected_ap: u32,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    let global = app.global().clone();
    let cache = tauri::Manager::state::<QuestGuideCache>(&global);
    let view = chapter_quest(app, cache, quest_id, Some(expected_ap), false, Some(cancel)).await?;
    Ok(format!("已到达「{}」的助战列表", view.title))
}
/// Raid navigation ends at the verified spot. The activity navigator owns
/// the live list, including a replacement decisive battle after depletion.
pub(super) async fn locate_cn_raid_spot(
    app: crate::ProfileApp,
    quest: &crate::commands::quest_guide::ActivityQuest,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<(), String> {
    let spot = runtime::RaidSpot::load(&app, quest).await?;
    super::cn_enhancement_entry::with_cn_menu_linked(
        app.clone(),
        cancel,
        move |cv, frame, device, op| spot.open(&app, cv, frame, device, op),
    )
    .await
}

pub(super) fn locate_cn_raid_spot_in_session(
    app: &crate::ProfileApp,
    quest: &crate::commands::quest_guide::ActivityQuest,
    cv: &mut crate::screen::SidecarClient,
    frame: &std::path::Path,
    device: &crate::adb::Adb,
    cancel: &crate::device_operation::OperationCancellation,
) -> Result<(), String> {
    cancel.check()?;
    let spot = tauri::async_runtime::block_on(runtime::RaidSpot::load(app, quest))?;
    spot.open(app, cv, frame, device, cancel)
}

pub(crate) async fn locate_cn_story_chapter_quest(
    app: crate::ProfileApp,
    quest_id: u32,
    chapter_quest_titles: Vec<String>,
    story_push: bool,
    cancel: Arc<AtomicBool>,
) -> Result<StoryQuestPlace, String> {
    let global = app.global().clone();
    let cache = tauri::Manager::state::<QuestGuideCache>(&global);
    locate_story_chapter_quest(
        app,
        cache,
        quest_id,
        chapter_quest_titles,
        story_push,
        Some(cancel),
    )
    .await
}

pub(crate) async fn open_current_story_map(
    app: crate::ProfileApp,
    from_terminal: bool,
    cancel: Arc<AtomicBool>,
) -> Result<Option<crate::screen::StoryQuestListView>, String> {
    open_main_interlude_story_list(app, Some(cancel), true, from_terminal, 0).await
}

pub(crate) async fn open_cn_main_interlude_story_list(
    app: crate::ProfileApp,
    max_ap: u32,
    cancel: Arc<AtomicBool>,
) -> Result<Option<crate::screen::StoryQuestListView>, String> {
    open_main_interlude_story_list(app, Some(cancel), false, false, max_ap).await
}
