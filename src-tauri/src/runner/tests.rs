use super::engine::support_search_screen_exited;
use super::*;

// Domain fragments share this module so all existing test identifiers remain stable.
include!("tests/fixtures.rs");
include!("tests/diagnostics.rs");
include!("tests/configuration.rs");
include!("tests/ap_recovery.rs");
include!("tests/noble_phantasm.rs");
include!("tests/attack_observation.rs");
include!("tests/result_screens.rs");
include!("tests/critical_attack.rs");
include!("tests/normal_card_combo.rs");
include!("tests/skill_actions.rs");
include!("tests/support_search.rs");
include!("tests/support_equipment.rs");
include!("tests/advanced_attack.rs");
include!("tests/party_identity.rs");
include!("tests/startup_actions.rs");
include!("tests/battle_flow.rs");
include!("tests/battle_load.rs");
include!("tests/normal_attack.rs");
include!("tests/normal_turn_strategy.rs");
include!("tests/lineup_replay.rs");
include!("tests/grand_strategies.rs");
include!("tests/grand_class_strategies.rs");
include!("tests/grand_rules.rs");
include!("tests/support_filters.rs");
include!("tests/support_scrolling.rs");

mod clock_boundary;

#[path = "tests/debouncer.rs"]
mod screen_debouncer;

mod firewall;

mod story_dialogue;

mod unattended_farming;
