use crate::platform::adb_executable_name;
use crate::sync_util::MutexExt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Manager;

mod display;
pub(crate) use display::{input_command, DisplaySize, PixelSize};

pub(crate) const BLUESTACKS_SERIAL: &str = "127.0.0.1:5555";

pub(crate) use crate::platform::external_command as adb_command;

struct ScreenSize {
    serial: String,
    display_id: u32,
    size: (u32, u32),
}

#[derive(Default)]
pub(crate) struct Emulators {
    pub ld: Vec<crate::platform::ldplayer::Instance>,
    pub mumu: Vec<(i32, String)>,
}

impl Emulators {
    pub(crate) fn probe(path: &Path, root: Option<&Path>) -> Self {
        if !crate::platform::supports_emulator_selection() {
            return Self::default();
        }
        let (ld, mumu) = std::thread::scope(|scope| {
            let ld = scope.spawn(crate::platform::ldplayer::running_instances);
            let mumu = crate::platform::running_mumu_endpoints(root);
            (ld.join().unwrap_or_default(), mumu)
        });
        let endpoints: std::collections::BTreeSet<_> = ld
            .iter()
            .map(|i| i.endpoint.as_str())
            .chain(mumu.iter().map(|(_, s)| s.as_str()))
            .collect();
        std::thread::scope(|scope| {
            for endpoint in endpoints {
                scope.spawn(move || Adb::connect_serial(path, endpoint));
            }
        });
        Self { ld, mumu }
    }

    pub(crate) fn label(
        &self,
        device: &AdbDevice,
        selected_mumu: bool,
    ) -> (&'static str, Option<String>) {
        let serial = &device.serial;
        if let Some((i, _)) = self.mumu.iter().find(|(_, s)| s == serial) {
            return ("mumu", Some(format!("MuMu · 实例 {i}")));
        }
        let desc = device.description.to_ascii_lowercase();
        if selected_mumu || desc.contains("mumu") {
            return ("mumu", Some("MuMu".into()));
        }
        if desc.contains("bluestacks") {
            return ("bluestacks", Some("BlueStacks".into()));
        }
        if let Some(i) = self
            .ld
            .iter()
            .find(|i| &i.emulator == serial || &i.endpoint == serial)
        {
            return ("ldplayer", Some(format!("雷电 · 实例 {}", i.index)));
        }
        if desc.contains("ldplayer") || desc.contains("leidian") {
            return ("ldplayer", Some("雷电".into()));
        }
        if serial == BLUESTACKS_SERIAL {
            return ("bluestacks", Some("BlueStacks".into()));
        }
        ("other", None)
    }
}

fn unique_boot_devices(
    devices: Vec<AdbDevice>,
    selected: Option<&str>,
    ids: Vec<Option<String>>,
) -> Vec<AdbDevice> {
    let mut unique = Vec::<AdbDevice>::new();
    let mut seen = std::collections::HashMap::<String, usize>::new();
    let priority = |d: &AdbDevice| {
        (
            Some(d.serial.as_str()) == selected,
            d.serial.starts_with("emulator-"),
        )
    };
    for (device, id) in devices.into_iter().zip(ids) {
        if let Some(id) = id {
            let i = *seen.entry(id).or_insert(unique.len());
            if i < unique.len() {
                if priority(&device) > priority(&unique[i]) {
                    unique[i] = device;
                }
                continue;
            }
        }
        unique.push(device);
    }
    unique
}

/// Retry one transient failure without extending a device scan indefinitely.
fn probe_boot_id(mut read: impl FnMut() -> Option<String>) -> Option<String> {
    (0..2).find_map(|_| crate::platform::boot_id(&read()?))
}

pub(crate) fn device_boot_id(path: &Path, serial: &str) -> Option<String> {
    probe_boot_id(|| {
        let output = crate::platform::output_with_timeout(
            adb_command(path).args([
                "-s",
                serial,
                "shell",
                "cat",
                "/proc/sys/kernel/random/boot_id",
            ]),
            Duration::from_millis(650),
        )
        .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    })
}

