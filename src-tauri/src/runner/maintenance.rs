//! Everything a battle asks of the workflow that sent it: restocking, changing
//! seats, a full inventory, going back in, dreamfire and story apples. No other
//! runner file calls a workflow. Ordinary tasks retain their existing path.
use crate::screen::ConfirmFailure;
use super::*;
use crate::commands::automation::{
    cn_battle_maintenance as maintenance, cn_bond_rotation as rotation, cn_bond_workflow,
    cn_chapter_clear, cn_storm_pod_shop as shop,
};

pub(crate) use crate::commands::automation::cn_battle_maintenance::BondHandling;
pub(crate) use crate::commands::automation::cn_bond_workflow::BondRoute;
pub(crate) use crate::commands::automation::cn_chapter_clear::ChapterRotationOwner;
use crate::models::Project;
use rotation::game::RotationCheck;

/// Why this run ends here and the workflow has to act before the next battle.
#[derive(Clone, Copy)]
pub(super) enum Handover {
    Restock,
    Rotation,
    InventoryFull,
    /// The chosen support is gone and the game went back to the terminal.
    Reentry,
}

/// Submit one story apple within what the chapter workflow allows.
pub(super) fn reserve_story_apple(
    app: &crate::ProfileApp,
    run_cancel: &Arc<AtomicBool>,
    item: ApRecoveryItem,
    submit: impl FnOnce() -> Result<(), ConfirmFailure>,
) -> Result<(), ConfirmFailure> {
    cn_chapter_clear::reserve_story_apple(app, run_cancel, item, submit)
}

enum RotationOwner {
    Maintenance(String),
    ChapterClear(ChapterRotationOwner),
}

impl RotationOwner {
    fn project(&self, app: &crate::ProfileApp) -> Result<Project, String> {
        match self {
            Self::Maintenance(id) => maintenance::runtime_project(app, id),
            Self::ChapterClear(owner) => owner.project(app),
        }
    }

    fn check(&self, app: &crate::ProfileApp) -> Result<Option<RotationCheck>, String> {
        match self {
            Self::Maintenance(id) => maintenance::rotation_check(app, id).map(Some),
            Self::ChapterClear(owner) => owner.check(app),
        }
    }

    fn persist(
        &self,
        app: &crate::ProfileApp,
        record: &rotation::RotationRecord,
    ) -> Result<(), String> {
        match self {
            Self::Maintenance(id) => maintenance::persist_rotation(app, id, record),
            Self::ChapterClear(owner) => owner.persist(app, record),
        }
    }

    fn commit(
        &self,
        app: &crate::ProfileApp,
        project: Project,
        count: u32,
        config: &mut RunConfig,
    ) -> Result<(), String> {
        match self {
            Self::Maintenance(id) => {
                config.auto_dreamfire = maintenance::commit_rotation(app, id, project, count)?
            }
            Self::ChapterClear(owner) => owner.commit(app, project, count)?,
        }
        Ok(())
    }
}

pub(super) fn defer_support_ocr_release(
    server: Server,
    stop_after_current: bool,
    restock_enabled: bool,
    team_confirm_pods: u32,
) -> bool {
    server == Server::Cn && !stop_after_current && restock_enabled && team_confirm_pods > 0
}

pub(super) fn needs_bond_name(
    server: Server,
    config: &RunConfig,
    read: &BondLevelUpReadResult,
) -> bool {
    server == Server::Cn
        && (config.maintenance_id.is_some() || (config.chapter_clear && !config.story_clear))
        && read
            .servant_name_matched
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
        && read.bond_level_after.is_some_and(|level| {
            (config.chapter_clear && (level >= 5 || config.stop_on_bond_level_up))
                || config
                .bond_rotation
                .as_ref()
                .is_some_and(|s| rotation::observation_due(s, level))
                || ((10..=15).contains(&level)
                    && config
                        .auto_dreamfire
                        .as_ref()
                        .is_some_and(|p| p.enabled && !p.whitelist_servant_ids.is_empty()))
        })
}

impl Runner {
    /// Keep the support-search OCR worker warm across `SupportSelect -> TeamConfirm`
    /// when `TeamConfirm` immediately needs OCR to read storm pod stock.
    pub(crate) fn should_defer_support_ocr_release(&self) -> bool {
        defer_support_ocr_release(
            self.server,
            self.should_stop_after_current(),
            self.config
                .storm_pod_restock
                .as_ref()
                .is_some_and(|s| s.enabled),
            maintenance::checkpoint_pods(&self.config, self.bond_route.as_ref(), false),
        )
    }

