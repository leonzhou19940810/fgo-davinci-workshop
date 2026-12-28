//! Project CRUD and configuration import/export.
//! This module owns the persisted project JSON shape and scene-file round trips.

use crate::sync_util::MutexExt;
use super::*;
use crate::profiles::shared_resources::{ProfileWork, ProfileWorkLease};
use crate::runner::grand_class_definitions;
use crate::storage::{read_json_or_default, write_json_atomic};
use std::sync::{Arc, MutexGuard};

mod battle_maintenance;
pub(crate) use battle_maintenance::*;

/// All project/catalog/command mutations and transfer snapshots share one lock.
/// Root-based helpers deliberately do not acquire it, so a transaction can
/// compose them without nested locking.
pub(crate) struct ProjectStoreLock {
    root: PathBuf,
    mutex: Mutex<()>,
    work: Arc<ProfileWork>,
    autofill: Mutex<HashMap<String, autofill::Pending>>,
}

struct ProjectStoreGuard<'a> {
    _lock: MutexGuard<'a, ()>,
    _work: ProfileWorkLease,
}

impl ProjectStoreLock {
    pub(crate) fn new(root: PathBuf, work: Arc<ProfileWork>) -> Self {
        // Also here, for readers that take no lock. A failure is reported by the
        // first locked access.
        if let Err(error) = file_commit::recover(&root) {
            eprintln!("[projects] {error}");
        }
        Self {
            root,
            mutex: Mutex::new(()),
            autofill: Mutex::new(HashMap::new()),
            work,
        }
    }

    /// Keep the account open until the transaction releases its project lock.
    fn lock(&self) -> Result<ProjectStoreGuard<'_>, String> {
        let work = self.work.reserve_io()?;
        let lock = self.mutex.lock().map_err(|error| error.to_string())?;
        // Nobody may read or build on a change that stopped halfway.
        file_commit::recover(&self.root)?;
        Ok(ProjectStoreGuard {
            _lock: lock,
            _work: work,
        })
    }
}

#[cfg(test)]
mod store_lock_tests {
    use super::ProjectStoreLock;
    use std::sync::TryLockError;

    #[test]
    fn returned_guard_protects_the_operation_and_releases_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStoreLock::new(dir.path().into(), Default::default());
        let operation = || -> Result<(), String> {
            let _guard = store.lock()?;
            assert!(matches!(
                store.mutex.try_lock(),
                Err(TryLockError::WouldBlock)
            ));
            Err("storage operation failed".into())
        };
        assert_eq!(operation().unwrap_err(), "storage operation failed");
        assert!(store.lock().is_ok());
    }

    #[test]
    fn poisoned_store_returns_an_error_instead_of_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStoreLock::new(dir.path().into(), Default::default());
        let result = std::panic::catch_unwind(|| {
            let _guard = store.lock().unwrap();
            panic!("interrupted storage operation");
        });
        assert!(result.is_err());
        assert!(store.lock().is_err());
    }
}

pub(crate) fn read_projects(app: &crate::ProfileApp) -> Result<Vec<Project>, String> {
    read_projects_from_path(&projects_file_path(app))
}

pub(crate) fn read_projects_from_path(path: &Path) -> Result<Vec<Project>, String> {
    let projects: Vec<Project> = read_json_or_default(path, "项目配置")?;
    Ok(projects.into_iter().map(normalize_project).collect())
}

pub(crate) fn write_projects(app: &crate::ProfileApp, projects: &[Project]) -> Result<(), String> {
    write_projects_to_path(&projects_file_path(app), projects)
}

pub(crate) fn write_projects_to_path(path: &Path, projects: &[Project]) -> Result<(), String> {
    write_json_atomic(path, projects, "项目配置")
}

#[tauri::command]
pub(crate) fn list_projects(app: crate::ProfileApp) -> Result<Vec<Project>, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    read_projects(&app)
}

