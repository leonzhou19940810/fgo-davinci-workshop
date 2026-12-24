//! Loot processing, CE drop policy and screenshots.

use super::*;

pub(crate) fn five_star_ce_drop_target_count(value: u32) -> u32 {
    value.max(1)
}

pub(crate) fn five_star_ce_drop_stop_action(
    current_total: u32,
    new_drops: u32,
    target_count: u32,
) -> (u32, FiveStarCeDropStopAction) {
    let next_total = current_total.saturating_add(new_drops);
    let action = if next_total >= five_star_ce_drop_target_count(target_count) {
        FiveStarCeDropStopAction::Stop
    } else {
        FiveStarCeDropStopAction::Continue
    };
    (next_total, action)
}

pub(crate) fn five_star_ce_drop_regions() -> Vec<NormRect> {
    let mut regions = Vec::with_capacity(FIVE_STAR_CE_GRID_COLS * FIVE_STAR_CE_GRID_ROWS_TO_CHECK);
    let mut col_x = [0.0; FIVE_STAR_CE_GRID_COLS];
    col_x[0] = FIVE_STAR_CE_GRID_X0;
    for col in 1..FIVE_STAR_CE_GRID_COLS {
        col_x[col] = col_x[col - 1] + FIVE_STAR_CE_CELL_W + FIVE_STAR_CE_GRID_X_GAPS[col - 1];
    }

    for row in 0..FIVE_STAR_CE_GRID_ROWS_TO_CHECK {
        let cell_y =
            FIVE_STAR_CE_GRID_Y0 + row as f64 * (FIVE_STAR_CE_CELL_H + FIVE_STAR_CE_GRID_Y_GAP);
        for cell_x in col_x {
            let x = cell_x + FIVE_STAR_CE_CELL_W * FIVE_STAR_CE_SEARCH_IN_CELL.x;
            let y = cell_y + FIVE_STAR_CE_CELL_H * FIVE_STAR_CE_SEARCH_IN_CELL.y;
            let w = FIVE_STAR_CE_CELL_W * FIVE_STAR_CE_SEARCH_IN_CELL.w;
            let h = FIVE_STAR_CE_CELL_H * FIVE_STAR_CE_SEARCH_IN_CELL.h;
            regions.push(NormRect {
                x: x / FIVE_STAR_CE_REFERENCE_W,
                y: y / FIVE_STAR_CE_REFERENCE_H,
                w: w / FIVE_STAR_CE_REFERENCE_W,
                h: h / FIVE_STAR_CE_REFERENCE_H,
            });
        }
    }
    regions
}

pub(crate) fn five_star_ce_template_size(screen_w: u32, screen_h: u32) -> (u32, u32) {
    let width_scale = screen_w as f64 / FIVE_STAR_CE_REFERENCE_W;
    let height_scale = screen_h as f64 / FIVE_STAR_CE_REFERENCE_H;
    (
        ((FIVE_STAR_CE_TEMPLATE_REFERENCE_SIZE.0 as f64 * width_scale).round() as u32).max(1),
        ((FIVE_STAR_CE_TEMPLATE_REFERENCE_SIZE.1 as f64 * height_scale).round() as u32).max(1),
    )
}

pub(crate) fn battle_result_loot_screenshot_dir(app: &crate::ProfileApp) -> PathBuf {
    battle_result_loot_screenshot_dir_in_root(&profile_data_dir(app))
}

pub(crate) fn battle_result_loot_screenshot_dir_in_root(root: &Path) -> PathBuf {
    root.join("debug").join("loot-screenshots")
}

pub(crate) fn battle_result_loot_screenshot_filename(
    timestamp: std::time::SystemTime,
    completed_mission_runs: u32,
) -> String {
    let millis = timestamp
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    format!("loot-{millis:013}-run{:04}.jpg", completed_mission_runs + 1,)
}

