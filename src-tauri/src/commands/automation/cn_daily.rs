//! Locate an ember quest by its CN title. Only two category banners are tappable.
use crate::sync_util::MutexExt;
use super::{adb, AdbDeviceSettings, Server};
use crate::commands::quest_guide::QuestGuideCache;
use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator, DeviceOperationLease};
use crate::screen::{NormRect, OcrFragment, Point};
use std::{
    sync::{atomic::AtomicBool, Arc, Mutex},
    time::Duration,
};

fn normalized(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| if c == '殺' || c == '杀' { '暗' } else { c })
        .collect()
}

fn normalize_ap_digits(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '０'..='９' => char::from_u32('0' as u32 + (c as u32 - '０' as u32)).unwrap_or(c),
            '：' => ':',
            other => other.to_ascii_uppercase(),
        })
        .collect()
}

// A broken leading 1 can look like punctuation in AP:0.
fn punctuated_zero(label: &str) -> bool {
    label
        .strip_prefix("AP")
        .and_then(|s| s.strip_prefix([':', '.', '·']))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b == b'0'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ApReading {
    Missing,
    Unconfirmed(Vec<u32>),
    Unique(u32),
    Conflict,
}

impl ApReading {
    pub(super) fn confirmed(&self) -> Option<u32> {
        match self {
            Self::Unique(v) => Some(*v),
            Self::Missing | Self::Unconfirmed(_) | Self::Conflict => None,
        }
    }

    pub(super) fn from_sidecar(ap: Option<u32>, conflict: bool, mut observed: Vec<u32>) -> Self {
        if conflict {
            return Self::Conflict;
        }
        observed.sort_unstable();
        observed.dedup();
        if let Some(v) = ap {
            if observed.iter().any(|&o| o != v) {
                Self::Conflict
            } else {
                Self::Unique(v)
            }
        } else {
            match observed.len() {
                0 => Self::Missing,
                1 => Self::Unconfirmed(observed),
                _ => Self::Conflict,
            }
        }
    }
}

pub(super) fn merge_free_quest_ap(ocr_ap: ApReading, sidecar_ap: ApReading) -> ApReading {
    use ApReading::*;
    match (ocr_ap, sidecar_ap) {
        (Conflict, _) | (_, Conflict) => Conflict,
        (Missing, other) | (other, Missing) => other,
        (Unique(a), Unique(b)) if a == b => Unique(a),
        (Unique(a), Unconfirmed(obs)) | (Unconfirmed(obs), Unique(a)) => {
            ApReading::from_sidecar(Some(a), false, obs)
        }
        (Unconfirmed(mut a), Unconfirmed(b)) => {
            a.extend(b);
            ApReading::from_sidecar(None, false, a)
        }
        _ => Conflict,
    }
}

// Keep mixed digits such as "4O" as a veto, never as an authorized price.
fn nonzero_hint(text: &str) -> Option<u32> {
    let text = text
        .strip_prefix("消耗AP")
        .or_else(|| text.strip_prefix("AP"))
        .or_else(|| text.strip_prefix('P'))
        .unwrap_or(text)
        .trim_start_matches(['为', ':', '.', '·']);
    text.replace(['O', '〇'], "0")
        .parse()
        .ok()
        .filter(|&v| v > 0)
}

fn has_incompatible_cost(text: &str) -> bool {
    if [
        "失败时无消耗",
        "御铃行灯",
        "御鈴行燈",
        "消耗道具",
        "风暴罐",
        "虚数道具",
        "虚数之",
        "KP",
    ]
    .iter()
    .any(|marker| text.contains(marker))
    {
        return true;
    }
    // A name and a positive quantity can occupy one OCR box (入场券2).
    // Do not treat a level, progress fraction, reward or countdown as a price.
    let name = text.trim_end_matches(|c: char| c.is_ascii_digit());
    let quantity = &text[name.len()..];
    let name = name.trim_end_matches(['×', 'X', 'Ｘ']);
    quantity.bytes().any(|c| c != b'0')
        && name.chars().count() >= 2
        && name.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        && ![
            "等级",
            "推荐",
            "进度",
            "进行度",
            "报酬",
            "奖励",
            "掉落",
            "已获取",
            "剩余",
            "期间",
            "限定",
            "助战",
        ]
        .iter()
        .any(|label| name.contains(label))
}

// Same 1080p card coordinates as read_cn_free_quest: title center at +40.
fn card_y(row: &OcrFragment, fragment: &OcrFragment) -> f64 {
    let title_center = row.region.y + row.region.h / 2.;
    let center = fragment.region.y + fragment.region.h / 2.;
    (center - title_center) * 1080. + 40.
}

fn in_cost_band(row: &OcrFragment, fragment: &OcrFragment) -> bool {
    (0.55..0.73).contains(&fragment.region.x) && (60.0..=185.0).contains(&card_y(row, fragment))
}

fn cost_right(row: &OcrFragment, fragments: &[OcrFragment]) -> f64 {
    // 0.690 is already left of the earliest supported progress arrow.
    fragments
        .iter()
        .filter(|f| {
            if f.region.x < 0.65 || !in_cost_band(row, f) {
                return false;
            }
            let text = normalize_ap_digits(&f.text);
            ["进度", "进行度", "报酬", "已获取", "奖励", "/"]
                .iter()
                .any(|key| text.contains(key))
                || text.starts_with(['×', 'X', 'Ｘ'])
        })
        .map(|f| f.region.x - 3. / 1920.)
        .fold(0.690, f64::min)
}

pub(super) fn quest_row_reading(
    fragments: &[OcrFragment],
    title: &str,
) -> Option<(Point, ApReading)> {
    let target = normalized(title);
    let row = fragments
        .iter()
        .find(|f| f.ocr_confidence >= 0.90 && normalized(&f.text) == target)?;
    let raw_cost_line: Vec<_> = fragments.iter().filter(|f| in_cost_band(row, f)).collect();
    let mut values = Vec::new();
    let mut low_conf_values = Vec::new();
    let mut incompatible_cost = false;
    let right = cost_right(row, fragments);
    // A campaign price is veto evidence only. Never parse its countdown.
    for f in fragments {
        if f.region.x < 0.62 || !(150.0..=245.0).contains(&card_y(row, f)) {
            continue;
        }
        let text = normalize_ap_digits(&f.text);
        for suffix in text.split("消耗AP").skip(1) {
            let price = suffix
                .trim_start_matches(['为', ':'])
                .split(|c: char| !c.is_ascii_digit() && c != 'O' && c != '〇')
                .next()
                .unwrap_or_default();
            if let Some(value) = nonzero_hint(price) {
                low_conf_values.push(value);
            }
        }
    }
    for f in &raw_cost_line {
        let text = normalize_ap_digits(&f.text);
        // A standalone digit (including split A / P / 20) cannot authorize
        // an entry, but must survive a merge with a sidecar zero.
        if (110.0..=182.0).contains(&card_y(row, f))
            && (0.595..right).contains(&(f.region.x + f.region.w / 2.))
        {
            if let Some(value) = nonzero_hint(&text) {
                low_conf_values.push(value);
            }
        }
        if has_incompatible_cost(&text) {
            incompatible_cost = true;
        }
        let stripped = text.strip_prefix("消耗").unwrap_or(&text);
        let Some(rest) = stripped.strip_prefix("AP") else {
            continue;
        };
        let digits = rest.strip_prefix(':').unwrap_or(rest);
        if punctuated_zero(stripped) {
            low_conf_values.push(0);
        } else if let Ok(value) = digits.parse::<u32>() {
            if f.ocr_confidence >= 0.88 {
                values.push(value);
            } else {
                low_conf_values.push(value);
            }
        } else if let Some(value) = nonzero_hint(digits) {
            low_conf_values.push(value);
        }
        // A merged APO can overlap another detection of the actual cost.
        // Keep nonzero evidence even if only the sidecar sees a clear 0.
        if !matches!(digits, "" | "O" | "〇" | "Q" | "D" | "C" | "I" | "0") {
            continue;
        }
        for number in &raw_cost_line {
            if (number.region.y - f.region.y).abs() >= 0.025
                || number.region.x + number.region.w / 2. >= right
                || number.region.x < f.region.x + f.region.w * 0.45
                || number.region.x > f.region.x + f.region.w + 0.045
            {
                continue;
            }
            let token = normalize_ap_digits(&number.text);
            if digits.is_empty() && number.region.x >= f.region.x + f.region.w * 0.65 {
                if let Ok(value) = token.parse::<u32>() {
                    if f.ocr_confidence >= 0.88 && number.ocr_confidence >= 0.88 {
                        values.push(value);
                    } else {
                        low_conf_values.push(value);
                    }
                    continue;
                }
            }
            if let Some(value) = nonzero_hint(&token) {
                low_conf_values.push(value);
            }
        }
    }
    values.sort_unstable();
    values.dedup();
    low_conf_values.sort_unstable();
    low_conf_values.dedup();
    let ap = match values.as_slice() {
        _ if incompatible_cost => ApReading::Conflict,
        [] => match low_conf_values.len() {
            0 => ApReading::Missing,
            1 => ApReading::Unconfirmed(low_conf_values),
            _ => ApReading::Conflict,
        },
        [v] => {
            if low_conf_values.iter().any(|&lv| lv != *v) {
                ApReading::Conflict
            } else {
                ApReading::Unique(*v)
            }
        }
        _ => ApReading::Conflict,
    };
    Some((
        Point::new(
            row.region.x + row.region.w / 2.,
            row.region.y + row.region.h / 2.,
        ),
        ap,
    ))
}

pub(super) fn quest_row(fragments: &[OcrFragment], title: &str) -> Option<(Point, Option<u32>)> {
    quest_row_reading(fragments, title).map(|(p, ap)| (p, ap.confirmed()))
}

// A discounted yellow zero is sometimes OCR'd as the letter O in "APO", split into
// "AP" + "O", or dropped beside bare "AP". Request a separate numeric read instead
// of treating non-numeric glyphs as zero.
fn ambiguous_ap<'a>(
    fragments: &'a [OcrFragment],
    title: &str,
) -> Option<(&'a OcrFragment, &'a OcrFragment)> {
    let target = normalized(title);
    let row = fragments
        .iter()
        .find(|f| f.ocr_confidence >= 0.90 && normalized(&f.text) == target)?;
    let mut matches = fragments.iter().filter(|f| {
        if f.ocr_confidence < 0.88 || !in_cost_band(row, f) {
            return false;
        }
        let text = normalize_ap_digits(&f.text);
        let stripped = text.strip_prefix("消耗").unwrap_or(&text);
        matches!(stripped, "APO" | "AP〇" | "APQ" | "APD" | "AP") || punctuated_zero(stripped)
    });
    let value = matches.next()?;
    matches.next().is_none().then_some((row, value))
}

