//! Read-only official CN benefits, including still-valid historical announcements.
use chrono::{NaiveDate, TimeDelta, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Envelope<T> {
    code: i32,
    data: Option<T>,
}
#[derive(Clone, Deserialize, Serialize)]
struct Notice {
    id: u64,
    title: String,
    #[serde(default)]
    mtime: String,
}
#[derive(Deserialize)]
struct Article {
    content: String,
}
async fn read_official<T: DeserializeOwned>(path: &str) -> Result<T, String> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    let response = CLIENT
        .get_or_init(reqwest::Client::new)
        .get(format!("https://api.biligame.com/news/{path}"))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let result: Envelope<T> = response.json().await.map_err(|e| e.to_string())?;
    result
        .data
        .filter(|_| result.code == 0)
        .ok_or_else(|| "国服公告暂不可用".into())
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportantNotice {
    key: String,
    id: u64,
    title: String,
    kind: String,
    label: String,
    scope: String,
    details: Vec<String>,
    period: Option<String>,
    start: Option<i64>,
    end: Option<i64>,
    permanent: bool,
    maintenance: bool,
    #[serde(default)]
    status: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NoticeFeed {
    items: Vec<ImportantNotice>,
    loading: bool,
    incomplete: bool,
    checked_at: Option<i64>,
    scanned_articles: usize,
    history_complete: bool,
    message: Option<String>,
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Archive {
    articles: BTreeMap<u64, CachedArticle>,
    checked_at: Option<i64>,
    history_complete: bool,
}
#[derive(Clone, Deserialize, Serialize)]
struct CachedArticle {
    revision: String,
    items: Vec<ImportantNotice>,
}
#[derive(Default)]
struct NoticeState {
    archive: Option<Archive>,
    running: bool,
    message: Option<String>,
    incomplete: bool,
    last_started: Option<Instant>,
}
#[derive(Default)]
pub(crate) struct NoticeCache(Arc<tokio::sync::Mutex<NoticeState>>);

#[derive(Default)]
struct Period {
    text: Option<String>,
    start: Option<i64>,
    end: Option<i64>,
    permanent: bool,
    maintenance: bool,
}
fn local_timestamp(date: NaiveDate, time: Option<(u32, u32)>) -> Option<i64> {
    let (h, m) = time.unwrap_or((0, 0));
    Some((date.and_hms_opt(h, m, 0)?.and_utc() - TimeDelta::hours(8)).timestamp_millis())
}
fn parse_period(line: &str, permanent: bool) -> Option<Period> {
    static RANGE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(\d{4})年(\d{1,2})月(\d{1,2})日([^~～至—]{0,30})[~～至—]\s*(?:(\d{4})年)?(\d{1,2})月(\d{1,2})日([^~～]{0,25})").unwrap()
    });
    static START: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(\d{4})年(\d{1,2})月(\d{1,2})日(.*)").unwrap());
    static TIME: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(\d{1,2})[:：](\d{2})").unwrap());
    let time = |s: &str| -> Option<(u32, u32)> {
        let c = TIME.captures(s)?;
        Some((c[1].parse().ok()?, c[2].parse().ok()?))
    };
    if let Some(c) = RANGE.captures(line) {
        let number = |i: usize| c.get(i)?.as_str().parse::<u32>().ok();
        let year = number(1)?;
        let month = number(2)?;
        let end_year = number(5).unwrap_or(year + u32::from(number(6)? < month));
        let start_date = NaiveDate::from_ymd_opt(year as i32, month, number(3)?)?;
        let end_date = NaiveDate::from_ymd_opt(end_year as i32, number(6)?, number(7)?)?;
        let end_time = time(&c[8]);
        // A date without a clock includes that local calendar day.
        let end = if end_time.is_some() {
            local_timestamp(end_date, end_time)? + 60_000
        } else {
            local_timestamp(end_date.succ_opt()?, None)?
        };
        return Some(Period {
            text: Some(line.into()),
            start: local_timestamp(start_date, time(&c[4])),
            end: Some(end),
            permanent: false,
            maintenance: c[4].contains("维护"),
        });
    }
    if permanent {
        let c = START.captures(line)?;
        let date =
            NaiveDate::from_ymd_opt(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?)?;
        return Some(Period {
            text: Some(line.into()),
            start: local_timestamp(date, time(&c[4])),
            end: None,
            permanent: true,
            maintenance: c[4].contains("维护"),
        });
    }
    None
}
fn period_for(lines: &[&str], index: usize) -> Period {
    // A benefit's own date can appear before or after its description. Image banners
    // split sections first, so login/claim dates in other sections cannot leak in.
    let permanent = lines
        .iter()
        .any(|l| l.contains("常驻") || l.contains("永久"));
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| parse_period(line, permanent).map(|p| (i.abs_diff(index), p)))
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, p)| p)
        .unwrap_or_default()
}
fn benefit(line: &str) -> Option<(&'static str, String)> {
    static ZERO: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:AP\s*(?:的?消耗(?:量)?|消费(?:量)?)?\s*(?:降低至|降[为至到]|减[为至到]|变为|为|[:：])?\s*[0０](?:$|[^\d.%％折])|(?:^|[^\d.])[0０]\s*AP(?:$|[^A-Za-z0-9])|不消耗\s*AP)").unwrap()
    });
    static AP: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)AP.*?(1/[24]|[一二三四五六七八九]折|减半)(?:$|[^0-9])").unwrap()
    });
    static EXP: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?:强化.*?经验值|获得的?经验值).*?(?:提升|增加|增量|变为).*?([2-9２-９])倍",
        )
        .unwrap()
    });
    static SUCCESS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?:大成功|极大成功).*?(?:发生率|成功率|概率).*?(?:提升|提高|增加|变为).*?([2-9２-９])倍").unwrap()
    });
    if line.starts_with(['※', '（', '(']) || line.starts_with("配合") || line.contains("活动实施")
    {
        return None;
    }
    if ZERO.is_match(line) {
        return Some(("ap", "AP 0".into()));
    }
    if let Some(c) = AP.captures(line) {
        return Some((
            "ap",
            format!("AP {}", if &c[1] == "减半" { "1/2" } else { &c[1] }),
        ));
    }
    if let Some(c) = SUCCESS.captures(line) {
        return Some(("success", format!("成功率 ×{}", &c[1])));
    }
    if !line.contains("发生率") {
        if let Some(c) = EXP.captures(line) {
            return Some(("exp", format!("强化经验 ×{}", &c[1])));
        }
    }
    None
}
fn extract(entry: &Notice, html: &str) -> Vec<ImportantNotice> {
    static IMAGES: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?is)<img\b[^>]*>").unwrap());
    let separated = IMAGES.replace_all(html, "<p>§MASH-SECTION§</p>");
    let doc = dom_query::Document::from(separated.as_ref());
    doc.select("script,style").remove();
    let text = doc.select("body").formatted_text();
    let mut items = Vec::new();
    for section in text.split("§MASH-SECTION§") {
        let lines: Vec<_> = section
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.iter().filter(|l| l.contains("【限时】")).count() > 2 {
            continue;
        }
        for (index, line) in lines.iter().enumerate() {
            let Some((kind, label)) = benefit(line) else {
                continue;
            };
            let inherited_scope = if line.starts_with("此外") {
                lines[..index]
                    .iter()
                    .rev()
                    .find(|s| s.contains("职阶") && s.contains("从者"))
                    .and_then(|s| s.split('，').next_back())
                    .and_then(|s| s.split_once("的从者"))
                    .map(|(class, _)| format!("{class}从者："))
            } else {
                None
            };
            let scope = format!("{}{line}", inherited_scope.unwrap_or_default());
            let period = period_for(&lines, index);
            let details = lines
                .iter()
                .filter(|l| {
                    l.starts_with(['※', '・', '･', '·'])
                        || (l.contains("职阶") && l.contains("从者") && !l.contains("经验值"))
                })
                .filter(|l| **l != *line)
                .map(|s| s.to_string())
                .collect();
            if items
                .iter()
                .any(|i: &ImportantNotice| i.kind == kind && i.scope == scope)
            {
                continue;
            }
            items.push(ImportantNotice {
                key: format!("{}-{}", entry.id, items.len()),
                id: entry.id,
                title: entry.title.clone(),
                kind: kind.into(),
                label,
                scope,
                details,
                period: period.text,
                start: period.start,
                end: period.end,
                permanent: period.permanent,
                maintenance: period.maintenance,
                status: String::new(),
            });
        }
    }
    items
}
const PERMANENT_NOTICE_FRESH_MS: i64 = 14 * 86_400_000;
const UNVERIFIED_ARTICLE_FRESH_MS: i64 = 30 * 86_400_000;

