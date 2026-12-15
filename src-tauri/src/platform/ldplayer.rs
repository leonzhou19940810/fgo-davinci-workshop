//! LDPlayer 4/5/9. Both transport names can represent the same Android boot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Instance {
    pub index: u16,
    pub emulator: String,
    pub endpoint: String,
}

// list2 uses either GBK or UTF-8. All numeric columns and separators are ASCII
// in both encodings. Leave the variable-length name (including commas) opaque.
#[cfg(any(windows, test))]
fn parse_list2(bytes: &[u8]) -> Vec<Instance> {
    let mut result = Vec::new();
    for row in bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(bytes)
        .split(|b| *b == b'\n')
    {
        let fields: Vec<_> = row.split(|b| *b == b',').collect();
        if fields.len() < 7 {
            continue;
        }
        let number = |field: &[u8]| std::str::from_utf8(field).ok()?.trim().parse::<i64>().ok();
        let Some(index) = number(fields[0]).and_then(|n| u16::try_from(n).ok()) else {
            continue;
        };
        // Older releases omit the trailing width, height and dpi.
        let tail = if fields.len() >= 10 { 8 } else { 5 };
        let values = &fields[fields.len() - tail..];
        if number(values[2]) != Some(1) || values.iter().any(|v| number(v).is_none()) {
            continue;
        }
        let Some(port) = index.checked_mul(2).and_then(|p| p.checked_add(5555)) else {
            continue;
        };
        result.push(Instance {
            index,
            emulator: format!("emulator-{}", port - 1),
            endpoint: format!("127.0.0.1:{port}"),
        });
    }
    result
}

#[cfg(any(windows, test))]
fn plain_entry(path: &std::path::Path, dir: bool) -> bool {
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    if super::is_redirect(&meta) {
        return false;
    }
    if dir {
        meta.is_dir()
    } else {
        meta.is_file() && meta.len() > 0
    }
}

#[cfg(any(windows, test))]
fn installation_console(source: &str, path: &std::path::Path) -> Option<std::path::PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let root = match source {
        "process" => {
            let file = path.file_name()?.to_str()?.to_ascii_lowercase();
            if !matches!(
                file.as_str(),
                "dnplayer.exe" | "ld9boxheadless.exe" | "ldvboxheadless.exe"
            ) || !plain_entry(path, false)
            {
                return None;
            }
            let parent = path.parent()?;
            if file != "dnplayer.exe"
                && matches!(
                    parent.file_name()?.to_str()?.to_ascii_lowercase().as_str(),
                    "ld9box" | "ldvbox"
                )
            {
                parent.parent()?
            } else {
                parent
            }
        }
        "install" => path,
        _ => return None,
    };
    if root.parent().is_none() || !plain_entry(root, true) {
        return None;
    }
    let root = root.canonicalize().ok()?;
    if root.iter().any(|p| {
        matches!(
            p.to_string_lossy().to_lowercase().as_str(),
            "temp" | "downloads" | "下载"
        )
    }) || !plain_entry(&root.join("dnplayer.exe"), false)
        || !plain_entry(&root.join("vms"), true)
    {
        return None;
    }
    ["ldconsole.exe", "dnconsole.exe"]
        .into_iter()
        .map(|name| root.join(name))
        .find(|path| plain_entry(path, false))
}

#[cfg(not(windows))]
pub(crate) fn running_instances() -> Vec<Instance> {
    Vec::new()
}

