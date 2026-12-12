"""CV regression tests: ce enhancement screens; exercised through the public facade."""

import json
import os
import subprocess
import sys
from pathlib import Path
import cv2
import numpy as np
import pytest
import mash_cv
from mash_cv.cv import TemplateLoadError
from .cv_test_support import (
    _ce_enhancement_fixture,
    _clear_state,
    _load_craft_essence_enhancement_assets,
)


def test_craft_essence_target_list_with_existing_target_is_not_material_list():
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_select_ce_with_existing_target.png")

    assert mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "button_enhancement_ce_select_ce_mark",
    )["found"]
    assert not mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "button_enhancement_ce_clean_all_select",
    )["found"]
    assert not mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "button_enhancement_ce_clean_all_select_ready",
    )["found"]


@pytest.mark.parametrize(
    ("fixture", "element"),
    (
        ("enhancement_ce_main.png", "icon_enhancement_result"),
        ("enhancement_ce_main.png", "element_enhancement_ce_stripe"),
        ("enhancement_ce_main_yellow_target.png", "icon_enhancement_result"),
        ("enhancement_ce_main_yellow_target.png", "element_enhancement_ce_stripe"),
        ("enhancement_ce_main.png", "element_enhancement_new"),
        ("enhancement_ce_ready.png", "element_enhancement_ce_stripe"),
        ("enhancement_ce_ready.png", "button_enhancement_ready"),
        (
            "enhancement_ce_recommend_executed_ready.png",
            "element_enhancement_ce_stripe",
        ),
        (
            "enhancement_ce_recommend_executed_ready.png",
            "button_enhancement_ready",
        ),
        ("enhancement_ce_select_ce.png", "button_enhancement_ce_select_ce_mark"),
        ("enhancement_ce_select_ce.png", "button_scale_level_3"),
        ("enhancement_ce_select_ce.png", "button_enhancement_ce_select_ce_desc"),
        (
            "enhancement_ce_select_ce_filter.png",
            "scroll_bar_enhancement_filter",
        ),
        (
            "enhancement_ce_inventory_bottom_sparse.png",
            "element_enhancement_ce_scroll_end",
        ),
        ("enhancement_ce_select_exp.png", "button_enhancement_ce_clean_all_select"),
        ("enhancement_ce_select_ce_filter.png", "dialog_enhancement_ce_filter"),
        ("enhancement_ce_select_ce_filter.png", "button_enhancement_ce_filter_init"),
        ("enhancement_ce_select_ce_order.png", "dialog_enhancement_ce_order"),
        (
            "enhancement_ce_select_ce_order.png",
            "toggle_enhancement_ce_intelligent_order_off",
        ),
        (
            "enhancement_ce_select_ce_on.png",
            "toggle_enhancement_ce_intelligent_order_on",
        ),
        (
            "enhancement_ce_recommend_dialog_auto_off.png",
            "dialog_enhancement_ce_recommend_material",
        ),
        (
            "enhancement_ce_recommend_dialog_auto_on.png",
            "dialog_enhancement_ce_recommend_material",
        ),
        (
            "enhancement_ce_recommend_empty.png",
            "dialog_enhancement_ce_recommend_empty",
        ),
        (
            "enhancement_ce_enhanced_material_warning.png",
            "dialog_enhancement_ce_enhanced_material_warning",
        ),
        ("enhancement_ce_confirm.png", "dialog_enhancement_ce_confirm"),
        (
            "enhancement_ce_confirm_live_inventory_batch.png",
            "dialog_enhancement_ce_confirm_compact",
        ),
        ("enhancement_ce_exp_overflow.png", "text_exp_overflow"),
        ("enhancement_ce_success.png", "element_enhancement_ce_success"),
        (
            "enhancement_ce_after_enhancement_ready.png",
            "element_enhancement_ce_stripe",
        ),
        (
            "enhancement_ce_after_enhancement_ready.png",
            "button_enhancement_ready",
        ),
    ),
)
@pytest.mark.parametrize("width", (1920, 2560))
def test_craft_essence_enhancement_templates_respect_reference_width(
    fixture, element, width
):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture(fixture)
    assert img is not None
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._find_element_by_name(
        img, "CraftEssenceEnhancement", element
    )

    assert result["found"], (fixture, element, width, result)


