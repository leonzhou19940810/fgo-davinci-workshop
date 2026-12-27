use super::*;

/// Minimum fast-poll budget (~65s at 160ms+CV per poll) after battle result
/// screens so slow 3D chapter-map reloads (e.g. OC4 / LB7) do not time out at
/// ~27s when `ACTIVE_SCREEN_POLL_INTERVAL` is active.
pub(in crate::runner) const POST_RESULT_UNKNOWN_MIN_TIMEOUT_POLLS: u32 = 240;

pub(in crate::runner) fn unknown_screen_timeout_for_context(
    base_timeout: u32,
    after_battle_result: bool,
    chapter_clear: bool,
) -> u32 {
    if after_battle_result && chapter_clear {
        base_timeout.max(POST_RESULT_UNKNOWN_MIN_TIMEOUT_POLLS)
    } else {
        base_timeout
    }
}

/// Three noble phantasms in a row, then the wave clear, on a slow computer. A
/// report of 2026-12-26 shows a chain of more than 70s that was still playing.
pub(in crate::runner) const ATTACK_ANIMATION_ALLOWANCE: Duration = Duration::from_secs(180);
/// Same as the wait after a start from the team page.
pub(in crate::runner) const BATTLE_LOAD_ALLOWANCE: Duration =
    Duration::from_millis(500 * BATTLE_LOAD_MIN_TIMEOUT_POLLS as u64);

/// The user's legacy setting is in nominal 500 ms units. The old post-result
/// floor of 240 fast polls represented about 65s, including recognition time.
/// Neither a faster stream nor an extra CV probe changes these budgets.
pub(in crate::runner) fn unknown_screen_budget(
    base: u32,
    after_result: bool,
    chapter: bool,
) -> Duration {
    let configured = POLL_INTERVAL.saturating_mul(base);
    // 65 s / 240 nominal observations, rounded up to avoid shortening the floor.
    let fast_units = unknown_screen_timeout_for_context(base, after_result, chapter);
    configured.max(Duration::from_millis(271).saturating_mul(fast_units))
}

pub(in crate::runner) fn unknown_screen_wait_message(
    server: Server,
    unknown_count: u32,
    timeout: u32,
) -> String {
    let server_label = server.label();
    format!("等待识别画面[{server_label}]... ({unknown_count}/{timeout})")
}

pub(in crate::runner) fn support_search_screen_exited(previous: Screen, current: Screen) -> bool {
    previous == Screen::SupportSelect
        && current != Screen::SupportSelect
        && current != Screen::Unknown
}

pub(in crate::runner) fn support_select_entry_wait(
    previous: Screen,
    current: Screen,
) -> Option<Duration> {
    (current == Screen::SupportSelect && previous != Screen::SupportSelect)
        .then_some(Duration::from_secs(2))
}

pub(in crate::runner) fn needs_opening_confirmation(
    battle: &BattleState,
    scene: Option<u32>,
    attack_returned_after_submit: bool,
) -> bool {
    !attack_returned_after_submit
        && battle.executed_turn_key.is_none()
        && battle.executed_scene_index.is_none()
        && battle.current_scene_index == 0
        && battle.current_turn_index == 0
        && scene.is_none_or(|wave| wave == 1)
}
