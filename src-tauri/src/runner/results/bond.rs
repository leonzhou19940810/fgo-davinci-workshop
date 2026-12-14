//! Bond result stop policy, readings and screenshots.

use super::*;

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
        let detected_label = match self.sidecar().detect_label_full(None).recoverable()? {
            Ok((label, _score)) => label,
            Err(err) => {
                self.emit_warn(
                    "BattleResultBond",
                    &format!("牵绊结算页面识别失败，继续结算流程: {err}"),
                );
                Screen::BattleResultBond.to_string()
            }
        };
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
            let read = match self
                .sidecar()
                .read_bond_level_up(None, false)
                .recoverable()?
            {
                Ok(result) if result.ok => Some(result),
                Ok(result) => {
                    let reason = result.reason.unwrap_or_else(|| "未知原因".into());
                    self.emit_warn(
                        "BattleResultBond",
                        &format!("牵绊等级读取失败，继续结算流程: {reason}"),
                    );
                    None
                }
                Err(err) => {
                    self.emit_warn(
                        "BattleResultBond",
                        &format!("牵绊等级读取失败，继续结算流程: {err}"),
                    );
                    None
                }
            };
            use crate::commands::automation::cn_battle_maintenance::BondHandling;
            let handling = read.as_ref().map_or(Ok(BondHandling::Ordinary), |r| {
                self.maintenance_bond_handling(r)
            });
            let handled_by_rotation = matches!(handling, Ok(BondHandling::Rotate));
            if let (Some(read), Ok(BondHandling::Dreamfire(id))) = (&read, &handling) {
                self.completed_mission_runs = self.completed_mission_runs.saturating_add(1);
                self.emit_run_progress();
                if self.is_cancelled() || self.should_stop_after_current() {
                    self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                    return Ok(());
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
                return Ok(());
            }
            if let Err(error) = handling {
                self.completed_mission_runs = self.completed_mission_runs.saturating_add(1);
                self.emit_run_progress();
                self.fail_action("BattleResultBond", "核对满绊从者", error);
                return Ok(());
            }
            self.maintenance_rotation_due |= handled_by_rotation;
            match bond_result_stop_action(
                is_level_up_overlay,
                read.as_ref(),
                self.config.stop_on_bond_level_up && !handled_by_rotation,
                self.config.stop_on_bond_max_level && !handled_by_rotation,
            ) {
                BondResultStopAction::StopOnLevelUp => {
                    let level = read
                        .as_ref()
                        .and_then(|result| result.bond_level_after)
                        .map(|level| format!("至 {level}"))
                        .unwrap_or_default();
                    self.emit(
                        "BattleResultBond",
                        &format!("检测到牵绊等级提升{level}，自动停止"),
                    );
                    self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                    return Ok(());
                }
                BondResultStopAction::StopOnMaxLevel => {
                    let level = read
                        .as_ref()
                        .and_then(|result| result.bond_level_after)
                        .unwrap_or(10);
                    let name = read
                        .as_ref()
                        .and_then(|r| r.servant_name_matched.as_deref())
                        .unwrap_or("从者");
                    let next = if level < 15 && self.server == Server::Cn {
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
                        if let Some(read) = read.as_ref() {
                            if let Err(error) =
                                crate::commands::automation::cn_bond_workflow::capture_bond_stop(
                                    self.app(),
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
                    if self.config.maintenance_id.is_some() {
                        self.completed_mission_runs = self.completed_mission_runs.saturating_add(1);
                        self.emit_run_progress();
                    }
                    self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                    return Ok(());
                }
                BondResultStopAction::Continue => {}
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

        self.tap_until_screen_label_changes(
            "BattleResultBond",
            &detected_label,
            BATTLE_RESULT_BOND_NEXT,
            BATTLE_RESULT_TAP_INTERVAL,
            BATTLE_RESULT_TAP_TIMEOUT,
        )?;
        Ok(())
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
