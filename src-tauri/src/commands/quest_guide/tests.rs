use super::*;
#[test]
fn actual_oc3_catalog_has_fifteen_quartz_quests_and_unlock_order() {
    let war: War = serde_json::from_str(include_str!(
        "../automation/fixtures/chapter-clear/oc3-catalog.json"
    ))
    .unwrap();
    let mut guide = join_sources(
        vec![war],
        vec![],
        Domus {
            updated_at: 1,
            new_data: Rates {
                item_ids: vec![],
                quest_ids: vec![],
                runs: vec![],
                sparse_matrix: HashMap::new(),
            },
        },
    )
    .unwrap();
    let plan = guide.clear_plan(404).unwrap();
    assert_eq!(plan.quests.len(), 15);
    assert!(plan
        .quests
        .iter()
        .all(|q| q.phase_count == Some(3) && q.reward_count == Some(1)));
    let castle = guide
        .map_for_quest(93040412)
        .unwrap()
        .spots
        .iter()
        .find(|s| s.id == 40442)
        .unwrap();
    assert_eq!(castle.name, "？？？");
    assert!(castle.aliases.contains(&"千年城游乐园".into()));
    let rows = &mut guide.quests;
    rows.iter_mut()
        .find(|q| q.id == 93040401)
        .unwrap()
        .clear_dependencies = vec![93040415, 123];
    let plan = guide.clear_plan(404).unwrap();
    let index = |id| plan.quests.iter().position(|q| q.quest_id == id).unwrap();
    assert!(index(93040412) < index(93040415));
    assert!(index(93040415) < index(93040401));
    assert_eq!(plan.quests[index(93040401)].clear_dependencies, vec![93040415]);
    guide
        .quests
        .iter_mut()
        .find(|q| q.id == 93040415)
        .unwrap()
        .reward_count = None;
    assert_eq!(guide.clear_plan(404).unwrap().quests.len(), 14);
    assert!(guide.quests.iter().all(|q| q.runs == 0));
}

#[test]
fn activity_metadata_classifies_only_repeatable_raids_and_preserves_combined_cost() {
    let mut q:Quest=serde_json::from_value(serde_json::json!({
            "id":94150841,"name":"冠位钻研战〔弓兵〕 Ⅰ","type":"event","consumeType":"apAndItem","consume":40,
            "consumeItem":[{"item":{"id":49,"name":"风暴罐"},"amount":1}],"flags":[],"afterClear":"repeatLast","openedAt":0,"closedAt":2145888000
        })).unwrap();
    assert_eq!(activity_kind("冠位戴冠战\n弓兵", &q), "grand");
    q.flags = vec!["raid".into()];
    assert_eq!(activity_kind("终局特异点", &q), "raid");
    q.after_clear = "close".into();
    assert_eq!(activity_kind("终局特异点", &q), "event");
    assert_eq!(
        (q.consume_item[0].item.id, q.consume_item[0].amount),
        (49, 1)
    );
    assert!(validate_activity_window(100, 200, 199).is_ok());
    assert!(validate_activity_window(100, 200, 200)
        .unwrap_err()
        .contains("已结束"));
    assert!(validate_activity_window(100, 200, 99)
        .unwrap_err()
        .contains("尚未开放"));
}
#[test]
fn material_search_joins_by_id_and_ranks_by_ap_per_drop() {
    let quest = |id, ap, kind: &str| Quest {
        release_conditions: vec![],
        phases: vec![],
        phases_no_battle: vec![],
        phases_with_enemies: None,
        recommend_lv: None,
        gifts: vec![],
        flags: vec![],
        after_clear: String::new(),
        consume_item: vec![],
        id,
        name: format!("关卡{id}"),
        kind: kind.into(),
        consume_type: "ap".into(),
        consume: ap,
        opened_at: 1,
        closed_at: i64::MAX,
    };
    let wars = vec![War {
        id: 1,
        long_name: "测试章节".into(),
        maps: vec![SourceMap {
            id: 1,
            map_image: None,
            map_image_w: 200,
            map_image_h: 100,
        }],
        name: "章节".into(),
        spots: vec![Spot {
            spot_adds: vec![],
            id: 55,
            map_id: 1,
            x: 100.,
            y: 50.,
            name: "地点".into(),
            quests: vec![
                quest(11, 20, "free"),
                quest(22, 10, "free"),
                quest(33, 0, "main"),
                quest(44, 5, "free"),
            ],
        }],
    }];
    let rates = Rates {
        quest_ids: vec![33, 22, 11],
        runs: vec![77, 234, 567],
        item_ids: vec![6503],
        sparse_matrix: HashMap::from([(0, HashMap::from([(0, 10.), (1, 5.), (2, 80.)]))]),
    };
    let guide = join_sources(
        wars,
        vec![Item {
            id: 6503,
            name: "英雄之证".into(),
        }],
        Domus {
            updated_at: 1,
            new_data: rates,
        },
    )
    .unwrap();
    assert_eq!(guide.map_for_quest(33).unwrap().spots[0].quests.len(), 4);
    assert!(guide.map_for_quest(999).is_none());
    let mut page = guide.search("地点", "free", Some(6503), 0);
    page.estimate(6503, 10);
    let estimate = page.quests[0].estimate.as_ref().unwrap();
    assert_eq!((estimate.runs, estimate.ap), (13, Some(260)));
    assert_eq!(page.total, 2);
    assert_eq!((page.quests[0].id, page.quests[0].runs), (11, 567));
    assert_eq!(guide.search("", "", Some(6503), 0).quests[0].id, 33);
    assert_eq!(guide.search("44", "", None, 0).quests[0].spot, "地点");
    assert!(guide
        .search("章节", "free", Some(6503), 2)
        .quests
        .is_empty());
}

