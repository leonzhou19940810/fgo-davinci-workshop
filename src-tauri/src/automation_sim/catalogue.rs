//! Load the shipped CN catalogue once. Keep package order (not numeric IDs),
//! including OC4's dependency and its out-of-order last two quests.
use super::*;

pub(super) const PHASES: usize = 50;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: u32,
    chapter_id: u32,
    kind: String,
    name: String,
    spot: String,
    phase_count: Option<u32>,
    reward_count: Option<u32>,
    #[serde(default)]
    clear_dependencies: Vec<u32>,
}

#[derive(serde::Deserialize)]
struct Pack {
    quests: Vec<Row>,
}

pub(super) fn plans() -> &'static [ChapterClearPlan] {
    static ROUTE: OnceLock<Vec<ChapterClearPlan>> = OnceLock::new();
    ROUTE.get_or_init(|| {
        let file = std::fs::File::open(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/data-pack/cn-v1.json.gz"),
        )
        .expect("shipped CN pack");
        let pack: Pack = serde_json::from_reader(std::io::BufReader::new(
            flate2::read::GzDecoder::new(std::io::BufReader::new(file)),
        ))
        .expect("decode CN quest metadata");
        [(405, "奏章 IV", 13), (305, "异闻带 5", 5)]
            .into_iter()
            .map(|(chapter_id, name, n)| {
                let quests: Vec<_> = pack
                    .quests
                    .iter()
                    .filter(|q| q.chapter_id == chapter_id && q.kind == "free")
                    .take(n)
                    .map(|q| ChapterClearQuest {
                        quest_id: q.id,
                        name: q.name.clone(),
                        spot: q.spot.clone(),
                        phase_count: q.phase_count,
                        reward_count: q.reward_count,
                        clear_dependencies: q.clear_dependencies.clone(),
                        recommend_lv: None,
                        no_battle: false,
                        no_continue: false,
                        battle_intel: None,
                    })
                    .collect();
                assert_eq!(quests.len(), n);
                ChapterClearPlan {
                    chapter_id,
                    chapter_name: name.into(),
                    quests,
                }
            })
            .collect()
    })
}

// Two OC4 nodes already have 1/3; one LB5 node has 2/3. 37 + 13 live fights.
pub(super) fn initial_progress(id: u32) -> u32 {
    match id {
        93040501 | 93040502 => 1,
        93030601 => 2,
        _ => 0,
    }
}

pub(super) fn party() -> RunConfig {
    let project =
        crate::commands::projects::new_project("离线队伍".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    config.servant_selections = (0..3)
        .map(|slot_index| ServantSlotConfig {
            slot_index,
            member_id: None,
            servant_id: 101 + slot_index,
        })
        .collect();
    // Hazardous preferences must be neutralized by the real single-battle adapter.
    config.repeat_mission = true;
    config.max_mission_runs = Some(99);
    config.use_teapot = true;
    config.use_storm_pod = true;
    config.ap_recovery_items = vec![crate::runner::ApRecoveryItem::Rainbow];
    config.verify_skill_activation = false;
    config
}

pub(super) fn scene() -> Vec<BattleScene> {
    static PLAN: OnceLock<Vec<BattleScene>> = OnceLock::new();
    PLAN.get_or_init(|| {
        let actions = (0..4)
            .map(|i| {
                serde_json::json!({
                    "type":"servant", "id":format!("action_{i}"),
                    "servant":format!("servant_{}", 1+i/3), "servantId":101+i/3,
                    "skill":format!("skill_{}", 1+i%3), "target":null
                })
            })
            .collect::<Vec<_>>();
        serde_json::from_value(serde_json::json!([{
            "id":"wave_1", "turns":[{"id":"turn_1","preparationActions":actions}]
        }]))
        .expect("normal four-skill turn")
    })
    .clone()
}
