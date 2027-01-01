use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Map,
    Battle,
    Attack,
    Loot,
    Returning,
    Reward,
}

pub(super) struct VirtualGame {
    pub page: Page,
    pub active: Option<u32>,
    pub progress: BTreeMap<u32, u32>,
    pub rewards: HashSet<u32>,
    pub winners: BTreeMap<String, u32>,
    pub spent: u32,
    pub event: Incident,
    pub cancel: Arc<AtomicBool>,
    pub dialog: bool,
    pub day: u32,
    pub event_ends_at_reset: bool,
    pub attempt: String,
    pub started: Instant,
    pub loaded: Instant,
    pub actions: [u8; 4],
    pub used: [Option<Instant>; 4],
    pub loot_taps: usize,
    pub phantom: bool,
    pub false_sample: bool,
    pub false_dialog: bool,
    pub selected: u8,
    pub fault_fired: bool,
    pub hud_visible: bool,
    pub turn: u32,
    pub replace_on_frame: bool,
    pub popup_on_miss_frame: bool,
}

impl VirtualGame {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            page: Page::Map,
            active: None,
            progress: plans()
                .iter()
                .flat_map(|p| &p.quests)
                .map(|q| (q.quest_id, initial_progress(q.quest_id)))
                .collect(),
            rewards: HashSet::new(),
            winners: BTreeMap::new(),
            spent: 0,
            event: Incident::default(),
            cancel: Default::default(),
            dialog: false,
            day: 0,
            event_ends_at_reset: false,
            attempt: String::new(),
            started: now,
            loaded: now,
            actions: [0; 4],
            used: [None; 4],
            loot_taps: 0,
            phantom: false,
            false_sample: false,
            false_dialog: false,
            selected: 0,
            fault_fired: false,
            hud_visible: true,
            turn: 1,
            replace_on_frame: false,
            popup_on_miss_frame: false,
        }
    }

    pub(super) fn observation(&self, id: u32) -> ChapterQuestObservation {
        let q = plans()
            .iter()
            .flat_map(|p| &p.quests)
            .find(|q| q.quest_id == id)
            .expect("unknown node");
        ChapterQuestObservation {
            quest_id: id,
            title: q.name.clone(),
            spot: q.spot.clone(),
            ap: Some(if self.day > 0 && self.event_ends_at_reset {
                21
            } else {
                0
            }),
            progress: Some(self.progress[&id]),
            total: q.phase_count,
            reward_claimed: Some(self.rewards.contains(&id)),
            first_clear_crystal: Some(true),
            evidence: format!("server-day={}", self.day),
        }
    }

    pub(super) fn enter(&mut self, id: u32, event: Incident, now: Instant) {
        assert_eq!(self.page, Page::Map);
        assert!(!self.rewards.contains(&id), "re-entry after reward");
        self.spent += self.observation(id).ap.expect("device AP");
        self.active = Some(id);
        self.page = Page::Battle;
        self.event = event;
        self.started = now;
        self.actions = [0; 4];
        self.used = [None; 4];
        self.selected = 0;
        self.loot_taps = 0;
        self.phantom = false;
        self.dialog = false;
        self.false_sample = false;
        self.false_dialog = false;
        self.fault_fired = false;
    }

    pub(super) fn hud(&self) -> Vec<OcrFragment> {
        if !self.hud_visible {
            return Vec::new();
        }
        let row = |text: String, x, y| OcrFragment {
            text,
            ocr_confidence: 0.98,
            region: NormRect {
                x,
                y,
                w: 0.1,
                h: 0.02,
            },
        };
        vec![
            row(format!("魔神柱{}", self.active.unwrap_or(0)), 0.12, 0.03),
            row("战斗场次".into(), 0.61, 0.021),
            row("1/1".into(), 0.69, 0.025),
            row(format!("{}回合", self.turn), 0.70, 0.122),
            row("回合数".into(), 0.61, 0.123),
        ]
    }

    fn slot(&self, point: Point) -> usize {
        [0.058, 0.127, 0.196, 0.305]
            .into_iter()
            .position(|x| (point.x - x).abs() < 0.015 && (point.y - 0.807).abs() < 0.02)
            .unwrap_or_else(|| panic!("unknown slot {point:?}"))
    }

    fn luma(&self, i: usize, now: Instant) -> f64 {
        if self.used[i].is_some_and(|visible| now >= visible) {
            29.0
        } else {
            142.0
        }
    }

    fn win(&mut self, oracle: &mut IndependentOracle) {
        let id = self.active.expect("no live quest");
        let total = self.observation(id).total.unwrap();
        let progress = self.progress.get_mut(&id).unwrap();
        *progress += 1;
        if *progress == total {
            assert!(self.rewards.insert(id));
        }
        assert!(self.winners.insert(self.attempt.clone(), id).is_none());
        oracle.victory(id);
        self.page = Page::Loot;
    }

    fn tap(&mut self, p: Point, now: Instant, oracle: &mut IndependentOracle) {
        let near = |x: f64, y: f64| (p.x - x).abs() < 0.016 && (p.y - y).abs() < 0.025;
        if self.dialog {
            self.spent += 1;
            return;
        }
        match self.page {
            Page::Battle if near(0.887, 0.844) => {
                assert!(
                    self.used.iter().all(Option::is_some),
                    "attack before all skills accepted seed={} fault={:?} actions={:?}",
                    oracle.seed,
                    self.event,
                    self.actions
                );
                if self.event.fault == Fault::StalledAttack {
                    self.fault_fired = true;
                    return;
                }
                self.page = Page::Attack;
            }
            Page::Battle if near(0.685, 0.095) => {}
            Page::Battle => {
                let i = self.slot(p);
                self.actions[i] += 1;
                oracle.presses[oracle.entered - 1][i] += 1;
                if i == self.event.skill {
                    match self.event.fault {
                        Fault::DropTwice if self.actions[i] <= 2 => {
                            self.fault_fired = true;
                            oracle.dropped += 1;
                            return;
                        }
                        Fault::SwallowOnce
                        | Fault::FalseCooldown
                        | Fault::FalseUsedDialog
                        | Fault::BlackOnRetry
                            if self.actions[i] == 1 =>
                        {
                            self.false_sample = self.event.fault == Fault::FalseCooldown;
                            self.false_dialog = self.event.fault == Fault::FalseUsedDialog;
                            self.fault_fired = true;
                            oracle.dropped += 1;
                            return;
                        }
                        _ => {}
                    }
                }
                oracle.skill(i);
                let delay = if matches!(self.event.fault, Fault::LateSkill | Fault::LateInOcr)
                    && i == self.event.skill
                {
                    self.fault_fired = self.event.fault == Fault::LateSkill;
                    self.event.lag_ms
                } else {
                    90
                };
                self.used[i] = Some(now + Duration::from_millis(delay));
                if i == 1 + self.event.skill % 2 && self.event.fault.prompt().is_some() {
                    self.dialog = true;
                    self.fault_fired = true;
                }
            }
            Page::Attack => {
                let card = (p.x * 5.0).floor() as usize;
                assert!(
                    card < 5 && near(0.1 + card as f64 * 0.2, 0.65),
                    "non-card touch {p:?}"
                );
                assert_eq!(self.selected & (1 << card), 0, "same card twice");
                self.selected |= 1 << card;
                if self.selected.count_ones() == 3 {
                    self.win(oracle);
                }
            }
            Page::Loot if near(0.874, 0.89) => {
                self.loot_taps += 1;
                if self.event.fault == Fault::StalledLoot
                    || (self.event.fault == Fault::LostLootTap && self.loot_taps == 1)
                {
                    self.fault_fired = true;
                    return;
                }
                self.page = Page::Returning;
                let delay = match self.event.fault {
                    Fault::Slow3d | Fault::PhantomBattle => {
                        self.fault_fired = true;
                        self.event.lag_ms
                    }
                    _ => 60,
                };
                self.loaded = now + Duration::from_millis(delay);
            }
            Page::Reward if near(0.5, 0.86) => self.page = Page::Map,
            _ => panic!(
                "illegal touch {p:?} on {:?} seed={} battle={}",
                self.page, oracle.seed, oracle.entered
            ),
        }
    }

    pub(super) fn classify(&mut self, now: Instant) -> Reading<Screen> {
        match self.page {
            Page::Battle => {
                let age = now.duration_since(self.started);
                match self.event.fault {
                    Fault::Dark => {
                        self.fault_fired = true;
                        return Ok(Screen::Unknown);
                    }
                    Fault::ColdStream if age < Duration::from_millis(self.event.lag_ms) => {
                        self.fault_fired = true;
                        return Ok(Screen::Unknown);
                    }
                    Fault::Disconnected => {
                        self.fault_fired = true;
                        return Err(CvError::Other("frame stream disconnected".into()));
                    }
                    _ => {}
                }
                Ok(Screen::Battle)
            }
            Page::Attack => Ok(Screen::Attack),
            Page::Loot => Ok(Screen::BattleResultLoot),
            Page::Returning => {
                if self.event.fault == Fault::PhantomBattle && !self.phantom {
                    self.phantom = true;
                    return Ok(Screen::Battle);
                }
                if now >= self.loaded {
                    if self.event.fault == Fault::RewardVariant
                        && self.rewards.contains(&self.active.unwrap())
                    {
                        self.fault_fired = true;
                        self.page = Page::Reward;
                        return Ok(Screen::InterludeCompletion);
                    }
                    self.page = Page::Map;
                }
                Ok(Screen::Unknown)
            }
            Page::Reward => Ok(Screen::InterludeCompletion),
            Page::Map => Ok(Screen::Unknown),
        }
    }
}