#[test]
fn free_chapters_and_search_resolve_full_chapter_names_for_duplicates_and_placeholder_dashes() {
    let make_war = |id: u32, name: &str, long_name: &str, quest_id: u32, kind: &str, sq: bool| War {
        id,
        name: name.into(),
        long_name: long_name.into(),
        maps: vec![SourceMap {
            id: id * 10,
            map_image: None,
            map_image_w: 200,
            map_image_h: 100,
        }],
        spots: vec![Spot {
            spot_adds: vec![],
            id: id * 100,
            map_id: id * 10,
            x: 10.,
            y: 10.,
            name: "测试地点".into(),
            quests: vec![Quest {
                release_conditions: vec![],
                phases: vec![1, 2, 3],
                phases_no_battle: vec![],
                phases_with_enemies: Some(vec![1, 2, 3]),
                recommend_lv: Some(serde_json::json!("80")),
                gifts: if sq {
                    vec![QuestGift {
                        kind: "item".into(),
                        object_id: 2,
                        num: 1,
                    }]
                } else {
                    vec![]
                },
                flags: vec![],
                after_clear: String::new(),
                consume_item: vec![],
                id: quest_id,
                name: format!("关卡{quest_id}"),
                kind: kind.into(),
                consume_type: "ap".into(),
                consume: 20,
                opened_at: 1,
                closed_at: i64::MAX,
            }],
        }],
    };
    let guide = join_sources(
        vec![
            make_war(305, "Lostbelt No.5", "Lostbelt No.5\n神代巨神海洋 亚特兰蒂斯", 30501, "free", true),
            make_war(306, "Lostbelt No.5", "Lostbelt No.5\n星间都市山脉 奥林波斯", 30601, "free", true),
            make_war(307, "-", "地狱界曼荼罗 平安京", 30701, "free", true),
            make_war(310, "-", "死想显现界域 Traum", 31001, "free", true),
            make_war(401, "-", "Ordeal Call", 40101, "free", false),
            make_war(9088, "亚种特异点", "深海电脑乐土 SE.RA.PH", 90881, "main", true),
        ],
        vec![],
        Domus {
            updated_at: 1,
            new_data: Rates {
                item_ids: vec![],
                quest_ids: vec![],
                runs: vec![],
                sparse_matrix: HashMap::new(),
            },
        },
    )
    .unwrap();

    let names: Vec<(u32, String)> = guide
        .free_chapters()
        .chapters
        .into_iter()
        .map(|c| (c.id, c.name))
        .collect();
    assert_eq!(
        names,
        vec![
            (305, "Lostbelt No.5 神代巨神海洋 亚特兰蒂斯".into()),
            (306, "Lostbelt No.5 星间都市山脉 奥林波斯".into()),
            (307, "第2部 第5.5章 地狱界曼荼罗 平安京".into()),
            (310, "第2部 第6.5章 死想显现界域 Traum".into()),
        ]
    );

    let heian = guide.search("平安京", "free", None, 0);
    assert_eq!(heian.total, 1);
    assert_eq!(heian.quests[0].war, "第2部 第5.5章 地狱界曼荼罗 平安京");

    let bleached = guide.search("白纸化地球", "free", None, 0);
    assert_eq!(bleached.total, 1);
    assert_eq!(bleached.quests[0].war, "白纸化地球（Ordeal Call）");

    let seraph = guide.search("SE.RA.PH", "main", None, 0);
    assert_eq!(seraph.total, 1);
    assert_eq!(seraph.quests[0].war, "深海电脑乐土 SE.RA.PH");
}

#[tokio::test]
#[ignore = "uses Chaldea and Atlas Academy public exports"]
async fn live_cn_material_search() {
    let guide = load_guide().await.unwrap();
    let clear_plan = guide.clear_plan(404).unwrap();
    assert_eq!(clear_plan.quests.len(), 15);
    assert!(clear_plan
        .quests
        .iter()
        .all(|q| q.phase_count == Some(3) && q.reward_count == Some(1)));
    assert!(guide
        .free_chapters()
        .chapters
        .iter()
        .any(|c| c.id == 404 && c.quest_count == 15));
    println!(
        "OC3 first-clear catalog: {} free quests; 3 phases and 1 quartz each (metadata only)",
        clear_plan.quests.len()
    );
    let page = guide.search("", "free", Some(6503), 0);
    assert_eq!(page.items[&6503], "英雄之证");
    assert!(page.total > 1);
    let top = &page.quests[0];
    let map = guide.map_for_quest(top.id).unwrap();
    let selected = map
        .spots
        .iter()
        .find(|s| s.quests.iter().any(|q| q.id == top.id))
        .unwrap();
    assert_eq!(selected.name, top.spot);
    assert!(map.width > 0 && map.height > 0 && map.image.is_some());
    assert!(map
        .spots
        .iter()
        .flat_map(|s| &s.quests)
        .any(|q| q.kind == "main"));
    println!(
        "map={} spots={} point=({}, {}) mapSize={}x{}",
        map.war,
        map.spots.len(),
        selected.x,
        selected.y,
        map.width,
        map.height
    );
    assert!(top.runs > 0 && top.rates[&6503] > 0.);
    assert!(guide.search("", "main", None, 0).total > 100);
    println!(
        "catalog={} material={} top={} {} AP={:?} rate={} sample={}",
        guide.quests.len(),
        page.total,
        top.war,
        top.spot,
        top.ap,
        top.rates[&6503],
        top.runs
    );
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("cache/cn-v1.json");
    save_cache(&file, &guide).unwrap();
    let saved: Guide = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(saved.search("", "free", Some(6503), 0).quests[0].id, top.id);
}

