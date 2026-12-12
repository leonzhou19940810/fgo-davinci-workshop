//! Structured battle intelligence for CN quests (Break bars, classes, traits, CN restrictions, hints).
//!
//! Pre-bundled offline in `cn-v1.json.gz` for Main Interludes, open High-Difficulty/Grand quests,
//! and Main Story Boss stages; also fetched and cached on demand for any other quest in the catalog
//! via Atlas Academy CN + same-ID JP phase payloads (the same open source used by Chaldea).

use super::{pack, Guide, QuestGuideCache};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

const ATLAS_CN_SVT_URL: &str = "https://api.atlasacademy.io/export/CN/basic_svt.json";
const ATLAS_NICE_QUEST_BASE: &str = "https://api.atlasacademy.io/nice";
const MAX_ON_DEMAND_PHASES: u32 = 6;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuestBossSummary {
    pub name: String,
    pub class_name: String,
    #[serde(default)]
    pub hp_bars: Vec<u64>,
    #[serde(default)]
    pub traits: Vec<String>,
    #[serde(default)]
    pub from_call_deck: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuestBattleIntel {
    #[serde(default)]
    pub special_reasons: Vec<String>,
    #[serde(default)]
    pub enemy_classes: Vec<String>,
    #[serde(default)]
    pub max_break_bars: u32,
    #[serde(default)]
    pub max_enemy_hp: u64,
    #[serde(default)]
    pub bosses: Vec<QuestBossSummary>,
    #[serde(default)]
    pub restrictions: Vec<String>,
    #[serde(default)]
    pub support_only: bool,
    #[serde(default)]
    pub disable_continue: bool,
    #[serde(default)]
    pub disable_command_spells: bool,
    #[serde(default)]
    pub disable_master_skills: bool,
    #[serde(default)]
    pub has_field_gimmick: bool,
    #[serde(default)]
    pub has_call_deck: bool,
    #[serde(default)]
    pub field_traits: Vec<String>,
    #[serde(default)]
    pub hints: Vec<String>,
    #[serde(default)]
    pub phase_summaries: Vec<String>,
}

fn class_to_cn(raw: &str) -> Option<&'static str> {
    Some(match raw {
        "saber" => "剑",
        "archer" => "弓",
        "lancer" => "枪",
        "rider" => "骑",
        "caster" => "术",
        "assassin" => "暗",
        "berserker" => "狂",
        "shielder" => "盾",
        "ruler" => "裁",
        "avenger" => "仇",
        "moonCancer" => "月",
        "alterEgo" => "丑",
        "foreigner" => "降",
        "pretender" => "伪",
        "beast" | "beastEresh" | "unBeast" => "兽",
        "beastI" => "兽Ⅰ",
        "beastII" => "兽Ⅱ",
        "beastIIIR" => "兽Ⅲ/R",
        "beastIIIL" => "兽Ⅲ/L",
        "beastIV" => "兽Ⅳ",
        "grandGraph" => "冠",
        "unknown" => "特殊",
        _ => return None,
    })
}

fn field_trait_to_cn(raw: &str) -> Option<&'static str> {
    Some(match raw {
        "fieldSunlight" => "阳光照射",
        "fieldShore" => "水边",
        "fieldCity" => "都市",
        "fieldForest" => "森林",
        "fieldBurning" => "燃烧",
        "fieldDarkness" => "暗黑",
        "fieldAir" => "空中",
        "fieldNight" => "夜间",
        "fieldUnderground" => "地下",
        "fieldImaginarySpace" | "fieldVoidSpace" => "虚数空间",
        "fieldSnow" => "雪原",
        "fieldDesert" => "沙漠",
        "fieldShadow" => "影之国",
        _ => return None,
    })
}

const ENEMY_TRAIT_PRIORITY: &[(&str, &str)] = &[
    ("divine", "神性"),
    ("dragon", "龙"),
    ("demonic", "魔性"),
    ("demonicBeast", "魔兽"),
    ("wildbeast", "猛兽"),
    ("superGiant", "超巨大"),
    ("giant", "巨大"),
    ("threatToHumanity", "人类威胁"),
    ("king", "王"),
    ("undead", "死灵"),
    ("mechanical", "机械"),
    ("fairy", "妖精"),
    ("roman", "罗马"),
    ("arthur", "亚瑟"),
    ("genderMale", "男性"),
    ("genderFemale", "女性"),
    ("attributeSky", "天"),
    ("attributeEarth", "地"),
    ("attributeHuman", "人"),
    ("attributeStar", "星"),
    ("attributeBeast", "兽"),
    ("alignmentChaotic", "混沌"),
    ("alignmentEvil", "恶"),
    ("alignmentGood", "善"),
    ("alignmentLawful", "秩序"),
    ("servant", "从者"),
];

