//! Battle progress state and scene-transition helpers.
//!
//! This module owns the pure state transitions that decide when scene config
//! should run and when post-attack HUD reads can advance normal-mode turns.

use super::*;

// ---------------------------------------------------------------------------
// Battle state
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(crate) struct SpeedCheck {
    pub turn: (usize, usize),
    pub started: Instant,
    pub next_tap: Instant,
    pub attempts: u32,
}

pub(crate) struct BattleState {
    /// Armed only by a result accepted after the battle-load guard. A transient
    /// Unknown or AP recovery between settlement and setup must not lose it.
    pub(crate) settlement_pending: bool,
    pub(crate) speed_check: Option<SpeedCheck>,
    /// The last turn whose battle screen was ready for commands.
    pub(crate) actionable_turn: Option<(usize, usize)>,
    /// Explicit finite state for the battle runner's screen/action flow.
    /// Counters below are context carried by this state machine; transient
    /// "where are we in the flow?" facts live in `flow` instead of booleans.
    pub(crate) flow: BattleFlowState,
    /// Submission/last skip time while waiting for attack animations. Cleared
    /// as soon as Battle becomes actionable or another page is recognized.
    attack_animation_skip_at: Option<Instant>,
    /// Since when the card screen has been there without a break after the cards
    /// were submitted. Any other page proves that the attack started.
    cards_stuck_since: Option<Instant>,
    /// Shared by loading, direct support entry and the opening banner.
    pub(crate) raid_intro_skip_at: Option<Instant>,
    /// This battle may proceed although TeamConfirm was bypassed.
    pub(crate) team_check_waived: bool,
    pub(crate) expect_direct_battle_after_support: bool,
    /// Which battle-scene config index we're executing (0-based into the
    /// `scenes` vec). One config block = one battle scene as labeled in
    /// the HUD's `BATTLE m/n`.
    pub(crate) current_scene_index: usize,
    /// 0-based turn counter inside the current normal-mode battle scene.
    /// It resets when the HUD moves to a new `BATTLE m/n` scene and
    /// increments when a submitted attack resolves back to an actionable
    /// Battle screen.
    pub(crate) current_turn_index: usize,
    /// `m` value last successfully detected from the BATTLE m/n HUD strip.
    /// Stays `Some(prev)` across transient failed reads (e.g. NP overlay
    /// briefly covers the strip) so we don't double-trigger skill
    /// execution when the strip reappears.
    pub(crate) last_screen_scene: Option<u32>,
    initial_hud_wait_started_at: Option<Instant>,
    /// A wave reading that skips one, and since when it waits for a second one.
    jumped_to: Option<((u32, u32), Instant)>,
    /// `current_scene_index` value we last executed skills for. We
    /// re-run the configured skills exactly once per index value, so
    /// transient failed reads (`scene_m == None`) never cause duplicate
    /// execution — only an actual `Some(prev) → Some(curr != prev)`
    /// transition advances the index and triggers a re-execution.
    pub(crate) executed_scene_index: Option<usize>,
    /// Normal-mode turn config that has already had preparation actions
    /// executed. Advanced mode continues to use `executed_scene_index`.
    pub(crate) executed_turn_key: Option<(usize, usize)>,
    /// What was really fought. A servant who leaves after their noble phantasm is
    /// still there when it was not ready, and so is one whose turn never came.
    pub(crate) fought: FoughtTurns,
    /// Whether we used the scene config (vs fallback) — drives card selection
    pub(crate) scene_config_used: bool,
    /// Consecutive command-card owner recognition failures across the current
    /// battle. A successful front-line-only read resets this before we
    /// permanently fall back to scanning the full six-member party.
    pub(crate) command_card_owner_failure_count: u32,
    /// Once owner recognition has failed three times in a row, keep scanning
    /// against the full party for the rest of the current battle because a
    /// back-line servant has likely rotated into the front line.
    pub(crate) command_card_owner_fallback_to_full_party: bool,
    /// Bottom NP-gauge readiness sampled on the Battle screen immediately
    /// before tapping Attack when the pre-attack gauge mode is enabled.
    pub(crate) pre_attack_nps: Option<Vec<NoblePhantasmMatch>>,
    /// The pre-attack gauge mode can obscure readiness behind servant dialogue;
    /// keep its user warning to one log entry per quest.
    pub(crate) pre_attack_np_warning_emitted: bool,
    pub(crate) advanced_startup_done: HashSet<usize>,
    pub(crate) advanced_control_indices: HashMap<usize, usize>,
    pub(crate) advanced_startup_control_indices: HashMap<usize, usize>,
    pub(crate) advanced_auto_order_changes: HashMap<usize, Action>,
    /// Number of configured Grand Battle skill turns already executed per scene.
    pub(crate) advanced_turn_indices: HashMap<usize, usize>,
    /// Consecutive `Screen::Battle` polls where `attack_button` was absent.
    /// Drives periodic CN defeat/continue (`续关`) OCR guards because FGO keeps
    /// the top-right `战斗场次 m/n` HUD bright behind the black defeat overlay.
    pub(crate) battle_not_actionable_polls: u32,
    pub(crate) inactive_since: Option<Instant>,
    /// The per-tap three-second gate can retry. This timestamp survives all
    /// of those retries until an actual card screen acknowledges the handoff.
    pub(crate) first_attack_tap: Option<Instant>,
    /// Last `(scene_index, turn_index)` where story support-only auto-skills ran.
    pub(crate) story_auto_skill_turn_key: Option<(usize, usize)>,
    /// Last `(scene_index, turn_index)` where story overtime target rotation ran.
    pub(crate) story_overtime_target_turn_key: Option<(usize, usize)>,
    /// Bounded counters for pre-battle / mid-battle `InterludeStory` cutscenes
    /// handled inside Runner (prevents infinite retries on branching choices).
    pub(crate) story_in_run_steps: u32,
    pub(crate) story_in_run_skip_stalls: u32,
    /// Branch options picked inside Runner after skip stopped responding.
    pub(crate) story_in_run_choice_taps: u32,
    /// Lines advanced on dialogue boxes that have no top-right `跳过`.
    pub(crate) story_in_run_dialogue_taps: u32,
    /// Bounded taps on zero-cost pre-battle support-buff modals (e.g. 虚数大海战 「支援请求」).
    pub(crate) story_in_run_support_modal_taps: u32,
    pub(crate) story_support_waits: u8,
    pub(crate) story_in_run_support_modal_state: PrebattleSupportSelectionState,
}

