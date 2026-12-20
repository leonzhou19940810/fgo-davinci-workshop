// Support search: kept in the parent test module to preserve test names and access.

#[test]
fn support_search_worker_releases_only_after_a_confirmed_screen_exit() {
    assert!(support_search_screen_exited(
        Screen::SupportSelect,
        Screen::TeamConfirm
    ));
    assert!(!support_search_screen_exited(
        Screen::SupportSelect,
        Screen::SupportSelect
    ));
    assert!(!support_search_screen_exited(
        Screen::SupportSelect,
        Screen::Unknown
    ));
    assert!(!support_search_screen_exited(
        Screen::Battle,
        Screen::TeamConfirm
    ));
}

#[test]
fn support_selection_waits_two_seconds_on_entry_and_each_reentry() {
    use super::engine::support_select_entry_wait;

    for previous in [Screen::Unknown, Screen::RankUpQuest, Screen::TeamConfirm] {
        assert_eq!(
            support_select_entry_wait(previous, Screen::SupportSelect),
            Some(Duration::from_secs(2))
        );
    }
    assert_eq!(
        support_select_entry_wait(Screen::SupportSelect, Screen::SupportSelect),
        None
    );
    assert_eq!(
        support_select_entry_wait(Screen::SupportSelect, Screen::Unknown),
        None
    );
    assert_eq!(
        support_select_entry_wait(Screen::RankUpQuest, Screen::TeamConfirm),
        None
    );
}

#[test]
fn support_selection_transition_guard_blocks_stray_taps_until_timeout() {
    let at = Instant::now();
    assert!(!support_selection_transition_pending(None, at));
    assert!(support_selection_transition_pending(
        Some(at),
        at + Duration::from_millis(400)
    ));
    assert!(support_selection_transition_pending(
        Some(at),
        at + Duration::from_millis(2499)
    ));
    assert!(!support_selection_transition_pending(
        Some(at),
        at + SUPPORT_SELECT_TRANSITION_TIMEOUT
    ));
}

#[test]
fn mixed_grand_page_ends_the_scan_without_waiting_for_an_all_ordinary_page() {
    for scores in [
        vec![Some(0.96), Some(0.20)],
        vec![Some(0.96), Some(0.95), Some(0.20)],
    ] {
        let ys = [0.33, 0.61, 0.89];
        let probe = grand_page_probe(&ys[..scores.len()], &scores);
        assert!(probe.exhausted());
        // Even a scrollable list must end this Grand scan without another swipe.
        assert!(support_list_exhausted(probe.exhausted(), || Ok(false)).unwrap());
    }
}

#[test]
fn first_page_with_only_ordinary_rows_already_ends_the_grand_scan() {
    assert!(grand_page_probe(&[0.33, 0.61], &[Some(0.20), Some(0.18)]).exhausted());
}

#[test]
fn mixed_grand_raid_or_explicit_tab_scans_past_ordinary_rows_but_only_accepts_grand() {
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.support_grand_mode = true;
    let mut row = support_row(None, vec![], vec![]);
    row.score_anchor = Some(anchor_at_y(0.33));
    for (raid, tab) in [
        (true, None),
        (true, Some("keep")),
        (false, Some("berserker")),
        (false, Some("all")),
        (false, Some("extra")),
        (false, Some("caster")),
    ] {
        config.support_class_filter = tab.map(str::to_owned);
        let mixed = mixed_grand_support(&config, raid);
        assert!(mixed);
        let first = grand_page_probe(&[0.33, 0.61], &[Some(0.2), Some(0.3)]).with_mixed_sort(mixed);
        assert!(!first.allows_candidate(true, &row));
        assert!(!support_list_exhausted(first.exhausted(), || Ok(false)).unwrap());
        assert!(support_list_exhausted(first.exhausted(), || Ok(true)).unwrap());
        assert!(!first.mixed_scroll_limit(2, 3));
        assert!(first.mixed_scroll_limit(3, 3));
        assert!(support_grand_section_probe_message(&first).contains("混排列表"));
        let second =
            grand_page_probe(&[0.33, 0.61], &[Some(0.95), Some(0.2)]).with_mixed_sort(mixed);
        assert!(second.allows_candidate(true, &row));
        assert!(!second.exhausted());
    }
    for tab in [None, Some("none"), Some("keep"), Some("auto")] {
        config.support_class_filter = tab.map(str::to_owned);
        let mixed = mixed_grand_support(&config, false);
        assert!(!mixed);
        let single = grand_page_probe(&[0.33], &[Some(0.2)]).with_mixed_sort(mixed);
        assert!(single.exhausted());
        assert!(!single.mixed_scroll_limit(3, 3));
    }
    config.support_grand_mode = false;
    assert!(!mixed_grand_support(&config, true));
}

