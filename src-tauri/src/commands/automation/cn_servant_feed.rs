//! Servant enhancement from the home page. It feeds the same kind of queue as
//! the full-inventory relief, but on its own: no battle, no route, no return.
use super::cn_feed::{
    feed_batch, next_target, out_of_stock, Fed, FeedDevice, FeedGame, PendingBatch,
    Submitted,
};
use super::*;
use crate::device_operation::DeviceHold;
use crate::models::{EmberTarget, InventoryEnhanceSettings};
use crate::storage::{read_json_or_default, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FeedStage {
    #[default]
    Idle,
    Running,
    Finished,
    Stopped,
    Failed,
    /// A batch was sent and its result could not be read. Nothing more is sent
    /// until the player has looked at the game.
    NeedsCheck,
}

const HIGHEST_LEVEL: u32 = 120;
fn highest_level() -> u32 {
    HIGHEST_LEVEL
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServantFeed {
    stage: FeedStage,
    message: String,
    policy: InventoryEnhanceSettings,
    /// Feeding goes on until this level, or the current cap if that is lower.
    #[serde(default = "highest_level")]
    goal: u32,
    #[serde(default)]
    batches: u32,
    #[serde(default)]
    cards: u64,
    #[serde(default)]
    qp: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    receipt: Option<PendingBatch>,
    /// Grails are rare and cannot be taken back, so this is off until asked for.
    #[serde(default)]
    use_grails: bool,
    #[serde(default)]
    grails: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grail_receipt: Option<PendingGrail>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingGrail {
    index: usize,
    servant: String,
    step: GrailStep,
}

/// What the page needs. The receipt stays in the journal.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServantFeedView {
    stage: FeedStage,
    message: String,
    policy: InventoryEnhanceSettings,
    goal: u32,
    batches: u32,
    cards: u64,
    qp: u64,
    needs: Option<FeedNeeds>,
    use_grails: bool,
    grails: u32,
    grail_needs: Option<GrailNeed>,
}

/// What the whole queue still needs. The task takes 4 stars first, so a real
/// run lies between the two.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FeedNeeds {
    four_star: EmberNeed,
    five_star: EmberNeed,
}

fn grail_needs(policy: &InventoryEnhanceSettings, goal: u32) -> Option<GrailNeed> {
    let mut sum = GrailNeed::default();
    for t in &policy.targets {
        let need = grails_to_level(t.cap, goal);
        sum.grails += need.grails;
        sum.coins += need.coins;
        sum.qp += need.qp;
    }
    (sum.grails > 0).then_some(sum)
}

fn needs(policy: &InventoryEnhanceSettings, goal: u32, past_caps: bool) -> Option<FeedNeeds> {
    let mut sum: Option<FeedNeeds> = None;
    for t in &policy.targets {
        // A batch never goes past a cap, so every cap on the way ends one.
        let (mut from, mut cap, mut remaining) = (t.current, t.cap, t.remaining);
        loop {
            let to = goal.min(cap);
            if from < to {
                let sum = sum.get_or_insert_default();
                for (total, stars) in [(&mut sum.four_star, 4), (&mut sum.five_star, 5)] {
                    let need = need_to_level(from, to, remaining, stars);
                    total.cards += need.cards;
                    total.batches += need.batches;
                    total.qp += need.qp;
                }
            }
            if !past_caps || cap >= goal.min(HIGHEST_LEVEL) {
                break;
            }
            (from, remaining) = (cap, level_experience(cap));
            cap = next_grail_cap(cap);
        }
    }
    sum
}

impl From<&ServantFeed> for ServantFeedView {
    fn from(feed: &ServantFeed) -> Self {
        Self {
            stage: feed.stage,
            message: feed.message.clone(),
            policy: feed.policy.clone(),
            goal: feed.goal,
            batches: feed.batches,
            cards: feed.cards,
            qp: feed.qp,
            needs: needs(&feed.policy, feed.goal, feed.use_grails),
            use_grails: feed.use_grails,
            grails: feed.grails,
            grail_needs: grail_needs(&feed.policy, feed.goal),
        }
    }
}

impl Default for ServantFeed {
    fn default() -> Self {
        Self {
            stage: FeedStage::Idle,
            message: String::new(),
            // The queue has no switch of its own. Starting it is the consent.
            policy: InventoryEnhanceSettings {
                enabled: true,
                ..Default::default()
            },
            goal: HIGHEST_LEVEL,
            batches: 0,
            cards: 0,
            qp: 0,
            receipt: None,
            use_grails: false,
            grails: 0,
            grail_receipt: None,
        }
    }
}

impl ServantFeed {
    /// Something was sent whose result has not been read.
    fn pending(&self) -> bool {
        self.receipt.is_some() || self.grail_receipt.is_some()
    }

    /// The first servant that is not done, whether it needs embers or a grail.
    fn next_step(&self, blocked: &BTreeMap<usize, String>) -> Option<(usize, EmberTarget)> {
        let raised = InventoryEnhanceSettings {
            targets: self
                .policy
                .targets
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let mut t = t.clone();
                    if blocked.contains_key(&i) {
                        t.current = t.cap;
                    } else if self.use_grails {
                        t.cap = HIGHEST_LEVEL;
                    }
                    t
                })
                .collect(),
            ..Default::default()
        };
        next_target(&raised, self.goal).map(|(i, _)| (i, self.policy.targets[i].clone()))
    }

    /// The app closed during a run. Only a saved receipt can have been spent.
    fn interrupt(&mut self) -> bool {
        if self.stage != FeedStage::Running && !self.pending() {
            return false;
        }
        let before = (self.stage, self.message.clone());
        if self.pending() {
            self.stage = FeedStage::NeedsCheck;
            if before.0 != FeedStage::NeedsCheck {
                self.message = "上次强化中断，最后一次操作的结果请在游戏里核对".into();
            }
        } else {
            self.stage = FeedStage::Stopped;
            self.message = "上次强化已中断，没有待核对的批次，可以重新开始".into();
        }
        before != (self.stage, self.message.clone())
    }

    fn begin(&mut self, serial: &str) -> Result<(), String> {
        if self.pending() || self.stage == FeedStage::NeedsCheck {
            return Err("上一批的结果还没核对，请先在游戏里确认".into());
        }
        if self.policy.targets.is_empty() {
            return Err("请先添加要强化的从者".into());
        }
        self.policy.validate_for(serial)?;
        if self.next_step(&BTreeMap::new()).is_none() {
            return Err(format!(
                "{}，没有可以强化的从者",
                self.reached(&BTreeMap::new())
            ));
        }
        self.stage = FeedStage::Running;
        self.message = "正在打开从者强化页".into();
        (self.batches, self.cards, self.qp, self.grails) = (0, 0, 0, 0);
        Ok(())
    }

    /// Why nobody is left to feed.
    fn reached(&self, blocked: &BTreeMap<usize, String>) -> String {
        let reasons: Vec<_> = blocked
            .iter()
            .filter_map(|(i, why)| {
                let t = self.policy.targets.get(*i)?;
                Some(format!("{} 停在 Lv.{}：{why}", t.servant, t.current))
            })
            .collect();
        if !reasons.is_empty() {
            return reasons.join("；");
        }
        let capped: Vec<_> = self
            .policy
            .targets
            .iter()
            .filter(|t| t.current < self.goal)
            .map(|t| format!("{} Lv.{}", t.servant, t.cap))
            .collect();
        if capped.is_empty() {
            return format!("名单里的从者都已到 Lv.{}", self.goal);
        }
        format!(
            "{} 已到当前等级上限，在游戏里提高上限后重新添加就能接着喂",
            capped.join("、")
        )
    }

    fn finish(&mut self, reason: &str) {
        self.stage = FeedStage::Finished;
        self.message = format!("{reason}。{}", self.spent());
    }

    fn spent(&self) -> String {
        if self.batches == 0 && self.grails == 0 {
            return "未消耗种火".into();
        }
        let grails = match self.grails {
            0 => String::new(),
            n => format!("、{n} 个圣杯"),
        };
        format!(
            "共喂 {} 批，消耗 {} 张种火{grails}、{} QP",
            self.batches, self.cards, self.qp
        )
    }

    fn end(&mut self, stopped: bool, error: String) {
        if self.pending() {
            self.stage = FeedStage::NeedsCheck;
            let what = if self.receipt.is_some() {
                "这一批的结果"
            } else {
                "圣杯转临的结果"
            };
            self.message = format!("{error}。已暂停强化，请在游戏里核对{what}");
        } else if stopped {
            self.stage = FeedStage::Stopped;
            self.message = format!("已停止。{}", self.spent());
        } else {
            self.stage = FeedStage::Failed;
            self.message = format!("{error}。{}", self.spent());
        }
    }

    /// The level of the last servant is unknown now, so it leaves the queue.
    fn acknowledge(&mut self) -> Result<(), String> {
        let (index, servant) = match (self.receipt.take(), self.grail_receipt.take()) {
            (Some(batch), _) => (batch.index, batch.batch.servant),
            (None, Some(grail)) => (grail.index, grail.servant),
            (None, None) => return Err("没有待核对的强化".into()),
        };
        if index < self.policy.targets.len() {
            self.policy.targets.remove(index);
        }
        self.stage = FeedStage::Idle;
        self.message = format!(
            "已核对。{servant} 的等级可能已变化，已移出名单，需要时请重新添加"
        );
        Ok(())
    }

    fn replace_policy(
        &mut self,
        policy: InventoryEnhanceSettings,
        goal: u32,
        use_grails: bool,
    ) -> Result<(), String> {
        if self.pending() {
            return Err("上一批的结果还没核对，请先在游戏里确认".into());
        }
        if policy.targets.len() > 5 {
            return Err("最多添加 5 名从者".into());
        }
        if !(2..=HIGHEST_LEVEL).contains(&goal) {
            return Err(format!("目标等级需在 2 到 {HIGHEST_LEVEL} 之间"));
        }
        self.goal = goal;
        self.use_grails = use_grails;
        self.policy = InventoryEnhanceSettings {
            enabled: true,
            ..policy
        };
        Ok(())
    }
}

