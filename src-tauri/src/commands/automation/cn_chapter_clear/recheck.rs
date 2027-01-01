//! Presses 「重新核对并继续」 by itself after a stop that only failed to read the screen.
use super::{
    resume_manual, ChapterClearMode, ChapterClearStage, ChapterClearWorkflowStore, Control,
    ManualAction, Saved,
};
use crate::sync_util::MutexExt;
use std::sync::atomic::Ordering;
use std::time::Duration;


/// Seconds before each try. Loading, moving maps and effects are over by then.
const WAITS: [u64; 3] = [5, 15, 30];

/// A reason with one of these is about spending, a battle or the team. It waits for a person.
const NEEDS_A_PERSON: [&str; 16] = [
    "AP", "体力", "费用", "消耗", "苹果", "果实", "圣晶石", "令咒", "续关", "复活", "败", "撤退",
    "战斗", "编成", "编队", "队伍",
];

pub(super) struct Recheck {
    /// Workflow, quest and work done. Any progress starts a new count.
    at: (String, Option<u32>, usize, u32),
    tries: usize,
    waiting: bool,
}

/// What the run looked like when the wait began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ticket {
    pub(super) wait: Duration,
    generation: u64,
    device: u64,
    /// Counts every task that took the game. Another one in between moved it elsewhere.
    game: u64,
}

impl Ticket {
    /// Checked under the lock that starts the run. A stop or another device between the
    /// end of the wait and that lock must still win.
    pub(super) fn check(
        &self,
        state: &Control,
        saved: &Saved,
        device: u64,
        game: u64,
    ) -> Result<(), String> {
        let same = state.generation == self.generation
            && (device, game) == (self.device, self.game)
            && !state.cancel.load(Ordering::Relaxed)
            && saved.may_look_again();
        same.then_some(()).ok_or_else(|| "任务或设备已变化，不再自动重新核对".into())
    }
}

impl Recheck {
    pub(super) fn notice(&self) -> Option<String> {
        self.waiting.then(|| {
            let (wait, all) = (WAITS[self.tries - 1], WAITS.len());
            format!("（{wait} 秒后自动重新核对，第 {}/{all} 次）", self.tries)
        })
    }
}

impl Saved {
    /// Called with the stage the run was in when it stopped. While scanning, nothing has
    /// been entered yet, so looking again costs nothing.
    pub(super) fn note_read_failure(&mut self, message: &str) {
        let reading = self.workflow.stage == ChapterClearStage::Scanning
            && !NEEDS_A_PERSON.iter().any(|word| message.contains(word));
        self.read_failure = reading.then(|| message.to_owned());
    }

    fn may_look_again(&self) -> bool {
        let w = &self.workflow;
        // The open list and map modes remember, only while they run, which quest was cut
        // short and which squares were tried. They also stop where a chapter ends.
        // A fixed list of quests reads all it needs from the game again.
        let fixed_list = match w.mode {
            ChapterClearMode::Free | ChapterClearMode::FreeQueue | ChapterClearMode::StoryChapter => true,
            ChapterClearMode::StoryPush => w.chapter_id != 0,
            ChapterClearMode::StoryList => false,
        };
        fixed_list
            && w.stage == ChapterClearStage::Paused
            && self.read_failure.as_ref() == Some(&w.message)
            && !self.needs_manual_confirmation()
            && !self.awaiting_verification
            && self.pending_bond_observations.is_empty()
            && (self.attempt_id.is_none() || self.attempt_id == self.counted_attempt)
            && self.rotation_blocked().is_none()
            && w.unread_ap_pause.is_none()
            && w.waiting_ap.is_none()
            && !w.paused_in_battle
            && !w.paused_by_activity_end
    }
}

