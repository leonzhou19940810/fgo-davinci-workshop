//! Device-only preparation for the independent packet capture tool.
use crate::device_operation::OperationCancellation;
use crate::runner::LogLevel;
use crate::{adb::Adb, platform, Server};
use std::path::Path;
use std::time::Duration;

mod account_inventory;
mod api_setup;
pub(crate) use account_inventory::AccountInventory;
mod capture;
mod certificate;
mod client;
mod clipboard;
mod configuration;
mod credentials;
mod history;
mod inventory;
mod lifecycle;
pub(crate) mod manual_import;
mod onboarding;
mod picture_in_picture;
mod preflight;
mod response;
mod stop;
mod target;
mod version;
pub(crate) use capture::{
    start_capture, start_capture_preserving_game, CaptureStarted, StartCaptureError,
};
pub(crate) use configuration::{configure, CaptureConfiguration};
pub(crate) use credentials::{ApiKeyStore, AuthorizationPrompt, AuthorizationStore};
pub(crate) use history::{AutofillSource, CaptureHistoryState, CaptureRecord, HistoryStore};
pub(crate) use lifecycle::{stop_task, StopIntent};
#[cfg(test)]
pub(crate) use preflight::diagnose_using;
pub(crate) use preflight::{diagnose, CapturePreflight};
pub(crate) use response::{decode_account_json, AccountCapture, ResponseStatus, ResponseStore};
pub(crate) use target::{CaptureAppList, CaptureClientContext, CaptureTargetStore};
#[cfg(test)]
mod root_tests;
#[cfg(test)]
mod tests;

const CERT_PATHS: [&str; 3] = [
    "/data/user/0/com.reqable.android/files/certificate/reqable-ca.crt",
    "/data/user/0/com.reqable.android/files/certificate/reqable-root.crt",
    "/sdcard/Android/data/com.reqable.android/files/certificate/reqable-root.crt",
];
const INSTALL_SCRIPT: &str = include_str!("install_certificate.sh");
const APEX_INSTALL_SCRIPT: &str = include_str!("install_certificate_apex.sh");
type AdbCommand<'a> = dyn FnMut(&[&str]) -> Result<Vec<u8>, String> + 'a;

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CertificateInstallation {
    serial: String,
    already_installed: bool,
    fingerprint: String,
    message: String,
}

pub(crate) fn install(
    server: Server,
    package: &str,
    adb_path: &Path,
    selected: Option<&str>,
    cancellation: &OperationCancellation,
) -> Result<CertificateInstallation, String> {
    install_with_log_using(
        server,
        package,
        selected,
        &mut |args| run_adb(adb_path, args),
        &mut |level, message| {
            if level == LogLevel::Warn {
                eprintln!("[packet-capture] {message}");
            }
        },
        cancellation,
    )
}

/// Keep the same device selected across both preparation steps.
pub(crate) fn setup(
    server: Server,
    package: &str,
    adb_path: &Path,
    selected: Option<&str>,
    log: &mut dyn FnMut(LogLevel, &str),
    cancellation: &OperationCancellation,
) -> Result<CaptureConfiguration, String> {
    setup_controlled_using(
        server,
        package,
        selected,
        &mut |args| run_adb(adb_path, args),
        log,
        cancellation,
    )
}

