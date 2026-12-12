//! Localized servant and Noble Phantasm name indexes.

use super::*;

/// NFKC + whitespace-normalize a Japanese string so two cosmetically
/// different forms (full-width vs. half-width punctuation, stray spaces
/// from a manual data dump, etc.) hash to the same key. Mirrors the
/// `_normalize_jp_text` pre-pass the sidecar runs on OCR output before
/// fuzzy matching, so the JP→CN bridge here lines up with what the
/// sidecar will actually see.
pub(crate) fn normalize_jp_key(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("")
}

/// Process-wide `nameJP/name_jp -> CN OCR name` map for every servant Noble
/// Phantasm we know about, built once from `catalogs/servants.json`.
/// Handles both shapes the source file uses:
///   - Atlas list:          `noblePhantasms: [ {...}, ... ]`
///   - legacy flat list:    `noble_phantasms: [ {...}, ... ]`
///   - dict-of-variants:    `noble_phantasms: { "初始": [...], "奥特瑙斯": [...] }`
/// Prefer server aliases when present, otherwise use the formal CN name.
/// Keeps entries even when the CN value equals the JP value: some
/// legitimate names are identical across both languages. Used only when
/// the active server is `Server::Cn` to translate Atlas JP NP names into
/// the strings the OCR will actually see on a CN client.
pub(crate) fn np_jp_to_cn_index() -> Result<Arc<HashMap<String, String>>, String> {
    static INDEX: CatalogCache<HashMap<String, String>> = CatalogCache::new();
    INDEX.get_or_try_init(|| {
        let raw: Vec<serde_json::Value> = catalog_json("servants.json")?;

        let mut map: HashMap<String, String> = HashMap::new();
        let mut consider = |entry: &serde_json::Value| {
            let jp = string_field(entry, &["nameJP", "name_jp"]).unwrap_or_default();
            let cn = preferred_cn_name(entry).unwrap_or_default();
            if jp.is_empty() || cn.is_empty() {
                return;
            }
            let key = normalize_jp_key(&jp);
            if key.is_empty() {
                return;
            }
            map.entry(key).or_insert(cn);
        };

        for s in raw.iter() {
            let Some(nps) = s.get("noblePhantasms").or_else(|| s.get("noble_phantasms")) else {
                continue;
            };
            if let Some(arr) = nps.as_array() {
                for entry in arr {
                    consider(entry);
                }
            } else if let Some(obj) = nps.as_object() {
                for (_variant, value) in obj {
                    if let Some(arr) = value.as_array() {
                        for entry in arr {
                            consider(entry);
                        }
                    }
                }
            }
        }
        Ok(map)
    })
}

/// Process-wide `name_jp -> CN OCR name` map for the servants themselves
/// (as opposed to their NPs). Built once from `servants_data()`. Same
/// preference and drop rules as the NP index: use `name_cn_server` when
/// present, otherwise `name_cn`; skip only entries whose JP or CN field
/// is missing. This is only a fallback for data without a stable servant
/// id; id-aware lookups must use `localize_servant_name_by_id` because
/// several servants share the same JP display name.
pub(crate) fn servant_jp_to_cn_index() -> Result<Arc<HashMap<String, String>>, String> {
    static INDEX: CatalogCache<HashMap<String, String>> = CatalogCache::new();
    INDEX.get_or_try_init(|| {
        let mut map: HashMap<String, String> = HashMap::new();
        for s in servants_data()?.iter() {
            let jp = s.name_jp.trim();
            let cn = s.name_cn_server.as_deref().unwrap_or(&s.name_cn).trim();
            if jp.is_empty() || cn.is_empty() {
                continue;
            }
            let key = normalize_jp_key(jp);
            if key.is_empty() {
                continue;
            }
            map.entry(key).or_insert_with(|| cn.to_string());
        }
        Ok(map)
    })
}

