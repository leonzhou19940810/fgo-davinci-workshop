use super::*;
use crate::commands::automation::cn_chapter::CardEntry;

pub(super) struct SimWorld {
    pub rig: Arc<Mutex<Rig>>,
    pub saved: Saved,
    pub faults: FaultInjector,
    pub last_error: Option<String>,
    pub coordinator: DeviceOperationCoordinator,
    pub navigation: Option<DeviceOperationLease>,
    pub delayed: Option<BattleOutcome>,
    pub stale_rejected: usize,
    pub probes: usize,
    pub workers: usize,
    pub store: CheckpointStore,
    pub pending: Option<AttemptSession>,
    pub selection_revision: u64,
    pub scenes: Vec<BattleScene>,
}

impl SimWorld {
    pub(super) fn new(faults: FaultInjector) -> Self {
        let coordinator = DeviceOperationCoordinator::default();
        let clock = Arc::new(VirtualClock::default());
        let epoch = clock.now();
        let rig = Rig {
            game: VirtualGame::new(epoch),
            oracle: IndependentOracle::new(faults.seed, epoch),
            coordinator: coordinator.clone(),
            clock,
            epoch,
        };
        let saved = new_free_queue_saved(
            party(),
            plans().to_vec(),
            Some("offline-device".into()),
            &HashSet::new(),
            false,
        )
        .expect("CN queue");
        Self {
            rig: Arc::new(Mutex::new(rig)),
            saved,
            faults,
            last_error: None,
            coordinator,
            navigation: None,
            delayed: None,
            stale_rejected: 0,
            probes: 0,
            workers: 0,
            store: CheckpointStore::Memory(Default::default()),
            pending: None,
            selection_revision: 1,
            scenes: scene(),
        }
    }

    pub(super) async fn execute(&mut self) {
        // Mirror the worker boundary. No progress is assigned here.
        if let Err(error) = drive(self).await {
            self.last_error = Some(error.clone());
            let mut saved = self.saved.clone();
            pause(&mut saved, error);
            self.save(saved).expect("pause");
        }
        self.assert_idle();
        assert!(
            !self.saved.workflow.stage.active(),
            "worker escaped in active state"
        );
    }

    pub(super) fn assert_idle(&self) {
        assert!(self.navigation.is_none());
        self.coordinator.require_idle().expect("leaked lease");
    }

    pub(super) fn assert_complete(&self) {
        let w = &self.saved.workflow;
        let rig = self.rig.lock_or_recover();
        assert_eq!(
            w.stage,
            ChapterClearStage::Completed,
            "seed={} phase={} {:?} {} {:?}",
            self.faults.seed,
            rig.oracle.entered,
            rig.game.page,
            w.message,
            self.last_error
        );
        assert_eq!(w.battle_runs as usize, PHASES);
        assert_eq!(rig.oracle.won, PHASES);
        assert_eq!(w.completed_quests as usize, rig.game.progress.len());
        assert_eq!(rig.oracle.claimed.len(), rig.game.progress.len());
        assert!(rig.oracle.accepted.iter().all(|uses| *uses == [1; 4]));
        assert_eq!(rig.game.day, 1, "run must cross the 04:00 reset");
        assert_eq!(rig.game.spent, 0);
        assert_eq!(rig.game.page, Page::Map);
    }
}