pub(super) fn ambiguous_ap_digits_region(
    fragments: &[OcrFragment],
    title: &str,
) -> Option<NormRect> {
    if !matches!(
        quest_row_reading(fragments, title)?.1,
        ApReading::Missing | ApReading::Unconfirmed(_)
    ) {
        return None;
    }
    let (row, ap) = ambiguous_ap(fragments, title)?;
    let x = if (0.60..=0.68).contains(&ap.region.x) {
        0.632
    } else {
        (ap.region.x + ap.region.w * 0.45).clamp(0.58, 0.632)
    };
    Some(NormRect {
        x,
        y: (ap.region.y - 0.01).max(0.0),
        w: cost_right(row, fragments) - x,
        h: (ap.region.h + 0.02).min(1.0),
    })
}

pub(super) fn quest_row_with_numeric_ap_reading(
    fragments: &[OcrFragment],
    title: &str,
    digits: &[OcrFragment],
) -> Option<(Point, ApReading)> {
    let original = quest_row_reading(fragments, title)?;
    let Some(area) = ambiguous_ap_digits_region(fragments, title) else {
        return Some(original);
    };
    let mut values = Vec::new();
    let mut low_conf_values = match &original.1 {
        ApReading::Unconfirmed(obs) => obs.clone(),
        _ => Vec::new(),
    };
    for f in digits {
        let cx = f.region.x + f.region.w / 2.;
        let cy = f.region.y + f.region.h / 2.;
        if !(cx >= area.x && cx <= area.x + area.w && cy >= area.y && cy <= area.y + area.h) {
            continue;
        }
        let token = normalize_ap_digits(&f.text);
        if has_incompatible_cost(&token) {
            return Some((original.0, ApReading::Conflict));
        }
        if let Ok(value) = token.parse::<u32>() {
            if f.ocr_confidence >= 0.95 {
                values.push(value);
            } else {
                low_conf_values.push(value);
            }
        } else if let Some(value) = nonzero_hint(&token) {
            low_conf_values.push(value);
        }
    }
    values.sort_unstable();
    values.dedup();
    low_conf_values.sort_unstable();
    low_conf_values.dedup();
    if values.len() > 1 {
        return Some((original.0, ApReading::Conflict));
    }
    if values.is_empty() {
        let reading = match low_conf_values.len() {
            0 => ApReading::Missing,
            1 => ApReading::Unconfirmed(low_conf_values),
            _ => ApReading::Conflict,
        };
        return Some((original.0, reading));
    }
    let candidate = values[0];
    if low_conf_values.iter().any(|&lv| lv != candidate) {
        return Some((original.0, ApReading::Conflict));
    }
    let mut verified = ambiguous_ap(fragments, title)?.1.clone();
    verified.text = format!("AP{candidate}");
    let mut combined = fragments.to_vec();
    combined.push(verified);
    quest_row_reading(&combined, title)
}

