use super::*;
use crate::chaldea_account::{AccountCatalog, AccountStore, ImportMetadata};
use serde_json::{json, Value};

const ORT: u32 = 4000100;
const MUSASHI: u32 = 101700;
const ERESHKIGAL: u32 = 303200;
const MURAMASA: u32 = 104900;
const VRITRA: u32 = 304600;
const LOW: u32 = 100200;

/// Noon in Beijing on a day of 2026, or of another year.
fn at(year: i32, month: u32, day: u32) -> u64 {
    let day = chrono::NaiveDate::from_ymd_opt(year, month, day).unwrap();
    day.and_hms_opt(4, 0, 0).unwrap().and_utc().timestamp() as u64
}
fn servants() -> HashMap<u32, ServantFact> {
    let five = [ORT, MUSASHI, ERESHKIGAL, MURAMASA, VRITRA, 2801200];
    let mut facts: HashMap<_, _> = five
        .into_iter()
        .map(|id| (id, ServantFact { name: format!("从者{id}"), rarity: 5 }))
        .collect();
    facts.insert(LOW, ServantFact { name: "三星".into(), rarity: 3 });
    facts
}
fn gachas() -> HashMap<u32, GachaFact> {
    let fact = |kind, featured: &[u32]| GachaFact { kind, featured: featured.to_vec() };
    [
        (5001, fact(GachaKind::Stone, &[ORT, LOW])),
        (5002, fact(GachaKind::Stone, &[MUSASHI])),
        (5003, fact(GachaKind::Stone, &[ORT, MUSASHI])),
        (9001, fact(GachaKind::Paid, &[MURAMASA, MUSASHI])),
        (9002, fact(GachaKind::Paid, &[ERESHKIGAL, ORT])),
        (300, fact(GachaKind::FriendPoint, &[])),
    ]
    .into()
}
fn body(tables: Value) -> String {
    let mut replaced = json!({"userGame":[{"userId":1,"name":"测试","lv":190,"createdAt":at(2016, 11, 28)}]});
    replaced.as_object_mut().unwrap().extend(tables.as_object().unwrap().clone());
    json!({"cache":{"replaced":replaced}}).to_string()
}
fn sync(store: &AccountStore, id: &str, seconds: u64, tables: Value) {
    let metadata = ImportMetadata { capture_id: id.into(), captured_at: seconds * 1000 };
    store
        .import_snapshot(&body(tables), Server::Cn, metadata, &AccountCatalog::default())
        .unwrap();
}
fn store() -> (tempfile::TempDir, AccountStore) {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    (root, store)
}
fn review(store: &AccountStore) -> YearReview {
    let records = store.year_records(Server::Cn).unwrap().unwrap();
    compute(Server::Cn, &records, &gachas(), &servants())
}
fn collected(svt_id: u32, copies: u64) -> Value {
    json!({"svtId":svt_id,"status":2,"totalGetNum":copies,"friendshipRank":10})
}

