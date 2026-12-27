//! Snapshots rank candidates. Only fresh game gauges authorize a rotation.
use crate::sync_util::MutexExt;
use crate::chaldea_account::{AccountSnapshot, AccountStore, CardKind};
use crate::commands::catalog::{autofill::cn_servant_cost, servants_data};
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
        let at_cap = self.at_cap()?;
        // Target 15 is reserved for the explicitly authorized successor path.
        if target == Some(15) {
            return Ok(self.cap >= 15 && self.level >= 15);
        }
        Ok(at_cap || target.is_some_and(|t| self.level >= t))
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
    #[serde(default)]
    pub equipment_advice: Option<String>,
    /// The substitute only fits once this seat gives up its own essence.
    #[serde(default)]
    pub drop_essence: bool,
    /// Printed on the chosen card, and what the party has left afterwards.
    #[serde(default)]
    pub candidate_cost: Option<u32>,
    #[serde(default)]
    pub spare_after: Option<u32>,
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
    pub cost: Option<u32>,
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
    pub cost: Option<u32>,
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
    fn priority_slot(project: &Project, item: &Value) -> Option<usize> {
        let slots = &project.slots;
        if item["isSupport"] == true {
            return slots.iter().position(|slot| slot.kind == "support");
        }
        if let Some(id) = item["memberId"].as_str() {
            if let Some(index) = slots.iter().position(|slot| slot.id == id) {
                return Some(index);
            }
        }
        // The critical runner can still match the card owner after a reorder.
        if let Some(id) = item["servantId"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
        {
            if let Some(index) = slots
                .iter()
                .position(|slot| slot.kind == "servant" && slot.servant_id == Some(id))
            {
                return Some(index);
            }
        }
        usize::try_from(item["slotIndex"].as_u64()?)
            .ok()
            .filter(|&i| i < slots.len())
    }

    fn critical_priority(project: &Project, items: &[Value], out: &mut BTreeSet<String>) {
        let mut order = Vec::new();
        for index in items.iter().filter_map(|item| priority_slot(project, item)) {
            if !order.contains(&index) {
                order.push(index);
            }
        }

        // member_priority_rank appends omitted slots in index order. Moving the
        // tail to the front of that fallback must leave the ranking unchanged.
        let mut first_omitted = (0..project.slots.len())
            .find(|i| !order.contains(i))
            .unwrap_or(project.slots.len());
        while let Some(&last) = order.last() {
            if last >= first_omitted {
                break;
            }
            first_omitted = last;
            order.pop();
        }
        for index in order {
            let slot = &project.slots[index];
            if slot.kind == "servant" {
                out.insert(slot.id.clone());
            }
        }
    }

    fn walk(project: &Project, v: &Value, out: &mut BTreeSet<String>) {
        match v {
            Value::Array(a) => {
                for value in a {
                    walk(project, value, out);
                }
            }
            Value::Object(o) => {
                if o.get("card")
                    .is_some_and(|card| card.is_null() || card == "")
                {
                    return;
                }
                if [
                    "attackMode",
                    "preparationActions",
                    "attackPriority",
                    "criticalStrategy",
                    "advancedCardStrategy",
                ]
                .iter()
                .any(|key| o.contains_key(*key))
                {
                    for key in [
                        "preparationActions",
                        "servantActions",
                        "equipmentActions",
                        "commandSpellActions",
                        "turns",
                    ] {
                        if let Some(actions) = o.get(key) {
                            walk(project, actions, out);
                        }
                    }
                    match v["attackMode"].as_str().unwrap_or("normal") {
                        "critical" => {
                            if let Some(items) = v["criticalStrategy"]["memberPriority"].as_array()
                            {
                                critical_priority(project, items, out);
                            }
                        }
                        "advanced" => walk(project, &v["advancedCardStrategy"], out),
                        _ => walk(project, &v["attackPriority"], out),
                    }
                    return;
                }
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
                // advanced_turn_actions uses startupActions only as a legacy turn 1.
                let has_turns = v["turns"].as_array().is_some_and(|turns| !turns.is_empty());
                for (key, value) in o {
                    if key == "startupActions" && has_turns {
                        continue;
                    }
                    walk(project, value, out);
                }
            }
            _ => {}
        }
    }
    // Match handle_advanced_attack and grand_card_strategy_for_attack exactly:
    // - A legacy rules-only scene (`!rules.is_empty() && !uses_advanced_strategy_flow`)
    //   never consults `project.grand_card_strategy`.
    // - When any wave exceeds `advanced_scenes.len()`, Runner falls back to
    //   `project.grand_card_strategy` iff `resolve_grand_servant_runtime_configs` is non-empty.
    fn inherits_grand_strategy(scene: &Value) -> bool {
        if let Ok(parsed) =
            serde_json::from_value::<crate::models::AdvancedBattleScene>(scene.clone())
        {
            if !parsed.rules.is_empty() && !crate::runner::uses_advanced_strategy_flow(&parsed) {
                return false;
            }
            return parsed.turns.is_empty()
                || parsed
                    .turns
                    .iter()
                    .any(|turn| turn.grand_card_strategy.is_none());
        }
        scene["turns"].as_array().is_none_or(|turns| {
            turns.is_empty() || turns.iter().any(|turn| turn["grandCardStrategy"].is_null())
        })
    }

    let mut out = BTreeSet::new();
    walk(project, scenes, &mut out);
    if project.advanced_mode && !project.grand_card_strategy.custom_rules.is_empty() {
        let missing_scene_uses_project_strategy = !crate::runner::resolve_grand_servant_runtime_configs(
            &crate::runner::RunConfig::from_project(project),
        )
        .is_empty();
        let inherits = missing_scene_uses_project_strategy
            || match scenes.as_array() {
                Some(list) => list.iter().any(inherits_grand_strategy),
                None => inherits_grand_strategy(scenes),
            };
        if inherits {
            walk(
                project,
                &serde_json::json!(project.grand_card_strategy.custom_rules),
                &mut out,
            );
        }
    }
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
        || (project.advanced_mode
            && project.grand_servants.iter().any(|g| {
                !g.is_support
                    && g.member_id
                        .as_deref()
                        .map_or(g.slot_index == index as u32, |id| id == slot.id)
            }))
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
                cost: cn_servant_cost(s.id),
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
            cost: s.servant_id.and_then(cn_servant_cost),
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
    validate_rotation_slots(project, settings, protected)
}