    pub(crate) fn require_maintenance_start_page(
        &mut self,
        required: bool,
        refill_dialog: bool,
    ) {
        self.maintenance_require_start_page = required;
        self.maintenance_refill_dialog = refill_dialog;
    }
    pub(super) fn maintenance_accept_resume_screen(&mut self, screen: Screen) -> bool {
        if !self.maintenance_require_start_page || screen == Screen::Unknown {
            return true;
        }
        if matches!(screen, Screen::SupportSelect | Screen::TeamConfirm) {
            self.maintenance_require_start_page = false;
            return true;
        }
        // The way back to the bound quest just opened this dialog. One found on a
        // manual retry may belong to any quest, so a stored route is no proof.
        if screen == Screen::APRecovery
            && self.maintenance_refill_dialog
            && self.config.may_refill_ap()
        {
            return true;
        }
        self.fail_action(
            "BattleMaintenance",
            "恢复原任务",
            "当前不是助战或队伍确认页；请返回原关队伍确认后继续，避免重复计入已结算场次".into(),
        );
        false
    }

    /// Saves what is done and what is left, before the run ends. A replay without
    /// an app has no workflow to tell.
    pub(super) fn hand_over(&self, why: Handover) -> Result<(), String> {
        let Some(app) = self.io.app() else { return Ok(()) };
        let request = match why {
            Handover::Restock => maintenance::request_restock,
            Handover::Rotation => maintenance::request_rotation,
            Handover::InventoryFull => maintenance::request_inventory_enhance,
            Handover::Reentry => maintenance::request_reentry,
        };
        request(
            app,
            &self.config,
            self.completed_mission_runs,
            &self.ap_recovery_usage,
        )
    }

    /// Leaves a dreamfire ticket for the servant at the cap. `authorized` is the one
    /// the player listed for automatic dreamfire.
    pub(super) fn hand_over_full_bond(
        &self,
        read: &BondLevelUpReadResult,
        completed: u32,
        authorized: Option<u32>,
    ) -> Result<(), String> {
        let Some(app) = self.io.app() else { return Ok(()) };
        let route = self.bond_route.clone();
        let (config, usage) = (&self.config, &self.ap_recovery_usage);
        match authorized {
            Some(id) => cn_bond_workflow::capture_auto_bond_stop(
                app, config, completed, read, route, usage, id,
            ),
            None => {
                cn_bond_workflow::capture_bond_stop(app, config, completed, read, route, usage)
            }
        }
    }

    pub(crate) fn maintenance_checkpoint(&mut self) -> AutomationResult<()> {
        let Some(app) = self.io.app() else { return Ok(()); };
        maintenance::checkpoint(
            app,
            &self.config,
            self.completed_mission_runs,
            &self.ap_recovery_usage,
        )
        .map_err(crate::automation_error::AutomationError::from)
    }

    pub(super) fn maintenance_bond_handling(
        &self,
        read: &BondLevelUpReadResult,
    ) -> Result<BondHandling, String> {
        if self.config.chapter_clear {
            return Ok(BondHandling::Ordinary);
        }
        let Some(id) = self
            .config
            .maintenance_id
            .as_deref()
            .filter(|_| self.server == Server::Cn)
        else {
            return Ok(BondHandling::Ordinary);
        };
        if !self.config.handles_post_battle_bond() {
            return Ok(BondHandling::Ordinary);
        }
        let Some(level) = read.bond_level_after else {
            return Ok(BondHandling::Ordinary);
        };
        let Some(name) = read
            .servant_name_matched
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        else {
            if (10..=15).contains(&level)
                && self
                    .config
                    .auto_dreamfire
                    .as_ref()
                    .is_some_and(|p| p.enabled && !p.whitelist_servant_ids.is_empty())
            {
                return Err("未能核对满绊从者，已暂停自动梦火".into());
            }
            return Ok(if needs_bond_name(self.server, &self.config, read) {
                BondHandling::RecheckTeam
            } else {
                BondHandling::Ordinary
            });
        };
        maintenance::bond_handling(
            self.app(),
            id,
            name,
            level,
            self.may_repeat_after(self.completed_mission_runs.saturating_add(1)),
        )
    }

