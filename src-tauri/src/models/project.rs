//! Persisted project, support, Grand, recognition, and catalog wire models.

use crate::runner::{ApRecoveryItem, ApRecoveryLimits, ApRecoveryOrder};

/// One cell of the team-builder grid. The frontend stores six of these per
/// project (5 servant slots + 1 support slot) along with their order, so
/// drag-and-drop layouts and chosen servants survive across sessions.
///
/// `kind` is either `"servant"` or `"support"`. For support slots,
/// `servant_id` is ignored — the pinned servant lives on
/// `Project::support_servant_id` (kept separate because the runner reads
/// it through `RunConfig::support_servant_id` and we don't want two
/// sources of truth for the same value).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSlot {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub servant_id: Option<u32>,
    /// Optional UI variant key for servants with multiple gameplay
    /// variants. The runner still acts on the base servant id; this
    /// keeps the team builder showing the exact variant the user picked.
    #[serde(default)]
    pub servant_variant_key: Option<String>,
    /// Pinned craft-essence id for this slot. Persisted alongside the
    /// servant so each loadout can carry its own equipment plan; for
    /// support slots the runner uses this to verify candidate rows on
    /// the support-select screen, party slots store it for future use.
    #[serde(default)]
    pub craft_essence_id: Option<u32>,
    /// Tier actually assigned to this owned CE by a local formation preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_craft_essence_mlb: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owned_grand_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_grand_bond_craft_essence_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_grand_craft_essence_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_grand_craft_essence_mlb: Option<bool>,
    /// Ordered allow-list used by ordinary support selection. Legacy
    /// projects only carry `craft_essence_id`; normalization migrates that
    /// value into this list. The UI and runner cap it at ten unique ids.
    #[serde(default)]
    pub craft_essence_ids: Vec<u32>,
    #[serde(default)]
    pub craft_essence_multi_select: bool,
    #[serde(default = "default_true")]
    pub craft_essence_mlb_required: bool,
}

impl ProjectSlot {
    pub(crate) fn clear_owned_grand(&mut self) {
        self.owned_grand_mode = false;
        self.owned_grand_bond_craft_essence_id = None;
        self.owned_grand_craft_essence_id = None;
        self.owned_grand_craft_essence_mlb = None;
    }
}

fn default_true() -> bool {
    true
}

/// Default 6-slot layout used both when creating a fresh project and when
/// deserializing a legacy `projects.json` that predates the `slots` field.
pub(crate) fn default_project_slots() -> Vec<ProjectSlot> {
    let new_slot = |id: &str, kind: &str| ProjectSlot {
        id: id.into(),
        kind: kind.into(),
        servant_id: None,
        servant_variant_key: None,
        craft_essence_id: None,
        owned_craft_essence_mlb: None,
        owned_grand_mode: false,
        owned_grand_bond_craft_essence_id: None,
        owned_grand_craft_essence_id: None,
        owned_grand_craft_essence_mlb: None,
        craft_essence_ids: Vec::new(),
        craft_essence_multi_select: false,
        craft_essence_mlb_required: true,
    };
    vec![
        new_slot("slot-0", "servant"),
        new_slot("slot-1", "servant"),
        new_slot("slot-2", "support"),
        new_slot("slot-3", "servant"),
        new_slot("slot-4", "servant"),
        new_slot("slot-5", "servant"),
    ]
}

pub(crate) fn default_support_skill_level_mins() -> [Option<u32>; 3] {
    [None; 3]
}

pub(crate) fn default_support_append_skill_level_mins() -> [Option<u32>; 5] {
    [None; 5]
}

pub(crate) fn default_support_grand_craft_essence_ids() -> [Option<u32>; 3] {
    [None; 3]
}

pub(crate) fn default_support_grand_craft_essence_id_lists() -> [Vec<u32>; 3] {
    std::array::from_fn(|_| Vec::new())
}