impl BattleState {
    pub(crate) fn new() -> Self {
        Self {
            settlement_pending: false,
            speed_check: None,
            actionable_turn: None,
            flow: BattleFlowState::PreBattle,
            attack_animation_skip_at: None,
            cards_stuck_since: None,
            raid_intro_skip_at: None,
            team_check_waived: false,
            expect_direct_battle_after_support: false,
            current_scene_index: 0,
            current_turn_index: 0,
            last_screen_scene: None,
            initial_hud_wait_started_at: None,
            jumped_to: None,
            executed_scene_index: None,
            executed_turn_key: None,
            fought: FoughtTurns::default(),
            scene_config_used: false,
            command_card_owner_failure_count: 0,
            command_card_owner_fallback_to_full_party: false,
            pre_attack_nps: None,
            pre_attack_np_warning_emitted: false,
            advanced_startup_done: HashSet::new(),
            advanced_control_indices: HashMap::new(),
            advanced_startup_control_indices: HashMap::new(),
            advanced_auto_order_changes: HashMap::new(),
            advanced_turn_indices: HashMap::new(),
            battle_not_actionable_polls: 0,
            inactive_since: None,
            first_attack_tap: None,
            story_auto_skill_turn_key: None,
            story_overtime_target_turn_key: None,
            story_in_run_steps: 0,
            story_in_run_skip_stalls: 0,
            story_in_run_choice_taps: 0,
            story_in_run_dialogue_taps: 0,
            story_in_run_support_modal_taps: 0,
            story_support_waits: 0,
            story_in_run_support_modal_state: PrebattleSupportSelectionState::Idle,
        }
    }

