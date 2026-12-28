use super::{
    parse::{self, Mode, TABLES},
    *,
};
use crate::storage::{open_lock_file, read_json_or_default, write_json_atomic};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TableState {
    complete: bool,
    present_in_last_sync: bool,
    captured_at: Option<u64>,
    #[serde(default)]
    last_complete_at: Option<u64>,
    #[serde(default)]
    complete_trusted: bool,
    #[serde(default)]
    last_complete_revision: Option<u64>,
    rows: BTreeMap<String, Value>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    schema_version: u32,
    revision: u64,
    server: Server,
    account_id: String,
    source: SyncSource,
    tables: BTreeMap<String, TableState>,
    warnings: Vec<String>,
    /// The first and last state seen of each year; the game keeps running totals.
    #[serde(default)]
    year_marks: year_review::YearMarks,
}

pub(crate) struct AccountStore {
    root: PathBuf,
}
impl AccountStore {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn load(&self) -> Result<Option<Saved>, String> {
        let saved: Option<Saved> =
            read_json_or_default(&self.root.join("chaldea-account.json"), "本地迦勒底")?;
        if let Some(value) = &saved {
            if value.schema_version != 1 || value.account_id.is_empty() || value.revision == 0 {
                return Err("本地迦勒底数据版本或身份无效，已保留原文件".into());
            }
        }
        Ok(saved)
    }

    pub(crate) fn snapshot(&self) -> Result<Option<AccountSnapshot>, String> {
        self.load()?.map(|saved| snapshot(&saved)).transpose()
    }

    pub(crate) fn resource_counts(&self, server: Server) -> Result<AccountResourceCounts, String> {
        use super::resources::ResourceSnapshotStatus;
        let Some(saved) = self.load()? else {
            return Ok(AccountResourceCounts::unavailable(
                server,
                ResourceSnapshotStatus::NotSynced,
            ));
        };
        if saved.server != server {
            return Ok(AccountResourceCounts::unavailable(
                server,
                ResourceSnapshotStatus::ServerMismatch,
            ));
        }
        // Do not build or send the full servant/CE/quest workspace for a resource row.
        let mut masters: Vec<MasterInfo> = rows(&saved, "userGame")?;
        if masters.len() != 1 {
            return Err("本地御主资料不完整，暂时无法读取资源余量".into());
        }
        let captured_at = |table: &str| saved.tables.get(table).and_then(|table| table.captured_at);
        Ok(AccountResourceCounts::from_snapshot(
            server,
            &saved.source,
            captured_at("userItem"),
            captured_at("userGame"),
            &masters.remove(0),
            &rows(&saved, "userItem")?,
        ))
    }

    /// Everything the year review counts from; None until a sync brought the
    /// summon records of this server.
    pub(crate) fn year_records(
        &self,
        server: Server,
    ) -> Result<Option<year_review::Records>, String> {
        let Some(saved) = self.load()? else {
            return Ok(None);
        };
        if saved.server != server || !saved.tables.contains_key("userGacha") {
            return Ok(None);
        }
        let login: Vec<year_review::Login> = rows(&saved, "userLogin")?;
        Ok(Some(year_review::Records {
            gachas: rows(&saved, "userGacha")?,
            pickups: rows(&saved, "userGachaPickupCollateral")?,
            state: year_state(&saved.tables),
            login_days: login.into_iter().find_map(|row| row.login_days),
            marks: saved.year_marks.clone(),
            snapshot: snapshot(&saved)?,
        }))
    }

    /// The parser never returns arbitrary response fields. The only persisted
    /// JSON values below are its explicit business-field allowlist.
    pub(crate) fn import_snapshot(
        &self,
        raw: &str,
        server: Server,
        metadata: ImportMetadata,
        catalog: &AccountCatalog,
    ) -> Result<AccountSnapshot, String> {
        self.import_with_source(raw, server, catalog, |_, _| Ok(Some((metadata, true))))?
            .ok_or_else(|| "未提交抓包".into())
    }