#[tauri::command]
pub(crate) fn get_grand_class_definitions() -> Result<Vec<GrandClassDefinition>, String> {
    Ok(grand_class_definitions())
}

#[tauri::command]
pub(crate) fn create_project(
    app: crate::ProfileApp,
    name: String,
    advanced_mode: Option<bool>,
    grand_class: Option<GrandClass>,
    group_id: Option<String>,
) -> Result<Project, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let project = new_project(
        name,
        advanced_mode.unwrap_or(false),
        grand_class.unwrap_or_default(),
    );
    let mut projects = read_projects(&app)?;
    let mut catalog = read_project_catalog(&app, &projects)?;
    if let Some(group_id) = group_id.as_deref() {
        if !catalog.groups.iter().any(|group| group.id == group_id) {
            return Err(format!("project group not found: {group_id}"));
        }
    }
    projects.push(project.clone());
    write_projects(&app, &projects)?;
    insert_project_into_catalog(&mut catalog, project.id.clone(), group_id.as_deref())?;
    write_project_catalog(&app, &catalog)?;
    Ok(project)
}

pub(crate) fn new_project(name: String, advanced_mode: bool, grand_class: GrandClass) -> Project {
    Project {
        id: uuid::Uuid::new_v4().to_string(),
        name,
        advanced_mode,
        support_servant_id: None,
        support_servant_variant_key: None,
        support_class_filter: None,
        owned_grand: None,
        use_teapot: false,
        use_storm_pod: false,
        activity_quest: None,
        storm_pod_restock: None,
        bond_rotation: None,
        auto_dreamfire: None,
        inventory_enhance: None,
        support_grand_mode: advanced_mode,
        support_grand_craft_essence_ids: default_support_grand_craft_essence_ids(),
        support_grand_craft_essence_id_lists: default_support_grand_craft_essence_id_lists(),
        support_grand_craft_essence_mlb_required: default_support_grand_craft_essence_mlb_required(
        ),
        support_grand_bond_ce_mode: SupportGrandBondCeMode::Any,
        grand_class,
        grand_servants: Vec::new(),
        grand_card_strategy: GrandCardStrategy::default(),
        support_servant_level_min: None,
        support_noble_phantasm_level_min: None,
        support_star_map_score_min: None,
        support_grand_star_map_score_min: None,
        support_skill_level_mins: default_support_skill_level_mins(),
        support_append_skill_level_mins: default_support_append_skill_level_mins(),
        recognition_settings: None,
        disable_auto_skill_target_recognition: false,
        mystic_code_id: None,
        prefer_higher_critical_chance: false,
        slots: default_project_slots(),
        repeat_mission: false,
        repeat_mode: Some(ProjectRepeatMode::Single),
        repeat_count: None,
        ap_recovery_items: Vec::new(),
        ap_recovery_order: Default::default(),
        ap_recovery_limits: Default::default(),
    }
}