pub(super) fn quest_row_with_numeric_ap(
    fragments: &[OcrFragment],
    title: &str,
    digits: &[OcrFragment],
) -> Option<(Point, Option<u32>)> {
    quest_row_with_numeric_ap_reading(fragments, title, digits).map(|(p, ap)| (p, ap.confirmed()))
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuestLocationResult {
    pub quest_id: Option<u32>,
    pub message: String,
    pub displayed_ap: Option<u32>,
}

pub(super) fn located(fragments: &[OcrFragment], title: &str) -> Option<(String, Option<u32>)> {
    let (_, ap) = quest_row(fragments, title)?;
    let message = match ap {
        Some(ap) => format!("已定位「{title}」，画面显示 {ap} AP"),
        None => format!("已定位「{title}」"),
    };
    Some((message, ap))
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Menu {
    EnhancementMain,
    EnhancementMenu,
    Terminal,
    Gate,
    Daily,
}

fn navigate(
    app: crate::ProfileApp,
    serial: Option<String>,
    titles: Vec<String>,
    enter_at_ap: Option<u32>,
    lease: DeviceOperationLease,
) -> Result<(String, Option<u32>), String> {
    let mut device = adb::Adb::new(&app, serial);
    device.connect_for_automation()?;
    lease.bind_device(device.serial().ok_or("ADB 尚未连接")?)?;
    let cancel = lease.cancellation();
    let mut cv = super::cn_nav::CnSidecarGuard::acquire(&app, &device, &cancel)?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = dir.path().join("daily.png");
    let mut tapped = None;
    let mut wait_count = 0;
    let mut last_daily = Vec::new();
    let mut gate_scrolls = 0;
    let mut upward = false;
    let mut need_fresh = false;
    for _ in 0..48 {
        let ((w, h), menu) = super::cn_nav::observe_file_with_recovery(
            &app,
            &mut cv,
            &device,
            &cancel,
            &file,
            need_fresh,
            |cv, file, size| {
                let find = |cv: &mut crate::screen::SidecarClient, screen, key| {
                    cv.find_element_by_name(Some(file), screen, key)
                        .map(|m| m.found.then_some(Point::new(m.x, m.y)))
                        .map_err(|e| e.to_string())
                };
                let menu = if find(cv, "ServantEnhancement", "detect")?.is_some()
                    && find(cv, "ServantEnhancement", "variants.main.detect")?.is_some()
                {
                    Some(Menu::EnhancementMain)
                } else if find(cv, "Enhancement", "synthesisMenuTitle")?.is_some()
                    && find(cv, "ServantEnhancement", "closeTargetList")?.is_some()
                    && find(cv, "Enhancement", "terminalMenu")?.is_some()
                {
                    Some(Menu::EnhancementMenu)
                } else if find(cv, "DailyQuestMenu", "dailyTitle")?.is_some() {
                    if find(cv, "DailyQuestMenu", "infoPanel")?.is_some() {
                        return Err("请先关闭左侧关卡情报，再定位种火本".into());
                    }
                    Some(Menu::Daily)
                } else if find(cv, "DailyQuestMenu", "gateTitle")?.is_some() {
                    Some(Menu::Gate)
                } else if find(cv, "Enhancement", "terminalMenu")?.is_some()
                    && (find(cv, "Enhancement", "terminalTitle")?.is_some()
                        || cv
                            .ocr_region(
                                Some(file),
                                NormRect {
                                    x: 0.0,
                                    y: 0.0,
                                    w: 0.14,
                                    h: 0.12,
                                },
                            )
                            .map_err(|e| e.to_string())?
                            .fragments
                            .iter()
                            .any(|f| {
                                f.ocr_confidence >= 0.85
                                    && crate::screen::ocr_text::canonical_alnum(&f.text) == "通知"
                            }))
                {
                    Some(Menu::Terminal)
                } else {
                    None
                };
                Ok((size, menu))
            },
        )?;
        need_fresh = false;
        let find = |cv: &mut crate::screen::SidecarClient, screen, key| {
            cv.find_element_by_name(Some(&file), screen, key)
                .map(|m| m.found.then_some(Point::new(m.x, m.y)))
                .map_err(|e| e.to_string())
        };
        if menu.is_none() || tapped.is_some() && menu == tapped {
            if wait_count >= 5 {
                return Err("请在国服终端、迦勒底之门或每日任务页重试".into());
            }
            wait_count += 1;
            cancel.wait(Duration::from_millis(450));
            continue;
        }
        wait_count = 0;
        let menu = menu.unwrap();
        if matches!(menu, Menu::EnhancementMain | Menu::EnhancementMenu) {
            let point = if menu == Menu::EnhancementMenu {
                find(&mut cv, "ServantEnhancement", "closeTargetList")?
            } else {
                let back = find(&mut cv, "ServantEnhancement", "backToEnhancementMenu")?
                    .or(find(&mut cv, "ServantEnhancement", "closeTargetList")?);
                if cv.find_ember_materials(&file, "tray")?.empty != Some(20) {
                    return Err("强化栏中已有素材，请先处理本批，再前往补种火".into());
                }
                back
            }
            .ok_or("未识别返回强化菜单的按钮")?;
            cancel.check()?;
            crate::touch::tap_humanized_with_cv(&device, &cv, (w, h), point)?;
            tapped = Some(menu);
            need_fresh = true;
            cancel.wait(Duration::from_millis(900));
            continue;
        }
        let mut toward_top = menu == Menu::Terminal;
        if menu == Menu::Daily {
            let result = cv
                .ocr_region(
                    Some(&file),
                    NormRect {
                        x: 0.600,
                        y: 0.13,
                        w: 0.270,
                        h: 0.72,
                    },
                )
                .map_err(|e| e.to_string())?;
            for title in &titles {
                if let Some((point, ap)) = quest_row(&result.fragments, title) {
                    if let Some(expected) = enter_at_ap {
                        if ap != Some(expected) {
                            return Err("游戏中的 AP 与定位结果不一致，请重新定位关卡".into());
                        }
                        cancel.check()?;
                        crate::touch::tap_humanized_with_cv(&device, &cv, (w, h), point)?;
                        let deadline = std::time::Instant::now() + Duration::from_secs(10);
                        while std::time::Instant::now() < deadline {
                            cancel.wait(Duration::from_millis(400));
                            let arrived = super::cn_nav::observe_with_recovery(
                                &app,
                                &mut cv,
                                &device,
                                &cancel,
                                &file,
                                true,
                                |cv, file, _| {
                                    Ok(cv.detect(Some(file)).map_err(|e| e.to_string())?
                                        == crate::screen::Screen::SupportSelect)
                                },
                            )?;
                            if arrived {
                                return Ok((format!("已到达「{title}」助战列表"), None));
                            }
                        }
                        return Err("已点选一次关卡，未到达助战页。请核对游戏画面及自然 AP".into());
                    }
                    return Ok(located(&result.fragments, title).unwrap());
                }
            }
            let visible: Vec<_> = result
                .fragments
                .iter()
                .filter(|f| f.ocr_confidence >= 0.88)
                .map(|f| normalized(&f.text))
                .filter(|s| s.chars().count() >= 6)
                .collect();
            if visible.is_empty() {
                return Err("当前列表文字无法识别，请将一行关卡完整显示后重试".into());
            }
            if visible == last_daily {
                if upward {
                    break;
                }
                upward = true;
            }
            last_daily = visible;
            toward_top = upward;
        } else {
            let key = if menu == Menu::Terminal {
                "gateEntry"
            } else {
                "dailyEntry"
            };
            if let Some(point) = find(&mut cv, "DailyQuestMenu", key)? {
                cancel.check()?;
                crate::touch::tap_humanized_with_cv(&device, &cv, (w, h), point)?;
                tapped = Some(menu);
                need_fresh = true;
                cancel.wait(Duration::from_millis(900));
                continue;
            }
            // The gate remembers its scroll position. Search toward the later
            // banners first, then back toward the first banner when resuming.
            if menu == Menu::Gate {
                gate_scrolls += 1;
                toward_top = gate_scrolls > 6;
            }
        }
        cancel.check()?;
        let top = Point::new(0.72, 0.26).to_physical(w, h);
        let bottom = Point::new(0.72, 0.76).to_physical(w, h);
        let (from, to) = if toward_top {
            (top, bottom)
        } else {
            (bottom, top)
        };
        crate::touch::swipe_settled_with_cv(&device, &cv, (w, h), from, to, 380, 240)?;
        need_fresh = true;
        cancel.wait(Duration::from_millis(700));
    }
    Err("当前每日任务中未找到指定的种火本，请核对开放职阶与活动时段".into())
}

#[tauri::command]
pub(crate) async fn locate_cn_ember_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
) -> Result<QuestLocationResult, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("种火本定位使用国服菜单".into());
    }
    let title = cache
        .ember_title(quest_id)
        .await
        .ok_or("请先在国服目录选择种火本")?;
    let (message, displayed_ap) = locate_titles(app, vec![title], None, None).await?;
    Ok(QuestLocationResult {
        quest_id: Some(quest_id),
        message,
        displayed_ap,
    })
}

