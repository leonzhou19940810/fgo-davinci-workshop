use super::{client, find_root, root_shell, shell_quote, target, AdbCommand, StopIntent};
use crate::Server;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::Read,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_RECORD: usize = 24 * 1024 * 1024;
// Retain the existing bounded filter payload, rather than an arbitrary record count.
const MAX_ID_BYTES: usize = 128 * 1024;

#[derive(Clone, Default, Debug)]
pub(super) struct Baseline {
    pub(super) uids: HashSet<String>,
    pub(super) ignored_ids: HashSet<u64>,
    pub(super) warnings: Vec<String>,
    live_tab_id: Option<String>,
}

impl Baseline {
    pub(super) fn contains(&self, uid: &str) -> bool {
        self.uids.contains(uid)
    }
    fn warn(&mut self, warning: String) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }
}

impl From<HashSet<String>> for Baseline {
    fn from(uids: HashSet<String>) -> Self {
        Self {
            uids,
            ..Default::default()
        }
    }
}

struct ScanOutcome {
    response: Option<LoginResponse>,
    baseline: Baseline,
}

#[derive(Debug)]
enum ScanError {
    Retryable(String),
    Fatal(String),
    InvalidRecord(String),
}

impl ScanError {
    fn is_fatal(&self) -> bool {
        matches!(self, Self::Fatal(_))
    }
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Retryable(message) | Self::Fatal(message) | Self::InvalidRecord(message) => {
                f.write_str(message)
            }
        }
    }
}

// ADB forwarding and client creation failures remain retryable.
impl From<String> for ScanError {
    fn from(message: String) -> Self {
        Self::Retryable(message)
    }
}

impl From<client::Error> for ScanError {
    fn from(error: client::Error) -> Self {
        match error {
            client::Error::AuthenticationFailed
            | client::Error::ApiDisabled
            | client::Error::ResponseTooLarge => Self::Fatal(error.to_string()),
            _ => Self::Retryable(error.to_string()),
        }
    }
}

#[derive(Clone, Default, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ResponsePhase {
    #[default]
    Idle,
    Waiting,
    Found,
    Error,
}

#[derive(Clone, Default)]
pub(crate) struct ResponseState {
    pub(crate) phase: ResponsePhase,
    pub(super) serial: Option<String>,
    pub(crate) message: String,
    pub(super) response: Option<LoginResponse>,
    pub(crate) warnings: Vec<String>,
    pub(super) retry_after_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResponseStatus {
    phase: ResponsePhase,
    serial: Option<String>,
    message: String,
    warnings: Vec<String>,
    retry_after_ms: u64,
}

impl ResponseState {
    /// Account sync gets only a verified login payload; it never sends this body to its UI.
    pub(crate) fn account_capture(&self, server: Server) -> Option<AccountCapture> {
        self.response.as_ref()?.account_capture(server)
    }

    pub(crate) fn status(&self) -> ResponseStatus {
        ResponseStatus {
            phase: self.phase.clone(),
            serial: self.serial.clone(),
            message: self.message.clone(),
            warnings: self.warnings.clone(),
            retry_after_ms: self.retry_after_ms,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LoginResponse {
    pub(super) capture_id: String,
    pub(super) captured_at: u64,
    record_id: u64,
    pub(super) url: String,
    status_code: u16,
    byte_length: usize,
    format: String,
    pub(super) body: String,
    pub(super) items: Vec<super::inventory::CapturedItem>,
}

impl LoginResponse {
    pub(super) fn manual(capture_id: String, captured_at: u64, url: String, body: String) -> Self {
        Self {
            capture_id, captured_at, url, record_id: 0, status_code: 200,
            byte_length: body.len(), format: "手动导入（仅业务字段）".into(),
            items: super::inventory::preview(&body), body,
        }
    }

    pub(super) fn account_capture(&self, server: Server) -> Option<AccountCapture> {
        target_url(server, &self.url)?;
        if self.status_code != 200 || self.body.is_empty() {
            return None;
        }
        Some(AccountCapture {
            capture_id: self.capture_id.clone(),
            captured_at: self.captured_at,
            body: self.body.clone(),
        })
    }
    /// Heap allocations retained by a history record, in addition to the struct itself.
    pub(super) fn allocated_bytes(&self) -> usize {
        self.capture_id.capacity()
            + self.url.capacity()
            + self.format.capacity()
            + self.body.capacity()
            + self.items.capacity() * std::mem::size_of::<super::inventory::CapturedItem>()
            + self
                .items
                .iter()
                .map(|item| item.name.capacity())
                .sum::<usize>()
    }
}

/// Internal, non-serializable bridge into the local account parser.
pub(crate) struct AccountCapture {
    pub(crate) capture_id: String,
    pub(crate) captured_at: u64,
    pub(crate) body: String,
}

pub(crate) fn decode_account_json(raw: &str) -> Option<serde_json::Value> {
    decoded_json(raw)
}

#[derive(Default)]
struct Inner {
    generation: u64,
    server: Server,
    baseline: Baseline,
    failures: u32,
    game_launch_failed: bool,
    next_poll: Option<Instant>,
    state: ResponseState,
    interrupted_stop_target: Option<String>,
    interrupted_owner: Option<crate::device_operation::InterruptedCapture>,
    api_key: Option<String>,
    session: Option<crate::device_operation::CaptureSessionLease>,
    watch_polls: usize,
}

#[derive(Clone, Default)]
pub(crate) struct ResponseStore(Arc<Mutex<Inner>>);

pub(crate) struct ResponseWatchPoll {
    store: ResponseStore,
}


#[derive(Deserialize)]
struct Record {
    id: u64,
    uid: String,
    url: String,
    response: Option<Response>,
}
#[derive(Deserialize)]
struct Response {
    code: Option<u16>,
    body: Option<Body>,
}
#[derive(Deserialize)]
struct Body {
    text: String,
    encoding: String,
}

#[cfg(test)]
mod tests;

mod scan;
mod store;
use scan::*;
mod body;
use body::*;

#[cfg(test)]
pub(super) use scan::baseline;
pub(super) use scan::baseline_controlled;
pub(super) use scan::target_url;

pub(super) use body::decoded_json;
pub(super) use body::percent_decode as manual_percent_decode;
