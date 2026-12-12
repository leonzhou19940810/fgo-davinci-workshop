use crate::sync_util::MutexExt;
use crate::adb::Adb;
use crate::automation_error::{AutomationResult, AutomationResultExt};
use crate::runner::LogLevel;
use crate::screen::{ElementMatch, NormRect, Point, SidecarClient};
use crate::touch::{self, TouchBackend};
use crate::Server;
use base64::Engine;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const EVENT_NAME: &str = "friend-point-summon-automation-status";
const SCREEN_NAME: &str = "FriendPointSummon";
const MAIN_ELEMENT: &str = "text_grand_summon_friends_point";
const CONFIRMATION_ELEMENT: &str = "dialog_grand_summon_friends_point_confirmation";
const CONTINUE_100_ELEMENT: &str = "button_grand_summon_friends_point_continue_100";
const SUMMON_SHELL_ELEMENT: &str = "screen_grand_summon";

const POLL_INTERVAL: Duration = Duration::from_millis(400);
const TAP_RETRY_INTERVAL: Duration = Duration::from_millis(1_200);
const SKIP_TAP_INTERVAL: Duration = Duration::from_millis(1_000);
const ANIMATION_TIMEOUT: Duration = Duration::from_secs(1_000);
const START_MAX_CHECKS: u8 = 10;
const REQUIRED_STABLE_MATCHES: u8 = 2;
const CONFIRMATION_MAX_CHECKS: u8 = 25;
const MAX_ACTION_TAPS: u8 = 3;
const RESULT_SETTLE_CHECKS: u8 = 20;

const SUMMON_100_BUTTON: Point = Point::new(0.6845, 0.7205);
const CONFIRM_BUTTON: Point = Point::new(0.661, 0.786);
const SKIP_ANIMATION_BUTTON: Point = Point::new(0.685, 0.095);

// Task-local identity only: never authorizes the confirmation button.
// Title + central banner distinguish pools; neither includes currency or dates.
const HOME_REGIONS: [NormRect; 2] = [
    NormRect {
        x: 0.39,
        y: 0.505,
        w: 0.23,
        h: 0.09,
    },
    NormRect {
        x: 0.40,
        y: 0.20,
        w: 0.25,
        h: 0.23,
    },
];
const HOME_THRESHOLD: f64 = 0.90;

