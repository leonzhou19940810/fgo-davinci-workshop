//! Read-only CN quest catalog and sampled drop rates. Quest IDs join both sources.
use super::quest_map::{ChapterMap, MapQuest, MapSpot, SourceMap};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

#[derive(Deserialize)]
struct War {
    #[serde(default)]
    id: u32,
    #[serde(default, rename = "longName")]
    long_name: String,
    #[serde(default)]
    maps: Vec<SourceMap>,
    name: String,
    spots: Vec<Spot>,
}
#[derive(Deserialize)]
struct Spot {
    #[serde(default, rename = "spotAdds")]
    spot_adds: Vec<SpotAdd>,
    #[serde(default)]
    id: u32,
    #[serde(rename = "mapId", default)]
    map_id: u32,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    name: String,
    quests: Vec<Quest>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpotAdd {
    override_type: String,
    #[serde(default)]
    target_text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Quest {
    #[serde(default)]
    release_conditions: Vec<QuestRelease>,
    #[serde(default)]
    phases: Vec<u32>,
    #[serde(default)]
    phases_no_battle: Vec<u32>,
    #[serde(default)]
    phases_with_enemies: Option<Vec<u32>>,
    #[serde(default)]
    recommend_lv: Option<serde_json::Value>,
    #[serde(default)]
    gifts: Vec<QuestGift>,
    #[serde(default)]
    flags: Vec<String>,
    #[serde(default)]
    after_clear: String,
    #[serde(default)]
    consume_item: Vec<ConsumedItem>,
    id: u32,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    consume_type: String,
    consume: u32,
    opened_at: i64,
    closed_at: i64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuestGift {
    #[serde(rename = "type")]
    kind: String,
    object_id: u32,
    num: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuestRelease {
    #[serde(rename = "type")]
    kind: String,
    target_id: u32,
}

#[derive(Deserialize)]
struct ConsumedItem {
    item: Item,
    amount: u32,
}

#[derive(Deserialize)]
struct Item {
    id: u32,
    name: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Domus {
    updated_at: i64,
    new_data: Rates,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rates {
    item_ids: Vec<u32>,
    quest_ids: Vec<u32>,
    runs: Vec<u32>,
    sparse_matrix: HashMap<usize, HashMap<usize, f64>>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    #[serde(default)]
    clear_dependencies: Vec<u32>,
    #[serde(default)]
    chapter_id: u32,
    #[serde(default)]
    phase_count: Option<u32>,
    #[serde(default)]
    reward_count: Option<u32>,
    id: u32,
    name: String,
    war: String,
    spot: String,
    kind: String,
    ap: Option<u32>,
    #[serde(default)]
    storm_pods: u32,
    opened_at: i64,
    closed_at: i64,
    runs: u32,
    rates: HashMap<u32, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recommend_lv: Option<u32>,
    #[serde(default)]
    no_battle: bool,
    #[serde(default)]
    no_continue: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    battle_phases: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    battle_intel: Option<QuestBattleIntel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    estimate: Option<RunEstimate>,
}
#[derive(Clone, Serialize, Deserialize)]
struct RunEstimate {
    runs: u64,
    ap: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Guide {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    maps: Option<Vec<ChapterMap>>,
    quests: Vec<Row>,
    items: BTreeMap<u32, String>,
    #[serde(default)]
    chapter_aliases: HashMap<u32, Vec<String>>,
    updated: i64,
}
#[derive(Default)]
pub(crate) struct QuestGuideCache {
    inner: tokio::sync::Mutex<Option<Guide>>,
    live_intel: tokio::sync::Mutex<HashMap<u32, Option<QuestBattleIntel>>>,
    svt_names: tokio::sync::Mutex<Option<HashMap<u32, String>>>,
}

impl QuestGuideCache {
    pub(crate) async fn with_chapter_maps<T>(
        &self,
        build: impl FnOnce(&[ChapterMap]) -> T,
    ) -> Result<T, String> {
        let guide = self.inner.lock().await;
        let maps = guide
            .as_ref()
            .and_then(|g| g.maps.as_deref())
            .ok_or("章节地图资料不可用，请刷新关卡资料")?;
        Ok(build(maps))
    }

    pub(crate) async fn ember_title(&self, id: u32) -> Option<String> {
        self.inner
            .lock()
            .await
            .as_ref()?
            .quests
            .iter()
            .find(|q| q.id == id && q.is_ember())
            .map(|q| q.name.clone())
    }
}

pub(super) const FORCE_FALSE_FILTERED_GUIDE_VERSION: u32 = 6;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivityQuest {
    pub quest_id: u32,
    pub title: String,
    pub war: String,
    #[serde(default)]
    pub spot: String,
    #[serde(default)]
    pub recommend_lv: Option<String>,
    pub kind: String,
    pub ap: u32,
    pub storm_pods: u32,
}

impl ActivityQuest {
    /// Grand can have discounted quotes. A raid must always match its bound row.
    pub(crate) fn with_entry_cost(mut self, ap: u32, storm_pods: u32) -> Result<Self, String> {
        if self.kind == "raid" && (self.ap != ap || self.storm_pods != storm_pods) {
            return Err("柱子战费用与保存的目标不一致，请重新选关".into());
        }
        self.ap = ap;
        self.storm_pods = storm_pods;
        Ok(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivityQuestRollover {
    pub expired_title: String,
    pub successor: ActivityQuest,
    pub message: String,
}

fn has_activity_identity(q: &Row) -> bool {
    q.kind == "grand"
        || (q.kind == "raid"
            && !crate::screen::ocr_text::canonical_alnum(&q.name).is_empty())
}

fn activity_projection(q: &Row) -> Option<ActivityQuest> {
    if !has_activity_identity(q) {
        return None;
    }
    let recommend_lv = q.recommend_lv.map(|lv| {
        // Existing v6 packs store only the numeric part. The six verified War 407
        // tiers differ even where that number is identical.
        let stars =
            if q.chapter_id == 407 && q.kind == "raid" && (4000801..=4000848).contains(&q.id) {
                match q.name.trim_end().chars().last() {
                    Some('ε') => "★",
                    Some('δ') => "★★",
                    Some('γ' | 'β' | 'α') => "★★★",
                    _ => "",
                }
            } else {
                ""
            };
        format!("{lv}{stars}")
    });
    Some(ActivityQuest {
        quest_id: q.id,
        title: q.name.clone(),
        war: q.war.clone(),
        spot: q.spot.clone(),
        recommend_lv,
        kind: q.kind.clone(),
        ap: q.ap?,
        storm_pods: q.storm_pods,
    })
}

fn find_open_grand_successor(guide: &Guide, q: &Row, now: i64) -> Option<ActivityQuest> {
    if q.kind != "grand" || q.closed_at <= 0 || q.closed_at > now {
        return None;
    }
    guide.quests.iter().find_map(|other| {
        (other.id != q.id
            && other.kind == "grand"
            && other.war == q.war
            && other.name == q.name
            && other.ap.is_some()
            && validate_activity_window(other.opened_at, other.closed_at, now).is_ok())
        .then(|| activity_projection(other))
        .flatten()
    })
}

fn build_grand_rollover(guide: &Guide, quest_id: u32, now: i64) -> Option<ActivityQuestRollover> {
    let q = guide
        .quests
        .iter()
        .find(|q| q.id == quest_id && q.kind == "grand")?;
    let successor = find_open_grand_successor(guide, q, now)?;
    let message = format!(
        "原「{}」限时时段已结束，当前开放版费用为 {} AP / {} 风暴罐；请重新选择当前开放关卡后开始",
        q.name, successor.ap, successor.storm_pods
    );
    Some(ActivityQuestRollover {
        expired_title: q.name.clone(),
        successor,
        message,
    })
}

fn validate_activity_quest_window(guide: &Guide, q: &Row, now: i64) -> Result<(), String> {
    if let Err(err) = validate_activity_window(q.opened_at, q.closed_at, now) {
        if let Some(rollover) = build_grand_rollover(guide, q.id, now) {
            return Err(format!(
                "原「{}」限时时段已结束，当前开放版费用为 {} AP / {} 风暴罐；请先停止当前任务，再到运行设置重新选择当前开放关卡后开始",
                rollover.expired_title, rollover.successor.ap, rollover.successor.storm_pods
            ));
        }
        return Err(err);
    }
    Ok(())
}

pub(crate) async fn activity_quest_for(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    id: u32,
) -> Result<ActivityQuest, String> {
    pack::ensure_loaded_guide(app, cache, false, FORCE_FALSE_FILTERED_GUIDE_VERSION).await?;
    let memory = cache.inner.lock().await;
    let guide = memory.as_ref().ok_or("关卡目录未加载")?;
    activity_by_id(guide, id, chrono::Utc::now().timestamp())
}

fn activity_by_id(guide: &Guide, id: u32, now: i64) -> Result<ActivityQuest, String> {
    let q = guide
        .quests
        .iter()
        .find(|q| q.id == id && has_activity_identity(q))
        .ok_or("国服目录中没有此可重复活动关卡")?;
    validate_activity_quest_window(guide, q, now)?;
    activity_projection(q).ok_or_else(|| "该活动使用未支持的入场资源".into())
}

const FREE_QUEST_PAGE: usize = 40;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FreeQuestPage {
    total: usize,
    /// Matches left out because every run also takes a storm pod.
    pod_quests: usize,
    quests: Vec<ActivityQuest>,
}

/// A saved free quest, checked again when a run starts.
pub(crate) async fn free_quest_for(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    id: u32,
) -> Result<ActivityQuest, String> {
    pack::ensure_loaded_guide(app, cache, false, FORCE_FALSE_FILTERED_GUIDE_VERSION).await?;
    let memory = cache.inner.lock().await;
    let guide = memory.as_ref().ok_or("关卡目录未加载")?;
    guide.free_quest(id, chrono::Utc::now().timestamp())
}

#[tauri::command]
pub(crate) async fn get_cn_free_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
) -> Result<ActivityQuest, String> {
    free_quest_for(&app, &cache, quest_id).await
}

/// Only quests a run can really be started for, so that every row may be picked.
#[tauri::command]
pub(crate) async fn search_cn_free_quests(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    query: String,
) -> Result<FreeQuestPage, String> {
    pack::ensure_loaded_guide(&app, &cache, false, FORCE_FALSE_FILTERED_GUIDE_VERSION).await?;
    let memory = cache.inner.lock().await;
    let guide = memory.as_ref().ok_or("关卡目录未加载")?;
    Ok(guide.search_free(&query, chrono::Utc::now().timestamp()))
}

/// Check whether a saved expired Grand Duel target has an active open successor
/// with the same class & difficulty so Run Settings can surface the updated cost
/// and let the user explicitly switch.
#[tauri::command]
pub(crate) async fn resolve_cn_activity_quest_rollover(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
) -> Result<Option<ActivityQuestRollover>, String> {
    pack::ensure_loaded_guide(&app, &cache, false, FORCE_FALSE_FILTERED_GUIDE_VERSION).await?;
    let memory = cache.inner.lock().await;
    let guide = memory.as_ref().ok_or("关卡目录未加载")?;
    Ok(build_grand_rollover(
        guide,
        quest_id,
        chrono::Utc::now().timestamp(),
    ))
}

/// Reuse the CN catalog projection used by the activity navigator. Difficulty
/// remains part of the exact quest title/ID; the frontend never guesses tiers.
#[tauri::command]
pub(crate) async fn get_cn_activity_quests(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    refresh: Option<bool>,
) -> Result<Vec<ActivityQuest>, String> {
    pack::ensure_loaded_guide(
        &app,
        &cache,
        refresh.unwrap_or(false),
        FORCE_FALSE_FILTERED_GUIDE_VERSION,
    )
    .await?;
    let memory = cache.inner.lock().await;
    let guide = memory.as_ref().ok_or("关卡目录未加载")?;
    Ok(open_activities(
        &guide.quests,
        chrono::Utc::now().timestamp(),
    ))
}

fn open_activities(rows: &[Row], now: i64) -> Vec<ActivityQuest> {
    rows.iter()
        .filter(|q| {
            q.ap.is_some() && validate_activity_window(q.opened_at, q.closed_at, now).is_ok()
        })
        .filter_map(activity_projection)
        .collect()
}

#[derive(Serialize)]
pub(crate) struct GuidePage {
    total: usize,
    quests: Vec<Row>,
    items: BTreeMap<u32, String>,
    updated: i64,
}

#[tauri::command]
pub(crate) async fn search_cn_quests(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    query: String,
    kind: String,
    item: Option<u32>,
    offset: usize,
    refresh: bool,
    needed: Option<u32>,
) -> Result<GuidePage, String> {
    let min_version = if matches!(kind.as_str(), "grand" | "raid") {
        FORCE_FALSE_FILTERED_GUIDE_VERSION
    } else {
        1
    };
    pack::ensure_loaded_guide(&app, &cache, refresh, min_version).await?;
    let memory = cache.inner.lock().await;
    let mut page = memory
        .as_ref()
        .ok_or("关卡目录未加载")?
        .search(&query, &kind, item, offset);
    if let (Some(id), Some(needed)) = (item, needed) {
        page.estimate(id, needed);
    }
    Ok(page)
}

#[tauri::command]
pub(crate) async fn get_cn_chapter_map(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
) -> Result<ChapterMap, String> {
    chapter_map_for(app, cache, quest_id, false).await
}

impl Guide {
    fn navigation_map(&self, quest_id: u32) -> Option<ChapterMap> {
        let mut map = self.map_for_quest(quest_id)?.clone();
        // v6 keeps this alias table across live Atlas refreshes. Only consume
        // the eight reserved spot keys on the verified final raid map.
        for spot in &mut map.spots {
            if !(40712..=40719).contains(&spot.id)
                || !spot
                    .quests
                    .iter()
                    .any(|q| q.kind == "raid" && (4000801..=4000848).contains(&q.id))
            {
                continue;
            }
            if let Some(names) = self.chapter_aliases.get(&spot.id) {
                for alias in names {
                    if alias != &spot.name
                        && !alias.trim().is_empty()
                        && !spot.aliases.contains(alias)
                    {
                        spot.aliases.push(alias.clone());
                    }
                }
            }
        }
        Some(map)
    }
}

pub(super) async fn chapter_map_for(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    need_header: bool,
) -> Result<ChapterMap, String> {
    let min_version = if need_header { 3 } else { 1 };
    pack::ensure_loaded_guide(&app, &cache, false, min_version).await?;
    let need_refresh = {
        let memory = cache.inner.lock().await;
        let maps = memory.as_ref().and_then(|g| g.maps.as_ref());
        maps.is_none()
            || (need_header
                && maps.is_some_and(|m| m.iter().all(|chapter| chapter.long_name.is_empty())))
    };
    if need_refresh {
        pack::ensure_loaded_guide(&app, &cache, true, 4).await?;
    }
    cache
        .inner
        .lock()
        .await
        .as_ref()
        .and_then(|g| g.navigation_map(quest_id))
        .ok_or_else(|| "国服目录中此关卡没有关联地图".into())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChapterClearQuest {
    #[serde(default)]
    pub clear_dependencies: Vec<u32>,
    pub quest_id: u32,
    pub name: String,
    pub spot: String,
    pub phase_count: Option<u32>,
    pub reward_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommend_lv: Option<u32>,
    #[serde(default)]
    pub no_battle: bool,
    #[serde(default)]
    pub no_continue: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battle_intel: Option<QuestBattleIntel>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChapterClearPlan {
    pub chapter_id: u32,
    pub chapter_name: String,
    pub quests: Vec<ChapterClearQuest>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FreeChapter {
    pub id: u32,
    pub name: String,
    pub quest_count: usize,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FreeChapters {
    pub chapters: Vec<FreeChapter>,
    pub updated: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_pack: Option<pack::DataPackStatus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MainInterludeRouteMode {
    GateList,
    SingleMap,
    ListOnly,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MainInterludeSummary {
    pub id: u32,
    pub name: String,
    pub quest_count: usize,
    pub quartz_total: u32,
    pub auto_route_mode: MainInterludeRouteMode,
    pub gimmick_note: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MainInterludeCatalog {
    pub chapters: Vec<MainInterludeSummary>,
    pub updated: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_pack: Option<pack::DataPackStatus>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MainInterludePlan {
    pub chapter_id: u32,
    pub chapter_name: String,
    pub auto_route_mode: MainInterludeRouteMode,
    pub gimmick_note: String,
    pub quartz_total: u32,
    pub quests: Vec<ChapterClearQuest>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MainStoryEra {
    Part1,
    Part15,
    Part2,
    OrdealCall,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MainStoryRouteMode {
    SingleMap,
    ListOnly,
    ManualOnly,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MainStorySummary {
    pub era: MainStoryEra,
    pub id: u32,
    pub name: String,
    pub quest_count: usize,
    pub total_ap: u32,
    pub special_count: usize,
    pub route_mode: MainStoryRouteMode,
    pub gimmick_note: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MainStoryCatalog {
    pub chapters: Vec<MainStorySummary>,
    pub updated: i64,
    pub data_pack: Option<pack::DataPackStatus>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MainStoryQuest {
    #[serde(flatten)]
    pub quest: ChapterClearQuest,
    pub ap: Option<u32>,
    pub special_quest: bool,
    pub manual_only: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MainStoryPlan {
    pub chapter_id: u32,
    pub chapter_name: String,
    pub era: MainStoryEra,
    pub route_mode: MainStoryRouteMode,
    pub gimmick_note: String,
    pub quests: Vec<MainStoryQuest>,
}

#[tauri::command]
pub(crate) async fn list_cn_main_story_chapters(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    refresh: Option<bool>,
) -> Result<MainStoryCatalog, String> {
    let status = ensure_clear_catalog(&app, &cache, refresh.unwrap_or(false)).await?;
    let mut catalog = cache
        .inner
        .lock()
        .await
        .as_ref()
        .ok_or("关卡目录未加载")?
        .main_story_chapters()?;
    catalog.data_pack = status;
    Ok(catalog)
}

#[tauri::command]
pub(crate) async fn get_cn_main_story_plan(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    chapter_id: u32,
) -> Result<MainStoryPlan, String> {
    ensure_clear_catalog(&app, &cache, false).await?;
    cache
        .inner
        .lock()
        .await
        .as_ref()
        .ok_or("关卡目录未加载")?
        .main_story_plan(chapter_id)
}

pub(crate) async fn load_cn_main_interlude_plan(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    chapter_id: u32,
) -> Result<MainInterludePlan, String> {
    ensure_clear_catalog(app, cache, false).await?;
    cache
        .inner
        .lock()
        .await
        .as_ref()
        .ok_or("关卡目录未加载")?
        .main_interlude_plan(chapter_id)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ZeroApQueuePresetChapter {
    pub id: u32,
    pub name: String,
    pub quest_count: usize,
    pub claimed_count: usize,
    pub group: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ZeroApQueuePreset {
    pub preset_id: String,
    pub label: String,
    pub chapter_ids: Vec<u32>,
    pub total_quests: usize,
    pub claimed_quests: usize,
    pub chapters: Vec<ZeroApQueuePresetChapter>,
}

impl Guide {
    fn main_quest_ids(&self) -> std::collections::HashSet<u32> {
        self.quests
            .iter()
            .filter(|q| q.kind == "main")
            .map(|q| q.id)
            .collect()
    }

    // The topological sort only needs edges within each chapter. Restore known
    // story edges from the same pack for the public plan and initial preflight.
    fn retain_story_dependencies(&self, plans: &mut [ChapterClearPlan]) {
        let main = self.main_quest_ids();
        let rows: HashMap<_, _> = self.quests.iter().map(|q| (q.id, q)).collect();
        for quest in plans.iter_mut().flat_map(|p| &mut p.quests) {
            if let Some(row) = rows.get(&quest.quest_id) {
                quest.clear_dependencies.extend(
                    row.clear_dependencies
                        .iter()
                        .filter(|id| main.contains(id))
                        .copied(),
                );
            }
        }
    }
}

impl QuestGuideCache {
    pub(crate) async fn main_quest_ids(&self) -> std::collections::HashSet<u32> {
        self.inner
            .lock()
            .await
            .as_ref()
            .map(Guide::main_quest_ids)
            .unwrap_or_default()
    }
}

pub(crate) async fn load_cn_chapter_clear_plan(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    chapter_id: u32,
) -> Result<ChapterClearPlan, String> {
    ensure_clear_catalog(app, cache, false).await?;
    let guard = cache.inner.lock().await;
    let guide = guard.as_ref().ok_or("关卡目录未加载")?;
    let mut plan = guide.clear_plan(chapter_id)?;
    guide.retain_story_dependencies(std::slice::from_mut(&mut plan));
    Ok(plan)
}

pub(crate) async fn load_cn_chapter_clear_queue_plans(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    chapter_ids: &[u32],
) -> Result<Vec<ChapterClearPlan>, String> {
    ensure_clear_catalog(app, cache, false).await?;
    let guard = cache.inner.lock().await;
    let guide = guard.as_ref().ok_or("关卡目录未加载")?;
    let mut plan = guide.clear_queue_plans(chapter_ids)?;
    guide.retain_story_dependencies(&mut plan);
    Ok(plan)
}

/// Quests whose first-clear quartz this device is known to have taken.
fn claimed_quests(app: &crate::ProfileApp) -> std::collections::HashSet<u32> {
    use crate::sync_util::MutexExt;
    let serial = app
        .state::<std::sync::Mutex<crate::commands::settings::AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    crate::commands::automation::cn_chapter_clear::load_claimed_for_app(app, serial.as_deref())
}

#[tauri::command]
pub(crate) async fn get_cn_zero_ap_queue_preset(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
) -> Result<ZeroApQueuePreset, String> {
    ensure_clear_catalog(&app, &cache, false).await?;
    let claimed = claimed_quests(&app);
    let guard = cache.inner.lock().await;
    Ok(guard.as_ref().ok_or("关卡目录未加载")?.zero_ap_queue_preset(&claimed))
}

/// The parts of the main story whose free quests can be ticked with one button.
#[tauri::command]
pub(crate) async fn list_cn_free_queue_presets(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
) -> Result<Vec<ZeroApQueuePreset>, String> {
    ensure_clear_catalog(&app, &cache, false).await?;
    let claimed = claimed_quests(&app);
    let guard = cache.inner.lock().await;
    Ok(guard.as_ref().ok_or("关卡目录未加载")?.free_queue_presets(&claimed))
}

#[tauri::command]
pub(crate) async fn list_cn_free_chapters(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    refresh: Option<bool>,
) -> Result<FreeChapters, String> {
    let status = ensure_clear_catalog(&app, &cache, refresh.unwrap_or(false)).await?;
    let mut catalog = cache
        .inner
        .lock()
        .await
        .as_ref()
        .ok_or("关卡目录未加载")?
        .free_chapters();
    catalog.data_pack = status;
    Ok(catalog)
}

#[tauri::command]
pub(crate) async fn get_cn_chapter_clear_plan(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    chapter_id: u32,
) -> Result<ChapterClearPlan, String> {
    load_cn_chapter_clear_plan(&app, &cache, chapter_id).await
}

#[tauri::command]
pub(crate) async fn list_cn_main_interludes(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    refresh: Option<bool>,
) -> Result<MainInterludeCatalog, String> {
    let status = ensure_clear_catalog(&app, &cache, refresh.unwrap_or(false)).await?;
    let mut catalog = cache
        .inner
        .lock()
        .await
        .as_ref()
        .ok_or("关卡目录未加载")?
        .main_interludes();
    catalog.data_pack = status;
    Ok(catalog)
}

#[tauri::command]
pub(crate) async fn get_cn_main_interlude_plan(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    chapter_id: u32,
) -> Result<MainInterludePlan, String> {
    load_cn_main_interlude_plan(&app, &cache, chapter_id).await
}

#[tauri::command]
pub(crate) async fn get_cn_quest_battle_intel(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
) -> Result<Option<QuestBattleIntel>, String> {
    intel::load_cn_quest_battle_intel(&app, &cache, quest_id).await
}

#[cfg(test)]
mod tests;

mod intel;
pub(crate) use intel::QuestBattleIntel;
mod pack;
mod source;
use source::*;
mod search;
use search::*;
mod chapters;
use chapters::*;
pub(crate) use chapters::validate_story_push_chapter;

pub(crate) async fn bond_quest_labels(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    keyword: &str,
) -> Result<Vec<(u32, String)>, String> {
    pack::ensure_loaded_guide(app, cache, false, 1).await?;
    let guard = cache.inner.lock().await;
    let guide = guard.as_ref().ok_or("关卡目录未加载")?;
    Ok(guide
        .quests
        .iter()
        .filter_map(|q| {
            crate::bond_team_autofill::bond_tables::quest_bond(q.id)?;
            let label = format!("{} · {} · {}", q.war.replace('\n', " "), q.spot, q.name);
            (label.contains(keyword) || q.id.to_string().contains(keyword)).then_some((q.id, label))
        })
        .collect())
}

#[cfg(test)]
#[test]
fn bundled_free_plan_keeps_confirmed_story_dependencies_and_legacy_json() {
    let data = include_bytes!("../../resources/data-pack/cn-v1.json.gz");
    let guide: Guide = serde_json::from_reader(flate2::read::GzDecoder::new(&data[..])).unwrap();
    let mut plans = guide.clear_queue_plans(&[100, 301]).unwrap();
    guide.retain_story_dependencies(&mut plans);
    let q = plans
        .iter()
        .flat_map(|plan| &plan.quests)
        .find(|q| q.quest_id == 93000001)
        .unwrap();
    assert_eq!(q.clear_dependencies, [1000001]);
    let mut legacy = serde_json::to_value(q).unwrap();
    assert_eq!(legacy["clearDependencies"], serde_json::json!([1000001]));
    legacy.as_object_mut().unwrap().remove("clearDependencies");
    assert!(serde_json::from_value::<ChapterClearQuest>(legacy)
        .unwrap()
        .clear_dependencies
        .is_empty());
}