pub(super) struct Rig {
    pub clock: Arc<VirtualClock>,
    pub game: VirtualGame,
    pub oracle: IndependentOracle,
    pub coordinator: DeviceOperationCoordinator,
    pub epoch: Instant,
}
impl Rig {
    pub(super) fn step(&mut self) -> Instant {
        let now = self.clock.now();
        // Server clock starts at 03:59:30. Daily reset has no authority over
        // already claimed first-clear rewards, or monotonic wait deadlines.
        self.game.day = ((now.duration_since(self.epoch).as_secs() + 86_370) / 86_400) as u32;
        self.oracle.step(&self.game, now);
        now
    }
    fn frame(&mut self) -> Instant {
        assert!(
            self.coordinator.require_idle().is_err(),
            "probe outside battle lease"
        );
        self.clock
            .sleep(Duration::from_millis(self.game.event.read_ms));
        self.step()
    }
}

pub(super) struct VirtualTouch(pub Arc<Mutex<Rig>>);

impl TouchBackend for VirtualTouch {
    fn name(&self) -> &'static str {
        "isolated"
    }
    fn tap(&mut self, x: u32, y: u32) -> Result<(), String> {
        let mut rig = self.0.lock_or_recover();
        let now = rig.frame();
        let Rig { game, oracle, .. } = &mut *rig;
        oracle.touch(game);
        game.tap(
            Point::new(x as f64 / 1920.0, y as f64 / 1080.0),
            now,
            oracle,
        );
        rig.step();
        Ok(())
    }
    fn swipe(&mut self, from: (u32, u32), to: (u32, u32), _: u32) -> Result<(), String> {
        panic!("unexpected swipe {from:?} -> {to:?}");
    }
    fn swipe_with_settle(
        &mut self,
        from: (u32, u32),
        to: (u32, u32),
        _: u32,
        _: u32,
    ) -> Result<(), String> {
        panic!("unexpected drag {from:?} -> {to:?}");
    }
}

