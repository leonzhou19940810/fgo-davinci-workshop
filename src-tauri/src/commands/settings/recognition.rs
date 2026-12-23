//! Recognition settings, defaults and validation rules.

pub(crate) const SUPPORT_CE_THRESHOLD_DEFAULT: f64 = 0.70;
pub(crate) const SUPPORT_CE_THRESHOLD_MIN: f64 = 0.50;
pub(crate) const SUPPORT_CE_THRESHOLD_MAX: f64 = 0.85;
pub(crate) const SUPPORT_ICON_THRESHOLD_DEFAULT: f64 = 0.70;
pub(crate) const SUPPORT_ICON_THRESHOLD_MIN: f64 = 0.60;
pub(crate) const SUPPORT_ICON_THRESHOLD_MAX: f64 = 0.85;
pub(crate) const SUPPORT_CE_FULL_GATE_THRESHOLD_DEFAULT: f64 = 0.60;
pub(crate) const SUPPORT_CE_FULL_GATE_THRESHOLD_MIN: f64 = 0.40;
pub(crate) const SUPPORT_CE_FULL_GATE_THRESHOLD_MAX: f64 = 0.70;
pub(crate) const AP_RECOVERY_CONFIRM_WAIT_MS_DEFAULT: u32 = 1_000;
pub(crate) const AP_RECOVERY_CONFIRM_WAIT_MS_MIN: u32 = 500;
pub(crate) const AP_RECOVERY_CONFIRM_WAIT_MS_MAX: u32 = 60_000;
pub(crate) const UNKNOWN_SCREEN_TIMEOUT_COUNT_DEFAULT: u32 = 100;
pub(crate) const UNKNOWN_SCREEN_TIMEOUT_COUNT_MIN: u32 = 50;
pub(crate) const UNKNOWN_SCREEN_TIMEOUT_COUNT_MAX: u32 = 1_000;
pub(crate) const UNKNOWN_SCREEN_TIMEOUT_COUNT_UNLIMITED: u32 = 9_999;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoblePhantasmDetectionMode {
    Card,
    Gauge,
    GaugeBeforeAttack,
}

impl Default for NoblePhantasmDetectionMode {
    fn default() -> Self {
        Self::Card
    }
}

