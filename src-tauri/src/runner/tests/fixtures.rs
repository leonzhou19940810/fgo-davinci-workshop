// Fixtures: kept in the parent test module to preserve test names and access.

/// Helper: assert two `f64` are approximately equal. The CE search
/// region math is just adds + multiplies on small constants, so the
/// epsilon is tight.
fn approx(a: f64, b: f64) {
    assert!(
        (a - b).abs() < 1e-9,
        "expected ≈{b}, got {a} (diff {})",
        (a - b).abs()
    );
}

fn rect() -> NormRect {
    NormRect {
        x: 0.0,
        y: 0.0,
        w: 0.1,
        h: 0.1,
    }
}

fn command_card(
    slot: u32,
    servant_id: Option<u32>,
    suit: Option<&str>,
    crit: Option<u32>,
) -> CommandCardMatch {
    command_card_with_state(slot, servant_id, false, false, suit, crit)
}

fn command_card_with_support(
    slot: u32,
    servant_id: Option<u32>,
    is_support: bool,
    suit: Option<&str>,
    crit: Option<u32>,
) -> CommandCardMatch {
    command_card_with_state(slot, servant_id, is_support, false, suit, crit)
}

fn command_card_with_state(
    slot: u32,
    servant_id: Option<u32>,
    is_support: bool,
    is_stunned: bool,
    suit: Option<&str>,
    crit: Option<u32>,
) -> CommandCardMatch {
    CommandCardMatch {
        slot,
        x: 0.0,
        y: 0.0,
        card_region: rect(),
        face_region: rect(),
        crit_digit_regions: None,
        crit_digit_reads: None,
        suit: suit.map(str::to_string),
        icon_score: None,
        icon_region: None,
        servant_id,
        is_support,
        is_stunned,
        ascension: None,
        face_score: None,
        crit_chance: crit,
        support_icon_score: None,
        support_icon_region: None,
        command_code: None,
    }
}

fn np_slot(slot: u32, ready: bool) -> NoblePhantasmMatch {
    NoblePhantasmMatch {
        slot,
        card_region: rect(),
        ready,
        edge_frac: 0.0,
        std_bgr: 0.0,
        edge_threshold: 0.0,
        card_ready: None,
        ready_source: None,
        gauge_digit_count: None,
        gauge_hundreds_visible: None,
        gauge_digit_model_labels: None,
        turn_count_model_label: None,
        gauge_sequence_value: None,
        gauge_sequence_confidence: None,
        gauge_sequence_accepted: None,
        turn_sequence_value: None,
        turn_sequence_confidence: None,
        turn_sequence_accepted: None,
        gauge_region: None,
        np_glow_region: None,
        np_glow_score: None,
        np_glow_ready: None,
    }
}

fn np_slot_with_detectors(
    slot: u32,
    ready: bool,
    card_ready: Option<bool>,
    glow_ready: Option<bool>,
) -> NoblePhantasmMatch {
    NoblePhantasmMatch {
        ready_source: Some("glow".into()),
        card_ready,
        np_glow_score: glow_ready.map(|ready| if ready { 0.6 } else { 0.4 }),
        np_glow_ready: glow_ready,
        ..np_slot(slot, ready)
    }
}

fn np_slot_with_gauge_digits(slot: u32, hundreds_visible: Option<bool>) -> NoblePhantasmMatch {
    NoblePhantasmMatch {
        gauge_hundreds_visible: hundreds_visible,
        ..np_slot(slot, false)
    }
}

fn bond_level_read(level: Option<u32>) -> BondLevelUpReadResult {
    BondLevelUpReadResult {
        ok: level.is_some(),
        bond_level_after: level,
        servant_name: None,
        servant_name_matched: None,
        reason: None,
        servant_match_score: None,
        confidence: None,
        diagnostics: None,
    }
}

fn empty_advanced_scene() -> AdvancedBattleScene {
    AdvancedBattleScene {
        id: "advanced_scene_1".into(),
        enemy_target: None,
        main_output: None,
        grand_auto_order_change: None,
        command_conditions: Vec::new(),
        control_actions: Vec::new(),
        turns: Vec::new(),
        startup_actions: Vec::new(),
        rules: Vec::new(),
    }
}

fn normal_turn(preparation_actions: Vec<Action>, attack_priority: Vec<AttackCard>) -> BattleTurn {
    BattleTurn {
        id: "turn_1".into(),
        preparation_actions,
        servant_actions: Vec::new(),
        equipment_actions: Vec::new(),
        command_spell_actions: Vec::new(),
        enemy_target: None,
        attack_priority,
        attack_mode: AttackMode::Normal,
        critical_strategy: CriticalAttackStrategy::default(),
        advanced_card_strategy: AdvancedCardStrategy::default(),
        card_combo: None,
    }
}

