//! One durable journal per profile. No journal entry by itself authorizes
//! input. Resumption also requires an uninterrupted lease sequence and live
//! checks of the device, plan, HUD, turn and each skill slot.
use super::*;
use crate::storage::{read_json_or_default, write_json_atomic};

mod evidence;
mod fingerprint;
mod skills;

pub(crate) use evidence::BattleFrame;
pub(crate) use fingerprint::{battle_fingerprint, BattleFingerprint, HUD_AREA};

pub(crate) const UNPROVEN: &str =
    "无法确认原战斗和技能进度，已保留现场；请先在游戏内手动打完本场或撤退回地图，再点「重新核对并继续」";
const JOURNAL: &str = "章节首通技能检查点";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AttemptIdentity {
    pub workflow: String,
    pub attempt: String,
    pub quest: u32,
    pub serial: String,
    pub project: String,
    pub selection_revision: u64,
    pub progress: u32,
    pub total: u32,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    #[default]
    Incomplete,
    InFlight,
    Confirmed,
    Missed,
    Sealed,
}

/// Old or partial JSON decodes to non-authorizing state. In particular, a
/// missing cursor cannot be interpreted as permission to replay skill zero.
#[derive(Default, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AttemptCheckpoint {
    version: u32,
    process: String,
    identity: Option<AttemptIdentity>,
    battle_generation: Option<u64>,
    phase: Phase,
    position: Option<(usize, usize)>,
    plan_digest: String,
    anchor: Option<BattleFingerprint>,
    next: Option<usize>,
    baselines: Vec<f64>,
}

fn process_instance() -> &'static str {
    static INSTANCE: OnceLock<String> = OnceLock::new();
    INSTANCE.get_or_init(|| uuid::Uuid::new_v4().to_string())
}

impl AttemptCheckpoint {
    fn valid_at(
        &self,
        key: &AttemptIdentity,
        generation: u64,
        offset: u64,
        phase: Phase,
        observed: &BattleFingerprint,
    ) -> bool {
        self.version == 1
            && self.process == process_instance()
            && self.identity.as_ref() == Some(key)
            && self.phase == phase
            && self
                .battle_generation
                .is_some_and(|n| n.wrapping_add(offset) == generation)
            && self.position.is_some()
            && self
                .next
                .is_some_and(|n| n < 9 && self.baselines.len() == n + 1)
            && self.baselines.iter().all(|n| (35.0..=255.0).contains(n))
            && self.anchor.as_ref() == Some(observed)
            && observed.has_turn()
            && self.plan_digest.len() == 64
    }
}

#[derive(Clone)]
pub(crate) enum CheckpointStore {
    File(PathBuf),
    #[cfg(test)]
    Memory(Arc<Mutex<AttemptCheckpoint>>),
}

impl CheckpointStore {
    fn load(&self) -> Result<AttemptCheckpoint, String> {
        match self {
            Self::File(path) => read_json_or_default(path, JOURNAL),
            #[cfg(test)]
            Self::Memory(state) => {
                use crate::sync_util::MutexExt;
                Ok(state.lock_or_recover().clone())
            }
        }
    }

    fn save(&self, value: &AttemptCheckpoint) -> Result<(), String> {
        match self {
            Self::File(path) => write_json_atomic(path, value, JOURNAL),
            #[cfg(test)]
            Self::Memory(state) => {
                use crate::sync_util::MutexExt;
                *state.lock_or_recover() = value.clone();
                Ok(())
            }
        }
    }

    pub(crate) fn start(
        &self,
        identity: AttemptIdentity,
        battle_generation: u64,
    ) -> AttemptSession {
        AttemptSession {
            store: self.clone(),
            expected_generation: battle_generation,
            resuming: false,
            resume_baseline: None,
            data: AttemptCheckpoint {
                version: 1,
                process: process_instance().into(),
                identity: Some(identity),
                battle_generation: Some(battle_generation),
                ..Default::default()
            },
        }
    }

    // A missed skill and the immediately following diagnostic lease must
    // agree. A crash, cancellation, or incomplete write never creates a seal.
    pub(crate) fn seal(
        &self,
        key: &AttemptIdentity,
        generation: u64,
        observed: &BattleFingerprint,
    ) -> Result<bool, String> {
        let mut data = self.load()?;
        if !data.valid_at(key, generation, 1, Phase::Missed, observed) {
            return Ok(false);
        }
        data.phase = Phase::Sealed;
        self.save(&data)?;
        Ok(true)
    }

    pub(crate) fn resume(
        &self,
        key: &AttemptIdentity,
        generation: u64,
        observed: &BattleFingerprint,
    ) -> Result<AttemptSession, String> {
        let data = self.load()?;
        if !data.valid_at(key, generation, 2, Phase::Sealed, observed) {
            return Err(UNPROVEN.into());
        }
        Ok(AttemptSession {
            store: self.clone(),
            data,
            resuming: true,
            resume_baseline: None,
            expected_generation: generation.wrapping_add(1),
        })
    }
}

pub(crate) struct AttemptSession {
    store: CheckpointStore,
    data: AttemptCheckpoint,
    expected_generation: u64,
    resuming: bool,
    resume_baseline: Option<f64>,
}

impl AttemptSession {
    pub(crate) fn is_resume(&self) -> bool {
        self.resuming
    }
    pub(crate) fn matches(&self, key: &AttemptIdentity) -> bool {
        self.data.identity.as_ref() == Some(key)
    }

    pub(crate) fn check_device(
        &self,
        serial: Option<&str>,
        selection_revision: u64,
        generation: u64,
    ) -> Result<(), String> {
        let id = self.data.identity.as_ref().ok_or(UNPROVEN)?;
        if serial != Some(id.serial.as_str())
            || id.serial.is_empty()
            || selection_revision != id.selection_revision
            || generation != self.expected_generation
        {
            return Err(UNPROVEN.into());
        }
        Ok(())
    }
}