fn setup_controlled_using(
    server: Server,
    package: &str,
    selected: Option<&str>,
    run: &mut AdbCommand<'_>,
    log: &mut dyn FnMut(LogLevel, &str),
    cancellation: &OperationCancellation,
) -> Result<CaptureConfiguration, String> {
    cancellation.check()?;
    log(LogLevel::Info, "开始抓包环境配置");
    let result: Result<CaptureConfiguration, String> = (|| {
        let installed = install_with_log_using(server, package, selected, run, log, cancellation)?;
        cancellation.check()?;
        log(
            LogLevel::Info,
            &format!("设备 {}：{}", installed.serial, installed.message),
        );
        log(
            LogLevel::Info,
            &format!("正在配置 Reqable，仅抓{} FGO…", target::label(server)),
        );
        let mut configured = configuration::configure_controlled_using(
            server,
            package,
            Some(&installed.serial),
            run,
            cancellation,
        )
        .map_err(|error| format!("证书已安装，环境配置未完成：{error}"))?;
        for warning in &configured.warnings {
            log(LogLevel::Warn, warning);
        }
        if configured.warnings.is_empty() {
            log(LogLevel::Info, "已关闭并验证 Reqable 的系统画中画权限");
        }
        configured.message = "环境配置完成，请点击开始按钮（设备重启后可能需要重新配置）".into();
        Ok(configured)
    })();
    if cancellation.is_cancelled() {
        // Cancellation must not hide a failed rollback; preserve its backup path
        // in the operation log even though this request's result is superseded.
        if let Err(error) = &result {
            if error.contains("未能确认回滚") {
                log(
                    LogLevel::Warn,
                    &format!("停止环境配置时回滚未完成：{error}"),
                );
            }
        }
        return Err("环境配置已停止".into());
    }
    match &result {
        Ok(configured) => log(LogLevel::Info, &configured.message),
        Err(error) => log(LogLevel::Warn, &format!("抓包环境配置失败：{error}")),
    }
    result
}

fn run_adb(adb_path: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = platform::output_with_timeout(
        crate::adb::adb_command(adb_path).args(args),
        Duration::from_secs(20),
    )
    .map_err(|error| format!("ADB 命令执行失败：{error}"))?;
    if !output.status.success() {
        let detail = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let detail = detail.trim();
        return Err(if detail.is_empty() {
            format!("ADB 命令异常退出（{}）", output.status)
        } else {
            detail.chars().take(1500).collect()
        });
    }
    Ok(output.stdout)
}

// Match only a bare exit status. Transport and script diagnostics must survive
// even when they mention the same exit code.
fn silent_adb_failure(error: &str, expected_code: Option<i32>) -> bool {
    let error = error.trim();
    if error.is_empty() {
        return true;
    }
    let status = error
        .strip_prefix("ADB 命令异常退出（")
        .and_then(|s| s.strip_suffix('）'))
        .unwrap_or(error);
    status
        .strip_prefix("exit status: ")
        .or_else(|| status.strip_prefix("exit code: "))
        .and_then(|code| code.parse::<i32>().ok())
        .is_some_and(|code| code != 0 && expected_code.is_none_or(|expected| expected == code))
}

fn reqable_installed(
    shell: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<bool, String> {
    match shell("pm path com.reqable.android") {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .any(|line| line.trim().starts_with("package:"))),
        // Android pm path can exit 1 without diagnostics for an absent package.
        Err(error) if silent_adb_failure(&error, Some(1)) => Ok(false),
        Err(error) => Err(error),
    }
}

// id -u writes a single decimal UID. An emulator may prepend a notice on
// stdout. Never accept a zero embedded in a warning or conflicting UID lines.
fn root_uid(output: &[u8]) -> bool {
    let text = String::from_utf8_lossy(output);
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .rev();
    lines.next() == Some("0") && !lines.any(|line| line.bytes().all(|b| b.is_ascii_digit()))
}

fn find_root(
    shell: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<&'static str, String> {
    // Probe the exact invocation used for subsequent quoted shell scripts.
    [
        "", "su -c", "su 0 sh -c", "/system/xbin/bstk/su -c",
        "su root sh -c", "/system/xbin/su -c", "/sbin/su -c",
    ]
    .into_iter()
    .find(|prefix| shell(&root_shell(prefix, "id -u")).is_ok_and(|output| root_uid(&output)))
    .ok_or_else(|| "无法取得 root 权限，请确认设备已 root 并允许 ADB 使用 root。MuMu 请在「开发者选项」开启「Root 权限」，确认 ADB 调试已开启本地连接、磁盘共享为「可写系统盘」，修改后重启模拟器。雷电模拟器请在 设置 → 其他设置 → ROOT 权限 中开启并重启模拟器".into())
}

