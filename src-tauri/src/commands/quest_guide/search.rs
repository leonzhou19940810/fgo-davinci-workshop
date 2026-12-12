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
                    && (query.is_empty()
                        || q.name.to_lowercase().contains(&query)
                        || q.war.to_lowercase().contains(&query)
                        || display_war(q).to_lowercase().contains(&query)
                        || self
                            .chapter_aliases
                            .get(&q.chapter_id)
                            .is_some_and(|aliases| {
                                aliases.iter().any(|a| a.to_lowercase().contains(&query))
                            })
                        || q.spot.to_lowercase().contains(&query)
                        || q.id.to_string() == query)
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
