//! Public banner and servant facts the year review counts with.
use super::account_metadata::{client, download, now};
use super::portraits::saved_portrait_path;
use super::servants::{servants_data_for_server, ServantInfo};
use crate::chaldea_account::year_review::{
    GachaFact, GachaKind, GachaRecord, ServantFact, FIRST_STONE_GACHA,
};
use crate::{ProfileApp, Server};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

const REFRESH_SECONDS: u64 = 86400;
/// The public list can lag a new banner by days, so one it lacks is asked for again.
const RETRY_SECONDS: u64 = 3600;
const NEW_BANNER_SECONDS: u64 = 30 * 86400;

#[derive(Default, Deserialize, Serialize)]
struct Cached {
    updated: u64,
    gachas: HashMap<u32, GachaFact>,
}

fn parse(gachas: &serde_json::Value) -> Result<HashMap<u32, GachaFact>, String> {
    let facts: HashMap<u32, GachaFact> = gachas
        .as_array()
        .ok_or("卡池资料格式无效")?
        .iter()
        .filter_map(|gacha| {
            let id = u32::try_from(gacha["id"].as_u64()?).ok()?;
            let kind = match gacha["type"].as_str()? {
                "chargeStone" => GachaKind::Paid,
                "friendPoint" | "freeGacha" => GachaKind::FriendPoint,
                _ => GachaKind::Stone,
            };
            let featured = gacha["featuredSvtIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| u32::try_from(id.as_u64()?).ok())
                .collect();
            Some((id, GachaFact { kind, featured }))
        })
        .collect();
    if facts.is_empty() {
        return Err("卡池资料为空".into());
    }
    Ok(facts)
}

/// Refreshed once a day, and whenever `pulled` names a banner newer than the copy:
/// an unknown paid summon would otherwise pass as luck. Offline, an older copy
/// serves as long as it knows every banner it could know.
pub(crate) fn gacha_facts(
    app: &ProfileApp,
    server: Server,
    pulled: &[GachaRecord],
) -> Result<HashMap<u32, GachaFact>, String> {
    let region = match server {
        Server::Cn => "CN",
        Server::Tw => "TW",
        Server::Jp => "JP",
    };
    let path = crate::paths::app_data_dir(app)
        .join("chaldea-metadata")
        .join(format!("{region}-gacha.json"));
    // A public copy that cannot be read is simply fetched again.
    let cached: Cached =
        crate::storage::read_json_or_default(&path, "卡池资料缓存").unwrap_or_default();
    let usable = !cached.gachas.is_empty() && !misses_newer(&cached, pulled);
    if usable && !refresh_due(&cached, pulled, now()) {
        return Ok(cached.gachas);
    }
    let url = format!("https://api.atlasacademy.io/export/{region}/nice_gacha.json");
    let fetched = client()
        .and_then(|client| download(&client, &url, "卡池资料"))
        .and_then(|gachas| parse(&gachas));
    match fetched {
        Ok(gachas) => {
            let fresh = Cached {
                updated: now(),
                gachas,
            };
            // Only saves the next download; this one is already in hand.
            let _ = crate::storage::write_json_atomic(&path, &fresh, "卡池资料缓存");
            Ok(fresh.gachas)
        }
        Err(_) if usable => Ok(cached.gachas),
        Err(error) => Err(format!("{error}，请检查网络后重试")),
    }
}

fn unknown<'a>(
    cached: &'a Cached,
    pulled: &'a [GachaRecord],
) -> impl Iterator<Item = &'a GachaRecord> {
    pulled.iter().filter(|gacha| {
        gacha.gacha_id >= FIRST_STONE_GACHA
            && gacha.pulls > 0
            && !cached.gachas.contains_key(&gacha.gacha_id)
    })
}

fn misses_newer(cached: &Cached, pulled: &[GachaRecord]) -> bool {
    unknown(cached, pulled).any(|gacha| gacha.created_at > cached.updated)
}

fn refresh_due(cached: &Cached, pulled: &[GachaRecord], now: u64) -> bool {
    let age = now.saturating_sub(cached.updated);
    age > REFRESH_SECONDS
        || age > RETRY_SECONDS
            && unknown(cached, pulled)
                .any(|gacha| now.saturating_sub(gacha.created_at) <= NEW_BANNER_SECONDS)
}

fn class_label(class: &str) -> Option<&'static str> {
    Some(match class.to_ascii_lowercase().as_str() {
        "saber" => "剑士",
        "archer" => "弓兵",
        "lancer" => "枪兵",
        "rider" => "骑兵",
        "caster" => "魔术师",
        "assassin" => "暗匿者",
        "berserker" => "狂战士",
        "ruler" => "裁定者",
        "avenger" => "复仇者",
        "mooncancer" => "月之癌",
        "alterego" => "他人格",
        "foreigner" => "降临者",
        "pretender" => "身披角色者",
        _ => return None,
    })
}

fn local_name(servant: &ServantInfo, server: Server) -> &String {
    match server {
        Server::Jp => &servant.name_jp,
        Server::Cn => servant.name_cn_server.as_ref().unwrap_or(&servant.name_cn),
        Server::Tw => servant.name_tw.as_ref().unwrap_or(&servant.name_cn),
    }
}

