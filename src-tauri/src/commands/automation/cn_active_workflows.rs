//! Aggregated read-only snapshot of active CN background workflows for the bottom dock.
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CnActiveWorkflows {
    pub ember: Option<super::cn_ember_workflow::EmberWorkflow>,
    pub bond: Option<super::cn_bond_workflow::BondWorkflow>,
    pub maintenance: Option<super::cn_battle_maintenance::BattleMaintenanceSummary>,
    pub chapter_clear: Option<super::cn_chapter_clear::ChapterClearWorkflow>,
    pub scheduler: Option<crate::scheduler::SchedulerDockSummary>,
}

#[tauri::command]
pub(crate) fn get_cn_active_workflows(
    app: crate::ProfileApp,
) -> Result<CnActiveWorkflows, String> {
    Ok(CnActiveWorkflows {
        ember: super::cn_ember_workflow::get_cn_ember_workflow(app.clone())?,
        bond: super::cn_bond_workflow::get_cn_bond_workflow(app.clone())?,
        maintenance: super::cn_battle_maintenance::get_cn_battle_maintenance(app.clone())?,
        chapter_clear: super::cn_chapter_clear::get_cn_chapter_clear_workflow(app.clone())?,
        scheduler: crate::scheduler::dock_summary(&app)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_workflows_serializes_expected_camel_case_keys() {
        let value = serde_json::to_value(CnActiveWorkflows {
            ember: None,
            bond: None,
            maintenance: None,
            chapter_clear: None,
            scheduler: None,
        })
        .unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "ember": null,
                "bond": null,
                "maintenance": null,
                "chapterClear": null,
                "scheduler": null
            })
        );
    }
}
