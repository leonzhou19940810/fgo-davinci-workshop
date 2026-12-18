// Catalog details: kept in the parent test module to preserve test names and access.

#[test]
fn summary_without_bonus_keeps_catalog_and_infers_no_bonus() {
    let (_temp, source) = fixture();
    write_ce(&source, 9005, json!({"skills":[]}));
    let index = PickerIndex::load(&source, Server::Jp, 100).unwrap();
    assert!(index.catalog.contains_key(&9005));
    assert!(!index.bonuses.contains_key(&9005));
    let empty = Source {
        ces: None,
        icons: None,
        summaries: None,
        version: None,
    };
    assert_eq!(
        PickerIndex::load(&empty, Server::Jp, 100)
            .unwrap()
            .catalog
            .len(),
        craft_essences_data().unwrap().len()
    );
}

#[test]
fn summary_lists_and_recommendations_do_not_depend_on_external_catalogs_or_details() {
    let (temp, mut source) = fixture();
    // A broken legacy external catalog and an unlisted CE must be ignored.
    let events = temp.path().join("events");
    fs::create_dir_all(&events).unwrap();
    fs::write(events.join("catalog.json"), "invalid").unwrap();
    fs::write(events.join("items.json"), "invalid").unwrap();
    let unlisted = write_detail(&source, 9999, Server::Jp, json!({}));
    fs::write(unlisted, "invalid").unwrap();
    let data = PickerIndex::load(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9003]);
    assert!(!data.craft_essences.iter().any(|ce| ce.id == 9999));
    assert_eq!(data.bonus_details[&9001][0].icons[0].name, "武藏乌冬");
    source.ces = None;
    source.icons = None;
    let data = PickerIndex::load(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9003]);
    assert_eq!(texts(&data, 9001), vec!["武藏乌冬 +2", "牵绊5%"]);
    assert_eq!(
        data.craft_essences
            .iter()
            .find(|ce| ce.id == 9004)
            .unwrap()
            .rarity,
        5
    );
}

#[test]
fn targeted_detail_enrichment_keeps_summary_values_ownership_and_cache() {
    let (_temp, source) = fixture();
    write_ce(
        &source,
        9006,
        json!({"bondBonuses":[{
            "skillId":1,"functionId":21275,"limitBreak":4,"values":[{"percent":20}]
        }]}),
    );
    write_detail(
        &source,
        9006,
        Server::Jp,
        json!({
            "bondEquipOwner":100100,
            "bondBonuses":[{
                "skillId":1,"functionId":21275,"limitBreak":4,"values":[{"percent":999}],
                "conditions":{"function":{"functvals":[{"id":2821}]}}
            }]
        }),
    );
    write_ce(
        &source,
        9007,
        json!({"eventBonuses":[{
            "skillId":2,"functionId":10,"eventId":2,"type":"dropCount","flat":2,"limitBreak":4
        }]}),
    );
    write_detail(
        &source,
        9007,
        Server::Jp,
        json!({"eventBonuses":[{
            "skillId":2,"functionId":10,"eventId":2,"type":"dropCount","flat":999,"limitBreak":4,
            "group":{"icon":"https://static.atlasacademy.io/JP/Items/1.png"}
        }]}),
    );
    let mut cache = PickerCache::default();
    let index = cache.index(&source, Server::Jp, 100).unwrap();
    let data = index.picker_data(100, false, None);
    assert_eq!(texts(&data, 9006), vec!["[兽科] 牵绊20%"]);
    assert_eq!(index.bonuses[&9006].owner, None);
    assert_eq!(texts(&data, 9007), vec!["+2"]);
    assert_eq!(data.bonus_details[&9007][0].icons[0].name, "武藏乌冬");
    // Warm requests retain enriched presentation without reopening any JSON.
    fs::remove_dir_all(source.ces.as_ref().unwrap()).unwrap();
    fs::remove_dir_all(source.summaries.as_ref().unwrap()).unwrap();
    let warm = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(texts(&warm, 9006), texts(&data, 9006));
    assert_eq!(texts(&warm, 9007), texts(&data, 9007));
    assert_eq!(cache.loads, 1);
}

