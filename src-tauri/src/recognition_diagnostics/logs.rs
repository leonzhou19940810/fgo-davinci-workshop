//! Backend-owned, bounded logs independent of the frontend debug toggle.
use crate::sync_util::MutexExt;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

const MAX_ENTRIES: usize = 2_000;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const PERSISTED_LOG_FILE: &str = "operation-log.jsonl";
const PERSISTED_LOG_PREV_FILE: &str = "operation-log.prev.jsonl";
const PERSISTED_LOG_MAX_BYTES: u64 = 1024 * 1024;

#[derive(Default)]
pub(crate) struct DiagnosticLogs(Mutex<Buffer>);

#[derive(Default)]
struct Buffer {
    entries: VecDeque<String>,
    bytes: usize,
    run_id: Option<String>,
}

impl Buffer {
    fn push(&mut self, line: String) {
        if line.len() > MAX_BYTES {
            return;
        }
        self.bytes += line.len();
        self.entries.push_back(line);
        while self.entries.len() > MAX_ENTRIES || self.bytes > MAX_BYTES {
            if let Some(line) = self.entries.pop_front() {
                self.bytes -= line.len();
            }
        }
    }
}

pub(crate) fn begin(app: &crate::ProfileApp) {
    let logs = app.state::<DiagnosticLogs>();
    *logs.0.lock_or_recover() = Buffer {
        run_id: Some(uuid::Uuid::new_v4().to_string()),
        ..Buffer::default()
    };
}

fn append_persisted_log_line(dir: &Path, line: &str) {
    let path = dir.join(PERSISTED_LOG_FILE);
    if fs::metadata(&path).is_ok_and(|meta| meta.len() >= PERSISTED_LOG_MAX_BYTES) {
        let prev = dir.join(PERSISTED_LOG_PREV_FILE);
        let _ = fs::rename(&path, &prev);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
    }
}

pub(crate) fn record(app: &crate::ProfileApp, source: &str, message: &str) {
    let logs = app.state::<DiagnosticLogs>();
    let mut buffer = logs.0.lock_or_recover();
    let line = json!({"timeMs": super::now_ms(), "runId": buffer.run_id,
                          "source": source, "message": message})
    .to_string();
    append_persisted_log_line(&crate::paths::profile_data_dir(app), &line);
    buffer.push(line);
}

