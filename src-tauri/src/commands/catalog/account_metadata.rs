//! Supplemental Atlas item labels and EXP-card metadata; player data stays local.
use crate::chaldea_account::{AccountCatalog, CardCatalogEntry, CardKind};
use crate::{ProfileApp, Server};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Read,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Deserialize, Serialize)]
struct Ember {
    id: u32,
    name: String,
}
#[derive(Default, Deserialize, Serialize)]
struct Metadata {
    updated: u64,
    items: HashMap<u32, String>,
    embers: Vec<Ember>,
    #[serde(default)]
    status_ups: Vec<Ember>,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn download(client: &reqwest::blocking::Client, url: &str) -> Result<serde_json::Value, String> {
    let response = client
        .get(url)
        .send()
        .map_err(|_| "标准道具资料连接失败")?
        .error_for_status()
        .map_err(|_| "标准道具资料服务暂不可用")?;
    let mut bytes = Vec::new();
    response
        .take(24 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取标准道具资料失败")?;
    if bytes.len() > 24 * 1024 * 1024 {
        return Err("标准道具资料超出大小限制".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "标准道具资料格式无效".into())
}
fn parse(items: serde_json::Value, servants: serde_json::Value) -> Result<Metadata, String> {
    let mut result = Metadata::default();
    for item in items.as_array().ok_or("道具目录格式无效")? {
        if let (Some(id), Some(name)) = (
            item["id"].as_u64().and_then(|id| u32::try_from(id).ok()),
            item["name"].as_str(),
        ) {
            result.items.insert(id, name.to_owned());
        }
    }
    for card in servants.as_array().ok_or("种火目录格式无效")? {
        // Do not substitute external servant/CE summaries for the installed pack.
        let card_type = card["type"].as_str();
        if !matches!(card_type, Some("combineMaterial" | "statusUp")) {
            continue;
        }
        if let (Some(id), Some(name)) = (
            card["id"].as_u64().and_then(|id| u32::try_from(id).ok()),
            card["name"].as_str(),
        ) {
            let entry = Ember {
                id,
                name: name.to_owned(),
            };
            if card_type == Some("statusUp") {
                result.status_ups.push(entry);
            } else {
                result.embers.push(entry);
            }
        }
    }
    if result.items.is_empty() || result.embers.is_empty() {
        return Err("标准道具资料为空".into());
    }
    result.updated = now();
    Ok(result)
}
pub(crate) fn enrich(
    app: &ProfileApp,
    server: Server,
    catalog: &mut AccountCatalog,
) -> Result<(), String> {
    let region = if server == Server::Cn { "CN" } else { "JP" };
    let path = crate::paths::app_data_dir(app)
        .join("chaldea-metadata")
        .join(format!("{region}.json"));
    let cached: Metadata = crate::storage::read_json_or_default(&path, "标准道具缓存")?;
    let metadata = if cached.items.is_empty()
        || cached.status_ups.is_empty()
        || now().saturating_sub(cached.updated) > 7 * 86400
    {
        let fetched = (|| {
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|e| e.to_string())?;
            parse(
                download(
                    &client,
                    &format!("https://api.atlasacademy.io/export/{region}/nice_item.json"),
                )?,
                download(
                    &client,
                    &format!("https://api.atlasacademy.io/export/{region}/basic_svt.json"),
                )?,
            )
        })();
        match fetched {
            Ok(data) => {
                crate::storage::write_json_atomic(&path, &data, "标准道具缓存")?;
                data
            }
            Err(_) if !cached.items.is_empty() => cached,
            Err(error) => return Err(error),
        }
    } else {
        cached
    };
    catalog.items = metadata.items;
    for ember in metadata.embers {
        catalog.cards.insert(
            ember.id,
            CardCatalogEntry {
                kind: CardKind::Ember,
                name: ember.name,
                collection_no: None,
            },
        );
    }
    for fou in metadata.status_ups {
        catalog.cards.insert(
            fou.id,
            CardCatalogEntry {
                kind: CardKind::StatusUp,
                name: fou.name,
                collection_no: None,
            },
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supplements_only_ember_and_status_up_cards_without_guessing_by_id_ranges() {
        let data = parse(
            serde_json::json!([{"id":6503,"name":"英雄之证"}]),
            serde_json::json!([
                {"id":9701100,"type":"combineMaterial","name":"睿智的种火"},
                {"id":9799100,"type":"statusUp","name":"太阳之芙芙ALL★3(ATK)"},
                {"id":100100,"type":"normal","name":"从者"},
                {"id":9400010,"type":"svtEquip","name":"礼装"}
            ]),
        )
        .unwrap();
        assert_eq!(data.embers.len(), 1);
        assert_eq!(data.embers[0].id, 9701100);
        assert_eq!(data.status_ups.len(), 1);
        assert_eq!(data.status_ups[0].id, 9799100);
        assert_eq!(data.items[&6503], "英雄之证");
    }
}
