//! Enhancement screen classification and OCR interpretation.

use super::*;

pub(super) fn detect_enhancement_screen(
    probes: &[TemplateProbeResult],
) -> Option<EnhancementRoute> {
    let snapshot = ProbeSnapshot::from_results(probes);
    classify_enhancement_route(&snapshot)
}

pub(super) fn classify_enhancement_route(snapshot: &ProbeSnapshot) -> Option<EnhancementRoute> {
    if snapshot.found("text_enhancement_servant") {
        let variant = if snapshot.found("text_enhancement_material") {
            EnhancementVariant::MaterialSelect
        } else if snapshot.found("text_enhancement_servant_select") {
            EnhancementVariant::ServantSelect
        } else {
            EnhancementVariant::Main
        };
        let status = if snapshot.found("dialog_filter_setting") {
            EnhancementStatus::FilterDialogOpen
        } else {
            EnhancementStatus::None
        };
        return Some(EnhancementRoute {
            screen: EnhancementTopScreen::ServantEnhancement,
            variant,
            status,
        });
    }

    if snapshot.found("screen_enhancement_ascension") {
        let variant = if snapshot.found("text_enhancement_ascension_servant_select") {
            EnhancementVariant::ServantSelect
        } else {
            EnhancementVariant::Main
        };
        let status = if snapshot.found("enhancement_ascension_not_ready") {
            EnhancementStatus::NotReady
        } else {
            EnhancementStatus::None
        };
        return Some(EnhancementRoute {
            screen: EnhancementTopScreen::Ascension,
            variant,
            status,
        });
    }

    if snapshot.found("text_enhancement") {
        return Some(EnhancementRoute {
            screen: EnhancementTopScreen::Enhancement,
            variant: EnhancementVariant::Main,
            status: EnhancementStatus::None,
        });
    }

    if snapshot.found("button_notification") {
        let status = if snapshot.found("button_enhancement") {
            EnhancementStatus::MenuOpen
        } else {
            EnhancementStatus::None
        };
        return Some(EnhancementRoute {
            screen: EnhancementTopScreen::Main,
            variant: EnhancementVariant::Main,
            status,
        });
    }

    None
}

pub(super) fn probe_diagnostics_as_ocr(probes: &[TemplateProbeResult]) -> OcrRegionResult {
    OcrRegionResult {
        fragments: Vec::new(),
        full_text: summarize_probe_results(probes),
    }
}

pub(super) fn scale_level_3_decision(attempt: usize, found: bool) -> ScaleLevel3Decision {
    if found {
        ScaleLevel3Decision::Done
    } else if attempt >= 3 {
        ScaleLevel3Decision::Fail
    } else {
        ScaleLevel3Decision::TapAndRetry
    }
}

pub(super) fn contains_servant_word(text: &str) -> bool {
    text.contains("サーヴァント") || text.contains("サーヴアント")
}

pub(super) fn merge_ocr_results(parts: &[&OcrRegionResult]) -> OcrRegionResult {
    let mut fragments = Vec::new();
    let mut lines = Vec::new();
    for part in parts {
        fragments.extend(part.fragments.iter().cloned());
        let text = part.full_text.trim();
        if !text.is_empty() {
            lines.push(text.to_string());
        }
    }
    OcrRegionResult {
        fragments,
        full_text: lines.join("\n"),
    }
}

pub(super) fn merge_unknown_diagnostics(
    template_results: &[TemplateProbeResult],
    ocr_parts: &[NamedOcr],
) -> OcrRegionResult {
    let mut result = merge_named_ocr_for_unknown(ocr_parts);
    let template_summary = summarize_probe_results(template_results);
    if result.full_text.trim().is_empty() {
        result.full_text = template_summary;
    } else {
        result.full_text = format!("templates={} || {}", template_summary, result.full_text);
    }
    result
}

pub(super) fn summarize_probe_results(results: &[TemplateProbeResult]) -> String {
    if results.is_empty() {
        return "<empty>".to_string();
    }
    results
        .iter()
        .map(TemplateProbeResult::summary)
        .collect::<Vec<_>>()
        .join(" | ")
}

pub(super) fn merge_named_ocr_for_unknown(parts: &[NamedOcr]) -> OcrRegionResult {
    let mut fragments = Vec::new();
    let mut lines = Vec::new();
    for part in parts {
        fragments.extend(part.result.fragments.iter().cloned());
        let text = summarize_ocr(&part.result);
        if text != "<empty>" {
            lines.push(format!("{}={}", part.name, text));
        }
    }
    OcrRegionResult {
        fragments,
        full_text: lines.join(" || "),
    }
}

