//! Reqable live records, baselines and bounded polling.

use super::*;

pub(in crate::packet_capture) fn target_url(server: Server, raw: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
    {
        return None;
    }
    match server {
        Server::Tw => return None,
        Server::Jp => {
            if host != "game.fate-go.jp" || url.path() != "/login/top" {
                return None;
            }
            // JP routes by path. Its query may contain private account data.
            url.set_query(None);
        }
        Server::Cn => {
            if ![
                "-ios-fate.bilibiligame.net",
                "-bili-fate.bilibiligame.net",
                "-uo-fate.bilibiligame.net",
            ]
            .iter()
            .any(|suffix| host.ends_with(suffix))
            {
                return None;
            }
            let parts: Vec<_> = url
                .path()
                .split('/')
                .filter(|part| !part.is_empty())
                .collect();
            if parts.len() != 4
                || parts[0] != "rongame_beta"
                || parts[1] != "rgfate"
                || parts[3] != "ac.php"
            {
                return None;
            }
            let keys: Vec<_> = url
                .query_pairs()
                .filter(|(key, _)| key == "_key")
                .map(|(_, value)| value.into_owned())
                .collect();
            if keys != ["toplogin"] {
                return None;
            }
            url.set_query(Some("_key=toplogin"));
        }
    }
    url.set_fragment(None);
    Some(url.to_string())
}

pub(super) fn live_tab(client: &client::Client, port: u16) -> Result<String, ScanError> {
    #[derive(Deserialize)]
    struct Tabs {
        tabs: Vec<Tab>,
    }
    #[derive(Deserialize)]
    struct Tab {
        id: String,
        #[serde(rename = "type")]
        kind: String,
    }

    let bytes = client.request_typed(port, "/tab/list", None, MAX_ID_BYTES)?;
    let tabs: Tabs = serde_json::from_slice(&bytes)
        .map_err(|_| ScanError::Fatal("Reqable 标签页列表无效".into()))?;
    let mut live = tabs
        .tabs
        .into_iter()
        .filter(|tab| tab.kind == "captureLive");
    let tab = live
        .next()
        .ok_or_else(|| ScanError::Retryable("Reqable 当前没有实时抓包标签页".into()))?;
    if tab.id.is_empty() || live.next().is_some() {
        return Err(ScanError::Fatal("无法确定 Reqable 实时抓包标签页".into()));
    }
    Ok(tab.id)
}

pub(super) fn filter_records(
    selector: &str,
    client: &client::Client,
    port: u16,
    tab_id: Option<&str>,
) -> Result<Vec<u8>, client::Error> {
    let mut body = serde_json::json!({"filters":[{"type":"keyword","pattern":selector}]});
    let route = if let Some(tab_id) = tab_id {
        body["tabId"] = tab_id.into();
        "/capture/record/filter"
    } else {
        "/capture/live/filter"
    };
    client.request_typed(port, route, Some(&body), MAX_ID_BYTES)
}

pub(super) fn decode_record_ids(bytes: &[u8]) -> Result<Vec<u64>, ScanError> {
    serde_json::from_slice(bytes).map_err(|_| ScanError::Fatal("Reqable 记录列表无效".into()))
}

pub(super) fn record(
    client: &client::Client,
    port: u16,
    tab_id: Option<&str>,
    id: u64,
) -> Result<Record, ScanError> {
    let mut body = serde_json::json!({ "id": id });
    let route = if let Some(tab_id) = tab_id {
        body["tabId"] = tab_id.into();
        "/capture/record/get"
    } else {
        "/capture/live/get"
    };
    let bytes = client
        .request_typed(port, route, Some(&body), MAX_RECORD)
        .map_err(|error| match error {
            client::Error::Http(_) | client::Error::ResponseTooLarge => {
                ScanError::InvalidRecord(error.to_string())
            }
            _ => error.into(),
        })?;
    let record: Record = serde_json::from_slice(&bytes)
        .map_err(|_| ScanError::InvalidRecord("Reqable 记录格式无效".into()))?;
    if record.id != id || record.uid.is_empty() {
        return Err(ScanError::InvalidRecord("Reqable 记录标识无效".into()));
    }
    Ok(record)
}

