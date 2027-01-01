//! Clear a chapter's unclaimed first-clear rewards one verified battle at a time.
use crate::sync_util::MutexExt;
use super::*;
use crate::commands::quest_guide::{
    list_cn_main_interludes, load_cn_chapter_clear_plan, load_cn_chapter_clear_queue_plans,
    load_cn_main_interlude_plan, QuestGuideCache,
};
use crate::screen::ConfirmFailure;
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
mod recheck;
mod rotation;
pub(crate) use rotation::ChapterRotationOwner;
use rotation::ChapterRotationState;
mod runtime;
mod story_phase;
pub(super) use story_phase::blocked_story_push_view;
#[cfg(test)]
mod tests;
mod workflow;

pub(crate) use ledger::load_claimed_for_app;
use runtime::launch;
#[cfg(test)]
pub(crate) use workflow::ONE_TIME_QUESTS;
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
    catalog_phases: Option<u32>,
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
    pub(crate) allow_apple_recovery: bool,
    /// Free quests only: use a teapot in every battle while there are any.
    #[serde(default)]
    pub(crate) use_teapot: bool,
    #[serde(default)]
    pub(crate) ap_policy: StoryApPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) waiting_ap: Option<WaitingApStatus>,
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) dock_revision: u64,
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
    // StoryChapter keeps only the remaining IDs. FreeQueue indexes its full list instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    story_chapter_count: Option<usize>,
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
    pub(crate) can_force_enter_unread_ap: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unread_ap_pause: Option<story_phase::UnreadApPause>,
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
    // Exactly one inactive peer in the same atomic journal. Read legacy P25 loans too.
    #[serde(
        default,
        alias = "waitingStory",
        skip_serializing_if = "Option::is_none"
    )]
    suspended: Option<Box<Saved>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_from_quest_id: Option<u32>,
    // Freeze the preflighted rows. Only the active chapter participates in title matching.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    queued_story_quests: BTreeMap<u32, Vec<ChapterClearQuestProgress>>,
    /// Quests passed over without proof that they were played, named when the run ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unconfirmed_story: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    story_ap_balance: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    story_phase_ap: Option<u32>,
    #[serde(default)]
    ap_recovery_usage: crate::runner::BattleRunApRecoveryUsage,
    // Only a verified handoff binds a runner to a phase. Scans never rebind it.
    #[serde(default)]
    story_phase_apple_key: Option<StoryApplePhase>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    story_phase_apple_counts: BTreeMap<String, u8>,
    #[serde(
        default,
        rename = "storyPhaseApplesUsed",
        skip_serializing_if = "Option::is_none"
    )]
    legacy_story_phase_apples_used: Option<u8>,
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
    /// The reason of the last pause, if the run had only failed to read the screen.
    #[serde(skip)]
    read_failure: Option<String>,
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
    scheduler_binding: Option<(String, Arc<AtomicBool>)>,
    // Only the scheduler that dispatched this launch may consume its stop reason.
    child_stopped_manually: bool,
    story_device: Option<StoryDevice>,
    // A cancellation handle never extends ownership of the underlying lease.
    story_navigation: Option<crate::device_operation::OperationCancellation>,
    battle: Option<Arc<BattleRunHandle>>,
    working: bool,
    generation: u64,
    recheck: Option<recheck::Recheck>,
}

const INTERLUDE_AP: u32 = 5;

// Quest ID, completed phases, total phases. JSON object keys must be strings.
type StoryApplePhase = (u32, u32, u32);

fn apple_phase_key((quest, progress, total): StoryApplePhase) -> String {
    format!("{quest}:{progress}/{total}")
}

impl Saved {
    /// The switches shown next to the retry button decide. Apples can only be
    /// withdrawn here, because the run keeps the team it was authorized with.
    fn choose_retry_spending(&mut self, natural_ap: bool, apples: bool, teapot: bool) {
        self.workflow.allow_natural_ap = natural_ap;
        self.workflow.allow_apple_recovery &= natural_ap && apples;
        self.workflow.use_teapot = teapot;
    }

    /// Main Interlude stories cost 5 AP each outside a campaign. The same maps also
    /// list 40 AP raids, which the ceiling keeps out.
    fn choose_interlude_spending(&mut self, spend_ap: bool) {
        self.workflow.allow_natural_ap = spend_ap;
        self.workflow.allow_apple_recovery =
            spend_ap && self.config.story_push_allow_apple_recovery;
        self.workflow.ap_policy = if spend_ap {
            StoryApPolicy::NaturalAp {
                max_ap_per_phase: Some(INTERLUDE_AP),
                reserve: 0,
            }
        } else {
            StoryApPolicy::ZeroOnly
        };
    }

    fn migrate_story_apple_count(&mut self) {
        if let (Some(key), Some(used)) = (
            self.story_phase_apple_key,
            self.legacy_story_phase_apples_used.take(),
        ) {
            self.record_story_apples(key, used);
        }
    }

    fn story_apple_count(&self, key: StoryApplePhase) -> u8 {
        self.story_phase_apple_counts
            .get(&apple_phase_key(key))
            .copied()
            .unwrap_or_default()
    }

    fn record_story_apples(&mut self, key: StoryApplePhase, used: u8) -> u8 {
        if used == 0 {
            return self.story_apple_count(key);
        }
        let count = self
            .story_phase_apple_counts
            .entry(apple_phase_key(key))
            .or_default();
        *count = (*count).max(used);
        *count
    }
}

// The battle completion callback can be rejected after a manual stop.
// Reserve exactly one verified apple against the live journal before input.
pub(crate) fn reserve_story_apple(
    app: &crate::ProfileApp,
    run_cancel: &Arc<AtomicBool>,
    item: crate::runner::ApRecoveryItem,
    submit: impl FnOnce() -> Result<(), ConfirmFailure>,
) -> Result<(), ConfirmFailure> {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut control = store.0.lock_or_recover();
    let settings = app.state::<Mutex<AdbDeviceSettings>>();
    control.reserve_story_apple_on_device(&path(app), &settings, run_cancel, item, submit)
}

impl Control {
    /// The selection is stored before its stop signal can take this lock, so read
    /// it once more after the last look at the dialog.
    fn reserve_story_apple_on_device(
        &mut self,
        file: &std::path::Path,
        settings: &Mutex<AdbDeviceSettings>,
        run_cancel: &Arc<AtomicBool>,
        item: crate::runner::ApRecoveryItem,
        submit: impl FnOnce() -> Result<(), ConfirmFailure>,
    ) -> Result<(), ConfirmFailure> {
        let bound = self.story_device.clone();
        let serial = self.current.as_ref().and_then(|s| s.serial.clone());
        self.reserve_story_apple_at(file, run_cancel, item, || {
            submit()?;
            match bound {
                Some(device) => device
                    .check(&settings.lock_or_recover(), serial.as_deref())
                    .map_err(ConfirmFailure::Rejected),
                None => Ok(()),
            }
        })
    }

