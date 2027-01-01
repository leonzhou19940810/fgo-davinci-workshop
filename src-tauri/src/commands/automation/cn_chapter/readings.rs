//! Pure label, chapter identity, map geometry and entry-cost checks.
use super::ChapterQuestObservation;
use crate::commands::quest_map::{ChapterMap, MapSpot};
use crate::screen::{OcrFragment, Point, TerminalBannerBadge};
use std::collections::{HashMap, HashSet};

pub(super) fn canonical(text: &str) -> String {
    let normalized = text
        .replace('Ⅰ', "I")
        .replace('Ⅱ', "II")
        .replace('Ⅲ', "III")
        .replace('Ⅳ', "IV")
        .replace('Ⅴ', "V")
        .replace('Ⅵ', "VI")
        .replace('Ⅶ', "VII")
        .replace('Ⅷ', "VIII");
    crate::screen::ocr_text::canonical_alnum(&normalized)
}

/// Whole-token match so ASCII/Roman prefixes like `奏章I` or `OrdealCallI`
/// never match `奏章II` / `奏章IV` / `OrdealCallIV`, and `LostbeltNo1` never
/// matches `LostbeltNo10`.
pub(super) fn contains_whole_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || haystack.is_empty() {
        return false;
    }
    let needle_starts_ascii = needle
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    let needle_ends_ascii = needle
        .chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    for (idx, _) in haystack.match_indices(needle) {
        if needle_starts_ascii {
            if let Some(prev) = haystack[..idx].chars().next_back() {
                if prev.is_ascii_alphanumeric() {
                    continue;
                }
            }
        }
        if needle_ends_ascii {
            let after = idx + needle.len();
            if let Some(next) = haystack[after..].chars().next() {
                if next.is_ascii_alphanumeric() {
                    continue;
                }
            }
        }
        return true;
    }
    false
}

/// Return a distinctive canonical war token only when `war` uniquely identifies
/// a single chapter. Placeholder `"-"` (平安京 307 / Traum 310) and shared
/// `"Lostbelt No.5"` (亚特兰蒂斯 305 / 奥林波斯 306) MUST return `None` so they
/// never match blank headers or cross-match sibling chapters.
pub(super) fn distinctive_war_key(war: &str) -> Option<String> {
    let key = canonical(war);
    if key.is_empty() || key.eq_ignore_ascii_case("LostbeltNo5") || generic_prefix(&key) {
        None
    } else {
        Some(key)
    }
}

fn chapter_exclusions(war: &str, full: &str) -> &'static [&'static str] {
    let _ = war;
    if full.contains("亚特兰蒂斯") || full.contains("神代巨神海洋") {
        &["奥林波斯", "星间都市山脉"]
    } else if full.contains("奥林波斯") || full.contains("星间都市山脉") {
        &["亚特兰蒂斯", "神代巨神海洋"]
    } else {
        &[]
    }
}

/// Characters that differ by a stroke, which the reader mixes up. No place of the
/// catalog has two quests, and no map two places, that differ only in these.
pub(super) fn fold_look_alikes(text: &str) -> String {
    const LOOK_ALIKES: [&str; 14] = [
        "入人", "千干", "己已巳", "日曰", "未末", "土士", "冶治", "折拆", "兔免", "天夭",
        "晴睛", "候侯", "壁璧", "鸟乌",
    ];
    text.chars()
        .map(|c| {
            LOOK_ALIKES
                .iter()
                .find(|group| group.contains(c))
                .and_then(|group| group.chars().next())
                .unwrap_or(c)
        })
        .collect()
}

pub(super) fn spot_label(text: &str) -> String {
    let value = fold_look_alikes(&canonical(text));
    if value.is_empty() && text.chars().any(|c| matches!(c, '?' | '？')) {
        text.chars()
            .filter(|c| matches!(c, '?' | '？'))
            .map(|_| '?')
            .collect()
    } else {
        value
    }
}

fn spot_confidence_threshold(label: &str) -> f64 {
    if label.chars().count() == 2
        && label
            .chars()
            .all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
    {
        0.82
    } else {
        0.90
    }
}

fn catalog_labels(map: &ChapterMap) -> HashSet<String> {
    map.spots
        .iter()
        .flat_map(|spot| std::iter::once(&spot.name).chain(&spot.aliases))
        .map(|name| spot_label(name))
        .collect()
}

struct SpotSpan {
    label: String,
    length: usize,
    point: Point,
    parts: Vec<usize>,
}

/// Resolve whole and split matches together. A known prefix or suffix must
/// not hide a longer catalog name (e.g. 烤 + 玉米地 on LB7).
fn spot_hits(rows: &[OcrFragment], known: impl Fn(&str) -> bool) -> Option<Vec<(String, Point)>> {
    let mut parts: Vec<_> = rows
        .iter()
        .map(|row| (row, spot_label(&row.text)))
        .collect();
    parts.sort_by(|a, b| a.0.region.x.total_cmp(&b.0.region.x));
    let confident =
        |row: &OcrFragment| row.ocr_confidence.is_finite() && row.ocr_confidence >= 0.85;
    let mut spans = Vec::new();
    for (index, (first, name)) in parts.iter().enumerate() {
        if name.is_empty() || !first.ocr_confidence.is_finite() {
            continue;
        }
        let r = first.region;
        let center = r.y + r.h / 2.;
        if first.ocr_confidence >= spot_confidence_threshold(name) && known(name) {
            spans.push(SpotSpan {
                label: name.clone(),
                length: name.chars().count(),
                point: Point::new(r.x + r.w / 2., center),
                parts: vec![index],
            });
        }
        if !confident(first) {
            continue;
        }
        let mut label = name.clone();
        let (mut right, mut top, mut bottom) = (r.x + r.w, r.y, r.y + r.h);
        let mut joined = vec![index];
        for (i, (next, suffix)) in parts.iter().enumerate().skip(index + 1) {
            let next_rect = next.region;
            let gap = next_rect.x - right;
            if gap > 0.06 {
                break;
            }
            if (next_rect.y + next_rect.h / 2. - center).abs() > 0.025 {
                continue;
            }
            if gap < -0.02 {
                break;
            }
            right = right.max(next_rect.x + next_rect.w);
            if suffix.is_empty() {
                continue;
            }
            if !confident(next) {
                break;
            }
            top = top.min(next_rect.y);
            bottom = bottom.max(next_rect.y + next_rect.h);
            joined.push(i);
            label.push_str(suffix);
            if known(&label) {
                spans.push(SpotSpan {
                    label: label.clone(),
                    length: label.chars().count(),
                    point: Point::new((r.x + right) / 2., (top + bottom) / 2.),
                    parts: joined.clone(),
                });
            }
        }
    }
    spans.sort_by_key(|span| std::cmp::Reverse(span.length));
    let mut consumed = vec![0; parts.len()];
    let mut hits = Vec::new();
    for span in spans {
        let overlap = span.parts.iter().map(|&i| consumed[i]).max().unwrap_or(0);
        if overlap > span.length {
            continue;
        }
        if overlap == span.length {
            // Two equally long overlapping readings have no unique location.
            return None;
        }
        for part in span.parts {
            consumed[part] = span.length;
        }
        hits.push((span.label, span.point));
    }
    Some(hits)
}

pub(super) fn spot_point(
    rows: &[OcrFragment],
    names: &[String],
    map: &ChapterMap,
) -> Option<Point> {
    let labels: HashSet<_> = names.iter().map(|s| spot_label(s)).collect();
    let known = catalog_labels(map);
    let hits = spot_hits(rows, |s| labels.contains(s) || known.contains(s))?;
    let mut targets = hits.into_iter().filter(|(label, _)| labels.contains(label));
    let (_, point) = targets.next()?;
    targets.next().is_none().then_some(point)
}