#[test]
fn all_grand_rows_continue_scanning() {
    let probe = grand_page_probe(&[0.33, 0.61], &[Some(0.96), Some(0.94)]);
    assert!(!probe.exhausted());
    assert!(!support_list_exhausted(probe.exhausted(), || Ok(false)).unwrap());
}

#[test]
fn unconfirmed_or_missing_row_scores_do_not_establish_a_grand_boundary() {
    for scores in [
        vec![None, None],
        vec![],
        vec![Some(0.96)],
        vec![Some(f64::NAN), Some(2.0)],
    ] {
        assert!(!grand_page_probe(&[0.33, 0.61], &scores).exhausted());
    }
    assert!(!grand_page_probe(&[], &[]).exhausted());
}

#[test]
fn icons_hidden_by_the_header_or_clipped_at_the_bottom_are_not_ordinary_rows() {
    let probe = grand_page_probe(&[0.24, 0.53, 0.99], &[Some(0.20), Some(0.96), Some(0.10)]);
    assert!(!probe.exhausted());
    assert!(support_grand_section_probe_message(&probe).contains("未确认行=2"));
}

#[test]
fn mixed_page_keeps_grand_candidates_but_rejects_ordinary_and_unconfirmed_candidates() {
    let probe = grand_page_probe(&[0.33, 0.61, 0.89], &[Some(0.96), Some(0.20), None]);
    let mut grand = support_row(None, vec![], vec![]);
    grand.score_anchor = Some(anchor_at_y(0.33));
    let mut ordinary = grand.clone();
    ordinary.score_anchor = Some(anchor_at_y(0.61));
    let mut unconfirmed = grand.clone();
    unconfirmed.score_anchor = Some(anchor_at_y(0.89));
    assert!(probe.exhausted());
    // The Grand row on the boundary page is still eligible for selection.
    assert!(probe.allows_candidate(true, &grand));
    assert!(!probe.allows_candidate(true, &ordinary));
    assert!(!probe.allows_candidate(true, &unconfirmed));
    // Ordinary mode does not acquire a new icon requirement.
    assert!(probe.allows_candidate(false, &ordinary));
    assert!(probe.allows_candidate(false, &unconfirmed));
}

#[test]
fn name_only_candidates_use_the_matching_row_not_a_nearby_grand_row() {
    let probe = grand_page_probe(&[0.33, 0.61], &[Some(0.96), Some(0.20)]);
    let mut row = support_row(None, vec![], vec![]);
    row.row_region.y = 0.446;
    assert!(probe.allows_candidate(true, &row));
    row.row_region.y = 0.726;
    assert!(!probe.allows_candidate(true, &row));
    row.row_region.y = 0.99;
    assert!(!probe.allows_candidate(true, &row));
}

#[test]
fn support_not_found_scroll_message_labels_grand_and_normal_scans() {
    assert_eq!(
        support_not_found_scroll_message("Ｕ－奥尔加玛丽", true, 1),
        "未找到从者 Ｕ－奥尔加玛丽 [冠位模式]，继续滚动 (第 1 次)"
    );
    assert_eq!(
        support_not_found_scroll_message("Ｕ－奥尔加玛丽", false, 1),
        "未找到从者 Ｕ－奥尔加玛丽 [普通模式]，继续滚动 (第 1 次)"
    );
}

#[test]
fn support_class_search_mode_defaults_for_old_start_payloads() {
    use crate::SupportClassFilterMode;
    let config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    assert_eq!(
        config.support_class_filter_mode,
        SupportClassFilterMode::CorrespondingClass
    );
    for (wire, mode) in [
        (
            "correspondingClass",
            SupportClassFilterMode::CorrespondingClass,
        ),
        ("allClasses", SupportClassFilterMode::AllClasses),
        ("both", SupportClassFilterMode::Both),
    ] {
        let mut payload = minimal_run_config_json();
        payload["supportClassFilterMode"] = serde_json::json!(wire);
        let config: RunConfig = serde_json::from_value(payload).unwrap();
        assert_eq!(config.support_class_filter_mode, mode);
    }
}