impl Port for SimWorld {
    fn read(&self) -> Result<Saved, String> {
        self.rig.lock_or_recover().step();
        Ok(self.saved.clone())
    }
    fn save(&mut self, mut saved: Saved) -> Result<(), String> {
        if !saved.workflow.stage.active() {
            self.release_navigation();
        }
        refresh_counts(&mut saved.workflow);
        workflow::sync_workflow_flags(&mut saved);
        let mut rig = self.rig.lock_or_recover();
        rig.step();
        let Rig { game, oracle, .. } = &mut *rig;
        oracle.saved(&saved, game);
        self.saved = saved;
        Ok(())
    }
    fn record_claimed(&mut self, id: u32) {
        let mut rig = self.rig.lock_or_recover();
        rig.step();
        let Rig { game, oracle, .. } = &mut *rig;
        oracle.claim(id, game);
    }
    fn release_navigation(&mut self) {
        self.navigation = None;
        self.coordinator
            .require_idle()
            .expect("navigation lease leaked");
    }
    async fn in_battle(&mut self) -> Result<bool, String> {
        assert!(self.navigation.is_none());
        self.navigation = Some(self.coordinator.reserve(DeviceOperation::NavigateMenus)?);
        let mut rig = self.rig.lock_or_recover();
        let now = rig.step();
        let screen = super::super::super::runtime::diagnostic_screen(rig.game.classify(now))?;
        if screen == Some(Screen::Battle) {
            if let (Some(key), Some(anchor)) = (
                workflow::attempt_identity(&self.saved, self.selection_revision),
                battle_fingerprint(&rig.game.hud()),
            ) {
                self.store
                    .seal(&key, self.coordinator.game_generation(), &anchor)?;
            }
        }
        Ok(matches!(screen, Some(Screen::Battle | Screen::Attack)))
    }
    async fn confirm_resume(&mut self, saved: &Saved) -> Result<bool, String> {
        assert!(self.navigation.is_some());
        let mut rig = self.rig.lock_or_recover();
        rig.step();
        if rig.game.page != Page::Battle {
            return Ok(false);
        }
        let key = workflow::attempt_identity(saved, self.selection_revision).ok_or(UNPROVEN)?;
        let anchor = battle_fingerprint(&rig.game.hud()).ok_or(UNPROVEN)?;
        self.pending = Some(self.store.resume(
            &key,
            self.coordinator.game_generation(),
            &anchor,
        )?);
        Ok(true)
    }
    async fn probe(&mut self, id: u32, _settle: bool) -> Result<ChapterQuestObservation, NavError> {
        if self.navigation.is_none() {
            self.navigation = Some(self.coordinator.reserve(DeviceOperation::NavigateMenus)?);
        }
        self.probes += 1;
        let mut rig = self.rig.lock_or_recover();
        rig.step();
        if matches!(rig.game.page, Page::Battle | Page::Attack) {
            return Err(NavError::InBattle);
        }
        assert_eq!(rig.game.page, Page::Map, "queue took control before return");
        let mut obs = rig.game.observation(id);
        if obs.reward_claimed != Some(true) {
            let next = self.faults.events[rig.oracle.entered];
            match next.fault {
                Fault::UnknownQuest => {
                    obs.ap = None;
                    rig.oracle.observed_incidents += 1;
                }
                Fault::WrongQuest => {
                    obs.quest_id += 1;
                    rig.oracle.observed_incidents += 1;
                }
                _ => {}
            }
        }
        Ok(obs)
    }
    async fn enter(&mut self, id: u32, expected_ap: u32) -> Result<(ChapterQuestObservation, CardEntry), String> {
        assert!(self.navigation.is_some());
        let mut rig = self.rig.lock_or_recover();
        let now = rig.step();
        let event = self.faults.events[rig.oracle.entered];
        let obs = rig.game.observation(id);
        eligible(&obs, self.saved.workflow.allow_natural_ap)?;
        assert_eq!(obs.ap, Some(expected_ap));
        rig.oracle.enter(id, now);
        rig.game.enter(id, event, now);
        Ok((obs, CardEntry::Arrived))
    }
    async fn battle(
        &mut self,
        mut config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        self.assert_idle();
        let lease = self
            .coordinator
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))?;
        assert_eq!(config.max_mission_runs, Some(1));
        assert!(
            config.chapter_clear
                && !config.repeat_mission
                && !config.use_teapot
                && !config.use_storm_pod
                && config.ap_recovery_items.is_empty()
        );
        assert_eq!(self.saved.attempt_id.as_ref(), Some(&attempt));
        if let Some(stale) = self.delayed.take() {
            let before = serde_json::to_value(&self.saved).unwrap();
            assert!(!account_battle(&mut self.saved, &stale));
            assert_eq!(before, serde_json::to_value(&self.saved).unwrap());
            self.stale_rejected += 1;
        }
        config.verify_skill_activation =
            crate::commands::automation::battle::resolve_effective_verify_skill_activation(
                config.chapter_clear,
                &crate::commands::settings::RecognitionSettings {
                    verify_skill_activation: false,
                    ..Default::default()
                },
            );
        let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Starting, Some(1));
        let clock = {
            let mut rig = self.rig.lock_or_recover();
            rig.step();
            rig.game.cancel = run.cancel.clone();
            rig.game.attempt = attempt.clone();
            rig.clock.clone()
        };
        let key =
            workflow::attempt_identity(&self.saved, self.selection_revision).ok_or(UNPROVEN)?;
        let generation = self.coordinator.game_generation();
        let session = match self.pending.take() {
            Some(session) => {
                assert!(session.matches(&key));
                session
            }
            None => self.store.start(key, generation),
        };
        let mut worker = Runner::offline(
            config,
            self.scenes.clone(),
            &run,
            clock,
            Box::new(VirtualCamera(self.rig.clone())),
            Box::new(VirtualTouch(self.rig.clone())),
        );
        worker.attach_attempt(
            session,
            Some("offline-device"),
            self.selection_revision,
            generation,
        )?;
        self.workers += 1;
        worker.run();
        drop(lease);
        self.assert_idle();
        let outcome = BattleOutcome::from_run(&run, attempt);
        self.last_error = outcome.error_message.clone();
        let mut rig = self.rig.lock_or_recover();
        rig.step();
        if matches!(
            rig.game.event.fault,
            Fault::DelayedReceipt | Fault::MissingReceipt
        ) {
            self.delayed = Some(BattleOutcome::from_run(&run, outcome.attempt_id.clone()));
            rig.game.fault_fired = true;
        }
        if rig.game.fault_fired {
            rig.oracle.observed_incidents += 1;
        }
        if rig.game.event.fault == Fault::MissingReceipt {
            return Err("已离开结算页，回执通道中断".into());
        }
        Ok(outcome)
    }
}