/// How long to wait before looking again, or None to leave it to the user.
pub(super) fn plan(
    state: &mut Control,
    paused_by_manual_stop: bool,
    device: u64,
    game: u64,
) -> Option<Ticket> {
    let before = state.recheck.take();
    let saved = state.current.as_ref()?;
    if paused_by_manual_stop
        || state.scheduler_binding.is_some()
        || state.cancel.load(Ordering::Relaxed)
        || !saved.may_look_again()
    {
        return None;
    }
    let w = &saved.workflow;
    let done = w.quests.iter().filter(|q| q.status.done()).count();
    let at = (w.id.clone(), w.current_quest_id, done, w.battle_runs);
    let tries = before.filter(|b| b.at == at).map_or(1, |b| b.tries + 1);
    if tries > WAITS.len() {
        return None;
    }
    state.recheck = Some(Recheck { at, tries, waiting: true });
    Some(Ticket {
        wait: Duration::from_secs(WAITS[tries - 1]),
        generation: state.generation,
        device,
        game,
    })
}

/// The user may continue, stop or start something else while this waits. Any of them wins.
fn due(state: &mut Control, id: &str) -> bool {
    let same = !state.working
        && state.current.as_ref().is_some_and(|s| s.workflow.id == id && s.may_look_again());
    match &mut state.recheck {
        Some(recheck) if recheck.waiting => {
            recheck.waiting = false;
            same
        }
        _ => false,
    }
}