pub(crate) fn servant_id_to_cn_index() -> Result<Arc<HashMap<u32, String>>, String> {
    static INDEX: CatalogCache<HashMap<u32, String>> = CatalogCache::new();
    INDEX.get_or_try_init(|| {
        let mut map: HashMap<u32, String> = HashMap::new();
        for s in servants_data()?.iter() {
            let cn = s.name_cn_server.as_deref().unwrap_or(&s.name_cn).trim();
            if !cn.is_empty() {
                map.entry(s.id).or_insert_with(|| cn.to_string());
            }
        }
        Ok(map)
    })
}

pub(crate) fn servant_id_to_names_index(
    server: Server,
) -> Result<Arc<HashMap<u32, Vec<String>>>, String> {
    static JP_INDEX: CatalogCache<HashMap<u32, Vec<String>>> = CatalogCache::new();
    static CN_INDEX: CatalogCache<HashMap<u32, Vec<String>>> = CatalogCache::new();
    static TW_INDEX: CatalogCache<HashMap<u32, Vec<String>>> = CatalogCache::new();
    let index = match server {
        Server::Jp => &JP_INDEX,
        Server::Cn => &CN_INDEX,
        Server::Tw => &TW_INDEX,
    };
    index.get_or_try_init(|| {
        let mut map: HashMap<u32, Vec<String>> = HashMap::new();
        for s in servants_data_for_server(server)?.iter() {
            let names = map.entry(s.id).or_default();
            match server {
                Server::Jp => {
                    push_unique_nonempty(names, &s.name_jp);
                    for alias in &s.over_write_servant_names {
                        if let Some(name) = &alias.name_jp {
                            push_unique_nonempty(names, name);
                        }
                    }
                }
                Server::Cn => {
                    let cn = s.name_cn_server.as_deref().unwrap_or(&s.name_cn);
                    push_unique_nonempty(names, cn);
                    for alias in &s.over_write_servant_names {
                        if let Some(name) = &alias.name_cn {
                            push_unique_nonempty(names, name);
                        }
                    }
                }
                Server::Tw => {
                    for name in &s.recognition_names_tw {
                        push_unique_nonempty(names, name);
                    }
                }
            }
        }
        Ok(map)
    })
}

pub(crate) fn localized_servant_names_by_id(
    id: u32,
    server: Server,
    primary_name: &str,
) -> Vec<String> {
    let mut names = Vec::new();
    push_unique_nonempty(&mut names, primary_name);
    if let Some(alias_names) = servant_id_to_names_index(server)
        .ok()
        .and_then(|index| index.get(&id).cloned())
    {
        for name in alias_names {
            push_unique_nonempty(&mut names, &name);
        }
    }
    names
}

pub(crate) fn localize_servant_name_by_id(id: u32, jp: &str) -> String {
    servant_id_to_cn_index()
        .ok()
        .and_then(|index| index.get(&id).cloned())
        .unwrap_or_else(|| localize_servant_name(jp))
}

/// Translate one Atlas JP servant name into the string the CN client
/// renders. Falls back to the JP name if no mapping exists so OCR still
/// has *some* target to fuzzy-match against rather than no name at all.
pub(crate) fn localize_servant_name(jp: &str) -> String {
    let key = normalize_jp_key(jp);
    servant_jp_to_cn_index()
        .ok()
        .and_then(|index| index.get(&key).cloned())
        .unwrap_or_else(|| jp.to_string())
}

/// Translate Atlas JP NP names into their CN equivalents. **Drops**
/// unmapped NPs (the data-quality gap the user plans to fix later);
/// the sidecar's `_find_supports` falls back to name-only matching when
/// the resulting list is empty. Preserves input order and dedupes after
/// translation in case two JP entries map to the same CN string.
pub(crate) fn localize_np_names(jp_names: &[String]) -> Vec<String> {
    let Ok(index) = np_jp_to_cn_index() else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for jp in jp_names {
        let key = normalize_jp_key(jp);
        if let Some(cn) = index.get(&key) {
            if !out.iter().any(|existing| existing == cn) {
                out.push(cn.clone());
            }
        }
    }
    out
}