fn has_kana(text: &str) -> bool {
    text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c))
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if !value.is_empty() && !list.iter().any(|item| item == value) {
        list.push(value.to_owned());
    }
}

fn clean_hint(raw: &str) -> String {
    let compact = raw
        .replace('\r', "")
        .replace('\u{3000}', " ")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = compact.chars();
    let head: String = chars.by_ref().take(259).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn resolve_enemy_name(enemy: &Value, svt_names: &HashMap<u32, String>) -> String {
    let raw = enemy
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let svt_id = enemy
        .get("svt")
        .and_then(|s| s.get("id"))
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok());
    if let Some(cn) = svt_id.and_then(|id| svt_names.get(&id)) {
        if raw.is_empty() || has_kana(raw) {
            return cn.clone();
        }
        if raw != cn && !raw.contains(cn.as_str()) {
            return format!("{raw}（{cn}）");
        }
        return raw.to_owned();
    }
    if !raw.is_empty() {
        return raw.to_owned();
    }
    enemy
        .get("svt")
        .and_then(|s| s.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("未知敌人")
        .to_owned()
}

fn extract_enemy_traits(enemy: &Value) -> Vec<String> {
    let mut raw_set = HashSet::new();
    for arr in [
        enemy.get("traits").and_then(Value::as_array),
        enemy
            .get("svt")
            .and_then(|s| s.get("traits"))
            .and_then(Value::as_array),
    ]
    .into_iter()
    .flatten()
    {
        for item in arr {
            if let Some(name) = item.get("name").and_then(Value::as_str) {
                raw_set.insert(name);
            }
        }
    }
    let mut picked = Vec::new();
    for &(key, label) in ENEMY_TRAIT_PRIORITY {
        if raw_set.contains(key) {
            push_unique(&mut picked, label);
            if picked.len() >= 6 {
                break;
            }
        }
    }
    picked
}

pub(super) fn extract_quest_battle_intel(
    quest_name: &str,
    recommend_lv: Option<u32>,
    cn_phases: &[Value],
    jp_phases: &[Value],
    svt_names: &HashMap<u32, String>,
) -> Option<QuestBattleIntel> {
    let mut enemy_classes = Vec::new();
    let mut restrictions = Vec::new();
    let mut field_traits = Vec::new();
    let mut hints = Vec::new();
    let mut phase_summaries = Vec::new();
    let mut boss_candidates: Vec<(QuestBossSummary, u64)> = Vec::new();

    let mut max_break_bars: u32 = 0;
    let mut max_enemy_hp: u64 = 0;
    let mut max_single_bar_hp: u64 = 0;
    let mut support_only = false;
    let mut disable_continue = false;
    let mut disable_command_spells = false;
    let mut disable_master_skills = false;
    let mut has_field_gimmick = false;
    let mut has_call_deck = false;
    let mut saw_any = false;

    let mut inspect_meta = |doc: &Value, is_cn: bool| {
        if !doc.is_object() {
            return;
        }
        saw_any = true;
        if let Some(flags) = doc.get("flags").and_then(Value::as_array) {
            for f in flags.iter().filter_map(Value::as_str) {
                match f {
                    "supportOnlyForceBattle" | "onlyUseQuestSupport" => support_only = true,
                    "noContinue" => disable_continue = true,
                    "disableCommandSpeel" | "disableCommandSpell" => disable_command_spells = true,
                    "disableMasterSkill" | "hideMaster" => disable_master_skills = true,
                    _ => {}
                }
            }
        }
        if doc.get("isNpcOnly").and_then(Value::as_bool) == Some(true) {
            support_only = true;
        }
        if is_cn {
            if let Some(rests) = doc.get("restrictions").and_then(Value::as_array) {
                for item in rests {
                    let msg = item
                        .get("noticeMessage")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && *s != "0")
                        .or_else(|| {
                            item.get("restriction")
                                .and_then(|r| r.get("name"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty() && *s != "0")
                        });
                    if let Some(msg) = msg {
                        push_unique(&mut restrictions, msg);
                    }
                }
            }
            if let Some(arr) = doc.get("hints").and_then(Value::as_array) {
                for h in arr {
                    if hints.len() >= 2 {
                        break;
                    }
                    if let Some(raw) = h.get("message").and_then(Value::as_str) {
                        let cleaned = clean_hint(raw);
                        if !cleaned.is_empty() {
                            push_unique(&mut hints, &cleaned);
                        }
                    }
                }
            }
        }
        if let Some(inds) = doc.get("individuality").and_then(Value::as_array) {
            for ind in inds {
                if let Some(label) = ind
                    .get("name")
                    .and_then(Value::as_str)
                    .and_then(field_trait_to_cn)
                {
                    push_unique(&mut field_traits, label);
                }
            }
        }
        if let Some(stages) = doc.get("stages").and_then(Value::as_array) {
            for st in stages {
                if st
                    .get("fieldAis")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
                {
                    has_field_gimmick = true;
                }
                if st
                    .get("call")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
                {
                    has_call_deck = true;
                }
            }
        }
    };

    for cn in cn_phases {
        inspect_meta(cn, true);
    }
    for jp in jp_phases {
        inspect_meta(jp, false);
    }

    if restrictions.is_empty() {
        for jp in jp_phases {
            if let Some(rests) = jp.get("restrictions").and_then(Value::as_array) {
                for item in rests {
                    let msg = item
                        .get("noticeMessage")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && *s != "0")
                        .or_else(|| {
                            item.get("restriction")
                                .and_then(|r| r.get("name"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty() && *s != "0")
                        });
                    if let Some(msg) = msg {
                        push_unique(&mut restrictions, msg);
                    }
                }
            }
        }
    }

    let stage_sources = if !jp_phases.is_empty() {
        jp_phases
    } else {
        cn_phases
    };
    let multi_phase = stage_sources
        .iter()
        .filter(|p| {
            p.get("stages")
                .and_then(Value::as_array)
                .is_some_and(|s| !s.is_empty())
        })
        .count()
        > 1;

    for doc in stage_sources {
        let Some(stages) = doc.get("stages").and_then(Value::as_array) else {
            continue;
        };
        if stages.is_empty() {
            continue;
        }
        let mut phase_classes = Vec::new();
        let mut phase_max_bars: u32 = 0;
        let mut phase_waves: usize = 0;

        for stage in stages {
            let Some(enemies) = stage.get("enemies").and_then(Value::as_array) else {
                continue;
            };
            if !enemies.is_empty() {
                phase_waves += 1;
            }
            let mut shift_queues: HashMap<u64, VecDeque<u64>> = HashMap::new();
            for e in enemies {
                if e.get("deck").and_then(Value::as_str) == Some("shift") {
                    if let (Some(npc_id), Some(hp)) = (
                        e.get("npcId").and_then(Value::as_u64),
                        e.get("hp").and_then(Value::as_u64).filter(|&v| v > 0),
                    ) {
                        shift_queues.entry(npc_id).or_default().push_back(hp);
                    }
                }
            }
            for e in enemies {
                let deck = e.get("deck").and_then(Value::as_str).unwrap_or("");
                if deck != "enemy" && deck != "call" {
                    continue;
                }
                let from_call_deck = deck == "call";
                if from_call_deck {
                    has_call_deck = true;
                }
                let mut hp_bars = Vec::new();
                if let Some(base_hp) = e.get("hp").and_then(Value::as_u64).filter(|&v| v > 0) {
                    hp_bars.push(base_hp);
                }
                if let Some(shifts) = e
                    .get("enemyScript")
                    .and_then(|s| s.get("shift"))
                    .and_then(Value::as_array)
                {
                    for sid in shifts.iter().filter_map(Value::as_u64) {
                        if let Some(hp) = shift_queues.get_mut(&sid).and_then(VecDeque::pop_front) {
                            hp_bars.push(hp);
                        }
                    }
                }
                let bars = hp_bars.len() as u32;
                let total_hp: u64 = hp_bars.iter().copied().sum();
                let top_bar: u64 = hp_bars.iter().copied().max().unwrap_or(0);
                max_break_bars = max_break_bars.max(bars);
                phase_max_bars = phase_max_bars.max(bars);
                max_enemy_hp = max_enemy_hp.max(total_hp);
                max_single_bar_hp = max_single_bar_hp.max(top_bar);

                let raw_class = e
                    .get("svt")
                    .and_then(|s| s.get("className"))
                    .and_then(Value::as_str)
                    .or_else(|| e.get("className").and_then(Value::as_str))
                    .unwrap_or("");
                let cn_class = class_to_cn(raw_class);
                if let Some(label) = cn_class {
                    push_unique(&mut enemy_classes, label);
                    push_unique(&mut phase_classes, label);
                }

                let role = e.get("roleType").and_then(Value::as_str).unwrap_or("");
                let is_notable = bars >= 2
                    || role == "danger"
                    || (role == "servant" && total_hp >= 60_000)
                    || total_hp >= 120_000
                    || (from_call_deck && (bars >= 2 || total_hp >= 100_000));
                if is_notable && !hp_bars.is_empty() {
                    boss_candidates.push((
                        QuestBossSummary {
                            name: resolve_enemy_name(e, svt_names),
                            class_name: cn_class.unwrap_or("特殊").to_owned(),
                            hp_bars,
                            traits: extract_enemy_traits(e),
                            from_call_deck,
                        },
                        total_hp,
                    ));
                }
            }
        }

        if phase_waves > 0 && phase_summaries.len() < 4 {
            let mut parts = Vec::new();
            if multi_phase {
                if let Some(p) = doc.get("phase").and_then(Value::as_u64) {
                    parts.push(format!("阶段{p}"));
                }
            }
            parts.push(format!("{phase_waves}波"));
            if !phase_classes.is_empty() {
                parts.push(
                    phase_classes
                        .iter()
                        .take(4)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("/"),
                );
            }
            if phase_max_bars >= 2 {
                parts.push(format!("Break {phase_max_bars}管"));
            }
            push_unique(&mut phase_summaries, &parts.join(" · "));
        }
    }

    if !saw_any {
        return None;
    }

    boss_candidates.sort_by(|a, b| {
        b.0.hp_bars
            .len()
            .cmp(&a.0.hp_bars.len())
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.name.cmp(&b.0.name))
    });
    let mut bosses = Vec::new();
    let mut seen_bosses = HashSet::new();
    for (boss, _) in boss_candidates {
        let key = format!(
            "{}|{}|{:?}|{}",
            boss.name, boss.class_name, boss.hp_bars, boss.from_call_deck
        );
        if seen_bosses.insert(key) {
            bosses.push(boss);
            if bosses.len() >= 4 {
                break;
            }
        }
    }

    let mut special_reasons = Vec::new();
    let rec_lv = recommend_lv.unwrap_or(0);
    if quest_name.contains("高难") {
        push_unique(&mut special_reasons, "高难度关卡");
    }
    if disable_continue {
        push_unique(&mut special_reasons, "不可续关");
    }
    if max_break_bars >= 3 {
        push_unique(&mut special_reasons, &format!("Break {max_break_bars}管"));
    } else if max_break_bars == 2 && max_enemy_hp >= 300_000 {
        push_unique(&mut special_reasons, "Break 2管强敌");
    }
    if max_enemy_hp >= 450_000 || max_single_bar_hp >= 250_000 {
        push_unique(&mut special_reasons, "超高血量 Boss");
    }
    if support_only && (max_break_bars >= 2 || disable_command_spells || max_enemy_hp >= 200_000) {
        push_unique(&mut special_reasons, "固定助战强敌");
    }
    if (disable_command_spells || disable_master_skills)
        && (max_break_bars >= 2 || max_enemy_hp >= 150_000)
    {
        push_unique(&mut special_reasons, "禁用令咒/御主技能");
    }
    if !restrictions.is_empty() && (max_break_bars >= 2 || max_enemy_hp >= 150_000 || rec_lv >= 85) {
        push_unique(&mut special_reasons, "编队限制");
    }
    if special_reasons.is_empty()
        && (rec_lv >= 90
            || ["攻略战", "决战", "强敌", "终战", "魔神柱"]
                .iter()
                .any(|kw| quest_name.contains(kw)))
    {
        push_unique(&mut special_reasons, "高难/关键战");
    }

    let has_content = !special_reasons.is_empty()
        || !enemy_classes.is_empty()
        || !bosses.is_empty()
        || !restrictions.is_empty()
        || !field_traits.is_empty()
        || !hints.is_empty()
        || !phase_summaries.is_empty();
    if !has_content {
        return None;
    }

    Some(QuestBattleIntel {
        special_reasons,
        enemy_classes,
        max_break_bars,
        max_enemy_hp,
        bosses,
        restrictions,
        support_only,
        disable_continue,
        disable_command_spells,
        disable_master_skills,
        has_field_gimmick,
        has_call_deck,
        field_traits,
        hints,
        phase_summaries,
    })
}

