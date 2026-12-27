//! One verified batch of embers. The full-inventory relief of a farm and the
//! servant enhancement on the home page share this path, including the receipt
//! that is saved before anything is spent.
use super::*;
use crate::device_operation::DeviceHold;
use crate::models::{EmberTarget, InventoryEnhanceSettings};
use std::sync::atomic::AtomicBool;
use tauri::async_runtime::block_on;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PendingBatch {
    pub(super) index: usize,
    pub(super) batch: EmberBatch,
    pub(super) held: u64,
}

pub(super) enum Submitted {
    Confirmed,
    /// The final confirmation was not tapped, so nothing was spent.
    NotSent(String),
}

pub(super) trait FeedGame {
    type Task;
    fn check(&self, task: &Self::Task) -> Result<(), String>;
    fn restore(&mut self, target: &EmberTarget) -> Result<(), String>;
    fn prepare(
        &mut self,
        target: &EmberTarget,
        goal: u32,
        preserve: bool,
    ) -> Result<Option<EmberBatch>, String>;
    fn balance(&mut self, batch: &EmberBatch, reserve: u64) -> Result<u64, String>;
    fn submit(&mut self, intent: &PendingBatch) -> Result<Submitted, String>;
    /// Takes back the receipt of a batch that was not sent.
    fn withdraw(&mut self, task: &mut Self::Task) -> Result<(), String>;
    fn readback(
        &mut self,
        previous: &EmberTarget,
        goal: u32,
        payment: Payment,
        sent: &EmberBatch,
    ) -> Result<EmberReadback, String>;
}

/// The queue is fed in order. A servant at the wanted level or at the current
/// cap is passed over.
pub(super) fn next_target(
    policy: &InventoryEnhanceSettings,
    goal: u32,
) -> Option<(usize, EmberTarget)> {
    policy
        .targets
        .iter()
        .enumerate()
        .find(|(_, t)| t.current < t.cap.min(goal))
        .map(|(i, t)| (i, t.clone()))
}

pub(super) fn out_of_stock(preserve_five_star: bool) -> &'static str {
    if preserve_five_star {
        "没有可用的四星种火，已保留五星种火"
    } else {
        "没有可用的四星或五星种火，请手动清理从者背包"
    }
}

/// A verified batch, without the embers a great success gave back.
pub(super) struct Fed {
    pub(super) next: EmberTarget,
    pub(super) cards: u64,
    pub(super) qp: u64,
}

/// `record` saves the receipt. After it, an error leaves the result for the player
/// to check, unless the batch is known not to have been sent.
pub(super) fn feed_batch<G: FeedGame>(
    game: &mut G,
    task: &mut G::Task,
    (index, target): (usize, &EmberTarget),
    goal: u32,
    policy: &InventoryEnhanceSettings,
    restore: bool,
    ready: &mut Option<ReadyBatch>,
    record: impl FnOnce(&mut G, &mut G::Task, &PendingBatch) -> Result<(), String>,
) -> Result<Option<Fed>, String> {
    if restore {
        game.restore(target)?;
    }
    let goal = goal.min(target.cap);
    game.check(task)?;
    let prepared = match ready.take() {
        Some(next) if !restore && next.batch.goal == goal => Some((next.batch, Some(next.held))),
        _ => game
            .prepare(target, goal, policy.preserve_five_star)?
            .map(|batch| (batch, None)),
    };
    let Some((batch, held)) = prepared else {
        return Ok(None);
    };
    if !target.matches_batch(&batch)
        || batch.goal != goal
        || !(1..=20).contains(&batch.stars.len())
        || batch.experience == 0
        || !batch
            .stars
            .iter()
            .all(|&n| n == 4 || (!policy.preserve_five_star && n == 5))
        || batch.stars.iter().any(|&n| n != batch.stars[0])
    {
        return Err("从者、素材星级或数量与授权不符，未提交强化".into());
    }
    // The balance behind a batch from 自动配置 was read together with it.
    let held = match held {
        Some(held) => held,
        None => game.balance(&batch, policy.min_qp_reserve)?,
    };
    check_balance(held, batch.qp, policy.min_qp_reserve)?;
    game.check(task)?;
    let intent = PendingBatch { index, batch, held };
    record(game, task, &intent)?;
    game.check(task)?;
    if let Submitted::NotSent(reason) = game.submit(&intent)? {
        game.withdraw(task)?;
        return Err(reason);
    }
    game.check(task)?;
    let payment = Payment {
        held: intent.held,
        cards: intent.batch.stars.len() as u64,
        qp: intent.batch.qp,
    };
    let read = game.readback(target, goal, payment, &intent.batch)?;
    let next = cn_ember_workflow::verified_readback(target, read.target)?;
    game.check(task)?;
    let (cards, qp) = read.spent.ok_or("强化后的 QP 未能核对，请在游戏里核对")?;
    *ready = read.ready;
    Ok(Some(Fed { next, cards, qp }))
}

