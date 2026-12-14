//! Pure bond projections. Milestones above the current cap assume later unlocks.
use super::{
    bond_tables::{self, Servant},
    rules::{self, BondState, BonusSource, Member, Seat},
    SolveInput,
};
use crate::chaldea_account::{AccountSnapshot, ServantCollection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Bonuses {
    pub ce_bonus_bps: Option<u32>,
    pub guidance_count: Option<u32>,
    pub extra_bonus_bps: u32,
    pub teapot: bool,
    pub starting_support: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manual {
    atlas_id: Option<u32>,
    collection_no: Option<u32>,
    level: u8,
    points: Option<u64>,
    #[serde(default)]
    bond_limit_extensions: u8,
    #[serde(default)]
    frontline: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Request {
    pub project_id: Option<String>,
    pub base_bond: u32,
    #[serde(default)]
    pub bonuses: Bonuses,
    pub manual: Option<Manual>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Target {
    level: u8,
    remaining: u64,
    runs: u64,
    sq: u32,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Row {
    pub collection_no: u32,
    atlas_id: u32,
    name: String,
    pub slot: Option<usize>,
    level: u8,
    points: u64,
    cap: u8,
    capped: bool,
    estimated: bool,
    ce_bonus_bps: u64,
    guidance_bps: u64,
    position_pct: u64,
    per_run_bond: u64,
    next: Option<Target>,
    nine: Target,
    ten: Target,
    current_cap: Target,
    fifteen: Target,
    next_sq: Option<Target>,
    sq_to_cap: u32,
    sq_to_fifteen: u32,
    near_dreamfire: bool,
    target: Option<Target>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BondCalculationResult {
    pub rows: Vec<Row>,
    pub has_snapshot: bool,
    pub starting_support: bool,
    pub warnings: Vec<String>,
}

pub(crate) fn sq_for_bond_level(atlas_id: u32, rarity: u8, level: u8) -> u32 {
    match level {
        11..=15 => 30,
        6..=9 if atlas_id == 800100 => 0,
        6..=9 if atlas_id == 1100100 => 2,
        6..=9 => match rarity {
            5 => 3,
            4 => 2,
            3 => 1,
            2 if level >= 8 => 1,
            _ => 0,
        },
        _ => 0,
    }
}

fn per_run(base: u32, rate: u64, position: u64, teapot: bool) -> u64 {
    (u128::from(base) * u128::from(rate) * u128::from(position) * if teapot { 2 } else { 1 }
        / 1_000_000) as u64
}

#[derive(Default)]
struct Gains {
    ce: u64,
    guidance: u64,
    frontline: bool,
    support: bool,
}

fn gains(team: &SolveInput, index: usize, member: &Member) -> Gains {
    let mut seats: Vec<_> = team
        .slots
        .iter()
        .map(|s| Seat {
            member: s.member.as_ref(),
            equipment: s.equipment.as_ref().map(|c| &c.equipment),
            reward: s.reward.as_ref().map(|c| &c.equipment),
        })
        .collect();
    // Calculate the potential rate even at a cap so the projection can show
    // how many runs will be needed after the next unlock.
    let earning = Member {
        earning: BondState::Earning,
        ..member.clone()
    };
    seats[index].member = Some(&earning);
    let mut matched = Gains::default();
    rules::member_score(
        &seats,
        index,
        team.support,
        &team.borrowed,
        |source, rate| match source {
            BonusSource::Guidance(_) => matched.guidance += u64::from(rate),
            BonusSource::Frontline => matched.frontline = true,
            BonusSource::StartingSupport => matched.support = true,
            _ => matched.ce += u64::from(rate),
        },
    );
    matched
}

#[derive(Default)]
struct Progress {
    level: u8,
    points: Option<u64>,
    extensions: u8,
    estimated: bool,
}

impl Progress {
    fn from_snapshot(row: Option<&ServantCollection>) -> Self {
        let level = row.and_then(|r| r.bond_level);
        let points = row.and_then(|r| r.bond_points);
        let extensions = row.and_then(|r| r.bond_limit_extensions);
        Self {
            level: level.unwrap_or(0).min(15) as u8,
            points,
            extensions: extensions.unwrap_or_default().min(15) as u8,
            estimated: level.is_none() || points.is_none() || extensions.is_none(),
        }
    }
}

pub(crate) fn effective_rotation_target(
    team_target: Option<u32>,
    explicit_target: Option<u32>,
) -> Option<u32> {
    match (team_target, explicit_target) {
        (Some(team), Some(explicit)) => Some(team.min(explicit)),
        (team, explicit) => team.or(explicit),
    }
}

pub(crate) struct Calculator<'a> {
    pub base: u32,
    pub bonuses: &'a Bonuses,
    pub team: Option<&'a SolveInput>,
    pub snapshot: Option<&'a AccountSnapshot>,
    pub names: &'a HashMap<u32, String>,
    pub rotation_target: Option<u32>,
}

impl Calculator<'_> {
    fn row(&self, s: Servant, p: Progress, g: Gains, slot: Option<usize>) -> Result<Row, String> {
        let level = p.level;
        if level > 15 {
            return Err("羁绊等级应为 0～15".into());
        }
        let floor = if level == 0 {
            0
        } else {
            s.curve[level as usize - 1]
        };
        let points = p.points.unwrap_or(floor).max(floor);
        let cap = (if s.atlas_id == 800100 { 5u8 } else { 10u8 })
            .saturating_add(p.extensions)
            .clamp(level, 15);
        let ce_bonus_bps = self.bonuses.ce_bonus_bps.map_or(g.ce, u64::from);
        let guidance_bps = self
            .bonuses
            .guidance_count
            .map_or(g.guidance, |count| u64::from(count) * 2500);
        let rate = 10000 + ce_bonus_bps + guidance_bps + u64::from(self.bonuses.extra_bonus_bps);
        let position_pct = 100
            + 20 * u64::from(g.frontline)
            + 4 * u64::from(self.bonuses.starting_support.unwrap_or(g.support));
        let per_run_bond = per_run(self.base, rate, position_pct, self.bonuses.teapot);
        if per_run_bond == 0 {
            return Err("基础羁绊须大于 0".into());
        }
        let sq = |lv| sq_for_bond_level(s.atlas_id, s.rarity, lv);
        let sum = |end| (level + 1..=end).map(sq).sum::<u32>();
        let target = |lv: u8| {
            let remaining = s.curve[lv as usize - 1].saturating_sub(points);
            Target {
                level: lv,
                remaining,
                runs: remaining.div_ceil(per_run_bond),
                sq: sq(lv),
            }
        };
        let current_cap = target(cap);
        let capped = level >= cap || current_cap.remaining == 0;
        Ok(Row {
            name: self
                .names
                .get(&s.atlas_id)
                .cloned()
                .or_else(|| {
                    self.snapshot?
                        .cards
                        .iter()
                        .find(|c| c.svt_id == s.atlas_id)?
                        .name
                        .clone()
                })
                .unwrap_or_else(|| format!("从者 #{}", s.collection_no)),
            collection_no: s.collection_no,
            atlas_id: s.atlas_id,
            slot,
            level,
            points,
            cap,
            capped,
            estimated: p.estimated,
            ce_bonus_bps,
            guidance_bps,
            position_pct,
            per_run_bond,
            next: (level < 15).then(|| target(level + 1)),
            nine: target(9),
            ten: target(10),
            fifteen: target(15),
            next_sq: (level + 1..=15).find(|&lv| sq(lv) > 0).map(target),
            sq_to_cap: sum(cap),
            sq_to_fifteen: sum(15),
            near_dreamfire: !capped && (10..15).contains(&cap) && level + 1 == cap,
            current_cap,
            target: None,
        })
    }

    pub fn plan(&self, manual: Option<&Manual>) -> Result<BondCalculationResult, String> {
        let mut result = BondCalculationResult {
            has_snapshot: self.snapshot.is_some(),
            starting_support: self
                .bonuses
                .starting_support
                .unwrap_or_else(|| self.team.is_some_and(|t| t.support < 3)),
            ..Default::default()
        };
        if let Some(team) = self.team {
            for (i, slot) in team.slots.iter().enumerate() {
                let Some(m) = slot.member.as_ref().filter(|_| i != team.support) else {
                    continue;
                };
                let Some(s) = bond_tables::by_collection(m.id) else {
                    result
                        .warnings
                        .push(format!("第 {} 位从者缺少离线羁绊曲线", i + 1));
                    continue;
                };
                let progress = self
                    .snapshot
                    .and_then(|a| a.collections.iter().find(|r| r.svt_id == s.atlas_id));
                result.rows.push(self.row(
                    s,
                    Progress::from_snapshot(progress),
                    gains(team, i, m),
                    Some(i),
                )?);
            }
        }
        if let Some(m) = manual {
            let s = m
                .atlas_id
                .and_then(bond_tables::by_atlas)
                .or_else(|| m.collection_no.and_then(bond_tables::by_collection))
                .ok_or("未找到该从者的羁绊曲线")?;
            if m.level > 15
                || m.points.is_some_and(|n| {
                    (m.level > 0 && n < s.curve[m.level as usize - 1])
                        || (m.level < 15 && n >= s.curve[m.level as usize])
                })
            {
                return Err("累计羁绊点与等级不符，留空可从该等级起点试算".into());
            }
            result.rows.push(self.row(
                s,
                Progress {
                    level: m.level,
                    points: m.points,
                    extensions: m.bond_limit_extensions,
                    estimated: false,
                },
                Gains {
                    frontline: m.frontline,
                    ..Default::default()
                },
                None,
            )?);
        }
        Ok(result)
    }

    pub fn candidates(&self, slot: Option<usize>, strategy: Strategy) -> Result<Vec<Row>, String> {
        let target_level = self.rotation_target;
        let Some(snapshot) = self.snapshot else {
            return Ok(vec![]);
        };
        let occupied: BTreeSet<_> = self
            .team
            .into_iter()
            .flat_map(|t| {
                t.slots
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| (i != t.support).then_some(s.member.as_ref()?.id))
            })
            .collect();
        let owned: BTreeSet<_> = snapshot.cards.iter().map(|c| c.svt_id).collect();
        let mut rows = Vec::new();
        for progress in &snapshot.collections {
            let Some(s) = bond_tables::by_atlas(progress.svt_id) else {
                continue;
            };
            if !owned.contains(&s.atlas_id)
                || s.collection_no == 0
                || occupied.contains(&s.collection_no)
            {
                continue;
            }
            let p = Progress::from_snapshot(Some(progress));
            if p.estimated || (s.atlas_id == 800100 && p.level < 10) {
                continue;
            }
            let g = if let (Some(team), Some(i)) = (self.team, slot) {
                let fallback = Member {
                    id: s.collection_no,
                    variant: None,
                    cost: 0,
                    class: String::new(),
                    traits: vec![],
                    earning: BondState::Earning,
                    guidance: false,
                };
                let member = team
                    .members
                    .iter()
                    .find(|m| m.id == s.collection_no)
                    .unwrap_or(&fallback);
                if !super::allowed(team.grand, member) {
                    continue;
                }
                gains(team, i, member)
            } else {
                Gains::default()
            };
            let mut row = self.row(s, p, g, None)?;
            if row.capped || target_level.is_some_and(|target| u32::from(row.level) >= target) {
                continue;
            }
            let level = match strategy {
                Strategy::FastestSq | Strategy::Efficiency => row
                    .next_sq
                    .as_ref()
                    .filter(|t| t.level <= row.cap)
                    .map(|t| t.level),
                Strategy::Closest => {
                    Some(target_level.map_or(row.cap, |t| t.min(u32::from(row.cap)) as u8))
                }
            };
            if let Some(level) = level {
                let remaining = s.curve[level as usize - 1].saturating_sub(row.points);
                let sq = (row.level + 1..=level)
                    .map(|lv| sq_for_bond_level(s.atlas_id, s.rarity, lv))
                    .sum();
                row.target = Some(Target {
                    level,
                    remaining,
                    runs: remaining.div_ceil(row.per_run_bond),
                    sq,
                });
            }
            rows.push(row);
        }
        rows.sort_by(|a, b| {
            let key = |r: &Row| {
                r.target
                    .as_ref()
                    .map_or((u64::MAX, u64::MAX, 0), |t| (t.runs, t.remaining, t.sq))
            };
            let (ar, ap, aq) = key(a);
            let (br, bp, bq) = key(b);
            let mut order = std::cmp::Ordering::Equal;
            if strategy == Strategy::Efficiency {
                order = (u128::from(bq) * u128::from(ar)).cmp(&(u128::from(aq) * u128::from(br)));
            }
            order
                .then(ar.cmp(&br))
                .then(ap.cmp(&bp))
                .then(bq.cmp(&aq))
                .then(a.collection_no.cmp(&b.collection_no))
        });
        Ok(rows)
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Strategy {
    FastestSq,
    Closest,
    Efficiency,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bond_team_autofill::{
        rules::{Effect, Equipment},
        Copy, Slot,
    };
    use crate::chaldea_account::{AccountCatalog, AccountStore, ImportMetadata};
    use serde_json::json;

    #[test]
    fn rotation_targets_only_narrow_eligibility() {
        assert_eq!(effective_rotation_target(None, None), None);
        assert_eq!(effective_rotation_target(Some(9), None), Some(9));
        assert_eq!(effective_rotation_target(None, Some(10)), Some(10));
        assert_eq!(effective_rotation_target(Some(9), Some(10)), Some(9));
        assert_eq!(effective_rotation_target(Some(10), Some(9)), Some(9));
    }

    #[test]
    fn curve_and_quartz_milestones_cover_every_rarity_and_exceptions() {
        for (id, rarity, first, ten, rewards) in [
            (100100, 5, 3000, 1640000, [3, 3, 3, 3]),
            (100200, 4, 4500, 1540000, [2, 2, 2, 2]),
            (101200, 3, 2500, 1350000, [1, 1, 1, 1]),
            (203500, 2, 1500, 1180000, [0, 0, 1, 1]),
            (103800, 1, 4000, 1145000, [0, 0, 0, 0]),
            (1100100, 0, 2500, 1550000, [2, 2, 2, 2]),
            (800100, 4, 1000, 1467000, [0, 0, 0, 0]),
        ] {
            let s = bond_tables::by_atlas(id).unwrap();
            assert_eq!(
                (s.rarity, s.curve[0], s.curve[9], s.curve[14]),
                (rarity, first, ten, ten + 6820000)
            );
            for level in 1..=15 {
                assert_eq!(
                    sq_for_bond_level(id, rarity, level),
                    match level {
                        6..=9 => rewards[level as usize - 6],
                        11..=15 => 30,
                        _ => 0,
                    }
                );
            }
        }
    }

    #[test]
    fn unsynced_manual_projection_rounds_once_and_counts_remaining_rewards() {
        let request:Request=serde_json::from_value(json!({"baseBond":4748,"bonuses":{
            "ceBonusBps":3000,"guidanceCount":1,"extraBonusBps":400,"teapot":true,"startingSupport":true
        },"manual":{"collectionNo":2,"level":5,"points":30000,"frontline":true,"bondLimitExtensions":1}})).unwrap();
        let calc = Calculator {
            rotation_target: None,
            base: request.base_bond,
            bonuses: &request.bonuses,
            team: None,
            snapshot: None,
            names: &HashMap::new(),
        };
        let plan = calc.plan(request.manual.as_ref()).unwrap();
        let r = &plan.rows[0];
        assert!(!plan.has_snapshot);
        assert_eq!(r.per_run_bond, 18722);
        assert_eq!(
            (
                r.next.as_ref().unwrap().remaining,
                r.next_sq.as_ref().unwrap().runs
            ),
            (280000, 15)
        );
        assert_eq!(
            (
                r.nine.remaining,
                r.ten.remaining,
                r.current_cap.remaining,
                r.fifteen.remaining
            ),
            (1240000, 1610000, 2700000, 8430000)
        );
        assert_eq!((r.sq_to_cap, r.sq_to_fifteen), (42, 162));
    }

    #[test]
    fn formation_includes_owned_reward_borrowed_and_guidance_without_crediting_support() {
        let member = Member {
            id: 2,
            variant: None,
            cost: 0,
            class: String::new(),
            traits: vec![1],
            earning: BondState::Unknown,
            guidance: false,
        };
        let effect = |rate| Effect {
            rate,
            target_any: vec![1],
            ..Default::default()
        };
        let copy = |rate| Copy {
            instance: 1,
            equipment: Equipment {
                effects: vec![effect(rate)],
                ..Default::default()
            },
        };
        let team = SolveInput {
            slots: vec![
                Slot {
                    member: Some(member.clone()),
                    equipment: Some(copy(1000)),
                    reward: Some(copy(500)),
                    ..Default::default()
                },
                Slot {
                    member: Some(member.clone()),
                    ..Default::default()
                },
                Slot {
                    member: Some(Member {
                        id: 3,
                        guidance: true,
                        ..member
                    }),
                    ..Default::default()
                },
            ],
            support: 1,
            borrowed: vec![effect(1500)],
            members: vec![],
            copies: vec![],
            grand: None,
            cap: 0,
        };
        let calc = Calculator {
            rotation_target: None,
            base: 4748,
            bonuses: &Bonuses {
                extra_bonus_bps: 400,
                teapot: true,
                ..Default::default()
            },
            team: Some(&team),
            snapshot: None,
            names: &HashMap::new(),
        };
        let plan = calc.plan(None).unwrap();
        assert_eq!(plan.rows.len(), 2);
        let r = &plan.rows[0];
        assert_eq!(
            (
                r.ce_bonus_bps,
                r.guidance_bps,
                r.position_pct,
                r.per_run_bond
            ),
            (3000, 2500, 124, 18722)
        );
    }

    #[test]
    fn candidates_are_owned_not_capped_and_ranked_by_actual_runs_or_efficiency() {
        let dir = tempfile::tempdir().unwrap();
        let rows = [
            (100100, 5, 307000, 0),
            (100200, 5, 198000, 0),
            (101200, 10, 1350000, 0),
            (1100100, 5, 199999, 0),
            (103800, 10, 7961000, 5),
        ];
        let raw = json!({"cache":{"replaced":{"userGame":[{"userId":1}],
            "userSvt":rows.iter().filter(|r|r.0!=1100100).map(|r|json!({"id":r.0,"svtId":r.0})).collect::<Vec<_>>(),
            "userSvtCollection":rows.iter().map(|r|json!({"svtId":r.0,"friendshipRank":r.1,"friendship":r.2,"friendshipExceedCount":r.3})).collect::<Vec<_>>()
        }}});
        let mut snapshot = AccountStore::new(dir.path().into())
            .import_snapshot(
                &raw.to_string(),
                crate::Server::Cn,
                ImportMetadata {
                    capture_id: "test".into(),
                    captured_at: 1,
                },
                &AccountCatalog::default(),
            )
            .unwrap();
        let last = snapshot
            .collections
            .iter_mut()
            .find(|c| c.svt_id == 103800)
            .unwrap();
        last.bond_level = Some(14);
        let calc = Calculator {
            rotation_target: None,
            base: 1000,
            bonuses: &Bonuses::default(),
            team: None,
            snapshot: Some(&snapshot),
            names: &HashMap::new(),
        };
        let ids = |goal, strategy| {
            Calculator {
                rotation_target: goal,
                ..calc
            }
            .candidates(None, strategy)
            .unwrap()
            .iter()
            .map(|r| r.atlas_id)
            .collect::<Vec<_>>()
        };
        assert_eq!(ids(None, Strategy::FastestSq), [100200, 100100, 103800]);
        assert_eq!(ids(None, Strategy::Efficiency), [103800, 100200, 100100]);
        assert_eq!(ids(Some(9), Strategy::Closest), [100100, 100200]);
        assert_eq!(ids(None, Strategy::Closest)[0], 103800);
        snapshot
            .collections
            .iter_mut()
            .find(|c| c.svt_id == 100100)
            .unwrap()
            .bond_level = Some(9);
        let calc = Calculator {
            rotation_target: Some(9),
            base: 1000,
            bonuses: &Bonuses::default(),
            team: None,
            snapshot: Some(&snapshot),
            names: &HashMap::new(),
        };
        for strategy in [Strategy::FastestSq, Strategy::Closest, Strategy::Efficiency] {
            let rows = calc.candidates(None, strategy).unwrap();
            assert_eq!(
                rows.iter().map(|r| r.atlas_id).collect::<Vec<_>>(),
                [100200]
            );
            assert!(Calculator {
                rotation_target: Some(10),
                ..calc
            }
            .candidates(None, strategy)
            .unwrap()
            .iter()
            .any(|r| r.atlas_id == 100100));
        }
    }
}
