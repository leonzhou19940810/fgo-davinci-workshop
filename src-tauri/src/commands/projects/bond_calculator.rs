use super::*;
use crate::commands::automation::cn_bond_rotation::{by_cost, SeatCost};
use crate::commands::catalog::autofill::cn_servant_cost;
use crate::{
    bond_team_autofill::{
        bond_tables as tables,
        calculator::{
            effective_rotation_target, BondCalculationResult, Bonuses, Calculator, Request, Row,
            Strategy,
        },
    },
    chaldea_account::AccountStore,
    commands::{
        automation::cn_bond_rotation as rotation,
        quest_guide::{bond_quest_labels, QuestGuideCache},
    },
};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Options {
    presets: &'static [tables::Preset],
    quests: Vec<QuestOption>,
    servants: Vec<ServantOption>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QuestOption {
    quest_id: u32,
    label: String,
    base_bond: u32,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServantOption {
    atlas_id: u32,
    collection_no: u32,
    name: String,
    rarity: u8,
}

fn names(server: Server) -> HashMap<u32, String> {
    let mut names = HashMap::new();
    if let Ok(catalog) = crate::commands::catalog::servants_data_for_server(server) {
        for s in catalog.iter() {
            let name = if server == Server::Jp {
                &s.name_jp
            } else {
                s.name_cn_server.as_ref().unwrap_or(&s.name_cn)
            };
            names.entry(s.atlas_id).or_insert_with(|| name.clone());
        }
    }
    names
}

#[tauri::command]
pub(crate) async fn get_bond_calculator_presets(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    keyword: Option<String>,
) -> Result<Options, String> {
    let mut quests = Vec::new();
    if let Some(keyword) = keyword.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        for (quest_id, label) in bond_quest_labels(&app, &cache, keyword).await? {
            if let Some(base_bond) = tables::quest_bond(quest_id) {
                quests.push(QuestOption {
                    quest_id,
                    label,
                    base_bond,
                });
            }
        }
    }
    let names = names(*app.state::<Mutex<Server>>().lock_or_recover());
    let mut servants: Vec<_> = tables::servants()
        .map(|s| ServantOption {
            atlas_id: s.atlas_id,
            collection_no: s.collection_no,
            rarity: s.rarity,
            name: names
                .get(&s.atlas_id)
                .cloned()
                .unwrap_or_else(|| format!("ID {}", s.atlas_id)),
        })
        .collect();
    servants.sort_by_key(|s| (s.collection_no == 0, s.collection_no));
    Ok(Options {
        presets: tables::presets(),
        quests,
        servants,
    })
}

fn selected_project(app: &crate::ProfileApp, id: Option<&str>) -> Result<Option<Project>, String> {
    id.map(|id| {
        read_projects(app)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "队伍不存在，请重新选择".to_string())
    })
    .transpose()
}

fn rotation_target(project: Option<&Project>, explicit: Option<u8>) -> Option<u32> {
    let team = project.and_then(|p| p.bond_rotation.as_ref()?.target_bond_level);
    effective_rotation_target(team, explicit.map(u32::from))
}

fn with_calculator<T>(
    app: &crate::ProfileApp,
    project: Option<&Project>,
    base: u32,
    bonuses: &Bonuses,
    explicit_target: Option<u8>,
    run: impl FnOnce(&Calculator, Vec<String>) -> Result<T, String>,
) -> Result<T, String> {
    let server = *app.state::<Mutex<Server>>().lock_or_recover();
    let mut warnings = Vec::new();
    let snapshot = match app.state::<AccountStore>().snapshot() {
        Ok(snapshot) => snapshot.filter(|a| a.server == server),
        Err(e) => {
            warnings.push(e);
            None
        }
    };
    let team = if let Some(project) = project {
        let (team, notes) = autofill::bond_formation(app, server, project, snapshot.as_ref())?;
        warnings.extend(notes);
        Some(team)
    } else {
        None
    };
    run(
        &Calculator {
            rotation_target: rotation_target(project, explicit_target),
            base,
            bonuses,
            snapshot: snapshot.as_ref(),
            team: team.as_ref(),
            names: &names(server),
        },
        warnings,
    )
}

