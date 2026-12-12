//! Execute one durable dreamfire operation while holding its journal lock.
use super::transaction::{apply, prepare, resume};
use super::{game, path, save, BondPhase, BondWorkflow};
use crate::commands::automation::cn_ember_workflow;
use crate::storage::{open_lock_file, read_json_or_default};

pub(super) async fn execute(
    app: crate::ProfileApp,
    id: String,
    action: u8,
) -> Result<BondWorkflow, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file = path(&app);
        let lock = open_lock_file(&file.with_extension("lock")).map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "梦火任务正在执行，请稍候".to_string())?;
        let mut state = read_json_or_default::<Option<BondWorkflow>>(&file, "梦火续刷")?
            .filter(|s| s.id == id)
            .ok_or("梦火任务已变化")?;
        let mut game = game::NativeBondGame::new(
            app.clone(),
            state.quote.clone(),
            state.route.clone(),
            state.id.clone(),
            state.completed_runs,
            state.ember_workflow_id.clone(),
            state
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
                .collect(),
        )?;
        let mut persist = |s: &BondWorkflow| save(&file, s);
        match action {
            0 => prepare(&mut state, &mut game, &mut persist)?,
            1 => {
                apply(&mut state, &mut game, &mut persist)?;
                resume(&mut state, &mut game, &mut persist, false)?;
            }
            _ => resume(&mut state, &mut game, &mut persist, action == 3)?,
        }
        if state.phase == BondPhase::Finished && state.remaining_runs == Some(0) {
            cn_ember_workflow::finish_ember_after_bond(
                app.clone(),
                state.id.clone(),
                state.ember_workflow_id.clone(),
            )?;
        }
        Ok(state)
    })
    .await
    .map_err(|e| e.to_string())?
}
