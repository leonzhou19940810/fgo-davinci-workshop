// Fixtures: kept in the parent test module to preserve test names and access.

fn ce_cell(
    level: u32,
    cap: u32,
    rarity: u8,
    limit_breaks: u8,
    locked: bool,
    fingerprint: &str,
) -> CraftEssenceGridCell {
    CraftEssenceGridCell {
        row: 0,
        col: 0,
        region: NormRect {
            x: 0.1,
            y: 0.2,
            w: 0.09,
            h: 0.18,
        },
        level: Some(level),
        level_cap: Some(cap),
        rarity: Some(rarity),
        limit_breaks: Some(limit_breaks),
        locked,
        lock_score: if locked { 0.95 } else { 0.25 },
        level_text: format!("{level}/{cap}"),
        level_confidence: 0.8,
        art_fingerprint: fingerprint.into(),
        same_as_target: false,
        same_as_target_score: 0.0,
        valid: true,
    }
}