pub(crate) fn copy_project_dir(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.exists() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let entry_src = entry.path();
        let entry_dst = dst.join(entry.file_name());
        if entry_src.is_dir() {
            copy_project_dir(&entry_src, &entry_dst)?;
        } else {
            fs::copy(&entry_src, &entry_dst).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn duplicate_project(
    app: crate::ProfileApp,
    source_id: String,
    name: String,
) -> Result<Project, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let mut projects = read_projects(&app)?;
    let mut catalog = read_project_catalog(&app, &projects)?;
    let source = projects
        .iter()
        .find(|p| p.id == source_id)
        .cloned()
        .ok_or_else(|| format!("project not found: {source_id}"))?;
    let project = Project {
        id: uuid::Uuid::new_v4().to_string(),
        name,
        inventory_enhance: None,
        ..source
    };
    projects.push(project.clone());
    write_projects(&app, &projects)?;

    let source_group_id = catalog
        .groups
        .iter()
        .find(|group| group.project_ids.contains(&source_id))
        .map(|group| group.id.clone());
    insert_project_into_catalog(&mut catalog, project.id.clone(), source_group_id.as_deref())?;
    write_project_catalog(&app, &catalog)?;

    let projects_dir = profile_data_dir(&app).join("projects");
    copy_project_dir(
        &projects_dir.join(&source_id),
        &projects_dir.join(&project.id),
    )?;
    Ok(project)
}

/// Replace the stored project entry whose ``id`` matches ``project.id`` with
/// the supplied value. Used by the team-builder support slot to persist the
/// pinned servant id without a dedicated single-field setter (so future
/// project-level fields don't each need their own command).
#[tauri::command]
pub(crate) fn update_project(app: crate::ProfileApp, project: Project) -> Result<Project, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let mut projects = read_projects(&app)?;
    let Some(index) = projects.iter().position(|item| item.id == project.id) else {
        return Err(format!("project not found: {}", project.id));
    };
    projects[index] = merge_project_edit(&projects[index], project);
    let project = &mut projects[index];
    if project.support_servant_id.is_some()
        && project.support_grand_craft_essence_ids[1].is_some()
    {
        let server = *app.state::<Mutex<Server>>().lock_or_recover();
        let picker = crate::commands::catalog::craft_essence_picker_data(
            &app,
            server,
            true,
            project.support_servant_id,
        )?;
        normalize_grand_bond_selection(project, picker.craft_essences.first().map(|ce| ce.id));
    }
    write_projects(&app, &projects)?;
    Ok(projects[index].clone())
}

/// Seats change only through their own commands. The rest of a project may come
/// from a copy read before a running task swapped somebody.
fn merge_project_edit(previous: &Project, mut project: Project) -> Project {
    project.slots.clone_from(&previous.slots);
    update_preserving_slot_equipment(previous, project)
}

fn update_preserving_slot_equipment(previous: &Project, project: Project) -> Project {
    let mut next = normalize_project(project);
    for slot in &mut next.slots {
        let previous_slot = previous.slots.iter().find(|old| old.id == slot.id);
        slot.owned_craft_essence_mlb = previous_slot
            .filter(|old| {
                slot.kind == "servant"
                    && slot.craft_essence_id.is_some()
                    && old.craft_essence_id == slot.craft_essence_id
            })
            .and_then(|old| old.owned_craft_essence_mlb);
        // They belong to the servant and leave the seat together with it.
        if let Some(old) = previous_slot.filter(|old| {
            slot.kind == "servant" && old.kind == "servant"
                && old.servant_id == slot.servant_id && slot.servant_id.is_some()
        }) {
            slot.owned_grand_mode = old.owned_grand_mode;
            slot.owned_grand_bond_craft_essence_id = old.owned_grand_bond_craft_essence_id;
            slot.owned_grand_craft_essence_id = old.owned_grand_craft_essence_id;
            slot.owned_grand_craft_essence_mlb = old.owned_grand_craft_essence_mlb;
        } else {
            slot.clear_owned_grand();
        }
    }
    next
}

fn normalize_grand_bond_selection(project: &mut Project, allowed_id: Option<u32>) {
    // An unpinned support can still be selected by an existing bond CE. Only
    // validate ownership when the user has explicitly selected a servant.
    if project.support_servant_id.is_some()
        && project.support_grand_craft_essence_ids[1].is_some()
        && project.support_grand_craft_essence_ids[1] != allowed_id
    {
        project.support_grand_craft_essence_ids[1] = None;
        project.support_grand_craft_essence_id_lists[1].clear();
        project.support_grand_bond_ce_mode = SupportGrandBondCeMode::Any;
    }
}

#[cfg(test)]
mod grand_bond_tests {
    use super::*;

