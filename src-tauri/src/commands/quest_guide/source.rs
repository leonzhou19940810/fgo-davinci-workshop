//! CN quest source ingestion, joining and cache writes.

use super::*;

fn parse_recommend_lv(raw: Option<&serde_json::Value>) -> Option<u32> {
    match raw? {
        serde_json::Value::Number(n) => n.as_u64().and_then(|v| (v > 0).then_some(v as u32)),
        serde_json::Value::String(s) => {
            let digits: String = s.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u32>().ok().filter(|v| *v > 0)
        }
        _ => None,
    }
}

pub(super) fn is_force_false_quest(quest: &Quest) -> bool {
    quest
        .release_conditions
        .iter()
        .any(|c| c.kind == "forceFalse")
}

pub(super) fn activity_kind<'a>(war: &str, quest: &'a Quest) -> &'a str {
    if war.starts_with("冠位戴冠战") && quest.name.starts_with("冠位钻研战") {
        "grand"
    } else if quest.flags.iter().any(|f| f == "raid") && quest.after_clear == "repeatLast" {
        "raid"
    } else {
        &quest.kind
    }
}

pub(super) fn join_sources(
    wars: Vec<War>,
    items: Vec<Item>,
    domus: Domus,
) -> Result<Guide, String> {
    let data = domus.new_data;
    let mut samples: HashMap<u32, HashMap<u32, f64>> = HashMap::new();
    if data.quest_ids.len() != data.runs.len() {
        return Err("掉落样本数与关卡表不一致".into());
    }
    for (i, values) in data.sparse_matrix {
        let item = data.item_ids.get(i).ok_or("掉落表的素材索引无效")?;
        for (q, rate) in values {
            let id = data.quest_ids.get(q).ok_or("掉落表的关卡索引无效")?;
            if rate > 0. {
                samples.entry(*id).or_default().insert(*item, rate);
            }
        }
    }
    let counts: HashMap<_, _> = data.quest_ids.into_iter().zip(data.runs).collect();
    let mut quests = Vec::new();
    let mut maps = Vec::new();
    for w in wars {
        let mut by_map: BTreeMap<u32, Vec<MapSpot>> = BTreeMap::new();
        for s in w.spots {
            let active_quests: Vec<Quest> = s
                .quests
                .into_iter()
                .filter(|q| !is_force_false_quest(q))
                .collect();
            if !active_quests.is_empty() {
                by_map.entry(s.map_id).or_default().push(MapSpot {
                    id: s.id,
                    name: s.name.clone(),
                    aliases: s
                        .spot_adds
                        .iter()
                        .filter(|a| a.override_type == "name" && !a.target_text.is_empty())
                        .map(|a| a.target_text.clone())
                        .collect(),
                    x: s.x,
                    y: s.y,
                    quests: active_quests
                        .iter()
                        .map(|q| MapQuest {
                            id: q.id,
                            name: q.name.clone(),
                            kind: activity_kind(&w.name, q).into(),
                        })
                        .collect(),
                });
            }
            for q in active_quests {
                let kind = activity_kind(&w.name, &q).to_owned();
                let no_battle = q.flags.iter().any(|f| f == "noBattle")
                    || (!q.phases.is_empty()
                        && q.phases_with_enemies.as_ref().is_some_and(Vec::is_empty)
                        && q.phases_no_battle.len() >= q.phases.len());
                let no_continue = q.flags.iter().any(|f| f == "noContinue");
                let battle_phases = q.phases_with_enemies.as_ref().map(|v| v.len() as u32);
                let recommend_lv = parse_recommend_lv(q.recommend_lv.as_ref());
                quests.push(Row {
                    clear_dependencies: q
                        .release_conditions
                        .iter()
                        .filter(|c| c.kind == "questClear")
                        .map(|c| c.target_id)
                        .collect(),
                    chapter_id: w.id,
                    phase_count: (!q.phases.is_empty()).then_some(q.phases.len() as u32),
                    reward_count: {
                        let count = q
                            .gifts
                            .iter()
                            .filter(|g| g.kind == "item" && g.object_id == 2)
                            .map(|g| g.num)
                            .sum::<u32>();
                        (count > 0).then_some(count)
                    },
                    id: q.id,
                    name: q.name,
                    war: w.name.clone(),
                    spot: s.name.clone(),
                    kind,
                    ap: matches!(q.consume_type.as_str(), "ap" | "apAndItem").then_some(q.consume),
                    storm_pods: q
                        .consume_item
                        .iter()
                        .filter(|x| x.item.id == 49)
                        .map(|x| x.amount)
                        .sum(),
                    opened_at: q.opened_at,
                    closed_at: q.closed_at,
                    runs: counts.get(&q.id).copied().unwrap_or_default(),
                    recommend_lv,
                    no_battle,
                    no_continue,
                    battle_phases,
                    battle_intel: None,
                    estimate: None,
                    rates: samples.remove(&q.id).unwrap_or_default(),
                });
            }
        }
        for m in w.maps {
            if let Some(spots) = by_map.remove(&m.id) {
                maps.push(ChapterMap {
                    war: w.name.clone(),
                    long_name: w.long_name.clone(),
                    image: m
                        .map_image
                        .filter(|url| url.starts_with("https://static.atlasacademy.io/CN/")),
                    width: m.map_image_w,
                    height: m.map_image_h,
                    spots,
                });
            }
        }
    }
    let items = items
        .into_iter()
        .filter(|i| data.item_ids.contains(&i.id))
        .map(|i| (i.id, i.name))
        .collect();
    Ok(Guide {
        version: FORCE_FALSE_FILTERED_GUIDE_VERSION,
        maps: Some(maps),
        quests,
        items,
        chapter_aliases: HashMap::new(),
        updated: domus.updated_at,
    })
}

pub(super) async fn download<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
) -> Result<T, String> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&response.bytes().await.map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

pub(super) async fn load_guide() -> Result<Guide, String> {
    let c = reqwest::Client::new();
    let (wars,items,domus) = tokio::try_join!(
        download(&c,"https://api.atlasacademy.io/export/CN/nice_war.json"),
        download(&c,"https://api.atlasacademy.io/export/CN/nice_item.json"),
        download(&c,"https://raw.githubusercontent.com/chaldea-center/chaldea-data/main/wiki/domusAurea.json")
    )?;
    join_sources(wars, items, domus)
}

#[cfg(test)]
pub(super) fn save_cache(path: &std::path::Path, guide: &Guide) -> Result<(), String> {
    crate::storage::write_bytes_atomic(
        path,
        &serde_json::to_vec(guide).map_err(|e| e.to_string())?,
        "国服关卡目录",
    )
}
