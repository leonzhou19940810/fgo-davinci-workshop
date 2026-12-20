//! MuMu SDK display lookup. The boot ID ties SDK instance selection to the
//! selected ADB transport, including aliases such as emulator-5554 / :5555.

#[cfg(any(windows, test))]
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// SDK handles are process-global in MuMu. Serialize short connect/query/close
/// sequences through application-managed state rather than sharing raw handles.
#[derive(Default)]
pub(crate) struct MuMuLookupState(pub(crate) Arc<Mutex<()>>);

pub(crate) fn resolve_mumu_display(
    adb_path: &Path,
    serial: &str,
    selected_root: Option<&Path>,
) -> Result<Option<u32>, String> {
    imp::resolve(adb_path, serial, selected_root)
}

pub(crate) fn discover_mumu_installations() -> Result<Vec<std::path::PathBuf>, String> {
    imp::discover()
}

pub(crate) fn validate_mumu_installation(root: &Path) -> Result<(), String> {
    imp::validate(root)
}

pub(crate) fn is_mumu_device(adb_path: &Path, serial: &str) -> Result<bool, String> {
    imp::is_mumu_device(adb_path, serial)
}

pub(crate) fn supports_emulator_selection() -> bool {
    cfg!(windows)
}

pub(crate) fn matching_mumu_adb_serials(
    adb_path: &Path,
    root: &Path,
    serials: &[String],
) -> Result<Vec<String>, String> {
    imp::matching_adb_serials(adb_path, root, serials)
}

pub(crate) fn running_mumu_endpoints(selected: Option<&Path>) -> Vec<(i32, String)> {
    imp::endpoints(selected)
}

#[cfg(any(windows, test))]
fn running_instances(info: &str) -> Result<Vec<(i32, Option<String>)>, String> {
    use serde_json::Value;
    let info: Value = serde_json::from_str(info.trim_start().trim_start_matches('\u{feff}'))
        .map_err(|error| format!("无法解析 MuMu 实例信息: {error}"))?;
    let mut running = Vec::new();
    let mut add = |vm: &Value, fallback: Option<&str>| {
        let number = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
        let index = match vm.get("index") {
            Some(v) => number(v).and_then(|n| i32::try_from(n).ok()),
            None => fallback.and_then(|key| key.parse::<i32>().ok()),
        };
        let Some(index) = index.filter(|i| *i >= 0) else {
            return;
        };
        let port = number(&vm["adb_port"])
            .and_then(|n| u16::try_from(n).ok())
            .filter(|p| *p != 0);
        // Android-ready VMs can still be queried through the SDK without ADB.
        if vm["is_android_started"] != true && !(vm["is_process_started"] == true && port.is_some())
        {
            return;
        }
        let endpoint = port.and_then(|port| {
            let host = vm["adb_host_ip"]
                .as_str()
                .unwrap_or("127.0.0.1")
                .parse()
                .ok()?;
            Some(std::net::SocketAddr::new(host, port).to_string())
        });
        running.push((index, endpoint));
    };
    match &info {
        Value::Object(map) if map.contains_key("index") => add(&info, None),
        Value::Object(map) => {
            for (key, vm) in map {
                add(vm, Some(key));
            }
        }
        Value::Array(list) => {
            for vm in list {
                add(vm, None);
            }
        }
        _ => return Err("MuMu 实例信息不是对象或数组".into()),
    }
    Ok(running)
}

#[cfg(any(windows, test))]
fn parse_endpoints(info: &str) -> Vec<(i32, String)> {
    running_instances(info)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(index, endpoint)| Some((index, endpoint?)))
        .collect()
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum DisplayProbe {
    ConfirmedMumu(String),
    ConfirmedNonMumu(String),
    ProbeFailed(String),
}

#[cfg(any(windows, test))]
fn fatal_display_error(lower: &str) -> bool {
    [
        "permission denial",
        "permission denied",
        "can't find service",
        "securityexception",
        "exception occurred",
    ]
    .iter()
    .any(|text| lower.contains(text))
}

#[cfg(any(windows, test))]
fn harmless_adb_notice(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    if fatal_display_error(&lower)
        || ["device offline", "device not found", "unauthorized", "error:", "failed"]
            .iter()
            .any(|text| lower.contains(text))
    {
        return false;
    }
    lower.is_empty()
        || lower == "* daemon started successfully"
        || lower == "* daemon started successfully *"
        || lower == "* daemon not running; starting now"
        || lower.starts_with("* daemon not running; starting now ")
        || lower.starts_with("adb: warning:")
}

#[cfg(any(windows, test))]
fn check_display_output(success: bool, stdout: &[u8], stderr: &[u8]) -> Result<String, String> {
    let err_text = String::from_utf8_lossy(stderr).trim().to_owned();
    if !success {
        return Err(format!("MuMu 设备查询失败: {err_text}"));
    }
    let out = String::from_utf8_lossy(stdout).into_owned();
    if !err_text.is_empty() {
        if !err_text.lines().all(harmless_adb_notice) || !has_structured_display_record(&out) {
            return Err(format!("设备显示查询返回错误: {err_text}"));
        }
        tracing::warn!("ADB 显示查询已返回有效显示记录，另有提示：{err_text}");
    }
    Ok(out)
}

#[cfg(any(windows, test))]
fn has_structured_display_record(output: &str) -> bool {
    output.lines().map(str::trim).any(|line| {
        let logical_header = line
            .strip_prefix("Display ")
            .and_then(|rest| rest.strip_suffix(':'))
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()));
        let display_id_field = line
            .strip_prefix("mDisplayId=")
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()));
        let device_info_record = line
            .strip_prefix("mDisplayDeviceInfo=")
            .unwrap_or(line)
            .strip_prefix("DisplayDeviceInfo{")
            .and_then(|rest| rest.strip_suffix('}'))
            .is_some_and(|inner| !inner.trim().is_empty());
        logical_header
            || display_id_field
            || device_info_record
            || logical_display_id(line).is_some()
    })
}

