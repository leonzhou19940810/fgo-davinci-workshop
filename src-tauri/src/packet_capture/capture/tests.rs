use super::super::tests::encoded_shell_output;
use super::*;
use std::collections::HashSet;

// Domain fragments share this module so all existing test identifiers remain stable.
include!("tests/fixtures.rs");
include!("tests/startup.rs");
include!("tests/cancellation.rs");
include!("tests/isolation.rs");
include!("tests/device_ignored.rs");
include!("tests/launch.rs");
