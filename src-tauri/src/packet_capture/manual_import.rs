//! Manual login imports never retain original requests, headers, URLs or response bodies.
use super::{
    response::{decode_account_json, target_url, LoginResponse},
    HistoryStore,
};
use crate::{
    chaldea_account::{AccountCatalog, AccountSnapshot, AccountStore, ImportMetadata},
    Server,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::DateTime;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read};

const LIMIT: usize = 64 * 1024 * 1024;
const TOO_LARGE: &str = "导入内容超过 64 MB，未导入";
const INVALID: &str = "未找到可解析的登录响应，请选择 toplogin 响应、HAR 或 HTTP 200 响应文本";
const CN: &str = "https://manual-import-bili-fate.bilibiligame.net/rongame_beta/rgfate/manual/ac.php?_key=toplogin";
const JP: &str = "https://game.fate-go.jp/login/top";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManualImportOutcome {
    pub status: &'static str,
    pub needs_confirmation: bool,
    pub confirmation_token: Option<String>,
    pub message: String,
    pub warnings: Vec<String>,
    pub record_id: String,
    pub captured_at: Option<u64>,
    pub snapshot: Option<AccountSnapshot>,
}

pub(crate) fn read_file(path: String) -> Result<String, String> {
    let file = File::open(path).map_err(|_| "无法打开所选抓包文件")?;
    if file.metadata().is_ok_and(|m| m.len() > LIMIT as u64) {
        return Err(TOO_LARGE.into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取抓包文件失败")?;
    if bytes.len() > LIMIT {
        return Err(TOO_LARGE.into());
    }
    String::from_utf8(bytes).map_err(|_| "请使用 UTF-8 文本文件".into())
}

fn region(url: &str) -> Option<Server> {
    let parsed = reqwest::Url::parse(url).ok()?;
    match parsed.host_str()? {
        "game.fate-go.jp" => Some(Server::Jp),
        host if host == "bilibiligame.net" || host.ends_with(".bilibiligame.net") => {
            Some(Server::Cn)
        }
        _ => None,
    }
}

fn verify_server(expected: Server, actual: Option<Server>) -> Result<(), String> {
    if let Some(actual) = actual.filter(|s| *s != expected) {
        let name = if actual == Server::Cn {
            "国服"
        } else {
            "日服"
        };
        return Err(format!("导入文件属于{name}，请先在设置切换服区后再导入"));
    }
    Ok(())
}

fn decode(text: &str) -> Option<Value> {
    let text = text.trim().trim_start_matches('\u{feff}');
    decode_account_json(text).or_else(|| {
        // The live capture decoder bounds decoded Base64 at 16 MiB. Manual
        // exports have their own 64 MiB input budget and may be URL-only JSON.
        let bytes = super::response::manual_percent_decode(text)?;
        if matches!(
            bytes.iter().find(|b| !b.is_ascii_whitespace()),
            Some(b'{' | b'[')
        ) {
            return serde_json::from_slice(&bytes).ok();
        }
        let bytes = STANDARD
            .decode(&bytes)
            .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&bytes))
            .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&bytes))
            .ok()?;
        serde_json::from_slice(&bytes).ok()
    })
}

fn cache(doc: &Value) -> Option<&Value> {
    doc.get("cache")
        .filter(|v| v.is_object())
        .or_else(|| {
            doc.get("response")?
                .as_array()?
                .iter()
                .find_map(|r| r.pointer("/success/cache"))
        })
        .or_else(|| doc.pointer("/success/cache"))
        .or_else(|| doc.pointer("/data/cache"))
        .or_else(|| {
            ["userGame", "userSvt", "replaced", "updated"]
                .iter()
                .any(|k| doc.get(k).is_some())
                .then_some(doc)
        })
}

fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn server_time(doc: &Value) -> Option<u64> {
    [
        cache(doc).and_then(|c| c.get("serverTime")),
        doc.get("serverTime"),
    ]
    .into_iter()
    .flatten()
    .find_map(|v| number(v)?.checked_mul(1000).filter(|n| *n > 0))
}

fn date(s: &str) -> Option<u64> {
    DateTime::parse_from_rfc2822(s.trim())
        .ok()?
        .timestamp_millis()
        .try_into()
        .ok()
}

