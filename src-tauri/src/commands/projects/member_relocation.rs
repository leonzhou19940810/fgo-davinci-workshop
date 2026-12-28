//! Commands follow a member when the formation changes. A member keeps its slot
//! id; the position, servant and support flag stored beside it are refreshed.

use super::*;
use crate::models::{
    Action, AdvancedAction, AttackMemberPriorityItem, GrandCardRuleConfig,
};

#[derive(Clone)]
struct Member {
    id: String,
    servant: Option<u32>,
    support: bool,
}

pub(super) struct MemberMove {
    before: Vec<Member>,
    after: Vec<Member>,
}

fn members(project: &Project) -> Vec<Member> {
    project
        .slots
        .iter()
        .map(|slot| {
            let support = slot.kind == "support";
            Member {
                id: slot.id.clone(),
                servant: if support {
                    project.support_servant_id
                } else {
                    slot.servant_id
                },
                support,
            }
        })
        .collect()
}

/// `servant_4` and `servant_4_np` both name the fourth position.
fn split_position(value: &str) -> Option<(usize, &str)> {
    let rest = value.strip_prefix("servant_")?;
    let number = rest.chars().next()?.to_digit(10)? as usize;
    let suffix = &rest[1..];
    ((1..=6).contains(&number) && (suffix.is_empty() || suffix.starts_with('_')))
        .then_some((number - 1, suffix))
}

/// Skills can address the whole party. Cards and conditions only the front row.
const PARTY: usize = 6;
const FRONT: usize = 3;

macro_rules! follow_action {
    ($moved:expr, $kind:ident, $action:expr) => {
        match $action {
            $kind::Servant {
                servant,
                servant_member_id,
                servant_id,
                servant_is_support,
                target,
                target_member_id,
                target_servant_id,
                target_is_support,
                ..
            } => {
                $moved.position(servant, servant_member_id, servant_id, servant_is_support, PARTY);
                $moved.position(
                    target,
                    target_member_id,
                    target_servant_id,
                    target_is_support,
                    PARTY,
                );
            }
            $kind::Equipment {
                target,
                target_member_id,
                target_servant_id,
                target_is_support,
                order_change,
                ..
            } => {
                $moved.position(
                    target,
                    target_member_id,
                    target_servant_id,
                    target_is_support,
                    PARTY,
                );
                if let Some(change) = order_change {
                    $moved.position(
                        &mut change.front,
                        &mut change.front_member_id,
                        &mut change.front_servant_id,
                        &mut change.front_is_support,
                        PARTY,
                    );
                    $moved.position(
                        &mut change.back,
                        &mut change.back_member_id,
                        &mut change.back_servant_id,
                        &mut change.back_is_support,
                        PARTY,
                    );
                }
            }
            $kind::CommandSpell {
                target,
                target_member_id,
                target_servant_id,
                target_is_support,
                ..
            } => $moved.position(
                target,
                target_member_id,
                target_servant_id,
                target_is_support,
                PARTY,
            ),
            _ => {}
        }
    };
}

impl MemberMove {
    pub(super) fn new(before: &Project, after: &Project) -> Self {
        Self {
            before: members(before),
            after: members(after),
        }
    }

    /// Old commands without a member id are resolved against the party they were
    /// written for. They may lack the support flag too, which reads as "owned",
    /// so a position holding the named servant decides before that flag does. A
    /// flag that says "borrowed" was written on purpose and is never overruled.
    fn destination(
        &self,
        member: Option<&str>,
        servant: Option<u32>,
        support: bool,
        position: Option<usize>,
    ) -> Option<usize> {
        let there = position.and_then(|index| self.before.get(index));
        let same = |m: &&Member| servant.is_some() && m.servant == servant && m.support == support;
        let id = member.or_else(|| {
            there
                .filter(|m| servant.is_some() && m.servant == servant && (m.support || !support))
                .or_else(|| self.before.iter().find(same))
                .or(there)
                .map(|m| m.id.as_str())
        })?;
        self.after.iter().position(|m| m.id == id)
    }

    fn follow(
        &self,
        position: Option<usize>,
        member: &mut Option<String>,
        servant: &mut Option<u32>,
        support: &mut bool,
    ) -> Option<usize> {
        let index = self.destination(member.as_deref(), *servant, *support, position)?;
        let next = &self.after[index];
        *member = Some(next.id.clone());
        *servant = next.servant;
        *support = next.support;
        Some(index)
    }

    fn position(
        &self,
        value: &mut Option<String>,
        member: &mut Option<String>,
        servant: &mut Option<u32>,
        support: &mut bool,
        reachable: usize,
    ) {
        let position = value.as_deref().and_then(split_position).map(|(index, _)| index);
        // Beyond reach the old text stays. The member id decides when it runs.
        if let Some(index) = self
            .follow(position, member, servant, support)
            .filter(|index| *index < reachable)
        {
            *value = Some(format!("servant_{}", index + 1));
        }
    }

