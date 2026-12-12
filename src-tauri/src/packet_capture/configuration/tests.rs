use super::super::tests::encoded_shell_output;
use super::*;
use crate::runner::LogLevel;

// Domain fragments share this module so all existing test identifiers remain stable.
include!("tests/fixtures.rs");
include!("tests/configuration.rs");
include!("tests/rollback.rs");
include!("tests/validation.rs");
include!("tests/device_ignored.rs");
include!("tests/setup.rs");
