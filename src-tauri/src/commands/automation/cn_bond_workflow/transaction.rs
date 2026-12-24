//! Preview, single-submit dreamfire transaction, and resumable task rules.
use super::{BondPhase, BondQuote, BondRoute, BondWorkflow};
use crate::models::AutoDreamfireSettings;
use crate::runner::RunConfig;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) fn auto_eligible(
    policy: &AutoDreamfireSettings,
    servant_id: u32,
    used_for_servant: u32,
    used_in_task: u32,
) -> Result<(), String> {
    policy.validate_limits()?;
    if !policy.enabled || policy.whitelist_servant_ids.is_empty() {
        return Err("未开启自动梦火或未逐个授权从者".into());
    }
    if servant_id == 1 {
        return Err("禁止为玛修自动使用梦火".into());
    }
    if servant_id == 0 || !policy.whitelist_servant_ids.contains(&servant_id) {
        return Err("当前从者不在自动梦火白名单中".into());
    }
    if used_for_servant >= policy.max_per_servant || used_in_task >= policy.max_per_task {
        return Err("从者或本任务的自动梦火配额已用尽".into());
    }
    Ok(())
}

pub(super) fn validate_auto(state: &BondWorkflow, quote: Option<&BondQuote>) -> Result<(), String> {
    let policy = state
        .auto_policy
        .as_ref()
        .ok_or("缺少本次任务的梦火预授权")?;
    auto_eligible(
        policy,
        state.servant_id.ok_or("未核对从者编号")?,
        state.prior_used_for_servant,
        state.prior_used_in_task,
    )?;
    if !(10..15).contains(&state.level) {
        return Err("自动梦火仅适用于 10～14 绊的满绊从者".into());
    }
    let Some(q) = quote else { return Ok(()) };
    validate_quote(state, q)?;
    if q.owned_lanterns.saturating_sub(q.lanterns) < policy.min_lanterns_reserve {
        return Err(format!(
            "使用后梦火将低于最低保留 {} 个",
            policy.min_lanterns_reserve
        ));
    }
    if q.owned_qp - q.qp < policy.min_qp_reserve {
        return Err(format!(
            "使用后 QP 将低于最低保留 {}",
            policy.min_qp_reserve
        ));
    }
    Ok(())
}

fn validate_pair(
    state: &BondWorkflow,
    quote: &BondQuote,
    fresh: &BondQuote,
    automatic: bool,
) -> Result<(), String> {
    for reading in [quote, fresh] {
        if automatic {
            validate_auto(state, Some(reading))?;
        } else {
            validate_quote(state, reading)?;
        }
    }
    if fresh != quote {
        return Err("从者、素材或费用已变化，请重新读取预览".into());
    }
    Ok(())
}

/// Each adapter performs real reads as part of a transition. Tests inject game
/// inventory and screen changes, exercising the same spending protocol.
pub(super) enum SubmitFailure {
    BeforeSend(String),
    AfterSend(String),
}

pub(super) const STOPPED: &str = "任务已停止，未点击梦火确认";
pub(super) const REFUSED: &str =
    "梦火确认框或费用与已核对预览不一致，未点击决定。请在游戏里点「取消」后重新确认";

const UNUSED: &str = "已核对：牵绊上限、梦火和 QP 都没有变化，上次没有使用梦火，可以重新确认";

/// The opening tap only reveals the fee dialog. Mark the final dispatch
/// before transport so a lost acknowledgement can never cause a replay.
#[derive(Default)]
pub(super) struct Submission {
    opening: AtomicBool,
    decision: AtomicBool,
}

impl Submission {
    pub(super) fn before_input(
        &self,
        decision: bool,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        check()?;
        let marker = if decision {
            &self.decision
        } else {
            &self.opening
        };
        marker.store(true, Ordering::Release);
        Ok(())
    }