fn parse_revision_timestamp(revision: &str) -> Option<i64> {
    let trimmed = revision.trim();
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        return Some((dt.and_utc() - TimeDelta::hours(8)).timestamp_millis());
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return local_timestamp(date, None);
    }
    None
}

fn project(archive: &Archive, now: i64) -> Vec<ImportantNotice> {
    let mut items: Vec<_> = archive
        .articles
        .values()
        .flat_map(|a| {
            let revision_ts = parse_revision_timestamp(&a.revision);
            a.items.iter().cloned().map(move |item| (item, revision_ts))
        })
        .filter_map(|(mut item, revision_ts)| {
            if item.end.is_some_and(|end| now >= end) {
                return None;
            }
            if item.permanent {
                let start = item.start?;
                if now >= start + PERMANENT_NOTICE_FRESH_MS {
                    return None;
                }
            }
            item.status = if item.start.is_some_and(|start| now < start) {
                "upcoming"
            } else if item.start.is_none() || (item.end.is_none() && !item.permanent) {
                if revision_ts.is_some_and(|ts| now >= ts + UNVERIFIED_ARTICLE_FRESH_MS) {
                    return None;
                }
                "unverified"
            } else if item.maintenance && item.start.is_some_and(|start| now < start + 86_400_000) {
                "maintenance"
            } else {
                "active"
            }
            .into();
            Some(item)
        })
        .collect();
    items.sort_by_key(|a| {
        (
            match a.status.as_str() {
                "active" => 0,
                "maintenance" => 1,
                "upcoming" => 2,
                _ => 3,
            },
            a.end.unwrap_or(i64::MAX),
            std::cmp::Reverse(a.id),
        )
    });
    items
}
fn save(path: &Path, archive: &Archive) -> Result<(), String> {
    crate::storage::write_json_atomic(path, archive, "重要公告缓存")
}
async fn scan(path: PathBuf, shared: Arc<tokio::sync::Mutex<NoticeState>>) {
    let mut seen = HashSet::new();
    let mut incomplete = false;
    let mut error = None;
    let mut complete = false;
    for page in 1.. {
        let entries: Vec<Notice> = match read_official(&format!(
            "list.action?gameExtensionId=45&positionId=2&pageNum={page}&pageSize=100&typeId="
        ))
        .await
        {
            Ok(v) => v,
            Err(e) => {
                error = Some(format!("历史公告读取中断，保留缓存：{e}"));
                incomplete = true;
                break;
            }
        };
        if entries.is_empty() {
            complete = true;
            break;
        }
        let last_page = entries.len() < 100;
        let mut fresh = Vec::new();
        let mut count = 0;
        {
            let state = shared.lock().await;
            let archive = state.archive.as_ref().unwrap();
            for entry in entries {
                if !seen.insert(entry.id) {
                    continue;
                }
                count += 1;
                if archive
                    .articles
                    .get(&entry.id)
                    .is_none_or(|c| c.revision != entry.mtime)
                {
                    fresh.push(entry);
                }
            }
        }
        if count == 0 {
            incomplete = true;
            error = Some("历史公告分页未继续，已保留读取结果".into());
            break;
        }
        let mut entries = fresh.into_iter();
        let mut tasks = tokio::task::JoinSet::new();
        loop {
            while tasks.len() < 4 {
                let Some(entry) = entries.next() else { break };
                tasks.spawn(async move {
                    let article: Article = read_official(&format!("{}.action", entry.id)).await?;
                    Ok::<_, String>((
                        entry.id,
                        CachedArticle {
                            revision: entry.mtime.clone(),
                            items: extract(&entry, &article.content),
                        },
                    ))
                });
            }
            match tasks.join_next().await {
                Some(Ok(Ok((id, article)))) => {
                    shared
                        .lock()
                        .await
                        .archive
                        .as_mut()
                        .unwrap()
                        .articles
                        .insert(id, article);
                }
                Some(_) => incomplete = true,
                None => break,
            }
        }
        let state = shared.lock().await;
        if let Err(e) = save(&path, state.archive.as_ref().unwrap()) {
            error = Some(e);
            incomplete = true;
        }
        // The publisher clamps out-of-range pages to the final nonempty page.
        if last_page {
            complete = true;
            break;
        }
    }
    let mut state = shared.lock().await;
    let archive = state.archive.as_mut().unwrap();
    archive.history_complete = complete && !incomplete;
    if !incomplete {
        archive.checked_at = Some(Utc::now().timestamp_millis());
    }
    if let Err(e) = save(&path, archive) {
        error = Some(e);
        incomplete = true;
    }
    state.incomplete = incomplete;
    state.message =
        error.or_else(|| incomplete.then(|| "部分公告暂时无法读取，已保留缓存；可稍后刷新".into()));
    state.running = false;
}
const HOUR: Duration = Duration::from_secs(3600);
const DAY_MS: i64 = 86_400_000;