pub(super) struct VirtualCamera(pub Arc<Mutex<Rig>>);
impl ObservationPort for VirtualCamera {
    fn battle_frame(&mut self, points: &[Point]) -> Reading<BattleFrame> {
        let mut rig = self.0.lock_or_recover();
        let now = rig.frame();
        let g = &mut rig.game;
        if g.replace_on_frame {
            g.turn += 1;
        }
        if g.popup_on_miss_frame && g.actions[3] >= 2 {
            g.dialog = true;
        }
        let body = if g.dialog {
            vec![OcrFragment {
                text: g.event.fault.prompt().unwrap_or("使用圣晶石").into(),
                region: HUD_AREA,
                ocr_confidence: 0.99,
            }]
        } else {
            Vec::new()
        };
        Ok(BattleFrame {
            screen: g.classify(now)?,
            scene: Some((1, 1)),
            actionable: g.page == Page::Battle && !g.dialog,
            hud: g.hud(),
            body,
            levels: points.iter().map(|&p| g.luma(g.slot(p), now)).collect(),
        })
    }
    fn speed_frame(&mut self, after: Option<u64>) -> Reading<Option<(u64, Screen, bool, bool)>> {
        // A frozen decoder supplies no new frames, unlike a live Attack
        // screen whose speed templates happen to miss.
        let mut rig = self.0.lock_or_recover();
        if rig.game.event.fault == Fault::StalledSpeed {
            rig.frame();
            rig.game.fault_fired = true;
            return Ok(None);
        }
        drop(rig);
        let two = self.element("Attack", "battle_speed_2")?.found;
        Ok(Some((after.unwrap_or(0) + 1, self.screen()?, two, false)))
    }
    fn screen(&mut self) -> Reading<Screen> {
        let mut rig = self.0.lock_or_recover();
        let now = rig.frame();
        rig.game.classify(now)
    }
    fn label(&mut self) -> Reading<(String, f64)> {
        let mut rig = self.0.lock_or_recover();
        rig.frame();
        Ok((
            if rig.game.page == Page::Loot {
                "BattleResultLoot"
            } else {
                "Unknown"
            }
            .into(),
            0.99,
        ))
    }
    fn scene(&mut self) -> Reading<Option<(u32, u32)>> {
        let mut rig = self.0.lock_or_recover();
        rig.frame();
        Ok(Some((1, 1)))
    }
    fn element(&mut self, screen: &str, name: &str) -> Reading<ElementMatch> {
        let mut rig = self.0.lock_or_recover();
        let now = rig.frame();
        let g = &mut rig.game;
        let found = match (screen, name) {
            ("Battle", "attack_button" | "battle_action_menu")
                if g.event.fault == Fault::SkillAnimation
                    && g.used[g.event.skill]
                        .is_some_and(|t| now.duration_since(t) < Duration::from_millis(640)) =>
            {
                false
            }
            ("Battle", "attack_button" | "battle_action_menu")
                if g.event.fault == Fault::StalledBattle =>
            {
                g.fault_fired = true;
                false
            }
            ("Battle", "attack_button" | "battle_action_menu") => {
                g.page == Page::Battle
                    || (g.page == Page::Returning && g.event.fault == Fault::PhantomBattle)
            }
            ("Attack", "battle_speed_2") => g.page == Page::Attack,
            ("Enhancement", "terminalMenu") => g.page == Page::Map,
            ("InterludeCompletion", "reward_continue" | "reward_title") => g.page == Page::Reward,
            _ => false,
        };
        Ok(ElementMatch {
            found,
            x: 0.5,
            y: 0.86,
            score: if found { 0.99 } else { 0.0 },
            region: None,
        })
    }
    fn ocr(&mut self, area: NormRect) -> Reading<OcrRegionResult> {
        let mut rig = self.0.lock_or_recover();
        let now = rig.frame();
        // A delayed skill ack can overtake the dialog OCR request. The
        // rendered slot changes while the previous Battle frame is analysed.
        if rig.game.event.fault == Fault::LateInOcr && !rig.game.fault_fired {
            if let Some(at) = rig.game.used[3] {
                assert!(now < at);
                rig.clock.sleep(Duration::from_millis(1100));
                assert!(rig.step() >= at);
                rig.game.fault_fired = true;
            }
        }
        let g = &mut rig.game;
        if area.y == 0.0 && area.x == 0.0 && area.h <= 0.16 && area.w >= 0.75 {
            return Ok(OcrRegionResult {
                fragments: g.hud(),
                full_text: String::new(),
            });
        }
        if g.event.fault == Fault::BlackOnRetry && g.actions[g.event.skill] == 1 {
            g.hud_visible = false;
        }
        if g.used[2].is_some() {
            match g.event.fault {
                Fault::CancelInOcr => {
                    g.cancel.store(true, Ordering::Release);
                    g.fault_fired = true;
                }
                Fault::OcrOffline => {
                    g.fault_fired = true;
                    return Err(CvError::Other("OCR channel closed".into()));
                }
                _ => {}
            }
        }
        let text = if g.dialog {
            g.event.fault.prompt().unwrap()
        } else {
            ""
        };
        let fragments = if text.is_empty() {
            Vec::new()
        } else {
            vec![OcrFragment {
                text: text.into(),
                region: area,
                ocr_confidence: 0.99,
            }]
        };
        Ok(OcrRegionResult {
            fragments,
            full_text: text.into(),
        })
    }
    fn slot_luma(&mut self, point: Point) -> Reading<f64> {
        let mut rig = self.0.lock_or_recover();
        let now = rig.frame();
        if point == crate::runner::ATTACK_SCREEN_RETURN {
            return Ok(if rig.game.dialog { 60. } else { 120. });
        }
        Ok(rig.game.luma(rig.game.slot(point), now))
    }
    fn skill_sample(
        &mut self,
        point: Option<Point>,
        _: &mut Option<tempfile::TempDir>,
    ) -> AutomationResult<SkillSample> {
        let mut rig = self.0.lock_or_recover();
        let now = rig.frame();
        let frame_id = Some(now.duration_since(rig.epoch).as_nanos() as u64);
        let g = &mut rig.game;
        if g.event.fault == Fault::BlackOnRetry && !g.hud_visible {
            return Ok(SkillSample::default());
        }
        if let Some(accepted) = g.used[g.event.skill] {
            match g.event.fault {
                Fault::SkillAnimation
                    if now.duration_since(accepted) < Duration::from_millis(640) =>
                {
                    g.fault_fired = true;
                    return Ok(SkillSample {
                        frame_id,
                        static_frame: false,
                        core: Some(92.0),
                        menu: Some(false),
                        slot: None,
                        image: None,
                    });
                }
                Fault::SkillStreamLoss => {
                    g.fault_fired = true;
                    return Ok(SkillSample::default());
                }
                Fault::TransientBlack
                    if now.duration_since(accepted) < Duration::from_millis(810) =>
                {
                    g.fault_fired = true;
                    return Ok(SkillSample {
                        frame_id,
                        static_frame: false,
                        core: Some(0.0),
                        menu: Some(false),
                        slot: Some(0.0),
                        image: None,
                    });
                }
                _ => {}
            }
        }
        let slot = point.map(|p| {
            if std::mem::take(&mut g.false_sample) {
                39.0
            } else {
                g.luma(g.slot(p), now)
            }
        });
        Ok(SkillSample {
            frame_id,
            static_frame: false,
            core: Some(129.0),
            menu: Some(true),
            slot,
            image: None,
        })
    }
    fn skill_dialog(&mut self, _: Option<&Path>) -> Reading<SkillUseDialogProbe> {
        let mut rig = self.0.lock_or_recover();
        rig.frame();
        let found = std::mem::take(&mut rig.game.false_dialog);
        Ok(SkillUseDialogProbe {
            found,
            score: if found { 0.99 } else { 0.0 },
            mean_luma: 160.0,
            region: None,
            error: None,
        })
    }
    fn cards(
        &mut self,
        _: &[u32],
        _: Option<&Path>,
        _: bool,
        _: bool,
    ) -> Reading<Vec<CommandCardMatch>> {
        let mut rig = self.0.lock_or_recover();
        rig.frame();
        assert_eq!(rig.game.page, Page::Attack);
        let n = if rig.game.event.fault == Fault::IncompleteCards {
            rig.game.fault_fired = true;
            2
        } else {
            5
        };
        Ok((0..n)
            .map(|slot| {
                let x = 0.1 + slot as f64 * 0.2;
                let region = NormRect {
                    x: x - 0.08,
                    y: 0.45,
                    w: 0.16,
                    h: 0.4,
                };
                CommandCardMatch {
                    slot,
                    x,
                    y: 0.65,
                    card_region: region,
                    face_region: region,
                    crit_digit_regions: None,
                    crit_digit_reads: None,
                    suit: Some("buster".into()),
                    icon_score: Some(0.98),
                    icon_region: Some(region),
                    servant_id: Some(101 + slot % 3),
                    is_support: false,
                    is_stunned: false,
                    ascension: None,
                    face_score: Some(0.99),
                    crit_chance: Some(20),
                    support_icon_score: None,
                    support_icon_region: None,
                    command_code: None,
                }
            })
            .collect())
    }
}