#[test]
fn a_copy_fused_into_an_old_servant_is_still_counted() {
    let (_root, store) = store();
    let (pull, bag, other_bag) = (at(2026, 1, 7), at(2026, 12, 2), at(2026, 7, 29));
    sync(&store, "a", at(2026, 12, 28), json!({
        "userGacha":[
            {"gachaId":1,"num":244363,"createdAt":at(2016, 11, 28)},
            {"gachaId":300,"num":40,"createdAt":pull},
            {"gachaId":5002,"num":341,"createdAt":pull},
            {"gachaId":5001,"num":100,"createdAt":at(2025, 7, 1)},
            {"gachaId":9001,"num":11,"createdAt":bag},
            {"gachaId":9002,"num":11,"createdAt":other_bag}
        ],
        "userGachaPickupCollateral":[
            {"gachaPickupCollateralGroupId":7,"getNum":3,"createdAt":pull + 1},
            {"gachaPickupCollateralGroupId":8,"getNum":2,"createdAt":at(2025, 7, 1)}
        ],
        "userSvt":[
            {"id":1,"svtId":MUSASHI,"lv":120,"treasureDeviceLv1":5,"createdAt":at(2018, 2, 16)},
            {"id":2,"svtId":VRITRA,"lv":1,"treasureDeviceLv1":2,"createdAt":at(2026, 7, 29)},
            {"id":3,"svtId":2801200,"lv":1,"createdAt":at(2026, 12, 12)}
        ],
        "userSvtCollection":[
            collected(MUSASHI, 5),
            collected(MURAMASA, 4),
            collected(ERESHKIGAL, 5),
            collected(VRITRA, 2),
            collected(2801200, 1),
            collected(LOW, 90)
        ],
        // Muramasa's coins moved with the bag; Ereshkigal's have moved since.
        "userSvtCoin":[
            {"svtId":MURAMASA,"num":1,"updatedAt":bag},
            {"svtId":ERESHKIGAL,"num":1,"updatedAt":at(2026, 12, 27)},
            {"svtId":VRITRA,"num":1,"createdAt":at(2026, 7, 29),"updatedAt":at(2026, 7, 30)},
            // Coins from bond alone do not make a servant held since 2018 new.
            {"svtId":MUSASHI,"num":1,"createdAt":at(2026, 2, 1),"updatedAt":at(2026, 2, 1)}
        ],
        "userQuest":[]
    }));
    let review = review(&store);
    assert_eq!(review.year, 2026);
    // Musashi 3 on her banner, two bags, Vritra twice off-banner; Solomon is given.
    assert_eq!(review.five_stars, 7);
    assert_eq!(review.pulls, 341 + 11 + 11);
    assert_eq!(review.life_pulls, 341 + 100 + 22);
    assert_eq!(review.life_five_stars, 5 + 4 + 5 + 2);
    assert_eq!(review.luck, luck(7, 363, 2));
    assert_eq!(review.banners.len(), 1);
    assert_eq!((review.banners[0].pulls, review.banners[0].got), (341, 3));
    assert_eq!(review.roster.owned, 6);
    assert_eq!((review.roster.level120, review.roster.bond10), (1, 6));
}

#[test]
fn a_new_card_that_a_banner_explains_is_counted_once() {
    let (_root, store) = store();
    let pull = at(2026, 7, 29);
    sync(&store, "a", at(2026, 12, 28), json!({
        "userGacha":[
            {"gachaId":5001,"num":479,"createdAt":pull},
            {"gachaId":5003,"num":50,"createdAt":at(2026, 9, 1)}
        ],
        "userGachaPickupCollateral":[
            {"gachaPickupCollateralGroupId":1,"getNum":5,"createdAt":pull},
            // Two servants share this banner, so the copy has no name of its own.
            {"gachaPickupCollateralGroupId":2,"getNum":1,"createdAt":at(2026, 9, 1)}
        ],
        "userSvt":[{"id":1,"svtId":ORT,"lv":1,"createdAt":pull}],
        "userSvtCollection":[collected(ORT, 6)],
        "userSvtCoin":[{"svtId":ORT,"num":180,"createdAt":pull,"updatedAt":pull}],
        "userQuest":[]
    }));
    assert_eq!(review(&store).five_stars, 6);
}

/// A banner opened days ago may still be missing from the public list.
#[test]
fn a_banner_the_public_list_lacks_still_counts_its_copies() {
    let tables = |pulled: bool| {
        let pull = at(2026, 12, 29);
        let mut tables = json!({
            "userGacha":[{"gachaId":5001,"num":100,"createdAt":at(2026, 7, 1)}],
            "userGachaPickupCollateral":[],
            "userSvt":[],
            "userSvtCollection":[collected(MUSASHI, 5)],
            "userSvtCoin":[{"svtId":MUSASHI,"num":1,"createdAt":at(2018, 2, 16),"updatedAt":at(2018, 2, 16)}],
            "userQuest":[]
        });
        if pulled {
            let mut add = |table: &str, row| tables[table].as_array_mut().unwrap().push(row);
            add("userGacha", json!({"gachaId":5999,"num":180,"createdAt":pull}));
            add("userGachaPickupCollateral", json!({"gachaPickupCollateralGroupId":9,"getNum":2,"createdAt":pull}));
            add("userSvt", json!({"id":9,"svtId":VRITRA,"lv":1,"treasureDeviceLv1":2,"createdAt":pull}));
            add("userSvtCollection", collected(VRITRA, 2));
            add("userSvtCoin", json!({"svtId":VRITRA,"num":1,"createdAt":pull,"updatedAt":pull}));
        }
        tables
    };
    let evening = at(2026, 12, 29) + 3600;
    let (_root, synced_before) = store();
    sync(&synced_before, "a", at(2026, 12, 28), tables(false));
    sync(&synced_before, "b", evening, tables(true));
    let (_root, first_sync) = store();
    sync(&first_sync, "b", evening, tables(true));
    for store in [synced_before, first_sync] {
        let unlisted = review(&store);
        assert_eq!((unlisted.pulls, unlisted.five_stars), (280, 2));
        assert_eq!(unlisted.banners.len(), 1);
        let mut listed = gachas();
        listed.insert(5999, GachaFact { kind: GachaKind::Stone, featured: vec![VRITRA] });
        let records = store.year_records(Server::Cn).unwrap().unwrap();
        let listed = compute(Server::Cn, &records, &listed, &servants());
        assert_eq!((listed.pulls, listed.five_stars), (280, 2));
        let new = &listed.banners[0];
        assert_eq!((new.svt_id, new.pulls, new.got), (VRITRA, 180, 2));
    }
}

