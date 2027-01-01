//! Support class-tab selection and CN EXTRA-class filtering.

use super::*;
use crate::SupportClassFilterMode;

pub(crate) const SUPPORT_EXTRA_FILTER_DIALOG_ELEMENT: &str = "dialog_extra_class_filter";
pub(crate) const SUPPORT_EXTRA_FILTER_LONG_PRESS_MS: u32 = 2000;
pub(crate) const SUPPORT_EXTRA_FILTER_CONFIRM_PRESS_MS: u32 = 100;
pub(crate) const SUPPORT_EXTRA_FILTER_DIALOG_TIMEOUT: Duration = Duration::from_secs(3);
pub(crate) const SUPPORT_EXTRA_FILTER_DIALOG_POLL: Duration = Duration::from_millis(200);
pub(crate) const SUPPORT_EXTRA_FILTER_ACTION_SETTLE: Duration = Duration::from_millis(300);
pub(crate) const SUPPORT_EXTRA_FILTER_RESULT_SETTLE: Duration = Duration::from_secs(2);
pub(crate) const SUPPORT_EXTRA_FILTER_RESET_BUTTON: Point = Point::new(0.292, 0.778);
pub(crate) const SUPPORT_EXTRA_FILTER_CONFIRM_BUTTON: Point = Point::new(0.742, 0.778);

/// Class-filter tab bar across the top of the support-select screen. All
/// tabs share the same y. Order mirrors the FGO UI: all → saber → ...
/// → berserker → extra → mix. Lookup happens via `class_tab_for` which
/// maps Atlas Academy `className` strings into one of these tabs.
pub(crate) const SUPPORT_CLASS_TAB_Y: f64 = 0.178;
/// The leftmost ALL slot is one ordinary class-tab interval before Saber.
/// It is distinct from the rightmost MIX (all supports) tab.
pub(crate) const SUPPORT_TAB_ALL: Point = Point::new(0.0719, SUPPORT_CLASS_TAB_Y);
pub(crate) const SUPPORT_TAB_SABER: Point = Point::new(0.1246, SUPPORT_CLASS_TAB_Y);
pub(crate) const SUPPORT_TAB_ARCHER: Point = Point::new(0.1773, SUPPORT_CLASS_TAB_Y);
pub(crate) const SUPPORT_TAB_LANCER: Point = Point::new(0.2301, SUPPORT_CLASS_TAB_Y);
pub(crate) const SUPPORT_TAB_RIDER: Point = Point::new(0.2828, SUPPORT_CLASS_TAB_Y);
pub(crate) const SUPPORT_TAB_CASTER: Point = Point::new(0.3355, SUPPORT_CLASS_TAB_Y);
pub(crate) const SUPPORT_TAB_ASSASSIN: Point = Point::new(0.3883, SUPPORT_CLASS_TAB_Y);
pub(crate) const SUPPORT_TAB_BERSERKER: Point = Point::new(0.4410, SUPPORT_CLASS_TAB_Y);
pub(crate) const SUPPORT_TAB_EXTRA: Point = Point::new(0.4938, SUPPORT_CLASS_TAB_Y);

/// Chaldea Teatime (迦勒底午茶时光, +15% friend bond). Most players place it on
/// Caster supports, so ordinary unrestricted Teatime searches default to Caster
/// unless the user explicitly overrides the class tab.
pub(crate) const CHALDEA_TEATIME_CE_ID: u32 = 910;

#[derive(Debug, Clone, Copy)]
pub(crate) struct ExtraClassFilter {
    pub(crate) label: &'static str,
    pub(crate) point: Point,
}