/// The same person in two classes needs the class to be told apart.
fn add_shared_classes(facts: &mut HashMap<u32, ServantFact>, classes: &HashMap<u32, String>) {
    let mut uses: HashMap<String, usize> = HashMap::new();
    for fact in facts.values() {
        *uses.entry(fact.name.clone()).or_default() += 1;
    }
    for (id, fact) in facts {
        if uses[&fact.name] > 1 {
            if let Some(class) = classes.get(id).and_then(|class| class_label(class)) {
                fact.name = format!("{}（{class}）", fact.name);
            }
        }
    }
}

pub(crate) fn servant_facts(server: Server) -> Result<HashMap<u32, ServantFact>, String> {
    let mut facts = HashMap::new();
    let mut classes = HashMap::new();
    for servant in servants_data_for_server(server)?.iter() {
        if matches!(servant.servant_type.as_str(), "normal" | "heroine") {
            facts.entry(servant.atlas_id).or_insert_with(|| ServantFact {
                name: local_name(servant, server).clone(),
                rarity: servant.rarity,
            });
            classes.insert(servant.atlas_id, servant.class.clone());
        }
    }
    add_shared_classes(&mut facts, &classes);
    Ok(facts)
}

/// The portrait picked in the app, or the servant's final-stage one.
pub(crate) fn year_review_portrait(app: &ProfileApp, svt_id: u32) -> Option<PathBuf> {
    let servants = servants_data_for_server(Server::Jp).ok()?;
    let mut variants = servants.iter().filter(|servant| servant.atlas_id == svt_id);
    let first = variants.clone().next()?.id;
    saved_portrait_path(app, first, &mut variants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banners_keep_their_kind_and_featured_servants() {
        let facts = parse(&serde_json::json!([
            {"id": 5003387, "type": "stone", "featuredSvtIds": [4000100]},
            {"id": 59000004, "type": "chargeStone", "featuredSvtIds": [104900, 901000]},
            {"id": 1, "type": "friendPoint", "featuredSvtIds": []},
            {"type": "stone"}
        ]))
        .unwrap();
        assert_eq!(facts.len(), 3);
        assert_eq!(facts[&5003387].kind, GachaKind::Stone);
        assert_eq!(facts[&5003387].featured, [4000100]);
        assert_eq!(facts[&59000004].kind, GachaKind::Paid);
        assert_eq!(facts[&1].kind, GachaKind::FriendPoint);
        assert!(parse(&serde_json::json!([])).is_err());
    }

    #[test]
    fn a_banner_newer_than_the_copy_needs_a_new_one() {
        let cached = Cached {
            updated: 1000,
            gachas: parse(&serde_json::json!([{"id": 500, "type": "stone"}])).unwrap(),
        };
        let pulled = |gacha_id, created_at| GachaRecord { gacha_id, pulls: 11, created_at };
        assert!(misses_newer(&cached, &[pulled(501, 2000)]));
        assert!(!misses_newer(&cached, &[pulled(500, 2000)]));
        // Banners the public list dropped, and friend points, are not waited for.
        assert!(!misses_newer(&cached, &[pulled(499, 900), pulled(7, 2000)]));
    }

    #[test]
    fn a_banner_the_list_still_lacks_is_asked_for_again_within_the_day() {
        let day = 86400;
        let cached = Cached {
            updated: 100 * day,
            gachas: parse(&serde_json::json!([{"id": 500, "type": "stone"}])).unwrap(),
        };
        let pulled = |gacha_id, created_at| [GachaRecord { gacha_id, pulls: 11, created_at }];
        let hours = |hours: u64| 100 * day + hours * 3600 + 1;
        // Pulled just before a refresh that did not know the banner yet.
        let new = pulled(501, 100 * day - 60);
        assert!(!misses_newer(&cached, &new));
        assert!(!refresh_due(&cached, &new, hours(0)));
        assert!(refresh_due(&cached, &new, hours(1)));
        // Known ones, and old ones the list dropped, wait for the daily refresh.
        for settled in [pulled(500, 100 * day - 60), pulled(499, 50 * day)] {
            assert!(!refresh_due(&cached, &settled, hours(23)));
            assert!(refresh_due(&cached, &settled, hours(24)));
        }
    }

    #[test]
    fn only_a_shared_name_carries_the_class() {
        let fact = |name: &str| ServantFact { name: name.into(), rarity: 5 };
        let mut facts: HashMap<u32, ServantFact> = [
            (101700, fact("宫本武藏")),
            (702900, fact("宫本武藏")),
            (404300, fact("太公望")),
        ]
        .into();
        let classes = [
            (101700, "saber".to_string()),
            (702900, "berserker".to_string()),
            (404300, "rider".to_string()),
        ]
        .into();
        add_shared_classes(&mut facts, &classes);
        assert_eq!(facts[&101700].name, "宫本武藏（剑士）");
        assert_eq!(facts[&702900].name, "宫本武藏（狂战士）");
        assert_eq!(facts[&404300].name, "太公望");
    }
}