fn cache_path(app: &tauri::AppHandle) -> PathBuf {
    crate::paths::app_data_dir(app).join("important-notices/cn-v2.json")
}

impl NoticeState {
    fn load(&mut self, path: &Path) {
        if self.archive.is_none() {
            self.archive =
                Some(crate::storage::read_json_or_default(path, "重要公告缓存").unwrap_or_default());
        }
    }

    fn rested(&self) -> bool {
        self.last_started.is_none_or(|t| t.elapsed() >= HOUR)
    }

    /// Once a day, and again an hour after a check that failed. The first reading of
    /// all the history stays with the player, who may not play on the CN server.
    fn daily_check_due(&self, now: i64) -> bool {
        let Some(archive) = self.archive.as_ref().filter(|a| !a.articles.is_empty()) else {
            return false;
        };
        !self.running
            && self.rested()
            // A clock set back must not stop the checks.
            && archive
                .checked_at
                .is_none_or(|at| !(0..DAY_MS).contains(&(now - at)))
    }

    fn begin(&mut self) {
        self.running = true;
        self.incomplete = false;
        self.message = None;
        self.last_started = Some(Instant::now());
    }
}

/// Runs for as long as the app does. The time of the last check is on disk, so a
/// restart neither repeats a check nor skips one.
pub(crate) async fn check_daily(app: tauri::AppHandle) {
    let shared = Arc::clone(&tauri::Manager::state::<NoticeCache>(&app).0);
    let path = cache_path(&app);
    tokio::time::sleep(Duration::from_secs(20)).await;
    loop {
        let due = {
            let mut state = shared.lock().await;
            state.load(&path);
            let due = state.daily_check_due(Utc::now().timestamp_millis());
            if due {
                state.begin();
            }
            due
        };
        if due {
            scan(path.clone(), Arc::clone(&shared)).await;
        }
        tokio::time::sleep(Duration::from_secs(600)).await;
    }
}

