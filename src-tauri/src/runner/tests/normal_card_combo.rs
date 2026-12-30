// Card combos for normal turns: NPs stay put, the other cards complete the combo.

fn combo_card(slot: u32, owner: usize, suit: &str) -> CommandCardMatch {
    command_card(slot, Some([10, 20, 30][owner]), Some(suit), None)
}

fn combo_rows<const N: usize>(rows: [Option<&str>; N]) -> Vec<AttackCard> {
    rows.into_iter()
        .map(|card| AttackCard {
            id: String::new(),
            card: card.map(Into::into),
            member_id: None,
            servant_id: None,
            is_support: false,
        })
        .collect()
}

fn combo_picks<const N: usize>(
    combo: CardCombo,
    rows: [Option<&str>; N],
    cards: &[CommandCardMatch],
    ids: [Option<u32>; 3],
    ready_nps: &[u32],
) -> Result<Vec<String>, &'static str> {
    let nps: Vec<_> = ready_nps.iter().map(|slot| np_slot(*slot, true)).collect();
    let mut used = HashSet::new();
    let priority = combo_rows(rows);
    let mut planned = pick_by_priority(
        &priority,
        cards,
        &nps,
        &ids,
        &[false; 3],
        &mut used,
        &mut HashSet::new(),
    );
    fill_remaining(&mut planned, cards, &mut used, false);
    choose_combo_picks(combo, &priority, &planned, cards, &ids, &[false; 3])
        .map(|picks| pick_labels(&picks).into_iter().map(Into::into).collect())
}

const COMBO_PARTY: [Option<u32>; 3] = [Some(10), Some(20), Some(30)];

/// Any servant whose own noble phantasm has the wanted color.
fn servant_with_np(color: &str) -> u32 {
    (1..500)
        .find(|id| servant_np_card_code(*id) == Some(color))
        .unwrap()
}

#[test]
fn same_servant_combo_keeps_the_np_and_uses_only_its_owner() {
    let cards = [
        combo_card(0, 1, "b"),
        combo_card(1, 0, "a"),
        combo_card(2, 1, "b"),
        combo_card(3, 2, "q"),
        combo_card(4, 0, "b"),
    ];
    let rows = [Some("servant_1_np"), None, None];
    let picks = combo_picks(CardCombo::SameServant, rows, &cards, COMBO_PARTY, &[0]);
    assert_eq!(picks.unwrap(), ["NP0", "C1", "C4"]);
    // The configured rows still decide the order inside the combo.
    let rows = [Some("servant_1_np"), Some("servant_1_buster"), None];
    let picks = combo_picks(CardCombo::SameServant, rows, &cards, COMBO_PARTY, &[0]);
    assert_eq!(picks.unwrap(), ["NP0", "C4", "C1"]);
}

#[test]
fn same_servant_combo_finds_the_three_card_owner_without_an_np() {
    let cards = [
        combo_card(0, 0, "b"),
        combo_card(1, 1, "a"),
        combo_card(2, 1, "b"),
        combo_card(3, 0, "q"),
        combo_card(4, 1, "q"),
    ];
    let picks = combo_picks(CardCombo::SameServant, [None; 3], &cards, COMBO_PARTY, &[]);
    assert_eq!(picks.unwrap(), ["C1", "C2", "C4"]);
}

#[test]
fn incomplete_combos_report_why_so_the_configured_order_is_played() {
    let cards = [
        combo_card(0, 0, "b"),
        combo_card(1, 1, "a"),
        combo_card(2, 1, "b"),
        combo_card(3, 2, "q"),
        combo_card(4, 2, "a"),
    ];
    let rows = [Some("servant_1_np"), None, None];
    for (combo, rows, nps) in [
        (CardCombo::SameServant, rows, &[0][..]),
        (CardCombo::SameServant, [None; 3], &[][..]),
        (CardCombo::SameColor, [None; 3], &[][..]),
        (CardCombo::Critical, [None; 3], &[][..]),
        // Two servants' NPs can never be one servant's chain.
        (
            CardCombo::SameServant,
            [Some("servant_1_np"), Some("servant_2_np"), None],
            &[0, 1][..],
        ),
    ] {
        assert!(combo_picks(combo, rows, &cards, COMBO_PARTY, nps).is_err());
    }
}

