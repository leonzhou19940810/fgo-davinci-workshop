//! Verified CN tenth-anniversary releases missing from v24. Only project
//! existing summary rows, never manufacture a card or load JP detail files.
use super::{Bonus, RegionBonuses, RewardBonusConditions, RewardBonusValue};
use crate::Server;
use std::collections::HashMap;

// collectionNo, Atlas ID, CN name
const EXTREME: [(u32, u32, &str); 21] = [
    (2512, 9311310, "英灵极点：芦屋道满"),
    (2513, 9311320, "英灵极点：阿尔托莉雅·潘德拉贡"),
    (2514, 9311330, "英灵极点：燕青"),
    (2515, 9311340, "英灵极点：俄里翁"),
    (2516, 9311350, "英灵极点：迦摩"),
    (2517, 9311360, "英灵极点：吉尔伽美什"),
    (2518, 9311370, "英灵极点：坂田金时"),
    (2519, 9311380, "英灵极点：齐格鲁德"),
    (2520, 9311390, "英灵极点：贞德"),
    (2521, 9311400, "英灵极点：斯卡哈·斯卡蒂"),
    (2522, 9311410, "英灵极点：太空伊什塔尔"),
    (2523, 9311420, "英灵极点：巴御前"),
    (2524, 9311430, "英灵极点：尼莫"),
    (2525, 9311440, "英灵极点：ＢＢ"),
    (2526, 9311450, "英灵极点：玛修·基列莱特"),
    (2527, 9311460, "英灵极点：梅柳齐娜"),
    (2528, 9311470, "英灵极点：摩根"),
    (2529, 9311480, "英灵极点：暗之高扬斯卡娅"),
    (2530, 9311490, "英灵极点：莱昂纳多·达·芬奇"),
    (2531, 9311500, "英灵极点：阿瓦隆女士"),
    (2532, 9311510, "英灵极点：罗穆路斯·奎里努斯"),
];

// These four permanent functions were verified in the CN release. Never
// project another server's event conditions or ownership into this region.
fn cn_rewards(collection_no: u32) -> RegionBonuses {
    let reward = |function_id| {
        let mut conditions = RewardBonusConditions::default();
        if function_id == 5136 {
            conditions.extra.insert("Individuality".into(), 0.into());
        }
        Bonus {
            skill_id: 995094 + (collection_no - 2512),
            function_id,
            limit_break: 0,
            values: vec![RewardBonusValue {
                percent: Some(2.0),
                conditions,
                ..Default::default()
            }],
            ..Default::default()
        }
    };
    RegionBonuses {
        bond_bonuses: vec![reward(5136)],
        qp_bonuses: vec![reward(98)],
        master_exp_bonuses: vec![reward(90)],
        mystic_code_exp_bonuses: vec![reward(96)],
        ..Default::default()
    }
}