/// Only for the left plaque on a listing with a verified 关闭 button.
/// A second known location makes the observation ambiguous, even if just
/// one of the names matches the intended destination.
pub(super) fn listing_spot_matches(
    rows: &[OcrFragment],
    map: &ChapterMap,
    target_names: &[String],
) -> Option<bool> {
    match listing_plaque(rows, map, target_names) {
        ListingPlaque::Unique(target) => Some(target),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ListingPlaque {
    Missing,
    Ambiguous,
    Unique(bool),
}

pub(super) fn listing_plaque(
    rows: &[OcrFragment],
    map: &ChapterMap,
    target_names: &[String],
) -> ListingPlaque {
    let targets: HashSet<_> = target_names.iter().map(|s| spot_label(s)).collect();
    let known = catalog_labels(map);
    let Some(hits) = spot_hits(rows, |s| targets.contains(s) || known.contains(s)) else {
        return ListingPlaque::Ambiguous;
    };
    // A dim copy of the foreground plaque can remain visible on the map.
    let only = |hits: &[&(String, Point)]| {
        let label = &hits.first()?.0;
        hits.iter()
            .all(|(other, _)| other == label)
            .then(|| ListingPlaque::Unique(targets.contains(label)))
    };
    let all: Vec<_> = hits.iter().collect();
    if all.is_empty() {
        return ListingPlaque::Missing;
    }
    // A neighbour like 丹佛 next to 卡尼 shines through. The plaque of the open place
    // is always drawn at the same point, in every chapter.
    only(&all)
        .or_else(|| {
            let drawn: Vec<_> = hits
                .iter()
                .filter(|(_, p)| {
                    (p.x - OPEN_PLAQUE.0).abs() <= 0.012 && (p.y - OPEN_PLAQUE.1).abs() <= 0.012
                })
                .collect();
            only(&drawn)
        })
        .unwrap_or(ListingPlaque::Ambiguous)
}

/// Centre of the plaque of an open place. Within 0.002 on 35 frames of parts 1, 1.5
/// and 2 and of the Ordeal Calls.
const OPEN_PLAQUE: (f64, f64) = (0.275, 0.675);

/// On CN chapter maps every spot's clickable icon sits directly above its dark
/// name plaque (~0.075 screen height up). Closely stacked spots (e.g. OC3
/// 哈利法塔 above 喷泉广场) have the lower spot's icon/badge hitbox overlapping
/// the upper spot's text plaque, so tapping the icon center avoids mis-opening
/// the spot underneath.
pub(super) fn spot_tap_point(label_center: Point) -> Point {
    Point::new(label_center.x, (label_center.y - 0.075).max(0.12))
}

pub(super) fn unique_label(rows: &[OcrFragment], label: &str) -> Option<Point> {
    let label = canonical(label);
    let mut hits = rows
        .iter()
        .filter(|row| row.ocr_confidence >= 0.90 && canonical(&row.text) == label);
    let row = hits.next()?;
    hits.next().is_none().then(|| {
        Point::new(
            row.region.x + row.region.w * 0.5,
            row.region.y + row.region.h * 0.5,
        )
    })
}

fn subtitle_for<'a>(war: &str, full: &'a str) -> &'a str {
    let trimmed = full.trim();
    trimmed
        .strip_prefix(war)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
}

pub(super) const ARCHIVE_MAIN_INTERLUDE: &str = "main-interlude";
const FINAL_CHAPTER_HEADER: &str = "Lostbelt No.0";

fn is_final_chapter(war: &str, full: &str) -> bool {
    war.trim() == "终章" || full.trim() == "终章"
}

// Event quest titles can also end in 终章. The short label needs a full match.
fn final_chapter_short_title(value: &str) -> bool {
    matches!(value, "终章" | "第2部终章")
}

fn chapter_aliases(war: &str, full: &str) -> &'static [&'static str] {
    if is_final_chapter(war, full) {
        return &[
            "人理诈称天球",
            "马里斯迦勒底亚斯",
            "人理诈称天球马里斯迦勒底亚斯",
            FINAL_CHAPTER_HEADER,
            "终章",
        ];
    }
    const SCRAMBLE: &[&str] = &["凹型虚数怪理", "幻想海沟", "虚数大海战", "幻想急航"];
    if SCRAMBLE
        .iter()
        .any(|title| war.contains(title) || full.contains(title))
    {
        return SCRAMBLE;
    }
    if war.contains("圣诞节2018") || full.contains("圣诞节2018") || full.contains("冥界的圣诞快乐")
    {
        // The banner breaks the title into 「冥界」「的」「圣诞快乐」.
        &["冥界的圣诞快乐", "圣诞快乐", "圣诞节2018"]
    } else if war.contains("迪拜") || full.contains("迪拜") || full.contains("幸福累计都市")
    {
        // The banner says 「名流 夏日体验！」 and never 迪拜. 夏 is often read as 复.
        &["名流夏日体验", "夏日体验", "复日体验", "幸福累计都市"]
    } else if war.contains("通古斯卡") || full.contains("通古斯卡") || full.contains("非灵长生存圈")
    {
        &["通古斯卡", "通古斯卡圣域", "非灵长生存圈"]
    } else if full.contains("平安京") || full.contains("地狱界曼荼罗") {
        &["地狱界曼荼罗", "平安京"]
    } else if full.contains("Traum") || full.contains("死想显现界域") {
        &["死想显现界域", "Traum"]
    } else if full.contains("亚特兰蒂斯") || full.contains("神代巨神海洋") {
        &["神代巨神海洋", "亚特兰蒂斯"]
    } else if full.contains("奥林波斯") || full.contains("星间都市山脉") {
        &["星间都市山脉", "奥林波斯"]
    } else {
        &[]
    }
}

fn generic_prefix(label: &str) -> bool {
    matches!(label, "亚种特异点" | "冠位戴冠战" | "永久常夏祭坛")
}

fn distinctive_segments(subtitle: &str) -> impl Iterator<Item = String> + '_ {
    subtitle
        .split_whitespace()
        .map(canonical)
        .filter(|label| label.chars().count() >= 4 && !label.is_ascii() && !generic_prefix(label))
}

pub(super) fn chapter_header_text(rows: &[OcrFragment]) -> String {
    rows.iter()
        .filter(|r| r.ocr_confidence >= 0.90)
        .map(|r| canonical(&r.text))
        .collect()
}

pub(super) fn chapter_matches(rows: &[OcrFragment], war: &str, full: &str) -> bool {
    let header = chapter_header_text(rows);
    if header.is_empty() {
        return false;
    }
    if chapter_exclusions(war, full)
        .iter()
        .any(|excl| contains_whole_token(&header, &canonical(excl)))
    {
        return false;
    }
    let subtitle = subtitle_for(war, full);
    // The game can render punctuation as separate glyphs. A distinctive final
    // place name often remains intact even when the chapter prefix is fragmented.
    let suffix: String = canonical(subtitle)
        .chars()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let place = chapter_suffix(war, full);
    let matches = |label: &str| {
        label.chars().count() >= 4 && !generic_prefix(label) && contains_whole_token(&header, label)
    };
    let matches_key = |key: &str| {
        if key == "终章" {
            final_chapter_short_title(&header)
        } else {
            contains_whole_token(&header, key)
        }
    };
    matches(&suffix)
        || matches(&place)
        || distinctive_segments(subtitle).any(|label| contains_whole_token(&header, &label))
        || distinctive_war_key(war).is_some_and(|w| {
            // A spot name behind the title can spoil its first line, and the year right
            // after 亚种特异点Ⅳ hides where the number ends once all rows are joined.
            matches_key(&w)
                || rows
                    .iter()
                    .any(|r| r.ocr_confidence >= 0.90 && canonical(&r.text) == w)
        })
        || chapter_aliases(war, full)
            .iter()
            .any(|alias| matches_key(&canonical(alias)))
}

/// Identify Lostbelt No.7 (纳维·米克特兰), which is a 9-layer 3D vertical pit
/// map with 9 fixed right-edge layer jump tabs (`第九层`..`第一层`, `x >= 0.86`).
pub(super) fn is_lb7_map(map: &ChapterMap) -> bool {
    canonical(&map.war) == canonical("Lostbelt No.7")
        || canonical(&map.long_name).contains("纳维米克特兰")
        || canonical(&map.long_name).contains("黄金树海纪行")
}

