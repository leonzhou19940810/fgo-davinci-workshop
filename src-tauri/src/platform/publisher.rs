//! Authenticode policy shared by Windows emulator discovery.
#[derive(Clone, Copy)]
pub(super) enum Vendor {
    LdPlayer,
    MuMu,
}

fn normalize(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// Windows formats certificate subjects with quoted values; RFC 4514 also
// permits escaped separators. Never split an escaped/quoted comma into an RDN.
fn publisher_fields(subject: &str) -> Option<Vec<String>> {
    let mut fields = Vec::new();
    let mut value = String::new();
    let mut key = None;
    let mut quoted = false;
    let mut closed = false;
    let mut chars = subject.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if !closed => {
                let escaped = chars.next()?;
                if escaped.is_ascii_hexdigit() {
                    let byte = escaped.to_digit(16)? * 16 + chars.next()?.to_digit(16)?;
                    // Only ASCII escapes are needed for the delimiters in the allowlist.
                    if byte > 127 || byte < 32 {
                        return None;
                    }
                    value.push(char::from_u32(byte)?);
                } else {
                    if !",+;\"\\<> #=".chars().any(|ch| ch == escaped) {
                        return None;
                    }
                    value.push(escaped);
                }
            }
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                value.push('"');
            }
            '"' if quoted => {
                quoted = false;
                closed = true;
            }
            '"' if key.is_some() && !closed && value.trim().is_empty() => quoted = true,
            '"' => return None,
            '=' if !quoted && key.is_none() => {
                let field = value.trim().to_ascii_uppercase();
                if field.is_empty() {
                    return None;
                }
                key = Some(field);
                value.clear();
            }
            ',' | '+' | ';' if !quoted => {
                let field = key.take()?;
                if field == "O" || field == "CN" {
                    fields.push(normalize(&value));
                }
                value.clear();
                closed = false;
            }
            c if closed && !c.is_whitespace() => return None,
            c => value.push(c),
        }
    }
    if quoted {
        return None;
    }
    let last = key?;
    if last == "O" || last == "CN" {
        fields.push(normalize(&value));
    }
    Some(fields)
}

fn trusted_signature(vendor: Vendor, status: &str, subject: &str) -> bool {
    if status != "Valid" {
        return false;
    }
    let names: &[&str] = match vendor {
        Vendor::LdPlayer => &[
            "Shanghai Changzhi Network Technology Co., Ltd.",
            "上海畅指网络科技有限公司",
        ],
        Vendor::MuMu => &[
            "NetEase (Hangzhou) Network Co., Ltd",
            "NetEase (Hangzhou) Network Co., Ltd.",
            "网易（杭州）网络有限公司",
            "网易(杭州)网络有限公司",
        ],
    };
    publisher_fields(subject).is_some_and(|fields| {
        fields
            .iter()
            .any(|value| names.iter().any(|name| *value == normalize(name)))
    })
}