    /// The turn being fought, once the HUD named the wave. A battle taken over on
    /// the card screen may be in any wave, whatever the counters start with.
    pub(crate) fn known_turn(&self) -> Option<(usize, usize)> {
        self.last_screen_scene
            .map(|_| (self.current_scene_index, self.current_turn_index))
    }

    pub(crate) fn transition(&mut self, event: BattleFlowEvent) -> BattleFlowTransition {
        let transition = battle_flow_transition(self.flow, event);
        if transition.accepted {
            self.flow = transition.next;
            if matches!(
                event,
                BattleFlowEvent::AttackCardsSubmitted { .. }
                    | BattleFlowEvent::BattleResultObserved
            ) {
                self.speed_check = None;
            }
            match event {
                BattleFlowEvent::AttackButtonTapped { at } => {
                    self.first_attack_tap.get_or_insert(at);
                }
                BattleFlowEvent::AttackScreenDetected
                | BattleFlowEvent::AttackCardsSubmitted { .. }
                | BattleFlowEvent::BattleResultObserved => {
                    self.first_attack_tap = None;
                }
                _ => {}
            }
            if let BattleFlowEvent::AttackCardsSubmitted { at } = event {
                self.attack_animation_skip_at = Some(at);
                self.cards_stuck_since = Some(at);
            } else if !matches!(self.flow, BattleFlowState::AwaitingAttackResolution { .. }) {
                self.attack_animation_skip_at = None;
            }
        }
        transition
    }

    pub(crate) fn attack_animation_skip_due(
        &mut self,
        screen: Screen,
        actionable: bool,
        at: Instant,
    ) -> bool {
        if actionable || !matches!(screen, Screen::Battle | Screen::Attack | Screen::Unknown) {
            self.attack_animation_skip_at = None;
            return false;
        }
        // A lingering card screen belongs to the existing stuck-selection
        // recovery path. Do not tap it or disarm before animations start.
        if screen == Screen::Attack {
            return false;
        }
        let Some(last_at) = self.attack_animation_skip_at else {
            return false;
        };
        if at.saturating_duration_since(last_at) < Duration::from_secs(1) {
            return false;
        }
        self.attack_animation_skip_at = Some(at);
        true
    }

    #[cfg(test)]
    pub(crate) fn observe_battle_load(
        &mut self,
        screen: Screen,
        at: Instant,
        timeout_count: u32,
    ) -> BattleLoadGate {
        // Existing trace fixtures are expressed in nominal poll ticks. The
        // timestamps they pass separately exercise the start-button debounce.
        let tick = match self.flow {
            BattleFlowState::AwaitingBattleLoad { wait, .. } => wait.polls.saturating_add(1),
            _ => 1,
        };
        self.transition(BattleFlowEvent::BattleLoadObserved {
            screen,
            at,
            elapsed: POLL_INTERVAL * tick,
            timeout: POLL_INTERVAL * timeout_count,
        })
        .battle_load_gate
        .unwrap_or(BattleLoadGate::NotWaiting)
    }

    pub(crate) fn battle_load_observation(
        &self,
        screen: Screen,
        at: Instant,
        units: u32,
    ) -> BattleFlowEvent {
        let elapsed = match self.flow {
            BattleFlowState::AwaitingBattleLoad { wait, .. } => {
                at.saturating_duration_since(wait.started_at)
            }
            _ => Duration::ZERO,
        };
        BattleFlowEvent::BattleLoadObserved {
            screen,
            at,
            elapsed,
            timeout: POLL_INTERVAL.saturating_mul(battle_load_timeout_count(units)),
        }
    }

    pub(crate) fn resume_after_team_verification(&mut self, at: Instant) {
        if let BattleFlowState::AwaitingBattleLoad { ref mut wait, .. } = self.flow {
            wait.last_tap_at = at;
            wait.started_at = at;
            wait.polls = 0;
            wait.team_confirm_polls = 0;
        }
    }

    pub(crate) fn awaiting_attack_resolution(&self) -> bool {
        matches!(
            self.flow,
            BattleFlowState::AwaitingAttackResolution { .. }
                | BattleFlowState::AwaitingPostAttackHud { .. }
        )
    }

