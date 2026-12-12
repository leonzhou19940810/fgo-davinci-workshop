// Resources: kept in the parent test module to preserve test names and access.

#[test]
fn resource_counts_are_profile_scoped_and_never_expose_wrong_server_balances() {
    use super::resources::{ResourceQuantities, ResourceSnapshotStatus};
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    let empty = store.resource_counts(Server::Cn).unwrap();
    assert_eq!(empty.status, ResourceSnapshotStatus::NotSynced);
    assert_eq!(empty.counts, ResourceQuantities::default());
    assert_eq!(empty.captured_at, None);

    store
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("counts-test", 100),
            &catalog(),
        )
        .unwrap();
    let view = store.resource_counts(Server::Cn).unwrap();
    assert_eq!(view.status, ResourceSnapshotStatus::Available);
    assert_eq!(view.counts.silver, Some(0));
    assert_eq!(view.counts.gold, None);
    assert_eq!(view.counts.saint_quartz, Some(15));
    assert_eq!(view.captured_at, Some(100));
    assert_eq!(view.items_captured_at, Some(100));

    let wrong = store.resource_counts(Server::Jp).unwrap();
    assert_eq!(wrong.status, ResourceSnapshotStatus::ServerMismatch);
    assert_eq!(wrong.counts, ResourceQuantities::default());
    assert_eq!(wrong.captured_at, None);
    assert_eq!(wrong.items_captured_at, None);
}

#[test]
fn resource_counts_keep_previous_items_timestamp_after_partial_sync() {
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
    store
        .import_snapshot(
            &update("userQuest", json!([])),
            Server::Cn,
            metadata("later", 200),
            &catalog(),
        )
        .unwrap();
    let view = store.resource_counts(Server::Cn).unwrap();
    assert_eq!(view.captured_at, Some(200));
    assert_eq!(view.items_captured_at, Some(100));
    assert_eq!(view.counts.silver, Some(0));
}

#[test]
fn resource_counts_do_not_turn_a_missing_item_table_into_zero() {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    let raw = json!({"cache":{"replaced":{"userGame":[{"userId":"123456","stone":0,"mana":0}]}}});
    store
        .import_snapshot(
            &raw.to_string(),
            Server::Cn,
            metadata("partial", 100),
            &catalog(),
        )
        .unwrap();
    let view = store.resource_counts(Server::Cn).unwrap();
    assert_eq!(view.counts.gold, None);
    assert_eq!(view.counts.storm_pods, None);
    assert_eq!(view.items_captured_at, None);
    assert_eq!(view.counts.saint_quartz, Some(0));
    assert_eq!(view.counts.mana_prisms, Some(0));
}

#[test]
fn resource_counts_do_not_reuse_conflicting_quartz_after_partial_currency_sync() {
    for update_fields in [json!({"stone":20}), json!({"freeStone":17,"chargeStone":3})] {
        let root = tempfile::tempdir().unwrap();
        let store = AccountStore::new(root.path().into());
        store
            .import_snapshot(
                &complete().to_string(),
                Server::Cn,
                metadata("before", 100),
                &catalog(),
            )
            .unwrap();
        let mut row = update_fields;
        row["userId"] = "90071992547409931".into();
        let partial = json!({"cache":{"updated":{"userGame":[row]}}});
        store
            .import_snapshot(
                &partial.to_string(),
                Server::Cn,
                metadata("partial-currency", 200),
                &catalog(),
            )
            .unwrap();
        assert_eq!(
            store
                .resource_counts(Server::Cn)
                .unwrap()
                .counts
                .saint_quartz,
            None
        );

        let reconciled = json!({"cache":{"updated":{"userGame":[{"userId":"90071992547409931","stone":20,"freeStone":17,"chargeStone":3}]}}});
        store
            .import_snapshot(
                &reconciled.to_string(),
                Server::Cn,
                metadata("consistent-currency", 300),
                &catalog(),
            )
            .unwrap();
        assert_eq!(
            store
                .resource_counts(Server::Cn)
                .unwrap()
                .counts
                .saint_quartz,
            Some(20)
        );
    }
}