#[cfg(test)]
pub(in crate::packet_capture) fn baseline(
    server: Server,
    client: &client::Client,
    port: u16,
) -> Result<Baseline, String> {
    baseline_controlled(
        server,
        client,
        port,
        &mut || Ok(()),
        &mut |_| {},
        &mut |_| {},
    )
}

pub(in crate::packet_capture) fn baseline_controlled(
    server: Server,
    client: &client::Client,
    port: u16,
    check: &mut dyn FnMut() -> Result<(), String>,
    progress: &mut dyn FnMut(&str),
    debug: &mut dyn FnMut(&str),
) -> Result<Baseline, String> {
    check()?;
    let login = target::login(server)?;
    debug("开始查询已有登录记录列表");
    let began = Instant::now();
    let mut baseline = Baseline::default();
    let bytes = match filter_records(login.selector, client, port, None) {
        Err(client::Error::Http(404)) => {
            check()?;
            debug("Reqable 旧记录接口返回 HTTP 404，开始查找实时抓包标签页");
            baseline.live_tab_id = Some(live_tab(client, port).map_err(|error| error.to_string())?);
            check()?;
            filter_records(
                login.selector,
                client,
                port,
                baseline.live_tab_id.as_deref(),
            )
        }
        result => result,
    }
    .map_err(|error| error.to_string())?;
    let ids = decode_record_ids(&bytes).map_err(|error| error.to_string())?;
    debug(&format!(
        "已有记录列表查询完成，共 {} 条，耗时 {} ms",
        ids.len(),
        began.elapsed().as_millis()
    ));
    for (index, id) in ids.iter().enumerate() {
        check()?;
        if index % 16 == 0 {
            progress(&format!("正在识别已有记录：{}/{}", index, ids.len()));
        }
        debug(&format!(
            "开始读取旧记录 {}/{}，ID={id}",
            index + 1,
            ids.len()
        ));
        let began = Instant::now();
        match record(client, port, baseline.live_tab_id.as_deref(), *id) {
            Ok(record) => {
                let matched = target_url(server, &record.url).is_some();
                debug(&format!(
                    "旧记录读取完成，ID={id}，匹配登录接口={matched}，耗时 {} ms",
                    began.elapsed().as_millis()
                ));
                if matched {
                    baseline.uids.insert(record.uid);
                }
            }
            Err(error @ (ScanError::Fatal(_) | ScanError::Retryable(_))) => {
                debug(&format!(
                    "旧记录读取中断，ID={id}，耗时 {} ms",
                    began.elapsed().as_millis()
                ));
                return Err(error.to_string());
            }
            Err(ScanError::InvalidRecord(_)) => {
                debug(&format!(
                    "旧记录读取失败，本次忽略 ID={id}，耗时 {} ms",
                    began.elapsed().as_millis()
                ));
                baseline.ignored_ids.insert(*id);
            }
        }
        check()?;
    }
    if !baseline.ignored_ids.is_empty() {
        baseline.warn(format!(
            "{} 条旧记录无法识别，本次将忽略这些记录 ID，避免读取旧响应",
            baseline.ignored_ids.len()
        ));
    }
    debug(&format!(
        "已有记录识别完成：{}/{}，基线 UID 数={}，忽略 ID 数={}",
        ids.len(),
        ids.len(),
        baseline.uids.len(),
        baseline.ignored_ids.len()
    ));
    Ok(baseline)
}

// Keep the original test helper focused on response selection.
#[cfg(test)]
pub(super) fn scan(
    server: Server,
    client: &client::Client,
    port: u16,
    serial: &str,
    baseline: &Baseline,
    run: &mut AdbCommand<'_>,
) -> Result<Option<LoginResponse>, ScanError> {
    scan_session(server, client, port, serial, baseline, run, &mut |_| {})
        .map(|outcome| outcome.response)
}