    /// A single frame of the next wave can look like the card screen long after
    /// the attack. It starts a new count instead of using up the old one.
    pub(crate) fn observe_submitted_cards(&mut self, screen: Screen, at: Instant) {
        if screen == Screen::Attack {
            self.cards_stuck_since.get_or_insert(at);
        } else {
            self.cards_stuck_since = None;
        }
    }

    pub(crate) fn submitted_cards_stuck_since(&self) -> Option<Instant> {
        match self.flow {
            BattleFlowState::AwaitingAttackResolution { .. } => self.cards_stuck_since,
            _ => None,
        }
    }

    pub(crate) fn attack_screen_wait_started_at(&self) -> Option<Instant> {
        match self.flow {
            BattleFlowState::AwaitingAttackScreen { started_at } => Some(started_at),
            _ => None,
        }
    }

    pub(crate) fn post_attack_hud_wait_started_at(&self) -> Option<Instant> {
        match self.flow {
            BattleFlowState::AwaitingPostAttackHud { started_at } => Some(started_at),
            _ => None,
        }
    }

    /// A jump over a whole wave decides which commands run, so one misread number
    /// is not enough for it. `None` asks for another reading: until the jump is
    /// settled, an unreadable HUD must not release the commands of the old wave.
    pub(crate) fn settle_wave_jump(
        &mut self,
        scene: Option<(u32, u32)>,
        now: Instant,
    ) -> Option<Option<(u32, u32)>> {
        let jumps = |(curr, _): (u32, u32)| {
            self.last_screen_scene.is_some_and(|prev| curr > prev + 1)
        };
        let pending = self.jumped_to.take();
        let candidate = match (scene, pending) {
            (Some(read), _) if jumps(read) => read,
            (None, Some((read, _))) => read,
            _ => return Some(scene),
        };
        if pending.is_some_and(|(seen, _)| scene == Some(seen)) {
            return Some(scene);
        }
        let since = pending.map_or(now, |(_, since)| since);
        if now.saturating_duration_since(since) >= BATTLE_HUD_READ_TIMEOUT {
            return Some(Some(candidate));
        }
        self.jumped_to = Some((candidate, since));
        None
    }