/// Live-verified preferred LB7 layer (`1..=9`) for each free-quest spot so
/// `PanPlanner` jumps directly to the right depth in 1 tap before falling back
/// across the remaining layers.
pub(super) fn lb7_preferred_layer(spot_names: &[String]) -> Option<usize> {
    let labels: Vec<String> = spot_names
        .iter()
        .map(|s| spot_label(s))
        .filter(|s| !s.is_empty())
        .collect();
    let has = |k: &str| labels.iter().any(|l| l == &spot_label(k));
    if has("奇科莫斯托克") || has("角形岩山") || has("贤者的隐居之所") || has("玉米地") {
        Some(1)
    } else if has("特拉特拉乌基") {
        Some(2)
    } else if has("大平原") || has("奇琴伊察") || has("卡恩的废墟") || has("坠机点") {
        Some(3)
    } else if has("伊斯塔乌基") {
        Some(4)
    } else if has("烤玉米地") || has("墨西哥城") || has("蒂卡尔遗迹") {
        Some(5)
    } else if has("索索亚乌基") {
        Some(6)
    } else if has("梅兹蒂特兰") {
        Some(7)
    } else if has("亚亚乌基") {
        Some(8)
    } else if has("卡拉克穆尔") {
        Some(9)
    } else {
        None
    }
}

/// Compute tap point for LB7 right-edge layer button `layer` (`1..=9`, where
/// `9` is top `第九层` and `1` is bottom `第一层`). Uses OCR coordinates in the
/// right-edge column (`x >= 0.86`) when readable, falling back to live-measured
/// 16:9 positions (`x = 0.94`, `y = 0.178 + (9 - layer) * 0.075`).
pub(super) fn lb7_layer_tab_point(rows: &[OcrFragment], layer: usize) -> Point {
    const LAYER_CN: [&str; 9] = [
        "第一层", "第二层", "第三层", "第四层", "第五层", "第六层", "第七层", "第八层", "第九层",
    ];
    if let Some(tag) = LAYER_CN.get(layer.saturating_sub(1)) {
        if let Some(hit) = rows.iter().find(|r| {
            r.ocr_confidence >= 0.85
                && r.region.x >= 0.86
                && canonical(&r.text).contains(tag)
        }) {
            return Point::new(
                (hit.region.x + hit.region.w * 0.5).clamp(0.90, 0.97),
                (hit.region.y + hit.region.h * 0.5).clamp(0.15, 0.81),
            );
        }
    }
    let idx_from_top = 9usize.saturating_sub(layer.clamp(1, 9));
    Point::new(0.94, 0.178 + (idx_from_top as f64) * 0.075)
}

pub(super) fn is_sentinel_spot(spot: &MapSpot) -> bool {
    let name_trimmed = spot.name.trim();
    let label = spot_label(&spot.name);
    spot.x.abs() > 90_000.0
        || spot.y.abs() > 90_000.0
        || (spot.aliases.is_empty()
            && (label.is_empty()
                || name_trimmed == "0"
                || label.chars().all(|c| c == '?')))
}

pub(super) fn is_valid_spot_coord(x: f64, y: f64, map: &ChapterMap) -> bool {
    x.is_finite()
        && y.is_finite()
        && x >= 0.0
        && y >= 0.0
        && x < 90_000.0
        && y < 90_000.0
        && (map.width == 0 || x <= map.width as f64)
        && (map.height == 0 || y <= map.height as f64)
}

/// Evaluate whether catalog `(x, y)` coordinates represent usable 2D map pixel
/// coordinates for directional panning. Chapters with negative/off-image or
/// collapsed-axis coordinates (such as LB7's 3D/strata map) return `false` so
/// panning falls back to a deterministic serpentine sweep instead of drifting
/// along invalid vectors.
pub(super) fn map_geometry_trust(map: &ChapterMap) -> bool {
    if map.width == 0 || map.height == 0 {
        return false;
    }
    let free_spots: Vec<&MapSpot> = map
        .spots
        .iter()
        .filter(|s| !is_sentinel_spot(s) && s.quests.iter().any(|q| q.kind == "free"))
        .collect();
    let sample: Vec<&MapSpot> = if !free_spots.is_empty() {
        free_spots
    } else {
        map.spots.iter().filter(|s| !is_sentinel_spot(s)).collect()
    };
    if sample.is_empty() {
        return false;
    }
    if sample.iter().any(|s| !is_valid_spot_coord(s.x, s.y, map)) {
        return false;
    }
    if sample.len() >= 10 {
        let min_y = sample.iter().map(|s| s.y).fold(f64::INFINITY, f64::min);
        let max_y = sample.iter().map(|s| s.y).fold(f64::NEG_INFINITY, f64::max);
        if max_y - min_y < map.height as f64 * 0.15 {
            return false;
        }
    }
    true
}

/// Built once per navigation from the same catalog as the chapter headers.
/// Merge multiple maps belonging to a single chapter before comparing labels.
pub(super) struct ChapterCatalog {
    pub(super) headers: Vec<(String, String)>,
    pub(super) competitors: Vec<HashSet<String>>,
}

