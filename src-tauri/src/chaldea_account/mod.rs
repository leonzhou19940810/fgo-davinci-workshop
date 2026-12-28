//! A local, allowlisted account projection. Never stores login/session secrets.
//! Field meanings are independently implemented from the public FGO table schema;
//! no upstream account-import implementation is incorporated.
mod parse;
mod resources;
mod store;
pub(crate) mod year_review;
pub(crate) use resources::AccountResourceCounts;
pub(crate) use store::AccountStore;

use crate::Server;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CardKind {
    Servant,
    CraftEssence,
    Ember,
    StatusUp,
    #[default]
    Unknown,
}
#[derive(Clone, Debug)]
pub(crate) struct CardCatalogEntry {
    pub kind: CardKind,
    pub name: String,
    pub collection_no: Option<u32>,
}
#[derive(Default)]
pub(crate) struct AccountCatalog {
    /// Atlas svtId, NOT the app-facing collection number.
    pub cards: HashMap<u32, CardCatalogEntry>,
    pub items: HashMap<u32, String>,
}
#[derive(Clone, Debug)]
pub(crate) struct ImportMetadata {
    pub capture_id: String,
    /// Capture time in milliseconds since epoch; never replaced with import time.
    pub captured_at: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncSource {
    pub capture_id: String,
    pub captured_at: u64,
    pub synced_at: u64,
    #[serde(default = "default_trusted")]
    pub captured_at_trusted: bool,
}

fn default_trusted() -> bool {
    true
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MasterInfo {
    pub cost_max: Option<u64>,
    pub name: Option<String>,
    pub level: Option<u64>,
    pub exp: Option<u64>,
    pub qp: Option<u64>,
    pub free_stone: Option<u64>,
    pub paid_stone: Option<u64>,
    pub stone: Option<u64>,
    pub mana: Option<u64>,
    pub rare_prism: Option<u64>,
    pub friend_code: Option<String>,
    /// Seconds since epoch, like every date the game sends.
    #[serde(default, skip_serializing)]
    pub created_at: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OwnedCard {
    /// Strings preserve instance IDs above JavaScript's safe integer range.
    pub instance_id: String,
    pub svt_id: u32,
    #[serde(default)]
    pub kind: CardKind,
    pub name: Option<String>,
    pub collection_no: Option<u32>,
    pub in_storage: bool,
    pub level: Option<u64>,
    pub exp: Option<u64>,
    pub ascension: Option<u64>,
    pub skill_levels: [Option<u64>; 3],
    pub np_level: Option<u64>,
    pub grails: Option<u64>,
    pub hp: Option<u64>,
    pub atk: Option<u64>,
    pub adjust_hp: Option<u64>,
    pub adjust_atk: Option<u64>,
    pub status: Option<i64>,
    pub locked: Option<bool>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServantCollection {
    pub svt_id: u32,
    pub status: Option<u64>,
    pub max_level: Option<u64>,
    pub max_ascension: Option<u64>,
    pub bond_points: Option<u64>,
    pub bond_level: Option<u64>,
    /// Raw friendshipExceedCount; no inferred Mash/non-Mash bond cap.
    pub bond_limit_extensions: Option<u64>,
    pub copies_owned: Option<u64>,
    pub copies_obtained: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppendUnlock {
    pub svt_id: u32,
    pub unlocked_slots: Option<Vec<u64>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppendLevels {
    pub instance_id: String,
    pub slots: Option<Vec<u64>>,
    pub levels: Option<Vec<u64>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServantCoin {
    pub svt_id: u32,
    pub quantity: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GrandEquipment {
    pub instance_id: Option<String>,
    pub svt_id: Option<u32>,
    pub level: Option<u64>,
    pub limit_count: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GrandServant {
    pub graph_id: u32,
    pub instance_id: Option<String>,
    pub svt_id: Option<u32>,
    pub level: Option<u64>,
    pub exp: Option<u64>,
    pub ascension: Option<u64>,
    pub skill_levels: [Option<u64>; 3],
    pub np_level: Option<u64>,
    pub hp: Option<u64>,
    pub atk: Option<u64>,
    pub equipment: [Option<GrandEquipment>; 3],
    pub grand_svt: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountItem {
    pub item_id: u32,
    pub name: Option<String>,
    pub quantity: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MysticCode {
    pub instance_id: String,
    pub equip_id: u32,
    pub level: Option<u64>,
    pub exp: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuestProgress {
    pub quest_id: u32,
    pub phase: Option<u64>,
    pub clear_count: Option<u64>,
    pub challenge_count: Option<u64>,
    pub status: Option<i64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SectionStatus {
    /// Original FGO table name, for transparent coverage diagnostics.
    pub name: String,
    pub complete: bool,
    pub present_in_last_sync: bool,
    pub rows: usize,
    pub captured_at: Option<u64>,
    #[serde(default)]
    pub complete_captured_at: Option<u64>,
    #[serde(default)]
    pub trusted_timestamp: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountSnapshot {
    pub schema_version: u32,
    pub revision: u64,
    pub server: Server,
    pub account_id: String,
    pub master: MasterInfo,
    pub source: SyncSource,
    pub sections: Vec<SectionStatus>,
    pub cards: Vec<OwnedCard>,
    pub collections: Vec<ServantCollection>,
    pub append_unlocks: Vec<AppendUnlock>,
    pub append_levels: Vec<AppendLevels>,
    pub coins: Vec<ServantCoin>,
    pub grand_servants: Vec<GrandServant>,
    pub items: Vec<AccountItem>,
    pub mystic_codes: Vec<MysticCode>,
    pub quests: Vec<QuestProgress>,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests;