pub(crate) struct HomeReference {
    frame: tempfile::NamedTempFile,
    size: (u32, u32),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum FriendPointSummonRunnerState {
    Idle,
    Starting,
    Running,
    Finished,
    Error { message: String },
}

impl FriendPointSummonRunnerState {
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
pub(crate) enum LifecycleEvent {
    WorkerStarted,
    StopRequested,
    Finished,
    Failed { message: String },
}

pub(crate) fn lifecycle_transition(
    state: FriendPointSummonRunnerState,
    event: LifecycleEvent,
) -> FriendPointSummonRunnerState {
    match (&state, event) {
        (FriendPointSummonRunnerState::Starting, LifecycleEvent::WorkerStarted) => {
            FriendPointSummonRunnerState::Running
        }
        (
            FriendPointSummonRunnerState::Starting | FriendPointSummonRunnerState::Running,
            LifecycleEvent::StopRequested,
        ) => FriendPointSummonRunnerState::Idle,
        (FriendPointSummonRunnerState::Running, LifecycleEvent::Finished) => {
            FriendPointSummonRunnerState::Finished
        }
        (_, LifecycleEvent::Failed { message }) => FriendPointSummonRunnerState::Error { message },
        _ => state,
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendPointSummonAutomationEvent {
    pub state: String,
    pub status: &'static str,
    pub current_screen: String,
    pub message: String,
    pub level: LogLevel,
    pub completed_batches: u32,
    pub summoned_count: u32,
}

pub struct FriendPointSummonRunnerHandle {
    home_reference: Arc<Mutex<Option<HomeReference>>>,
    pub state: Arc<Mutex<FriendPointSummonRunnerState>>,
    pub cancel: Arc<AtomicBool>,
}

impl FriendPointSummonRunnerHandle {
    /// Start a fresh generation only for an accepted manual start. Keeping
    /// the slot on the handle retains the frame after the worker exits.
    pub(crate) fn begin_manual_start(&mut self) -> Arc<Mutex<Option<HomeReference>>> {
        self.home_reference = Arc::new(Mutex::new(None));
        self.home_reference.clone()
    }

    pub fn new_idle() -> Self {
        Self {
            home_reference: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(FriendPointSummonRunnerState::Idle)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmationOrigin {
    Initial,
    Repeat,
}

#[derive(Debug)]
enum WorkflowState {
    VerifyStart {
        checks: u8,
        stable_matches: u8,
    },
    AwaitConfirmation {
        origin: ConfirmationOrigin,
        checks: u8,
        stable_matches: u8,
        action_taps: u8,
        shell_matches: u8,
        last_tap: Instant,
    },
    AwaitResult {
        started_at: Instant,
        last_skip_tap: Instant,
        last_decision_tap: Instant,
        decision_taps: u8,
        result_matches: u8,
        shell_matches: u8,
        batch_counted: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ObservedScreen {
    Confirmation,
    ResultContinue100,
    Main,
    SummonShell,
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ProbeSnapshot {
    confirmation: bool,
    result_continue_100: bool,
    main: bool,
    summon_shell: bool,
}

fn classify_snapshot(snapshot: ProbeSnapshot) -> ObservedScreen {
    if snapshot.confirmation {
        ObservedScreen::Confirmation
    } else if snapshot.result_continue_100 {
        ObservedScreen::ResultContinue100
    } else if snapshot.main {
        ObservedScreen::Main
    } else if snapshot.summon_shell {
        ObservedScreen::SummonShell
    } else {
        ObservedScreen::Unknown
    }
}

#[cfg(test)]
fn target_rect_center(x: f64, y: f64, w: f64, h: f64) -> Point {
    Point::new(x + w / 2.0, y + h / 2.0)
}

pub struct FriendPointSummonRunner {
    sidecar: Option<SidecarClient>,
    sidecar_cache: Option<Arc<Mutex<Option<SidecarClient>>>>,
    touch: Box<dyn TouchBackend>,
    app_handle: crate::ProfileApp,
    state: Arc<Mutex<FriendPointSummonRunnerState>>,
    cancel: Arc<AtomicBool>,
    screen_w: u32,
    screen_h: u32,
    completed_batches: u32,
    home_reference: Arc<Mutex<Option<HomeReference>>>,
}

impl FriendPointSummonRunner {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        adb: Adb,
        sidecar: SidecarClient,
        app_handle: crate::ProfileApp,
        state: Arc<Mutex<FriendPointSummonRunnerState>>,
        cancel: Arc<AtomicBool>,
        screen_size: (u32, u32),
        sidecar_cache: Option<Arc<Mutex<Option<SidecarClient>>>>,
        home_reference: Arc<Mutex<Option<HomeReference>>>,
    ) -> Self {
        let touch = touch::build(&adb, &sidecar, &app_handle, screen_size);
        Self {
            sidecar: Some(sidecar),
            sidecar_cache,
            touch,
            app_handle,
            state,
            cancel,
            screen_w: screen_size.0,
            screen_h: screen_size.1,
            completed_batches: 0,
            home_reference,
        }
    }

    pub fn run(mut self) {
        if let Err(message) = self.run_loop() {
            self.fail("CV", message.to_string());
        }
    }

    fn run_loop(&mut self) -> AutomationResult<()> {
        self.transition(LifecycleEvent::WorkerStarted);
        self.emit("", "友情点抽取自动化已启动");

        let mut workflow = WorkflowState::VerifyStart {
            checks: 0,
            stable_matches: 0,
        };

        loop {
            if self.cancel.load(Ordering::Relaxed) {
                self.transition(LifecycleEvent::StopRequested);
                self.emit("", "友情点抽取自动化已停止");
                return Ok(());
            }

            workflow = match workflow {
                WorkflowState::VerifyStart {
                    checks,
                    stable_matches,
                } => match self.handle_verify_start(checks, stable_matches)? {
                    Some(next) => next,
                    None => return Ok(()),
                },
                WorkflowState::AwaitConfirmation {
                    origin,
                    checks,
                    stable_matches,
                    action_taps,
                    shell_matches,
                    last_tap,
                } => match self.handle_await_confirmation(
                    origin,
                    checks,
                    stable_matches,
                    action_taps,
                    shell_matches,
                    last_tap,
                )? {
                    Some(next) => next,
                    None => return Ok(()),
                },
                WorkflowState::AwaitResult {
                    started_at,
                    last_skip_tap,
                    last_decision_tap,
                    decision_taps,
                    result_matches,
                    shell_matches,
                    batch_counted,
                } => match self.handle_await_result(
                    started_at,
                    last_skip_tap,
                    last_decision_tap,
                    decision_taps,
                    result_matches,
                    shell_matches,
                    batch_counted,
                )? {
                    Some(next) => next,
                    None => return Ok(()),
                },
            };

            thread::sleep(POLL_INTERVAL);
        }
    }

    fn complete_batch(&mut self) {
        self.completed_batches = self.completed_batches.saturating_add(1);
        self.emit(
            "FriendPointSummonResult",
            &format!(
                "完成第 {} 批友情点召唤，本次共召唤 {} 次",
                self.completed_batches,
                self.completed_batches.saturating_mul(100)
            ),
        );
    }

    fn finish(&self, reason: &str) {
        self.transition(LifecycleEvent::Finished);
        self.emit(
            "FriendPointSummonResult",
            &format!(
                "{reason}；本次完成 {} 批，共 {} 次召唤",
                self.completed_batches,
                self.completed_batches.saturating_mul(100)
            ),
        );
    }

    fn transition(&self, event: LifecycleEvent) {
        let mut state = self.state.lock_or_recover();
        *state = lifecycle_transition(state.clone(), event);
    }

    fn fail(&self, screen: &str, message: String) {
        self.transition(LifecycleEvent::Failed {
            message: message.clone(),
        });
        self.emit(screen, &message);
    }

    fn emit(&self, screen: &str, message: &str) {
        let (state, status) = {
            let state = self.state.lock_or_recover();
            (format!("{:?}", *state), state.status())
        };
        let _ = self.app_handle.emit(
            EVENT_NAME,
            FriendPointSummonAutomationEvent {
                state,
                status,
                current_screen: screen.into(),
                message: message.into(),
                level: LogLevel::Info,
                completed_batches: self.completed_batches,
                summoned_count: self.completed_batches.saturating_mul(100),
            },
        );
    }
}

impl Drop for FriendPointSummonRunner {
    fn drop(&mut self) {
        if let Some(sidecar) = self.sidecar.take() {
            sidecar.return_to_cache_arc(self.sidecar_cache.as_ref());
        }
    }
}

fn current_screen_name(screen: ObservedScreen) -> &'static str {
    match screen {
        ObservedScreen::Confirmation => "FriendPointSummonConfirmation",
        ObservedScreen::ResultContinue100 => "FriendPointSummonResult",
        ObservedScreen::Main => "FriendPointSummonMain",
        ObservedScreen::SummonShell => "GrandSummon",
        ObservedScreen::Unknown => "Unknown",
    }
}

pub(crate) fn server_supported(server: Server) -> bool {
    matches!(server, Server::Cn)
}

#[cfg(test)]
mod tests;

mod home;
use home::*;
mod device;
mod workflow;