    #[test]
    fn preserves_matching_ce_and_clears_both_legacy_and_list_fields_on_mismatch() {
        let mut project: Project = serde_json::from_value(serde_json::json!({
            "id":"grand-bond-test", "name":"冠位", "slots":[],
            "supportServantId":2,
            "supportGrandCraftEssenceIds":[10,191,30],
            "supportGrandCraftEssenceIdLists":[[10],[191],[30]],
            "supportGrandBondCeMode":"bondNp"
        }))
        .unwrap();
        normalize_grand_bond_selection(&mut project, Some(191));
        assert_eq!(project.support_grand_craft_essence_ids[1], Some(191));
        assert_eq!(
            project.support_grand_bond_ce_mode,
            SupportGrandBondCeMode::BondNp
        );
        normalize_grand_bond_selection(&mut project, Some(192));
        assert_eq!(
            project.support_grand_craft_essence_ids,
            [Some(10), None, Some(30)]
        );
        assert!(project.support_grand_craft_essence_id_lists[1].is_empty());
        assert_eq!(
            project.support_grand_bond_ce_mode,
            SupportGrandBondCeMode::Any
        );
    }

    #[test]
    fn unpinned_support_retains_existing_bond_ce_when_saved_again() {
        let mut project: Project = serde_json::from_value(serde_json::json!({
            "id":"ce-only-test", "name":"冠位礼装", "slots":[],
            "supportGrandMode":true,
            "supportGrandCraftEssenceIds":[10,191,30],
            "supportGrandCraftEssenceIdLists":[[10],[191],[30]],
            "supportGrandBondCeMode":"bondNp"
        }))
        .unwrap();
        normalize_grand_bond_selection(&mut project, None);
        assert_eq!(
            project.support_grand_craft_essence_ids,
            [Some(10), Some(191), Some(30)]
        );
        assert_eq!(project.support_grand_craft_essence_id_lists[1], vec![191]);
        assert_eq!(
            project.support_grand_bond_ce_mode,
            SupportGrandBondCeMode::BondNp
        );

        // Pinning a new servant still invalidates the previous servant's CE.
        project.support_servant_id = Some(3);
        normalize_grand_bond_selection(&mut project, Some(192));
        assert!(project.support_grand_craft_essence_ids[1].is_none());
        assert!(project.support_grand_craft_essence_id_lists[1].is_empty());
    }
}

#[tauri::command]
pub(crate) fn delete_project(app: crate::ProfileApp, id: String) -> Result<(), String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let mut projects = read_projects(&app)?;
    let mut catalog = read_project_catalog(&app, &projects)?;
    projects.retain(|p| p.id != id);
    write_projects(&app, &projects)?;
    remove_project_from_catalog(&mut catalog, &id);
    write_project_catalog(&app, &catalog)?;
    let dir = profile_data_dir(&app).join("projects").join(&id);
    if dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
    Ok(())
}

pub(crate) fn load_battle_scenes(
    app: crate::ProfileApp,
    project_id: String,
) -> Result<Vec<BattleScene>, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    load_battle_scenes_from_root(&profile_data_dir(&app), &project_id)
}

pub(crate) fn load_advanced_battle_scenes(
    app: crate::ProfileApp,
    project_id: String,
) -> Result<Vec<AdvancedBattleScene>, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    load_advanced_battle_scenes_from_root(&profile_data_dir(&app), &project_id)
}

pub(crate) mod autofill;
pub(crate) mod bond_calculator;
mod catalog;
pub(crate) use catalog::*;

mod normalization;
pub(crate) use normalization::*;

mod recognition;
pub(crate) use recognition::*;

mod member_references;

mod command_editor;
pub(crate) use command_editor::*;

mod ui_settings;
pub(crate) use ui_settings::*;

mod startup;
pub(crate) use startup::*;

mod config_transfer;
pub(crate) use config_transfer::*;