/// One sync of an account that already held Muramasa: his copies, the pulls and
/// the rate-up count of one banner first pulled in December, and one duel stage.
fn month(copies: u64, pulls: u64, got: u64, duels: u64) -> Value {
    let first = at(2026, 12, 20);
    json!({
        "userGacha":[{"gachaId":5002,"num":pulls,"createdAt":first}],
        "userGachaPickupCollateral":[
            {"gachaPickupCollateralGroupId":1,"getNum":got,"createdAt":first}
        ],
        "userSvtCollection":[collected(MURAMASA, copies), collected(MUSASHI, 4 + got)],
        "userQuest":[{"questId":94145407,"clearNum":duels},{"questId":94145437,"clearNum":duels}]
    })
}

#[test]
fn copies_after_the_first_sync_are_counted_from_the_totals() {
    let (_root, store) = store();
    sync(&store, "a", at(2026, 12, 21), month(4, 10, 1, 100));
    let first = review(&store);
    assert_eq!((first.five_stars, first.grand_total), (1, 100));
    assert!(first.quests_lifetime);
    // Off-banner and fused: no card, no counter, only the running total moved.
    sync(&store, "b", at(2026, 12, 25), month(5, 10, 1, 101));
    // The same servant from the banner and from elsewhere are two copies.
    let mut later = month(5, 30, 2, 101);
    later["userSvtCollection"][1]["totalGetNum"] = json!(7);
    sync(&store, "c", at(2026, 12, 28), later);
    assert_eq!(review(&store).five_stars, 4);
}

#[test]
fn a_new_year_counts_only_what_came_after_the_last_sync_of_the_old() {
    let (_root, store) = store();
    sync(&store, "a", at(2026, 12, 21), month(4, 10, 1, 100));
    sync(&store, "b", at(2026, 12, 28), month(5, 10, 1, 100));
    // January tells the year up to its last sync, whatever came since.
    sync(&store, "c", at(2027, 1, 5), month(6, 30, 2, 102));
    let january = review(&store);
    assert_eq!((january.year, january.years), (2026, 10));
    assert_eq!((january.pulls, january.five_stars), (10, 2));
    assert_eq!((january.banners[0].pulls, january.banners[0].got), (10, 1));
    assert_eq!((january.grand_total, january.life_pulls), (100, 30));
    sync(&store, "d", at(2027, 3, 1), month(6, 35, 2, 110));
    let march = review(&store);
    assert_eq!((march.year, march.pulls, march.five_stars), (2027, 25, 2));
    assert_eq!((march.banners[0].pulls, march.banners[0].got), (25, 1));
    assert_eq!((march.grand_total, march.quests_lifetime), (10, false));
}

#[test]
fn a_long_gap_before_new_year_is_not_pushed_into_the_new_one() {
    let (_root, store) = store();
    sync(&store, "a", at(2026, 6, 1), month(4, 0, 0, 100));
    sync(&store, "b", at(2027, 3, 1), month(9, 30, 0, 300));
    let review = review(&store);
    assert_eq!((review.pulls, review.five_stars), (0, 0));
    assert!(review.quests_lifetime);
}

#[test]
fn an_old_banner_pulled_after_the_first_sync_of_a_year_counts_from_there() {
    let (_root, store) = store();
    sync(&store, "a", at(2027, 3, 1), month(4, 10, 1, 100));
    assert_eq!((review(&store).pulls, review(&store).five_stars), (0, 0));
    sync(&store, "b", at(2027, 5, 1), month(4, 30, 2, 100));
    let review = review(&store);
    assert_eq!((review.pulls, review.five_stars), (20, 1));
    assert_eq!((review.banners[0].pulls, review.banners[0].got), (20, 1));
}