@pytest.mark.parametrize("width", (1920, 2560))
@pytest.mark.parametrize(
    "fixture",
    (
        "enhancement_ce_main_selected_not_ready.png",
        "enhancement_ce_select_ce_filter.png",
        "enhancement_ce_select_ce_order.png",
    ),
)
def test_craft_essence_recommend_dialog_probe_rejects_other_states(fixture, width):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture(fixture)
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "dialog_enhancement_ce_recommend_material",
    )

    assert result["found"] is False


@pytest.mark.parametrize("width", (1920, 2560))
def test_craft_essence_scroll_end_probe_rejects_top_of_list(width):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_inventory_ascending.png")
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "element_enhancement_ce_scroll_end",
    )

    assert result["found"] is False


@pytest.mark.parametrize("width", (1280, 1920, 2560))
def test_craft_essence_scroll_end_probe_recognizes_captured_bottom_of_list(width):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_inventory_bottom_sparse.png")
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._find_element_by_name(
        img, "CraftEssenceEnhancement", "element_enhancement_ce_scroll_end",
    )
    assert result["found"], result


@pytest.mark.parametrize("width", (1920, 2560))
@pytest.mark.parametrize(
    ("fixture", "expected_y", "expected_at_top"),
    (
        ("enhancement_ce_select_ce_filter.png", 0.145, True),
        ("enhancement_ce_select_ce_filter_non_top.png", 0.269, False),
    ),
)
def test_craft_essence_filter_scrollbar_probe_distinguishes_top_position(
    width, fixture, expected_y, expected_at_top
):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture(fixture)
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "scroll_bar_enhancement_filter",
    )

    assert result["found"] is True
    assert result["y"] == pytest.approx(expected_y, abs=0.002)
    assert (result["y"] <= 0.16) is expected_at_top


@pytest.mark.parametrize("width", (1920, 2560))
@pytest.mark.parametrize(
    ("fixture", "element"),
    (
        ("enhancement_ce_main_selected_not_ready.png", "dialog_enhancement_ce_confirm"),
        ("enhancement_ce_recommend_dialog_auto_on.png", "dialog_enhancement_ce_confirm"),
        ("enhancement_ce_main_selected_not_ready.png", "element_enhancement_ce_success"),
        ("enhancement_ce_confirm.png", "element_enhancement_ce_success"),
        ("enhancement_ce_success.png", "text_exp_overflow"),
        ("enhancement_ce_confirm.png", "text_exp_overflow"),
    ),
)
def test_craft_essence_enhancement_cycle_probes_reject_other_states(
    fixture, element, width
):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture(fixture)
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        element,
    )

    assert result["found"] is False


@pytest.mark.parametrize("width", (1920, 2560))
@pytest.mark.parametrize(
    "normal_fixture",
    (
        "enhancement_ce_confirm.png",
        "enhancement_ce_main_selected_not_ready.png",
        "enhancement_ce_recommend_dialog_auto_on.png",
    ),
)
def test_craft_essence_enhanced_material_warning_probe_is_strict(
    normal_fixture, width
):
    _load_craft_essence_enhancement_assets()
    warning = _ce_enhancement_fixture(
        "enhancement_ce_enhanced_material_warning.png"
    )
    normal = _ce_enhancement_fixture(normal_fixture)
    if width != warning.shape[1]:
        warning = cv2.resize(
            warning, (width, int(warning.shape[0] * width / warning.shape[1]))
        )
        normal = cv2.resize(
            normal, (width, int(normal.shape[0] * width / normal.shape[1]))
        )

    warning_result = mash_cv._find_element_by_name(
        warning,
        "CraftEssenceEnhancement",
        "dialog_enhancement_ce_enhanced_material_warning",
    )
    normal_result = mash_cv._find_element_by_name(
        normal,
        "CraftEssenceEnhancement",
        "dialog_enhancement_ce_enhanced_material_warning",
    )

    assert warning_result["found"] is True
    assert normal_result["found"] is False


