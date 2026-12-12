// Local data ignored: kept in the parent test module to preserve test names and access.

#[test]
#[ignore = "optional local resource timing check; set MASH_PICKER_TEST_ASSETS"]
fn local_resource_data() {
    let root = PathBuf::from(std::env::var("MASH_PICKER_TEST_ASSETS").unwrap());
    let source = Source {
        ces: Some(root.join("ces")),
        icons: Some(root.join("icons/items")),
        summaries: None,
        version: Some(1),
    };
    let mut cache = PickerCache::default();
    let now = 1792497600; // 2026-10-20 12:00 UTC
    let started = std::time::Instant::now();
    let data = cache
        .index(&source, Server::Jp, now)
        .unwrap()
        .picker_data(now, false, None);
    let cold = started.elapsed();
    for id in [1966, 1967, 1968, 1969] {
        assert!(data.recommended_ids.contains(&id));
    }
    for id in [
        99, 100, 108, 1147, 1397, 1514, 1515, 1516, 1841, 2438, 2439, 2440,
    ] {
        assert!(!data.recommended_ids.contains(&id), "expired/fixed CE {id}");
    }
    for id in [330, 2437] {
        assert!(
            data.recommended_ids.contains(&id),
            "permanent percentage CE {id}"
        );
    }
    for (servant_id, ce_id) in [(2, 191), (4, 221), (444, 2401), (453, 2465)] {
        let data =
            cache
                .index(&source, Server::Jp, now)
                .unwrap()
                .picker_data(now, true, Some(servant_id));
        assert_eq!(data.craft_essences.len(), 1, "servant {servant_id}");
        assert_eq!(data.craft_essences[0].id, ce_id);
    }
    let started = std::time::Instant::now();
    for _ in 0..100 {
        cache
            .index(&source, Server::Jp, now)
            .unwrap()
            .picker_data(now, false, None);
    }
    eprintln!(
        "picker cold={cold:?}, 100 warm opens={:?}",
        started.elapsed()
    );
    assert_eq!(cache.loads, 1);
}

#[test]
#[ignore = "optional regenerated QP data check; set MASH_PICKER_TEST_ASSETS"]
fn local_qp_resource_data() {
    let root = PathBuf::from(std::env::var("MASH_PICKER_TEST_ASSETS").unwrap());
    let source = Source {
        ces: Some(root.join("ces")),
        icons: Some(root.join("icons/items")),
        summaries: None,
        version: Some(17),
    };
    let now = 1792497600;
    let mut cache = PickerCache::default();
    for server in [Server::Jp, Server::Cn] {
        let data = cache
            .index(&source, server, now)
            .unwrap()
            .picker_data(now, false, None);
        for id in [80, 988, 1080, 1214, 1314, 1467, 1565, 1828, 1922] {
            assert!(
                data.recommended_ids.contains(&id),
                "QP CE {id}, server {server}"
            );
        }
        for id in [78, 414, 706, 933, 1142, 1335, 1521, 1737, 1960, 2157, 2536] {
            assert!(
                !data.recommended_ids.contains(&id),
                "fixed QP CE {id}, server {server}"
            );
        }
        assert!(!data.recommended_ids.contains(&2512));
        assert!(data.bonus_details[&988]
            .iter()
            .any(|detail| detail.at_mlb && detail.text.contains("15%")));
        let unique: std::collections::HashSet<_> = data.recommended_ids.iter().copied().collect();
        assert_eq!(unique.len(), data.recommended_ids.len());
    }
    assert_eq!(cache.loads, 2);
}

#[test]
#[ignore = "optional v18 real-data presentation check; set MASH_PICKER_TEST_ASSETS"]
fn local_v18_bonus_presentation() {
    let root = PathBuf::from(std::env::var("MASH_PICKER_TEST_ASSETS").unwrap());
    let source = Source {
        ces: Some(root.join("ces")),
        icons: Some(root.join("icons/items")),
        summaries: None,
        version: Some(18),
    };
    let mut cache = PickerCache::default();
    for server in [Server::Jp, Server::Cn] {
        let data = cache
            .index(&source, server, 1792497600)
            .unwrap()
            .picker_data(1792497600, false, None);
        assert!(texts(&data, 1949)
            .iter()
            .any(|s| s.contains("[兽科] 牵绊20%")));
        assert!(texts(&data, 2052)
            .iter()
            .any(|s| s.contains("[秩序]且[善]")));
        assert!(texts(&data, 2437).iter().any(|s| s.contains("[恶]或[星]")));
        let wire = serde_json::to_string(&data.bonus_details).unwrap();
        assert!(!wire.contains("关卡通关时"));
        assert!(
            !wire.contains("条件#"),
            "unmapped active condition in {server}"
        );
        if server == Server::Jp {
            assert!(texts(&data, 2509)
                .iter()
                .any(|s| s.contains("[混沌]且[七骑士]或[所罗门]")));
            for id in [1966, 1967, 1968] {
                assert!(data.bonus_details[&id].iter().any(|d| !d.icons.is_empty()));
            }
        }
        for detail in data.bonus_details.values().flatten() {
            for icon in &detail.icons {
                assert!(Path::new(&icon.path).is_file());
            }
        }
        for (id, expected) in [
            (178, "御主经验10%"),
            (1121, "御主经验5%"),
            (1922, "御主经验2.5%"),
        ] {
            assert!(
                texts(&data, id).contains(&expected),
                "missing master EXP for CE {id} in {server}"
            );
        }
        if server == Server::Jp {
            assert!(texts(&data, 2532).contains(&"御主经验2%"));
        }
        for (id, expected) in [
            (242, "魔术礼装经验10%"),
            (1214, "魔术礼装经验5%"),
            (1828, "魔术礼装经验2.5%"),
        ] {
            assert!(
                texts(&data, id).contains(&expected),
                "missing mystic-code EXP for CE {id} in {server}"
            );
        }
        assert!(texts(&data, 1976).contains(&"[FSN从者] 牵绊10%"));
        assert!(texts(&data, 36).contains(&"友情点数75"));
        assert!(texts(&data, 1855).contains(&"友情点数10"));
        for id in [1949, 2052, 2437, 988, 1966] {
            if data.bonus_details.contains_key(&id) {
                eprintln!("{server} CE {id}: {:?}", texts(&data, id));
            }
        }
    }
}