#[test]
fn main_interlude_whitelist_filters_raids_exploration_and_non_whitelisted_wars() {
    let row = |id, chapter_id, kind: &str, ap: Option<u32>, sq: Option<u32>, deps: Vec<u32>| Row {
        clear_dependencies: deps,
        chapter_id,
        phase_count: Some(2),
        reward_count: sq,
        id,
        name: format!("关卡{id}"),
        war: "测试主线物语".into(),
        spot: "测试地点".into(),
        kind: kind.into(),
        ap,
        storm_pods: 0,
        opened_at: 1,
        closed_at: i64::MAX,
        runs: 0,
        rates: HashMap::new(),
        recommend_lv: None,
        no_battle: false,
        no_continue: false,
        battle_phases: None,
        battle_intel: None,
        estimate: None,
    };
    let guide = Guide {
        version: 4,
        maps: None,
        quests: vec![
            // 8354 Christmas 2018: includes both SQ and non-SQ finale in dependency order.
            row(835402, 8354, "event", Some(5), None, vec![835401]),
            row(835401, 8354, "event", Some(5), Some(1), vec![]),
            // 9135 Tunguska: keeps main, excludes raid and self-locked dummy quests.
            row(913501, 9135, "main", Some(5), Some(1), vec![]),
            row(913598, 9135, "main", Some(5), None, vec![913598]),
            row(913599, 9135, "raid", Some(40), None, vec![913501]),
            // 9145 Imaginary Scramble: keeps main, excludes exploration event nodes.
            row(914501, 9145, "main", Some(5), Some(1), vec![]),
            row(914502, 9145, "event", Some(0), None, vec![914501]),
            // 9136 Ooku: keeps SQ milestones only, excludes filler corridor rooms.
            row(913601, 9136, "main", Some(5), Some(1), vec![]),
            row(913602, 9136, "main", Some(1), None, vec![913601]),
            // Non-whitelisted random event war must never enter.
            row(999901, 8408, "event", Some(30), Some(1), vec![]),
        ],
        items: BTreeMap::new(),
        chapter_aliases: HashMap::from([
            (8354, vec!["冥界圣诞".into()]),
            (9145, vec!["虚数大海战".into()]),
            (9136, vec!["大奥".into()]),
        ]),
        updated: 100,
    };

    let catalog = guide.main_interludes();
    let ids: Vec<u32> = catalog.chapters.iter().map(|c| c.id).collect();
    assert_eq!(ids, vec![8354, 9135, 9145, 9136]);

    let christmas = guide.main_interlude_plan(8354).unwrap();
    let ordered: Vec<u32> = christmas.quests.iter().map(|q| q.quest_id).collect();
    assert_eq!(ordered, vec![835401, 835402]);
    assert_eq!(christmas.quartz_total, 1);
    assert_eq!(christmas.auto_route_mode, MainInterludeRouteMode::GateList);

    let tunguska = guide.main_interlude_plan(9135).unwrap();
    assert_eq!(tunguska.quests.len(), 1);
    assert_eq!(tunguska.quests[0].quest_id, 913501);
    assert_eq!(tunguska.auto_route_mode, MainInterludeRouteMode::SingleMap);

    let sea = guide.main_interlude_plan(9145).unwrap();
    assert_eq!(sea.quests.len(), 1);
    assert_eq!(sea.quests[0].quest_id, 914501);
    assert_eq!(sea.auto_route_mode, MainInterludeRouteMode::ListOnly);

    let ooku = guide.main_interlude_plan(9136).unwrap();
    assert_eq!(ooku.quests.len(), 1);
    assert_eq!(ooku.quests[0].quest_id, 913601);
    assert_eq!(ooku.auto_route_mode, MainInterludeRouteMode::ListOnly);

    assert!(guide.main_interlude_plan(8408).is_err());

    // Chapter aliases allow searching by common player nicknames.
    assert_eq!(guide.search("冥界圣诞", "", None, 0).total, 2);
    assert_eq!(guide.search("虚数大海战", "main", None, 0).total, 1);
    assert_eq!(guide.search("大奥", "main", None, 0).total, 2);
}