#[tauri::command]
pub(crate) async fn calculate_bond_plan(
    app: crate::ProfileApp,
    request: Request,
) -> Result<BondCalculationResult, String> {
    let work = app.state::<ProfileWork>().reserve_io()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _work = work;
        with_calculator(
            &app,
            selected_project(&app, request.project_id.as_deref())?.as_ref(),
            request.base_bond,
            &request.bonuses,
            None,
            |calc, warnings| {
                let mut result = calc.plan(request.manual.as_ref())?;
                result.warnings.extend(warnings);
                Ok(result)
            },
        )
    })
    .await
    .map_err(|_| "羁绊计算任务失败")?
}

#[tauri::command]
pub(crate) async fn suggest_bond_rotation_candidates(
    app: crate::ProfileApp,
    project_id: Option<String>,
    base_bond: u32,
    target_bond_level: Option<u8>,
    strategy: Strategy,
    slot_id: Option<String>,
    bonuses: Option<Bonuses>,
) -> Result<Vec<Row>, String> {
    let work = app.state::<ProfileWork>().reserve_io()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _work = work;
        let project = selected_project(&app, project_id.as_deref())?;
        ranked_candidates(
            &app,
            project.as_ref(),
            slot_id.as_deref(),
            strategy,
            base_bond,
            &bonuses.unwrap_or_default(),
            target_bond_level,
        )
    })
    .await
    .map_err(|_| "羁绊候补计算任务失败")?
}

fn ranked_candidates(
    app: &crate::ProfileApp,
    project: Option<&Project>,
    slot_id: Option<&str>,
    strategy: Strategy,
    base: u32,
    bonuses: &Bonuses,
    target: Option<u8>,
) -> Result<Vec<Row>, String> {
    with_calculator(app, project, base, bonuses, target, |calc, _| {
        let slot = calc
            .team
            .map(|team| {
                team.slots
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(i, s)| *i != team.support && slot_id.is_none_or(|id| s.id == id))
                    .map(|(i, _)| i)
                    .ok_or("轮换位置已变化，请重新选择")
            })
            .transpose()?;
        calc.candidates(slot, strategy)
    })
}

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CandidateEdit {
    MoveUp(u32),
    MoveDown(u32),
    Remove(u32),
}

fn edit_existing(project: &mut Project, slot_id: &str, edit: CandidateEdit) -> Result<(), String> {
    use CandidateEdit::*;
    let slots = &mut project
        .bond_rotation
        .as_mut()
        .ok_or("候补名单已变化")?
        .slots;
    let slot = slots
        .iter_mut()
        .find(|s| s.slot_id == slot_id)
        .ok_or("候补位置已变化")?;
    let id = match edit {
        MoveUp(id) | MoveDown(id) | Remove(id) => id,
    };
    let index = slot
        .candidates
        .iter()
        .position(|n| *n == id)
        .ok_or("候补名单已变化")?;
    match edit {
        MoveUp(_) if index > 0 => slot.candidates.swap(index, index - 1),
        MoveDown(_) if index + 1 < slot.candidates.len() => slot.candidates.swap(index, index + 1),
        Remove(_) => {
            slot.candidates.retain(|n| *n != id);
            if slot.candidates.is_empty() {
                slots.retain(|s| s.slot_id != slot_id);
            }
        }
        _ => return Err("候补顺序已变化，请重新选择".into()),
    }
    Ok(())
}

#[derive(Default)]
struct CandidateChange {
    candidate_ids: Option<Vec<u32>>,
    limit: Option<usize>,
    edit: Option<CandidateEdit>,
}

