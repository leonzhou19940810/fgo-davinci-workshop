//! Shared by the pre-existing retreat guard and skill-resume attestation.
use crate::screen::{NormRect, OcrFragment};

pub(crate) const HUD_AREA: NormRect = NormRect {
    x: 0.,
    y: 0.,
    w: 0.80,
    h: 0.16,
};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct BattleFingerprint {
    enemies: Vec<String>,
    hud: Vec<String>,
    #[serde(default)]
    turn: Option<u32>,
}

pub(crate) fn battle_fingerprint(rows: &[OcrFragment]) -> Option<BattleFingerprint> {
    let mut enemies = Vec::new();
    let mut hud = Vec::new();
    let mut named = false;
    let mut wave = false;
    for row in rows.iter().filter(|row| row.ocr_confidence >= 0.85) {
        let text: String = row
            .text
            .to_uppercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '/')
            .collect();
        if text.is_empty() {
            continue;
        }
        let center_y = row.region.y + row.region.h / 2.;
        if row.region.x < 0.60 {
            // CN HUD: level is above the name, class and charge are below HP.
            // Those generic labels alone must never qualify as an enemy.
            named |= (0.022..=0.065).contains(&center_y)
                && !text.starts_with("等级")
                && ![
                    "目标",
                    "敌人",
                    "回合",
                    "战斗",
                    "剩余",
                    "充能",
                    "枪兵",
                    "剑士",
                    "弓兵",
                    "骑兵",
                    "术士",
                    "暗匿者",
                    "狂战士",
                ]
                .contains(&text.as_str())
                && text.chars().filter(|c| ('一'..='鿿').contains(c)).count() >= 2;
            enemies.push(text);
        } else {
            let counter = text
                .trim_start_matches("BATTLE")
                .trim_start_matches("战斗场次");
            wave |= center_y <= 0.065
                && counter.split_once('/').is_some_and(|(left, right)| {
                    left.parse::<u32>()
                        .ok()
                        .zip(right.parse::<u32>().ok())
                        .is_some_and(|(current, total)| current > 0 && current <= total)
                });
            hud.push(text);
        }
    }
    if !named || !wave {
        return None;
    }
    enemies.sort_unstable();
    hud.sort_unstable();
    Some(BattleFingerprint {
        enemies,
        hud,
        turn: turn_number(rows),
    })
}

impl BattleFingerprint {
    pub(super) fn has_turn(&self) -> bool {
        self.turn.is_some_and(|n| n > 0)
    }
}

fn positive_digits(value: &str) -> Option<u32> {
    if value.starts_with('0') || !value.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

// CN screenshots often return the right-hand value *before* the label. Pair
// them by geometry. Do not turn OCR guesses such as "10合" into a turn.
fn turn_number(rows: &[OcrFragment]) -> Option<u32> {
    let mut label = None;
    let mut value = None;
    let mut combined = None;
    for row in rows.iter().filter(|row| row.ocr_confidence >= 0.85) {
        let x = row.region.x;
        let y = row.region.y + row.region.h / 2.;
        if !(0.60..0.80).contains(&x) || !(0.10..=0.16).contains(&y) {
            continue;
        }
        let text: String = row
            .text
            .to_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, ':' | '：'))
            .collect();
        if text == "回合数" {
            if label.replace((x, y)).is_some() {
                return None;
            }
        } else if let Some(rest) = ["TURN", "回合数", "回合", "战斗回合", "第"]
            .into_iter()
            .find_map(|prefix| text.strip_prefix(prefix))
        {
            let turn = positive_digits(rest.strip_suffix("回合").unwrap_or(rest))?;
            if combined.replace(turn).is_some() {
                return None;
            }
        } else if let Some(number) = text.strip_suffix("回合") {
            if value.replace((x, y, positive_digits(number)?)).is_some() {
                return None;
            }
        } else if text.ends_with('合') || text.chars().any(|ch| ch.is_ascii_digit()) {
            return None;
        }
    }
    match (combined, label, value) {
        (Some(turn), None, None) => Some(turn),
        (None, Some((lx, ly)), Some((x, y, turn))) if lx < x && (ly - y).abs() <= 0.015 => {
            Some(turn)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str, x: f64, center_y: f64, confidence: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            region: NormRect {
                x,
                y: center_y - 0.01,
                w: 0.05,
                h: 0.02,
            },
            ocr_confidence: confidence,
        }
    }

    #[test]
    fn chaos_resume_cn_turn_label_and_value_require_same_row_and_unambiguous_number() {
        // PP-OCRv6 on battle_scene_cn.png at the production HUD_AREA.
        let read = |extra: Vec<OcrFragment>| {
            let mut rows = vec![
                row("黎明之炎腕A", 0.45, 0.038, 1.0),
                row("战斗场次", 0.61, 0.031, 1.0),
                row("2/3", 0.69, 0.035, 0.94),
                row("还剩3名", 0.69, 0.084, 1.0),
            ];
            rows.extend(extra);
            battle_fingerprint(&rows).unwrap()
        };
        let label = || row("回合数", 0.61, 0.133, 1.0);
        let value = |s| row(s, 0.70, 0.132, 1.0);
        let first = read(vec![value("3回合"), label()]);
        assert_eq!(first.turn, Some(3));
        assert_eq!(first, read(vec![label(), value("3回合")]));
        assert_ne!(first, read(vec![label(), value("4回合")]));
        assert_eq!(read(vec![value("TURN 3")]).turn, Some(3));
        assert_eq!(read(vec![value("回合数：3回合")]).turn, Some(3));
        for bad in [
            vec![label()],
            vec![value("3回合")],
            vec![label(), value("0回合")],
            vec![label(), value("1個合")],
            vec![label(), value("10合")],
            vec![label(), value("3.5回合")],
            vec![label(), value("3")],
            vec![label(), value("1回合"), value("2回合")],
            vec![label(), row("1回合", 0.71, 0.132, 0.83)],
            vec![label(), row("3回合", 0.70, 0.105, 1.0)],
            vec![label(), row("3回合", 0.605, 0.132, 1.0)],
            vec![value("TURN 3"), value("TURN 2")],
        ] {
            assert!(!read(bad).has_turn());
        }
    }
}
