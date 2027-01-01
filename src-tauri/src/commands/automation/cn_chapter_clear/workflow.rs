//! First-clear eligibility, queue progress and resource-free workflow decisions.
use super::{
    is_special_story_quest_entry, ChapterClearChapterSummary, ChapterClearMode,
    ChapterClearQuestProgress, ChapterClearQuestStatus, ChapterClearSkipReason, ChapterClearStage,
    ChapterClearWorkflow, RetryResumeSnapshot, Saved, SPECIAL_QUEST_PAUSE_TOKEN,
};
use crate::commands::automation::cn_chapter::{CardEntry, ChapterQuestObservation, NavError};
use crate::commands::quest_guide::{ChapterClearPlan, MainInterludePlan, MainInterludeRouteMode};
use crate::runner::RunConfig;
use std::collections::{BTreeMap, HashSet};

const CONSECUTIVE_NOT_ZERO_AP_LIMIT: u32 = 3;

mod plans;
mod progress;
mod queue;
mod refill;

pub(super) use plans::*;
pub(super) use progress::*;
pub(super) use queue::drive;
#[cfg(test)]
pub(crate) use queue::ONE_TIME_QUESTS;

pub(super) fn single_battle_config(config: &RunConfig) -> RunConfig {
    let mut config = config.clone();
    config.max_mission_runs = Some(1);
    config.repeat_mission = false;
    config.ap_recovery_items.clear();
    config.use_teapot = false;
    config.use_storm_pod = false;
    config.activity_quest = None;
    config.storm_pod_restock = None;
    config.bond_rotation = None;
    config.auto_dreamfire = None;
    config.maintenance_id = None;
    config.rank_up_quest = None;
    config.interlude = None;
    config.chapter_clear = true;
    config.story_clear = false;
    config.story_push_allow_apple_recovery = false;
    config.story_recovery_only = false;
    config.story_apple_attempts = 0;
    config.story_support_only = false;
    config.story_universal_auto = false;
    config.story_free_prebattle_support = false;
    // Unattended multi-battle chapter clearing must retry once if a Wave-1
    // intro settle frame or transient emulator touch drops a skill tap.
    config.verify_skill_activation = true;
    config
}

pub(super) fn single_story_battle_config(config: &RunConfig, support_only: bool) -> RunConfig {
    let universal = config.story_universal_auto && !support_only;
    let base = config;
    let mut config = single_battle_config(base);
    if base.story_push_allow_apple_recovery && !base.scheduler_zero_spend {
        config.story_push_allow_apple_recovery = true;
        config.ap_recovery_items =
            crate::runner::apple_only_recovery_items(&base.ap_recovery_items);
    }
    config.story_universal_auto = universal;
    config.story_clear = true;
    config.story_support_only = support_only;
    if support_only {
        config.party_order = None;
        config.servant_selections.clear();
        config.mystic_code_id = None;
        config.support_class_filter = None;
        config.support_servant_name = None;
        config.support_servant_id = None;
        config.support_servant_variant_key = None;
        config.support_craft_essence_id = None;
        config.support_craft_essence_ids.clear();
        config.support_grand_mode = false;
        config.support_grand_craft_essence_ids = Default::default();
        config.support_grand_craft_essence_id_lists = Default::default();
        config.support_servant_level_min = None;
        config.support_noble_phantasm_level_min = None;
        config.support_star_map_score_min = None;
        config.support_grand_star_map_score_min = None;
        config.support_skill_level_mins = Default::default();
        config.support_append_skill_level_mins = Default::default();
        config.grand_servants.clear();
        config.prefer_higher_critical_chance = false;
    }
    config
}
pub(super) fn remaining(observation: &ChapterQuestObservation) -> Option<u32> {
    observation
        .progress
        .zip(observation.total)
        .and_then(|(progress, total)| (progress <= total).then_some(total - progress))
}
pub(super) fn eligible(
    observation: &ChapterQuestObservation,
    allow_natural_ap: bool,
) -> Result<(), String> {
    if observation.ap.is_none() || (!allow_natural_ap && observation.ap != Some(0)) {
        return Err(match observation.ap {
            Some(ap) => format!("此关当前消耗 {ap} AP，已暂停。要打这类关卡，请重新开始并勾选「照常消耗体力」"),
            None => "未读清当前 AP，请核对后重试".into(),
        });
    }
    if observation.reward_claimed != Some(false) || observation.first_clear_crystal != Some(true) {
        return Err("未确认尚未领取的圣晶石首通奖励，请核对后重试".into());
    }
    if remaining(observation).is_none_or(|n| n == 0) {
        return Err("未读清剩余首通阶段，请核对后重试".into());
    }
    Ok(())
}
pub(super) fn pause(saved: &mut Saved, message: String) {
    saved.note_read_failure(&message);
    saved.workflow.unread_ap_pause = None;
    saved.workflow.stage = ChapterClearStage::Paused;
    saved.workflow.message = message.clone();
    if let Some(row) = saved
        .workflow
        .quests
        .iter_mut()
        .find(|q| Some(q.quest_id) == saved.workflow.current_quest_id)
    {
        row.status = ChapterClearQuestStatus::Paused;
        row.message = message;
    }
    refresh_counts(&mut saved.workflow);
    sync_workflow_flags(saved);
}
#[derive(Clone)]
pub(super) struct BattleOutcome {
    pub(super) ap_recovery_usage: crate::runner::BattleRunApRecoveryUsage,
    pub(super) story_ap_recovery: Option<crate::runner::StoryApRecoveryOutcome>,
    pub(super) bond_observations: Vec<crate::runner::BondLevelUpObservation>,
    pub(super) team_verification_skipped: bool,
    pub(super) attempt_id: String,
    pub(super) finished: bool,
    pub(super) returned_to_map: bool,
    pub(super) reached_settlement: bool,
    pub(super) completed: u32,
    pub(super) cancelled: bool,
    pub(super) stop_after: bool,
    pub(super) error_message: Option<String>,
}
impl BattleOutcome {
    pub(super) fn failed_before_settlement(&self) -> bool {
        !self.finished && self.completed == 0 && !self.reached_settlement
    }
}

