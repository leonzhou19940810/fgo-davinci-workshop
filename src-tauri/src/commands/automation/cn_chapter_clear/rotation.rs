//! Free-quest rotation belongs to the chapter journal, never to a maintenance task.
use super::*;
use crate::commands::automation::cn_bond_rotation::{
    self as rotation,
    game::{RotationCheck, RotationScope},
    RotationPhase, RotationRecord,
};
use crate::commands::projects::{follow_rotation, follow_seats};
use crate::models::{BondRotationSettings, Project, ProjectSlot};
use crate::runner::BondLevelUpObservation;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RotationSummary {
    enabled: bool,
    mode: String,
    target_bond_level: Option<u32>,
    rotations: u32,
    advice: BTreeMap<String, String>,
    pub(crate) blocked: Option<String>,
    #[serde(default)]
    needs_verification: bool,
    can_continue_without_rotation: bool,
}

#[derive(Clone, Serialize, Deserialize)]
enum BlockTarget {
    Team,
    Slot(String),
    Servant(String),
    Transient,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Block {
    message: String,
    targets: Vec<BlockTarget>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChapterRotationState {
    // The runtime project's bond_rotation is the saved settings snapshot.
    pub(super) runtime_project: Project,
    base_slots: Vec<ProjectSlot>,
    protected: BTreeSet<String>,
    record: Option<RotationRecord>,
    due_slots: BTreeSet<String>,
    pub(super) full_scan: bool,
    #[serde(default)]
    pub(super) return_from_team: bool,
    accepted_slots: BTreeSet<String>,
    accepted_bond_servants: BTreeSet<String>,
    suspended: bool,
    rotations: u32,
    rotation_advice: BTreeMap<String, String>,
    blocked: Option<Block>,
    pub(super) completion_note: Option<String>,
    /// Swaps (before, after) the saved team may not hold yet. Until they are
    /// settled, a saved team with or without them is not an edit by the player.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unfollowed: Vec<(Project, Project)>,
}

impl ChapterRotationState {
    pub(super) fn load_project(app: &crate::ProfileApp, project: Project) -> Result<Self, String> {
        let protected = if project.bond_rotation.as_ref().is_some_and(|s| s.enabled) {
            rotation::protected_slots(app, &project)?
        } else {
            BTreeSet::new()
        };
        Self::new(project, protected)
    }

    pub(super) fn new(project: Project, protected: BTreeSet<String>) -> Result<Self, String> {
        if let Some(settings) = project.bond_rotation.as_ref().filter(|s| s.enabled) {
            rotation::validate_settings(&project, settings, &protected)?;
        }
        Ok(Self {
            base_slots: project.slots.clone(),
            runtime_project: project,
            protected,
            record: None,
            due_slots: Default::default(),
            full_scan: true,
            return_from_team: false,
            accepted_slots: Default::default(),
            accepted_bond_servants: Default::default(),
            suspended: false,
            rotations: 0,
            rotation_advice: Default::default(),
            blocked: None,
            completion_note: None,
            unfollowed: Vec::new(),
        })
    }

    fn settings(&self) -> Option<&BondRotationSettings> {
        self.runtime_project
            .bond_rotation
            .as_ref()
            .filter(|s| s.enabled && !self.suspended)
    }

    pub(super) fn unverified(&self) -> bool {
        self.record
            .as_ref()
            .is_some_and(|r| r.phase != RotationPhase::Planned)
    }

    pub(super) fn blocked(&self) -> Option<&str> {
        self.blocked.as_ref().map(|b| b.message.as_str())
    }

    pub(super) fn summary(&self, stage: ChapterClearStage) -> RotationSummary {
        let settings = self.settings();
        RotationSummary {
            enabled: settings.is_some(),
            mode: if settings.is_some_and(|s| s.auto_fill) {
                "autofill"
            } else {
                "listed"
            }
            .into(),
            target_bond_level: settings.and_then(|s| s.target_bond_level),
            rotations: self.rotations,
            advice: self.rotation_advice.clone(),
            blocked: self.blocked().map(str::to_owned),
            needs_verification: self.unverified(),
            can_continue_without_rotation: matches!(
                stage,
                ChapterClearStage::Paused | ChapterClearStage::Interrupted
            ) && self.blocked.is_some()
                && !self.unverified(),
        }
    }

    fn same_base(&self, project: &Project) -> bool {
        self.runtime_project.id == project.id
            && (0..=self.unfollowed.len())
                .any(|settled| Self::same_seats(&self.base_after(settled), project))
    }

    /// The seats this workflow expects once the first swaps reached the team.
    fn base_after(&self, settled: usize) -> Vec<ProjectSlot> {
        let mut base = self.runtime_project.clone();
        base.slots.clone_from(&self.base_slots);
        for (before, after) in &self.unfollowed[..settled] {
            follow_seats(&mut base, before, after);
        }
        base.slots
    }

    /// The saved team was given every swap it accepts.
    pub(super) fn followed(&mut self) {
        self.base_slots = self.base_after(self.unfollowed.len());
        self.unfollowed.clear();
    }

    fn follow(&mut self, app: &crate::ProfileApp) -> Result<(), String> {
        for (before, after) in &self.unfollowed {
            follow_rotation(app, before, after)?;
        }
        self.followed();
        Ok(())
    }

    /// Whether anything was waiting and has reached the saved team now.
    pub(super) fn settle(&mut self, app: &crate::ProfileApp) -> bool {
        if self.unfollowed.is_empty() {
            return false;
        }
        self.follow(app)
            .inspect_err(|error| {
                eprintln!("[rotation] 推图换人结果未写回保存的编队，稍后再试：{error}");
            })
            .is_ok()
    }

    fn same_seats(base: &[ProjectSlot], project: &Project) -> bool {
        base.len() == project.slots.len()
            && base
                .iter()
                .zip(&project.slots)
                .all(|(base, saved)| {
                    // Support CE preferences live on the support row. Changing
                    // them does not edit the owned formation or move the support.
                    if base.kind == "support" && saved.kind == "support" {
                        base.id == saved.id
                    } else {
                        serde_json::json!(base) == serde_json::json!(saved)
                    }
                })
    }

    // Returns whether the saved formation replaced the runtime formation.
    pub(super) fn refresh(
        &mut self,
        mut latest: Self,
        reset_rotation_scan: bool,
    ) -> Result<bool, String> {
        if !self.same_base(&latest.runtime_project) {
            if self.unverified() {
                return Err("上次换人结果待核对，请先用原队伍核对后再改队或切换队伍".into());
            }
            latest.rotations = self.rotations;
            latest.return_from_team = self.return_from_team;
            *self = latest;
            return Ok(true);
        }
        if !reset_rotation_scan {
            self.accept()?;
        }
        let rules_changed = self.runtime_project.bond_rotation
            != latest.runtime_project.bond_rotation
            || self.protected != latest.protected;
        if !self.unverified() && rules_changed {
            self.record = None;
        }
        for (slot, runtime) in latest
            .runtime_project
            .slots
            .iter_mut()
            .zip(&self.runtime_project.slots)
        {
            if slot.kind == "servant" {
                slot.clone_from(runtime);
            }
        }
        self.base_slots = latest.base_slots;
        self.runtime_project = latest.runtime_project;
        self.protected = latest.protected;
        self.blocked = None;
        self.full_scan |= reset_rotation_scan || rules_changed;
        Ok(false)
    }

    pub(super) fn accept(&mut self) -> Result<(), String> {
        if self.unverified() {
            return Err("上次换人结果待核对，请先重新核对并继续".into());
        }
        for target in self
            .blocked
            .take()
            .ok_or("当前没有待处理的满绊或换人提示")?
            .targets
        {
            match target {
                BlockTarget::Slot(id) => {
                    self.due_slots.remove(&id);
                    self.accepted_slots.insert(id);
                }
                BlockTarget::Servant(name) => {
                    self.accepted_bond_servants.insert(name);
                }
                BlockTarget::Team => self.suspended = true,
                BlockTarget::Transient => {}
            }
        }
        self.record = None;
        Ok(())
    }

    pub(super) fn check(&self) -> Option<RotationCheck> {
        if self.record.is_none()
            && (self.settings().is_none() || (!self.full_scan && self.due_slots.is_empty()))
        {
            return None;
        }
        Some(RotationCheck {
            record: self.record.clone(),
            scope: if self.full_scan {
                RotationScope::All
            } else {
                RotationScope::Slots(self.due_slots.clone())
            },
            excluded: self.accepted_slots.clone(),
            retired: Default::default(),
        })
    }

    fn observed_slot(&self, name: &str) -> Option<usize> {
        let project = &self.runtime_project;
        let ids: Vec<_> = project
            .slots
            .iter()
            .filter(|s| s.kind == "servant")
            .filter_map(|s| s.servant_id)
            .chain(project.support_servant_id)
            .collect();
        let id = crate::commands::catalog::resolve_cn_servant_identity_name(name, &ids).ok()?;
        project
            .slots
            .iter()
            .position(|s| s.kind == "servant" && s.servant_id == Some(id))
            .or_else(|| {
                project
                    .slots
                    .iter()
                    .position(|s| s.kind == "support" && project.support_servant_id == Some(id))
            })
    }

    // Called only after the live quest card or chapter confirms progress.
    fn after_progress(&mut self, observations: Vec<BondLevelUpObservation>, finished: bool) {
        let mut messages = Vec::new();
        let mut targets = Vec::new();
        for observation in observations {
            let name = observation.servant_name.as_deref().unwrap_or("未识别从者");
            let level = observation.level;
            let stop = observation.pause_on_level_up || level.is_some_and(|n| n >= 10);
            let due = self
                .settings()
                .is_some_and(|s| level.is_some_and(|n| rotation::observation_due(s, n)));
            if !stop && !due {
                continue;
            }
            let label = format!(
                "「{name}」牵绊升{}",
                level.map_or_else(|| "级".into(), |n| format!("至 Lv.{n}"))
            );
            if finished {
                messages.push(label);
                continue;
            }
            if observation
                .servant_name
                .as_ref()
                .is_some_and(|n| self.accepted_bond_servants.contains(n))
            {
                continue;
            }
            let slot = observation
                .servant_name
                .as_deref()
                .and_then(|n| self.observed_slot(n));
            if slot.is_some_and(|i| {
                self.accepted_slots
                    .contains(&self.runtime_project.slots[i].id)
            }) {
                continue;
            }
            if let Some(settings) = self.settings() {
                if let Some(i) = slot {
                    let id = self.runtime_project.slots[i].id.clone();
                    let eligible = rotation::can_rotate_slot(
                        &self.runtime_project,
                        i,
                        settings,
                        &self.protected,
                    );
                    if eligible && due {
                        self.due_slots.insert(id);
                        continue;
                    }
                    if stop {
                        let reason = if eligible {
                            "已开启升级即停"
                        } else {
                            "锁定槽位未启用自动换人"
                        };
                        messages.push(format!("{label}（{reason}，本场首通已计入）"));
                        targets.push(BlockTarget::Slot(id));
                    }
                    continue;
                }
                if due && (observation.servant_name.is_none() || !stop) {
                    self.full_scan = true;
                    continue;
                }
            }
            if stop {
                messages.push(format!("{label}（本场首通已计入）"));
                targets.push(
                    observation
                        .servant_name
                        .map_or(BlockTarget::Transient, BlockTarget::Servant),
                );
            }
        }
        if messages.is_empty() {
            return;
        }
        let mut message = messages.join("，");
        if finished {
            self.completion_note = Some(message);
        } else {
            message.push_str("。可喂梦火、在编队页开启满绊换人或改队后点「重新核对并继续」，也可点「不换人继续」忽略本次提示");
            self.blocked = Some(Block { message, targets });
        }
    }

    pub(super) fn stage(
        &mut self,
        record: &RotationRecord,
        latest: impl FnOnce() -> Result<Project, String>,
        protected: impl FnOnce(&Project) -> Result<BTreeSet<String>, String>,
        autofill: impl FnOnce(&Project, &BondRotationSettings) -> Result<bool, String>,
    ) -> Result<(), String> {
        let project = &self.runtime_project;
        if record.phase == RotationPhase::Selecting {
            if !self.record.as_ref().is_some_and(|planned| {
                planned.phase == RotationPhase::Planned
                    && planned.plan == record.plan
                    && planned.before_signatures == record.before_signatures
            }) {
                return Err("待执行的轮换回执已变化，请重新核对".into());
            }
            let saved = latest()?;
            if !self.same_base(&saved) {
                return Err("已保存队伍发生变化，未选择候补，请重新核对".into());
            }
            let mut config = RunConfig::from_project(project);
            config.auto_dreamfire = None;
            rotation::validate_planned_replacement(
                project,
                &record.plan,
                &config,
                &saved,
                &protected(project)?,
                |settings| autofill(project, settings),
            )?;
        }
        self.record = Some(record.clone());
        self.return_from_team = true;
        Ok(())
    }

    pub(super) fn block(&mut self, message: String, slot: Option<String>) {
        self.return_from_team = true;
        self.blocked = Some(Block {
            message,
            targets: vec![slot.map_or(BlockTarget::Team, BlockTarget::Slot)],
        });
    }

    pub(super) fn commit(&mut self, project: Project, count: u32) -> Result<(), String> {
        if count == 0 {
            if self
                .record
                .as_ref()
                .is_some_and(|r| r.phase == RotationPhase::Verified)
            {
                return Err("换人结果待核对".into());
            }
            // The adapter saw the old party on the confirmation page.
            self.record = None;
            self.full_scan = false;
            self.due_slots.clear();
        } else {
            let receipt = self
                .record
                .as_ref()
                .filter(|r| r.phase == RotationPhase::Verified)
                .ok_or("缺少已核对的换人回执")?;
            let id = &receipt.plan.slot_id;
            if let Some(advice) = &receipt.plan.equipment_advice {
                self.rotation_advice.insert(id.clone(), advice.clone());
            } else {
                self.rotation_advice.remove(id);
            }
            self.due_slots.remove(id);
            self.rotations = self.rotations.saturating_add(count);
            let before = std::mem::replace(&mut self.runtime_project, project);
            self.unfollowed.push((before, self.runtime_project.clone()));
            self.record = None;
        }
        self.return_from_team = false;
        Ok(())
    }
}

impl Saved {
    pub(super) fn sync_project_config(
        &mut self,
        app: &crate::ProfileApp,
        reset_rotation_scan: bool,
    ) -> Result<(), String> {
        if !matches!(
            self.workflow.mode,
            ChapterClearMode::Free | ChapterClearMode::FreeQueue
        ) {
            return Ok(());
        }
        if let Some(state) = &mut self.bond_rotation {
            state.settle(app);
        }
        let project = read_projects(app)?
            .into_iter()
            .find(|p| p.id == self.workflow.project_id)
            .ok_or("请先配置并保存队伍")?;
        if project.advanced_mode {
            return Err("请为自由关卡首通选择普通队伍".into());
        }
        self.sync_rotation_state(
            ChapterRotationState::load_project(app, project)?,
            reset_rotation_scan,
        )
    }

    pub(super) fn sync_rotation_state(
        &mut self,
        latest: ChapterRotationState,
        reset_rotation_scan: bool,
    ) -> Result<(), String> {
        let mut config = RunConfig::from_project(&latest.runtime_project);
        if let Some(state) = &mut self.bond_rotation {
            if state.refresh(latest, reset_rotation_scan)? {
                self.skip_team_verification = false;
            }
            super::super::cn_battle_maintenance::apply_formation(
                &mut config,
                &state.runtime_project,
            );
        } else {
            // Legacy journals (bond_rotation == None) lack full per-slot owned
            // CE snapshots on RunConfig, so the first migration must re-verify.
            self.skip_team_verification = false;
            self.bond_rotation = Some(latest);
        }
        // Another team, or an edited one, never widens what this run may eat.
        if self.allows_apples() {
            config.ap_recovery_items = std::mem::take(&mut self.config.ap_recovery_items);
            config.ap_recovery_limits = self.config.ap_recovery_limits;
        }
        self.config = config;
        Ok(())
    }

    pub(super) fn rotation_blocked(&self) -> Option<&str> {
        self.bond_rotation.as_ref()?.blocked()
    }

    pub(super) fn after_verified_progress(&mut self) -> bool {
        let observations = std::mem::take(&mut self.pending_bond_observations);
        if observations.is_empty() {
            return false;
        }
        if let Some(state) = &mut self.bond_rotation {
            state.after_progress(
                observations,
                self.workflow.quests.iter().all(|q| q.status.done()),
            );
        }
        if let Some(reason) = self.rotation_blocked().map(str::to_owned) {
            // A claimed row stays completed even when the queue needs user input.
            self.workflow.stage = ChapterClearStage::Paused;
            self.workflow.message = reason;
            sync_workflow_flags(self);
            return true;
        }
        false
    }
}

#[derive(Clone)]
pub(crate) struct ChapterRotationOwner {
    pub(super) workflow_id: String,
    pub(super) generation: u64,
    pub(super) attempt_id: String,
    pub(crate) scan_before_start: bool,
}

impl ChapterRotationOwner {
    pub(super) fn current<'a>(&self, control: &'a Control) -> Result<&'a Saved, String> {
        control
            .current
            .as_ref()
            .filter(|s| {
                control.working
                    && control.generation == self.generation
                    && !control.cancel.load(Ordering::Acquire)
                    && s.workflow.id == self.workflow_id
                    && s.attempt_id.as_ref() == Some(&self.attempt_id)
                    && s.workflow.stage == ChapterClearStage::Battling
            })
            .ok_or_else(|| "章节清理已停止或被替换".into())
    }

