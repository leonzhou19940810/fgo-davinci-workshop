//! Which servants match the selected CE's bond reward at their base traits.
use crate::sync_util::MutexExt;
use super::*;
use crate::commands::catalog::data::{catalog_json, CatalogCache};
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

fn message(text: &str) -> BondTargets {
    BondTargets {
        message: text.into(),
        ..Default::default()
    }
}

fn recommendations(
    region: &RegionBonuses,
    servants: &[ServantTraits],
    server: Server,
    borrowed: bool,
    events: &HashMap<u32, EventSchedule>,
    now: u64,
) -> BondTargets {
    let mut eligible = HashSet::new();
    let mut restricted = false;
    let mut unknown = false;
    let mut general = false;
    for bonus in &region.bond_bonuses {
        let values = if borrowed {
            bonus.support_values.as_ref().unwrap_or(&bonus.values)
        } else {
            &bonus.values
        };
        for value in values {
            if !value.percent.is_some_and(|v| v > 0.) && !value.flat.is_some_and(|v| v > 0.) {
                continue;
            }
            let event = value.conditions.event_id;
            if event != 0
                && !events
                    .get(&event)
                    .is_some_and(|s| s.started_at <= now && now < s.ended_at)
            {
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
            if rules.is_empty() && required == 0 {
                general = true;
                continue;
            }
            restricted = true;
            for servant in servants {
                let Some(Some(traits)) = servant.traits.get(&server) else {
                    continue;
                };
                if (required == 0 || traits.iter().any(|&id| u64::from(id) == required))
                    && (rules.is_empty()
                        || rules
                            .iter()
                            .any(|row| row.iter().all(|id| traits.contains(id))))
                {
                    eligible.insert(servant.collection_no);
                }
            }
        }
    }
    if restricted {
        let mut ids: Vec<_> = eligible.into_iter().collect();
        ids.sort_unstable();
        BondTargets {
            message: format!("按基础特性匹配 {} 位从者，已匹配者优先显示", ids.len()),
            ids,
        }
    } else if unknown {
        message("此加成还有额外条件，请核对礼装说明")
    } else if general {
        message("全队均可获得羁绊加成")
    } else {
        message("此礼装当前没有适用的羁绊加成")
    }
}

fn load_targets(
    root: Option<&Path>,
    server: Server,
    ce_id: u32,
    borrowed: bool,
) -> Result<BondTargets, String> {
    let summaries = catalog_summaries()?;
    let Some(mut region) = summaries
        .ces
        .iter()
        .find(|r| r.collection_no == ce_id)
        .and_then(|r| r.regions.get(&server))
        .cloned()
        .flatten()
    else {
        return Ok(message("当前区服暂无该礼装资料"));
    };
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
    region.enrich_details(root, ce_id, server, &events);
    static SERVANTS: CatalogCache<Vec<ServantTraits>> = CatalogCache::new();
    let servants = SERVANTS.get_or_try_init(|| catalog_json("servants.json"))?;
    Ok(recommendations(
        &region,
        &servants,
        server,
        borrowed,
        &events,
        now_seconds(),
    ))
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
    #[ignore = "requires an installed Mash assets directory"]
    fn installed_cn_pack_matches_actual_servants() {
        let root = PathBuf::from(std::env::var_os("MASH_TEST_ASSET_ROOT").unwrap());
        crate::commands::catalog::initialize_catalogs(root.clone());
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