#[test]
fn boot_id_retries_only_an_unconfirmed_read() {
    let valid = "c63a9905-b9a5-4750-aa04-42c73939b5e2";
    for (replies, result, count) in [
        ([Some(valid), None], Some(valid), 1),
        ([None, Some(valid)], Some(valid), 2),
        ([Some("garbage"), None], None, 2),
    ] {
        let mut calls = 0;
        let id = probe_boot_id(|| {
            calls += 1;
            replies[calls - 1].map(str::to_owned)
        });
        assert_eq!(id.as_deref(), result);
        assert_eq!(calls, count);
    }
}

pub(crate) fn deduplicate_devices(
    path: &Path,
    devices: Vec<AdbDevice>,
    selected: Option<&str>,
) -> Vec<AdbDevice> {
    if devices.len() < 2 {
        return devices;
    }
    let ids = std::thread::scope(|scope| {
        let reads: Vec<_> = devices
            .iter()
            .map(|device| scope.spawn(move || device_boot_id(path, &device.serial)))
            .collect();
        reads
            .into_iter()
            .map(|r| r.join().unwrap_or_default())
            .collect()
    });
    unique_boot_devices(devices, selected, ids)
}

/// Recheck a glyph lost in the encoded stream on the original display PNG.
/// Display lookup and screencap share the caller's remaining observation time.
pub(crate) fn capture_original_frame_until(
    device: &Adb,
    frame: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    deadline: std::time::Instant,
) -> Result<(), String> {
    let bytes = device.screenshot_png_until(cancel, deadline)?;
    write_png_frame(frame, &bytes).map(|_| ())
}

pub(crate) fn write_png_frame(frame: &Path, bytes: &[u8]) -> Result<(u32, u32), String> {
    let size = png::Decoder::new(bytes)
        .read_info()
        .map_err(|e| e.to_string())?
        .info()
        .size();
    std::fs::write(frame, bytes).map_err(|e| e.to_string())?;
    Ok(size)
}

#[derive(Clone)]
pub struct Adb {
    adb_path: PathBuf,
    device: Option<String>,
    selected_serial: Option<String>,
    display_id: u32,
    is_mumu: bool,
    size_cache: Arc<Mutex<Option<ScreenSize>>>,
    mumu_lookup: std::sync::Arc<std::sync::Mutex<()>>,
    emulator_selection:
        std::sync::Arc<std::sync::Mutex<crate::commands::emulator::EmulatorSettings>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DisplayBinding {
    Ordinary,
    Preview,
    Automation,
    AutomationPreview,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AdbDevice {
    pub(crate) serial: String,
    pub(crate) status: String,
    pub(crate) description: String,
}

pub(crate) fn is_macos_app_bundle_resources(resource_dir: &std::path::Path) -> bool {
    resource_dir.file_name().and_then(|n| n.to_str()) == Some("Resources")
        && resource_dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            == Some("Contents")
        && resource_dir
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.extension())
            .and_then(|ext| ext.to_str())
            == Some("app")
}

pub(crate) fn bundled_adb_candidates(resource_dir: PathBuf) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(debug_assertions)]
    let app_bundle = is_macos_app_bundle_resources(&resource_dir);
    #[cfg(debug_assertions)]
    let dev_candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("adb")
        .join(adb_executable_name());
    #[cfg(debug_assertions)]
    if !app_bundle {
        candidates.push(dev_candidate.clone());
    }
    candidates.push(resource_dir.join("adb").join(adb_executable_name()));
    candidates.push(
        resource_dir
            .join("resources")
            .join("adb")
            .join(adb_executable_name()),
    );
    #[cfg(debug_assertions)]
    if app_bundle {
        candidates.push(dev_candidate);
    }
    candidates
}

