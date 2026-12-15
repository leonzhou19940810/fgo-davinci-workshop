//! Preview and apply are separate profile-scoped operations. Only the latter writes.
use crate::sync_util::MutexExt;
use super::*;
use crate::bond_team_autofill::{
    rules::{member_score, BondState, BonusSource, Effect, Seat},
    solve, SolveResult,
};
use crate::commands::catalog::{
    autofill::{planner_catalog, regional_forms},
    catalog_generation, trait_label,
};
use crate::packet_capture::HistoryStore;
use crate::profiles::shared_resources::{asset_change_revision, Resource};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod input;
use input::{Materials, Prepared};
#[cfg(test)]
mod tests;

const GRAND_AUTOFILL_CE_SLOTS: [usize; 2] = [0, 2];

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Confirmations {
    forms: BTreeMap<u32, String>,
    tiers: BTreeMap<String, bool>,
    #[serde(rename = "rewardTiers")]
    reward_tiers: BTreeMap<String, bool>,
}

#[derive(Serialize)]
pub(super) struct FormControl {
    member: u32,
    options: Vec<FormOption>,
}
#[derive(Serialize)]
pub(super) struct FormOption {
    variant: String,
    cost: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    preview_id: Option<String>,
    before_cost: Option<u32>,
    after_cost: Option<u32>,
    cap: Option<u32>,
    before: u64,
    after: u64,
    slots: Vec<PreviewSlot>,
    warnings: Vec<String>,
    blockers: Vec<String>,
    forms: Vec<FormControl>,
    tiers: Vec<String>,
    reward_tiers: Vec<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewSlot {
    id: String,
    support: bool,
    servant_id: Option<u32>,
    variant: Option<String>,
    ce_id: Option<u32>,
    mlb: Option<bool>,
    added_member: bool,
    added_ce: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reward: Option<PreviewEquipment>,
    before: u64,
    after: u64,
    note: Option<String>,
    bonuses: Vec<BonusLine>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewEquipment {
    ce_id: Option<u32>,
    mlb: Option<bool>,
    added: bool,
}

#[derive(Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum PreviewSource {
    Equipment { slot: usize },
    RewardEquipment { slot: usize, id: u32 },
    Borrowed { ids: Vec<u32> },
    Guidance { slot: usize },
    Frontline,
    StartingSupport,
}

#[derive(Serialize)]
struct BonusLine {
    #[serde(flatten)]
    source: PreviewSource,
    rate: u32,
    #[serde(rename = "traitLabels", skip_serializing_if = "Vec::is_empty")]
    trait_labels: Vec<String>,
}

/// Called for effects that the scorer already accepted. Only a fully satisfied
/// alternative contributes its traits, even when another group partially matches.
fn effect_labels(effect: &Effect, target: &[u32], wearer: &[u32]) -> Vec<String> {
    let matched_groups = effect
        .target_groups
        .iter()
        .filter(|group| group.iter().all(|id| target.contains(id)))
        .flatten();
    let mut labels = Vec::new();
    for id in effect
        .target_any
        .iter()
        .filter(|id| target.contains(id))
        .chain(matched_groups)
        .chain(effect.target_individuality.iter())
    {
        let label = trait_label(u64::from(*id));
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    for id in effect.wearer_any.iter().filter(|id| wearer.contains(id)) {
        let label = format!("装备者·{}", trait_label(u64::from(*id)));
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels
}

fn present(project: &Project, prepared: Prepared) -> (Preview, SolveResult) {
    let result = solve(&prepared.input);
    let mut warnings = prepared.warnings;
    let mut blockers = prepared.blockers;
    if prepared
        .cap
        .is_some_and(|cap| prepared.cost_known && result.before_cost > cap)
    {
        blockers.insert("现有队伍已超过抓包的 Cost 上限，请检查编队或切换记录".into());
    }
    for id in &result.conflicts {
        let pos = project
            .slots
            .iter()
            .position(|s| &s.id == id)
            .unwrap_or_default()
            + 1;
        warnings.insert(format!("第 {pos} 位已有从者与戴冠战职阶不符，保留原配置"));
    }
    let seats: Vec<_> = prepared
        .input
        .slots
        .iter()
        .zip(&result.changes)
        .map(|(slot, change)| Seat {
            member: slot.member.as_ref().or(change.member.as_ref()),
            equipment: slot
                .equipment
                .as_ref()
                .or(change.equipment.as_ref())
                .map(|c| &c.equipment),
            reward: slot
                .reward
                .as_ref()
                .or(change.reward.as_ref())
                .map(|c| &c.equipment),
        })
        .collect();
    let slots: Vec<_> = project
        .slots
        .iter()
        .enumerate()
        .zip(&result.changes)
        .map(|((i, s), c)| {
            let support = i == prepared.input.support;
            let member = seats[i].member;
            let eq = prepared.input.slots[i]
                .equipment
                .as_ref()
                .or(c.equipment.as_ref());
            let mut bonuses: Vec<BonusLine> = Vec::new();
            let after = member_score(
                &seats,
                i,
                prepared.input.support,
                &prepared.input.borrowed,
                |source, rate| {
                    let labels_for = |effect: &Effect, slot: usize| {
                        effect_labels(
                            effect,
                            member.map_or(&[][..], |m| m.traits.as_slice()),
                            seats[slot].member.map_or(&[][..], |m| m.traits.as_slice()),
                        )
                    };
                    let (source, trait_labels) = match source {
                        BonusSource::Equipment(slot, effect) => {
                            (PreviewSource::Equipment { slot }, labels_for(effect, slot))
                        }
                        BonusSource::Reward(slot, id, effect) => (
                            PreviewSource::RewardEquipment { slot, id },
                            labels_for(effect, slot),
                        ),
                        BonusSource::BorrowedEffect(n) => (
                            PreviewSource::Borrowed {
                                ids: prepared.borrowed_ce_ids[n].clone(),
                            },
                            labels_for(&prepared.input.borrowed[n], prepared.input.support),
                        ),
                        BonusSource::Guidance(slot) => (PreviewSource::Guidance { slot }, vec![]),
                        BonusSource::Frontline => (PreviewSource::Frontline, vec![]),
                        BonusSource::StartingSupport => (PreviewSource::StartingSupport, vec![]),
                    };
                    if let Some(line) = bonuses
                        .iter_mut()
                        .find(|line| line.source == source && line.trait_labels == trait_labels)
                    {
                        line.rate += rate;
                    } else {
                        bonuses.push(BonusLine {
                            source,
                            rate,
                            trait_labels,
                        });
                    }
                },
            );
            debug_assert_eq!(after, c.after);
            let id = member.map(|m| m.id);
            let mut notes = vec![];
            if !support {
                if let Some(m) = member {
                    match m.earning {
                        BondState::Unknown => notes.push(if m.id == 1 {
                            "玛修的剧情牵绊上限待定，自身收益暂计零"
                        } else {
                            "牵绊上限待定，自身收益暂计零"
                        }),
                        BondState::Capped => notes.push("已达当前牵绊上限"),
                        _ => {}
                    }
                    if prepared.uncertain.contains(&m.id) {
                        notes.push("形态特性待定，仅计共通特性")
                    }
                    if m.guidance {
                        notes.push("梦火的引导生效")
                    }
                }
            }
            let mlb = if support {
                None
            } else if c.equipment.is_some() {
                eq.map(|c| c.equipment.mlb)
            } else {
                s.owned_craft_essence_mlb
                    .or_else(|| eq.filter(|c| c.instance != 0).map(|c| c.equipment.mlb))
            };
            PreviewSlot {
                id: s.id.clone(),
                support,
                servant_id: id,
                variant: member.and_then(|m| m.variant.clone()).or_else(|| {
                    if support {
                        project.support_servant_variant_key.clone()
                    } else {
                        s.servant_variant_key.clone()
                    }
                }),
                ce_id: eq.map(|c| c.equipment.id).or(s.craft_essence_id),
                mlb,
                added_member: c.member.is_some(),
                added_ce: c.equipment.is_some(),
                reward: prepared.input.slots[i].reward_open.then(|| {
                    let copy = prepared.input.slots[i]
                        .reward
                        .as_ref()
                        .or(c.reward.as_ref());
                    PreviewEquipment {
                        ce_id: copy.map(|c| c.equipment.id),
                        mlb: s
                            .owned_grand_craft_essence_mlb
                            .or_else(|| copy.filter(|c| c.instance != 0).map(|c| c.equipment.mlb)),
                        added: c.reward.is_some(),
                    }
                }),
                before: c.before,
                after,
                bonuses,
                note: (!notes.is_empty()).then(|| notes.join("。")),
            }
        })
        .collect();
    if prepared.input.slots.iter().enumerate().any(|(i, s)| {
        i != prepared.input.support && s.member.is_none() && result.changes[i].member.is_none()
    }) {
        warnings.insert("部分位置留空，当前预算和已核实库存下没有更优的补位方案".into());
    }
    let view = Preview {
        preview_id: None,
        before_cost: prepared.cost_known.then_some(result.before_cost),
        after_cost: prepared.cost_known.then_some(result.after_cost),
        cap: prepared.cap,
        before: slots.iter().map(|s| s.before).sum(),
        after: slots.iter().map(|s| s.after).sum(),
        slots,
        warnings: warnings.into_iter().collect(),
        blockers: blockers.into_iter().collect(),
        forms: prepared.forms,
        tiers: prepared.tiers,
        reward_tiers: prepared.reward_tiers,
    };
    (view, result)
}

pub(super) struct Pending {
    token: String,
    capture: String,
    server: Server,
    generation: u64,
    asset_revision: Option<String>,
    formation: serde_json::Value,
    plan: Option<SolveResult>,
}

fn formation(p: &Project) -> serde_json::Value {
    let slots: Vec<_> = p
        .slots
        .iter()
        .cloned()
        .map(|mut slot| {
            slot.owned_grand_bond_craft_essence_id = None;
            slot
        })
        .collect();
    serde_json::json!([
        slots,
        p.advanced_mode,
        p.grand_class,
        p.support_servant_id,
        p.support_servant_variant_key,
        p.support_grand_mode,
        GRAND_AUTOFILL_CE_SLOTS.map(|index| &p.support_grand_craft_essence_id_lists[index]),
        GRAND_AUTOFILL_CE_SLOTS.map(|index| p.support_grand_craft_essence_mlb_required[index]),
    ])
}
const STALE: &str = "预览依据已变化，请重新计算";

fn publish_preview(
    mut preview: Preview,
    plan: SolveResult,
    store_plan: impl FnOnce(SolveResult) -> Result<String, String>,
) -> Result<Preview, String> {
    if preview.blockers.is_empty()
        && plan.changes.iter().any(|change| {
            change.member.is_some() || change.equipment.is_some() || change.reward.is_some()
        })
    {
        preview.preview_id = Some(store_plan(plan)?);
    }
    Ok(preview)
}

#[tauri::command]
pub(crate) async fn preview_team_autofill(
    app: crate::ProfileApp,
    project_id: String,
    capture_id: String,
    confirmations: Confirmations,
) -> Result<Preview, String> {
    let lease = app.state::<ProfileWork>().reserve_io()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = lease;
        let store = app.state::<ProjectStoreLock>();
        let token = uuid::Uuid::new_v4().to_string();
        let server = *app.state::<Mutex<Server>>().lock_or_recover();
        let generation = catalog_generation();
        let asset_revision = asset_change_revision(&app_data_dir(&app));
        let project = {
            let _guard = store.lock()?;
            let project = read_projects(&app)?
                .into_iter()
                .find(|p| p.id == project_id)
                .ok_or("队伍已删除")?;
            store.autofill.lock_or_recover().insert(
                project_id.clone(),
                Pending {
                    token: token.clone(),
                    capture: capture_id.clone(),
                    server,
                    generation,
                    asset_revision: asset_revision.clone(),
                    formation: formation(&project),
                    plan: None,
                },
            );
            project
        };
        let inventory = app
            .state::<Arc<HistoryStore>>()
            .account_inventory(&capture_id, server)?;
        let catalog = planner_catalog()?;
        let forms = regional_forms(server);
        let empty = BTreeMap::new();
        let ce_root = resolve_ce_assets_dir(&app);
        let adapter = Materials {
            inventory: &inventory,
            catalog: &catalog,
            forms: forms.as_deref().unwrap_or(&empty),
            ce_root: ce_root.as_deref(),
            server,
            now: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        };
        let mut prepared = adapter.prepare(&project, &confirmations);
        if forms.is_err() {
            prepared
                .warnings
                .insert("缺少服区形态目录，可更新素材后重算".into());
        }
        let (preview, plan) = present(&project, prepared);
        publish_preview(preview, plan, |plan| {
            if catalog_generation() != generation
                || asset_change_revision(&app_data_dir(&app)) != asset_revision
            {
                return Err(STALE.into());
            }
            let mut previews = store.autofill.lock_or_recover();
            let pending = previews
                .get_mut(&project_id)
                .filter(|p| p.token == token)
                .ok_or(STALE)?;
            pending.plan = Some(plan);
            Ok(token)
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

impl Pending {
    fn apply(&self, project: &mut Project, server: Server, generation: u64) -> Result<(), String> {
        if self.server != server
            || self.generation != generation
            || self.formation != formation(project)
        {
            return Err(STALE.into());
        }
        let plan = self.plan.as_ref().ok_or(STALE)?;
        for change in &plan.changes {
            let s = project
                .slots
                .iter_mut()
                .find(|s| s.id == change.slot)
                .ok_or(STALE)?;
            if let Some(m) = &change.member {
                s.servant_id = Some(m.id);
                s.servant_variant_key = m.variant.clone();
            }
            if let Some(c) = &change.equipment {
                s.craft_essence_id = Some(c.equipment.id);
                s.craft_essence_ids = vec![c.equipment.id];
                s.owned_craft_essence_mlb = Some(c.equipment.mlb);
            }
            if let Some(c) = &change.reward {
                s.owned_grand_craft_essence_id = Some(c.equipment.id);
                s.owned_grand_craft_essence_mlb = Some(c.equipment.mlb);
            }
        }
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn apply_team_autofill(
    app: crate::ProfileApp,
    preview_id: String,
) -> Result<Project, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<ProjectStoreLock>();
        let _guard = store.lock()?;
        let _assets = ProfileWork::reserve(&app, Resource::Assets)?;
        let server_state = app.state::<Mutex<Server>>();
        let server = server_state.lock_or_recover();
        let mut previews = store.autofill.lock_or_recover();
        let (id, pending) = previews
            .iter()
            .find(|(_, p)| p.token == preview_id)
            .ok_or(STALE)?;
        let mut projects = read_projects(&app)?;
        let project = projects.iter_mut().find(|p| &p.id == id).ok_or(STALE)?;
        if pending.asset_revision != asset_change_revision(&app_data_dir(&app)) {
            return Err(STALE.into());
        }
        pending.apply(project, *server, catalog_generation())?;
        let saved = project.clone();
        app.state::<Arc<HistoryStore>>()
            .with_autofill_record(&pending.capture, || write_projects(&app, &projects))?;
        previews.remove(&saved.id);
        Ok(saved)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Use the same configured equipment, form, support and reward-slot interpretation
/// for projections as for autofill. No solver or autofill ownership gate is run.
pub(super) fn bond_formation(
    app: &crate::ProfileApp,
    server: Server,
    project: &Project,
    snapshot: Option<&crate::chaldea_account::AccountSnapshot>,
) -> Result<(crate::bond_team_autofill::SolveInput, Vec<String>), String> {
    let prepared = snapshot_formation(app, server, project, snapshot, false)?;
    Ok((prepared.input, prepared.warnings.into_iter().collect()))
}

fn snapshot_formation(
    app: &crate::ProfileApp,
    server: Server,
    project: &Project,
    snapshot: Option<&crate::chaldea_account::AccountSnapshot>,
    rotation: bool,
) -> Result<Prepared, String> {
    let catalog = planner_catalog()?;
    let mut inventory = crate::packet_capture::AccountInventory::default();
    if let Some(snapshot) = snapshot {
        if rotation {
            inventory.cost_max = snapshot.master.cost_max.or_else(|| {
                app.state::<Arc<HistoryStore>>()
                    .account_inventory(&snapshot.source.capture_id, server)
                    .ok()?
                    .cost_max
            });
        }
        for card in &snapshot.cards {
            if rotation && card.in_storage {
                continue;
            }
            let atlas = u64::from(card.svt_id);
            if !rotation
                && catalog.ces.get(&atlas).is_some_and(|ce| {
                    card.in_storage
                        || !project.slots.iter().any(|s| {
                            s.craft_essence_id == Some(ce.collection_no)
                                || s.owned_grand_craft_essence_id == Some(ce.collection_no)
                        })
                })
            {
                continue;
            }
            if let Ok(id) = card.instance_id.parse() {
                let owned = inventory.cards.entry(id).or_default();
                owned.master_id = atlas;
                owned.limit_count = card.ascension;
            }
        }
        for row in &snapshot.collections {
            let bond = inventory.bonds.entry(u64::from(row.svt_id)).or_default();
            bond.rank = row.bond_level;
            bond.exceed = row.bond_limit_extensions;
        }
    }
    let forms = regional_forms(server).unwrap_or_default();
    let root = resolve_ce_assets_dir(app);
    let adapter = Materials {
        inventory: &inventory,
        catalog: &catalog,
        forms: &forms,
        ce_root: root.as_deref(),
        server,
        now: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    let mut prepared = adapter.prepare(project, &Confirmations::default());
    // Grand bond CEs are fixed, independent of the two autofill positions.
    for (i, slot) in project.slots.iter().enumerate() {
        let borrowed = i == prepared.input.support;
        let id = if borrowed && project.support_grand_mode {
            project.support_grand_craft_essence_ids[1]
        } else if slot.owned_grand_mode {
            slot.owned_grand_bond_craft_essence_id
        } else {
            None
        };
        let Some(ce) = id.and_then(|id| catalog.ces.values().find(|ce| ce.collection_no == id))
        else {
            continue;
        };
        let (equipment, _) = ce.equipment(root.as_deref(), server, true, borrowed);
        if borrowed {
            prepared.input.borrowed.extend(equipment.effects);
        } else if let Some(primary) = &mut prepared.input.slots[i].equipment {
            primary.equipment.effects.extend(equipment.effects);
        } else {
            prepared.input.slots[i].equipment = Some(crate::bond_team_autofill::Copy {
                instance: 0,
                equipment,
            });
        }
    }
    Ok(prepared)
}

pub(crate) struct RotationChoices {
    input: crate::bond_team_autofill::SolveInput,
    index: usize,
    fixed_ce: bool,
}

impl RotationChoices {
    fn prepare(
        mut prepared: Prepared,
        index: usize,
        fixed_ce: bool,
        excluded: &std::collections::BTreeSet<u32>,
    ) -> Result<Self, String> {
        if !prepared.blockers.is_empty() {
            return Err(format!(
                "自动补全换人无法核对：{}",
                prepared.blockers.into_iter().collect::<Vec<_>>().join("、")
            ));
        }
        let input = &mut prepared.input;
        if index == input.support
            || input
                .slots
                .get(index)
                .and_then(|s| s.member.as_ref())
                .is_none()
        {
            return Err("自动补全未找到当前自有从者".into());
        }
        // Only the live, capped seat is vacant. Other empty seats must not
        // compete for the budget or change the solver's frontline weights.
        input.slots[index].member = None;
        for (i, slot) in input.slots.iter_mut().enumerate() {
            slot.reward_open = false;
            if i != index && i != input.support && slot.member.is_none() {
                slot.member = Some(crate::bond_team_autofill::rules::Member {
                    id: 0,
                    cost: 0,
                    class: String::new(),
                    variant: None,
                    traits: vec![],
                    earning: BondState::Capped,
                    guidance: false,
                });
            }
        }
        input
            .members
            .retain(|m| !excluded.contains(&m.id) && m.earning == BondState::Earning);
        Ok(Self {
            input: prepared.input,
            index,
            fixed_ce,
        })
    }

    // Solve with every existing CE in place. Only then compare an optional
    // manual CE change for the chosen member, never fund a swap by removing gear.
    pub(crate) fn next(&mut self) -> Option<(u32, Option<u32>)> {
        let mut input = self.input.clone();
        input.copies.clear();
        let result = solve(&input);
        let member = result.changes.get(self.index)?.member.clone()?;
        let id = member.id;
        self.input.members.retain(|m| m.id != id);
        if self.fixed_ce {
            return Some((id, None));
        }
        input.slots[self.index].member = Some(member);
        input.members.clear();
        input.copies = self.input.copies.clone();
        let old = input.slots[self.index].equipment.take();
        if let Some(copy) = old {
            input.copies.push(copy);
        }
        for (i, slot) in input.slots.iter_mut().enumerate() {
            if i != self.index && i != input.support && slot.equipment.is_none() {
                slot.equipment = Some(crate::bond_team_autofill::Copy {
                    instance: 0,
                    equipment: Default::default(),
                });
            }
        }
        let suggested = solve(&input);
        let better = suggested.changes.iter().map(|s| s.after).sum::<u64>()
            > result.changes.iter().map(|s| s.after).sum::<u64>();
        let ce = suggested.changes[self.index]
            .equipment
            .as_ref()
            .filter(|_| better)
            .map(|c| c.equipment.id);
        Some((id, ce))
    }
}

pub(crate) fn rotation_choices(
    app: &crate::ProfileApp,
    project: &Project,
    index: usize,
    settings: &BondRotationSettings,
) -> Result<RotationChoices, String> {
    let snapshot = crate::chaldea_account::AccountStore::new(crate::paths::profile_data_dir(app))
        .snapshot()?
        .filter(|s| s.server == Server::Cn)
        .ok_or("请先同步或导入国服迦勒底账号快照，再按自动补全换人")?;
    let catalog = planner_catalog()?;
    let target = u64::from(settings.target_bond_level.unwrap_or(15));
    let excluded = snapshot
        .collections
        .iter()
        .filter(|row| row.bond_level.is_some_and(|l| l >= target))
        .filter_map(|row| {
            catalog
                .servants
                .get(&u64::from(row.svt_id))
                .map(|s| s.collection_no)
        })
        .collect();
    let prepared = snapshot_formation(app, Server::Cn, project, Some(&snapshot), true)?;
    RotationChoices::prepare(
        prepared,
        index,
        settings
            .fixed_ce_slot_ids
            .contains(&project.slots[index].id),
        &excluded,
    )
}

pub(crate) fn rotation_ce_name(id: u32) -> String {
    planner_catalog()
        .ok()
        .and_then(|c| {
            c.ces
                .values()
                .find(|ce| ce.collection_no == id)
                .map(|ce| ce.display_name(Server::Cn).to_owned())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("#{id}"))
}
