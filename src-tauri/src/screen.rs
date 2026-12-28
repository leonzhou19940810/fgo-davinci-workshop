//! Python CV sidecar client and typed recognition results.
//!
//! Process lifecycle and transport live in `client`; individual CV requests
//! live in `operations`. Callers continue to use the stable exports here.

mod cjk_variants;
mod client;
mod error;
mod input;
pub(crate) mod look;
mod ocr_stats;
pub(crate) mod ocr_text;
mod operations;
mod protocol;
mod recognition_diagnostics;
mod recovery;
mod transport;
mod types;

pub(crate) use client::{arm_idle_hibernation, StreamFrameSaveOutcome, DEFAULT_SIDECAR_IDLE_TIMEOUT};
pub use client::{SidecarClient, TemplateLoadSpec};
pub use error::CvError;
pub(crate) use input::{ScrcpyControl, ScrcpyTouchEvent};
pub(crate) use operations::{GrandCeArtwork, GrandCeObservation, OwnedGrandCeFrame};
#[cfg(test)]
pub(crate) use recovery::SidecarRecoveryBudget;
pub(crate) use recovery::SidecarRecoveryState;
pub use types::*;

pub const SIDECAR_STARTUP_REDOWNLOAD_MESSAGE: &str =
    "CV 运行时启动失败，请前往资源管理重新下载 CV 运行时。";

pub fn sidecar_startup_user_message(error: &str) -> Option<&'static str> {
    if error.contains("sidecar did not become ready")
        || error.contains("OpenCV bindings requires")
        || error.contains("invalid JSON from sidecar")
    {
        Some(SIDECAR_STARTUP_REDOWNLOAD_MESSAGE)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