trait Game: FeedGame<Task = ServantFeed> {
    fn save(&mut self, feed: &ServantFeed) -> Result<(), String>;
    /// Saves a receipt, unless a stop came first. The two exclude each other:
    /// a stop that was accepted before this never spends another batch.
    fn record(&mut self, feed: &ServantFeed) -> Result<(), String>;
    fn has_embers(&mut self, preserve_five_star: bool) -> Result<bool, String>;
    fn offer_grail(&mut self, target: &EmberTarget, reserve: u64) -> Result<GrailOffer, String>;
    fn use_grail(&mut self, target: &EmberTarget, step: &GrailStep) -> Result<GrailUse, String>;
    /// Teams keep their own copy of a target, which would no longer match.
    fn renew(&mut self, previous: &EmberTarget, next: &EmberTarget);
}

/// Raises the cap of the servant that has just been fed to it. False if it cannot
/// be raised, which is noted for the end of the run.
fn raise_cap(
    feed: &mut ServantFeed,
    game: &mut impl Game,
    (index, target): (usize, &EmberTarget),
    blocked: &mut BTreeMap<usize, String>,
) -> Result<bool, String> {
    feed.message = format!("{} 已到 Lv.{}，正在查看圣杯转临", target.servant, target.cap);
    game.save(feed)?;
    let step = match game.offer_grail(target, feed.policy.min_qp_reserve)? {
        GrailOffer::Ready(step) => step,
        GrailOffer::Blocked(reason) => {
            blocked.insert(index, reason);
            return Ok(false);
        }
    };
    let mut sending = feed.clone();
    sending.message = format!(
        "正在给 {} 用 1 个圣杯：上限 {} → {}，{} 枚从者币，{} QP",
        target.servant, target.cap, step.next_cap, step.coins, step.qp
    );
    sending.grail_receipt = Some(PendingGrail {
        index,
        servant: target.servant.clone(),
        step: step.clone(),
    });
    game.record(&sending)?;
    *feed = sending;
    let next = match game.use_grail(target, &step)? {
        GrailUse::Raised(next) => next,
        GrailUse::NotSent(reason) => {
            feed.grail_receipt = None;
            game.save(feed)?;
            return Err(reason);
        }
    };
    let mut updated = feed.clone();
    updated.policy.targets[index] = next.clone();
    updated.grail_receipt = None;
    updated.grails += 1;
    updated.qp = updated.qp.saturating_add(step.qp);
    updated.message = format!("{} 的上限已到 Lv.{}", next.servant, next.cap);
    updated.policy.validate_for(&target.serial)?;
    game.save(&updated)?;
    *feed = updated;
    game.renew(target, &next);
    Ok(true)
}