fn normal_scene(id: &str, turns: Vec<BattleTurn>) -> BattleScene {
    BattleScene {
        id: id.into(),
        turns,
        preparation_actions: Vec::new(),
        servant_actions: Vec::new(),
        equipment_actions: Vec::new(),
        command_spell_actions: Vec::new(),
        enemy_target: None,
        attack_priority: Vec::new(),
    }
}

fn grand_config(servant_id: u32, np_card: &str, priority: &str) -> GrandServantRuntimeConfig {
    grand_config_at(0, servant_id, np_card, priority)
}

fn grand_config_at(
    slot_index: usize,
    servant_id: u32,
    np_card: &str,
    priority: &str,
) -> GrandServantRuntimeConfig {
    GrandServantRuntimeConfig {
        slot_index,
        servant_id,
        is_support: false,
        np_card: np_card.into(),
        priority: priority.into(),
        role: if servant_id == 20 { "deputy" } else { "main" }.into(),
    }
}

fn pick_labels(picks: &[Pick]) -> Vec<String> {
    picks
        .iter()
        .map(|pick| match pick {
            Pick::Card { slot, .. } => format!("C{slot}"),
            Pick::Np { slot, .. } => format!("NP{slot}"),
        })
        .collect()
}

fn picked_servant_ids(picks: &[Pick], cards: &[CommandCardMatch]) -> Vec<Option<u32>> {
    picks
        .iter()
        .map(|pick| match pick {
            Pick::Card { slot, .. } => cards
                .iter()
                .find(|card| card.slot == *slot)
                .and_then(|card| card.servant_id),
            Pick::Np { .. } => None,
        })
        .collect()
}

fn frontline_member(
    member_id: &str,
    slot_index: usize,
    servant_id: u32,
    is_support: bool,
) -> Option<PartyMemberRuntime> {
    Some(PartyMemberRuntime {
        member_id: Some(member_id.into()),
        slot_index,
        servant_id: Some(servant_id),
        is_support,
    })
}

// --- RunConfig serde -----------------------------------------------

/// Build the smallest valid RunConfig JSON (omitting all
/// `#[serde(default)]` fields so the test exercises the defaults).
fn minimal_run_config_json() -> serde_json::Value {
    serde_json::json!({
        "projectId": "p1",
        "partyOrder": null,
        "supportClassFilter": null,
        "supportServantName": null,
        "servantSelections": [],
        "maxSupportScrolls": 5,
    })
}

fn runtime_member(
    member_id: &str,
    slot_index: usize,
    servant_id: u32,
    is_support: bool,
) -> PartyMemberRuntime {
    PartyMemberRuntime {
        member_id: Some(member_id.into()),
        slot_index,
        servant_id: Some(servant_id),
        is_support,
    }
}

fn lancer_picks(
    cards: Vec<CommandCardMatch>,
    nps: Vec<NoblePhantasmMatch>,
    single_color: &str,
    aoe_color: &str,
) -> Vec<Pick> {
    choose_advanced_auto_picks_with_grand_class(
        &empty_advanced_scene(),
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &[
            grand_config_at(0, 10, single_color, "damage"),
            grand_config_at(1, 20, aoe_color, "damage"),
        ],
        &GrandCardStrategy::default(),
        GrandClass::Lancer,
    )
}

fn extra_picks(
    grand_class: GrandClass,
    cards: Vec<CommandCardMatch>,
    nps: Vec<NoblePhantasmMatch>,
    grands: Vec<GrandServantRuntimeConfig>,
) -> Vec<Pick> {
    choose_advanced_auto_picks_with_grand_class(
        &empty_advanced_scene(),
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        grand_class,
    )
}

fn custom_rule_slot(servant_id: Option<u32>, kind: &str, color: &str) -> GrandCardRuleSlotConfig {
    GrandCardRuleSlotConfig {
        member_id: None,
        slot_index: None,
        servant_id,
        is_support: false,
        grand_servant: false,
        kind: kind.into(),
        color: color.into(),
    }
}

fn custom_rule_slot_at(
    slot_index: u32,
    servant_id: u32,
    kind: &str,
    color: &str,
) -> GrandCardRuleSlotConfig {
    GrandCardRuleSlotConfig {
        member_id: None,
        slot_index: Some(slot_index),
        servant_id: Some(servant_id),
        is_support: false,
        grand_servant: false,
        kind: kind.into(),
        color: color.into(),
    }
}

fn custom_grand_rule_slot(kind: &str, color: &str) -> GrandCardRuleSlotConfig {
    GrandCardRuleSlotConfig {
        member_id: None,
        slot_index: None,
        servant_id: None,
        is_support: false,
        grand_servant: true,
        kind: kind.into(),
        color: color.into(),
    }
}

