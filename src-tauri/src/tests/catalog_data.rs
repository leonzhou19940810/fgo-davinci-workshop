// Catalog data: kept in the parent test module to preserve test names and access.

#[test]
fn servants_data_preserves_atlas_id_without_changing_wire_identity() {
    let catalog_servants = servants_data().unwrap();
    let servant = catalog_servants
        .iter()
        .find(|servant| servant.id == 2)
        .unwrap();
    assert_eq!(servant.atlas_id, 100100);
    let wire = serde_json::to_value(servant).unwrap();
    assert_eq!(wire["id"], 2);
    assert!(wire.get("atlasId").is_none());
    assert!(wire.get("atlas_id").is_none());
}

#[test]
fn servants_data_expands_variants_with_last_cn_np_and_face_id() {
    let catalog_servants = servants_data().unwrap();
    let mash_variants: Vec<&ServantInfo> = catalog_servants.iter().filter(|s| s.id == 1).collect();
    assert_eq!(mash_variants.len(), 3);
    assert_eq!(mash_variants[0].variant_key, "1:1");
    assert_eq!(mash_variants[0].face_id, Some(800170));
    assert_eq!(
        mash_variants[0].noble_phantasm_name.as_deref(),
        Some("已然遥远的理想之城")
    );
    assert_eq!(mash_variants[1].face_id, Some(800151));
    assert_eq!(
        mash_variants[1].noble_phantasm_name.as_deref(),
        Some("依然存在的梦想之城")
    );
}

#[test]
fn servants_data_uses_variant_face_id_to_select_overwrite_name() {
    let catalog_servants = servants_data().unwrap();
    let olga_variants: Vec<&ServantInfo> =
        catalog_servants.iter().filter(|s| s.id == 444).collect();
    assert_eq!(olga_variants.len(), 2);

    assert_eq!(olga_variants[0].variant_key, "444:1");
    assert_eq!(olga_variants[0].face_id, Some(4000130));
    assert_eq!(olga_variants[0].name_cn, "Ｕ－奥尔加玛丽");
    assert_eq!(olga_variants[0].name_jp, "Ｕ－オルガマリー");

    assert_eq!(olga_variants[1].variant_key, "444:2");
    assert_eq!(olga_variants[1].face_id, Some(4));
    assert_eq!(olga_variants[1].name_cn, "奥尔加玛丽·阿尼姆斯菲亚");
    assert_eq!(olga_variants[1].name_jp, "オルガマリー・アニムスフィア");
}

#[test]
fn servants_data_includes_latest_cn_catalog_updates() {
    let catalog_servants = servants_data().unwrap();
    let indra = catalog_servants.iter().find(|s| s.id == 442).unwrap();
    assert_eq!(indra.name_cn, "因陀罗");
    assert_eq!(indra.noble_phantasm_name.as_deref(), Some("神之雷"));

    let ascalaphus = catalog_servants.iter().find(|s| s.id == 471).unwrap();
    assert_eq!(ascalaphus.name_jp, "アスカラポス＝アケローン");
    assert_eq!(
        ascalaphus.noble_phantasm_name.as_deref(),
        Some("飲み込み来たれ、冥府の河")
    );
}

#[test]
fn selectable_servants_use_catalog_type_and_group_playable_beasts() {
    let servants = selectable_servants_data().unwrap();

    for id in [83, 149, 151, 152, 168, 240, 333, 411, 412, 436, 443, 460] {
        assert!(
            servants.iter().all(|servant| servant.id != id),
            "non-selectable servant {id} leaked into the picker catalog"
        );
    }

    assert!(
        servants.iter().any(|servant| servant.id == 1),
        "the heroine type used by Mash must remain selectable"
    );
    assert!(
        servants.iter().any(|servant| servant.id == 377),
        "the playable Beast class must remain selectable"
    );
    assert!(
        servants.iter().any(|servant| servant.id == 417),
        "the playable BeastEresh class must remain selectable"
    );
    let u_olga = servants
        .iter()
        .find(|servant| servant.id == 444)
        .expect("the normal U-Olga entry must remain selectable");
    assert_eq!(u_olga.class, "Beast");
}

