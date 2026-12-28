"""CV regression tests: support skills; exercised through the public facade."""

from mash_cv import runtime
from mash_cv import support_scores as _support_scores
from mash_cv import support_skills as _support_skills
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
    _SUPPORT_FIXTURES_DIR,
    _clear_state,
    _load_cn_support_templates,
)


def test_support_skill_details_distinguish_owned_and_append_panels(monkeypatch):
    import mash_cv.cv as cv

    img = np.zeros((1440, 2560, 3), dtype=np.uint8)
    row_region = {"x": 0.177, "y": 0.32, "w": 0.466, "h": 0.12}

    owned_slots = [
        {"x": 0.648, "y": 0.75, "w": 0.027, "h": 0.049},
        {"x": 0.683, "y": 0.75, "w": 0.027, "h": 0.049},
        {"x": 0.718, "y": 0.75, "w": 0.027, "h": 0.049},
    ]
    append_slots = [
        {"x": 0.648, "y": 0.75, "w": 0.027, "h": 0.049},
        {"x": 0.678, "y": 0.75, "w": 0.027, "h": 0.049},
        {"x": 0.707, "y": 0.75, "w": 0.027, "h": 0.049},
        {"x": 0.736, "y": 0.75, "w": 0.027, "h": 0.049},
        {"x": 0.766, "y": 0.75, "w": 0.027, "h": 0.049},
    ]

    def fake_read(_img, region):
        level = [10, 10, 9, None, None][
            min(range(5), key=lambda i: abs(region["x"] - append_slots[i]["x"]))
        ]
        return {"level": level, "score": 1.0, "source": "test", "region": region}

    monkeypatch.setattr(_support_scores, "_support_find_skill_slots", lambda _img, _row: owned_slots)
    monkeypatch.setattr(_support_skills, "_support_read_skill_level_info", fake_read)
    panel, skill_levels, append_levels = cv._support_extract_skill_details(img, row_region)
    assert panel == "owned"
    assert skill_levels == [10, 10, 9]
    assert append_levels == []

    monkeypatch.setattr(_support_scores, "_support_find_skill_slots", lambda _img, _row: append_slots)
    panel, skill_levels, append_levels = cv._support_extract_skill_details(img, row_region)
    assert panel == "append"
    assert skill_levels == []
    assert append_levels == [10, 10, 9, None, None]