#[test]
fn bundled_data_pack_verifies_offline_and_tampered_user_pack_falls_back() {
    let bundled_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/data-pack");
    let (guide, manifest) = pack::verify_and_decode_pack(&bundled_dir)
        .expect("bundled resources/data-pack must verify and decode offline");
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.region, "CN");
    assert!(guide.version >= FORCE_FALSE_FILTERED_GUIDE_VERSION);
    assert!(guide.quests.len() > 10_000, "bundled CN guide should contain full quest catalog");
    assert!(guide.maps.as_ref().is_some_and(|m| m.len() > 100));
    assert!(!guide.chapter_aliases.is_empty());
    // The projected pack does not retain releaseConditions. The 2026.12.20
    // catalog includes historical zero-pod variants for both of these wars.
    // No such clone may still be actionable at publication, even via a saved ID.
    let offers = open_activities(&guide.quests, manifest.built_at);
    for id in (94150811..=94150817).chain(94151211..=94151217) {
        if let Some(row) = guide.quests.iter().find(|q| q.id == id) {
            assert!(row.closed_at > 0 && row.closed_at <= manifest.built_at);
            assert!(activity_by_id(&guide, id, manifest.built_at).is_err());
            assert!(!offers.iter().any(|offer| offer.quest_id == id));
            let successor = find_open_grand_successor(&guide, row, manifest.built_at).unwrap();
            assert_eq!((successor.quest_id, successor.storm_pods), (id + 30, 1));
        }
    }

    let catalog = guide.main_interludes();
    let ids: Vec<u32> = catalog.chapters.iter().map(|c| c.id).collect();
    assert_eq!(ids, vec![8354, 9135, 9189, 9088, 9145, 9136]);

    // Story runs prove a quest cleared by what the game opened after it.
    for (chapter, quest, before) in
        [(8354, 94046902, 94046901), (9135, 94071014, 94071013), (9189, 94141201, 94141200)]
    {
        let plan = guide.main_interlude_plan(chapter).unwrap();
        let ids: Vec<u32> = plan.quests.iter().map(|q| q.quest_id).collect();
        let row = plan.quests.iter().find(|q| q.quest_id == quest).unwrap();
        assert!(row.clear_dependencies.contains(&before), "{chapter}");
        // Prerequisites outside the chapter would never be met inside it.
        assert!(plan.quests.iter().flat_map(|q| &q.clear_dependencies).all(|id| ids.contains(id)));
    }

    // Verify alias search on real bundled data pack.
    assert!(guide.search("冥界圣诞", "", None, 0).total > 0);
    assert!(guide.search("虚数大海战", "", None, 0).total > 0);
    assert!(guide.search("CCC", "", None, 0).total > 0);

    // Tampered user pack must fail SHA-256 verification and fall back cleanly to bundled pack.
    let tmp = tempfile::tempdir().unwrap();
    let user_dir = tmp.path().join("user-pack");
    std::fs::create_dir_all(&user_dir).unwrap();
    std::fs::copy(bundled_dir.join("manifest.json"), user_dir.join("manifest.json")).unwrap();
    std::fs::write(user_dir.join(&manifest.pack_file), b"corrupted-gzip-payload").unwrap();
    assert!(
        pack::verify_and_decode_pack(&user_dir)
            .err()
            .unwrap()
            .contains("SHA-256")
    );

    let (fallback_guide, status) = pack::load_best_local_pack_from_dirs(
        &user_dir,
        std::slice::from_ref(&bundled_dir),
        &tmp.path().join("missing-legacy.json"),
    )
    .expect("should fall back to bundled pack when user pack fails verification");
    assert_eq!(status.origin, pack::DataPackOrigin::Bundled);
    assert_eq!(fallback_guide.quests.len(), guide.quests.len());

    // Verify real bundled battle intel (Atlas CN + JP phase intel) for special & boss quests.
    assert!(manifest.intel_quest_count >= 500, "bundled pack should carry prebuilt battle intel");
    let voevoda = guide
        .quests
        .iter()
        .find(|q| q.id == 94071102)
        .and_then(|q| q.battle_intel.as_ref())
        .expect("Tunguska Voevoda 94071102 should have prebundled battle intel");
    assert_eq!(voevoda.max_break_bars, 3);
    assert!(voevoda.enemy_classes.contains(&"剑".to_string()));
    assert!(voevoda.restrictions.iter().any(|r| r.contains("哈贝特洛特")));
    assert!(!voevoda.special_reasons.is_empty());

    let dubai_boss = guide
        .quests
        .iter()
        .find(|q| q.id == 94141303)
        .and_then(|q| q.battle_intel.as_ref())
        .expect("Dubai 94141303 should have prebundled battle intel");
    assert!(dubai_boss.support_only);
    assert!(dubai_boss.disable_command_spells);
    assert_eq!(dubai_boss.max_break_bars, 2);
    assert!(!dubai_boss.special_reasons.is_empty());

    let ooku_limit = guide
        .quests
        .iter()
        .find(|q| q.id == 94071903)
        .and_then(|q| q.battle_intel.as_ref())
        .expect("Ooku 94071903 should have prebundled battle intel");
    assert!(ooku_limit.restrictions.iter().any(|r| r.contains("3骑")));

    // Newer user pack written via write_verified_pack overrides bundled pack when newer.
    let next_version = guide.version + 1;
    let mut newer_guide = Guide {
        version: next_version,
        maps: None,
        quests: vec![],
        items: BTreeMap::new(),
        chapter_aliases: HashMap::new(),
        updated: manifest.updated_at + 10,
    };
    pack::write_verified_pack(&user_dir, &newer_guide).unwrap();
    let (loaded, status) = pack::load_best_local_pack_from_dirs(
        &user_dir,
        std::slice::from_ref(&bundled_dir),
        &tmp.path().join("missing-legacy.json"),
    )
    .unwrap();
    assert_eq!(status.origin, pack::DataPackOrigin::UserPack);
    assert_eq!(loaded.version, next_version);

    // Older v5 user pack MUST yield to v6 bundled pack even when the v5 user pack
    // has a strictly newer built_at timestamp (upgrade after forceFalse filtering).
    newer_guide.version = FORCE_FALSE_FILTERED_GUIDE_VERSION - 1;
    let mut v5_manifest = pack::write_verified_pack(&user_dir, &newer_guide).unwrap();
    v5_manifest.built_at = manifest.built_at + 86_400;
    crate::storage::write_json_atomic(
        &user_dir.join("manifest.json"),
        &v5_manifest,
        "离线数据包清单",
    )
    .unwrap();
    let (loaded, status) = pack::load_best_local_pack_from_dirs(
        &user_dir,
        std::slice::from_ref(&bundled_dir),
        &tmp.path().join("missing-legacy.json"),
    )
    .unwrap();
    assert_eq!(status.origin, pack::DataPackOrigin::Bundled);
    assert_eq!(loaded.version, guide.version);

    // Remote pack refresh even from default "全部" search (min_version = 1) MUST reject
    // an older v5 remote pack so forceFalse quests cannot be reintroduced via refresh.
    let v5_bytes = std::fs::read(user_dir.join(&v5_manifest.pack_file)).unwrap();
    let remote_v5_err = pack::decode_verified_remote_pack(&v5_manifest, &v5_bytes, 1)
        .err()
        .expect("remote v5 pack must be rejected even when caller passes min_version=1");
    assert!(remote_v5_err.contains("修订号过旧"));

    // Remote v6 pack passes verification even when caller passes min_version = 1.
    let bundled_bytes = std::fs::read(bundled_dir.join(&manifest.pack_file)).unwrap();
    let decoded_v6 = pack::decode_verified_remote_pack(&manifest, &bundled_bytes, 1)
        .expect("remote v6 pack must pass verification");
    assert_eq!(decoded_v6.version, FORCE_FALSE_FILTERED_GUIDE_VERSION);

    // Path traversal or arbitrary packFile names must be rejected by both remote and local decoders.
    for bad_name in [
        "../escape.json.gz",
        "/tmp/escape.json.gz",
        "subdir/cn-v1.json.gz",
        "other.json.gz",
    ] {
        let mut bad_manifest = manifest.clone();
        bad_manifest.pack_file = bad_name.to_string();
        let err = pack::decode_verified_remote_pack(&bad_manifest, &bundled_bytes, 1)
            .err()
            .expect("bad pack_file must be rejected remotely");
        assert!(err.contains("文件名不受允许"), "unexpected error for {bad_name}: {err}");

        let bad_dir = tmp.path().join("bad-pack");
        std::fs::create_dir_all(&bad_dir).unwrap();
        std::fs::write(bad_dir.join("cn-v1.json.gz"), &bundled_bytes).unwrap();
        crate::storage::write_json_atomic(
            &bad_dir.join("manifest.json"),
            &bad_manifest,
            "bad manifest",
        )
        .unwrap();
        let local_err = pack::verify_and_decode_pack(&bad_dir)
            .err()
            .expect("bad pack_file must be rejected locally");
        assert!(local_err.contains("文件名不受允许"), "unexpected local error for {bad_name}: {local_err}");
    }
}

