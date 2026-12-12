use crate::adb::Adb;
use crate::automation_error::{AutomationResult, AutomationResultExt};
use crate::runner::LogLevel;
use crate::screen::{ElementMatch, NormRect, OcrFragment, OcrRegionResult, Point, SidecarClient};
use crate::touch::{self, TouchBackend};
use crate::Server;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

const ENHANCEMENT_EVENT_NAME: &str = "enhancement-automation-status";

const LEVEL_REGION: NormRect = NormRect {
    x: 0.313,
    y: 0.611,
    w: 0.332,
    h: 0.208,
};
const LEVEL_DIGIT_REGION: NormRect = NormRect {
    x: 0.345,
    y: 0.626,
    w: 0.120,
    h: 0.075,
};
const FILTER_DIALOG_REGION: NormRect = NormRect {
    x: 0.14,
    y: 0.10,
    w: 0.74,
    h: 0.80,
};
const DIALOG_CLASSIFIER_REGION: NormRect = NormRect {
    x: 0.18,
    y: 0.14,
    w: 0.64,
    h: 0.70,
};
const ASCENSION_ENTRY_OCR_REGION: NormRect = NormRect {
    x: 0.66,
    y: 0.71,
    w: 0.30,
    h: 0.14,
};
const MATERIAL_LIST_REGION: NormRect = NormRect {
    x: 0.00,
    y: 0.16,
    w: 0.82,
    h: 0.72,
};
const MATERIAL_COUNTER_REGION: NormRect = NormRect {
    x: 0.33,
    y: 0.13,
    w: 0.22,
    h: 0.10,
};
const ASCENSION_RESULT_REGION: NormRect = NormRect {
    x: 0.54,
    y: 0.24,
    w: 0.36,
    h: 0.28,
};

const SCREEN_MAIN: &str = "Main";
const SCREEN_ENHANCEMENT: &str = "Enhancement";
const SCREEN_SERVANT_ENHANCEMENT: &str = "ServantEnhancement";
const SCREEN_ASCENSION: &str = "Ascension";

const PROBE_BUTTON_NOTIFICATION: TemplateProbe = TemplateProbe {
    key: "button_notification",
    screen: SCREEN_MAIN,
    element: "button_notification",
};
const PROBE_TEXT_ENHANCEMENT: TemplateProbe = TemplateProbe {
    key: "text_enhancement",
    screen: SCREEN_ENHANCEMENT,
    element: "text_enhancement",
};
const PROBE_TEXT_ENHANCEMENT_SERVANT: TemplateProbe = TemplateProbe {
    key: "text_enhancement_servant",
    screen: SCREEN_SERVANT_ENHANCEMENT,
    element: "text_enhancement_servant",
};
const PROBE_SCREEN_ASCENSION: TemplateProbe = TemplateProbe {
    key: "screen_enhancement_ascension",
    screen: SCREEN_ASCENSION,
    element: "screen_enhancement_ascension",
};
const PROBE_BUTTON_MENU: TemplateProbe = TemplateProbe {
    key: "button_menu",
    screen: SCREEN_MAIN,
    element: "button_menu",
};
const PROBE_BUTTON_ENHANCEMENT: TemplateProbe = TemplateProbe {
    key: "button_enhancement",
    screen: SCREEN_MAIN,
    element: "button_enhancement",
};
const PROBE_TEXT_ENHANCEMENT_RESULT: TemplateProbe = TemplateProbe {
    key: "text_enhancement_result",
    screen: SCREEN_SERVANT_ENHANCEMENT,
    element: "text_enhancement_result",
};
const PROBE_TEXT_ENHANCEMENT_SERVANT_SELECT: TemplateProbe = TemplateProbe {
    key: "text_enhancement_servant_select",
    screen: SCREEN_SERVANT_ENHANCEMENT,
    element: "text_enhancement_servant_select",
};
const PROBE_TEXT_ENHANCEMENT_MATERIAL: TemplateProbe = TemplateProbe {
    key: "text_enhancement_material",
    screen: SCREEN_SERVANT_ENHANCEMENT,
    element: "text_enhancement_material",
};
const PROBE_DIALOG_FILTER_SETTING: TemplateProbe = TemplateProbe {
    key: "dialog_filter_setting",
    screen: SCREEN_SERVANT_ENHANCEMENT,
    element: "dialog_filter_setting",
};
const PROBE_TEXT_FILTER_SETTING_TYPE: TemplateProbe = TemplateProbe {
    key: "text_filter_setting_type",
    screen: SCREEN_SERVANT_ENHANCEMENT,
    element: "text_filter_setting_type",
};
const PROBE_BUTTON_SCALE_LEVEL_3: TemplateProbe = TemplateProbe {
    key: "button_scale_level_3",
    screen: SCREEN_SERVANT_ENHANCEMENT,
    element: "button_scale_level_3",
};
const PROBE_TEXT_ASCENSION_MAIN_VARIANT: TemplateProbe = TemplateProbe {
    key: "text_ascension_main_variant",
    screen: SCREEN_ASCENSION,
    element: "text_ascension_main_variant",
};
const PROBE_TEXT_ASCENSION_SERVANT_SELECT: TemplateProbe = TemplateProbe {
    key: "text_enhancement_ascension_servant_select",
    screen: SCREEN_ASCENSION,
    element: "text_enhancement_ascension_servant_select",
};
const PROBE_ASCENSION_NOT_READY: TemplateProbe = TemplateProbe {
    key: "enhancement_ascension_not_ready",
    screen: SCREEN_ASCENSION,
    element: "enhancement_ascension_not_ready",
};
const PROBE_BUTTON_ASCENSION_TO_SERVANT: TemplateProbe = TemplateProbe {
    key: "button_enhancement_ascension_to_servant",
    screen: SCREEN_ASCENSION,
    element: "button_enhancement_ascension_to_servant",
};