pub(super) fn default_noble_phantasm_detection_mode() -> NoblePhantasmDetectionMode {
    NoblePhantasmDetectionMode::Card
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecognitionSettings {
    #[serde(default = "default_noble_phantasm_detection_mode")]
    pub noble_phantasm_detection_mode: NoblePhantasmDetectionMode,
    #[serde(default = "default_support_ce_threshold")]
    pub support_ce_threshold: f64,
    #[serde(default = "default_support_ce_full_gate_threshold")]
    pub support_ce_full_gate_threshold: f64,
    #[serde(default = "default_support_icon_threshold")]
    pub support_mlb_icon_threshold: f64,
    #[serde(default = "default_support_icon_threshold")]
    pub support_bond_icon_threshold: f64,
    #[serde(default)]
    pub stop_on_bond_level_up: bool,
    #[serde(default)]
    pub stop_on_bond_max_level: bool,
    #[serde(default)]
    pub auto_capture_bond_level_up: bool,
    #[serde(default)]
    pub verify_skill_activation: bool,
    #[serde(default)]
    pub skip_team_verification: bool,
    #[serde(default = "default_true")]
    pub enable_extra_class_filter: bool,
    /// When anchor-row support OCR cannot find the target, retry with the
    /// slower detector over the full support list.
    #[serde(default)]
    pub support_full_list_ocr_fallback: bool,
    #[serde(default = "default_unknown_screen_timeout_count")]
    pub unknown_screen_timeout_count: u32,
    #[serde(default = "default_ap_recovery_confirm_wait_ms")]
    pub ap_recovery_confirm_wait_ms: u32,
    #[serde(default)]
    pub auto_friend_request: bool,
}

impl Default for RecognitionSettings {
    fn default() -> Self {
        Self {
            noble_phantasm_detection_mode: NoblePhantasmDetectionMode::Card,
            support_ce_threshold: SUPPORT_CE_THRESHOLD_DEFAULT,
            support_ce_full_gate_threshold: SUPPORT_CE_FULL_GATE_THRESHOLD_DEFAULT,
            support_mlb_icon_threshold: SUPPORT_ICON_THRESHOLD_DEFAULT,
            support_bond_icon_threshold: SUPPORT_ICON_THRESHOLD_DEFAULT,
            stop_on_bond_level_up: false,
            stop_on_bond_max_level: false,
            auto_capture_bond_level_up: false,
            verify_skill_activation: false,
            skip_team_verification: false,
            enable_extra_class_filter: true,
            support_full_list_ocr_fallback: false,
            unknown_screen_timeout_count: UNKNOWN_SCREEN_TIMEOUT_COUNT_DEFAULT,
            ap_recovery_confirm_wait_ms: AP_RECOVERY_CONFIRM_WAIT_MS_DEFAULT,
            auto_friend_request: false,
        }
    }
}

pub(super) fn default_support_ce_threshold() -> f64 {
    SUPPORT_CE_THRESHOLD_DEFAULT
}

pub(super) fn default_support_icon_threshold() -> f64 {
    SUPPORT_ICON_THRESHOLD_DEFAULT
}

pub(super) fn default_support_ce_full_gate_threshold() -> f64 {
    SUPPORT_CE_FULL_GATE_THRESHOLD_DEFAULT
}

pub(super) fn default_ap_recovery_confirm_wait_ms() -> u32 {
    AP_RECOVERY_CONFIRM_WAIT_MS_DEFAULT
}

pub(super) fn normalize_ap_recovery_confirm_wait_ms(value: u32) -> Result<u32, String> {
    if !(AP_RECOVERY_CONFIRM_WAIT_MS_MIN..=AP_RECOVERY_CONFIRM_WAIT_MS_MAX).contains(&value) {
        return Err(format!(
            "回复道具确认等待时长必须在 {AP_RECOVERY_CONFIRM_WAIT_MS_MIN} 到 {AP_RECOVERY_CONFIRM_WAIT_MS_MAX} 毫秒之间"
        ));
    }
    Ok(value)
}

pub(super) fn default_unknown_screen_timeout_count() -> u32 {
    UNKNOWN_SCREEN_TIMEOUT_COUNT_DEFAULT
}

pub(super) fn default_true() -> bool {
    true
}

pub(super) fn normalize_unknown_screen_timeout_count(
    value: u32,
    label: &str,
) -> Result<u32, String> {
    if value == UNKNOWN_SCREEN_TIMEOUT_COUNT_UNLIMITED {
        return Ok(value);
    }
    if !(UNKNOWN_SCREEN_TIMEOUT_COUNT_MIN..=UNKNOWN_SCREEN_TIMEOUT_COUNT_MAX).contains(&value) {
        return Err(format!(
            "{label}必须在 {UNKNOWN_SCREEN_TIMEOUT_COUNT_MIN} 到 {UNKNOWN_SCREEN_TIMEOUT_COUNT_MAX} 次之间，或关闭限制"
        ));
    }
    Ok(value)
}

pub(super) fn normalize_threshold(
    value: f64,
    label: &str,
    min: f64,
    max: f64,
) -> Result<f64, String> {
    if !value.is_finite() {
        return Err(format!("{label}必须是有效数字"));
    }
    if !(min..=max).contains(&value) {
        return Err(format!("{label}必须在 {min:.2} 到 {max:.2} 之间"));
    }
    Ok((value * 100.0).round() / 100.0)
}

pub(super) fn normalize_support_ce_threshold(value: f64) -> Result<f64, String> {
    normalize_threshold(
        value,
        "助战礼装阈值",
        SUPPORT_CE_THRESHOLD_MIN,
        SUPPORT_CE_THRESHOLD_MAX,
    )
}

pub(super) fn normalize_support_icon_threshold(value: f64, label: &str) -> Result<f64, String> {
    normalize_threshold(
        value,
        label,
        SUPPORT_ICON_THRESHOLD_MIN,
        SUPPORT_ICON_THRESHOLD_MAX,
    )
}

pub(super) fn normalize_support_ce_full_gate_threshold(value: f64) -> Result<f64, String> {
    normalize_threshold(
        value,
        "完整匹配兜底阈值",
        SUPPORT_CE_FULL_GATE_THRESHOLD_MIN,
        SUPPORT_CE_FULL_GATE_THRESHOLD_MAX,
    )
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ThresholdKey {
    SupportCeThreshold,
    SupportCeFullGateThreshold,
    SupportMlbIconThreshold,
    SupportBondIconThreshold,
}

pub(crate) fn normalize_recognition_threshold(
    key: ThresholdKey,
    value: f64,
) -> Result<f64, String> {
    match key {
        ThresholdKey::SupportCeThreshold => normalize_support_ce_threshold(value),
        ThresholdKey::SupportCeFullGateThreshold => normalize_support_ce_full_gate_threshold(value),
        ThresholdKey::SupportMlbIconThreshold => {
            normalize_support_icon_threshold(value, "满破图标阈值")
        }
        ThresholdKey::SupportBondIconThreshold => {
            normalize_support_icon_threshold(value, "牵绊图标阈值")
        }
    }
}

pub(super) fn apply_stop_on_bond_level_up(settings: &mut RecognitionSettings, value: bool) {
    settings.stop_on_bond_level_up = value;
}

pub(super) fn apply_stop_on_bond_max_level(settings: &mut RecognitionSettings, value: bool) {
    settings.stop_on_bond_max_level = value;
    if value {
        settings.stop_on_bond_level_up = false;
    }
}
