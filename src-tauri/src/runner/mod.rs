//! Battle automation engine and runtime helpers.
//! Public runner DTOs live in submodules; this module keeps the high-level loop.

use crate::automation_error::{AutomationResult, AutomationResultExt};
mod actions;
mod ap_recovery;
mod attack;
#[cfg(dev)]
mod battle_trace;
pub(crate) mod checkpoint;
mod click_firewall;
pub(crate) mod clock;
mod config;
mod coords;
mod debouncer;
mod diagnostics;
mod engine;
mod fault_injection;
mod grand;
mod interlude;
pub(crate) mod io;
mod maintenance;
#[cfg(test)]
mod offline;
mod party;
mod prebattle;
mod quest_items;
mod rank_up_quest;
mod recovery_spend;
use recovery_spend::{RecoverySpend, UNREADABLE_QUOTE};
mod results;
mod runtime;
mod state;
mod support;
mod team_verification;
mod team_verification_grand;

pub(crate) use actions::*;
#[cfg(test)]
pub(crate) use ap_recovery::*;
pub(crate) use attack::*;
use config::GrandServantRuntimeConfig;
pub use config::*;
pub(crate) use coords::*;
pub(crate) use grand::*;
use interlude::InterludeRuntime;
pub(crate) use party::*;
#[cfg(test)]
pub(crate) use prebattle::has_cn_special_story_formation_evidence;
pub(crate) use rank_up_quest::*;
pub(crate) use results::*;
pub(crate) use state::*;
pub(crate) use support::*;
use team_verification::TeamCheckPlan;
pub(crate) use team_verification::{
    build_team_check_targets, is_grand_seat, GrandCeExpectation, TeamCheckTarget,
};
pub use team_verification::{
    TeamCheckIssue, TeamCheckKind, TeamVerificationControl, TeamVerificationDecision, TeamVerificationReport,
};

use crate::adb::Adb;
use crate::battle_statistics::BattleRunRecorder;
use crate::screen::{
    BondLevelUpReadResult, CommandCardMatch, NoblePhantasmMatch, NormRect, Point, Screen,
    SidecarClient, SkillUseDialogProbe, SupportCeArtworkCheck, SupportCeIconCheck,
    SupportCeVerificationOptions, SupportCeVerificationResult, SupportRowMatch,
};
use crate::touch::{self, TouchBackend};
#[cfg(test)]
use crate::GrandCardRuleSlotConfig;
use crate::{
    default_grand_chain_priority, load_servant_metadata_for_variant, servant_np_card, Action,
    AdvancedBattleScene, AdvancedCardStrategy, AdvancedCommandCardCondition, AdvancedOutputType,
    AdvancedRule, AttackCard, AttackMemberPriorityItem, AttackMode, BattleScene, BattleTurn,
    CriticalAttackStrategy, CriticalChainType, GrandCardRuleConfig, GrandCardStrategy,
    GrandChainPriorityItem, GrandClass, GrandClassDefinition, GrandRoleDefinition,
    GrandServantConfig, LancerGrandRole, ServantMetadata, Server,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(dev)]
macro_rules! battle_span {
    ($runner:expr, $name:literal $(, $($fields:tt)+)?) => {
        match $runner.battle_trace.parent_span() {
            Some(parent) => tracing::info_span!(
                target: crate::telemetry::BATTLE_TARGET, parent: &parent, $name $(, $($fields)+)?
            ),
            None => tracing::Span::none(),
        }
    };
}
#[cfg(dev)]
use battle_span;

macro_rules! battle_step {
    ($runner:expr, $name:literal, $operation:expr) => {{
        #[cfg(dev)]
        let _span = battle_span!($runner, $name).entered();
        $operation
    }};
}
use battle_step;