fn select_serial(output: &str, selected: Option<&str>) -> Result<String, String> {
    let devices = Adb::ready_devices_from_output(output);
    // A saved explicit selection must never silently install onto another device.
    if let Some(serial) = selected {
        if !devices.iter().any(|device| device.serial == serial) {
            return Err(format!("所选 ADB 设备不在线：{serial}"));
        }
    }
    Adb::select_ready_serial(&devices, selected)?
        .ok_or_else(|| "未找到在线 ADB 设备，请先连接设备".into())
}

fn prepare_root_using(
    serial: &str,
    run: &mut AdbCommand<'_>,
    log: &mut dyn FnMut(LogLevel, &str),
    cancellation: &OperationCancellation,
) -> Result<&'static str, String> {
    cancellation.check()?;
    log(LogLevel::Info, "正在检查设备 root 权限…");
    let existing = find_root(&mut |script| {
        cancellation.check()?;
        run(&["-s", serial, "shell", script])
    });
    cancellation.check()?;
    if let Ok(root) = existing {
        log(LogLevel::Info, "设备 root 权限已确认");
        return Ok(root);
    }

    log(LogLevel::Info, "未取得 root 权限，正在尝试 adb root…");
    // A daemon restart can lose its reply. Verify the actual UID after reconnect
    // even when this command fails, rather than trusting its text or exit status.
    let requested = run(&["-s", serial, "root"]);
    cancellation.check()?;
    log(LogLevel::Info, "正在等待原设备重新连接并验证 root 权限…");
    let verified = verify_restarted_adb(serial, run, cancellation);
    cancellation.check()?;
    match verified {
        Ok(root) => {
            log(LogLevel::Info, "设备 root 权限已确认");
            Ok(root)
        }
        Err(error) => {
            let detail = match requested {
                Ok(bytes) => String::from_utf8_lossy(&bytes).trim().to_owned(),
                Err(error) => error,
            };
            let detail: String = detail.chars().take(300).collect();
            Err(if detail.is_empty() {
                error
            } else {
                format!("{error}；ADB 返回：{detail}")
            })
        }
    }
}

/// A restarted TCP daemon may disappear from adb's transport list entirely.
/// Reconnect only the selected endpoint. A successful connect message alone
/// proves neither transport readiness nor root access.
fn verify_restarted_adb(
    serial: &str,
    run: &mut AdbCommand<'_>,
    cancellation: &OperationCancellation,
) -> Result<&'static str, String> {
    let tcp = Adb::is_tcp_serial(serial);
    let attempts = if tcp { 4 } else { 1 };
    for attempt in 1..=attempts {
        if attempt > 1 {
            cancellation.wait(Duration::from_millis(500));
        }
        cancellation.check()?;
        let ready = if tcp {
            let _ = run(&["connect", serial]);
            cancellation.check()?;
            run(&["-s", serial, "get-state"]).and_then(|state| {
                if state.trim_ascii() == b"device" {
                    Ok(())
                } else {
                    Err(String::from_utf8_lossy(&state).trim().to_owned())
                }
            })
        } else {
            run(&["-s", serial, "wait-for-device"]).map(|_| ())
        };
        cancellation.check()?;
        if let Err(error) = ready {
            if attempt == attempts {
                return Err(format!(
                    "adb root 后等待设备 {serial} 重新连接失败：{error}"
                ));
            }
            continue;
        }
        let verified = find_root(&mut |script| {
            cancellation.check()?;
            run(&["-s", serial, "shell", script])
        });
        cancellation.check()?;
        if verified.is_ok() || attempt == attempts {
            return verified.map_err(|error| format!("adb root 后仍{error}"));
        }
    }
    unreachable!()
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn root_shell(prefix: &str, script: &str) -> String {
    if prefix.is_empty() {
        format!("sh -c {}", shell_quote(script))
    } else {
        format!("{prefix} {}", shell_quote(script))
    }
}

