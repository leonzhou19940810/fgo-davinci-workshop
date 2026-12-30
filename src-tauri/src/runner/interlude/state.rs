//! Interlude state transitions and identity rules.

use super::*;

impl Attempt {
    pub(super) fn new(before: u8) -> Self {
        Self {
            before,
            entry_retry: None,
            start_confirmed: false,
            story_seen: false,
            battle_seen: false,
            result_seen: false,
            quest_cleared: false,
        }
    }

    pub(super) fn schedule_entry_retry(&mut self, screen: Screen, now: Instant) {
        self.entry_retry = Some(QuestEntryRetry {
            screen,
            due_at: now + QUEST_ENTRY_RETRY_INTERVAL,
        });
    }

    pub(super) fn entry_retry_due(self, screen: Screen, now: Instant) -> bool {
        self.entry_retry
            .is_some_and(|retry| retry.screen == screen && now >= retry.due_at)
    }

    pub(super) fn observe_entry_screen(&mut self, screen: Screen) {
        if !matches!(
            screen,
            Screen::InterludeList | Screen::InterludeMap | Screen::Unknown
        ) {
            self.entry_retry = None;
        }
    }

    pub(super) fn entry_retry_row(
        self,
        rows: &[InterludeRow],
        identity: InterludeIdentity,
    ) -> Option<&InterludeRow> {
        unique_target(rows, identity).filter(|row| {
            row.kind == InterludeRowKind::Quest
                && row.actionable
                && !row.restricted
                && row.progress == Some(self.before)
        })
    }

    pub(super) fn can_verify_progress(self) -> bool {
        self.result_seen || (self.story_seen && !self.battle_seen)
    }

    pub(super) fn progressed(self, current: Option<u8>) -> bool {
        self.can_verify_progress() && current.is_some_and(|value| value > self.before)
    }

    pub(super) fn completed_battle(self) -> bool {
        self.result_seen || (self.quest_cleared && self.battle_seen)
    }

    pub(super) fn can_continue_unclassified_settlement(self) -> bool {
        self.result_seen || self.quest_cleared
    }

    pub(super) fn can_probe_localized_completion(self, server: Server) -> bool {
        server == Server::Cn && (self.can_verify_progress() || self.quest_cleared)
    }
}

impl InterludeRuntime {
    pub(crate) fn new(config: InterludeWorkflowConfig) -> Self {
        Self {
            config,
            phase: InterludePhase::Starting,
            active: None,
            attempt: None,
            skipped: Vec::new(),
            seek_top: matches!(config, InterludeWorkflowConfig::All),
            scanned_from_top: false,
            empty_map_checked: false,
            last_row: None,
            waited: 0,
            waiting_since: None,
            scroll_page: Vec::new(),
            unchanged_swipes: 0,
            skip_confirm_sent: false,
            skip_confirm_waits: 0,
            skip_confirm_attempts: 0,
            story_skip_stalls: 0,
            story_choice_taps: 0,
            ap_recovery_before: None,
            unlock_samples: UnlockSamples::default(),
        }
    }

    pub(super) fn transition(&mut self, phase: InterludePhase) {
        self.phase = phase;
        self.last_row = None;
        self.waited = 0;
        self.scroll_page.clear();
        self.unchanged_swipes = 0;
    }

    pub(super) fn start_at(&mut self, screen: Screen) -> bool {
        let phase = match (self.config, screen) {
            (_, Screen::InterludeList) => InterludePhase::List,
            (InterludeWorkflowConfig::Single(identity), Screen::InterludeMap) => {
                self.active = Some(identity);
                InterludePhase::Map
            }
            (InterludeWorkflowConfig::All, screen) if is_battle_takeover_entry(screen) => {
                InterludePhase::CurrentBattle {
                    battle_seen: false,
                    result_seen: false,
                }
            }
            _ => return false,
        };
        self.transition(phase);
        true
    }

    pub(super) fn observe_battle_takeover(
        &mut self,
        screen: Screen,
    ) -> Option<BattleTakeoverAction> {
        let InterludePhase::CurrentBattle {
            battle_seen,
            result_seen,
        } = &mut self.phase
        else {
            return None;
        };

        let action = if is_battle_result_screen(screen) {
            *result_seen = true;
            BattleTakeoverAction::Continue
        } else if screen == Screen::Unknown {
            BattleTakeoverAction::Continue
        } else if *result_seen || (*battle_seen && screen == Screen::InterludeCompletion) {
            BattleTakeoverAction::Finish
        } else if is_battle_takeover_entry(screen)
            || matches!(
                screen,
                Screen::Attack | Screen::ServantSelect | Screen::APRecovery
            )
        {
            *battle_seen |= matches!(screen, Screen::Battle | Screen::Attack);
            BattleTakeoverAction::Continue
        } else {
            BattleTakeoverAction::GuideToList
        };
        Some(action)
    }

