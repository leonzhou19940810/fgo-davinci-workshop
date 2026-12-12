// Merge: kept in the parent test module to preserve test names and access.

#[test]
fn updates_delete_only_explicit_rows_and_missing_sections_keep_last_snapshot() {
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
    let raw = json!({"cache":{"updated":{"userGame":[{"userId":"90071992547409931","qp":100}],"userSvt":[{"id":"900719925474099312345","lv":110,"skillLv2":10}],"userItem":[{"itemId":6503,"num":0}]},"deleted":{"userSvt":[{"id":4}],"userItem":[{"itemId":101}]}}});
    let next = store
        .import_snapshot(
            &raw.to_string(),
            Server::Cn,
            metadata("two", 200),
            &catalog(),
        )
        .unwrap();
    assert_eq!(next.cards.len(), 5);
    let card = next
        .cards
        .iter()
        .find(|c| c.instance_id == "900719925474099312345")
        .unwrap();
    assert_eq!(card.level, Some(110));
    assert_eq!(card.skill_levels, [Some(10), Some(10), Some(8)]);
    assert_eq!(next.items.len(), 1);
    assert_eq!(next.items[0].quantity, Some(0));
    assert_eq!(next.master.level, Some(150));
    assert_eq!(next.master.qp, Some(100));
    let preserved = next
        .sections
        .iter()
        .find(|s| s.name == "userSvtCollection")
        .unwrap();
    assert!(!preserved.present_in_last_sync);
    assert!(preserved.complete);
    assert_eq!(preserved.captured_at, Some(100));
    assert_eq!(next.collections[0].bond_level, Some(10));
}

#[test]
fn replaced_empty_table_is_evidence_for_empty_but_missing_or_invalid_is_not() {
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
    let bad = json!({"cache":{"replaced":{"userGame":[{"userId":"90071992547409931"}],"userItem":[{"itemId":6503,"num":"garbled"}],"userSvtCoin":null}}});
    let partial = store
        .import_snapshot(
            &bad.to_string(),
            Server::Cn,
            metadata("partial", 200),
            &catalog(),
        )
        .unwrap();
    assert_eq!(
        partial
            .items
            .iter()
            .find(|i| i.item_id == 6503)
            .unwrap()
            .quantity,
        Some(145)
    );
    assert_eq!(partial.coins[0].quantity, Some(120));
    assert_eq!(partial.warnings.len(), 2);
    assert!(
        !partial
            .sections
            .iter()
            .find(|s| s.name == "userItem")
            .unwrap()
            .present_in_last_sync
    );
    let clear =
        json!({"cache":{"replaced":{"userGame":[{"userId":"90071992547409931"}],"userItem":[]}}});
    let empty = store
        .import_snapshot(
            &clear.to_string(),
            Server::Cn,
            metadata("clear", 300),
            &catalog(),
        )
        .unwrap();
    assert!(empty.items.is_empty());
    assert_eq!(empty.cards.len(), 6);
}

