//! Which servants match the selected CE's bond reward at their base traits.
use super::*;
use crate::commands::catalog::data::{catalog_json, CatalogCache};
use crate::sync_util::MutexExt;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServantTraits {
    collection_no: u32,
    #[serde(default)]
    traits: HashMap<Server, Option<Vec<u32>>>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BondTargets {
    ids: Vec<u32>,
    message: String,
}

fn groups(value: &Value) -> Option<Vec<Vec<u32>>> {
    let ids = |row: &Value| -> Option<Vec<u32>> {
        row.as_array()?
            .iter()
            .map(|v| {
                u32::try_from(v.get("id").unwrap_or(v).as_u64()?)
                    .ok()
                    .filter(|id| *id > 0)
            })
            .collect()
    };
    let function = &value["function"];
    for sets in [
        &function["overWriteTvalsList"],
        &function["script"]["overwriteTvals"],
    ] {
        if let Some(rows) = sets.as_array().filter(|rows| !rows.is_empty()) {
            return rows
                .iter()
                .map(|row| ids(row).filter(|v| !v.is_empty()))
                .collect();
        }
    }
    if function["functvals"].is_null() {
        return Some(Vec::new());
    }
    Some(
        ids(&function["functvals"])?
            .into_iter()
            .map(|id| vec![id])
            .collect(),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TeamBondCeInput {
    ce_id: u32,
    borrowed: bool,
    name: String,
    mlb: Option<bool>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TeamBondBonuses {
    summary: String,
    bonuses_by_servant: BTreeMap<u32, ServantBonus>,
    warnings: Vec<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServantBonus {
    total_percent: f64,
    total_flat: f64,
    matched: Vec<MatchedCe>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MatchedCe {
    ce_id: u32,
    name: String,
    percent: f64,
    flat: f64,
    borrowed: bool,
}

struct Matcher<'a> {
    servants: &'a [ServantTraits],
    server: Server,
    events: HashMap<u32, EventSchedule>,
    now: u64,
}

impl Matcher<'_> {
    fn accumulate(
        &self,
        region: &RegionBonuses,
        item: &TeamBondCeInput,
        out: &mut TeamBondBonuses,
    ) {
        let mut unknown = false;
        let mut amounts = HashMap::<u32, (f64, f64)>::new();
        for bonus in region.bond_bonuses.iter().filter(|b| {
            if item.mlb.unwrap_or(true) {
                applies_at_mlb(b, &region.bond_bonuses)
            } else {
                b.limit_break == 0
            }
        }) {
            // Values within one effect are alternate magnitudes. Independent
            // effects and separate equipped copies stack.
            let mut effect = HashMap::<u32, (f64, f64)>::new();
            let values = if item.borrowed {
                bonus.support_values.as_ref().unwrap_or(&bonus.values)
            } else {
                &bonus.values
            };
            for value in values {
                let percent = value.percent.unwrap_or_default().max(0.);
                let flat = value.flat.unwrap_or_default().max(0.);
                if percent == 0. && flat == 0. {
                    continue;
                }
                let mut active = true;
                for event in [bonus.event_id, value.conditions.event_id] {
                    if event != 0 {
                        match self.events.get(&event) {
                            Some(e) => active &= e.started_at <= self.now && self.now < e.ended_at,
                            None => {
                                unknown = true;
                                active = false;
                            }
                        }
                    }
                }
                if !active {
                    continue;
                }
                let c = &bonus.conditions;
                let f = &c["function"];
                if super::display::quest_restriction(bonus.function_id).is_some()
                    || c["unavailable"] == true
                    || f["funcquestTvals"]
                        .as_array()
                        .is_some_and(|l| !l.is_empty())
                    || c["skill"]["actIndividuality"]
                        .as_array()
                        .is_some_and(|l| !l.is_empty())
                    || ["condQuestId", "condQuestPhase", "condLv"]
                        .iter()
                        .any(|key| c["skill"][key].as_i64().unwrap_or(0) != 0)
                    || c["extraPassive"].as_array().is_some_and(|a| !a.is_empty())
                    || c["bindings"].as_array().is_some_and(|a| {
                        a.iter().any(|v| {
                            ["condQuestId", "condQuestPhase", "condLv"]
                                .iter()
                                .any(|k| v[k].as_i64().unwrap_or(0) != 0)
                                || v["releaseConditions"]
                                    .as_array()
                                    .is_some_and(|r| !r.is_empty())
                        })
                    })
                    || value.conditions.extra.keys().any(|k| k != "Individuality")
                    || f["funcTargetType"].as_str().is_some_and(|v| v != "ptFull")
                {
                    unknown = true;
                    continue;
                }
                let Some(rules) = groups(c) else {
                    unknown = true;
                    continue;
                };
                let required = match value.conditions.extra.get("Individuality") {
                    None => 0,
                    Some(v) => {
                        let Some(id) = v.as_u64() else {
                            unknown = true;
                            continue;
                        };
                        id
                    }
                };

                for servant in self.servants {
                    if !rules.is_empty() || required != 0 {
                        let Some(Some(traits)) = servant.traits.get(&self.server) else {
                            continue;
                        };
                        if (required != 0 && !traits.iter().any(|&id| u64::from(id) == required))
                            || (!rules.is_empty()
                                && !rules
                                    .iter()
                                    .any(|row| row.iter().all(|id| traits.contains(id))))
                        {
                            continue;
                        }
                    }
                    let best = effect.entry(servant.collection_no).or_default();
                    best.0 = best.0.max(percent);
                    best.1 = best.1.max(flat);
                }
            }
            for (id, (percent, flat)) in effect {
                let sum = amounts.entry(id).or_default();
                sum.0 += percent;
                sum.1 += flat;
            }
        }
        for (id, (percent, flat)) in amounts {
            let total = out.bonuses_by_servant.entry(id).or_default();
            total.total_percent += percent;
            total.total_flat += flat;
            total.matched.push(MatchedCe {
                ce_id: item.ce_id,
                name: item.name.clone(),
                percent,
                flat,
                borrowed: item.borrowed,
            });
        }
        if unknown {
            out.warnings.push(format!(
                "「{}」部分条件无法自动计算，请核对礼装说明",
                item.name
            ));
        }
    }
}

fn load_team(
    root: Option<&Path>,
    server: Server,
    items: Vec<TeamBondCeInput>,
) -> Result<TeamBondBonuses, String> {
    let summaries = catalog_summaries()?;
    let events = summaries
        .events
        .events
        .iter()
        .filter_map(|e| {
            Some((
                e.id,
                match server {
                    Server::Cn => e.cn.clone()?,
                    Server::Jp => e.jp.clone()?,
                    Server::Tw => return None,
                },
            ))
        })
        .collect();
    static SERVANTS: CatalogCache<Vec<ServantTraits>> = CatalogCache::new();
    let servants = SERVANTS.get_or_try_init(|| catalog_json("servants.json"))?;
    let matcher = Matcher {
        servants: &servants,
        server,
        events,
        now: now_seconds(),
    };
    let mut out = TeamBondBonuses::default();
    for item in items {
        let Some(mut region) = summaries
            .ces
            .iter()
            .find(|r| r.collection_no == item.ce_id)
            .and_then(|r| r.regions.get(&server))
            .cloned()
            .flatten()
        else {
            out.warnings
                .push(format!("当前区服暂无「{}」资料", item.name));
            continue;
        };
        region.enrich_details(root, item.ce_id, server, &matcher.events);
        matcher.accumulate(&region, &item, &mut out);
    }
    out.summary = match out.bonuses_by_servant.len() {
        0 => "当前没有可确认的羁绊加成".into(),
        n if n == servants.len() => "全队均可获得羁绊加成".into(),
        n => format!("按基础特性匹配 {n} 位从者"),
    };
    Ok(out)
}

#[tauri::command]
pub(crate) async fn get_team_bond_bonuses(
    app: crate::ProfileApp,
    server_state: crate::ProfileState<Mutex<Server>>,
    items: Vec<TeamBondCeInput>,
) -> Result<TeamBondBonuses, String> {
    let server = *server_state.lock_or_recover();
    let root = resolve_ce_assets_dir(&app);
    tauri::async_runtime::spawn_blocking(move || load_team(root.as_deref(), server, items))
        .await
        .map_err(|e| e.to_string())?
}

fn load_targets(
    root: Option<&Path>,
    server: Server,
    ce_id: u32,
    borrowed: bool,
) -> Result<BondTargets, String> {
    let team = load_team(
        root,
        server,
        vec![TeamBondCeInput {
            ce_id,
            borrowed,
            name: format!("#{ce_id}"),
            mlb: None,
        }],
    )?;
    Ok(BondTargets {
        ids: team.bonuses_by_servant.into_keys().collect(),
        message: team.warnings.into_iter().next().unwrap_or(team.summary),
    })
}

#[tauri::command]
pub(crate) async fn get_bond_targets(
    app: crate::ProfileApp,
    server_state: crate::ProfileState<Mutex<Server>>,
    ce_id: u32,
    borrowed: bool,
) -> Result<BondTargets, String> {
    let server = *server_state.lock_or_recover();
    let root = resolve_ce_assets_dir(&app);
    tauri::async_runtime::spawn_blocking(move || {
        load_targets(root.as_deref(), server, ce_id, borrowed)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separates_or_targets_and_and_groups() {
        let direct = serde_json::json!({"function":{"functvals":[{"id":304},{"id":203}]}});
        assert_eq!(groups(&direct), Some(vec![vec![304], vec![203]]));
        let combined = serde_json::json!({"function":{"script":{"overwriteTvals":[[300,303]]}}});
        assert_eq!(groups(&combined), Some(vec![vec![300, 303]]));
    }

    #[test]
    fn stacks_copies_support_events_and_traits_without_counting_both_tiers() {
        let servants = [1, 2].map(|id| ServantTraits {
            collection_no: id,
            traits: HashMap::from([(Server::Cn, Some(vec![id, 3]))]),
        });
        let matcher = Matcher {
            servants: &servants,
            server: Server::Cn,
            now: 10,
            events: HashMap::from([
                (
                    7,
                    EventSchedule {
                        started_at: 10,
                        ended_at: 12,
                    },
                ),
                (
                    8,
                    EventSchedule {
                        started_at: 1,
                        ended_at: 10,
                    },
                ),
            ]),
        };
        let region = serde_json::from_value(serde_json::json!({"bondBonuses":[
            {"values":[{"percent":5}]},
            {"limitBreak":4,"values":[{"percent":20,"conditions":{"EventId":7}},{"percent":90,"conditions":{"EventId":8}}],
                "supportValues":[{"percent":30}], "conditions":{"function":{"overWriteTvalsList":[[1,3]]}}},
            {"limitBreak":4,"values":[{"flat":50}]},
            {"limitBreak":4,"values":[{"percent":80,"conditions":{"Other":1}}]}
        ]})).unwrap();
        let mut out = TeamBondBonuses::default();
        let mut item = TeamBondCeInput {
            ce_id: 7,
            borrowed: false,
            name: "加成".into(),
            mlb: None,
        };
        matcher.accumulate(&region, &item, &mut out);
        assert_eq!(out.bonuses_by_servant[&1].total_percent, 20.);
        assert_eq!(out.bonuses_by_servant[&2].total_flat, 50.);
        assert_eq!(out.warnings.len(), 1);
        item.borrowed = true;
        matcher.accumulate(&region, &item, &mut out);
        item.mlb = Some(false);
        matcher.accumulate(&region, &item, &mut out);
        let a = &out.bonuses_by_servant[&1];
        assert_eq!(
            (a.total_percent, a.total_flat, a.matched.len()),
            (55., 100., 3)
        );
        assert!(a.matched[1].borrowed);
        assert_eq!(out.bonuses_by_servant[&2].total_percent, 5.);
    }

    #[test]
    fn mlb_keeps_constant_effects_and_uses_the_largest_active_value_per_effect() {
        let servants = [ServantTraits {
            collection_no: 9,
            traits: HashMap::new(),
        }];
        let matcher = Matcher {
            servants: &servants,
            server: Server::Cn,
            now: 10,
            events: HashMap::new(),
        };
        let region = serde_json::from_value(serde_json::json!({"bondBonuses":[
            {"functionId":90, "values":[{"percent":5}]},
            {"functionId":90, "limitBreak":4, "values":[{"percent":10},{"percent":20}]},
            {"functionId":91, "values":[{"flat":20},{"flat":50}]}
        ]}))
        .unwrap();
        let mut out = TeamBondBonuses::default();
        let input = TeamBondCeInput {
            ce_id: 42,
            name: "礼装".into(),
            mlb: None,
            borrowed: false,
        };
        matcher.accumulate(&region, &input, &mut out);
        let wire = serde_json::to_value(out).unwrap();
        let bonus = &wire["bonusesByServant"]["9"];
        assert_eq!(bonus["totalPercent"], 20.);
        assert_eq!(bonus["totalFlat"], 50.);
        assert_eq!(bonus["matched"][0]["ceId"], 42);
    }

    #[test]
    #[ignore = "requires an installed Mash assets directory"]
    fn installed_cn_pack_matches_actual_servants() {
        let root = PathBuf::from(std::env::var_os("MASH_TEST_ASSET_ROOT").unwrap());
        let dir = root.join("ces");
        for (id, expected, excluded) in [(2052, 2, 6), (2437, 22, 6), (2437, 3, 6)] {
            let result = load_targets(Some(&dir), Server::Cn, id, false).unwrap();
            println!("CE {id}: {}", result.message);
            assert!(result.ids.contains(&expected));
            assert!(!result.ids.contains(&excluded));
        }
        assert!(load_targets(Some(&dir), Server::Cn, 910, true)
            .unwrap()
            .message
            .contains("全队"));
    }
}