    pub(super) fn failure(&self, stopped: bool, error: String) -> SubmitFailure {
        if self.decision.load(Ordering::Acquire) {
            SubmitFailure::AfterSend(error)
        } else if stopped || error == "操作已停止" || error == STOPPED {
            SubmitFailure::BeforeSend(STOPPED.into())
        } else if error == REFUSED {
            // The fee dialog was read and turned down: nothing was sent.
            SubmitFailure::BeforeSend(error)
        } else if self.opening.load(Ordering::Acquire) {
            SubmitFailure::AfterSend(error)
        } else {
            SubmitFailure::BeforeSend(error)
        }
    }
}

pub(super) trait BondGame {
    fn preview(&mut self, target: &str, level: u32) -> Result<BondQuote, String>;
    fn confirm_once(&mut self, quote: &BondQuote) -> Result<(), SubmitFailure>;
    fn opened(&mut self, quote: &BondQuote) -> Result<bool, String>;
    fn resume(&mut self, route: Option<&BondRoute>, config: RunConfig) -> Result<(), String>;
}

fn validate_quote(state: &BondWorkflow, quote: &BondQuote) -> Result<(), String> {
    if !(10..15).contains(&quote.level)
        || quote.servant != state.servant
        || quote.level != state.level
        || quote.previous_cap != state.level
        || quote.next_cap != state.level + 1
    {
        return Err("梦火对象或牵绊上限与本次满绊记录不一致".into());
    }
    if quote.lanterns != 1
        || quote.owned_lanterns < 1
        || quote.qp == 0
        || quote.owned_qp < quote.qp
        || quote.portrait.is_empty()
    {
        return Err("未能核对梦火、QP 或从者卡面，请查看游戏预览".into());
    }
    Ok(())
}

pub(super) fn prepare(
    state: &mut BondWorkflow,
    game: &mut impl BondGame,
    persist: &mut impl FnMut(&BondWorkflow) -> Result<(), String>,
) -> Result<(), String> {
    if !matches!(
        state.phase,
        BondPhase::AwaitingPreview | BondPhase::AwaitingApproval
    ) {
        return Err("当前任务已提交，请先核对执行结果".into());
    }
    let quote = game.preview(&state.servant, state.level)?;
    validate_quote(state, &quote)?;
    state.quote = Some(quote);
    state.phase = BondPhase::AwaitingApproval;
    state.message = "请核对从者、梦火数量与 QP 后确认".into();
    persist(state)
}

pub(super) fn apply(
    state: &mut BondWorkflow,
    game: &mut impl BondGame,
    persist: &mut impl FnMut(&BondWorkflow) -> Result<(), String>,
) -> Result<(), String> {
    submit(state, game, persist, false)
}

/// The check may reopen an unused submission. A second click on the old button
/// must then find nothing to check, never the confirmation behind it.
pub(super) fn verify(
    state: &mut BondWorkflow,
    game: &mut impl BondGame,
    persist: &mut impl FnMut(&BondWorkflow) -> Result<(), String>,
) -> Result<(), String> {
    if state.phase != BondPhase::Submitted {
        return Err("开放结果已经核对过，请按最新状态操作".into());
    }
    submit(state, game, persist, false)
}

pub(super) fn auto_apply(
    state: &mut BondWorkflow,
    game: &mut impl BondGame,
    persist: &mut impl FnMut(&BondWorkflow) -> Result<(), String>,
) -> Result<(), String> {
    // A recovered ticket is only ever verified by the explicit manual action.
    if state.phase != BondPhase::AwaitingPreview || state.quote.is_some() {
        return Err("已存在梦火操作记录，请手动核对，自动流程不会重放".into());
    }
    validate_auto(state, None)?;
    prepare(state, game, persist)?;
    validate_auto(state, state.quote.as_ref())?;
    submit(state, game, persist, true)
}