#[cfg(windows)]
pub(super) fn powershell() -> Option<std::path::PathBuf> {
    let root = std::path::PathBuf::from(std::env::var_os("SystemRoot")?);
    root.is_absolute()
        .then(|| root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VerificationError {
    Image,
    Timeout,
    Spawn,
    ExitFailed,
    InvalidResponse,
    Untrusted,
}

impl VerificationError {
    pub(super) fn message(self, component: &str) -> String {
        let detail = match self {
            Self::Image => "文件不可用或无法安全锁定，已拒绝加载外部组件",
            Self::Timeout => "签名校验超时，请稍后重试",
            Self::Spawn => "无法启动系统 PowerShell 验签进程，请检查系统环境后重试",
            Self::ExitFailed => "系统 PowerShell 验签进程异常退出，请检查系统环境后重试",
            Self::InvalidResponse => "未取得完整的签名校验结果，请重试",
            Self::Untrusted => "签名校验未通过，已拒绝加载外部组件",
        };
        format!("{component} {detail}")
    }
}

fn verify_response(
    vendor: Vendor,
    count: usize,
    response: std::io::Result<std::process::Output>,
) -> Result<(), VerificationError> {
    use VerificationError::*;
    #[derive(serde::Deserialize)]
    struct Signature {
        status: String,
        subject: String,
    }

    let output = response.map_err(|err| match err.kind() {
        std::io::ErrorKind::TimedOut => Timeout,
        _ => Spawn,
    })?;
    if !output.status.success() {
        return Err(ExitFailed);
    }
    let records: Vec<Signature> =
        serde_json::from_slice(&output.stdout).map_err(|_| InvalidResponse)?;
    if count == 0 || records.len() != count {
        return Err(InvalidResponse);
    }
    if !records
        .iter()
        .all(|s| trusted_signature(vendor, &s.status, &s.subject))
    {
        return Err(Untrusted);
    }
    Ok(())
}

// LDPlayer discovery is best effort and only needs verified handles.
#[cfg(windows)]
pub(super) fn verified_images(
    vendor: Vendor,
    paths: &[&std::path::Path],
    timeout: std::time::Duration,
) -> Option<Vec<std::fs::File>> {
    authenticode::verified_images(vendor, paths, timeout).ok()
}

// A busy Windows host can take several seconds to start PowerShell. Only
// retry a failed launch or timeout, never a completed signature decision.
fn verify_with_budget(
    timeout: std::time::Duration,
    mut attempt: impl FnMut(std::time::Duration) -> Result<(), VerificationError>,
) -> Result<(), VerificationError> {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let first = timeout.min(Duration::from_secs(4));
    let result = attempt(first);
    if first < timeout
        && matches!(
            result,
            Err(VerificationError::Timeout | VerificationError::Spawn)
        )
    {
        let remaining = timeout.saturating_sub(start.elapsed());
        if !remaining.is_zero() {
            return attempt(remaining);
        }
    }
    result
}

#[cfg(windows)]
fn lock_images(paths: &[&std::path::Path]) -> Option<(Vec<std::fs::File>, Vec<String>)> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut handles = Vec::new();
    let mut names = Vec::new();
    for path in paths {
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() || super::is_redirect(&meta) || meta.len() == 0 {
            return None;
        }
        let canonical = path.canonicalize().ok()?;
        let name = canonical.to_str()?;
        let name = name.strip_prefix(r"\\?\").unwrap_or(name);
        if name.as_bytes().get(1..3) != Some(b":\\") {
            return None;
        }
        names.push(name.to_owned());
        handles.push(
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&canonical)
                .ok()?,
        );
    }
    if handles.is_empty() {
        return None;
    }
    Some((handles, names))
}

#[cfg(windows)]
pub(super) mod authenticode {
    use super::{Vendor, VerificationError};

    // Keep write/delete sharing disabled from before the first query through
    // the caller's use of the images, including any retry.
    pub(in crate::platform) fn verified_images(
        vendor: Vendor,
        paths: &[&std::path::Path],
        timeout: std::time::Duration,
    ) -> Result<Vec<std::fs::File>, VerificationError> {
        let (handles, names) = super::lock_images(paths).ok_or(VerificationError::Image)?;
        let shell = super::powershell().ok_or(VerificationError::Spawn)?;
        let images = serde_json::to_string(&names).map_err(|_| VerificationError::Image)?;
        let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$images = ConvertFrom-Json -InputObject $env:DAVINCI_IMAGES
$results = foreach ($image in $images) {
    $sig = Get-AuthenticodeSignature -LiteralPath $image
    if ($sig.Status -ne 'Valid' -or !$sig.SignerCertificate) {
        @{status = $sig.Status.ToString(); subject = ''}
    } else {
        @{status = $sig.Status.ToString(); subject = $sig.SignerCertificate.Subject}
    }
}
ConvertTo-Json -InputObject @($results) -Compress
"#;
        super::verify_with_budget(timeout, |limit| {
            super::verify_response(
                vendor,
                handles.len(),
                crate::platform::output_with_timeout(
                    crate::platform::external_command(&shell)
                        .env("DAVINCI_IMAGES", &images)
                        .args(["-NoProfile", "-NonInteractive", "-Command", script]),
                    limit,
                ),
            )
        })?;
        Ok(handles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_only_transient_verification_failures_and_respect_discovery_budget() {
        use std::time::Duration;
        use VerificationError::*;
        for error in [
            Spawn,
            Timeout,
            ExitFailed,
            Image,
            InvalidResponse,
            Untrusted,
        ] {
            let mut calls = 0;
            let result = verify_with_budget(Duration::from_secs(10), |budget| {
                calls += 1;
                assert!(budget <= Duration::from_secs(10));
                if calls == 1 {
                    assert!(budget > Duration::from_millis(1600));
                    Err(error)
                } else {
                    Ok(())
                }
            });
            if matches!(error, Timeout | Spawn) {
                assert_eq!((result, calls), (Ok(()), 2));
            } else {
                assert_eq!((result, calls), (Err(error), 1));
            }
        }
        for error in [Timeout, Spawn] {
            let mut calls = 0;
            let result = verify_with_budget(Duration::from_secs(10), |_| {
                calls += 1;
                Err(error)
            });
            assert_eq!((result, calls), (Err(error), 2));
        }
        let short = Duration::from_millis(500);
        assert_eq!(
            verify_with_budget(short, |limit| {
                assert_eq!(limit, short);
                Err(Timeout)
            }),
            Err(Timeout)
        );
    }

    #[test]
    fn distinguish_infrastructure_failures_from_unsigned_or_wrong_publishers() {
        use std::io::ErrorKind;
        use VerificationError::*;
        let check = |response| verify_response(Vendor::MuMu, 1, response);
        assert_eq!(check(Err(ErrorKind::TimedOut.into())), Err(Timeout));
        assert_eq!(check(Err(ErrorKind::NotFound.into())), Err(Spawn));
        let response = |json: &str| {
            Ok(std::process::Output {
                status: std::process::ExitStatus::default(),
                stdout: json.as_bytes().to_vec(),
                stderr: Vec::new(),
            })
        };
        assert_eq!(check(response("[]")), Err(InvalidResponse));
        assert_eq!(check(response("garbage")), Err(InvalidResponse));
        for json in [
            r#"[{"status":"NotSigned","subject":""}]"#,
            r#"[{"status":"Valid","subject":"O=Untrusted"}]"#,
            r#"[{"status":"HashMismatch","subject":"CN=网易（杭州）网络有限公司"}]"#,
        ] {
            assert_eq!(check(response(json)), Err(Untrusted));
        }
        assert_eq!(
            check(response(
                r#"[{"status":"Valid","subject":"CN=网易（杭州）网络有限公司"}]"#
            )),
            Ok(())
        );
    }

    #[test]
    fn nonzero_powershell_exit_is_final_even_with_trusted_stdout() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        let mut calls = 0;
        let result = verify_with_budget(std::time::Duration::from_secs(10), |_| {
            calls += 1;
            verify_response(
                Vendor::MuMu,
                1,
                Ok(Output {
                    status: ExitStatus::from_raw(1 << 8),
                    stdout: r#"[{"status":"Valid","subject":"CN=网易（杭州）网络有限公司"}]"#
                        .as_bytes()
                        .to_vec(),
                    stderr: Vec::new(),
                }),
            )
        });
        assert_eq!((result, calls), (Err(VerificationError::ExitFailed), 1));
    }

    #[test]
    fn exact_organizations_may_be_quoted_escaped_or_common_names() {
        for dn in [
            r#"CN="Player", O="Shanghai Changzhi Network Technology Co., Ltd.", L=Shanghai, C=CN"#,
            r"cn=Shanghai   CHANGZHI Network Technology Co.\, Ltd., C=CN",
            r"O=Shanghai Changzhi Network Technology Co.\2C Ltd.",
            "O=上海畅指网络科技有限公司",
        ] {
            assert!(trusted_signature(Vendor::LdPlayer, "Valid", dn), "{dn}");
            assert!(!trusted_signature(Vendor::MuMu, "Valid", dn));
            assert!(!trusted_signature(Vendor::LdPlayer, "NotTrusted", dn));
        }
        let dn = r#"CN=MuMu, O="NetEase (Hangzhou) Network Co., Ltd.", C=CN"#;
        assert!(trusted_signature(Vendor::MuMu, "Valid", dn));
        assert!(!trusted_signature(Vendor::MuMu, "UnknownError", dn));
        assert!(!trusted_signature(Vendor::LdPlayer, "Valid", dn));
    }
    #[test]
    fn other_fields_partial_names_and_quoted_or_escaped_injection_are_rejected() {
        for dn in [
            "CN=Evil App, O=Evil Corp, L=ChangZhi City, C=CN",
            "OU=上海畅指网络科技有限公司, L=LDPlayer, S=网易（杭州）网络有限公司",
            "CN=MuMu, O=Evil NetEase, L=ChangZhi",
            "CN=上海畅指网络科技有限公司分公司, O=Evil",
            r#"O="Evil, CN=上海畅指网络科技有限公司", C=CN"#,
            r"CN=Evil\, O=网易（杭州）网络有限公司, C=CN",
            r#"O="上海畅指网络科技有限公司"#,
            r#"O="网易（杭州）网络有限公司"evil"#,
        ] {
            for vendor in [Vendor::LdPlayer, Vendor::MuMu] {
                assert!(!trusted_signature(vendor, "Valid", dn), "{dn}");
            }
        }
    }
}
