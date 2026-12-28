//! Free quests: eat one configured apple when the tapped quest costs more AP than is left.
use super::*;
use crate::commands::automation::cn_chapter::CardEntry;
use crate::commands::automation::cn_chapter_clear::story_phase::StoryPhaseRoute;
use crate::runner::StoryApRecoveryOutcome;

const NO_APPLE_LEFT: &str = "体力不足，队伍里设置的苹果已用完或达到上限，已暂停。等体力恢复后点「重新核对并继续」。想多用苹果，请改好队伍设置后停止，再重新开始";
const NOT_ALLOWED: &str = "体力不足，本次没有开启自动吃苹果，已暂停。等体力恢复后点「重新核对并继续」";

const UNCONFIRMED: &str = "已确认使用苹果，但弹窗没有关闭，请核对游戏画面";

pub(super) enum Refill {
    /// The support list of the tapped quest is open.
    Arrived,
    /// Refilled, but the quest did not open. Check the list again.
    Relist,
    /// The workflow has been paused.
    Halted,
}

impl Saved {
    fn free_refill(
        &mut self,
        view: &ChapterQuestObservation,
    ) -> Result<(RunConfig, StoryPhaseRoute), String> {
        if !self.allows_apples() {
            return Err(NOT_ALLOWED.into());
        }
        let (Some(progress), Some(total)) = (view.progress, view.total) else {
            return Err("未读清剩余首通阶段，请核对后重试".into());
        };
        let mut route = self.free_refill_route((view.quest_id, progress, total));
        let config = self
            .apple_step_config(&mut route)
            .ok_or(NO_APPLE_LEFT)?;
        Ok((config, route))
    }
}

/// The dialog is already open. Every apple is journaled before it is confirmed,
/// and each first-clear phase shares the story workflow's cap of three.
pub(super) async fn refill_for_entry(
    port: &mut impl Port,
    view: &ChapterQuestObservation,
    ap: u32,
) -> Result<Refill, String> {
    loop {
        port.release_navigation();
        let mut saved = port.read()?;
        let (config, mut route) = match saved.free_refill(view) {
            Ok(step) => step,
            Err(reason) => return halt(port, reason).await,
        };
        saved.workflow.message = format!("体力不足 {ap} AP，按队伍设置使用苹果");
        port.save(saved)?;
        let outcome = port.refill(config).await?;
        let mut saved = port.read()?;
        let depleted = outcome.story_ap_recovery
            == Some(StoryApRecoveryOutcome::DepletedOrLimitReached)
            && outcome.error_message.is_none()
            && !outcome.manually_stopped();
        if depleted {
            return halt(port, NO_APPLE_LEFT.into()).await;
        }
        // The runner knows no name for the free quest list. One apple went out, so
        // look for the support list here, or let the queue read the quest card again.
        let unnamed_page = outcome.story_ap_recovery
            == Some(StoryApRecoveryOutcome::UncertainOutcome)
            && outcome.ap_recovery_usage.apples() == 1
            && !outcome.manually_stopped();
        let resumed = if unnamed_page {
            saved.account_story_recovery(&mut route, &outcome)
        } else {
            saved.finish_story_recovery(&mut route, &outcome)
        };
        if resumed {
            saved.workflow.message = format!("已使用 1 个苹果，继续进入「{}」", view.title);
        }
        port.save(saved)?;
        if !resumed {
            return Ok(Refill::Halted);
        }
        match port.after_refill(view, ap).await? {
            Some(CardEntry::Arrived) => return Ok(Refill::Arrived),
            Some(CardEntry::OutOfAp) if unnamed_page => {
                let mut saved = port.read()?;
                pause(&mut saved, outcome.error_message.unwrap_or_else(|| UNCONFIRMED.into()));
                port.save(saved)?;
                return Ok(Refill::Halted);
            }
            Some(CardEntry::OutOfAp) => {}
            None => return Ok(Refill::Relist),
        }
    }
}

async fn halt(port: &mut impl Port, reason: String) -> Result<Refill, String> {
    // Leave the quest list ready for the retry. A missed button must not hide the reason.
    if let Err(error) = port.dismiss_ap_prompt().await {
        eprintln!("[chapter] 关闭 AP 恢复弹窗失败：{error}");
    }
    let mut saved = port.read()?;
    pause(&mut saved, reason);
    port.save(saved)?;
    Ok(Refill::Halted)
}