impl ChapterCatalog {
    pub(super) fn new(maps: &[ChapterMap], target: &ChapterMap) -> Self {
        let mut others: HashMap<_, HashSet<String>> = HashMap::new();
        let mut headers = Vec::with_capacity(maps.len());
        for map in maps {
            headers.push((map.war.clone(), map.long_name.clone()));
            if map.war == target.war && map.long_name == target.long_name {
                continue;
            }
            let labels = others.entry((&map.war, &map.long_name)).or_default();
            for spot in map.spots.iter().filter(|spot| !is_sentinel_spot(spot)) {
                labels.extend(
                    std::iter::once(&spot.name)
                        .chain(&spot.aliases)
                        .map(|s| spot_label(s)),
                );
            }
        }
        Self {
            headers,
            competitors: others.into_values().collect(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MapIdentity {
    Confirmed,
    Shared,
    Unknown,
}

pub(super) fn map_spots_confirm_chapter(
    rows: &[OcrFragment],
    spots: &[MapSpot],
    competitors: &[HashSet<String>],
) -> bool {
    map_identity(rows, spots, competitors) == MapIdentity::Confirmed
}

/// Fallback chapter-map identity check when bright map scenery (such as OC3's
/// white skyscrapers) washes out the white top-right chapter title. Requires
/// at least two distinct catalog spots with distinct canonical names (`>= 2`
/// alphanumeric chars, excluding `???` and sentinel placeholders) recognized at
/// high OCR confidence.
pub(super) fn map_identity(
    rows: &[OcrFragment],
    spots: &[MapSpot],
    competitors: &[HashSet<String>],
) -> MapIdentity {
    let mut catalog: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, spot) in spots
        .iter()
        .enumerate()
        .filter(|(_, spot)| !is_sentinel_spot(spot))
    {
        for name in std::iter::once(&spot.name).chain(&spot.aliases) {
            // Read rows go through spot_label as well.
            let label = spot_label(name);
            if label.chars().count() >= 2 && label.chars().any(char::is_alphanumeric) {
                catalog.entry(label).or_default().push(idx);
            }
        }
    }
    let mut matched_spots = HashSet::new();
    let mut matched_labels = HashSet::new();
    let Some(hits) = spot_hits(rows, |s| catalog.contains_key(s)) else {
        return MapIdentity::Unknown;
    };
    for (label, _) in hits {
        let candidates = &catalog[&label];
        if !matched_labels.insert(label) {
            continue;
        }
        let Some(&idx) = candidates.iter().find(|&idx| !matched_spots.contains(idx)) else {
            continue;
        };
        matched_spots.insert(idx);
    }
    if matched_spots.len() < 2 {
        MapIdentity::Unknown
    } else if competitors
        .iter()
        .any(|other| matched_labels.is_subset(other))
    {
        MapIdentity::Shared
    } else {
        MapIdentity::Confirmed
    }
}

pub(super) fn chapter_suffix(war: &str, full: &str) -> String {
    let same_title = full.trim() == war.trim();
    let title = subtitle_for(war, full);
    // Catalog long names separate their place name with whitespace. Taking a
    // fixed suffix across that boundary misses separately rendered title lines.
    let segment = title.split_whitespace().next_back().unwrap_or(title);
    if same_title && segment.chars().all(|c| c.is_ascii()) {
        return String::new();
    }
    canonical(segment)
        .chars()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

pub(super) fn archive_for(war: &str, long_name: &str) -> Option<&'static str> {
    const MAIN_INTERLUDE_MARKERS: &[&str] = &[
        "SE.RA.PH",
        "深海电脑乐土",
        "圣诞节2018",
        "冥界的圣诞快乐",
        "非灵长生存圈",
        "通古斯卡",
        "幸福累计都市",
        "迪拜",
        "凹型虚数怪理",
        "幻想海沟",
        "幻想急航",
        "虚数大海战",
        "德川回天迷宫",
        "大奥",
        "地狱界曼荼罗",
        "平安京",
        "死想显现界域",
        "Traum",
    ];
    if MAIN_INTERLUDE_MARKERS
        .iter()
        .any(|marker| long_name.contains(marker) || war.contains(marker))
    {
        return Some(ARCHIVE_MAIN_INTERLUDE);
    }
    if war.starts_with("亚种") {
        Some("1.5")
    } else if war.starts_with("第") && war.contains("特异点")
        || war == "特异点F"
        || war == "终局特异点"
    {
        Some("1")
    } else {
        None
    }
}

/// Optional fallback archive when a chapter can live either directly on the
/// CN Terminal OR inside an archive menu depending on clear state / version:
/// - 5.5 平安京 & 6.5 Traum move into `主线物语` once cleared.
/// - Part 2 Lostbelts can be tried under `主线记录 2` if absent from Terminal.
pub(super) fn fallback_archive_for(war: &str, long_name: &str) -> Option<&'static str> {
    if long_name.contains("平安京")
        || long_name.contains("地狱界曼荼罗")
        || long_name.contains("Traum")
        || long_name.contains("死想显现界域")
    {
        Some(ARCHIVE_MAIN_INTERLUDE)
    } else if war.starts_with("Lostbelt") || long_name.contains("Lostbelt") {
        Some("2")
    } else {
        None
    }
}

pub(super) fn archive_number(rows: &[OcrFragment]) -> Option<&'static str> {
    ["2", "1.5", "1", ARCHIVE_MAIN_INTERLUDE]
        .into_iter()
        .find(|number| archive_entry(rows, number).is_some())
}
/// The archive banners of the terminal. The lone 1 of 主线记录 1 is so thin that it is
/// often not read at all, while 1.5 and 2 always are. A banner without anything beside
/// its label is therefore the first one, unless it is cut off or behind 菜单.
pub(super) fn terminal_archive_entry(banners: &[OcrFragment], number: &str) -> Option<Point> {
    archive_entry(banners, number).or_else(|| {
        let bare = banners
            .iter()
            .filter(|_| number == "1")
            .filter(|r| in_full_view(r))
            .filter(|r| r.ocr_confidence >= 0.9 && r.text.replace(' ', "") == "主线记录")
            .find(|r| !has_number_beside(banners, r))?;
        Some(Point::new(
            bare.region.x + bare.region.w / 2.,
            bare.region.y + bare.region.h / 2.,
        ))
    })
}

/// Whether two looks show the list at the same place. Advertisements change by
/// themselves, so what both have in common decides.
pub(super) fn banners_at_rest(before: &[OcrFragment], now: &[OcrFragment]) -> bool {
    let mut shared = 0;
    for row in now {
        let same: Vec<_> = before.iter().filter(|r| canonical(&r.text) == canonical(&row.text)).collect();
        if same.is_empty() || canonical(&row.text) == "菜单" {
            continue;
        }
        if !same.iter().any(|r| (r.region.y - row.region.y).abs() < 0.012) {
            return false;
        }
        shared += 1;
    }
    shared > 0
}

pub(super) enum SlideLook {
    AtRest,
    Again,
    NeverRests,
}

/// Waits after a tap until two looks in a row show the same list. Looks without any
/// banner, as between two pages, pass but do not count as rest.
#[derive(Default)]
pub(super) struct Slide {
    before: Vec<OcrFragment>,
    looks: usize,
    rested: bool,
}

impl Slide {
    /// The route waits for another page, which may slide in again.
    pub(super) fn expect_page(&mut self) {
        self.rested = false;
    }