    /// Decide whether to commit against the revision protected by the same
    /// cross-process lock as the actual merge. None means confirmation pending.
    pub(crate) fn import_with_source(
        &self,
        raw: &str,
        server: Server,
        catalog: &AccountCatalog,
        source: impl FnOnce(Option<&SyncSource>, u64) -> Result<Option<(ImportMetadata, bool)>, String>,
    ) -> Result<Option<AccountSnapshot>, String> {
        let parsed = parse::parse(raw)?;
        // A file lock covers read/merge/write across independent store instances.
        // Atomic rename also lets readers observe either complete version.
        let lock = open_lock_file(&self.root.join("chaldea-account.lock"))
            .map_err(|_| "无法打开本地迦勒底存储锁")?;
        lock.lock().map_err(|_| "无法取得本地迦勒底存储锁")?;
        let current = self.load()?;
        let Some((metadata, captured_at_trusted)) = source(
            current.as_ref().map(|s| &s.source),
            current.as_ref().map_or(0, |s| s.revision),
        )?
        else {
            return Ok(None);
        };
        if metadata.capture_id.is_empty() || metadata.captured_at == 0 {
            return Err("抓包来源或时间缺失；未更新本地资料".into());
        }
        if let Some(previous) = &current {
            if previous.server != server || previous.account_id != parsed.account_id {
                return Err(
                    "本账号配置已绑定另一位御主或服务器；请新建账号配置后同步，原资料未变".into(),
                );
            }
            // A save written before a table was kept takes it from the same capture.
            let has_new_table = parsed
                .patches
                .iter()
                .any(|patch| !previous.tables.contains_key(&patch.table));
            if previous.source.capture_id == metadata.capture_id && !has_new_table {
                return snapshot(previous).map(Some);
            }
            if metadata.captured_at < previous.source.captured_at {
                return Err("这份抓包早于已保存资料；未用旧快照覆盖新数据".into());
            }
        }
        let synced_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "系统时间无效")?
            .as_millis() as u64;
        let before = current.as_ref().and_then(|saved| year_state(&saved.tables));
        let mut next = current.unwrap_or_else(|| Saved {
            schema_version: 1,
            revision: 0,
            server,
            account_id: parsed.account_id.clone(),
            source: SyncSource {
                capture_id: String::new(),
                captured_at: 0,
                synced_at: 0,
                captured_at_trusted,
            },
            tables: BTreeMap::new(),
            warnings: vec![],
            year_marks: Default::default(),
        });
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or("本地资料版本号超出范围")?;
        next.warnings = parsed.warnings;
        for state in next.tables.values_mut() {
            state.present_in_last_sync = false;
        }
        for patch in parsed.patches {
            let table = next.tables.entry(patch.table.clone()).or_default();
            let mut rows = if patch.mode == Mode::Replace {
                BTreeMap::new()
            } else {
                table.rows.clone()
            };
            for (key, incoming) in patch.rows {
                if patch.mode == Mode::Delete {
                    rows.remove(&key);
                    continue;
                }
                let mut merged = table
                    .rows
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Map::new()));
                let Some(object) = merged.as_object_mut() else {
                    return Err("本地迦勒底记录结构无效，原文件未变".into());
                };
                let Some(incoming) = incoming.as_object() else {
                    return Err("账号解析结果无效，原文件未变".into());
                };
                object.extend(incoming.clone());
                let missing_identity = match patch.table.as_str() {
                    "userSvt" | "userSvtStorage" => !object.contains_key("svtId"),
                    "userEquip" => !object.contains_key("equipId"),
                    _ => false,
                };
                if missing_identity {
                    next.warnings.push(format!(
                        "{} 有未提供标准身份的新记录，未加入本地资料",
                        patch.table
                    ));
                    continue;
                }
                enrich(&patch.table, object, catalog);
                rows.insert(key, merged);
            }
            table.rows = rows;
            table.present_in_last_sync = true;
            table.captured_at = Some(metadata.captured_at);
            table.complete |= patch.mode == Mode::Replace;
            // Only a dated replacement can restore trust after an undated patch.
            if patch.mode == Mode::Replace || !captured_at_trusted {
                table.complete_trusted = captured_at_trusted;
                table.last_complete_at = captured_at_trusted.then_some(metadata.captured_at);
                table.last_complete_revision = captured_at_trusted.then_some(next.revision);
            }
        }
        next.source = SyncSource {
            capture_id: metadata.capture_id,
            captured_at: metadata.captured_at,
            synced_at,
            captured_at_trusted,
        };
        next.year_marks.pass(server, before, year_state(&next.tables));
        let result = snapshot(&next)?;
        write_json_atomic(
            &self.root.join("chaldea-account.json"),
            &Some(next),
            "本地迦勒底",
        )?;
        Ok(Some(result))
    }
}

