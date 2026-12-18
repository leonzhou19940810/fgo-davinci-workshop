//! One-click local redacted diagnostic ZIP export for paused/failed CN workflows.
//! Strictly read-only, zero telemetry, zero game taps, zero state mutation, and
//! never starts sidecar/ADB or creates profile/runtime directories.
use super::archive::sha256;
use super::logs::{
    self, collect_device_serial_replacements, collect_text_device_serials, redact, redact_text,
};
use crate::sync_util::MutexExt;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::Manager;

const MAX_LOG_LINES: usize = 500;

fn sanitize_kind_slug(kind: &str) -> String {
    let slug: String = kind
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(32)
        .collect();
    if slug.is_empty() {
        "workflow".into()
    } else {
        slug
    }
}

fn merge_log_lines(in_memory: &str, persisted_tail: Vec<String>) -> Vec<String> {
    let mut merged = Vec::new();
    let mut seen = HashSet::new();
    for line in persisted_tail
        .into_iter()
        .chain(in_memory.lines().map(str::to_string))
    {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            merged.push(trimmed.to_string());
        }
    }
    if merged.len() > MAX_LOG_LINES {
        merged.drain(..merged.len() - MAX_LOG_LINES);
    }
    merged
}

fn read_optional_json_readonly(path: &Path) -> Value {
    fs::read_to_string(path)
        .ok()
        .map(|raw| {
            serde_json::from_str::<Value>(&raw)
                .unwrap_or_else(|err| json!({ "parseError": err.to_string() }))
        })
        .unwrap_or(Value::Null)
}

/// Strictly read-only snapshot of all persisted CN workflow & scheduler JSON files on disk:
/// - `<profile>/chapter-clear-workflow.json` (`cn_chapter_clear`)
/// - `<profile>/ember-workflow.json` (`cn_ember_workflow`)
/// - `<profile>/scheduler.json` (`scheduler`)
/// - `<profile>/workflows/*.json` (`battle-maintenance`, `bond`, `activity-entry`)
/// Never invokes recovery/migration routines that mutate running state or create directories.
pub(super) fn read_persisted_workflows_readonly(profile_dir: &Path) -> Value {
    let mut workflows_map = Map::new();
    let workflows_dir = profile_dir.join("workflows");
    if let Ok(entries) = fs::read_dir(&workflows_dir) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")))
            .collect();
        files.sort();
        for path in files {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            workflows_map.insert(stem.to_string(), read_optional_json_readonly(&path));
        }
    }

    let chapter = read_optional_json_readonly(&profile_dir.join("chapter-clear-workflow.json"));
    let settings = read_optional_json_readonly(&profile_dir.join("adb_settings.json"));
    let snapshot = |saved: &Value| {
        let wf = &saved["workflow"];
        if wf.is_null() {
            return Value::Null;
        }
        let current = wf["quests"]
            .as_array()
            .and_then(|quests| quests.iter().find(|q| q["questId"] == wf["currentQuestId"]))
            .unwrap_or(&Value::Null);
        let pod = saved["serial"]
            .as_str()
            .or_else(|| settings["selectedAdbSerial"].as_str())
            .and_then(|serial| settings["stormPods"].get(serial))
            .unwrap_or(&Value::Null);
        json!({
            "mode": wf["mode"].as_str().unwrap_or("free"),
            "apPolicy": wf.get("apPolicy").cloned().unwrap_or_else(|| json!({"kind": "zeroOnly"})),
            "waitingAp": wf["waitingAp"],
            "chapterId": wf["chapterId"],
            "currentQuestId": wf["currentQuestId"],
            "currentQuestTitle": current["title"],
            "catalogAp": current["catalogAp"],
            "observedPhaseAp": saved["storyPhaseAp"],
            "stormPodUnlock": pod["state"].as_str().unwrap_or("unknown"),
            "stormPodSource": pod["source"],
        })
    };
    json!({
        "chapterDiagnostics": snapshot(&chapter),
        "waitingStoryDiagnostics": snapshot(&chapter["waitingStory"]),
        "chapterClear": chapter,
        "ember": read_optional_json_readonly(&profile_dir.join("ember-workflow.json")),
        "scheduler": read_optional_json_readonly(&profile_dir.join("scheduler.json")),
        "workflows": workflows_map,
    })
}

