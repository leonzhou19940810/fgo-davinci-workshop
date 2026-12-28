//! Yearly summary of one synced account: summons, five-star copies, grand duels.
//!
//! The game keeps no summon log, so a year's five-star copies are put together
//! from what it does keep: the rate-up counter of every banner, one guaranteed
//! copy per paid summon, and cards and servants new that year. A copy that came
//! off-banner and was fused into an older servant leaves no trace there, so that
//! count is a minimum. From the first sync on, running totals tell exactly.
use super::AccountSnapshot;
use crate::Server;
use chrono::{DateTime, Datelike};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

/// Records of one summon share a timestamp; allow for a slow write.
const SAME_SUMMON_SECONDS: u64 = 5;
/// Mash and Solomon are given, never summoned.
const GIVEN_SERVANTS: [u32; 2] = [800100, 2801200];
/// Friend-point banners have two-digit ids in every region.
pub(crate) const FIRST_STONE_GACHA: u32 = 100;
const SHOWN_BANNERS: usize = 4;
/// Far beyond any real year; keeps a damaged import from exhausting memory.
const MOST_PAIRED: u64 = 512;
/// An older sync would push too much of the past year into the new one.
const START_MAX_AGE_SECONDS: u64 = 31 * 86400;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GachaRecord {
    pub gacha_id: u32,
    #[serde(default)]
    pub pulls: u64,
    #[serde(default)]
    pub created_at: u64,
}
/// How often the rate-up five-star of one banner came, fused copies included.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PickupRecord {
    pub group_id: u32,
    #[serde(default)]
    pub obtained: u64,
    #[serde(default)]
    pub created_at: u64,
}
type Counts = BTreeMap<u32, u64>;