    fn reserve_story_apple_at(
        &mut self,
        file: &std::path::Path,
        run_cancel: &Arc<AtomicBool>,
        item: crate::runner::ApRecoveryItem,
        submit: impl FnOnce() -> Result<(), ConfirmFailure>,
    ) -> Result<(), ConfirmFailure> {
        if !self.working
            || self.scheduler_binding.is_some()
            || self.cancel.load(Ordering::Acquire)
            || run_cancel.load(Ordering::Acquire)
            || !self
                .battle
                .as_ref()
                .is_some_and(|run| Arc::ptr_eq(&run.cancel, run_cancel))
        {
            return Err("推图已停止或战斗已变化".into());
        }
        let mut saved = self
            .current
            .as_ref()
            .filter(|s| s.allows_apples())
            .ok_or("当前任务未授权自动吃苹果")?
            .clone();
        if !crate::runner::apple_only_recovery_items(&saved.config.ap_recovery_items)
            .contains(&item)
            || saved
                .config
                .ap_recovery_limits
                .get(item)
                .is_some_and(|limit| saved.ap_recovery_usage.get(item) >= limit)
        {
            return Err("当前苹果未授权或已达到上限".into());
        }
        saved.migrate_story_apple_count();
        let key = saved
            .story_phase_apple_key
            .filter(|(quest, _, _)| Some(*quest) == saved.workflow.current_quest_id)
            .ok_or("当前关卡阶段未核对或苹果已达上限")?;
        let used = saved.story_apple_count(key);
        if used >= crate::runner::STORY_APPLE_ATTEMPT_LIMIT {
            return Err("当前关卡阶段未核对或苹果已达上限".into());
        }
        saved.record_story_apples(key, used + 1);
        saved.ap_recovery_usage.increment(item);
        write_json_atomic(file, &Some(&saved), "主线苹果用量")?;
        // The independent stop handle can fire while the sidecar is checking
        // the latest frame. Commit dispatch here, not on receipt from ADB.
        let decision = submit().and_then(|()| {
            if self.cancel.load(Ordering::Acquire) || run_cancel.load(Ordering::Acquire) {
                return Err("推图已停止".into());
            }
            Ok(())
        });
        if let Err(reason) = decision {
            if let Err(error) = write_json_atomic(file, &self.current, "撤回主线苹果预扣") {
                self.current = Some(saved);
                return Err(format!("{reason}；{error}，已保留本次额度占用").into());
            }
            return Err(reason);
        }
        self.current = Some(saved);
        Ok(())
    }
}

impl ChapterClearWorkflow {
    pub(super) fn dock_token(&self) -> String {
        format!("{}:{}", self.id, self.dock_revision)
    }

    fn restart_scanning(&mut self) {
        if matches!(
            self.stage,
            ChapterClearStage::Completed | ChapterClearStage::Stopped
        ) {
            // The journal ID survives a retry. Publish the new execution in the
            // same atomic write as Scanning, even if the dock never polls it.
            self.dock_revision = self.dock_revision.wrapping_add(1);
        }
        self.stage = ChapterClearStage::Scanning;
    }

    pub(crate) fn interlude_ap_ceiling(&self) -> u32 {
        match self.story_policy() {
            StoryApPolicy::ZeroOnly => 0,
            StoryApPolicy::NaturalAp { .. } => INTERLUDE_AP,
        }
    }

    /// A story run that may spend AP waits for more. A 0 AP run only pauses.
    fn waits_for_ap(&self) -> bool {
        self.mode == ChapterClearMode::StoryPush
            || matches!(self.story_policy(), StoryApPolicy::NaturalAp { .. })
    }