pub(in crate::commands::catalog) fn supplement(
    collection_no: u32,
    atlas_id: u64,
    name_cn: &mut Option<String>,
    regions: Option<&mut HashMap<Server, Option<RegionBonuses>>>,
) -> bool {
    let Some(&(_, _, name)) = EXTREME
        .iter()
        .find(|&&(no, atlas, _)| no == collection_no && u64::from(atlas) == atlas_id)
    else {
        return false;
    };
    if name_cn.as_deref().is_none_or(|s| s.trim().is_empty()) {
        *name_cn = Some(name.to_owned());
    }
    if let Some(regions) = regions {
        regions
            .entry(Server::Cn)
            .or_default()
            .get_or_insert_with(|| cn_rewards(collection_no));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::catalog::{
        account_catalog, autofill::planner_catalog, craft_essences_for_server, invalidate_catalogs,
        summaries::catalog_summaries,
    };
    use serde_json::json;
    use std::{fs, sync::Arc};

    #[test]
    fn cn_extreme_requires_matching_atlas_and_collection_even_without_jp_data() {
        let mut regions = HashMap::new();
        let mut name = None;
        for (no, id) in [(2512, 9311320), (2513, 9311310), (2512, 0), (2533, 9311520)] {
            assert!(!supplement(no, id, &mut name, Some(&mut regions)));
            assert!(name.is_none() && regions.is_empty());
        }
        assert!(supplement(2512, 9311310, &mut name, Some(&mut regions)));
        assert_eq!(name.as_deref(), Some("英灵极点：芦屋道满"));
        assert!(regions[&Server::Cn].is_some());
    }

    #[test]
    fn cn_extreme_catalogs_fill_only_missing_fields_and_evict_per_server() {
        // Each catalog cache is process-wide. Scope the synthetic asset root
        // to a single child test so parallel tests keep their real fixtures.
        const CHILD: &str = "MASH_CN_EXTREME_TEST";
        if std::env::var_os(CHILD).is_none() {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("catalogs");
            fs::create_dir(&root).unwrap();
            fs::write(root.join("servants.json"), "[]").unwrap();
            fs::write(root.join("events.json"), r#"{"events":[]}"#).unwrap();
            fs::write(root.join("event_items.json"), r#"{"items":[]}"#).unwrap();
            let mut rows: Vec<_> = (2512..=2532)
                .map(|no| {
                    let mut row = json!({
                        "collectionNo": no, "id": 9311310 + (no - 2512) * 10,
                        "name": "JP", "rarity": 4, "cost": 9,
                        "regions": {"JP": {
                            "bondBonuses": [{"functionId":90,"values":[{"percent":99}]}],
                            "bondEquipOwner": 123, "valentineEquipOwner": 456,
                            "eventBonuses": [{"eventId":987}], "events":[987]
                        }}
                    });
                    if no % 2 == 0 {
                        row["regions"]["CN"] = json!(null);
                        row["name_cn"] = json!("  ");
                    }
                    row
                })
                .collect();
            rows.push(json!({"collectionNo":2533,"id":9311520,"rarity":4,"name":"other","regions":{"JP":{}}}));
            for version in ["24", "25"] {
                if version == "25" {
                    rows[0]["name_cn"] = json!("官方名称");
                    rows[0]["regions"]["CN"] =
                        json!({"bondBonuses":[{"functionId":90,"values":[{"percent":5}]}]});
                    rows[1]["name_cn"] = json!("仅有名称");
                    rows[2]["regions"]["CN"] = json!({});
                }
                fs::write(
                    root.join("craft_essences.json"),
                    serde_json::to_vec(&rows).unwrap(),
                )
                .unwrap();
                let child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", std::thread::current().name().unwrap()])
                    .env("MASH_TEST_ASSET_ROOT", temp.path())
                    .env(CHILD, version)
                    .output()
                    .unwrap();
                let output = String::from_utf8_lossy(&child.stdout);
                assert!(
                    child.status.success() && output.contains("1 passed"),
                    "{output}\n{}",
                    String::from_utf8_lossy(&child.stderr)
                );
            }
            return;
        }
        let summary = catalog_summaries().unwrap();
        let planner = planner_catalog().unwrap();
        let account = account_catalog(Server::Cn).unwrap();
        let jp = craft_essences_for_server(Server::Jp).unwrap();
        let cn = craft_essences_for_server(Server::Cn).unwrap();
        let tw = craft_essences_for_server(Server::Tw).unwrap();
        assert!(!Arc::ptr_eq(&jp, &cn));
        assert!(tw.is_empty());
        assert!(jp.iter().all(|ce| ce.name_aliases.is_empty()));
        assert_eq!(
            cn.iter().find(|ce| ce.id == 2525).unwrap().name_aliases,
            ["英灵极点：BB"]
        );
        let official = std::env::var(CHILD).unwrap() == "25";
        for (i, (no, atlas, fallback)) in EXTREME.into_iter().enumerate() {
            assert_eq!(no as usize, 2512 + i);
            assert_eq!(atlas as usize, 9311310 + i * 10);
            let expected = match (official, no) {
                (true, 2512) => "官方名称",
                (true, 2513) => "仅有名称",
                _ => fallback,
            };
            let ce = &summary.ces[i];
            let plan = &planner.ces[&u64::from(atlas)];
            assert_eq!(account.cards[&atlas].collection_no, Some(no));
            assert_eq!(account.cards[&atlas].name, expected);
            assert_eq!(ce.display_name(Server::Cn), expected);
            assert_eq!(cn[i].name, expected);
            assert_eq!(plan.display_name(Server::Cn), expected);
            let region = ce.regions[&Server::Cn].as_ref().unwrap();
            let (equipment, known) = plan.equipment(None, Server::Cn, false, false);
            assert!(known);
            assert_eq!(equipment.cost, Some(9));
            if official && no == 2514 {
                assert!(region.bond_bonuses.is_empty() && equipment.effects.is_empty());
                continue;
            }
            let percent = if official && no == 2512 { 5 } else { 2 };
            assert_eq!(
                region.bond_bonuses[0].values[0].percent,
                Some(f64::from(percent))
            );
            assert_eq!(equipment.effects[0].rate, percent * 100);
            if percent == 2 {
                let jp = ce.regions[&Server::Jp].as_ref().unwrap();
                assert_eq!(jp.bond_equip_owner, Some(123));
                assert_eq!(jp.event_bonuses[0].event_id, 987);
                assert!(region.event_bonuses.is_empty() && region.bond_equip_owner.is_none());
                assert!(region.friend_point_bonuses.is_empty());
                let mut display = region.clone();
                display.enrich_details(None, no, Server::Cn, &HashMap::new());
                for (bonuses, function) in [
                    (&display.bond_bonuses, 5136),
                    (&display.qp_bonuses, 98),
                    (&display.master_exp_bonuses, 90),
                    (&display.mystic_code_exp_bonuses, 96),
                ] {
                    assert_eq!(bonuses.len(), 1);
                    let bonus = &bonuses[0];
                    assert_eq!(bonus.function_id, function);
                    assert_eq!(bonus.skill_id, 995094 + i as u32);
                    assert_eq!(bonus.limit_break, 0);
                    assert!(bonus.conditions.is_null() && bonus.support_values.is_none());
                    assert_eq!(bonus.values.len(), 1);
                    let value = &bonus.values[0];
                    assert_eq!(value.percent, Some(2.0));
                    assert!(value.flat.is_none());
                    assert_eq!(value.conditions.event_id, 0);
                    let expected = if function == 5136 {
                        json!({"Individuality":0})
                    } else {
                        json!({})
                    };
                    assert_eq!(json!(value.conditions.extra), expected);
                }
                let effect = &equipment.effects[0];
                assert!(effect.target_individuality.is_none() && !effect.self_only);
                assert!(
                    effect.wearer_any.is_empty()
                        && effect.target_any.is_empty()
                        && effect.target_groups.is_empty()
                );
            }
        }
        let other = &summary.ces[21];
        assert!(other.name_cn.is_none() && !other.regions.contains_key(&Server::Cn));
        assert_eq!(
            account_catalog(Server::Jp).unwrap().cards[&9311310].name,
            "JP"
        );
        invalidate_catalogs();
        for (server, old) in [(Server::Cn, cn), (Server::Jp, jp), (Server::Tw, tw)] {
            assert!(!Arc::ptr_eq(
                &old,
                &craft_essences_for_server(server).unwrap()
            ));
        }
    }
}