/// The account at one sync: everything the game only ever counts up, by servant,
/// banner, counter and quest, and the dates that place copies in a year.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    /// Milliseconds, like every capture time.
    pub captured_at: u64,
    pub copies: Counts,
    pub pulls: Counts,
    pub pickups: Counts,
    pub clears: Counts,
    /// Held copies with the second they came; fusing one removes it for good.
    #[serde(default)]
    pub cards: Vec<(u32, u64)>,
    /// Servant, first coins, latest coins.
    #[serde(default)]
    pub coins: Vec<(u32, u64, u64)>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct YearMarks {
    first: BTreeMap<i32, State>,
    last: BTreeMap<i32, State>,
}
impl YearMarks {
    /// Keep the first state of a new year, and the last one of the year it left.
    pub(crate) fn pass(&mut self, server: Server, before: Option<State>, now: Option<State>) {
        let Some(now) = now else {
            return;
        };
        let year_of = |state: &State| server_date(server, state.captured_at / 1000).year;
        let year = year_of(&now);
        if let Some(before) = before.filter(|before| year_of(before) < year) {
            let mut before = before;
            // Only totals are read from a year's end.
            before.cards.clear();
            before.coins.clear();
            self.last.insert(year_of(&before), before);
        }
        self.first.entry(year).or_insert(now);
    }
    /// The old year's last state, if recent enough to be the new year's start.
    fn start(&self, server: Server, year: i32) -> Option<&State> {
        self.last.get(&(year - 1)).filter(|state| {
            let later = (state.captured_at / 1000).saturating_add(START_MAX_AGE_SECONDS);
            server_date(server, later).year >= year
        })
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Login {
    pub login_days: Option<u64>,
}
pub(crate) struct Records {
    pub gachas: Vec<GachaRecord>,
    pub pickups: Vec<PickupRecord>,
    pub login_days: Option<u64>,
    pub marks: YearMarks,
    /// None when the counting tables are not all whole.
    pub state: Option<State>,
    pub snapshot: AccountSnapshot,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum GachaKind {
    Stone,
    /// Lucky bags and other paid ten-pulls with a guaranteed five-star.
    Paid,
    FriendPoint,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct GachaFact {
    pub kind: GachaKind,
    pub featured: Vec<u32>,
}
#[derive(Clone, Debug)]
pub(crate) struct ServantFact {
    pub name: String,
    pub rarity: u32,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub(crate) struct Luck {
    pub rate: f64,
    pub grade: &'static str,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Banner {
    #[serde(skip)]
    pub svt_id: u32,
    pub name: String,
    pub pulls: u64,
    pub got: u64,
    pub portrait: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct GrandClass {
    #[serde(skip)]
    pub svt_id: Option<u32>,
    pub label: String,
    pub count: u64,
    pub portrait: Option<String>,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Pillar {
    pub name: String,
    pub count: u64,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Roster {
    pub owned: usize,
    pub five_stars: usize,
    pub level120: usize,
    pub level100: usize,
    pub bond10: usize,
    pub bond15: usize,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct YearReview {
    pub year: i32,
    pub years: u32,
    pub name: Option<String>,
    pub level: Option<u64>,
    pub joined: Option<Date>,
    pub login_days: Option<u64>,
    pub pulls: u64,
    pub five_stars: u64,
    pub luck: Option<Luck>,
    pub life_pulls: u64,
    pub life_five_stars: u64,
    pub life_luck: Option<Luck>,
    pub banners: Vec<Banner>,
    /// Duels and pillars before this app kept yearly totals cannot be split by year.
    pub quests_lifetime: bool,
    pub grand_total: u64,
    pub grand: Vec<GrandClass>,
    pub pillar_total: u64,
    pub pillars: Vec<Pillar>,
    pub roster: Roster,
    pub captured_at: u64,
}

/// The calendar day on the server's own clock.
pub(crate) fn server_date(server: Server, seconds: u64) -> Date {
    let hours = if server == Server::Jp { 9 } else { 8 };
    let day = i64::try_from(seconds)
        .ok()
        .and_then(|seconds| DateTime::from_timestamp(seconds.checked_add(hours * 3600)?, 0))
        .unwrap_or_default();
    Date {
        year: day.year(),
        month: day.month(),
        day: day.day(),
    }
}

/// One guaranteed copy per paid summon says nothing about luck, so both sides
/// leave it out. The steps follow the ones players know from Chaldea.
fn luck(five_stars: u64, pulls: u64, guaranteed: u64) -> Option<Luck> {
    let rolls = pulls.checked_sub(guaranteed).filter(|rolls| *rolls > 0)?;
    let rate = five_stars.saturating_sub(guaranteed) as f64 / rolls as f64 * 100.0;
    let rate = (rate * 100.0).round() / 100.0;
    let grade = match rate {
        r if r >= 1.25 => "冠位欧皇",
        r if r >= 1.15 => "欧皇",
        r if r >= 1.05 => "中庸",
        r if r >= 1.0 => "略非",
        r if r >= 0.85 => "非酋",
        _ => "酋长",
    };
    Some(Luck { rate, grade })
}

#[derive(Deserialize)]
struct Quests {
    grand: Vec<GrandQuests>,
    pillars: Vec<PillarQuests>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GrandQuests {
    graph_id: u32,
    label: String,
    /// One stage is listed under several ids that all carry the same count.
    quests: Vec<Vec<u32>>,
}
#[derive(Deserialize)]
struct PillarQuests {
    name: String,
    quests: Vec<u32>,
}
fn quests() -> &'static Quests {
    static QUESTS: OnceLock<Quests> = OnceLock::new();
    QUESTS.get_or_init(|| {
        serde_json::from_str(include_str!("../resources/year_review_quests.json"))
            .expect("bundled year review quests")
    })
}

pub(crate) fn counts_quest(quest_id: u32) -> bool {
    static COUNTED: OnceLock<HashSet<u32>> = OnceLock::new();
    COUNTED
        .get_or_init(|| {
            let grand = quests().grand.iter().flat_map(|class| class.quests.iter().flatten());
            let pillars = quests().pillars.iter().flat_map(|pillar| &pillar.quests);
            grand.chain(pillars).copied().collect()
        })
        .contains(&quest_id)
}

fn value(totals: &Counts, id: u32) -> u64 {
    totals.get(&id).copied().unwrap_or(0)
}

/// How many unnamed copies can each be one of the unexplained new cards.
/// Pairing them up one by one, re-seating earlier ones when needed, makes the
/// answer the largest possible and independent of order.
fn explained(copies: &[Vec<u32>], spare: &BTreeMap<u32, u64>) -> u64 {
    let cards: Vec<u32> = spare
        .iter()
        .flat_map(|(id, count)| {
            let count = usize::try_from(*count).unwrap_or(usize::MAX).min(copies.len());
            std::iter::repeat_n(*id, count)
        })
        .collect();
    fn seat(
        copy: usize,
        copies: &[Vec<u32>],
        cards: &[u32],
        taken: &mut [Option<usize>],
        tried: &mut [bool],
    ) -> bool {
        for card in 0..cards.len() {
            let fits = copies[copy].is_empty() || copies[copy].contains(&cards[card]);
            if !fits || tried[card] {
                continue;
            }
            tried[card] = true;
            if taken[card].is_none_or(|other| seat(other, copies, cards, taken, tried)) {
                taken[card] = Some(copy);
                return true;
            }
        }
        false
    }
    let mut taken = vec![None; cards.len()];
    (0..copies.len())
        .filter(|copy| seat(*copy, copies, &cards, &mut taken, &mut vec![false; cards.len()]))
        .count() as u64
}

struct Counter<'a> {
    server: Server,
    year: i32,
    records: &'a Records,
    /// When the year began, if a sync was close enough to tell.
    start: Option<&'a State>,
    /// The first sync within the year.
    first: Option<&'a State>,
    /// When the year ended, or now.
    end: &'a State,
    gachas: &'a HashMap<u32, GachaFact>,
    servants: &'a HashMap<u32, ServantFact>,
}

impl Counter<'_> {
    /// This year's share of a banner's running total.
    fn share(&self, pick: fn(&State) -> &Counts, id: u32, created_at: u64) -> u64 {
        let now = value(pick(self.end), id);
        let since = |state: &State| now.saturating_sub(value(pick(state), id));
        match (self.start, self.first) {
            (Some(start), _) => since(start),
            // Without a start, the first pull's date places a banner in a year.
            _ if self.in_year(created_at) => now,
            // An older banner still shows what came after the first sync.
            (None, Some(first)) => since(first),
            (None, None) => 0,
        }
    }
    fn year_pulls(&self, gacha: &GachaRecord) -> u64 {
        self.share(|state| &state.pulls, gacha.gacha_id, gacha.created_at)
    }
    fn in_year(&self, seconds: u64) -> bool {
        seconds > 0 && server_date(self.server, seconds).year == self.year
    }
    fn five_star(&self, svt_id: u32) -> bool {
        !GIVEN_SERVANTS.contains(&svt_id)
            && self.servants.get(&svt_id).is_some_and(|s| s.rarity == 5)
    }
    fn kind(&self, gacha: &GachaRecord) -> GachaKind {
        if gacha.gacha_id < FIRST_STONE_GACHA {
            return GachaKind::FriendPoint;
        }
        // Banners older than the public catalogue were all stone banners.
        self.gachas
            .get(&gacha.gacha_id)
            .map_or(GachaKind::Stone, |fact| fact.kind)
    }
    fn featured(&self, gacha_id: u32) -> Vec<u32> {
        self.gachas.get(&gacha_id).map_or_else(Vec::new, |fact| {
            fact.featured
                .iter()
                .copied()
                .filter(|id| self.five_star(*id))
                .collect()
        })
    }
    /// The counter row and the banner row are written by the same first summon.
    fn banner_of(&self, pickup: &PickupRecord) -> Option<&GachaRecord> {
        self.records
            .gachas
            .iter()
            .filter(|gacha| self.kind(gacha) == GachaKind::Stone)
            .map(|gacha| (gacha.created_at.abs_diff(pickup.created_at), gacha))
            .filter(|(gap, _)| *gap <= SAME_SUMMON_SECONDS)
            .min_by_key(|(gap, _)| *gap)
            .map(|(_, gacha)| gacha)
    }

    /// Whose copy a paid summon gave, when the account still shows it.
    fn paid_copy(&self, gacha: &GachaRecord, state: &State) -> Option<u32> {
        let featured = self.featured(gacha.gacha_id);
        let possible =
            |id: u32| self.five_star(id) && (featured.is_empty() || featured.contains(&id));
        let same_moment = |at: u64| at.abs_diff(gacha.created_at) <= SAME_SUMMON_SECONDS;
        // A fused copy still paid out coins at that moment.
        let cards = state.cards.iter().copied();
        let coins = state.coins.iter().map(|(id, _, latest)| (*id, *latest));
        let found = cards
            .chain(coins)
            .find(|(id, at)| possible(*id) && same_moment(*at));
        if let Some((id, _)) = found {
            return Some(id);
        }
        let mut fused = featured.iter().copied().filter(|id| {
            let paid_since = state
                .coins
                .iter()
                .any(|(coin, _, latest)| coin == id && *latest >= gacha.created_at);
            value(&state.copies, *id) > 1 && paid_since
        });
        let only = fused.next()?;
        fused.next().is_none().then_some(only)
    }

    /// Copies the account itself shows as new this year. Without `whole` the
    /// totals may hold copies of the next year already.
    fn seen(&self, state: &State, whole: bool) -> Counts {
        let mut seen = Counts::new();
        let mut held_before: HashSet<u32> = HashSet::new();
        for (id, at) in &state.cards {
            if self.five_star(*id) && self.in_year(*at) {
                *seen.entry(*id).or_default() += 1;
            }
            if server_date(self.server, *at).year < self.year {
                held_before.insert(*id);
            }
        }
        if !whole {
            return seen;
        }
        // The collection row dates from first sight, the first coins from the first
        // summon: with no older card left, every copy so far is new.
        for (id, first, _) in &state.coins {
            if self.five_star(*id) && self.in_year(*first) && !held_before.contains(id) {
                let count = seen.entry(*id).or_default();
                *count = value(&state.copies, *id).max(*count);
            }
        }
        seen
    }

    /// The least number of five-star copies that explains what is on record.
    fn evidence(&self, state: &State, whole: bool) -> u64 {
        let mut named: Counts = Counts::new();
        // Copies known to have come, but not whose they were.
        let mut unnamed: Vec<(Vec<u32>, u64)> = vec![];
        for pickup in &self.records.pickups {
            let obtained = value(&state.pickups, pickup.group_id);
            if obtained == 0 || !self.in_year(pickup.created_at) {
                continue;
            }
            let featured = self
                .banner_of(pickup)
                .map_or_else(Vec::new, |gacha| self.featured(gacha.gacha_id));
            match featured[..] {
                [only] => {
                    let count = named.entry(only).or_default();
                    *count = count.saturating_add(obtained);
                }
                _ => unnamed.push((featured, obtained)),
            }
        }
        for gacha in &self.records.gachas {
            if self.kind(gacha) != GachaKind::Paid
                || value(&state.pulls, gacha.gacha_id) == 0
                || !self.in_year(gacha.created_at)
            {
                continue;
            }
            match self.paid_copy(gacha, state) {
                Some(svt_id) => {
                    let count = named.entry(svt_id).or_default();
                    *count = count.saturating_add(1);
                }
                None => unnamed.push((self.featured(gacha.gacha_id), 1)),
            }
        }
        let seen = self.seen(state, whole);
        let mut total: u64 = named.values().fold(0, |sum, count| sum.saturating_add(*count));
        // New cards nothing above explains; an unnamed copy may be one of them.
        let mut spare: Counts = Counts::new();
        for (id, count) in seen {
            let extra = count.saturating_sub(value(&named, id));
            total = total.saturating_add(extra);
            spare.insert(id, extra);
        }
        let room = spare.values().fold(0u64, |sum, count| sum.saturating_add(*count));
        let mut single: Vec<Vec<u32>> = vec![];
        for (featured, copies) in unnamed {
            // More of one banner than there are spare cards can never be explained.
            let checked = copies
                .min(room)
                .min(MOST_PAIRED.saturating_sub(single.len() as u64));
            total = total.saturating_add(copies);
            for _ in 0..checked {
                single.push(featured.clone());
            }
        }
        total - explained(&single, &spare)
    }

    fn five_star_gains(&self, since: &State) -> u64 {
        self.end
            .copies
            .iter()
            .filter(|(id, _)| self.five_star(**id))
            .map(|(id, now)| now.saturating_sub(value(&since.copies, *id)))
            .fold(0, u64::saturating_add)
    }

    fn banners(&self) -> Vec<Banner> {
        let mut got: HashMap<u32, u64> = HashMap::new();
        for pickup in &self.records.pickups {
            if let Some(gacha) = self.banner_of(pickup) {
                let count = got.entry(gacha.gacha_id).or_default();
                *count = count.saturating_add(self.share(
                    |state| &state.pickups,
                    pickup.group_id,
                    pickup.created_at,
                ));
            }
        }
        let mut banners: Vec<(u32, Banner)> = self
            .records
            .gachas
            .iter()
            .filter(|gacha| self.kind(gacha) == GachaKind::Stone && self.year_pulls(gacha) > 0)
            .filter_map(|gacha| {
                let svt_id = *self.featured(gacha.gacha_id).first()?;
                let banner = Banner {
                    svt_id,
                    name: self.servants.get(&svt_id)?.name.clone(),
                    pulls: self.year_pulls(gacha),
                    got: got.get(&gacha.gacha_id).copied().unwrap_or(0),
                    portrait: None,
                };
                Some((gacha.gacha_id, banner))
            })
            .collect();
        banners.sort_by_key(|(id, banner)| (std::cmp::Reverse(banner.pulls), *id));
        banners.truncate(SHOWN_BANNERS);
        banners.into_iter().map(|(_, banner)| banner).collect()
    }
}

/// `captured_at` decides the year: a sync in January still tells the old one.
pub(crate) fn compute(
    server: Server,
    records: &Records,
    gachas: &HashMap<u32, GachaFact>,
    servants: &HashMap<u32, ServantFact>,
) -> YearReview {
    let snapshot = &records.snapshot;
    let captured_at = snapshot.source.captured_at;
    let today = server_date(server, captured_at / 1000);
    let joined = snapshot
        .master
        .created_at
        .filter(|at| *at > 0)
        .map(|at| server_date(server, at));
    let year = match joined {
        _ if today.month > 1 => today.year,
        Some(joined) if joined.year == today.year => today.year,
        _ => today.year - 1,
    };
    let years = joined.map_or(0, |joined| {
        let birthday_ahead = (today.month, today.day) < (joined.month, joined.day);
        u32::try_from(today.year - joined.year - i32::from(birthday_ahead)).unwrap_or(0)
    });
    // Tables that never came whole still show today's counts.
    let now = records.state.clone().unwrap_or_else(|| State {
        captured_at,
        pulls: records.gachas.iter().map(|row| (row.gacha_id, row.pulls)).collect(),
        pickups: records.pickups.iter().map(|row| (row.group_id, row.obtained)).collect(),
        clears: snapshot
            .quests
            .iter()
            .map(|row| (row.quest_id, row.clear_count.unwrap_or(0)))
            .collect(),
        ..State::default()
    });
    // Told in January, the year ends with its own last sync.
    let year_end = (today.year > year)
        .then(|| records.marks.last.get(&year))
        .flatten();
    let counter = Counter {
        server,
        year,
        records,
        start: records.marks.start(server, year),
        first: records.marks.first.get(&year),
        end: year_end.unwrap_or(&now),
        gachas,
        servants,
    };
    let (mut pulls, mut paid, mut life_pulls, mut life_paid) = (0, 0, 0, 0);
    for gacha in &records.gachas {
        let kind = counter.kind(gacha);
        if kind == GachaKind::FriendPoint || gacha.pulls == 0 {
            continue;
        }
        let guaranteed = u64::from(kind == GachaKind::Paid);
        life_pulls = gacha.pulls.saturating_add(life_pulls);
        life_paid += guaranteed;
        let this_year = counter.year_pulls(gacha);
        if this_year > 0 {
            pulls = this_year.saturating_add(pulls);
            paid += guaranteed;
        }
    }
    let owned: Vec<_> = snapshot
        .collections
        .iter()
        .filter(|row| row.status == Some(2) && servants.contains_key(&row.svt_id))
        .collect();
    let life_five_stars = owned
        .iter()
        .filter(|row| counter.five_star(row.svt_id))
        .map(|row| row.copies_obtained.unwrap_or(0))
        .fold(0, u64::saturating_add);
    let five_stars = match (counter.start, counter.first) {
        (Some(start), _) => counter.five_star_gains(start),
        // What the first sync showed, then what the totals gained since.
        (None, Some(first)) => counter
            .evidence(first, true)
            .saturating_add(counter.five_star_gains(first)),
        (None, None) => counter.evidence(&now, today.year == year),
    };
    let clears = |id: &u32| {
        let before = counter.start.map_or(0, |start| value(&start.clears, *id));
        value(&counter.end.clears, *id).saturating_sub(before)
    };
    let grand: Vec<GrandClass> = quests()
        .grand
        .iter()
        .map(|class| GrandClass {
            svt_id: snapshot
                .grand_servants
                .iter()
                .find(|row| row.graph_id == class.graph_id)
                .and_then(|row| row.svt_id),
            label: class.label.clone(),
            count: class
                .quests
                .iter()
                .map(|same| same.iter().map(clears).max().unwrap_or(0))
                .fold(0, u64::saturating_add),
            portrait: None,
        })
        .collect();
    let mut pillars: Vec<Pillar> = quests()
        .pillars
        .iter()
        .map(|pillar| Pillar {
            name: pillar.name.clone(),
            count: pillar.quests.iter().map(clears).fold(0, u64::saturating_add),
        })
        .filter(|pillar| pillar.count > 0)
        .collect();
    pillars.sort_by_key(|pillar| std::cmp::Reverse(pillar.count));

    let at_level = |level: u64| {
        snapshot
            .cards
            .iter()
            .filter(|card| servants.contains_key(&card.svt_id))
            .filter(|card| card.level.unwrap_or(0) >= level)
            .map(|card| card.svt_id)
            .collect::<HashSet<_>>()
            .len()
    };
    let at_bond = |level: u64| {
        owned
            .iter()
            .filter(|row| row.bond_level.unwrap_or(0) >= level)
            .count()
    };
    YearReview {
        year,
        years,
        name: snapshot.master.name.clone(),
        level: snapshot.master.level,
        joined,
        login_days: records.login_days,
        pulls,
        five_stars,
        luck: luck(five_stars, pulls, paid),
        life_pulls,
        life_five_stars,
        life_luck: luck(life_five_stars, life_pulls, life_paid),
        banners: counter.banners(),
        quests_lifetime: counter.start.is_none(),
        grand_total: grand.iter().map(|class| class.count).fold(0, u64::saturating_add),
        grand,
        pillar_total: pillars.iter().map(|pillar| pillar.count).fold(0, u64::saturating_add),
        pillars,
        roster: Roster {
            owned: owned.len(),
            five_stars: owned
                .iter()
                .filter(|row| servants[&row.svt_id].rarity == 5)
                .count(),
            level120: at_level(120),
            level100: at_level(100),
            bond10: at_bond(10),
            bond15: at_bond(15),
        },
        captured_at,
    }
}

#[cfg(test)]
#[path = "tests/year_review.rs"]
mod tests;
