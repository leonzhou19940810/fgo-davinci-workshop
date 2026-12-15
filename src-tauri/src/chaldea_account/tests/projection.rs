// Projection: kept in the parent test module to preserve test names and access.

#[test]
fn projects_all_domains_without_secrets_or_instance_coalescing() {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    let mut data = complete();
    data["response"][0]["success"]["cache"]["replaced"]["userGame"][0]["costMax"] = json!("112");
    let account = store
        .import_snapshot(
            &data.to_string(),
            Server::Cn,
            metadata("capture-1", 100),
            &catalog(),
        )
        .unwrap();
    assert_eq!(account.account_id, "90071992547409931");
    assert_eq!(account.master.cost_max, Some(112));
    assert_eq!(account.cards.len(), 6);
    assert_eq!(
        account
            .cards
            .iter()
            .filter(|c| c.kind == CardKind::Servant)
            .count(),
        2
    );
    let card = account
        .cards
        .iter()
        .find(|c| c.instance_id == "900719925474099312345")
        .unwrap();
    assert_eq!(card.skill_levels, [Some(10), Some(9), Some(8)]);
    assert_eq!(
        (card.level, card.np_level, card.ascension, card.locked),
        (Some(109), Some(2), Some(4), Some(true))
    );
    assert!(account
        .cards
        .iter()
        .any(|c| c.instance_id == "9007199254740994"));
    assert_eq!(
        account
            .cards
            .iter()
            .find(|c| c.instance_id == "5")
            .unwrap()
            .kind,
        CardKind::Unknown
    );
    assert!(account
        .cards
        .iter()
        .find(|c| c.instance_id == "5")
        .unwrap()
        .name
        .is_none());
    assert!(
        account
            .cards
            .iter()
            .find(|c| c.instance_id == "99")
            .unwrap()
            .in_storage
    );
    assert_eq!(account.master.friend_code.as_deref(), Some("000012345"));
    assert_eq!(
        (
            account.master.free_stone,
            account.master.paid_stone,
            account.master.stone
        ),
        (Some(12), Some(3), Some(15))
    );
    assert_eq!(account.collections[0].bond_level, Some(10));
    assert_eq!(account.collections[0].bond_limit_extensions, Some(1));
    assert_eq!(account.append_unlocks[0].unlocked_slots, Some(vec![2, 5]));
    assert_eq!(account.append_levels[0].levels, Some(vec![10, 1]));
    assert_eq!(account.coins[0].quantity, Some(120));
    assert_eq!(
        account.grand_servants[0].equipment[0]
            .as_ref()
            .unwrap()
            .svt_id,
        Some(9400010)
    );
    assert_eq!(account.mystic_codes[0].equip_id, 4);
    assert_eq!(account.quests[0].phase, Some(3));
    assert!(account
        .sections
        .iter()
        .all(|s| s.complete && s.present_in_last_sync));
    assert_eq!(account.source.captured_at, 100);
    assert!(account.source.synced_at > 100);
    for content in [
        serde_json::to_string(&account).unwrap(),
        std::fs::read_to_string(root.path().join("chaldea-account.json")).unwrap(),
    ] {
        for secret in [
            "DO-NOT-STORE",
            "PRIVATE-UID",
            "PRIVATE-ACCOUNT",
            "usk",
            "userLogin",
            "appuid",
            "script",
        ] {
            assert!(!content.contains(secret), "unexpected field {secret}");
        }
    }
}

#[test]
fn decode_variants_and_direct_cache_remain_partial() {
    let raw = complete().to_string();
    for (i, raw) in [
        raw.clone(),
        base64::engine::general_purpose::STANDARD.encode(&raw),
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&raw),
    ]
    .into_iter()
    .enumerate()
    {
        let root = tempfile::tempdir().unwrap();
        let parsed = AccountStore::new(root.path().into())
            .import_snapshot(&raw, Server::Cn, metadata(&i.to_string(), 1), &catalog())
            .unwrap();
        assert_eq!(parsed.items.len(), 2);
    }
    let root = tempfile::tempdir().unwrap();
    let direct =
        json!({"cache":{"userGame":[{"userId":123}],"userItem":[{"itemId":6503,"num":7}]}});
    let a = AccountStore::new(root.path().into())
        .import_snapshot(
            &direct.to_string(),
            Server::Cn,
            metadata("direct", 1),
            &catalog(),
        )
        .unwrap();
    assert!(
        !a.sections
            .iter()
            .find(|s| s.name == "userItem")
            .unwrap()
            .complete
    );
    assert_eq!(a.items[0].quantity, Some(7));
    assert!(a.master.level.is_none());
}

#[test]
fn incomplete_new_rows_and_append_mismatch_do_not_fabricate_level_or_ownership() {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    store
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("one", 100),
            &catalog(),
        )
        .unwrap();
    let next = store
        .import_snapshot(
            &update("userSvt", json!([{"id":111,"lv":100}])),
            Server::Cn,
            metadata("two", 200),
            &catalog(),
        )
        .unwrap();
    assert_eq!(next.cards.len(), 6);
    assert!(!next.warnings.is_empty());
    let next=store.import_snapshot(&update("userSvtAppendPassiveSkillLv",json!([{"userSvtId":"900719925474099312345","appendPassiveSkillNums":[2,5],"appendPassiveSkillLvs":[10]}])),Server::Cn,metadata("three",300),&catalog()).unwrap();
    assert_eq!(next.append_levels[0].levels, Some(vec![10, 1]));
}
