//! Read-only Android capture diagnostics. Never install, launch, or reconfigure.
use super::{
    certificate, find_root, read_shell_bytes, root_shell, run_adb, select_serial, target,
    AdbCommand, CERT_PATHS,
};
use crate::{device_operation::OperationCancellation, Server};
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CapturePreflight {
    pub(crate) serial: String,
    pub(crate) package_name: String,
    pub(crate) android_api_level: Option<u32>,
    pub(crate) reqable_installed: bool,
    pub(crate) reqable_version: Option<String>,
    pub(crate) root_already_available: bool,
    /// None means the public CA or the required mount namespace was unreadable.
    pub(crate) certificate_installed: Option<bool>,
    /// A preflight never opens Reqable or creates an ADB forwarding. Authentication
    /// is checked by the existing capture-start flow with its saved device key.
    pub(crate) api_authorization: &'static str,
    pub(crate) warnings: Vec<String>,
}

pub(crate) fn diagnose(
    server: Server,
    package: &str,
    adb_path: &Path,
    selected: Option<&str>,
    cancellation: &OperationCancellation,
) -> Result<CapturePreflight, String> {
    diagnose_using(server, package, selected, cancellation, &mut |args| {
        run_adb(adb_path, args)
    })
}

pub(crate) fn diagnose_using(
    server: Server,
    package: &str,
    selected: Option<&str>,
    cancellation: &OperationCancellation,
    run: &mut AdbCommand<'_>,
) -> Result<CapturePreflight, String> {
    if !target::matches_server(server, package) {
        return Err("客户端包名与服务器不匹配".into());
    }
    cancellation.check()?;
    let devices = run(&["devices", "-l"])?;
    let serial = select_serial(&String::from_utf8_lossy(&devices), selected)?;
    cancellation.bind_device(&serial)?;
    let mut shell = |script: &str| {
        cancellation.check()?;
        run(&["-s", &serial, "shell", script])
    };
    let mut warnings = Vec::new();
    let android_api_level = shell("getprop ro.build.version.sdk")
        .ok()
        .and_then(|bytes| String::from_utf8_lossy(&bytes).trim().parse::<u32>().ok());
    if android_api_level.is_none() {
        warnings.push("未能读取 Android 版本".into());
    }
    // Package visibility is an actual device observation, not inferred from
    // an app-data directory left over by a previous installation.
    let reqable_installed = super::reqable_installed(&mut shell)?;
    let reqable_version = if reqable_installed {
        shell("dumpsys package com.reqable.android")
            .ok()
            .and_then(|bytes| {
                String::from_utf8_lossy(&bytes).lines().find_map(|line| {
                    line.trim()
                        .strip_prefix("versionName=")
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                })
            })
    } else {
        None
    };
    if let Some(version) = &reqable_version {
        if super::version::parse(version).is_some_and(|value| value < [3, 3, 5]) {
            warnings.push("当前 Reqable 版本低于控制接口要求的 3.3.5".into());
        }
    } else if reqable_installed {
        warnings.push("未能读取 Reqable 版本，启动时将验证控制接口".into());
    }
    // Unlike prepare_root_using this only tries an already available root shell.
    // It must never issue `adb root` or restart the daemon during diagnosis.
    let root = find_root(&mut shell).ok();
    cancellation.check()?;
    let certificate_installed = match (reqable_installed, root, android_api_level) {
        (true, Some(root), Some(sdk)) if sdk >= 21 => {
            inspect_certificate(root, sdk, package, &mut shell, &mut warnings)
                .map(|state| matches!(state, CertificateState::Installed))
        }
        _ => None,
    };
    cancellation.check()?;
    Ok(CapturePreflight {
        serial,
        package_name: package.into(),
        android_api_level,
        reqable_installed,
        reqable_version,
        root_already_available: root.is_some(),
        certificate_installed,
        api_authorization: "notChecked",
        warnings,
    })
}

