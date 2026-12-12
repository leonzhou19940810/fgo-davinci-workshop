use super::*;
use base64::Engine;
use serde_json::{json, Value};

// Domain fragments share this module so all existing test identifiers remain stable.
include!("tests/fixtures.rs");
include!("tests/resources.rs");
include!("tests/projection.rs");
include!("tests/merge.rs");
include!("tests/persistence.rs");