#[tauri::command]
pub(crate) async fn get_cn_ap_notices(
    app: crate::ProfileApp,
    cache: tauri::State<'_, NoticeCache>,
    refresh: bool,
) -> Result<NoticeFeed, String> {
    let path = cache_path(&app);
    let mut state = cache.0.lock().await;
    state.load(&path);
    if !state.running && (refresh || state.rested()) {
        state.begin();
        tauri::async_runtime::spawn(scan(path, Arc::clone(&cache.0)));
    }
    let archive = state.archive.as_ref().unwrap();
    Ok(NoticeFeed {
        items: project(archive, Utc::now().timestamp_millis()),
        loading: state.running,
        incomplete: state.incomplete,
        checked_at: archive.checked_at,
        scanned_articles: archive.articles.len(),
        history_complete: archive.history_complete,
        message: state.message.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(id: u64) -> Notice {
        Notice {
            id,
            title: "国服纪念活动".into(),
            mtime: "2026-11-20 16:50:00".into(),
        }
    }
    fn at(value: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(value)
            .unwrap()
            .timestamp_millis()
    }
    fn archive(items: Vec<ImportantNotice>) -> Archive {
        Archive {
            articles: BTreeMap::from([(
                1,
                CachedArticle {
                    revision: "test".into(),
                    items,
                },
            )]),
            ..Default::default()
        }
    }
    #[test]
    fn separates_benefits_and_uses_each_sections_own_period() {
        let html = r#"<p>活动时间</p><p>2026年11月1日~12月31日23:59为止</p><img src="a"/>
        <p>在以下时间段内，Caster职阶的从者强化时获得的经验值提升为<span>2倍！</span></p>
        <p>此外，大成功（经验值2倍奖励）·极大成功（经验值3倍奖励）的发生率限时提升为3倍！</p>
        <p>◆活动时间◆</p><p>2026年11月24日（周二）维护后~12月10日（周四）13:59为止</p>
        <p>※同类型效果不会重叠。</p><img src="b"/>
        <p>所有每日任务关卡的AP消耗量限时降为1/2！</p><p>2026年10月28日维护后~11月4日13:59为止</p>"#;
        let items = extract(&entry(18622), html);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].label, "强化经验 ×2");
        assert_eq!(items[1].label, "成功率 ×3");
        assert_eq!(items[0].end, Some(at("2026-12-10T14:00:00+08:00")));
        let current = project(&archive(items), at("2026-12-03T09:00:00+08:00"));
        assert_eq!(current.len(), 2);
        assert!(current.iter().all(|i| i.status == "active"));
    }
    #[test]
    fn retains_story_condition_and_first_clear_qualification() {
        let html="<p>通关「奏章IV」后，亚种特异点&平安京&Traum&主线物语的主线关卡AP消耗量降为0！</p><p>◆活动时间◆</p><p>2026年10月28日维护后~12月20日13:59为止</p><p>※首次通关指获得首次通关奖励。</p>";
        let items = extract(&entry(18514), html);
        assert_eq!(items.len(), 1);
        assert!(items[0].scope.contains("通关「奏章IV」后"));
        assert!(items[0].details[0].contains("首次通关"));
        assert_eq!(
            project(&archive(items.clone()), at("2026-12-20T13:59:59+08:00")).len(),
            1
        );
        assert!(project(&archive(items), at("2026-12-20T14:00:00+08:00")).is_empty());
    }
    #[test]
    fn distinguishes_future_maintenance_unknown_and_permanent() {
        let sample =
            "<p>主线物语AP消耗量降为0</p><p>◆实施时间（常驻）◆</p><p>2026年12月5日维护后~</p>";
        let a = archive(extract(&entry(2), sample));
        assert_eq!(
            project(&a, at("2026-12-04T20:00:00+08:00"))[0].status,
            "upcoming"
        );
        assert_eq!(
            project(&a, at("2026-12-05T20:00:00+08:00"))[0].status,
            "maintenance"
        );
        assert_eq!(
            project(&a, at("2026-12-06T00:00:00+08:00"))[0].status,
            "active"
        );
        // Stale permanent announcements (>14 days after start) are dropped so
        // months-old "永久 1/2" items do not clutter the active campaign feed.
        assert!(
            project(&a, at("2026-12-19T00:00:00+08:00")).is_empty(),
            "permanent notice older than 14 days must be filtered out"
        );
        let unknown = archive(extract(&entry(3), "<p>种火本AP消耗量减半</p>"));
        assert_eq!(
            project(&unknown, at("2026-12-03T12:00:00+08:00"))[0].status,
            "unverified"
        );
        let stale_unknown = Archive {
            articles: BTreeMap::from([(
                4,
                CachedArticle {
                    revision: "2026-07-30 18:30:47".into(),
                    items: extract(&entry(4), "<p>▶【限时】主线关卡AP消耗量降为0！</p>"),
                },
            )]),
            ..Default::default()
        };
        assert!(
            project(&stale_unknown, at("2026-12-12T22:00:00+08:00")).is_empty(),
            "unverified notice from >30-day-old article must be filtered out"
        );
        // Long-running timed notices with an explicit future end date are kept
        // even when the article itself was published >30 days ago.
        let long_timed = Archive {
            articles: BTreeMap::from([(
                5,
                CachedArticle {
                    revision: "2026-10-28 16:00:00".into(),
                    items: extract(
                        &entry(5),
                        "<p>主线关卡AP消耗量降为0！</p><p>2026年10月28日维护后~12月20日13:59为止</p>",
                    ),
                },
            )]),
            ..Default::default()
        };
        assert_eq!(
            project(&long_timed, at("2026-12-12T22:00:00+08:00")).len(),
            1
        );
    }
    #[test]
    fn rejects_reward_multipliers_and_exclusions_as_benefits() {
        for line in [
            "大成功（经验值2倍奖励）·极大成功（经验值3倍奖励）",
            "风暴罐消耗0，10 AP",
            "※主线物语不在AP消耗量降为0的对象之内",
            "AP消耗降低至0.5倍",
            "AP消耗降为1/20",
        ] {
            assert!(benefit(line).is_none(), "{line}");
        }
        assert_eq!(benefit("种火本AP减半").unwrap().1, "AP 1/2");
        assert_eq!(benefit("种火的AP消耗量降为1/2").unwrap().1, "AP 1/2");
    }
    #[test]
    fn year_rollover_and_clockless_end_are_local_time() {
        assert_eq!(
            parse_period("2026年12月20日18:00~1月3日23:59", false)
                .unwrap()
                .end,
            Some(at("2027-01-04T00:00:00+08:00"))
        );
        assert_eq!(
            parse_period("2026年12月3日~12月5日", false).unwrap().end,
            Some(at("2026-12-06T00:00:00+08:00"))
        );
    }
    #[test]
    fn real_publisher_sections_keep_conditions_multipliers_and_expiry() {
        let items = extract(
            &entry(18514),
            include_str!("fixtures/important-notices-cn.html"),
        );
        let current = project(&archive(items.clone()), at("2026-12-03T09:00:00+08:00"));
        assert_eq!(current.len(), 4);
        assert!(current
            .iter()
            .any(|i| i.scope.contains("主线物语") && i.scope.contains("通关「奏章IV")));
        assert!(current
            .iter()
            .any(|i| i.label == "成功率 ×3" && i.scope.starts_with("Caster职阶从者")));
        assert!(!current.iter().any(|i| i.label == "AP 1/2"));
        let before = project(&archive(items.clone()), at("2026-12-08T18:59:59+08:00"));
        let after = project(&archive(items), at("2026-12-08T19:00:00+08:00"));
        assert_eq!(before.len(), after.len() + 1);
        assert!(!after.iter().any(|i| i.scope.contains("奏章III")));
    }
    #[test]
    fn cached_historical_results_survive_restart_and_still_expire_offline() {
        let data = archive(extract(
            &entry(18514),
            include_str!("fixtures/important-notices-cn.html"),
        ));
        let disk = tempfile::tempdir().unwrap();
        let path = disk.path().join("important-notices/cn-v2.json");
        save(&path, &data).unwrap();
        let restored: Archive = crate::storage::read_json_or_default(&path, "公告测试").unwrap();
        assert_eq!(project(&restored, at("2026-12-03T09:00:00+08:00")).len(), 4);
        assert!(project(&restored, at("2026-12-20T14:00:00+08:00")).is_empty());
    }
    #[test]
    fn checks_once_a_day_and_retries_an_hour_after_a_failure() {
        let now = at("2026-12-28T20:00:00+08:00");
        let checked = |at: Option<i64>| NoticeState {
            archive: Some(Archive {
                checked_at: at,
                ..archive(vec![])
            }),
            ..Default::default()
        };
        assert!(!checked(Some(now - DAY_MS + 1)).daily_check_due(now));
        assert!(checked(Some(now - DAY_MS)).daily_check_due(now));
        assert!(checked(None).daily_check_due(now));
        assert!(checked(Some(now + DAY_MS)).daily_check_due(now));

        let mut state = checked(Some(now - 16 * DAY_MS));
        state.begin();
        assert!(!state.daily_check_due(now), "already reading");
        state.running = false;
        assert!(!state.daily_check_due(now), "failed a moment ago");
        if let Some(earlier) = Instant::now().checked_sub(HOUR) {
            state.last_started = Some(earlier);
            assert!(state.daily_check_due(now));
        }
    }
    #[test]
    fn never_reads_the_whole_history_before_the_player_opened_the_notices() {
        let now = at("2026-12-28T20:00:00+08:00");
        assert!(!NoticeState::default().daily_check_due(now));
        let mut state = NoticeState::default();
        state.load(Path::new("/nonexistent/cn-v2.json"));
        assert!(!state.daily_check_due(now));
    }
    #[tokio::test]
    #[ignore = "reads the live official publisher API"]
    async fn reads_historical_official_benefits() {
        let now = at("2026-12-03T09:00:00+08:00");
        let mut all = Vec::new();
        for id in [18514, 18622, 18639] {
            let article: Article = read_official(&format!("{id}.action")).await.unwrap();
            let parsed = extract(&entry(id), &article.content);
            let current = project(&archive(parsed), now);
            println!("article={id} parsed-current={}", current.len());
            for item in &current {
                println!(
                    "{} {} {} {:?} {}",
                    item.status, item.kind, item.label, item.period, item.scope
                );
            }
            if id == 18514 {
                assert!(current.iter().any(|i| i.status == "active"
                    && i.scope.contains("主线物语")
                    && i.scope.contains("奏章IV")));
            }
            all.extend(current.clone());
            if id == 18622 {
                assert!(current
                    .iter()
                    .any(|i| i.status == "active" && i.label == "强化经验 ×2"));
                assert!(current
                    .iter()
                    .any(|i| i.status == "active" && i.label == "成功率 ×3"));
            }
        }
        if let Ok(path) = std::env::var("NOTICE_CAPTURE_PATH") {
            std::fs::write(path, serde_json::to_vec_pretty(&all).unwrap()).unwrap();
        }
        let page: Vec<Notice> = read_official(
            "list.action?gameExtensionId=45&positionId=2&pageNum=2&pageSize=100&typeId=",
        )
        .await
        .unwrap();
        assert_eq!(page.len(), 100);
        assert!(page.iter().any(|e| e.id == 18181));
    }
}
