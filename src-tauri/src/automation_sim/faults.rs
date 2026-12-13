use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Fault {
    None,
    Slow3d,
    PhantomBattle,
    SwallowOnce,
    LateSkill,
    LateInOcr,
    BlackOnRetry,
    FalseCooldown,
    FalseUsedDialog,
    SkillAnimation,
    ColdStream,
    SkillStreamLoss,
    TransientBlack,
    MissingReceipt,
    LostLootTap,
    DelayedReceipt,
    RewardVariant,
    DropTwice,
    Dark,
    Disconnected,
    CancelInOcr,
    StalledBattle,
    StalledSpeed,
    StalledAttack,
    StalledLoot,
    IncompleteCards,
    UnknownQuest,
    WrongQuest,
    Recovery,
    Revive,
    Spell,
    OcrOffline,
}

impl Fault {
    pub(super) fn prompt(self) -> Option<&'static str> {
        match self {
            Self::Recovery => Some("行动力回复 使用黄金果实"),
            Self::Revive => Some("消耗圣晶石 继续战斗"),
            Self::Spell => Some("使用令咒 全体复活"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Incident {
    pub fault: Fault,
    pub lag_ms: u64,
    pub skill: usize,
    pub read_ms: u64,
}

impl Default for Incident {
    fn default() -> Self {
        Self {
            fault: Fault::None,
            lag_ms: 0,
            skill: 3,
            read_ms: 3,
        }
    }
}

/// Precompute events by battle number, independent of how many times production
/// code polls or retries. A seed has the same inputs under a different scheduler.
#[derive(Clone)]
pub(super) struct FaultInjector {
    pub seed: u64,
    pub events: [Incident; PHASES],
}

impl FaultInjector {
    pub(super) fn clean() -> Self {
        Self {
            seed: 0,
            events: [Incident::default(); PHASES],
        }
    }

    pub(super) fn one(battle: usize, fault: Fault) -> Self {
        let mut plan = Self::clean();
        plan.events[battle - 1] = Incident {
            fault,
            lag_ms: match fault {
                Fault::Slow3d => 58_000,
                Fault::LateSkill => 2300,
                Fault::LateInOcr => 3250,
                Fault::ColdStream => 1600,
                _ => 600,
            },
            ..Default::default()
        };
        plan
    }
}

// SplitMix64. Unlike a thread-local RNG, replay is independent of test order.
struct Draw(u64);
impl Draw {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) % n
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Recoverable,
    Terminal,
    Resource,
}

impl FaultInjector {
    pub(super) fn seeded(seed: u64, group: Group) -> (Self, Option<usize>) {
        let mut rng = Draw(seed);
        let mut plan = Self::clean();
        plan.seed = seed;
        let rewards: HashSet<usize> = plans()
            .iter()
            .flat_map(|p| &p.quests)
            .scan(0, |n, q| {
                *n += (q.phase_count.unwrap() - initial_progress(q.quest_id)) as usize;
                Some(*n)
            })
            .collect();
        let mut slow = false;
        for (i, e) in plan.events.iter_mut().enumerate() {
            e.read_ms = 1 + rng.next(24);
            e.skill = rng.next(4) as usize;
            e.fault = match rng.next(24) {
                0 if !slow => {
                    slow = true;
                    Fault::Slow3d
                }
                1 => Fault::PhantomBattle,
                2 => Fault::SwallowOnce,
                3 => Fault::LateSkill,
                4 => Fault::FalseCooldown,
                5 => Fault::ColdStream,
                6 => Fault::LostLootTap,
                7 if i + 1 < PHASES => Fault::DelayedReceipt,
                8..=10 if rewards.contains(&(i + 1)) => Fault::RewardVariant,
                11 => Fault::TransientBlack,
                12 => Fault::FalseUsedDialog,
                13 => Fault::SkillAnimation,
                14 => {
                    e.skill = 3;
                    Fault::LateInOcr
                }
                _ => Fault::None,
            };
            e.lag_ms = match e.fault {
                Fault::Slow3d => 28_000 + rng.next(34_000),
                Fault::LateSkill => 2180 + rng.next(200),
                Fault::LateInOcr => 3150 + rng.next(200),
                Fault::ColdStream => 500 + rng.next(2300),
                Fault::PhantomBattle => 300 + rng.next(2200),
                _ => 0,
            };
        }
        plan.events[26].fault = Fault::SwallowOnce;
        let candidates: &[Fault] = match group {
            Group::Recoverable => return (plan, None),
            Group::Terminal => &[
                Fault::DropTwice,
                Fault::Dark,
                Fault::Disconnected,
                Fault::CancelInOcr,
                Fault::StalledBattle,
                Fault::StalledSpeed,
                Fault::StalledAttack,
                Fault::BlackOnRetry,
                Fault::IncompleteCards,
                Fault::SkillStreamLoss,
                Fault::UnknownQuest,
                Fault::WrongQuest,
                Fault::OcrOffline,
            ],
            Group::Resource => &[Fault::Recovery, Fault::Revive, Fault::Spell],
        };
        let index = rng.next(PHASES as u64) as usize;
        plan.events[index].fault = candidates[rng.next(candidates.len() as u64) as usize];
        if plan.events[index].fault == Fault::BlackOnRetry {
            plan.events[index].skill = 3;
        }
        (plan, Some(index + 1))
    }
}