const UNKNOWN_DIAGNOSTIC_PROBES: [TemplateProbe; 15] = [
    PROBE_BUTTON_NOTIFICATION,
    PROBE_BUTTON_ENHANCEMENT,
    PROBE_TEXT_ENHANCEMENT,
    PROBE_TEXT_ENHANCEMENT_SERVANT,
    PROBE_TEXT_ENHANCEMENT_RESULT,
    PROBE_TEXT_ENHANCEMENT_SERVANT_SELECT,
    PROBE_TEXT_ENHANCEMENT_MATERIAL,
    PROBE_DIALOG_FILTER_SETTING,
    PROBE_TEXT_FILTER_SETTING_TYPE,
    PROBE_SCREEN_ASCENSION,
    PROBE_TEXT_ASCENSION_MAIN_VARIANT,
    PROBE_TEXT_ASCENSION_SERVANT_SELECT,
    PROBE_ASCENSION_NOT_READY,
    PROBE_BUTTON_SCALE_LEVEL_3,
    PROBE_BUTTON_ASCENSION_TO_SERVANT,
];

const HOME_MENU_BUTTON: Point = Point::new(0.926, 0.903);
const HOME_STRENGTHEN_BUTTON: Point = Point::new(0.371, 0.840);
const ENHANCE_SERVANT_ENTRY_BUTTON: Point = Point::new(0.730, 0.203);
const SERVANT_SELECT_BUTTON: Point = Point::new(0.152, 0.542);
const MATERIAL_SELECT_BUTTON: Point = Point::new(0.340, 0.326);
const ENHANCE_CONFIRM_BUTTON: Point = Point::new(0.895, 0.934);
const ASCENSION_ENTRY_BUTTON: Point = Point::new(0.820, 0.778);
const FILTER_BUTTON: Point = Point::new(0.760, 0.177);
const FILTER_CONFIRM_BUTTON: Point = Point::new(0.820, 0.885);
const GRID_DENSITY_BUTTON: Point = Point::new(0.023, 0.938);
const MATERIAL_CONFIRM_BUTTON: Point = Point::new(0.898, 0.917);
const DIALOG_CONFIRM_BUTTON: Point = Point::new(0.652, 0.826);
const PAGE_CENTER_TAP: Point = Point::new(0.500, 0.500);
const ASCENSION_RESULT_RETURN_BUTTON: Point = Point::new(0.813, 0.396);
const MATERIAL_DRAG_FROM: Point = Point::new(0.104, 0.351);
const MATERIAL_DRAG_TO: Point = Point::new(0.725, 0.747);
const SERVANT_LIST_SCROLL_FROM: Point = Point::new(0.500, 0.780);
const SERVANT_LIST_SCROLL_TO: Point = Point::new(0.500, 0.300);
const FILTER_SCROLL_FROM: Point = Point::new(0.780, 0.780);
const FILTER_SCROLL_TO: Point = Point::new(0.780, 0.360);

