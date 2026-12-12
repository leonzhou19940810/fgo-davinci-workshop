//! Profile + ADB-serial scoped ledger of confirmed claimed first-clear free quests.
//!
//! Claiming a free quest's first-clear Saint Quartz reward is irreversible in FGO,
//! so caching confirmed `reward_claimed == Some(true)` quest IDs lets multi-chapter
//! queues skip already-verified quests immediately without re-panning every map.
//! Callers can opt out via `ignore_ledger = true` (e.g. after switching accounts on
//! the same emulator serial).

use crate::storage::{read_json_or_default, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const LEDGER_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FirstClearLedger {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    by_serial: BTreeMap<String, Vec<u32>>,
}

fn default_version() -> u32 {
    LEDGER_VERSION
}

fn serial_key(serial: Option<&str>) -> Option<&str> {
    serial.map(str::trim).filter(|s| !s.is_empty())
}

pub(super) fn ledger_path(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::profile_data_dir(app).join("first-clear-ledger.json")
}

pub(super) fn load_claimed_set_from(path: &Path, serial: Option<&str>) -> HashSet<u32> {
    let Some(key) = serial_key(serial) else {
        return HashSet::new();
    };
    let ledger: FirstClearLedger = match read_json_or_default(path, "首通已领台账") {
        Ok(ledger) => ledger,
        Err(err) => {
            eprintln!("[first-clear-ledger] 读取失败，回退现场核对（未覆盖原文件）：{err}");
            return HashSet::new();
        }
    };
    ledger
        .by_serial
        .get(key)
        .into_iter()
        .flatten()
        .copied()
        .collect()
}

pub(super) fn record_claimed_at(
    path: &Path,
    serial: Option<&str>,
    quest_id: u32,
) -> Result<(), String> {
    let Some(key) = serial_key(serial) else {
        return Ok(());
    };
    if quest_id == 0 {
        return Ok(());
    }
    let mut ledger: FirstClearLedger = read_json_or_default(path, "首通已领台账")?;
    ledger.version = LEDGER_VERSION;
    let entry = ledger.by_serial.entry(key.to_string()).or_default();
    if !entry.contains(&quest_id) {
        entry.push(quest_id);
        entry.sort_unstable();
        write_json_atomic(path, &ledger, "首通已领台账")?;
    }
    Ok(())
}

pub(crate) fn load_claimed_for_app(
    app: &crate::ProfileApp,
    serial: Option<&str>,
) -> HashSet<u32> {
    load_claimed_set_from(&ledger_path(app), serial)
}

pub(super) fn record_claimed_for_app(
    app: &crate::ProfileApp,
    serial: Option<&str>,
    quest_id: u32,
) {
    if let Err(err) = record_claimed_at(&ledger_path(app), serial, quest_id) {
        eprintln!("[first-clear-ledger] 写入失败，已保留原文件：{err}");
    }
}