pub(super) fn scan_session(
    server: Server,
    client: &client::Client,
    port: u16,
    serial: &str,
    baseline: &Baseline,
    run: &mut AdbCommand<'_>,
    debug: &mut dyn FnMut(&str),
) -> Result<ScanOutcome, ScanError> {
    let login = target::login(server).map_err(ScanError::Fatal)?;
    let mut baseline = baseline.clone();
    let tab_id = baseline
        .live_tab_id
        .as_ref()
        .map(|_| live_tab(client, port))
        .transpose()?;
    let bytes = filter_records(login.selector, client, port, tab_id.as_deref())?;
    // Numeric IDs can be reused across live tabs; baseline UIDs remain unique.
    let same_tab = tab_id == baseline.live_tab_id;
    // Latest completed response wins; incomplete/transient records remain retryable.
    for id in decode_record_ids(&bytes)?.into_iter().rev() {
        if same_tab && baseline.ignored_ids.contains(&id) {
            continue;
        }
        let record = match record(client, port, tab_id.as_deref(), id) {
            Ok(record) => record,
            Err(error @ ScanError::InvalidRecord(_)) => {
                baseline.warn(format!("记录 {id} 暂时无法读取：{error}；将继续等待"));
                continue;
            }
            Err(error) => return Err(error),
        };
        if baseline.contains(&record.uid) {
            continue;
        }
        let Some(url) = target_url(server, &record.url) else {
            continue;
        };
        let Some(response) = record.response else {
            continue;
        };
        let Some(code) = response.code else {
            continue;
        };
        let Some(body) = response.body else {
            continue;
        };
        if !(200..300).contains(&code) {
            debug(&format!("登录请求返回失败状态，ID={id}，HTTP={code}"));
            baseline.warn(format!(
                "{} 请求失败（HTTP {code}），正在等待下一次登录",
                login.response_label
            ));
            baseline.uids.insert(record.uid);
            continue;
        }
        debug(&format!("开始读取登录响应，ID={id}，HTTP={code}"));
        let began = Instant::now();
        let result =
            body_bytes(body, &mut |path| read_cache(serial, path, run)).and_then(|bytes| {
                let byte_length = bytes.len();
                raw_body(bytes).map(|(format, body)| (byte_length, format, body))
            });
        let (byte_length, raw_format, raw_body) = match result {
            Ok(result) => result,
            Err(error) => {
                debug(&format!(
                    "登录响应读取失败，ID={id}，耗时 {} ms",
                    began.elapsed().as_millis()
                ));
                baseline.warn(format!("记录 {id} 暂不可用：{error}；将继续等待"));
                // Cache files and ADB can recover; malformed/unsupported bodies cannot.
                if matches!(error, ScanError::InvalidRecord(_)) {
                    baseline.uids.insert(record.uid);
                }
                continue;
            }
        };
        if byte_length == 0 {
            continue;
        }
        debug(&format!(
            "登录响应读取完成，ID={id}，字节数={byte_length}，耗时 {} ms",
            began.elapsed().as_millis()
        ));
        let items = super::super::inventory::preview(&raw_body);
        let captured_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| ScanError::Retryable("系统时间无效".into()))?
            .as_millis() as u64;
        return Ok(ScanOutcome {
            response: Some(LoginResponse {
                capture_id: uuid::Uuid::new_v4().to_string(),
                captured_at,
                record_id: id,
                url,
                status_code: code,
                byte_length,
                format: raw_format,
                body: raw_body,
                items,
            }),
            baseline,
        });
    }
    if !super::super::capture::decode_status(&client.request_typed(
        port,
        "/capture/live/status",
        None,
        4096,
    )?)
    .map_err(ScanError::Fatal)?
    {
        return Err(ScanError::Fatal("Reqable 抓包已停止".into()));
    }
    Ok(ScanOutcome {
        response: None,
        baseline,
    })
}