#[cfg(any(windows, test))]
fn display_kind(output: &str) -> Result<bool, String> {
    let lower = output.to_ascii_lowercase();
    // A service or permission failure can accompany a partial display tree.
    if fatal_display_error(&lower) {
        return Err("设备拒绝或未完成显示查询".into());
    }
    // Valid dumps include diagnostic fields such as mLastError and errorCount.
    if has_structured_display_record(output) {
        return Ok(lower.contains("mumuscreen"));
    }
    // Some Android builds report shell errors with exit status zero.
    if ["error", "failed", "not found", "unable to"]
        .iter()
        .any(|text| lower.contains(text))
    {
        return Err("设备拒绝或未完成显示查询".into());
    }
    Err("未返回有效的 Android 显示信息".into())
}

#[cfg(any(windows, test))]
fn verify_sdk_with<H>(
    path: Option<std::path::PathBuf>,
    verify: impl FnOnce(&Path) -> Result<H, super::publisher::VerificationError>,
) -> Result<(std::path::PathBuf, H), String> {
    let path = path.ok_or("MuMu SDK 不存在，请更新 MuMu 模拟器")?;
    let handles = verify(&path).map_err(|error| error.message("MuMu SDK"))?;
    Ok((path, handles))
}

#[cfg(any(windows, test))]
fn display_probe(mut run: impl FnMut() -> Result<String, String>) -> DisplayProbe {
    for attempt in 0..2 {
        let error = match run().and_then(|display| Ok((display_kind(&display)?, display))) {
            Ok((true, display)) => return DisplayProbe::ConfirmedMumu(display),
            Ok((false, display)) => return DisplayProbe::ConfirmedNonMumu(display),
            Err(error) => error,
        };
        if attempt == 1 {
            return DisplayProbe::ProbeFailed(format!(
                "无法确认设备显示屏，请检查 ADB 后重试：{error}"
            ));
        }
    }
    unreachable!()
}

#[cfg(any(windows, test))]
fn resolve_device_displays(
    output: &str,
    selected: Option<&Path>,
    lookup: impl FnOnce() -> Result<Option<u32>, String>,
) -> Result<Option<u32>, String> {
    if !display_kind(output)? {
        if selected.is_some() {
            tracing::debug!("Ignoring MuMu selection for ordinary Android display");
        }
        return Ok(Some(0));
    }
    if let Some(root) = selected {
        validate_mumu_installation(root)
            .map_err(|e| format!("所选 MuMu 安装路径不可用，请在“选择模拟器”中重新选择：{e}"))?;
    }
    resolve_for_displays(output, lookup)
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub(super) fn endpoints(_: Option<&Path>) -> Vec<(i32, String)> {
        Vec::new()
    }
    pub(super) fn resolve(_: &Path, _: &str, _: Option<&Path>) -> Result<Option<u32>, String> {
        Ok(None)
    }
    pub(super) fn discover() -> Result<Vec<std::path::PathBuf>, String> {
        Ok(Vec::new())
    }
    pub(super) fn validate(_: &Path) -> Result<(), String> {
        Err("仅 Windows 支持 MuMu 安装路径".into())
    }
    pub(super) fn is_mumu_device(_: &Path, _: &str) -> Result<bool, String> {
        Ok(false)
    }
    pub(super) fn matching_adb_serials(
        _: &Path,
        _: &Path,
        _: &[String],
    ) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
}

#[cfg(any(windows, test))]
fn local_install_directory(root: &Path) -> bool {
    if !root.is_absolute() {
        return false;
    }
    let mut current = std::path::PathBuf::new();
    for part in root.components() {
        current.push(part);
        match part {
            std::path::Component::Normal(_) if !crate::platform::plain_directory(&current) => return false,
            std::path::Component::ParentDir => return false,
            std::path::Component::Prefix(prefix) if !matches!(prefix.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)) => return false,
            _ => {}
        }
    }
    true
}

#[cfg(any(windows, test))]
fn version_directory(name: &str) -> bool {
    name.split('.')
        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(any(windows, test))]
fn plain_component(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    if !root.is_absolute() || !crate::platform::plain_directory(root) {
        return false;
    }
    let mut current = root.to_owned();
    for part in relative.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return false;
        }
        current.push(part);
        let Ok(meta) = current.symlink_metadata() else {
            return false;
        };
        if crate::platform::is_redirect(&meta) {
            return false;
        }
        if current == path {
            return meta.is_file() && meta.len() != 0;
        }
        if !meta.is_dir() {
            return false;
        }
    }
    false
}

#[cfg(any(windows, test))]
fn manager_path(root: &Path) -> Option<std::path::PathBuf> {
    if !local_install_directory(root) { return None; }
    let manager = ["nx_main/MuMuManager.exe", "shell/MuMuManager.exe", "MuMuManager.exe"]
        .into_iter().map(|part| root.join(part)).find(|path| plain_component(root, path))?;
    let has_core = ["MuMuNxMain.exe", "MuMuPlayer.exe", "MuMuNxDevice.exe"].iter().any(|component|
        ["nx_main", "shell", ""].iter().any(|dir| plain_component(root, &root.join(dir).join(component))));
    if has_core { return Some(manager); }
    let devices = root.join("nx_device");
    if !crate::platform::plain_directory(&devices) {
        return None;
    }
    let device_core = std::fs::read_dir(devices).ok()?.flatten().any(|entry| {
        version_directory(&entry.file_name().to_string_lossy())
            && plain_component(root, &entry.path().join("shell/MuMuNxDevice.exe"))
    });
    device_core.then_some(manager)
}

