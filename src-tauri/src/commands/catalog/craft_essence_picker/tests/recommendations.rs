// Recommendations: kept in the parent test module to preserve test names and access.

#[test]
fn orders_active_events_then_common_ces_then_descending_mlb_bond_percent() {
    let (_temp, source) = fixture();
    for id in [80, 330, 910, 988] {
        let kind = if [330, 910].contains(&id) {
            "bondBonuses"
        } else {
            "qpBonuses"
        };
        let mut extra = json!({});
        extra[kind] = json!([{"limitBreak":4,"values":[{"percent":10}]}]);
        if [80, 988].contains(&id) {
            extra["eventBonuses"] = json!([{
                "eventId":if id == 80 { 2 } else { 3 },
                "type":"dropCount","limitBreak":4,"flat":2
            }]);
        }
        write_ce(&source, id, extra);
    }
    for (id, percent) in [(9020, 5), (9021, 20), (9022, 20), (9026, 3)] {
        write_ce(
            &source,
            id,
            json!({"bondBonuses":[
                {"values":[{"percent":50}]},
                {"limitBreak":4,"values":[{"percent":percent}]}
            ]}),
        );
    }
    write_ce(
        &source,
        9023,
        json!({"qpBonuses":[
            {"limitBreak":4,"values":[{"percent":100}]}
        ]}),
    );
    write_ce(
        &source,
        9024,
        json!({"bondBonuses":[
            {"limitBreak":4,"values":[{"percent":0}],"supportValues":[{"percent":15}]}
        ]}),
    );
    write_ce(
        &source,
        9025,
        json!({"bondBonuses":[
            {"limitBreak":4,"values":[{"percent":4},{"percent":25}]}
        ]}),
    );
    let mut cache = PickerCache::default();
    let data = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(
        data.recommended_ids,
        vec![80, 9001, 9002, 910, 330, 988, 9025, 9021, 9022, 9024, 9003, 9020, 9026, 9023]
    );
    let wire = serde_json::to_string(&data.bonus_details).unwrap();
    assert!(!wire.contains("满破"));
    assert!(!wire.contains("bondPercent"));
    assert!(!wire.contains("bond_percent"));
    // Warm indexes reclassify common CEs when one event ends and another starts.
    let data = cache
        .index(&source, Server::Jp, 110)
        .unwrap()
        .picker_data(110, false, None);
    assert_eq!(
        data.recommended_ids,
        vec![988, 9001, 910, 330, 80, 9025, 9021, 9022, 9024, 9003, 9020, 9026, 9023]
    );
    assert_eq!(cache.loads, 1);
}

#[test]
fn keeps_only_current_and_future_events_and_prunes_without_io() {
    let (_temp, source) = fixture();
    let mut cache = PickerCache::default();
    let index = cache.index(&source, Server::Jp, 100).unwrap();
    assert_eq!(index.events.len(), 2);
    assert!(!index.events.contains_key(&1));
    assert!(index
        .bonuses
        .values()
        .all(|bonus| bonus.events.iter().all(|(id, _)| *id != 1)));
    let data = index.picker_data(100, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9003]);
    assert_eq!(texts(&data, 9001), vec!["+2", "牵绊5%"]);
    // If any subsequent open reads JSON again, these requests must fail.
    fs::remove_dir_all(source.ces.as_ref().unwrap()).unwrap();
    fs::remove_dir_all(source.summaries.as_ref().unwrap()).unwrap();
    let future = cache
        .index(&source, Server::Jp, 110)
        .unwrap()
        .picker_data(110, false, None);
    assert_eq!(future.recommended_ids, vec![9001, 9003]);
    assert_eq!(texts(&future, 9001), vec!["+1", "牵绊5%"]);
    let expired = cache.index(&source, Server::Jp, 120).unwrap();
    assert!(expired.events.is_empty());
    assert!(expired
        .bonuses
        .values()
        .all(|bonus| bonus.events.is_empty()));
    assert_eq!(
        expired.picker_data(120, false, None).recommended_ids,
        vec![9003, 9001]
    );
    assert_eq!(cache.loads, 1);
}