    pub(super) fn maintenance_rotate_before_start(&mut self) -> AutomationResult<bool> {
        if self.maintenance_team_checked || self.server != Server::Cn {
            return Ok(true);
        }
        let owner = if self.config.chapter_clear {
            let Some(owner) = self
                .chapter_rotation
                .as_ref()
                .filter(|o| o.scan_before_start)
            else {
                return Ok(true);
            };
            RotationOwner::ChapterClear(owner.clone())
        } else {
            let Some(id) = self
                .config
                .maintenance_id
                .as_ref()
                .filter(|_| self.config.rotates_bond_slots())
            else {
                return Ok(true);
            };
            RotationOwner::Maintenance(id.clone())
        };
        let mut current_slot = None;
        let app = self.app().clone();
        let cancel = self.cancel.clone();
        let stop_after_current = self.stop_after_current.clone();
        let result = (|| -> Result<(), String> {
            let mut project = owner.project(&app)?;
            let mut inspected = std::collections::BTreeSet::new();
            // One adapter call replaces at most one owned slot. Save its overlay
            // before examining the next, so a restart cannot forget earlier changes.
            // A seat can change twice, for 15 bond and then for the ordinary
            // target. The last look finds nothing left to do.
            for _ in 0..=2 * project.slots.len().max(6) {
                current_slot = None;
                let Some(mut scan) = owner.check(&app)? else {
                    return Ok(());
                };
                scan.excluded.extend(inspected.iter().cloned());
                let check = || {
                    if cancel.load(Ordering::Relaxed) || stop_after_current.load(Ordering::Relaxed)
                    {
                        Err("操作已停止".into())
                    } else {
                        Ok(())
                    }
                };
                check()?;
                let host = self.io.desktop().ok_or("图像识别尚未就绪")?;
                let outcome = rotation::game::rotate_on_team_confirm(
                    &app,
                    &project,
                    &self.config,
                    host.cv.as_mut().ok_or("图像识别尚未就绪")?,
                    &host.adb,
                    &check,
                    &scan,
                    &mut current_slot,
                    &mut |record| owner.persist(&app, record),
                )?;
                let count = outcome.replacements.len() as u32;
                for plan in &outcome.replacements {
                    if scan.record.is_none() {
                        // The adapter examined every eligible seat up to
                        // this one. A recovered receipt only proves itself.
                        let before = project.slots.iter().take(plan.slot_index as usize);
                        inspected.extend(before.map(|s| s.id.clone()));
                    }
                    // A 15-bond successor may already be past the ordinary
                    // target. Then this seat still has to be looked at.
                    let target = self
                        .config
                        .bond_rotation
                        .as_ref()
                        .filter(|s| s.enabled)
                        .and_then(|s| s.target_bond_level);
                    if self.config.chapter_clear || !plan.candidate_bond.needs_rotation(target)? {
                        inspected.insert(plan.slot_id.clone());
                    }
                }
                project = outcome.project;
                owner.commit(&app, project.clone(), count, &mut self.config)?;
                maintenance::apply_formation(&mut self.config, &project);
                self.team_check_targets = build_team_check_targets(
                    &project,
                    self.assets_dir.as_deref(),
                    self.ce_assets_dir.as_deref(),
                    self.server,
                )?;
                if count == 0 {
                    return Ok(());
                }
            }
            Err("候补轮换尚未稳定，请核对队伍后重试".into())
        })();
        if let Err(error) = result {
            if let RotationOwner::ChapterClear(owner) = owner {
                if !self.is_cancelled() && !self.should_stop_after_current() {
                    owner
                        .block(&app, error.clone(), current_slot)
                        .map_err(crate::automation_error::AutomationError::from)?;
                }
            }
            self.fail_action("TeamConfirm", "核对羁绊候补轮换", error);
            return Ok(false);
        }
        self.maintenance_team_checked = true;
        Ok(true)
    }

    /// Repeat and a manual start can enter battle without TeamConfirm. The
    /// formation is then the one last sent out, so fight on and check the bench
    /// after this battle. Only an unproven replacement must not be fought with.
    pub(super) fn accept_battle_without_team_check(&mut self) -> AutomationResult<bool> {
        if let (Some(app), Some(id)) = (self.io.app(), self.config.maintenance_id.as_deref()) {
            if maintenance::replacement_unproven(app, id)? {
                return Ok(false);
            }
        }
        // Only this battle is waived. A later TeamConfirm still checks the bench.
        self.battle.team_check_waived = true;
        // Without a bound quest there is no route back to TeamConfirm.
        self.maintenance_rotation_due |= self.bond_route.is_some();
        self.emit(
            "BattleMaintenance",
            if self.bond_route.is_some() {
                "本场直接进入战斗，未经过编队确认；沿用当前队伍，结算后返回编队核对候补"
            } else {
                "本场直接进入战斗，未经过编队确认；沿用当前队伍，未选关无法返回编队核对候补"
            },
        );
        Ok(true)
    }

    /// Repeat-support selection can bypass TeamConfirm. A full-bond observation
    /// therefore leaves the result and re-enters the bound quest normally.
    pub(super) fn maintenance_return_for_rotation(&mut self) -> AutomationResult<()> {
        if self.is_cancelled() || self.should_stop_after_current() {
            return Ok(());
        }
        if let Err(error) = self.hand_over(Handover::Rotation) {
            self.fail_action("BattleMaintenance", "返回编队核对候补", error);
            return Ok(());
        }
        if !self.tap_until_screen_changes(
            "BattleResultContinue",
            Screen::BattleResultContinue,
            BATTLE_RESULT_CONTINUE_STOP,
            BATTLE_RESULT_TAP_INTERVAL,
            BATTLE_RESULT_TAP_TIMEOUT,
        )? {
            if !self.input_interrupted() {
                self.fail_action(
                    "BattleMaintenance",
                    "退出结算",
                    "未能关闭结算，未开始候补轮换".into(),
                );
            }
            return Ok(());
        }
        self.emit(
            "BattleMaintenance",
            "已结算本场，返回同关编队确认，核对羁绊与候补",
        );
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(())
    }

