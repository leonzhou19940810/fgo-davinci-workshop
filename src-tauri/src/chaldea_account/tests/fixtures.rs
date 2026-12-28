// Fixtures: kept in the parent test module to preserve test names and access.

fn metadata(id: &str, time: u64) -> ImportMetadata {
    ImportMetadata {
        capture_id: id.into(),
        captured_at: time,
    }
}
fn catalog() -> AccountCatalog {
    AccountCatalog {
        cards: [
            (
                100100,
                CardCatalogEntry {
                    kind: CardKind::Servant,
                    name: "测试从者".into(),
                    collection_no: Some(1),
                },
            ),
            (
                9400010,
                CardCatalogEntry {
                    kind: CardKind::CraftEssence,
                    name: "测试概念礼装".into(),
                    collection_no: Some(10),
                },
            ),
            (
                9707100,
                CardCatalogEntry {
                    kind: CardKind::Ember,
                    name: "测试种火".into(),
                    collection_no: None,
                },
            ),
        ]
        .into_iter()
        .collect(),
        items: [(6503, "测试素材".into())].into_iter().collect(),
    }
}
fn complete() -> Value {
    json!({"response":[{"success":{"cache":{"replaced":{
    "userGame":[{"userId":"90071992547409931","name":"合成测试御主","lv":"150","qp":"12000000","freeStone":12,"chargeStone":3,"stone":15,"friendCode":"000012345","usk":"DO-NOT-STORE","appuid":"PRIVATE-UID","appname":"PRIVATE-ACCOUNT"}],
    "userSvt":[
        {"id":"900719925474099312345","svtId":"100100","lv":109,"skillLv1":10,"skillLv2":9,"skillLv3":8,"treasureDeviceLv1":2,"limitCount":4,"status":17,"adjustHp":100},
        {"id":9007199254740994u64,"svtId":100100,"lv":1,"isLock":"0"},
        {"id":3,"svtId":9400010,"lv":80,"limitCount":4},
        {"id":4,"svtId":9707100,"lv":1},
        {"id":5,"svtId":999999,"lv":1}
    ],
    "userSvtStorage":[{"id":"99","svtId":9400010,"lv":1}],
    "userSvtCollection":[{"svtId":100100,"friendship":2300000,"friendshipRank":10,"friendshipExceedCount":1,"maxLv":109,"getNum":2}],
    "userSvtAppendPassiveSkill":[{"svtId":100100,"unlockNums":[2,5]}],
    "userSvtAppendPassiveSkillLv":[{"userSvtId":"900719925474099312345","appendPassiveSkillNums":[2,5],"appendPassiveSkillLvs":[10,1]}],
    "userSvtCoin":[{"svtId":100100,"num":"120"}],
    "userSvtGrand":[{"grandGraphId":7,"userSvtId":"900719925474099312345","svtId":100100,"lv":100,"skillLv1":10,"treasureDeviceLv":2,"equipTarget1":{"userSvtId":"3","svtId":9400010,"lv":80,"limitCount":4,"secret":"DO-NOT-STORE"},"equipTarget2":null,"grandSvt":1,"script":{"secret":"DO-NOT-STORE"}}],
    "userItem":[{"itemId":6503,"num":"145"},{"itemId":101,"num":0}],
    "userEquip":[{"id":20,"equipId":4,"lv":10,"exp":123}],
    "userQuest":[{"questId":93040401,"questPhase":3,"clearNum":1,"challengeNum":3,"status":3}],
    "userGacha":[{"gachaId":"5003387","num":"479","createdAt":"1785296276"}],
    "userGachaPickupCollateral":[{"gachaPickupCollateralGroupId":"942","getNum":"6","createdAt":"1785296276"}],
    "userLogin":[{"userId":"90071992547409931","totalLoginCount":"3218","token":"DO-NOT-STORE"}]
},"userLogin":[{"token":"DO-NOT-STORE"}]}}}]})
}
fn update(table: &str, rows: Value) -> String {
    json!({"cache":{"updated":{"userGame":[{"userId":"90071992547409931"}],table:rows}}})
        .to_string()
}