fn drive(feed: &mut ServantFeed, game: &mut impl Game) -> Result<(), String> {
    let mut selected = None;
    // Filled in by the game after the last batch.
    let mut ready = None;
    let mut blocked = BTreeMap::new();
    loop {
        game.check(feed)?;
        let policy = feed.policy.clone();
        let Some((index, target)) = feed.next_step(&blocked) else {
            let reason = feed.reached(&blocked);
            feed.finish(&reason);
            break;
        };
        if target.current >= target.cap {
            // A capped servant cannot be picked in the enhancement list. Only the
            // one that is still selected leads to its grail.
            if selected != Some(index) {
                blocked.insert(index, "请先在游戏里用一次圣杯，再重新添加".into());
                continue;
            }
            // A raised cap is of no use yet when there is nothing left to feed.
            if !game.has_embers(policy.preserve_five_star)? {
                feed.finish("可用的种火已用完");
                break;
            }
            if !raise_cap(feed, game, (index, &target), &mut blocked)? {
                selected = None;
            }
            continue;
        }
        feed.message = if selected == Some(index) {
            format!("正在给 {} 选种火", target.servant)
        } else {
            format!("正在找 {}", target.servant)
        };
        game.save(feed)?;
        let goal = feed.goal;
        let fed = feed_batch(
            game,
            feed,
            (index, &target),
            goal,
            &policy,
            selected != Some(index),
            &mut ready,
            |game, feed, intent| {
                let mut sending = feed.clone();
                sending.receipt = Some(intent.clone());
                sending.message = format!(
                    "正在喂 {}：{} 张 {}★ 种火，{} QP",
                    intent.batch.servant,
                    intent.batch.stars.len(),
                    intent.batch.stars[0],
                    intent.batch.qp
                );
                game.record(&sending)?;
                *feed = sending;
                Ok(())
            },
        )?;
        selected = Some(index);
        let Some(Fed { next, cards, qp }) = fed else {
            if feed.batches == 0 && feed.grails == 0 {
                return Err(out_of_stock(policy.preserve_five_star).into());
            }
            feed.finish("可用的种火已用完");
            break;
        };
        let mut updated = feed.clone();
        updated.policy.targets[index] = next.clone();
        updated.receipt = None;
        updated.batches += 1;
        updated.cards = updated.cards.saturating_add(cards);
        updated.qp = updated.qp.saturating_add(qp);
        updated.message = format!("{} 已到 Lv.{}", next.servant, next.current);
        // An incomplete reading keeps the receipt, so the player checks it.
        updated.policy.validate_for(&target.serial)?;
        game.save(&updated)?;
        *feed = updated;
        game.renew(&target, &next);
    }
    game.save(feed)
}