#[test]
fn battle_intel_extractor_and_metadata_preservation_work_end_to_end() {
    let svt_names = HashMap::from([
        (9941370u32, "苏鲁特·芬里厄".to_string()),
        (304700u32, "珀西瓦尔".to_string()),
    ]);
    let cn = vec![serde_json::json!({
        "phase": 1,
        "flags": ["disableCommandSpeel", "disableMasterSkill", "supportOnlyForceBattle"],
        "restrictions": [],
        "hints": [{"message": "\n·优先解除无敌状态。\n"}],
        "stages": []
    })];
    let jp = vec![serde_json::json!({
        "phase": 1,
        "individuality": [{"name": "fieldBurning"}],
        "stages": [{
            "wave": 2,
            "enemies": [
                {
                    "deck": "enemy",
                    "npcId": 94141313,
                    "roleType": "servant",
                    "name": "聖槍の守護騎士",
                    "hp": 77896,
                    "enemyScript": {"shift": [94141314]},
                    "svt": {"id": 304700, "className": "lancer", "traits": [{"name": "genderMale"}]}
                },
                {
                    "deck": "shift",
                    "npcId": 94141314,
                    "hp": 110353,
                    "svt": {"id": 304700, "className": "lancer"}
                }
            ]
        }]
    })];
    let intel = intel::extract_quest_battle_intel(
        "迪拜的白色墙壁与冷漠的黑色比基尼",
        Some(50),
        &cn,
        &jp,
        &svt_names,
    )
    .expect("should extract intel");
    assert!(intel.support_only);
    assert!(intel.disable_command_spells);
    assert_eq!(intel.max_break_bars, 2);
    assert_eq!(intel.bosses[0].name, "珀西瓦尔");
    assert_eq!(intel.bosses[0].hp_bars, vec![77896, 110353]);
    assert!(intel.special_reasons.contains(&"固定助战强敌".to_string()));
    assert_eq!(intel.hints, vec!["·优先解除无敌状态。"]);

    // Verify live refresh preserves bundled battle_intel and chapter_aliases.
    let prev = Guide {
        version: 5,
        maps: None,
        quests: vec![Row {
            clear_dependencies: vec![],
            chapter_id: 9189,
            phase_count: Some(2),
            reward_count: Some(1),
            id: 94141303,
            name: "迪拜的白色墙壁与冷漠的黑色比基尼".into(),
            war: "幸福累计都市 迪拜".into(),
            spot: "酒店".into(),
            kind: "event".into(),
            ap: Some(5),
            storm_pods: 0,
            opened_at: 1,
            closed_at: i64::MAX,
            runs: 0,
            rates: HashMap::new(),
            recommend_lv: Some(50),
            no_battle: false,
            no_continue: false,
            battle_phases: Some(1),
            battle_intel: Some(intel.clone()),
            estimate: None,
        }],
        items: BTreeMap::new(),
        chapter_aliases: HashMap::from([(9189, vec!["迪拜".into()])]),
        updated: 1,
    };
    let mut fresh = Guide {
        version: 4,
        maps: None,
        quests: vec![Row {
            battle_intel: None,
            ..prev.quests[0].clone()
        }],
        items: BTreeMap::new(),
        chapter_aliases: HashMap::new(),
        updated: 2,
    };
    intel::merge_preserved_pack_metadata(&mut fresh, &prev);
    assert_eq!(fresh.version, 5);
    assert_eq!(fresh.quests[0].battle_intel.as_ref(), Some(&intel));
    assert_eq!(fresh.chapter_aliases.get(&9189), Some(&vec!["迪拜".into()]));
}