    fn story_policy(&self) -> StoryApPolicy {
        match self.mode {
            ChapterClearMode::StoryPush
            | ChapterClearMode::StoryList
            | ChapterClearMode::StoryChapter => self.ap_policy,
            ChapterClearMode::Free | ChapterClearMode::FreeQueue => StoryApPolicy::ZeroOnly,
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
    fn begin_skipped_retry(&mut self) -> Result<(), String> {
        let reopened = prepare_retry_skipped(self)?;
        self.workflow.restart_scanning();
        self.workflow.message = format!("仅重新核对 {reopened} 个此前跳过的自由关");
        Ok(())
    }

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

pub(crate) const CHAPTER_BUSY: &str = "请先继续或停止现有章节清理流程";
pub(crate) const DEVICE_CHANGED: &str = "设备已切换，请重新读取终端体力";

// A selection belongs only to this worker. Never restore its revision from disk.
#[derive(Clone)]
struct StoryDevice {
    serial: String,
    revision: u64,
}

impl StoryDevice {
    fn manual(saved: &Saved, revision: u64, settings: &AdbDeviceSettings) -> Result<Self, String> {
        let device = Self {
            serial: saved.serial.clone().ok_or(DEVICE_CHANGED)?,
            revision,
        };
        device.check(settings, saved.serial.as_deref())?;
        Ok(device)
    }

    fn check(&self, settings: &AdbDeviceSettings, actual: Option<&str>) -> Result<(), String> {
        if actual != Some(self.serial.as_str())
            || settings.selected_adb_serial.as_deref() != actual
            || settings.selection_revision != self.revision
        {
            return Err(DEVICE_CHANGED.into());
        }
        Ok(())
    }
}

pub(crate) struct ChapterDispatch {
    pub cancel: Arc<AtomicBool>,
    pub serial: Option<String>,
    pub revision: u64,
    pub own_id: Option<String>,
    pub peer_id: Option<String>,
}

impl ChapterDispatch {
    fn device(&self) -> Result<StoryDevice, String> {
        Ok(StoryDevice {
            serial: self.serial.clone().ok_or(DEVICE_CHANGED)?,
            revision: self.revision,
        })
    }

    fn check(&self, app: &crate::ProfileApp, saved: &Saved) -> Result<(), String> {
        let settings = app.state::<Mutex<AdbDeviceSettings>>();
        let settings = settings.lock_or_recover();
        self.device()?.check(&settings, saved.serial.as_deref())?;
        if self.cancel.load(Ordering::Acquire) {
            return Err("调度已停止".into());
        }
        Ok(())
    }
}

pub(crate) struct ScheduledView {
    pub workflow: ChapterClearWorkflow,
    pub start_from_quest_id: Option<u32>,
    pub story_universal_auto: bool,
    pub pause_on_special_quests: bool,
}

impl Saved {
    fn needs_manual_confirmation(&self) -> bool {
        self.workflow.awaiting_manual_confirmation
            || self.pending_special_quest_id.is_some()
            || self.pending_special_title.is_some()
    }

    fn scheduled_view(&self) -> ScheduledView {
        let mut workflow = self.workflow.clone();
        workflow.awaiting_manual_confirmation = self.needs_manual_confirmation();
        ScheduledView {
            workflow,
            // Older journals persisted only the leading UserStart skips.
            start_from_quest_id: self.start_from_quest_id.or_else(|| {
                let mut rows = self.workflow.quests.iter();
                if rows.next()?.skip_reason != Some(ChapterClearSkipReason::UserStart) {
                    return None;
                }
                rows.find(|q| q.skip_reason != Some(ChapterClearSkipReason::UserStart))
                    .map(|q| q.quest_id)
            }),
            story_universal_auto: self.config.story_universal_auto,
            pause_on_special_quests: self.pause_on_special_quests,
        }
    }

    fn can_yield(&self) -> bool {
        let wf = &self.workflow;
        !self.needs_rotation_verification()
            && !self.needs_manual_confirmation()
            && !wf.paused_in_battle
            && self.rotation_blocked().is_none()
            && match wf.mode {
                ChapterClearMode::StoryPush => {
                    wf.stage == ChapterClearStage::WaitingAp && wf.waiting_ap.is_some()
                }
                _ => {
                    !wf.allow_natural_ap
                        && wf.stage == ChapterClearStage::Paused
                        && wf.paused_by_activity_end
                }
            }
    }
}

impl Control {
    fn find_bound(&self, id: &str) -> Option<&Saved> {
        let current = self.current.as_ref()?;
        if current.workflow.id == id {
            Some(current)
        } else {
            current.suspended.as_deref().filter(|s| s.workflow.id == id)
        }
    }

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
            return Err(CHAPTER_BUSY.into());
        }
        Ok(())
    }

    // Select the inactive peer without altering either journal before the atomic write.
    fn peer_for(
        &self,
        dispatch: &ChapterDispatch,
        push: bool,
    ) -> Result<Option<Box<Saved>>, String> {
        if self.working {
            return Err(CHAPTER_BUSY.into());
        }
        let Some(current) = self.current.as_ref() else {
            return Ok(None);
        };
        let wf = &current.workflow;
        if current.needs_rotation_verification() {
            return Err(CHAPTER_BUSY.into());
        }
        let suspended_p40 = current
            .suspended
            .as_deref()
            .filter(|old| !push && old.workflow.mode != ChapterClearMode::StoryPush);
        if let Some(old) = suspended_p40 {
            if dispatch.own_id.as_ref() != Some(&old.workflow.id)
                || old.serial != dispatch.serial
                || old.workflow.allow_natural_ap
                || old.needs_rotation_verification()
                || old.needs_manual_confirmation()
            {
                return Err(CHAPTER_BUSY.into());
            }
        }
        if matches!(
            wf.stage,
            ChapterClearStage::Completed | ChapterClearStage::Stopped
        ) {
            if suspended_p40.is_some() && wf.mode == ChapterClearMode::StoryPush {
                // P25 may already have released its scheduler ID on completion.
                let mut peer = current.clone();
                peer.suspended = None;
                return Ok(Some(Box::new(peer)));
            }
            return Ok(current
                .suspended
                .clone()
                .filter(|s| (s.workflow.mode == ChapterClearMode::StoryPush) != push));
        }
        if current.serial != dispatch.serial {
            return Err(CHAPTER_BUSY.into());
        }
        if (wf.mode == ChapterClearMode::StoryPush) == push {
            if dispatch.own_id.as_ref() != Some(&wf.id) {
                return Err(CHAPTER_BUSY.into());
            }
            return Ok(current.suspended.clone());
        }
        if dispatch.peer_id.as_ref() != Some(&wf.id) || !current.can_yield() {
            return Err(CHAPTER_BUSY.into());
        }
        let mut peer = current.clone();
        peer.suspended = None;
        Ok(Some(Box::new(peer)))
    }

    #[cfg(test)]
    fn begin_new(&mut self, saved: Saved, file: &std::path::Path) -> Result<u64, String> {
        self.begin_bound(saved, file, None, false)
    }

    fn begin_bound(
        &mut self,
        saved: Saved,
        file: &std::path::Path,
        dispatch: Option<&ChapterDispatch>,
        resuming: bool,
    ) -> Result<u64, String> {
        let story_device = dispatch
            .filter(|_| saved.workflow.mode == ChapterClearMode::StoryPush)
            .map(ChapterDispatch::device)
            .transpose()?;
        self.begin_on_device(saved, file, dispatch, resuming, story_device)
    }

    fn begin_manual_story(
        &mut self,
        saved: Saved,
        file: &std::path::Path,
        revision: u64,
        settings: &Mutex<AdbDeviceSettings>,
    ) -> Result<u64, String> {
        let device = StoryDevice::manual(&saved, revision, &settings.lock_or_recover())?;
        self.begin_on_device(saved, file, None, false, Some(device))
    }

    fn begin_on_device(
        &mut self,
        mut saved: Saved,
        file: &std::path::Path,
        dispatch: Option<&ChapterDispatch>,
        resuming: bool,
        story_device: Option<StoryDevice>,
    ) -> Result<u64, String> {
        if let Some(dispatch) = dispatch {
            let push = saved.workflow.mode == ChapterClearMode::StoryPush;
            saved.workflow.allow_apple_recovery = false;
            saved.config.story_push_allow_apple_recovery = false;
            saved.suspended = self.peer_for(dispatch, push)?;
            if !resuming {
                if let Some(old) = dispatch
                    .own_id
                    .as_deref()
                    .and_then(|id| self.find_bound(id))
                {
                    let finished = matches!(
                        old.workflow.stage,
                        ChapterClearStage::Completed | ChapterClearStage::Stopped
                    );
                    if (old.workflow.mode == ChapterClearMode::StoryPush) != push
                        || old.needs_rotation_verification()
                        || old.needs_manual_confirmation()
                        || !(finished || (old.can_yield() && old.serial == saved.serial))
                    {
                        return Err(CHAPTER_BUSY.into());
                    }
                }
            }
            if dispatch.cancel.load(Ordering::Acquire) {
                return Err("调度已停止".into());
            }
        } else {
            self.ensure_replaceable()?;
            saved.suspended = self.current.as_ref().and_then(|s| s.suspended.clone());
        }
        write_json_atomic(file, &Some(&saved), "章节首通流程")?;
        self.retreat_authorization = None;
        self.story_device = story_device;
        self.story_navigation = None;
        self.child_stopped_manually = false;
        self.scheduler_binding = dispatch.map(|d| (saved.workflow.id.clone(), d.cancel.clone()));
        self.current = Some(saved);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.working = true;
        self.battle = None;
        self.generation += 1;
        Ok(self.generation)
    }

    fn save_waiting(&mut self, saved: Saved, file: &std::path::Path) -> Result<(), String> {
        let mut current = self.current.clone().ok_or(CHAPTER_BUSY)?;
        if saved.workflow.id == current.workflow.id {
            current = saved;
        } else if current
            .suspended
            .as_ref()
            .is_some_and(|s| s.workflow.id == saved.workflow.id)
        {
            current.suspended = Some(Box::new(saved));
        } else {
            return Err(CHAPTER_BUSY.into());
        }
        write_json_atomic(file, &Some(&current), "章节首通流程")?;
        self.current = Some(current);
        Ok(())
    }

    fn bound_scheduler(&self) -> Option<&Arc<AtomicBool>> {
        let (id, owner) = self.scheduler_binding.as_ref()?;
        (self.working && self.current.as_ref().is_some_and(|s| &s.workflow.id == id))
            .then_some(owner)
    }

    fn cancel_bound(&mut self, scheduler: &Arc<AtomicBool>) -> bool {
        if !self
            .bound_scheduler()
            .is_some_and(|owner| Arc::ptr_eq(owner, scheduler))
        {
            return false;
        }
        self.cancel.store(true, Ordering::Release);
        if let Some(run) = &self.battle {
            run.cancel.store(true, Ordering::Release);
        }
        true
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
        let waiting = self.recheck.as_ref().filter(|_| workflow.stage == ChapterClearStage::Paused);
        if let Some(notice) = waiting.and_then(recheck::Recheck::notice) {
            workflow.message += &notice;
        }
        Some(workflow)
    }

    fn bind_story_navigation(
        &mut self,
        external: &Arc<AtomicBool>,
        lease: &crate::device_operation::OperationCancellation,
        settings: &Mutex<AdbDeviceSettings>,
    ) -> Result<(), String> {
        if self.working && Arc::ptr_eq(external, &self.cancel) {
            if let Some(expected) = &self.story_device {
                expected.check(&settings.lock_or_recover(), lease.device().as_deref())?;
                self.story_navigation = Some(lease.clone());
            }
        }
        Ok(())
    }

    /// Only while an apple may be eaten. Selecting another device cancels it.
    fn bind_refill_device(&mut self, generation: u64, device: Option<StoryDevice>) {
        if self.generation == generation {
            self.story_device = device;
        }
    }

    fn cancel_changed_story_device(&self, settings: &Mutex<AdbDeviceSettings>) -> bool {
        let Some(expected) = self.story_device.as_ref().filter(|_| self.working) else {
            return false;
        };
        let serial = self.current.as_ref().and_then(|s| s.serial.as_deref());
        if expected.check(&settings.lock_or_recover(), serial).is_ok() {
            return false;
        }
        self.cancel.store(true, Ordering::Release);
        // Map and reward screens also check the menu lease directly. Signal
        // this worker's lease synchronously instead of waiting for the poller.
        if let Some(menu) = &self.story_navigation {
            menu.cancel();
        }
        if let Some(run) = &self.battle {
            run.cancel.store(true, Ordering::Release);
        }
        true
    }

    fn live_view(&mut self, app: &crate::ProfileApp) -> Option<ChapterClearWorkflow> {
        self.refresh_authorization(app);
        self.view()
    }
}

// The battle future owns the binding. A weak reference cannot remain
// actionable when that future finishes or a workflow is relaunched.
struct StoryBattleStop {
    id: String,
    workflow: Arc<AtomicBool>,
    run: Arc<AtomicBool>,
}

impl StoryBattleStop {
    fn cancel(&self) {
        self.run.store(true, Ordering::Release);
        self.workflow.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(crate) struct ChapterClearWorkflowStore(
    Mutex<Control>,
    // Serialize device selection with the synchronous launch of a bound story battle.
    Mutex<()>,
    Mutex<std::sync::Weak<StoryBattleStop>>,
);
impl ChapterClearWorkflowStore {
    fn bind_battle(
        &self,
        id: &str,
        generation: u64,
        run: Arc<BattleRunHandle>,
    ) -> Option<Arc<StoryBattleStop>> {
        let mut state = self.0.lock_or_recover();
        if state.generation != generation
            || !state.current.as_ref().is_some_and(|s| s.workflow.id == id)
            || state.cancel.load(Ordering::Acquire)
        {
            run.cancel.store(true, Ordering::Release);
            return None;
        }
        let binding = Arc::new(StoryBattleStop {
            id: id.into(),
            workflow: state.cancel.clone(),
            run: run.cancel.clone(),
        });
        *self.2.lock_or_recover() = Arc::downgrade(&binding);
        state.battle = Some(run);
        Some(binding)
    }

    pub(crate) fn select_device(
        &self,
        app: &crate::ProfileApp,
        select: impl FnOnce() -> Result<bool, String>,
    ) -> Result<bool, String> {
        let _handoff = self.1.lock_or_recover();
        let changed = select()?;
        // Even a manual re-selection of the same serial advances the revision.
        let mut state = self.0.lock_or_recover();
        if state.cancel_changed_story_device(&app.state::<Mutex<AdbDeviceSettings>>()) {
            if let Some(saved) = state.current.as_mut().filter(|s| s.workflow.stage.active()) {
                workflow::pause(saved, DEVICE_CHANGED.into());
                if let Err(error) = write_json_atomic(&path(app), &Some(&saved), "章节首通流程")
                {
                    eprintln!("[chapter] 设备切换后保存暂停状态失败：{error}");
                }
                let _ = app.emit("cn-chapter-clear-workflow", &saved.workflow);
            }
        }
        Ok(changed)
    }

    pub(super) fn check_story_lease(
        &self,
        app: &crate::ProfileApp,
        external: &Arc<AtomicBool>,
        lease: &crate::device_operation::OperationCancellation,
    ) -> Result<(), String> {
        self.0.lock_or_recover().bind_story_navigation(
            external,
            lease,
            &app.state::<Mutex<AdbDeviceSettings>>(),
        )
    }

    pub(crate) fn stopped_manually(&self, id: &str, scheduler: &Arc<AtomicBool>) -> bool {
        let state = self.0.lock_or_recover();
        if state.working || !state.scheduler_binding.as_ref().is_some_and(|(bound, owner)| {
            bound == id && Arc::ptr_eq(owner, scheduler)
        }) {
            return false;
        }
        let Some(saved) = state.current.as_ref().filter(|s| s.workflow.id == id) else {
            return false;
        };
        // The dock can stop a chapter before a battle exists. A device change
        // cancels the same handles but leaves a safety pause, never Stopped.
        if state.cancel.load(Ordering::Acquire) {
            saved.workflow.stage == ChapterClearStage::Stopped
        } else {
            state.child_stopped_manually
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        let state = self.0.lock_or_recover();
        state.working
            || state
                .current
                .as_ref()
                .is_some_and(|w| w.workflow.stage.active())
    }
}

fn journal_path(root: &std::path::Path) -> PathBuf {
    root.join("chapter-clear-workflow.json")
}

fn path(app: &crate::ProfileApp) -> PathBuf {
    journal_path(&crate::paths::profile_data_dir(app))
}

/// The battle that was entered last is recorded beside the journal.
fn attempt_path(journal: &std::path::Path) -> PathBuf {
    journal.with_file_name("chapter-clear-attempt.json")
}

/// What a diagnostic export says about the chapter. The journal is read as plain
/// JSON, so one this version cannot load is still exported.
pub(crate) fn diagnostic_snapshot(
    root: &std::path::Path,
    settings: &serde_json::Value,
    read: impl Fn(&std::path::Path) -> serde_json::Value,
) -> serde_json::Value {
    use serde_json::{json, Value};
    let chapter = read(&journal_path(root));
    let snapshot = |saved: &Value| {
        let wf = &saved["workflow"];
        if wf.is_null() {
            return Value::Null;
        }
        let current = wf["quests"]
            .as_array()
            .and_then(|quests| quests.iter().find(|q| q["questId"] == wf["currentQuestId"]))
            .unwrap_or(&Value::Null);
        let pod = saved["serial"]
            .as_str()
            .or_else(|| settings["selectedAdbSerial"].as_str())
            .and_then(|serial| settings["stormPods"].get(serial))
            .unwrap_or(&Value::Null);
        json!({
            "mode": wf["mode"].as_str().unwrap_or("free"),
            "apPolicy": wf.get("apPolicy").cloned().unwrap_or_else(|| json!({"kind": "zeroOnly"})),
            "waitingAp": wf["waitingAp"],
            "chapterId": wf["chapterId"],
            "currentQuestId": wf["currentQuestId"],
            "currentQuestTitle": current["title"],
            "catalogAp": current["catalogAp"],
            "observedPhaseAp": saved["storyPhaseAp"],
            "stormPodUnlock": pod["state"].as_str().unwrap_or("unknown"),
            "stormPodSource": pod["source"],
        })
    };
    json!({
        "chapterDiagnostics": snapshot(&chapter),
        "waitingStoryDiagnostics": snapshot(&chapter["waitingStory"]),
        "chapterClear": chapter,
    })
}

// Read only the active journal and its rotation receipt, without recovery or
// loading Control. An unverified receipt takes precedence over a stale summary.
pub(super) fn read_dock_history(
    root: &std::path::Path,
) -> Result<Option<ChapterClearWorkflow>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Journal {
        workflow: ChapterClearWorkflow,
        bond_rotation: Option<ChapterRotationState>,
    }
    let saved =
        read_json_or_default::<Option<Journal>>(&journal_path(root), "章节首通流程")?;
    Ok(saved
        .filter(|s| {
            !s.bond_rotation
                .as_ref()
                .is_some_and(ChapterRotationState::unverified)
        })
        .map(|s| s.workflow))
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
    let Ok(Some(saved)) =
        read_json_or_default::<Option<Saved>>(&journal_path(root), "章节首通流程")
    else {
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
    load_at(&path(app), state)
}

/// The app may have closed between a swap and saving it to the team. Settle that
/// before the teams are shown: once the player can edit them, putting the old
/// servant back would look like a swap that was never saved.
pub(crate) fn settle_saved_swaps(app: &crate::ProfileApp) {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    if let Err(error) = settle_at_start(app, &mut state) {
        // The chapter page reports an unreadable workflow by itself.
        eprintln!("[rotation] 启动时未能核对推图换人：{error}");
    }
}

fn settle_at_start(app: &crate::ProfileApp, state: &mut Control) -> Result<(), String> {
    // Another page may have read the workflow already. Only a running one
    // settles its swaps itself.
    if state.working {
        return Ok(());
    }
    load(app, state)?;
    if state
        .current
        .as_mut()
        .and_then(|saved| saved.bond_rotation.as_mut())
        .is_some_and(|rotation| rotation.settle(app))
    {
        write_json_atomic(&path(app), &state.current, "章节首通流程")?;
    }
    Ok(())
}

fn load_at(file: &std::path::Path, state: &mut Control) -> Result<(), String> {
    if !state.loaded {
        state.current = read_json_or_default(file, "章节首通流程")?;
        if let Some(saved) = state.current.as_mut() {
            let changed = interrupted(saved);
            sync_workflow_flags(saved);
            if changed {
                write_json_atomic(file, &state.current, "章节首通流程")?;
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
    project_id: String,
    chapter_id: u32,
    allow_natural_ap: Option<bool>,
    allow_apple_recovery: Option<bool>,
    use_teapot: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = RunConfig::from_project(&saved_project(&app, &project_id)?);
    config.use_teapot = use_teapot == Some(true);
    config.story_push_allow_apple_recovery =
        allow_natural_ap == Some(true) && allow_apple_recovery == Some(true);
    begin_chapter_clear(app, cache, config, chapter_id, allow_natural_ap, None).await
}

pub(crate) async fn begin_chapter_clear(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    config: RunConfig,
    chapter_id: u32,
    allow_natural_ap: Option<bool>,
    dispatch: Option<&ChapterDispatch>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = config;
    prepare_story_apples(&mut config, dispatch.is_some())?;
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
    // A scheduled run never spends teapots, whatever its team is set to.
    saved.workflow.use_teapot = dispatch.is_none() && saved.config.use_teapot;
    saved.workflow.allow_apple_recovery = saved.config.story_push_allow_apple_recovery;
    preflight_free_queue(&app, &cache, &mut saved).await;
    let workflow = saved.workflow.clone();
    let generation = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if let Some(dispatch) = dispatch {
            dispatch.check(&app, &saved)?;
        }
        state.begin_bound(saved, &path(&app), dispatch, false)?
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}

#[tauri::command]
pub(crate) async fn start_cn_chapter_clear_queue_workflow(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    project_id: String,
    chapter_ids: Vec<u32>,
    ignore_ledger: Option<bool>,
    allow_natural_ap: Option<bool>,
    allow_apple_recovery: Option<bool>,
    use_teapot: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = RunConfig::from_project(&saved_project(&app, &project_id)?);
    config.use_teapot = use_teapot == Some(true);
    config.story_push_allow_apple_recovery =
        allow_natural_ap == Some(true) && allow_apple_recovery == Some(true);
    begin_chapter_clear_queue(
        app,
        cache,
        config,
        chapter_ids,
        ignore_ledger,
        allow_natural_ap,
        None,
    )
    .await
}

pub(crate) async fn begin_chapter_clear_queue(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    config: RunConfig,
    chapter_ids: Vec<u32>,
    ignore_ledger: Option<bool>,
    allow_natural_ap: Option<bool>,
    dispatch: Option<&ChapterDispatch>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = config;
    prepare_story_apples(&mut config, dispatch.is_some())?;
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
    // A scheduled run never spends teapots, whatever its team is set to.
    saved.workflow.use_teapot = dispatch.is_none() && saved.config.use_teapot;
    saved.workflow.allow_apple_recovery = saved.config.story_push_allow_apple_recovery;
    preflight_free_queue(&app, &cache, &mut saved).await;
    let workflow = saved.workflow.clone();
    let generation = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if let Some(dispatch) = dispatch {
            dispatch.check(&app, &saved)?;
        }
        state.begin_bound(saved, &path(&app), dispatch, false)?
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}

#[tauri::command]
pub(crate) fn retry_skipped_cn_chapter_clear_workflow(
    app: crate::ProfileApp,
    workflow_id: String,
    allow_natural_ap: bool,
    allow_apple_recovery: bool,
    use_teapot: bool,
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
        saved.choose_retry_spending(allow_natural_ap, allow_apple_recovery, use_teapot);
        saved.begin_skipped_retry()?;
        saved.sync_project_config(&app, true)?;
        refresh_counts(&mut saved.workflow);
        sync_workflow_flags(&mut saved);
        write_json_atomic(&path(&app), &Some(&saved), "章节首通流程")?;
        let workflow = saved.workflow.clone();
        state.retreat_authorization = None;
        state.current = Some(saved);
        state.scheduler_binding = None;
        state.story_device = None;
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
    project_id: String,
    chapter_id: Option<u32>,
    chapter_name: Option<String>,
    pause_on_special_quests: Option<bool>,
    allow_natural_ap: Option<bool>,
    allow_apple_recovery: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = RunConfig::from_project(&saved_project(&app, &project_id)?);
    config.story_push_allow_apple_recovery =
        allow_natural_ap == Some(true) && allow_apple_recovery == Some(true);
    begin_story_list(
        app,
        config,
        chapter_id,
        chapter_name,
        pause_on_special_quests,
        allow_natural_ap == Some(true),
        None,
    )
    .await
}

fn begin_story_worker(
    app: &crate::ProfileApp,
    saved: Saved,
    dispatch: Option<&ChapterDispatch>,
    revision: u64,
) -> Result<u64, String> {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    load(app, &mut state)?;
    if let Some(dispatch) = dispatch {
        dispatch.check(app, &saved)?;
        state.begin_bound(saved, &path(app), Some(dispatch), false)
    } else {
        state.begin_manual_story(
            saved,
            &path(app),
            revision,
            &app.state::<Mutex<AdbDeviceSettings>>(),
        )
    }
}

pub(crate) async fn begin_story_list(
    app: crate::ProfileApp,
    config: RunConfig,
    chapter_id: Option<u32>,
    chapter_name: Option<String>,
    pause_on_special_quests: Option<bool>,
    spend_ap: bool,
    dispatch: Option<&ChapterDispatch>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = config;
    prepare_story_apples(&mut config, dispatch.is_some())?;
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("主线物语剧情推进仅支持国服".into());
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
    let revision = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selection_revision;
    let label = chapter_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "当前主线物语剧情列表".into());
    let mut saved = new_story_list_saved(config, chapter_id.unwrap_or(0), label, serial);
    saved.pause_on_special_quests = pause_on_special_quests.unwrap_or(false);
    saved.choose_interlude_spending(spend_ap);
    let workflow = saved.workflow.clone();
    let generation = begin_story_worker(&app, saved, dispatch, revision)?;
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}

#[tauri::command]
pub(crate) async fn start_cn_story_chapter_workflow(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    project_id: String,
    chapter_id: u32,
    start_from_quest_id: Option<u32>,
    quest_team_overrides: Option<BTreeMap<u32, String>>,
    queued_chapter_ids: Option<Vec<u32>>,
    pause_on_special_quests: Option<bool>,
    allow_natural_ap: Option<bool>,
    allow_apple_recovery: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = RunConfig::from_project(&saved_project(&app, &project_id)?);
    config.story_push_allow_apple_recovery =
        allow_natural_ap == Some(true) && allow_apple_recovery == Some(true);
    begin_story_chapter(
        app,
        cache,
        config,
        chapter_id,
        start_from_quest_id,
        Some(StoryChapterOptions {
            overrides: quest_team_overrides.unwrap_or_default(),
            queued_chapter_ids: queued_chapter_ids.unwrap_or_default(),
            pause_on_special_quests: pause_on_special_quests.unwrap_or(false),
        }),
        allow_natural_ap == Some(true),
        None,
    )
    .await
}

#[derive(Default)]
pub(crate) struct StoryChapterOptions {
    overrides: BTreeMap<u32, String>,
    queued_chapter_ids: Vec<u32>,
    pause_on_special_quests: bool,
}

fn ordered_story_chapters(
    first: u32,
    requested: Vec<u32>,
    catalog: impl Iterator<Item = u32>,
) -> Result<Vec<u32>, String> {
    let mut pending: std::collections::BTreeSet<_> = requested.into_iter().collect();
    pending.remove(&first);
    let ordered = catalog.filter(|id| pending.remove(id)).collect();
    if let Some(id) = pending.first() {
        return Err(format!("未找到主线物语章节 {id}，请刷新目录"));
    }
    Ok(ordered)
}

pub(crate) async fn begin_story_chapter(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    config: RunConfig,
    chapter_id: u32,
    start_from_quest_id: Option<u32>,
    options: Option<StoryChapterOptions>,
    spend_ap: bool,
    dispatch: Option<&ChapterDispatch>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = config;
    prepare_story_apples(&mut config, dispatch.is_some())?;
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("主线物语全自动章节推进仅支持国服".into());
    }
    let StoryChapterOptions {
        overrides,
        queued_chapter_ids,
        pause_on_special_quests,
    } = options.unwrap_or_default();
    let team_names = validate_story_teams(&app, &config, &overrides)?;
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let plan = load_cn_main_interlude_plan(&app, &cache, chapter_id).await?;
    let mut queued = Vec::new();
    if !queued_chapter_ids.is_empty() {
        let catalog = list_cn_main_interludes(app.clone(), cache.clone(), None).await?;
        let ids = ordered_story_chapters(
            chapter_id,
            queued_chapter_ids,
            catalog.chapters.iter().map(|chapter| chapter.id),
        )?;
        for id in ids {
            queued.push(load_cn_main_interlude_plan(&app, &cache, id).await?);
        }
    }
    let mut saved = new_story_chapter_saved(
        config,
        plan,
        start_from_quest_id,
        None,
        overrides,
        &team_names,
    )?;
    saved.queue_story_chapters(queued, &team_names)?;
    saved.pause_on_special_quests = pause_on_special_quests;
    saved.choose_interlude_spending(spend_ap);
    saved.serial = Some(
        crate::commands::adb::resolve_effective_adb_serial(&app)
            .await
            .ok_or("未确定目标 ADB 设备（可能未连接或存在多台未选定设备），请先在右上角选择设备后再开始")?,
    );
    let revision = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selection_revision;
    let workflow = saved.workflow.clone();
    let generation = begin_story_worker(&app, saved, dispatch, revision)?;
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

/// How the main story is pushed when nobody chose. The scheduled task starts from
/// the same two.
pub(crate) const STORY_PUSH_UNIVERSAL_AUTO: bool = false;
pub(crate) const STORY_PUSH_PAUSES_ON_SPECIAL: bool = true;

#[tauri::command]
pub(crate) async fn start_cn_main_story_push_workflow(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    project_id: String,
    chapter_id: u32,
    start_from_quest_id: Option<u32>,
    quest_team_overrides: Option<BTreeMap<u32, String>>,
    pause_on_special_quests: Option<bool>,
    story_universal_auto: Option<bool>,
    allow_apple_recovery: Option<bool>,
) -> Result<ChapterClearWorkflow, String> {
    let mut config = RunConfig::from_project(&saved_project(&app, &project_id)?);
    config.story_push_allow_apple_recovery = allow_apple_recovery.unwrap_or(false);
    config.story_universal_auto = story_universal_auto.unwrap_or(STORY_PUSH_UNIVERSAL_AUTO);
    start_story_push(
        app,
        cache,
        config,
        chapter_id,
        start_from_quest_id,
        quest_team_overrides.unwrap_or_default(),
        pause_on_special_quests,
        None,
        None,
    )
    .await
}

fn prepare_story_apples(config: &mut RunConfig, scheduled: bool) -> Result<(), String> {
    if scheduled || config.scheduler_zero_spend {
        config.story_push_allow_apple_recovery = false;
    }
    if config.story_push_allow_apple_recovery {
        config.ap_recovery_items =
            crate::runner::apple_only_recovery_items(&config.ap_recovery_items);
        if config.ap_recovery_items.is_empty() {
            return Err("已开启自动吃苹果，但当前队伍未配置可用的苹果（金/银/青铜/赤铜）；请先在「编队出击」中为该队伍配置苹果（不会使用圣晶石），或取消勾选自动吃苹果。".into());
        }
    } else {
        config.ap_recovery_items.clear();
    }
    Ok(())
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
    dispatch: Option<&ChapterDispatch>,
) -> Result<ChapterClearWorkflow, String> {
    use crate::commands::quest_guide::{
        validate_story_push_chapter, get_cn_main_story_plan, ChapterClearPlan,
    };
    let mut config = config;
    prepare_story_apples(&mut config, dispatch.is_some() || budget.is_some())?;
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
    let revision = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selection_revision;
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
    let generation = begin_story_worker(&app, saved, dispatch, revision)?;
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow.id.clone(), generation);
    Ok(workflow)
}

impl Saved {
    fn enable_story_push(&mut self, pause_special: Option<bool>, budget: Option<(u32, u32)>) {
        self.workflow.mode = ChapterClearMode::StoryPush;
        self.workflow.allow_apple_recovery = self.config.story_push_allow_apple_recovery
            && !self.config.scheduler_zero_spend
            && budget.is_none();
        self.workflow.allow_natural_ap = true;
        self.workflow.ap_policy = StoryApPolicy::NaturalAp {
            max_ap_per_phase: (self.workflow.chapter_id == 0).then_some(40),
            reserve: budget.map_or(0, |(_, reserve)| reserve),
        };
        self.story_ap_balance = budget.map(|(ap, _)| ap);
        self.workflow.message = "正在核对主线进度与自然体消耗".into();
        self.pause_on_special_quests = pause_special
            .unwrap_or(STORY_PUSH_PAUSES_ON_SPECIAL);
    }
}

#[tauri::command(async)]
pub(crate) fn skip_current_cn_chapter_clear_quest(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<ChapterClearWorkflow, String> {
    resume_by_hand(app, workflow_id, None, ManualAction::Skip)
}

#[tauri::command(async)]
pub(crate) fn skip_current_cn_chapter_clear_chapter(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<ChapterClearWorkflow, String> {
    resume_by_hand(app, workflow_id, None, ManualAction::SkipChapter)
}

#[tauri::command(async)]
pub(crate) fn retreat_and_retry_cn_chapter_clear_quest(
    app: crate::ProfileApp,
    workflow_id: String,
) -> Result<ChapterClearWorkflow, String> {
    resume_by_hand(app, workflow_id, None, ManualAction::Retreat)
}

#[tauri::command(async)]
pub(crate) fn continue_cn_chapter_clear_without_rotation(
    app: crate::ProfileApp,
    workflow_id: String,
    override_project_id: Option<String>,
) -> Result<ChapterClearWorkflow, String> {
    resume_by_hand(
        app,
        workflow_id,
        override_project_id,
        ManualAction::WithoutRotation,
    )
}

#[tauri::command(async)]
pub(crate) fn confirm_unread_ap_once(
    app: crate::ProfileApp,
    workflow_id: String,
    pause_id: String,
    override_project_id: Option<String>,
) -> Result<ChapterClearWorkflow, String> {
    resume_by_hand(
        app,
        workflow_id,
        override_project_id,
        ManualAction::ConfirmUnreadAp(pause_id),
    )
}

enum ManualAction {
    ConfirmUnreadAp(String),
    WithoutRotation,
    Continue,
    Skip,
    SkipChapter,
    Retreat,
}

#[tauri::command(async)]
pub(crate) fn resume_cn_chapter_clear_workflow(
    app: crate::ProfileApp,
    workflow_id: String,
    override_project_id: Option<String>,
) -> Result<ChapterClearWorkflow, String> {
    resume_by_hand(
        app,
        workflow_id,
        override_project_id,
        ManualAction::Continue,
    )
}

/// A click takes over from a pending automatic look and allows three new ones.
fn resume_by_hand(
    app: crate::ProfileApp,
    workflow_id: String,
    override_project_id: Option<String>,
    action: ManualAction,
) -> Result<ChapterClearWorkflow, String> {
    app.state::<ChapterClearWorkflowStore>().0.lock_or_recover().recheck = None;
    resume_manual(app, workflow_id, override_project_id, action, None)
}

fn resume_manual(
    app: crate::ProfileApp,
    workflow_id: String,
    override_project_id: Option<String>,
    action: ManualAction,
    automatic: Option<recheck::Ticket>,
) -> Result<ChapterClearWorkflow, String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    // HUD acquisition takes a device lease. Never hold the journal across it.
    let (generation_before_read, stage_before_read, revision, needs_read) = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if state.working {
            return Err("上一段操作仍在退出，请稍后重试".into());
        }
        let saved = state
            .current
            .as_ref()
            .filter(|s| s.workflow.id == workflow_id)
            .ok_or("章节清理已变化")?;
        (
            state.generation,
            saved.workflow.stage,
            app.state::<Mutex<AdbDeviceSettings>>()
                .lock_or_recover()
                .selection_revision,
            saved.workflow.stage != ChapterClearStage::Completed
                && matches!(saved.workflow.story_policy(), StoryApPolicy::NaturalAp { reserve, .. } if reserve > 0),
        )
    };
    let hud = if needs_read {
        // Keep the synchronous startup caller and run IPC on the async command pool.
        tokio::task::block_in_place(|| {
            tauri::async_runtime::block_on(super::cn_terminal_hud::read_live_terminal_hud(
                app.clone(),
                None,
            ))
        })
        .ok()
    } else {
        None
    };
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
    let (workflow, generation, retreat, confirmed) = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if state.working || state.generation != generation_before_read {
            return Err("上一段操作仍在退出，请稍后重试".into());
        }
        let mut saved = state
            .current
            .clone()
            .filter(|s| s.workflow.id == workflow_id)
            .ok_or("章节清理已变化")?;
        if saved.workflow.stage != stage_before_read {
            return Err("章节清理已变化".into());
        }
        if let Some(ticket) = automatic {
            let device = app
                .state::<Mutex<AdbDeviceSettings>>()
                .lock_or_recover()
                .selection_revision;
            let game = app.state::<DeviceOperationCoordinator>().game_generation();
            ticket.check(&state, &saved, device, game)?;
        }
        // Consume the saved offer in the same journal write that starts this run.
        // The worker alone gets the confirmation. A crash cannot replay it.
        let confirmed = saved.take_unread_ap_pause(match &action {
            ManualAction::ConfirmUnreadAp(id) => Some(id),
            _ => None,
        })?;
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
        let story_device = match saved.workflow.mode {
            ChapterClearMode::Free | ChapterClearMode::FreeQueue => None,
            ChapterClearMode::StoryPush
            | ChapterClearMode::StoryList
            | ChapterClearMode::StoryChapter => {
                let settings = app.state::<Mutex<AdbDeviceSettings>>();
                let settings = settings.lock_or_recover();
                Some(StoryDevice::manual(&saved, revision, &settings)?)
            }
        };
        if let StoryApPolicy::NaturalAp { reserve, .. } = saved.workflow.story_policy() {
            let balance = hud
                .as_ref()
                .filter(|hud| {
                    hud.on_terminal && hud.matches_device(saved.serial.as_deref(), revision)
                })
                .and_then(|hud| hud.ap_current);
            if !saved.recheck_story_balance(balance, reserve, override_project.is_some())? {
                let workflow = saved.workflow.clone();
                state.save_waiting(saved, &path(&app))?;
                drop(state);
                let _ = app.emit("cn-chapter-clear-workflow", &workflow);
                return Ok(workflow);
            }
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
            ManualAction::Continue | ManualAction::ConfirmUnreadAp(_) => None,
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
        let authorized_apples = saved.allows_apples().then(|| {
            (
                saved.config.ap_recovery_items.clone(),
                saved.config.ap_recovery_limits,
            )
        });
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
        }
        // A free quest reloads its team below and keeps the authorization there.
        if let Some((items, limits)) = authorized_apples {
            saved.config.ap_recovery_items = items;
            saved.config.ap_recovery_limits = limits;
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
        saved.workflow.restart_scanning();
        saved.workflow.message = match (action, &override_project) {
            (ManualAction::ConfirmUnreadAp(_), _) => "正在重新核对本关标题、阶段与消耗".into(),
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
        state.scheduler_binding = None;
        state.story_device = story_device;
        state.story_navigation = None;
        state.cancel = Arc::new(AtomicBool::new(false));
        state.working = true;
        state.generation += 1;
        (workflow, state.generation, retreat, confirmed)
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    runtime::launch_manual(app, workflow_id, generation, retreat, confirmed);
    Ok(workflow)
}

/// Scheduler-only resume entrypoint: never auto-confirms pending manual
/// special/high-difficulty pauses and never mutates manual team overrides.
pub(crate) fn resume_cn_chapter_clear_workflow_auto(
    app: crate::ProfileApp,
    workflow_id: String,
    story_budget: Option<(u32, u32, bool, Option<bool>)>,
    dispatch: &ChapterDispatch,
) -> Result<ChapterClearWorkflow, String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    let (workflow, generation) = {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(&app, &mut state)?;
        if state.working || dispatch.own_id.as_ref() != Some(&workflow_id) {
            return Err(CHAPTER_BUSY.into());
        }
        let mut saved = state
            .find_bound(&workflow_id)
            .cloned()
            .ok_or(CHAPTER_BUSY)?;
        dispatch.check(&app, &saved)?;
        if saved.needs_manual_confirmation() {
            return Err("当前章节流程正等待人工确认，调度器不会代为确认".into());
        }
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
            saved.workflow.allow_apple_recovery = false;
            prepare_story_apples(&mut saved.config, true)?;
            if !saved.recheck_story_balance(Some(ap), reserve, false)? {
                let workflow = saved.workflow.clone();
                state.save_waiting(saved, &path(&app))?;
                return Ok(workflow);
            }
            saved.enable_story_push(pause_special, Some((ap, reserve)));
            saved.config.story_universal_auto = universal;
        }
        prepare_auto_resume(&mut saved)?;
        saved.sync_project_config(&app, true)?;
        sync_workflow_flags(&mut saved);
        let workflow = saved.workflow.clone();
        let generation = state.begin_bound(saved, &path(&app), Some(dispatch), true)?;
        (workflow, generation)
    };
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    launch(app, workflow_id, generation);
    Ok(workflow)
}

pub(crate) fn scheduled_view(
    app: &crate::ProfileApp,
    id: Option<&str>,
) -> Result<Option<ScheduledView>, String> {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    load(app, &mut state)?;
    Ok(id
        .and_then(|id| state.find_bound(id))
        .map(Saved::scheduled_view))
}

pub(crate) fn stop_scheduled_chapter(app: &crate::ProfileApp, scheduler: &Arc<AtomicBool>) {
    let store = app.state::<ChapterClearWorkflowStore>();
    let mut state = store.0.lock_or_recover();
    if !state.cancel_bound(scheduler) {
        return;
    }
    let skipped = state
        .battle
        .as_ref()
        .is_some_and(|run| run.team_verification.lock_or_recover().is_skipped());
    if let Some(saved) = state.current.as_mut() {
        if saved.workflow.stage.active() {
            saved.skip_team_verification |= skipped;
            saved.mark_stopped();
            if let Err(error) = write_json_atomic(&path(app), &Some(&saved), "章节首通流程") {
                eprintln!("[scheduler] 停止章节任务后保存失败：{error}");
            }
            let _ = app.emit("cn-chapter-clear-workflow", &saved.workflow);
        }
    }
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
    if workflow_id.is_some()
        && state.current.as_ref().is_some_and(|s| {
            s.workflow.stage == ChapterClearStage::Completed && !s.needs_rotation_verification()
        })
    {
        return Err("章节清理已完成".into());
    }
    if let Err(e) = std::fs::remove_file(attempt_path(file)) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(format!("清除章节临时记录失败：{e}"));
        }
    }
    let waiting = workflow_id
        .and(state.current.as_ref())
        .and_then(|s| s.suspended.as_deref())
        .cloned();
    write_json_atomic(file, &waiting, "章节首通流程")?;
    state.cancel.store(true, Ordering::Relaxed);
    state.generation = state.generation.wrapping_add(1);
    state.retreat_authorization = None;
    state.scheduler_binding = None;
    state.story_device = None;
    state.current = waiting;
    state.battle = None;
    Ok(())
}

pub(crate) fn discard_chapter_task(
    app: &crate::ProfileApp,
    id: Option<&str>,
) -> Result<(), String> {
    let discard = || {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        load(app, &mut state)?;
        discard_saved(&mut state, id, &path(app))?;
        let restored = state.view();
        drop(state);
        let _ = app.emit("cn-chapter-clear-workflow", restored);
        Ok(())
    };
    if id.is_none() {
        crate::scheduler::reset_chapter_tasks(app, discard)
    } else {
        discard()
    }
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
    let workflow = store.stop_workflow(&workflow_id, &path(&app), |state| load(&app, state))?;
    let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    Ok(workflow)
}

impl ChapterClearWorkflowStore {
    pub(super) fn cancel_bound_story_battle(&self) {
        if let Some(target) = self.2.lock_or_recover().upgrade() {
            target.cancel();
        }
    }

    fn stop_workflow(
        &self,
        workflow_id: &str,
        file: &std::path::Path,
        load_state: impl FnOnce(&mut Control) -> Result<(), String>,
    ) -> Result<ChapterClearWorkflow, String> {
        // Signal the active run before waiting for a reservation's final CV
        // check. Never wait for the journal while holding the binding lock.
        let target = self
            .2
            .lock_or_recover()
            .upgrade()
            .filter(|t| t.id == workflow_id);
        if let Some(target) = &target {
            target.cancel();
        }
        let mut state = self.0.lock_or_recover();
        load_state(&mut state)?;
        if target.is_some_and(|t| {
            !Arc::ptr_eq(&state.cancel, &t.workflow)
                || state
                    .battle
                    .as_ref()
                    .is_some_and(|r| !Arc::ptr_eq(&r.cancel, &t.run))
        }) {
            return Err("章节清理已变化".into());
        }
        let mut saved = state
            .current
            .clone()
            .filter(|s| s.workflow.id == workflow_id)
            .ok_or("章节清理已变化")?;
        state.retreat_authorization = None;
        state.cancel.store(true, Ordering::Release);
        if let Some(run) = &state.battle {
            run.cancel.store(true, Ordering::Release);
            // A stopped workflow rejects the battle callback's subsequent read.
            saved.skip_team_verification |= run.team_verification.lock_or_recover().is_skipped();
        }
        saved.mark_stopped();
        write_json_atomic(file, &Some(&saved), "章节首通流程")?;
        let workflow = saved.workflow.clone();
        state.current = Some(saved);
        Ok(workflow)
    }

    fn stop_for_profile(&self, file: &std::path::Path) -> Option<ChapterClearWorkflow> {
        let id = self
            .0
            .lock_or_recover()
            .current
            .as_ref()
            .filter(|s| s.workflow.stage != ChapterClearStage::Completed)
            .map(|s| s.workflow.id.clone())?;
        self.stop_workflow(&id, file, |state| load_at(file, state))
            .ok()
    }
}

pub(super) fn stop_for_profile(app: &crate::ProfileApp) {
    if let Some(workflow) = app
        .state::<ChapterClearWorkflowStore>()
        .stop_for_profile(&path(app))
    {
        let _ = app.emit("cn-chapter-clear-workflow", &workflow);
    }
}