/// What a year review counts from, dated by its oldest table: a sync that brought
/// only some tables must not pass the others off as current.
fn year_state(tables: &BTreeMap<String, TableState>) -> Option<year_review::State> {
    let mut captured_at = u64::MAX;
    for name in ["userGacha", "userSvtCollection", "userQuest"] {
        let table = tables
            .get(name)
            .filter(|table| table.complete && table.complete_trusted)?;
        captured_at = captured_at.min(table.captured_at?);
    }
    let rows = |table: &str| tables.get(table).into_iter().flat_map(|table| &table.rows);
    let column = |table: &str, field: &str| -> BTreeMap<u32, u64> {
        rows(table)
            .filter_map(|(key, row)| Some((key.parse().ok()?, row.get(field)?.as_u64()?)))
            .collect()
    };
    let copies = column("userSvtCollection", "copiesObtained");
    // A missing count is not zero: subtracting it would make old copies new.
    if copies.len() != tables["userSvtCollection"].rows.len() {
        return None;
    }
    let mut clears = column("userQuest", "clearCount");
    clears.retain(|quest, _| year_review::counts_quest(*quest));
    let paid = column("userSvtCoin", "createdAt");
    let updated = column("userSvtCoin", "updatedAt");
    Some(year_review::State {
        captured_at,
        copies,
        pulls: column("userGacha", "pulls"),
        pickups: column("userGachaPickupCollateral", "obtained"),
        clears,
        // Coins tell servants from the craft essences sharing the table.
        cards: rows("userSvt")
            .chain(rows("userSvtStorage"))
            .filter_map(|(_, row)| {
                let svt_id = u32::try_from(row.get("svtId")?.as_u64()?).ok()?;
                let created_at = row.get("createdAt")?.as_u64()?;
                paid.contains_key(&svt_id).then_some((svt_id, created_at))
            })
            .collect(),
        coins: paid
            .iter()
            .map(|(id, first)| (*id, *first, updated.get(id).copied().unwrap_or(*first)))
            .collect(),
    })
}

fn enrich(table: &str, row: &mut Map<String, Value>, catalog: &AccountCatalog) {
    if matches!(table, "userSvt" | "userSvtStorage") {
        if let Some(info) = row
            .get("svtId")
            .and_then(Value::as_u64)
            .and_then(|id| u32::try_from(id).ok())
            .and_then(|id| catalog.cards.get(&id))
        {
            row.insert("kind".into(), serde_json::to_value(info.kind).unwrap());
            row.insert("name".into(), info.name.clone().into());
            row.insert(
                "collectionNo".into(),
                info.collection_no.map(Value::from).unwrap_or(Value::Null),
            );
        }
    } else if table == "userItem" {
        if let Some(name) = row
            .get("itemId")
            .and_then(Value::as_u64)
            .and_then(|id| u32::try_from(id).ok())
            .and_then(|id| catalog.items.get(&id))
        {
            row.insert("name".into(), name.clone().into());
        }
    }
}