fn apply_in_store(
    store: &ProjectStoreLock,
    root: &Path,
    project_id: &str,
    slot_id: &str,
    change: CandidateChange,
    rank: impl FnOnce(&Project) -> Result<Vec<u32>, String>,
) -> Result<Project, String> {
    let _guard = store.lock()?;
    let path = root.join("projects.json");
    let mut projects = read_projects_from_path(&path)?;
    let project = projects
        .iter_mut()
        .find(|p| p.id == project_id)
        .ok_or("队伍不存在，请重新选择")?;
    let index = project
        .slots
        .iter()
        .position(|s| s.id == slot_id)
        .ok_or("轮换位置已变化，请重新选择")?;
    if !matches!(change.edit, Some(CandidateEdit::Remove(_))) {
        let scenes = if project.advanced_mode {
            serde_json::to_value(load_advanced_battle_scenes_from_root(root, project_id)?)
        } else {
            serde_json::to_value(config_transfer::read_battle_scenes_snapshot(root, project_id)?.0)
        }
        .map_err(|_| "无法核对战斗指令")?;
        let protected = rotation::referenced_slots(project, &scenes);
        if let Some(reason) = rotation::slot_lock_reason(project, index, &protected) {
            return Err(reason);
        }
    }
    if let Some(edit) = change.edit {
        edit_existing(project, slot_id, edit)?;
    } else {
        let ranked = rank(project)?;
        merge_candidates(project, slot_id, change.candidate_ids, change.limit, ranked)?;
    }
    let updated = project.clone();
    write_projects_to_path(&path, &projects)?;
    Ok(updated)
}