/// Poll cadence for `wait_for_attack_button` while a skill animation
/// (cut-in, NP charge effect, etc.) is hiding the attack button.
const SKILL_POLL_INTERVAL: Duration = Duration::from_millis(120);
/// Hard cap on how long we'll wait for the attack button to come back
/// after a skill. Some skills trigger long buff cut-ins or animations
/// (and a few skills push an NP-charge cut-in on top), so this needs
/// to cover NP-length animations without hanging forever if something
/// genuinely went wrong.
const SKILL_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
/// Order Change has an extra servant-swap settle window after the Battle
/// HUD becomes visible again. Without this, the next skill tap can land
/// while the swap animation is still unwinding.
const ORDER_CHANGE_EXTRA_SETTLE: Duration = Duration::from_secs(1);
/// Give the Order Change marker time to appear after each slot tap before
/// deciding whether the tap needs to be repeated.
const ORDER_CHANGE_SELECTION_CONFIRM_DELAY: Duration = Duration::from_millis(500);
/// Bound retries for one slot. A retry is only issued after a fresh probe
/// says that the preceding tap did not select the slot.
const ORDER_CHANGE_SELECTION_TIMEOUT: Duration = Duration::from_secs(3);
/// Maximum time to suppress duplicate Battle-screen attack taps after tapping
/// Attack and before the Attack screen classifier catches up.
const ATTACK_SCREEN_WAIT_TIMEOUT: Duration = Duration::from_secs(3);
/// If the Attack screen is still visible this long after the runner issued
/// three card taps, the game did not accept the complete chain. Return to
/// Battle and retry the cached picks without repeating card recognition.
const ATTACK_SUBMISSION_STUCK_TIMEOUT: Duration = Duration::from_secs(5);
/// The retried Attack screen must be observed repeatedly before cached taps
/// are replayed. This avoids tapping through the card entrance animation on
/// a device that just demonstrated a lag spike.
const ATTACK_RETRY_SCREEN_STABLE_POLLS: u32 = 2;
const ATTACK_RETRY_SCREEN_SETTLE: Duration = Duration::from_secs(1);
const ATTACK_RETRY_NAVIGATION_TIMEOUT: Duration = Duration::from_secs(5);
/// Short window after a skill tap where the Battle action menu should
/// disappear if the game accepted the input. Keep this small so a missed
/// tap retries promptly instead of stalling the whole turn.
const SKILL_ACTIVATION_START_TIMEOUT: Duration = Duration::from_secs(2);
/// The same window where a miss ends the battle instead of being tapped again.
/// A busy computer has shown a skill going off more than 2.8 s after its tap.
const SKILL_LATE_REACTION_TIMEOUT: Duration = Duration::from_secs(10);
/// Allow the HUD to settle before selecting the initial normal-mode scene
/// or advancing the turn after a submitted attack.
const BATTLE_HUD_READ_TIMEOUT: Duration = Duration::from_secs(3);
const COMMAND_CARD_COUNT: usize = 5;
const DEFAULT_W: u32 = 1080;
const DEFAULT_H: u32 = 1920;
const DEFAULT_FRAME_W: u32 = 1920;
const DEFAULT_FRAME_H: u32 = 1080;