@pytest.mark.parametrize("width", (1920, 2560))
@pytest.mark.parametrize(
    "normal_fixture",
    (
        "enhancement_ce_inventory_ascending.png",
        "enhancement_ce_inventory_strategy.png",
        "enhancement_ce_select_exp.png",
    ),
)
def test_craft_essence_lock_mode_probe_is_strict(width, normal_fixture):
    _load_craft_essence_enhancement_assets()
    active = _ce_enhancement_fixture("enhancement_ce_lock_mode.png")
    normal = _ce_enhancement_fixture(normal_fixture)
    if width != active.shape[1]:
        height = int(active.shape[0] * width / active.shape[1])
        active = cv2.resize(active, (width, height))
        normal = cv2.resize(normal, (width, height))

    active_result = mash_cv._find_element_by_name(
        active,
        "CraftEssenceEnhancement",
        "button_enhancement_ce_lock_mode_active",
    )
    normal_result = mash_cv._find_element_by_name(
        normal,
        "CraftEssenceEnhancement",
        "button_enhancement_ce_lock_mode_active",
    )

    assert active_result["found"] is True
    assert active_result["score"] >= 0.95
    assert normal_result["found"] is False
    assert active_result["score"] >= normal_result["score"] + 0.1


@pytest.mark.parametrize("width", (1920, 2560))
def test_craft_essence_success_result_is_not_ready(width):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_success.png")
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "button_enhancement_ready",
    )

    assert result["found"] is False


@pytest.mark.parametrize("width", (1920, 2560))
@pytest.mark.parametrize(
    ("fixture", "is_ready"),
    (
        ("enhancement_ce_main.png", False),
        ("enhancement_ce_main_selected_not_ready.png", False),
        ("enhancement_ce_recommend_executed_ready.png", True),
        ("enhancement_ce_after_enhancement_ready.png", True),
    ),
)
def test_craft_essence_enhancement_button_luma_separates_ready_state(
    fixture, is_ready, width
):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture(fixture)
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._read_region_luma(
        img,
        {"x": 0.8, "y": 0.87, "w": 0.19, "h": 0.12},
    )
    button = mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "button_enhancement_ready",
    )

    assert result["ok"] is True
    assert button["score"] >= 0.9
    if is_ready:
        assert result["meanLuma"] >= 145.0
    else:
        assert result["meanLuma"] <= 125.0


@pytest.mark.parametrize("width", (1920, 2560))
def test_craft_essence_success_result_has_no_enhancement_button_shape(width):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_success.png")
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    button = mash_cv._find_element_by_name(
        img,
        "CraftEssenceEnhancement",
        "button_enhancement_ready",
    )

    assert button["score"] < 0.9


def test_craft_essence_filter_toggle_scores_pin_target_states():
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_select_ce_filter.png")
    expected = {5: "off", 4: "off", 3: "off", 2: "on", 1: "on"}

    for rarity, target in expected.items():
        opposite = "off" if target == "on" else "on"
        target_result = mash_cv._find_element_by_name(
            img,
            "CraftEssenceEnhancement",
            f"rarity_{rarity}_filter_{target}",
        )
        opposite_result = mash_cv._find_element_by_name(
            img,
            "CraftEssenceEnhancement",
            f"rarity_{rarity}_filter_{opposite}",
        )
        assert target_result["score"] >= 0.9
        assert target_result["score"] >= opposite_result["score"] + 0.04