#[test]
fn support_class_search_single_modes_repeat_the_same_tab_after_refresh() {
    use crate::SupportClassFilterMode;
    for (mode, expected) in [
        (
            SupportClassFilterMode::CorrespondingClass,
            SUPPORT_TAB_CASTER,
        ),
        (SupportClassFilterMode::AllClasses, SUPPORT_TAB_ALL),
    ] {
        let mut progress = SupportClassSearchProgress::default();
        for _ in 0..3 {
            let point = support_search_tap(&progress, mode);
            approx(point.x, expected.x);
            approx(point.y, expected.y);
            progress.tab_done = true;
            assert!(progress
                .filter_action(Server::Jp, Some("caster"), mode, true, false)
                .is_none());
            assert!(!progress.advance_to_all_classes(mode));
            progress = SupportClassSearchProgress::default();
        }
    }
    // Extrapolate the leftmost ALL from Saber/Archer's existing spacing.
    approx(
        SUPPORT_TAB_ALL.x,
        SUPPORT_TAB_SABER.x - (SUPPORT_TAB_ARCHER.x - SUPPORT_TAB_SABER.x),
    );
}

#[test]
fn support_class_search_both_scans_class_then_all_before_each_refresh() {
    use crate::SupportClassFilterMode;
    let mode = SupportClassFilterMode::Both;
    let mut progress = SupportClassSearchProgress::default();
    for _ in 0..3 {
        approx(support_search_tap(&progress, mode).x, SUPPORT_TAB_CASTER.x);
        progress.tab_done = true;
        assert!(progress.advance_to_all_classes(mode));
        assert!(!progress.tab_done);
        approx(support_search_tap(&progress, mode).x, SUPPORT_TAB_ALL.x);
        progress.tab_done = true;
        assert!(!progress.advance_to_all_classes(mode));
        // The runner resets progress on refresh, selection, and new quests.
        progress = SupportClassSearchProgress::default();
    }
}

#[test]
fn support_class_search_both_ends_at_mixed_grand_page_before_switching_or_refreshing() {
    use crate::SupportClassFilterMode;
    let mode = SupportClassFilterMode::Both;
    let mut progress = SupportClassSearchProgress::default();
    let mixed_page = grand_page_probe(&[0.33, 0.61], &[Some(0.96), Some(0.20)]);
    assert!(support_list_exhausted(mixed_page.exhausted(), || Ok(false)).unwrap());
    progress.tab_done = true;
    assert!(progress.advance_to_all_classes(mode));
    approx(support_search_tap(&progress, mode).x, SUPPORT_TAB_ALL.x);
    progress.tab_done = true;
    // Once ALL also reaches an ordinary row, the next action is refresh.
    assert!(!progress.advance_to_all_classes(mode));
}

#[test]
fn support_class_search_without_pinned_servant_never_taps_a_tab() {
    use crate::SupportClassFilterMode;
    for mode in [
        SupportClassFilterMode::CorrespondingClass,
        SupportClassFilterMode::AllClasses,
        SupportClassFilterMode::Both,
    ] {
        let progress = SupportClassSearchProgress::default();
        assert!(progress
            .filter_action(Server::Cn, None, mode, true, false)
            .is_none());
    }
}

#[test]
fn support_class_search_both_preserves_cn_extra_choice_across_all_scan_and_refresh() {
    use crate::SupportClassFilterMode;
    let mode = SupportClassFilterMode::Both;
    let mut progress = SupportClassSearchProgress::default();
    assert!(matches!(
        progress.filter_action(Server::Cn, Some("foreigner"), mode, true, false),
        Some(SupportClassFilterAction::CnExtra(_))
    ));
    progress.tab_done = true;
    assert!(progress.advance_to_all_classes(mode));
    match progress
        .filter_action(Server::Cn, Some("foreigner"), mode, true, true)
        .unwrap()
    {
        SupportClassFilterAction::Tap(point) => approx(point.x, SUPPORT_TAB_ALL.x),
        _ => panic!("ALL must not configure the EXTRA dialog"),
    }
    progress = SupportClassSearchProgress::default();
    match progress
        .filter_action(Server::Cn, Some("foreigner"), mode, true, true)
        .unwrap()
    {
        SupportClassFilterAction::Tap(point) => approx(point.x, SUPPORT_TAB_EXTRA.x),
        _ => panic!("saved EXTRA choice only needs a tab tap after refresh"),
    }
    assert!(
        matches!(progress.filter_action(Server::Cn, Some("foreigner"), SupportClassFilterMode::AllClasses, true, false),
        Some(SupportClassFilterAction::Tap(point)) if point.x == SUPPORT_TAB_ALL.x)
    );
}