/// Strictly read-only extraction of saved ADB serials from `<profile>/adb_settings.json`
/// so USB serials appearing in plain-text pause reasons or logs are also redacted.
pub(super) fn collect_saved_device_serials_readonly(
    profile_dir: &Path,
    replacements: &mut Vec<(String, String)>,
) {
    let adb_settings = read_optional_json_readonly(&profile_dir.join("adb_settings.json"));
    collect_device_serial_replacements(&adb_settings, replacements);
}

/// Returns `(resolved_path, noclobber)` where `noclobber == true` when we appended `.zip`
/// ourselves so publishing uses atomic `persist_noclobber` without a TOCTOU overwrite race.
fn resolve_zip_target_path(mut target: PathBuf) -> Result<(PathBuf, bool), String> {
    if !target
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        target.set_extension("zip");
        if target.exists() {
            return Err("目标 .zip 文件已存在，请直接选择带 .zip 后缀的文件名以确认覆盖".into());
        }
        return Ok((target, true));
    }
    Ok((target, false))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_workflow_diagnostic_zip(
    target: &Path,
    noclobber: bool,
    workflow_kind: &str,
    reason: &str,
    mut workflow_state: Value,
    mut environment: Value,
    raw_logs: &[String],
    replacements: &[(String, String)],
) -> Result<(), String> {
    let parent = target.parent().ok_or("无效保存位置")?;
    let exported_at_ms = super::now_ms();

    // Aggregate all known device serials across state, environment, reason, and every log line
    // BEFORE redacting so USB/hostname serials repeated across files or lines are uniformly masked.
    let mut unified_replacements = replacements.to_vec();
    collect_device_serial_replacements(&workflow_state, &mut unified_replacements);
    collect_device_serial_replacements(&environment, &mut unified_replacements);
    collect_text_device_serials(reason, &mut unified_replacements);
    for line in raw_logs {
        match serde_json::from_str::<Value>(line) {
            Ok(value) => collect_device_serial_replacements(&value, &mut unified_replacements),
            Err(_) => collect_text_device_serials(line, &mut unified_replacements),
        }
    }
    unified_replacements.sort_by_key(|(src, _)| std::cmp::Reverse(src.len()));
    unified_replacements.dedup();

    let redacted_reason = redact_text(reason, &unified_replacements);
    redact(&mut workflow_state, &unified_replacements);
    redact(&mut environment, &unified_replacements);

    let workflow_doc = json!({
        "schemaVersion": 1,
        "exportedAtMs": exported_at_ms,
        "workflowKind": sanitize_kind_slug(workflow_kind),
        "reason": redacted_reason,
        "persistedState": workflow_state,
    });
    let workflow_bytes = serde_json::to_vec_pretty(&workflow_doc).map_err(|e| e.to_string())?;
    let env_bytes = serde_json::to_vec_pretty(&environment).map_err(|e| e.to_string())?;

    let logs_text = raw_logs
        .iter()
        .map(|line| match serde_json::from_str::<Value>(line) {
            Ok(mut value) => {
                redact(&mut value, &unified_replacements);
                value.to_string()
            }
            Err(_) => json!({ "message": redact_text(line, &unified_replacements) }).to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    let log_bytes = logs_text.into_bytes();

    let payload_files: [(&str, &[u8]); 3] = [
        ("workflow-state.json", &workflow_bytes),
        ("environment.json", &env_bytes),
        ("logs.jsonl", &log_bytes),
    ];
    let manifest_entries: Vec<Value> = payload_files
        .iter()
        .map(|(path, bytes)| {
            json!({
                "path": path,
                "bytes": bytes.len(),
                "sha256": sha256(bytes),
            })
        })
        .collect();
    let manifest = json!({
        "schemaVersion": 1,
        "kind": "workflow-diagnostic",
        "redacted": true,
        "exportedAtMs": exported_at_ms,
        "workflowKind": sanitize_kind_slug(workflow_kind),
        "reason": redacted_reason,
        "files": manifest_entries,
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;

    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    {
        let mut zip = zip::ZipWriter::new(temp.as_file_mut());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("manifest.json", options)
            .map_err(|e| e.to_string())?;
        zip.write_all(&manifest_bytes).map_err(|e| e.to_string())?;
        for (name, bytes) in payload_files {
            zip.start_file(name, options).map_err(|e| e.to_string())?;
            zip.write_all(bytes).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    if noclobber {
        temp.persist_noclobber(target)
            .map_err(|e| format!("保存失败（目标文件可能已存在）：{}", e.error))?;
    } else {
        temp.persist(target).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn export_workflow_diagnostic_bundle(
    app: crate::ProfileApp,
    workflow_kind: String,
    reason: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let slug = sanitize_kind_slug(&workflow_kind);
        let stamp = super::now_ms();
        let target = app
            .file_dialog()
            .add_filter("ZIP", &["zip"])
            .set_title("导出脱敏工作流诊断包（纯本地，不含个人隐私）")
            .set_file_name(format!("mash-workflow-{slug}-{stamp}.zip"))
            .blocking_save_file();
        let Some(target) = target else {
            return Ok(None);
        };
        let (target, noclobber) =
            resolve_zip_target_path(target.into_path().map_err(|e| e.to_string())?)?;

        let profile_dir = crate::paths::profile_data_dir(&app);
        let workflows = read_persisted_workflows_readonly(&profile_dir);
        let server = app
            .state::<std::sync::Mutex<crate::Server>>()
            .lock_or_recover()
            .to_string();
        let environment = json!({
            "appVersion": app.package_info().version.to_string(),
            "platform": crate::runtime_platform_key(),
            "server": server,
        });

        let (_run_id, memory_logs) = logs::snapshot(&app);
        let persisted_logs = logs::read_persisted_log_tail(&profile_dir, MAX_LOG_LINES);
        let merged_logs = merge_log_lines(&memory_logs, persisted_logs);

        let mut replacements = Vec::new();
        collect_saved_device_serials_readonly(&profile_dir, &mut replacements);
        for path in [
            app.path().home_dir().ok(),
            Some(profile_dir),
            app.path().app_data_dir().ok(),
            app.path().resource_dir().ok(),
        ]
        .into_iter()
        .flatten()
        {
            let p = path.to_string_lossy().into_owned();
            replacements.push((p.clone(), "<local>".into()));
            replacements.push((p.replace('\\', "\\\\"), "<local>".into()));
        }
        logs::collect_path_replacements(&workflows, &mut replacements);
        logs::collect_path_replacements(&environment, &mut replacements);
        replacements.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));

        write_workflow_diagnostic_zip(
            &target,
            noclobber,
            &workflow_kind,
            &reason,
            workflows,
            environment,
            &merged_logs,
            &replacements,
        )?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn story_diagnostic_pairs_catalog_cost_and_pod_evidence_with_the_workflow_device() {
        let profile = tempfile::tempdir().unwrap();
        fs::write(profile.path().join("chapter-clear-workflow.json"), json!({
            "serial": "original", "workflow": {
                "chapterId": 108, "mode": "storyPush", "currentQuestId": 2,
                "apPolicy": {"kind":"naturalAp","reserve":3},
                "waitingAp": {"neededAp": 15}, "quests": [
                    {"questId": 1, "catalogAp": 0}, {"questId": 2, "title": "未来", "catalogAp": 30}
                ]
            }
        }).to_string()).unwrap();
        fs::write(
            profile.path().join("adb_settings.json"),
            json!({
                "selectedAdbSerial": "other", "stormPods": {
                    "original": {"state": "locked", "source": "terminalHud"},
                    "other": {"state": "unlocked", "source": "teamConfirm"}
                }
            })
            .to_string(),
        )
        .unwrap();
        let snapshot = read_persisted_workflows_readonly(profile.path());
        let d = &snapshot["chapterDiagnostics"];
        assert_eq!(d["mode"], "storyPush");
        assert_eq!(d["catalogAp"], 30);
        assert_eq!(d["currentQuestTitle"], "未来");
        assert_eq!(d["apPolicy"]["reserve"], 3);
        assert_eq!(d["waitingAp"]["neededAp"], 15);
        assert_eq!(d["stormPodUnlock"], "locked");
        assert_eq!(d["stormPodSource"], "terminalHud");
        assert!(!d.to_string().contains("original"));
    }

    #[test]
    fn scheduler_webhooks_are_redacted_in_every_exported_entry() {
        let profile = tempfile::tempdir().unwrap();
        let urls = [
            "https://open.feishu.cn/open-apis/bot/v2/hook/SECRET_FEISHU",
            "https://oapi.dingtalk.com/robot/send?access_token=SECRET_DING",
            "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=SECRET_WECOM",
            "http://custom.example/SECRET_OPAQUE",
        ];
        let scheduler = json!({
            "policy": {"webhookUrl": urls[0]},
            "history": [{"webhook_url": urls[1]}, {"WEBHOOKURL": urls[2]}, {"Webhook_Url": urls[3]}]
        });
        fs::write(profile.path().join("scheduler.json"), scheduler.to_string()).unwrap();
        let state = read_persisted_workflows_readonly(profile.path());
        assert_eq!(state["scheduler"], scheduler);
        let target = profile.path().join("diag.zip");
        let logs = [
            format!("推送 {}", urls.join(" ")),
            json!({"message": format!("日志 {}", scheduler)}).to_string(),
            "access_token=SECRET_FRAGMENT&key=SECRET_FRAGMENT2 ?key=SECRET_FRAGMENT3".into(),
        ];
        write_workflow_diagnostic_zip(
            &target,
            false,
            "scheduler",
            urls[0],
            state,
            json!({"host": urls[3]}),
            &logs,
            &[],
        )
        .unwrap();
        let mut zip = zip::ZipArchive::new(fs::File::open(target).unwrap()).unwrap();
        let mut checked_state = false;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).unwrap();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            assert!(!text.contains("SECRET_"), "{}", entry.name().unwrap());
            for url in urls {
                assert!(
                    !text.contains(url.split('/').nth(2).unwrap()),
                    "{}",
                    entry.name().unwrap()
                );
            }
            if entry.name().unwrap() == "workflow-state.json" {
                let value: Value = serde_json::from_str(&text).unwrap();
                let scheduler = &value["persistedState"]["scheduler"];
                assert_eq!(scheduler["policy"]["webhookUrl"], "[已脱敏]");
                for item in scheduler["history"].as_array().unwrap() {
                    assert_eq!(
                        item.as_object().unwrap().values().next().unwrap(),
                        "[已脱敏]"
                    );
                }
                checked_state = true;
            }
        }
        assert!(checked_state);
    }

    #[test]
    fn workflow_diagnostic_zip_redacts_offline_usb_serials_across_all_files_and_verifies_sha256() {
        let profile = tempfile::tempdir().unwrap();
        let workflows_dir = profile.path().join("workflows");
        fs::create_dir(&workflows_dir).unwrap();

        // Populate REAL production persistence paths on disk.
        let chapter_raw = json!({
            "workflow": {
                "id": "cc-real-42",
                "chapterId": 9135,
                "chapterName": "通古斯卡·圣域",
                "stage": "paused",
                "completedQuests": 7,
                "totalQuests": 19,
                "message": "所选 ADB 设备不在线：R5CR998877Z"
            },
            "serial": "R5CR998877Z"
        })
        .to_string();
        let ember_raw = json!({ "id": "ember-1", "stage": "readingResult", "serial": "USB_EMBER_01" }).to_string();
        let maint_raw = json!({ "id": "maint-1", "phase": "paused" }).to_string();
        let adb_raw = json!({ "selectedAdbSerial": "USB_SAVED_XYZ99" }).to_string();

        let chapter_path = profile.path().join("chapter-clear-workflow.json");
        let ember_path = profile.path().join("ember-workflow.json");
        fs::write(&chapter_path, &chapter_raw).unwrap();
        fs::write(&ember_path, &ember_raw).unwrap();
        fs::write(workflows_dir.join("battle-maintenance.json"), &maint_raw).unwrap();
        fs::write(profile.path().join("adb_settings.json"), &adb_raw).unwrap();

        let state = read_persisted_workflows_readonly(profile.path());
        let mut replacements = vec![("/Users/secretuser".into(), "<local>".into())];
        collect_saved_device_serials_readonly(profile.path(), &mut replacements);

        let env = json!({
            "appVersion": "0.36.0",
            "platform": "darwin-aarch64",
            "codeDirectory": "/Users/secretuser/mash/cv"
        });
        let logs = vec![
            r#"{"timeMs":1,"source":"cn","message":"路径 /Users/secretuser/data 设备 emulator-5554 余额 38,098"}"#.to_string(),
            json!({
                "timeMs": 2,
                "source": "sidecar",
                "message": r#"[mash-cv stderr] [scrcpy-startup] {"event":"attemptFailed","serial":"android.local:5565","error":"adb -s android.local:5565 failed"}"#
            })
            .to_string(),
            // Cross-line repeated USB serial: defined in line 3 structured JSON, echoed as plain text in line 4.
            json!({
                "timeMs": 3,
                "source": "sidecar",
                "message": r#"[mash-cv stderr] [scrcpy-startup] {"event":"attemptFailed","serial":"R5CR123456X","error":"device R5CR123456X offline"}"#
            })
            .to_string(),
            r#"{"timeMs":4,"source":"app","message":"重试连接 R5CR123456X 与 USB_SAVED_XYZ99 失败"}"#.to_string(),
            "plain log line UID: 100-123-456 御主名：测试御主".to_string(),
        ];

        let out_dir = tempfile::tempdir().unwrap();
        let target = out_dir.path().join("workflow-diag.zip");
        write_workflow_diagnostic_zip(
            &target,
            false,
            "chapterClear/../evil",
            "所选 ADB 设备不在线：R5CR998877Z（另见 USB_ONLY_IN_REASON）好友码：100,222,333",
            state,
            env,
            &logs,
            &replacements,
        )
        .unwrap();

        // Source workflow files on disk must be byte-for-byte untouched and no dirs created.
        assert_eq!(fs::read_to_string(&chapter_path).unwrap(), chapter_raw);
        assert_eq!(fs::read_to_string(&ember_path).unwrap(), ember_raw);
        assert!(!profile.path().join("runtime").exists());

        let mut zip = zip::ZipArchive::new(fs::File::open(&target).unwrap()).unwrap();
        let manifest: Value =
            serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap();
        assert_eq!(manifest["kind"], "workflow-diagnostic");
        assert_eq!(manifest["redacted"], true);
        assert_eq!(manifest["workflowKind"], "chapterClearevil");
        let manifest_reason = manifest["reason"].as_str().unwrap();
        assert!(!manifest_reason.contains("R5CR998877Z"));
        assert!(!manifest_reason.contains("100,222,333"));

        // Verify chapter-clear & ember persisted state actually landed in workflow-state.json!
        let wf_state: Value =
            serde_json::from_reader(zip.by_name("workflow-state.json").unwrap()).unwrap();
        assert_eq!(
            wf_state["persistedState"]["chapterClear"]["workflow"]["id"],
            "cc-real-42"
        );
        assert_eq!(
            wf_state["persistedState"]["chapterClear"]["workflow"]["stage"],
            "paused"
        );
        assert_eq!(
            wf_state["persistedState"]["chapterClear"]["workflow"]["completedQuests"],
            7
        );
        assert_eq!(wf_state["persistedState"]["ember"]["id"], "ember-1");
        assert_eq!(
            wf_state["persistedState"]["workflows"]["battle-maintenance"]["id"],
            "maint-1"
        );

        for entry in manifest["files"].as_array().unwrap() {
            let name = entry["path"].as_str().unwrap();
            let mut bytes = Vec::new();
            zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
            assert_eq!(entry["bytes"].as_u64().unwrap(), bytes.len() as u64);
            assert_eq!(entry["sha256"].as_str().unwrap(), sha256(&bytes));
            let text = String::from_utf8(bytes).unwrap();
            for forbidden in [
                "secretuser",
                "emulator-5554",
                "android.local:5565",
                "R5CR123456X",
                "R5CR998877Z",
                "USB_EMBER_01",
                "USB_SAVED_XYZ99",
                "100-123-456",
                "测试御主",
            ] {
                assert!(!text.contains(forbidden), "{name} leaked {forbidden}: {text}");
            }
        }

        let logs_str = std::io::read_to_string(zip.by_name("logs.jsonl").unwrap()).unwrap();
        let parsed_lines: Vec<Value> = logs_str
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(parsed_lines.len(), 5);
        assert!(parsed_lines[0]["message"].as_str().unwrap().contains("38,098"));
    }

    #[test]
    fn resolve_zip_target_path_uses_noclobber_when_appending_extension() {
        let dir = tempfile::tempdir().unwrap();
        let existing_zip = dir.path().join("report.zip");
        fs::write(&existing_zip, b"existing").unwrap();
        assert!(resolve_zip_target_path(dir.path().join("report")).is_err());

        let (explicit, explicit_noclobber) =
            resolve_zip_target_path(existing_zip.clone()).unwrap();
        assert_eq!(explicit, existing_zip);
        assert!(!explicit_noclobber);

        let (appended, appended_noclobber) =
            resolve_zip_target_path(dir.path().join("fresh")).unwrap();
        assert_eq!(appended, dir.path().join("fresh.zip"));
        assert!(appended_noclobber);

        // Even if fresh.zip appears right before persist, noclobber refuses to overwrite it.
        fs::write(&appended, b"raced").unwrap();
        assert!(write_workflow_diagnostic_zip(
            &appended,
            true,
            "chapterClear",
            "reason",
            json!({}),
            json!({}),
            &[],
            &[],
        )
        .is_err());
        assert_eq!(fs::read(&appended).unwrap(), b"raced");
    }
}