#[test]
fn join_sources_excludes_force_false_placeholder_quests_and_rollover_message_guides_user() {
    let make_grand = |id: u32, pods: u32, opened: i64, closed: i64, force_false: bool| Quest {
        release_conditions: if force_false {
            vec![
                QuestRelease {
                    kind: "questClear".into(),
                    target_id: 94151200,
                },
                QuestRelease {
                    kind: "forceFalse".into(),
                    target_id: 0,
                },
            ]
        } else {
            vec![QuestRelease {
                kind: "questClear".into(),
                target_id: 94151200,
            }]
        },
        phases: vec![1],
        phases_no_battle: vec![],
        phases_with_enemies: Some(vec![1]),
        recommend_lv: Some(serde_json::json!(100)),
        gifts: vec![],
        flags: vec![],
        after_clear: "repeatLast".into(),
        consume_item: if pods > 0 {
            vec![ConsumedItem {
                item: Item {
                    id: 49,
                    name: "风暴罐".into(),
                },
                amount: pods,
            }]
        } else {
            vec![]
        },
        id,
        name: "冠位钻研战〔魔术师〕 Ⅶ".into(),
        kind: "event".into(),
        consume_type: if pods > 0 { "apAndItem" } else { "ap" }.into(),
        consume: 40,
        opened_at: opened,
        closed_at: closed,
    };
    let war = War {
        id: 8407,
        long_name: "冠位戴冠战\n魔术师".into(),
        maps: vec![SourceMap {
            id: 840701,
            map_image: None,
            map_image_w: 100,
            map_image_h: 100,
        }],
        name: "冠位戴冠战\n魔术师".into(),
        spots: vec![Spot {
            spot_adds: vec![],
            id: 840701,
            map_id: 840701,
            x: 0.0,
            y: 0.0,
            name: String::new(),
            quests: vec![
                // Expired 0-pod launch week quest.
                make_grand(94151207, 0, 100, 200, false),
                // Hidden forceFalse placeholder with overlapping open window.
                make_grand(94151217, 0, 200, 300, true),
                // Real permanent 1-pod quest.
                make_grand(94151247, 1, 200, 2_145_888_000, false),
            ],
        }],
    };
    let guide = join_sources(
        vec![war],
        vec![],
        Domus {
            updated_at: 250,
            new_data: Rates {
                item_ids: vec![],
                quest_ids: vec![],
                runs: vec![],
                sparse_matrix: HashMap::new(),
            },
        },
    )
    .unwrap();
    let ids: Vec<u32> = guide.quests.iter().map(|q| q.id).collect();
    assert_eq!(ids, vec![94151207, 94151247]);
    let map_ids: Vec<u32> = guide.maps.as_ref().unwrap()[0].spots[0]
        .quests
        .iter()
        .map(|q| q.id)
        .collect();
    assert_eq!(map_ids, vec![94151207, 94151247]);

    // Expired launch-week Grand quest explains rollover to the permanent 1-pod successor
    // and exposes structured rollover metadata for Run Settings UI.
    let expired = guide.quests.iter().find(|q| q.id == 94151207).unwrap();
    let rollover = build_grand_rollover(&guide, 94151207, 250)
        .expect("expired launch-week grand quest should resolve permanent successor");
    assert_eq!(rollover.expired_title, "冠位钻研战〔魔术师〕 Ⅶ");
    assert_eq!(rollover.successor.quest_id, 94151247);
    assert_eq!((rollover.successor.ap, rollover.successor.storm_pods), (40, 1));
    assert!(rollover.message.contains("40 AP / 1 风暴罐"));
    let err = validate_activity_quest_window(&guide, expired, 250).unwrap_err();
    assert!(err.contains("40 AP / 1 风暴罐") && err.contains("停止当前任务"));

    // Real permanent quest is valid at now=250 and has no rollover.
    let permanent = guide.quests.iter().find(|q| q.id == 94151247).unwrap();
    assert!(validate_activity_quest_window(&guide, permanent, 250).is_ok());
    assert!(build_grand_rollover(&guide, 94151247, 250).is_none());

    // When no open successor exists, preserve standard ended error and no rollover.
    let solo_guide = Guide {
        quests: vec![expired.clone()],
        ..guide
    };
    assert!(build_grand_rollover(&solo_guide, 94151207, 250).is_none());
    let plain_err = validate_activity_quest_window(&solo_guide, expired, 250).unwrap_err();
    assert!(plain_err.contains("此活动关卡已结束"));
}

