use super::*;

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChangeOrderRule {
    servant_id: u32,
    trigger: ChangeOrderTrigger,
    effect: ChangeOrderEffect,
    #[serde(default)]
    timing: ChangeOrderTiming,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ChangeOrderTiming {
    #[default]
    Immediate,
    EndOfTurn,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum ChangeOrderTrigger {
    AttackCard {
        #[serde(rename = "card")]
        card: String,
        #[serde(default)]
        #[serde(rename = "activationUseCount")]
        activation_use_count: Option<u32>,
    },
    ServantSkill {
        skill: String,
    },
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum ChangeOrderEffect {
    RemoveSelf,
    RemoveFirstAlly,
    WithdrawSelfToBack,
}

pub(crate) fn change_order_rules() -> &'static [ChangeOrderRule] {
    static RULES: OnceLock<Vec<ChangeOrderRule>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            serde_json::from_str(include_str!("../../resources/change_order_servants.json"))
                .unwrap_or_default()
        })
        .as_slice()
}

fn withdraw_to_back<T>(members: &mut [Option<T>; 6], index: usize) {
    if index >= 3
        || members[index].is_none()
        || members[..3].iter().flatten().count() < 2
        || members[3..].iter().all(Option::is_none)
    {
        return;
    }
    // Move the first reserve into the vacant front slot and append the source
    // member after all remaining reserves, retaining member-instance identity.
    let source = members[index].take().unwrap();
    let mut backline = members[3..]
        .iter_mut()
        .filter_map(Option::take)
        .collect::<Vec<_>>()
        .into_iter();
    members[index] = backline.next();
    let mut backline = backline.chain(std::iter::once(source));
    for slot in &mut members[3..] {
        *slot = backline.next();
    }
}

pub(crate) fn compact_member_backline(members: &mut [Option<PartyMemberRuntime>; 6]) {
    let backline: Vec<Option<PartyMemberRuntime>> = members[3..]
        .iter()
        .cloned()
        .filter(|slot| slot.is_some())
        .collect();
    for slot in 3..6 {
        members[slot] = backline.get(slot - 3).cloned().flatten();
    }
}

pub(crate) fn remove_party_member_slot(
    members: &mut [Option<PartyMemberRuntime>; 6],
    index: usize,
) {
    if index >= 3 || members[index].is_none() {
        return;
    }
    let replacement = (3..6).find(|slot| members[*slot].is_some());
    members[index] = replacement.and_then(|slot| members[slot].clone());
    if let Some(slot) = replacement {
        members[slot] = None;
    }
    compact_member_backline(members);
}

pub(crate) fn withdraw_party_member_slot_to_back(
    members: &mut [Option<PartyMemberRuntime>; 6],
    index: usize,
) {
    withdraw_to_back(members, index);
}

pub(crate) fn apply_member_change_order_effect(
    members: &mut [Option<PartyMemberRuntime>; 6],
    source_index: usize,
    effect: &ChangeOrderEffect,
) {
    match effect {
        ChangeOrderEffect::RemoveSelf => remove_party_member_slot(members, source_index),
        ChangeOrderEffect::RemoveFirstAlly => {
            if let Some(target) =
                (0..3).find(|index| *index != source_index && members[*index].is_some())
            {
                remove_party_member_slot(members, target);
            }
        }
        ChangeOrderEffect::WithdrawSelfToBack => {
            withdraw_party_member_slot_to_back(members, source_index)
        }
    }
}

pub(crate) fn apply_party_member_lineup_change(
    members: &mut [Option<PartyMemberRuntime>; 6],
    action: &Action,
) {
    apply_party_member_lineup_change_at(members, action, ChangeOrderTiming::Immediate);
}