pub(super) fn summarize_ocr(ocr: &OcrRegionResult) -> String {
    let full_text = ocr.full_text.trim();
    if !full_text.is_empty() {
        return truncate_for_log(&normalize_whitespace(full_text), 120);
    }

    let fragments: Vec<String> = ocr
        .fragments
        .iter()
        .take(6)
        .filter_map(|fragment| {
            let text = fragment.text.trim();
            if text.is_empty() {
                return None;
            }
            Some(format!(
                "{}@{:.2},{:.2}",
                truncate_for_log(&normalize_whitespace(text), 24),
                fragment.region.x,
                fragment.region.y
            ))
        })
        .collect();

    if fragments.is_empty() {
        "<empty>".to_string()
    } else {
        fragments.join(" | ")
    }
}

#[cfg(test)]
pub(super) fn norm_rect_area(rect: NormRect) -> f64 {
    rect.w * rect.h
}

pub(super) fn normalize_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn truncate_for_log(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else {
        truncated
    }
}

pub(super) fn contains_keyword(fragments: &[OcrFragment], needle: &str) -> bool {
    find_best_fragment_center(fragments, needle).is_some()
}

pub(super) fn find_exp_material_filter_center(fragments: &[OcrFragment]) -> Option<Point> {
    find_best_fragment_center(fragments, "サーヴァント(経験値)")
        .or_else(|| find_best_fragment_center(fragments, "経験値"))
}

pub(super) fn find_best_fragment_center(fragments: &[OcrFragment], needle: &str) -> Option<Point> {
    let target = normalize_text(needle);
    let mut best: Option<(&OcrFragment, usize)> = None;
    for fragment in fragments {
        let text = normalize_text(&fragment.text);
        if text.is_empty() || target.is_empty() {
            continue;
        }
        let score = if text.contains(&target) {
            target.len()
        } else if target.contains(&text) {
            text.len()
        } else {
            0
        };
        if score == 0 {
            continue;
        }
        if best
            .map(|(_, best_score)| score > best_score)
            .unwrap_or(true)
        {
            best = Some((fragment, score));
        }
    }
    best.map(|(fragment, _)| {
        Point::new(
            fragment.region.x + fragment.region.w / 2.0,
            fragment.region.y + fragment.region.h / 2.0,
        )
    })
}

pub(super) fn normalize_text(s: &str) -> String {
    s.nfkc()
        .collect::<String>()
        .chars()
        .filter(|ch| {
            !matches!(
                ch,
                ' ' | '\t'
                    | '\n'
                    | '\r'
                    | '\u{3000}'
                    | '・'
                    | '·'
                    | '.'
                    | ','
                    | '、'
                    | '。'
                    | ';'
                    | ':'
                    | '!'
                    | '?'
                    | '-'
                    | '_'
                    | '|'
            )
        })
        .collect::<String>()
        .to_lowercase()
}

pub(crate) fn parse_selected_count(text: &str) -> Option<u32> {
    let normalized = normalize_text(text);
    let chars = normalized.chars().collect::<Vec<_>>();
    for slash in 0..chars.len() {
        if chars[slash] != '/'
            || chars.get(slash + 1) != Some(&'2')
            || chars.get(slash + 2) != Some(&'0')
        {
            continue;
        }
        let start = (0..slash)
            .rev()
            .find(|&index| !chars[index].is_ascii_digit())
            .map_or(0, |index| index + 1);
        if start < slash {
            let selected = chars[start..slash]
                .iter()
                .collect::<String>()
                .parse()
                .ok()?;
            if selected <= 20 {
                return Some(selected);
            }
        }
    }

    for digits in normalized
        .split(|character: char| !character.is_ascii_digit())
        .filter(|digits| digits.len() > 2 && digits.ends_with("20"))
    {
        let numerator = &digits[..digits.len() - 2];
        // The OCR model frequently reads the slash in "17/20" as "1",
        // producing "17120". Remove that trailing false digit first.
        if let Some(without_false_slash) = numerator.strip_suffix('1') {
            if let Ok(selected) = without_false_slash.parse::<u32>() {
                if selected <= 20 {
                    return Some(selected);
                }
            }
        }
        if let Ok(selected) = numerator.parse::<u32>() {
            if selected <= 20 {
                return Some(selected);
            }
        }
    }
    None
}