def test_support_skill_details_from_habetrot_screenshot(monkeypatch):
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()

    try:
        img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "error_2_no_skill.png"))
        assert img is not None
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "哈贝特洛特",
            ["为你纺织的时光之轮"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        owned = result["supports"][0]
        assert owned["npLevel"] == 5
        assert owned["skillPanel"] == "owned"
        assert owned["skillLevels"] == [1, 10, 1]

        scaled = cv2.resize(img, (1920, 1080), interpolation=cv2.INTER_AREA)
        result = cv._find_supports(
            scaled,
            cv.SUPPORT_LIST_REGION,
            "哈贝特洛特",
            ["为你纺织的时光之轮"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert result["supports"][0]["skillLevels"] == [1, 10, 1]

        row_region = result["supports"][0]["rowRegion"]
        get_ocr = runtime._get_ocr
        monkeypatch.setattr(runtime, "_get_ocr", lambda: None)
        panel, skill_levels, append_levels = cv._support_extract_skill_details(scaled, row_region)
        monkeypatch.setattr(runtime, "_get_ocr", get_ocr)
        assert panel == "owned"
        assert skill_levels == [1, 10, 1]
        assert append_levels == []
    finally:
        cv._set_server("JP")


def test_support_skill_details_use_dedicated_digit_templates_for_non_ten_levels():
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "debug_2-10-1.png"))
    assert img is not None

    try:
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "哈贝特洛特",
            ["为你纺织的时光之轮"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert row["skillPanel"] == "owned"
        assert row["skillLevels"] == [2, 10, 5]
        assert row["appendSkillLevels"] == []
        assert row["skillLevelDiagnostics"][0]["source"] == "support_template"
        assert row["skillLevelDiagnostics"][1]["source"] == "support_template10"
        assert row["skillLevelDiagnostics"][2]["source"] == "support_template"
    finally:
        cv._set_server("JP")


def test_support_skill_details_do_not_treat_six_as_ten():
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "debug_3.png"))
    assert img is not None

    try:
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "哈贝特洛特",
            ["为你纺织的时光之轮"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert row["skillPanel"] == "owned"
        assert row["skillLevels"] == [6, 10, 6]
        assert row["appendSkillLevels"] == []
    finally:
        cv._set_server("JP")


def test_support_skill_details_read_wide_slot_ten():
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "error_6_10_1.png"))
    assert img is not None

    try:
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "莱妮丝",
            ["混元一阵"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert row["skillPanel"] == "owned"
        assert row["skillLevels"] == [6, 10, 10]
    finally:
        cv._set_server("JP")


def test_support_skill_details_use_full_row_for_name_only_fallback():
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "error_10_10_1.png"))
    assert img is not None

    try:
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "伊什塔尔",
            ["山脉震撼明星之薪"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert result["diagnostics"]["nameOnlyFallback"] is True
        assert row["skillPanel"] == "owned"
        assert row["skillLevels"] == [10, 10, 10]
    finally:
        cv._set_server("JP")


def test_support_skill_details_classifies_short_owned_panel():
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "error_2_no_skill.png"))
    assert img is not None

    try:
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "哈贝特洛特",
            ["为你纺织的时光之轮"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert row["skillPanel"] == "owned"
        assert row["skillLevels"] == [1, 10, 1]
    finally:
        cv._set_server("JP")


def test_support_skill_details_owned_three_skills_from_score_anchor():
    """Pins the new score-anchor pipeline against the debug_1 fixture.

    The previous fixed-x icon detector misidentified the small NP-grade
    triangle next to each icon as a fourth icon, so this servant came
    back with garbage skill levels. The score-anchor approach derives
    the three icon centres from the badge to its right via
    SUPPORT_SCORE_TO_SKILL_OFFSETS_OWNED, which makes the [5, 10, 4]
    read deterministic regardless of NP-grade arrows.
    """
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "debug_1_skill_5_10_4.png"))
    assert img is not None

    try:
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "伊斯坎达尔",
            ["王之军势"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert row["skillPanel"] == "owned"
        assert row["skillLevels"] == [5, 10, 4]
        assert row["appendSkillLevels"] == []
    finally:
        cv._set_server("JP")


def test_support_skill_details_append_five_skills_from_score_anchor():
    """Pins the append-panel branch against the debug_2 fixture.

    Iori's append row shows five icons of [1, 10, 10, 10, 10]. The
    score-anchor pipeline must (a) classify the row as `append` and
    (b) lay out five slots using the denser 0.029-pitch
    SUPPORT_SCORE_TO_SKILL_OFFSETS_APPEND offsets so the leftmost icon
    isn't read as the rarity card to its left.
    """
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "debug_2_append_5_skill.png"))
    assert img is not None

    try:
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "宫本伊织",
            ["秘剑·比翼闪耀"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert row["skillPanel"] == "append"
        assert row["skillLevels"] == []
        assert row["appendSkillLevels"] == [1, 10, 10, 10, 10]
    finally:
        cv._set_server("JP")


def test_support_skill_details_reads_merged_ten_contours_without_ocr(monkeypatch):
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()

    try:
        img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "error_10_10_1.png"))
        assert img is not None
        result = cv._find_supports(
            img,
            cv.SUPPORT_LIST_REGION,
            "伊什塔尔",
            ["山脉震撼明星之薪"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            True,
        )
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert row["skillPanel"] == "owned"
        assert row["skillLevels"] == [10, 10, 10]
        assert row["appendSkillLevels"] == []

        get_ocr = runtime._get_ocr
        monkeypatch.setattr(runtime, "_get_ocr", lambda: None)
        panel, skill_levels, append_levels = cv._support_extract_skill_details(
            img, row["rowRegion"]
        )
        monkeypatch.setattr(runtime, "_get_ocr", get_ocr)
        assert panel == "owned"
        assert skill_levels == [10, 10, 10]
        assert append_levels == []

    finally:
        cv._set_server("JP")
