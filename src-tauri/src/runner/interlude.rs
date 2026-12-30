use super::*;
use crate::screen::{InterludeIdentity, InterludeRow, InterludeRowKind, InterludeRows};

const SCROLL_UPPER: Point = Point::new(0.77, 0.31);
const SCROLL_LOWER: Point = Point::new(0.77, 0.78);
const MAP_ROWS_LOAD_POLLS: u32 = 3;
const LIST_RETURN_RETRY_POLLS: u32 = 4;
const QUEST_ENTRY_RETRY_INTERVAL: Duration = Duration::from_secs(1);
const BATCH_START_GUIDANCE: &str = "请从幕间物语总列表启动批量执行";

#[derive(Debug, Clone, Copy)]
enum InterludePhase {
    Starting,
    CurrentBattle {
        battle_seen: bool,
        result_seen: bool,
    },
    List,
    OpeningMap,
    LoadingMapRows,
    Map,
    Quest,
    ReturningToList,
}

#[derive(Debug, PartialEq, Eq)]
enum BattleTakeoverAction {
    Continue,
    Finish,
    GuideToList,
}

#[derive(Debug, PartialEq, Eq)]
enum MapReturnAction {
    Wait,
    RetryReturn,
    ContinueQuest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnlockSample {
    Candidate,
    Confirmed,
    Unrecognized,
}

impl UnlockSample {
    fn from_matches(notice: bool, button: bool) -> Option<Self> {
        match (notice, button) {
            (true, true) => Some(Self::Confirmed),
            (false, false) => None,
            _ => Some(Self::Candidate),
        }
    }