    pub(super) fn start_guidance(&self) -> &'static str {
        match self.config {
            InterludeWorkflowConfig::All => BATCH_START_GUIDANCE,
            InterludeWorkflowConfig::Single(_) => "请从幕间物语总列表或所选关卡所在地图启动",
        }
    }

    /// The quest itself is over and only its rewards may still be on screen.
    pub(in crate::runner) fn settling(&self) -> bool {
        self.attempt
            .is_some_and(|attempt| attempt.quest_cleared || attempt.can_verify_progress())
    }

    pub(in crate::runner) fn pending_start_guidance(&self) -> Option<&'static str> {
        matches!(self.phase, InterludePhase::Starting).then(|| self.start_guidance())
    }

    pub(super) fn stable(&mut self, row: &InterludeRow) -> bool {
        let stable = self.last_row.as_ref().is_some_and(|previous| {
            same_interlude(previous.identity, row.identity)
                && (previous.region.y - row.region.y).abs() < 0.005
                && previous.progress == row.progress
                && previous.kind == row.kind
                && previous.actionable == row.actionable
                && previous.restricted == row.restricted
        });
        self.last_row = Some(row.clone());
        stable
    }

    pub(super) fn selected_target(&self) -> Option<InterludeIdentity> {
        self.active.or(match self.config {
            InterludeWorkflowConfig::Single(identity) => Some(identity),
            InterludeWorkflowConfig::All => None,
        })
    }

    pub(super) fn wait_for_map_rows(&self, view: &InterludeRows) -> bool {
        matches!(self.phase, InterludePhase::LoadingMapRows)
            && self.waited < MAP_ROWS_LOAD_POLLS
            && self
                .active
                .and_then(|identity| unique_target(&view.rows, identity))
                .is_none()
    }

    pub(super) fn retry_list_return_due(&self) -> bool {
        self.waited > 0 && self.waited % LIST_RETURN_RETRY_POLLS == 0
    }

    pub(super) fn check_map_return(&mut self, view: &InterludeRows) -> MapReturnAction {
        if self.empty_map_checked {
            if let Some(row) = self
                .active
                .and_then(|identity| unique_target(&view.rows, identity))
            {
                if self.stable(row) && self.waited >= LIST_RETURN_RETRY_POLLS {
                    self.empty_map_checked = false;
                    self.transition(InterludePhase::Map);
                    return MapReturnAction::ContinueQuest;
                }
                return MapReturnAction::Wait;
            }
            self.last_row = None;
        }
        if self.retry_list_return_due() {
            MapReturnAction::RetryReturn
        } else {
            MapReturnAction::Wait
        }
    }

    pub(super) fn start_list_scan(&mut self, finished: Option<InterludeIdentity>) {
        self.skipped.extend(finished);
        self.active = None;
        self.attempt = None;
        self.unlock_samples = UnlockSamples::default();
        self.empty_map_checked = false;
        self.seek_top = true;
        self.scanned_from_top = false;
        self.skip_confirm_sent = false;
        self.skip_confirm_waits = 0;
        self.skip_confirm_attempts = 0;
        self.story_skip_stalls = 0;
        self.story_choice_taps = 0;
        self.transition(InterludePhase::List);
    }

    pub(super) fn list_candidate<'a>(&self, rows: &'a [InterludeRow]) -> Option<&'a InterludeRow> {
        if let Some(identity) = self.selected_target() {
            return unique_target(rows, identity);
        }
        rows.iter().find(|row| {
            row.actionable
                && !row.restricted
                && !self
                    .skipped
                    .iter()
                    .any(|identity| same_interlude(*identity, row.identity))
        })
    }
}

pub(super) fn signature_distance(left: [u32; 4], right: [u32; 4]) -> u32 {
    left.into_iter()
        .zip(right)
        .map(|(a, b)| (a ^ b).count_ones())
        .sum()
}

pub(super) fn same_interlude(left: InterludeIdentity, right: InterludeIdentity) -> bool {
    signature_distance(left.portrait, right.portrait) <= 20
        && signature_distance(left.title, right.title) <= 23
}

pub(super) fn unique_target(
    rows: &[InterludeRow],
    target: InterludeIdentity,
) -> Option<&InterludeRow> {
    let mut candidates = rows
        .iter()
        .filter(|row| same_interlude(row.identity, target));
    let first = candidates.next()?;
    candidates.next().is_none().then_some(first)
}

pub(super) fn is_battle_takeover_entry(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::SupportSelect
            | Screen::TeamConfirm
            | Screen::TeamChange
            | Screen::OwnedGrandCePopup
            | Screen::Battle
    ) || is_battle_result_screen(screen)
}