fn validate_rotation_slots(
    project: &Project,
    settings: &BondRotationSettings,
    protected: &BTreeSet<String>,
) -> Result<(), String> {
    if !settings.enabled || settings.auto_fill {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SeatCost {
    pub servant: u32,
    /// What the whole party may still add.
    pub spare: u32,
    /// Freed when the seat gives up its own essence.
    pub essence: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CostFit {
    Equal,
    Cheaper,
    Spare,
    WithoutEssence,
    Unknown,
    Over,
}

impl SeatCost {
    /// Away from the game, assume a party at its limit.
    pub(crate) fn of(servant: u32) -> Option<Self> {
        cn_servant_cost(servant).map(|servant| Self {
            servant,
            spare: 0,
            essence: 0,
        })
    }

    pub(crate) fn fit(self, cost: u32) -> CostFit {
        let room = self.servant + self.spare;
        match cost {
            _ if cost == self.servant => CostFit::Equal,
            _ if cost < self.servant => CostFit::Cheaper,
            _ if cost <= room => CostFit::Spare,
            _ if cost <= room + self.essence => CostFit::WithoutEssence,
            _ => CostFit::Over,
        }
    }
}

/// The owner's order: equal cost first, then cheaper, then what the party still
/// has room for, then a swap that gives up the essence of the seat. What cannot
/// be compared goes last. The list decides within each group. The second list
/// is too dear.
pub(crate) fn by_cost(
    seat: Option<SeatCost>,
    ids: Vec<u32>,
    cost: impl Fn(u32) -> Option<u32>,
) -> (Vec<u32>, Vec<u32>) {
    let fit = |id: &u32| match (seat, cost(*id)) {
        (Some(seat), Some(cost)) => seat.fit(cost),
        _ => CostFit::Unknown,
    };
    let (mut fits, over): (Vec<_>, Vec<_>) =
        ids.into_iter().partition(|id| fit(id) != CostFit::Over);
    fits.sort_by_key(fit);
    (fits, over)
}

/// Input gauges must be freshly read on the device. Never pass login snapshot
/// fields here as proof that a servant can still accumulate bond.
pub(crate) fn plan_rotations(
    project: &Project,
    settings: &BondRotationSettings,
    protected: &BTreeSet<String>,
    live: &BTreeMap<u32, BondGauge>,
) -> Result<Vec<RotationPlan>, String> {
    // User settings are validated before opening the selector. Only the
    // successor path supplies the internal 15 target to this planner.
    if settings.target_bond_level == Some(15) {
        validate_rotation_slots(project, settings, protected)?;
    } else {
        validate_settings(project, settings, protected)?;
    }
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
            equipment_advice: None,
            drop_essence: false,
            candidate_cost: None,
            spare_after: None,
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
    // Kept even while its mode is off, and only right for the servant leaving.
    slot.clear_owned_grand();
    if plan.drop_essence {
        slot.craft_essence_id = None;
        slot.craft_essence_ids.clear();
        slot.owned_craft_essence_mlb = None;
    }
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
            // The journal reauthorizes the exact Planned receipt against the
            // current slot protections and candidates before saving Selecting.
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

/// A servant can reach its current cap before a higher configured target.
pub(crate) fn observation_due(settings: &BondRotationSettings, level: u32) -> bool {
    settings.enabled && level >= settings.target_bond_level.unwrap_or(10).min(10)
}

/// A reward only requests a live gauge check for a selectable owned slot.
pub(crate) fn eligible_slot_for_observation(
    project: &Project,
    settings: &BondRotationSettings,
    protected: &BTreeSet<String>,
    name: &str,
    level: u32,
) -> bool {
    if !observation_due(settings, level) {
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
    project
        .slots
        .iter()
        .enumerate()
        .filter(|(index, _)| ordinary_selection(project, *index, settings, protected).is_some())
        .any(|(_, slot)| {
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
}

#[derive(Debug, PartialEq)]
enum Selection {
    Listed(Vec<u32>),
    Autofill,
    Successor(Vec<u32>),
}

pub(super) fn can_rotate_slot(
    project: &Project,
    index: usize,
    settings: &BondRotationSettings,
    protected: &BTreeSet<String>,
) -> bool {
    ordinary_selection(project, index, settings, protected).is_some()
}

fn ordinary_selection(
    project: &Project,
    index: usize,
    settings: &BondRotationSettings,
    protected: &BTreeSet<String>,
) -> Option<Selection> {
    let slot = &project.slots[index];
    if !settings.enabled || slot_lock_reason(project, index, protected).is_some() {
        return None;
    }
    if settings.auto_fill {
        return (!settings.fixed_slot_ids.contains(&slot.id)).then_some(Selection::Autofill);
    }
    settings
        .slots
        .iter()
        .find(|e| e.slot_id == slot.id)
        .map(|e| Selection::Listed(e.candidates.clone()))
}

/// A fixed essence holds for every way of filling the seat.
fn keeps_essence(settings: &BondRotationSettings, slot_id: &str) -> bool {
    settings.enabled
        && settings.auto_fill
        && settings.fixed_ce_slot_ids.iter().any(|id| id == slot_id)
}

/// Validate an untouched plan without opening the selector. The task owns
/// the formation and authorization, while saved settings can revoke a candidate.
pub(super) fn validate_planned_replacement(
    project: &Project,
    plan: &RotationPlan,
    config: &crate::runner::RunConfig,
    saved: &Project,
    protected: &BTreeSet<String>,
    autofill_candidate: impl FnOnce(&BondRotationSettings) -> Result<bool, String>,
) -> Result<(), String> {
    apply_plan(project, plan)?;
    let index = plan.slot_index as usize;
    let id = plan.new_servant_id;
    let defaults = BondRotationSettings::default();
    let settings = config.bond_rotation.as_ref().unwrap_or(&defaults);
    validate_settings(project, settings, protected)?;
    if plan.drop_essence
        && [Some(settings), saved.bond_rotation.as_ref()]
            .into_iter()
            .flatten()
            .any(|s| keeps_essence(s, &plan.slot_id))
    {
        return Err(format!("{} 号位的礼装已固定，不能卸下", index + 1));
    }
    let choice = selection_for_slot(
        project,
        index,
        settings,
        config.auto_dreamfire.as_ref(),
        protected,
        Some(&plan.source_bond),
    )?;
    let current = saved.bond_rotation.as_ref().filter(|s| {
        s.target_bond_level == plan.target_bond_level
            && settings.target_bond_level == plan.target_bond_level
    });
    let allowed = match (choice, current) {
        (Some(Selection::Successor(ids)), _) => {
            plan.target_bond_level == Some(15) && ids.contains(&id)
        }
        (Some(Selection::Listed(ids)), Some(current)) if ids.contains(&id) => matches!(
            ordinary_selection(project, index, current, protected),
            Some(Selection::Listed(latest)) if latest.contains(&id)
        ),
        (Some(Selection::Autofill), Some(current))
            if ordinary_selection(project, index, current, protected)
                == Some(Selection::Autofill) =>
        {
            autofill_candidate(current)?
        }
        _ => false,
    };
    if !allowed {
        return Err(format!(
            "{} 号位已锁定或原候补已不在可选列表，请核对后重试",
            index + 1
        ));
    }
    Ok(())
}

/// Only static exclusions are known at settlement. The selector still has to
/// verify ownership, selection state and both live gauges on TeamConfirm.
pub(crate) fn successor_candidates(
    project: &Project,
    index: usize,
    policy: &crate::models::AutoDreamfireSettings,
    protected: &BTreeSet<String>,
) -> Result<Vec<u32>, String> {
    if let Some(reason) = slot_lock_reason(project, index, protected) {
        return Err(format!(
            "{} 号位已达 15 绊，{reason}，请手动调整编队",
            index + 1
        ));
    }
    if policy.replacements.is_empty() {
        return Err(format!(
            "{} 号位已达 15 绊，请配置 15 绊候补接替列表",
            index + 1
        ));
    }
    let catalog = servants_data()?;
    let candidates: Vec<_> = policy
        .replacements
        .iter()
        .copied()
        .filter(|&id| {
            id > 1
                && !project
                    .slots
                    .iter()
                    .any(|s| s.kind == "servant" && s.servant_id == Some(id))
                && catalog.iter().any(|s| s.id == id)
        })
        .collect();
    if candidates.is_empty() {
        return Err(format!(
            "{} 号位已达 15 绊，没有可接替的候补，请核对列表",
            index + 1
        ));
    }
    Ok(candidates)
}

fn selection_for_slot(
    project: &Project,
    index: usize,
    settings: &BondRotationSettings,
    policy: Option<&crate::models::AutoDreamfireSettings>,
    protected: &BTreeSet<String>,
    gauge: Option<&BondGauge>,
) -> Result<Option<Selection>, String> {
    let slot = &project.slots[index];
    let Some(old) = slot.servant_id.filter(|_| slot.kind == "servant") else {
        return Ok(None);
    };
    if let Some(gauge) = gauge {
        gauge.at_cap()?;
    }
    let authorized =
        policy.filter(|p| p.enabled && old > 1 && p.whitelist_servant_ids.contains(&old));
    if let Some(policy) = authorized {
        match gauge {
            None if !policy.replacements.is_empty()
                && slot_lock_reason(project, index, protected).is_none() =>
            {
                return Ok(Some(Selection::Successor(Vec::new())));
            }
            Some(g) if g.cap >= 15 && g.level >= 15 => {
                let candidates = successor_candidates(project, index, policy, protected)?;
                return Ok(Some(Selection::Successor(candidates)));
            }
            _ => {}
        }
    }
    if gauge
        .map(|g| g.needs_rotation(settings.target_bond_level))
        .transpose()?
        == Some(false)
    {
        return Ok(None);
    }
    Ok(ordinary_selection(project, index, settings, protected))
}