pub struct Runner {
    attempt: Option<checkpoint::AttemptSession>,
    clock: Arc<dyn clock::Clock>,
    bond_route: Option<crate::commands::automation::cn_bond_workflow::BondRoute>,
    io: io::RunnerIo,
    sidecar_cache: Option<Arc<Mutex<Option<SidecarClient>>>>,
    config: RunConfig,
    rank_up_quest: Option<RankUpQuestRuntime>,
    interlude: Option<InterludeRuntime>,
    scenes: Vec<BattleScene>,
    advanced_mode: bool,
    advanced_scenes: Vec<AdvancedBattleScene>,
    state: Arc<Mutex<RunnerState>>,
    cancel: Arc<AtomicBool>,
    stop_after_current: Arc<AtomicBool>,
    screen_w: u32,
    screen_h: u32,
    frame_w: u32,
    frame_h: u32,
    /// Per-servant face assets (`{id}/card_servant_*.png`). When ``None`` the
    /// sidecar can still report suit + slot but cannot identify which
    /// servant owns each command card, which means priority entries can't
    /// be matched and we fall through to the leftmost-fill path.
    assets_dir: Option<PathBuf>,
    /// Per-CE icon assets (`{ce_id}/card_ce.png`). Used by
    /// `handle_support_select` to verify a row's equipped CE matches the
    /// pinned support CE. `None` means we couldn't locate the dir on
    /// disk; CE verification is silently skipped in that case so the
    /// existing flow (pick first OCR match) still works.
    ce_assets_dir: Option<PathBuf>,
    /// Available outfit icons of both genders for the selected Mystic Code.
    mystic_code_item_templates: Vec<PathBuf>,
    /// Game server this run targets (JP/CN). Forwarded to
    /// `load_servant_metadata` so the cached `support_meta.name` /
    /// `np_names` come out in the right language for the OCR model the
    /// sidecar is using.
    server: Server,
    // Pre-battle progress tracking
    team_changed: bool,
    support_selected: bool,
    support_selected_at: Option<Instant>,
    support_scroll_count: u32,
    support_scroll_end_progress: SupportScrollEndProgress,
    /// How many times we've tapped the friend-list refresh button this run.
    /// Reset alongside `support_scroll_count` once a match is selected.
    support_refresh_count: u32,
    /// Current class-tab scan, reset after refresh or support selection.
    support_class_search: SupportClassSearchProgress,
    /// True after this run has saved CN's second-level EXTRA class choice.
    /// The game persists that choice, so later refreshes / repeated quests
    /// only need to tap the ordinary EXTRA tab again.
    support_extra_class_filter_configured: bool,
    /// Per-run recoverable gate shared with the IPC commands.
    team_verification: Arc<Mutex<TeamVerificationControl>>,
    team_check_targets: TeamCheckPlan,
    mystic_code_name: Option<String>,
    /// Cached `(name, np_names, class_name)` for the pinned support
    /// servant. Loaded lazily on the first `handle_support_select` poll so
    /// we don't do disk I/O at 500ms cadence (and cleared between runs
    /// because each run owns its own `Runner`).
    support_meta: Option<ServantMetadata>,
    /// Cached ordinary-support CE template paths. The filesystem lookup is
    /// performed once on the first poll where at least one CE id is set.
    /// Outer `Option` records whether resolution has already been attempted.
    support_ce_templates: Option<Vec<PathBuf>>,
    support_grand_ce_templates: Option<[Vec<PathBuf>; 3]>,
    /// Tracks visible skill-panel validation for the current support row.
    /// Owned and append skills are shown on alternating panels, so a row can
    /// only satisfy both groups across multiple OCR polls.
    support_level_progress: SupportLevelPanelProgress,
    servants_placed: Vec<u32>,
    maintenance_team_checked: bool,
    pub(crate) chapter_rotation:
        Option<crate::commands::automation::cn_chapter_clear::ChapterRotationOwner>,
    maintenance_rotation_due: bool,
    maintenance_require_start_page: bool,
    maintenance_refill_dialog: bool,
    // Battle progress tracking
    battle: BattleState,
    #[cfg(dev)]
    battle_trace: battle_trace::BattleTrace,
    /// Exact three-card chain last submitted on the Attack screen. Kept until
    /// the next submission so a stuck partial selection can return to Battle
    /// and replay the same targets without repeating command-card/NP CV.
    last_attack_plan: Option<AttackRetryPlan>,
    completed_mission_runs: u32,
    ap_recovery_usage: BattleRunApRecoveryUsage,
    progress: Arc<Mutex<BattleRunProgressEvent>>,
    pending_ap_recovery_item: Option<RecoverySpend>,
    run_recorder: Option<BattleRunRecorder>,
    last_run_statistics_checkpoint: Instant,
    five_star_ce_drop_count: u32,
    /// The normal bond result may reappear after its level-up overlay closes.
    /// Keep its settlement log to one entry per result sequence.
    battle_result_bond_handled: bool,
    battle_result_loot_handled: bool,
    friend_request: FriendRequestProgress,
    /// Settlement can be recorded before AP interrupts the Continue tap.
    battle_result_continue_accounted: bool,
    battle_result_continue_handled: bool,
    inventory_check: Option<inventory_full::Probe>,
    /// Starts on the first repeated Continue frame, after any AP refill.
    battle_result_continue_waiting_since: Option<Instant>,
    story_info_modal_dismissals: u32,
    story_auto_formation_steps: u32,
    /// Pluggable touch-injection backend (see `touch::TouchBackend`).
    /// Chooses scrcpy when available, otherwise ADB Input.
    /// The runner just calls `tap` / `swipe` /
    /// `swipe_with_settle` against the trait.
    touch: click_firewall::ClickFirewall,
}

impl Runner {
    pub(crate) fn set_bond_route(
        &mut self,
        route: Option<crate::commands::automation::cn_bond_workflow::BondRoute>,
    ) {
        self.bond_route = route;
    }
    pub(crate) fn new(
        adb: Adb,
        sidecar: SidecarClient,
        config: RunConfig,
        scenes: Vec<BattleScene>,
        advanced_mode: bool,
        advanced_scenes: Vec<AdvancedBattleScene>,
        app_handle: crate::ProfileApp,
        state: Arc<Mutex<RunnerState>>,
        cancel: Arc<AtomicBool>,
        stop_after_current: Arc<AtomicBool>,
        screen_size: Option<(u32, u32)>,
        frame_size: Option<(u32, u32)>,
        assets_dir: Option<PathBuf>,
        ce_assets_dir: Option<PathBuf>,
        mystic_code_item_templates: Vec<PathBuf>,
        server: Server,
        sidecar_cache: Option<Arc<Mutex<Option<SidecarClient>>>>,
        run_recorder: Option<BattleRunRecorder>,
        progress: Arc<Mutex<BattleRunProgressEvent>>,
        team_verification: Arc<Mutex<TeamVerificationControl>>,
        team_check_targets: TeamCheckPlan,
        mystic_code_name: Option<String>,
        #[cfg(dev)] run_id: uuid::Uuid,
    ) -> Self {
        let (screen_w, screen_h) = screen_size.unwrap_or((DEFAULT_W, DEFAULT_H));
        let (frame_w, frame_h) = frame_size.unwrap_or((DEFAULT_FRAME_W, DEFAULT_FRAME_H));
        let touch = touch::build(&adb, &sidecar, &app_handle, (screen_w, screen_h));
        Self::from_io(
            io::RunnerIo::Device(Box::new(io::Desktop {
                app: app_handle,
                adb,
                cv: Some(sidecar),
            })),
            Arc::new(clock::SystemClock(cancel.clone())),
            touch,
            config,
            scenes,
            advanced_mode,
            advanced_scenes,
            state,
            cancel,
            stop_after_current,
            (screen_w, screen_h),
            (frame_w, frame_h),
            assets_dir,
            ce_assets_dir,
            mystic_code_item_templates,
            server,
            sidecar_cache,
            run_recorder,
            progress,
            team_verification,
            team_check_targets,
            mystic_code_name,
            #[cfg(dev)]
            run_id,
        )
    }

