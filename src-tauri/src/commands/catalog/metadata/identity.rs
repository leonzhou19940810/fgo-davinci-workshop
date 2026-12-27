//! Cross-ascension identity and ambiguous-name checks.

use super::*;

/// Whole-servant identity names for CN maintenance workflows. Unlike support
/// selection, a bond-up result and its enhancement page can show different
/// ascensions of the same collection number. Do not add these names to the
/// variant-scoped support recognition set.
pub(super) fn cn_identity_names_from_servants(
    servants: &[ServantInfo],
) -> HashMap<u32, Vec<String>> {
    let mut names_by_id = HashMap::new();
    for servant in servants {
        let names = names_by_id.entry(servant.id).or_insert_with(Vec::new);
        push_unique_nonempty(names, &servant.name_cn);
        if let Some(name) = &servant.name_cn_server {
            push_unique_nonempty(names, name);
        }
        for name in &servant.recognition_names_cn {
            push_unique_nonempty(names, name);
        }
        for alias in &servant.over_write_servant_names {
            if let Some(name) = &alias.name_cn {
                push_unique_nonempty(names, name);
            }
        }
    }
    // A small, source-attributed correction list shared with the sidecar. It
    // supplements names only after both catalog IDs have been established;
    // it is never a substitute for a missing installed catalog or entity.
    let supplements: CnIdentityAliases = serde_json::from_str(CN_IDENTITY_ALIASES)
        .expect("bundled servant identity aliases must be valid JSON");
    for alias in supplements.entries {
        let matching: Vec<_> = servants
            .iter()
            .filter(|servant| servant.id == alias.collection_no)
            .collect();
        if matching.is_empty()
            || matching
                .iter()
                .any(|servant| servant.atlas_id != alias.atlas_id)
        {
            continue;
        }
        if let Some(names) = names_by_id.get_mut(&alias.collection_no) {
            for name in alias.cn_names {
                push_unique_nonempty(names, name);
            }
        }
    }
    names_by_id
}

pub(super) fn cn_servant_identity_names_index() -> Result<Arc<HashMap<u32, Vec<String>>>, String> {
    static INDEX: CatalogCache<HashMap<u32, Vec<String>>> = CatalogCache::new();
    INDEX.get_or_try_init(|| {
        let servants = servants_data()?;
        Ok(cn_identity_names_from_servants(servants.as_slice()))
    })
}

pub(super) fn cn_identity_name_key(value: &str) -> String {
    normalize_jp_key(value)
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The dash of `Ｕ－奥尔加玛丽` or `ＵＤＫ－巴格斯特` can be read as the character 一.
fn is_written_as(name: &str, key: &str) -> bool {
    const DASHES: [char; 4] = ['－', '-', '—', '‐'];
    cn_identity_name_key(name) == key
        || (name.contains(DASHES)
            && cn_identity_name_key(&name.replace(DASHES, "一")) == key.replace('ー', "一"))
}

/// Every allowed servant that carries this name, never none.
fn cn_identities_named_in(
    names_by_id: &HashMap<u32, Vec<String>>,
    name: &str,
    allowed_ids: &[u32],
) -> Result<Vec<u32>, String> {
    let key = cn_identity_name_key(name);
    if key.is_empty() || allowed_ids.is_empty() {
        return Err("缺少可核对的从者名称或原队自有从者".into());
    }
    let mut matched = allowed_ids
        .iter()
        .copied()
        .filter(|id| {
            names_by_id
                .get(id)
                .is_some_and(|names| names.iter().any(|n| is_written_as(n, &key)))
        })
        .collect::<Vec<_>>();
    matched.sort_unstable();
    matched.dedup();
    if matched.is_empty() {
        return Err("从者名称未能与原队伍的自有从者匹配".into());
    }
    Ok(matched)
}

pub(super) fn resolve_cn_identity_name_in(
    names_by_id: &HashMap<u32, Vec<String>>,
    name: &str,
    allowed_ids: &[u32],
) -> Result<u32, String> {
    match cn_identities_named_in(names_by_id, name, allowed_ids)?.as_slice() {
        [id] => Ok(*id),
        _ => Err("原队伍中有多个同名从者，请核对目标职阶".into()),
    }
}

/// All of the task's own servants with this name. Two classes can share it.
pub(crate) fn cn_servants_named(name: &str, allowed_ids: &[u32]) -> Result<Vec<u32>, String> {
    let names = cn_servant_identity_names_index()?;
    cn_identities_named_in(names.as_ref(), name, allowed_ids)
}

/// Resolve an exact localized name only inside the task's explicitly bound
/// own-servant IDs. Empty or ambiguous ownership never means "pick any".
pub(crate) fn resolve_cn_servant_identity_name(
    name: &str,
    allowed_ids: &[u32],
) -> Result<u32, String> {
    let names = cn_servant_identity_names_index()?;
    resolve_cn_identity_name_in(names.as_ref(), name, allowed_ids)
}

pub(super) fn servant_names_overlap(left: &str, right: &str) -> bool {
    fn normalize_support_name_key(value: &str) -> String {
        const DROPPED_SEPARATORS: &str = "・·.,。、;:!?-_/|()（）[]【】「」『』〔〕";
        normalize_jp_key(value)
            .chars()
            .filter(|ch| !DROPPED_SEPARATORS.contains(*ch))
            .flat_map(char::to_lowercase)
            .collect()
    }

    let left = normalize_support_name_key(left);
    let right = normalize_support_name_key(right);
    !left.is_empty()
        && !right.is_empty()
        && (left == right || left.contains(&right) || right.contains(&left))
}

/// Detect names from different servant IDs that would otherwise be accepted
/// by the support OCR's substring-tolerant fuzzy matcher. This is intentionally
/// limited to equal/containing names so ordinary fuzzy OCR correction keeps
/// working for unrelated servants.
pub(crate) fn servant_name_overlaps_other_id(meta: &ServantMetadata, server: Server) -> bool {
    let target_names = meta.names.clone();
    let Ok(servants) = servants_data_for_server(server) else {
        return false;
    };
    for sibling in servants.iter().filter(|servant| servant.id != meta.id) {
        for sibling_name in localized_variant_names(sibling, server) {
            if target_names
                .iter()
                .any(|target_name| servant_names_overlap(target_name, &sibling_name))
            {
                return true;
            }
        }
    }
    false
}
