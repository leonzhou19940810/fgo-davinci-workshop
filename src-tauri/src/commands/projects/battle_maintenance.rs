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

/// A verified swap changed the party in the game. The saved team follows, or
/// the next task would start from the old party and refuse to go on.
pub(crate) fn follow_rotation(
    app: &crate::ProfileApp,
    before: &Project,
    after: &Project,
) -> Result<(), String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let mut projects = read_projects(app)?;
    let Some(saved) = projects.iter_mut().find(|p| p.id == before.id) else {
        return Ok(());
    };
    if !follow_seats(saved, before, after) {
        return Ok(());
    }
    write_projects(app, &projects)?;
    let _ = app.emit("external-projects-updated", ());
    Ok(())
}

/// Only a seat that still holds what the task swapped out, and only what the swap
/// changed. A seat edited since the task began, or a servant already placed
/// elsewhere, is the player's choice.
pub(crate) fn follow_seats(saved: &mut Project, before: &Project, after: &Project) -> bool {
    let mut changed = false;
    for new in &after.slots {
        let Some(old) = before
            .slots
            .iter()
            .find(|s| s.id == new.id && s.servant_id != new.servant_id)
        else {
            continue;
        };
        if saved.slots.iter().any(|s| s.kind == "servant" && s.servant_id == new.servant_id) {
            continue;
        }
        let Some(seat) = saved.slots.iter_mut().find(|s| {
            s.id == new.id
                && s.kind == "servant"
                && s.servant_id == old.servant_id
                && s.craft_essence_id == old.craft_essence_id
                && owned_grand(s) == owned_grand(old)
        }) else {
            continue;
        };
        seat.servant_id = new.servant_id;
        seat.servant_variant_key = None;
        seat.clear_owned_grand();
        if new.craft_essence_id != old.craft_essence_id {
            seat.craft_essence_id = new.craft_essence_id;
            seat.craft_essence_ids.clone_from(&new.craft_essence_ids);
            seat.owned_craft_essence_mlb = new.owned_craft_essence_mlb;
        }
        changed = true;
    }
    changed
}

fn owned_grand(slot: &crate::models::ProjectSlot) -> (bool, [Option<u32>; 2], Option<bool>) {
    (
        slot.owned_grand_mode,
        [slot.owned_grand_bond_craft_essence_id, slot.owned_grand_craft_essence_id],
        slot.owned_grand_craft_essence_mlb,
    )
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
    fn a_saved_team_follows_a_swap_but_keeps_what_the_player_changed() {
        let team = |seats: [(u32, Option<u32>); 3]| -> Project {
            let slots: Vec<_> = seats
                .iter()
                .enumerate()
                .map(|(i, (servant, essence))| {
                    serde_json::json!({"id": format!("slot-{i}"), "type": "servant",
                        "servantId": servant, "craftEssenceId": essence})
                })
                .collect();
            serde_json::from_value(serde_json::json!({"id":"p","name":"队","slots":slots}))
                .unwrap()
        };
        let seats = |p: &Project| -> Vec<_> {
            p.slots.iter().map(|s| (s.servant_id.unwrap(), s.craft_essence_id)).collect()
        };
        let before = team([(107, Some(2437)), (297, Some(1410)), (294, Some(2020))]);
        // Seat 1 kept its essence, seat 2 gave it up to stay within the cost.
        let after = team([(107, Some(2437)), (76, Some(1410)), (367, None)]);
        let mut saved = before.clone();
        assert!(follow_seats(&mut saved, &before, &after));
        assert_eq!(seats(&saved), seats(&after));
        assert!(!follow_seats(&mut saved, &before, &after));

        let mut edited = team([(107, Some(2437)), (32, Some(1410)), (294, Some(2020))]);
        assert!(follow_seats(&mut edited, &before, &after));
        assert_eq!(seats(&edited), [(107, Some(2437)), (32, Some(1410)), (367, None)]);

        // The leaving servant's own grand essences do not pass to the next one, and
        // a setting the swap did not touch stays as the player left it.
        let mut before_grand = before.clone();
        before_grand.slots[1].owned_grand_bond_craft_essence_id = Some(2401);
        let mut kept = before_grand.clone();
        kept.slots[1].craft_essence_mlb_required = false;
        assert!(follow_seats(&mut kept, &before_grand, &after));
        assert_eq!(kept.slots[1].servant_id, Some(76));
        assert_eq!(kept.slots[1].owned_grand_bond_craft_essence_id, None);
        assert!(!kept.slots[1].craft_essence_mlb_required);
        let mut regranded = before_grand.clone();
        regranded.slots[1].owned_grand_mode = true;
        follow_seats(&mut regranded, &before_grand, &after);
        assert_eq!(regranded.slots[1].servant_id, Some(297));

        let mut elsewhere = team([(76, None), (297, Some(1410)), (32, None)]);
        assert!(!follow_seats(&mut elsewhere, &before, &after));
        assert_eq!(seats(&elsewhere), [(76, None), (297, Some(1410)), (32, None)]);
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
