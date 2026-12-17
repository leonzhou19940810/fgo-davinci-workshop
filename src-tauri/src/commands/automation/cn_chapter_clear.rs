//! Clear a chapter's unclaimed first-clear rewards one verified battle at a time.
use crate::sync_util::MutexExt;
use super::*;
use crate::commands::quest_guide::{
    load_cn_chapter_clear_plan, load_cn_chapter_clear_queue_plans, load_cn_main_interlude_plan,
    QuestGuideCache,
};
use crate::storage::{read_json_or_default, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

pub(super) const SPECIAL_QUEST_PAUSE_TOKEN: &str = "__pause__";

pub(in crate::commands::automation) fn is_non_story_activity_title(title: &str) -> bool {
    [
        "冠位钻研战",
        "冠位认定战",
        "冠位解放战",
        "冠位戴冠战",
        "搜集种火",
        "打开宝物库",
        "修炼场",
    ]
    .iter()
    .any(|kw| title.contains(kw))
}

pub(super) fn is_special_story_quest(
    name: &str,
    no_battle: bool,
    no_continue: bool,
    recommend_lv: Option<u32>,
) -> bool {
    if no_battle {
        return false;
    }
    no_continue
        || recommend_lv.is_some_and(|lv| lv >= 90)
        || ["攻略战", "决战", "强敌", "高难", "终战", "魔神柱"]
            .iter()
            .any(|kw| name.contains(kw))
}

pub(crate) fn is_special_story_quest_entry(
    quest: &crate::commands::quest_guide::ChapterClearQuest,
) -> bool {
    if quest.no_battle {
        return false;
    }
    if quest
        .battle_intel
        .as_ref()
        .is_some_and(|intel| !intel.special_reasons.is_empty())
    {
        return true;
    }
    is_special_story_quest(
        &quest.name,
        quest.no_battle,
        quest.no_continue,
        quest.recommend_lv,
    )
}

mod ledger;
mod rotation;
pub(crate) use rotation::ChapterRotationOwner;
use rotation::ChapterRotationState;
mod runtime;
mod story_phase;
#[cfg(test)]
mod tests;
mod workflow;

pub(crate) use ledger::load_claimed_for_app;
use runtime::launch;
use workflow::{
    new_free_queue_saved, new_saved, new_story_chapter_saved, new_story_list_saved,
    prepare_auto_resume, prepare_retry_skipped, refresh_counts, sync_workflow_flags,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ChapterClearMode {
    #[default]
    Free,
    FreeQueue,
    StoryList,
    StoryChapter,
    StoryPush,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum StoryApPolicy {
    #[default]
    ZeroOnly,
    NaturalAp {
        max_ap_per_phase: Option<u32>,
        #[serde(default)]
        reserve: u32,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WaitingApStatus {
    pub needed_ap: u32,
    pub observed_ap: Option<u32>,
    pub wake_at: Option<i64>,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ChapterClearSkipReason {
    AlreadyClaimed,
    ClaimedLedger,
    NotZeroAp,
    Locked,
    ChapterNotFound,
    UserStart,
    UserSkipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ChapterClearStage {
    Scanning,
    Entering,
    Battling,
    Verifying,
    WaitingAp,
    Completed,
    Paused,
    Stopped,
    Interrupted,
}
impl ChapterClearStage {
    fn active(self) -> bool {
        matches!(
            self,
            Self::Scanning | Self::Entering | Self::Battling | Self::Verifying
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ChapterClearQuestStatus {
    Pending,
    Running,
    Completed,
    Skipped,
    Paused,
}
impl ChapterClearQuestStatus {
    fn done(self) -> bool {
        matches!(self, Self::Completed | Self::Skipped)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChapterClearQuestProgress {
    #[serde(default)]
    clear_dependencies: Vec<u32>,
    quest_id: u32,
    #[serde(default)]
    chapter_id: u32,
    #[serde(default)]
    chapter_name: String,
    title: String,
    spot: String,
    status: ChapterClearQuestStatus,
    completed_runs: u32,
    observed_remaining: Option<u32>,
    message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skip_reason: Option<ChapterClearSkipReason>,
    #[serde(default)]
    special_quest: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    catalog_ap: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    special_reason: Option<String>,
    #[serde(default)]
    assigned_team_name: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChapterClearChapterSummary {
    pub(crate) chapter_id: u32,
    pub(crate) chapter_name: String,
    pub(crate) status: ChapterClearQuestStatus,
    pub(crate) total_quests: usize,
    pub(crate) completed_quests: usize,
    pub(crate) skipped_quests: usize,
    pub(crate) skipped_claimed: usize,
    pub(crate) skipped_not_zero_ap: usize,
    pub(crate) skipped_locked: usize,
    pub(crate) skipped_not_found: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChapterClearWorkflow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bond_rotation: Option<rotation::RotationSummary>,
    #[serde(default)]
    pub(crate) allow_natural_ap: bool,
    #[serde(default)]
    pub(crate) ap_policy: StoryApPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) waiting_ap: Option<WaitingApStatus>,
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) mode: ChapterClearMode,
    pub(crate) chapter_id: u32,
    pub(crate) chapter_name: String,
    pub(crate) project_id: String,
    pub(crate) stage: ChapterClearStage,
    quests: Vec<ChapterClearQuestProgress>,
    #[serde(default)]
    pub(crate) chapters: Vec<ChapterClearChapterSummary>,
    #[serde(default)]
    pub(crate) current_chapter_index: usize,
    #[serde(default)]
    pub(crate) queued_chapter_ids: Vec<u32>,
    #[serde(default)]
    pub(crate) paused_by_activity_end: bool,
    #[serde(default)]
    pub(crate) ignore_ledger: bool,
    #[serde(default)]
    pub(crate) awaiting_manual_confirmation: bool,
    #[serde(default)]
    pub(crate) paused_in_battle: bool,
    #[serde(default)]
    pub(crate) can_safe_retreat_zero_ap: bool,
    #[serde(default)]
    pub(crate) can_skip_current_chapter: bool,
    current_quest_id: Option<u32>,
    completed_quests: usize,
    skipped_quests: usize,
    total_quests: usize,
    battle_runs: u32,
    pub(crate) message: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RetryResumeSnapshot {
    #[serde(default)]
    pending_bond_observations: Vec<crate::runner::BondLevelUpObservation>,
    pub(super) stage: ChapterClearStage,
    pub(super) message: String,
    pub(super) current_quest_id: Option<u32>,
    pub(super) paused_by_activity_end: bool,
    pub(super) awaiting_verification: bool,
    pub(super) prior: Option<ChapterQuestObservation>,
    pub(super) attempt_id: Option<String>,
    #[serde(default)]
    pub(super) counted_attempt: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    // The scheduler can lend the chapter slot to P40 while P25 sleeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waiting_story: Option<Box<Saved>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    story_ap_balance: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    story_phase_ap: Option<u32>,
    #[serde(default)]
    bond_rotation: Option<ChapterRotationState>,
    #[serde(default)]
    pending_bond_observations: Vec<crate::runner::BondLevelUpObservation>,
    #[serde(default)]
    pub(super) skip_team_verification: bool,
    workflow: ChapterClearWorkflow,
    config: RunConfig,
    serial: Option<String>,
    prior: Option<ChapterQuestObservation>,
    awaiting_verification: bool,
    attempt_id: Option<String>,
    counted_attempt: Option<String>,
    #[serde(default)]
    quest_team_overrides: BTreeMap<u32, String>,
    #[serde(default)]
    confirmed_special_quests: Vec<u32>,
    #[serde(default)]
    pause_on_special_quests: bool,
    #[serde(default)]
    confirmed_special_titles: Vec<String>,
    #[serde(default)]
    pending_special_quest_id: Option<u32>,
    #[serde(default)]
    pending_special_title: Option<String>,
    #[serde(default)]
    ignore_ledger: bool,
    #[serde(default)]
    consecutive_not_zero_ap: u32,
    #[serde(default)]
    consecutive_not_zero_ap_spots: Vec<String>,
    #[serde(default)]
    retry_only_quest_ids: Vec<u32>,
    #[serde(default)]
    retry_resume_snapshot: Option<RetryResumeSnapshot>,
}
// Never serialize or clone the capability. Moving it into the retreat worker
// consumes it even when connecting or reading the first frame fails.
struct RetreatAuthorization {
    workflow_id: String,
    attempt_id: String,
    quest_id: u32,
    serial: String,
    game_generation: u64,
    selection_revision: u64,
    fingerprint: runtime::BattleFingerprint,
}

impl RetreatAuthorization {
    fn matches_attempt(&self, saved: &Saved) -> bool {
        self.workflow_id == saved.workflow.id
            && Some(&self.attempt_id) == saved.attempt_id.as_ref()
            && Some(self.quest_id) == saved.workflow.current_quest_id
            && Some(&self.serial) == saved.serial.as_ref()
            && !saved.awaiting_verification
            && saved.counted_attempt.as_ref() != Some(&self.attempt_id)
            && saved
                .prior
                .as_ref()
                .is_some_and(|p| p.quest_id == self.quest_id && p.ap == Some(0))
    }
}

#[derive(Default)]
struct Control {
    retreat_authorization: Option<RetreatAuthorization>,
    loaded: bool,
    current: Option<Saved>,
    cancel: Arc<AtomicBool>,
    battle: Option<Arc<BattleRunHandle>>,
    working: bool,
    generation: u64,
}
impl ChapterClearWorkflow {
    fn story_policy(&self) -> StoryApPolicy {
        match self.mode {
            ChapterClearMode::StoryPush => self.ap_policy,
            _ => StoryApPolicy::ZeroOnly,
        }
    }

    pub(crate) fn next_story_ap(&self) -> Option<u32> {
        self.waiting_ap.as_ref().map(|w| w.needed_ap).or_else(|| {
            self.quests
                .iter()
                .find(|q| !q.status.done())
                .and_then(|q| q.catalog_ap)
        })
    }
}

impl Saved {
    fn needs_rotation_verification(&self) -> bool {
        self.bond_rotation
            .as_ref()
            .is_some_and(ChapterRotationState::unverified)
    }

    fn mark_stopped(&mut self) {
        self.workflow.waiting_ap = None;
        self.workflow.stage = ChapterClearStage::Stopped;
        self.workflow.message = if self.needs_rotation_verification() {
            "已停止章节清理，已保留换人回执。请点「重新核对并继续」核对结果，或「取消并清除任务」"
                .into()
        } else {
            "已停止章节清理；再次继续会先核对游戏进度".into()
        };
        refresh_counts(&mut self.workflow);
        sync_workflow_flags(self);
    }
}

impl Control {
    fn ensure_replaceable(&self) -> Result<(), String> {
        if self
            .current
            .as_ref()
            .is_some_and(Saved::needs_rotation_verification)
        {
            return Err(
                "上次换人结果尚未核对，请先点「重新核对并继续」或「取消并清除任务」".into(),
            );
        }
        if self.working
            || self.current.as_ref().is_some_and(|saved| {
                !matches!(
                    saved.workflow.stage,
                    ChapterClearStage::Completed | ChapterClearStage::Stopped
                )
            })
        {
            return Err("请先继续或停止现有章节清理流程".into());
        }
        Ok(())
    }

    // Preserve the original P25 journal atomically while scheduled P40 uses the device.
    fn begin_new(&mut self, mut saved: Saved, file: &std::path::Path) -> Result<u64, String> {
        if !self.working
            && saved.config.scheduler_zero_spend
            && !saved.workflow.allow_natural_ap
            && self.current.as_ref().is_some_and(|prev| {
                prev.workflow.mode == ChapterClearMode::StoryPush
                    && prev.workflow.stage == ChapterClearStage::WaitingAp
                    && prev.story_ap_balance.is_some()
                    && prev.serial == saved.serial
                    && !prev.needs_rotation_verification()
            })
        {
            saved.waiting_story = self.current.clone().map(Box::new);
        } else {
            self.ensure_replaceable()?;
            saved.waiting_story = self.current.as_ref().and_then(|s| s.waiting_story.clone());
        }
        write_json_atomic(file, &Some(&saved), "章节首通流程")?;
        self.retreat_authorization = None;
        self.current = Some(saved);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.working = true;
        self.battle = None;
        self.generation += 1;
        Ok(self.generation)
    }

    fn validate_retreat(
        &mut self,
        serial: Option<&str>,
        selection_revision: u64,
        game_generation: u64,
    ) {
        let valid = self
            .retreat_authorization
            .as_ref()
            .zip(self.current.as_ref())
            .is_some_and(|(auth, saved)| {
                auth.game_generation == game_generation
                    && auth.selection_revision == selection_revision
                    && serial == Some(auth.serial.as_str())
                    && auth.matches_attempt(saved)
                    && workflow::safe_retreat_target(saved) == Some(auth.quest_id)
            });
        if !valid {
            self.retreat_authorization = None;
        }
    }

    fn refresh_authorization(&mut self, app: &crate::ProfileApp) {
        if self.retreat_authorization.is_none() {
            return;
        }
        let cn = *app.state::<Mutex<Server>>().lock_or_recover() == Server::Cn;
        let (serial, revision) = {
            let settings = app.state::<Mutex<AdbDeviceSettings>>();
            let settings = settings.lock_or_recover();
            (
                settings.selected_adb_serial.clone(),
                settings.selection_revision,
            )
        };
        self.validate_retreat(
            if cn { serial.as_deref() } else { None },
            revision,
            app.state::<DeviceOperationCoordinator>().game_generation(),
        );
    }

    fn view(&self) -> Option<ChapterClearWorkflow> {
        let saved = self.current.as_ref()?;
        let mut workflow = saved.workflow.clone();
        workflow.can_safe_retreat_zero_ap = self.retreat_authorization.is_some();
        workflow.can_skip_current_chapter = workflow::can_skip_current_chapter(saved);
        Some(workflow)
    }

    fn live_view(&mut self, app: &crate::ProfileApp) -> Option<ChapterClearWorkflow> {
        self.refresh_authorization(app);
        self.view()
    }
}

#[derive(Default)]
pub(crate) struct ChapterClearWorkflowStore(Mutex<Control>);
impl ChapterClearWorkflowStore {
    pub(crate) fn is_running(&self) -> bool {
        let state = self.0.lock_or_recover();
        state.working
            || state
                .current
                .as_ref()
                .is_some_and(|w| w.workflow.stage.active())
    }
}

fn path(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::profile_data_dir(app).join("chapter-clear-workflow.json")
}
#[cfg(test)]
pub(super) fn test_rotation_journal(mut project: crate::Project) -> serde_json::Value {
    project.id = "team".into();
    serde_json::to_value(ChapterRotationState::new(project, Default::default()).unwrap()).unwrap()
}

pub(super) fn matches_pending_bond_route(
    root: &std::path::Path,
    project: &str,
    serial: &str,
    quest: u32,
    ap: u32,
    title: &str,
) -> bool {
    let Ok(Some(saved)) = read_json_or_default::<Option<Saved>>(
        &root.join("chapter-clear-workflow.json"),
        "章节首通流程",
    ) else {
        return false;
    };
    saved.bond_rotation.is_none()
        && matches!(
            saved.workflow.stage,
            ChapterClearStage::Paused | ChapterClearStage::Interrupted
        )
        && saved.awaiting_verification
        && saved.attempt_id.as_deref().is_some_and(|id| !id.is_empty())
        && saved.attempt_id != saved.counted_attempt
        && saved.workflow.current_quest_id == Some(quest)
        && saved.workflow.project_id == project
        && saved.config.project_id == project
        && matches!(
            saved.workflow.mode,
            ChapterClearMode::Free | ChapterClearMode::FreeQueue
        )
        && saved.serial.as_deref() == Some(serial)
        && saved
            .prior
            .is_some_and(|p| p.quest_id == quest && p.ap == Some(ap) && p.title == title)
}

fn interrupted(saved: &mut Saved) -> bool {
    if !saved.workflow.stage.active() {
        return false;
    }
    if let Some(state) = &mut saved.bond_rotation {
        state.full_scan = true;
    }
    saved.workflow.stage = ChapterClearStage::Interrupted;
    saved.workflow.message = saved
        .rotation_blocked()
        .unwrap_or("上次章节清理已中断；继续时先重新核对关卡进度，不重放上次出击")
        .into();
    true
}
fn load(app: &crate::ProfileApp, state: &mut Control) -> Result<(), String> {
    if !state.loaded {
        state.current = read_json_or_default(&path(app), "章节首通流程")?;
        if let Some(saved) = state.current.as_mut() {
            let changed = interrupted(saved);
            sync_workflow_flags(saved);
            if changed {
                write_json_atomic(&path(app), &state.current, "章节首通流程")?;
            }
        }
        state.loaded = true;
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn get_cn_chapter_clear_workflow(
    app: crate::ProfileApp,
) -> Result<Option<ChapterClearWorkflow>, String> {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    load(&app, &mut state)?;
    Ok(state.live_view(&app))
}
async fn preflight_free_queue(app: &crate::ProfileApp, cache: &QuestGuideCache, saved: &mut Saved) {
    let Ok(Some(snapshot)) = app
        .state::<crate::chaldea_account::AccountStore>()
        .snapshot()
    else {
        return;
    };
    predict_locked(
        &mut saved.workflow,
        &snapshot,
        &cache.main_quest_ids().await,
        chrono::Utc::now().timestamp_millis() as u64,
    );
}

fn predict_locked(
    workflow: &mut ChapterClearWorkflow,
    snapshot: &crate::chaldea_account::AccountSnapshot,
    main: &std::collections::HashSet<u32>,
    now: u64,
) {
    use std::collections::HashSet;
    let fresh = |time| now.checked_sub(time).is_some_and(|age| age <= 86_400_000);
    if snapshot.server != Server::Cn
        || !snapshot.source.captured_at_trusted
        || !snapshot.sections.iter().any(|s| {
            s.name == "userQuest"
                && s.complete
                && s.trusted_timestamp
                && s.complete_captured_at.is_some_and(fresh)
        })
    {
        return;
    }
    let cleared: HashSet<_> = snapshot
        .quests
        .iter()
        .filter(|q| q.clear_count.is_some_and(|n| n > 0))
        .map(|q| q.quest_id)
        .collect();
    if cleared.is_disjoint(main) {
        return;
    }
    let queued: HashSet<_> = workflow.quests.iter().map(|q| q.quest_id).collect();
    for quest in &mut workflow.quests {
        if quest.status == ChapterClearQuestStatus::Pending
            && !cleared.contains(&quest.quest_id)
            && quest
                .clear_dependencies
                .iter()
                .any(|id| !queued.contains(id) && main.contains(id) && !cleared.contains(id))
        {
            quest.status = ChapterClearQuestStatus::Skipped;
            quest.skip_reason = Some(ChapterClearSkipReason::Locked);
            quest.message =
                "本地账号快照显示前置主线尚未通关，已预判跳过；推进主线后可点重试已跳过关卡核对"
                    .into();
        }
    }
    refresh_counts(workflow);
}

#[tauri::command]
pub(crate) async fn start_cn_chapter_clear_workflow(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    config: RunConfig,
    chapter_id: u32,
    allow_natural_ap: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("章节首通清理使用国服关卡".into());
    }
    let project = read_projects(&app)?
        .into_iter()
        .find(|p| p.id == config.project_id)
        .ok_or("请先配置并保存队伍")?;
    if project.advanced_mode {
        return Err("请为自由关卡首通选择普通队伍".into());
    }
    let rotation = ChapterRotationState::load_project(&app, project)?;
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let plan = load_cn_chapter_clear_plan(&app, &cache, chapter_id).await?;
    if plan.quests.is_empty() {
        return Err("本章没有可清理的自由关卡".into());
    }
    let serial = Some(
        crate::commands::adb::resolve_effective_adb_serial(&app)
            .await
            .ok_or("未确定目标 ADB 设备（可能未连接或存在多台未选定设备），请先在右上角选择设备后再开始")?,
    );
    let mut saved = new_saved(config, plan, serial);
    saved.bond_rotation = Some(rotation);
    sync_workflow_flags(&mut saved);
    saved.workflow.allow_natural_ap = allow_natural_ap.unwrap_or_default();
    preflight_free_queue(&app, &cache, &mut saved).await;
    let workflow = saved.workflow.clone();
    let generation = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        state.begin_new(saved, &path(&app))?
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}

#[tauri::command]
pub(crate) async fn start_cn_chapter_clear_queue_workflow(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    config: RunConfig,
    chapter_ids: Vec<u32>,
    ignore_ledger: Option<bool>,
    allow_natural_ap: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("章节首通清理使用国服关卡".into());
    }
    if chapter_ids.is_empty() {
        return Err("请至少选择一个首通章节".into());
    }
    let project = read_projects(&app)?
        .into_iter()
        .find(|p| p.id == config.project_id)
        .ok_or("请先配置并保存队伍")?;
    if project.advanced_mode {
        return Err("请为自由关卡首通选择普通队伍".into());
    }
    let rotation = ChapterRotationState::load_project(&app, project)?;
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let plans = load_cn_chapter_clear_queue_plans(&app, &cache, &chapter_ids).await?;
    let serial = Some(
        crate::commands::adb::resolve_effective_adb_serial(&app)
            .await
            .ok_or("未确定目标 ADB 设备（可能未连接或存在多台未选定设备），请先在右上角选择设备后再开始")?,
    );
    let ignore = ignore_ledger.unwrap_or(false);
    let claimed = if ignore {
        std::collections::HashSet::new()
    } else {
        ledger::load_claimed_for_app(&app, serial.as_deref())
    };
    let mut saved = new_free_queue_saved(config, plans, serial, &claimed, ignore)?;
    saved.bond_rotation = Some(rotation);
    sync_workflow_flags(&mut saved);
    saved.workflow.allow_natural_ap = allow_natural_ap.unwrap_or_default();
    preflight_free_queue(&app, &cache, &mut saved).await;
    let workflow = saved.workflow.clone();
    let generation = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        state.begin_new(saved, &path(&app))?
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}

#[tauri::command]
pub(crate) fn retry_skipped_cn_chapter_clear_workflow(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<ChapterClearWorkflow, String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let (workflow, generation) = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if state.working {
            return Err("上一段操作仍在退出，请稍后重试".into());
        }
        let mut saved = state
            .current
            .clone()
            .filter(|s| s.workflow.id == workflow_id)
            .ok_or("章节清理已变化")?;
        if !matches!(
            saved.workflow.mode,
            ChapterClearMode::Free | ChapterClearMode::FreeQueue
        ) {
            return Err("仅自由关首通清理支持重试跳过关卡".into());
        }
        if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn
            || app
                .state::<Mutex<AdbDeviceSettings>>()
                .lock_or_recover()
                .selected_adb_serial
                != saved.serial
        {
            state.retreat_authorization = None;
            return Err("请恢复原区服和设备后继续，或停止后新建清理流程".into());
        }
        if saved.rotation_blocked().is_some() || saved.needs_rotation_verification() {
            return Err("请先处理满绊换人提示，再重试跳过关卡".into());
        }
        let reopened = prepare_retry_skipped(&mut saved)?;
        saved.sync_project_config(&app, true)?;
        saved.workflow.stage = ChapterClearStage::Scanning;
        saved.workflow.message = format!("仅重新核对 {reopened} 个此前跳过的自由关");
        refresh_counts(&mut saved.workflow);
        sync_workflow_flags(&mut saved);
        write_json_atomic(&path(&app), &Some(&saved), "章节首通流程")?;
        let workflow = saved.workflow.clone();
        state.retreat_authorization = None;
        state.current = Some(saved);
        state.cancel = Arc::new(AtomicBool::new(false));
        state.working = true;
        state.battle = None;
        state.generation += 1;
        (workflow, state.generation)
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow_id, generation);
    Ok(workflow)
}

#[tauri::command]
pub(crate) async fn start_cn_story_list_workflow(
    app: crate::ProfileApp,
    config: RunConfig,
    chapter_id: Option<u32>,
    chapter_name: Option<String>,
    pause_on_special_quests: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("主线物语 0 AP 剧情推进仅支持国服".into());
    }
    let project = read_projects(&app)?
        .into_iter()
        .find(|p| p.id == config.project_id)
        .ok_or("请先配置并保存队伍")?;
    if project.advanced_mode {
        return Err("请为主线物语剧情推进选择普通队伍".into());
    }
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let serial = Some(
        crate::commands::adb::resolve_effective_adb_serial(&app)
            .await
            .ok_or("未确定目标 ADB 设备（可能未连接或存在多台未选定设备），请先在右上角选择设备后再开始")?,
    );
    let label = chapter_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "当前主线物语剧情列表".into());
    let mut saved = new_story_list_saved(config, chapter_id.unwrap_or(0), label, serial);
    saved.pause_on_special_quests = pause_on_special_quests.unwrap_or(false);
    let workflow = saved.workflow.clone();
    let generation = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        state.begin_new(saved, &path(&app))?
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}

#[tauri::command]
pub(crate) async fn start_cn_story_chapter_workflow(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    config: RunConfig,
    chapter_id: u32,
    start_from_quest_id: Option<u32>,
    quest_team_overrides: Option<BTreeMap<u32, String>>,
) -> Result<ChapterClearWorkflow, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("主线物语全自动章节推进仅支持国服".into());
    }
    let overrides = quest_team_overrides.unwrap_or_default();
    let team_names = validate_story_teams(&app, &config, &overrides)?;
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let plan = load_cn_main_interlude_plan(&app, &cache, chapter_id).await?;
    let serial = Some(
        crate::commands::adb::resolve_effective_adb_serial(&app)
            .await
            .ok_or("未确定目标 ADB 设备（可能未连接或存在多台未选定设备），请先在右上角选择设备后再开始")?,
    );
    let saved = new_story_chapter_saved(
        config,
        plan,
        start_from_quest_id,
        serial,
        overrides,
        &team_names,
    )?;
    let workflow = saved.workflow.clone();
    let generation = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        state.begin_new(saved, &path(&app))?
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}
fn validate_story_teams(
    app: &crate::ProfileApp,
    config: &RunConfig,
    overrides: &BTreeMap<u32, String>,
) -> Result<BTreeMap<String, String>, String> {
    let projects = read_projects(app)?;
    let project = projects
        .iter()
        .find(|p| p.id == config.project_id)
        .ok_or("请先配置并保存队伍")?;
    if project.advanced_mode {
        return Err("请为主线物语剧情推进选择普通队伍".into());
    }
    let mut team_names = BTreeMap::new();
    for pid in overrides.values() {
        if pid == SPECIAL_QUEST_PAUSE_TOKEN {
            continue;
        }
        let chosen = projects
            .iter()
            .find(|p| p.id == *pid)
            .ok_or_else(|| format!("特殊关卡所选队伍已不存在（{pid}），请重新选择"))?;
        if chosen.advanced_mode {
            return Err(format!("特殊关卡自选队伍「{}」需为普通队伍", chosen.name));
        }
        team_names.insert(pid.clone(), chosen.name.clone());
    }
    Ok(team_names)
}

#[tauri::command]
pub(crate) async fn start_cn_main_story_push_workflow(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    mut config: RunConfig,
    chapter_id: u32,
    start_from_quest_id: Option<u32>,
    quest_team_overrides: Option<BTreeMap<u32, String>>,
    pause_on_special_quests: Option<bool>,
    story_universal_auto: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    config.story_universal_auto = story_universal_auto.unwrap_or(config.story_universal_auto);
    start_story_push(
        app,
        cache,
        config,
        chapter_id,
        start_from_quest_id,
        quest_team_overrides.unwrap_or_default(),
        pause_on_special_quests,
        None,
    )
    .await
}

pub(crate) async fn start_story_push(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    config: RunConfig,
    chapter_id: u32,
    start_from_quest_id: Option<u32>,
    overrides: BTreeMap<u32, String>,
    pause_on_special_quests: Option<bool>,
    budget: Option<(u32, u32)>,
) -> Result<ChapterClearWorkflow, String> {
    use crate::commands::quest_guide::{
        validate_story_push_chapter, get_cn_main_story_plan, ChapterClearPlan,
    };
    validate_story_push_chapter(chapter_id)?;
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("主线推进仅支持国服".into());
    }
    let team_names = validate_story_teams(&app, &config, &overrides)?;
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let serial = Some(
        crate::commands::adb::resolve_effective_adb_serial(&app)
            .await
            .ok_or("未确定目标 ADB 设备，请先选择设备")?,
    );
    let mut saved = if chapter_id == 0 {
        new_story_list_saved(config, 0, "当前主线地图".into(), serial)
    } else {
        let plan = get_cn_main_story_plan(app.clone(), cache, chapter_id).await?;
        let costs = plan
            .quests
            .iter()
            .map(|q| (q.quest.quest_id, q.ap))
            .collect();
        workflow::new_story_queue(
            config,
            ChapterClearPlan {
                chapter_id,
                chapter_name: plan.chapter_name,
                quests: plan.quests.into_iter().map(|q| q.quest).collect(),
            },
            start_from_quest_id,
            serial,
            overrides,
            &team_names,
            Some(&costs),
        )?
    };
    saved.enable_story_push(pause_on_special_quests, budget);
    let workflow = saved.workflow.clone();
    let generation = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        state.begin_new(saved, &path(&app))?
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}

impl Saved {
    fn enable_story_push(&mut self, pause_special: Option<bool>, budget: Option<(u32, u32)>) {
        self.workflow.mode = ChapterClearMode::StoryPush;
        self.workflow.allow_natural_ap = true;
        self.workflow.ap_policy = StoryApPolicy::NaturalAp {
            max_ap_per_phase: (self.workflow.chapter_id == 0).then_some(40),
            reserve: budget.map_or(0, |(_, reserve)| reserve),
        };
        self.story_ap_balance = budget.map(|(ap, _)| ap);
        self.workflow.message = "正在核对主线进度与自然体消耗".into();
        self.pause_on_special_quests = pause_special.unwrap_or(true);
    }
}

#[tauri::command]
pub(crate) fn skip_current_cn_chapter_clear_quest(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<ChapterClearWorkflow, String> {
    resume_manual(app, workflow_id, None, ManualAction::Skip)
}

#[tauri::command]
pub(crate) fn skip_current_cn_chapter_clear_chapter(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<ChapterClearWorkflow, String> {
    resume_manual(app, workflow_id, None, ManualAction::SkipChapter)
}

#[tauri::command]
pub(crate) fn retreat_and_retry_cn_chapter_clear_quest(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<ChapterClearWorkflow, String> {
    resume_manual(app, workflow_id, None, ManualAction::Retreat)
}

#[tauri::command]
pub(crate) fn continue_cn_chapter_clear_without_rotation(
    app: crate::ProfileApp,
    workflow_id: String,
    override_project_id: Option<String>,
) -> Result<ChapterClearWorkflow, String> {
    resume_manual(
        app,
        workflow_id,
        override_project_id,
        ManualAction::WithoutRotation,
    )
}

enum ManualAction {
    WithoutRotation,
    Continue,
    Skip,
    SkipChapter,
    Retreat,
}

#[tauri::command]
pub(crate) fn resume_cn_chapter_clear_workflow(
    app: crate::ProfileApp,
    workflow_id: String,
    override_project_id: Option<String>,
) -> Result<ChapterClearWorkflow, String> {
    resume_manual(
        app,
        workflow_id,
        override_project_id,
        ManualAction::Continue,
    )
}

fn resume_manual(
    app: crate::ProfileApp,
    workflow_id: String,
    override_project_id: Option<String>,
    action: ManualAction,
) -> Result<ChapterClearWorkflow, String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let override_project = match override_project_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        Some(pid) => {
            let chosen = read_projects(&app)?
                .into_iter()
                .find(|p| p.id == pid)
                .ok_or("所选继续队伍已不存在，请重新选择")?;
            if chosen.advanced_mode {
                return Err(format!("继续队伍「{}」需为普通队伍", chosen.name));
            }
            Some(chosen)
        }
        None => None,
    };
    let (workflow, generation, retreat) = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if state.working {
            return Err("上一段操作仍在退出，请稍后重试".into());
        }
        let mut saved = state
            .current
            .clone()
            .filter(|s| s.workflow.id == workflow_id)
            .ok_or("章节清理已变化")?;
        if matches!(action, ManualAction::Continue)
            && saved.workflow.stage == ChapterClearStage::Completed
        {
            return Ok(saved.workflow);
        }
        if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn
            || app
                .state::<Mutex<AdbDeviceSettings>>()
                .lock_or_recover()
                .selected_adb_serial
                != saved.serial
        {
            state.retreat_authorization = None;
            return Err("请恢复原区服和设备后继续，或停止后新建清理流程".into());
        }
        // Check and consume under the same lock, before changing the paused stage.
        state.refresh_authorization(&app);
        let retreat = match action {
            ManualAction::WithoutRotation => {
                if !matches!(
                    saved.workflow.stage,
                    ChapterClearStage::Paused | ChapterClearStage::Interrupted
                ) {
                    return Err("当前章节清理未因换人暂停".into());
                }
                if saved.rotation_blocked().is_none() {
                    return Err("当前没有待处理的换人提示".into());
                }
                None
            }
            ManualAction::Continue => None,
            ManualAction::Skip => {
                workflow::skip_current(&mut saved)?;
                None
            }
            ManualAction::SkipChapter => {
                workflow::skip_current_chapter(&mut saved)?;
                None
            }
            ManualAction::Retreat => Some(
                state
                    .retreat_authorization
                    .take()
                    .ok_or("原暂停的 0 AP 场次授权已失效，请手动处理后再点重新核对并继续")?,
            ),
        };
        let is_free_mode = matches!(
            saved.workflow.mode,
            ChapterClearMode::Free | ChapterClearMode::FreeQueue
        );
        if is_free_mode && override_project.is_some() && saved.needs_rotation_verification() {
            return Err("上次换人结果待核对，请先用原队伍核对后再改队或切换队伍".into());
        }
        let universal = saved.config.story_universal_auto;
        if let Some(qid) = saved.pending_special_quest_id.take() {
            if !saved.confirmed_special_quests.contains(&qid) {
                saved.confirmed_special_quests.push(qid);
            }
            if let Some(ref proj) = override_project {
                saved.quest_team_overrides.insert(qid, proj.id.clone());
                if let Some(q) = saved.workflow.quests.iter_mut().find(|q| q.quest_id == qid) {
                    q.assigned_team_name = Some(proj.name.clone());
                }
            }
        } else if let Some(ref proj) = override_project {
            if let Some(qid) = saved.workflow.current_quest_id {
                if matches!(
                    saved.workflow.mode,
                    ChapterClearMode::StoryChapter | ChapterClearMode::StoryPush
                ) && saved.workflow.chapter_id != 0
                {
                    saved.quest_team_overrides.insert(qid, proj.id.clone());
                    if let Some(q) = saved.workflow.quests.iter_mut().find(|q| q.quest_id == qid) {
                        q.assigned_team_name = Some(proj.name.clone());
                    }
                } else {
                    if !is_free_mode {
                        saved.config = RunConfig::from_project(proj);
                    }
                    saved.workflow.project_id = proj.id.clone();
                    if let Some(q) = saved.workflow.quests.iter_mut().find(|q| q.quest_id == qid) {
                        q.assigned_team_name = Some(proj.name.clone());
                    }
                }
            } else {
                if !is_free_mode {
                    saved.config = RunConfig::from_project(proj);
                }
                saved.workflow.project_id = proj.id.clone();
            }
        }
        if let Some(canon) = saved.pending_special_title.take() {
            if !saved.confirmed_special_titles.contains(&canon) {
                saved.confirmed_special_titles.push(canon);
            }
            if let Some(ref proj) = override_project {
                if !is_free_mode {
                    saved.config = RunConfig::from_project(proj);
                }
                saved.workflow.project_id = proj.id.clone();
                if let Some(qid) = saved.workflow.current_quest_id {
                    if let Some(q) = saved.workflow.quests.iter_mut().find(|q| q.quest_id == qid) {
                        q.assigned_team_name = Some(proj.name.clone());
                    }
                }
            }
        }
        if saved.workflow.mode == ChapterClearMode::StoryPush {
            crate::commands::quest_guide::validate_story_push_chapter(saved.workflow.chapter_id)?;
            saved.config.story_universal_auto = universal;
            // A manual recheck runs against the current game screen, not a stale
            // scheduler balance from the previous outing.
            if let Some(wait) = saved.workflow.waiting_ap.as_ref() {
                if let StoryApPolicy::NaturalAp { reserve, .. } = saved.workflow.ap_policy {
                    saved.story_ap_balance = if reserve == 0 {
                        None
                    } else {
                        wait.wake_at.map(|wake| {
                            let remaining = (wake - chrono::Utc::now().timestamp()).max(0);
                            wait.needed_ap
                                .saturating_add(reserve)
                                .saturating_sub(((remaining + 299) / 300) as u32)
                        })
                    };
                }
            }
        }
        saved.workflow.waiting_ap = None;
        saved.sync_project_config(&app, !matches!(action, ManualAction::WithoutRotation))?;
        let was_activity_end_pause = saved.workflow.paused_by_activity_end;
        saved.consecutive_not_zero_ap = 0;
        saved.consecutive_not_zero_ap_spots.clear();
        saved.workflow.paused_by_activity_end = false;
        if was_activity_end_pause
            && saved.workflow.mode == ChapterClearMode::FreeQueue
            && !saved.workflow.quests.iter().any(|q| !q.status.done())
        {
            for q in &mut saved.workflow.quests {
                if q.status == ChapterClearQuestStatus::Skipped
                    && q.skip_reason == Some(ChapterClearSkipReason::NotZeroAp)
                {
                    q.status = ChapterClearQuestStatus::Pending;
                    q.skip_reason = None;
                    q.message = "待重新核对 0 AP 活动状态".into();
                }
            }
        }
        saved.workflow.stage = ChapterClearStage::Scanning;
        saved.workflow.message = match (action, &override_project) {
            (ManualAction::Retreat, _) => "正在核对战斗画面，撤退后重新核对本关 0 AP".into(),
            (ManualAction::Skip, _) => "已手动跳过本关，继续核对后续关卡".into(),
            (ManualAction::SkipChapter, _) => "已手动跳过本章剩余关卡，继续核对下一章".into(),
            (_, Some(proj)) => format!("已切换至「{}」，重新读取关卡进度后继续", proj.name),
            (_, None) => "重新读取关卡进度后继续".into(),
        };
        refresh_counts(&mut saved.workflow);
        sync_workflow_flags(&mut saved);
        write_json_atomic(&path(&app), &Some(&saved), "章节首通流程")?;
        let workflow = saved.workflow.clone();
        state.retreat_authorization = None;
        state.current = Some(saved);
        state.cancel = Arc::new(AtomicBool::new(false));
        state.working = true;
        state.generation += 1;
        (workflow, state.generation, retreat)
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    runtime::launch_manual(app, workflow_id, generation, retreat);
    Ok(workflow)
}

/// Scheduler-only resume entrypoint: never auto-confirms pending manual
/// special/high-difficulty pauses and never mutates manual team overrides.
pub(crate) fn resume_cn_chapter_clear_workflow_auto(
    app: crate::ProfileApp,
    workflow_id: String,
    story_budget: Option<(u32, u32, bool, Option<bool>)>,
) -> Result<ChapterClearWorkflow, String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let (workflow, generation) = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if state.working {
            return Err("上一段操作仍在退出，请稍后重试".into());
        }
        let mut saved = state
            .current
            .clone()
            .filter(|s| s.workflow.id == workflow_id)
            .ok_or("章节清理已变化")?;
        if saved.workflow.stage == ChapterClearStage::Completed {
            return Ok(saved.workflow);
        }
        if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn
            || app
                .state::<Mutex<AdbDeviceSettings>>()
                .lock_or_recover()
                .selected_adb_serial
                != saved.serial
        {
            state.retreat_authorization = None;
            return Err("请恢复原区服和设备后继续，或停止后新建清理流程".into());
        }
        if saved.workflow.mode == ChapterClearMode::StoryPush {
            crate::commands::quest_guide::validate_story_push_chapter(saved.workflow.chapter_id)?;
            let (ap, reserve, universal, pause_special) =
                story_budget.ok_or("主线调度缺少自然体读数")?;
            saved.enable_story_push(pause_special, Some((ap, reserve)));
            saved.config.story_universal_auto = universal;
        }
        prepare_auto_resume(&mut saved)?;
        saved.sync_project_config(&app, true)?;
        sync_workflow_flags(&mut saved);
        write_json_atomic(&path(&app), &Some(&saved), "章节首通流程")?;
        let workflow = saved.workflow.clone();
        state.retreat_authorization = None;
        state.current = Some(saved);
        state.cancel = Arc::new(AtomicBool::new(false));
        state.working = true;
        state.generation += 1;
        (workflow, state.generation)
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow_id, generation);
    Ok(workflow)
}

pub(crate) fn restore_waiting_story(app: &crate::ProfileApp) -> Result<(), String> {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    load(app, &mut state)?;
    if state.working {
        return Ok(());
    }
    let Some(current) = state.current.as_ref() else {
        return Ok(());
    };
    if !matches!(
        current.workflow.stage,
        ChapterClearStage::Completed | ChapterClearStage::Stopped
    ) || current.needs_rotation_verification()
    {
        return Ok(());
    }
    let Some(waiting) = current.waiting_story.as_deref().cloned() else {
        return Ok(());
    };
    write_json_atomic(&path(app), &Some(&waiting), "恢复回体中的主线流程")?;
    let workflow = waiting.workflow.clone();
    state.current = Some(waiting);
    state.retreat_authorization = None;
    drop(state);
    let _ = app.emit("cn-chapter-clear-workflow", workflow);
    Ok(())
}

fn discard_saved(
    state: &mut Control,
    workflow_id: Option<&str>,
    file: &std::path::Path,
) -> Result<(), String> {
    if state.working
        || state
            .current
            .as_ref()
            .is_some_and(|s| s.workflow.stage.active())
    {
        return Err("章节任务运行中，请先停止清理，等待任务结束后重试".into());
    }
    if let Some(id) = workflow_id {
        if !state.current.as_ref().is_some_and(|s| s.workflow.id == id) {
            return Err("章节清理已变化，请刷新后重试".into());
        }
    }
    if state
        .current
        .as_ref()
        .is_some_and(|s| s.workflow.stage == ChapterClearStage::Completed
            && (workflow_id.is_none() || !s.needs_rotation_verification()))
    {
        return if workflow_id.is_none() {
            Ok(())
        } else {
            Err("章节清理已完成".into())
        };
    }
    let attempt = file.with_file_name("chapter-clear-attempt.json");
    if let Err(e) = std::fs::remove_file(attempt) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(format!("清除章节临时记录失败：{e}"));
        }
    }
    let waiting = state
        .current
        .as_ref()
        .and_then(|s| s.waiting_story.as_deref())
        .cloned();
    write_json_atomic(file, &waiting, "章节首通流程")?;
    state.cancel.store(true, Ordering::Relaxed);
    state.generation = state.generation.wrapping_add(1);
    state.retreat_authorization = None;
    state.current = waiting;
    state.battle = None;
    Ok(())
}

pub(crate) fn discard_chapter_task(
    app: &crate::ProfileApp,
    id: Option<&str>,
) -> Result<(), String> {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    load(app, &mut state)?;
    discard_saved(&mut state, id, &path(app))?;
    let restored = state.view();
    drop(state);
    let _ = app.emit("cn-chapter-clear-workflow", restored);
    Ok(())
}

#[tauri::command]
pub(crate) fn cancel_cn_chapter_clear_workflow(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<(), String> {
    let _work = app
        .state::<crate::profiles::shared_resources::ProfileWork>()
        .reserve_io()?;
    discard_chapter_task(&app, Some(&workflow_id))
}

#[tauri::command]
pub(crate) fn stop_cn_chapter_clear_workflow(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<ChapterClearWorkflow, String> {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    load(&app, &mut state)?;
    let mut saved = state
        .current
        .clone()
        .filter(|s| s.workflow.id == workflow_id)
        .ok_or("章节清理已变化")?;
    state.retreat_authorization = None;
    state.cancel.store(true, Ordering::Relaxed);
    if let Some(run) = &state.battle {
        run.cancel.store(true, Ordering::Relaxed);
        // A stopped workflow rejects the battle callback's subsequent read.
        saved.skip_team_verification |= run.team_verification.lock_or_recover().is_skipped();
    }
    saved.mark_stopped();
    write_json_atomic(&path(&app), &Some(&saved), "章节首通流程")?;
    let workflow = saved.workflow.clone();
    state.current = Some(saved);
    drop(state);
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    Ok(workflow)
}
pub(super) fn stop_for_profile(app: &crate::ProfileApp) {
    let id = app
        .state::<ChapterClearWorkflowStore>()
        .0
        .lock_or_recover()
        .current
        .as_ref()
        .filter(|s| s.workflow.stage != ChapterClearStage::Completed)
        .map(|s| s.workflow.id.clone());
    if let Some(id) = id {
        let _ = stop_cn_chapter_clear_workflow(app.clone(), id);
    }
}