#[derive(Default)]
struct Control {
    loaded: bool,
    feed: ServantFeed,
    stop: Arc<AtomicBool>,
    working: bool,
}

#[derive(Default)]
pub(crate) struct ServantFeedStore(Mutex<Control>);

impl ServantFeedStore {
    pub(crate) fn is_running(&self) -> bool {
        self.0.lock_or_recover().working
    }

    /// Runs `change` only while nothing is being fed, and lets nothing start
    /// before it is done. The device of a running queue must not change.
    pub(crate) fn while_idle<T>(&self, change: impl FnOnce() -> T) -> Option<T> {
        let control = self.0.lock_or_recover();
        (!control.working).then(change)
    }
}

fn path(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::profile_data_dir(app)
        .join("workflows")
        .join("servant-feed.json")
}

fn write(app: &crate::ProfileApp, feed: &ServantFeed) -> Result<(), String> {
    write_json_atomic(&path(app), &Some(feed), "从者强化")
}

fn load(app: &crate::ProfileApp, control: &mut Control) -> Result<(), String> {
    if !control.loaded {
        control.feed = read_json_or_default::<Option<ServantFeed>>(&path(app), "从者强化")?
            .unwrap_or_default();
        if control.feed.interrupt() {
            write(app, &control.feed)?;
        }
        control.loaded = true;
    }
    Ok(())
}

/// Changes the saved queue while no batch is being fed.
fn edit(
    app: &crate::ProfileApp,
    change: impl FnOnce(&mut ServantFeed) -> Result<(), String>,
) -> Result<ServantFeedView, String> {
    let store = app.state::<ServantFeedStore>();
    let mut control = store.0.lock_or_recover();
    load(app, &mut control)?;
    if control.working {
        return Err("正在强化，请先停止".into());
    }
    let mut next = control.feed.clone();
    change(&mut next)?;
    write(app, &next)?;
    let view = ServantFeedView::from(&next);
    control.feed = next;
    drop(control);
    let _ = app.emit("cn-servant-feed", &view);
    Ok(view)
}

