use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub(super) const TABLES: [&str; 14] = [
    "userGame",
    "userSvt",
    "userSvtStorage",
    "userSvtCollection",
    "userSvtAppendPassiveSkill",
    "userSvtAppendPassiveSkillLv",
    "userSvtCoin",
    "userSvtGrand",
    "userItem",
    "userEquip",
    "userQuest",
    "userGacha",
    "userGachaPickupCollateral",
    "userLogin",
];
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Replace,
    Update,
    Delete,
}
pub(super) struct Patch {
    pub table: String,
    pub mode: Mode,
    pub rows: Vec<(String, Value)>,
}
pub(super) struct Parsed {
    pub account_id: String,
    pub patches: Vec<Patch>,
    pub warnings: Vec<String>,
}

fn integer(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}
fn signed(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}
fn identifier(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let clean = text.trim_start_matches('0');
    (!clean.is_empty()).then(|| clean.to_owned())
}
fn id32(value: &Value) -> Option<u32> {
    u32::try_from(integer(value)?).ok().filter(|v| *v > 0)
}

fn numeric(
    source: &Map<String, Value>,
    out: &mut Map<String, Value>,
    from: &str,
    to: &str,
) -> Result<(), ()> {
    if let Some(value) = source.get(from).filter(|v| !v.is_null()) {
        out.insert(to.into(), integer(value).ok_or(())?.into());
    }
    Ok(())
}
fn signed_field(
    source: &Map<String, Value>,
    out: &mut Map<String, Value>,
    from: &str,
    to: &str,
) -> Result<(), ()> {
    if let Some(value) = source.get(from).filter(|v| !v.is_null()) {
        out.insert(to.into(), signed(value).ok_or(())?.into());
    }
    Ok(())
}
fn text(
    source: &Map<String, Value>,
    out: &mut Map<String, Value>,
    from: &str,
    to: &str,
) -> Result<(), ()> {
    if let Some(value) = source.get(from).filter(|v| !v.is_null()) {
        out.insert(to.into(), value.as_str().ok_or(())?.into());
    }
    Ok(())
}
fn instance(
    source: &Map<String, Value>,
    out: &mut Map<String, Value>,
    from: &str,
    to: &str,
    required: bool,
) -> Result<String, ()> {
    match source.get(from).filter(|v| !v.is_null()) {
        Some(v) if !required && integer(v) == Some(0) => {
            out.insert(to.into(), Value::Null);
            Ok(String::new())
        }
        Some(v) => {
            let id = identifier(v).ok_or(())?;
            out.insert(to.into(), id.clone().into());
            Ok(id)
        }
        None if !required => Ok(String::new()),
        None => Err(()),
    }
}
fn standard(
    source: &Map<String, Value>,
    out: &mut Map<String, Value>,
    from: &str,
    to: &str,
    required: bool,
) -> Result<String, ()> {
    match source.get(from).filter(|v| !v.is_null()) {
        Some(v) if !required && integer(v) == Some(0) => {
            out.insert(to.into(), Value::Null);
            Ok(String::new())
        }
        Some(v) => {
            let id = id32(v).ok_or(())?;
            out.insert(to.into(), id.into());
            Ok(id.to_string())
        }
        None if !required => Ok(String::new()),
        None => Err(()),
    }
}
fn array(
    source: &Map<String, Value>,
    out: &mut Map<String, Value>,
    from: &str,
    to: &str,
) -> Result<(), ()> {
    if let Some(value) = source.get(from).filter(|v| !v.is_null()) {
        let decoded;
        let value = if let Some(s) = value.as_str() {
            decoded = serde_json::from_str::<Value>(s).map_err(|_| ())?;
            &decoded
        } else {
            value
        };
        let values = value
            .as_array()
            .ok_or(())?
            .iter()
            .map(|v| integer(v).ok_or(()))
            .collect::<Result<Vec<_>, _>>()?;
        out.insert(to.into(), serde_json::to_value(values).map_err(|_| ())?);
    }
    Ok(())
}
fn skills(source: &Map<String, Value>, out: &mut Map<String, Value>) -> Result<(), ()> {
    for i in 1..=3 {
        numeric(source, out, &format!("skillLv{i}"), &format!("skill{i}"))?;
    }
    Ok(())
}