#[test]
fn a_january_copy_stays_out_of_last_year_after_a_long_gap() {
    let (_root, store) = store();
    sync(&store, "a", at(2026, 11, 1), month(4, 10, 0, 100));
    sync(&store, "b", at(2027, 1, 3), month(4, 10, 0, 100));
    sync(&store, "c", at(2027, 1, 20), month(5, 10, 0, 100));
    let january = review(&store);
    assert_eq!((january.year, january.five_stars), (2026, 0));
    sync(&store, "d", at(2027, 2, 1), month(5, 10, 0, 100));
    let february = review(&store);
    assert_eq!((february.year, february.five_stars), (2027, 1));
}

#[test]
fn a_partial_sync_does_not_make_old_counts_look_recent() {
    let (_root, store) = store();
    sync(&store, "a", at(2026, 6, 1), month(4, 10, 0, 100));
    sync(&store, "b", at(2026, 12, 28), json!({"userItem":[]}));
    sync(&store, "c", at(2027, 3, 1), month(9, 80, 0, 300));
    let review = review(&store);
    assert_eq!((review.pulls, review.five_stars), (0, 0));
    assert!(review.quests_lifetime);
}

#[test]
fn a_copy_seen_at_the_first_sync_survives_its_fusion() {
    let (_root, store) = store();
    let coin = json!([{"svtId":MURAMASA,"num":1,"createdAt":at(2020, 1, 1),"updatedAt":at(2026, 5, 1)}]);
    let mut held = month(4, 10, 0, 1);
    held["userSvtCoin"] = coin.clone();
    held["userSvt"] = json!([
        {"id":1,"svtId":MURAMASA,"lv":90,"createdAt":at(2020, 1, 1)},
        {"id":2,"svtId":MURAMASA,"lv":1,"createdAt":at(2026, 5, 1)}
    ]);
    sync(&store, "a", at(2026, 12, 21), held.clone());
    assert_eq!(review(&store).five_stars, 1);
    held["userSvt"].as_array_mut().unwrap().pop();
    sync(&store, "b", at(2026, 12, 28), held);
    assert_eq!(review(&store).five_stars, 1);
}

#[test]
fn an_absurd_count_neither_overflows_nor_exhausts_memory() {
    let (_root, store) = store();
    let huge = u64::MAX;
    let pull = at(2026, 5, 1);
    sync(&store, "a", at(2026, 12, 28), json!({
        "userGacha":[{"gachaId":5003,"num":huge,"createdAt":pull},{"gachaId":5002,"num":huge,"createdAt":huge}],
        "userGachaPickupCollateral":[{"gachaPickupCollateralGroupId":1,"getNum":huge,"createdAt":pull}],
        "userSvtCollection":[collected(ORT, huge), collected(MUSASHI, huge)],
        "userSvtCoin":[{"svtId":ORT,"num":1,"createdAt":pull,"updatedAt":huge}],
        "userQuest":[{"questId":94145407,"clearNum":huge},{"questId":4000801,"clearNum":huge},{"questId":4000802,"clearNum":huge}]
    }));
    assert_eq!(review(&store).pulls, huge);
}

#[test]
fn a_first_sync_in_january_does_not_credit_last_year_with_new_copies() {
    let (_root, store) = store();
    let first = at(2026, 12, 20);
    sync(&store, "a", at(2027, 1, 5), json!({
        "userGacha":[{"gachaId":5001,"num":70,"createdAt":at(2027, 1, 2)}],
        "userSvt":[{"id":1,"svtId":VRITRA,"lv":1,"createdAt":first}],
        "userSvtCollection":[collected(VRITRA, 2)],
        "userSvtCoin":[{"svtId":VRITRA,"num":1,"createdAt":first,"updatedAt":first}],
        "userQuest":[]
    }));
    let review = review(&store);
    assert_eq!((review.year, review.pulls, review.five_stars), (2026, 0, 1));
}