impl ExtraClassFilter {
    const fn new(label: &'static str, x: f64, y: f64) -> Self {
        Self {
            label,
            point: Point::new(x, y),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum SupportClassFilterAction {
    Tap(Point),
    CnExtra(ExtraClassFilter),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum AllTabPurpose {
    MatchPin,
    VerifyGuests,
    RefreshTimeout,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) enum AllTabState {
    #[default]
    Inactive,
    Waiting {
        after: Option<u64>,
        since: Instant,
        purpose: AllTabPurpose,
    },
    Ready {
        after: u64,
    },
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SupportClassSearchProgress {
    pub(crate) tab_done: bool,
    /// The tab that was tapped last, and how often it did not take.
    pub(super) wanted_tab: Option<Point>,
    pub(super) lost_taps: u32,
    pub(super) all_tab: AllTabState,
    searching_all_classes: bool,
}

impl SupportClassSearchProgress {
    pub(crate) fn filter_action(
        &self,
        server: Server,
        class_name: Option<&str>,
        mode: SupportClassFilterMode,
        cn_extra_filter_enabled: bool,
        cn_extra_configured: bool,
    ) -> Option<SupportClassFilterAction> {
        // Without a pinned servant, preserve the current tab in every mode.
        let class_name = class_name?;
        if self.tab_done {
            return None;
        }
        if mode == SupportClassFilterMode::AllClasses || self.searching_all_classes {
            Some(SupportClassFilterAction::Tap(SUPPORT_TAB_ALL))
        } else {
            support_class_filter_action(
                server,
                class_name,
                cn_extra_filter_enabled,
                cn_extra_configured,
            )
        }
    }

    /// An exhausted corresponding-class list gets one ALL scan before a
    /// refresh. Refreshes and new quests reset the entire progress value.
    pub(crate) fn advance_to_all_classes(&mut self, mode: SupportClassFilterMode) -> bool {
        if mode != SupportClassFilterMode::Both || self.searching_all_classes {
            return false;
        }
        self.searching_all_classes = true;
        self.tab_done = false;
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SupportExtraFilterDialogWait {
    Matched,
    TimedOut,
    Aborted,
}

pub(crate) fn should_retry_support_extra_filter_dialog(wait: SupportExtraFilterDialogWait) -> bool {
    wait == SupportExtraFilterDialogWait::TimedOut
}

/// Settle time after tapping a class tab. The list animates a quick fade
/// when filtering; ~600ms is enough for the new rows to render before we
/// kick off the OCR pass.
pub(crate) const SUPPORT_CLASS_TAB_SETTLE: Duration = Duration::from_millis(350);

/// A page that still loads loses the tap, and then opens on the class the game likes
/// best against the enemy. Loading can take long on a slow computer.
pub(super) const SUPPORT_TAB_RETRIES: u32 = 12;

/// The name that `read_support_class_tab` uses for a tab position.
pub(crate) fn support_tab_name(tab: Point) -> Option<&'static str> {
    const TABS: [(Point, &str); 9] = [
        (SUPPORT_TAB_ALL, "all"),
        (SUPPORT_TAB_SABER, "saber"),
        (SUPPORT_TAB_ARCHER, "archer"),
        (SUPPORT_TAB_LANCER, "lancer"),
        (SUPPORT_TAB_RIDER, "rider"),
        (SUPPORT_TAB_CASTER, "caster"),
        (SUPPORT_TAB_ASSASSIN, "assassin"),
        (SUPPORT_TAB_BERSERKER, "berserker"),
        (SUPPORT_TAB_EXTRA, "extra"),
    ];
    TABS.iter().find(|(point, _)| *point == tab).map(|(_, name)| *name)
}

/// Map a support class key (Atlas Academy `className` or user-selected class
/// filter) to the support-select class-filter tab.
/// Returns `None` for unknown / boss-only class variants so the
/// caller can skip the tap and log it instead of guessing wrong.
pub(crate) fn class_tab_for(class_name: &str) -> Option<Point> {
    match class_name.trim().to_ascii_lowercase().as_str() {
        "all" => Some(SUPPORT_TAB_ALL),
        "saber" => Some(SUPPORT_TAB_SABER),
        "archer" => Some(SUPPORT_TAB_ARCHER),
        "lancer" => Some(SUPPORT_TAB_LANCER),
        "rider" => Some(SUPPORT_TAB_RIDER),
        "caster" => Some(SUPPORT_TAB_CASTER),
        "assassin" => Some(SUPPORT_TAB_ASSASSIN),
        "berserker" => Some(SUPPORT_TAB_BERSERKER),
        // "Extra" tab covers every non-knight / non-cavalry class:
        // shielder, ruler, avenger, alterego, mooncancer, foreigner,
        // pretender, plus the three playable Beast classes. Atlas mixes camelCase and lowercase forms so
        // `load_servant_metadata` lowercases before we land here.
        "extra" | "shielder" | "ruler" | "avenger" | "mooncancer" | "alterego" | "foreigner"
        | "pretender" | "beast" | "beasteresh" | "unbeastolgamarie" => Some(SUPPORT_TAB_EXTRA),
        _ => None,
    }
}

pub(crate) fn support_class_tab_label(class_name: &str) -> &str {
    match class_name.trim().to_ascii_lowercase().as_str() {
        "all" => "全职阶",
        "saber" => "剑阶",
        "archer" => "弓阶",
        "lancer" => "枪阶",
        "rider" => "骑阶",
        "caster" => "术阶",
        "assassin" => "杀阶",
        "berserker" => "狂阶",
        "extra" => "EXTRA",
        "mix" => "全部助战",
        _ => class_name,
    }
}

/// Resolve the class tab to tap when no support servant is pinned ("从者不限").
/// - Grand mode only changes tabs for an explicit filter.
/// - An explicit project `support_class_filter` wins (`"keep"`/`"none"` stays on
///   the current tab; any valid class key taps that tab).
/// - When unset (`None`) on an ordinary team searching for Chaldea Teatime
///   (迦勒底午茶时光, CE 910), defaults to Caster (`"caster"`), where players
///   overwhelmingly equip Teatime.
pub(crate) fn unrestricted_support_class_filter(
    config: &RunConfig,
) -> Option<(String, SupportClassFilterMode)> {
    if let Some(raw) = config.support_class_filter.as_deref() {
        let normalized = raw.trim().to_ascii_lowercase();
        if normalized.is_empty() || matches!(normalized.as_str(), "keep" | "none" | "auto") {
            if matches!(normalized.as_str(), "keep" | "none") {
                return None;
            }
        } else if class_tab_for(&normalized).is_some() {
            let mode = if normalized == "all" {
                SupportClassFilterMode::AllClasses
            } else if config.support_class_filter_mode == SupportClassFilterMode::Both {
                SupportClassFilterMode::Both
            } else {
                SupportClassFilterMode::CorrespondingClass
            };
            return Some((normalized, mode));
        } else {
            return None;
        }
    }
    if !config.support_grand_mode
        && ordinary_support_ce_ids(config).contains(&CHALDEA_TEATIME_CE_ID)
    {
        return Some(("caster".to_string(), config.support_class_filter_mode));
    }
    None
}

/// CN exposes a second-level EXTRA class dialog on long press. Other
/// servers retain the original single-tap EXTRA behaviour.
pub(crate) fn support_class_filter_action(
    server: Server,
    class_name: &str,
    cn_extra_filter_enabled: bool,
    cn_extra_configured: bool,
) -> Option<SupportClassFilterAction> {
    if server == Server::Cn {
        let extra = match class_name {
            "shielder" => Some(ExtraClassFilter::new("盾兵", 0.260, 0.427)),
            "ruler" => Some(ExtraClassFilter::new("裁定者", 0.420, 0.427)),
            "avenger" => Some(ExtraClassFilter::new("复仇者", 0.580, 0.427)),
            "mooncancer" => Some(ExtraClassFilter::new("月之癌", 0.740, 0.427)),
            "alterego" => Some(ExtraClassFilter::new("他人格", 0.260, 0.649)),
            "foreigner" => Some(ExtraClassFilter::new("降临者", 0.420, 0.649)),
            "pretender" => Some(ExtraClassFilter::new("身披角色者", 0.580, 0.649)),
            "beast" | "beasteresh" | "unbeastolgamarie" => {
                Some(ExtraClassFilter::new("兽", 0.740, 0.649))
            }
            _ => None,
        };
        if let Some(extra) = extra {
            return Some(if !cn_extra_filter_enabled || cn_extra_configured {
                SupportClassFilterAction::Tap(SUPPORT_TAB_EXTRA)
            } else {
                SupportClassFilterAction::CnExtra(extra)
            });
        }
    }
    class_tab_for(class_name).map(SupportClassFilterAction::Tap)
}