fn row(table: &str, value: &Value, mode: Mode) -> Result<(String, Value), ()> {
    let source = value.as_object().ok_or(())?;
    let mut out = Map::new();
    let key = match table {
        "userGame" => instance(source, &mut out, "userId", "accountId", true)?,
        "userSvt" | "userSvtStorage" | "userEquip" => {
            instance(source, &mut out, "id", "instanceId", true)?
        }
        "userSvtAppendPassiveSkillLv" => {
            instance(source, &mut out, "userSvtId", "instanceId", true)?
        }
        "userSvtGrand" => standard(source, &mut out, "grandGraphId", "graphId", true)?,
        "userItem" => standard(source, &mut out, "itemId", "itemId", true)?,
        "userQuest" => standard(source, &mut out, "questId", "questId", true)?,
        "userGacha" => standard(source, &mut out, "gachaId", "gachaId", true)?,
        "userGachaPickupCollateral" => {
            standard(source, &mut out, "gachaPickupCollateralGroupId", "groupId", true)?
        }
        "userLogin" => instance(source, &mut out, "userId", "accountId", true)?,
        _ => standard(source, &mut out, "svtId", "svtId", true)?,
    };
    if mode == Mode::Delete {
        return Ok((key, Value::Object(out)));
    }
    let mut fields: Vec<(&str, &str)> = vec![];
    match table {
        "userGame" => {
            text(source, &mut out, "name", "name")?;
            if let Some(code) = source.get("friendCode").filter(|v| !v.is_null()) {
                let code = match code {
                    Value::String(s) => s.clone(),
                    Value::Number(n) if n.is_u64() => n.to_string(),
                    _ => return Err(()),
                };
                out.insert("friendCode".into(), code.into());
            }
            fields.extend([
                ("lv", "level"),
                ("exp", "exp"),
                ("qp", "qp"),
                ("costMax", "costMax"),
                ("freeStone", "freeStone"),
                ("chargeStone", "paidStone"),
                ("stone", "stone"),
                ("mana", "mana"),
                ("rarePri", "rarePrism"),
                ("createdAt", "createdAt"),
            ]);
        }
        "userSvt" | "userSvtStorage" => {
            standard(source, &mut out, "svtId", "svtId", mode == Mode::Replace)?;
            out.insert("inStorage".into(), (table == "userSvtStorage").into());
            skills(source, &mut out)?;
            signed_field(source, &mut out, "status", "status")?;
            if let Some(lock) = source.get("isLock").filter(|v| !v.is_null()) {
                let locked = match lock {
                    Value::Bool(v) => *v,
                    _ => match integer(lock) {
                        Some(0) => false,
                        Some(1) => true,
                        _ => return Err(()),
                    },
                };
                out.insert("locked".into(), locked.into());
            } else if let Some(status) = source.get("status").filter(|v| !v.is_null()) {
                out.insert("locked".into(), (signed(status).ok_or(())? & 1 != 0).into());
            }
            fields.extend([
                ("lv", "level"),
                ("exp", "exp"),
                ("limitCount", "ascension"),
                ("treasureDeviceLv1", "npLevel"),
                ("exceedCount", "grails"),
                ("hp", "hp"),
                ("atk", "atk"),
                ("adjustHp", "adjustHp"),
                ("adjustAtk", "adjustAtk"),
                ("createdAt", "createdAt"),
            ]);
        }
        "userSvtCollection" => fields.extend([
            ("status", "status"),
            ("maxLv", "maxLevel"),
            ("maxLimitCount", "maxAscension"),
            ("friendship", "bondPoints"),
            ("friendshipRank", "bondLevel"),
            ("friendshipExceedCount", "bondLimitExtensions"),
            ("getNum", "copiesOwned"),
            ("totalGetNum", "copiesObtained"),
        ]),
        "userSvtAppendPassiveSkill" => array(source, &mut out, "unlockNums", "unlockedSlots")?,
        "userSvtAppendPassiveSkillLv" => {
            array(source, &mut out, "appendPassiveSkillNums", "slots")?;
            array(source, &mut out, "appendPassiveSkillLvs", "levels")?;
            if let (Some(a), Some(b)) = (
                out.get("slots").and_then(Value::as_array),
                out.get("levels").and_then(Value::as_array),
            ) {
                if a.len() != b.len() {
                    return Err(());
                }
            }
        }
        "userSvtCoin" | "userItem" => {
            if mode == Mode::Replace && source.get("num").is_none_or(Value::is_null) {
                return Err(());
            }
            fields.push(("num", "quantity"));
            if table == "userSvtCoin" {
                fields.extend([("createdAt", "createdAt"), ("updatedAt", "updatedAt")]);
            }
        }
        // Only counts and dates; the login row also carries session fields.
        "userGacha" => fields.extend([("num", "pulls"), ("createdAt", "createdAt")]),
        "userGachaPickupCollateral" => {
            fields.extend([("getNum", "obtained"), ("createdAt", "createdAt")])
        }
        "userLogin" => fields.push(("totalLoginCount", "loginDays")),
        "userEquip" => {
            standard(
                source,
                &mut out,
                "equipId",
                "equipId",
                mode == Mode::Replace,
            )?;
            fields.extend([("lv", "level"), ("exp", "exp")]);
        }
        "userQuest" => {
            signed_field(source, &mut out, "status", "status")?;
            fields.extend([
                ("questPhase", "phase"),
                ("clearNum", "clearCount"),
                ("challengeNum", "challengeCount"),
            ]);
        }
        "userSvtGrand" => {
            instance(source, &mut out, "userSvtId", "instanceId", false)?;
            standard(source, &mut out, "svtId", "svtId", false)?;
            skills(source, &mut out)?;
            fields.extend([
                ("lv", "level"),
                ("exp", "exp"),
                ("limitCount", "ascension"),
                ("treasureDeviceLv", "npLevel"),
                ("hp", "hp"),
                ("atk", "atk"),
                ("grandSvt", "grandSvt"),
            ]);
            for i in 1..=3 {
                if let Some(equipment) = source.get(&format!("equipTarget{i}")) {
                    let key = format!("equipment{i}");
                    if equipment.is_null() {
                        out.insert(key, Value::Null);
                        continue;
                    }
                    let equipment = equipment.as_object().ok_or(())?;
                    let mut safe = Map::new();
                    instance(equipment, &mut safe, "userSvtId", "instanceId", false)?;
                    standard(equipment, &mut safe, "svtId", "svtId", false)?;
                    numeric(equipment, &mut safe, "lv", "level")?;
                    numeric(equipment, &mut safe, "limitCount", "limitCount")?;
                    out.insert(key, Value::Object(safe));
                }
            }
        }
        _ => return Err(()),
    }
    for (from, to) in fields {
        numeric(source, &mut out, from, to)?;
    }
    Ok((key, Value::Object(out)))
}