mod file_commit;
mod formation;
pub(crate) use formation::*;
mod formation_share;
mod import_commit;
mod member_relocation;
mod owned_grand;
mod snapshots;
pub(crate) use owned_grand::*;
pub(crate) use snapshots::{read_config_snapshot, save_new_config};
pub(crate) use formation_share::*;

// ---------------------------------------------------------------------------
// Slot-servant delete
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeleteSlotServantResult {
    pub(crate) project: Project,
}

/// Remove only the servant restriction. Equipment conditions belong to the
/// support slot and continue to select candidates in the CE-only runner path.
#[tauri::command]
pub(crate) fn clear_support_servant(
    app: crate::ProfileApp,
    project_id: String,
) -> Result<Project, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let mut projects = read_projects(&app)?;
    let project = projects
        .iter_mut()
        .find(|project| project.id == project_id)
        .ok_or_else(|| format!("project not found: {project_id}"))?;
    clear_project_support_servant(project);
    let saved_project = normalize_project(project.clone());
    *project = saved_project.clone();
    write_projects(&app, &projects)?;
    Ok(saved_project)
}

pub(crate) fn clear_project_support_servant(project: &mut Project) {
    project.support_servant_id = None;
    project.support_servant_variant_key = None;
    // CE-only selection does not inspect servant levels or skills. Clear these
    // inactive restrictions so the saved settings describe the actual search.
    project.support_servant_level_min = None;
    project.support_noble_phantasm_level_min = None;
    project.support_star_map_score_min = None;
    project.support_grand_star_map_score_min = None;
    project.support_skill_level_mins = default_support_skill_level_mins();
    project.support_append_skill_level_mins = default_support_append_skill_level_mins();
    for slot in project.slots.iter_mut().filter(|slot| slot.kind == "support") {
        slot.servant_id = None;
        slot.servant_variant_key = None;
    }
}

#[tauri::command]
pub(crate) fn delete_slot_servant(
    app: crate::ProfileApp,
    project_id: String,
    slot_id: String,
) -> Result<DeleteSlotServantResult, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    let mut projects = read_projects(&app)?;
    let idx = projects
        .iter()
        .position(|p| p.id == project_id)
        .ok_or_else(|| format!("project not found: {project_id}"))?;
    clear_project_slot_servant(&mut projects[idx], &slot_id)?;

    let saved_project = normalize_project(projects[idx].clone());
    projects[idx] = saved_project.clone();
    write_projects(&app, &projects)?;

    Ok(DeleteSlotServantResult {
        project: saved_project,
    })
}

pub(crate) fn clear_project_slot_servant(
    project: &mut Project,
    slot_id: &str,
) -> Result<(), String> {
    let slot = project
        .slots
        .iter_mut()
        .find(|slot| slot.id == slot_id)
        .ok_or_else(|| format!("slot not found: {slot_id}"))?;
    let is_support = slot.kind == "support";
    slot.servant_id = None;
    slot.servant_variant_key = None;
    slot.clear_owned_grand();
    slot.craft_essence_id = None;
    slot.craft_essence_ids.clear();
    slot.craft_essence_multi_select = false;
    slot.craft_essence_mlb_required = true;

    if is_support {
        project.support_servant_id = None;
        project.support_servant_variant_key = None;
        project.support_servant_level_min = None;
        project.support_noble_phantasm_level_min = None;
        project.support_star_map_score_min = None;
        project.support_grand_star_map_score_min = None;
        project.support_skill_level_mins = default_support_skill_level_mins();
        project.support_append_skill_level_mins = default_support_append_skill_level_mins();
        project.support_grand_mode = false;
        project.support_grand_craft_essence_ids = default_support_grand_craft_essence_ids();
        project.support_grand_craft_essence_id_lists =
            default_support_grand_craft_essence_id_lists();
        project.support_grand_craft_essence_mlb_required =
            default_support_grand_craft_essence_mlb_required();
        project.support_grand_bond_ce_mode = SupportGrandBondCeMode::Any;
    }
    Ok(())
}
