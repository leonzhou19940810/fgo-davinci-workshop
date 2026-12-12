//! Preview, single-submit dreamfire transaction, and resumable task rules.
use super::{BondPhase, BondQuote, BondRoute, BondWorkflow};
use crate::runner::RunConfig;

/// Each adapter performs real reads as part of a transition. Tests inject game
/// inventory and screen changes, exercising the same spending protocol.
pub(super) enum SubmitFailure {
    BeforeSend(String),
    AfterSend(String),
}

pub(super) trait BondGame {
    fn preview(&mut self, target: &str, level: u32) -> Result<BondQuote, String>;
    fn confirm_once(&mut self, quote: &BondQuote) -> Result<(), SubmitFailure>;
    fn opened(&mut self, quote: &BondQuote) -> Result<bool, String>;
    fn resume(&mut self, route: Option<&BondRoute>, config: RunConfig) -> Result<(), String>;
}

fn validate_quote(state: &BondWorkflow, quote: &BondQuote) -> Result<(), String> {
    if quote.servant != state.servant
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
    let quote = state.quote.clone().ok_or("请先读取梦火预览")?;
    if state.phase == BondPhase::Submitted {
        if game.opened(&quote)? {
            state.phase = BondPhase::Opened;
            state.message = "已核对牵绊上限开放结果".into();
            return persist(state);
        }
        return Err("已发送过开放确认，结果尚未核对，请查看游戏".into());
    }
    if state.phase != BondPhase::AwaitingApproval {
        return Err("当前梦火任务没有待确认的预览".into());
    }
    let fresh = game.preview(&state.servant, state.level)?;
    validate_quote(state, &fresh)?;
    if fresh != quote {
        return Err("从者、素材或费用已变化，请重新读取预览".into());
    }
    state.phase = BondPhase::Submitted;
    state.message = "已提交开放操作，正在核对结果".into();
    persist(state)?;
    match game.confirm_once(&quote) {
        Ok(()) => {}
        Err(SubmitFailure::BeforeSend(error)) => {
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

pub(super) fn resume(
    state: &mut BondWorkflow,
    game: &mut impl BondGame,
    persist: &mut impl FnMut(&BondWorkflow) -> Result<(), String>,
    manual_returned: bool,
) -> Result<(), String> {
    if state.phase != BondPhase::Opened {
        return Err("请先核对梦火开放成功".into());
    }
    if state.remaining_runs == Some(0)
        || (!state.config.repeat_mission && state.config.max_mission_runs.is_none())
    {
        state.phase = BondPhase::Finished;
        state.message = "原定场数已完成".into();
        return persist(state);
    }
    let route = state.route.clone();
    if route.is_none() && !manual_returned {
        state.message = "牵绊上限已开放，请手动返回原关卡助战页后继续剩余场数".into();
        return persist(state);
    }
    let mut config = state.config.clone();
    config.max_mission_runs = state.remaining_runs;
    config.maintenance_id = state.maintenance_id.clone();
    state.phase = BondPhase::Resuming;
    state.message = route
        .as_ref()
        .map(|r| format!("正在返回「{}」", r.title))
        .unwrap_or_else(|| "正在核对已手动返回的助战页".into());
    persist(state)?;
    if let Err(error) = game.resume(route.as_ref(), config) {
        state.phase = BondPhase::Opened;
        state.message = error.clone();
        persist(state)?;
        return Err(error);
    }
    state.phase = BondPhase::Finished;
    state.message = "已启动原关卡的剩余场数".into();
    persist(state)
}