pub(crate) fn resolve_adb_path(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .resource_dir()
        .ok()
        .and_then(|dir| {
            bundled_adb_candidates(dir)
                .into_iter()
                .find(|path| path.is_file())
        })
        .unwrap_or_else(|| PathBuf::from(adb_executable_name()))
}

impl Adb {
    #[cfg(test)]
    pub(crate) fn test_device(serial: &str) -> Self {
        Self {
            adb_path: PathBuf::new(),
            device: Some(serial.into()),
            selected_serial: None,
            display_id: 0,
            is_mumu: false,
            size_cache: Default::default(),
            mumu_lookup: Default::default(),
            emulator_selection: Default::default(),
        }
    }

    /// Keep the enumerated transport even if it disconnects during preview.
    pub(crate) fn from_ready_serial(
        app: &crate::ProfileApp,
        adb_path: PathBuf,
        serial: String,
    ) -> Self {
        Self {
            adb_path,
            device: Some(serial),
            selected_serial: None,
            display_id: 0,
            is_mumu: false,
            size_cache: Default::default(),
            mumu_lookup: app.state::<crate::platform::MuMuLookupState>().0.clone(),
            emulator_selection: app
                .state::<crate::commands::emulator::EmulatorSelectionState>()
                .0
                .clone(),
        }
    }

    pub fn new(app: &crate::ProfileApp, selected_serial: Option<String>) -> Self {
        Self {
            adb_path: resolve_adb_path(app),
            device: None,
            selected_serial,
            display_id: 0,
            is_mumu: false,
            size_cache: Default::default(),
            mumu_lookup: app.state::<crate::platform::MuMuLookupState>().0.clone(),
            emulator_selection: app
                .state::<crate::commands::emulator::EmulatorSelectionState>()
                .0
                .clone(),
        }
    }

    /// Serial of the connected device (populated after `connect`).
    pub fn serial(&self) -> Option<&str> {
        self.device.as_deref()
    }

    pub fn path(&self) -> &std::path::Path {
        &self.adb_path
    }

    /// Bound by game package so capture and input ignore foreground tab changes.
    pub fn display_id(&self) -> u32 {
        self.display_id
    }