    fn save(self, app_data: &Path, frame: &Path) -> std::io::Result<PathBuf> {
        let name = match self {
            Self::Candidate => "candidate",
            Self::Confirmed => "confirmed",
            Self::Unrecognized => "unrecognized",
        };
        let dir = app_data.join("debug/interlude/cn-unlock-notices");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{name}-{}.png", uuid::Uuid::new_v4()));
        std::fs::copy(frame, &path)?;
        Ok(path)
    }
}

#[derive(Default)]
struct UnlockSamples {
    candidate_recorded: bool,
    confirmed_recorded: bool,
}

impl UnlockSamples {
    fn should_save(&mut self, sample: UnlockSample) -> bool {
        match sample {
            UnlockSample::Candidate => !std::mem::replace(&mut self.candidate_recorded, true),
            UnlockSample::Confirmed => !std::mem::replace(&mut self.confirmed_recorded, true),
            UnlockSample::Unrecognized => true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct QuestEntryRetry {
    screen: Screen,
    due_at: Instant,
}

#[derive(Debug, Clone, Copy)]
struct Attempt {
    before: u8,
    entry_retry: Option<QuestEntryRetry>,
    start_confirmed: bool,
    story_seen: bool,
    battle_seen: bool,
    result_seen: bool,
    quest_cleared: bool,
}

pub(crate) struct InterludeRuntime {
    config: InterludeWorkflowConfig,
    phase: InterludePhase,
    active: Option<InterludeIdentity>,
    attempt: Option<Attempt>,
    skipped: Vec<InterludeIdentity>,
    seek_top: bool,
    scanned_from_top: bool,
    empty_map_checked: bool,
    last_row: Option<InterludeRow>,
    waited: u32,
    waiting_since: Option<Instant>,
    scroll_page: Vec<(InterludeIdentity, i32)>,
    unchanged_swipes: u32,
    skip_confirm_sent: bool,
    skip_confirm_waits: u32,
    skip_confirm_attempts: u32,
    story_skip_stalls: u32,
    story_choice_taps: u32,
    ap_recovery_before: Option<BattleRunApRecoveryUsage>,
    unlock_samples: UnlockSamples,
}

fn requires_manual_formation(rows: &[crate::screen::OcrFragment]) -> bool {
    let text: String = rows
        .iter()
        .filter(|f| f.ocr_confidence >= 0.85)
        .flat_map(|f| f.text.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    [
        "编成限制",
        "编成条件",
        "编队限制",
        "出击限制",
        "編成制限",
        "編成条件",
        "出撃制限",
    ]
    .iter()
    .any(|s| text.contains(s))
        && [
            "未满足",
            "不满足",
            "未达成",
            "不符合",
            "无法出击",
            "请调整",
            "満たしていません",
            "満たしていない",
            "出撃できません",
            "編成してください",
        ]
        .iter()
        .any(|s| text.contains(s))
}

impl Runner {
    pub(crate) fn handle_interlude_screen(&mut self, screen: Screen) -> AutomationResult<bool> {
        let Some(mut runtime) = self.interlude.take() else {
            return Ok(false);
        };
        let result = self.route_interlude_screen(&mut runtime, screen);
        self.interlude = Some(runtime);
        result
    }

    fn route_interlude_screen(
        &mut self,
        runtime: &mut InterludeRuntime,
        screen: Screen,
    ) -> AutomationResult<bool> {
        if matches!(runtime.phase, InterludePhase::Starting)
            && !matches!(screen, Screen::InterludeList | Screen::InterludeMap)
        {
            if screen == Screen::Unknown {
                return Ok(false);
            }
            if screen == Screen::Attack && matches!(runtime.config, InterludeWorkflowConfig::All) {
                // Discard manual card picks and let the normal Battle route read the wave HUD.
                if self.sidecar().detect(None)? == Screen::Attack {
                    let _ = self.tap_at("Attack", ATTACK_SCREEN_RETURN);
                }
                self.wait_for_interlude(runtime, "Attack", "返回战斗画面以接续当前场次");
                return Ok(true);
            }
            if !runtime.start_at(screen) {
                self.fail_action(
                    "InterludeList",
                    "启动幕间物语",
                    runtime.start_guidance().into(),
                );
                return Ok(true);
            }
            self.emit(
                &screen.to_string(),
                &format!("仅接手当前战斗，结算后停止。{BATCH_START_GUIDANCE}"),
            );
        }
        let before_battle = match runtime.phase {
            InterludePhase::Quest => runtime.attempt.as_ref().is_some_and(|a| !a.battle_seen),
            InterludePhase::CurrentBattle {
                battle_seen,
                result_seen,
            } => !battle_seen && !result_seen,
            _ => false,
        };
        if before_battle && matches!(screen, Screen::Unknown | Screen::TeamConfirm) {
            if let Ok(result) = self
                .sidecar()
                .ocr_region(
                    None,
                    NormRect {
                        x: 0.14,
                        y: 0.08,
                        w: 0.72,
                        h: 0.72,
                    },
                )
                .recoverable()?
            {
                if requires_manual_formation(&result.fragments) {
                    self.fail_action(
                        "TeamConfirm",
                        "幕间物语编成限制",
                        "队伍不满足出击条件，请手动调整编成后继续".into(),
                    );
                    return Ok(true);
                }
            }
        }
        if let Some(action) = runtime.observe_battle_takeover(screen) {
            match action {
                BattleTakeoverAction::Continue => return Ok(false),
                BattleTakeoverAction::Finish => self.finish_current_interlude_battle(screen),
                BattleTakeoverAction::GuideToList => self.fail_action(
                    &screen.to_string(),
                    "接手当前战斗",
                    BATCH_START_GUIDANCE.into(),
                ),
            }
            return Ok(true);
        }
        if !matches!(screen, Screen::InterludeStory | Screen::Unknown) {
            runtime.skip_confirm_sent = false;
            runtime.skip_confirm_waits = 0;
            runtime.skip_confirm_attempts = 0;
            runtime.story_skip_stalls = 0;
            runtime.story_choice_taps = 0;
        }
        if let Some(attempt) = runtime.attempt.as_mut() {
            attempt.observe_entry_screen(screen);
        }
        match screen {
            Screen::InterludeList | Screen::InterludeMap => {
                self.handle_interlude_page(runtime, screen)?;
                Ok(true)
            }
            Screen::InterludeStory if runtime.attempt.is_some() => {
                self.handle_interlude_story(runtime)?;
                Ok(true)
            }
            Screen::InterludeCompletion if runtime.attempt.is_some() => {
                self.handle_interlude_completion(runtime)?;
                Ok(true)
            }
            Screen::Unknown => Ok(false),
            _ if matches!(runtime.phase, InterludePhase::Quest) => {
                let Some(attempt) = runtime.attempt.as_mut() else {
                    return Ok(false);
                };
                attempt.battle_seen |= matches!(screen, Screen::Battle | Screen::Attack);
                attempt.result_seen |= is_battle_result_screen(screen);
                if screen == Screen::APRecovery {
                    runtime
                        .ap_recovery_before
                        .get_or_insert_with(|| self.ap_recovery_usage.clone());
                }
                runtime.waited = 0;
                Ok(false)
            }
            _ => {
                self.fail_action(
                    "InterludeList",
                    "识别幕间物语",
                    "无法从当前画面继续幕间任务".into(),
                );
                Ok(true)
            }
        }
    }

    pub(super) fn finish_interlude_takeover_after_settlement(&mut self) {
        if self
            .interlude
            .as_ref()
            .is_some_and(|runtime| matches!(runtime.phase, InterludePhase::CurrentBattle { .. }))
        {
            self.finish_current_interlude_battle(Screen::BattleResultContinue);
        }
    }
}

#[cfg(test)]
mod tests;

mod state;
use state::*;
mod device;
pub(crate) use device::interlude_start_dialog_open;
mod navigation;
mod settlement;
pub(crate) use settlement::InterludeSettlementStep;
