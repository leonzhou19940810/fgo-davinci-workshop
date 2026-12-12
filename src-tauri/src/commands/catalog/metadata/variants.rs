//! Variant-scoped names and metadata projections.

use super::*;

pub(crate) fn localized_variant_name(servant: &ServantInfo, server: Server) -> String {
    match server {
        Server::Jp => servant.name_jp.trim().to_string(),
        Server::Cn => servant
            .name_cn_server
            .as_deref()
            .unwrap_or(&servant.name_cn)
            .trim()
            .to_string(),
        Server::Tw => servant.name_tw.clone().unwrap_or_default(),
    }
}

pub(super) fn localized_variant_names(servant: &ServantInfo, server: Server) -> Vec<String> {
    match server {
        Server::Jp => servant.recognition_names_jp.clone(),
        Server::Cn => servant.recognition_names_cn.clone(),
        Server::Tw => servant.recognition_names_tw.clone(),
    }
}

pub(super) fn localized_variant_np_names(servant: &ServantInfo, server: Server) -> Vec<String> {
    match server {
        Server::Jp => servant.recognition_np_names_jp.clone(),
        Server::Cn => servant.recognition_np_names_cn.clone(),
        Server::Tw => servant.recognition_np_names_tw.clone(),
    }
}

pub(crate) fn servant_variant_name_candidates(
    id: u32,
    variant_key: &str,
    server: Server,
) -> Result<ServantVariantCandidates, String> {
    let servants = servants_data_for_server(server)?;
    let target = servants
        .iter()
        .find(|servant| servant.id == id && servant.variant_key == variant_key)
        .ok_or_else(|| format!("从者 #{id} 不包含立绘集合 {variant_key}"))?;
    let target_name = localized_variant_name(target, server);
    if target_name.is_empty() {
        return Err(format!(
            "从者 #{id} 的立绘集合 {variant_key} 缺少本地化名称"
        ));
    }
    let mut target_names = localized_variant_names(target, server);
    push_unique_nonempty(&mut target_names, &target_name);

    let mut excluded_names = Vec::new();
    let mut shares_name_with_sibling = false;
    for sibling in servants.iter().filter(|servant| servant.id == id) {
        if sibling.variant_key == variant_key {
            continue;
        }
        for sibling_name in localized_variant_names(sibling, server) {
            if target_names.iter().any(|name| name == &sibling_name) {
                shares_name_with_sibling = true;
            } else {
                push_unique_nonempty(&mut excluded_names, sibling_name);
            }
        }
    }
    if target_names.iter().any(|target_name| {
        servants
            .iter()
            .filter(|servant| servant.id != id)
            .flat_map(|servant| localized_variant_names(servant, server))
            .any(|sibling_name| servant_names_overlap(target_name, &sibling_name))
    }) {
        shares_name_with_sibling = true;
    }
    Ok(ServantVariantCandidates {
        target_name,
        target_names,
        excluded_names,
        np_names: localized_variant_np_names(target, server),
        shares_name_with_sibling,
    })
}

pub(crate) fn load_servant_metadata_for_variant(
    app: &crate::ProfileApp,
    id: u32,
    server: Server,
    variant_key: Option<&str>,
) -> Result<ServantMetadata, String> {
    let mut meta = load_servant_metadata(app, id, server)?;
    let Some(variant_key) = variant_key.filter(|key| !key.trim().is_empty()) else {
        return Ok(meta);
    };

    let candidates = servant_variant_name_candidates(id, variant_key, server)?;
    apply_servant_variant_candidates(&mut meta, candidates, server);
    Ok(meta)
}

pub(crate) fn apply_servant_variant_candidates(
    meta: &mut ServantMetadata,
    candidates: ServantVariantCandidates,
    server: Server,
) {
    meta.name = candidates.target_name;
    meta.names = candidates.target_names;
    meta.excluded_names = candidates.excluded_names;
    if !candidates.np_names.is_empty() {
        meta.np_names = candidates.np_names;
    }
    let ambiguous = servant_name_overlaps_other_id(meta, server);
    meta.require_np_match =
        (candidates.shares_name_with_sibling || ambiguous) && !meta.np_names.is_empty();
}
