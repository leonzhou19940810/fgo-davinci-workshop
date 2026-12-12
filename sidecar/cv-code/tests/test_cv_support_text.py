"""CV regression tests: support text; exercised through the public facade."""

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
    _PROD_TEMPLATES_DIR,
    _REPO_ROOT,
    _TEST_SCREENSHOTS_DIR,
    _clear_state,
    _load_cn_support_templates,
)


def test_support_name_normalization_removes_ui_label_and_brackets():
    from mash_cv.cv import _best_fuzzy_name, _normalize_support_name_text

    assert _normalize_support_name_text("从者尼草【圣诞】") == "尼草圣诞"
    score, matched_name = _best_fuzzy_name("从者尼草【圣诞】", ["尼莫〔圣诞〕"])
    assert score >= 0.7
    assert matched_name == "尼莫〔圣诞〕"


def test_support_np_pairing_requires_distinct_lower_fragment():
    from mash_cv.cv import _support_np_can_pair_with_name

    name = {
        "region": {"x": 0.28, "y": 0.20, "w": 0.12, "h": 0.04},
        "yc": 0.22,
    }
    same_fragment_np = {
        "region": dict(name["region"]),
        "yc": 0.22,
    }
    upper_fragment_np = {
        "region": {"x": 0.42, "y": 0.17, "w": 0.12, "h": 0.04},
        "yc": 0.19,
    }
    lower_fragment_np = {
        "region": {"x": 0.42, "y": 0.26, "w": 0.12, "h": 0.04},
        "yc": 0.28,
    }

    assert _support_np_can_pair_with_name(name, same_fragment_np) is False
    assert _support_np_can_pair_with_name(name, upper_fragment_np) is False
    assert _support_np_can_pair_with_name(name, lower_fragment_np) is True


def test_support_detail_extracts_np_level_from_row_fragments():
    from mash_cv.cv import _support_extract_np_level

    row_region = {"x": 0.177, "y": 0.32, "w": 0.466, "h": 0.12}
    assert _support_extract_np_level([], row_region, "为你纺织的时光之轮等级5") == 5
    assert _support_extract_np_level([], row_region, "第七聖典・断罪死 Lv.5") == 5
    assert _support_extract_np_level([], row_region, "第七聖典・断罪死ＬＶ.4") == 4
    assert _support_extract_np_level([], row_region, "第七聖典・断罪死Ｌ5") == 5

    fragments = [
        {
            "text": "雷天日光・祸音星落火流锤 等级2",
            "region": {"x": 0.25, "y": 0.39, "w": 0.25, "h": 0.04},
        }
    ]

    assert _support_extract_np_level(fragments, row_region) == 2


def test_support_np_level_parser_rejects_non_level_digits():
    from mash_cv.cv import _support_parse_np_level_text

    assert _support_parse_np_level_text("第七聖典・断罪死") is None
    assert _support_parse_np_level_text("第七聖典・断罪死 Lv.10") is None
    assert _support_parse_np_level_text("サーヴァント Lv.120") is None


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("鎮第七聖典・断罪死Ly３", 3),
        ("覲　図叫え立てよ、我が憤怒Ｌy1Ａ", 1),
        ("すでに過ぎし人理の終ＬＶ,4", 4),
        ("絶技・八岐怒濤 L y, 5", 5),
        ("第七聖典・断罪死 Ly10", None),
        ("サーヴァント LV,120", None),
        ("サーヴァント Lv.100/100", None),
        ("第七聖典・断罪死 5", None),
        ("友情点 +25", None),
    ],
)
def test_support_np_level_parser_handles_observed_jp_ocr_errors(text, expected):
    from mash_cv.cv import _support_parse_np_level_text

    assert _support_parse_np_level_text(text) == expected


@pytest.mark.parametrize("size", [(2560, 1440), (1920, 1080)])
def test_support_np_levels_from_jp_screenshot_with_misread_lv(size):
    import mash_cv.cv as cv

    cv._load_templates(
        os.path.join(_REPO_ROOT, "src-tauri/resources/servers/shared/templates"),
        key_prefix="shared",
    )
    cv._load_templates(_PROD_TEMPLATES_DIR, append=True)
    img = cv2.imread(os.path.join(
        _TEST_SCREENSHOTS_DIR, "support_score_grand_jp_31_16_0_16.png"
    ))
    assert img is not None
    img = cv2.resize(img, size, interpolation=cv2.INTER_AREA)

    result = cv._find_supports(
        img,
        cv.SUPPORT_LIST_REGION,
        "",
        [],
        cv.SUPPORT_NAME_THRESHOLD,
        cv.SUPPORT_NP_THRESHOLD,
        cv.SUPPORT_ROW_PAIR_DY,
        True,
        match_any_servant=True,
    )

    assert len(result["supports"]) >= 2
    assert [row["npLevel"] for row in result["supports"][:2]] == [3, 5]


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("Lv.100/100", 100),
        ("Ｌｖ．９２／９２", 92),
        ("L. 90/90", 90),
        ("等级120/120", 120),
        ("Lv.120/120", 120),
        ("尊级120/120", 120),
        ("级120/120", 120),
        ("尊级１１９／１２０", 119),
        ("尊级120/120级", 120),
        ("120/120", 120),
        ("120", 120),
        (" 92 ", 92),
        ("121", None),
        ("121/121", None),
        ("2120/120", None),
        ("120/1200", None),
        ("0/120", None),
        ("友情点25", None),
        ("Lv.121/121", None),
    ],
)
def test_support_servant_level_parser_reads_current_level_and_caps_at_120(text, expected):
    from mash_cv.cv import _support_parse_servant_level_text

    assert _support_parse_servant_level_text(text) == expected


def test_support_detail_extracts_servant_level_above_portrait():
    from mash_cv.cv import _support_extract_servant_level

    image = cv2.imread(str(Path(__file__).parent / "test_data/screenshots/support_select.png"))
    assert image is not None
    assert _support_extract_servant_level(
        image,
        {"x": 0.177, "y": 0.3909722222, "w": 0.466, "h": 0.0833333333},
    ) == 100
    assert _support_extract_servant_level(
        image,
        {"x": 0.177, "y": 0.66875, "w": 0.466, "h": 0.0833333333},
    ) == 92


@pytest.mark.parametrize("size", [(2560, 1440), (1920, 1080)])
def test_support_servant_level_from_cn_grand_screenshot_with_misread_prefix(size):
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    image = cv2.imread(os.path.join(_TEST_SCREENSHOTS_DIR, "grand_support_bond.png"))
    assert image is not None
    image = cv2.resize(image, size, interpolation=cv2.INTER_AREA)

    result = cv._find_supports(
        image,
        cv.SUPPORT_LIST_REGION,
        "宫本伊织",
        [],
        cv.SUPPORT_NAME_THRESHOLD,
        cv.SUPPORT_NP_THRESHOLD,
        cv.SUPPORT_ROW_PAIR_DY,
        include_support_details=True,
    )

    assert len(result["supports"]) == 1
    assert result["supports"][0]["servantLevel"] == 120
    assert result["supports"][0].get("servantLevelHeaderHint") is None


def test_support_portrait_header_metric_detects_atk_and_hp_sort_orders():
    from mash_cv.support_rows import _support_portrait_header_metric

    assert _support_portrait_header_metric("攻击 16,853") == "atk"
    assert _support_portrait_header_metric("ATK 16853") == "atk"
    assert _support_portrait_header_metric("HP 15,240") == "hp"
    assert _support_portrait_header_metric("等级 120") is None
