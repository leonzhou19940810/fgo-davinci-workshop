// Grand: kept in the parent test module to preserve test names and access.

#[test]
fn grand_second_slot_matches_servant_id_and_has_clear_empty_states() {
    let catalog_servants = super::super::servants_data().unwrap();
    let (_temp, source) = fixture();
    let mut cache = PickerCache::default();
    let index = cache.index(&source, Server::Jp, 100).unwrap();
    let servant = catalog_servants
        .iter()
        .find(|servant| servant.id == 2)
        .unwrap();
    let data = index.picker_data(100, true, Some(servant.id));
    assert_eq!(
        data.craft_essences
            .iter()
            .map(|ce| ce.id)
            .collect::<Vec<_>>(),
        vec![9004]
    );
    assert!(data.empty_reason.is_none());
    assert!(index
        .picker_data(100, true, Some(100100))
        .craft_essences
        .is_empty());
    assert_eq!(
        index.picker_data(100, true, None).empty_reason.as_deref(),
        Some("请先选择冠位从者")
    );
    assert_eq!(
        index
            .picker_data(100, true, Some(1))
            .empty_reason
            .as_deref(),
        Some("未找到该从者的牵绊礼装数据")
    );
}

#[test]
fn grand_second_slot_uses_base_atlas_id_for_every_servant_variant() {
    let catalog_servants = super::super::servants_data().unwrap();
    let (_temp, source) = fixture();
    write_ce(&source, 9005, json!({"bondEquipOwner":4000100}));
    let index = PickerIndex::load(&source, Server::Jp, 100).unwrap();
    let variants: Vec<_> = catalog_servants
        .iter()
        .filter(|servant| servant.id == 444)
        .collect();
    assert!(variants.len() > 1);
    for servant in variants {
        assert_eq!(servant.atlas_id, 4000100);
        let data = index.picker_data(100, true, Some(servant.id));
        assert_eq!(data.craft_essences.len(), 1);
        assert_eq!(data.craft_essences[0].id, 9005);
    }
}
