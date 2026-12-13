//! Separate display classifications from transitions that can authorize input.
use super::*;

#[derive(Default)]
pub(super) struct ScreenDebouncer {
    result: Option<Screen>,
    since: Option<Instant>,
    seen: Vec<Screen>,
}

impl ScreenDebouncer {
    pub(super) fn previous(&self, fallback: Screen) -> Screen {
        self.result.unwrap_or(fallback)
    }

    pub(super) fn observe(
        &mut self,
        raw: Screen,
        single_chapter: bool,
        now: Instant,
        budget: Duration,
    ) -> AutomationResult<Screen> {
        // A single-entry worker cannot start a new battle from its own results.
        // Even a stale attack button is not sufficient proof of another entry.
        // APRecovery stays visible to the resource guard unconditionally.
        let screen = if single_chapter
            && self.result.is_some()
            && matches!(
                raw,
                Screen::Battle
                    | Screen::Attack
                    | Screen::TeamConfirm
                    | Screen::TeamChange
                    | Screen::SupportSelect
                    | Screen::ServantSelect
                    | Screen::OwnedGrandCePopup
                    | Screen::RankUpQuest
            ) {
            Screen::Unknown
        } else {
            raw
        };
        self.result = update_post_result_latch(self.result, screen);
        if self.result.is_none() {
            self.since = None;
            self.seen.clear();
        } else if single_chapter {
            // New settlement pages represent forward progress. Repeated or
            // alternating stale labels must not renew the deadline forever.
            if is_battle_result_screen(screen) && !self.seen.contains(&screen) {
                self.seen.push(screen);
                self.since = Some(now);
            } else if self
                .since
                .is_some_and(|start| now.saturating_duration_since(start) >= budget)
            {
                return Err("结算画面长时间未推进，已暂停并保留现场".into());
            }
        }
        Ok(screen)
    }
}
