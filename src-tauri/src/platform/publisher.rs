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

// Hold handles without write/delete sharing from signature verification through
// execution. Pass only literal local paths to the system PowerShell.
#[cfg(windows)]
pub(super) fn verified_images(
    vendor: Vendor,
    paths: &[&std::path::Path],
    timeout: std::time::Duration,
) -> Option<Vec<std::fs::File>> {
    use std::os::windows::fs::OpenOptionsExt;
    #[derive(serde::Deserialize)]
    struct Signature {
        status: String,
        subject: String,
    }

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
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$images = ConvertFrom-Json -InputObject $env:DAVINCI_IMAGES
$results = foreach ($image in $images) {
    $sig = Get-AuthenticodeSignature -LiteralPath $image
    if ($sig.Status -ne 'Valid' -or !$sig.SignerCertificate) { exit 1 }
    @{status = $sig.Status.ToString(); subject = $sig.SignerCertificate.Subject}
}
ConvertTo-Json -InputObject @($results) -Compress
"#;
    let output = super::output_with_timeout(
        super::external_command(powershell()?)
            .env("DAVINCI_IMAGES", serde_json::to_string(&names).ok()?)
            .args(["-NoProfile", "-NonInteractive", "-Command", script]),
        timeout,
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let records: Vec<Signature> = serde_json::from_slice(&output.stdout).ok()?;
    (records.len() == handles.len()
        && records
            .iter()
            .all(|record| trusted_signature(vendor, &record.status, &record.subject)))
    .then_some(handles)
}

#[cfg(test)]
mod tests {
    use super::*;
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
