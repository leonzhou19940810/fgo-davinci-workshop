//! Localized servant metadata used by OCR and battle automation.
//!
//! This module owns JP/CN name indexes, variant-aware recognition names,
//! Noble Phantasm localization, and the cached metadata command.

use crate::sync_util::MutexExt;
use super::data::{catalog_json, CatalogCache};
use super::servants::{
    preferred_cn_name, push_unique_nonempty, servants_data, servants_data_for_server, string_field,
    ServantInfo,
};
use crate::commands::runtime::resolve_servant_assets_dir;
use crate::server::Server;
use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, Mutex};

/// Subset of `assets/servants/{id}/servant.json` needed by the OCR-based
/// support detector: the servant's primary name and every Noble Phantasm
/// name. The frontend uses this to seed `find_supports` from a chosen
/// servant id without shipping the full Atlas Academy blob over IPC.
#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServantMetadata {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub names: Vec<String>,
    /// Other localized display names belonging to the same servant id but
    /// not to the selected variant. The sidecar uses these as negative
    /// candidates so a short target name cannot match inside a longer
    /// sibling-variant name.
    #[serde(skip_serializing)]
    pub excluded_names: Vec<String>,
    pub np_names: Vec<String>,
    /// Overlapping names cannot safely use the sidecar's usual name-only
    /// fallback; their variant-scoped NP must also be observed.
    #[serde(skip_serializing)]
    pub require_np_match: bool,
    /// Atlas Academy `className`, lowercased (e.g. `caster`, `alterego`,
    /// `mooncancer`). Drives the support-select class-tab tap so the
    /// runner only OCRs the filtered list instead of "all + mix".
    pub class_name: String,
}

const CN_IDENTITY_ALIASES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sidecar/cv-code/mash_cv/assets/servant_identity_aliases.json"
));

#[derive(serde::Deserialize)]
struct CnIdentityAliases {
    entries: Vec<CnIdentityAlias>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CnIdentityAlias {
    collection_no: u32,
    atlas_id: u32,
    cn_names: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ServantVariantCandidates {
    pub(crate) target_name: String,
    pub(crate) target_names: Vec<String>,
    pub(crate) excluded_names: Vec<String>,
    pub(crate) np_names: Vec<String>,
    pub(crate) shares_name_with_sibling: bool,
}

/// Parse and cache the (id, name, np_names) triple for one servant.
///
/// Reads `<servant_assets_dir>/{id}/servant.json` for JP and
/// `<servant_assets_dir>/{id}/servant-cn.json` for CN when available,
/// pulling the top-level `name` field plus every distinct
/// `noblePhantasms[].name`. Older asset packs without `servant-cn.json`
/// fall back to JP metadata translated through `catalogs/servants.json`
/// (`nameJP/name_jp -> nameCN/name_cn`). Unmapped NPs are dropped — when
/// the resulting `np_names` list is empty the sidecar transparently
/// falls back to name-only matching, so support detection still proceeds
/// at lower precision.
///
/// Cached in a process-wide `OnceLock<Mutex<HashMap<(u32, Server), _>>>`
/// so repeat lookups (e.g. the debug page calling `find_supports`
/// repeatedly) are free, and so JP and CN entries for the same servant
/// id never clobber each other.
pub(crate) fn load_servant_metadata(
    app: &crate::ProfileApp,
    id: u32,
    server: Server,
) -> Result<ServantMetadata, String> {
    servants_data_for_server(server)?;
    if server == Server::Cn {
        np_jp_to_cn_index()?;
    }
    static CACHE: CatalogCache<Mutex<HashMap<(u32, Server), ServantMetadata>>> =
        CatalogCache::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let map = cache.lock_or_recover();
        if let Some(meta) = map.get(&(id, server)) {
            return Ok(meta.clone());
        }
    }

    let assets_dir = resolve_servant_assets_dir(app)
        .ok_or_else(|| "未找到 servant 资源目录 (src-tauri/assets/servants/)".to_string())?;
    let servant_dir = assets_dir.join(id.to_string());
    let cn_path = servant_dir.join("servant-cn.json");
    let jp_path = servant_dir.join("servant.json");
    let path = match server {
        Server::Tw => servant_dir.join("servant-tw.json"),
        Server::Cn if cn_path.is_file() => cn_path,
        Server::Jp | Server::Cn => jp_path,
    };
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("无法读取 servant 元数据 ({}): {e}", path.display()))?;
    let json: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("servant 元数据解析失败 ({}): {e}", path.display()))?;
    let raw_name = json
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("servant 元数据缺少 'name' 字段: {}", path.display()))?
        .to_string();
    // Atlas dump uses camelCase like "alterEgo" / "moonCancer"; lowercase
    // here so the runner's class-tab map can use simple lowercase keys.
    let class_name = json
        .get("className")
        .and_then(|v| v.as_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // Deduplicate while preserving discovery order: a few servants list the
    // same NP under multiple `num` overcharge tiers and we only want the
    // distinct names for fuzzy matching.
    let mut raw_np_names: Vec<String> = Vec::new();
    if let Some(arr) = json.get("noblePhantasms").and_then(|v| v.as_array()) {
        for entry in arr {
            if let Some(n) = entry.get("name").and_then(|v| v.as_str()) {
                let trimmed = n.trim();
                if !trimmed.is_empty() && !raw_np_names.iter().any(|x| x == trimmed) {
                    raw_np_names.push(trimmed.to_string());
                }
            }
        }
    }

    let (name, np_names) = match server {
        Server::Jp | Server::Tw => (raw_name, raw_np_names),
        Server::Cn if path.ends_with("servant-cn.json") => (raw_name, raw_np_names),
        Server::Cn => {
            let cn_name = localize_servant_name_by_id(id, &raw_name);
            let cn_nps = localize_np_names(&raw_np_names);
            let dropped = raw_np_names.len().saturating_sub(cn_nps.len());
            if dropped > 0 {
                eprintln!(
                    "[load_servant_metadata] servant {id}: dropped {dropped} unmapped NP name(s) for CN (will fall back to name-only matching if all dropped)"
                );
            }
            (cn_name, cn_nps)
        }
    };

    let names = localized_servant_names_by_id(id, server, &name);
    let mut meta = ServantMetadata {
        id,
        name,
        names,
        excluded_names: Vec::new(),
        np_names,
        require_np_match: false,
        class_name,
    };
    let ambiguous = servant_name_overlaps_other_id(&meta, server);
    meta.require_np_match = ambiguous && !meta.np_names.is_empty();
    cache.lock_or_recover().insert((id, server), meta.clone());
    Ok(meta)
}

#[tauri::command]
pub(crate) fn get_servant_metadata(
    app: crate::ProfileApp,
    state: crate::ProfileState<Mutex<Server>>,
    id: u32,
    variant_key: Option<String>,
) -> Result<ServantMetadata, String> {
    let server = *state.lock_or_recover();
    load_servant_metadata_for_variant(&app, id, server, variant_key.as_deref())
}

#[cfg(test)]
mod identity_tests;

mod localization;
pub(crate) use localization::*;
mod identity;
use identity::*;
mod variants;
use variants::*;

pub(crate) use identity::{cn_servants_named, resolve_cn_servant_identity_name};
pub(crate) use identity::servant_name_overlaps_other_id;

// Keep the existing metadata helpers available at their original crate paths.
#[allow(unused_imports)]
pub(crate) use variants::apply_servant_variant_candidates;
pub(crate) use variants::load_servant_metadata_for_variant;
#[allow(unused_imports)]
pub(crate) use variants::servant_variant_name_candidates;
