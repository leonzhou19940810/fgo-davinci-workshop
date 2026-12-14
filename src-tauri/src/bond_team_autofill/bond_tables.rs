use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preset {
    id: String,
    label: String,
    pub base_bond: u32,
    ap: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tables {
    curves: Vec<[u64; 15]>,
    servants: BTreeMap<u32, (usize, u32, u8)>,
    quest_bond: BTreeMap<u32, u32>,
    presets: Vec<Preset>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let bytes = include_bytes!("../../resources/data-pack/bond-tables.json.gz");
        serde_json::from_reader(GzDecoder::new(&bytes[..])).expect("内置羁绊表格式错误")
    })
}

#[derive(Clone, Copy)]
pub(crate) struct Servant {
    pub atlas_id: u32,
    pub collection_no: u32,
    pub rarity: u8,
    pub curve: &'static [u64; 15],
}

pub(crate) fn by_atlas(id: u32) -> Option<Servant> {
    let &(index, collection_no, rarity) = tables().servants.get(&id)?;
    Some(Servant {
        atlas_id: id,
        collection_no,
        rarity,
        curve: tables().curves.get(index)?,
    })
}

pub(crate) fn servants() -> impl Iterator<Item = Servant> {
    tables().servants.keys().filter_map(|id| by_atlas(*id))
}

pub(crate) fn by_collection(no: u32) -> Option<Servant> {
    servants().find(|s| no != 0 && s.collection_no == no)
}

pub(crate) fn quest_bond(id: u32) -> Option<u32> {
    tables().quest_bond.get(&id).copied()
}
pub(crate) fn presets() -> &'static [Preset] {
    &tables().presets
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_tables_are_complete_and_cumulative() {
        assert_eq!(servants().count(), 478);
        assert_eq!(tables().curves.len(), 76);
        assert_eq!(tables().quest_bond.len(), 532);
        assert_eq!(presets().len(), 8);
        assert_eq!(quest_bond(94151207), Some(4748));
        for s in servants() {
            assert!(s.curve.windows(2).all(|v| v[0] < v[1]), "{}", s.atlas_id);
            if s.collection_no > 0 {
                assert_eq!(by_collection(s.collection_no).unwrap().atlas_id, s.atlas_id);
            }
        }
    }
}
