//! Bond result stop policy, readings and screenshots.

use super::*;
use crate::commands::automation::cn_battle_maintenance::BondHandling;
use crate::runner::maintenance::needs_bond_name;

#[cfg(test)]
#[path = "bond_tests.rs"]
mod tests;

enum BondStopPolicy {
    Ordinary { level_up: bool, max_level: bool },
    ChapterClear { pause_on_level_up: bool },
}

impl RunConfig {
    fn bond_stop_policy(&self) -> BondStopPolicy {
        if self.chapter_clear {
            BondStopPolicy::ChapterClear {
                pause_on_level_up: !self.story_clear && self.stop_on_bond_level_up,
            }
        } else {
            BondStopPolicy::Ordinary {
                level_up: self.stop_on_bond_level_up,
                max_level: self.stop_on_bond_max_level,
            }
        }
    }
}

pub(crate) fn bond_result_stop_action(
    is_level_up_overlay: bool,
    read: Option<&BondLevelUpReadResult>,
    stop_on_bond_level_up: bool,
    stop_on_bond_max_level: bool,
) -> BondResultStopAction {
    if !is_level_up_overlay {
        return BondResultStopAction::Continue;
    }
    if stop_on_bond_level_up {
        return BondResultStopAction::StopOnLevelUp;
    }
    if stop_on_bond_max_level
        && read
            .and_then(|result| result.bond_level_after)
            .is_some_and(|level| level >= 10)
    {
        return BondResultStopAction::StopOnMaxLevel;
    }
    BondResultStopAction::Continue
}

pub(crate) fn bond_level_up_screenshot_dir(app: &crate::ProfileApp) -> PathBuf {
    bond_level_up_screenshot_dir_in_root(&profile_data_dir(app))
}

pub(crate) fn bond_level_up_screenshot_dir_in_root(root: &Path) -> PathBuf {
    root.join("screenshots").join("bond-level-up")
}

pub(crate) fn bond_level_up_screenshot_filename(
    timestamp: std::time::SystemTime,
    completed_mission_runs: u32,
) -> String {
    let millis = timestamp
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    format!(
        "bond-level-up-{millis:013}-run{:04}.jpg",
        completed_mission_runs + 1
    )
}

impl Runner {
    pub(crate) fn handle_battle_result_bond(&mut self) -> AutomationResult<()> {
        let detected_label = match self.observations().label().recoverable()? {
            Ok((label, _score)) => label,
            Err(err) => {
                self.emit_warn(
                    "BattleResultBond",
                    &format!("牵绊结算页面识别失败，继续结算流程: {err}"),
                );
                Screen::BattleResultBond.to_string()
            }
        };
        if self.bound_cn_raid() && detected_label.parse::<Screen>() != Ok(Screen::BattleResultBond)
        {
            return Ok(());
        }
        let is_level_up_overlay = detected_label == BATTLE_RESULT_BOND_LEVEL_UP_LABEL;

        if is_level_up_overlay {
            if self.config.auto_capture_bond_level_up {
                match self.capture_bond_level_up_screenshot().recoverable()? {
                    Ok(path) => self.emit(
                        "BattleResultBond",
                        &format!("牵绊升级截图已保存: {}", path.display()),
                    ),
                    Err(err) => self.emit_warn(
                        "BattleResultBond",
                        &format!("牵绊升级截图保存失败，继续结算流程: {err}"),
                    ),
                }
            }

            // Always read and log the level. Previously this was only called
            // for the max-level stop setting, leaving ordinary level-up
            // overlays unobserved and unlogged.
            let read =
                self.read_bond_reward(|runner| runner.sidecar().read_bond_level_up(None, false))?;
            let handling = read.as_ref().map_or(Ok(BondHandling::Ordinary), |r| {
                self.maintenance_bond_handling(r)
            });
            if self.apply_bond_result(read.as_ref(), handling) {
                return Ok(());
            }
            if let Some(level) = read.and_then(|result| result.bond_level_after) {
                self.emit(
                    "BattleResultBond",
                    &format!("牵绊等级提升至 {level}，前往下一画面"),
                );
            } else {
                self.emit("BattleResultBond", "牵绊等级提升，前往下一画面");
            }
        } else {
            if !self.battle_result_bond_handled {
                self.battle_result_bond_handled = true;
                self.emit("BattleResultBond", "羁绊点数结算，前往下一画面");
            }
        }

        // Consecutive upgrades share a label. Return to detection after each
        // tap so the next servant is observed before dismissing their overlay.
        if self.config.chapter_clear && is_level_up_overlay {
            if !self.is_cancelled() && self.tap_at("BattleResultBond", BATTLE_RESULT_BOND_NEXT) {
                self.clock.sleep(BATTLE_RESULT_TAP_INTERVAL);
            }
            return Ok(());
        }
        self.tap_until_screen_label_changes(
            "BattleResultBond",
            &detected_label,
            BATTLE_RESULT_BOND_NEXT,
            BATTLE_RESULT_TAP_INTERVAL,
            BATTLE_RESULT_TAP_TIMEOUT,
        )?;
        Ok(())
    }

