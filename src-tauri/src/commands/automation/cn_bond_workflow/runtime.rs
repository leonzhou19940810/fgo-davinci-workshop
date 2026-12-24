//! Execute one durable dreamfire operation while holding its journal lock.
use super::transaction::{apply, auto_apply, prepare, resume, verify};
use super::{
    game, path, reconcile_resume, save_with_suspects, BondPhase, BondWorkflow,
    LegacyBondTicketSuspects,
};
use tauri::Manager;
use crate::commands::automation::{cn_battle_maintenance as maintenance, cn_ember_workflow};
use crate::storage::{open_lock_file, read_json_or_default};
use std::sync::{atomic::AtomicBool, Arc};

pub(super) async fn execute(
    app: crate::ProfileApp,
    id: String,
    action: u8,
) -> Result<BondWorkflow, String> {
    tauri::async_runtime::spawn_blocking(move || execute_locked(&app, &id, action, None))
        .await
        .map_err(|e| e.to_string())?
}

/// Only the released battle worker can request automatic submission. IPC has
/// no action for it, including when recovering an interrupted ticket.
pub(crate) fn execute_auto_dreamfire(
    app: &crate::ProfileApp,
    id: &str,
    cancel: Arc<AtomicBool>,
) -> Result<BondWorkflow, String> {
    execute_locked(app, id, 1, Some(cancel))
}

fn execute_locked(
    app: &crate::ProfileApp,
    id: &str,
    action: u8,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<BondWorkflow, String> {
    let file = path(app);
    let lock = open_lock_file(&file.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "梦火任务正在执行，请稍候".to_string())?;
    let load = || {
        read_json_or_default::<Option<BondWorkflow>>(&file, "梦火续刷")?
            .filter(|s| s.id == id)
            .ok_or_else(|| "梦火任务已变化".to_string())
    };
    let mut state = load()?;
    if reconcile_resume(app, &mut state, false)? {
        return Ok(state);
    }
    let automatic = cancel.is_some();
    let verifying_auto = state.phase == BondPhase::Submitted && state.auto_submitted;
    let suspects = app.global().state::<LegacyBondTicketSuspects>();
    let result = (|| -> Result<(), String> {
        let mut owned: Vec<_> = state
            .config
            .servant_selections
            .iter()
            .map(|s| s.servant_id)
            .chain(
                state
                    .config
                    .grand_servants
                    .iter()
                    .filter(|s| !s.is_support)
                    .filter_map(|s| s.servant_id),
            )
            .collect();
        if state.auto_policy.is_some() {
            if !matches!(state.phase, BondPhase::Opened | BondPhase::Resuming) {
                maintenance::check_dreamfire(app, &state, automatic)?;
            }
            let resolved =
                crate::commands::catalog::resolve_cn_servant_identity_name(&state.servant, &owned)?;
            if Some(resolved) != state.servant_id || resolved <= 1 {
                return Err("梦火从者与原队伍授权编号不一致，禁止为玛修使用梦火".into());
            }
            owned = vec![resolved];
        }
        let mut game = game::NativeBondGame::new(app.clone(), &state, owned, cancel)?;
        let mut persist = |s: &BondWorkflow| {
            if (s.phase == BondPhase::Submitted && s.auto_policy.is_some())
                || (automatic && s.phase == BondPhase::Opened)
            {
                // A stop while reading the result leaves Submitted for explicit verification.
                maintenance::check_dreamfire(app, s, automatic)?;
            }
            save_with_suspects(&file, s, suspects.inner())
        };
        match action {
            _ if automatic => auto_apply(&mut state, &mut game, &mut persist)?,
            0 => return prepare(&mut state, &mut game, &mut persist),
            1 => apply(&mut state, &mut game, &mut persist)?,
            4 => verify(&mut state, &mut game, &mut persist)?,
            _ => {}
        }
        if state.auto_policy.is_some() {
            maintenance::finish_dreamfire(app, &state)?;
        }
        if verifying_auto && state.remaining_runs != Some(0) {
            // A stopped automatic submission is verified read-only. Continuing
            // the run requires a separate explicit user action.
            return Ok(());
        }
        if automatic && state.remaining_runs != Some(0) {
            maintenance::check_auto_resume(app, &state)?;
        }
        resume(&mut state, &mut game, &mut persist, action == 3, |project_id| {
            crate::commands::projects::read_config_snapshot(app, project_id)
        })?;
        if state.phase == BondPhase::Finished && state.remaining_runs == Some(0) {
            cn_ember_workflow::finish_ember_after_bond(
                app.clone(),
                state.id.clone(),
                state.ember_workflow_id.clone(),
            )?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        if automatic {
            // Read the last *durable* phase. A failed write before the tap is
            // not a Submitted receipt, and a failed Opened write is still one.
            let mut saved = load()?;
            let next = match saved.phase {
                BondPhase::Submitted => "仅核对开放结果，不会重复提交",
                BondPhase::Opened | BondPhase::Resuming => "已开放，请核对续刷状态",
                _ => "请手动核对游戏预览",
            };
            saved.message = format!("自动梦火暂停：{error}。{next}");
            save_with_suspects(&file, &saved, suspects.inner())?;
            return Err(saved.message);
        }
        return Err(error);
    }
    Ok(state)
}