pub(super) fn later(app: crate::ProfileApp, id: String, ticket: Ticket) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(ticket.wait).await;
        let store = app.state::<ChapterClearWorkflowStore>();
        {
            let mut state = store.0.lock_or_recover();
            if state.generation != ticket.generation || !due(&mut state, &id) {
                return;
            }
        }
        let resumed = resume_manual(app.clone(), id, None, ManualAction::Continue, Some(ticket));
        if let Err(error) = resumed {
            eprintln!("[chapter clear] 自动重新核对未能开始：{error}");
            let mut state = store.0.lock_or_recover();
            let view = state.live_view(&app);
            let notice = super::runtime::standalone_notification(&state, false);
            drop(state);
            if let Some(view) = view {
                let _ = app.emit("cn-chapter-clear-workflow", view);
            }
            if let Some((event, title, message)) = notice {
                crate::webhook::notify_async(&app, event, title, message);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::workflow::pause;
    use super::*;

    const LOST: &str = "未能读到可定位的地名，请将「朔月」附近的地点移至画面中央";

    fn stopped(stage: ChapterClearStage, reason: &str) -> Control {
        let mut saved = super::super::tests::queue_saved_for_recheck();
        saved.workflow.stage = stage;
        pause(&mut saved, reason.into());
        Control { current: Some(saved), ..Default::default() }
    }

    #[test]
    fn a_screen_that_could_not_be_read_is_looked_at_three_more_times() {
        let mut state = stopped(ChapterClearStage::Scanning, LOST);
        for (tries, wait) in WAITS.into_iter().enumerate() {
            assert_eq!(plan(&mut state, false, 7, 3).unwrap().wait, Duration::from_secs(wait));
            let message = state.view().unwrap().message;
            assert!(message.starts_with(LOST) && message.contains(&format!("第 {}/3 次", tries + 1)));
            // Only the live view counts down. The journal keeps the reason alone.
            assert_eq!(state.current.as_ref().unwrap().workflow.message, LOST);
            let id = state.current.as_ref().unwrap().workflow.id.clone();
            assert!(due(&mut state, &id));
            assert!(!due(&mut state, &id), "one wait starts one run");
        }
        assert_eq!(plan(&mut state, false, 7, 3), None);
        assert_eq!(state.view().unwrap().message, LOST);
    }

    #[test]
    fn progress_starts_a_new_count() {
        let mut state = stopped(ChapterClearStage::Scanning, LOST);
        for _ in WAITS {
            plan(&mut state, false, 7, 3).unwrap();
        }
        state.current.as_mut().unwrap().workflow.battle_runs += 1;
        assert_eq!(plan(&mut state, false, 7, 3).unwrap().wait, Duration::from_secs(WAITS[0]));
    }

    #[test]
    fn a_stop_that_may_have_cost_something_waits_for_the_user() {
        use ChapterClearStage::*;
        for stage in [Entering, Battling, Verifying] {
            assert_eq!(plan(&mut stopped(stage, LOST), false, 7, 3), None, "{stage:?}");
        }
        for reason in [
            "关卡「朔月」费用没读准（读到 0，上限 40 AP）",
            "检测到 AP 恢复弹窗",
            "检测到续关或资源消耗确认，已阻止误触",
            "检测到游戏当前正处于战斗画面",
            "地图出现其他弹窗：使用圣晶石",
        ] {
            assert_eq!(plan(&mut stopped(Scanning, reason), false, 7, 3), None, "{reason}");
        }
        type Change = fn(&mut Saved);
        let changes: [Change; 6] = [
            |s| s.awaiting_verification = true,
            |s| s.attempt_id = Some("open".into()),
            |s| s.pending_special_quest_id = Some(1),
            |s| s.workflow.paused_in_battle = true,
            |s| s.workflow.paused_by_activity_end = true,
            |s| s.workflow.stage = Stopped,
        ];
        for (i, change) in changes.into_iter().enumerate() {
            let mut state = stopped(Scanning, LOST);
            change(state.current.as_mut().unwrap());
            assert_eq!(plan(&mut state, false, 7, 3), None, "change {i}");
        }
    }

    #[test]
    fn a_stop_by_hand_and_a_scheduled_run_are_left_alone() {
        assert_eq!(plan(&mut stopped(ChapterClearStage::Scanning, LOST), true, 7, 3), None);
        let mut state = stopped(ChapterClearStage::Scanning, LOST);
        state.scheduler_binding = Some(("task".into(), Default::default()));
        assert_eq!(plan(&mut state, false, 7, 3), None);
        let state = stopped(ChapterClearStage::Scanning, LOST);
        state.cancel.store(true, Ordering::Relaxed);
        let mut state = state;
        assert_eq!(plan(&mut state, false, 7, 3), None);
    }

    #[test]
    fn whatever_the_user_does_before_the_run_starts_wins() {
        let fresh = || {
            let mut state = stopped(ChapterClearStage::Scanning, LOST);
            let ticket = plan(&mut state, false, 7, 3).unwrap();
            (state, ticket)
        };
        let check = |state: &Control, ticket: Ticket, device| {
            ticket.check(state, state.current.as_ref().unwrap(), device, 3)
        };
        let (state, ticket) = fresh();
        assert_eq!(check(&state, ticket, 7), Ok(()));
        // Choosing the same device again counts as a change too.
        assert!(check(&state, ticket, 8).is_err());
        // So does another task that moved the game meanwhile.
        assert!(ticket.check(&state, state.current.as_ref().unwrap(), 7, 4).is_err());

        type Change = fn(&mut Control);
        let changes: [Change; 3] = [
            |s| s.generation += 1,
            |s| s.cancel.store(true, Ordering::Relaxed),
            |s| s.current.as_mut().unwrap().mark_stopped(),
        ];
        for (i, change) in changes.into_iter().enumerate() {
            let (mut state, ticket) = fresh();
            // The wait is over and its lock released when the user acts.
            let id = state.current.as_ref().unwrap().workflow.id.clone();
            assert!(due(&mut state, &id));
            change(&mut state);
            assert!(check(&state, ticket, 7).is_err(), "change {i}");
        }
        let (mut state, _) = fresh();
        let id = state.current.as_ref().unwrap().workflow.id.clone();
        state.working = true;
        assert!(!due(&mut state, &id));
    }

    #[test]
    fn only_runs_with_a_fixed_list_of_quests_look_again() {
        use ChapterClearMode::*;
        for (mode, chapter, again) in [
            (Free, 404, true),
            (FreeQueue, 404, true),
            (StoryChapter, 9135, true),
            (StoryPush, 405, true),
            // 「当前地图快速续推」 asks before it goes on to the next chapter.
            (StoryPush, 0, false),
            (StoryList, 0, false),
            (StoryList, 9136, false),
        ] {
            let mut state = stopped(ChapterClearStage::Scanning, LOST);
            let workflow = &mut state.current.as_mut().unwrap().workflow;
            (workflow.mode, workflow.chapter_id) = (mode, chapter);
            assert_eq!(plan(&mut state, false, 7, 3).is_some(), again, "{mode:?} {chapter}");
        }
    }
}