    // The attempt ID is bound at launch, including for in-battle resumes.
    pub(crate) fn record_bond_observation(
        &self,
        app: &crate::ProfileApp,
        observation: &BondLevelUpObservation,
    ) -> Result<(), String> {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut control = store.0.lock_or_recover();
        self.record_observation_at(&mut control, &path(app), observation)
    }

    pub(super) fn record_observation_at(
        &self,
        control: &mut Control,
        file: &std::path::Path,
        observation: &BondLevelUpObservation,
    ) -> Result<(), String> {
        let current = self.current(control)?;
        if current.pending_bond_observations.contains(observation) {
            return Ok(());
        }
        let mut saved = current.clone();
        saved.pending_bond_observations.push(observation.clone());
        write_json_atomic(file, &Some(&saved), "章节首通流程")?;
        control.current = Some(saved);
        Ok(())
    }

    pub(crate) fn project(&self, app: &crate::ProfileApp) -> Result<Project, String> {
        let store = app.state::<ChapterClearWorkflowStore>();
        let state = store.0.lock_or_recover();
        Ok(self
            .current(&state)?
            .bond_rotation
            .as_ref()
            .ok_or("章节队伍已变化")?
            .runtime_project
            .clone())
    }

    pub(crate) fn check(&self, app: &crate::ProfileApp) -> Result<Option<RotationCheck>, String> {
        let store = app.state::<ChapterClearWorkflowStore>();
        let state = store.0.lock_or_recover();
        Ok(self
            .current(&state)?
            .bond_rotation
            .as_ref()
            .ok_or("章节队伍已变化")?
            .check())
    }