/// Preserve file bytes even when an emulator's shell translates LF to CRLF.
/// Callers bound the source read before encoding it. Keep command failures via
/// pipefail instead of treating an unreadable file as empty successful output.
fn read_shell_bytes(
    root: &str,
    script: &str,
    shell: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let script = format!("set -o pipefail; (\n{script}\n) | base64");
    let mut encoded = shell(&root_shell(root, &script))?;
    encoded.retain(|byte| !byte.is_ascii_whitespace());
    STANDARD
        .decode(encoded)
        .map_err(|_| "设备文件编码无效，无法读取原始内容".into())
}

#[cfg(test)]
fn install_using(
    selected: Option<&str>,
    run: &mut AdbCommand<'_>,
) -> Result<CertificateInstallation, String> {
    install_with_log_using(
        Server::Cn,
        target::package(Server::Cn),
        selected,
        run,
        &mut |_, _| {},
        &OperationCancellation::default(),
    )
}

fn install_with_log_using(
    server: Server,
    package: &str,
    selected: Option<&str>,
    run: &mut AdbCommand<'_>,
    log: &mut dyn FnMut(LogLevel, &str),
    cancellation: &OperationCancellation,
) -> Result<CertificateInstallation, String> {
    if !target::matches_server(server, package) {
        return Err("客户端包名与服务器不匹配".into());
    }
    cancellation.check()?;
    let devices = run(&["devices", "-l"])?;
    let serial = select_serial(&String::from_utf8_lossy(&devices), selected)?;
    cancellation.bind_device(&serial)?;
    let sdk: u32 = {
        let mut shell = |script: &str| {
            cancellation.check()?;
            run(&["-s", &serial, "shell", script])
        };
        if !reqable_installed(&mut shell)? {
            return Err("请先在设备上安装 Reqable".into());
        }
        let sdk = shell("getprop ro.build.version.sdk")?;
        String::from_utf8_lossy(&sdk)
            .trim()
            .parse()
            .map_err(|_| "无法读取设备的 Android 版本")?
    };
    if sdk < 21 {
        return Err("当前证书安装需要 Android 5 或以上版本".into());
    }
    let root = prepare_root_using(&serial, run, log, cancellation)?;
    log(LogLevel::Info, "正在安装并验证系统证书…");
    let mut shell = |script: &str| {
        cancellation.check()?;
        run(&["-s", &serial, "shell", script])
    };
    shell("am start -W -n com.reqable.android/.MainActivity")
        .map_err(|error| format!("无法打开 Reqable：{error}"))?;
    let (source_path, bytes) =
        onboarding::certificate_after_confirmation(root, &mut shell, log, cancellation)?;
    install_certificate(
        server,
        package,
        &serial,
        root,
        sdk,
        (source_path, &bytes),
        run,
        cancellation,
        &mut |message| log(LogLevel::Warn, message),
    )
}