    pub(crate) fn initial_hud_read_gate(
        &mut self,
        requires_scene: bool,
        screen_scene: Option<(u32, u32)>,
        now: Instant,
    ) -> HudReadGate {
        if !requires_scene || self.last_screen_scene.is_some() || screen_scene.is_some() {
            self.initial_hud_wait_started_at = None;
            return HudReadGate::Ready;
        }

        let started_at = *self.initial_hud_wait_started_at.get_or_insert(now);
        hud_read_wait_gate(started_at, now, BATTLE_HUD_READ_TIMEOUT)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BattleFlowState {
    /// No battle-start action has been submitted in this quest loop yet.
    PreBattle,
    /// The runner tapped a button that should eventually lead back to an
    /// actionable Battle screen. Unknown frames are expected while loading.
    AwaitingBattleLoad {
        source: BattleLoadSource,
        wait: BattleLoadWait,
    },
    /// Battle screen is visible; the handler still probes the attack button
    /// before executing skills or tapping Attack.
    BattleReady,
    /// Attack was tapped on Battle; suppress duplicate taps until Attack appears
    /// or the wait times out.
    AwaitingAttackScreen { started_at: Instant },
    /// Attack/card screen is visible and card selection can run.
    AttackScreen,
    /// Cards were submitted; wait through the attack animation until Battle returns.
    AwaitingAttackResolution { started_at: Instant },
    /// Battle returned after an attack, but normal mode is waiting briefly for a
    /// reliable `BATTLE m/n` HUD read before advancing the turn counter.
    AwaitingPostAttackHud { started_at: Instant },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BattleLoadSource {
    TeamConfirm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BattleFlowEvent {
    QuestStartTapped {
        source: BattleLoadSource,
        at: Instant,
    },
    BattleLoadObserved {
        screen: Screen,
        at: Instant,
        elapsed: Duration,
        timeout: Duration,
    },
    BattleLoadRetryDeferred,
    BattleActionable,
    AttackButtonTapped {
        at: Instant,
    },
    AttackScreenDetected,
    AttackScreenWaitTimedOut,
    AttackCardsSubmitted {
        at: Instant,
    },
    PostAttackHudWaitStarted {
        at: Instant,
    },
    PostAttackHudResolved,
    /// Battle settlement (`BattleResult*`) has begun; clears any lingering
    /// `AwaitingAttackResolution` / `AwaitingPostAttackHud` state so flashy
    /// post-loot reward transitions can never trigger stuck-attack recovery.
    BattleResultObserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BattleFlowTransition {
    pub(crate) previous: BattleFlowState,
    pub(crate) event: BattleFlowEvent,
    pub(crate) next: BattleFlowState,
    pub(crate) accepted: bool,
    pub(crate) battle_load_gate: Option<BattleLoadGate>,
}

pub(crate) fn battle_flow_transition(
    state: BattleFlowState,
    event: BattleFlowEvent,
) -> BattleFlowTransition {
    let mut battle_load_gate = None;
    let next = match (state, event) {
        (
            BattleFlowState::AwaitingBattleLoad { mut wait, .. },
            BattleFlowEvent::QuestStartTapped { source, at },
        ) => {
            wait.last_tap_at = at;
            wait.tap_attempts += 1;
            wait.team_confirm_polls = 0;
            Some(BattleFlowState::AwaitingBattleLoad { source, wait })
        }
        (BattleFlowState::PreBattle, BattleFlowEvent::QuestStartTapped { source, at }) => {
            Some(BattleFlowState::AwaitingBattleLoad {
                source,
                wait: BattleLoadWait::new(at),
            })
        }
        (
            BattleFlowState::AwaitingBattleLoad { source, wait },
            BattleFlowEvent::BattleLoadObserved {
                screen,
                at,
                elapsed,
                timeout,
            },
        ) => {
            let (next, gate) = observe_battle_load_wait(source, wait, screen, at, elapsed, timeout);
            battle_load_gate = Some(gate);
            Some(next)
        }
        (
            BattleFlowState::AwaitingBattleLoad { source, mut wait },
            BattleFlowEvent::BattleLoadRetryDeferred,
        ) => {
            wait.team_confirm_polls = 0;
            Some(BattleFlowState::AwaitingBattleLoad { source, wait })
        }
        (
            BattleFlowState::PreBattle
            | BattleFlowState::AwaitingBattleLoad { .. }
            | BattleFlowState::BattleReady
            | BattleFlowState::AttackScreen
            | BattleFlowState::AwaitingAttackResolution { .. },
            BattleFlowEvent::BattleActionable,
        ) => Some(BattleFlowState::BattleReady),
        (BattleFlowState::BattleReady, BattleFlowEvent::AttackButtonTapped { at }) => {
            Some(BattleFlowState::AwaitingAttackScreen { started_at: at })
        }
        (
            BattleFlowState::PreBattle
            | BattleFlowState::AwaitingBattleLoad { .. }
            | BattleFlowState::BattleReady
            | BattleFlowState::AwaitingAttackScreen { .. },
            BattleFlowEvent::AttackScreenDetected,
        ) => Some(BattleFlowState::AttackScreen),
        (
            BattleFlowState::AwaitingAttackScreen { .. },
            BattleFlowEvent::AttackScreenWaitTimedOut,
        ) => Some(BattleFlowState::BattleReady),
        (BattleFlowState::AttackScreen, BattleFlowEvent::AttackCardsSubmitted { at }) => {
            Some(BattleFlowState::AwaitingAttackResolution { started_at: at })
        }
        (
            BattleFlowState::AwaitingAttackResolution { .. },
            BattleFlowEvent::PostAttackHudWaitStarted { at },
        )
        | (
            BattleFlowState::AwaitingPostAttackHud { .. },
            BattleFlowEvent::PostAttackHudWaitStarted { at },
        ) => Some(BattleFlowState::AwaitingPostAttackHud { started_at: at }),
        (
            BattleFlowState::AwaitingAttackResolution { .. }
            | BattleFlowState::AwaitingPostAttackHud { .. },
            BattleFlowEvent::PostAttackHudResolved,
        ) => Some(BattleFlowState::BattleReady),
        // Repeated observations from a polling loop are valid self transitions.
        (BattleFlowState::AttackScreen, BattleFlowEvent::AttackScreenDetected) => {
            Some(BattleFlowState::AttackScreen)
        }
        (_, BattleFlowEvent::BattleResultObserved) => Some(BattleFlowState::PreBattle),
        _ => None,
    };

    BattleFlowTransition {
        previous: state,
        event,
        next: next.unwrap_or(state),
        accepted: next.is_some(),
        battle_load_gate,
    }
}

const QUEST_START_RETRY_DELAY: Duration = Duration::from_secs(3);
const QUEST_START_STABLE_POLLS: u32 = 2;
const QUEST_START_MAX_TAP_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BattleLoadWait {
    started_at: Instant,
    last_tap_at: Instant,
    tap_attempts: u32,
    polls: u32,
    team_confirm_polls: u32,
}

impl BattleLoadWait {
    pub(crate) fn raid_intro_ready(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started_at.max(self.last_tap_at))
            >= Duration::from_millis(1500)
    }

    pub(crate) fn new(at: Instant) -> Self {
        Self {
            started_at: at,
            last_tap_at: at,
            tap_attempts: 1,
            polls: 0,
            team_confirm_polls: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BattleLoadGate {
    NotWaiting,
    Waiting,
    RetryStart { attempt: u32 },
    TimedOut,
    StartRetriesExhausted,
}

/// Minimum poll budget (180 s at 500 ms a poll) while FGO loads battle assets.
/// On 2026-12-27 a computer busy with other work took more than 90 s, and the
/// battle opened just after the run had stopped.
pub(crate) const BATTLE_LOAD_MIN_TIMEOUT_POLLS: u32 = 360;

pub(crate) fn battle_load_timeout_count(unknown_screen_timeout_count: u32) -> u32 {
    unknown_screen_timeout_count.max(BATTLE_LOAD_MIN_TIMEOUT_POLLS)
}

fn observe_battle_load_wait(
    source: BattleLoadSource,
    mut wait: BattleLoadWait,
    screen: Screen,
    at: Instant,
    elapsed: Duration,
    timeout: Duration,
) -> (BattleFlowState, BattleLoadGate) {
    // Only an actual destination or the AP dialog releases the start guard.
    // Other screen labels can be transient misclassifications while loading.
    match screen {
        Screen::Battle => return (BattleFlowState::BattleReady, BattleLoadGate::NotWaiting),
        Screen::Attack => return (BattleFlowState::AttackScreen, BattleLoadGate::NotWaiting),
        Screen::APRecovery => return (BattleFlowState::PreBattle, BattleLoadGate::NotWaiting),
        _ => {}
    }

    wait.polls = wait.polls.saturating_add(1);
    wait.team_confirm_polls = if screen == Screen::TeamConfirm
        && at.saturating_duration_since(wait.last_tap_at) >= QUEST_START_RETRY_DELAY
    {
        wait.team_confirm_polls.saturating_add(1)
    } else {
        0
    };
    let gate = if elapsed >= timeout {
        BattleLoadGate::TimedOut
    } else if wait.team_confirm_polls >= QUEST_START_STABLE_POLLS {
        if wait.tap_attempts >= QUEST_START_MAX_TAP_ATTEMPTS {
            BattleLoadGate::StartRetriesExhausted
        } else {
            BattleLoadGate::RetryStart {
                attempt: wait.tap_attempts + 1,
            }
        }
    } else {
        BattleLoadGate::Waiting
    };
    (BattleFlowState::AwaitingBattleLoad { source, wait }, gate)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum AttackSubmissionWaitGate {
    NotWaiting,
    Waiting,
    TimedOut,
}

pub(crate) fn attack_submission_wait_gate(
    started_at: Option<Instant>,
    now: Instant,
    timeout: Duration,
) -> AttackSubmissionWaitGate {
    let Some(started_at) = started_at else {
        return AttackSubmissionWaitGate::NotWaiting;
    };
    if now.saturating_duration_since(started_at) >= timeout {
        AttackSubmissionWaitGate::TimedOut
    } else {
        AttackSubmissionWaitGate::Waiting
    }
}

/// Outcome of merging a fresh `BATTLE m/n` reading into the prior scene
/// state. Returned by [`tick_scene_state`] so the decision logic
/// (advance? lock in? re-execute?) is testable independently of the
/// runner's I/O side effects (taps, sidecar IPC, emitted events).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) struct SceneTick {
    /// New value for `BattleState::last_screen_scene`. Preserves the
    /// prior `Some(prev)` across transient `None` reads.
    pub(crate) last_screen_scene: Option<u32>,
    /// New value for `BattleState::current_scene_index`. Advances
    /// only on an actual `Some(prev) → Some(curr != prev)` transition.
    pub(crate) current_scene_index: usize,
    /// True iff the configured skills for `current_scene_index` should
    /// be executed this iteration. False on every iteration where the
    /// caller has already executed for the same index value, including
    /// when the latest CV read failed and we're sitting on a previously
    /// locked-in scene.
    pub(crate) needs_exec: bool,
}

pub(crate) fn tick_scene_state(
    last_screen_scene: Option<u32>,
    current_scene_index: usize,
    executed_scene_index: Option<usize>,
    scene_m: Option<u32>,
) -> SceneTick {
    // Three update paths for `current_scene_index`:
    //
    // 1. First successful read (no prior `last_screen_scene`): snap the
    //    index to `scene_m - 1` so the runner aligns with whatever
    //    scene the screen is actually on. This handles the user
    //    starting the runner mid-quest (e.g. screen already shows 2/3
    //    on the first poll) — without the snap we would execute
    //    config block 0 for the actual scene 2 and only advance on the
    //    *next* observed transition.
    // 2. Subsequent transition (`prev → curr` with both Some and
    //    different): move by as many waves as the screen did. A wave can
    //    end before its HUD was read, and its commands must not be used on
    //    the next one. A smaller number still counts as one step.
    // 3. Anything else (failed read, same `m` re-read, no read yet):
    //    leave the index alone.
    let next_index = match (last_screen_scene, scene_m) {
        (None, Some(curr)) => curr.saturating_sub(1) as usize,
        (Some(prev), Some(curr)) if prev != curr => {
            current_scene_index + curr.saturating_sub(prev).max(1) as usize
        }
        _ => current_scene_index,
    };
    let next_last = if scene_m.is_some() {
        scene_m
    } else {
        last_screen_scene
    };
    SceneTick {
        last_screen_scene: next_last,
        current_scene_index: next_index,
        needs_exec: executed_scene_index != Some(next_index),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HudReadGate {
    Ready,
    Waiting { started_at: Instant },
    TimedOut,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AttackScreenWaitGate {
    NotWaiting,
    Waiting,
    TimedOut,
}

pub(crate) fn attack_screen_wait_gate(
    wait_started: Option<Instant>,
    now: Instant,
    timeout: Duration,
) -> AttackScreenWaitGate {
    let Some(started_at) = wait_started else {
        return AttackScreenWaitGate::NotWaiting;
    };
    if now.duration_since(started_at) >= timeout {
        AttackScreenWaitGate::TimedOut
    } else {
        AttackScreenWaitGate::Waiting
    }
}

pub(crate) fn post_attack_hud_read_gate(
    advanced_mode: bool,
    attack_returned_after_submit: bool,
    screen_scene: Option<(u32, u32)>,
    wait_started: Option<Instant>,
    now: Instant,
    timeout: Duration,
) -> HudReadGate {
    if advanced_mode || !attack_returned_after_submit || screen_scene.is_some() {
        return HudReadGate::Ready;
    }

    hud_read_wait_gate(wait_started.unwrap_or(now), now, timeout)
}

fn hud_read_wait_gate(started_at: Instant, now: Instant, timeout: Duration) -> HudReadGate {
    if now.duration_since(started_at) >= timeout {
        HudReadGate::TimedOut
    } else {
        HudReadGate::Waiting { started_at }
    }
}
