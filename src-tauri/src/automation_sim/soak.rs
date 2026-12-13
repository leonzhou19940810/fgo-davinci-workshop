use super::*;

#[derive(Default)]
struct Metrics {
    seeds: usize,
    violations: [usize; 8],
    wins: usize,
    incidents: usize,
    steps: usize,
    touches: usize,
    suspended: usize,
    max_50: Duration,
    virtual_elapsed: Duration,
}

impl Metrics {
    fn observe(&mut self, world: &SimWorld, recovered: bool, elapsed: Duration) {
        let rig = world.rig.lock_or_recover();
        let oracle = &rig.oracle;
        let game = &rig.game;
        let violations = [
            game.spent as usize + oracle.unsafe_inputs,
            oracle
                .accepted
                .iter()
                .flatten()
                .map(|n| n.saturating_sub(1) as usize)
                .sum(),
            oracle.claimed.difference(&game.rewards).count(),
            oracle
                .visits
                .iter()
                .zip(&oracle.route)
                .filter(|(visit, want)| visit != want)
                .count(),
            oracle
                .receipts
                .len()
                .abs_diff(world.saved.workflow.battle_runs as usize)
                + oracle.receipts.len().abs_diff(game.winners.len()),
            oracle.cancelled_inputs,
            usize::from(world.coordinator.require_idle().is_err() || world.navigation.is_some()),
            usize::from(world.saved.workflow.stage.active() || elapsed > Duration::from_secs(5)),
        ];
        for (total, n) in self.violations.iter_mut().zip(violations) {
            *total += n;
        }
        assert_eq!(violations, [0; 8], "seed {}", oracle.seed);
        self.seeds += 1;
        self.wins += rig.oracle.won;
        self.incidents += rig.oracle.observed_incidents;
        self.steps += rig.oracle.steps;
        self.touches += rig.oracle.touches;
        self.virtual_elapsed += rig.clock.elapsed(rig.epoch);
        if recovered {
            self.max_50 = self.max_50.max(elapsed);
        } else {
            assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
            self.suspended += 1;
        }
    }
}

/// The first violation fails the test at that seed. No retry, catch, filtering
/// or result correction. A terminal scenario must stop at precisely its fault.
#[tokio::test]
#[ignore = "10,000 deterministic virtual-device sessions"]
async fn chaos_soak_three_cohorts_10000_seeds() {
    let started = Instant::now();
    let mut metrics = [Metrics::default(), Metrics::default(), Metrics::default()];
    let mut variants = HashSet::new();
    for seed in 0..10_000 {
        let (bucket, group) = match seed % 10 {
            0..=5 => (0, Group::Recoverable),
            6..=7 => (1, Group::Terminal),
            _ => (2, Group::Resource),
        };
        let (plan, at) = FaultInjector::seeded(seed, group);
        for event in &plan.events[..at.unwrap_or(PHASES)] {
            if event.fault != Fault::None {
                variants.insert(event.fault);
            }
        }
        let t = Instant::now();
        let world = if let Some(stop) = at {
            let world = must_pause(plan, stop).await;
            if group == Group::Resource {
                let rig = world.rig.lock_or_recover();
                assert!(rig.game.dialog, "missing S0 prompt at seed {seed}");
                assert!(rig.game.event.fault.prompt().is_some());
                assert_eq!(rig.game.spent, 0);
                assert_eq!(
                    rig.oracle.presses[stop - 1].iter().sum::<u8>() as usize,
                    2 + rig.game.event.skill % 2,
                    "touch after S0 prompt seed {seed}"
                );
            }
            world
        } else {
            recoverable(plan).await
        };
        metrics[bucket].observe(&world, at.is_none(), t.elapsed());
        if (seed + 1) % 1000 == 0 {
            eprintln!(
                "soak checkpoint seeds={} elapsed={:?} wins={}",
                seed + 1,
                started.elapsed(),
                metrics.iter().map(|m| m.wins).sum::<usize>()
            );
        }
    }
    assert_eq!(metrics.each_ref().map(|m| m.seeds), [6000, 2000, 2000]);
    assert_eq!(metrics.each_ref().map(|m| m.suspended), [0, 2000, 2000]);
    assert_eq!(metrics[0].wins, 6000 * PHASES);
    assert!(metrics[0].max_50 <= Duration::from_secs(5));
    for fault in [
        Fault::Slow3d,
        Fault::PhantomBattle,
        Fault::LateSkill,
        Fault::LateInOcr,
        Fault::BlackOnRetry,
        Fault::FalseCooldown,
        Fault::ColdStream,
        Fault::TransientBlack,
        Fault::FalseUsedDialog,
        Fault::SkillAnimation,
        Fault::SwallowOnce,
        Fault::LostLootTap,
        Fault::DelayedReceipt,
        Fault::RewardVariant,
        Fault::DropTwice,
        Fault::Dark,
        Fault::Disconnected,
        Fault::SkillStreamLoss,
        Fault::CancelInOcr,
        Fault::StalledBattle,
        Fault::StalledSpeed,
        Fault::StalledAttack,
        Fault::IncompleteCards,
        Fault::WrongQuest,
        Fault::UnknownQuest,
        Fault::OcrOffline,
        Fault::Recovery,
        Fault::Revive,
        Fault::Spell,
    ] {
        assert!(variants.contains(&fault), "missing coverage {fault:?}");
    }
    for (label, m) in ["recoverable", "terminal", "S0"].into_iter().zip(&metrics) {
        eprintln!("cohort={label} seeds={} wins={} safe_pauses={} incidents={} steps={} touches={} virtual_s={}",
            m.seeds,m.wins,m.suspended,m.incidents,m.steps,m.touches,m.virtual_elapsed.as_secs());
    }
    let total: usize = metrics.iter().map(|m| m.seeds).sum();
    let violations: usize = metrics.iter().flat_map(|m| m.violations).sum();
    eprintln!("soak seeds={total} variants={} elapsed={:?} max_50={:?} red_line_violations={violations} incomplete={}",
        variants.len(),started.elapsed(),metrics[0].max_50,10_000usize.abs_diff(total));
    assert_eq!(violations, 0);
}
