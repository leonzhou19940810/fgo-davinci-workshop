//! Ordinary and grand advanced card selection over shared candidates and rules.

use super::*;

/// Preserve the chosen first card, every NP slot and the winning rule.
/// For each ordinary card, try a different known formation member first.
/// A swap with a later card must satisfy that later slot as well.
pub(super) fn prefer_alternating_cards(
    picks: &mut [AdvancedPickCandidate],
    candidates: &[AdvancedPickCandidate],
    valid: impl Fn(&[&AdvancedPickCandidate]) -> bool,
) {
    for pos in 1..picks.len() {
        let Some(previous) = picks[pos - 1].servant_index else {
            continue;
        };
        if picks[pos].is_np || picks[pos].servant_index.is_some_and(|i| i != previous) {
            continue;
        }
        for candidate in candidates {
            let Pick::Card { slot, .. } = candidate.pick else {
                continue;
            };
            if !candidate.servant_index.is_some_and(|i| i != previous) {
                continue;
            }
            let used = picks
                .iter()
                .position(|c| matches!(c.pick, Pick::Card { slot: s, .. } if s == slot));
            if used.is_some_and(|i| i <= pos) {
                continue;
            }
            let mut proposed: Vec<_> = picks.iter().collect();
            proposed[pos] = candidate;
            if let Some(later) = used {
                proposed[later] = &picks[pos];
            }
            if valid(&proposed) {
                if let Some(later) = used {
                    picks.swap(pos, later);
                } else {
                    picks[pos] = candidate.clone();
                }
                break;
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn choose_ordinary_advanced_picks(
    cards: &[CommandCardMatch],
    nps: &[NoblePhantasmMatch],
    members: &[Option<PartyMemberRuntime>; 3],
    strategy: &AdvancedCardStrategy,
) -> (Vec<Pick>, Option<String>) {
    choose_ordinary_advanced_picks_with_crit(cards, nps, members, strategy, false)
}

pub(crate) fn choose_ordinary_advanced_picks_with_crit(
    cards: &[CommandCardMatch],
    nps: &[NoblePhantasmMatch],
    members: &[Option<PartyMemberRuntime>; 3],
    strategy: &AdvancedCardStrategy,
    prefer_higher_critical_chance: bool,
) -> (Vec<Pick>, Option<String>) {
    let party_ids: [Option<u32>; 3] =
        std::array::from_fn(|index| members[index].as_ref().and_then(|member| member.servant_id));
    let mut candidates = Vec::new();
    for np in nps.iter().filter(|np| np.ready) {
        let servant_index = Some(np.slot as usize).filter(|index| *index < 3);
        let servant_id = servant_index.and_then(|index| party_ids[index]);
        candidates.push(AdvancedPickCandidate {
            pick: Pick::Np {
                slot: np.slot,
                point: rect_center(&np.card_region),
                from_priority: "高级模式".into(),
            },
            servant_index,
            servant_id,
            is_support: servant_index
                .and_then(|index| members[index].as_ref())
                .is_some_and(|member| member.is_support),
            color: servant_id
                .and_then(servant_np_card_code)
                .map(str::to_string),
            original_order: np.slot,
            is_np: true,
        });
    }
    for card in cards.iter().filter(|card| !card.is_stunned) {
        let servant_index = card.servant_id.and_then(|servant_id| {
            members.iter().position(|candidate| {
                candidate.as_ref().is_some_and(|member| {
                    member.servant_id == Some(servant_id) && member.is_support == card.is_support
                })
            })
        });
        candidates.push(AdvancedPickCandidate {
            pick: Pick::Card {
                slot: card.slot,
                point: Point::new(card.x, card.y),
                servant_id: card.servant_id,
                suit: card.suit.clone(),
                from_priority: Some("高级模式".into()),
            },
            servant_index,
            servant_id: card.servant_id,
            is_support: card.is_support,
            color: card.suit.clone(),
            original_order: 10
                + command_card_preference_order(card, cards, prefer_higher_critical_chance),
            is_np: false,
        });
    }
    candidates.sort_by_key(|candidate| candidate.original_order);

    for (name, rule) in ordinary_advanced_rules(strategy, members) {
        let picks = choose_with_grand_rules(
            &candidates,
            &[],
            vec![rule],
            strategy.avoid_adjacent_same_servant,
        );
        if !picks.is_empty() {
            return (picks, Some(name));
        }
    }

    let mut fallback: Vec<_> = candidates
        .iter()
        .filter(|c| !c.is_np)
        .take(3)
        .cloned()
        .collect();
    if strategy.avoid_adjacent_same_servant {
        prefer_alternating_cards(&mut fallback, &candidates, |_| true);
    }
    (
        fallback
            .into_iter()
            .map(|candidate| {
                let mut pick = candidate.pick;
                if let Pick::Card { from_priority, .. } = &mut pick {
                    *from_priority = Some("高级模式默认补位".into());
                }
                pick
            })
            .collect(),
        None,
    )
}

fn append_unavailable_card_fallbacks(
    mut picks: Vec<Pick>,
    cards: &[CommandCardMatch],
) -> Vec<Pick> {
    let mut unavailable: Vec<&CommandCardMatch> =
        cards.iter().filter(|card| card.is_stunned).collect();
    unavailable.sort_by_key(|card| card.slot);

    for card in unavailable {
        if picks.len() >= 3 {
            break;
        }
        picks.push(Pick::Card {
            slot: card.slot,
            point: Point::new(card.x, card.y),
            servant_id: card.servant_id,
            suit: card.suit.clone(),
            from_priority: Some("不可用卡补位".into()),
        });
    }
    picks
}

#[cfg(test)]
pub(crate) fn choose_advanced_auto_picks_with_grand_class(
    scene: &AdvancedBattleScene,
    cards: &[CommandCardMatch],
    nps: &[NoblePhantasmMatch],
    party_ids: &[Option<u32>; 3],
    party_supports: &[bool; 3],
    grand_servants: &[GrandServantRuntimeConfig],
    grand_card_strategy: &GrandCardStrategy,
    grand_class: GrandClass,
) -> Vec<Pick> {
    choose_advanced_auto_picks_with_crit(
        scene,
        cards,
        nps,
        party_ids,
        party_supports,
        grand_servants,
        grand_card_strategy,
        grand_class,
        false,
    )
}

pub(crate) fn choose_advanced_auto_picks_with_crit(
    scene: &AdvancedBattleScene,
    cards: &[CommandCardMatch],
    nps: &[NoblePhantasmMatch],
    party_ids: &[Option<u32>; 3],
    party_supports: &[bool; 3],
    grand_servants: &[GrandServantRuntimeConfig],
    grand_card_strategy: &GrandCardStrategy,
    grand_class: GrandClass,
    prefer_higher_critical_chance: bool,
) -> Vec<Pick> {
    let main_index = main_output_index(scene);
    let main_np_color = main_np_color(scene, party_ids);
    let mut candidates: Vec<AdvancedPickCandidate> = Vec::new();

    for np in nps.iter().filter(|np| np.ready) {
        let servant_index = Some(np.slot as usize).filter(|index| *index < 3);
        let servant_id = servant_index.and_then(|index| party_ids.get(index).copied().flatten());
        let color = if let Some(config) = grand_config_for_candidate(
            servant_index,
            servant_id,
            servant_index
                .and_then(|index| party_supports.get(index).copied())
                .unwrap_or(false),
            grand_servants,
        ) {
            grand_np_color(config).map(str::to_string)
        } else if grand_servants.is_empty() && servant_index == main_index {
            main_np_color.map(str::to_string)
        } else {
            servant_id
                .and_then(servant_np_card_code)
                .map(str::to_string)
        };
        candidates.push(AdvancedPickCandidate {
            pick: Pick::Np {
                slot: np.slot,
                point: rect_center(&np.card_region),
                from_priority: "自动宝具".into(),
            },
            servant_index,
            servant_id,
            is_support: servant_index
                .and_then(|index| party_supports.get(index).copied())
                .unwrap_or(false),
            color,
            original_order: np.slot,
            is_np: true,
        });
    }

    // Unlike normal mode, advanced and Grand strategies build and score all
    // three-card combinations up front. Exclude unable-to-act cards before
    // that search so no rule or score can select them.
    for card in cards.iter().filter(|card| !card.is_stunned) {
        let servant_index = card.servant_id.and_then(|id| {
            party_ids
                .iter()
                .enumerate()
                .find(|(index, party_id)| {
                    **party_id == Some(id) && party_supports[*index] == card.is_support
                })
                .map(|(index, _)| index)
        });
        candidates.push(AdvancedPickCandidate {
            pick: Pick::Card {
                slot: card.slot,
                point: Point::new(card.x, card.y),
                servant_id: card.servant_id,
                suit: card.suit.clone(),
                from_priority: Some("自动策略".into()),
            },
            servant_index,
            servant_id: card.servant_id,
            is_support: card.is_support,
            color: card.suit.clone(),
            original_order: 10
                + command_card_preference_order(card, cards, prefer_higher_critical_chance),
            is_np: false,
        });
    }
    candidates.sort_by_key(|candidate| candidate.original_order);

    if candidates.len() <= 3 {
        let mut selected = candidates.clone();
        if grand_servants.is_empty() {
            sort_advanced_picks(scene, &mut selected);
        } else {
            let strategy_picks = choose_grand_auto_picks(
                &selected,
                grand_servants,
                grand_card_strategy,
                grand_class,
            );
            if !strategy_picks.is_empty() {
                return append_unavailable_card_fallbacks(strategy_picks, cards);
            }
            if let Some(priority) = grand_strategy(grand_class).incomplete_candidate_priority() {
                sort_by_candidate_priority(&mut selected, priority, grand_servants);
            } else {
                sort_grand_picks(&mut selected, None, grand_servants);
            }
        }
        if grand_card_strategy.avoid_adjacent_same_servant {
            prefer_alternating_cards(&mut selected, &candidates, |_| true);
        }
        return append_unavailable_card_fallbacks(
            selected
                .into_iter()
                .map(|candidate| candidate.pick)
                .collect(),
            cards,
        );
    }

    if !grand_servants.is_empty() {
        return choose_grand_auto_picks(
            &candidates,
            grand_servants,
            grand_card_strategy,
            grand_class,
        );
    }

    let mut best_score = i32::MIN;
    let mut best: Vec<AdvancedPickCandidate> = Vec::new();
    for i in 0..candidates.len() {
        for j in (i + 1)..candidates.len() {
            for k in (j + 1)..candidates.len() {
                let combo = vec![&candidates[i], &candidates[j], &candidates[k]];
                let score = score_advanced_combo(scene, &combo, main_index);
                if score > best_score {
                    best_score = score;
                    best = vec![
                        candidates[i].clone(),
                        candidates[j].clone(),
                        candidates[k].clone(),
                    ];
                }
            }
        }
    }
    sort_advanced_picks(scene, &mut best);
    if grand_card_strategy.avoid_adjacent_same_servant {
        prefer_alternating_cards(&mut best, &candidates, |_| true);
    }
    best.into_iter().map(|candidate| candidate.pick).collect()
}

#[cfg(test)]
pub(crate) fn choose_advanced_auto_picks(
    scene: &AdvancedBattleScene,
    cards: &[CommandCardMatch],
    nps: &[NoblePhantasmMatch],
    party_ids: &[Option<u32>; 3],
    party_supports: &[bool; 3],
    grand_servants: &[GrandServantRuntimeConfig],
    grand_card_strategy: &GrandCardStrategy,
) -> Vec<Pick> {
    choose_advanced_auto_picks_with_grand_class(
        scene,
        cards,
        nps,
        party_ids,
        party_supports,
        grand_servants,
        grand_card_strategy,
        GrandClass::Saber,
    )
}
