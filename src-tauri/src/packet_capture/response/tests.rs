use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
};

// Domain fragments share this module so all existing test identifiers remain stable.
include!("tests/fixtures.rs");
include!("tests/lifecycle.rs");
include!("tests/decoding.rs");
include!("tests/polling.rs");
include!("tests/device_ignored.rs");
include!("tests/recovery.rs");