struct Native {
    device: FeedDevice,
}

impl FeedGame for Native {
    type Task = ServantFeed;
    fn check(&self, feed: &ServantFeed) -> Result<(), String> {
        let app = &self.device.app;
        // A batch in progress is finished and read. The stop applies after it.
        if !feed.pending() && self.device.stop.load(Ordering::Acquire) {
            return Err("已停止".into());
        }
        let serial = app
            .state::<Mutex<AdbDeviceSettings>>()
            .lock_or_recover()
            .selected_adb_serial
            .clone();
        if serial.as_deref() != Some(self.device.serial.as_str())
            || *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn
        {
            return Err("游戏区服或设备已变化，已停止强化".into());
        }
        Ok(())
    }
    fn restore(&mut self, target: &EmberTarget) -> Result<(), String> {
        self.device.restore(target)
    }
    fn prepare(
        &mut self,
        _: &EmberTarget,
        goal: u32,
        preserve: bool,
    ) -> Result<Option<EmberBatch>, String> {
        self.device.prepare(goal, preserve)
    }
    fn balance(&mut self, batch: &EmberBatch, reserve: u64) -> Result<u64, String> {
        self.device.balance(batch, reserve)
    }
    fn submit(&mut self, intent: &PendingBatch) -> Result<Submitted, String> {
        self.device.submit(intent)
    }
    fn withdraw(&mut self, feed: &mut ServantFeed) -> Result<(), String> {
        feed.receipt = None;
        self.save(feed)
    }
    fn readback(
        &mut self,
        previous: &EmberTarget,
        goal: u32,
        payment: Payment,
        sent: &EmberBatch,
    ) -> Result<EmberReadback, String> {
        self.device.readback(previous, goal, payment, sent)
    }
}

impl Game for Native {
    fn save(&mut self, feed: &ServantFeed) -> Result<(), String> {
        let app = &self.device.app;
        write(app, feed)?;
        app.state::<ServantFeedStore>().0.lock_or_recover().feed = feed.clone();
        let _ = app.emit("cn-servant-feed", ServantFeedView::from(feed));
        Ok(())
    }
    fn record(&mut self, feed: &ServantFeed) -> Result<(), String> {
        let app = &self.device.app;
        let store = app.state::<ServantFeedStore>();
        let mut control = store.0.lock_or_recover();
        if self.device.stop.load(Ordering::Acquire) {
            return Err("已停止".into());
        }
        write(app, feed)?;
        control.feed = feed.clone();
        drop(control);
        let _ = app.emit("cn-servant-feed", ServantFeedView::from(feed));
        Ok(())
    }
    fn has_embers(&mut self, preserve_five_star: bool) -> Result<bool, String> {
        self.device.has_embers(preserve_five_star)
    }
    fn offer_grail(&mut self, target: &EmberTarget, reserve: u64) -> Result<GrailOffer, String> {
        self.device.offer_grail(target, reserve)
    }
    fn use_grail(&mut self, target: &EmberTarget, step: &GrailStep) -> Result<GrailUse, String> {
        self.device.use_grail(target, step)
    }
    fn renew(&mut self, previous: &EmberTarget, next: &EmberTarget) {
        // The batch is already verified and saved. A team that cannot be
        // updated asks for a new record by itself when it is used.
        if let Err(error) = crate::commands::projects::renew_matching_inventory_targets(
            &self.device.app,
            previous,
            next,
        ) {
            tracing::warn!("未能更新队伍里的强化目标: {error}");
        }
    }
}

struct Working(crate::ProfileApp);
impl Drop for Working {
    fn drop(&mut self) {
        self.0
            .state::<ServantFeedStore>()
            .0
            .lock_or_recover()
            .working = false;
    }
}