pub(super) fn account_battle(saved: &mut Saved, outcome: &BattleOutcome) -> bool {
    if saved.attempt_id.as_ref() != Some(&outcome.attempt_id)
        || saved.attempt_id == saved.counted_attempt
    {
        return false;
    }
    saved.awaiting_verification =
        !outcome.failed_before_settlement() || !saved.pending_bond_observations.is_empty();
    if saved.awaiting_verification
        && matches!(
            saved.workflow.mode,
            ChapterClearMode::Free | ChapterClearMode::FreeQueue
        )
    {
        for observation in &outcome.bond_observations {
            if !saved.pending_bond_observations.contains(observation) {
                saved.pending_bond_observations.push(observation.clone());
            }
        }
    }
    if outcome.completed > 0 {
        count_verified_attempt(saved);
    }
    outcome.finished && outcome.completed == 1 && !outcome.cancelled
}

// A result-page failure can precede the runner's counter. Confirm the same
// attempt once the live card proves advancement, including after a restart.
fn count_verified_attempt(saved: &mut Saved) {
    if !saved.awaiting_verification
        || saved.attempt_id.is_none()
        || saved.attempt_id == saved.counted_attempt
    {
        return;
    }
    saved.counted_attempt = saved.attempt_id.clone();
    saved.workflow.battle_runs += 1;
    if let Some(q) = saved
        .workflow
        .quests
        .iter_mut()
        .find(|q| Some(q.quest_id) == saved.workflow.current_quest_id)
    {
        q.completed_runs += 1;
    }
}

/// The chapter observation and the pending attempt must describe the same
/// uncounted authorized phase. A serialized pause is not a resume capability.
pub(super) fn attempt_identity(
    saved: &Saved,
    selection_revision: u64,
) -> Option<crate::runner::checkpoint::AttemptIdentity> {
    let workflow = &saved.workflow;
    let prior = saved.prior.as_ref()?;
    let quest = workflow.current_quest_id?;
    let serial = saved.serial.as_ref().filter(|s| !s.is_empty())?;
    let attempt = saved.attempt_id.as_ref().filter(|s| !s.is_empty())?;
    if !matches!(
        workflow.mode,
        ChapterClearMode::Free | ChapterClearMode::FreeQueue
    ) || saved.attempt_id == saved.counted_attempt
        || prior.quest_id != quest
        || workflow.id.is_empty()
        || saved.config.project_id.is_empty()
        || workflow.project_id != saved.config.project_id
        || eligible(prior, workflow.allow_natural_ap).is_err()
        || !workflow
            .quests
            .iter()
            .any(|q| q.quest_id == quest && !q.status.done())
    {
        return None;
    }
    Some(crate::runner::checkpoint::AttemptIdentity {
        workflow: workflow.id.clone(),
        attempt: attempt.clone(),
        quest,
        serial: serial.clone(),
        project: saved.config.project_id.clone(),
        selection_revision,
        progress: prior.progress?,
        total: prior.total?,
    })
}

pub(super) trait Port {
    fn read(&self) -> Result<Saved, String>;
    fn save(&mut self, saved: Saved) -> Result<(), String>;
    fn record_claimed(&mut self, _quest_id: u32) {}
    fn release_navigation(&mut self) {}
    async fn in_battle(&mut self) -> Result<bool, String> {
        Ok(false)
    }
    async fn confirm_resume(&mut self, _saved: &Saved) -> Result<bool, String> {
        Ok(false)
    }
    async fn probe(
        &mut self,
        quest_id: u32,
        settle: bool,
    ) -> Result<ChapterQuestObservation, NavError>;
    async fn enter(
        &mut self,
        quest_id: u32,
        expected_ap: u32,
    ) -> Result<(ChapterQuestObservation, CardEntry), String>;
    /// Gives the quest list time to show the battle that was just won.
    async fn wait_for_card(&mut self) {}
    /// Eats at most one apple from the AP dialog left open by `enter`.
    async fn refill(&mut self, _config: RunConfig) -> Result<BattleOutcome, String> {
        Err("当前流程不支持自动吃苹果".into())
    }
    async fn after_refill(
        &mut self,
        _view: &ChapterQuestObservation,
        _ap: u32,
    ) -> Result<Option<CardEntry>, String> {
        Ok(None)
    }
    async fn dismiss_ap_prompt(&mut self) -> Result<(), String> {
        Ok(())
    }
    async fn battle(&mut self, config: RunConfig, attempt: String)
        -> Result<BattleOutcome, String>;
}