#[test]
fn bond_recommendations_require_positive_percent_and_an_active_event_when_limited() {
    let (_temp, source) = fixture();
    write_ce(
        &source,
        9010,
        json!({"bondBonuses":[{
            "detail":"牵绊 +50", "values":[{"percent":null,"flat":50}],
            "supportValues":[{"percent":null,"flat":50}]
        }]}),
    );
    write_ce(
        &source,
        9011,
        json!({"bondBonuses":[{
            "detail":"过期活动牵绊 +100%", "values":[{"percent":100,"conditions":{"EventId":1}}]
        }]}),
    );
    write_ce(
        &source,
        9012,
        json!({"bondBonuses":[{
            "detail":"未来活动牵绊 +20%", "values":[{"percent":20,"conditions":{"EventId":3}}]
        }]}),
    );
    write_ce(
        &source,
        9013,
        json!({"bondBonuses":[{
            "detail":"助战牵绊 +15%", "values":[{"percent":0}], "supportValues":[{"percent":15}]
        }]}),
    );
    write_ce(
        &source,
        9014,
        json!({"bondBonuses":[{
            "detail":"当前活动牵绊 +30%", "limitBreak":4, "values":[{"percent":30,"conditions":{"EventId":2}}]
        }]}),
    );
    write_ce(
        &source,
        9015,
        json!({"bondBonuses":[{"detail":"牵绊 +20%"}]}),
    );
    write_ce(
        &source,
        9016,
        json!({"bondBonuses":[{
            "detail":"负向牵绊", "values":[{"percent":-10}]
        }]}),
    );

    let mut cache = PickerCache::default();
    let index = cache.index(&source, Server::Jp, 100).unwrap();
    let data = index.picker_data(100, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9014, 9013, 9003]);
    for id in [9010, 9011, 9015, 9016] {
        assert!(!data.recommended_ids.contains(&id));
        assert!(!index.bonuses.contains_key(&id));
        // The new rules affect recommendation, not manual selection.
        assert!(data.craft_essences.iter().any(|ce| ce.id == id));
    }
    assert!(texts(&data, 9014).contains(&"牵绊30%"));
    // Activity boundaries must apply to bond bonuses on the cached path too.
    fs::remove_dir_all(source.ces.as_ref().unwrap()).unwrap();
    fs::remove_dir_all(source.summaries.as_ref().unwrap()).unwrap();
    let data = cache
        .index(&source, Server::Jp, 110)
        .unwrap()
        .picker_data(110, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9012, 9013, 9003]);
    assert!(!data.bonus_details.contains_key(&9014));
    let index = cache.index(&source, Server::Jp, 120).unwrap();
    assert!(!index.bonuses.contains_key(&9012));
    assert!(!index.bonuses.contains_key(&9014));
    assert_eq!(
        index.picker_data(120, false, None).recommended_ids,
        vec![9013, 9003, 9001]
    );
    assert_eq!(cache.loads, 1);
}

#[test]
fn recommends_percentage_qp_with_mlb_and_support_details_and_no_duplicates() {
    let (_temp, source) = fixture();
    write_ce(
        &source,
        9020,
        json!({"qpBonuses":[
            {"detail":"QP 获取提升1%（助战3%）", "values":[{"percent":1}], "supportValues":[{"percent":3}]},
            {"detail":"QP 获取提升5%（助战15%）", "limitBreak":4, "values":[{"percent":5}], "supportValues":[{"percent":15}]}
        ]}),
    );
    write_ce(
        &source,
        9021,
        json!({
            "bondBonuses":[{"detail":"牵绊及QP获取提升5%", "values":[{"percent":5}]}],
            "qpBonuses":[{"detail":"牵绊及QP获取提升5%", "values":[{"percent":5}]}]
        }),
    );
    write_ce(
        &source,
        9022,
        json!({"qpBonuses":[
            {"detail":"QP +2025", "values":[{"percent":null,"flat":2025}]},
            {"detail":"QP +0%", "values":[{"percent":0}]}
        ]}),
    );
    write_ce(
        &source,
        9023,
        json!({"qpBonuses":[
            {"detail":"已结束活动QP +50%", "values":[{"percent":50,"conditions":{"EventId":1}}]}
        ]}),
    );
    write_ce(
        &source,
        9024,
        json!({"qpBonuses":[
            {"detail":"未来活动QP +50%", "values":[{"percent":50,"conditions":{"EventId":3}}]}
        ]}),
    );
    let mut cache = PickerCache::default();
    let data = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9003, 9021, 9020]);
    assert_eq!(texts(&data, 9020), vec!["量子5%/助战量子15%"]);
    assert_eq!(texts(&data, 9021), vec!["牵绊5%", "量子5%"]);
    let data = cache
        .index(&source, Server::Jp, 110)
        .unwrap()
        .picker_data(110, false, None);
    assert!(data.recommended_ids.contains(&9024));
    let data = cache
        .index(&source, Server::Jp, 120)
        .unwrap()
        .picker_data(120, false, None);
    assert!(!data.recommended_ids.contains(&9024));
    assert_eq!(cache.loads, 1);
}

#[test]
fn separates_servers_and_does_not_fall_back_to_jp_effects() {
    let (_temp, source) = fixture();
    write_region(
        &source,
        9001,
        Server::Cn,
        json!({
            "eventBonuses":[{"eventId":4,"type":"dropCount","flat":1,"limitBreak":4,
            "group":{"icon":"https://static.atlasacademy.io/CN/Items/3.png"}}]
        }),
    );
    let mut cache = PickerCache::default();
    let cn = cache
        .index(&source, Server::Cn, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(cn.recommended_ids, vec![9001]);
    assert_eq!(texts(&cn, 9001), vec!["+1"]);
    assert!(cache
        .index(&source, Server::Cn, 100)
        .unwrap()
        .picker_data(100, true, Some(2))
        .craft_essences
        .is_empty());
    assert_eq!(
        cache
            .index(&source, Server::Jp, 100)
            .unwrap()
            .picker_data(100, false, None)
            .recommended_ids
            .len(),
        3
    );
    assert_eq!(cache.loads, 2);
}