pub(super) enum CertificateState {
    Installed,
    Missing { path: &'static str, bytes: Vec<u8> },
}

pub(super) fn inspect_certificate(
    root: &str,
    sdk: u32,
    package: &str,
    shell: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    warnings: &mut Vec<String>,
) -> Option<CertificateState> {
    let source = CERT_PATHS.iter().find_map(|path| {
        read_shell_bytes(root, &format!("head -c 65537 {path}"), shell)
            .ok()
            .map(|bytes| (*path, bytes))
    });
    let Some((path, bytes)) = source else {
        warnings.push("未能读取 Reqable 公共 CA，请先完成应用初始化".into());
        return None;
    };
    let cert = match certificate::parse(&bytes) {
        Ok(cert) => cert,
        Err(error) => {
            warnings.push(error);
            return None;
        }
    };
    // Inspect files through each process root instead of changing its mount
    // namespace. Android 14 future app processes inherit a Zygote namespace;
    // absence of a readable Zygote is unknown, never an installation success.
    let trust_dir = if sdk >= 34 {
        "/apex/com.android.conscrypt/cacerts"
    } else {
        "/system/etc/security/cacerts"
    };
    // Android 14+ overlays belong to Zygote and app mount namespaces.
    // The ADB shell itself may legitimately retain the stock APEX trust store.
    let shell_check = if sdk < 34 {
        r#"if ! check_dir "$trust_dir"; then echo MASH_CA_MISSING; exit 0; fi"#
    } else {
        ""
    };
    let zygote = if sdk >= 34 {
        "pids=\"$(pidof zygote 2>/dev/null || true) $(pidof zygote64 2>/dev/null || true)\"\n[ -n \"$(printf %s \"$pids\" | tr -d ' ')\" ] || exit 2"
    } else {
        "pids=''"
    };
    let script = format!(
        r#"set -eu
source_cert={path}
trust_dir={trust_dir}
hash={hash}
test "$(sha256sum "$source_cert" | cut -d ' ' -f 1)" = {expected} || exit 2
check_dir() {{
  test -r "$1" || exit 2
  for candidate in "$1/$hash."*; do
    test -f "$candidate" || continue
    cmp -s "$source_cert" "$candidate" && return 0
  done
  return 1
}}
{shell_check}
{zygote}
pids="$pids $(pidof com.reqable.android 2>/dev/null || true) $(pidof {package} 2>/dev/null || true)"
for pid in $pids; do
  case "$pid" in *[!0-9]*|'') exit 2;; esac
  if ! check_dir "/proc/$pid/root$trust_dir"; then echo MASH_CA_MISSING; exit 0; fi
done
echo MASH_CA_PRESENT"#,
        hash = cert.subject_hash,
        expected = cert.source_sha256
    );
    match shell(&root_shell(root, &script))
        .ok()
        .as_deref()
        .map(<[u8]>::trim_ascii)
    {
        Some(b"MASH_CA_PRESENT") => Some(CertificateState::Installed),
        Some(b"MASH_CA_MISSING") => Some(CertificateState::Missing { path, bytes }),
        _ => {
            warnings.push("未能确认系统证书对当前游戏进程可见".into());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet_capture::tests::encoded_shell_output;

    fn fake(
        installed: bool,
        rooted: bool,
        certificate: Option<&str>,
        sdk: u32,
    ) -> (CapturePreflight, Vec<String>) {
        let mut commands = Vec::new();
        let report = diagnose_using(
            Server::Cn,
            "com.bilibili.fatego",
            Some("device"),
            &OperationCancellation::default(),
            &mut |args| {
                if args == ["devices", "-l"] {
                    return Ok(b"List of devices attached\ndevice device\n".to_vec());
                }
                assert_eq!(&args[..3], &["-s", "device", "shell"]);
                let script = args[3];
                commands.push(script.into());
                match script {
                    "getprop ro.build.version.sdk" => Ok(sdk.to_string().into_bytes()),
                    "pm path com.reqable.android" => Ok(if installed {
                        b"package:/reqable/base.apk".to_vec()
                    } else {
                        Vec::new()
                    }),
                    "dumpsys package com.reqable.android" => Ok(b"versionName=3.3.9\n".to_vec()),
                    _ if script.contains("id -u") => {
                        Ok(if rooted && script.starts_with("/system/xbin/bstk/su -c") {
                            b"0".to_vec()
                        } else {
                            b"2000".to_vec()
                        })
                    }
                    _ if script.contains("head -c 65537") => {
                        if certificate.is_some() {
                            Ok(encoded_shell_output(include_bytes!(
                                "../../tests/fixtures/packet-capture/ca.pem"
                            )))
                        } else {
                            Err("missing".into())
                        }
                    }
                    _ if script.contains("check_dir()") => {
                        // APEX fixture: only the shell namespace lacks the CA.
                        if sdk >= 34 && script.contains("if ! check_dir \"$trust_dir\"") {
                            Ok(b"MASH_CA_MISSING".to_vec())
                        } else {
                            Ok(certificate.unwrap_or_default().as_bytes().to_vec())
                        }
                    }
                    _ => panic!("unexpected ADB command: {script}"),
                }
            },
        )
        .unwrap();
        (report, commands)
    }

    #[test]
    fn package_probe_preserves_transport_errors_and_cancellation() {
        for error in [
            "adb: device offline (exit status: 1)",
            "permission denied",
            "ADB 命令执行失败：external command timed out",
            "操作已停止",
            "ADB 命令异常退出（exit status: 10）",
        ] {
            let result = diagnose_using(
                Server::Cn,
                target::package(Server::Cn),
                Some("device"),
                &OperationCancellation::default(),
                &mut |args| match args {
                    ["devices", "-l"] => Ok(b"List of devices attached\ndevice device\n".to_vec()),
                    [.., "getprop ro.build.version.sdk"] => Ok(b"33".to_vec()),
                    [.., "pm path com.reqable.android"] => Err(error.into()),
                    _ => panic!("unexpected command: {args:?}"),
                },
            );
            assert_eq!(result.unwrap_err(), error);
        }
    }

    #[test]
    fn diagnose_never_mutates_device_or_imports_credentials() {
        for installed in [false, true] {
            for rooted in [false, true] {
                let (report, commands) = fake(installed, rooted, Some("MASH_CA_PRESENT"), 33);
                assert_eq!(report.root_already_available, rooted);
                assert_eq!(report.reqable_installed, installed);
                assert_eq!(report.api_authorization, "notChecked");
                for command in commands {
                    for forbidden in [
                        "am start",
                        "force-stop",
                        "appops",
                        "settings put",
                        "mount ",
                        "nsenter",
                        "capture_config",
                        "api_key",
                        "rm ",
                        "mkdir ",
                        "chmod ",
                        "chown ",
                        "input ",
                    ] {
                        assert!(
                            !command.contains(forbidden),
                            "unexpected mutation: {command}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn missing_ca_and_unreadable_result_remain_unknown() {
        for reply in [None, Some("unexpected output")] {
            let (report, _) = fake(true, true, reply, 33);
            assert_eq!(report.certificate_installed, None);
            assert!(!report.warnings.is_empty());
        }
        let (report, _) = fake(true, true, Some("MASH_CA_MISSING"), 33);
        assert_eq!(report.certificate_installed, Some(false));
    }

    #[test]
    fn newer_android_checks_zygote_and_running_game_without_entering_namespaces() {
        let (report, commands) = fake(true, true, Some("MASH_CA_PRESENT"), 34);
        assert_eq!(report.certificate_installed, Some(true));
        let script = commands
            .iter()
            .find(|command| command.contains("check_dir()"))
            .unwrap();
        assert!(script.contains("/apex/com.android.conscrypt/cacerts"));
        assert!(!script.contains("if ! check_dir \"$trust_dir\""));
        assert!(script.contains("pidof com.reqable.android"));
        let (_, legacy) = fake(true, true, Some("MASH_CA_PRESENT"), 33);
        assert!(legacy
            .iter()
            .any(|s| s.contains("if ! check_dir \"$trust_dir\"")));
        assert!(script.contains("pidof zygote64"));
        assert!(script.contains("pidof com.bilibili.fatego"));
        assert!(script.contains("/proc/$pid/root$trust_dir"));
        assert!(!script.contains("nsenter"));
    }

    #[test]
    fn cancelled_or_invalid_target_diagnosis_issues_no_adb_command() {
        let cancelled = OperationCancellation::default();
        cancelled.cancel();
        assert!(diagnose_using(
            Server::Cn,
            "com.bilibili.fatego",
            None,
            &cancelled,
            &mut |_| panic!("cancelled")
        )
        .is_err());
        assert!(diagnose_using(
            Server::Cn,
            "other.app",
            None,
            &OperationCancellation::default(),
            &mut |_| panic!("invalid target")
        )
        .is_err());
    }
}