    pub(super) fn look(&mut self, banners: &[OcrFragment]) -> SlideLook {
        let before = std::mem::replace(&mut self.before, banners.to_vec());
        if self.rested {
            return SlideLook::AtRest;
        }
        if !banners.iter().any(|r| r.ocr_confidence >= 0.9 && canonical(&r.text) != "菜单") {
            self.before.clear();
            return SlideLook::AtRest;
        }
        self.rested = banners_at_rest(&before, banners);
        if self.rested {
            self.looks = 0;
            return SlideLook::AtRest;
        }
        self.looks += 1;
        if self.looks >= 12 {
            return SlideLook::NeverRests;
        }
        SlideLook::Again
    }
}

fn in_full_view(banner: &OcrFragment) -> bool {
    (0.18..=0.82).contains(&(banner.region.y + banner.region.h / 2.))
}

fn has_number_beside(rows: &[OcrFragment], label: &OcrFragment) -> bool {
    let end = label.region.x + label.region.w;
    rows.iter().any(|r| {
        (end - 0.01..=end + 0.12).contains(&r.region.x)
            && (r.region.y - label.region.y).abs() < 0.035
    })
}

/// A 主线记录 banner whose number is there but could not be read.
pub(super) fn has_unread_archive(banners: &[OcrFragment]) -> bool {
    const NUMBERS: [&str; 3] = ["2", "1.5", "1"];
    banners.iter().filter(|r| in_full_view(r)).any(|r| {
        let label = r.text.replace(' ', "");
        let Some(number) = label.strip_prefix("主线记录") else {
            return false;
        };
        if !number.is_empty() {
            return !NUMBERS.contains(&number);
        }
        has_number_beside(banners, r)
            && !banners.iter().any(|n| {
                n.ocr_confidence >= 0.9
                    && NUMBERS.contains(&n.text.trim())
                    && (n.region.y - r.region.y).abs() < 0.035
            })
    })
}

pub(super) fn archive_entry(rows: &[OcrFragment], number: &str) -> Option<Point> {
    if number == ARCHIVE_MAIN_INTERLUDE {
        return rows.iter().filter(|r| r.ocr_confidence >= 0.90).find_map(|r| {
            (canonical(&r.text) == "主线物语").then(|| {
                let cx = r.region.x + r.region.w / 2.;
                let cy = r.region.y + r.region.h / 2.;
                // On Terminal the gold 主线物语 banner sits at the very bottom
                // beside the 菜单 button (x >= 0.855); clamp tap X clear of 菜单.
                let x = if r.region.y > 0.12 {
                    cx.clamp(0.55, 0.80)
                } else {
                    cx
                };
                Point::new(x, cy)
            })
        });
    }
    rows.iter()
        .filter(|r| r.ocr_confidence >= 0.9)
        .find_map(|r| {
            let label = r.text.replace(' ', "");
            let direct = label == format!("主线记录{number}");
            let split = label == "主线记录"
                && rows.iter().any(|n| {
                    n.ocr_confidence >= 0.9
                        && n.text.trim() == number
                        && (n.region.y - r.region.y).abs() < 0.035
                });
            (direct || split)
                .then(|| Point::new(r.region.x + r.region.w / 2., r.region.y + r.region.h / 2.))
        })
}

pub(super) fn header_is_empty(header: &[OcrFragment]) -> bool {
    !header
        .iter()
        .any(|r| r.ocr_confidence >= 0.90 && !canonical(&r.text).is_empty())
}

/// CN's 主线物语 archive has an empty top-right header and prints a "主线物语"
/// label above every banner card in the right-hand list (with top-left "关闭").
pub(super) fn is_main_interlude_archive(
    header: &[OcrFragment],
    buttons: &[OcrFragment],
    banners: &[OcrFragment],
    terminal: bool,
) -> bool {
    if terminal || unique_label(buttons, "关闭").is_none() {
        return false;
    }
    if archive_number(header) == Some(ARCHIVE_MAIN_INTERLUDE) {
        return true;
    }
    header_is_empty(header)
        && banners.iter().any(|r| {
            r.ocr_confidence >= 0.90 && r.region.y < 0.80 && canonical(&r.text) == "主线物语"
        })
}

pub(super) fn pick_uncompleted_main_interlude_banner(
    rows: &[OcrFragment],
) -> Option<(String, Point)> {
    const KNOWN_INTERLUDE_KEYS: &[&str] = &[
        "冥界的圣诞快乐",
        "圣诞节2018",
        "名流夏日体验",
        "夏日体验",
        "非灵长生存圈",
        "通古斯卡圣域",
        "通古斯卡",
        "幸福累计都市",
        "迪拜",
        "深海电脑乐土",
        "SERAPH",
        "凹型虚数怪理",
        "幻想海沟",
        "幻想急航",
        "虚数大海战",
        "德川回天迷宫",
        "大奥",
        "牢狱塔",
        "全信长总进击",
    ];
    const NOISE_PREFIXES: &[&str] = &[
        "完成",
        "CLEAR",
        "主线物语",
        "菜单",
        "限时",
        "消耗",
        "举办期间",
        "剩余",
        "开放条件",
        "主线记录",
        "每日任务",
        "幕间物语",
        "强化任务",
    ];
    let completed_ys: Vec<f64> = rows
        .iter()
        .filter(|r| {
            r.ocr_confidence >= 0.88
                && matches!(canonical(&r.text).to_ascii_uppercase().as_str(), "完成" | "CLEAR")
        })
        .map(|r| r.region.y + r.region.h * 0.5)
        .collect();
    let is_completed = |cy: f64| completed_ys.iter().any(|y| (y - cy).abs() <= 0.11);

    // Leave room for the lower-right completion badge above 菜单 (y≈0.84).
    // A clipped third row must scroll into view before absence is meaningful.
    let mut visible: Vec<&OcrFragment> = rows
        .iter()
        .filter(|r| {
            r.ocr_confidence >= 0.90 && r.region.y >= 0.13 && r.region.y + r.region.h <= 0.73
        })
        .collect();
    visible.sort_by(|a, b| a.region.y.total_cmp(&b.region.y));

    let make_hit = |r: &OcrFragment| {
        let cx = (r.region.x + r.region.w * 0.5).clamp(0.55, 0.82);
        let cy = r.region.y + r.region.h * 0.5;
        (r.text.trim().to_string(), Point::new(cx, cy))
    };

    for r in &visible {
        let key = canonical(&r.text);
        let cy = r.region.y + r.region.h * 0.5;
        if is_completed(cy) {
            continue;
        }
        if KNOWN_INTERLUDE_KEYS
            .iter()
            .any(|known| key.contains(known) || known.contains(key.as_str()) && key.chars().count() >= 3)
        {
            return Some(make_hit(r));
        }
    }

    for r in &visible {
        let key = canonical(&r.text);
        let cy = r.region.y + r.region.h * 0.5;
        if is_completed(cy)
            || key.chars().count() < 3
            || key.chars().all(|c| c.is_ascii())
            || NOISE_PREFIXES.iter().any(|noise| key.starts_with(noise) || key.contains(noise))
        {
            continue;
        }
        return Some(make_hit(r));
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct BannerHit {
    pub(super) tap: Point,
    pub(super) header_y: Option<f64>,
    pub(super) top_body_y: Option<f64>,
    pub(super) bot_body_y: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BannerClearVerdict {
    HasUnread,
    ConfirmedCleared,
    NeedsRecenter { upward: bool },
    UncertainEnter,
}

pub(super) fn banner_match(rows: &[OcrFragment], war: &str, full: &str) -> Option<BannerHit> {
    let suffix = chapter_suffix(war, full);
    let final_chapter = is_final_chapter(war, full);
    let short_final_title = suffix == "终章" && final_chapter;
    let final_header = final_chapter.then(|| canonical(FINAL_CHAPTER_HEADER));
    let subtitle = subtitle_for(war, full);
    let war_key = distinctive_war_key(war);
    let exclusions: Vec<String> = chapter_exclusions(war, full)
        .iter()
        .map(|s| canonical(s))
        .filter(|s| !s.is_empty())
        .collect();
    // CN terminal cards can obscure the place-name line with the story badge.
    // The other long-name segment remains useful only as an exact, confident
    // catalog label; never accept generic Ordeal Call / a partial roman numeral.
    let mut labels: Vec<_> = distinctive_segments(subtitle).collect();
    for alias in chapter_aliases(war, full) {
        let canon = canonical(alias);
        if !canon.is_empty() && !labels.contains(&canon) {
            labels.push(canon);
        }
    }
    let excluded_ys: Vec<f64> = rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.90)
        .filter(|r| {
            let v = canonical(&r.text);
            !v.is_empty() && exclusions.iter().any(|ex| contains_whole_token(&v, ex))
        })
        .map(|r| r.region.y + r.region.h / 2.)
        .collect();
    let matched: Vec<(&OcrFragment, bool)> = rows
        .iter()
        .filter_map(|row| {
            let value = canonical(&row.text);
            if value.is_empty() || row.ocr_confidence < 0.92 || row.region.y + row.region.h >= 0.845
            {
                return None;
            }
            let cy = row.region.y + row.region.h / 2.;
            if excluded_ys.iter().any(|ey| (ey - cy).abs() <= 0.12) {
                return None;
            }
            let suffix_match = if short_final_title {
                final_chapter_short_title(&value)
            } else {
                suffix.chars().count() >= 2 && value.ends_with(&suffix)
            };
            let header_alias = final_header.as_ref() == Some(&value);
            let body_match = !header_alias && (suffix_match || labels.contains(&value));
            let war_match = header_alias || war_key.as_ref().is_some_and(|w| value == *w);
            (body_match || war_match).then_some((row, war_match && !body_match))
        })
        .collect();
    let (first, _) = *matched.first()?;
    // Two labels of the same chapter can appear inside one banner, but entries
    // farther apart are ambiguous and must not be guessed.
    if matched
        .iter()
        .skip(1)
        .any(|(other, _)| (other.region.y - first.region.y).abs() > 0.12)
    {
        return None;
    }
    let header_y = matched
        .iter()
        .find(|(_, is_war_only)| *is_war_only)
        .map(|(r, _)| r.region.y + r.region.h / 2.);
    let body_hits: Vec<&OcrFragment> = matched
        .iter()
        .filter(|(_, is_war_only)| !*is_war_only)
        .map(|(r, _)| *r)
        .collect();
    let top_body_y = body_hits
        .iter()
        .map(|r| r.region.y + r.region.h / 2.)
        .reduce(f64::min);
    let bot_body_y = body_hits
        .iter()
        .map(|r| r.region.y + r.region.h / 2.)
        .reduce(f64::max);
    // Prefer tapping inside the hexagonal banner body (subtitle / place-name line)
    // rather than the small outside ASCII header caption ("Lostbelt No.1") sitting
    // above the card. When only the outside header line matched, shift Y slightly
    // downward into the card body while staying clear of bottom-right 菜单.
    let tap = if let Some(body) = body_hits.first() {
        Point::new(
            (body.region.x + body.region.w / 2.).clamp(0.55, 0.87),
            body.region.y + body.region.h / 2.,
        )
    } else {
        Point::new(
            (first.region.x + first.region.w / 2.).clamp(0.55, 0.82),
            (first.region.y + first.region.h / 2. + 0.050).min(0.835),
        )
    };
    Some(BannerHit {
        tap,
        header_y,
        top_body_y,
        bot_body_y,
    })
}

#[cfg(test)]
pub(super) fn banner_point(rows: &[OcrFragment], war: &str, full: &str) -> Option<Point> {
    banner_match(rows, war, full).map(|hit| hit.tap)
}

/// Every banner of the 主线物语 archive has that label above it, at the height where the
/// terminal prints the chapter's own line. Recorded 2027-01-01, badges included.
pub(super) fn under_interlude_label(hit: &BannerHit, banners: &[OcrFragment]) -> Option<BannerHit> {
    let body = hit.top_body_y?;
    let label = banners
        .iter()
        .filter(|r| r.ocr_confidence >= 0.90 && canonical(&r.text) == "主线物语")
        .map(|r| r.region.y + r.region.h / 2.)
        .filter(|y| (0.03..=0.15).contains(&(body - y)))
        .reduce(f64::max)?;
    Some(BannerHit { header_y: Some(label), ..hit.clone() })
}

/// Evaluate whether a matched CN Terminal chapter banner is proven 100% cleared
/// (`-完成-` ribbon strictly below THIS banner + unobstructed top-right badge zone +
/// zero unread orange circle in BOTH OpenCV badge detection and OCR).
///
/// Any uncertainty, occlusion, or missing CV probe falls back safely to
/// `NeedsRecenter` (1 scroll) or `UncertainEnter` (enter chapter normally).
pub(super) fn evaluate_banner_clear_status(
    hit: &BannerHit,
    banners: &[OcrFragment],
    cv_badges: Option<&[TerminalBannerBadge]>,
) -> BannerClearVerdict {
    let Some(badges) = cv_badges else {
        return BannerClearVerdict::UncertainEnter;
    };
    let (badge_band_min, badge_band_max, complete_min, complete_max, expected_complete_y) =
        if let Some(hy) = hit.header_y {
            let expected_badge_y = hy + 0.028;
            (
                expected_badge_y - 0.055,
                expected_badge_y + 0.055,
                hy + 0.135,
                hy + 0.215,
                hy + 0.172,
            )
        } else if let (Some(top_y), Some(bot_y)) = (hit.top_body_y, hit.bot_body_y) {
            if bot_y - top_y >= 0.040 {
                let expected_badge_y = top_y - 0.031;
                (
                    expected_badge_y - 0.055,
                    expected_badge_y + 0.055,
                    bot_y + 0.020,
                    top_y + 0.160,
                    top_y + 0.116,
                )
            } else {
                // Single body line matched without ASCII header: could be line 1
                // (badge at y - 0.031) or line 2 (badge at y - 0.088). Cover both
                // conservatively so top-clipped banners (e.g. LB4 line 2 at y=0.197)
                // trigger recentering instead of falsely assuming zero badges.
                (
                    top_y - 0.120,
                    top_y + 0.025,
                    bot_y + 0.020,
                    top_y + 0.155,
                    top_y + 0.116,
                )
            }
        } else {
            return BannerClearVerdict::UncertainEnter;
        };

    // 1. Check for ANY unread badge first (both CV pixel detection and OCR digits
    // in the right-edge column). Uncleared chapters enter immediately without recentering.
    let cv_has_unread = badges
        .iter()
        .any(|b| b.y >= badge_band_min && b.y <= badge_band_max);
    let ocr_has_unread = banners.iter().any(|r| {
        if r.ocr_confidence < 0.75 || r.region.x < 0.895 || r.region.y + r.region.h >= 0.855 {
            return false;
        }
        let cy = r.region.y + r.region.h * 0.5;
        cy >= badge_band_min
            && cy <= badge_band_max
            && r.text.chars().any(|c| c.is_ascii_digit())
    });
    if cv_has_unread || ocr_has_unread {
        return BannerClearVerdict::HasUnread;
    }

    // 2. Require the entire badge inspection zone to sit cleanly inside the
    // unobstructed Terminal band (below top-right HUD 0.115, above bottom-right 菜单 0.855).
    if badge_band_min < 0.130 {
        return BannerClearVerdict::NeedsRecenter { upward: true };
    }
    if badge_band_max > 0.840 {
        return BannerClearVerdict::NeedsRecenter { upward: false };
    }

    // 3. Require positive OCR confirmation of THIS banner's own `-完成-` / `CLEAR`
    // ribbon strictly BELOW its title line (never borrowing the banner above!).
    let complete_found = banners.iter().any(|r| {
        if r.ocr_confidence < 0.85 || r.region.x < 0.50 || r.region.x > 0.93 {
            return false;
        }
        let cy = r.region.y + r.region.h * 0.5;
        cy >= complete_min
            && cy <= complete_max
            && matches!(
                // The dash before it can be read as 一.
                canonical(&r.text).to_ascii_uppercase().trim_start_matches('一'),
                "完成" | "CLEAR"
            )
    });
    if complete_found {
        return BannerClearVerdict::ConfirmedCleared;
    }

    // 4. If `-完成-` was not read only because this banner sits near bottom-right 菜单
    // (e.g. LB1 / OC1 sitting at y >= 0.70), scroll once to lift it into clear view.
    if expected_complete_y > 0.835 {
        return BannerClearVerdict::NeedsRecenter { upward: false };
    }
    BannerClearVerdict::UncertainEnter
}

pub(super) fn world_header(rows: &[OcrFragment]) -> bool {
    let high_conf = chapter_header_text(rows);
    if !high_conf.contains("OrdealCall") {
        return false;
    }

    // A faint chapter number can follow Call or be read between the two words.
    // Keep the recorded world header "Ordeal Call 0 d a a" valid.
    let numbered = |text: &str| {
        let mark = |c: char| matches!(c, 'I' | 'V' | 'l' | '1'..='4');
        text.split("Ordeal")
            .skip(1)
            .any(|tail| match tail.strip_prefix("Call") {
                Some(suffix) => suffix.starts_with(mark),
                None => tail.trim_start_matches(mark).starts_with("Call"),
            })
    };
    let relaxed: String = rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.50)
        // Preserve a misread I before canonical() removes punctuation.
        .map(|r| canonical(&r.text.replace('|', "I")))
        .collect();
    if numbered(&high_conf) || numbered(&relaxed) {
        return false;
    }

    // A faint title can rule out the world page, never confirm arrival.
    ![
        "虚数罗针",
        "平面之月",
        "不可逆废弃孔",
        "伊底",
        "新灵长后继战",
        "原型肇始",
        "人类裁决法庭",
        "三位一体",
        "梅塔特洛尼俄斯",
        "奏章",
    ]
    .iter()
    .any(|title| high_conf.contains(title) || relaxed.contains(title))
}

/// Resolve a unique `(x, y)` coordinate for a recognized spot name on a map.
/// Identical-coordinate story/free duplicates collapse into one point; if a name
/// appears at multiple distinct coordinates (e.g. `破神同盟基地`, `外围部`,
/// `格拉纳托`), returns `None` because on-screen OCR cannot tell which copy a
/// lone label plaque represents without an independent sibling anchor.
pub(super) fn resolve_unique_anchor(
    spots: &[MapSpot],
    observed_label: &str,
) -> Option<(f64, f64)> {
    if observed_label.is_empty() {
        return None;
    }
    let matching: Vec<&MapSpot> = spots
        .iter()
        .filter(|s| {
            !is_sentinel_spot(s)
                && std::iter::once(&s.name)
                    .chain(s.aliases.iter())
                    .any(|name| {
                        let lbl = spot_label(name);
                        !lbl.is_empty() && lbl == observed_label
                    })
        })
        .collect();
    if matching.is_empty() {
        return None;
    }
    let first = matching.first()?;
    if matching
        .iter()
        .all(|s| (s.x - first.x).abs() <= 1.0 && (s.y - first.y).abs() <= 1.0)
    {
        Some((first.x, first.y))
    } else {
        None
    }
}

/// Returns `true` when the chapter catalog contains two or more valid-coordinate
/// spots sharing any of `names` at distinct map coordinates (`> 1.0` apart),
/// meaning a lone label match on screen (or an already-open spot listing) is
/// ambiguous and must be disambiguated via a unique sibling map anchor.
pub(super) fn spot_name_has_distinct_coords(map: &ChapterMap, names: &[String]) -> bool {
    let labels: Vec<_> = names
        .iter()
        .map(|s| spot_label(s))
        .filter(|s| !s.is_empty())
        .collect();
    if labels.is_empty() {
        return false;
    }
    let matching: Vec<(f64, f64)> = map
        .spots
        .iter()
        .filter(|s| {
            !is_sentinel_spot(s)
                && std::iter::once(&s.name)
                    .chain(s.aliases.iter())
                    .any(|name| {
                        let lbl = spot_label(name);
                        !lbl.is_empty() && labels.contains(&lbl)
                    })
        })
        .map(|s| (s.x, s.y))
        .collect();
    let Some(first) = matching.first() else {
        return false;
    };
    matching
        .iter()
        .skip(1)
        .any(|(x, y)| ((x - first.0).powi(2) + (y - first.1).powi(2)).sqrt() > 1.0)
}

/// Locate a target spot on screen, disambiguating duplicate spot labels
/// (whether two copies are simultaneously visible OR only one copy of a
/// catalog-ambiguous spot name like OC4 `格拉纳托` `40509`/`40525` is on screen)
/// using a unique sibling anchor on the same frame and calibrated map scale.
/// Refuses to guess when no unique anchor confirms the right copy.
pub(super) fn spot_point_disambiguated(
    rows: &[OcrFragment],
    names: &[String],
    target_xy: (f64, f64),
    map: &ChapterMap,
    scale: (f64, f64),
) -> Option<Point> {
    let labels: HashSet<_> = names.iter().map(|s| spot_label(s)).collect();
    let known = catalog_labels(map);
    let visible = spot_hits(rows, |s| labels.contains(s) || known.contains(s))?;
    let hits: Vec<_> = visible
        .iter()
        .filter(|(label, _)| labels.contains(label))
        .map(|(_, point)| *point)
        .collect();
    if hits.is_empty() {
        return None;
    }
    let catalog_ambiguous = spot_name_has_distinct_coords(map, names);
    if hits.len() == 1 && !catalog_ambiguous {
        return Some(hits[0]);
    }
    if !map_geometry_trust(map) || !is_valid_spot_coord(target_xy.0, target_xy.1, map) {
        return None;
    }
    // Find a unique non-target anchor fragment on this frame.
    let mut label_counts = HashMap::new();
    for (label, _) in &visible {
        *label_counts.entry(label).or_insert(0) += 1;
    }
    let (anchor, (anchor_x, anchor_y)) = visible.iter().find_map(|(label, point)| {
        if labels.contains(label) || label_counts[label] != 1 {
            return None;
        }
        let coords = resolve_unique_anchor(&map.spots, label)?;
        is_valid_spot_coord(coords.0, coords.1, map).then_some((*point, coords))
    })?;
    let expected_screen = |xy: (f64, f64)| -> (f64, f64) {
        (
            anchor.x + (xy.0 - anchor_x) / scale.0,
            anchor.y + (xy.1 - anchor_y) / scale.1,
        )
    };
    let (exp_x, exp_y) = expected_screen(target_xy);
    // Only require distance-margin separation against *far* distinct copies
    // (projected distance >= 0.12 screen units, e.g. OC4 40509 vs 40525 or
    // OC1 40250/40260 vs 40273 or LB5 30603/30606 vs 30607). Close co-located
    // story/free overlays (like OC1 40208 at 54.7px / 0.063 screen units from
    // 40273) cannot be separated by coordinates alone and are instead protected
    // downstream by downgrading missing-quest results on ambiguous spots to
    // `NavError::Uncertain` rather than `SpotLocked`.
    let far_other_expected: Vec<(f64, f64)> = map
        .spots
        .iter()
        .filter(|s| {
            !is_sentinel_spot(s)
                && is_valid_spot_coord(s.x, s.y, map)
                && std::iter::once(&s.name)
                    .chain(s.aliases.iter())
                    .any(|n| labels.contains(&spot_label(n)))
                && ((s.x - target_xy.0).powi(2) + (s.y - target_xy.1).powi(2)).sqrt() > 1.0
        })
        .map(|s| expected_screen((s.x, s.y)))
        .filter(|(ox, oy)| ((ox - exp_x).powi(2) + (oy - exp_y).powi(2)).sqrt() >= 0.12)
        .collect();
    let mut ranked: Vec<(f64, f64, Point)> = hits
        .iter()
        .map(|p| {
            let d_target = ((p.x - exp_x).powi(2) + (p.y - exp_y).powi(2)).sqrt();
            let d_far_other = far_other_expected
                .iter()
                .map(|(ox, oy)| ((p.x - ox).powi(2) + (p.y - oy).powi(2)).sqrt())
                .fold(f64::INFINITY, f64::min);
            (d_target, d_far_other, *p)
        })
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (best_d, best_d_far_other, best_p) = ranked[0];
    if best_d > 0.18 || best_d + 0.08 > best_d_far_other {
        return None;
    }
    if let Some((second_d, _, _)) = ranked.get(1) {
        if second_d - best_d < 0.08 {
            return None;
        }
    }
    Some(best_p)
}

/// Bottom-left Master HUD (portrait, SQ/AP bar, gift box, mission clipboard).
pub(super) fn is_bottom_left_map_hud(p: Point) -> bool {
    p.y > 0.72 && p.x < 0.45
}

/// Bottom-right map chrome (blue map-mode toggle circle around x≈0.818 and
/// the `菜单` button at x>=0.85, y>=0.84).
pub(super) fn is_bottom_right_map_hud(p: Point) -> bool {
    p.y > 0.835 && p.x >= 0.80
}

pub(super) fn is_map_hud_zone(p: Point) -> bool {
    is_bottom_left_map_hud(p) || is_bottom_right_map_hud(p)
}

/// Compute safe map-pan swipe `(from, to)` endpoints centered in the open map
/// interior so neither end touches top headers/buttons, bottom-left Master HUD,
/// bottom-right `菜单`, or LB7 right-edge layer tabs (`x >= 0.85`).
pub(super) fn map_pan_swipe_endpoints(dx: f64, dy: f64) -> (Point, Point) {
    let from_x = (0.50 - dx * 0.40).clamp(0.32, 0.68);
    let from_y = (0.48 - dy * 0.35).clamp(0.32, 0.64);
    let to_x = (from_x + dx).clamp(0.14, 0.84);
    let to_y = (from_y + dy).clamp(0.16, 0.78);
    (Point::new(from_x, from_y), Point::new(to_x, to_y))
}

/// Where the name of the target has to be on this frame, although it was not read
/// there. Small names like 后山 get lost on the whole map but not in a close-up.
pub(super) fn missed_label_area(
    rows: &[OcrFragment],
    map: &ChapterMap,
    names: &[String],
    target: (f64, f64),
    scale: (f64, f64),
) -> Option<[f64; 4]> {
    if is_lb7_map(map) || !map_geometry_trust(map) || !is_valid_spot_coord(target.0, target.1, map) {
        return None;
    }
    if spot_point_disambiguated(rows, names, target, map, scale).is_some() {
        return None;
    }
    let labels: Vec<_> = rows
        .iter()
        .filter(|r| r.ocr_confidence >= 0.92)
        .map(|r| (spot_label(&r.text), r.region))
        .collect();
    let (x, y) = labels
        .iter()
        .filter(|(label, _)| labels.iter().filter(|(other, _)| other == label).count() == 1)
        .filter_map(|(label, at)| {
            let anchor = resolve_unique_anchor(&map.spots, label)?;
            let (dx, dy) = ((target.0 - anchor.0) / scale.0, (target.1 - anchor.1) / scale.1);
            Some((dx.hypot(dy), at.x + at.w * 0.5 + dx, at.y + at.h * 0.5 + dy))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, x, y)| (x, y))?;
    let point = Point::new(x, y);
    ((0.08..=0.92).contains(&x) && (0.14..=0.90).contains(&y) && !is_map_hud_zone(point)).then(|| {
        let left = (x - 0.14).clamp(0.0, 0.72);
        let top = (y - 0.09).clamp(0.08, 0.80);
        [left, top, 0.28, 0.18]
    })
}

// Use catalog geometry only to pan. A tap still requires an exact on-screen label.
pub(super) fn map_drag_scaled(
    rows: &[OcrFragment],
    spots: &[MapSpot],
    target: (f64, f64),
    scale: (f64, f64),
    gain: (f64, f64),
) -> Option<((f64, f64), String, Point)> {
    let mut label_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for r in rows.iter().filter(|r| r.ocr_confidence >= 0.92) {
        let lbl = spot_label(&r.text);
        if !lbl.is_empty() {
            *label_counts.entry(lbl).or_default() += 1;
        }
    }
    for row in rows.iter().filter(|r| r.ocr_confidence >= 0.92) {
        let lbl = spot_label(&row.text);
        if label_counts.get(&lbl).copied().unwrap_or(0) != 1 {
            continue;
        }
        let Some(anchor) = resolve_unique_anchor(spots, &lbl) else {
            continue;
        };
        let dx = target.0 - anchor.0;
        let dy = target.1 - anchor.1;
        if !dx.is_finite() || !dy.is_finite() || dx.abs().max(dy.abs()) > 20000. {
            continue;
        }
        let screen_pt = Point::new(
            row.region.x + row.region.w * 0.5,
            row.region.y + row.region.h * 0.5,
        );
        let offset_x = screen_pt.x - 0.5 + dx / scale.0;
        let offset_y = screen_pt.y - 0.45 + dy / scale.1;
        // If already near the center, the corresponding node may still be locked.
        if offset_x.abs() < 0.12 && offset_y.abs() < 0.12 {
            continue;
        }
        return Some((
            (
                -(offset_x / gain.0).clamp(-0.30, 0.30),
                -(offset_y / gain.1).clamp(-0.34, 0.34),
            ),
            lbl,
            screen_pt,
        ));
    }
    None
}

pub(super) fn validate_free_entry(view: &ChapterQuestObservation) -> Result<(), String> {
    validate_free_entry_at(view, 0)
}

pub(super) fn validate_free_entry_at(view: &ChapterQuestObservation, expected_ap: u32) -> Result<(), String> {
    if view.ap != Some(expected_ap) {
        return Err(format!("当前关卡未确认 {expected_ap} AP，已暂停，请核对优惠或刷新进度"));
    }
    if view.reward_claimed != Some(false) || view.first_clear_crystal != Some(true) {
        return Err("当前关卡未确认尚有首通圣晶石，已暂停，请重新核对进度".into());
    }
    let remaining = view
        .progress
        .zip(view.total)
        .and_then(|(progress, total)| (progress <= total).then_some(total - progress));
    if remaining.is_none_or(|n| n == 0) {
        return Err("未读清剩余首通阶段，已暂停，请重新核对进度".into());
    }
    Ok(())
}

fn is_cjk_ideograph(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF)
}

fn free_card_title_min_confidence(canonical_title: &str) -> f64 {
    // Four matching characters in a row are no accident, and small thin ones like
    // 千手千眼 are read right with 0.88.
    if canonical_title.chars().count() >= 4 && canonical_title.chars().all(is_cjk_ideograph) {
        0.84
    } else {
        0.90
    }
}

fn merge_title_fragments(parts: &[&OcrFragment]) -> OcrFragment {
    let x0 = parts
        .iter()
        .map(|f| f.region.x)
        .fold(f64::INFINITY, f64::min);
    let y0 = parts
        .iter()
        .map(|f| f.region.y)
        .fold(f64::INFINITY, f64::min);
    let x1 = parts
        .iter()
        .map(|f| f.region.x + f.region.w)
        .fold(f64::NEG_INFINITY, f64::max);
    let y1 = parts
        .iter()
        .map(|f| f.region.y + f.region.h)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_conf = parts
        .iter()
        .map(|f| f.ocr_confidence)
        .fold(f64::INFINITY, f64::min);
    let text = parts.iter().map(|f| f.text.as_str()).collect::<String>();
    OcrFragment {
        text,
        region: crate::screen::NormRect {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0.0),
            h: (y1 - y0).max(0.0),
        },
        ocr_confidence: min_conf,
    }
}