fn extreme_titles(class: &str) -> Result<Vec<String>, String> {
    let pair = match class {
        "剑" | "骑" => vec!["剑·骑", "骑·剑"],
        "枪" | "暗" | "杀" => vec!["枪·暗", "暗·枪"],
        "术" | "弓" => vec!["弓·术", "术·弓"],
        "" | "狂" => vec!["剑·骑", "骑·剑", "枪·暗", "暗·枪", "弓·术", "术·弓"],
        _ => return Err("未识别种火职阶".into()),
    };
    Ok(pair
        .into_iter()
        .chain(["随机"])
        .map(|types| format!("每日替换 搜集种火<{types}篇> 极级"))
        .collect())
}

#[tauri::command]
pub(crate) async fn locate_cn_ember_for_class(
    app: crate::ProfileApp,
    ember_class: String,
) -> Result<QuestLocationResult, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("种火本定位使用国服菜单".into());
    }
    let (message, displayed_ap) = locate_titles(app, extreme_titles(&ember_class)?, None, None).await?;
    Ok(QuestLocationResult {
        quest_id: None,
        message,
        displayed_ap,
    })
}

#[tauri::command]
pub(crate) async fn enter_cn_ember_quest(
    app: crate::ProfileApp,
    cache: tauri::State<'_, QuestGuideCache>,
    quest_id: u32,
    expected_ap: u32,
) -> Result<String, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("补刷使用国服菜单".into());
    }
    let title = cache
        .ember_title(quest_id)
        .await
        .ok_or("请重新选择国服种火本")?;
    let (result, _) = locate_titles(app.clone(), vec![title.clone()], Some(expected_ap), None).await?;
    super::cn_bond_workflow::remember_route(&app, quest_id, expected_ap, &title, true)?;
    Ok(result)
}