#[test]
fn part2_to_oc4_queue_preset_and_queue_plans_cover_all_14_chapters_from_bundled_pack() {
    use flate2::read::GzDecoder;
    use std::io::Read;

    let pack_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources/data-pack/cn-v1.json.gz");
    let raw = std::fs::read(&pack_path).expect("bundled cn-v1.json.gz must exist");
    let mut gz = GzDecoder::new(raw.as_slice());
    let mut json = String::new();
    gz.read_to_string(&mut json).unwrap();
    let guide: Guide = serde_json::from_str(&json).unwrap();

    let mut claimed = std::collections::HashSet::new();
    claimed.insert(93030101);
    let preset = guide.zero_ap_queue_preset(&claimed);
    assert_eq!(preset.preset_id, "part2_to_oc4");
    assert_eq!(preset.chapter_ids.len(), 14);
    assert_eq!(preset.total_quests, 178);
    let all = guide.clear_queue_plans(&preset.chapter_ids).unwrap();
    let mut edges = 0;
    for plan in &all {
        for (i, quest) in plan.quests.iter().enumerate() {
            for dep in &quest.clear_dependencies {
                assert!(plan.quests[..i].iter().any(|q| q.quest_id == *dep));
                edges += 1;
            }
        }
    }
    assert_eq!(edges, 12);
    let atlantis = &all
        .iter()
        .find(|plan| plan.chapter_id == 305)
        .unwrap()
        .quests;
    let hidden = atlantis.iter().find(|q| q.spot == "塔那托斯岛").unwrap();
    let temple = atlantis.iter().find(|q| q.name == "正义神殿").unwrap();
    assert_eq!(hidden.clear_dependencies, vec![temple.quest_id]);
    assert_eq!(preset.chapters.len(), 14);
    assert_eq!(
        preset.chapters.iter().filter(|c| c.group == "part2").count(),
        10
    );
    assert_eq!(
        preset
            .chapters
            .iter()
            .filter(|c| c.group == "ordealCall")
            .count(),
        4
    );

    let presets = guide.free_queue_presets(&claimed);
    let shape: Vec<_> = presets
        .iter()
        .map(|p| (p.preset_id.as_str(), p.chapter_ids.clone(), p.total_quests))
        .collect();
    assert_eq!(shape[0], ("part1", (100..=107).collect(), 94));
    assert_eq!(shape[1], ("part15", (201..=204).collect(), 42));
    assert_eq!(shape[2].0, "part2_to_oc4");
    assert!(presets[0].chapters.iter().all(|c| c.group == "part1"));
    assert!(presets[1].chapters.iter().all(|c| c.group == "part15"));
    assert!(presets[0].label.starts_with("第1部 特异点F → 第七特异点（8 章"));
    // Quests that vanish once cleared are the ones with a single phase.
    let ids: Vec<u32> = guide.free_chapters().chapters.iter().map(|c| c.id).collect();
    let plans = guide.clear_queue_plans(&ids).unwrap();
    let mut once: Vec<u32> = plans
        .iter()
        .flat_map(|p| &p.quests)
        .filter(|q| q.phase_count == Some(1))
        .map(|q| q.quest_id)
        .collect();
    once.sort_unstable();
    assert_eq!(once, crate::commands::automation::cn_chapter_clear::ONE_TIME_QUESTS);
    // Ticking everything makes one queue in story order.
    let ids: Vec<u32> = presets.iter().flat_map(|p| p.chapter_ids.clone()).collect();
    assert_eq!(guide.clear_queue_plans(&ids).unwrap().len(), 26);

    let plans = guide
        .clear_queue_plans(&[301, 301, 307, 405, 999999])
        .unwrap();
    assert_eq!(plans.len(), 3);
    assert_eq!(plans[0].chapter_id, 301);
    assert_eq!(plans[1].chapter_id, 307);
    assert_eq!(plans[2].chapter_id, 405);
    assert!(guide.clear_queue_plans(&[999999]).is_err());
}

#[test]
fn bundled_final_raid_excludes_empty_historical_titles_from_picker_and_lookup() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/data-pack");
    let (mut guide, _) = pack::verify_and_decode_pack(&dir).unwrap();
    let opened = 1798012800;
    let visible = open_activities(&guide.quests, opened);
    assert!(visible
        .iter()
        .filter(|q| q.kind == "raid")
        .all(|q| { !crate::screen::ocr_text::canonical_alnum(&q.title).is_empty() }));
    for id in 4000801..=4000848 {
        let q = activity_by_id(&guide, id, opened).unwrap();
        assert_eq!(
            (q.kind.as_str(), q.war.as_str(), q.ap, q.storm_pods),
            ("raid", "终章", 40, 0)
        );
        assert_eq!(visible.iter().filter(|row| row.quest_id == id).count(), 1);
        assert!(activity_by_id(&guide, id, opened - 1).is_err());
    }
    for id in [94071191, 94071192, 94071194] {
        let row = guide.quests.iter_mut().find(|row| row.id == id).unwrap();
        assert_eq!(row.kind, "raid");
        // Retain the old-pack fixture even if a later catalog restores these names.
        row.name.clear();
        assert!(activity_projection(row).is_none());
        row.name = "　·！？".into();
        assert!(activity_projection(row).is_none());
        assert!(activity_by_id(&guide, id, opened).is_err());
    }
    assert!(!open_activities(&guide.quests, opened)
        .iter()
        .any(|q| matches!(q.quest_id, 94071191 | 94071192 | 94071194)));
}

#[test]
fn raid_picker_keeps_all_open_war_407_tiers_and_legacy_grand() {
    let mut rows = Vec::new();
    for spot in 0..8 {
        for (tier, suffix) in "ζεδγβα".chars().enumerate() {
            rows.push(
                serde_json::from_value::<Row>(serde_json::json!({
                    "chapterId":407, "id":4000801+spot*6+tier, "kind":"raid",
                    "spot":format!("Lostbelt-No.{spot}"), "war":"终章",
                    "name":format!("Ｍ·光谱 追忆战{suffix}"), "ap":40,
                    "recommendLv":([100,100,100,100,110,120][tier]),
                    "openedAt":1798012800, "closedAt":2145888000, "runs":0, "rates":{}
                }))
                .unwrap(),
            );
        }
    }
    assert!(open_activities(&rows, 1798012799).is_empty());
    assert!(open_activities(&rows, 2145888000).is_empty());
    rows.push(Row {
        kind: "grand".into(),
        id: 700,
        storm_pods: 1,
        ..rows[0].clone()
    });
    rows.push(Row {
        ap: None,
        ..rows[0].clone()
    });
    rows.push(Row {
        kind: "main".into(),
        ap: Some(26),
        ..rows[0].clone()
    });
    let open = open_activities(&rows, 1798012800);
    assert_eq!(open.len(), 49);
    for tree in open[..48].chunks_exact(6) {
        assert!(tree
            .iter()
            .all(|q| q.spot == tree[0].spot && q.ap == 40 && q.storm_pods == 0));
        assert_eq!(
            tree.iter()
                .map(|q| q.recommend_lv.as_deref().unwrap())
                .collect::<Vec<_>>(),
            ["100", "100★", "100★★", "100★★★", "110★★★", "120★★★"]
        );
    }
    assert_eq!(open[48].storm_pods, 1);
    let legacy: ActivityQuest = serde_json::from_value(serde_json::json!({
        "questId":700, "kind":"grand", "title":"旧关卡", "war":"戴冠", "ap":40, "stormPods":1
    }))
    .unwrap();
    assert!(legacy.spot.is_empty() && legacy.recommend_lv.is_none());
}