    fn read_bond_reward(
        &mut self,
        mut read: impl FnMut(&mut Self) -> crate::runner::io::Reading<BondLevelUpReadResult>,
    ) -> AutomationResult<Option<BondLevelUpReadResult>> {
        let first = match read(self).recoverable()? {
            Ok(result) if result.ok => result,
            other => {
                let reason = match other {
                    Ok(result) => result.reason.unwrap_or_else(|| "未知原因".into()),
                    Err(err) => err.to_string(),
                };
                self.emit_warn(
                    "BattleResultBond",
                    &format!("牵绊等级读取失败，继续结算流程: {reason}"),
                );
                return Ok(None);
            }
        };
        if needs_bond_name(self.server, &self.config, &first) {
            // The coin row is revealed after the level. Keep the original level
            // if another frame loses its anchor or shows a different upgrade.
            for _ in 0..2 {
                self.clock.sleep(BATTLE_RESULT_TAP_INTERVAL);
                if self.is_cancelled() {
                    break;
                }
                if let Ok(next) = read(self).recoverable()? {
                    if next.ok
                        && next.bond_level_after == first.bond_level_after
                        && next
                            .servant_name_matched
                            .as_deref()
                            .is_some_and(|s| !s.trim().is_empty())
                    {
                        return Ok(Some(next));
                    }
                }
            }
        }
        Ok(Some(first))
    }