async fn fetch_optional_json(client: &reqwest::Client, url: &str) -> Result<Option<Value>, String> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("读取关卡情报失败：{e}"))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let response = response
        .error_for_status()
        .map_err(|e| format!("关卡情报接口异常：{e}"))?;
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("读取关卡情报响应失败：{e}"))?;
    let val: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("解析关卡情报失败：{e}"))?;
    Ok(Some(val))
}

async fn load_svt_names(cache: &QuestGuideCache, client: &reqwest::Client) -> HashMap<u32, String> {
    {
        let guard = cache.svt_names.lock().await;
        if let Some(existing) = guard.as_ref() {
            return existing.clone();
        }
    }
    let map = match fetch_optional_json(client, ATLAS_CN_SVT_URL).await {
        Ok(Some(Value::Array(items))) => items
            .into_iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_u64().and_then(|v| u32::try_from(v).ok())?;
                let name = item.get("name")?.as_str()?.trim();
                (!name.is_empty()).then(|| (id, name.to_owned()))
            })
            .collect::<HashMap<_, _>>(),
        _ => HashMap::new(),
    };
    if !map.is_empty() {
        *cache.svt_names.lock().await = Some(map.clone());
    }
    map
}

pub(super) fn merge_preserved_pack_metadata(fresh: &mut Guide, previous: &Guide) {
    if fresh.chapter_aliases.is_empty() && !previous.chapter_aliases.is_empty() {
        fresh.chapter_aliases = previous.chapter_aliases.clone();
    }
    let intel_map: HashMap<u32, &QuestBattleIntel> = previous
        .quests
        .iter()
        .filter_map(|q| q.battle_intel.as_ref().map(|intel| (q.id, intel)))
        .collect();
    if intel_map.is_empty() {
        return;
    }
    let mut merged = 0usize;
    for row in &mut fresh.quests {
        if row.battle_intel.is_none() {
            if let Some(intel) = intel_map.get(&row.id) {
                row.battle_intel = Some((*intel).clone());
                if intel.disable_continue {
                    row.no_continue = true;
                }
                merged += 1;
            }
        }
    }
    if merged > 0 {
        fresh.version = fresh.version.max(5);
    }
}

