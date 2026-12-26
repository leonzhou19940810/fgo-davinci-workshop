//! Budget checks and batch/refill transitions through an injectable continuation port.
#[cfg(test)]
use super::bond::pause_for_bond;
use super::{EmberStage, EmberWorkflow};
use crate::commands::automation::{EmberBatch, EmberTarget};
use crate::runner::RunnerState;

fn allowed(workflow: &EmberWorkflow, batch: &EmberBatch) -> bool {
    workflow.budget.as_ref().is_some_and(|b| {
        !batch.stars.is_empty()
            && batch.stars.len() <= b.max_cards.saturating_sub(workflow.spent_cards)
            && batch.qp <= b.max_qp.saturating_sub(workflow.spent_qp)
    })
}
fn card_limit(workflow: &EmberWorkflow) -> usize {
    workflow
        .budget
        .as_ref()
        .map(|b| b.max_cards.saturating_sub(workflow.spent_cards))
        .filter(|n| *n > 0)
        .unwrap_or(20)
        .min(20)
}

pub(super) fn finished_normally(
    state: &RunnerState,
    completed: u32,
    requested: u32,
    cancelled: bool,
    stop_after: bool,
) -> bool {
    *state == RunnerState::Finished && completed == requested && !cancelled && !stop_after
}
pub(super) trait Continuation {
    fn snapshot(&self) -> Result<EmberWorkflow, String>;
    fn save(&mut self, expected: EmberStage, workflow: EmberWorkflow) -> Result<(), String>;
    async fn restore(&mut self, target: EmberTarget) -> Result<(), String>;
    async fn prepare(&mut self, goal: u32, max_cards: usize) -> Result<Option<EmberBatch>, String>;
    async fn readback(&mut self, target: EmberTarget, goal: u32) -> Result<EmberTarget, String>;
    async fn refill(&mut self, workflow: EmberWorkflow) -> Result<FarmOutcome, String>;
    async fn apply(&mut self, batch: EmberBatch) -> Result<String, String>;
    fn apply_finished(&mut self) {}
    fn failed(&mut self, _error: &str) {}
}
pub(super) enum FarmOutcome {
    Scheduled,
    #[cfg(test)]
    Finished(u32),
    #[cfg(test)]
    Bond(String, u32),
}
async fn return_from_farming(port: &mut impl Continuation, completed: u32) -> Result<(), String> {
    let mut w = port.snapshot()?;
    w.stage = EmberStage::Returning;
    w.completed_runs = completed;
    w.batches_since_farm = 0;
    w.message = "正在返回原从者的强化页".into();
    port.save(EmberStage::Farming, w.clone())?;
    port.restore(w.target.clone()).await?;
    w.stage = EmberStage::PreparingBatch;
    w.message = "正在按目标等级选种火".into();
    port.save(EmberStage::Returning, w)
}
pub(super) async fn continue_farming(
    port: &mut impl Continuation,
    completed: u32,
) -> Result<(), String> {
    return_from_farming(port, completed).await?;
    drive_batches(port, false).await.map(|_| ())
}
pub(in crate::commands::automation) fn verified_readback(
    previous: &EmberTarget,
    mut next: EmberTarget,
) -> Result<EmberTarget, String> {
    if next.portrait.len() != previous.portrait.len()
        || next
            .portrait
            .iter()
            .zip(&previous.portrait)
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum::<u32>()
            > 360 * 4
    {
        return Err("强化后的从者卡面已变化".into());
    }
    next.portrait = previous.portrait.clone();
    validate_readback(previous, &next)?;
    Ok(next)
}

