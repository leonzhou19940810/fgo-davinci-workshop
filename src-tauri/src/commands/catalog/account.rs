//! Translate installed summary IDs into the capture model, never collection numbers.
use super::data::catalog_json;
use crate::chaldea_account::{AccountCatalog, CardCatalogEntry, CardKind};
use crate::Server;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    id: u32,
    collection_no: Option<u32>,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(alias = "nameCN", default)]
    name_cn: String,
    #[serde(alias = "nameJP", default)]
    name_jp: String,
    #[serde(alias = "nameCNServer", default)]
    name_cn_server: String,
}
fn add(catalog: &mut AccountCatalog, rows: Vec<Summary>, server: Server, ce: bool) {
    for row in rows {
        let kind = if ce {
            CardKind::CraftEssence
        } else {
            match row.kind.as_str() {
                "normal" | "heroine" => CardKind::Servant,
                "combineMaterial" => CardKind::Ember,
                "statusUp" => CardKind::StatusUp,
                _ => CardKind::Unknown,
            }
        };
        let names = if server == Server::Cn {
            [&row.name_cn_server, &row.name_cn, &row.name]
        } else {
            [&row.name_jp, &row.name, &row.name_jp]
        };
        let name = names
            .into_iter()
            .find(|name| !name.is_empty())
            .cloned()
            .unwrap_or_default();
        catalog.cards.insert(
            row.id,
            CardCatalogEntry {
                kind,
                name,
                collection_no: row.collection_no,
            },
        );
    }
}
pub(crate) fn account_catalog(server: Server) -> Result<AccountCatalog, String> {
    let mut catalog = AccountCatalog::default();
    add(&mut catalog, catalog_json("servants.json")?, server, false);
    add(
        &mut catalog,
        catalog_json("craft_essences.json")?,
        server,
        true,
    );
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_catalog_maps_atlas_ids_without_overwriting_collection_numbers() {
        let catalog = account_catalog(Server::Cn).unwrap();
        assert_eq!(catalog.cards[&800100].collection_no, Some(1));
        assert_eq!(catalog.cards[&800100].kind, CardKind::Servant);
        assert_eq!(catalog.cards[&9400010].collection_no, Some(1));
        assert_eq!(catalog.cards[&9400010].kind, CardKind::CraftEssence);
        assert!(!catalog.cards.contains_key(&1));
    }
}
