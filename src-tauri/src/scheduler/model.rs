//! Persistent data models and safety invariants for the FGO-Alas task scheduler.

use crate::screen::TerminalHudReading;
use serde::{Deserialize, Serialize};

pub const SECONDS_PER_AP: i64 = 300;
pub const HUD_FRESHNESS_SECS: i64 = 600;
pub const MAX_LOG_ENTRIES: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SchedulerPhase {
    #[default]
    Stopped,
    Running,
    Sleeping,
    Paused,
    CircuitBroken,
}

impl SchedulerPhase {
    pub(crate) fn active(self) -> bool {
        matches!(self, Self::Running | Self::Sleeping)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ResumePolicy {
    Restart,
    Manual,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TaskStatus {
    #[default]
    Idle,
    Ready,
    Running,
    Waiting,
    Completed,
    DisabledByBreaker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ScheduledTaskKind {
    TerminalHudCheck,
    StormPodClear,
    StoryPush,
    NaturalApFarm,
    ZeroApChapterClear,
    DailyFriendSummon,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TaskConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quest_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quest_label: Option<String>,
    /// P20 only. None keeps the legacy chapter route. Some(0) is a pod-free activity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_storm_pods: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapter_ids: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_clear_mode: Option<String>,
    #[serde(default)]
    pub ignore_ledger: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_from_quest_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_on_special_quests: Option<bool>,
    #[serde(default)]
    pub story_universal_auto: bool,
    #[serde(default = "default_ap_cost")]
    pub ap_cost: u32,
    #[serde(default)]
    pub ap_reserve: u32,
    #[serde(default = "default_ap_cost")]
    pub min_ap_to_start: u32,
    #[serde(default = "default_min_storm_pods")]
    pub min_storm_pods: u32,
    #[serde(default = "default_max_runs")]
    pub max_runs_per_cycle: u32,
    #[serde(default = "default_interval_minutes")]
    pub interval_minutes: u32,
}

fn default_ap_cost() -> u32 {
    40
}
fn default_min_storm_pods() -> u32 {
    1
}
fn default_max_runs() -> u32 {
    3
}
fn default_interval_minutes() -> u32 {
    15
}

impl Default for TaskConfig {
    fn default() -> Self {
        Self {
            project_id: None,
            quest_id: None,
            quest_label: None,
            activity_storm_pods: None,
            chapter_id: None,
            chapter_ids: Vec::new(),
            chapter_label: None,
            chapter_clear_mode: None,
            ignore_ledger: false,
            start_from_quest_id: None,
            pause_on_special_quests: None,
            story_universal_auto: false,
            ap_cost: default_ap_cost(),
            ap_reserve: 0,
            min_ap_to_start: default_ap_cost(),
            min_storm_pods: default_min_storm_pods(),
            max_runs_per_cycle: default_max_runs(),
            interval_minutes: default_interval_minutes(),
        }
    }
}

impl TaskConfig {
    pub(crate) fn story_push() -> Self {
        Self {
            story_universal_auto: false,
            pause_on_special_quests: Some(true),
            ..Self::default()
        }
    }

    pub(super) fn normalize_farm_inputs(&mut self, kind: ScheduledTaskKind) {
        if !matches!(
            kind,
            ScheduledTaskKind::StormPodClear | ScheduledTaskKind::NaturalApFarm
        ) {
            return;
        }
        let is_pod_task = kind == ScheduledTaskKind::StormPodClear;
        if self.ap_cost == 0 && !(is_pod_task && self.activity_storm_pods.is_some()) {
            self.ap_cost = default_ap_cost();
        }
        if self.min_ap_to_start == 0 {
            self.min_ap_to_start = self.ap_cost;
        }
        if self.max_runs_per_cycle == 0 {
            self.max_runs_per_cycle = default_max_runs();
        }
        if is_pod_task {
            self.min_storm_pods = self.min_storm_pods.max(
                self.activity_storm_pods
                    .unwrap_or_else(default_min_storm_pods),
            );
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScheduledTaskEntry {
    pub id: String,
    pub kind: ScheduledTaskKind,
    pub title: String,
    pub description: String,
    pub enabled: bool,
    pub priority: u32,
    pub resume_policy: ResumePolicy,
    #[serde(default)]
    pub config: TaskConfig,
    #[serde(default)]
    pub status: TaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_run_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<i64>,
    #[serde(default)]
    pub last_message: String,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub total_runs: u32,
    #[serde(default)]
    pub manual_run_requested: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_workflow_id: Option<String>,
    /// From the bound chapter journal, never overrides the user's configured fallback.
    #[serde(skip)]
    pub story_next_ap: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BattleRoute {
    Chapter,
    Activity { storm_pods: u32 },
}

impl ScheduledTaskEntry {
    pub(super) fn battle_route(&self) -> BattleRoute {
        match (self.kind, self.config.activity_storm_pods) {
            (ScheduledTaskKind::StormPodClear, Some(storm_pods)) => {
                BattleRoute::Activity { storm_pods }
            }
            _ => BattleRoute::Chapter,
        }
    }

    pub(super) fn pods_per_run(&self) -> u32 {
        match self.battle_route() {
            BattleRoute::Activity { storm_pods } => storm_pods,
            BattleRoute::Chapter => u32::from(self.kind == ScheduledTaskKind::StormPodClear),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalHudSnapshot {
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub selection_revision: Option<u64>,
    pub captured_at: i64,
    pub on_terminal: bool,
    pub ap_current: Option<u32>,
    pub ap_max: Option<u32>,
    pub storm_pods: Option<u32>,
    pub storm_pods_max: Option<u32>,
    #[serde(default)]
    pub storm_pods_slot_state: crate::screen::StormPodsSlotState,
    pub master_level: Option<u32>,
    pub master_level_cap: Option<u32>,
    pub estimated_ap_full_at: Option<i64>,
    pub evidence: String,
}

impl TerminalHudSnapshot {
    pub(crate) fn matches_device(&self, serial: Option<&str>, revision: u64) -> bool {
        serial.is_some_and(|s| !s.is_empty() && self.serial.as_deref() == Some(s))
            && self.selection_revision == Some(revision)
    }

    pub(crate) fn from_reading(
        reading: TerminalHudReading,
        now_ts: i64,
        serial: String,
        selection_revision: u64,
    ) -> Self {
        let estimated_ap_full_at = match (reading.ap_current, reading.ap_max) {
            (Some(cur), Some(cap)) if cur < cap => {
                Some(now_ts + i64::from(cap - cur) * SECONDS_PER_AP)
            }
            (Some(_), Some(_)) => Some(now_ts),
            _ => None,
        };
        Self {
            serial: Some(serial),
            selection_revision: Some(selection_revision),
            captured_at: now_ts,
            on_terminal: reading.on_terminal,
            ap_current: reading.ap_current,
            ap_max: reading.ap_max,
            storm_pods: reading.storm_pods,
            storm_pods_max: reading.storm_pods_max,
            storm_pods_slot_state: reading.storm_pods_slot_state,
            master_level: reading.master_level,
            master_level_cap: reading.master_level_cap,
            estimated_ap_full_at,
            evidence: reading.evidence,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchedulerPolicy {
    /// Hard zero-waste guard: scheduled runs NEVER consume apples or SQ.
    #[serde(default)]
    pub allow_ap_recovery: bool,
    #[serde(default)]
    pub allow_teapot: bool,
    /// Hard zero-waste guard: scheduled runs NEVER consume command spells or SQ on defeat.
    #[serde(default)]
    pub allow_command_spell_revive: bool,
    #[serde(default = "default_breaker_limit")]
    pub max_consecutive_task_failures: u32,
    #[serde(default = "default_breaker_limit")]
    pub max_consecutive_global_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_url: Option<String>,
}

fn default_breaker_limit() -> u32 {
    3
}

impl Default for SchedulerPolicy {
    fn default() -> Self {
        Self {
            allow_ap_recovery: false,
            allow_teapot: false,
            allow_command_spell_revive: false,
            max_consecutive_task_failures: default_breaker_limit(),
            max_consecutive_global_failures: default_breaker_limit(),
            webhook_url: None,
        }
    }
}

impl SchedulerPolicy {
    /// Enforce immutable M3 zero-waste safety boundaries regardless of loaded JSON.
    pub(crate) fn enforce_safety(&mut self) {
        self.allow_ap_recovery = false;
        self.allow_command_spell_revive = false;
        self.max_consecutive_task_failures = self.max_consecutive_task_failures.clamp(1, 10);
        self.max_consecutive_global_failures = self.max_consecutive_global_failures.clamp(1, 10);
        if let Some(url) = &self.webhook_url {
            let trimmed = url.trim();
            if trimmed.is_empty() {
                self.webhook_url = None;
            } else {
                self.webhook_url = Some(trimmed.to_string());
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchedulerLogEntry {
    pub timestamp: i64,
    pub level: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchedulerState {
    #[serde(default)]
    pub phase: SchedulerPhase,
    #[serde(default)]
    pub state_revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_wake_at: Option<i64>,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub consecutive_global_failures: u32,
    #[serde(default)]
    pub policy: SchedulerPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud: Option<TerminalHudSnapshot>,
    #[serde(default)]
    pub tasks: Vec<ScheduledTaskEntry>,
    #[serde(default)]
    pub logs: Vec<SchedulerLogEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(skip)]
    pub selection_revision: u64,
    /// The player stopped a battle and may still be using the device.
    #[serde(skip)]
    pub hold_until: Option<i64>,
}

impl Default for SchedulerState {
    fn default() -> Self {
        Self {
            phase: SchedulerPhase::Stopped,
            state_revision: 0,
            active_task_id: None,
            next_wake_at: None,
            message: "调度器未启动；配置任务并开启后将按体力与优先级自动值守".into(),
            consecutive_global_failures: 0,
            policy: SchedulerPolicy::default(),
            hud: None,
            tasks: default_tasks(),
            logs: Vec::new(),
            serial: None,
            selection_revision: 0,
            hold_until: None,
        }
    }
}

impl SchedulerState {
    // Only transitions identify a new dock notification. Re-reading a saved
    // pause, updating settings or refreshing the HUD must keep its token.
    pub(crate) fn set_phase(&mut self, phase: SchedulerPhase) {
        if self.phase != phase {
            self.phase = phase;
            self.state_revision = self.state_revision.wrapping_add(1);
        }
    }

    pub(super) fn select_device(&mut self, serial: Option<String>, revision: u64) {
        self.serial = serial;
        self.selection_revision = revision;
        if self
            .hud
            .as_ref()
            .is_some_and(|hud| !hud.matches_device(self.serial.as_deref(), revision))
        {
            self.hud = None;
        }
    }

    pub(super) fn story_hud(&self, now: i64) -> Option<&TerminalHudSnapshot> {
        self.hud.as_ref().filter(|hud| {
            hud.matches_device(self.serial.as_deref(), self.selection_revision)
                && super::engine::hud_is_fresh(hud, now)
        })
    }

    pub(crate) fn normalize(&mut self) {
        self.policy.enforce_safety();
        if self.tasks.is_empty() {
            self.tasks = default_tasks();
        } else {
            for template in default_tasks() {
                if let Some(existing) = self.tasks.iter_mut().find(|t| t.id == template.id) {
                    if existing.id == "storm_pod_clear"
                        && existing.title == "白纸化风暴罐日常清理"
                    {
                        existing.title = template.title;
                    }
                    if existing.id == "daily_friend_summon" {
                        if matches!(
                            existing.description.as_str(),
                            "每日 04:00（UTC+8）刷新后自动运行一次友情点召唤流程"
                                | "停留在国服友情点抽取主页时执行（为防误触圣晶石卡池，不从终端自动进入召唤页）"
                        ) {
                            existing.description = template.description;
                        }
                        match existing.last_message.as_str() {
                            "启用后按国服每日 04:00 刷新排程"
                            | "需停留在国服友情点抽取主页后执行"
                            | "当前不在友情点抽取主页（为防误触圣晶石卡池，请手动进入友情点页面后点「立即执行」）" => {
                                existing.last_message = template.last_message;
                            }
                            "每日友情点召唤已完成，等待次日 04:00 刷新" => {
                                existing.last_message = "每日友情点召唤已完成，等待下次排程".into();
                            }
                            _ => {}
                        }
                    }
                } else {
                    self.tasks.push(template);
                }
            }
        }
        for task in &mut self.tasks {
            if task.kind == ScheduledTaskKind::StoryPush
                && task.config.pause_on_special_quests.is_none()
            {
                task.config.pause_on_special_quests =
                    TaskConfig::story_push().pause_on_special_quests;
            }
        }
        self.tasks
            .sort_by(|a, b| a.priority.cmp(&b.priority).then(a.id.cmp(&b.id)));
    }

    pub(crate) fn push_log(
        &mut self,
        now_ts: i64,
        level: &str,
        task_id: Option<&str>,
        message: impl Into<String>,
    ) {
        self.logs.push(SchedulerLogEntry {
            timestamp: now_ts,
            level: level.into(),
            task_id: task_id.map(str::to_string),
            message: message.into(),
        });
        if self.logs.len() > MAX_LOG_ENTRIES {
            let overflow = self.logs.len() - MAX_LOG_ENTRIES;
            self.logs.drain(0..overflow);
        }
    }

    pub(crate) fn dock_summary(&self) -> Option<SchedulerDockSummary> {
        if self.phase == SchedulerPhase::Stopped {
            return None;
        }
        let active_task_title = self
            .active_task_id
            .as_deref()
            .and_then(|id| self.tasks.iter().find(|t| t.id == id))
            .map(|t| t.title.clone());
        Some(SchedulerDockSummary {
            dock_token: format!("{:?}:{}", self.phase, self.state_revision),
            phase: self.phase,
            active_task_title,
            next_wake_at: self.next_wake_at,
            ap_current: self.hud.as_ref().and_then(|h| h.ap_current),
            ap_max: self.hud.as_ref().and_then(|h| h.ap_max),
            storm_pods: self.hud.as_ref().and_then(|h| h.storm_pods),
            storm_pods_max: self.hud.as_ref().and_then(|h| h.storm_pods_max),
            message: self.message.clone(),
        })
    }
}

pub(crate) fn default_tasks() -> Vec<ScheduledTaskEntry> {
    vec![
        ScheduledTaskEntry {
            id: "terminal_hud_check".into(),
            kind: ScheduledTaskKind::TerminalHudCheck,
            title: "终端体力与风暴罐巡检".into(),
            description: "只读识别国服终端左下角 AP 与风暴罐余量，为排程与回体休眠提供精确依据".into(),
            enabled: true,
            priority: 10,
            resume_policy: ResumePolicy::Restart,
            config: TaskConfig {
                interval_minutes: 15,
                ..TaskConfig::default()
            },
            status: TaskStatus::Idle,
            next_run_at: None,
            last_run_at: None,
            last_message: "尚未读取终端体力".into(),
            consecutive_failures: 0,
            total_runs: 0,
            manual_run_requested: false,
            active_workflow_id: None,
            story_next_ap: None,
        },
        ScheduledTaskEntry {
            id: "storm_pod_clear".into(),
            kind: ScheduledTaskKind::StormPodClear,
            title: "白纸化 / 冠位戴冠战（风暴罐清理）".into(),
            description: "当风暴罐与自然体充足时自动刷白纸化/戴冠本；耗尽后休眠至次日 04:00 刷新".into(),
            enabled: false,
            priority: 20,
            resume_policy: ResumePolicy::Restart,
            config: TaskConfig {
                ap_cost: 40,
                min_ap_to_start: 40,
                min_storm_pods: 1,
                max_runs_per_cycle: 3,
                ..TaskConfig::default()
            },
            status: TaskStatus::Idle,
            next_run_at: None,
            last_run_at: None,
            last_message: "请先配置队伍与目标关卡后启用".into(),
            consecutive_failures: 0,
            total_runs: 0,
            manual_run_requested: false,
            active_workflow_id: None,
            story_next_ap: None,
        },
        ScheduledTaskEntry {
            id: "main_story_push".into(),
            kind: ScheduledTaskKind::StoryPush,
            title: "主线剧情推进（自然体）".into(),
            description: "按自然体自动推进已选主线章节（禁苹果/禁石/禁令咒），高难默认暂停，回体后自动续推".into(),
            enabled: false,
            priority: 25,
            resume_policy: ResumePolicy::Restart,
            config: TaskConfig::story_push(),
            status: TaskStatus::Idle,
            next_run_at: None,
            last_run_at: None,
            last_message: "请先配置队伍与主线章节后启用".into(),
            consecutive_failures: 0,
            total_runs: 0,
            manual_run_requested: false,
            active_workflow_id: None,
            story_next_ap: None,
        },
        ScheduledTaskEntry {
            id: "natural_ap_farm".into(),
            kind: ScheduledTaskKind::NaturalApFarm,
            title: "日常自然体清体（种火 / 自由本）".into(),
            description: "自然体达到阈值自动清体，体力不足按 5 分钟/点精准休眠，绝不消耗苹果或圣晶石".into(),
            enabled: false,
            priority: 30,
            resume_policy: ResumePolicy::Restart,
            config: TaskConfig {
                ap_cost: 40,
                ap_reserve: 0,
                min_ap_to_start: 40,
                max_runs_per_cycle: 3,
                ..TaskConfig::default()
            },
            status: TaskStatus::Idle,
            next_run_at: None,
            last_run_at: None,
            last_message: "请先配置队伍与目标关卡后启用".into(),
            consecutive_failures: 0,
            total_runs: 0,
            manual_run_requested: false,
            active_workflow_id: None,
            story_next_ap: None,
        },
        ScheduledTaskEntry {
            id: "zero_ap_chapter_clear".into(),
            kind: ScheduledTaskKind::ZeroApChapterClear,
            title: "0 AP 闲时清理（首通 / 主线物语）".into(),
            description: "体力任务休眠等待回体期间自动插入执行 0 AP 自由关首通或主线物语自动推进".into(),
            enabled: false,
            priority: 40,
            resume_policy: ResumePolicy::Restart,
            config: TaskConfig {
                ap_cost: 0,
                min_ap_to_start: 0,
                chapter_clear_mode: Some("storyChapter".into()),
                ..TaskConfig::default()
            },
            status: TaskStatus::Idle,
            next_run_at: None,
            last_run_at: None,
            last_message: "请先配置队伍与目标章节后启用".into(),
            consecutive_failures: 0,
            total_runs: 0,
            manual_run_requested: false,
            active_workflow_id: None,
            story_next_ap: None,
        },
        ScheduledTaskEntry {
            id: "daily_friend_summon".into(),
            kind: ScheduledTaskKind::DailyFriendSummon,
            title: "每日友情点召唤".into(),
            description: "从国服终端自动进入召唤页，逐池领取常驻和限时友情池的每日免费 10 连后返回终端。零花石保护，不消耗呼符或友情点".into(),
            enabled: false,
            priority: 50,
            resume_policy: ResumePolicy::Restart,
            config: TaskConfig {
                ap_cost: 0,
                min_ap_to_start: 0,
                ..TaskConfig::default()
            },
            status: TaskStatus::Idle,
            next_run_at: None,
            last_run_at: None,
            last_message: "可从国服终端或召唤页启动，仅领取每日免费 10 连，完成后于国服 00:05 再检查".into(),
            consecutive_failures: 0,
            total_runs: 0,
            manual_run_requested: false,
            active_workflow_id: None,
            story_next_ap: None,
        },
    ]
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchedulerDockSummary {
    #[serde(default)]
    pub dock_token: String,
    pub phase: SchedulerPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_task_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_wake_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ap_current: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ap_max: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storm_pods: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storm_pods_max: Option<u32>,
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TaskPatch {
    pub task_id: String,
    pub enabled: Option<bool>,
    pub priority: Option<u32>,
    pub reset_breaker: Option<bool>,
    pub config: Option<TaskConfig>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PolicyPatch {
    pub allow_teapot: Option<bool>,
    pub max_consecutive_task_failures: Option<u32>,
    pub max_consecutive_global_failures: Option<u32>,
    pub webhook_url: Option<String>,
}