/// Resolve a unique free-quest card title from `rows`, supporting both single OCR
/// fragments and strictly contiguous same-line horizontal splits (2–3 adjacent
/// fragments on the same line, never skipping over intervening same-line text).
/// Enforces uniqueness across both single and merged matches.
pub(super) fn resolve_free_card_title(
    rows: &mut Vec<OcrFragment>,
    title: &str,
) -> Result<Option<usize>, String> {
    let canonical = |text: &str| fold_look_alikes(&canonical(text));
    let target = canonical(title);
    if target.is_empty() {
        return Ok(None);
    }
    let min_conf = free_card_title_min_confidence(&target);
    let single_indices: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.ocr_confidence >= min_conf && canonical(&row.text) == target)
        .map(|(i, _)| i)
        .collect();
    if single_indices.len() > 1 {
        return Err("同名自由关列表不唯一，请核对后重试".into());
    }

    // Group ALL non-empty fragments on each horizontal line (including lower-confidence
    // fragments) so an intervening token on the same line can never be skipped over.
    let mut non_empty: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| !canonical(&row.text).is_empty())
        .map(|(i, _)| i)
        .collect();
    non_empty.sort_by(|&a, &b| {
        let acy = rows[a].region.y + rows[a].region.h * 0.5;
        let bcy = rows[b].region.y + rows[b].region.h * 0.5;
        acy.total_cmp(&bcy)
            .then_with(|| rows[a].region.x.total_cmp(&rows[b].region.x))
    });

    let same_line_pair = |left: &OcrFragment, right: &OcrFragment| -> bool {
        let lcy = left.region.y + left.region.h * 0.5;
        let rcy = right.region.y + right.region.h * 0.5;
        let max_h = left.region.h.max(right.region.h);
        let min_h = left.region.h.min(right.region.h);
        if max_h > 0.0 && min_h > 0.0 && max_h / min_h > 2.2 {
            return false;
        }
        let y_tol = (max_h * 0.65).clamp(0.010, 0.022);
        (lcy - rcy).abs() <= y_tol
    };
    let same_line_adjacent = |left: &OcrFragment, right: &OcrFragment| -> bool {
        if !same_line_pair(left, right) {
            return false;
        }
        let gap = right.region.x - (left.region.x + left.region.w);
        (-0.015..=0.055).contains(&gap)
    };

    let mut lines: Vec<Vec<usize>> = Vec::new();
    for idx in non_empty {
        if let Some(line) = lines
            .iter_mut()
            .find(|line| same_line_pair(&rows[line[0]], &rows[idx]))
        {
            line.push(idx);
        } else {
            lines.push(vec![idx]);
        }
    }

    let mut merged_matches: Vec<OcrFragment> = Vec::new();
    let mut used_in_merge = vec![false; rows.len()];
    for line in &mut lines {
        line.sort_by(|&a, &b| {
            rows[a]
                .region
                .x
                .total_cmp(&rows[b].region.x)
                .then_with(|| rows[a].region.y.total_cmp(&rows[b].region.y))
        });
        for start in 0..line.len() {
            for win_len in [2usize, 3usize] {
                if start + win_len > line.len() {
                    continue;
                }
                let window = &line[start..start + win_len];
                if window.iter().any(|&idx| {
                    single_indices.contains(&idx)
                        || used_in_merge[idx]
                        || rows[idx].ocr_confidence < min_conf
                }) {
                    continue;
                }
                if !window
                    .windows(2)
                    .all(|pair| same_line_adjacent(&rows[pair[0]], &rows[pair[1]]))
                {
                    continue;
                }
                let joined: String = window.iter().map(|&idx| canonical(&rows[idx].text)).collect();
                if joined == target {
                    let parts: Vec<&OcrFragment> = window.iter().map(|&idx| &rows[idx]).collect();
                    merged_matches.push(merge_title_fragments(&parts));
                    for &idx in window {
                        used_in_merge[idx] = true;
                    }
                    break;
                }
            }
        }
    }

    if single_indices.len() + merged_matches.len() > 1 {
        return Err("同名自由关列表不唯一，请核对后重试".into());
    }
    if let Some(&idx) = single_indices.first() {
        return Ok(Some(idx));
    }
    if let Some(merged) = merged_matches.into_iter().next() {
        rows.push(merged);
        return Ok(Some(rows.len() - 1));
    }
    Ok(None)
}