impl Runner {
    pub(crate) fn handle_battle_result_loot(&mut self) -> AutomationResult<()> {
        if !self.battle_result_loot_handled {
            self.battle_result_loot_handled = true;

            if self.config.auto_capture_battle_result_loot {
                match self.capture_battle_result_loot_screenshot().recoverable()? {
                    Ok(path) => self.emit(
                        "BattleResultLoot",
                        &format!("战利品截图已保存: {}", path.display()),
                    ),
                    Err(err) => self.emit_warn(
                        "BattleResultLoot",
                        &format!("战利品截图保存失败，继续结算流程: {err}"),
                    ),
                }
            }

            if self.config.stop_on_five_star_ce_drop {
                let target =
                    five_star_ce_drop_target_count(self.config.five_star_ce_drop_target_count);
                match self.count_visible_five_star_ce_drops().recoverable()? {
                    Ok(new_drops) => {
                        let (next_total, action) = five_star_ce_drop_stop_action(
                            self.five_star_ce_drop_count,
                            new_drops,
                            target,
                        );
                        self.five_star_ce_drop_count = next_total;
                        self.emit(
                            "BattleResultLoot",
                            &format!(
                                "本场检测到五星礼装掉落 {new_drops} 个，累计 {next_total}/{target}"
                            ),
                        );
                        if action == FiveStarCeDropStopAction::Stop {
                            self.emit(
                                "BattleResultLoot",
                                &format!("五星礼装掉落累计达到 {target} 个，自动停止"),
                            );
                            // As on the bond page, regular settlement never
                            // sees this win.
                            self.completed_mission_runs =
                                self.completed_mission_runs.saturating_add(1);
                            self.progress.lock_or_recover().stop_reason =
                                Some("五星礼装掉落已达到设定数量");
                            self.emit_run_progress();
                            self.transition_lifecycle(RunnerLifecycleEvent::Finished);
                            return Ok(());
                        }
                    }
                    Err(err) => {
                        self.emit_warn(
                            "BattleResultLoot",
                            &format!("五星礼装掉落检测失败，继续结算流程: {err}"),
                        );
                    }
                }
            }

            self.emit("BattleResultLoot", "掉落结算，前往下一画面");
        } else {
            self.emit("BattleResultLoot", "掉落结算页仍未切换，重试点击");
        }

        // BattleResultLootEvent is intentionally mapped to the same public
        // Screen as BattleResultLoot. Keep the raw label here so an event
        // rewards page counts as a real transition, while a missed tap on
        // the current page gets retried instead of leaving the runner idle.
        let Ok((detected_label, _)) = self.observations().label().recoverable()? else {
            return Ok(());
        };
        if !matches!(
            detected_label.as_str(),
            "BattleResultLoot" | "BattleResultLootEvent"
        ) {
            return Ok(());
        }
        self.tap_until_screen_label_changes(
            "BattleResultLoot",
            &detected_label,
            BATTLE_RESULT_LOOT_NEXT,
            BATTLE_RESULT_TAP_INTERVAL,
            BATTLE_RESULT_TAP_TIMEOUT,
        )?;
        Ok(())
    }

    pub(super) fn count_visible_five_star_ce_drops(&mut self) -> AutomationResult<u32> {
        let path = resolve_resource_image_path(self.app(), FIVE_STAR_CE_TEMPLATE_FILE_NAME)
            .ok_or_else(|| {
            format!("未找到五星礼装星级模板: {FIVE_STAR_CE_TEMPLATE_FILE_NAME}")
        })?;

        let template_size = five_star_ce_template_size(self.frame_w, self.frame_h);
        let mut count = 0;
        for region in five_star_ce_drop_regions() {
            let found = self
                .sidecar()
                .find_region_with_template_crop(
                    None,
                    &path,
                    region,
                    FULL_TEMPLATE_CROP,
                    Some(template_size),
                    FIVE_STAR_CE_THRESHOLD,
                )?
                .is_some();
            if found {
                count += 1;
            }
        }
        Ok(count)
    }

    pub(super) fn capture_battle_result_loot_screenshot(&mut self) -> AutomationResult<PathBuf> {
        let dir = battle_result_loot_screenshot_dir(self.app());
        std::fs::create_dir_all(&dir).context("创建战利品截图目录失败")?;
        let path = dir.join(battle_result_loot_screenshot_filename(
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
