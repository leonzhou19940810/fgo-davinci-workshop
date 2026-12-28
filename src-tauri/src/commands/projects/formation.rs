//! One change to the lineup. The team and both command files are saved together.

use super::file_commit::{commit_with, NewFile};
use super::member_relocation::MemberMove;
use super::*;

#[derive(serde::Deserialize, Clone, Debug)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum FormationChange {
    Move {
        slot_id: String,
        over_slot_id: String,
    },
    Servant {
        slot_id: String,
        servant_id: u32,
        servant_variant_key: Option<String>,
    },
    CraftEssences {
        slot_id: String,
        craft_essence_ids: Vec<u32>,
        mlb_required: Option<bool>,
    },
    MlbRequired {
        slot_id: String,
        required: bool,
    },
}

impl FormationChange {
    fn apply(&self, slots: &mut Vec<ProjectSlot>) -> Result<(), String> {
        let find = |slots: &[ProjectSlot], id: &str| {
            slots
                .iter()
                .position(|slot| slot.id == id)
                .ok_or("编队位置已变化，请重新选择")
        };
        match self {
            Self::Move {
                slot_id,
                over_slot_id,
            } => {
                let from = find(slots, slot_id)?;
                let to = find(slots, over_slot_id)?;
                let slot = slots.remove(from);
                slots.insert(to, slot);
            }
            Self::Servant {
                slot_id,
                servant_id,
                servant_variant_key,
            } => {
                let index = find(slots, slot_id)?;
                let slot = &mut slots[index];
                if slot.kind != "servant" {
                    return Err("助战从者请在助战设置中选择".into());
                }
                slot.servant_id = Some(*servant_id);
                slot.servant_variant_key.clone_from(servant_variant_key);
            }
            Self::CraftEssences {
                slot_id,
                craft_essence_ids,
                mlb_required,
            } => {
                let index = find(slots, slot_id)?;
                let slot = &mut slots[index];
                slot.craft_essence_id = craft_essence_ids.first().copied();
                slot.craft_essence_ids.clone_from(craft_essence_ids);
                slot.craft_essence_multi_select =
                    slot.kind == "support" && craft_essence_ids.len() > 1;
                if let Some(required) = mlb_required {
                    slot.craft_essence_mlb_required = *required;
                }
            }
            Self::MlbRequired { slot_id, required } => {
                let index = find(slots, slot_id)?;
                slots[index].craft_essence_mlb_required = *required;
            }
        }
        Ok(())
    }

    fn concerns_commands(&self) -> bool {
        matches!(self, Self::Move { .. } | Self::Servant { .. })
    }
}

#[tauri::command]
pub(crate) fn change_formation(
    app: crate::ProfileApp,
    project_id: String,
    change: FormationChange,
) -> Result<Project, String> {
    let _guard = app.state::<ProjectStoreLock>().inner().lock()?;
    change_in_root(&profile_data_dir(&app), &project_id, &change, |path, bytes| {
        crate::storage::write_bytes_atomic(path, bytes, "编队保存")
    })
}

fn change_in_root(
    root: &Path,
    project_id: &str,
    change: &FormationChange,
    write: impl FnMut(&Path, &[u8]) -> Result<(), String>,
) -> Result<Project, String> {
    let mut projects = read_projects_from_path(&root.join("projects.json"))?;
    let index = projects
        .iter()
        .position(|project| project.id == project_id)
        .ok_or("队伍不存在，请重新选择")?;
    let previous = projects[index].clone();
    let mut next = previous.clone();
    change.apply(&mut next.slots)?;

    let mut files = Vec::new();
    let mut legacy = None;
    if change.concerns_commands() {
        let moved = MemberMove::new(&previous, &next);
        moved.grand_rules(&mut next.grand_card_strategy.custom_rules);

        let (mut scenes, old_file) = config_transfer::read_battle_scenes_file(root, project_id)?;
        legacy = old_file.filter(|_| !scenes.is_empty());
        scenes.iter_mut().for_each(|scene| moved.battle_scene(scene));
        files.extend(command_file(project_id, "battle_scenes.json", &scenes)?);

        let mut scenes = config_transfer::read_advanced_battle_scenes_file(root, project_id)?;
        scenes.iter_mut().for_each(|scene| moved.advanced_scene(scene));
        files.extend(command_file(project_id, "advanced_battle_scenes.json", &scenes)?);
    }
    projects[index] = update_preserving_slot_equipment(&previous, next);
    let saved = projects[index].clone();
    files.push(NewFile {
        path: vec!["projects.json".into()],
        contents: encode(&projects)?,
    });
    commit_with(root, files, write)?;
    if let Some(legacy) = legacy {
        // The current file wins from here on; the old name is only clutter.
        let _ = fs::remove_file(legacy);
    }
    Ok(saved)
}

fn encode<T: serde::Serialize>(value: &[T]) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(value).map_err(|error| format!("序列化编队失败：{error}"))
}

fn command_file<T: serde::Serialize>(
    project_id: &str,
    name: &str,
    scenes: &[T],
) -> Result<Option<NewFile>, String> {
    if scenes.is_empty() {
        return Ok(None);
    }
    Ok(Some(NewFile {
        path: vec!["projects".into(), project_id.into(), name.into()],
        contents: encode(scenes)?,
    }))
}

#[cfg(test)]
#[path = "formation_tests.rs"]
mod tests;