fn validate_readback(previous: &EmberTarget, next: &EmberTarget) -> Result<(), String> {
    if !crate::commands::automation::same_name(&previous.servant, &next.servant)
        || previous.serial != next.serial
        || previous.cap != next.cap
        || next.current < previous.current
        || next.current > next.cap
        || next.portrait != previous.portrait
    {
        return Err("强化后从者身份、等级或上限未能核对，停止后续强化".into());
    }
    if next.current == previous.current && next.remaining >= previous.remaining {
        return Err("强化后经验未增加，请核对结果，后续不会重复提交".into());
    }
    Ok(())
}
async fn commit_one_batch(
    port: &mut impl Continuation,
    expected: EmberStage,
) -> Result<(), String> {
    let mut w = port.snapshot()?;
    let batch = w.batch.clone().ok_or("当前没有待确认的种火")?;
    w.stage = EmberStage::Applying;
    w.message = format!("正在提交第 {} 批强化", w.batches + 1);
    port.save(expected, w.clone())?;
    let result = async {
        port.apply(batch.clone()).await?;
        w.spent_cards = w
            .spent_cards
            .checked_add(batch.stars.len())
            .ok_or("累计素材数超出范围")?;
        w.spent_qp = w.spent_qp.checked_add(batch.qp).ok_or("累计 QP 超出范围")?;
        w.batches += 1;
        w.batches_since_farm += 1;
        w.batch = None;
        w.stage = EmberStage::ReadingResult;
        w.message = "本批已完成，正在核对实际等级和经验".into();
        port.save(EmberStage::Applying, w.clone())?;
        let next = port.readback(w.target.clone(), w.goal).await?;
        let next = verified_readback(&w.target, next)?;
        w.target = next;
        w.stage = EmberStage::PreparingBatch;
        port.save(EmberStage::ReadingResult, w)
    }
    .await;
    if let Err(error) = &result {
        port.failed(error);
    }
    port.apply_finished();
    result
}
async fn drive_batches(
    port: &mut impl Continuation,
    mut approve_once: bool,
) -> Result<EmberWorkflow, String> {
    loop {
        let mut w = port.snapshot()?;
        if w.stage == EmberStage::AwaitingApproval {
            if !approve_once {
                return Ok(w);
            }
            approve_once = false;
            commit_one_batch(port, EmberStage::AwaitingApproval).await?;
            continue;
        }
        if w.stage != EmberStage::PreparingBatch {
            return Err("种火流程当前不能继续强化".into());
        }
        if w.target.current >= w.goal || w.target.current >= w.target.cap {
            w.stage = EmberStage::Completed;
            w.message = format!(
                "{} 已达到{} Lv. {}，共强化 {} 批",
                w.target.servant,
                if w.target.current < w.goal {
                    "当前上限"
                } else {
                    "目标"
                },
                w.target.current,
                w.batches
            );
            port.save(EmberStage::PreparingBatch, w.clone())?;
            return Ok(w);
        }
        let prepared = port.prepare(w.goal.min(w.target.cap), card_limit(&w)).await;
        if let Err(error) = &prepared {
            port.failed(error);
        }
        let Some(batch) = prepared? else {
            let budget_exhausted = w
                .budget
                .as_ref()
                .is_some_and(|b| w.spent_cards >= b.max_cards || w.spent_qp >= b.max_qp);
            if w.batches_since_farm == 0 || budget_exhausted {
                w.stage = EmberStage::AwaitingResources;
                w.message = if budget_exhausted {
                    "累计强化预算已用尽，请核对后重新设置预算"
                } else {
                    "补刷后仍无可用种火，请核对掉落和素材筛选后重新开始"
                }
                .into();
                port.save(EmberStage::PreparingBatch, w.clone())?;
                return Ok(w);
            }
            w.runs = w
                .runs
                .checked_add(w.refill_runs)
                .filter(|_| w.refill_runs > 0)
                .ok_or("补刷计划场数无效")?;
            w.batches_since_farm = 0;
            w.bond_ticket = None;
            w.stage = EmberStage::Farming;
            w.message = format!("种火已用尽，按原计划补刷 {} 场后继续强化", w.refill_runs);
            port.save(EmberStage::PreparingBatch, w.clone())?;
            let refill = port.refill(w.clone()).await;
            if let Err(error) = &refill {
                port.failed(error);
            }
            match refill? {
                FarmOutcome::Scheduled => return Ok(port.snapshot()?),
                #[cfg(test)]
                FarmOutcome::Finished(completed) => {
                    return_from_farming(port, completed).await?;
                    continue;
                }
                #[cfg(test)]
                FarmOutcome::Bond(ticket, completed) => {
                    let next = pause_for_bond(w, ticket, completed)?;
                    port.save(EmberStage::Farming, next.clone())?;
                    return Ok(next);
                }
            }
        };
        if !w.target.matches_batch(&batch) {
            let error = "准备种火时强化对象或等级发生变化，已停止后续强化";
            port.failed(error);
            return Err(error.into());
        }
        let automatic = allowed(&w, &batch);
        w.batch = Some(batch);
        w.stage = if automatic {
            EmberStage::PreparingBatch
        } else {
            EmberStage::AwaitingApproval
        };
        w.message = if automatic {
            "本批在剩余累计预算内，将继续强化"
        } else {
            "本批超出剩余累计预算或未授权，请核对后确认；只授权这一批"
        }
        .into();
        port.save(EmberStage::PreparingBatch, w.clone())?;
        if automatic {
            commit_one_batch(port, EmberStage::PreparingBatch).await?;
        } else {
            return Ok(w);
        }
    }
}
pub(super) async fn apply_batch(port: &mut impl Continuation) -> Result<EmberWorkflow, String> {
    if port.snapshot()?.stage != EmberStage::AwaitingApproval {
        return Err("当前没有待确认的种火".into());
    }
    let result = drive_batches(port, true).await;
    // A stop can arrive while preparing the next batch, after the previous
    // submission released its guard. Release this operation on every exit.
    port.apply_finished();
    result
}