pub(crate) fn apply_party_member_lineup_change_at(
    members: &mut [Option<PartyMemberRuntime>; 6],
    action: &Action,
    timing: ChangeOrderTiming,
) {
    if timing == ChangeOrderTiming::EndOfTurn && !matches!(action, Action::Servant { .. }) {
        return;
    }

    if let Action::Equipment {
        order_change: Some(order_change),
        ..
    } = action
    {
        let Some(front) = order_change
            .front
            .as_deref()
            .and_then(|value| parse_index(value, "servant_"))
        else {
            return;
        };
        let Some(back) = order_change
            .back
            .as_deref()
            .and_then(|value| parse_index(value, "servant_"))
        else {
            return;
        };
        if front < 3 && back < 6 && members[front].is_some() && members[back].is_some() {
            members.swap(front, back);
        }
        return;
    }

    let Action::Servant { servant, skill, .. } = action else {
        return;
    };
    let Some(source_index) = servant
        .as_deref()
        .and_then(|value| parse_index(value, "servant_"))
        .filter(|index| *index < 3)
    else {
        return;
    };
    let (Some(member), Some(skill)) = (members[source_index].as_ref(), skill.as_deref()) else {
        return;
    };
    for rule in change_order_rules() {
        if Some(rule.servant_id) != member.servant_id {
            continue;
        }
        if rule.timing != timing {
            continue;
        }
        if let ChangeOrderTrigger::ServantSkill {
            skill: trigger_skill,
        } = &rule.trigger
        {
            if trigger_skill == skill {
                apply_member_change_order_effect(members, source_index, &rule.effect);
                return;
            }
        }
    }
}

pub(crate) fn apply_attack_card_member_lineup_change(
    members: &mut [Option<PartyMemberRuntime>; 6],
    card: &AttackCard,
    np_use_counts: &mut HashMap<PartyMemberRuntime, u32>,
) {
    let Some(source_index) = card
        .card
        .as_deref()
        .and_then(|value| value.strip_suffix("_np"))
        .and_then(|value| parse_index(value, "servant_"))
        .filter(|index| *index < 3)
    else {
        return;
    };
    apply_np_member_lineup_change(members, source_index, np_use_counts);
}

/// The member at this front position used their noble phantasm.
pub(crate) fn apply_np_member_lineup_change(
    members: &mut [Option<PartyMemberRuntime>; 6],
    source_index: usize,
    np_use_counts: &mut HashMap<PartyMemberRuntime, u32>,
) {
    let Some(member) = members[source_index].clone() else {
        return;
    };
    let next_count = np_use_counts.get(&member).copied().unwrap_or(0) + 1;
    np_use_counts.insert(member.clone(), next_count);

    for rule in change_order_rules() {
        if Some(rule.servant_id) != member.servant_id {
            continue;
        }
        if rule.timing != ChangeOrderTiming::Immediate {
            continue;
        }
        if let ChangeOrderTrigger::AttackCard {
            card: trigger_card,
            activation_use_count,
        } = &rule.trigger
        {
            let count_matches = activation_use_count
                .map(|count| count == next_count)
                .unwrap_or(true);
            if trigger_card == "np" && count_matches {
                apply_member_change_order_effect(members, source_index, &rule.effect);
                return;
            }
        }
    }
}

/// Tests that only care about who stands where write servant ids.
#[cfg(test)]
pub(crate) fn with_party_ids(
    ids: &mut [Option<u32>; 6],
    change: impl FnOnce(&mut [Option<PartyMemberRuntime>; 6]),
) {
    let mut members = std::array::from_fn(|slot_index| {
        ids[slot_index].map(|servant_id| PartyMemberRuntime {
            member_id: None,
            slot_index,
            servant_id: Some(servant_id),
            is_support: false,
        })
    });
    change(&mut members);
    *ids = party_member_ids(&members);
}

#[cfg(test)]
pub(crate) fn apply_party_lineup_change(ids: &mut [Option<u32>; 6], action: &Action) {
    apply_party_lineup_change_at(ids, action, ChangeOrderTiming::Immediate);
}

#[cfg(test)]
pub(crate) fn apply_party_lineup_change_at(
    ids: &mut [Option<u32>; 6],
    action: &Action,
    timing: ChangeOrderTiming,
) {
    with_party_ids(ids, |members| {
        apply_party_member_lineup_change_at(members, action, timing);
    });
}