fn install_certificate(
    server: Server,
    package: &str,
    serial: &str,
    root: &str,
    sdk: u32,
    (source_path, bytes): (&str, &[u8]),
    run: &mut AdbCommand<'_>,
    cancellation: &OperationCancellation,
    warn: &mut dyn FnMut(&str),
) -> Result<CertificateInstallation, String> {
    let cert = certificate::parse(bytes)?;
    let session_id = uuid::Uuid::new_v4().simple().to_string();
    let script = if sdk >= 34 {
        APEX_INSTALL_SCRIPT
    } else {
        INSTALL_SCRIPT
    }
    .replace("\r\n", "\n")
    .replace("__GAME_PACKAGE__", package)
    .replace("__GAME_LABEL__", target::label(server))
    .replace("__CERT_PATH__", source_path)
    .replace("__SOURCE_SHA256__", &cert.source_sha256)
    .replace("__SUBJECT_HASH__", &cert.subject_hash)
    .replace("__SESSION_ID__", &session_id);
    let mut shell = |command: &str| run(&["-s", serial, "shell", command]);
    cancellation.check()?;
    let result = match shell(&root_shell(root, &script)) {
        Err(error) if !root.is_empty() && silent_adb_failure(&error, None) => {
            run_temporary_installer(root, &session_id, &script, &mut shell, cancellation, warn)
        }
        result => result,
    }
    .map_err(|error| format!("安装系统证书失败：{error}"))?;
    let result = String::from_utf8_lossy(&result);
    let already_installed = match result.trim() {
        "MASH_CA_ALREADY_INSTALLED" => true,
        "MASH_CA_INSTALLED" => false,
        _ => return Err("证书安装未返回验证结果，请重试".into()),
    };
    Ok(CertificateInstallation {
        serial: serial.into(),
        already_installed,
        fingerprint: cert.fingerprint,
        message: if already_installed {
            "系统证书已验证，无需重复安装"
        } else {
            "证书已安装，设备重启后需重新安装"
        }
        .into(),
    })
}

// Some emulator su implementations silently reject long or multiline arguments.
// Upload as the ADB user. Only the root-owned copy is verified and executed.
fn run_temporary_installer(
    root: &str,
    session_id: &str,
    script: &str,
    shell: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    cancellation: &OperationCancellation,
    warn: &mut dyn FnMut(&str),
) -> Result<Vec<u8>, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use sha2::{Digest, Sha256};

    let path = format!("/data/local/tmp/mash-ca-run-{session_id}.sh");
    cancellation.check()?;
    let attempt = (|| {
        shell(&format!("umask 077; : > {path} && chmod 0700 {path}"))?;
        let mut forward = |command: &str| {
            cancellation.check()?;
            shell(command)
        };
        // 444 bytes encode to 592 ASCII bytes, leaving room for the path
        // and decoder within the emulator's 700-byte command budget.
        for chunk in script.as_bytes().chunks(444) {
            let encoded = STANDARD.encode(chunk);
            forward(&format!("printf %s {encoded} | base64 -d >> {path}"))?;
        }
        let digest = Sha256::digest(script.as_bytes());
        // Keep the directory outside shell-writable tmp so UID 2000 cannot
        // rename it between sha256sum and sh. Never clean a pre-existing path.
        let guard = format!(
            concat!(
                "set -e;umask 077;f={path};rdir=/data/local/mash-ca-root-{session_id};",
                r#"mkdir -m 0700 "$rdir";"#,
                r#"cleanup() {{ rm -f "$rdir/run.sh";rmdir "$rdir";rm -f "$f"; }};"#,
                r#"trap cleanup EXIT;trap "exit 1" HUP INT TERM;chown 0:0 "$rdir";"#,
                r#"cp -L "$f" "$rdir/run.sh";chmod 0700 "$rdir/run.sh";rm -f "$f";"#,
                r#"h=$(sha256sum "$rdir/run.sh");[ "${{h%% *}}" = {digest:x} ];"#,
                r#"sh "$rdir/run.sh""#
            ),
            path = path,
            session_id = session_id,
            digest = digest,
        );
        forward(&root_shell(root, &guard)).map_err(|error| {
            if error.trim().is_empty() {
                "临时脚本校验或执行失败".into()
            } else if silent_adb_failure(&error, None) {
                format!("临时脚本校验或执行失败：{error}")
            } else {
                error
            }
        })
    })();
    // Only this session's upload cleanup bypasses cancellation, including
    // when the upload or the root command failed before its trap could run.
    if let Err(error) = shell(&format!(r#"f={path};rm -f "$f""#)) {
        warn(&format!("清理临时证书脚本失败（{path}）：{error}"));
    }
    attempt
}
