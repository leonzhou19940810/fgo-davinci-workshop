//! Quest filtering and sampled farming estimates.

use super::*;

impl Row {
    pub(super) fn is_ember(&self) -> bool {
        self.war == "每日任务" && self.name.contains("搜集种火")
    }
}

pub(super) fn validate_activity_window(opened: i64, closed: i64, now: i64) -> Result<(), String> {
    if closed > 0 && closed <= now {
        return Err("此活动关卡已结束，请刷新目录选择当前开放关卡".into());
    }
    if opened > now {
        return Err("此活动关卡尚未开放".into());
    }
    Ok(())
}

impl Guide {
    pub(super) fn search(
        &self,
        query: &str,
        kind: &str,
        item: Option<u32>,
        offset: usize,
    ) -> GuidePage {
        let query = query.trim().to_lowercase();
        let query = if kind == "ember" {
            query.replace('杀', "暗")
        } else {
            query
        };
        let long_names = self.chapter_long_names();
        let display_war = |q: &Row| {
            chapter_display_name(
                q.chapter_id,
                &q.war,
                long_names.get(&q.chapter_id).map(String::as_str),
            )
        };
        let mut matches: Vec<_> = self
            .quests
            .iter()
            .filter(|q| {
                (kind.is_empty() || q.kind == kind || (kind == "ember" && q.is_ember()))
                    && item.is_none_or(|id| q.rates.contains_key(&id))
                    && self.matches_query(q, &display_war(q), &query)
            })
            .collect();
        if let Some(id) = item {
            let cost = |q: &Row| {
                q.ap.map(|ap| f64::from(ap) / q.rates[&id])
                    .unwrap_or(f64::INFINITY)
            };
            matches.sort_by(|a, b| cost(a).total_cmp(&cost(b)).then(a.id.cmp(&b.id)));
        } else if matches!(kind, "ember" | "grand" | "raid") {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|t| t.as_secs() as i64)
                .unwrap_or(0);
            matches.sort_by_key(|q| {
                (
                    !(q.opened_at <= now && now < q.closed_at),
                    !q.name.starts_with("每日替换"),
                    ["极级", "超级", "上级", "中级", "初级"]
                        .iter()
                        .position(|tier| q.name.ends_with(tier))
                        .unwrap_or(5),
                    q.id,
                )
            });
        }
        if matches!(kind, "grand" | "raid") {
            let mut names = std::collections::HashSet::new();
            matches.retain(|q| names.insert((q.war.clone(), q.name.clone())));
        }
        GuidePage {
            total: matches.len(),
            quests: matches
                .into_iter()
                .skip(offset)
                .take(40)
                .map(|q| {
                    let mut row = q.clone();
                    row.war = display_war(q);
                    row
                })
                .collect(),
            items: self.items.clone(),
            updated: self.updated,
        }
    }
}

impl Guide {
    /// `query` is trimmed and in lower case.
    fn matches_query(&self, q: &Row, display_war: &str, query: &str) -> bool {
        query.is_empty()
            || q.name.to_lowercase().contains(query)
            || q.war.to_lowercase().contains(query)
            || display_war.to_lowercase().contains(query)
            || self
                .chapter_aliases
                .get(&q.chapter_id)
                .is_some_and(|aliases| aliases.iter().any(|a| a.to_lowercase().contains(query)))
            || q.spot.to_lowercase().contains(query)
            || q.id.to_string() == query
    }

    fn free_projection(
        &self,
        q: &Row,
        long_names: &HashMap<u32, String>,
        now: i64,
    ) -> Result<ActivityQuest, String> {
        if q.kind != "free" || q.no_battle {
            return Err("所选关卡不是可以反复刷的自由本，请重新选择".into());
        }
        if (q.closed_at > 0 && q.closed_at <= now) || q.opened_at > now {
            return Err(format!("自由本「{}」当前未开放，请重新选择", q.name));
        }
        let ap = q
            .ap
            .ok_or_else(|| format!("自由本「{}」不是用体力入场，暂不能自动前往", q.name))?;
        // The card only proves the AP. Nobody has agreed to spend a pod here.
        if q.storm_pods > 0 {
            return Err(format!(
                "自由本「{}」每场还要消耗 {} 个风暴罐，暂不能在这里反复刷，请用自动排程",
                q.name, q.storm_pods
            ));
        }
        if q.name.trim().is_empty() || q.spot.trim().is_empty() || self.map_for_quest(q.id).is_none() {
            return Err(format!("自由本「{}」缺少章节地图资料，暂不能自动前往", q.name));
        }
        Ok(ActivityQuest {
            quest_id: q.id,
            title: q.name.clone(),
            war: chapter_display_name(
                q.chapter_id,
                &q.war,
                long_names.get(&q.chapter_id).map(String::as_str),
            ),
            spot: q.spot.clone(),
            recommend_lv: q.recommend_lv.map(|lv| lv.to_string()),
            kind: q.kind.clone(),
            ap,
            storm_pods: 0,
        })
    }

    pub(super) fn free_quest(&self, id: u32, now: i64) -> Result<ActivityQuest, String> {
        let q = self
            .quests
            .iter()
            .find(|q| q.id == id)
            .ok_or("国服目录中没有这个自由本，请重新选择")?;
        self.free_projection(q, &self.chapter_long_names(), now)
    }

    pub(super) fn search_free(&self, query: &str, now: i64) -> FreeQuestPage {
        let query = query.trim().to_lowercase();
        let long_names = self.chapter_long_names();
        let mut pod_quests = 0;
        let mut quests: Vec<_> = self
            .quests
            .iter()
            .filter(|q| q.kind == "free")
            .filter_map(|q| {
                let without_pods = Row { storm_pods: 0, ..q.clone() };
                let quest = self.free_projection(&without_pods, &long_names, now).ok()?;
                if !self.matches_query(q, &quest.war, &query) {
                    return None;
                }
                if q.storm_pods > 0 {
                    pod_quests += 1;
                    return None;
                }
                Some(quest)
            })
            .collect();
        let total = quests.len();
        quests.truncate(FREE_QUEST_PAGE);
        FreeQuestPage { total, pod_quests, quests }
    }
}

impl GuidePage {
    pub(super) fn estimate(&mut self, item: u32, needed: u32) {
        for quest in &mut self.quests {
            if let Some(rate) = quest.rates.get(&item).filter(|r| **r > 0.) {
                let runs = (f64::from(needed) * 100. / rate).ceil() as u64;
                quest.estimate = Some(RunEstimate {
                    runs,
                    ap: quest.ap.and_then(|ap| runs.checked_mul(u64::from(ap))),
                });
            }
        }
    }
}
