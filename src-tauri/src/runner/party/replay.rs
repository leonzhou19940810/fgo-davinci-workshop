use super::*;

pub(crate) fn skipped_action_log_meta(action: &Action) -> ActionLogMeta {
    let servant_id = match action {
        Action::Servant {
            servant_id,
            target_servant_id,
            ..
        } => (*servant_id).or(*target_servant_id),
        Action::Equipment {
            target_servant_id, ..
        }
        | Action::CommandSpell {
            target_servant_id, ..
        } => *target_servant_id,
        Action::EnemyTarget { .. } => None,
    };
    ActionLogMeta::SkippedAction { servant_id }
}

pub(crate) fn advanced_startup_flow_actions(
    scene: &AdvancedBattleScene,
    control_count: usize,
    startup_control_count: usize,
    completed_turn_count: usize,
    auto_order_change: Option<&Action>,
) -> Vec<Action> {
    let control_count = control_count.min(scene.control_actions.len());
    let startup_control_count = startup_control_count.min(control_count);
    let mut actions = Vec::new();
    if let Some(action) = auto_order_change {
        actions.push(action.clone());
    }
    actions.extend(
        scene
            .control_actions
            .iter()
            .take(startup_control_count)
            .cloned(),
    );
    let mut remaining_control_actions = scene
        .control_actions
        .iter()
        .skip(startup_control_count)
        .take(control_count.saturating_sub(startup_control_count));
    for turn_index in 0..completed_turn_count {
        let Some(turn_actions) = advanced_turn_actions(scene, turn_index) else {
            break;
        };
        actions.extend(turn_actions.iter().cloned());
        if let Some(control_action) = remaining_control_actions.next() {
            actions.push(control_action.clone());
        }
    }
    actions.extend(remaining_control_actions.cloned());
    actions
}

pub(crate) fn advanced_turn_actions(
    scene: &AdvancedBattleScene,
    turn_index: usize,
) -> Option<&[Action]> {
    if scene.turns.is_empty() {
        return (turn_index == 0).then_some(scene.startup_actions.as_slice());
    }
    scene
        .turns
        .get(turn_index)
        .map(|turn| turn.actions.as_slice())
}

#[cfg(test)]
pub(crate) fn normal_current_party_ids_from(
    ids: [Option<u32>; 6],
    scenes: &[BattleScene],
    current_scene_index: usize,
    current_turn_index: usize,
    executed_turn_key: Option<(usize, usize)>,
) -> [Option<u32>; 3] {
    let mut members: [Option<PartyMemberRuntime>; 6] = [None, None, None, None, None, None];
    for (slot_index, servant_id) in ids.into_iter().enumerate() {
        members[slot_index] = servant_id.map(|servant_id| PartyMemberRuntime {
            member_id: None,
            slot_index,
            servant_id: Some(servant_id),
            is_support: false,
        });
    }
    let full = normal_current_party_members_from(
        members,
        scenes,
        current_scene_index,
        current_turn_index,
        executed_turn_key,
        &FoughtTurns::default(),
    );
    let ids = party_member_ids(&full);
    [ids[0], ids[1], ids[2]]
}

type TurnKey = (usize, usize);

/// The (scene, turn)s this battle really came to, and the front positions of the
/// noble phantasms pressed in them. A wave cleared early leaves turns without either.
#[derive(Debug, Clone, Default)]
pub(crate) struct FoughtTurns {
    begun: std::collections::BTreeSet<TurnKey>,
    pressed: std::collections::BTreeMap<TurnKey, Vec<usize>>,
}

enum TurnRecord<'a> {
    /// Before this run took the battle over: only the settings can tell.
    Unknown,
    NeverCame,
    /// `None` when its skills were used but the cards were not picked here.
    Fought(Option<&'a [usize]>),
}

impl FoughtTurns {
    pub(crate) fn begin(&mut self, key: TurnKey) {
        self.begun.insert(key);
    }

    /// A retried hand replaces the one that was not taken.
    pub(crate) fn press(&mut self, key: TurnKey, positions: Vec<usize>) {
        self.pressed.insert(key, positions);
    }

    #[cfg(test)]
    pub(crate) fn pressed(&self, key: TurnKey) -> Option<&[usize]> {
        self.pressed.get(&key).map(Vec::as_slice)
    }

    fn record(&self, key: TurnKey) -> TurnRecord<'_> {
        let first = self.begun.first().into_iter().chain(self.pressed.keys().next()).min();
        if let Some(pressed) = self.pressed.get(&key) {
            TurnRecord::Fought(Some(pressed))
        } else if self.begun.contains(&key) {
            TurnRecord::Fought(None)
        } else if first.is_some_and(|first| *first < key) {
            TurnRecord::NeverCame
        } else {
            TurnRecord::Unknown
        }
    }

    fn beyond(&self, scene: usize, configured: usize) -> impl Iterator<Item = (usize, &[usize])> {
        self.pressed
            .range((scene, configured)..(scene + 1, 0))
            .map(|(key, pressed)| (key.1, pressed.as_slice()))
    }
}