    /// Returns true if the segment ended on this overlay.
    pub(in crate::runner) fn apply_bond_result(
        &mut self,
        read: Option<&BondLevelUpReadResult>,
        handling: Result<BondHandling, String>,
    ) -> bool {
        let (level_up, max_level) = match self.config.bond_stop_policy() {
            BondStopPolicy::ChapterClear { pause_on_level_up } => {
                let observation = BondLevelUpObservation {
                    servant_name: read
                        .and_then(|r| r.servant_name_matched.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                    level: read.and_then(|r| r.bond_level_after),
                    pause_on_level_up,
                };
                // Never dismiss a free-quest overlay before its attempt journal
                // is durable. A stale owner or a failed write leaves it visible.
                if let (false, Some(app)) = (self.config.story_clear, self.io.app()) {
                    let saved = self
                        .chapter_rotation
                        .as_ref()
                        .ok_or_else(|| "本场章节出击记录已失效".to_owned())
                        .and_then(|owner| owner.record_bond_observation(app, &observation));
                    if let Err(error) = saved {
                        self.fail_action("BattleResultBond", "保存本场牵绊升级记录", error);
                        return true;
                    }
                }
                let mut progress = self.progress.lock_or_recover();
                if !progress.bond_observations.contains(&observation) {
                    progress.bond_observations.push(observation);
                }
                return false;
            }
            BondStopPolicy::Ordinary {
                level_up,
                max_level,
            } => (level_up, max_level),
        };
        // Without a bound quest there is no way back to the formation, so the
        // bench cannot step in and the ordinary stop settings decide. A recorded
        // successor still has to be checked there, so that run pauses instead.
        let wants_bench = matches!(
            handling,
            Ok(BondHandling::Rotate | BondHandling::RecheckTeam)
        );
        let no_way_back = wants_bench && self.bond_route.is_none();
        let handled_by_rotation = match handling {
            Ok(BondHandling::Successor) => true,
            Ok(BondHandling::Rotate) => !no_way_back,
            _ => false,
        };
        if let (Some(read), Ok(BondHandling::Dreamfire(id))) = (read, &handling) {
            self.completed_mission_runs = self.completed_mission_runs.saturating_add(1);
            self.emit_run_progress();
            if self.is_cancelled() || self.should_stop_after_current() {
                self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                return true;
            }
            match crate::commands::automation::cn_bond_workflow::capture_auto_bond_stop(
                self.app(),
                &self.config,
                self.completed_mission_runs,
                read,
                self.bond_route.clone(),
                &self.ap_recovery_usage,
                *id,
            ) {
                Ok(()) => {
                    self.emit(
                        "BattleResultBond",
                        "已命中自动梦火白名单，结束本段战斗后核对预览",
                    );
                    self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                }
                Err(error) => self.fail_action("BattleResultBond", "保存自动梦火任务", error),
            }
            return true;
        }
        if let Err(error) = handling {
            self.completed_mission_runs = self.completed_mission_runs.saturating_add(1);
            self.emit_run_progress();
            self.fail_action("BattleResultBond", "核对满绊从者", error);
            return true;
        }
        // An unidentified upgrade never overrides either configured stop rule.
        let stop_reason = match bond_result_stop_action(
            true,
            read,
            level_up && !handled_by_rotation,
            max_level && !handled_by_rotation,
        ) {
            BondResultStopAction::StopOnLevelUp => {
                let level = read
                    .and_then(|result| result.bond_level_after)
                    .map(|level| format!("至 {level}"))
                    .unwrap_or_default();
                self.emit(
                    "BattleResultBond",
                    &format!("检测到牵绊等级提升{level}，自动停止"),
                );
                "从者羁绊等级提升"
            }
            BondResultStopAction::StopOnMaxLevel => {
                let level = read
                    .and_then(|result| result.bond_level_after)
                    .unwrap_or(10);
                let name = read
                    .and_then(|r| r.servant_name_matched.as_deref())
                    .unwrap_or("从者");
                let next = if no_way_back {
                    "这次没选关卡，不能自动换候补。请在「运行设置」选好关卡再开始"
                } else if level < 15 && self.server == Server::Cn {
                    "可从达·芬奇工房主页打开「梦火」，核对可开放的从者与所需道具"
                } else if level < 15 {
                    "请在游戏内核对羁绊上限，再决定是否使用梦火或换人"
                } else {
                    "可调整队伍后重新出击"
                };
                self.emit(
                    "BattleResultBond",
                    &format!("{name}牵绊升至 {level}，已停止连战。{next}"),
                );
                if self.server == Server::Cn && level < 15 {
                    if let (Some(read), Some(app)) = (read, self.io.app()) {
                        if let Err(error) =
                            crate::commands::automation::cn_bond_workflow::capture_bond_stop(
                                app,
                                &self.config,
                                self.completed_mission_runs.saturating_add(1),
                                read,
                                self.bond_route.clone(),
                                &self.ap_recovery_usage,
                            )
                        {
                            self.emit_warn(
                                "BattleResultBond",
                                &format!("梦火续刷记录未保存：{error}"),
                            );
                        }
                    }
                }
                if no_way_back {
                    "从者满绊，没选关卡不能自动换候补"
                } else {
                    "从者羁绊已达到停止等级"
                }
            }
            BondResultStopAction::Continue => {
                if !self.may_repeat_after(self.completed_mission_runs.saturating_add(1)) {
                    return false;
                }
                if no_way_back {
                    self.emit_warn(
                        "BattleResultBond",
                        "这次没选关卡，不能返回编队换候补，用当前队伍继续刷",
                    );
                } else {
                    let recheck = matches!(handling, Ok(BondHandling::RecheckTeam));
                    self.maintenance_rotation_due |= handled_by_rotation || recheck;
                    if recheck {
                        self.emit_warn(
                            "BattleResultBond",
                            "未读到升级从者姓名，结算后返回编队核对羁绊",
                        );
                    }
                }
                return false;
            }
        };
        self.progress.lock_or_recover().stop_reason = Some(stop_reason);

        // Both stop actions exit on the victory overlay before regular
        // settlement can record this win. Continue uses the regular path.
        self.completed_mission_runs = self.completed_mission_runs.saturating_add(1);
        self.emit_run_progress();
        // The runner publishes Finished on exit, including a simultaneous stop.
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        true
    }

    pub(super) fn capture_bond_level_up_screenshot(&mut self) -> AutomationResult<PathBuf> {
        let dir = bond_level_up_screenshot_dir(self.app());
        std::fs::create_dir_all(&dir).context("创建牵绊升级截图目录失败")?;
        let path = dir.join(bond_level_up_screenshot_filename(
            std::time::SystemTime::now(),
            self.completed_mission_runs,
        ));
        let jpeg = self
            .sidecar()
            .get_frame_jpeg(LOOT_SCREENSHOT_WAIT_SECONDS)
            .context("获取视频帧失败")?;
        std::fs::write(&path, jpeg).context("写入截图失败")?;
        Ok(path)
    }
}

#[test]
fn first_bond_stop_records_exactly_one_win_without_maintenance() {
    for (level, max_only) in [(6, false), (10, true)] {
        let project =
            crate::commands::projects::new_project("test".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.stop_on_bond_level_up = !max_only;
        config.stop_on_bond_max_level = max_only;
        assert!(config.maintenance_id.is_none());
        let (state, completed) = Runner::test_bond_settlement(
            config,
            None,
            level,
            |_| Ok(BondHandling::Ordinary),
            || panic!("a bond stop must not restart the battle"),
        );
        assert_eq!((state, completed), (RunnerState::Finished, 1));
    }
}
