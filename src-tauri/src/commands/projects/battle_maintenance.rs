use super::*;
use crate::commands::automation::cn_bond_rotation::{rotation_options, RotationOptions};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BattleMaintenanceSettings {
    restock: StormPodRestockSettings,
    rotation: BondRotationSettings,
    auto_dreamfire: crate::models::AutoDreamfireSettings,
    inventory_enhance: crate::models::InventoryEnhanceSettings,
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
        inventory_enhance: project.inventory_enhance.clone().unwrap_or_default(),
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

/// Replace just the identity we verified. Never restore a stale snapshot over
/// an edited authorization, re-ordered queue or a new target.
pub(crate) fn renew_inventory_target(
    app: &crate::ProfileApp,
    project_id: &str,
    index: usize,
    previous: &crate::models::EmberTarget,
    next: &crate::models::EmberTarget,
) -> Result<(), String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let mut projects = read_projects(app)?;
    let saved = projects
        .iter_mut()
        .find(|p| p.id == project_id)
        .and_then(|p| p.inventory_enhance.as_mut())
        .filter(|p| p.enabled)
        .and_then(|p| p.targets.get_mut(index))
        .ok_or("满仓强化配置已变化，请检查目标队列")?;
    if saved != previous {
        return Err("满仓强化目标已更新，请重新记录该从者".into());
    }
    *saved = next.clone();
    write_projects(app, &projects)?;
    let _ = app.emit("external-projects-updated", ());
    Ok(())
}

/// The same servant can be queued in several teams. Feeding it from the home
/// page changes its level, which each team would otherwise find out of date.
pub(crate) fn renew_matching_inventory_targets(
    app: &crate::ProfileApp,
    previous: &crate::models::EmberTarget,
    next: &crate::models::EmberTarget,
) -> Result<(), String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let mut projects = read_projects(app)?;
    if !renew_matching(&mut projects, previous, next) {
        return Ok(());
    }
    write_projects(app, &projects)?;
    let _ = app.emit("external-projects-updated", ());
    Ok(())
}

fn renew_matching(
    projects: &mut [Project],
    previous: &crate::models::EmberTarget,
    next: &crate::models::EmberTarget,
) -> bool {
    let mut changed = false;
    for target in projects
        .iter_mut()
        .filter_map(|p| p.inventory_enhance.as_mut())
        .flat_map(|p| p.targets.iter_mut())
        .filter(|t| *t == previous)
    {
        *target = next.clone();
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::RunConfig;

    #[test]
    fn feeding_from_home_renews_the_same_target_in_every_team() {
        let target = |name: &str, current| crate::models::EmberTarget {
            serial: "sim".into(),
            servant: name.into(),
            current,
            cap: 80,
            remaining: 1,
            portrait: vec![1],
            thumbnail: vec![1],
            hp: Some(1),
            attack: Some(1),
        };
        let team = |targets| {
            let mut p: Project =
                serde_json::from_value(serde_json::json!({"id":"p","name":"队","slots":[]}))
                    .unwrap();
            p.inventory_enhance = Some(crate::models::InventoryEnhanceSettings {
                targets,
                ..Default::default()
            });
            p
        };
        let mut projects = vec![
            team(vec![target("甲", 20), target("乙", 20)]),
            team(vec![target("甲", 21)]),
            team(vec![target("甲", 20)]),
        ];
        assert!(renew_matching(&mut projects, &target("甲", 20), &target("甲", 30)));
        let levels: Vec<Vec<u32>> = projects
            .iter()
            .map(|p| {
                let targets = &p.inventory_enhance.as_ref().unwrap().targets;
                targets.iter().map(|t| t.current).collect()
            })
            .collect();
        assert_eq!(levels, [vec![30, 20], vec![21], vec![30]]);
        assert!(!renew_matching(&mut projects, &target("甲", 20), &target("甲", 30)));
    }

    #[test]
    fn legacy_teams_do_not_authorize_purchases_or_rotation() {
        let project: Project =
            serde_json::from_value(serde_json::json!({"id":"old","name":"旧队伍","slots":[]}))
                .unwrap();
        let (restock, rotation) = defaults(&project);
        assert!(!restock.enabled && !rotation.enabled);
        let policy = project.auto_dreamfire.clone().unwrap_or_default();
        assert!(!policy.enabled && policy.whitelist_servant_ids.is_empty());
        let inventory = project.inventory_enhance.clone().unwrap_or_default();
        assert!(
            !inventory.enabled && !inventory.preserve_five_star && inventory.targets.is_empty()
        );
        assert_eq!(
            (
                inventory.max_batches,
                inventory.max_triggers,
                inventory.min_qp_reserve
            ),
            (5, 10, 5_000_000)
        );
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