    fn condition(
        &self,
        value: &mut String,
        member: &mut Option<String>,
        servant: &mut Option<u32>,
        support: &mut bool,
    ) {
        if value == "any" {
            return;
        }
        let mut text = Some(std::mem::take(value));
        self.position(&mut text, member, servant, support, FRONT);
        *value = text.unwrap_or_default();
    }

    fn card(
        &self,
        card: &mut Option<String>,
        member: &mut Option<String>,
        servant: &mut Option<u32>,
        support: &mut bool,
    ) {
        let Some((position, suffix)) = card
            .as_deref()
            .and_then(split_position)
            .map(|(position, suffix)| (position, suffix.to_owned()))
        else {
            return;
        };
        if let Some(index) = self
            .follow(Some(position), member, servant, support)
            .filter(|index| *index < FRONT)
        {
            *card = Some(format!("servant_{}{suffix}", index + 1));
        }
    }

    fn actions(&self, actions: &mut [Action]) {
        for action in actions {
            follow_action!(self, Action, action);
        }
    }

    fn priority(&self, items: &mut Vec<AttackMemberPriorityItem>) {
        if items.is_empty() {
            return;
        }
        items.retain_mut(|item| {
            let index = self.follow(
                Some(item.slot_index as usize),
                &mut item.member_id,
                &mut item.servant_id,
                &mut item.is_support,
            );
            item.slot_index = index.map_or(item.slot_index, |index| index as u32);
            index.is_some() && item.servant_id.is_some()
        });
        // Whoever joins the front row is ranked after the player's own order.
        for (index, member) in self.after.iter().take(FRONT).enumerate() {
            if member.servant.is_some()
                && !items.iter().any(|i| i.member_id.as_deref() == Some(&member.id))
            {
                items.push(AttackMemberPriorityItem {
                    member_id: Some(member.id.clone()),
                    slot_index: index as u32,
                    servant_id: member.servant,
                    is_support: member.support,
                });
            }
        }
    }

    /// A Grand rule that names only a position stays as it is. Binding it to
    /// whoever stood there would add a condition the player never chose.
    pub(super) fn grand_rules(&self, rules: &mut [GrandCardRuleConfig]) {
        self.rules(rules, false);
    }

    fn rules(&self, rules: &mut [GrandCardRuleConfig], bare_position: bool) {
        for slot in rules.iter_mut().flat_map(|rule| &mut rule.slots) {
            let named = slot.member_id.is_some() || slot.servant_id.is_some();
            if slot.grand_servant || !(named || bare_position) {
                continue;
            }
            if let Some(index) = self.follow(
                slot.slot_index.map(|index| index as usize),
                &mut slot.member_id,
                &mut slot.servant_id,
                &mut slot.is_support,
            ) {
                slot.slot_index = Some(index as u32);
            }
        }
    }

    pub(super) fn battle_scene(&self, scene: &mut BattleScene) {
        // Reading a scene already folds the legacy lists into its turns.
        for turn in &mut scene.turns {
            self.actions(&mut turn.preparation_actions);
            for card in &mut turn.attack_priority {
                self.card(
                    &mut card.card,
                    &mut card.member_id,
                    &mut card.servant_id,
                    &mut card.is_support,
                );
            }
            self.priority(&mut turn.critical_strategy.member_priority);
            self.rules(&mut turn.advanced_card_strategy.custom_rules, true);
        }
    }

    pub(super) fn advanced_scene(&self, scene: &mut AdvancedBattleScene) {
        if let Some(output) = &mut scene.main_output {
            self.position(
                &mut output.servant,
                &mut output.member_id,
                &mut output.servant_id,
                &mut output.is_support,
                FRONT,
            );
        }
        self.actions(&mut scene.control_actions);
        self.actions(&mut scene.startup_actions);
        for turn in &mut scene.turns {
            self.actions(&mut turn.actions);
            if let Some(strategy) = &mut turn.grand_card_strategy {
                self.grand_rules(&mut strategy.custom_rules);
            }
        }
        let grouped = scene
            .rules
            .iter_mut()
            .flat_map(|rule| &mut rule.command_condition_groups)
            .flat_map(|group| &mut group.cards);
        for card in scene.command_conditions.iter_mut().chain(grouped) {
            self.condition(
                &mut card.servant,
                &mut card.member_id,
                &mut card.servant_id,
                &mut card.is_support,
            );
        }
        for rule in &mut scene.rules {
            for slot in rule.np_condition_groups.iter_mut().flat_map(|group| &mut group.slots) {
                self.condition(
                    &mut slot.servant,
                    &mut slot.member_id,
                    &mut slot.servant_id,
                    &mut slot.is_support,
                );
            }
            for action in &mut rule.actions {
                if let AdvancedAction::Attack {
                    card,
                    member_id,
                    servant_id,
                    is_support,
                    ..
                } = action
                {
                    self.card(card, member_id, servant_id, is_support);
                } else {
                    follow_action!(self, AdvancedAction, action);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "member_relocation_tests.rs"]
mod tests;
