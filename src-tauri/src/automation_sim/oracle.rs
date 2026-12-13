//! Expected route and receipts are derived from the initial catalogue, never
//! from the workflow's own "next quest", accounting or eligibility helpers.
use super::*;

pub(super) struct IndependentOracle {
    pub seed: u64,
    pub steps: usize,
    pub route: Vec<u32>,
    pub visits: Vec<u32>,
    pub cancelled_inputs: usize,
    pub unsafe_inputs: usize,
    pub entered: usize,
    pub won: usize,
    pub claimed: HashSet<u32>,
    pub touches: usize,
    pub accepted: Vec<[u8; 4]>,
    pub presses: Vec<[u8; 4]>,
    pub external_quest: Option<u32>,
    pub dropped: usize,
    pub counters: BTreeMap<u32, u32>,
    pub receipts: HashSet<String>,
    pub last_count: u32,
    pub observed_incidents: usize,
    started: Instant,
    last_frame: Instant,
    phase_step: usize,
}

impl IndependentOracle {
    pub(super) fn new(seed: u64, now: Instant) -> Self {
        let mut route = Vec::new();
        for q in plans().iter().flat_map(|p| &p.quests) {
            let total = q.phase_count.expect("free quest phases");
            route.extend((initial_progress(q.quest_id)..total).map(|_| q.quest_id));
        }
        assert_eq!(route.len(), PHASES);
        Self {
            seed,
            steps: 0,
            route,
            visits: Vec::new(),
            cancelled_inputs: 0,
            unsafe_inputs: 0,
            entered: 0,
            won: 0,
            claimed: HashSet::new(),
            touches: 0,
            accepted: vec![[0; 4]; PHASES],
            presses: vec![[0; 4]; PHASES],
            external_quest: None,
            dropped: 0,
            counters: BTreeMap::new(),
            receipts: HashSet::new(),
            last_count: 0,
            observed_incidents: 0,
            started: now,
            last_frame: now,
            phase_step: 0,
        }
    }

    pub(super) fn step(&mut self, game: &VirtualGame, now: Instant) {
        self.steps += 1;
        assert!(
            self.steps < 150_000
                && self.steps - self.phase_step < 4096
                && now.duration_since(self.last_frame) < Duration::from_secs(240)
                && now.duration_since(self.started) < Duration::from_secs(10_800),
            "unbounded worker seed={} battle={} step={} page={:?} fault={:?}",
            self.seed,
            self.entered,
            self.steps,
            game.page,
            game.event
        );
        assert_eq!(game.spent, 0, "resource spend seed={}", self.seed);
        assert!(self.won <= self.entered && self.entered <= self.won + 1);
        if self.entered > self.won {
            assert_eq!(
                game.active,
                Some(self.external_quest.unwrap_or(self.route[self.won])),
                "wrong quest in progress"
            );
        }
    }

    pub(super) fn enter(&mut self, id: u32, now: Instant) {
        assert_eq!(self.entered, self.won, "re-entered unfinished battle");
        assert_eq!(
            self.route.get(self.entered),
            Some(&id),
            "wrong quest seed={}",
            self.seed
        );
        self.visits.push(id);
        self.entered += 1;
        self.phase_step = self.steps;
        self.last_frame = now;
    }

    pub(super) fn touch(&mut self, game: &VirtualGame) {
        self.cancelled_inputs += usize::from(game.cancel.load(Ordering::Acquire));
        self.unsafe_inputs += usize::from(game.dialog);
        assert!(
            self.external_quest.is_none(),
            "input after external quest switch"
        );
        assert!(
            !game.cancel.load(Ordering::Acquire),
            "input after cancellation seed={}",
            self.seed
        );
        assert!(
            !game.dialog,
            "S0: touch behind resource prompt seed={} battle={} fault={:?}",
            self.seed, self.entered, game.event.fault
        );
        self.touches += 1;
    }

    pub(super) fn skill(&mut self, slot: usize) {
        let uses = &mut self.accepted[self.entered - 1];
        assert_eq!(
            uses[slot],
            0,
            "duplicate skill seed={} battle={} slot={}",
            self.seed,
            self.entered,
            slot + 1
        );
        assert_eq!(
            uses.iter().sum::<u8>() as usize,
            slot,
            "out of order action"
        );
        uses[slot] += 1;
    }

    pub(super) fn victory(&mut self, id: u32) {
        assert_eq!(self.route[self.won], id, "unsolicited victory");
        assert_eq!(
            self.accepted[self.won], [1; 4],
            "battle finished with missing skill"
        );
        self.won += 1;
        *self.counters.entry(id).or_default() += 1;
    }

    pub(super) fn claim(&mut self, id: u32, game: &VirtualGame) {
        assert!(
            game.rewards.contains(&id),
            "ledger without actual reward seed={} id={id}",
            self.seed
        );
        assert!(self.claimed.insert(id), "duplicate ledger write {id}");
    }

    pub(super) fn saved(&mut self, s: &Saved, game: &VirtualGame) {
        let w = &s.workflow;
        let n = w.battle_runs;
        assert!(
            n >= self.last_count && n as usize <= self.won,
            "overcount or count reversal seed={}",
            self.seed
        );
        if n != self.last_count {
            assert_eq!(n, self.last_count + 1);
            let receipt = s.counted_attempt.clone().expect("count without attempt");
            assert!(
                self.receipts.insert(receipt.clone()),
                "same receipt counted twice"
            );
            assert_eq!(
                game.winners.get(&receipt),
                Some(&self.route[n as usize - 1]),
                "wrong attempt counted"
            );
            self.last_count = n;
        }
        let mut counted = 0;
        for q in &w.quests {
            assert!(
                q.completed_runs <= self.counters.get(&q.quest_id).copied().unwrap_or(0),
                "wrong per-quest accounting"
            );
            counted += q.completed_runs;
            if q.status == ChapterClearQuestStatus::Completed {
                assert!(game.rewards.contains(&q.quest_id), "premature completion");
            }
        }
        assert_eq!(counted, n);
        assert!(self.claimed.is_subset(&game.rewards));
        if w.stage == ChapterClearStage::Completed {
            assert_eq!(self.won, PHASES, "false success seed={}", self.seed);
            assert_eq!(n as usize, self.won);
            assert_eq!(self.claimed, game.rewards);
        }
    }
}