pub(super) fn snapshot(app: &crate::ProfileApp) -> (Option<String>, String) {
    let logs = app.state::<DiagnosticLogs>();
    let buffer = logs.0.lock_or_recover();
    (
        buffer.run_id.clone(),
        buffer
            .entries
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

pub(super) fn read_persisted_log_tail(dir: &Path, max_lines: usize) -> Vec<String> {
    if max_lines == 0 {
        return Vec::new();
    }
    let mut ring = VecDeque::with_capacity(max_lines);
    for file_name in [PERSISTED_LOG_PREV_FILE, PERSISTED_LOG_FILE] {
        let path = dir.join(file_name);
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if ring.len() == max_lines {
                ring.pop_front();
            }
            ring.push_back(trimmed.to_string());
        }
    }
    ring.into_iter().collect()
}

struct RedactionPatterns {
    unix_home: Regex,
    windows_home_escaped: Regex,
    windows_home: Regex,
    adb_tcp_ip: Regex,
    adb_tcp_host: Regex,
    adb_flag_serial: Regex,
    adb_offline_serial: Regex,
    adb_emulator: Regex,
    labeled_uid_ascii: Regex,
    labeled_uid_cjk: Regex,
    labeled_name_ascii: Regex,
    labeled_name_cjk: Regex,
    webhook_or_key: Regex,
    secret_token: Regex,
}

fn patterns() -> &'static RedactionPatterns {
    static PATTERNS: OnceLock<RedactionPatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| RedactionPatterns {
        unix_home: Regex::new(r"(?:/Users|/home)/[^/\s\\'\x22,;]+").unwrap(),
        windows_home_escaped: Regex::new(r#"[A-Za-z]:\\\\Users\\\\[^\\/\r\n"']+"#).unwrap(),
        windows_home: Regex::new(r#"[A-Za-z]:[\\/]Users[\\/][^\\/\r\n"']+"#).unwrap(),
        adb_tcp_ip: Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}:\d{2,5}\b").unwrap(),
        adb_tcp_host: Regex::new(
            r"(?i)\b[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)+:\d{2,5}\b",
        )
        .unwrap(),
        adb_flag_serial: Regex::new(r#"(?i)(\badb(?:\.exe)?\s+-s\s+)([^\s"']+)"#).unwrap(),
        adb_offline_serial: Regex::new(
            r#"(所选\s*ADB\s*设备不在线\s*[：:]\s*)([^\s,，。;；"'()（）\[\]\n]+)"#,
        )
        .unwrap(),
        adb_emulator: Regex::new(r"(?i)\bemulator-\d+\b").unwrap(),
        labeled_uid_ascii: Regex::new(
            r#"(?i)\b(uid|user[_-]?id|friend[_-]?code|master[_-]?id)(\s*[:=]\s*["']?)(?:[0-9]{6,}|[0-9]{2,4}(?:[,\-\s][0-9]{3,4}){1,6})"#,
        )
        .unwrap(),
        labeled_uid_cjk: Regex::new(
            r"(好友码|用户ID|御主ID|UID)(\s*[:=：]\s*)(?:[0-9]{6,}|[0-9]{2,4}(?:[,\-\s][0-9]{3,4}){1,6})",
        )
        .unwrap(),
        labeled_name_ascii: Regex::new(
            r#"(?i)\b(master[_-]?name|user[_-]?name|player[_-]?name|nick[_-]?name|account[_-]?name)(\s*[:=]\s*)(?:"[^"\r\n]+"|'[^'\r\n]+'|[^\s,，。;；"'\n]+)"#,
        )
        .unwrap(),
        labeled_name_cjk: Regex::new(
            r#"(御主名|御主名称|昵称)(\s*[:=：]\s*)(?:"[^"\r\n]+"|'[^'\r\n]+'|“[^”\r\n]+”|[^\s,，。;；"'\n]+)"#,
        )
        .unwrap(),
        // Custom receivers may carry their credential in any path segment.
        webhook_or_key: Regex::new(
            r#"(?i)https?://[^\s"'<>]+|(?:[?&]key|access_token)=[^&\s"']+"#,
        ).unwrap(),
        secret_token: Regex::new(
            r#"(?i)\b(api[_-]?key|authorization|access[_-]?token|refresh[_-]?token|token)(\s*[:=]\s*["']?)(?:bearer\s+)?[^\s,;"'\n]+"#,
        )
        .unwrap(),
    })
}

pub(super) fn collect_device_serial_replacements(value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            for (key, val) in map {
                if matches!(
                    normalized_sensitive_key(key).as_str(),
                    "serial" | "deviceserial" | "adbserial" | "selectedadbserial"
                ) {
                    if let Some(serial) = val.as_str() {
                        if !serial.is_empty() && serial != "<device>" {
                            out.push((serial.to_string(), "<device>".into()));
                        }
                    }
                }
                collect_device_serial_replacements(val, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_device_serial_replacements(item, out);
            }
        }
        Value::String(text) => collect_text_device_serials(text, out),
        _ => {}
    }
}

pub(super) fn collect_text_device_serials(text: &str, out: &mut Vec<(String, String)>) {
    let p = patterns();
    for cap in p.adb_offline_serial.captures_iter(text) {
        if let Some(serial) = cap.get(2).map(|m| m.as_str()) {
            if !serial.is_empty() && serial != "<device>" {
                out.push((serial.to_string(), "<device>".into()));
            }
        }
    }
    for cap in p.adb_flag_serial.captures_iter(text) {
        if let Some(serial) = cap.get(2).map(|m| m.as_str()) {
            if !serial.is_empty() && serial != "<device>" {
                out.push((serial.to_string(), "<device>".into()));
            }
        }
    }
    if let Some(brace) = text.find('{') {
        if let Ok(embedded) = serde_json::from_str::<Value>(&text[brace..]) {
            collect_device_serial_replacements(&embedded, out);
        }
    }
}

fn redact_plain_text(text: &str, replacements: &[(String, String)]) -> String {
    let p = patterns();
    // Remove complete endpoints before inserting placeholders such as <device>
    // into a URL, which could otherwise leave its path token visible.
    let mut result = p.webhook_or_key.replace_all(text, "[已脱敏]").into_owned();
    for (source, replacement) in replacements {
        if !source.is_empty() {
            result = result.replace(source, replacement);
        }
    }
    result = p.windows_home_escaped.replace_all(&result, "<home>").into_owned();
    result = p.windows_home.replace_all(&result, "<home>").into_owned();
    result = p.unix_home.replace_all(&result, "<home>").into_owned();
    result = p.adb_tcp_ip.replace_all(&result, "<device>").into_owned();
    result = p.adb_tcp_host.replace_all(&result, "<device>").into_owned();
    result = p
        .adb_flag_serial
        .replace_all(&result, "${1}<device>")
        .into_owned();
    result = p
        .adb_offline_serial
        .replace_all(&result, "${1}<device>")
        .into_owned();
    result = p.adb_emulator.replace_all(&result, "<device>").into_owned();
    result = p
        .labeled_uid_ascii
        .replace_all(&result, "${1}${2}<redacted-uid>")
        .into_owned();
    result = p
        .labeled_uid_cjk
        .replace_all(&result, "${1}${2}<redacted-uid>")
        .into_owned();
    result = p
        .labeled_name_ascii
        .replace_all(&result, "${1}${2}<redacted-name>")
        .into_owned();
    result = p
        .labeled_name_cjk
        .replace_all(&result, "${1}${2}<redacted-name>")
        .into_owned();
    result = p
        .secret_token
        .replace_all(&result, "${1}${2}<redacted>")
        .into_owned();
    result
}

