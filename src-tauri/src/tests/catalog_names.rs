// Catalog names: kept in the parent test module to preserve test names and access.

#[test]
fn preferred_cn_name_prefers_server_alias() {
    let renamed = serde_json::json!({
        "name_cn": "美杜莎",
        "name_cn_server": "歌果",
    });
    assert_eq!(preferred_cn_name(&renamed).as_deref(), Some("歌果"));

    let blank_alias = serde_json::json!({
        "name_cn": "美杜莎",
        "name_cn_server": "   ",
    });
    assert_eq!(preferred_cn_name(&blank_alias).as_deref(), Some("美杜莎"));
}

#[test]
fn first_np_name_prefers_server_cn_then_cn_then_legacy_name() {
    let server = serde_json::json!({
        "noble_phantasms": [{
            "name_cn_server": "国服宝具名",
            "name_cn": "普通中文宝具名",
            "name": "Legacy"
        }]
    });
    assert_eq!(first_np_name(&server).as_deref(), Some("国服宝具名"));

    let flat = serde_json::json!({
        "noble_phantasms": [{ "name_cn": "流星一条", "name": "Stella" }]
    });
    assert_eq!(first_np_name(&flat).as_deref(), Some("流星一条"));

    let fallback = serde_json::json!({
        "noble_phantasms": [{ "name": "Stella" }]
    });
    assert_eq!(first_np_name(&fallback).as_deref(), Some("Stella"));
}

// --- Localization indices -----------------------------------------

#[test]
fn normalize_jp_key_strips_whitespace_and_nfkc_folds() {
    // Full-width vs. half-width digits should collapse to the
    // same key so JP→CN lookups don't miss on cosmetic
    // differences between mooncell and Atlas dumps.
    assert_eq!(normalize_jp_key("Ｌｖ１"), normalize_jp_key("Lv1"));
    // Stray spaces in the source data must not split the key.
    assert_eq!(
        normalize_jp_key("アルトリア ペンドラゴン"),
        normalize_jp_key("アルトリアペンドラゴン")
    );
}

#[test]
fn servant_jp_to_cn_index_maps_known_servant_name() {
    // Servant 2 = Altria Pendragon — the row exists in the
    // catalog fixture with both JP and CN names populated,
    // so the index must produce the CN
    // string.
    let idx = servant_jp_to_cn_index().unwrap();
    assert_eq!(
        idx.get(&normalize_jp_key("アルトリア・ペンドラゴン"))
            .map(|s| s.as_str()),
        Some("阿尔托莉雅·潘德拉贡")
    );
}

#[test]
fn servant_jp_to_cn_index_prefers_cn_server_alias() {
    let idx = servant_jp_to_cn_index().unwrap();
    assert_eq!(
        idx.get(&normalize_jp_key("メドゥーサ")).map(|s| s.as_str()),
        Some("歌果")
    );
}

#[test]
fn localize_servant_name_falls_back_to_jp_when_unmapped() {
    // A name we know isn't in the index must come back unchanged
    // so OCR has *some* target.
    let unknown = "存在しないサーヴァント";
    assert_eq!(localize_servant_name(unknown), unknown);
}

#[test]
fn localize_np_names_drops_unmapped_and_dedupes() {
    // One known + one unknown -> only the known one survives.
    let mapped = localize_np_names(&[
        "約束された勝利の剣".to_string(),
        "存在しない宝具".to_string(),
    ]);
    assert_eq!(mapped, vec!["誓约胜利之剑".to_string()]);

    // Two inputs that translate to the same CN string -> single
    // output entry (preserves order, dedupes by post-translation
    // string).
    let mapped = localize_np_names(&[
        "約束された勝利の剣".to_string(),
        "約束された勝利の剣".to_string(),
    ]);
    assert_eq!(mapped, vec!["誓约胜利之剑".to_string()]);

    // All-unknown input collapses to empty list, which is the
    // signal `_find_supports` uses to switch into name-only mode.
    let mapped = localize_np_names(&["存在しない宝具".to_string()]);
    assert!(mapped.is_empty());
}