@pytest.mark.parametrize("width", (1920, 2560))
def test_craft_essence_filter_toggle_luma_separates_blue_and_white_states(width):
    img = _ce_enhancement_fixture("enhancement_ce_select_ce_filter.png")
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))
    expected = {5: False, 4: False, 3: False, 2: True, 1: True}
    regions = {
        5: {"x": 0.231, "y": 0.305, "w": 0.030, "h": 0.041},
        4: {"x": 0.380, "y": 0.305, "w": 0.030, "h": 0.041},
        3: {"x": 0.525, "y": 0.305, "w": 0.030, "h": 0.041},
        2: {"x": 0.675, "y": 0.305, "w": 0.030, "h": 0.041},
        1: {"x": 0.820, "y": 0.305, "w": 0.030, "h": 0.041},
    }

    for rarity, is_on in expected.items():
        result = mash_cv._read_region_luma(img, regions[rarity])
        assert result["ok"] is True
        if is_on:
            assert result["meanLuma"] >= 180.0
        else:
            assert result["meanLuma"] <= 145.0


@pytest.mark.parametrize("width", (1920, 2560))
def test_craft_essence_recommend_material_filters_use_expected_states(width):
    img = _ce_enhancement_fixture("enhancement_ce_recommend_dialog_auto_off.png")
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))
    expected = {
        "1-star": (True, {"x": 0.225, "y": 0.472, "w": 0.025, "h": 0.040}),
        "2-star": (True, {"x": 0.363, "y": 0.472, "w": 0.025, "h": 0.040}),
        "3-star": (False, {"x": 0.505, "y": 0.472, "w": 0.025, "h": 0.040}),
        "4-star": (False, {"x": 0.637, "y": 0.472, "w": 0.025, "h": 0.040}),
        "5-star": (False, {"x": 0.775, "y": 0.472, "w": 0.025, "h": 0.040}),
        "unenhanced": (True, {"x": 0.225, "y": 0.580, "w": 0.025, "h": 0.040}),
        "enhanced": (False, {"x": 0.363, "y": 0.580, "w": 0.025, "h": 0.040}),
    }

    for label, (is_on, region) in expected.items():
        result = mash_cv._read_region_luma(img, region)
        assert result["ok"] is True, label
        if is_on:
            assert result["meanLuma"] >= 180.0, (label, result)
        else:
            assert result["meanLuma"] <= 145.0, (label, result)


@pytest.mark.parametrize("width", (1920, 2560))
def test_craft_essence_recommend_auto_config_saturation_separates_states(width):
    region = {"x": 0.601, "y": 0.685, "w": 0.047, "h": 0.090}
    results = {}
    for state in ("off", "on"):
        img = _ce_enhancement_fixture(
            f"enhancement_ce_recommend_dialog_auto_{state}.png"
        )
        if width != img.shape[1]:
            img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))
        results[state] = mash_cv._read_region_luma(img, region)

    assert results["off"]["meanSaturation"] <= 70.0
    assert results["on"]["meanSaturation"] >= 110.0


@pytest.mark.parametrize("width", (1920, 2560))
@pytest.mark.parametrize(
    "fixture",
    ("enhancement_ce_main.png", "enhancement_ce_main_selected_not_ready.png"),
)
def test_craft_essence_main_without_materials_is_not_ready(width, fixture):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture(fixture)
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    results = {
        element: mash_cv._find_element_by_name(
            img, "CraftEssenceEnhancement", element
        )
        for element in (
            "icon_enhancement_result",
            "element_enhancement_ce_stripe",
            "element_enhancement_new",
            "button_enhancement_ready",
        )
    }

    assert results["icon_enhancement_result"]["found"] is True
    assert results["element_enhancement_ce_stripe"]["found"] is True
    assert results["element_enhancement_new"]["found"] is (
        fixture == "enhancement_ce_main.png"
    )
    assert results["button_enhancement_ready"]["found"] is False