#[test]
fn grand_exhaustion_still_runs_the_scrollbar_probe_before_refreshing() {
    for (grand_exhausted, scrollbar_exhausted, expected) in [
        (true, false, true),
        (true, true, true),
        (false, false, false),
        (false, true, true),
    ] {
        let mut calls = 0;
        let exhausted = support_list_exhausted(grand_exhausted, || {
            calls += 1;
            Ok(scrollbar_exhausted)
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(exhausted, expected);
    }
}

#[test]
fn grand_exhaustion_does_not_hide_a_fatal_scrollbar_probe_error() {
    let result = support_list_exhausted(true, || {
        Err(crate::automation_error::AutomationError::Message(
            "probe failed".into(),
        ))
    });
    assert_eq!(result.unwrap_err().to_string(), "probe failed");
}

#[test]
fn grand_exhaustion_debug_message_explains_mixed_and_unconfirmed_rows() {
    assert_eq!(
        support_grand_section_probe_message(&grand_page_probe(&[0.33, 0.61], &[Some(0.96), Some(0.20)])),
        "冠位区域: 冠位行=1 普通行=1 未确认行=0 逐行=[#1 冠位=0.960, #2 普通=0.200] 判定=已出现普通助战，冠位区域扫描结束"
    );
    assert_eq!(
        support_grand_section_probe_message(&grand_page_probe(&[0.33], &[None])),
        "冠位区域: 冠位行=0 普通行=0 未确认行=1 逐行=[#1 未确认=未知] 判定=尚未确认普通助战，继续查找"
    );
}

#[test]
fn unrestricted_teatime_support_defaults_to_caster_and_honors_explicit_overrides() {
    use crate::SupportClassFilterMode;

    // Unrestricted ordinary team with Chaldea Teatime (910) defaults to Caster.
    let mut payload = minimal_run_config_json();
    payload["supportCraftEssenceIds"] = serde_json::json!([CHALDEA_TEATIME_CE_ID]);
    let cfg: RunConfig = serde_json::from_value(payload.clone()).unwrap();
    assert_eq!(
        unrestricted_support_class_filter(&cfg),
        Some(("caster".to_string(), SupportClassFilterMode::CorrespondingClass))
    );

    // Explicit "keep" disables auto Caster switching even when Teatime is configured.
    let mut keep_payload = payload.clone();
    keep_payload["supportClassFilter"] = serde_json::json!("keep");
    let keep_cfg: RunConfig = serde_json::from_value(keep_payload).unwrap();
    assert_eq!(unrestricted_support_class_filter(&keep_cfg), None);

    // Explicit class override (e.g. "Rider" for QP CE) wins and is normalized.
    let mut rider_payload = payload.clone();
    rider_payload["supportClassFilter"] = serde_json::json!("Rider");
    let rider_cfg: RunConfig = serde_json::from_value(rider_payload).unwrap();
    assert_eq!(
        unrestricted_support_class_filter(&rider_cfg),
        Some(("rider".to_string(), SupportClassFilterMode::CorrespondingClass))
    );

    // Explicit "all" targets the leftmost ALL tab without redundant Both scanning.
    let mut all_payload = payload.clone();
    all_payload["supportClassFilter"] = serde_json::json!("all");
    all_payload["supportClassFilterMode"] = serde_json::json!("both");
    let all_cfg: RunConfig = serde_json::from_value(all_payload).unwrap();
    assert_eq!(
        unrestricted_support_class_filter(&all_cfg),
        Some(("all".to_string(), SupportClassFilterMode::AllClasses))
    );

    // Grand mode never infers Caster, but mixed lists allow explicit tabs.
    let mut grand_payload = payload.clone();
    grand_payload["supportGrandMode"] = serde_json::json!(true);
    let grand_cfg: RunConfig = serde_json::from_value(grand_payload).unwrap();
    assert_eq!(unrestricted_support_class_filter(&grand_cfg), None);
    let mut grand_cfg = grand_cfg;
    for key in ["keep", "none", "auto"] {
        grand_cfg.support_class_filter = Some(key.into());
        assert_eq!(unrestricted_support_class_filter(&grand_cfg), None);
    }
    for key in ["berserker", "caster", "extra", "all"] {
        grand_cfg.support_class_filter = Some(key.into());
        let (tab, mode) = unrestricted_support_class_filter(&grand_cfg).unwrap();
        assert_eq!(tab, key);
        assert_eq!(mode == SupportClassFilterMode::AllClasses, key == "all");
    }

    // Non-Teatime CE without explicit class keeps the current tab untouched.
    let mut other_ce_payload = minimal_run_config_json();
    other_ce_payload["supportCraftEssenceIds"] = serde_json::json!([561]);
    let other_ce_cfg: RunConfig = serde_json::from_value(other_ce_payload).unwrap();
    assert_eq!(unrestricted_support_class_filter(&other_ce_cfg), None);

    // Case-insensitive class_tab_for supports ALL, Caster, and EXTRA directly.
    approx(class_tab_for("ALL").unwrap().x, SUPPORT_TAB_ALL.x);
    approx(class_tab_for("Caster").unwrap().x, SUPPORT_TAB_CASTER.x);
    approx(class_tab_for("extra").unwrap().x, SUPPORT_TAB_EXTRA.x);
}
