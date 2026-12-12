//! Chapter map geometry and the quests available at each catalog location.
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SourceMap {
    pub(super) id: u32,
    pub(super) map_image: Option<String>,
    pub(super) map_image_w: i32,
    pub(super) map_image_h: i32,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct MapSpot {
    #[serde(default)]
    pub(super) aliases: Vec<String>,
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) quests: Vec<MapQuest>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct MapQuest {
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) kind: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct ChapterMap {
    #[serde(default)]
    pub(super) long_name: String,
    pub(super) war: String,
    pub(super) image: Option<String>,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) spots: Vec<MapSpot>,
}
