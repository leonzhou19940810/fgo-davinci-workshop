// Controls: kept in the parent test module to preserve test names and access.

#[test]
fn scrollbar_reset_requires_a_detected_top_position() {
    assert_eq!(
        scrollbar_reset_drag_y(Some(0.35), Some(0.276), 21, 21, 0),
        Ok(None)
    );
    assert_eq!(
        scrollbar_reset_drag_y(Some(0.43), Some(0.31), 21, 21, 0),
        Ok(Some(0.43))
    );
    assert_eq!(
        scrollbar_reset_drag_y(Some(0.35), None, 21, 21, 0),
        Ok(None)
    );
    assert_eq!(
        scrollbar_reset_drag_y(Some(0.93), Some(0.82), 15, 21, 0),
        Ok(Some(0.93))
    );
    assert_eq!(scrollbar_reset_drag_y(None, None, 12, 21, 0), Ok(None));
    assert!(scrollbar_reset_drag_y(None, Some(0.276), 21, 21, 0).is_err());
    assert!(scrollbar_reset_drag_y(Some(0.35), Some(1.2), 21, 21, 0).is_err());
    assert!(
        scrollbar_reset_drag_y(Some(0.93), Some(0.82), 15, 21, LIST_RESET_MAX_ATTEMPTS).is_err()
    );
}

#[test]
fn filter_scrollbar_top_threshold_is_strict() {
    assert!(filter_scrollbar_at_top(0.145));
    assert!(filter_scrollbar_at_top(FILTER_SCROLLBAR_TOP_MAX_Y));
    assert!(!filter_scrollbar_at_top(0.149));
    assert!(!filter_scrollbar_at_top(0.153));
    assert!(!filter_scrollbar_at_top(f64::NAN));
}

#[test]
fn filter_scrollbar_reset_allows_one_retry_after_the_first_drag() {
    assert_eq!(filter_scrollbar_reset_needs_drag(0.153, 0), Ok(true));
    assert_eq!(filter_scrollbar_reset_needs_drag(0.153, 1), Ok(true));
    assert!(filter_scrollbar_reset_needs_drag(0.153, 2).is_err());
    assert_eq!(filter_scrollbar_reset_needs_drag(0.148, 2), Ok(false));
}

#[test]
fn scroll_end_probe_exhausts_the_current_scan_immediately() {
    assert_eq!(next_page_scan_count(2, 12, false), 3);
    assert_eq!(next_page_scan_count(0, 12, true), 13);
    assert_eq!(next_page_scan_count(12, 12, true), 13);
}

#[test]
fn recommendation_filters_cover_qp_efficient_and_fast_profiles() {
    let two_star_targets = RECOMMEND_FILTERS
        .iter()
        .map(|filter| {
            (
                filter.label,
                filter.target_on(RecommendMaterialProfile::TwoStarOnly),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        two_star_targets,
        vec![
            ("1 星", false),
            ("2 星", true),
            ("3 星", false),
            ("4 星", false),
            ("5 星", false),
            ("未强化", true),
            ("已强化", false),
        ]
    );

    let one_star_targets = RECOMMEND_FILTERS
        .iter()
        .map(|filter| {
            (
                filter.label,
                filter.target_on(RecommendMaterialProfile::OneStarOnly),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        one_star_targets,
        vec![
            ("1 星", true),
            ("2 星", false),
            ("3 星", false),
            ("4 星", false),
            ("5 星", false),
            ("未强化", true),
            ("已强化", false),
        ]
    );

    let fast_targets = RECOMMEND_FILTERS
        .iter()
        .map(|filter| {
            (
                filter.label,
                filter.target_on(RecommendMaterialProfile::OneAndTwoStar),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        fast_targets,
        vec![
            ("1 星", true),
            ("2 星", true),
            ("3 星", false),
            ("4 星", false),
            ("5 星", false),
            ("未强化", true),
            ("已强化", false),
        ]
    );
}

#[test]
fn binary_controls_retry_only_clear_opposite_states_and_fail_ambiguously() {
    assert_eq!(
        decide_binary_control(0.96, 0.82),
        BinaryControlDecision::TargetConfirmed
    );
    assert_eq!(
        decide_binary_control(0.81, 0.97),
        BinaryControlDecision::Toggle
    );
    assert_eq!(
        decide_binary_control(0.93, 0.92),
        BinaryControlDecision::Ambiguous
    );
    assert_eq!(
        decide_binary_control(0.70, 0.69),
        BinaryControlDecision::Ambiguous
    );
}

#[test]
fn density_allows_three_toggles_before_failing() {
    assert_eq!(density_decision(true, 0), DensityDecision::Confirmed);
    for taps_done in 0..3 {
        assert_eq!(density_decision(false, taps_done), DensityDecision::Toggle);
    }
    assert_eq!(density_decision(false, 3), DensityDecision::Failed);
}

#[test]
fn filter_toggle_color_separates_blue_off_from_white_on() {
    assert_eq!(classify_filter_toggle_luma(106.8), FilterToggleState::Off);
    assert_eq!(classify_filter_toggle_luma(216.0), FilterToggleState::On);
    assert_eq!(
        classify_filter_toggle_luma(160.0),
        FilterToggleState::Ambiguous
    );
}

#[test]
fn auto_config_color_requires_a_clear_off_or_on_saturation() {
    assert_eq!(classify_auto_config_saturation(40.0), AutoConfigState::Off);
    assert_eq!(classify_auto_config_saturation(140.0), AutoConfigState::On);
    assert_eq!(
        classify_auto_config_saturation(90.0),
        AutoConfigState::Ambiguous
    );
}

#[test]
fn enhancement_button_requires_shape_before_using_luma_state() {
    assert_eq!(
        classify_enhancement_button(0.585, 88.0),
        EnhancementReadyState::Absent
    );
    assert_eq!(
        classify_enhancement_button(0.929, 102.0),
        EnhancementReadyState::NotReady
    );
    assert_eq!(
        classify_enhancement_button(0.978, 165.0),
        EnhancementReadyState::Ready
    );
    assert_eq!(
        classify_enhancement_button(0.94, 135.0),
        EnhancementReadyState::Transitioning
    );
    assert_eq!(
        classify_enhancement_button(0.85, 165.0),
        EnhancementReadyState::Absent
    );
}