#[cfg(any(windows, test))]
fn installation_root(source: &str, path: &Path) -> Option<std::path::PathBuf> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return None;
    }
    let name = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    let root = match source {
        "install" => path,
        "process"
            if matches!(
                name(path).as_str(),
                "mumunxmain.exe" | "mumunxdevice.exe" | "mumuplayer.exe"
            ) =>
        {
            let parent = path.parent()?;
            let dir = match name(parent).as_str() {
                "nx_main" => parent.parent()?,
                "shell" => {
                    let version = parent.parent()?;
                    if version.parent().is_some_and(|p| name(p) == "nx_device")
                        && version_directory(&name(version))
                    {
                        version.parent()?.parent()?
                    } else {
                        version
                    }
                }
                _ => parent,
            };
            if !local_install_directory(dir) || !plain_component(dir, path) {
                return None;
            }
            dir
        }
        _ => return None,
    };
    if root.parent().is_none() {
        return None;
    }
    manager_path(root)?;
    Some(root.to_owned())
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::platform::publisher::{authenticode as publisher, Vendor};
    use crate::platform::{external_command, output_with_timeout};
    use std::collections::HashSet;
    use std::ffi::CString;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::time::Duration;

    const VERIFY_BUDGET: Duration = Duration::from_secs(10);

    struct Instance {
        root: PathBuf,
        index: i32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(
            path: *const u16,
            file: *mut std::ffi::c_void,
            flags: u32,
        ) -> *mut std::ffi::c_void;
        fn GetProcAddress(module: *mut std::ffi::c_void, name: *const u8) -> *mut std::ffi::c_void;
        fn FreeLibrary(module: *mut std::ffi::c_void) -> i32;
    }

    struct Library(*mut std::ffi::c_void);

    impl Library {
        unsafe fn load(path: &Path) -> Result<Self, String> {
            let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            // Resolve dependencies in the SDK directory and trusted host paths,
            // excluding the application's current working directory.
            let handle = LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), 0x1100);
            if handle.is_null() {
                Err(format!(
                    "加载 MuMu SDK 失败: {}",
                    std::io::Error::last_os_error()
                ))
            } else {
                Ok(Self(handle))
            }
        }

        unsafe fn symbol(&self, name: &[u8]) -> Result<*mut std::ffi::c_void, String> {
            let address = GetProcAddress(self.0, name.as_ptr());
            if address.is_null() {
                Err(format!(
                    "MuMu SDK 缺少接口 {}",
                    String::from_utf8_lossy(name)
                ))
            } else {
                Ok(address)
            }
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }

    fn run(path: &Path, args: &[&str]) -> Result<String, String> {
        let mut command = external_command(path);
        command.args(args);
        let timeout = if path.ends_with("powershell.exe") {
            2
        } else {
            5
        };
        let output = output_with_timeout(&mut command, Duration::from_secs(timeout))
            .map_err(|error| format!("MuMu 设备查询失败: {error}"))?;
        // Android's pidof exits with 1 and no output when the app is stopped.
        let stopped = args.get(3) == Some(&"pidof")
            && output.status.code() == Some(1)
            && output.stdout.is_empty()
            && output.stderr.is_empty();
        if !output.status.success() && !stopped {
            return Err(format!(
                "MuMu 设备查询失败: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub(super) fn endpoints(selected: Option<&Path>) -> Vec<(i32, String)> {
        let mut roots = candidates().unwrap_or_default();
        if let Some(root) = selected {
            roots.retain(|path| path != root);
            roots.insert(0, root.to_owned());
        }
        let mut result = Vec::new();
        let deadline = std::time::Instant::now() + VERIFY_BUDGET + Duration::from_secs(2);
        for root in roots {
            let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            let (manager, _guard) = match verified_manager(&root, left) {
                Ok(verified) => verified,
                Err(error) => {
                    eprintln!("[mumu] 跳过实例查询：{error}");
                    continue;
                }
            };
            let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            if let Ok(out) = output_with_timeout(
                external_command(manager).args(["info", "--vmindex", "all"]),
                left,
            ) {
                if !out.status.success() {
                    continue;
                }
                result.extend(super::parse_endpoints(&String::from_utf8_lossy(
                    &out.stdout,
                )));
            }
        }
        result.sort();
        result.dedup();
        result
    }

    fn run_display_dump(adb_path: &Path, serial: &str) -> Result<String, String> {
        let mut command = external_command(adb_path);
        command.args(["-s", serial, "shell", "dumpsys", "display"]);
        let output = output_with_timeout(&mut command, Duration::from_secs(5))
            .map_err(|error| format!("MuMu 设备查询失败: {error}"))?;
        super::check_display_output(output.status.success(), &output.stdout, &output.stderr)
    }

    fn verified_manager(
        root: &Path,
        budget: Duration,
    ) -> Result<(PathBuf, Vec<std::fs::File>), String> {
        let manager = super::manager_path(root).ok_or("没有可用的 MuMuManager.exe")?;
        let handles =
            publisher::verified_images(Vendor::MuMu, &[&manager], budget.min(VERIFY_BUDGET))
                .map_err(|error| error.message("MuMuManager.exe"))?;
        Ok((manager, handles))
    }

    fn verified_sdk(root: &Path) -> Result<(PathBuf, Vec<std::fs::File>), String> {
        super::verify_sdk_with(sdk_path(root), |path| {
            publisher::verified_images(Vendor::MuMu, &[path], VERIFY_BUDGET)
        })
    }

    fn sdk_path(root: &Path) -> Option<PathBuf> {
        let direct = [
            "nx_device/15.0/shell/sdk/external_renderer_ipc.dll",
            "nx_device/15.0/shell/sdk/external_renderer_ipc/external_renderer_ipc.dll",
            "nx_device/12.0/shell/sdk/external_renderer_ipc.dll",
            "nx_device/12.0/shell/sdk/external_renderer_ipc/external_renderer_ipc.dll",
            "nx_main/sdk/external_renderer_ipc.dll",
            "shell/sdk/external_renderer_ipc.dll",
            "shell/sdk/external_renderer_ipc/external_renderer_ipc.dll",
        ]
        .iter()
        .map(|part| root.join(part))
        .find(|path| plain_component(root, path));
        if direct.is_some() {
            return direct;
        }
        if !crate::platform::plain_directory(&root.join("nx_device")) {
            return None;
        }
        let versions = std::fs::read_dir(root.join("nx_device")).ok()?;
        for version in versions
            .flatten()
            .filter(|entry| crate::platform::plain_directory(&entry.path()))
        {
            for part in [
                "shell/sdk/external_renderer_ipc.dll",
                "shell/sdk/external_renderer_ipc/external_renderer_ipc.dll",
            ] {
                let candidate = version.path().join(part);
                if plain_component(root, &candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }

    pub(super) fn validate(root: &Path) -> Result<(), String> {
        if !root.is_dir() {
            return Err("MuMu 安装目录不存在".into());
        }
        if manager_path(root).is_none() {
            return Err(
                "所选目录缺少有效的 MuMuManager.exe 或模拟器核心组件，请选择 MuMu 安装根目录"
                    .into(),
            );
        }
        Ok(())
    }

    pub(super) fn discover() -> Result<Vec<PathBuf>, String> {
        let roots = candidates()?;
        let deadline = std::time::Instant::now() + VERIFY_BUDGET;
        let mut verified = Vec::new();
        let mut failures = Vec::new();
        for root in roots {
            let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            match verified_manager(&root, left) {
                Ok(_) => verified.push(root),
                Err(error) => failures.push(error),
            }
        }
        if verified.is_empty() && !failures.is_empty() {
            return Err(failures.join("；"));
        }
        Ok(verified)
    }

    fn candidates() -> Result<Vec<PathBuf>, String> {
        // Process paths cover portable installations; uninstall records also
        // make an installation available when only the device process runs.
        let script = r#"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Get-Process MuMuNxMain,MuMuNxDevice,MuMuPlayer -ErrorAction SilentlyContinue | ForEach-Object { if ($_.Path) { "process|" + $_.Path } }
$keys = @('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*')
Get-ItemProperty $keys -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match 'MuMu' } | ForEach-Object { if ($_.InstallLocation) { "install|" + $_.InstallLocation } }
exit 0"#;
        let paths = run(
            &crate::platform::publisher::powershell().ok_or("找不到系统 PowerShell")?,
            &["-NoProfile", "-NonInteractive", "-Command", script],
        )?;
        let mut roots = BTreeSet::new();
        for line in paths.lines() {
            let Some((source, path)) = line.split_once('|') else {
                continue;
            };
            if let Some(root) = installation_root(source, Path::new(path.trim().trim_matches('"')))
            {
                roots.insert(root);
            }
        }
        let mut paths: Vec<_> = roots.into_iter().collect();
        paths.sort_by_key(|path| path.to_string_lossy().to_ascii_lowercase());
        paths.dedup_by(|left, right| {
            left.to_string_lossy()
                .eq_ignore_ascii_case(&right.to_string_lossy())
        });
        Ok(paths)
    }

    pub(super) fn is_mumu_device(adb_path: &Path, serial: &str) -> Result<bool, String> {
        match super::display_probe(|| run_display_dump(adb_path, serial)) {
            DisplayProbe::ConfirmedMumu(_) => Ok(true),
            DisplayProbe::ConfirmedNonMumu(_) => Ok(false),
            DisplayProbe::ProbeFailed(error) => Err(error),
        }
    }

    pub(super) fn matching_adb_serials(
        adb_path: &Path,
        root: &Path,
        serials: &[String],
    ) -> Result<Vec<String>, String> {
        validate(root)?;
        let (manager, _guard) = verified_manager(root, VERIFY_BUDGET)?;
        let timeout = Duration::from_millis(950);
        let query = |tool: &Path, args: &[&str]| {
            let out = output_with_timeout(external_command(tool).args(args), timeout).ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let info = query(&manager, &["info", "--vmindex", "all"]).ok_or("MuMu 实例查询超时")?;
        let indexes = super::running_indexes(&info)?;
        // Preview labelling is best effort. Keep the wall-clock budget independent
        // of the number of running instances, including slow/offline transports.
        let boot_ids: HashSet<_> = std::thread::scope(|scope| {
            let manager = manager.as_path();
            let tasks: Vec<_> = indexes
                .iter()
                .map(|index| {
                    scope.spawn(move || {
                        let text = query(
                            manager,
                            &[
                                "adb",
                                "--vmindex",
                                &index.to_string(),
                                "--cmd",
                                "shell cat /proc/sys/kernel/random/boot_id",
                            ],
                        )?;
                        super::boot_id(&text)
                    })
                })
                .collect();
            tasks
                .into_iter()
                .filter_map(|task| task.join().ok().flatten())
                .collect()
        });
        if boot_ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(std::thread::scope(|scope| {
            let boot_ids = &boot_ids;
            let tasks: Vec<_> = serials
                .iter()
                .map(|serial| {
                    scope.spawn(move || {
                        let text = query(
                            adb_path,
                            &[
                                "-s",
                                serial,
                                "shell",
                                "cat",
                                "/proc/sys/kernel/random/boot_id",
                            ],
                        )?;
                        let id = super::boot_id(&text)?;
                        boot_ids.contains(&id).then(|| serial.clone())
                    })
                })
                .collect();
            tasks
                .into_iter()
                .filter_map(|task| task.join().ok().flatten())
                .collect()
        }))
    }

    fn unrelated_device(displays: &str) -> Result<Option<u32>, String> {
        if displays.to_ascii_lowercase().contains("mumuscreen") {
            Err("无法匹配所选 MuMu 设备。请在右下角核对“选择设备”，并在“选择模拟器”中指定 MuMu 安装路径".into())
        } else {
            Ok(None)
        }
    }

    pub(super) fn resolve(
        adb_path: &Path,
        serial: &str,
        selected_root: Option<&Path>,
    ) -> Result<Option<u32>, String> {
        let displays = match super::display_probe(|| run_display_dump(adb_path, serial)) {
            DisplayProbe::ConfirmedMumu(text) | DisplayProbe::ConfirmedNonMumu(text) => text,
            DisplayProbe::ProbeFailed(error) => return Err(error),
        };
        super::resolve_device_displays(&displays, selected_root, || {
            resolve_multiple(adb_path, serial, &displays, selected_root)
        })
    }

    fn resolve_multiple(
        adb_path: &Path,
        serial: &str,
        displays: &str,
        selected_root: Option<&Path>,
    ) -> Result<Option<u32>, String> {
        let roots = match selected_root {
            Some(root) => {
                validate(root).map_err(|error| {
                    format!("所选 MuMu 安装路径不可用，请在“选择模拟器”中重新选择：{error}")
                })?;
                vec![root.to_path_buf()]
            }
            None => candidates().map_err(|error| {
                format!("自动发现 MuMu 失败，请在右下角“选择模拟器”中指定安装路径：{error}")
            })?,
        };
        if roots.is_empty() {
            return unrelated_device(displays);
        }
        let identity = run(
            adb_path,
            &[
                "-s",
                serial,
                "shell",
                "cat",
                "/proc/sys/kernel/random/boot_id",
            ],
        )?;
        let identity = super::boot_id(&identity).ok_or("无法确定所选 ADB 设备的启动标识")?;
        let mut matches = Vec::new();
        let mut query_errors = Vec::new();
        let mut running_count = 0usize;
        let verify_deadline = std::time::Instant::now() + VERIFY_BUDGET;
        for root in roots {
            let Some(left) = verify_deadline.checked_duration_since(std::time::Instant::now())
            else {
                break;
            };
            let (manager, _guard) = match verified_manager(&root, left) {
                Ok(verified) => verified,
                Err(error) => {
                    query_errors.push(error);
                    continue;
                }
            };
            let indexes = run(&manager, &["info", "--vmindex", "all"])
                .and_then(|info| super::running_indexes(&info));
            let indexes = match indexes {
                Ok(indexes) => indexes,
                Err(error) => {
                    query_errors.push(format!("{}: {error}", root.display()));
                    continue;
                }
            };
            running_count += indexes.len();
            for index in indexes {
                let index_string = index.to_string();
                let candidate = run(
                    &manager,
                    &[
                        "adb",
                        "--vmindex",
                        &index_string,
                        "--cmd",
                        "shell cat /proc/sys/kernel/random/boot_id",
                    ],
                );
                match candidate {
                    Ok(value) => {
                        if super::boot_id(&value).as_deref() == Some(&identity) {
                            matches.push(Instance {
                                root: root.clone(),
                                index,
                            });
                        }
                    }
                    Err(error) => {
                        query_errors.push(format!("{} 实例 {index}: {error}", root.display()))
                    }
                }
            }
        }
        let mumu_device = displays.to_ascii_lowercase().contains("mumuscreen");
        let instance = match matches.len() {
            0 if selected_root.is_some() => {
                if !query_errors.is_empty() {
                    return Err(format!(
                        "所选 MuMu 安装目录查询失败：{}",
                        query_errors.join("；")
                    ));
                }
                if running_count == 0 {
                    return Err("所选 MuMu 安装目录没有运行中的实例，请启动模拟器或在“选择模拟器”中切换路径".into());
                }
                return Err(
                    "所选 MuMu 安装目录中的实例与 ADB 设备不一致，请核对“选择设备”和“选择模拟器”"
                        .into(),
                );
            }
            0 if !query_errors.is_empty() && mumu_device => {
                return Err(format!(
                    "MuMu 实例查询失败，请在“选择模拟器”中核对安装路径：{}",
                    query_errors.join("；")
                ));
            }
            0 => return unrelated_device(displays),
            1 => matches.remove(0),
            _ => {
                return Err(
                    "多个 MuMu 实例匹配同一 ADB 设备，请在“选择模拟器”中指定安装路径".into(),
                )
            }
        };
        let target = super::running_game_evidence(|args| {
            let mut scoped = vec!["-s", serial, "shell"];
            scoped.extend_from_slice(args);
            run(adb_path, &scoped)
        })?;
        let package = &target.package;
        let id = super::resolve_game_screen(
            displays,
            &target,
            || {
                run(
                    adb_path,
                    &["-s", serial, "shell", "dumpsys", "activity", "activities"],
                )
            },
            || sdk_display(&instance, package),
            || run_display_dump(adb_path, serial),
        )?;
        eprintln!(
            "[mumu] selected serial={serial}, instance={}, package={package}, display={id}",
            instance.index
        );
        Ok(Some(id))
    }

    fn sdk_display(instance: &Instance, package: &str) -> Result<i32, String> {
        let (path, _sdk_handles) = verified_sdk(&instance.root)?;
        let root: Vec<u16> = instance
            .root
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let package_c = CString::new(package).map_err(|error| error.to_string())?;
        // SDK ABI: MaaXYZ/EmulatorExtras/Mumu/external_renderer_ipc.
        // All symbols and the handle stay within the loaded library's lifetime,
        // and `_sdk_handles` stays open across `Library::load` to prevent swaps.
        unsafe {
            let library = Library::load(&path)?;
            drop(_sdk_handles);
            let connect: unsafe extern "C" fn(*const u16, i32) -> i32 =
                std::mem::transmute(library.symbol(b"nemu_connect\0")?);
            let disconnect: unsafe extern "C" fn(i32) =
                std::mem::transmute(library.symbol(b"nemu_disconnect\0")?);
            let display: unsafe extern "C" fn(i32, *const std::ffi::c_char, i32) -> i32 =
                std::mem::transmute(library.symbol(b"nemu_get_display_id\0")?);
            let handle = connect(root.as_ptr(), instance.index);
            if handle <= 0 {
                return Err("连接 MuMu SDK 失败".into());
            }
            let id = display(handle, package_c.as_ptr(), 0);
            disconnect(handle);
            Ok(id)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        #[ignore = "read-only live probe; set MASH_LIVE_ADB_SERIAL"]
        fn live_package_display_lookup() {
            let serial = std::env::var("MASH_LIVE_ADB_SERIAL").expect("set selected ADB serial");
            let adb = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/adb/adb.exe");
            let display = resolve(&adb, &serial, None)
                .expect("SDK lookup failed")
                .expect("not MuMu");
            println!("Resolved game on {serial} to display {display}");
        }
    }
}

/// Only logical display IDs belong here; physical/SurfaceFlinger IDs cannot
/// establish whether the default Android display is the only available one.
#[cfg(any(windows, test))]
fn resolve_for_displays(
    output: &str,
    lookup: impl FnOnce() -> Result<Option<u32>, String>,
) -> Result<Option<u32>, String> {
    let ids = logical_display_ids(output);
    if ids.is_empty() {
        return Err("无法识别设备的逻辑显示屏，请检查 ADB 连接后重试".into());
    }
    if ids.len() == 1 && ids.contains(&0) {
        return Ok(Some(0));
    }
    lookup()
}

#[cfg(any(windows, test))]
fn logical_display_id(line: &str) -> Option<u32> {
    // Match only logical records. In particular, local: IDs and
    // DisplayDeviceInfo records must never participate in scrcpy selection.
    if let Some(header) = line
        .strip_prefix("Display ")
        .and_then(|v| v.strip_suffix(':'))
    {
        return header.strip_prefix('#').unwrap_or(header).parse().ok();
    }
    if let Some(field) = line.strip_prefix("mDisplayId=") {
        return field.split_whitespace().next()?.parse().ok();
    }
    let info = line.strip_prefix("mBaseDisplayInfo=DisplayInfo{")?;
    info.split(", ")
        .find_map(|part| part.strip_prefix("displayId ")?.parse().ok())
}

#[cfg(any(windows, test))]
fn logical_display_ids(output: &str) -> BTreeSet<u32> {
    output
        .lines()
        .map(str::trim)
        .filter_map(logical_display_id)
        .collect()
}

#[cfg(any(windows, test))]
struct GameEvidence {
    package: String,
    window: Option<u32>,
    user: Option<u32>,
    other_windows: BTreeSet<u32>,
}

#[cfg(any(windows, test))]
fn resolve_game_screen(
    displays: &str,
    target: &GameEvidence,
    mut activities: impl FnMut() -> Result<String, String>,
    sdk: impl FnOnce() -> Result<i32, String>,
    refresh: impl FnOnce() -> Result<String, String>,
) -> Result<u32, String> {
    let package = &target.package;
    if let Some(id) = target
        .window
        .filter(|id| !target.other_windows.contains(id))
    {
        return game_display_id(displays, package, Some(id), -1, refresh);
    }
    // Retry missing/unsupported activity data once. A different live
    // application on the proposed display cannot be overruled by the SDK.
    let mut failure = None;
    let mut occupied = target.other_windows.clone();
    for _ in 0..2 {
        let dump = match activities() {
            Ok(text) => text,
            Err(error) => {
                failure = Some(format!("无法查询 MuMu 活动窗口（{error}）"));
                continue;
            }
        };
        if !dump.lines().any(|line| {
            line.trim().starts_with("Display #")
                && line.trim().ends_with(" (activities from top to bottom):")
        }) || !dump
            .lines()
            .any(|line| line.trim() == "ACTIVITY MANAGER ACTIVITIES (dumpsys activity activities)")
        {
            failure = Some("无法识别 MuMu 活动窗口记录".to_owned());
            continue;
        }
        failure = None;
        if let Some(id) = resumed_game_display(&dump, package, target.user, &mut occupied)? {
            if !occupied.contains(&id) {
                return game_display_id(displays, package, Some(id), -1, refresh);
            }
            failure = Some("MuMu 游戏活动与当前窗口冲突".to_owned());
        }
    }
    if let Some(reason) = failure {
        if !occupied.is_empty() || target.user.is_some_and(|user| user != 0) {
            return Err(format!("{reason}，请切到目标游戏后重试"));
        }
        // An auxiliary query failure alone does not invalidate an
        // independently verified secondary SDK display.
        let id = sdk()?;
        if id <= 0 {
            return Err(format!("{reason}，无法确认 FGO 显示屏"));
        }
        return game_display_id(displays, package, None, id, refresh);
    }
    if target.user.is_some_and(|user| user != 0) {
        return Err("无法确认当前 Android 用户的 FGO 显示屏".into());
    }
    let id = sdk()?;
    if id <= 0 || occupied.contains(&(id as u32)) {
        return Err("MuMu 未确认 FGO 所属显示屏，请切到目标游戏后重试".into());
    }
    game_display_id(displays, package, None, id, refresh)
}

#[cfg(any(windows, test))]
fn resumed_game_display(
    output: &str,
    package: &str,
    expected_user: Option<u32>,
    occupied: &mut BTreeSet<u32>,
) -> Result<Option<u32>, String> {
    let mut display = None;
    let mut active = false;
    let mut summary = false;
    let mut games = BTreeSet::new();
    for line in output.lines().map(str::trim) {
        if line.starts_with("ACTIVITY MANAGER ") {
            active = line == "ACTIVITY MANAGER ACTIVITIES (dumpsys activity activities)";
            display = None;
            summary = false;
        } else if active && line.starts_with("Display #") {
            display = line
                .strip_prefix("Display #")
                .and_then(|s| s.strip_suffix(" (activities from top to bottom):"))
                .and_then(|s| s.parse::<u32>().ok());
            summary = false;
        } else if line == "Resumed activities in task display areas (from top to bottom):" {
            summary = true;
        } else if let (Some(id), true, Some(record)) = (
            display,
            summary,
            line.strip_prefix("Resumed: ActivityRecord{"),
        ) {
            let mut fields = record.split_whitespace();
            fields.next();
            let user = fields
                .next()
                .and_then(|s| s.strip_prefix('u')?.parse::<u32>().ok());
            if let Some((name, _)) = fields.next().and_then(|s| s.split_once('/')) {
                if is_game_package(name) {
                    games.insert((id, user, name));
                } else {
                    occupied.insert(id);
                }
            }
        }
    }
    match games.len() {
        0 => Ok(None),
        1 if games.first().is_some_and(|(_, user, name)| {
            *name == package
                && user.is_some()
                && (expected_user.is_none() || *user == expected_user)
        }) =>
        {
            Ok(games.first().map(|(id, _, _)| *id))
        }
        _ => Err("MuMu 当前活动中的 FGO 实例与窗口不一致，请切到目标游戏后重试".into()),
    }
}

#[cfg(any(windows, test))]
fn game_display_id(
    displays: &str,
    package: &str,
    window: Option<u32>,
    sdk: i32,
    refresh: impl FnOnce() -> Result<String, String>,
) -> Result<u32, String> {
    let live = logical_display_ids(displays);
    if let Some(id) = window {
        // The SDK queries user 0. Once a window identifies the intended
        // display, a stale topology must never redirect input to a clone.
        if live.contains(&id) {
            return Ok(id);
        }
        if refresh().is_ok_and(|dump| {
            display_kind(&dump) == Ok(true) && logical_display_ids(&dump).contains(&id)
        }) {
            return Ok(id);
        }
        return Err(format!(
            "无法确认 MuMu 的 FGO 显示屏 {id}，请将目标游戏切到前台后重试"
        ));
    }
    u32::try_from(sdk)
        .ok()
        .filter(|id| *id != 0 && live.contains(id))
        .ok_or_else(|| format!("MuMu 找不到 FGO 的显示屏（{package}），请确认游戏正在运行"))
}

#[cfg(any(windows, test))]
fn is_game_package(name: &str) -> bool {
    if !name.contains('.')
        || !name.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    lower
        .split('.')
        .any(|part| matches!(part, "fgo" | "fatego" | "fategrandorder"))
        || lower.starts_with("com.komoe.fgomycard")
        || lower.starts_with("com.xiaomeng.fategrandorder")
        || lower == "com.netmarble.fgok"
}

#[cfg(any(windows, test))]
fn running_game_evidence(
    mut query: impl FnMut(&[&str]) -> Result<String, String>,
) -> Result<GameEvidence, String> {
    let packages = query(&["pm", "list", "packages"]);
    let mut error = packages.as_ref().err().cloned();
    let mut processes = BTreeSet::new();
    for package in packages
        .as_deref()
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .filter(|name| is_game_package(name))
    {
        match query(&["pidof", package]) {
            Ok(pids) => {
                let ids = pids
                    .split_whitespace()
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>();
                if let Ok(ids) = ids {
                    processes.extend(
                        ids.into_iter()
                            .filter(|id| *id > 0)
                            .map(|id| (package.to_owned(), id)),
                    );
                }
            }
            Err(reason) => error = Some(reason),
        }
    }

    let mut users = BTreeSet::new();
    // pidof may only see one Android user. Merge by PID, not just package,
    // so a second process is retained but the same process isn't counted twice.
    if let Ok(ps) = query(&["ps", "-A"]) {
        let mut pid_column = None;
        for line in ps.lines() {
            let mut fields = line.split_whitespace();
            if let Some(column) = fields.clone().position(|field| field == "PID") {
                pid_column = Some(column);
                continue;
            }
            let Some(name) = fields.next_back().filter(|name| is_game_package(name)) else {
                continue;
            };
            let user = fields.clone().find_map(|field| {
                let (profile, app) = field.strip_prefix('u')?.split_once("_a")?;
                app.parse::<u32>().ok()?;
                profile.parse::<u32>().ok()
            });
            // A headerless Android app row still starts with u<user>_a<app> PID.
            let Some(column) = pid_column.or(user.map(|_| 1)) else {
                continue;
            };
            if let Some(pid) = fields
                .nth(column)
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|id| *id > 0)
            {
                processes.insert((name.to_owned(), pid));
                users.extend(user);
            }
        }
    }

    let process_user = users.first().copied();
    let mut running: BTreeSet<_> = processes.iter().map(|(name, _)| name.clone()).collect();
    let mut windows = query(&["dumpsys", "window", "displays"])
        .map(|dump| game_windows(&dump))
        .unwrap_or_default();
    let mut game_has_focus = BTreeMap::new();
    let mut other_windows = BTreeSet::new();
    let mut record_instances = |snapshot: &GameWindows| {
        other_windows.extend(snapshot.other_windows.iter().copied());
        running.extend(snapshot.games.iter().map(|game| game.package.clone()));
        users.extend(snapshot.users.iter().copied());
        // A full dump may supply the top ID but omit a previous explicit veto.
        game_has_focus.extend(&snapshot.game_has_focus);
        processes.len() > 1
            || users.len() > 1
            || running.len() > 1
            || snapshot.games.len() > 1
            || snapshot.game_displays.len() > 1
    };
    let mut competing = record_instances(&windows);
    if windows.games.is_empty() || (windows.top.is_none() && competing) {
        // Some builds expose top focus only in the full dump. Require the
        // target and top ID in one snapshot, retaining earlier competition.
        if let Ok(dump) = query(&["dumpsys", "window"]) {
            windows = game_windows(&dump);
            competing |= record_instances(&windows);
        }
    }
    if running.is_empty() {
        return Err(error.unwrap_or_else(|| "请先启动 FGO".into()));
    }
    if !competing {
        return Ok(GameEvidence {
            package: running.pop_first().unwrap(),
            window: windows.games.first().and_then(|game| game.display),
            user: process_user.or_else(|| users.first().copied()),
            other_windows,
        });
    }
    if let Some(top) = windows
        .top
        .filter(|id| game_has_focus.get(id) != Some(&false))
    {
        let mut focused = windows
            .games
            .iter()
            .filter(|game| game.display == Some(top));
        if let (Some(game), None) = (focused.next(), focused.next()) {
            return Ok(GameEvidence {
                package: game.package.clone(),
                window: Some(top),
                user: game.user,
                other_windows,
            });
        }
    }
    Err("检测到多个运行中的 FGO，无法确定前台目标，请切到要使用的游戏后重试".into())
}

#[cfg(any(windows, test))]
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct GameWindow {
    display: Option<u32>,
    package: String,
    user: Option<u32>,
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct GameWindows {
    other_windows: BTreeSet<u32>,
    top: Option<u32>,
    games: BTreeSet<GameWindow>,
    users: BTreeSet<u32>,
    game_displays: BTreeSet<u32>,
    // Missing means mFocusedApp can supply focus. An explicit non-game
    // window still allows locating a single background game, never choosing
    // between competing instances.
    game_has_focus: BTreeMap<u32, bool>,
}

/// A keep-alive display has its own focus even when another tab is on top.
/// Ignore historical ANR dumps, task history and non-focused window names.
#[cfg(any(windows, test))]
fn game_windows(output: &str) -> GameWindows {
    const HEADER: &str = "WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)";
    let mut result = GameWindows::default();
    let lines: Vec<_> = output.lines().map(str::trim).collect();
    let Some(start) = lines.iter().rposition(|line| *line == HEADER) else {
        return result;
    };
    let display_id = |value: &str| {
        value
            .split(|ch: char| !ch.is_ascii_digit())
            .next()?
            .parse::<u32>()
            .ok()
    };
    let mut display = None;
    let mut focus = BTreeMap::<_, BTreeSet<_>>::new();
    let mut apps = BTreeMap::<_, BTreeSet<_>>::new();
    let mut in_displays = true;
    let mut top_ids = BTreeSet::new();
    for &line in &lines[start + 1..] {
        if let Some(value) = line.strip_prefix("mTopFocusedDisplayId=") {
            top_ids.insert(display_id(value));
        }
        if line.starts_with("WINDOW MANAGER ") {
            in_displays = false;
        }
        if !in_displays {
            continue;
        }
        if let Some(value) = line
            .strip_prefix("Display: mDisplayId=")
            .or_else(|| line.strip_prefix("Display #"))
            .or_else(|| line.strip_prefix("mDisplayId="))
        {
            display = display_id(value);
        }
        let current = line.strip_prefix("mCurrentFocus=");
        let Some(record) = current.or_else(|| line.strip_prefix("mFocusedApp=")) else {
            continue;
        };
        let package = record
            .split_whitespace()
            .find_map(|part| part.split_once('/').map(|(name, _)| name));
        if let (Some(_), Some(id)) = (current, display) {
            // null, NotificationShade and malformed records have no component.
            // Conflicting focus records on one display must also fail closed.
            *result.game_has_focus.entry(id).or_insert(true) &=
                package.is_some_and(is_game_package);
        }
        if let Some(package) = package {
            let fields = if current.is_some() {
                &mut focus
            } else {
                &mut apps
            };
            let user = record
                .split_whitespace()
                .find_map(|part| part.strip_prefix('u')?.parse::<u32>().ok());
            // Count an occluded app as evidence of contention even if its
            // display's current window belongs to a different package.
            if is_game_package(package) {
                result.users.extend(user);
                result.game_displays.extend(display);
            }
            fields.entry(display).or_default().insert((package, user));
        }
    }
    if top_ids.len() == 1 {
        result.top = top_ids.pop_first().flatten();
    }
    for (id, names) in apps {
        focus.entry(id).or_insert(names);
    }
    for (id, names) in focus {
        if names.iter().any(|(name, _)| !is_game_package(name)) {
            result.other_windows.extend(id);
        }
        result.games.extend(
            names
                .into_iter()
                .filter(|(name, _)| is_game_package(name))
                .map(|(name, user)| GameWindow {
                    display: id,
                    package: name.to_owned(),
                    user,
                }),
        );
    }
    result
}

pub(crate) fn boot_id(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|line| {
            line.len() == 36
                && line.bytes().enumerate().all(|(index, byte)| {
                    if [8, 13, 18, 23].contains(&index) {
                        byte == b'-'
                    } else {
                        byte.is_ascii_hexdigit()
                    }
                })
        })
        .map(str::to_ascii_lowercase)
}

#[cfg(any(windows, test))]
fn running_indexes(info: &str) -> Result<Vec<i32>, String> {
    Ok(running_instances(info)?
        .into_iter()
        .map(|(index, _)| index)
        .collect())
}

#[cfg(test)]
mod tests;