    pub(crate) fn emulator_name(&self) -> Option<&'static str> {
        self.is_mumu.then_some("MuMu")
    }

    pub(crate) fn connect_for_game(&mut self) -> Result<(), String> {
        self.connect()?;
        self.bind_game_display()
    }

    pub(crate) fn connect_for_automation(&mut self) -> Result<(), String> {
        self.connect()?;
        self.bind_game_display_with_policy(DisplayBinding::Automation)
    }

    pub(crate) fn connect_for_automation_preview(&mut self) -> Result<(), String> {
        self.connect()?;
        self.bind_game_display_with_policy(DisplayBinding::AutomationPreview)
    }

    pub(crate) fn bind_game_display(&mut self) -> Result<(), String> {
        self.bind_game_display_with_policy(DisplayBinding::Ordinary)
    }

    /// Device previews may fall back to display 0 without consuming a
    /// one-time user override intended for a task startup.
    pub(crate) fn bind_game_display_preview(&mut self) -> Result<(), String> {
        self.bind_game_display_with_policy(DisplayBinding::Preview)
    }

    fn bind_game_display_with_policy(&mut self, binding: DisplayBinding) -> Result<(), String> {
        self.display_id = 0;
        self.is_mumu = false;
        let _lookup = self.mumu_lookup.lock().map_err(|_| "MuMu SDK 查询锁异常")?;
        let serial = self.serial().ok_or("ADB 尚未连接")?;
        let selection = self.emulator_selection.lock_or_recover().clone();
        match selection.mode {
            crate::commands::emulator::EmulatorMode::Other => {
                if crate::platform::is_mumu_device(self.path(), serial)? {
                    let mut settings = self.emulator_selection.lock_or_recover();
                    let allowed = matches!(
                        binding,
                        DisplayBinding::Automation | DisplayBinding::AutomationPreview
                    ) && settings.skip_other_once_for.as_deref() == Some(serial);
                    if allowed {
                        if binding == DisplayBinding::Automation {
                            settings.skip_other_once_for = None;
                        }
                    } else {
                        return Err("所选 ADB 设备具有 MuMu 显示屏。请在右下角“选择模拟器”中选择安装路径，或确认本次按其他模拟器使用".into());
                    }
                    self.is_mumu = true;
                }
            }
            mode => {
                let root = if mode == crate::commands::emulator::EmulatorMode::Mumu {
                    // A missing path matters only after dumpsys identifies MuMu.
                    Some(selection.selected_path.as_deref().unwrap_or(Path::new("")))
                } else {
                    None
                };
                if let Some(display_id) =
                    crate::platform::resolve_mumu_display(self.path(), serial, root)?
                {
                    // The single-display shortcut returns display 0 for any device.
                    self.is_mumu = display_id != 0;
                    self.display_id = display_id;
                }
            }
        }
        Ok(())
    }

    /// Small, bounded property reads used only after a diagnostic failure.
    pub(crate) fn diagnostic_device_info(&self) -> serde_json::Value {
        let property = |name: &str| -> Option<String> {
            let mut command = adb_command(&self.adb_path);
            command
                .args(self.base_args())
                .args(["shell", "getprop", name]);
            let output = crate::platform::output_with_timeout(
                &mut command,
                std::time::Duration::from_secs(2),
            )
            .ok()?;
            output
                .status
                .success()
                .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        };
        serde_json::json!({"model": property("ro.product.model"),
                          "androidVersion": property("ro.build.version.release")})
    }

    fn base_args(&self) -> Vec<String> {
        match &self.device {
            Some(d) => vec!["-s".into(), d.clone()],
            None => vec![],
        }
    }

    /// Preserve physical and override values for the captured Android display.
    /// Keep raw output so a density setting cannot be confused with pixel size.
    pub(crate) fn diagnostic_display_info(&self) -> serde_json::Value {
        let read = |setting: &str| -> serde_json::Value {
            let mut command = adb_command(&self.adb_path);
            command
                .args(self.base_args())
                .args(["shell", "wm", setting]);
            if self.display_id != 0 {
                command.args(["-d", &self.display_id.to_string()]);
            }
            match crate::platform::output_with_timeout(
                &mut command,
                std::time::Duration::from_secs(2),
            ) {
                Ok(output) if output.status.success() => serde_json::json!({
                    "output": String::from_utf8_lossy(&output.stdout).trim(),
                }),
                Ok(output) => serde_json::json!({
                    "error": String::from_utf8_lossy(&output.stderr).trim(),
                }),
                Err(error) => serde_json::json!({"error": error.to_string()}),
            }
        };
        serde_json::json!({"displayId": self.display_id, "wmSize": read("size"), "wmDensity": read("density")})
    }

    pub(crate) fn parse_devices(output: &str) -> Vec<AdbDevice> {
        output
            .lines()
            .skip(1)
            .filter_map(|line| {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    return None;
                }
                let mut parts = trimmed.split_whitespace();
                let serial = parts.next()?.trim().to_string();
                let status = parts.next()?.trim().to_string();
                let description = parts.collect::<Vec<_>>().join(" ");
                Some(AdbDevice {
                    serial,
                    status,
                    description,
                })
            })
            .collect()
    }

    pub(crate) fn ready_devices_from_output(output: &str) -> Vec<AdbDevice> {
        Self::parse_devices(output)
            .into_iter()
            .filter(|device| device.status == "device")
            .collect()
    }

    pub(crate) fn select_ready_serial(
        devices: &[AdbDevice],
        selected_serial: Option<&str>,
    ) -> Result<Option<String>, String> {
        if let Some(serial) = selected_serial {
            if devices.iter().any(|device| device.serial == serial) {
                return Ok(Some(serial.to_string()));
            }
            return Err(format!("所选 ADB 设备不在线：{serial}"));
        }
        if devices.len() == 1 {
            return Ok(Some(devices[0].serial.clone()));
        }
        if devices.is_empty() {
            Ok(None)
        } else {
            Err("检测到多个 ADB 设备，请先选择要使用的设备".into())
        }
    }

    pub(crate) fn connect_bluestacks(adb_path: &std::path::Path) {
        Self::connect_serial(adb_path, BLUESTACKS_SERIAL);
    }

    pub(crate) fn connect_serial(adb_path: &std::path::Path, serial: &str) {
        let serial = serial.trim();
        if !Self::is_tcp_serial(serial) {
            return;
        }
        let _ = crate::platform::output_with_timeout(
            adb_command(adb_path).args(["connect", serial]),
            Duration::from_millis(1100),
        );
    }

    pub(crate) fn is_tcp_serial(serial: &str) -> bool {
        if serial.chars().any(char::is_whitespace) {
            return false;
        }
        // Wireless ADB also reports TCP transports as mDNS service names.
        // https://android.googlesource.com/platform/packages/modules/adb/+/HEAD/docs/dev/adb_wifi.md
        if ["._adb-tls-connect._tcp", "._adb._tcp"]
            .iter()
            .any(|suffix| {
                serial
                    .strip_suffix(suffix)
                    .is_some_and(|instance| !instance.is_empty())
            })
        {
            return true;
        }
        serial.rsplit_once(':').is_some_and(|(host, port)| {
            !host.is_empty() && port.parse::<u16>().is_ok_and(|port| port != 0)
        })
    }

    pub(crate) fn connect_preferred_serial(
        adb_path: &std::path::Path,
        selected_serial: Option<&str>,
    ) {
        if let Some(serial) = selected_serial {
            Self::connect_serial(adb_path, serial);
        } else {
            Self::connect_bluestacks(adb_path);
        }
    }

    fn parse_size_token(text: &str) -> Option<(u32, u32)> {
        let token = text.split_whitespace().find(|part| part.contains('x'))?;
        let (w, h) = token.split_once('x')?;
        let width = w.parse::<u32>().ok()?;
        let height = h.parse::<u32>().ok()?;
        (width > 0 && height > 0).then_some((width, height))
    }

    fn parse_screen_size(output: &str) -> Option<(u32, u32)> {
        // Android input uses the logical override, not the physical panel size.
        output
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("Override size:")
                    .and_then(Self::parse_size_token)
            })
            .or_else(|| {
                output.lines().find_map(|line| {
                    let size = line.split_once(':').map_or(line, |(_, size)| size);
                    Self::parse_size_token(size)
                })
            })
    }

    /// Detect and connect to a device. Must be called before other operations.
    pub fn connect(&mut self) -> Result<(), String> {
        self.is_mumu = false;
        self.device = None;
        *self.size_cache.lock_or_recover() = None;
        if self.selected_serial.is_none() {
            let root = self
                .emulator_selection
                .lock_or_recover()
                .selected_path
                .clone();
            Emulators::probe(&self.adb_path, root.as_deref());
        }
        Self::connect_preferred_serial(&self.adb_path, self.selected_serial.as_deref());

        let scan = || -> Result<Vec<AdbDevice>, String> {
            let output = crate::platform::output_with_timeout(
                adb_command(&self.adb_path).args(["devices", "-l"]),
                Duration::from_secs(5),
            )
            .map_err(|e| format!("failed to run adb: {e}"))?;
            if !output.status.success() {
                return Err(format!(
                    "ADB 设备扫描失败：{}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            Ok(Self::ready_devices_from_output(&String::from_utf8_lossy(
                &output.stdout,
            )))
        };
        let mut devices = scan()?;
        if let Some(serial) = self.selected_serial.as_ref() {
            if !devices.iter().any(|d| d.serial == *serial) {
                let root = self
                    .emulator_selection
                    .lock_or_recover()
                    .selected_path
                    .clone();
                let detected = Emulators::probe(&self.adb_path, root.as_deref());
                if !detected.ld.is_empty() || !detected.mumu.is_empty() {
                    devices = scan()?;
                }
            }
        } else {
            devices = deduplicate_devices(&self.adb_path, devices, None);
        }
        self.device = Self::select_ready_serial(&devices, self.selected_serial.as_deref())?;

        if self.device.is_some() {
            self.display_id = 0;
            Ok(())
        } else {
            Err("no device found".into())
        }
    }

    /// Navigation may observe hundreds of frames on the same Android display.
    pub fn cached_screen_size(&self) -> Option<(u32, u32)> {
        let serial = self.serial()?;
        let mut cache = self.size_cache.lock_or_recover();
        if let Some(entry) = cache
            .as_ref()
            .filter(|c| c.serial == serial && c.display_id == self.display_id)
        {
            return Some(entry.size);
        }
        let size = self.screen_size()?;
        *cache = Some(ScreenSize {
            serial: serial.into(),
            display_id: self.display_id,
            size,
        });
        Some(size)
    }

    pub fn screen_size(&self) -> Option<(u32, u32)> {
        let mut args = self.base_args();
        args.extend(["shell".into(), "wm".into(), "size".into()]);
        if self.display_id != 0 {
            args.extend(["-d".into(), self.display_id.to_string()]);
        }
        let output = crate::platform::output_with_timeout(
            adb_command(&self.adb_path).args(&args),
            Duration::from_secs(2),
        )
        .ok()?;
        if !output.status.success() {
            return None;
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        Self::parse_screen_size(&stdout)
    }

    /// Capture a screenshot and write the PNG to a temp file.
    /// Returns the path. Caller is responsible for deleting the file.
    ///
    /// Raw screenshot export; live CV uses scrcpy instead.
    pub fn screenshot_to_file(&self) -> Result<PathBuf, String> {
        let png = self.screenshot_png()?;
        let tmp = tempfile::Builder::new()
            .suffix(".png")
            .tempfile()
            .map_err(|e| format!("failed to create temp file: {e}"))?;

        let path = tmp.path().to_path_buf();

        // Persist the file so it outlives this scope (caller deletes it)
        tmp.persist(&path)
            .map_err(|e| format!("failed to persist temp file: {e}"))?;

        std::fs::write(&path, &png).map_err(|e| format!("failed to write screenshot: {e}"))?;

        Ok(path)
    }

    pub fn tap(&self, x: u32, y: u32) -> Result<(), String> {
        let mut args = self.input_args();
        args.extend(["tap".into(), x.to_string(), y.to_string()]);

        let output = adb_command(&self.adb_path)
            .args(&args)
            .output()
            .map_err(|e| format!("adb tap failed: {e}"))?;
        if !output.status.success() {
            return Err(format!("adb tap exited with: {}", output.status));
        }

        Ok(())
    }

    pub fn swipe(&self, from: (u32, u32), to: (u32, u32), duration_ms: u32) -> Result<(), String> {
        let mut args = self.input_args();
        args.extend([
            "swipe".into(),
            from.0.to_string(),
            from.1.to_string(),
            to.0.to_string(),
            to.1.to_string(),
            duration_ms.to_string(),
        ]);

        let output = adb_command(&self.adb_path)
            .args(&args)
            .output()
            .map_err(|e| format!("adb swipe failed: {e}"))?;
        if !output.status.success() {
            return Err(format!("adb swipe exited with: {}", output.status));
        }

        Ok(())
    }

    /// "Press, drag, hold, release" — the human-finger gesture that
    /// `input swipe` can't model.
    ///
    /// `input swipe` interpolates linearly between `from` and `to` and
    /// lifts off at the average swipe velocity, which Android's
    /// `VelocityTracker` interprets as a *fling* once it crosses the
    /// per-device threshold (≈100–300 px/s on most modern devices).
    /// The fling continues scrolling the target view after the finger
    /// lifts, which is why high-velocity ADB swipes routinely overshoot
    /// their intended destination on long lists.
    ///
    /// This method drives the motion event stream directly via
    /// `input motionevent DOWN/MOVE/UP`, with a `settle_ms` hold at the
    /// final position before the UP event. Because no MOVE happens
    /// during the settle window, the velocity tracker computes ≈0 px/s
    /// at lift-off and the system never enters fling mode — so the
    /// caller can rely on the list stopping exactly where the finger
    /// landed.
    ///
    /// Requires Android API 28+ (`input motionevent` was added in P).
    /// All chained `input` invocations run in a single `adb shell`
    /// session so per-command spawn overhead doesn't dominate; the
    /// realized swipe duration on a device will be roughly
    /// `swipe_ms + settle_ms + N * per_input_overhead`, where
    /// `per_input_overhead` is typically 30–80 ms.
    pub fn swipe_with_settle(
        &self,
        from: (u32, u32),
        to: (u32, u32),
        swipe_ms: u32,
        settle_ms: u32,
    ) -> Result<(), String> {
        let script =
            build_settle_swipe_script_for_display(from, to, swipe_ms, settle_ms, self.display_id);
        let mut args = self.base_args();
        args.extend(["shell".into(), script]);

        let output = adb_command(&self.adb_path)
            .args(&args)
            .output()
            .map_err(|e| format!("adb swipe_with_settle failed: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "adb swipe_with_settle exited with: {} ({stderr})",
                output.status
            ));
        }

        Ok(())
    }

    /// Scroll a list or map without triggering Android/Unity fling inertia by
    /// holding stationary at the endpoint before lifting. Falls back to plain
    /// `adb input swipe` ONLY when the device reports that `motionevent` is
    /// unsupported (never masking ADB disconnects or mid-gesture failures).
    pub fn swipe_settled(
        &self,
        from: (u32, u32),
        to: (u32, u32),
        swipe_ms: u32,
        settle_ms: u32,
    ) -> Result<(), String> {
        match self.swipe_with_settle(from, to, swipe_ms, settle_ms) {
            Ok(()) => Ok(()),
            Err(err) if is_motionevent_unsupported(&err) => {
                self.swipe(from, to, swipe_ms.saturating_add(settle_ms))
            }
            Err(err) => Err(err),
        }
    }
}

