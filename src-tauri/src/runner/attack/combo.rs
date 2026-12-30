//! Card combos for a normal turn. NPs stay where the user put them; the other
//! cards are chosen to complete the combo, or the configured order is kept.

use super::*;

/// How well a card follows the row the user configured for that position.
fn follows_row(row: &str, card: &CommandCardMatch, owner: Option<usize>) -> bool {
    if let Some(suit) = row.strip_prefix("any_") {
        return card.suit.as_deref() == suit_code(suit);
    }
    parse_priority_card(row).is_some_and(|(position, kind)| {
        owner == Some(position - 1) && (kind == "all" || card.suit.as_deref() == suit_code(kind))
    })
}

fn card_owner(
    card: &CommandCardMatch,
    party_ids: &[Option<u32>; 3],
    party_supports: &[bool; 3],
) -> Option<usize> {
    (0..3).find(|index| {
        party_ids[*index]
            .is_some_and(|id| party_slot_matches_card(card, id, party_supports[*index]))
    })
}

impl Runner {
    /// The combo of the turn being played, when nothing else decides its cards.
    pub(crate) fn active_card_combo(&self) -> Option<CardCombo> {
        if self.advanced_mode || self.is_story_clear_overtime_turn() {
            return None;
        }
        normal_turn_for_current_scene(
            &self.scenes,
            self.battle.current_scene_index,
            self.battle.current_turn_index,
        )
        .filter(|turn| turn.attack_mode == AttackMode::Normal)?
        .card_combo
    }
}

/// The command card wanted at each position. An empty row repeats the last
/// configured command card, as in the configured order itself.
fn wanted_rows(priority: &[AttackCard]) -> [Option<&str>; 3] {
    let mut last = None;
    std::array::from_fn(|index| {
        let row = priority.get(index).and_then(|entry| entry.card.as_deref());
        if row.is_some_and(priority_card_is_np) {
            return None;
        }
        last = row.or(last);
        last
    })
}

/// `planned` is the configured order after its own fallbacks. `Err` says why
/// the hand cannot complete the combo; the caller then plays `planned`.
pub(crate) fn choose_combo_picks(
    combo: CardCombo,
    priority: &[AttackCard],
    planned: &[Pick],
    cards: &[CommandCardMatch],
    party_ids: &[Option<u32>; 3],
    party_supports: &[bool; 3],
) -> Result<Vec<Pick>, &'static str> {
    if planned.len() != 3 {
        return Err("可用的卡不足三张");
    }
    if planned.iter().all(|pick| matches!(pick, Pick::Np { .. })) {
        return Ok(planned.to_vec());
    }
    let hand = actionable_command_cards(cards);
    let rows = wanted_rows(priority);
    // Rows after the third are fallbacks for positions their own row cannot fill.
    let fallbacks: Vec<&str> = priority
        .iter()
        .skip(3)
        .filter_map(|entry| entry.card.as_deref())
        .filter(|row| !priority_card_is_np(row))
        .collect();
    if combo == CardCombo::Critical && hand.iter().all(|card| card.crit_chance.is_none()) {
        return Err("没有读到暴击率");
    }

    let open: Vec<usize> = (0..3)
        .filter(|index| matches!(planned[*index], Pick::Card { .. }))
        .collect();
    // Every ordered choice for the open positions; a hand has five cards.
    let mut choices: Vec<Vec<&CommandCardMatch>> = vec![Vec::new()];
    for _ in &open {
        choices = choices
            .iter()
            .flat_map(|chosen| {
                hand.iter()
                    .filter(|card| chosen.iter().all(|used| used.slot != card.slot))
                    .map(|card| chosen.iter().copied().chain([card]).collect())
                    .collect::<Vec<_>>()
            })
            .collect();
    }

    let mut best = None;
    for chosen in choices {
        let mut owners = [None; 3];
        let mut suits = [None; 3];
        let mut row_misses = [0usize; 3];
        let mut cards = chosen.iter();
        for (index, pick) in planned.iter().enumerate() {
            match pick {
                Pick::Np { slot, .. } => {
                    let slot = *slot as usize;
                    owners[index] = Some(slot);
                    suits[index] = party_ids
                        .get(slot)
                        .copied()
                        .flatten()
                        .and_then(servant_np_card_code);
                }
                Pick::Card { .. } => {
                    let card = cards.next().expect("one card per open position");
                    owners[index] = card_owner(card, party_ids, party_supports);
                    suits[index] = card.suit.as_deref();
                    let follows = |row: &str| follows_row(row, card, owners[index]);
                    if !rows[index].is_some_and(follows) {
                        row_misses[index] = rows[index].is_some() as usize
                            + fallbacks
                                .iter()
                                .position(|row| follows(row))
                                .unwrap_or(fallbacks.len());
                    }
                }
            }
        }
        let same_servant = owners[0].is_some() && owners.iter().all(|owner| *owner == owners[0]);
        let same_color = suits[0].is_some() && suits.iter().all(|suit| *suit == suits[0]);
        let complete = match combo {
            CardCombo::SameServant => same_servant,
            CardCombo::SameColor => same_color,
            CardCombo::Critical => true,
        };
        if !complete {
            continue;
        }
        let bonus = critical_bonus(suits, critical_chain(suits)).map_or(0, |_| 20);
        let missed_crit: u32 = chosen
            .iter()
            .map(|card| 100 - (card.crit_chance.unwrap_or(0) + bonus).min(100))
            .sum();
        let rank = (
            // Only the critical combo puts the crit rate above the configured rows.
            if combo == CardCombo::Critical {
                missed_crit
            } else {
                0
            },
            row_misses.iter().sum::<usize>(),
            // Between equal sums the earlier rows win.
            row_misses,
            !(same_servant && same_color),
            missed_crit,
            chosen.iter().map(|card| card.slot).collect::<Vec<_>>(),
        );
        if best.as_ref().is_none_or(|(other, _)| rank < *other) {
            best = Some((rank, chosen));
        }
    }

    let Some((_, chosen)) = best else {
        return Err(match combo {
            CardCombo::SameServant => "手牌凑不出同一从者的三张卡",
            CardCombo::SameColor => "手牌凑不出三张同色卡",
            CardCombo::Critical => "可用的卡不足三张",
        });
    };
    let mut chosen = chosen.into_iter();
    Ok(planned
        .iter()
        .map(|pick| match pick {
            Pick::Np { .. } => pick.clone(),
            Pick::Card { .. } => {
                let card = chosen.next().expect("one card per open position");
                Pick::Card {
                    slot: card.slot,
                    point: Point::new(card.x, card.y),
                    servant_id: card.servant_id,
                    suit: card.suit.clone(),
                    from_priority: Some(combo.label().into()),
                }
            }
        })
        .collect())
}