#[test]
fn malformed_half_or_wrong_account_cannot_destroy_saved_data() {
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
    let path = root.path().join("chaldea-account.json");
    let original = std::fs::read(&path).unwrap();
    for raw in ["{\"response\": [", "{}", "{\"cache\":{\"updated\":{\"userItem\":[{\"itemId\":6503,\"num\":0}]}}}", "{\"cache\":{\"replaced\":{\"userGame\":[{\"userId\":999}]}}}", "{\"cache\":{\"updated\":{\"userGame\":[{\"userId\":\"90071992547409931\"}],\"userItem\":[{\"userId\":999,\"itemId\":6503,\"num\":0}]}}}"] {
        assert!(store.import_snapshot(raw,Server::Cn,metadata("bad",200),&catalog()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(),original);
    }
    assert!(store
        .import_snapshot(
            &complete().to_string(),
            Server::Jp,
            metadata("other-server", 200),
            &catalog()
        )
        .is_err());
    assert!(store
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("old", 99),
            &catalog()
        )
        .is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn storage_move_applies_deletion_and_insert_in_same_transaction() {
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
    let raw = json!({"cache":{"updated":{"userGame":[{"userId":"90071992547409931"}],"userSvtStorage":[{"id":3,"svtId":9400010,"lv":80}]},"deleted":{"userSvt":[{"id":3}]}}});
    let next = store
        .import_snapshot(
            &raw.to_string(),
            Server::Cn,
            metadata("two", 200),
            &catalog(),
        )
        .unwrap();
    assert_eq!(next.cards.len(), 6);
    assert!(
        next.cards
            .iter()
            .find(|c| c.instance_id == "3")
            .unwrap()
            .in_storage
    );
}

#[test]
fn cn_success_with_empty_failure_and_root_sibling_cache_imports_all_domains() {
    // Real envelope shape, entirely synthetic account rows and identifiers.
    // CN keeps business cache beside response, rather than under success.
    for empty_failure in [json!({}), json!([])] {
        let root = tempfile::tempdir().unwrap();
        let store = AccountStore::new(root.path().into());
        let mut cache = complete()["response"][0]["success"]["cache"].clone();
        cache["updated"] = json!({"userSvtGrand": [{
            "grandGraphId": 7, "userSvtId": "900719925474099312345", "svtId":100100,
            "lv":99
        }]});
        let response = json!({
            "response": [{
                "resCode":"00", "fail":empty_failure,
                "success":{"freeShopIds":[],"addFriendPoint":0},
                "nid":"synthetic-id", "usk":"DO-NOT-STORE"
            }],
            "cache":cache, "sign":"DO-NOT-STORE"
        });
        let saved = store
            .import_snapshot(
                &response.to_string(),
                Server::Cn,
                metadata("cn-root-cache", 100),
                &catalog(),
            )
            .unwrap();
        assert_eq!(saved.account_id, "90071992547409931");
        assert_eq!(saved.cards.len(), 6);
        assert_eq!(saved.items.len(), 2);
        assert_eq!(saved.grand_servants[0].level, Some(100));
        assert_eq!(saved.sections.len(), 11);
        assert!(saved.sections.iter().all(|section| section.complete));
        assert!(saved.warnings.is_empty());
        let reopened = AccountStore::new(root.path().into())
            .snapshot()
            .unwrap()
            .unwrap();
        assert_eq!(reopened.revision, saved.revision);
        assert_eq!(reopened.cards[0].instance_id, saved.cards[0].instance_id);
        assert!(
            !std::fs::read_to_string(root.path().join("chaldea-account.json"))
                .unwrap()
                .contains("DO-NOT-STORE")
        );
    }
}

#[test]
fn nonempty_failure_and_success_false_reject_even_with_valid_root_cache() {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    store
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("initial", 100),
            &catalog(),
        )
        .unwrap();
    let path = root.path().join("chaldea-account.json");
    let previous = std::fs::read(&path).unwrap();
    let mut envelopes = vec![json!({"success":false,"fail":{}})];
    for field in ["fail", "failure", "error"] {
        for value in [json!({"message":"private-error"}), json!(["private-error"])] {
            envelopes.push(json!({"success":{}, field:value}));
        }
    }
    for envelope in envelopes {
        let response = json!({
            "response":[envelope],
            "cache":complete()["response"][0]["success"]["cache"].clone()
        });
        let error = store
            .import_snapshot(
                &response.to_string(),
                Server::Cn,
                metadata("failed", 200),
                &catalog(),
            )
            .unwrap_err();
        assert_eq!(error, "登录响应报告失败；未更新本地资料");
        assert!(!error.contains("private-error"));
        assert_eq!(std::fs::read(&path).unwrap(), previous);
    }
}

#[test]
fn failure_envelopes_cannot_import_embedded_cache_and_full_replace_wins() {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    let initial = store
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("one", 100),
            &catalog(),
        )
        .unwrap();
    let mut failure = complete();
    failure["response"][0]["fail"] = json!({"message":"private-error"});
    let error = store
        .import_snapshot(
            &failure.to_string(),
            Server::Cn,
            metadata("bad", 200),
            &catalog(),
        )
        .unwrap_err();
    assert!(!error.contains("private-error"));
    assert_eq!(
        store.snapshot().unwrap().unwrap().revision,
        initial.revision
    );
    let raw = json!({"cache":{"replaced":{"userGame":[{"userId":"90071992547409931"}],"userItem":[{"itemId":6503,"num":30}]},"updated":{"userItem":[{"itemId":6503,"num":20}]},"deleted":{"userItem":[{"itemId":6503}]}}});
    let next = store
        .import_snapshot(
            &raw.to_string(),
            Server::Cn,
            metadata("two", 200),
            &catalog(),
        )
        .unwrap();
    assert_eq!(next.items.len(), 1);
    assert_eq!(next.items[0].quantity, Some(30));
}

#[test]
fn missing_full_count_preserves_table_and_zero_grand_equipment_does_not_erase_grand() {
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
    let raw = json!({"cache":{"replaced":{"userGame":[{"userId":"90071992547409931"}],"userItem":[{"itemId":6503}]},"updated":{"userSvtGrand":[{"grandGraphId":7,"equipTarget2":{"userSvtId":0,"svtId":0,"lv":0}}]}}});
    let next = store
        .import_snapshot(
            &raw.to_string(),
            Server::Cn,
            metadata("two", 200),
            &catalog(),
        )
        .unwrap();
    assert_eq!(next.items.len(), 2);
    assert_eq!(next.grand_servants.len(), 1);
    assert!(next.grand_servants[0].equipment[1]
        .as_ref()
        .unwrap()
        .instance_id
        .is_none());
}