// --- craft_essences_data -------------------------------------------

#[test]
fn craft_essences_data_parses_and_has_unique_ids() {
    let ces = craft_essences_data().unwrap();
    assert!(
        !ces.is_empty(),
        "fixture craft_essences.json parsed to an empty list"
    );

    let mut seen: HashSet<u32> = HashSet::with_capacity(ces.len());
    for ce in ces.iter() {
        assert!(!ce.name.is_empty(), "CE id {} has an empty name", ce.id);
        assert!(
            seen.insert(ce.id),
            "duplicate CE id {} in craft_essences.json",
            ce.id
        );
    }
}

#[test]
fn craft_essences_data_uses_collection_no_and_cn_names() {
    let ces = craft_essences_data().unwrap();
    let ce_2234 = ces.iter().find(|ce| ce.id == 2234).unwrap();
    let ce_2235 = ces.iter().find(|ce| ce.id == 2235).unwrap();
    let ce_2236 = ces.iter().find(|ce| ce.id == 2236).unwrap();
    let ce_2237 = ces.iter().find(|ce| ce.id == 2237).unwrap();

    assert!(
        ces.iter().all(|ce| ce.id < 9000000),
        "CE ids exposed to the app must use collectionNo, not Atlas internal ids"
    );
    assert_eq!(ce_2234.name, "心愿之味");
    assert!(ce_2234.name_aliases.is_empty());
    assert_eq!(ce_2235.name, "龙之山地徒步");
    assert_eq!(ce_2236.name, "悠久的特洛伊");
    assert!(ce_2236.name_aliases.is_empty());
    assert_eq!(ce_2237.name, "去往大海");
    assert!(ce_2237.name_aliases.is_empty());

    let ce_2262 = ces.iter().find(|ce| ce.id == 2262).unwrap();
    assert_eq!(ce_2262.name, "太阳雨");
}

#[test]
fn craft_essences_data_exposes_rarity_and_picker_categories() {
    let ces = craft_essences_data().unwrap();
    let ce = |id| ces.iter().find(|ce| ce.id == id).unwrap();

    assert_eq!(ce(1).rarity, 1);
    assert_eq!(ce(1).category, CraftEssenceCategory::Normal);
    assert_eq!(ce(191).category, CraftEssenceCategory::Bond);
    assert_eq!(ce(80).category, CraftEssenceCategory::ManaExchange);
    // This entry has `flag: unknown`, so it verifies we classify from Atlas'
    // original `flags` rather than the flattened primary flag.
    assert_eq!(ce(1527).category, CraftEssenceCategory::ManaExchange);
    assert_eq!(ce(43).category, CraftEssenceCategory::Event);
    assert_eq!(ce(41).category, CraftEssenceCategory::EventReward);
    assert_eq!(ce(113).category, CraftEssenceCategory::Other);
}

#[test]
fn craft_essences_data_is_memoized_via_oncelock() {
    // OnceLock-backed `&'static [CraftEssenceInfo]` should hand back
    // the exact same slice on repeated calls (same pointer + len).
    // If somebody refactors away the cache, this catches it.
    let a = craft_essences_data().unwrap();
    let b = craft_essences_data().unwrap();
    assert_eq!(a.as_ptr(), b.as_ptr());
    assert_eq!(a.len(), b.len());
}

#[test]
fn servants_data_exposes_overwrite_servant_names() {
    let catalog_servants = servants_data().unwrap();
    let jinako = catalog_servants.iter().find(|s| s.id == 244).unwrap();
    assert_eq!(jinako.name_cn, "吉娜可·加里吉利");
    assert!(jinako
        .over_write_servant_names
        .iter()
        .any(|alias| alias.ids == [1]
            && alias.name_cn.as_deref() == Some("伟大的石像神")
            && alias.name_jp.as_deref() == Some("大いなる石像神")));
}
