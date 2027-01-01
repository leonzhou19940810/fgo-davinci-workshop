//! Chapter maps, first-clear dependencies and catalog readiness.

use super::*;

/// Chapters that can be ticked for free quests with one button.
struct FreeQueue {
    id: &'static str,
    label: &'static str,
    chapter_ids: &'static [u32],
}

const PART1: FreeQueue = FreeQueue {
    id: "part1",
    label: "第1部 特异点F → 第七特异点",
    chapter_ids: &[100, 101, 102, 103, 104, 105, 106, 107],
};
const PART15: FreeQueue = FreeQueue {
    id: "part15",
    label: "1.5部 亚种特异点Ⅰ → Ⅳ",
    chapter_ids: &[201, 202, 203, 204],
};
const PART2_TO_OC4: FreeQueue = FreeQueue {
    id: "part2_to_oc4",
    label: "第2部 第1章 → 奏章Ⅳ",
    chapter_ids: &[
        301, 302, 303, 304, 305, 306, 307, 308, 310, 311, 402, 403, 404, 405,
    ],
};

pub(super) fn clean_chapter_label(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn chapter_display_name(
    chapter_id: u32,
    war: &str,
    long_name: Option<&str>,
) -> String {
    let clean_war = clean_chapter_label(war);
    let clean_long = long_name.map(clean_chapter_label).unwrap_or_default();
    let base = if !clean_long.is_empty() && clean_long != "-" {
        clean_long
    } else if !clean_war.is_empty() && clean_war != "-" {
        clean_war
    } else {
        return format!("章节 {chapter_id}");
    };
    match chapter_id {
        307 if !base.contains("5.5") => format!("第2部 第5.5章 {base}"),
        310 if !base.contains("6.5") => format!("第2部 第6.5章 {base}"),
        401 if base.eq_ignore_ascii_case("Ordeal Call") => "白纸化地球（Ordeal Call）".into(),
        _ => base,
    }
}

impl Guide {
    pub(super) fn map_for_quest(&self, id: u32) -> Option<&ChapterMap> {
        self.maps
            .as_ref()?
            .iter()
            .find(|m| m.spots.iter().any(|s| s.quests.iter().any(|q| q.id == id)))
    }

    pub(super) fn chapter_long_names(&self) -> HashMap<u32, String> {
        let Some(maps) = self.maps.as_ref() else {
            return HashMap::new();
        };
        let qid_to_chapter: HashMap<u32, u32> = self
            .quests
            .iter()
            .filter(|q| q.chapter_id > 0)
            .map(|q| (q.id, q.chapter_id))
            .collect();
        let mut names = HashMap::new();
        for map in maps {
            let clean = clean_chapter_label(&map.long_name);
            if clean.is_empty() || clean == "-" {
                continue;
            }
            if let Some(chapter_id) = map
                .spots
                .iter()
                .flat_map(|s| s.quests.iter())
                .find_map(|q| qid_to_chapter.get(&q.id).copied())
            {
                names.entry(chapter_id).or_insert(clean);
            }
        }
        names
    }
}

struct MainInterludeSpec {
    chapter_id: u32,
    display_name: &'static str,
    include_event: bool,
    only_quartz_milestones: bool,
    auto_route_mode: MainInterludeRouteMode,
    gimmick_note: &'static str,
}

const MAIN_INTERLUDE_SPECS: &[MainInterludeSpec] = &[
    MainInterludeSpec {
        chapter_id: 8354,
        display_name: "圣诞节2018（冥界的圣诞快乐）",
        include_event: true,
        only_quartz_milestones: false,
        auto_route_mode: MainInterludeRouteMode::GateList,
        gimmick_note: "迦勒底之门单列表剧情关，支持全自动队列或当前列表推进",
    },
    MainInterludeSpec {
        chapter_id: 9135,
        display_name: "非灵长生存圈 通古斯卡·圣域",
        include_event: false,
        only_quartz_milestones: false,
        auto_route_mode: MainInterludeRouteMode::SingleMap,
        gimmick_note: "单图多地点主线剧情（已排除 40 AP 讨伐战），支持全自动跨地点寻路",
    },
    MainInterludeSpec {
        chapter_id: 9189,
        display_name: "幸福累计都市 迪拜",
        include_event: true,
        only_quartz_milestones: false,
        auto_route_mode: MainInterludeRouteMode::SingleMap,
        gimmick_note: "单图主线与观光剧情关，支持全自动跨地点寻路",
    },
    MainInterludeSpec {
        chapter_id: 9088,
        display_name: "深海电脑乐土 SE.RA.PH",
        include_event: true,
        only_quartz_milestones: false,
        auto_route_mode: MainInterludeRouteMode::ListOnly,
        gimmick_note: "多层地图与 KP 机关；请手动切层或点开地点列表后用当前列表推进",
    },
    MainInterludeSpec {
        chapter_id: 9145,
        display_name: "虚数大海战 幻想急航（凹型虚数怪理 幻想海沟）",
        include_event: false,
        only_quartz_milestones: false,
        auto_route_mode: MainInterludeRouteMode::ListOnly,
        gimmick_note: "仅推进已开放的剧情关。点数不足时请用左上角声呐扫描「+」格子或清理探查点，再重新核对并继续",
    },
    MainInterludeSpec {
        chapter_id: 9136,
        display_name: "德川回天迷宫 大奥",
        include_event: false,
        only_quartz_milestones: true,
        auto_route_mode: MainInterludeRouteMode::ListOnly,
        gimmick_note: "迷宫格需手动选路，仅列圣晶石节点；打开房间列表后可自动推剧情",
    },
];

fn sort_quests_by_dependencies(
    mut quests: Vec<ChapterClearQuest>,
    dependencies: &HashMap<u32, &[u32]>,
) -> Result<Vec<ChapterClearQuest>, String> {
    quests.sort_by_key(|q| q.quest_id);
    quests.dedup_by_key(|q| q.quest_id);
    let ids: std::collections::HashSet<_> = quests.iter().map(|q| q.quest_id).collect();
    let mut sorted = Vec::with_capacity(quests.len());
    while !quests.is_empty() {
        let Some(index) = quests.iter().position(|q| {
            dependencies
                .get(&q.quest_id)
                .into_iter()
                .flat_map(|deps| deps.iter())
                .all(|d| {
                    !ids.contains(d)
                        || sorted
                            .iter()
                            .any(|done: &ChapterClearQuest| done.quest_id == *d)
                })
        }) else {
            return Err("关卡目录中的解锁依赖循环，请刷新目录".into());
        };
        sorted.push(quests.remove(index));
    }
    Ok(sorted)
}

impl Guide {
    pub(super) fn clear_plan(&self, id: u32) -> Result<ChapterClearPlan, String> {
        let now = chrono::Utc::now().timestamp();
        let rows: Vec<_> = self
            .quests
            .iter()
            .filter(|q| {
                q.chapter_id == id
                    && q.kind == "free"
                    && q.reward_count.is_some()
                    && !q.clear_dependencies.contains(&q.id)
                    && q.opened_at <= now
                    && (q.closed_at <= 0 || now < q.closed_at)
            })
            .collect();
        let first = rows
            .first()
            .ok_or("此章节没有当前开放的自由关首通圣晶石任务，请刷新目录")?;
        let free_ids: std::collections::HashSet<_> = rows.iter().map(|q| q.id).collect();
        let quests: Vec<_> = rows
            .iter()
            .map(|q| ChapterClearQuest {
                quest_id: q.id,
                clear_dependencies: q
                    .clear_dependencies
                    .iter()
                    .copied()
                    .filter(|dep| free_ids.contains(dep))
                    .collect(),
                name: q.name.clone(),
                spot: q.spot.clone(),
                phase_count: q.phase_count,
                reward_count: q.reward_count,
                recommend_lv: q.recommend_lv,
                no_battle: q.no_battle,
                no_continue: q.no_continue,
                battle_intel: q.battle_intel.clone(),
            })
            .collect();
        let dependencies: HashMap<u32, &[u32]> = rows
            .iter()
            .map(|q| (q.id, q.clear_dependencies.as_slice()))
            .collect();
        let quests = sort_quests_by_dependencies(quests, &dependencies)?;
        let long_name = self.map_for_quest(first.id).map(|m| m.long_name.as_str());
        Ok(ChapterClearPlan {
            chapter_id: id,
            chapter_name: chapter_display_name(id, &first.war, long_name),
            quests,
        })
    }

    pub(super) fn main_interlude_plan(&self, id: u32) -> Result<MainInterludePlan, String> {
        let spec = MAIN_INTERLUDE_SPECS
            .iter()
            .find(|s| s.chapter_id == id)
            .ok_or("此章节不在主线物语白名单内")?;
        let now = chrono::Utc::now().timestamp();
        let rows: Vec<_> = self
            .quests
            .iter()
            .filter(|q| {
                q.chapter_id == id
                    && q.opened_at <= now
                    && (q.closed_at <= 0 || now < q.closed_at)
                    && !q.clear_dependencies.contains(&q.id)
                    && q.ap.is_some_and(|ap| ap < 999)
                    && (q.kind == "main" || (spec.include_event && q.kind == "event"))
                    && (!spec.only_quartz_milestones || q.reward_count.is_some())
            })
            .collect();
        if rows.is_empty() {
            return Err("目录中未找到此主线物语的开放剧情关卡，请刷新目录".into());
        }
        let ids: std::collections::HashSet<u32> = rows.iter().map(|q| q.id).collect();
        let quests: Vec<_> = rows
            .iter()
            .map(|q| ChapterClearQuest {
                quest_id: q.id,
                clear_dependencies: q
                    .clear_dependencies
                    .iter()
                    .copied()
                    .filter(|id| ids.contains(id))
                    .collect(),
                name: q.name.clone(),
                spot: q.spot.clone(),
                phase_count: q.phase_count,
                reward_count: q.reward_count,
                recommend_lv: q.recommend_lv,
                no_battle: q.no_battle,
                no_continue: q.no_continue,
                battle_intel: q.battle_intel.clone(),
            })
            .collect();
        let dependencies: HashMap<u32, &[u32]> = rows
            .iter()
            .map(|q| (q.id, q.clear_dependencies.as_slice()))
            .collect();
        let quests = sort_quests_by_dependencies(quests, &dependencies)?;
        let quartz_total = quests.iter().filter_map(|q| q.reward_count).sum();
        Ok(MainInterludePlan {
            chapter_id: id,
            chapter_name: spec.display_name.into(),
            auto_route_mode: spec.auto_route_mode,
            gimmick_note: spec.gimmick_note.into(),
            quartz_total,
            quests,
        })
    }

    pub(super) fn main_interludes(&self) -> MainInterludeCatalog {
        let chapters = MAIN_INTERLUDE_SPECS
            .iter()
            .filter_map(|spec| {
                let plan = self.main_interlude_plan(spec.chapter_id).ok()?;
                Some(MainInterludeSummary {
                    id: plan.chapter_id,
                    name: plan.chapter_name,
                    quest_count: plan.quests.len(),
                    quartz_total: plan.quartz_total,
                    auto_route_mode: plan.auto_route_mode,
                    gimmick_note: plan.gimmick_note,
                })
            })
            .collect();
        MainInterludeCatalog {
            chapters,
            updated: self.updated,
            data_pack: None,
        }
    }

    pub(super) fn free_chapters(&self) -> FreeChapters {
        let ids: std::collections::BTreeSet<_> = self
            .quests
            .iter()
            .filter(|q| q.chapter_id > 0)
            .map(|q| q.chapter_id)
            .collect();
        FreeChapters {
            chapters: ids
                .into_iter()
                .filter_map(|id| self.clear_plan(id).ok())
                .map(|p| FreeChapter {
                    id: p.chapter_id,
                    name: p.chapter_name,
                    quest_count: p.quests.len(),
                })
                .collect(),
            updated: self.updated,
            data_pack: None,
        }
    }

    pub(super) fn clear_queue_plans(
        &self,
        chapter_ids: &[u32],
    ) -> Result<Vec<ChapterClearPlan>, String> {
        let mut seen = std::collections::HashSet::new();
        let mut plans = Vec::new();
        for &id in chapter_ids {
            if id == 0 || !seen.insert(id) {
                continue;
            }
            if let Ok(plan) = self.clear_plan(id) {
                if !plan.quests.is_empty() {
                    plans.push(plan);
                }
            }
        }
        if plans.is_empty() {
            return Err("所选章节均没有当前开放的自由关首通圣晶石任务，请刷新目录".into());
        }
        Ok(plans)
    }

    pub(super) fn zero_ap_queue_preset(
        &self,
        claimed_quest_ids: &std::collections::HashSet<u32>,
    ) -> ZeroApQueuePreset {
        self.queue_preset(&PART2_TO_OC4, claimed_quest_ids)
    }

    pub(super) fn free_queue_presets(
        &self,
        claimed_quest_ids: &std::collections::HashSet<u32>,
    ) -> Vec<ZeroApQueuePreset> {
        [&PART1, &PART15, &PART2_TO_OC4]
            .into_iter()
            .map(|queue| self.queue_preset(queue, claimed_quest_ids))
            .filter(|preset| !preset.chapters.is_empty())
            .collect()
    }

    fn queue_preset(
        &self,
        queue: &FreeQueue,
        claimed_quest_ids: &std::collections::HashSet<u32>,
    ) -> ZeroApQueuePreset {
        let mut chapters = Vec::new();
        let mut chapter_ids = Vec::new();
        let mut total_quests = 0usize;
        let mut claimed_quests = 0usize;
        for &id in queue.chapter_ids {
            let Ok(plan) = self.clear_plan(id) else {
                continue;
            };
            if plan.quests.is_empty() {
                continue;
            }
            let quest_count = plan.quests.len();
            let claimed_count = plan
                .quests
                .iter()
                .filter(|q| claimed_quest_ids.contains(&q.quest_id))
                .count();
            total_quests += quest_count;
            claimed_quests += claimed_count;
            chapter_ids.push(id);
            chapters.push(ZeroApQueuePresetChapter {
                id,
                name: plan.chapter_name,
                quest_count,
                claimed_count,
                group: match id {
                    ..=199 => "part1",
                    200..=299 => "part15",
                    300..=399 => "part2",
                    _ => "ordealCall",
                }
                .into(),
            });
        }
        ZeroApQueuePreset {
            preset_id: queue.id.into(),
            label: format!(
                "{}（{} 章 · {} 关）",
                queue.label,
                chapters.len(),
                total_quests
            ),
            chapter_ids,
            total_quests,
            claimed_quests,
            chapters,
        }
    }
}

pub(super) async fn ensure_clear_catalog(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    refresh: bool,
) -> Result<Option<pack::DataPackStatus>, String> {
    pack::ensure_loaded_guide(app, cache, refresh, 3).await
}

const LB7_NOTE: &str = "LB7 黄金树海纪行含 132 关禁续关，涉及特殊远征与昼夜机制，仅支持手动推进";

fn story_era(id: u32) -> Option<MainStoryEra> {
    match id {
        100..=108 => Some(MainStoryEra::Part1),
        201..=204 => Some(MainStoryEra::Part15),
        300..=311 => Some(MainStoryEra::Part2),
        400..=405 => Some(MainStoryEra::OrdealCall),
        _ => None,
    }
}

pub(crate) fn validate_story_push_chapter(id: u32) -> Result<(), String> {
    match id {
        311 => Err(LB7_NOTE.into()),
        0 => Ok(()),
        _ if story_era(id).is_some() => Ok(()),
        _ => Err("不支持自动推进该主线章节".into()),
    }
}

impl Guide {
    pub(super) fn main_story_chapters(&self) -> Result<MainStoryCatalog, String> {
        let mut chapters = Vec::new();
        let ids: std::collections::BTreeSet<_> = self
            .quests
            .iter()
            .filter(|q| story_era(q.chapter_id).is_some() && q.kind == "main")
            .map(|q| q.chapter_id)
            .collect();
        for id in ids {
            let Some(plan) = self.open_story_plan(id)? else {
                continue;
            };
            chapters.push(MainStorySummary {
                era: plan.era,
                id,
                name: plan.chapter_name,
                quest_count: plan.quests.len(),
                total_ap: plan.quests.iter().filter_map(|q| q.ap).sum(),
                special_count: plan.quests.iter().filter(|q| q.special_quest).count(),
                route_mode: plan.route_mode,
                gimmick_note: plan.gimmick_note,
            });
        }
        Ok(MainStoryCatalog {
            chapters,
            updated: self.updated,
            data_pack: None,
        })
    }

    pub(super) fn main_story_plan(&self, id: u32) -> Result<MainStoryPlan, String> {
        self.open_story_plan(id)?
            .ok_or_else(|| "未找到当前开放的主线剧情关，请刷新目录".into())
    }

    fn open_story_plan(&self, id: u32) -> Result<Option<MainStoryPlan>, String> {
        let era = story_era(id).ok_or("该章节不在主线推进目录内")?;
        let now = chrono::Utc::now().timestamp();
        let rows: Vec<_> = self
            .quests
            .iter()
            .filter(|q| {
                q.chapter_id == id
                    && q.kind == "main"
                    && q.ap.is_some_and(|ap| ap < 999)
                    && q.opened_at <= now
                    && (q.closed_at <= 0 || now < q.closed_at)
                    && !q.clear_dependencies.contains(&q.id)
            })
            .collect();
        let Some(first) = rows.first() else {
            return Ok(None);
        };
        let map = self.map_for_quest(first.id);
        let chapter_name = chapter_display_name(id, &first.war, map.map(|m| m.long_name.as_str()));
        let (route_mode, note) = match id {
            311 => (MainStoryRouteMode::ManualOnly, LB7_NOTE),
            108 => (
                MainStoryRouteMode::SingleMap,
                "终局特异点含魔神柱与盖提亚高难战，请提前确认专用队伍",
            ),
            _ if map.is_none_or(|m| m.width == 0 && m.height == 0) => (
                MainStoryRouteMode::ListOnly,
                "列表章节，请在对应剧情列表核对节次",
            ),
            _ => (
                MainStoryRouteMode::SingleMap,
                "按目录地点寻路，无法确认时请手动打开目标列表",
            ),
        };
        let dependencies = rows
            .iter()
            .map(|q| (q.id, q.clear_dependencies.as_slice()))
            .collect();
        let costs: HashMap<_, _> = rows.iter().map(|q| (q.id, q.ap)).collect();
        let quests = rows
            .into_iter()
            .map(|q| ChapterClearQuest {
                quest_id: q.id,
                clear_dependencies: q
                    .clear_dependencies
                    .iter()
                    .copied()
                    .filter(|d| costs.contains_key(d))
                    .collect(),
                name: q.name.clone(),
                spot: q.spot.clone(),
                phase_count: q.phase_count,
                reward_count: q.reward_count,
                recommend_lv: q.recommend_lv,
                no_battle: q.no_battle,
                no_continue: q.no_continue,
                battle_intel: q.battle_intel.clone(),
            })
            .collect();
        let quests = sort_quests_by_dependencies(quests, &dependencies)?
            .into_iter()
            .map(|quest| MainStoryQuest {
                ap: costs[&quest.quest_id],
                special_quest: crate::commands::automation::is_special_story_quest_entry(&quest),
                manual_only: route_mode == MainStoryRouteMode::ManualOnly,
                quest,
            })
            .collect();
        Ok(Some(MainStoryPlan {
            chapter_id: id,
            chapter_name,
            era,
            route_mode,
            gimmick_note: note.into(),
            quests,
        }))
    }
}

#[cfg(test)]
mod main_story_tests {
    use super::*;

    #[test]
    fn bundled_story_catalog_matches_approved_eras_and_open_dependency_order() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/data-pack");
        let (guide, _) = pack::verify_and_decode_pack(&dir).unwrap();
        let catalog = guide.main_story_chapters().unwrap();
        let expected: Vec<_> = (100..=108)
            .chain(201..=204)
            .chain(300..=311)
            .chain(400..=405)
            .collect();
        assert_eq!(
            catalog.chapters.iter().map(|s| s.id).collect::<Vec<_>>(),
            expected
        );
        for summary in catalog.chapters {
            let plan = guide.main_story_plan(summary.id).unwrap();
            assert_eq!(summary.quest_count, plan.quests.len());
            let mut seen = std::collections::HashSet::new();
            for entry in &plan.quests {
                assert!(entry.ap.is_some_and(|ap| ap < 999));
                assert_eq!(entry.manual_only, summary.id == 311);
                assert!(entry
                    .quest
                    .clear_dependencies
                    .iter()
                    .all(|d| seen.contains(d)));
                assert!(seen.insert(entry.quest.quest_id));
                assert!(guide
                    .quests
                    .iter()
                    .any(|q| q.id == entry.quest.quest_id && q.kind == "main"));
            }
            if summary.id == 108 {
                assert!(summary.gimmick_note.contains("盖提亚"));
            }
            if summary.id == 311 {
                assert_eq!(summary.route_mode, MainStoryRouteMode::ManualOnly);
                assert!(summary.gimmick_note.contains("132"));
                assert!(validate_story_push_chapter(311).is_err());
            } else {
                validate_story_push_chapter(summary.id).unwrap();
            }
        }
        assert!(validate_story_push_chapter(0).is_ok());
        assert!(guide.main_story_plan(9135).is_err());
        assert!(guide.main_interlude_plan(100).is_err());
    }
}