#[test]
fn missing_or_malformed_server_detail_keeps_summary_and_marks_unknown_conditions() {
    let (_temp, source) = fixture();
    let bonus = json!({"bondBonuses":[{
        "skillId":1,"functionId":21275,"limitBreak":4,"values":[{"percent":20}]
    }]});
    write_ce(&source, 9006, bonus.clone());
    write_region(&source, 9006, Server::Cn, bonus);
    let path = write_detail(
        &source,
        9006,
        Server::Jp,
        json!({"bondBonuses":[{
            "skillId":1,"functionId":21275,"limitBreak":4,
            "conditions":{"function":{"functvals":[{"id":2821}]}}
        }]}),
    );
    let cn = PickerIndex::load(&source, Server::Cn, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(texts(&cn, 9006), vec!["[条件未加载] 牵绊20%"]);
    assert!(cn.recommended_ids.contains(&9006));
    fs::write(path, "invalid").unwrap();
    let jp = PickerIndex::load(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(texts(&jp, 9006), vec!["[条件未加载] 牵绊20%"]);
    assert!(jp.recommended_ids.contains(&9006));
}

#[test]
fn cn_extreme_picker_shows_four_unconditional_rewards_without_detail_files() {
    use crate::commands::catalog::summaries::{supplement, CraftEssenceSummary};
    let mut ce: CraftEssenceSummary = serde_json::from_value(json!({
        "id": 9311310, "collectionNo": 2512, "name": "JP", "rarity": 4,
        "flag": "svtEquipCampaign", "regions": {"CN": null, "JP": {
            "bondEquipOwner": 123, "eventBonuses": [{"eventId": 42}]
        }}
    }))
    .unwrap();
    supplement(
        ce.collection_no,
        ce.id,
        &mut ce.name_cn,
        Some(&mut ce.regions),
    );
    let source = Source {
        ces: None,
        icons: None,
        summaries: None,
        version: Some(24),
    };
    let summaries = CatalogSummaries {
        ces: vec![ce],
        events: serde_json::from_value(json!({"events": []})).unwrap(),
        items: serde_json::from_value(json!({"items": []})).unwrap(),
    };
    let index = PickerIndex::from_summaries(&source, Server::Cn, 100, &summaries).unwrap();
    let data = index.picker_data(100, false, None);
    assert_eq!(index.bonuses[&2512].owner, None);
    assert_eq!(
        texts(&data, 2512),
        ["牵绊2%", "量子2%", "御主经验2%", "魔术礼装经验2%"]
    );
    assert_eq!(data.bonus_details[&2512][0].bond_percent, 2.0);
}

#[test]
fn installed_catalog_fixtures_supply_lists_and_bonuses_without_details() {
    let source = Source {
        ces: None,
        icons: None,
        version: None,
        summaries: None,
    };
    let now = 1792497600;
    let mut cache = PickerCache::default();
    for server in [Server::Jp, Server::Cn] {
        let index = cache.index(&source, server, now).unwrap();
        let data = index.picker_data(now, false, None);
        assert!(data.recommended_ids.contains(&330));
        assert!(data.recommended_ids.contains(&988));
        assert!(texts(&data, 178).contains(&"御主经验10%"));
        assert!(texts(&data, 242).contains(&"魔术礼装经验10%"));
        assert!(texts(&data, 36).contains(&"友情点数75"));
        assert_eq!(
            index.picker_data(now, true, Some(2)).craft_essences[0].id,
            191
        );
        assert_eq!(data.recommended_ids.contains(&1966), server == Server::Jp);
        assert!(!data.bonus_details[&1949]
            .iter()
            .any(|d| !d.icons.is_empty()));
    }
    assert_eq!(cache.loads, 2);
}