/// Traverse protocol envelopes only, never arbitrary nested user content.
fn caches<'a>(
    value: &'a Value,
    out: &mut Vec<&'a Map<String, Value>>,
    depth: usize,
) -> Result<(), String> {
    if depth > 16 {
        return Err("账号响应嵌套异常；未更新资料".into());
    }
    match value {
        Value::Array(rows) => {
            for row in rows {
                caches(row, out, depth + 1)?;
            }
        }
        Value::Object(object) => {
            if ["fail", "failure", "error"].iter().any(|key| {
                object.get(*key).is_some_and(|v| match v {
                    Value::Null | Value::Bool(false) => false,
                    Value::String(s) => !s.is_empty(),
                    Value::Number(n) => n.as_u64() != Some(0),
                    // Successful CN toplogin responses include an empty fail object.
                    Value::Object(fields) => !fields.is_empty(),
                    Value::Array(rows) => !rows.is_empty(),
                    _ => true,
                })
            }) || object.get("success") == Some(&Value::Bool(false))
            {
                return Err("登录响应报告失败；未更新本地资料".into());
            }
            if object.contains_key("replaced")
                || object.contains_key("updated")
                || object.contains_key("deleted")
                || TABLES.iter().any(|t| object.contains_key(*t))
            {
                out.push(object);
            } else {
                for key in ["response", "success", "data", "cache"] {
                    if let Some(child) = object.get(key) {
                        caches(child, out, depth + 1)?;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn parse(raw: &str) -> Result<Parsed, String> {
    let value = crate::packet_capture::decode_account_json(raw)
        .ok_or("登录响应不能解析为账号数据；已保留原有迦勒底资料")?;
    let mut containers = vec![];
    caches(&value, &mut containers, 0)?;
    if containers.is_empty() {
        return Err("登录响应没有可识别的账号缓存；已保留原有资料".into());
    }
    let mut patches = vec![];
    let mut warnings = vec![];
    let mut identities = BTreeSet::new();
    let mut row_owners = BTreeSet::new();
    for cache in containers {
        let mut groups = vec![];
        // Protocol precedence is delete, update, then authoritative replacement.
        for (key, mode) in [
            ("deleted", Mode::Delete),
            ("updated", Mode::Update),
            ("replaced", Mode::Replace),
        ] {
            if let Some(group) = cache.get(key) {
                groups.push((
                    mode,
                    group
                        .as_object()
                        .ok_or("账号缓存分组格式错误；未更新资料")?,
                ));
            }
        }
        // Legacy/direct cache has no full-replacement proof: merge it only.
        if groups.is_empty() {
            groups.push((Mode::Update, cache));
        }
        for (mode, group) in groups {
            for table in TABLES {
                let Some(input) = group.get(table) else {
                    continue;
                };
                let Some(rows) = input.as_array() else {
                    if table == "userGame" {
                        return Err("御主身份字段格式错误；未更新资料".into());
                    }
                    warnings.push(format!("{table} 格式无法识别，保留上次资料"));
                    continue;
                };
                let mut parsed = vec![];
                let mut keys = BTreeSet::new();
                let mut valid = true;
                for input in rows {
                    if let Some(owner) = input.get("userId").filter(|v| !v.is_null()) {
                        match identifier(owner) {
                            Some(owner) => {
                                row_owners.insert(owner);
                            }
                            None => {
                                valid = false;
                            }
                        }
                    }
                    match row(table, input, mode) {
                        Ok((key, safe)) if keys.insert(key.clone()) => {
                            parsed.push((key, safe));
                        }
                        _ => valid = false,
                    }
                }
                if table == "userGame" {
                    if !valid || rows.len() != 1 || mode == Mode::Delete {
                        return Err("无法唯一确认御主身份；未更新资料".into());
                    }
                    identities.insert(parsed[0].0.clone());
                }
                if !valid {
                    warnings.push(format!("{table} 存在不完整或重复记录，整组保留上次资料"));
                    continue;
                }
                patches.push(Patch {
                    table: table.into(),
                    mode,
                    rows: parsed,
                });
            }
        }
    }
    if identities.len() != 1 {
        return Err("响应没有唯一的 userGame 账号身份；未更新资料".into());
    }
    let account_id = identities.into_iter().next().unwrap();
    if row_owners.iter().any(|owner| owner != &account_id) {
        return Err("响应包含不同账号的记录；未更新资料".into());
    }
    Ok(Parsed {
        account_id,
        patches,
        warnings,
    })
}