/// Returns pre-bundled offline battle intel immediately when present; otherwise fetches CN + JP
/// phase payloads from Atlas Academy on demand and caches the result in memory.
pub(super) async fn load_cn_quest_battle_intel(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    quest_id: u32,
) -> Result<Option<QuestBattleIntel>, String> {
    pack::ensure_loaded_guide(app, cache, false, 1).await?;

    let (quest_name, recommend_lv, phase_count, bundled_intel) = {
        let memory = cache.inner.lock().await;
        let row = memory
            .as_ref()
            .and_then(|g| g.quests.iter().find(|q| q.id == quest_id));
        match row {
            Some(r) => (
                r.name.clone(),
                r.recommend_lv,
                r.phase_count.unwrap_or(1),
                r.battle_intel.clone(),
            ),
            None => (String::new(), None, 1, None),
        }
    };
    if let Some(intel) = bundled_intel {
        return Ok(Some(intel));
    }
    {
        let live = cache.live_intel.lock().await;
        if let Some(cached) = live.get(&quest_id) {
            return Ok(cached.clone());
        }
    }

    let client = reqwest::Client::builder()
        .user_agent("mash-quest-intel/1.0")
        .build()
        .map_err(|e| e.to_string())?;
    let svt_names = load_svt_names(&cache, &client).await;

    let max_phase = phase_count.clamp(1, MAX_ON_DEMAND_PHASES);
    let mut cn_phases = Vec::new();
    let mut jp_phases = Vec::new();
    for phase in 1..=max_phase {
        let cn_url = format!("{ATLAS_NICE_QUEST_BASE}/CN/quest/{quest_id}/{phase}");
        let jp_url = format!("{ATLAS_NICE_QUEST_BASE}/JP/quest/{quest_id}/{phase}");
        let (cn_res, jp_res) = tokio::join!(
            fetch_optional_json(&client, &cn_url),
            fetch_optional_json(&client, &jp_url),
        );
        if let Ok(Some(cn)) = cn_res {
            cn_phases.push(cn);
        }
        if let Ok(Some(jp)) = jp_res {
            jp_phases.push(jp);
        }
    }

    let intel = extract_quest_battle_intel(
        &quest_name,
        recommend_lv,
        &cn_phases,
        &jp_phases,
        &svt_names,
    );
    cache.live_intel.lock().await.insert(quest_id, intel.clone());
    if let Some(ref found) = intel {
        let mut memory = cache.inner.lock().await;
        if let Some(guide) = memory.as_mut() {
            if let Some(row) = guide.quests.iter_mut().find(|q| q.id == quest_id) {
                row.battle_intel = Some(found.clone());
            }
        }
    }
    Ok(intel)
}