fn submit(
    state: &mut BondWorkflow,
    game: &mut impl BondGame,
    persist: &mut impl FnMut(&BondWorkflow) -> Result<(), String>,
    automatic: bool,
) -> Result<(), String> {
    let quote = state.quote.clone().ok_or("请先读取梦火预览")?;
    if state.phase == BondPhase::Submitted {
        if game.opened(&quote)? {
            state.phase = BondPhase::Opened;
            state.message = "已核对牵绊上限开放结果".into();
            return persist(state);
        }
        // The same servant, cap, lanterns and QP on the preview page prove that
        // nothing was used. Otherwise this record could never be closed.
        if matches!(game.preview(&state.servant, state.level), Ok(fresh) if fresh == quote) {
            state.auto_submitted = false;
            state.phase = BondPhase::AwaitingApproval;
            state.message = UNUSED.into();
            persist(state)?;
            return Err(UNUSED.into());
        }
        return Err("已发送过开放确认，结果尚未核对，请查看游戏".into());
    }
    if state.phase != BondPhase::AwaitingApproval {
        return Err("当前梦火任务没有待确认的预览".into());
    }
    let fresh = game.preview(&state.servant, state.level)?;
    validate_pair(state, &quote, &fresh, automatic)?;
    state.auto_submitted = automatic;
    state.phase = BondPhase::Submitted;
    state.message = "已提交开放操作，正在核对结果".into();
    persist(state)?;
    match game.confirm_once(&quote) {
        Ok(()) => {}
        Err(SubmitFailure::BeforeSend(error)) => {
            state.auto_submitted = false;
            state.phase = BondPhase::AwaitingApproval;
            state.message = error.clone();
            persist(state)?;
            return Err(error);
        }
        Err(SubmitFailure::AfterSend(error)) => {
            return Err(error);
        }
    }
    if !game.opened(&quote)? {
        return Err("已发送一次开放确认，尚未核对上限提升，请查看游戏".into());
    }
    state.phase = BondPhase::Opened;
    state.message = "牵绊上限已开放，可以返回原关卡继续".into();
    persist(state)
}

pub(super) fn close(
    state: &mut BondWorkflow,
    account: impl FnOnce(&BondWorkflow) -> Result<(), String>,
) -> Result<(), String> {
    if state.phase == BondPhase::Submitted {
        return Err("已提交操作，请先核对游戏结果".into());
    }
    if state.auto_policy.is_some() {
        account(state)?;
    }
    state.message = if matches!(state.phase, BondPhase::Opened | BondPhase::Resuming) {
        "已关闭续刷提示，保留已开放记录与用量"
    } else {
        "梦火续刷已取消"
    }
    .into();
    state.phase = BondPhase::Cancelled;
    Ok(())
}

pub(super) fn resume(
    state: &mut BondWorkflow,
    game: &mut impl BondGame,
    persist: &mut impl FnMut(&BondWorkflow) -> Result<(), String>,
    manual_returned: bool,
    read_snapshot: impl FnOnce(&str) -> Result<crate::commands::projects::ConfigExportEntry, String>,
) -> Result<(), String> {
    if !matches!(state.phase, BondPhase::Opened | BondPhase::Resuming) {
        return Err("请先核对梦火开放成功".into());
    }
    if state.remaining_runs == Some(0)
        || (!state.config.repeat_mission && state.config.max_mission_runs.is_none())
    {
        state.phase = BondPhase::Finished;
        state.message = "原定场数已完成".into();
        return persist(state);
    }
    let route = if manual_returned {
        None
    } else {
        state.route.clone()
    };
    if route.is_none() && !manual_returned {
        state.message = "牵绊上限已开放，请手动返回原关卡助战页后继续剩余场数".into();
        return persist(state);
    }
    let mut config = state.config.clone();
    config.scheduler_zero_spend = state.scheduled;
    config.max_mission_runs = state.remaining_runs;
    config.maintenance_id = state.maintenance_id.clone();
    if config.scheduler_zero_spend {
        // Check before any return navigation, including a paid activity entry.
        let snapshot = read_snapshot(&config.project_id)?;
        crate::scheduler::check_scheduled_commands(&snapshot)?;
    }
    state.phase = BondPhase::Resuming;
    state.message = route
        .as_ref()
        .map(|r| format!("正在返回「{}」", r.title))
        .unwrap_or_else(|| "正在核对已手动返回的助战页".into());
    persist(state)?;
    if let Err(error) = game.resume(route.as_ref(), config) {
        state.message = error.clone();
        persist(state)?;
        return Err(error);
    }
    state.resume_started = true;
    state.phase = BondPhase::Finished;
    state.message = "已启动原关卡的剩余场数".into();
    persist(state)
}
