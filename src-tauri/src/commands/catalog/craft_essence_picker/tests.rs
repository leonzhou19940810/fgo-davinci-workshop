use super::*;
use crate::commands::catalog::craft_essences_data;
use serde_json::json;
use std::fs;
use std::sync::{Arc, Barrier};

// Domain fragments share this module so all existing test identifiers remain stable.
include!("tests/fixtures.rs");
include!("tests/bonuses.rs");
include!("tests/recommendations.rs");
include!("tests/grand.rs");
include!("tests/cache.rs");
include!("tests/catalog_details.rs");
include!("tests/local_data_ignored.rs");