pub(crate) const SERVANT_LIST_REGION: NormRect = NormRect {
    x: 0.055,
    y: 0.251,
    w: 0.755,
    h: 0.747,
};
pub(crate) const SERVANT_FACE_MATCH_CROP: NormRect = NormRect {
    x: 0.195,
    y: 0.265,
    w: 0.805,
    h: 0.438,
};
pub(crate) const SERVANT_FACE_TEMPLATE_SIZE: (u32, u32) = (223, 223);

const MATERIAL_GRID_POINTS: [Point; 20] = [
    Point::new(0.104, 0.351),
    Point::new(0.207, 0.351),
    Point::new(0.311, 0.351),
    Point::new(0.414, 0.351),
    Point::new(0.518, 0.351),
    Point::new(0.621, 0.351),
    Point::new(0.725, 0.351),
    Point::new(0.104, 0.549),
    Point::new(0.207, 0.549),
    Point::new(0.311, 0.549),
    Point::new(0.414, 0.549),
    Point::new(0.518, 0.549),
    Point::new(0.621, 0.549),
    Point::new(0.725, 0.549),
    Point::new(0.104, 0.747),
    Point::new(0.207, 0.747),
    Point::new(0.311, 0.747),
    Point::new(0.414, 0.747),
    Point::new(0.518, 0.747),
    Point::new(0.621, 0.747),
];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancementConfig {
    pub target_servant_id: u32,
    pub target_servant_variant_key: String,
}

