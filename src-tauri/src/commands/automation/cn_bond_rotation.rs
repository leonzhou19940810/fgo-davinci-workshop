//! Explicit-slot bond rotation. Live gauges drive eligibility; account snapshots
//! only help present the user's owned candidate list.
use crate::sync_util::MutexExt;
use crate::chaldea_account::{AccountSnapshot, AccountStore, CardKind};
use crate::commands::catalog::servants_data;
use crate::models::{BondRotationSettings, Project};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[path = "cn_bond_rotation_game.rs"]
pub(crate) mod game;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BondGauge {
    pub level: u32,
    pub cap: u32,
}
impl BondGauge {
    pub fn at_cap(&self) -> Result<bool, String> {
        if self.cap == 0 || self.level > self.cap {
            return Err("未能核对当前羁绊等级与上限".into());
        }
        Ok(self.level == self.cap)
    }

    pub fn needs_rotation(&self, target: Option<u32>) -> Result<bool, String> {
        Ok(self.at_cap()? || target.is_some_and(|t| self.level >= t))
    }

    pub fn candidate_eligible(&self, target: Option<u32>) -> Result<bool, String> {
        Ok(!self.at_cap()? && target.is_none_or(|t| self.level < t))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RotationPlan {
    #[serde(default)]
    pub target_bond_level: Option<u32>,
    pub slot_id: String,
    pub slot_index: u32,
    /// App collection number, not the login table's raw Atlas svtId.
    pub old_servant_id: u32,
    pub new_servant_id: u32,
    pub source_bond: BondGauge,
    pub candidate_bond: BondGauge,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum RotationPhase {
    Planned,
    Selecting,
    Verified,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RotationRecord {
    pub plan: RotationPlan,
    pub phase: RotationPhase,
    #[serde(default)]
    pub before_signatures: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RotationSlotOption {
    pub slot_id: String,
    pub slot_index: u32,
    pub servant_id: Option<u32>,
    pub name: String,
    pub locked_reason: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RotationCandidateOption {
    pub servant_id: u32,
    pub name: String,
    pub class_name: String,
    pub bond_level: Option<u64>,
    /// A login record does not reliably define every special servant's cap.
    pub bond_cap: Option<u64>,
    pub owned: Option<bool>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RotationOptions {
    pub slots: Vec<RotationSlotOption>,
    pub candidates: Vec<RotationCandidateOption>,
    pub snapshot_captured_at: Option<u64>,
    pub warning: Option<String>,
}

/// Scan both legacy and current serialized instruction shapes. Member identity
/// takes precedence; support references never lock a same-id owned servant.
pub(crate) fn referenced_slots(project: &Project, scenes: &Value) -> BTreeSet<String> {
    fn walk(project: &Project, v: &Value, out: &mut BTreeSet<String>) {
        match v {
            Value::Array(a) => {
                for value in a {
                    walk(project, value, out);
                }
            }
            Value::Object(o) => {
                for (member, id, position, support) in [
                    (
                        "servantMemberId",
                        "servantId",
                        "servant",
                        "servantIsSupport",
                    ),
                    (
                        "targetMemberId",
                        "targetServantId",
                        "target",
                        "targetIsSupport",
                    ),
                    ("frontMemberId", "frontServantId", "front", "frontIsSupport"),
                    ("backMemberId", "backServantId", "back", "backIsSupport"),
                    ("memberId", "servantId", "card", "isSupport"),
                ] {
                    // Avoid interpreting a support action's servantId a second time
                    // as a generic owned-member rule.
                    if member == "memberId"
                        && (o.contains_key("servantIsSupport") || o.contains_key("servantMemberId"))
                    {
                        continue;
                    }
                    if member == "servantMemberId"
                        && (o.contains_key("isSupport")
                            || o.contains_key("memberId")
                            || o.contains_key("card"))
                    {
                        continue;
                    }
                    // Generic condition/member-priority rows also use memberId.
                    if o.get(support).and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    if let Some(member) = o.get(member).and_then(Value::as_str) {
                        if project
                            .slots
                            .iter()
                            .any(|s| s.id == member && s.kind == "servant")
                        {
                            out.insert(member.into());
                        }
                        continue;
                    }
                    if let Some(index) = o
                        .get(position)
                        .and_then(Value::as_str)
                        .or_else(|| {
                            (member == "memberId")
                                .then(|| o.get("servant").and_then(Value::as_str))
                                .flatten()
                        })
                        .and_then(|s| s.strip_prefix("servant_").or_else(|| s.strip_prefix("np_")))
                        .and_then(|s| s.split('_').next()?.parse::<usize>().ok())
                        .and_then(|n| n.checked_sub(1))
                    {
                        if let Some(s) = project.slots.get(index).filter(|s| s.kind == "servant") {
                            out.insert(s.id.clone());
                        }
                        continue;
                    }
                    if let Some(id) = o.get(id).and_then(Value::as_u64) {
                        for slot in project.slots.iter().filter(|s| {
                            s.kind == "servant" && s.servant_id == u32::try_from(id).ok()
                        }) {
                            out.insert(slot.id.clone());
                        }
                    }
                }
                // Slot based rules have no textual position/member identity.
                if o.get("isSupport").and_then(Value::as_bool) != Some(true)
                    && o.get("memberId").and_then(Value::as_str).is_none()
                {
                    if let Some(i) = o
                        .get("slotIndex")
                        .and_then(Value::as_u64)
                        .and_then(|n| usize::try_from(n).ok())
                    {
                        if let Some(s) = project.slots.get(i).filter(|s| s.kind == "servant") {
                            out.insert(s.id.clone());
                        }
                    }
                }
                for value in o.values() {
                    walk(project, value, out);
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(project, scenes, &mut out);
    out
}

pub(crate) fn slot_lock_reason(
    project: &Project,
    index: usize,
    protected: &BTreeSet<String>,
) -> Option<String> {
    let slot = project.slots.get(index)?;
    if slot.kind != "servant" {
        return Some("助战不参与轮换".into());
    }
    if slot.servant_id.is_none() {
        return Some("请先选择从者".into());
    }
    if slot.owned_grand_mode
        || project.grand_servants.iter().any(|g| {
            !g.is_support
                && g.member_id
                    .as_deref()
                    .map_or(g.slot_index == index as u32, |id| id == slot.id)
        })
    {
        return Some("冠位／战斗角色已锁定".into());
    }
    protected
        .contains(&slot.id)
        .then(|| "战斗指令使用此位置，已锁定".into())
}

pub(crate) fn protected_slots(
    app: &crate::ProfileApp,
    project: &Project,
) -> Result<BTreeSet<String>, String> {
    let scenes = if project.advanced_mode {
        serde_json::to_value(crate::commands::projects::load_advanced_battle_scenes(
            app.clone(),
            project.id.clone(),
        )?)
    } else {
        serde_json::to_value(crate::commands::projects::load_battle_scenes(
            app.clone(),
            project.id.clone(),
        )?)
    }
    .map_err(|e| e.to_string())?;
    Ok(referenced_slots(project, &scenes))
}

// Present rows can provide positive hints after a partial synchronization.
// Only complete ordinary + storage tables can establish a negative ownership
// hint. Missing coverage never turns an unknown servant into "not owned".
fn snapshot_section(snapshot: &AccountSnapshot, name: &str) -> bool {
    snapshot
        .sections
        .iter()
        .any(|s| s.name == name && (s.complete || s.captured_at.is_some()))
}
fn snapshot_candidate_hint(
    snapshot: Option<&AccountSnapshot>,
    server: crate::Server,
    atlas_id: u32,
) -> (Option<bool>, Option<u64>) {
    let Some(snapshot) = snapshot.filter(|s| s.server == server) else {
        return (None, None);
    };
    let known_card = snapshot.cards.iter().find(|c| {
        c.svt_id == atlas_id
            && snapshot_section(
                snapshot,
                if c.in_storage {
                    "userSvtStorage"
                } else {
                    "userSvt"
                },
            )
    });
    let owned = match known_card {
        Some(card) if card.kind == CardKind::Servant => Some(true),
        Some(_) => None,
        None if ["userSvt", "userSvtStorage"].iter().all(|name| {
            snapshot
                .sections
                .iter()
                .any(|s| s.name == *name && s.complete)
        }) =>
        {
            Some(false)
        }
        None => None,
    };
    let bond = snapshot_section(snapshot, "userSvtCollection")
        .then(|| {
            snapshot
                .collections
                .iter()
                .find(|s| s.svt_id == atlas_id)
                .and_then(|s| s.bond_level)
        })
        .flatten();
    (owned, bond)
}
fn snapshot_warning(snapshot: Option<&AccountSnapshot>, server: crate::Server) -> String {
    match snapshot {
        Some(s) if s.server != server => {
            "账号快照与当前服务器不同，添加候补前请同步当前服务器或导入抓包。".into()
        }
        Some(_) => "持有与羁绊等级来自上次同步；缺失信息显示未知，实际羁绊在游戏内核对。".into(),
        None => "尚未同步当前账号。添加候补前，请同步迦勒底或手动导入抓包。".into(),
    }
}

pub(crate) fn rotation_options(
    app: &crate::ProfileApp,
    project: &Project,
) -> Result<RotationOptions, String> {
    let catalog = servants_data()?;
    let protected = protected_slots(app, project)?;
    let server = *app
        .state::<std::sync::Mutex<crate::Server>>()
        .lock_or_recover();
    let snapshot = AccountStore::new(crate::paths::profile_data_dir(app)).snapshot();
    let (snapshot, warning) = match snapshot {
        Ok(s) => {
            let warning = Some(snapshot_warning(s.as_ref(), server));
            (s, warning)
        }
        Err(e) => (
            None,
            Some(format!(
                "账号快照暂不可用，添加候补前请重新同步或导入抓包。{e}"
            )),
        ),
    };
    let mut seen = BTreeSet::new();
    let candidates = catalog
        .iter()
        .filter(|s| seen.insert(s.id))
        .map(|s| {
            let (owned, bond_level) =
                snapshot_candidate_hint(snapshot.as_ref(), server, s.atlas_id);
            RotationCandidateOption {
                servant_id: s.id,
                name: s.name_cn_server.as_ref().unwrap_or(&s.name_cn).clone(),
                class_name: s.class.clone(),
                bond_level,
                bond_cap: None,
                owned,
            }
        })
        .collect();
    let slots = project
        .slots
        .iter()
        .enumerate()
        .map(|(i, s)| RotationSlotOption {
            slot_id: s.id.clone(),
            slot_index: i as u32,
            servant_id: s.servant_id,
            name: s
                .servant_id
                .and_then(|id| catalog.iter().find(|v| v.id == id))
                .map(|s| s.name_cn_server.as_ref().unwrap_or(&s.name_cn).clone())
                .unwrap_or_else(|| {
                    if s.kind == "support" {
                        "助战".into()
                    } else {
                        "未选从者".into()
                    }
                }),
            locked_reason: slot_lock_reason(project, i, &protected),
        })
        .collect();
    Ok(RotationOptions {
        slots,
        candidates,
        snapshot_captured_at: snapshot
            .as_ref()
            .filter(|s| s.server == server)
            .map(|s| s.source.captured_at),
        warning,
    })
}

pub(crate) fn validate_settings(
    project: &Project,
    settings: &BondRotationSettings,
    protected: &BTreeSet<String>,
) -> Result<(), String> {
    if settings
        .target_bond_level
        .is_some_and(|v| !(5..=14).contains(&v))
    {
        return Err("换人羁绊等级须为 5～14".into());
    }
    if !settings.enabled {
        return Ok(());
    }
    let mut seen = BTreeSet::new();
    for entry in &settings.slots {
        if !seen.insert(&entry.slot_id) {
            return Err("轮换位置不能重复".into());
        }
        let i = project
            .slots
            .iter()
            .position(|s| s.id == entry.slot_id)
            .ok_or("轮换位置已变化，请重新选择")?;
        if let Some(reason) = slot_lock_reason(project, i, protected) {
            return Err(format!("{}：{reason}", i + 1));
        }
        if entry.candidates.is_empty() {
            return Err(format!("请为 {} 号位选择候补", i + 1));
        }
        if entry.candidates.iter().any(|id| *id == 0) {
            return Err("候补从者编号无效".into());
        }
    }
    Ok(())
}

/// Input gauges must be freshly read on the device. Never pass login snapshot
/// fields here as proof that a servant can still accumulate bond.
pub(crate) fn plan_rotations(
    project: &Project,
    settings: &BondRotationSettings,
    protected: &BTreeSet<String>,
    live: &BTreeMap<u32, BondGauge>,
) -> Result<Vec<RotationPlan>, String> {
    validate_settings(project, settings, protected)?;
    if !settings.enabled {
        return Ok(Vec::new());
    }
    let mut occupied: BTreeSet<_> = project
        .slots
        .iter()
        .filter(|s| s.kind == "servant")
        .filter_map(|s| s.servant_id)
        .collect();
    let mut plans = Vec::new();
    for entry in &settings.slots {
        let index = project
            .slots
            .iter()
            .position(|s| s.id == entry.slot_id)
            .ok_or("轮换位置不存在")?;
        let old = project.slots[index].servant_id.ok_or("轮换位置没有从者")?;
        let source = live.get(&old).ok_or("尚未核对当前从者的羁绊上限")?;
        if !source.needs_rotation(settings.target_bond_level)? {
            continue;
        }
        let next = entry
            .candidates
            .iter()
            .copied()
            .filter(|id| !occupied.contains(id))
            .find_map(|id| {
                live.get(&id)
                    .filter(|g| g.candidate_eligible(settings.target_bond_level) == Ok(true))
                    .map(|g| (id, g.clone()))
            })
            .ok_or_else(|| format!("{} 号位没有已核对可继续积累羁绊的候补", index + 1))?;
        occupied.remove(&old);
        occupied.insert(next.0);
        plans.push(RotationPlan {
            target_bond_level: settings.target_bond_level,
            slot_id: entry.slot_id.clone(),
            slot_index: index as u32,
            old_servant_id: old,
            new_servant_id: next.0,
            source_bond: source.clone(),
            candidate_bond: next.1,
        });
    }
    Ok(plans)
}

pub(crate) fn apply_plan(project: &Project, plan: &RotationPlan) -> Result<Project, String> {
    if !plan.source_bond.needs_rotation(plan.target_bond_level)?
        || !plan
            .candidate_bond
            .candidate_eligible(plan.target_bond_level)?
    {
        return Err("轮换对象的羁绊状态已不符合要求".into());
    }
    let mut next = project.clone();
    let slot = next
        .slots
        .get_mut(plan.slot_index as usize)
        .filter(|s| s.id == plan.slot_id && s.kind == "servant")
        .ok_or("轮换槽位身份不一致")?;
    if slot.servant_id != Some(plan.old_servant_id) {
        return Err("轮换前从者已变化".into());
    }
    slot.servant_id = Some(plan.new_servant_id);
    slot.servant_variant_key = None;
    Ok(next)
}

pub(crate) enum RotationPosition {
    Original,
    Replaced,
    Unknown,
}
pub(crate) trait RotationGame {
    fn position(&mut self, plan: &RotationPlan) -> Result<RotationPosition, String>;
    fn select(&mut self, plan: &RotationPlan) -> Result<(), String>;
    fn verify(&mut self, plan: &RotationPlan) -> Result<(), String>;
}
/// Persist before changing the game. If interrupted after selection, inspect
/// the resulting team first; a retry must not choose a second candidate.
pub(crate) fn execute_rotation(
    game: &mut impl RotationGame,
    record: &mut RotationRecord,
    persist: &mut dyn FnMut(&RotationRecord) -> Result<(), String>,
) -> Result<(), String> {
    match game.position(&record.plan)? {
        RotationPosition::Replaced => {}
        RotationPosition::Original => {
            if record.phase != RotationPhase::Planned {
                return Err("上次换人结果尚未核对，未重复选择候补，请检查编队".into());
            }
            record.phase = RotationPhase::Selecting;
            persist(record)?;
            game.select(&record.plan)?;
        }
        RotationPosition::Unknown => return Err("未能确认轮换位置，保留记录等待核对".into()),
    }
    game.verify(&record.plan)?;
    record.phase = RotationPhase::Verified;
    persist(record)
}

#[cfg(test)]
#[path = "cn_bond_rotation_tests.rs"]
mod tests;

/// Reward recognition only routes an explicitly configured owned slot. This is
/// not proof of reaching its current cap: the next formation check reads that.
pub(crate) fn eligible_slot_for_observation(
    project: &Project,
    settings: &BondRotationSettings,
    name: &str,
    level: u32,
) -> bool {
    let min_trigger = settings.target_bond_level.unwrap_or(10).min(10);
    if !settings.enabled || level < min_trigger {
        return false;
    }
    let normalize = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    let actual = normalize(name);
    let Ok(catalog) = servants_data() else {
        return false;
    };
    settings.slots.iter().any(|entry| {
        project
            .slots
            .iter()
            .find(|s| s.id == entry.slot_id && s.kind == "servant")
            .is_some_and(|slot| {
                catalog
                    .iter()
                    .filter(|s| Some(s.id) == slot.servant_id)
                    .any(|s| {
                        s.recognition_names_cn
                            .iter()
                            .chain([&s.name_cn])
                            .chain(s.name_cn_server.iter())
                            .any(|n| normalize(n) == actual)
                    })
            })
    })
}
