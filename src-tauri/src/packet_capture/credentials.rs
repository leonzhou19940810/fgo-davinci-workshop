//! Device-scoped API keys. Never returned over IPC or included in diagnostics.
use super::{
    api_setup::CopyTokenError, capture::decode_status, client, clipboard::ClipboardReader, run_adb,
};
use crate::device_operation::OperationCancellation;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

mod manual;
pub(crate) use manual::{AuthorizationPrompt, AuthorizationStore};

pub(crate) struct ApiKeyStore(PathBuf);

impl ApiKeyStore {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(path)
    }

    fn read(&self) -> Result<BTreeMap<String, String>, String> {
        match std::fs::read(&self.0) {
            Ok(bytes) if bytes.len() <= 1024 * 1024 => serde_json::from_slice(&bytes)
                .map_err(|_| "Reqable API key 配置无法读取，请检查本地配置文件".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            _ => Err("Reqable API key 配置无法读取".into()),
        }
    }

    fn get(&self, serial: &str) -> Result<Option<String>, String> {
        Ok(self.read()?.remove(serial))
    }

    fn save(&self, serial: &str, key: &str) -> Result<(), String> {
        let mut keys = self.read()?;
        keys.insert(serial.into(), key.into());
        // Atomic storage uses a private temporary file; existing data survives a failed save.
        crate::storage::write_json_atomic(&self.0, &keys, "Reqable API key 配置")
            .map_err(|_| "保存 Reqable API key 失败，请检查应用数据目录权限".into())
    }
}

pub(super) fn needs_api_key(version: &str) -> bool {
    super::version::parse(version).is_some_and(|parts| parts >= [3, 3, 9])
}

/// Device verification harness: production uses authorize_automatically inside
/// the capture operation so the same device lease spans setup and collection.
#[cfg(test)]
fn initialize_api_access(
    adb_path: &Path,
    serial: &str,
    cancellation: &OperationCancellation,
    keys: &ApiKeyStore,
    jar_path: &Path,
    progress: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let authorization = AuthorizationStore::default();
    client::on_device(adb_path, serial, |port, _| {
        authorize_automatically(
            keys,
            adb_path,
            jar_path,
            serial,
            port,
            cancellation,
            &authorization,
            progress,
        )
        .map(|_| ())
    })
}