fn is_motionevent_unsupported(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    if lower.contains("device offline")
        || lower.contains("not found")
        || lower.contains("unauthorized")
        || lower.contains("protocol fault")
        || lower.contains("closed")
    {
        return false;
    }
    lower.contains("inject_events")
        || lower.contains("securityexception")
        || lower.contains("unknown command")
        || lower.contains("error: invalid")
        || lower.contains("invalid argument")
        || lower.contains("usage: input")
}

/// Target wall-clock interval between adjacent MOVE events during the
/// active swipe phase, in milliseconds. The on-screen list view re-
/// renders on each MOVE event it receives, so this interval is what
/// caps the perceived frame rate of the scroll animation — a 67-ms
/// interval (the previous fixed 6-step shape over a 400-ms swipe)
/// drops the active phase to ~15 Hz, which reads as visibly choppy on
/// 60–120 Hz displays. 20 ms ≈ 50 Hz lifts the animation past the
/// perceptual smoothness threshold on the displays this app targets,
/// while staying loose enough that the per-step `input motionevent`
/// spawn overhead (≈5 ms on real devices, up to ~150 ms on slow
/// emulators) doesn't routinely dominate the realized swipe time.
const SETTLE_SWIPE_TARGET_STEP_MS: u32 = 20;

/// Minimum number of MOVE events, regardless of swipe duration. A
/// few-event swipe is what `input swipe` already does and it lets
/// Android extrapolate a fling, which is exactly the behaviour
/// `swipe_with_settle` exists to avoid.
const SETTLE_SWIPE_MIN_STEPS: u32 = 4;