pub(crate) async fn enter_cn_ember_quest_controlled(
    app: crate::ProfileApp,
    quest_id: u32,
    expected_ap: u32,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    let global = app.global().clone();
    let cache = tauri::Manager::state::<QuestGuideCache>(&global);
    let title = cache
        .ember_title(quest_id)
        .await
        .ok_or("请重新选择国服种火本")?;
    let (result, _) = locate_titles(
        app.clone(),
        vec![title.clone()],
        Some(expected_ap),
        Some(cancel),
    )
    .await?;
    super::cn_bond_workflow::remember_route(&app, quest_id, expected_ap, &title, true)?;
    Ok(result)
}

async fn locate_titles(
    app: crate::ProfileApp,
    titles: Vec<String>,
    enter_at_ap: Option<u32>,
    external_cancel: Option<Arc<AtomicBool>>,
) -> Result<(String, Option<u32>), String> {
    let lease = app
        .state::<DeviceOperationCoordinator>()
        .reserve(DeviceOperation::NavigateMenus)?;
    let serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _link =
            crate::device_operation::CancellationLink::new(external_cancel, lease.cancellation());
        lease.cancellation().check()?;
        navigate(app, serial, titles, enter_at_ap, lease)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recorded_discount_zero_requires_an_independent_numeric_read() {
        #[derive(serde::Deserialize)]
        struct Replay {
            row: Vec<OcrFragment>,
            digits: Vec<OcrFragment>,
        }
        let frame: Replay =
            serde_json::from_str(include_str!("fixtures/chapter-clear/ap-zero-ocr.json")).unwrap();
        assert_eq!(quest_row(&frame.row, "幻想巡游").unwrap().1, None);
        assert_eq!(
            quest_row_with_numeric_ap(&frame.row, "幻想巡游", &frame.digits)
                .unwrap()
                .1,
            Some(0)
        );
        // The same-card campaign text alone, or a digit from another row, is not AP evidence.
        assert_eq!(
            quest_row_with_numeric_ap(&frame.row, "幻想巡游", &[])
                .unwrap()
                .1,
            None
        );
        let mut other = frame.digits.clone();
        other[0].region.y += 0.26;
        assert_eq!(
            quest_row_with_numeric_ap(&frame.row, "幻想巡游", &other)
                .unwrap()
                .1,
            None
        );
        let mut rows = frame.row.clone();
        rows.iter_mut().find(|r| r.text == "APO").unwrap().text = "AP22".into();
        assert_eq!(
            quest_row_with_numeric_ap(&rows, "幻想巡游", &frame.digits)
                .unwrap()
                .1,
            Some(22)
        );
        assert!(ambiguous_ap_digits_region(&rows, "幻想巡游").is_none());
        let mut unreadable = frame.digits.clone();
        unreadable[0].text = "O".into();
        assert_eq!(
            quest_row_with_numeric_ap(&frame.row, "幻想巡游", &unreadable)
                .unwrap()
                .1,
            None
        );
    }
    #[test]
    fn punctuated_zero_requires_a_numeric_reread_and_cannot_override_a_conflict() {
        let frag = |text: &str, x, y, w| OcrFragment {
            text: text.into(),
            region: NormRect { x, y, w, h: 0.032 },
            ocr_confidence: 0.961,
        };
        for token in ["AP:0", "AP：0", "AP.0", "AP·0", "消耗 AP：０"] {
            let row = [
                frag("幻想巡游", 0.61, 0.19, 0.15),
                frag(token, 0.61, 0.29, 0.052),
                frag("消耗AP0！举办期间12日", 0.73, 0.34, 0.21),
            ];
            assert_eq!(quest_row(&row, "幻想巡游").unwrap().1, None, "{token}");
            let reread = |text| {
                let digits = [frag(text, 0.642, 0.29, 0.016)];
                quest_row_with_numeric_ap_reading(&row, "幻想巡游", &digits)
                    .unwrap()
                    .1
            };
            assert_eq!(reread(token).confirmed(), None);
            assert_eq!(reread("0"), ApReading::Unique(0));
            let broken = ApReading::from_sidecar(None, true, vec![0]);
            assert_eq!(merge_free_quest_ap(reread("0"), broken), ApReading::Conflict);
            assert_eq!(reread("10").confirmed(), None);
        }
    }

    #[test]
    fn split_ap_zero_is_read_only_from_same_row_and_conflicts_are_unknown() {
        let frag = |text: &str, x, y, w| OcrFragment {
            text: text.into(),
            region: NormRect { x, y, w, h: 0.025 },
            ocr_confidence: 0.99,
        };
        let mut rows = vec![
            frag("幻想巡游", 0.61, 0.2, 0.15),
            frag("AP", 0.61, 0.29, 0.022),
            frag("0", 0.637, 0.29, 0.013),
            frag("22", 0.64, 0.6, 0.02),
        ];
        assert_eq!(quest_row(&rows, "幻想巡游").unwrap().1, Some(0));
        assert_eq!(
            quest_row_reading(&rows, "幻想巡游").unwrap().1,
            ApReading::Unique(0)
        );
        rows.push(frag("AP22", 0.61, 0.30, 0.05));
        assert_eq!(quest_row(&rows, "幻想巡游").unwrap().1, None);
        assert_eq!(
            quest_row_reading(&rows, "幻想巡游").unwrap().1,
            ApReading::Conflict
        );
        // Conflict on either source MUST NOT be overridden by a fallback `Unique(0)`.
        assert_eq!(
            merge_free_quest_ap(ApReading::Conflict, ApReading::Unique(0)),
            ApReading::Conflict
        );
        assert_eq!(
            merge_free_quest_ap(ApReading::Unique(0), ApReading::Conflict),
            ApReading::Conflict
        );
        assert_eq!(
            merge_free_quest_ap(ApReading::Unique(22), ApReading::Unique(0)),
            ApReading::Conflict
        );
        assert_eq!(
            merge_free_quest_ap(ApReading::Missing, ApReading::Unique(0)),
            ApReading::Unique(0)
        );
        assert_eq!(
            merge_free_quest_ap(ApReading::Unique(0), ApReading::Missing),
            ApReading::Unique(0)
        );
        assert_eq!(
            merge_free_quest_ap(ApReading::Missing, ApReading::Missing),
            ApReading::Missing
        );
        assert_eq!(
            merge_free_quest_ap(
                ApReading::Unconfirmed(vec![0]),
                ApReading::Unconfirmed(vec![22])
            ),
            ApReading::Conflict
        );
        assert_eq!(
            merge_free_quest_ap(
                ApReading::Unconfirmed(vec![0]),
                ApReading::Unconfirmed(vec![0])
            ),
            ApReading::Unconfirmed(vec![0])
        );
        // Unconfirmed sub-threshold nonzero evidence on either side blocks a 0 fallback.
        assert_eq!(
            merge_free_quest_ap(ApReading::Unique(0), ApReading::Unconfirmed(vec![40])),
            ApReading::Conflict
        );
        assert_eq!(
            merge_free_quest_ap(ApReading::Unconfirmed(vec![40]), ApReading::Unique(0)),
            ApReading::Conflict
        );
        assert_eq!(
            merge_free_quest_ap(ApReading::Unique(0), ApReading::Unconfirmed(vec![0])),
            ApReading::Unique(0)
        );
        assert_eq!(
            ApReading::from_sidecar(None, false, vec![40]),
            ApReading::Unconfirmed(vec![40])
        );
        assert_eq!(
            ApReading::from_sidecar(None, false, vec![40, 0]),
            ApReading::Conflict
        );
    }
    #[test]
    fn numeric_ap_reread_flags_conflict_when_low_conf_nonzero_disagrees_with_zero() {
        let frag = |text: &str, x, y, w, conf| OcrFragment {
            text: text.into(),
            region: NormRect { x, y, w, h: 0.032 },
            ocr_confidence: conf,
        };
        let rows = vec![
            frag("幻想巡游", 0.61, 0.20, 0.15, 0.99),
            frag("APO", 0.613, 0.292, 0.037, 0.96),
        ];
        let conflicting_digits = vec![
            frag("40", 0.638, 0.292, 0.020, 0.88),
            frag("0", 0.638, 0.292, 0.016, 0.98),
        ];
        assert_eq!(
            quest_row_with_numeric_ap_reading(&rows, "幻想巡游", &conflicting_digits)
                .unwrap()
                .1,
            ApReading::Conflict
        );
        // Low-conf 40 alone stays Unconfirmed([40]), never Missing, so sidecar Unique(0) cannot override it.
        let low_only = vec![frag("40", 0.638, 0.292, 0.020, 0.88)];
        let reading = quest_row_with_numeric_ap_reading(&rows, "幻想巡游", &low_only)
            .unwrap()
            .1;
        assert_eq!(reading, ApReading::Unconfirmed(vec![40]));
        assert_eq!(
            merge_free_quest_ap(reading, ApReading::Unique(0)),
            ApReading::Conflict
        );
        // High-conf AP + low-conf split 40@0.87 on row also produces Unconfirmed([40]).
        let split_low = vec![
            frag("幻想巡游", 0.61, 0.20, 0.15, 0.99),
            frag("AP", 0.613, 0.292, 0.022, 0.99),
            frag("40", 0.638, 0.292, 0.024, 0.87),
        ];
        assert_eq!(
            quest_row_reading(&split_low, "幻想巡游").unwrap().1,
            ApReading::Unconfirmed(vec![40])
        );
    }
    #[test]
    fn free_quest_zero_requires_the_cost_box_and_no_conflicting_digit() {
        let frag = |text: &str, x, y, w, ocr_confidence| OcrFragment {
            text: text.into(),
            region: NormRect { x, y, w, h: 0.032 },
            ocr_confidence,
        };
        let title = frag("幻想巡游", 0.61, 0.19, 0.15, 0.99);
        for banner in ["消耗AP0", "消耗APO", "APO"] {
            let promo = frag(banner, 0.635, 0.339, 0.08, 0.99);
            let rows = [title.clone(), promo];
            assert_eq!(
                quest_row_reading(&rows, "幻想巡游").unwrap().1,
                ApReading::Missing
            );
            assert!(ambiguous_ap_digits_region(&rows, "幻想巡游").is_none());
        }
        let ap = frag("APO", 0.611, 0.292, 0.040, 0.98);
        let rows = [
            title.clone(),
            ap.clone(),
            frag("剩余12日", 0.73, 0.34, 0.17, 0.99),
        ];
        let merge = |rows: &[OcrFragment]| {
            merge_free_quest_ap(
                quest_row_reading(rows, "幻想巡游").unwrap().1,
                ApReading::Unique(0),
            )
        };
        assert_eq!(merge(&rows), ApReading::Unique(0));
        for marker in ["失败时无消耗", "御铃行灯", "K P", "虚数道具", "风暴罐"] {
            let item = frag(marker, 0.64, 0.25, 0.07, 0.8);
            assert_eq!(
                merge(&[title.clone(), ap.clone(), item]),
                ApReading::Conflict
            );
        }
        for price in ["1", "5", "10", "20", "21", "４０", "4O"] {
            for score in [0.75, 0.87, 0.99] {
                let paid = frag(price, 0.641, 0.294, 0.02, score);
                assert_eq!(
                    merge(&[title.clone(), ap.clone(), paid]),
                    ApReading::Conflict
                );
            }
        }
    }
    #[test]
    fn standalone_digits_and_paid_campaign_veto_free_quest_zero() {
        let frag = |text: &str, x, y, w, ocr_confidence| OcrFragment {
            text: text.into(),
            region: NormRect { x, y, w, h: 0.032 },
            ocr_confidence,
        };
        let title = frag("幻想巡游", 0.61, 0.19, 0.15, 0.99);
        for (price, expected) in [
            (frag("20", 0.638, 0.29, 0.023, 0.85), 20),
            (frag("P20", 0.623, 0.29, 0.038, 0.85), 20),
            (frag("４０", 0.638, 0.29, 0.023, 0.99), 40),
            (frag("消耗AP40！举办期间12日", 0.731, 0.34, 0.21, 0.79), 40),
            (frag("首次通关前消耗AP为１O！", 0.635, 0.34, 0.26, 0.79), 10),
        ] {
            let mut rows = vec![title.clone(), price];
            for label in ["", "A", "P", "AP0"] {
                if !label.is_empty() {
                    rows.push(frag(label, 0.611, 0.29, 0.023, 0.99));
                }
                let reading = quest_row_reading(&rows, "幻想巡游").unwrap().1;
                if label != "AP0" {
                    assert_eq!(reading, ApReading::Unconfirmed(vec![expected]));
                }
                assert_eq!(
                    merge_free_quest_ap(reading, ApReading::Unique(0)),
                    ApReading::Conflict
                );
            }
        }
    }

    #[test]
    fn item_only_seen_in_final_numeric_crop_vetoes_a_sidecar_zero() {
        let frag = |text: &str, x, y, w| OcrFragment {
            text: text.into(),
            region: NormRect { x, y, w, h: 0.032 },
            ocr_confidence: 0.98,
        };
        let rows = [
            frag("幻想巡游", 0.61, 0.19, 0.15),
            frag("APO", 0.611, 0.29, 0.040),
        ];
        for marker in [
            "入场券2",
            "特殊通行证２",
            "虚数之鱼鳞3",
            "KP",
            "失败时无消耗",
        ] {
            let item = frag(marker, 0.636, 0.29, 0.045);
            let digits = [item.clone(), frag("0", 0.64, 0.29, 0.015)];
            let numeric = quest_row_with_numeric_ap_reading(&rows, "幻想巡游", &digits)
                .unwrap()
                .1;
            assert_eq!(
                merge_free_quest_ap(numeric, ApReading::Unique(0)),
                ApReading::Conflict
            );
            let broad = [rows[0].clone(), rows[1].clone(), item];
            assert_eq!(
                quest_row_reading(&broad, "幻想巡游").unwrap().1,
                ApReading::Conflict
            );
        }
    }

    #[test]
    fn digit_region_ends_before_same_row_progress_and_reward() {
        let frag = |text: &str, x, y, w| OcrFragment {
            text: text.into(),
            region: NormRect { x, y, w, h: 0.032 },
            ocr_confidence: 0.99,
        };
        let mut rows = vec![
            frag("幻想巡游", 0.61, 0.19, 0.15),
            frag("消耗APO", 0.59, 0.29, 0.087),
            frag("消耗AP40！", 0.73, 0.61, 0.18),
            frag("40", 0.64, 0.55, 0.023),
            frag("任务进行度", 0.66, 0.52, 0.08),
        ];
        let area = ambiguous_ap_digits_region(&rows, "幻想巡游").unwrap();
        assert!((area.x + area.w - 0.690).abs() < 1e-6);
        for marker in ["1/3", "任务进行度", "首次报酬", "×3"] {
            rows.push(frag(marker, 0.682, 0.29, 0.035));
            let area = ambiguous_ap_digits_region(&rows, "幻想巡游").unwrap();
            assert!(area.x + area.w < 0.682);
            let cost = [frag("0", 0.64, 0.29, 0.016), frag("3", 0.682, 0.29, 0.01)];
            assert_eq!(
                quest_row_with_numeric_ap(&rows, "幻想巡游", &cost)
                    .unwrap()
                    .1,
                Some(0)
            );
            rows.pop();
        }
    }

    #[test]
    fn split_ap_o_and_bare_ap_trigger_numeric_reread_without_guessing_zero() {
        let frag = |text: &str, x, y, w| OcrFragment {
            text: text.into(),
            region: NormRect { x, y, w, h: 0.032 },
            ocr_confidence: 0.96,
        };
        let rows = vec![
            frag("幻想巡游", 0.61, 0.20, 0.15),
            frag("AP", 0.613, 0.292, 0.022),
            frag("O", 0.638, 0.292, 0.016),
        ];
        assert_eq!(quest_row(&rows, "幻想巡游").unwrap().1, None);
        assert!(ambiguous_ap_digits_region(&rows, "幻想巡游").is_some());
        let digits = vec![frag("0", 0.638, 0.292, 0.016)];
        assert_eq!(quest_row_with_numeric_ap(&rows, "幻想巡游", &digits).unwrap().1, Some(0));
        let fullwidth = vec![frag("０", 0.638, 0.292, 0.016)];
        assert_eq!(quest_row_with_numeric_ap(&rows, "幻想巡游", &fullwidth).unwrap().1, Some(0));
        assert_eq!(quest_row_with_numeric_ap(&rows, "幻想巡游", &[]).unwrap().1, None);
    }
    #[test]
    fn matches_both_class_orders_at_extreme_difficulty() {
        let titles = extreme_titles("术").unwrap();
        assert_eq!(titles.len(), 3);
        for t in ["弓·术", "术·弓", "随机"] {
            assert!(titles.contains(&format!("每日替换 搜集种火<{t}篇> 极级")));
        }
        assert!(extreme_titles("枪")
            .unwrap()
            .iter()
            .all(|s| !s.contains("弓")));
        assert!(extreme_titles("不明").is_err());
    }
    #[test]
    fn matches_entire_quest_title_and_only_reads_same_row_ap() {
        let title = "每日替换 搜集种火<弓·术篇> 极级";
        let frag = |text: &str, y| OcrFragment {
            text: text.into(),
            region: NormRect {
                x: 0.61,
                y,
                w: 0.18,
                h: 0.02,
            },
            ocr_confidence: 0.99,
        };
        let mut rows = vec![
            frag("每日替换搜集种火<弓·术篇>超级", 0.30),
            frag("AP5", 0.38),
            frag("【支援】每日替换搜集种火<弓·术篇>极级", 0.50),
        ];
        assert!(located(&rows, title).is_none());
        rows.extend([
            frag("每日替换搜集种火<弓·术篇>极级", 0.60),
            frag("AP 20", 0.70),
        ]);
        let (message, displayed_ap) = located(&rows, title).unwrap();
        assert!(message.contains("20 AP"));
        assert_eq!(displayed_ap, Some(20));
    }
}