    fn from_io(
        io: io::RunnerIo,
        clock: Arc<dyn clock::Clock>,
        touch: Box<dyn TouchBackend>,
        config: RunConfig,
        scenes: Vec<BattleScene>,
        advanced_mode: bool,
        advanced_scenes: Vec<AdvancedBattleScene>,
        state: Arc<Mutex<RunnerState>>,
        cancel: Arc<AtomicBool>,
        stop_after_current: Arc<AtomicBool>,
        (screen_w, screen_h): (u32, u32),
        (frame_w, frame_h): (u32, u32),
        assets_dir: Option<PathBuf>,
        ce_assets_dir: Option<PathBuf>,
        mystic_code_item_templates: Vec<PathBuf>,
        server: Server,
        sidecar_cache: Option<Arc<Mutex<Option<SidecarClient>>>>,
        run_recorder: Option<BattleRunRecorder>,
        progress: Arc<Mutex<BattleRunProgressEvent>>,
        team_verification: Arc<Mutex<TeamVerificationControl>>,
        team_check_targets: TeamCheckPlan,
        mystic_code_name: Option<String>,
        #[cfg(dev)] run_id: uuid::Uuid,
    ) -> Self {
        let rank_up_quest = config.rank_up_quest.clone().map(RankUpQuestRuntime::new);
        let interlude = config.interlude.map(InterludeRuntime::new);
        Self {
            attempt: None,
            last_run_statistics_checkpoint: clock.now(),
            clock,
            io,
            touch: click_firewall::ClickFirewall::new(touch, (screen_w, screen_h), server, &config),
            bond_route: None,
            sidecar_cache,
            config,
            rank_up_quest,
            interlude,
            scenes,
            advanced_mode,
            advanced_scenes,
            state,
            cancel,
            stop_after_current,
            screen_w,
            screen_h,
            frame_w,
            frame_h,
            assets_dir,
            ce_assets_dir,
            mystic_code_item_templates,
            server,
            team_changed: false,
            support_selected: false,
            support_selected_at: None,
            support_scroll_count: 0,
            support_scroll_end_progress: SupportScrollEndProgress::default(),
            support_refresh_count: 0,
            support_class_search: SupportClassSearchProgress::default(),
            support_extra_class_filter_configured: false,
            support_meta: None,
            support_ce_templates: None,
            support_grand_ce_templates: None,
            support_level_progress: SupportLevelPanelProgress::default(),
            servants_placed: Vec::new(),
            maintenance_team_checked: false,
            chapter_rotation: None,
            maintenance_rotation_due: false,
            maintenance_require_start_page: false,
            maintenance_refill_dialog: false,
            battle: BattleState::new(),
            #[cfg(dev)]
            battle_trace: battle_trace::BattleTrace::new(run_id),
            last_attack_plan: None,
            completed_mission_runs: 0,
            ap_recovery_usage: BattleRunApRecoveryUsage::default(),
            progress,
            pending_ap_recovery_item: None,
            run_recorder,
            five_star_ce_drop_count: 0,
            battle_result_bond_handled: false,
            battle_result_loot_handled: false,
            friend_request: FriendRequestProgress::default(),
            battle_result_continue_accounted: false,
            battle_result_continue_handled: false,
            inventory_check: None,
            battle_result_continue_waiting_since: None,
            story_info_modal_dismissals: 0,
            story_auto_formation_steps: 0,
            team_verification,
            team_check_targets,
            mystic_code_name,
        }
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.clear_team_verification_report();
        // The touch backend's own Drop handles its cleanup. Today the
        // adb-input backend has nothing to clean up, but the trait
        // contract still lets a future backend (e.g. minitouch /
        // sendevent / native helper) release resources here.

        if let Some(sidecar) = self.io.desktop().and_then(|host| host.cv.take()) {
            sidecar.return_to_cache_arc(self.sidecar_cache.as_ref());
        }
    }
}

#[cfg(test)]
mod tests;