fn custom_strategy(rule: GrandCardRuleConfig) -> GrandCardStrategy {
    GrandCardStrategy {
        avoid_adjacent_same_servant: false,
        chain_priority: default_grand_chain_priority(),
        custom_rules: vec![rule],
    }
}

fn support_row(
    panel: Option<&str>,
    skills: Vec<Option<u32>>,
    append: Vec<Option<u32>>,
) -> SupportRowMatch {
    let region = NormRect {
        x: 0.1,
        y: 0.5,
        w: 0.4,
        h: 0.1,
    };
    SupportRowMatch {
        row_region: region,
        tap: Point::new(0.3, 0.55),
        name_text: "哈贝特洛特".into(),
        name_score: 1.0,
        name_matched_name: None,
        name_region: region,
        np_text: "为你纺织的时光之轮等级5".into(),
        np_score: 1.0,
        np_region: region,
        score_anchor: None,
        score_region: None,
        star_map_score: None,
        grand_star_map_score: None,
        score_text: None,
        score_confidence: None,
        np_matched_name: "为你纺织的时光之轮".into(),
        np_level: Some(5),
        servant_level: None,
        servant_level_header_hint: None,
        skill_panel: panel.map(str::to_string),
        skill_levels: skills,
        append_skill_levels: append,
        skill_level_diagnostics: Vec::new(),
    }
}

fn grand_page_probe(ys: &[f64], scores: &[Option<f64>]) -> SupportGrandPageProbe {
    let mut diagnostics: crate::screen::SupportDiagnostics =
        serde_json::from_value(serde_json::json!({
            "listRegion": {"x": 0.177, "y": 0.233, "w": 0.466, "h": 0.76},
            "nameCandidates": [], "npCandidates": [], "fragmentCount": 0
        }))
        .unwrap();
    diagnostics.confirm_button_anchors = ys.iter().map(|&y| anchor_at_y(y)).collect();
    diagnostics.grand_icon_anchor_scores = scores.to_vec();
    SupportGrandPageProbe::from_diagnostics(&diagnostics)
}

fn anchor_at_y(y: f64) -> NormRect {
    NormRect {
        x: 0.846,
        y,
        w: 0.079,
        h: 0.05,
    }
}

// ── CE mismatch reason / debug_summary separation ────────────────────────────

fn artwork_check(variant: &str, score: f64, threshold: f64, passed: bool) -> SupportCeArtworkCheck {
    SupportCeArtworkCheck {
        variant: variant.to_string(),
        region_kind: "ce".to_string(),
        score,
        threshold,
        passed,
        selected: passed,
        error: None,
    }
}

fn icon_check(kind: &str, score: f64, threshold: f64, passed: bool) -> SupportCeIconCheck {
    SupportCeIconCheck {
        kind: kind.to_string(),
        template_key: format!("{kind}_template"),
        region: NormRect {
            x: 0.0,
            y: 0.0,
            w: 0.1,
            h: 0.1,
        },
        score,
        threshold,
        passed,
        error: None,
    }
}

fn ce_result() -> SupportCeVerificationResult {
    SupportCeVerificationResult {
        score: 0.0,
        passed: false,
        threshold: 0.0,
        full_gate_score: 0.0,
        full_gate_threshold: 0.80,
        full_gate_passed: true,
        error: None,
        icon_checks: vec![],
        artwork_checks: vec![],
    }
}

fn mismatch(
    label: &str,
    effective_threshold: f64,
    result: SupportCeVerificationResult,
) -> SupportCeMismatch {
    mismatch_from_ce_result(label, &result, effective_threshold).expect("expected mismatch")
}

fn assert_reason_and_debug(
    mismatch: &SupportCeMismatch,
    expected_reason: &str,
    expected_debug_fragments: &[&str],
) {
    assert_eq!(mismatch.reason(), expected_reason);
    let debug = mismatch
        .debug_summary()
        .expect("debug_summary should be Some");
    for fragment in expected_debug_fragments {
        assert!(
            debug.contains(fragment),
            "debug summary should contain {fragment:?}, got {debug:?}"
        );
    }
}

fn scrollbar_tip(found: bool, x: f64, y: f64) -> crate::screen::ElementMatch {
    crate::screen::ElementMatch {
        found,
        x,
        y,
        score: if found { 0.97 } else { 0.5 },
        region: None,
    }
}

fn support_search_tap(
    progress: &SupportClassSearchProgress,
    mode: crate::SupportClassFilterMode,
) -> Point {
    match progress
        .filter_action(Server::Jp, Some("caster"), mode, true, false)
        .unwrap()
    {
        SupportClassFilterAction::Tap(point) => point,
        _ => panic!("expected a class-tab tap"),
    }
}
