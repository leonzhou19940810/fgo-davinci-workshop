use super::*;
use crate::runner::{ApRecoveryItem, ApRecoveryLimits, SKILL_SELECTION_CLOSE_BUTTON_TEMPLATE};
use std::collections::HashSet;
use std::io::Cursor;
use std::str::FromStr;
use zip::write::SimpleFileOptions;

// Domain fragments share this module so all existing test identifiers remain stable.
include!("tests/fixtures.rs");
include!("tests/project_lineup.rs");
include!("tests/bundled_resources.rs");
include!("tests/migration.rs");
include!("tests/project_settings.rs");
include!("tests/config_transfer.rs");
include!("tests/battle_results.rs");
include!("tests/project_catalog.rs");
include!("tests/catalog_assets.rs");
include!("tests/asset_installation.rs");
include!("tests/asset_updates.rs");
include!("tests/runtime_installation.rs");
include!("tests/catalog_names.rs");
include!("tests/catalog_data.rs");
include!("tests/server.rs");
include!("tests/catalog_metadata.rs");
include!("tests/battle_serde.rs");
