// Bonuses: kept in the parent test module to preserve test names and access.

#[test]
fn displays_mlb_and_constant_bonuses_without_changing_recommendations() {
    let (_temp, source) = fixture();
    let mut cache = PickerCache::default();
    let data = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9003]);
    assert_eq!(texts(&data, 9001), vec!["+2", "牵绊5%"]);
    assert_eq!(texts(&data, 9002), vec!["攻击威力 +100%"]);
    assert_eq!(texts(&data, 9003), vec!["牵绊8%"]);
    assert!(data
        .bonus_details
        .values()
        .flatten()
        .all(|detail| detail.at_mlb));
    let wire = serde_json::to_string(&data.bonus_details).unwrap();
    assert!(!wire.contains("limitBreak"));
    assert!(!wire.contains("limit_break"));
}

#[test]
fn campaign_servant_equip_bonus_is_hidden_from_recommendations_but_remains_selectable() {
    let (_temp, source) = fixture();
    write_ce(
        &source,
        2512,
        json!({
            "flag":"svtEquipCampaign",
            "flags":["svtEquipCampaign"],
            "bondBonuses":[{"detail":"牵绊 +2%", "values":[{"percent":2}]}],
            "qpBonuses":[{"detail":"量子 +2%", "values":[{"percent":2}]}]
        }),
    );

    let mut cache = PickerCache::default();
    let data = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);

    assert!(!data.recommended_ids.contains(&2512));
    assert!(data.craft_essences.iter().any(|ce| ce.id == 2512));
    assert!(texts(&data, 2512).contains(&"牵绊2%"));
    assert!(texts(&data, 2512).contains(&"量子2%"));
}

#[test]
fn master_exp_details_use_mlb_or_constant_values_without_changing_recommendations() {
    let (_temp, source) = fixture();
    write_ce(
        &source,
        9030,
        json!({
            "bondBonuses":[{"limitBreak":4,"values":[{"percent":8}]}],
            "masterExpBonuses":[
                {"functionId":90,"limitBreak":0,"values":[{"percent":2}]},
                {"functionId":90,"limitBreak":4,"values":[{"percent":10}]}
            ]
        }),
    );
    write_ce(
        &source,
        9031,
        json!({"masterExpBonuses":[
            {"functionId":90,"limitBreak":0,"values":[{"flat":50}]}
        ]}),
    );
    write_ce(
        &source,
        9032,
        json!({"masterExpBonuses":[
            {"limitBreak":4,"values":[{"percent":0},{"percent":-5},{"flat":0}]}
        ]}),
    );
    for (id, event_id) in [(9033, 2), (9034, 3)] {
        write_ce(
            &source,
            id,
            json!({"masterExpBonuses":[
                {"limitBreak":4,"values":[{"percent":5,"conditions":{"EventId":event_id}}]}
            ]}),
        );
    }
    write_ce(
        &source,
        9035,
        json!({"masterExpBonuses":[
            {"limitBreak":0,"values":[{"flat":50}]},
            {"limitBreak":4,"values":[{"flat":100}]}
        ]}),
    );
    let mut cache = PickerCache::default();
    let data = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9003, 9030]);
    assert_eq!(texts(&data, 9030), vec!["牵绊8%", "御主经验10%"]);
    assert_eq!(texts(&data, 9031), vec!["御主经验50"]);
    assert!(!data.bonus_details.contains_key(&9032));
    assert_eq!(texts(&data, 9033), vec!["御主经验5%"]);
    assert!(!data.bonus_details.contains_key(&9034));
    assert_eq!(texts(&data, 9035), vec!["御主经验100"]);
    let data = cache
        .index(&source, Server::Jp, 110)
        .unwrap()
        .picker_data(110, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9003, 9030]);
    assert!(!data.bonus_details.contains_key(&9033));
    assert_eq!(texts(&data, 9034), vec!["御主经验5%"]);
    assert_eq!(texts(&data, 9031), vec!["御主经验50"]);
    let data = cache
        .index(&source, Server::Cn, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert!(!data.bonus_details.contains_key(&9030));
    assert!(!data.bonus_details.contains_key(&9031));
}