fn merge_candidates(
    project: &mut Project,
    slot_id: &str,
    candidate_ids: Option<Vec<u32>>,
    limit: Option<usize>,
    ranked: Vec<u32>,
) -> Result<(), String> {
    let available: std::collections::BTreeSet<_> = ranked.iter().copied().collect();
    let eligible = |id: &u32| {
        *id != 0
            && available.contains(id)
            && !project
                .slots
                .iter()
                .any(|s| s.kind == "servant" && s.servant_id == Some(*id))
    };
    if candidate_ids
        .as_ref()
        .is_some_and(|ids| ids.is_empty() || !ids.iter().all(eligible))
    {
        return Err("候补未持有、已在队伍中或已达换人目标，请重新计算".into());
    }
    if ranked.is_empty() {
        return Err("没有符合条件的候补，请先同步迦勒底或手动导入抓包".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    let existing = project
        .bond_rotation
        .as_ref()
        .and_then(|r| r.slots.iter().find(|s| s.slot_id == slot_id))
        .into_iter()
        .flat_map(|s| s.candidates.iter().copied());
    // Preserve manual priority. The limit applies to the final unique,
    // eligible list, including any candidates already held in the slot.
    let merged = existing
        .chain(candidate_ids.as_deref().unwrap_or(&ranked).iter().copied())
        .filter(|id| eligible(id) && seen.insert(*id))
        .take(limit.unwrap_or(usize::MAX))
        .collect::<Vec<_>>();
    if merged.is_empty() {
        return Err("未选择要加入的候补".into());
    }
    let slots = &mut project
        .bond_rotation
        .get_or_insert_with(Default::default)
        .slots;
    if let Some(slot) = slots.iter_mut().find(|s| s.slot_id == slot_id) {
        slot.candidates = merged;
    } else {
        slots.push(BondRotationSlot {
            slot_id: slot_id.into(),
            candidates: merged,
        });
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn apply_suggested_bond_rotation_candidates(
    app: crate::ProfileApp,
    project_id: String,
    slot_id: String,
    candidate_ids: Option<Vec<u32>>,
    strategy: Option<Strategy>,
    limit: Option<usize>,
    edit: Option<CandidateEdit>,
    base_bond: Option<u32>,
    bonuses: Option<Bonuses>,
    target_bond_level: Option<u8>,
) -> Result<Project, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = profile_data_dir(&app);
        apply_in_store(
            app.state::<ProjectStoreLock>().inner(),
            &root,
            &project_id,
            &slot_id,
            CandidateChange {
                candidate_ids,
                limit,
                edit,
            },
            |project| {
                let base = base_bond
                    .or_else(|| {
                        project
                            .activity_quest
                            .as_ref()
                            .and_then(|q| tables::quest_bond(q.quest_id))
                    })
                    .unwrap_or(855);
                let rows = ranked_candidates(
                    &app,
                    Some(project),
                    Some(&slot_id),
                    strategy.unwrap_or(Strategy::Efficiency),
                    base,
                    &bonuses.unwrap_or_default(),
                    target_bond_level,
                )?;
                let ids = rows.into_iter().map(|r| r.collection_no).collect();
                let old = project
                    .slots
                    .iter()
                    .find(|s| s.id == slot_id)
                    .and_then(|s| s.servant_id);
                Ok(match old {
                    // Dearer ones stay last. The cost limit may leave room.
                    Some(old) => {
                        let (fits, over) = by_cost(SeatCost::of(old), ids, cn_servant_cost);
                        [fits, over].concat()
                    }
                    None => ids,
                })
            },
        )
    })
    .await
    .map_err(|_| "写入羁绊候补失败")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_ten_does_not_widen_nine_bond_preview_or_saved_candidates() {
        use crate::chaldea_account::{AccountCatalog, ImportMetadata};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let snapshot = AccountStore::new(root.into())
            .import_snapshot(
                r#"{"cache":{"replaced":{"userGame":[{"userId":1}],
            "userSvt":[{"id":1,"svtId":100100},{"id":2,"svtId":100200}],
            "userSvtCollection":[
                {"svtId":100100,"friendshipRank":9,"friendship":1270000,"friendshipExceedCount":0},
                {"svtId":100200,"friendshipRank":8,"friendship":900000,"friendshipExceedCount":0}
            ]}}}"#,
                Server::Cn,
                ImportMetadata {
                    capture_id: "test".into(),
                    captured_at: 1,
                },
                &AccountCatalog::default(),
            )
            .unwrap();
        let calc = Calculator {
            rotation_target: None,
            base: 855,
            bonuses: &Bonuses::default(),
            snapshot: Some(&snapshot),
            team: None,
            names: &HashMap::new(),
        };
        let mut project = new_project("九绊队伍".into(), false, Default::default());
        project.slots[0].servant_id = Some(7);
        let slot = &project.slots[0].id;
        project.bond_rotation = Some(BondRotationSettings {
            enabled: true,
            target_bond_level: Some(9),
            slots: vec![],
            ..Default::default()
        });
        write_projects_to_path(&root.join("projects.json"), &[project.clone()]).unwrap();
        let store = ProjectStoreLock::new(dir.path().into(), Default::default());
        for strategy in [Strategy::Closest, Strategy::FastestSq, Strategy::Efficiency] {
            let rank = |p: &Project| {
                Calculator {
                    rotation_target: rotation_target(Some(p), Some(10)),
                    ..calc
                }
                .candidates(None, strategy)
                .map(|rows| {
                    rows.into_iter()
                        .map(|r| r.collection_no)
                        .collect::<Vec<_>>()
                })
            };
            let preview = rank(&project).unwrap();
            assert_eq!(preview, [3]);
            let apply = |candidate_ids| {
                apply_in_store(
                    &store,
                    root,
                    &project.id,
                    slot,
                    CandidateChange {
                        candidate_ids,
                        ..Default::default()
                    },
                    rank,
                )
            };
            assert!(apply(Some(vec![2])).is_err());
            let saved = apply(None).unwrap();
            assert_eq!(saved.bond_rotation.unwrap().slots[0].candidates, preview);
        }
    }

    #[test]
    fn locked_slot_only_allows_removing_existing_candidates_and_clears_the_last_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projects.json");
        let store = ProjectStoreLock::new(dir.path().into(), Default::default());
        let mut project = new_project("已锁定".into(), false, Default::default());
        project.slots[0].servant_id = Some(2);
        project.slots[0].owned_grand_mode = true;
        let slot = &project.slots[0].id;
        project.bond_rotation = Some(BondRotationSettings {
            enabled: true,
            slots: vec![BondRotationSlot {
                slot_id: slot.clone(),
                candidates: vec![3, 4],
            }],
            ..Default::default()
        });
        write_projects_to_path(&path, &[project.clone()]).unwrap();
        let validate = |p: &Project| {
            rotation::validate_settings(p, p.bond_rotation.as_ref().unwrap(), &Default::default())
        };
        assert!(validate(&project).unwrap_err().contains("锁定"));
        let apply = |edit, candidate_ids| {
            apply_in_store(
                &store,
                dir.path(),
                &project.id,
                slot,
                CandidateChange {
                    edit,
                    candidate_ids,
                    limit: None,
                },
                |_| panic!("a locked slot never needs candidate ranking"),
            )
        };
        assert!(apply(None, Some(vec![5])).unwrap_err().contains("锁定"));
        assert!(apply(None, None).unwrap_err().contains("锁定"));
        for edit in [CandidateEdit::MoveUp(4), CandidateEdit::MoveDown(3)] {
            assert!(apply(Some(edit), None).unwrap_err().contains("锁定"));
        }
        let remove = |id| apply(Some(CandidateEdit::Remove(id)), None);
        assert!(remove(99).is_err());
        assert_eq!(
            remove(3).unwrap().bond_rotation.unwrap().slots[0].candidates,
            [4]
        );
        remove(4).unwrap();
        let saved = &read_projects_from_path(&path).unwrap()[0];
        assert!(saved.bond_rotation.as_ref().unwrap().slots.is_empty());
        validate(saved).unwrap();
    }

    #[test]
    fn locked_commit_uses_latest_target_and_preserves_other_slots_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("projects.json");
        let store = ProjectStoreLock::new(dir.path().into(), Default::default());
        let mut p = new_project("队伍".into(), false, Default::default());
        p.slots[0].servant_id = Some(2);
        let id = p.slots[0].id.clone();
        p.bond_rotation = Some(BondRotationSettings {
            target_bond_level: Some(9),
            enabled: false,
            slots: vec![
                BondRotationSlot {
                    slot_id: "other".into(),
                    candidates: vec![7],
                },
                BondRotationSlot {
                    slot_id: id.clone(),
                    candidates: vec![3, 3, 9],
                },
            ],
            ..Default::default()
        });
        write_projects_to_path(&path, &[p.clone()]).unwrap();
        let rank = |current: &Project| {
            assert!(store.mutex.try_lock().is_err());
            assert_eq!(rotation_target(Some(current), None), Some(9));
            assert_eq!(rotation_target(Some(current), Some(12)), Some(9));
            Ok(vec![3, 4, 4, 6, 8])
        };
        let apply = |ids: Option<Vec<u32>>| {
            apply_in_store(
                &store,
                root,
                &p.id,
                &id,
                CandidateChange {
                    limit: ids.is_none().then_some(3),
                    candidate_ids: ids,
                    edit: None,
                },
                rank,
            )
        };
        for bad in [vec![3, 9], vec![2], vec![], vec![0]] {
            assert!(apply(Some(bad)).is_err());
        }
        assert_eq!(
            read_projects_from_path(&path).unwrap()[0]
                .bond_rotation
                .as_ref()
                .unwrap()
                .slots[1]
                .candidates,
            [3, 3, 9]
        );
        let saved = apply(None).unwrap();
        let settings = saved.bond_rotation.as_ref().unwrap();
        assert!(!settings.enabled);
        assert_eq!(settings.slots[0].candidates, [7]);
        assert_eq!(settings.slots[1].candidates, [3, 4, 6]);
        let mut latest = apply(Some(vec![8, 8, 6])).unwrap();
        assert_eq!(
            latest.bond_rotation.as_ref().unwrap().slots[1].candidates,
            [3, 4, 6, 8]
        );
        let edit = |edit| {
            apply_in_store(
                &store,
                root,
                &p.id,
                &id,
                CandidateChange {
                    edit: Some(edit),
                    ..Default::default()
                },
                |_| panic!("editing an existing entry does not need a snapshot"),
            )
        };
        edit(CandidateEdit::MoveUp(8)).unwrap();
        edit(CandidateEdit::MoveDown(3)).unwrap();
        latest = edit(CandidateEdit::Remove(6)).unwrap();
        assert_eq!(
            latest.bond_rotation.as_ref().unwrap().slots[1].candidates,
            [4, 3, 8]
        );
        assert!(edit(CandidateEdit::Remove(99)).is_err());
        latest.slots[0].owned_grand_mode = true;
        write_projects_to_path(&path, &[latest]).unwrap();
        assert!(apply(Some(vec![4])).unwrap_err().contains("锁定"));
        assert!(apply_in_store(
            &store,
            root,
            &p.id,
            "missing",
            CandidateChange::default(),
            rank
        )
        .is_err());
    }
}