pub(crate) fn redact_text(text: &str, replacements: &[(String, String)]) -> String {
    if let Some(brace) = text.find('{') {
        if let Ok(mut embedded) = serde_json::from_str::<Value>(&text[brace..]) {
            let mut combined = replacements.to_vec();
            collect_device_serial_replacements(&embedded, &mut combined);
            combined.sort_by_key(|(src, _)| std::cmp::Reverse(src.len()));
            redact(&mut embedded, &combined);
            let prefix = redact_plain_text(&text[..brace], &combined);
            return format!("{prefix}{embedded}");
        }
    }
    redact_plain_text(text, replacements)
}

fn normalized_sensitive_key(key: &str) -> String {
    key.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

pub(crate) fn redact(value: &mut Value, replacements: &[(String, String)]) {
    let mut local_serials = Vec::new();
    collect_device_serial_replacements(value, &mut local_serials);
    if local_serials.is_empty() {
        redact_with(value, replacements);
    } else {
        let mut combined = replacements.to_vec();
        combined.extend(local_serials);
        combined.sort_by_key(|(src, _)| std::cmp::Reverse(src.len()));
        redact_with(value, &combined);
    }
}

fn redact_with(value: &mut Value, replacements: &[(String, String)]) {
    match value {
        Value::String(s) => *s = redact_text(s, replacements),
        Value::Array(a) => a.iter_mut().for_each(|v| redact_with(v, replacements)),
        Value::Object(o) => {
            for (key, val) in o.iter_mut() {
                match normalized_sensitive_key(key).as_str() {
                    "webhookurl" if !val.is_null() => {
                        *val = Value::String("[已脱敏]".into());
                    }
                    "uid" | "userid" | "friendcode" | "masterid"
                        if matches!(val, Value::String(_) | Value::Number(_)) =>
                    {
                        *val = Value::String("<redacted-uid>".into());
                    }
                    "mastername" | "username" | "nickname" | "playername" | "friendname"
                    | "accountname"
                        if matches!(val, Value::String(s) if !s.is_empty()) =>
                    {
                        *val = Value::String("<redacted-name>".into());
                    }
                    "serial" | "deviceserial" | "adbserial" | "selectedadbserial"
                        if matches!(val, Value::String(s) if !s.is_empty()) =>
                    {
                        *val = Value::String("<device>".into());
                    }
                    "apikey" | "authorization" | "accesstoken" | "refreshtoken" | "token"
                        if matches!(val, Value::String(s) if !s.is_empty()) =>
                    {
                        *val = Value::String("<redacted>".into());
                    }
                    _ => redact_with(val, replacements),
                }
            }
        }
        _ => {}
    }
}

/// Known source paths are removed from structured fields and embedded errors.
pub(super) fn collect_path_replacements(value: &Value, replacements: &mut Vec<(String, String)>) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                if matches!(
                    key.as_str(),
                    "runtimeExecutable"
                        | "codeDirectory"
                        | "path"
                        | "sourcePath"
                        | "templatePath"
                        | "imagePath"
                ) {
                    if let Some(path) = value.as_str() {
                        let normalized = path.replace('\\', "/");
                        if normalized.starts_with('/')
                            || normalized.as_bytes().get(1) == Some(&b':')
                        {
                            replacements.push((path.to_string(), "<local-file>".into()));
                        }
                    }
                }
                collect_path_replacements(value, replacements);
            }
        }
        Value::Array(array) => {
            for item in array {
                collect_path_replacements(item, replacements);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evicts_old_logs_by_count_and_bytes() {
        let mut b = Buffer::default();
        for _ in 0..MAX_ENTRIES + 1 {
            b.push("a".into());
        }
        assert_eq!(b.entries.len(), MAX_ENTRIES);
        b.push("b".repeat(MAX_BYTES));
        assert_eq!(b.entries.len(), 1);
        assert_eq!(b.bytes, MAX_BYTES);
    }
    #[test]
    fn redacts_nested_values_and_json_logs() {
        let replacements = vec![
            ("/Users/person".into(), "<home>".into()),
            ("127.0.0.1:5555".into(), "<device>".into()),
        ];
        let mut value = json!({"error": ["/Users/person/data 127.0.0.1:5555"]});
        redact(&mut value, &replacements);
        assert_eq!(value["error"][0], "<home>/data <device>");
    }
    #[test]
    fn persists_operation_logs_to_jsonl_and_rotates_on_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        append_persisted_log_line(dir.path(), r#"{"timeMs":1,"message":"first"}"#);
        append_persisted_log_line(dir.path(), r#"{"timeMs":2,"message":"second"}"#);
        let content = fs::read_to_string(dir.path().join(PERSISTED_LOG_FILE)).unwrap();
        assert!(content.contains("first") && content.contains("second"));

        fs::write(
            dir.path().join(PERSISTED_LOG_FILE),
            "x".repeat(PERSISTED_LOG_MAX_BYTES as usize),
        )
        .unwrap();
        append_persisted_log_line(dir.path(), r#"{"timeMs":3,"message":"after-rotate"}"#);
        assert!(dir.path().join(PERSISTED_LOG_PREV_FILE).is_file());
        let rotated = fs::read_to_string(dir.path().join(PERSISTED_LOG_FILE)).unwrap();
        assert_eq!(rotated.trim(), r#"{"timeMs":3,"message":"after-rotate"}"#);

        let tail = read_persisted_log_tail(dir.path(), 2);
        assert_eq!(tail.len(), 2);
        assert_eq!(tail[1], r#"{"timeMs":3,"message":"after-rotate"}"#);
    }

    #[test]
    fn deep_redaction_strips_pii_and_paths_while_preserving_gameplay_numbers() {
        let mut payload = json!({
            "uid": 100123456789u64,
            "masterName": "藤丸立香",
            "serial": "emulator-5554",
            "apiKey": "sk-secret-value",
            "message": "用户ID：100,123,456 御主名：咕哒子 /Users/alice/FGO C:\\Users\\Bob\\mash 192.168.1.9:5555",
            "battle": "消耗 10 魔力棱镜 · 余额 38,098 · HP 59,845 · QP 999,999,999 · 0 AP · 冠位钻研战〔魔术师〕 Ⅶ"
        });
        redact(&mut payload, &[]);
        assert_eq!(payload["uid"], "<redacted-uid>");
        assert_eq!(payload["masterName"], "<redacted-name>");
        assert_eq!(payload["serial"], "<device>");
        assert_eq!(payload["apiKey"], "<redacted>");
        let msg = payload["message"].as_str().unwrap();
        assert!(!msg.contains("100,123,456"));
        assert!(!msg.contains("咕哒子"));
        assert!(!msg.contains("alice"));
        assert!(!msg.contains("Bob"));
        assert!(!msg.contains("192.168.1.9:5555"));
        assert!(msg.contains("<redacted-uid>"));
        assert!(msg.contains("<redacted-name>"));
        assert!(msg.contains("<home>"));
        assert!(msg.contains("<device>"));
        assert_eq!(
            payload["battle"],
            "消耗 10 魔力棱镜 · 余额 38,098 · HP 59,845 · QP 999,999,999 · 0 AP · 冠位钻研战〔魔术师〕 Ⅶ"
        );
    }

    #[test]
    fn redacts_prefixed_structured_stream_logs_and_edge_formats() {
        let stream_line = r#"[mash-cv stderr] [scrcpy-startup] {"event":"attemptFailed","serial":"android.local:5565","error":"adb -s android.local:5565 wait-for-device failed"}"#;
        let redacted_stream = redact_text(stream_line, &[]);
        assert!(!redacted_stream.contains("android.local:5565"));
        assert!(redacted_stream.contains(r#""serial":"<device>""#));

        let usb_line = r#"[mash-cv stderr] [scrcpy-startup] {"event":"attemptFailed","serial":"R5CR123456X","error":"device R5CR123456X offline"}"#;
        let redacted_usb = redact_text(usb_line, &[]);
        assert!(!redacted_usb.contains("R5CR123456X"));

        let edge = r#"好友码：100,123,456 0 AP UID: 100123456789012345 masterName="John Doe" C:\Users\John Doe\mash token=abc123xyz"#;
        let redacted_edge = redact_text(edge, &[]);
        assert!(!redacted_edge.contains("100,123,456"));
        assert!(!redacted_edge.contains("100123456789012345"));
        assert!(!redacted_edge.contains("John Doe"));
        assert!(!redacted_edge.contains("abc123xyz"));
        assert!(redacted_edge.contains(" 0 AP "), "must not swallow 0 AP: {redacted_edge}");
        assert!(redacted_edge.contains("<home>\\mash"), "windows space username: {redacted_edge}");
    }
}