    /// Returns true when this runner segment has ended for a replenishment.
    pub(super) fn maintenance_restock_if_needed(&mut self, repeat: bool) -> AutomationResult<bool> {
        let restock_enabled = self
            .config
            .storm_pod_restock
            .as_ref()
            .is_some_and(|s| s.enabled);
        if self.server != Server::Cn || !restock_enabled {
            return Ok(false);
        }
        let cost = maintenance::checkpoint_pods(&self.config, self.bond_route.as_ref(), repeat);
        if self.is_cancelled() || self.should_stop_after_current() || cost == 0 {
            if !repeat {
                self.release_support_ocr()?;
            }
            return Ok(false);
        }
        let started = self.clock.now();
        loop {
            if self.is_cancelled() {
                if !repeat {
                    self.release_support_ocr()?;
                }
                return Ok(true);
            }
            let expected = if repeat {
                Screen::BattleResultContinue
            } else {
                Screen::TeamConfirm
            };
            let screen = self.sidecar().detect(None)?;
            if screen != expected {
                if !repeat {
                    self.release_support_ocr()?;
                }
                if screen == Screen::APRecovery {
                    self.guard_ap_prompt();
                    return Ok(true);
                }
                self.fail_action(
                    "BattleMaintenance",
                    "读取风暴罐数量",
                    "游戏页面已变化，未进行补购".into(),
                );
                return Ok(true);
            }
            let owned = shop::read_storm_count(self.sidecar(), None, repeat)
                .map_err(crate::automation_error::AutomationError::from)?;
            if owned.is_some() {
                self.record_visible_pod();
            }
            match shop::stock_decision(owned, cost) {
                shop::StockDecision::Ready => {
                    if !repeat {
                        self.release_support_ocr()?;
                    }
                    if let Some(owned) = owned {
                        self.emit(
                            "BattleMaintenance",
                            &format!("风暴罐持有 {owned}/9，继续当前任务"),
                        );
                    }
                    return Ok(false);
                }
                shop::StockDecision::Restock => {
                    if !repeat {
                        self.release_support_ocr()?;
                    }
                    break;
                }
                shop::StockDecision::Insufficient => {
                    if !repeat {
                        self.release_support_ocr()?;
                    }
                    self.fail_action(
                        "BattleMaintenance",
                        "核对风暴罐库存",
                        format!("风暴罐尚有库存，但不足本场所需 {cost} 个；仅在库存为零时自动补购，请核对配置"),
                    );
                    return Ok(true);
                }
                shop::StockDecision::ReadAgain => {}
            }
            if self.clock.elapsed(started) > Duration::from_secs(10) {
                if !repeat {
                    self.release_support_ocr()?;
                }
                self.fail_action(
                    "BattleMaintenance",
                    "读取风暴罐数量",
                    "未能核对风暴罐持有数量，未将未知数量当作零购买".into(),
                );
                return Ok(true);
            }
            self.clock.sleep(Duration::from_millis(250));
        }
        if let Err(error) = self.hand_over(Handover::Restock) {
            self.fail_action("BattleMaintenance", "保存补购任务", error);
            return Ok(true);
        }
        if repeat
            && !self.tap_until_screen_changes(
                "BattleResultContinue",
                Screen::BattleResultContinue,
                BATTLE_RESULT_CONTINUE_STOP,
                BATTLE_RESULT_TAP_INTERVAL,
                BATTLE_RESULT_TAP_TIMEOUT,
            )?
        {
            if !self.input_interrupted() {
                self.fail_action(
                    "BattleMaintenance",
                    "退出结算后补给",
                    "未能关闭结算页面，未前往商店".into(),
                );
            }
            return Ok(true);
        }
        self.emit(
            "BattleMaintenance",
            "风暴罐已用尽（0/9），暂停当前连战并按本次预算补购",
        );
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_ocr_release_is_deferred_only_when_cn_team_confirm_checks_storm_pods() {
        assert!(defer_support_ocr_release(Server::Cn, false, true, 1));
        assert!(!defer_support_ocr_release(Server::Jp, false, true, 1));
        assert!(!defer_support_ocr_release(Server::Cn, true, true, 1));
        assert!(!defer_support_ocr_release(Server::Cn, false, false, 1));
        assert!(!defer_support_ocr_release(Server::Cn, false, true, 0));
    }
}