#[test]
fn a_record_removed_and_restored_in_one_response_is_not_new() {
    let (_root, store) = store();
    sync(&store, "a", at(2026, 12, 21), month(4, 10, 0, 1));
    let whole: Value = serde_json::from_str(&body(month(4, 10, 0, 1))).unwrap();
    let both = json!({"cache":{
        "deleted":{"userSvtCollection":[{"svtId":MURAMASA}]},
        "replaced":whole["cache"]["replaced"]
    }});
    let metadata = ImportMetadata { capture_id: "b".into(), captured_at: at(2026, 12, 22) * 1000 };
    store
        .import_snapshot(&both.to_string(), Server::Cn, metadata, &AccountCatalog::default())
        .unwrap();
    assert_eq!(review(&store).five_stars, 0);
}

#[test]
fn unnamed_copies_are_paired_with_new_cards_in_any_order() {
    let spare: BTreeMap<u32, u64> = [(ORT, 1), (MUSASHI, 1)].into();
    let any = vec![];
    let narrow = vec![ORT, VRITRA];
    assert_eq!(explained(&[any.clone(), narrow.clone()], &spare), 2);
    assert_eq!(explained(&[narrow.clone(), any], &spare), 2);
    assert_eq!(explained(&[narrow.clone(), narrow], &spare), 1);
    assert_eq!(explained(&[vec![VRITRA]], &spare), 0);
}

#[test]
fn an_older_save_takes_the_new_tables_from_the_same_capture() {
    let (root, store) = store();
    let tables = json!({
        "userGacha":[{"gachaId":5002,"num":10,"createdAt":at(2026, 3, 1)}],
        "userQuest":[{"questId":1,"clearNum":1}]
    });
    sync(&store, "a", at(2026, 12, 28), tables.clone());
    let file = root.path().join("chaldea-account.json");
    let mut old: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    old["tables"].as_object_mut().unwrap().remove("userGacha");
    old.as_object_mut().unwrap().remove("yearMarks");
    std::fs::write(&file, serde_json::to_vec(&old).unwrap()).unwrap();
    assert!(store.year_records(Server::Cn).unwrap().is_none());
    sync(&store, "a", at(2026, 12, 28), tables);
    assert_eq!(review(&store).pulls, 10);
    assert!(store.year_records(Server::Jp).unwrap().is_none());
}

#[test]
fn grand_duels_count_a_stage_once_and_pillars_add_up() {
    let (_root, store) = store();
    sync(&store, "a", at(2026, 12, 28), json!({
        "userGacha":[],
        "userQuest":[
            {"questId":94145407,"clearNum":289},{"questId":94145437,"clearNum":289},
            {"questId":94145401,"clearNum":1},{"questId":94145431,"clearNum":1},
            {"questId":4000806,"clearNum":215},{"questId":4000805,"clearNum":2},
            {"questId":4000848,"clearNum":300}
        ],
        "userSvtGrand":[{"grandGraphId":10001,"userSvtId":1,"svtId":MUSASHI}]
    }));
    let review = review(&store);
    assert_eq!((review.grand.len(), review.grand_total), (9, 290));
    assert_eq!((review.grand[0].count, review.grand[0].svt_id), (290, Some(MUSASHI)));
    assert_eq!(review.pillar_total, 517);
    let first = &review.pillars[0];
    assert_eq!((first.name.as_str(), first.count), ("Ｍ·光谱", 300));
    assert_eq!(review.pillars.len(), 2);
    assert!(review.luck.is_none());
}

#[test]
fn luck_leaves_the_guaranteed_copy_out_on_both_sides() {
    let grade = |five, pulls, paid| luck(five, pulls, paid).map(|luck| (luck.rate, luck.grade));
    assert_eq!(grade(30, 3242, 5), Some((0.77, "酋长")));
    assert_eq!(grade(243, 23507, 26), Some((0.92, "非酋")));
    assert_eq!(grade(100, 10000, 0), Some((1.0, "略非")));
    assert_eq!(grade(105, 10000, 0), Some((1.05, "中庸")));
    assert_eq!(grade(115, 10000, 0), Some((1.15, "欧皇")));
    assert_eq!(grade(125, 10000, 0), Some((1.25, "冠位欧皇")));
    assert_eq!(grade(1, 11, 11), None);
    assert_eq!(grade(0, 0, 0), None);
}

#[test]
fn the_day_follows_the_server_clock() {
    // 2026-12-31 15:30 UTC: still the old year in China, already the new one in Japan.
    let seconds = at(2026, 12, 31) + 11 * 3600 + 1800;
    assert_eq!(server_date(Server::Cn, seconds).year, 2026);
    assert_eq!(server_date(Server::Jp, seconds).year, 2027);
}