    fn update(
        &self,
        app: &crate::ProfileApp,
        f: impl FnOnce(&mut ChapterRotationState) -> Result<(), String>,
    ) -> Result<(), String> {
        let store = app.state::<ChapterClearWorkflowStore>();
        let mut state = store.0.lock_or_recover();
        let mut saved = self.current(&state)?.clone();
        f(saved.bond_rotation.as_mut().ok_or("章节队伍已变化")?)?;
        sync_workflow_flags(&mut saved);
        write_json_atomic(&path(app), &Some(&saved), "章节首通流程")?;
        let view = saved.workflow.clone();
        state.current = Some(saved);
        drop(state);
        let _ = app.emit("cn-chapter-clear-workflow", view);
        Ok(())
    }

    pub(crate) fn persist(
        &self,
        app: &crate::ProfileApp,
        record: &RotationRecord,
    ) -> Result<(), String> {
        self.update(app, |s| {
            let id = s.runtime_project.id.clone();
            s.stage(
                record,
                || {
                    read_projects(app)?
                        .into_iter()
                        .find(|p| p.id == id)
                        .ok_or("所选队伍已不存在".into())
                },
                |p| rotation::protected_slots(app, p),
                |p, settings| {
                    let mut choices = crate::commands::projects::autofill::rotation_choices(
                        app,
                        p,
                        record.plan.slot_index as usize,
                        settings,
                    )?;
                    Ok(std::iter::from_fn(|| choices.next())
                        .any(|(id, _)| id == record.plan.new_servant_id))
                },
            )
        })
    }

    pub(crate) fn commit(
        &self,
        app: &crate::ProfileApp,
        project: Project,
        count: u32,
    ) -> Result<(), String> {
        self.update(app, |s| s.commit(project, count))?;
        // The workflow goes on with its own copy. What did not reach the saved
        // team stays on record and is tried again when the workflow resumes.
        if let Err(error) = self.follow(app) {
            eprintln!("[rotation] 推图换人结果未写回保存的编队，稍后再试：{error}");
        }
        Ok(())
    }

    fn follow(&self, app: &crate::ProfileApp) -> Result<(), String> {
        let unsettled = {
            let store = app.state::<ChapterClearWorkflowStore>();
            let state = store.0.lock_or_recover();
            self.current(&state)?.bond_rotation.clone()
        };
        let Some(mut state) = unsettled.filter(|s| !s.unfollowed.is_empty()) else {
            return Ok(());
        };
        state.follow(app)?;
        self.update(app, |s| {
            s.followed();
            Ok(())
        })
    }

    pub(crate) fn block(
        &self,
        app: &crate::ProfileApp,
        message: String,
        slot: Option<String>,
    ) -> Result<(), String> {
        self.update(app, |s| {
            s.block(message, slot);
            Ok(())
        })
    }
}