#[test]
fn raid_spot_aliases_are_additive_and_scoped_to_final_raid_navigation() {
    let guide: Guide = serde_json::from_value(serde_json::json!({
        "version":6, "quests":[], "items":{}, "updated":1,
        "chapterAliases":{"40712":["实测甲","Atlas","原名"],"40713":["他树"],"407":["终章"]},
        "maps":[{"war":"终章","width":0,"height":0,"image":null,"spots":[
            {"id":40712,"name":"原名","x":1.0,"y":2.0,"aliases":["Atlas"],
             "quests":[{"id":4000801,"name":"追忆战ζ","kind":"raid"}]},
            {"id":40713,"name":"其他","x":1.0,"y":3.0,
             "quests":[{"id":4000901,"name":"决断战","kind":"main"}]}
        ]}]
    }))
    .unwrap();
    let map = guide.navigation_map(4000801).unwrap();
    assert_eq!(map.spots[0].aliases, ["Atlas", "实测甲"]);
    assert!(map.spots[1].aliases.is_empty());
    assert_eq!(
        guide.map_for_quest(4000801).unwrap().spots[0].aliases,
        ["Atlas"]
    );
    assert!(guide.navigation_map(999).is_none());
}

#[test]
fn raid_entry_cost_rejects_stale_targets_and_preserves_grand_discounts() {
    let raid: ActivityQuest = serde_json::from_value(serde_json::json!({
        "questId":4000801, "title":"追忆战ζ", "war":"终章", "kind":"raid", "ap":40, "stormPods":0
    }))
    .unwrap();
    assert_eq!(raid.clone().with_entry_cost(40, 0).unwrap(), raid);
    for (ap, pods) in [(26, 0), (40, 1), (41, 0)] {
        assert!(raid.clone().with_entry_cost(ap, pods).is_err());
    }
    let grand = ActivityQuest {
        kind: "grand".into(),
        storm_pods: 1,
        ..raid
    };
    assert_eq!(grand.with_entry_cost(20, 0).unwrap().ap, 20);
}

#[test]
fn every_listed_free_quest_can_be_started_and_is_found_by_chapter_place_title_and_id() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/data-pack");
    let (mut guide, manifest) = pack::verify_and_decode_pack(&dir).unwrap();
    let now = manifest.built_at;
    let all = guide.search_free("", now);
    assert!(all.total > 200, "only {} free quests", all.total);
    assert_eq!(all.quests.len(), FREE_QUEST_PAGE);
    let picked = all.quests[0].clone();
    assert_eq!((picked.kind.as_str(), picked.storm_pods), ("free", 0));
    for query in [
        picked.title.clone(),
        picked.spot.clone(),
        picked.war.clone(),
        format!("  {} ", picked.quest_id),
    ] {
        let found = guide.search_free(&query, now);
        assert!(found.quests.contains(&picked), "{query} does not find {picked:?}");
        for quest in &found.quests {
            // What can be picked can be looked up again by the run.
            assert_eq!(&guide.free_quest(quest.quest_id, now).unwrap(), quest);
            assert!(guide.navigation_map(quest.quest_id).is_some());
        }
    }
    let nothing = guide.search_free("没有这样的关卡", now);
    assert_eq!((nothing.total, nothing.pod_quests), (0, 0));
    // 冻土的试炼 takes 40 AP and a storm pod. Its AP alone must never stand for the price.
    let pods = guide.quests.iter().filter(|q| q.kind == "free" && q.storm_pods > 0).count();
    assert!(pods > 0 && all.pod_quests == pods);
    assert!(guide.free_quest(93040101, now).unwrap_err().contains("风暴罐"));
    let found = guide.search_free("93040101", now);
    assert_eq!((found.total, found.pod_quests), (0, 1));
    let other = guide.quests.iter().find(|q| q.kind == "grand").unwrap().id;
    assert!(guide.free_quest(other, now).is_err());
    assert!(guide.free_quest(1, now).is_err());

    let index = guide.quests.iter().position(|q| q.id == picked.quest_id).unwrap();
    let original = guide.quests[index].clone();
    for change in [
        |q: &mut Row| q.ap = None,
        |q: &mut Row| q.no_battle = true,
        |q: &mut Row| q.closed_at = 1,
        |q: &mut Row| q.opened_at = i64::MAX,
        |q: &mut Row| q.spot.clear(),
        |q: &mut Row| q.storm_pods = 1,
    ] {
        guide.quests[index] = original.clone();
        change(&mut guide.quests[index]);
        assert!(guide.free_quest(picked.quest_id, now).is_err());
        assert_eq!(guide.search_free(&picked.quest_id.to_string(), now).total, 0);
    }
    guide.quests[index] = original;
    guide.maps = None;
    assert!(guide.free_quest(picked.quest_id, now).unwrap_err().contains("地图"));
}