#[derive(Debug, Clone)]
pub struct EnhancementTarget {
    pub id: u32,
    pub variant_key: String,
    pub name_jp: String,
    pub class_name: String,
    pub rarity: u32,
    pub face_template_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum EnhancementRunnerState {
    Idle,
    Starting,
    Running,
    Finished,
    Error { message: String },
}

impl EnhancementRunnerState {
    pub(crate) fn status(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Finished => "finished",
            Self::Error { .. } => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EnhancementLifecycleEvent {
    WorkerStarted,
    StopRequested,
    Finished,
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EnhancementLifecycleTransition {
    pub(crate) previous: EnhancementRunnerState,
    pub(crate) event: EnhancementLifecycleEvent,
    pub(crate) next: EnhancementRunnerState,
    pub(crate) accepted: bool,
}

pub(crate) fn enhancement_lifecycle_transition(
    state: EnhancementRunnerState,
    event: EnhancementLifecycleEvent,
) -> EnhancementLifecycleTransition {
    let next = match (&state, &event) {
        (EnhancementRunnerState::Starting, EnhancementLifecycleEvent::WorkerStarted) => {
            Some(EnhancementRunnerState::Running)
        }
        (
            EnhancementRunnerState::Starting | EnhancementRunnerState::Running,
            EnhancementLifecycleEvent::StopRequested,
        ) => Some(EnhancementRunnerState::Idle),
        (EnhancementRunnerState::Running, EnhancementLifecycleEvent::Finished) => {
            Some(EnhancementRunnerState::Finished)
        }
        (_, EnhancementLifecycleEvent::Failed { message }) => Some(EnhancementRunnerState::Error {
            message: message.clone(),
        }),
        _ => None,
    };

    let accepted = next.is_some();
    EnhancementLifecycleTransition {
        previous: state.clone(),
        event,
        next: next.unwrap_or(state),
        accepted,
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancementAutomationEvent {
    pub state: String,
    pub status: &'static str,
    pub current_screen: String,
    pub message: String,
    pub level: LogLevel,
}

pub struct EnhancementRunnerHandle {
    pub state: Arc<Mutex<EnhancementRunnerState>>,
    pub cancel: Arc<AtomicBool>,
}

impl EnhancementRunnerHandle {
    pub fn new_idle() -> Self {
        Self {
            state: Arc::new(Mutex::new(EnhancementRunnerState::Idle)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnhancementScreen {
    HomeMenuClosed,
    HomeMenuOpen,
    EnhanceMenu,
    ServantEnhance,
    ServantSelect,
    FilterDialog,
    MaterialSelect,
    ConfirmDialog,
    Ascension,
    AscensionNotReady,
    AscensionResult,
    ProfileUpdateDialog,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnhancementTopScreen {
    Main,
    Enhancement,
    ServantEnhancement,
    Ascension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnhancementVariant {
    Main,
    ServantSelect,
    MaterialSelect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnhancementStatus {
    None,
    MenuOpen,
    FilterDialogOpen,
    NotReady,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EnhancementRoute {
    screen: EnhancementTopScreen,
    variant: EnhancementVariant,
    status: EnhancementStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingConfirm {
    Enhancement,
    Ascension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScaleLevel3Decision {
    Done,
    TapAndRetry,
    Fail,
}

#[derive(Debug, Clone, Copy)]
struct TemplateProbe {
    key: &'static str,
    screen: &'static str,
    element: &'static str,
}

#[derive(Debug, Clone)]
struct TemplateProbeResult {
    probe: TemplateProbe,
    found: bool,
    score: f64,
    center: Option<Point>,
    region: Option<NormRect>,
    error: Option<String>,
}

struct NamedOcr {
    name: &'static str,
    result: OcrRegionResult,
}

pub struct EnhancementRunner {
    touch: Box<dyn TouchBackend>,
    sidecar: Option<SidecarClient>,
    sidecar_cache: Option<Arc<Mutex<Option<SidecarClient>>>>,
    app_handle: crate::ProfileApp,
    state: Arc<Mutex<EnhancementRunnerState>>,
    cancel: Arc<AtomicBool>,
    screen_w: u32,
    screen_h: u32,
    target: EnhancementTarget,
    pending_confirm: Option<PendingConfirm>,
    exp_materials_verified: bool,
    servant_select_density_checked: bool,
}

mod runtime;

impl TemplateProbeResult {
    fn from_match(probe: TemplateProbe, result: ElementMatch) -> Self {
        Self {
            probe,
            found: result.found,
            score: result.score,
            center: if result.found {
                Some(Point::new(result.x, result.y))
            } else {
                None
            },
            region: result.region,
            error: None,
        }
    }

    fn summary(&self) -> String {
        let region = self
            .region
            .map(|r| format!(" match={:.3},{:.3},{:.3},{:.3}", r.x, r.y, r.w, r.h))
            .unwrap_or_default();
        let error = self
            .error
            .as_ref()
            .map(|e| format!(" error={e}"))
            .unwrap_or_default();
        format!(
            "{}.{} found={} score={:.3}{}{}",
            self.probe.screen, self.probe.key, self.found, self.score, region, error
        )
    }
}

#[derive(Debug, Default)]
struct ProbeSnapshot {
    found_keys: Vec<&'static str>,
}

impl ProbeSnapshot {
    fn from_results(results: &[TemplateProbeResult]) -> Self {
        Self {
            found_keys: results
                .iter()
                .filter(|result| result.found)
                .map(|result| result.probe.key)
                .collect(),
        }
    }

    #[cfg(test)]
    fn from_keys(keys: &[&'static str]) -> Self {
        Self {
            found_keys: keys.to_vec(),
        }
    }

    fn found(&self, key: &str) -> bool {
        self.found_keys.iter().any(|found_key| *found_key == key)
    }
}

pub(crate) fn server_supported(server: Server) -> bool {
    matches!(server, Server::Jp)
}

#[cfg(test)]
mod tests;

mod recognition;
use recognition::*;

pub(crate) use recognition::parse_selected_count;