/// The game side of `FeedGame`. `stop` ends a search or a preparation at once.
/// `commit_stop` applies while a batch is sent and its result is read.
pub(super) struct FeedDevice {
    pub(super) app: crate::ProfileApp,
    pub(super) serial: String,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) commit_stop: Arc<AtomicBool>,
    /// Set by a task that keeps the device between its batches.
    pub(super) hold: Option<DeviceHold>,
}

impl FeedDevice {
    fn wait<F: std::future::Future>(&self, work: F) -> F::Output {
        match &self.hold {
            Some(hold) => block_on(hold.run(work)),
            None => block_on(work),
        }
    }
    pub(super) fn restore(&self, target: &EmberTarget) -> Result<(), String> {
        let level = self.wait(restore_cn_ember_target(
            self.app.clone(),
            target.clone(),
            self.stop.clone(),
        ))?;
        if level.current != target.current
            || level.cap != target.cap
            || level.remaining != Some(target.remaining)
        {
            return Err("强化目标等级或经验已变化，请重新记录".into());
        }
        Ok(())
    }
    pub(super) fn prepare(
        &self,
        goal: u32,
        preserve: bool,
    ) -> Result<Option<EmberBatch>, String> {
        self.wait(prepare_inventory_batch(
            self.app.clone(),
            goal,
            InventorySelection {
                serial: self.serial.clone(),
                preserve_five_star: preserve,
                cancelled: self.stop.clone(),
            },
        ))
    }
    pub(super) fn balance(&self, batch: &EmberBatch, reserve: u64) -> Result<u64, String> {
        self.wait(verify_inventory_balance(
            self.app.clone(),
            batch.clone(),
            self.serial.clone(),
            reserve,
            self.stop.clone(),
        ))
    }
    pub(super) fn submit(&self, intent: &PendingBatch) -> Result<Submitted, String> {
        let sent = Arc::new(AtomicBool::new(false));
        let result = self.wait(apply_verified_batch(
            self.app.clone(),
            intent.batch.clone(),
            self.commit_stop.clone(),
            Some(self.serial.clone()),
            sent.clone(),
        ));
        match result {
            Ok(_) => Ok(Submitted::Confirmed),
            Err(reason) if !sent.load(std::sync::atomic::Ordering::SeqCst) => {
                Ok(Submitted::NotSent(reason))
            }
            Err(reason) => Err(reason),
        }
    }
    pub(super) fn readback(
        &self,
        previous: &EmberTarget,
        goal: u32,
        payment: Payment,
        sent: &EmberBatch,
    ) -> Result<EmberReadback, String> {
        self.wait(read_cn_ember_after_batch(
            self.app.clone(),
            previous.clone(),
            goal,
            Some((payment, sent.clone())),
            self.commit_stop.clone(),
        ))
    }
    pub(super) fn has_embers(&self, preserve: bool) -> Result<bool, String> {
        self.wait(has_usable_embers(self.app.clone(), preserve, self.stop.clone()))
    }
    pub(super) fn offer_grail(
        &self,
        target: &EmberTarget,
        reserve: u64,
    ) -> Result<GrailOffer, String> {
        self.wait(offer_cn_grail(
            self.app.clone(),
            target.clone(),
            reserve,
            self.stop.clone(),
        ))
    }
    pub(super) fn use_grail(
        &self,
        target: &EmberTarget,
        step: &GrailStep,
    ) -> Result<GrailUse, String> {
        self.wait(use_cn_grail(
            self.app.clone(),
            target.clone(),
            step.clone(),
            self.commit_stop.clone(),
        ))
    }
}
