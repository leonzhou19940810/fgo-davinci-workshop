use super::*;
use crate::screen::ReadCraftEssenceMainTargetResult;

// Domain fragments share this module so all existing test identifiers remain stable.
include!("tests/fixtures.rs");
include!("tests/recognition.rs");
include!("tests/transactions.rs");
include!("tests/lifecycle.rs");
include!("tests/materials.rs");
include!("tests/controls.rs");
