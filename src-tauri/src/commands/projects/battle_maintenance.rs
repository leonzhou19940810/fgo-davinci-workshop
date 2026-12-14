use super::*;
use crate::commands::automation::cn_bond_rotation::{rotation_options, RotationOptions};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BattleMaintenanceSettings {
    restock: StormPodRestockSettings,
    rotation: BondRotationSettings,
    auto_dreamfire: crate::models::AutoDreamfireSettings,
    rotation_options: RotationOptions,
    recommendation_base_bond: u32,
}

/// Defaults are offered for editing only; old projects remain opted out.
fn defaults(project: &Project) -> (StormPodRestockSettings, BondRotationSettings) {
    (
        project
            .storm_pod_restock
            .clone()
            .unwrap_or(StormPodRestockSettings {
                enabled: false,
                max_purchases: 9,
                max_mana_prisms: 90,
            }),
        project.bond_rotation.clone().unwrap_or_default(),
    )
}

#[tauri::command]
pub(crate) fn get_battle_maintenance_settings(
    app: crate::ProfileApp,
    project_id: String,
) -> Result<BattleMaintenanceSettings, String> {
    let project = read_projects(&app)?
        .into_iter()
        .find(|p| p.id == project_id)
        .ok_or("队伍不存在，请重新选择")?;
    let (restock, rotation) = defaults(&project);
    Ok(BattleMaintenanceSettings {
        restock,
        rotation,
        auto_dreamfire: project.auto_dreamfire.clone().unwrap_or_default(),
        rotation_options: rotation_options(&app, &project)?,
        // Use the selected quest when known, otherwise compare at the
        // ordinary Part 2 free-quest rate used by the Wave 2 calculator.
        recommendation_base_bond: project
            .activity_quest
            .as_ref()
            .and_then(|q| crate::bond_team_autofill::bond_tables::quest_bond(q.quest_id))
            .unwrap_or(855),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::RunConfig;

    #[test]
    fn legacy_teams_do_not_authorize_purchases_or_rotation() {
        let project: Project =
            serde_json::from_value(serde_json::json!({"id":"old","name":"旧队伍","slots":[]}))
                .unwrap();
        let (restock, rotation) = defaults(&project);
        assert!(!restock.enabled && !rotation.enabled);
        let policy = project.auto_dreamfire.clone().unwrap_or_default();
        assert!(!policy.enabled && policy.whitelist_servant_ids.is_empty());
        assert_eq!((policy.max_per_servant, policy.max_per_task), (1, 1));
        assert_eq!(
            (policy.min_lanterns_reserve, policy.min_qp_reserve),
            (5, 50_000_000)
        );
        let config = RunConfig::from_project(&project);
        assert!(config.storm_pod_restock.is_none() && config.bond_rotation.is_none());
    }

    #[test]
    fn saved_settings_keep_order_and_limits_through_project_and_run_config() {
        let value = serde_json::json!({"id":"team","name":"戴冠战","slots":[],
            "stormPodRestock":{"enabled":true,"maxPurchases":17,"maxManaPrisms":170},
            "autoDreamfire":{"enabled":true,"whitelistServantIds":[7],"maxPerTask":4},
            "bondRotation":{"enabled":true,"targetBondLevel":9,"slots":[{"slotId":"slot-5","candidates":[7,3,12]}]}});
        let project: Project = serde_json::from_value(value).unwrap();
        let reopened: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        let config = RunConfig::from_project(&reopened);
        assert_eq!(config.storm_pod_restock.unwrap().max_purchases, 17);
        assert_eq!(config.auto_dreamfire, project.auto_dreamfire);
        assert_eq!(
            config.bond_rotation.as_ref().unwrap().target_bond_level,
            Some(9)
        );
        assert_eq!(
            config.bond_rotation.unwrap().slots[0].candidates,
            vec![7, 3, 12]
        );
        assert!(config.maintenance_id.is_none());
    }
}