fn apply_pressed_nps(
    members: &mut [Option<PartyMemberRuntime>; 6],
    pressed: &[usize],
    np_use_counts: &mut HashMap<PartyMemberRuntime, u32>,
) {
    // The positions were read from one screen. Someone may leave between two of
    // the cards, so follow the member instead of the position.
    let pressed: Vec<_> = pressed
        .iter()
        .filter_map(|index| members.get(*index).cloned().flatten())
        .collect();
    for member in pressed {
        let now = members[..3].iter().position(|m| m.as_ref() == Some(&member));
        if let Some(index) = now {
            apply_np_member_lineup_change(members, index, np_use_counts);
        }
    }
}

pub(crate) fn apply_completed_turn_lineup_changes(
    members: &mut [Option<PartyMemberRuntime>; 6],
    original_members: &[Option<PartyMemberRuntime>; 6],
    turn: &BattleTurn,
    pressed: Option<&[usize]>,
    np_use_counts: &mut HashMap<PartyMemberRuntime, u32>,
) {
    if let Some(pressed) = pressed {
        apply_pressed_nps(members, pressed, np_use_counts);
    } else if turn.attack_mode == AttackMode::Normal {
        // Nobody saw the cards, as after taking over a running battle.
        for card in &turn.attack_priority {
            let card = attack_card_for_members(card, members);
            apply_attack_card_member_lineup_change(members, &card, np_use_counts);
        }
    }
    for action in turn_preparation_actions(turn) {
        if let Some(resolved) = resolve_available_member_action(members, original_members, action) {
            apply_party_member_lineup_change_at(members, &resolved, ChangeOrderTiming::EndOfTurn);
        }
    }
}

pub(crate) fn normal_current_party_members_from(
    mut members: [Option<PartyMemberRuntime>; 6],
    scenes: &[BattleScene],
    current_scene_index: usize,
    current_turn_index: usize,
    executed_turn_key: Option<(usize, usize)>,
    fought: &FoughtTurns,
) -> [Option<PartyMemberRuntime>; 6] {
    let original_members = members.clone();
    let mut np_use_counts: HashMap<PartyMemberRuntime, u32> = HashMap::new();
    for (scene_index, scene) in scenes.iter().enumerate() {
        if scene_index > current_scene_index {
            break;
        }
        for (turn_index, turn) in scene.turns.iter().enumerate() {
            let before_current_scene = scene_index < current_scene_index;
            let before_current_turn =
                scene_index == current_scene_index && turn_index < current_turn_index;
            let is_current_turn =
                scene_index == current_scene_index && turn_index == current_turn_index;
            let prep_has_executed = before_current_scene
                || before_current_turn
                || executed_turn_key == Some((scene_index, turn_index));
            if !prep_has_executed && !is_current_turn {
                continue;
            }
            let pressed = match fought.record((scene_index, turn_index)) {
                TurnRecord::NeverCame if !is_current_turn => continue,
                TurnRecord::Fought(pressed) => pressed,
                _ => None,
            };

            if prep_has_executed {
                for action in turn_preparation_actions(turn) {
                    if let Some(resolved) =
                        resolve_available_member_action(&members, &original_members, action)
                    {
                        apply_party_member_lineup_change(&mut members, &resolved);
                    }
                }
            }

            if before_current_scene || before_current_turn {
                apply_completed_turn_lineup_changes(
                    &mut members,
                    &original_members,
                    turn,
                    pressed,
                    &mut np_use_counts,
                );
            }
        }
        // Turns fought beyond the configured ones have no settings to replay.
        for (turn_index, pressed) in fought.beyond(scene_index, scene.turns.len()) {
            if scene_index < current_scene_index || turn_index < current_turn_index {
                apply_pressed_nps(&mut members, pressed, &mut np_use_counts);
            }
        }
        if scene_index == current_scene_index {
            break;
        }
    }
    members
}

#[test]
fn only_normal_attack_replays_the_saved_np_after_order_change() {
    for (mode, expected) in [("normal", 10), ("critical", 16), ("advanced", 16)] {
        let scenes: Vec<BattleScene> = serde_json::from_value(serde_json::json!([{
            "id":"wave", "turns":[
                {"id":"swap", "preparationActions":[{
                    "type":"equipment", "id":"swap", "skill":"skill_3",
                    "orderChange":{"front":"servant_1","back":"servant_4"}
                }], "attackMode":mode, "attackPriority":[{"id":"np","card":"servant_1_np"}]},
                {"id":"next"}
            ]
        }]))
        .unwrap();
        let initial = [Some(10), Some(20), Some(30), Some(16), None, None];
        assert_eq!(
            normal_current_party_ids_from(initial, &scenes, 0, 1, None),
            [Some(expected), Some(20), Some(30)],
            "{mode}"
        );
    }
}