/// Upper bound on MOVE event count so a pathologically long swipe (or
/// a slow emulator where each `input motionevent` invocation already
/// adds 100+ ms of overhead) can't blow the realized swipe time past
/// the planned `swipe_ms` by an order of magnitude. 30 events over a
/// 600-ms swipe is ≈50 Hz; anything denser is below the noise floor
/// of `input motionevent` jitter anyway.
const SETTLE_SWIPE_MAX_STEPS: u32 = 30;

/// Pick how many MOVE events to emit for a swipe of `swipe_ms` ms so
/// the on-device event cadence approaches
/// `SETTLE_SWIPE_TARGET_STEP_MS` between adjacent events. Exposed for
/// unit tests so they can derive the expected script shape from the
/// same formula instead of duplicating it.
fn settle_swipe_move_steps(swipe_ms: u32) -> u32 {
    let target = swipe_ms.saturating_div(SETTLE_SWIPE_TARGET_STEP_MS).max(1);
    target.clamp(SETTLE_SWIPE_MIN_STEPS, SETTLE_SWIPE_MAX_STEPS)
}

/// Build the chained `adb shell` script that emits the
/// DOWN → MOVE×N → MOVE(settle) → UP sequence for `swipe_with_settle`.
///
/// Extracted as a pure function so unit tests can assert the exact
/// command shape without needing a real ADB device. Step count scales
/// with `swipe_ms` via `settle_swipe_move_steps` so a short swipe gets
/// the minimum smoothing budget and a long swipe spreads MOVE events
/// across the full duration at ~50 Hz instead of clumping them.
#[cfg(test)]
fn build_settle_swipe_script(
    from: (u32, u32),
    to: (u32, u32),
    swipe_ms: u32,
    settle_ms: u32,
) -> String {
    build_settle_swipe_script_for_display(from, to, swipe_ms, settle_ms, 0)
}