#[cfg(windows)]
pub(crate) fn running_instances() -> Vec<Instance> {
    use super::{external_command, output_with_timeout};
    use std::path::Path;
    use std::time::{Duration, Instant};
    // Query paths in a single short-lived process, never interpolate user paths
    // into PowerShell. Only registered install roots and actual core processes qualify.
    let script = r#"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Get-Process dnplayer,Ld9BoxHeadless,LdVBoxHeadless -ErrorAction SilentlyContinue | ForEach-Object { if ($_.Path) { "process|" + $_.Path } }
foreach ($base in 'HKCU:\Software','HKLM:\Software','HKLM:\Software\WOW6432Node') {
  Get-ItemProperty "$base\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match 'LDPlayer|leidian|雷电模拟器|雷電模擬器' } | ForEach-Object { if ($_.InstallLocation) { "install|" + $_.InstallLocation } }
  foreach ($vendor in 'leidian','XuanZhi','ChangZhi') {
    Get-ItemProperty "$base\$vendor","$base\$vendor\*" -ErrorAction SilentlyContinue | ForEach-Object { foreach ($dir in @($_.InstallDir,$_.InstallPath)) { if ($dir) { "install|" + $dir } } }
  }
}
exit 0"#;
    let deadline = Instant::now() + Duration::from_secs(4);
    let Some(powershell) = super::publisher::powershell() else {
        return Vec::new();
    };
    let paths = output_with_timeout(
        external_command(&powershell).args(["-NoProfile", "-NonInteractive", "-Command", script]),
        Duration::from_secs(2),
    )
    .ok()
    .filter(|out| out.status.success())
    .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
    .unwrap_or_default();
    let mut consoles = std::collections::BTreeMap::new();
    let temp = std::env::temp_dir().canonicalize().ok();
    for line in paths.lines() {
        let Some((source, path)) = line.split_once('|') else {
            continue;
        };
        let path = Path::new(path.trim().trim_matches('"'));
        if let Some(console) = installation_console(source, path) {
            if temp.as_ref().is_some_and(|dir| console.starts_with(dir)) {
                continue;
            }
            consoles.insert(console.to_string_lossy().to_lowercase(), console);
        }
    }
    let mut result = Vec::new();
    for path in consoles.into_values() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let Some(dir) = path.parent() else {
            continue;
        };
        let Some(_images) = super::publisher::verified_images(
            super::publisher::Vendor::LdPlayer,
            &[&path, &dir.join("dnplayer.exe")],
            remaining.min(Duration::from_millis(1600)),
        ) else {
            continue;
        };
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if let Ok(out) = output_with_timeout(
            external_command(&path).arg("list2"),
            remaining.min(Duration::from_millis(1400)),
        ) {
            if out.status.success() {
                result.extend(parse_list2(&out.stdout));
            }
        }
    }
    result.sort_by_key(|i| i.index);
    result.dedup_by_key(|i| i.index);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_search_unrelated_ancestors_or_accept_an_isolated_console() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("child");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(tmp.path().join("ldconsole.exe"), b"foreign").unwrap();
        std::fs::write(dir.join("dnplayer.exe"), b"player").unwrap();
        assert!(installation_console("process", &dir.join("dnplayer.exe")).is_none());
        assert!(installation_console("install", tmp.path()).is_none());
        std::fs::write(dir.join("dnconsole.exe"), b"console").unwrap();
        assert!(installation_console("install", &dir).is_none());
        std::fs::create_dir(dir.join("vms")).unwrap();
        assert!(installation_console("process", &dir.join("dnconsole.exe")).is_none());
        assert!(installation_console("scan", &dir).is_none());
        // A test fixture in a Windows Temp directory must always be rejected.
        if !dir
            .iter()
            .any(|p| p.to_string_lossy().eq_ignore_ascii_case("temp"))
        {
            assert_eq!(
                installation_console("process", &dir.join("dnplayer.exe")),
                Some(dir.canonicalize().unwrap().join("dnconsole.exe"))
            );
        }
    }

    #[test]
    fn utf8_gbk_legacy_and_stopped_instances() {
        let mut input = "\u{feff}0,雷电,分身,0,0,1,23,45,1280,720,240\r\n1,停,0,0,0,-1,-1,0,0,0\n"
            .as_bytes()
            .to_vec();
        input.extend_from_slice(b"2,\xc0\xd7\xb5\xe7,1,2,1,42,43,960,540,160\r\n3,old,0,0,1,9,10\n99999,bad,0,0,1,1,2\n4,invalid,1,2,3\n");
        let found = parse_list2(&input);
        assert_eq!(found.iter().map(|i| i.index).collect::<Vec<_>>(), [0, 2, 3]);
        assert_eq!(found[0].emulator, "emulator-5554");
        assert_eq!(found[2].endpoint, "127.0.0.1:5561");
        assert_eq!(found[1].emulator, "emulator-5558");
    }
}