#[test]
fn mystic_code_exp_details_keep_master_exp_and_recommendation_order() {
    let (_temp, source) = fixture();
    write_ce(
        &source,
        9040,
        json!({
            "bondBonuses":[{"limitBreak":4,"values":[{"percent":8}]}],
            "masterExpBonuses":[{"functionId":90,"limitBreak":0,"values":[{"percent":2}]}],
            "mysticCodeExpBonuses":[
                {"functionId":96,"limitBreak":0,"values":[{"percent":1}]},
                {"functionId":96,"limitBreak":4,"values":[{"percent":5}]}
            ]
        }),
    );
    write_ce(
        &source,
        9041,
        json!({"mysticCodeExpBonuses":[
            {"limitBreak":0,"values":[{"flat":50}]}
        ]}),
    );
    write_ce(
        &source,
        9042,
        json!({"mysticCodeExpBonuses":[
            {"limitBreak":4,"values":[{"percent":10,"conditions":{"EventId":2}}]}
        ]}),
    );
    let mut cache = PickerCache::default();
    let data = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9003, 9040]);
    assert_eq!(
        texts(&data, 9040),
        vec!["牵绊8%", "御主经验2%", "魔术礼装经验5%"]
    );
    assert_eq!(texts(&data, 9041), vec!["魔术礼装经验50"]);
    assert_eq!(texts(&data, 9042), vec!["魔术礼装经验10%"]);
    let data = cache
        .index(&source, Server::Jp, 110)
        .unwrap()
        .picker_data(110, false, None);
    assert_eq!(data.recommended_ids, vec![9001, 9003, 9040]);
    assert!(!data.bonus_details.contains_key(&9042));
    let data = cache
        .index(&source, Server::Cn, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert!(!data.bonus_details.contains_key(&9040));
    assert!(!data.bonus_details.contains_key(&9041));
}

#[test]
fn shows_constant_fsn_bond_and_friend_points_with_stacking_without_promoting_friend_points() {
    let (_temp, source) = fixture();
    write_ce(
        &source,
        1976,
        json!({"bondBonuses":[{
            "functionId":21315,"limitBreak":0,"values":[{"percent":10}],
            "conditions":{"function":{"functvals":[{"id":2883}]}}
        }]}),
    );
    write_ce(
        &source,
        36,
        json!({"friendPointBonuses":[
            {"functionId":93,"functionType":"friendPointUp","limitBreak":0,"values":[{"flat":75}]},
            {"functionId":5607,"functionType":"friendPointUpDuplicate","limitBreak":0,"values":[{"flat":5}]},
            {"functionId":5607,"functionType":"friendPointUpDuplicate","limitBreak":4,"values":[{"flat":25}],"supportValues":[{"flat":30}]}
        ]}),
    );
    write_ce(
        &source,
        9050,
        json!({"friendPointBonuses":[{
            "functionType":"friendPointUpDuplicate","limitBreak":0,
            "values":[{"flat":10,"conditions":{"EventId":2}}]
        }]}),
    );
    let mut cache = PickerCache::default();
    let data = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(texts(&data, 1976), vec!["[FSN从者] 牵绊10%"]);
    assert_eq!(data.recommended_ids, vec![9001, 9002, 9003, 1976]);
    assert_eq!(
        texts(&data, 36),
        vec!["友情点数75", "友情点数25/助战友情点数30"]
    );
    assert_eq!(texts(&data, 9050), vec!["友情点数10"]);
    let data = cache
        .index(&source, Server::Jp, 110)
        .unwrap()
        .picker_data(110, false, None);
    assert!(!data.bonus_details.contains_key(&9050));
    assert!(!data.recommended_ids.contains(&36));
    assert_eq!(texts(&data, 1976), vec!["[FSN从者] 牵绊10%"]);
    let data = cache
        .index(&source, Server::Cn, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert!(!data.bonus_details.contains_key(&1976));
    assert!(!data.bonus_details.contains_key(&36));
}

#[test]
fn fsn_omagatoki_series_is_last_even_with_an_active_event_bonus() {
    let (_temp, source) = fixture();
    for id in 1973..=1979 {
        let mut extra = json!({"bondBonuses":[{
            "functionId":21315,"limitBreak":0,"values":[{"percent":10}],
            "conditions":{"function":{"functvals":[{"id":2883}]}}
        }]});
        if id == 1976 {
            extra["eventBonuses"] =
                json!([{"eventId":2,"type":"damage","limitBreak":4,"percent":100}]);
        }
        write_ce(&source, id, extra);
    }
    write_ce(
        &source,
        910,
        json!({"bondBonuses":[{"limitBreak":4,"values":[{"percent":5}]}]}),
    );
    write_ce(
        &source,
        9050,
        json!({"bondBonuses":[{"limitBreak":4,"values":[{"percent":1}]}]}),
    );
    write_ce(
        &source,
        9051,
        json!({"qpBonuses":[{"limitBreak":4,"values":[{"percent":10}]}]}),
    );
    let mut cache = PickerCache::default();
    let data = cache
        .index(&source, Server::Jp, 100)
        .unwrap()
        .picker_data(100, false, None);
    assert_eq!(
        data.recommended_ids,
        vec![9001, 9002, 910, 9003, 9050, 9051, 1973, 1974, 1975, 1976, 1977, 1978, 1979]
    );
    assert!(texts(&data, 1976).contains(&"[FSN从者] 牵绊10%"));
    let data = cache
        .index(&source, Server::Jp, 120)
        .unwrap()
        .picker_data(120, false, None);
    assert_eq!(
        data.recommended_ids,
        vec![910, 9003, 9001, 9050, 9051, 1973, 1974, 1975, 1976, 1977, 1978, 1979]
    );
}