fn har(entries: &[Value], server: Server) -> Result<(Value, Option<u64>, String), String> {
    let mut best = None;
    let mut other = None;
    for e in entries {
        let Some(url) = e["request"]["url"].as_str() else {
            continue;
        };
        let Some(login_url) = target_url(server, url) else {
            if let Some(found) = region(url).filter(|s| *s != server) {
                other = Some(found);
            }
            continue;
        };
        let response = &e["response"];
        if number(&response["status"]) != Some(200) {
            continue;
        }
        let content = &response["content"];
        let Some(raw) = content["text"].as_str() else {
            continue;
        };
        let decoded;
        let text = if content["encoding"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("base64"))
        {
            let Ok(bytes) = STANDARD.decode(raw.trim()) else {
                continue;
            };
            let Ok(body) = String::from_utf8(bytes) else {
                continue;
            };
            decoded = body;
            &decoded
        } else {
            raw
        };
        let Some(doc) = decode(text) else { continue };
        let Some(c) = cache(&doc) else { continue };
        if ![c, &c["replaced"], &c["updated"]]
            .iter()
            .any(|g| g["userGame"].is_array())
        {
            continue;
        }
        let start = e["startedDateTime"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .and_then(|d| u64::try_from(d.timestamp_millis()).ok());
        let header = response["headers"].as_array().and_then(|hs| {
            hs.iter().find_map(|h| {
                if h["name"].as_str()?.eq_ignore_ascii_case("date") {
                    date(h["value"].as_str()?)
                } else {
                    None
                }
            })
        });
        if best.as_ref().is_none_or(|(key, _, _, _)| start >= *key) {
            best = Some((start, doc, start.or(header), login_url));
        }
    }
    if let Some((_, doc, time, url)) = best {
        return Ok((doc, time, url));
    }
    verify_server(server, other)?;
    Err("HAR 文件中未找到当前服区的 FGO 登录响应（toplogin）".into())
}

fn extract(text: &str, server: Server) -> Result<(Value, Option<u64>, String), String> {
    if text.len() > LIMIT {
        return Err(TOO_LARGE.into());
    }
    let text = text.trim().trim_start_matches('\u{feff}').trim();
    if let Some((headers, body)) = text
        .split_once("\r\n\r\n")
        .or_else(|| text.split_once("\n\n"))
    {
        let mut lines = headers.lines();
        let first = lines.next().unwrap_or_default();
        let status = if first.starts_with("HTTP/") {
            first
        } else {
            lines.next().unwrap_or_default()
        };
        if status.starts_with("HTTP/") {
            if !status.starts_with("HTTP/1.") || status.split_whitespace().nth(1) != Some("200") {
                return Err("请导入 HTTP 200 登录响应".into());
            }
            let mut login_url = None;
            for line in headers.lines() {
                let value = if line == first && !first.starts_with("HTTP/") {
                    Some(first)
                } else {
                    line.split_once(':').and_then(|(key, value)| {
                        matches!(
                            key.trim().to_ascii_lowercase().as_str(),
                            "url" | "request url" | "request-url" | "x-request-url"
                        )
                        .then_some(value)
                    })
                };
                if let Some(value) = value {
                    let url = value
                        .split_whitespace()
                        .find(|part| part.contains("://"))
                        .ok_or("请提供包含完整登录请求 URL 的 HTTP 响应")?;
                    verify_server(server, region(url))?;
                    login_url = Some(
                        target_url(server, url)
                            .ok_or("请求不是当前服区的 FGO 登录端点（toplogin）")?,
                    );
                }
            }
            let url =
                login_url.ok_or("请提供包含登录请求 URL 的 HTTP 响应，或单独导入 JSON 正文")?;
            let time = lines.find_map(|h| {
                let (key, value) = h.split_once(':')?;
                key.eq_ignore_ascii_case("date")
                    .then(|| date(value))
                    .flatten()
            });
            return Ok((decode(body).ok_or(INVALID)?, time, url));
        }
    }
    let doc = decode(text).ok_or(INVALID)?;
    if let Some(entries) = doc.pointer("/log/entries").and_then(Value::as_array) {
        return har(entries, server);
    }
    let url = if let Some(raw) = doc.pointer("/request/url").or_else(|| doc.get("url")) {
        let raw = raw.as_str().ok_or(INVALID)?;
        verify_server(server, region(raw))?;
        target_url(server, raw).ok_or("请求不是当前服区的 FGO 登录端点（toplogin）")?
    } else {
        if server == Server::Cn { CN } else { JP }.into()
    };
    Ok((doc, None, url))
}

// A numeric allowlist is sufficient for AccountInventory and the item preview.
// Never copy arbitrary strings, nested objects or HTTP metadata into history.
fn history_body(doc: &Value) -> Result<String, String> {
    let cache = cache(doc).ok_or(INVALID)?;
    let mut safe = json!({"cache":{}});
    let grouped = ["replaced", "updated", "deleted"]
        .iter()
        .any(|k| cache.get(k).is_some());
    for action in ["replaced", "updated", "deleted"] {
        let group = if grouped {
            &cache[action]
        } else if action == "updated" {
            cache
        } else {
            continue;
        };
        for (table, fields) in [
            ("userGame", &["userId", "costMax"][..]),
            ("userSvt", &["id", "svtId", "limitCount"][..]),
            (
                "userSvtCollection",
                &[
                    "svtId",
                    "friendshipRank",
                    "friendshipExceedCount",
                    "friendship",
                ][..],
            ),
            ("userItem", &["itemId", "num"][..]),
        ] {
            if let Some(rows) = group[table].as_array() {
                safe["cache"][action][table] = Value::Array(
                    rows.iter()
                        .map(|r| {
                            if let Some(id) = number(r) {
                                return Value::from(id);
                            }
                            Value::Object(
                                fields
                                    .iter()
                                    .filter_map(|&key| Some((key.into(), number(&r[key])?.into())))
                                    .collect(),
                            )
                        })
                        .collect(),
                );
            }
        }
    }
    Ok(safe.to_string())
}

pub(crate) struct ManualCapture {
    server: Server,
    url: String,
    id: String,
    time: Option<u64>,
    raw: String,
    history: String,
}

pub(crate) fn parse(text: &str, server: Server) -> Result<ManualCapture, String> {
    if server == Server::Tw {
        return Err("手动导入支持国服和日服登录响应".into());
    }
    let (doc, fallback, url) = extract(text, server)?;
    let time = server_time(&doc).or(fallback);
    let raw = doc.to_string();
    let mut hash: [u8; 16] = Sha256::digest(raw.as_bytes())[..16].try_into().unwrap();
    hash[6] = (hash[6] & 15) | 0x50;
    hash[8] = (hash[8] & 63) | 0x80;
    let id = uuid::Uuid::from_bytes(hash).to_string();
    Ok(ManualCapture {
        server,
        url,
        id,
        time,
        raw,
        history: history_body(&doc)?,
    })
}

impl ManualCapture {
    pub(crate) fn commit(
        self,
        accounts: &AccountStore,
        history: &HistoryStore,
        catalog: &AccountCatalog,
        expected_token: Option<&str>,
        now: u64,
    ) -> Result<ManualImportOutcome, String> {
        let mut warnings = Vec::new();
        let mut confirmation_token = None;
        let snapshot =
            accounts.import_with_source(&self.raw, self.server, catalog, |current, revision| {
                let token = format!("{}:{revision}:{:?}", self.id, self.server);
                let needs_consent =
                    self.time.is_none() && current.is_some_and(|s| s.capture_id != self.id);
                if (needs_consent || expected_token.is_some())
                    && expected_token != Some(token.as_str())
                {
                    confirmation_token = Some(token);
                    return Ok(None);
                }
                let captured_at = match (current, self.time) {
                    (Some(s), _) if s.capture_id == self.id => s.captured_at,
                    (_, Some(timestamp)) => timestamp,
                    (None, None) => {
                        warnings.push("导入数据未含服务端时间，已按当前时间写入首次快照".into());
                        now
                    }
                    (Some(s), None) => {
                        warnings.push("已确认覆盖缺少采集时间的本地账号资料".into());
                        now.max(s.captured_at.checked_add(1).ok_or("本地快照时间无效")?)
                    }
                };
                Ok(Some((
                    ImportMetadata {
                        capture_id: self.id.clone(),
                        captured_at,
                    },
                    self.time.is_some(),
                )))
            })?;
        let Some(snapshot) = snapshot else {
            return Ok(ManualImportOutcome {
                needs_confirmation: true,
                confirmation_token,
                status: "needsConfirmation",
                message: if expected_token.is_some() {
                    "抓包、服区或本地资料已变化，请重新确认覆盖导入".into()
                } else {
                    "导入数据缺少采集时间，无法判断是否新于当前本地账号资料；若确认这份抓包更新，请确认覆盖导入".into()
                },
                record_id: self.id,
                captured_at: None,
                warnings,
                snapshot: None,
            });
        };
        let captured_at = snapshot.source.captured_at;
        let response = LoginResponse::manual(self.id.clone(), captured_at, self.url, self.history);
        if history.import_manual(response).is_err() {
            warnings.push("账号已更新，但抓包历史保存失败，请重新导入以补录".into());
        }
        warnings.extend(snapshot.warnings.iter().cloned());
        Ok(ManualImportOutcome {
            status: "imported",
            needs_confirmation: false,
            confirmation_token: None,
            message: "已导入本地账号资料".into(),
            warnings,
            record_id: self.id,
            captured_at: Some(captured_at),
            snapshot: Some(snapshot),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(id: u64, time: Option<u64>, rank: u64) -> String {
        json!({"secretKey":"SECRET_TOKEN","cache":{"serverTime":time,"replaced":{
            "userGame":[{"userId":id,"costMax":111,"cookie":"COOKIE_TOKEN","userCreateKey":"CREATE_TOKEN"}],
            "userSvt":[{"id":11,"svtId":100100,"authorization":"AUTH_TOKEN"}],
            "userSvtCollection":[{"svtId":100100,"friendshipRank":rank,"friendship":3000}],
            "userItem":[{"itemId":1,"num":2}]
        }}}).to_string()
    }

    #[test]
    fn mixed_jp_har_and_non_login_http_never_enter_cn_storage() {
        let dir = tempfile::tempdir().unwrap();
        let account = AccountStore::new(dir.path().into());
        let history = HistoryStore::new(dir.path().join("history"));
        let body = raw(7, Some(1), 9);
        let entry = |url: &str| json!({"request":{"url":url},"response":{"status":200,"content":{"text":body}}});
        let mixed = json!({"log":{"entries":[entry(JP),entry("https://game.fate-go.jp/home")]}})
            .to_string();
        let result = parse(&mixed, Server::Cn)
            .and_then(|c| c.commit(&account, &history, &AccountCatalog::default(), None, 1));
        assert!(result.err().unwrap().contains("日服"));
        assert!(account.snapshot().unwrap().is_none());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        for url in [
            "https://example.org/login/top",
            "https://x-bili-fate.bilibiligame.net/home",
            "",
        ] {
            let text = json!({"log":{"entries":[entry(url)]}}).to_string();
            assert_eq!(
                parse(&text, Server::Cn).err().unwrap(),
                "HAR 文件中未找到当前服区的 FGO 登录响应（toplogin）"
            );
            assert!(parse(
                &format!("POST {url} HTTP/1.1\nHTTP/1.1 200 OK\n\n{body}"),
                Server::Cn
            )
            .is_err());
        }
        let http = format!("HTTP/1.1 200 OK\nRequest URL: https://game.fate-go.jp/home\n\n{body}");
        assert!(parse(&http, Server::Cn).err().unwrap().contains("日服"));
        assert!(parse(&http, Server::Jp).is_err());
        let valid =
            json!({"log":{"entries":[entry(JP),entry(CN),entry("https://example.org/login/top")]}})
                .to_string();
        assert!(parse(&valid, Server::Cn).is_ok());
    }

    #[test]
    fn formats_times_and_regions() {
        let body = raw(1, None, 1);
        let a = parse(&body, Server::Cn).unwrap();
        assert_eq!(uuid::Uuid::parse_str(&a.id).unwrap().get_version_num(), 5);
        for encoded in [STANDARD.encode(&body), body.replace('{', "%7B")] {
            assert_eq!(parse(&encoded, Server::Cn).unwrap().id, a.id);
        }
        let http = format!("POST {JP}?secretKey=x HTTP/1.1\r\nHTTP/1.1 200 OK\r\nDate: Wed, 01 Jan 2025 00:00:00 GMT\r\n\r\n{body}");
        let jp = parse(&http, Server::Jp).unwrap();
        assert_eq!(jp.id, a.id);
        assert_eq!(jp.time, Some(1735689600000));
        assert_eq!(
            parse(&http, Server::Cn).err().unwrap(),
            "导入文件属于日服，请先在设置切换服区后再导入"
        );
        assert!(parse("HTTP/1.0 404 Error\n\n{}", Server::Cn).is_err());
        let entry = |date: &str, body: String| {
            json!({"request":{"url":CN},"startedDateTime":date,
            "response":{"status":200,"content":{"encoding":"base64","text":STANDARD.encode(body)}}})
        };
        let har = json!({"log":{"entries":[entry("2025-01-02T00:00:00+00:00",body),
            entry("2024-12-01T00:00:00Z",raw(2,Some(5),1))]}})
        .to_string();
        let from_har = parse(&har, Server::Cn).unwrap();
        assert_eq!(from_har.id, a.id);
        assert_eq!(from_har.time, Some(1735776000000));
        assert!(parse(&har, Server::Jp).err().unwrap().contains("国服"));
        assert_eq!(
            parse(
                &json!({"log":{"entries":[entry("2025-01-01T00:00:00Z",raw(1,Some(42),1))]}})
                    .to_string(),
                Server::Cn
            )
            .unwrap()
            .time,
            Some(42000)
        );
        let nested = json!({"response":[{"success":serde_json::from_str::<Value>(&raw(1,Some(123),1)).unwrap()}]});
        assert_eq!(
            parse(&nested.to_string(), Server::Jp).unwrap().time,
            Some(123000)
        );
    }

    #[test]
    fn imports_toplogin_php_as_a_login_response() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("toplogin.php");
        std::fs::write(&path, raw(7, Some(123), 9)).unwrap();
        let body = read_file(path.to_string_lossy().into_owned()).unwrap();
        let history = HistoryStore::new(root.path().join("history"));
        let imported = parse(&body, Server::Cn)
            .unwrap()
            .commit(
                &AccountStore::new(root.path().into()),
                &history,
                &AccountCatalog::default(),
                None,
                1,
            )
            .unwrap();
        assert_eq!(imported.captured_at, Some(123000));
        assert_eq!(
            history
                .account_inventory(&imported.record_id, Server::Cn)
                .unwrap()
                .bonds[&100100]
                .rank,
            Some(9)
        );
    }

    #[test]
    fn jp_file_is_available_after_reopening_without_exposing_headers_or_query() {
        let root = tempfile::tempdir().unwrap();
        let account = AccountStore::new(root.path().into());
        let history_path = root.path().join("history");
        let path = root.path().join("login.txt");
        let body = json!({"serverTime": 2222, "response":[{"success":serde_json::from_str::<Value>(&raw(4,None,1)).unwrap()}]});
        std::fs::write(&path, format!("{JP}?token=URL_TOKEN\nHTTP/1.0 200 OK\nSet-Cookie: HTTP_TOKEN\nDate: Wed, 01 Jan 2025 00:00:00 GMT\n\n{body}")).unwrap();
        let file = read_file(path.to_string_lossy().into()).unwrap();
        let result = parse(&file, Server::Jp)
            .unwrap()
            .commit(
                &account,
                &HistoryStore::new(history_path.clone()),
                &AccountCatalog::default(),
                None,
                1,
            )
            .unwrap();
        assert_eq!(result.captured_at, Some(2222000));
        let history = HistoryStore::new(history_path);
        assert_eq!(
            history.autofill_sources(Server::Jp).unwrap()[0].id,
            result.record_id
        );
        let inv = history
            .account_inventory(&result.record_id, Server::Jp)
            .unwrap();
        assert_eq!(inv.bonds[&100100].rank, Some(1));
        let record = serde_json::to_value(history.record(&result.record_id).unwrap()).unwrap();
        assert_eq!(record["sourcePackage"], "manual-import");
        assert!(record["entry"]["serial"].is_null());
        assert_eq!(record["response"]["url"], JP);
        assert!(!record.to_string().contains("_TOKEN"));
        assert!(!serde_json::to_string(&result.warnings)
            .unwrap()
            .contains("_TOKEN"));
    }

    #[test]
    fn replacing_the_selected_file_or_switching_server_invalidates_confirmation() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("capture.json");
        let store = AccountStore::new(root.path().into());
        let history = HistoryStore::new(root.path().join("history"));
        let submit = |server, token: Option<&str>| {
            let body = read_file(file.to_string_lossy().into()).unwrap();
            parse(&body, server).unwrap().commit(
                &store,
                &history,
                &AccountCatalog::default(),
                token,
                100,
            )
        };
        std::fs::write(&file, raw(1, None, 1)).unwrap();
        submit(Server::Cn, None).unwrap();
        std::fs::write(&file, raw(1, None, 2)).unwrap();
        let token = submit(Server::Cn, None)
            .unwrap()
            .confirmation_token
            .unwrap();
        let other = submit(Server::Jp, Some(&token)).unwrap();
        assert!(other.needs_confirmation);
        assert_ne!(other.confirmation_token.as_deref(), Some(token.as_str()));
        std::fs::write(&file, raw(1, None, 3)).unwrap();
        let changed = submit(Server::Cn, Some(&token)).unwrap();
        assert!(changed.needs_confirmation);
        assert_eq!(store.snapshot().unwrap().unwrap().revision, 1);
        assert_eq!(history.autofill_sources(Server::Cn).unwrap().len(), 1);
        let result = submit(Server::Cn, changed.confirmation_token.as_deref()).unwrap();
        assert_eq!(result.snapshot.unwrap().revision, 2);
    }

    #[test]
    fn size_is_measured_in_bytes_before_parsing_or_reading() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(LIMIT as u64 + 1).unwrap();
        assert_eq!(
            read_file(file.path().to_string_lossy().into()).unwrap_err(),
            TOO_LARGE
        );
        assert_eq!(
            parse(&"大".repeat(LIMIT / 3 + 1), Server::Cn)
                .err()
                .unwrap(),
            TOO_LARGE
        );
    }

    #[test]
    fn manual_account_and_history_are_idempotent_isolated_and_allowlisted() {
        let root = tempfile::tempdir().unwrap();
        let accounts = AccountStore::new(root.path().into());
        let history = HistoryStore::new(root.path().join("history"));
        let save = |body: String, token: Option<&str>| {
            parse(&body, Server::Cn).unwrap().commit(
                &accounts,
                &history,
                &AccountCatalog::default(),
                token,
                1000,
            )
        };
        let first = save(raw(1, None, 1), None).unwrap();
        assert!(first.warnings[0].contains("首次快照"));
        assert_eq!(first.captured_at, Some(1000));
        let same = save(raw(1, None, 1), None).unwrap();
        assert_eq!(same.snapshot.unwrap().revision, 1);
        assert_eq!(history.autofill_sources(Server::Cn).unwrap().len(), 1);
        assert!(history.autofill_sources(Server::Jp).unwrap().is_empty());
        assert!(history
            .latest_account_capture(Server::Cn, "", "manual-import")
            .unwrap()
            .is_none());
        let inv = history
            .account_inventory(&first.record_id, Server::Cn)
            .unwrap();
        assert_eq!(inv.cost_max, Some(111));
        assert_eq!(inv.cards[&11].master_id, 100100);
        let second = save(raw(1, None, 2), None).unwrap();
        assert_eq!(second.status, "needsConfirmation");
        assert!(second.needs_confirmation);
        assert!(second.snapshot.is_none());
        assert_eq!(accounts.snapshot().unwrap().unwrap().revision, 1);
        assert_eq!(history.autofill_sources(Server::Cn).unwrap().len(), 1);
        let token = second.confirmation_token.as_deref().unwrap();
        let swapped = save(raw(1, None, 3), Some(token)).unwrap();
        assert!(swapped.needs_confirmation);
        assert_ne!(swapped.confirmation_token, second.confirmation_token);
        assert_eq!(accounts.snapshot().unwrap().unwrap().revision, 1);
        let forced = save(raw(1, None, 2), Some(token)).unwrap();
        let stale = save(raw(1, None, 3), swapped.confirmation_token.as_deref()).unwrap();
        assert!(stale.needs_confirmation);
        assert_eq!(accounts.snapshot().unwrap().unwrap().revision, 2);
        assert_eq!(forced.captured_at, Some(1001));
        assert!(!forced.warnings.is_empty());
        assert!(save(raw(2, Some(3), 1), None)
            .err()
            .unwrap()
            .contains("另一位"));
        assert!(save(raw(1, Some(1), 3), None)
            .err()
            .unwrap()
            .contains("早于"));
        assert_eq!(history.autofill_sources(Server::Cn).unwrap().len(), 2);
        let mut output = serde_json::to_string(&forced).unwrap();
        for dir in [root.path().to_path_buf(), root.path().join("history")] {
            for f in std::fs::read_dir(dir)
                .unwrap()
                .flatten()
                .filter(|f| f.path().is_file())
            {
                output.push_str(&std::fs::read_to_string(f.path()).unwrap());
            }
        }
        for secret in [
            "_TOKEN",
            "secretKey",
            "cookie",
            "userCreateKey",
            "authorization",
        ] {
            assert!(!output.contains(secret));
        }
    }
}