#[test]
fn unread_owners_and_stunned_cards_never_count_towards_a_combo() {
    let mut cards = [
        combo_card(0, 0, "b"),
        combo_card(1, 0, "b"),
        combo_card(2, 0, "b"),
        combo_card(3, 1, "a"),
        combo_card(4, 2, "q"),
    ];
    cards[1].is_stunned = true;
    for combo in [CardCombo::SameServant, CardCombo::SameColor] {
        assert!(combo_picks(combo, [None; 3], &cards, COMBO_PARTY, &[]).is_err());
    }
    let unread = [0, 1, 2, 3, 4].map(|slot| command_card(slot, None, None, None));
    for combo in [CardCombo::SameServant, CardCombo::SameColor] {
        assert!(combo_picks(combo, [None; 3], &unread, COMBO_PARTY, &[]).is_err());
    }
}

#[test]
fn same_color_combo_follows_the_np_color_and_its_position() {
    let ids = [Some(servant_with_np("a")), Some(20), Some(30)];
    let card = |slot, owner: usize, suit| command_card(slot, ids[owner], Some(suit), None);
    let cards = [
        card(0, 1, "b"),
        card(1, 1, "b"),
        card(2, 1, "a"),
        card(3, 2, "b"),
        card(4, 2, "a"),
    ];
    let rows = [None, Some("servant_1_np"), None];
    let picks = combo_picks(CardCombo::SameColor, rows, &cards, ids, &[0]);
    assert_eq!(picks.unwrap(), ["C2", "NP0", "C4"]);
    // An NP that is not ready no longer decides the color.
    let picks = combo_picks(CardCombo::SameColor, rows, &cards, ids, &[]);
    assert_eq!(picks.unwrap(), ["C0", "C1", "C3"]);
}

#[test]
fn critical_combo_takes_the_highest_rates_next_to_the_np() {
    let ids = [Some(servant_with_np("b")), Some(20), Some(30)];
    let card = |slot, owner: usize, suit, crit| command_card(slot, ids[owner], Some(suit), Some(crit));
    let cards = [
        card(0, 0, "b", 10),
        card(1, 1, "b", 80),
        card(2, 2, "b", 20),
        card(3, 1, "b", 90),
        card(4, 0, "b", 0),
    ];
    let rows = [Some("servant_1_np"), Some("servant_1_buster"), None];
    let picks = combo_picks(CardCombo::Critical, rows, &cards, ids, &[0]);
    assert_eq!(picks.unwrap(), ["NP0", "C1", "C3"]);
}

#[test]
fn critical_combo_counts_the_mighty_chain_bonus() {
    let card = |slot, suit, crit| command_card(slot, Some(10), Some(suit), Some(crit));
    let cards = [
        card(0, "b", 60),
        card(1, "b", 30),
        card(2, "b", 30),
        card(3, "a", 50),
        card(4, "q", 50),
    ];
    let mut picks = combo_picks(CardCombo::Critical, [None; 3], &cards, COMBO_PARTY, &[]).unwrap();
    picks.sort();
    assert_eq!(picks, ["C0", "C3", "C4"]);
}

fn combo_runner(turns: Vec<BattleTurn>) -> Runner {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let config = serde_json::from_value(minimal_run_config_json()).unwrap();
    let mut runner = Runner::cancel_on_detection(config, &run);
    runner.scenes = vec![normal_scene("wave", turns)];
    runner
}