pub(super) fn authorize_automatically(
    store: &ApiKeyStore,
    adb_path: &Path,
    jar_path: &Path,
    serial: &str,
    port: u16,
    cancellation: &OperationCancellation,
    authorization: &AuthorizationStore,
    progress: &mut dyn FnMut(&str),
) -> Result<String, String> {
    authorize_automatically_with(
        store,
        adb_path,
        jar_path,
        serial,
        port,
        cancellation,
        authorization,
        progress,
        &mut |adb_path, serial, cancellation, progress| {
            let connect = || ClipboardReader::start(adb_path, jar_path, serial, cancellation);
            let mut clipboard = connect().map_err(CopyTokenError::Other)?;
            let display_id =
                super::api_setup::copy_sync_token(adb_path, serial, cancellation, progress)?;
            let started = Instant::now();
            let mut next_pull = started + Duration::from_millis(300);
            let focused = || {
                let current = reqable_input_display(&mut |cmd| {
                    run_adb(adb_path, &["-s", serial, "shell", cmd])
                })?;
                if current != display_id {
                    return Err("Reqable 前台显示屏已变化".into());
                }
                Ok(true)
            };
            loop {
                cancellation.check().map_err(CopyTokenError::Other)?;
                if started.elapsed() > Duration::from_secs(30) {
                    return Err(CopyTokenError::Other(
                        "未能自动读取 Reqable 专用令牌".into(),
                    ));
                }
                if !pull_due(&mut next_pull, Instant::now()) {
                    cancellation.wait(Duration::from_millis(100));
                    continue;
                }
                let Some(text) = clipboard
                    .pull_current_text(focused, cancellation, connect)
                    .map_err(CopyTokenError::Other)?
                else {
                    continue;
                };
                let Some(key) = candidate(&text) else {
                    continue;
                };
                match validate_saved_key(
                    &mut |timeout| validate_with_timeout(port, key, timeout),
                    &mut || cancellation.wait(Duration::from_millis(250)),
                    cancellation,
                ) {
                    Ok(()) => {
                        cancellation.check().map_err(CopyTokenError::Other)?;
                        return Ok(key.into());
                    }
                    Err(error) if error == client::AUTHENTICATION_FAILED => continue,
                    Err(error) => return Err(CopyTokenError::Other(error)),
                }
            }
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn authorize_automatically_with(
    store: &ApiKeyStore,
    adb_path: &Path,
    jar_path: &Path,
    serial: &str,
    port: u16,
    cancellation: &OperationCancellation,
    authorization: &AuthorizationStore,
    progress: &mut dyn FnMut(&str),
    auto_acquire: &mut dyn FnMut(
        &Path,
        &str,
        &OperationCancellation,
        &mut dyn FnMut(&str),
    ) -> Result<String, CopyTokenError>,
) -> Result<String, String> {
    cancellation.check()?;
    if let Some(key) = store.get(serial)? {
        match validate_saved_key(
            &mut |timeout| validate_with_timeout(port, &key, timeout),
            &mut || cancellation.wait(Duration::from_millis(250)),
            cancellation,
        ) {
            Ok(()) => return Ok(key),
            Err(error)
                if error == client::AUTHENTICATION_FAILED || error == client::API_DISABLED => {}
            Err(error) => return Err(error),
        }
    }
    match auto_acquire(adb_path, serial, cancellation, progress) {
        Ok(key) => {
            cancellation.check()?;
            store.save(serial, &key)?;
            progress("Reqable 专用访问令牌已自动验证并保存");
            Ok(key)
        }
        Err(CopyTokenError::LicenseAgreement(message)) => {
            cancellation.check()?;
            Err(message)
        }
        Err(CopyTokenError::Other(error)) => {
            cancellation.check()?;
            let prompt_message = format!(
                "自动配置 Reqable API 未成功（{error}）。请在模拟器保持 Reqable 在前台，开启「设置 → API服务」并点击令牌复制（工房会自动从模拟器剪贴板读取，无需在电脑按 Ctrl+V）；若仍未识别，可开启模拟器剪贴板共享后粘贴，或直接改用页面上的「手动导入抓包」。"
            );
            progress(&format!(
                "自动配置 Reqable API 未成功（{error}）；请在 Reqable 手动开启「API服务」并复制访问令牌，或手动输入 API key"
            ));
            authorize_interactive(
                store,
                adb_path,
                jar_path,
                serial,
                port,
                cancellation,
                authorization,
                Some(&prompt_message),
                progress,
            )
        }
    }
}

fn candidate(text: &str) -> Option<&str> {
    let key = text.trim();
    // Bearer-token syntax; accept UUIDs and future token formats without guessing
    // a Reqable-specific prefix. The API itself is the authority on validity.
    (key.len() >= 8
        && key.len() <= 4096
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b)))
    .then_some(key)
}

pub(super) fn authorize(
    store: &ApiKeyStore,
    adb_path: &Path,
    jar_path: &Path,
    serial: &str,
    port: u16,
    cancellation: &OperationCancellation,
    authorization: &AuthorizationStore,
    progress: &mut dyn FnMut(&str),
) -> Result<String, String> {
    cancellation.check()?;
    let saved = store.get(serial)?;
    if let Some(key) = &saved {
        match validate_saved_key(
            &mut |timeout| {
                let client = client::Client::with_api_key(Some(key))?;
                let bytes = client.request_with_timeout(
                    port,
                    "/capture/live/status",
                    None,
                    4096,
                    timeout,
                )?;
                decode_status(&bytes).map(|_| ())
            },
            &mut || cancellation.wait(Duration::from_millis(250)),
            cancellation,
        ) {
            Ok(()) => {
                cancellation.check()?;
                return Ok(key.clone());
            }
            Err(error) if error == client::AUTHENTICATION_FAILED => {}
            Err(error) => return Err(error),
        }
    }
    cancellation.check()?;
    authorize_interactive(
        store,
        adb_path,
        jar_path,
        serial,
        port,
        cancellation,
        authorization,
        None,
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn authorize_interactive(
    store: &ApiKeyStore,
    adb_path: &Path,
    jar_path: &Path,
    serial: &str,
    port: u16,
    cancellation: &OperationCancellation,
    authorization: &AuthorizationStore,
    initial_prompt: Option<&str>,
    progress: &mut dyn FnMut(&str),
) -> Result<String, String> {
    cancellation.check()?;
    let session = match initial_prompt {
        Some(message) => authorization.begin_with_message(serial, cancellation, message),
        None => authorization.begin(serial, cancellation),
    };
    let connect = || ClipboardReader::start(adb_path, jar_path, serial, cancellation);
    let mut clipboard = match connect() {
        Ok(reader) => Some(reader),
        Err(_) => {
            cancellation.check()?;
            session.feedback(
                "自动读取模拟器剪贴板不可用。请开启 Reqable「设置 → API服务」，手动输入 API key 或开启模拟器剪贴板共享后粘贴，也可改用「手动导入抓包」。",
            );
            None
        }
    };
    if initial_prompt.is_none() {
        progress("API 服务开启后，请创建 API key 并点击复制，或手动输入");
    }
    let started = Instant::now();
    let mut next_pull = started + Duration::from_secs(1);
    let mut previous_auto = None;
    loop {
        cancellation.check()?;
        if started.elapsed() >= Duration::from_secs(120) {
            return Err("等待 API key 超时，请重新开始并复制或手动输入 API key".into());
        }
        let mut text = session.claim_for_validation(None)?;
        if text.is_none() {
            if let Some(reader) = clipboard.as_mut() {
                if !pull_due(&mut next_pull, Instant::now()) {
                    cancellation.wait(Duration::from_millis(100));
                    continue;
                }
                let mut not_foreground = false;
                let reply = reader.pull_current_text(
                    || {
                        let focused = reqable_focused(adb_path, serial)?;
                        not_foreground |= !focused;
                        Ok(focused)
                    },
                    cancellation,
                    connect,
                );
                let automatic = match reply {
                    Ok(value) => clipboard_candidate(
                        &session,
                        value,
                        not_foreground,
                        &mut previous_auto,
                        Instant::now(),
                    ),
                    Err(error) => {
                        cancellation.check()?;
                        session.feedback(&format!("{error}，请手动输入 Reqable API key"));
                        clipboard = None;
                        None
                    }
                };
                text = session.claim_for_validation(automatic)?;
            } else {
                cancellation.wait(Duration::from_millis(100));
            }
        }
        let Some(text) = text else {
            continue;
        };
        let Some(key) = candidate(&text) else {
            continue;
        };
        let result = validate_saved_key(
            &mut |timeout| validate_with_timeout(port, key, timeout),
            &mut || cancellation.wait(Duration::from_millis(250)),
            cancellation,
        );
        match result {
            Ok(()) => {
                cancellation.check()?;
                drop(clipboard);
                cancellation.check()?;
                store.save(serial, key)?;
                progress("API key 已验证并保存，正在启动抓包…");
                return Ok(key.into());
            }
            Err(error) if error == client::AUTHENTICATION_FAILED => {
                session.feedback("API key 认证失败，请检查后重新复制或输入");
            }
            Err(error) => {
                cancellation.check()?;
                session.feedback(&format!("{error}；请恢复连接后重新提交 API key"));
            }
        }
    }
}

fn clipboard_candidate(
    session: &manual::AuthorizationSession,
    value: Option<String>,
    not_foreground: bool,
    previous: &mut Option<(String, Instant)>,
    now: Instant,
) -> Option<String> {
    if not_foreground {
        session.feedback("Reqable 不在前台，请切到 Reqable 后复制或手动输入 API key");
        return None;
    }
    let text = value?;
    if text.trim().is_empty() {
        return None;
    }
    if candidate(&text).is_none() {
        session.feedback("复制内容格式无效，请复制 Reqable 访问令牌或手动输入 API key");
        return None;
    }
    if !retry_auto_key(previous, &text, now) {
        return None;
    }
    *previous = Some((text.clone(), now));
    Some(text)
}

pub(super) fn probe_access(port: u16, cancellation: &OperationCancellation) -> Result<(), String> {
    validate_saved_key(
        &mut |timeout| {
            let bytes = client::Client::new()?.request_with_timeout(
                port,
                "/capture/live/status",
                None,
                4096,
                timeout,
            )?;
            decode_status(&bytes).map(|_| ())
        },
        &mut || cancellation.wait(Duration::from_millis(250)),
        cancellation,
    )
}

fn retry_auto_key(previous: &Option<(String, Instant)>, value: &str, now: Instant) -> bool {
    previous.as_ref().is_none_or(|(key, last)| {
        key != value || now.duration_since(*last) >= Duration::from_secs(3)
    })
}

fn reqable_focused(adb_path: &Path, serial: &str) -> Result<bool, String> {
    check_reqable_focus(&mut |command| run_adb(adb_path, &["-s", serial, "shell", command]))
}

fn pull_due(next: &mut Instant, now: Instant) -> bool {
    if now < *next {
        return false;
    }
    *next = now + Duration::from_secs(1);
    true
}

fn check_reqable_focus(
    shell: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<bool, String> {
    // "windows" lists individual windows but omits mCurrentFocus on some Android
    // emulators. It is a display property; query displays first, then the full
    // dump for ROMs which expose it only there. Missing metadata is not background.
    for command in ["dumpsys window displays", "dumpsys window"] {
        if let Ok(window) = shell(command) {
            if let Some(focused) = reqable_has_focus(&window) {
                return Ok(focused);
            }
        }
    }
    Err("无法读取模拟器的前台窗口信息，请保持 Reqable 打开后重试".into())
}

pub(super) fn reqable_input_display(
    shell: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<u32, String> {
    for command in ["dumpsys window displays", "dumpsys window"] {
        let Ok(window) = shell(command) else { continue };
        match reqable_focus(&window) {
            Some((true, Some(id))) => return Ok(id),
            Some((false, _)) => return Err("Reqable 不在前台，已停止自动配置".into()),
            _ => {}
        }
    }
    Err("无法确认 Reqable 顶层显示屏，请手动输入 API key".into())
}

fn reqable_has_focus(window: &[u8]) -> Option<bool> {
    reqable_focus(window).map(|(focused, _)| focused)
}

fn reqable_focus(window: &[u8]) -> Option<(bool, Option<u32>)> {
    let dump = String::from_utf8_lossy(window);
    // Each keep-alive tab has mCurrentFocus. Only the top logical display
    // owns keyboard focus. Never infer it from the presence of a Reqable tab.
    let mut top = None;
    let mut display = None;
    let mut focus = Vec::new();
    let mut displays = std::collections::BTreeSet::new();
    let current = dump
        .rsplit_once("WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)")
        .map_or(dump.as_ref(), |(_, tail)| tail);
    for line in current.lines().map(str::trim) {
        if let Some(value) = line.strip_prefix("mTopFocusedDisplayId=") {
            let Ok(id) = value.trim().parse::<u32>() else {
                return Some((false, None));
            };
            if top.replace(id).is_some_and(|prior| prior != id) {
                return Some((false, None));
            }
        } else if let Some(value) = line
            .strip_prefix("Display: mDisplayId=")
            .or_else(|| line.strip_prefix("Display #"))
            .or_else(|| line.strip_prefix("mDisplayId="))
        {
            display = value
                .split_whitespace()
                .next()
                .and_then(|s| s.trim_end_matches(':').parse::<u32>().ok());
            displays.extend(display);
        } else if let Some(value) = line
            .strip_prefix("mCurrentFocus=")
            .filter(|s| !s.trim().is_empty())
        {
            let reqable = value.split_whitespace().any(|part| {
                part.starts_with("com.reqable.android/")
                    || part.trim_end_matches('}') == "com.reqable.android"
            });
            focus.push((display, reqable));
        }
    }
    if top.is_none() && displays.len() > 1 {
        return None;
    }
    if top.is_some() && focus.iter().any(|(id, _)| id.is_none()) {
        return None;
    }
    let mut relevant = focus
        .iter()
        .filter(|(id, _)| top.is_none() || *id == top)
        .peekable();
    relevant.peek()?;
    Some((relevant.all(|(_, reqable)| *reqable), top))
}

fn validate_with_timeout(port: u16, key: &str, timeout: Duration) -> Result<(), String> {
    let client = client::Client::with_api_key(Some(key))?;
    let bytes = client.request_with_timeout(port, "/capture/live/status", None, 4096, timeout)?;
    decode_status(&bytes).map(|_| ())
}

fn validate_saved_key(
    validate: &mut dyn FnMut(Duration) -> Result<(), String>,
    pause: &mut dyn FnMut(),
    cancellation: &OperationCancellation,
) -> Result<(), String> {
    // Preserve tolerance for a slow status response without multiplying the
    // original 30-second request timeout by the number of readiness retries.
    let started = Instant::now();
    for attempt in 0..12 {
        cancellation.check()?;
        let remaining = Duration::from_secs(30).saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err("Reqable 控制接口尚未就绪，请稍后重试".into());
        }
        let result = validate(remaining);
        cancellation.check()?;
        match result {
            Err(error)
                if attempt < 11
                    && client::is_transient_error(&error)
                    && started.elapsed() < Duration::from_secs(30) =>
            {
                pause()
            }
            result => return result,
        }
    }
    unreachable!("the final validation attempt always returns")
}

#[cfg(test)]
mod tests;