fn run(
    app: crate::ProfileApp,
    mut feed: ServantFeed,
    serial: String,
    stop: Arc<AtomicBool>,
    hold: DeviceHold,
) {
    let working = Working(app.clone());
    let mut game = Native {
        device: FeedDevice {
            app: app.clone(),
            serial,
            stop: stop.clone(),
            commit_stop: Arc::default(),
            hold: Some(hold),
        },
    };
    if let Err(error) = drive(&mut feed, &mut game) {
        feed.end(stop.load(Ordering::Acquire), error);
        if let Err(error) = game.save(&feed) {
            tracing::error!("从者强化状态保存失败: {error}");
            app.state::<ServantFeedStore>().0.lock_or_recover().feed = feed.clone();
        }
    }
    // Closing the account waits for the hold, so release it after the last save.
    // The page enables its buttons on this event, so release the work first.
    drop(working);
    drop(game);
    let _ = app.emit("cn-servant-feed", ServantFeedView::from(&feed));
}

#[tauri::command]
pub(crate) fn get_cn_servant_feed(app: crate::ProfileApp) -> Result<ServantFeedView, String> {
    let store = app.state::<ServantFeedStore>();
    let mut control = store.0.lock_or_recover();
    load(&app, &mut control)?;
    Ok(ServantFeedView::from(&control.feed))
}

#[tauri::command]
pub(crate) fn update_cn_servant_feed(
    app: crate::ProfileApp,
    policy: InventoryEnhanceSettings,
    goal: u32,
    use_grails: bool,
) -> Result<ServantFeedView, String> {
    edit(&app, |feed| feed.replace_policy(policy, goal, use_grails))
}

#[tauri::command]
pub(crate) fn acknowledge_cn_servant_feed(app: crate::ProfileApp) -> Result<ServantFeedView, String> {
    edit(&app, ServantFeed::acknowledge)
}

#[tauri::command(async)]
pub(crate) fn start_cn_servant_feed(app: crate::ProfileApp) -> Result<ServantFeedView, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("从者强化仅支持国服".into());
    }
    crate::commands::adb::ensure_workflows_idle(&app)?;
    let battle = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    if battle.maintenance_active.load(Ordering::Acquire) {
        return Err("刷本任务还在处理，请先停止".into());
    }
    let (feed, serial, stop, hold) = {
        let store = app.state::<ServantFeedStore>();
        let mut control = store.0.lock_or_recover();
        load(&app, &mut control)?;
        if control.working {
            return Err("正在强化，请先停止".into());
        }
        // Read under the lock that `while_idle` takes for a device change.
        let serial = app
            .state::<Mutex<AdbDeviceSettings>>()
            .lock_or_recover()
            .selected_adb_serial
            .clone()
            .ok_or("未选择 ADB 设备")?;
        let mut next = control.feed.clone();
        // A queue that cannot start must not count as a game operation.
        next.begin(&serial)?;
        let hold = app.state::<DeviceOperationCoordinator>().hold(
            DeviceOperation::Automation(AutomationKind::ServantEnhancement),
            &serial,
        )?;
        write(&app, &next)?;
        control.feed = next.clone();
        control.stop = Arc::default();
        control.working = true;
        (next, serial, control.stop.clone(), hold)
    };
    let view = ServantFeedView::from(&feed);
    let _ = app.emit("cn-servant-feed", &view);
    let worker = app.clone();
    let started = std::thread::Builder::new()
        .name("servant-feed".into())
        .spawn(move || run(worker, feed, serial, stop, hold));
    if let Err(error) = started {
        let message = format!("无法开始强化: {error}");
        drop(Working(app.clone()));
        edit(&app, |feed| {
            feed.end(false, message.clone());
            Ok(())
        })?;
        return Err(message);
    }
    Ok(view)
}

#[tauri::command]
pub(crate) fn stop_cn_servant_feed(app: crate::ProfileApp) -> Result<ServantFeedView, String> {
    let store = app.state::<ServantFeedStore>();
    let mut control = store.0.lock_or_recover();
    if !control.working {
        return Ok(ServantFeedView::from(&control.feed));
    }
    control.stop.store(true, Ordering::Release);
    control.feed.message = "正在停止，已提交的批次会等结算完再停".into();
    let view = ServantFeedView::from(&control.feed);
    drop(control);
    let _ = app.emit("cn-servant-feed", &view);
    Ok(view)
}

pub(super) fn stop_for_profile(app: &crate::ProfileApp) {
    app.state::<ServantFeedStore>()
        .0
        .lock_or_recover()
        .stop
        .store(true, Ordering::Release);
}

#[cfg(test)]
#[path = "cn_servant_feed_tests.rs"]
mod tests;