fn with_arrays(mut value: Value, table: &str) -> Value {
    let Some(row) = value.as_object_mut() else {
        return value;
    };
    if matches!(table, "userSvt" | "userSvtStorage" | "userSvtGrand") {
        let skills = (1..=3)
            .map(|i| {
                row.get(&format!("skill{i}"))
                    .cloned()
                    .unwrap_or(Value::Null)
            })
            .collect();
        row.insert("skillLevels".into(), Value::Array(skills));
    }
    if table == "userSvtGrand" {
        let equipment = (1..=3)
            .map(|i| {
                row.get(&format!("equipment{i}"))
                    .cloned()
                    .unwrap_or(Value::Null)
            })
            .collect();
        row.insert("equipment".into(), Value::Array(equipment));
    }
    value
}
fn rows<T: serde::de::DeserializeOwned>(saved: &Saved, table: &str) -> Result<Vec<T>, String> {
    saved
        .tables
        .get(table)
        .into_iter()
        .flat_map(|table| table.rows.values())
        .map(|row| {
            serde_json::from_value(with_arrays(row.clone(), table))
                .map_err(|_| format!("本地迦勒底 {table} 记录格式错误；原文件未变"))
        })
        .collect()
}
fn snapshot(saved: &Saved) -> Result<AccountSnapshot, String> {
    let mut masters: Vec<MasterInfo> = rows(saved, "userGame")?;
    if masters.len() != 1 {
        return Err("本地御主资料不完整；未更新资料".into());
    }
    let mut cards: Vec<OwnedCard> = rows(saved, "userSvt")?;
    cards.extend(rows::<OwnedCard>(saved, "userSvtStorage")?);
    let mut identities = std::collections::HashSet::new();
    if cards
        .iter()
        .any(|card| !identities.insert(&card.instance_id))
    {
        return Err("同一实例同时出现在持有栏和保管室，无法安全合并；原资料未变".into());
    }
    let sections = TABLES
        .iter()
        .map(|name| {
            let state = saved.tables.get(*name);
            let complete_captured_at = state
                .filter(|s| s.complete && s.complete_trusted)
                .and_then(|s| s.last_complete_at);
            SectionStatus {
                name: (*name).into(),
                complete: state.is_some_and(|s| s.complete),
                present_in_last_sync: state.is_some_and(|s| s.present_in_last_sync),
                rows: state.map_or(0, |s| s.rows.len()),
                captured_at: state.and_then(|s| s.captured_at),
                complete_captured_at,
                trusted_timestamp: complete_captured_at.is_some(),
            }
        })
        .collect();
    Ok(AccountSnapshot {
        schema_version: saved.schema_version,
        revision: saved.revision,
        server: saved.server,
        account_id: saved.account_id.clone(),
        master: masters.remove(0),
        source: saved.source.clone(),
        sections,
        cards,
        collections: rows(saved, "userSvtCollection")?,
        append_unlocks: rows(saved, "userSvtAppendPassiveSkill")?,
        append_levels: rows(saved, "userSvtAppendPassiveSkillLv")?,
        coins: rows(saved, "userSvtCoin")?,
        grand_servants: rows(saved, "userSvtGrand")?,
        items: rows(saved, "userItem")?,
        mystic_codes: rows(saved, "userEquip")?,
        quests: rows(saved, "userQuest")?,
        warnings: saved.warnings.clone(),
    })
}

#[cfg(test)]
#[test]
fn legacy_complete_table_needs_a_trusted_replacement_even_after_a_dated_delta() {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    let metadata = |time: u64| ImportMetadata {
        capture_id: time.to_string(),
        captured_at: time,
    };
    let catalog = AccountCatalog::default();
    store.import_snapshot(
        r#"{"cache":{"replaced":{"userGame":[{"userId":1}],"userQuest":[{"questId":101,"clearNum":1}]}}}"#,
        Server::Cn, metadata(10), &catalog,
    ).unwrap();
    let file = root.path().join("chaldea-account.json");
    let mut legacy: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    legacy["source"]
        .as_object_mut()
        .unwrap()
        .remove("capturedAtTrusted");
    for table in legacy["tables"].as_object_mut().unwrap().values_mut() {
        table.as_object_mut().unwrap().remove("lastCompleteAt");
        table.as_object_mut().unwrap().remove("completeTrusted");
        table
            .as_object_mut()
            .unwrap()
            .remove("lastCompleteRevision");
    }
    std::fs::write(&file, serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert!(
        store
            .snapshot()
            .unwrap()
            .unwrap()
            .source
            .captured_at_trusted
    );
    store.import_snapshot(
        r#"{"cache":{"updated":{"userGame":[{"userId":1}],"userQuest":[{"questId":101,"clearNum":2}]}}}"#,
        Server::Cn, metadata(30), &catalog,
    ).unwrap();
    let snapshot = store.snapshot().unwrap().unwrap();
    let quests = snapshot
        .sections
        .iter()
        .find(|s| s.name == "userQuest")
        .unwrap();
    assert!(quests.complete && !quests.trusted_timestamp);
    assert_eq!(
        (quests.captured_at, quests.complete_captured_at),
        (Some(30), None)
    );
    store.import_snapshot(
        r#"{"cache":{"replaced":{"userGame":[{"userId":1}],"userQuest":[{"questId":101,"clearNum":2}]}}}"#,
        Server::Cn, metadata(40), &catalog,
    ).unwrap();
    let saved = store.load().unwrap().unwrap();
    let table = &saved.tables["userQuest"];
    assert!(table.complete_trusted);
    assert_eq!(table.last_complete_at, Some(40));
    assert_eq!(table.last_complete_revision, Some(3));
}