#[test]
fn a_combo_belongs_to_its_own_turn_and_to_the_normal_mode_only() {
    let plain = normal_turn(vec![], vec![]);
    let mut turn = plain.clone();
    turn.card_combo = Some(CardCombo::Critical);
    let mut runner = combo_runner(vec![plain, turn]);
    // Turns without a combo must not start reading card owners.
    assert!(!normal_scenes_need_command_card_recognition(&runner.scenes));
    assert_eq!(runner.active_card_combo(), None);
    runner.battle.current_turn_index = 1;
    assert_eq!(runner.active_card_combo(), Some(CardCombo::Critical));
    // Later turns repeat the last configured attack, combo included.
    runner.battle.current_turn_index = 5;
    assert_eq!(runner.active_card_combo(), Some(CardCombo::Critical));
    runner.config.story_clear = true;
    assert!(runner.is_story_clear_overtime_turn());
    assert_eq!(runner.active_card_combo(), None);
    runner.config.story_clear = false;
    runner.advanced_mode = true;
    assert_eq!(runner.active_card_combo(), None);
    runner.advanced_mode = false;
    runner.scenes[0].turns[1].attack_mode = AttackMode::Advanced;
    assert_eq!(runner.active_card_combo(), None);
}

#[test]
fn a_row_the_first_pass_could_not_fill_still_orders_the_combo() {
    let cards = [
        combo_card(0, 0, "b"),
        combo_card(1, 0, "a"),
        combo_card(2, 1, "b"),
        combo_card(3, 1, "q"),
        combo_card(4, 2, "a"),
    ];
    let rows = [
        Some("servant_1_all"),
        Some("servant_1_buster"),
        Some("servant_1_np"),
    ];
    let picks = combo_picks(CardCombo::SameServant, rows, &cards, COMBO_PARTY, &[0]);
    assert_eq!(picks.unwrap(), ["C1", "C0", "NP0"]);
}

#[test]
fn fallback_rows_choose_between_equal_combos_when_an_np_is_not_ready() {
    let arts = servant_with_np("a");
    let ids = [Some(arts), Some(20), Some(30)];
    let cards = [
        command_card(0, ids[0], Some("a"), None),
        command_card(1, ids[2], Some("a"), None),
        command_card(2, ids[1], Some("b"), None),
        command_card(3, ids[1], Some("a"), None),
        command_card(4, ids[1], Some("q"), None),
    ];
    let rows = [
        Some("servant_1_np"),
        Some("servant_2_arts"),
        Some("servant_3_np"),
        Some("servant_3_arts"),
    ];
    let picks = combo_picks(CardCombo::SameColor, rows, &cards, ids, &[0]);
    assert_eq!(picks.unwrap(), ["NP0", "C3", "C1"]);
}

#[test]
fn same_color_combo_prefers_higher_rates_and_needs_no_owner() {
    let card = |slot, suit, crit| command_card(slot, None, Some(suit), Some(crit));
    let cards = [
        card(0, "b", 10),
        card(1, "b", 20),
        card(2, "b", 30),
        card(3, "b", 90),
        card(4, "a", 100),
    ];
    let picks = combo_picks(CardCombo::SameColor, [None; 3], &cards, COMBO_PARTY, &[]);
    assert_eq!(picks.unwrap(), ["C1", "C2", "C3"]);
}

#[test]
fn a_retry_with_a_ready_np_keeps_the_combo() {
    let mut turn = normal_turn(vec![], combo_rows([Some("servant_1_np"), None, None]));
    turn.card_combo = Some(CardCombo::SameServant);
    let runner = combo_runner(vec![turn]);
    let cards = [
        combo_card(0, 1, "b"),
        combo_card(1, 0, "a"),
        combo_card(2, 1, "b"),
        combo_card(3, 2, "q"),
        combo_card(4, 0, "b"),
    ];
    let picks = runner.retry_attack_picks(&[], &cards, &COMBO_PARTY, &[np_slot(0, true)]);
    assert_eq!(pick_labels(&picks), ["NP0", "C1", "C4"]);
}