fn build_settle_swipe_script_for_display(
    from: (u32, u32),
    to: (u32, u32),
    swipe_ms: u32,
    settle_ms: u32,
    display_id: u32,
) -> String {
    let steps = settle_swipe_move_steps(swipe_ms);
    let step_sleep_s = (swipe_ms as f64 / steps as f64) / 1000.0;
    let settle_s = settle_ms as f64 / 1000.0;

    let input = display::input_command(display_id);
    // Fail fast if DOWN fails; once DOWN succeeds, run MOVE steps in a checked
    // `&&` chain so any intermediate failure aborts early, STILL emits UP to
    // release the touch contact, and returns the non-zero failure status.
    let mut moves = String::new();
    for i in 1..=steps {
        // Linear interpolation from `from` to `to`. Round to nearest
        // integer pixel; saturate at zero for safety.
        let t = i as f64 / steps as f64;
        let x = ((from.0 as f64) + ((to.0 as f64) - (from.0 as f64)) * t).round();
        let y = ((from.1 as f64) + ((to.1 as f64) - (from.1 as f64)) * t).round();
        let x = x.max(0.0) as u32;
        let y = y.max(0.0) as u32;
        if !moves.is_empty() {
            moves.push_str(" && ");
        }
        moves.push_str(&format!(
            "sleep {step_sleep_s:.3} && {input} motionevent MOVE {x} {y}"
        ));
    }
    // Hold at `to` for `settle_ms` so the velocity tracker's sliding
    // window contains a stretch of "no motion" right before UP.
    moves.push_str(&format!(
        " && sleep {settle_s:.3} && {input} motionevent MOVE {} {}",
        to.0, to.1
    ));
    format!(
        "{input} motionevent DOWN {} {} || exit $?; _s=0; ({moves}) || _s=$?; {input} motionevent UP {} {} || _s=$?; exit $_s",
        from.0, from.1, to.0, to.1
    )
}

#[cfg(test)]
mod tests;