pub(crate) fn default_support_grand_craft_essence_mlb_required() -> [bool; 3] {
    [true; 3]
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SupportGrandBondCeMode {
    Any,
    Bond,
    BondNp,
}

impl Default for SupportGrandBondCeMode {
    fn default() -> Self {
        Self::Any
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum GrandClass {
    Saber,
    Archer,
    Lancer,
    Rider,
    Caster,
    Assassin,
    Berserker,
    Extra1Fire,
    Extra1Earth,
    Extra2Wind,
    Extra2Water,
}

impl GrandClass {
    pub const ALL: [Self; 11] = [
        Self::Saber,
        Self::Archer,
        Self::Lancer,
        Self::Rider,
        Self::Caster,
        Self::Assassin,
        Self::Berserker,
        Self::Extra1Fire,
        Self::Extra1Earth,
        Self::Extra2Wind,
        Self::Extra2Water,
    ];
}

impl Default for GrandClass {
    fn default() -> Self {
        Self::Saber
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub enum ProjectRepeatMode {
    Single,
    Infinite,
    Count,
}

impl Default for ProjectRepeatMode {
    fn default() -> Self {
        Self::Single
    }
}

pub(crate) fn default_grand_np_card() -> String {
    "auto".into()
}

pub(crate) fn default_grand_card_priority() -> String {
    "damage".into()
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GrandChainPriorityItem {
    MainBraveChain,
    MainReadyNp,
    DeputyBraveChain,
    MainColorChain,
    DeputyColorChain,
    Fallback,
}

pub(crate) fn default_grand_chain_priority() -> Vec<GrandChainPriorityItem> {
    vec![
        GrandChainPriorityItem::MainBraveChain,
        GrandChainPriorityItem::MainReadyNp,
        GrandChainPriorityItem::DeputyBraveChain,
        GrandChainPriorityItem::MainColorChain,
        GrandChainPriorityItem::DeputyColorChain,
        GrandChainPriorityItem::Fallback,
    ]
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GrandCardStrategy {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub avoid_adjacent_same_servant: bool,
    #[serde(default = "default_grand_chain_priority")]
    pub chain_priority: Vec<GrandChainPriorityItem>,
    #[serde(default)]
    pub custom_rules: Vec<GrandCardRuleConfig>,
}

impl Default for GrandCardStrategy {
    fn default() -> Self {
        Self {
            avoid_adjacent_same_servant: false,
            chain_priority: default_grand_chain_priority(),
            custom_rules: Vec::new(),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GrandCardRuleSlotConfig {
    #[serde(default)]
    pub member_id: Option<String>,
    #[serde(default)]
    pub slot_index: Option<u32>,
    #[serde(default)]
    pub servant_id: Option<u32>,
    #[serde(default)]
    pub is_support: bool,
    #[serde(default)]
    pub grand_servant: bool,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub color: String,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GrandCardRuleConfig {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub slots: Vec<GrandCardRuleSlotConfig>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GrandServantConfig {
    #[serde(default)]
    pub member_id: Option<String>,
    pub slot_index: u32,
    #[serde(default)]
    pub servant_id: Option<u32>,
    #[serde(default)]
    pub is_support: bool,
    #[serde(default = "default_grand_np_card")]
    pub np_card: String,
    #[serde(default = "default_grand_card_priority")]
    pub priority: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Default main role derived from the owned Grand in formation. Explicit
    /// role/card settings clear this flag so later formation changes preserve them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub formation_linked: bool,
    /// Legacy persisted field. Normalization migrates it into `role`, and
    /// serialization intentionally omits it from newly saved projects.
    #[serde(default, skip_serializing)]
    pub lancer_role: Option<LancerGrandRole>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LancerGrandRole {
    Single,
    Aoe,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GrandRoleDefinition {
    pub role: String,
    pub label: String,
    pub required: bool,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GrandClassDefinition {
    pub id: GrandClass,
    pub label: String,
    pub servant_class: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection_group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection_group_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection_option_label: Option<String>,
    pub roles: Vec<GrandRoleDefinition>,
    pub card_priority_enabled: bool,
    pub auto_order_change_roles: Vec<String>,
    pub validation_message: String,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SupportClassFilterMode {
    #[default]
    CorrespondingClass,
    AllClasses,
    Both,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRecognitionSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support_class_filter_mode: Option<SupportClassFilterMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support_ce_threshold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support_ce_full_gate_threshold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support_mlb_icon_threshold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support_bond_icon_threshold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_skill_activation: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_team_verification: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_extra_class_filter: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_on_five_star_ce_drop: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub five_star_ce_drop_target_count: Option<u32>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OwnedGrand {
    pub slot_id: String,
    pub servant_id: u32,
    /// A bond slot can only represent this servant's own bond CE.
    #[serde(default)]
    pub equip_bond_ce: bool,
    #[serde(default)]
    pub extra_ce_id: Option<u32>,
}

/// Explicit per-task purchasing permission. Never inherited from shared teams.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StormPodRestockSettings {
    #[serde(default)]
    pub enabled: bool,
    pub max_purchases: u32,
    pub max_mana_prisms: u32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BondRotationSlot {
    pub slot_id: String,
    #[serde(default)]
    pub candidates: Vec<u32>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BondRotationSettings {
    #[serde(default)]
    pub auto_fill: bool,
    #[serde(default)]
    pub fixed_slot_ids: Vec<String>,
    #[serde(default)]
    pub fixed_ce_slot_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_bond_level: Option<u32>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub slots: Vec<BondRotationSlot>,
}

/// Local per-task authorization. IDs are collection numbers, never Atlas IDs.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoDreamfireSettings {
    pub enabled: bool,
    pub whitelist_servant_ids: Vec<u32>,
    pub replacements: Vec<u32>,
    pub max_per_servant: u32,
    pub max_per_task: u32,
    pub min_lanterns_reserve: u32,
    pub min_qp_reserve: u64,
}

impl Default for AutoDreamfireSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            whitelist_servant_ids: Vec::new(),
            replacements: Vec::new(),
            max_per_servant: 1,
            max_per_task: 1,
            min_lanterns_reserve: 5,
            min_qp_reserve: 50_000_000,
        }
    }
}

impl AutoDreamfireSettings {
    pub(crate) fn validate_limits(&self) -> Result<(), String> {
        if !(1..=5).contains(&self.max_per_servant) || !(1..=10).contains(&self.max_per_task) {
            return Err("自动梦火上限须为每位从者 1～5 次、每个任务 1～10 次".into());
        }
        Ok(())
    }
}

/// Explicit per-run navigation target and the per-entry cost ceiling selected
/// with it. A cheaper live quote is allowed; a higher quote requires re-selection.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmberTarget {
    pub(crate) serial: String,
    pub(crate) servant: String,
    pub(crate) current: u32,
    pub(crate) cap: u32,
    pub(crate) remaining: u64,
    pub(crate) portrait: Vec<u8>,
    pub(crate) thumbnail: Vec<u8>,
    #[serde(default)]
    pub(crate) hp: Option<u64>,
    #[serde(default)]
    pub(crate) attack: Option<u64>,
}

/// Local-only authorization. Profile export and formation sharing strip the
/// complete queue, including its device binding and image fingerprints.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct InventoryEnhanceSettings {
    pub enabled: bool,
    pub targets: Vec<EmberTarget>,
    pub preserve_five_star: bool,
    pub max_batches: u32,
    pub max_triggers: u32,
    pub min_qp_reserve: u64,
}

impl Default for InventoryEnhanceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            targets: Vec::new(),
            preserve_five_star: false,
            max_batches: 5,
            max_triggers: 10,
            min_qp_reserve: 5_000_000,
        }
    }
}

impl InventoryEnhanceSettings {
    pub(crate) fn validate_for(&self, serial: &str) -> Result<(), String> {
        if !self.enabled || !(1..=5).contains(&self.targets.len()) {
            return Err("请在从者强化页记录 1 到 5 名满仓强化目标，或关闭满仓自动强化".into());
        }
        if self.max_batches == 0 || self.max_triggers == 0 {
            return Err("满仓强化每次批数和任务触发次数必须为正整数".into());
        }
        for (i, t) in self.targets.iter().enumerate() {
            if t.serial != serial || serial.is_empty() {
                return Err(format!("强化目标 {} 来自其他设备，请重新记录", i + 1));
            }
            if t.servant.trim().is_empty()
                || t.portrait.len() != 360
                || t.thumbnail.is_empty()
                || t.hp.is_none()
                || t.attack.is_none()
                || t.current == 0
                || t.current > t.cap
                || (t.current < t.cap && t.remaining == 0)
            {
                return Err(format!("强化目标 {} 信息不全，请重新记录", i + 1));
            }
            if self.targets[..i].iter().any(|p| p == t) {
                return Err(format!("强化目标 {} 已记录过，请移除重复项", i + 1));
            }
        }
        Ok(())
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActivityQuestTarget {
    pub quest_id: u32,
    /// The most a run may cost. A discount passes, a higher price stops.
    pub ap: u32,
    pub storm_pods: u32,
    /// A free quest on a chapter map. Grand duels and raids have their own entrance.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free_quest: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_quest: Option<ActivityQuestTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storm_pod_restock: Option<StormPodRestockSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bond_rotation: Option<BondRotationSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_dreamfire: Option<AutoDreamfireSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) inventory_enhance: Option<InventoryEnhanceSettings>,
    /// Legacy one-way deserialization field migrated into `ProjectSlot.owned_grand_*`.
    #[serde(default, skip_serializing)]
    pub owned_grand: Option<OwnedGrand>,
    #[serde(default)]
    pub use_teapot: bool,
    #[serde(default)]
    pub use_storm_pod: bool,
    pub id: String,
    pub name: String,
    /// Advanced teams use rule-based battle configuration stored separately
    /// from the legacy preparation/attack scene list.
    #[serde(default)]
    pub advanced_mode: bool,
    /// Pinned support-select servant id. The runner's `handle_support_select`
    /// reads this through `RunConfig::support_servant_id` to drive the OCR
    /// detector. `None` searches by configured craft essences without a
    /// servant restriction, or picks the topmost row when no CE is configured.
    /// `#[serde(default)]` so legacy `projects.json` rows without the field
    /// continue to deserialize.
    #[serde(default)]
    pub support_servant_id: Option<u32>,
    #[serde(default)]
    pub support_servant_variant_key: Option<String>,
    /// Preferred support class tab when no servant is pinned (e.g. "caster",
    /// "all", or "keep" to stay on the current tab). `None` uses automatic
    /// defaults (Caster for Chaldea Teatime CE, otherwise keep current tab).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support_class_filter: Option<String>,
    #[serde(default)]
    pub support_grand_mode: bool,
    #[serde(default = "default_support_grand_craft_essence_ids")]
    pub support_grand_craft_essence_ids: [Option<u32>; 3],
    #[serde(default = "default_support_grand_craft_essence_id_lists")]
    pub support_grand_craft_essence_id_lists: [Vec<u32>; 3],
    #[serde(default = "default_support_grand_craft_essence_mlb_required")]
    pub support_grand_craft_essence_mlb_required: [bool; 3],
    #[serde(default)]
    pub support_grand_bond_ce_mode: SupportGrandBondCeMode,
    #[serde(default)]
    pub grand_class: GrandClass,
    #[serde(default)]
    pub grand_servants: Vec<GrandServantConfig>,
    #[serde(default)]
    pub grand_card_strategy: GrandCardStrategy,
    /// Optional minimum servant level required for the chosen support row.
    #[serde(default)]
    pub support_servant_level_min: Option<u32>,
    /// Optional support-search NP minimum level. `None` means "任意".
    #[serde(default)]
    pub support_noble_phantasm_level_min: Option<u32>,
    /// Optional minimum ordinary star-map score (0-62).
    #[serde(default)]
    pub support_star_map_score_min: Option<u32>,
    /// Optional minimum Grand star-map score (0-16), used in Grand mode.
    #[serde(default)]
    pub support_grand_star_map_score_min: Option<u32>,
    /// Optional support-search owned skill minimum levels, one entry per
    /// skill slot. `None` means "任意".
    #[serde(default = "default_support_skill_level_mins")]
    pub support_skill_level_mins: [Option<u32>; 3],
    /// Optional support-search append skill minimum levels, one entry per
    /// append slot. `None` means "任意".
    #[serde(default = "default_support_append_skill_level_mins")]
    pub support_append_skill_level_mins: [Option<u32>; 5],
    /// Optional project-specific recognition thresholds. `None` means this
    /// project inherits the global recognition settings.
    #[serde(default)]
    pub recognition_settings: Option<ProjectRecognitionSettings>,
    #[serde(default)]
    pub disable_auto_skill_target_recognition: bool,
    #[serde(default)]
    pub mystic_code_id: Option<u32>,
    /// When two command cards belong to the same member and have the same
    /// color, prefer the one with the higher recognized critical chance.
    #[serde(default)]
    pub prefer_higher_critical_chance: bool,
    /// Team-builder grid layout (chosen servants + slot order). Persisted
    /// so the user's selections survive app restarts and project switches.
    /// Defaulted via `default_project_slots` for legacy rows.
    #[serde(default = "default_project_slots")]
    pub slots: Vec<ProjectSlot>,
    /// When `true`, the runner taps "Next" on the post-battle continue
    /// screen so the same quest is queued again; when `false`, it taps
    /// "Close" and the run terminates. `#[serde(default)]` keeps legacy
    /// rows (no field) defaulting to `false` = single-run behaviour.
    #[serde(default)]
    pub repeat_mission: bool,
    /// Three-way repeat selector persisted for the start page. `None`
    /// indicates a legacy row and is normalized from `repeat_mission`.
    #[serde(default)]
    pub repeat_mode: Option<ProjectRepeatMode>,
    /// Persisted run count used when `repeat_mode == Count`.
    #[serde(default)]
    pub repeat_count: Option<u32>,
    /// Persisted AP recovery items in UI priority order.
    #[serde(default)]
    pub ap_recovery_items: Vec<ApRecoveryItem>,
    #[serde(default)]
    pub ap_recovery_order: ApRecoveryOrder,
    /// Persisted per-run use caps. Missing/null item limits mean unlimited.
    #[serde(default)]
    pub ap_recovery_limits: ApRecoveryLimits,
}

/// How many craft essences a support may be searched by. The middle Grand seat
/// holds the bond essence and takes one.
pub(crate) const SUPPORT_CE_LIMIT: usize = 10;

pub(crate) fn grand_support_ce_limit(index: usize) -> usize {
    if index == 1 {
        1
    } else {
        SUPPORT_CE_LIMIT
    }
}

/// The saved list, then the single id older files have instead, without repeats.
pub(crate) fn support_ce_list(saved: &[u32], legacy: Option<u32>, limit: usize) -> Vec<u32> {
    let mut ids = Vec::new();
    for id in saved.iter().copied().chain(legacy) {
        if ids.len() == limit {
            break;
        }
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// User-defined, one-level grouping for projects. Project execution data stays
/// in `projects.json`; this catalog only owns organization and display order.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub project_ids: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCatalog {
    #[serde(default = "default_project_catalog_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub groups: Vec<ProjectGroup>,
    #[serde(default)]
    pub ungrouped_project_ids: Vec<String>,
}

fn default_project_catalog_schema_version() -> u32 {
    1
}

impl Default for ProjectCatalog {
    fn default() -> Self {
        Self {
            schema_version: default_project_catalog_schema_version(),
            groups: Vec::new(),
            ungrouped_project_ids: Vec::new(),
        }
    }
}
