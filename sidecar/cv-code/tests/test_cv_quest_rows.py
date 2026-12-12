"""CV regression tests: quest rows; exercised through the public facade."""

from mash_cv import screen_detection as _screen_detection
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
    _clear_state,
    _load_rank_up_quest_assets,
    _make_bgr_image,
    _rank_up_quest_fixture,
)


def _load_friend_request_assets():
    resources = Path(__file__).resolve().parents[3] / "src-tauri/resources/servers"
    mash_cv._load_templates(str(resources / "shared/templates"), key_prefix="shared")
    mash_cv._load_templates(str(resources / "cn/templates"), append=True)
    mash_cv._load_config(str(resources / "shared/cv.json"))
    mash_cv._load_config(str(resources / "cn/cv.json"), merge=True)


@pytest.mark.parametrize("size", ((2560, 1440), (1920, 1080), (1280, 720)))
def test_friend_limit_dialog_is_detected_over_the_friend_request_page(size):
    _load_friend_request_assets()
    from mash_cv import cv as cv_module
    fixture = Path(__file__).with_name("test_data") / "screenshots/battle_result_friend_limit_cn.png"
    image = cv2.imread(str(fixture))
    assert image is not None
    # Only the three relevant regions of the real capture are retained; player data is omitted.
    image = cv2.resize(image, size, interpolation=cv2.INTER_AREA)

    assert cv_module._detect_screen(image)["screen"] == "BattleResultFriendRequest"
    limit = cv_module._find_element_by_name(image, "BattleResultFriendRequest", "friend_limit_reached")
    close = cv_module._find_element_by_name(image, "BattleResultFriendRequest", "friend_limit_close")
    assert limit["found"]
    assert close["found"]
    assert close["x"] == pytest.approx(0.5, abs=0.01)
    assert close["y"] == pytest.approx(0.78, abs=0.01)


@pytest.mark.parametrize("filename", (
    "battle_result_friend_request.png",
    "battle_result_exp_level_up_cn.png",
    "battle_result_bond_level_up_cn_level_6.png",
))
def test_friend_limit_probe_does_not_match_other_result_pages(filename):
    _load_friend_request_assets()
    from mash_cv import cv as cv_module
    fixture = Path(__file__).with_name("test_data") / "screenshots" / filename
    image = cv2.imread(str(fixture))
    assert image is not None
    assert not cv_module._find_element_by_name(
        image, "BattleResultFriendRequest", "friend_limit_reached"
    )["found"]


def test_friend_limit_message_and_close_button_are_independent_probes():
    _load_friend_request_assets()
    from mash_cv import cv as cv_module
    fixture = Path(__file__).with_name("test_data") / "screenshots/battle_result_friend_limit_cn.png"
    image = cv2.imread(str(fixture))
    assert image is not None
    without_close = image.copy()
    without_close[777:908, 729:1191] = 0
    assert cv_module._find_element_by_name(
        without_close, "BattleResultFriendRequest", "friend_limit_reached"
    )["found"]
    assert not cv_module._find_element_by_name(
        without_close, "BattleResultFriendRequest", "friend_limit_close"
    )["found"]
    without_limit = image.copy()
    without_limit[464:551, 768:1152] = 0
    assert not cv_module._find_element_by_name(
        without_limit, "BattleResultFriendRequest", "friend_limit_reached"
    )["found"]
    assert cv_module._find_element_by_name(
        without_limit, "BattleResultFriendRequest", "friend_limit_close"
    )["found"]


@pytest.mark.parametrize("size", ((2560, 1440), (1920, 1080)))
def test_detect_rank_up_quest_page_at_supported_sizes(size):
    _load_rank_up_quest_assets()
    mash_cv._set_config(
        {
            "screens": {
                "RankUpQuest": {
                    "detect": {
                        "template": "rank-up-quest/text_rank_up_quest_page",
                        "region": {"x": 0.81, "y": 0.0, "w": 0.19, "h": 0.09},
                        "threshold": 0.8,
                    }
                }
            }
        }
    )
    image = _rank_up_quest_fixture("bright-cn.png")
    if (image.shape[1], image.shape[0]) != size:
        image = cv2.resize(image, size, interpolation=cv2.INTER_AREA)

    result = mash_cv._detect_screen(image)

    assert result["screen"] == "RankUpQuest"
    assert result["score"] >= 0.8


@pytest.mark.parametrize("filename", (
    "bright-cn.png", "dark-cn.png", "shifted-after-run-cn.png",
))
@pytest.mark.parametrize("size", ((2560, 1440), (1920, 1080)))
def test_cn_unscoped_detection_recognizes_rank_up_quest_with_bundled_config(filename, size):
    """The capture command classifies against all merged production screens."""
    resources = Path(__file__).resolve().parents[3] / "src-tauri/resources/servers"
    mash_cv._load_templates(str(resources / "shared/templates"), key_prefix="shared")
    mash_cv._load_templates(str(resources / "cn/templates"), append=True)
    mash_cv._load_config(str(resources / "shared/cv.json"))
    mash_cv._load_config(str(resources / "cn/cv.json"), merge=True)
    image = _rank_up_quest_fixture(filename)
    if (image.shape[1], image.shape[0]) != size:
        image = cv2.resize(image, size, interpolation=cv2.INTER_AREA)

    result = mash_cv._detect_screen(image)

    assert result["screen"] == "RankUpQuest"
    assert result["score"] >= 0.8


@pytest.mark.parametrize("size", ((2560, 1440), (1920, 1080)))
def test_find_rank_up_quest_rows_detects_bright_rows_at_supported_sizes(size):
    from mash_cv import cv as cv_module

    _load_rank_up_quest_assets()
    image = _rank_up_quest_fixture("bright-cn.png")
    if (image.shape[1], image.shape[0]) != size:
        image = cv2.resize(image, size, interpolation=cv2.INTER_AREA)

    result = cv_module._find_rank_up_quest_rows(image)

    assert len(result["rows"]) == 3
    assert all(row["rankUpAnchor"] is not None for row in result["rows"])
    assert all(row["actionable"] for row in result["rows"])
    assert [row["region"]["y"] for row in result["rows"]] == sorted(
        row["region"]["y"] for row in result["rows"]
    )


@pytest.mark.parametrize("size", ((2560, 1440), (1920, 1080)))
def test_find_rank_up_quest_rows_keeps_dark_rows_but_disables_them(size):
    from mash_cv import cv as cv_module

    _load_rank_up_quest_assets()
    image = _rank_up_quest_fixture("dark-cn.png")
    if (image.shape[1], image.shape[0]) != size:
        image = cv2.resize(image, size, interpolation=cv2.INTER_AREA)

    result = cv_module._find_rank_up_quest_rows(image)

    assert len(result["rows"]) == 3
    assert all(not row["actionable"] for row in result["rows"])
    assert all(row["meanLuma"] < 92 for row in result["rows"])


@pytest.mark.parametrize("width_scales", [(1.0,), (0.8, 1.0, 1.2)])
@pytest.mark.parametrize("alignment,expected_x", [(None, 0.55), ("center", 0.55), ("left", 0.62)])
def test_rank_up_anchor_pair_alignment_is_independent_of_width_scales(
    monkeypatch, width_scales, alignment, expected_x,
):
    from mash_cv import cv as cv_module

    row_config = {"anchorWidthScales": width_scales}
    if alignment is not None:
        row_config["anchorPairAlignment"] = alignment
    mash_cv._set_config({"screens": {"RankUpQuest": {"rowDetection": row_config}}})
    image = _make_bgr_image(2560, 1440, bgr=(160, 160, 160))
    # One title shares the cost label's left edge; the other shares its center.
    rank_anchors = [
        {"x": 0.62, "y": 0.30, "w": 0.18, "h": 0.04, "score": 0.9},
        {"x": 0.55, "y": 0.30, "w": 0.18, "h": 0.04, "score": 0.9},
    ]
    cost_anchors = [
        {"x": 0.62, "y": 0.368, "w": 0.04, "h": 0.03, "score": 0.9},
    ]

    def fake_matches(_image, key, _region, _threshold, **_options):
        return rank_anchors if key == cv_module.RANK_UP_QUEST_ROW_TEMPLATE else cost_anchors

    monkeypatch.setattr(_screen_detection, "_find_all_template_matches", fake_matches)
    rows = cv_module._find_rank_up_quest_rows(image)["rows"]

    assert len(rows) == 1
    assert rows[0]["actionable"] is True
    assert rows[0]["rankUpAnchor"]["x"] == pytest.approx(expected_x)


def test_find_rank_up_quest_rows_does_not_pair_anchors_from_other_rows(monkeypatch):
    from mash_cv import cv as cv_module

    image = _make_bgr_image(2560, 1440, bgr=(160, 160, 160))
    rank_anchors = [
        {"x": 0.62, "y": 0.20, "w": 0.06, "h": 0.04, "score": 0.9},
    ]
    cost_anchors = [
        {"x": 0.62, "y": 0.40, "w": 0.04, "h": 0.03, "score": 0.9},
    ]

    def fake_matches(_image, key, _region, _threshold, **_options):
        if key == cv_module.RANK_UP_QUEST_ROW_TEMPLATE:
            return rank_anchors
        return cost_anchors

    monkeypatch.setattr(_screen_detection, "_find_all_template_matches", fake_matches)
    result = cv_module._find_rank_up_quest_rows(image)

    assert len(result["rows"]) == 1
    assert result["rows"][0]["rankUpAnchor"] is None
    assert result["rows"][0]["actionable"] is False


def test_find_rank_up_quest_rows_drops_top_and_bottom_clipped_rows(monkeypatch):
    from mash_cv import cv as cv_module

    image = _make_bgr_image(2560, 1440, bgr=(160, 160, 160))
    cost_anchors = [
        {"x": 0.62, "y": 0.15, "w": 0.04, "h": 0.03, "score": 0.9},
        {"x": 0.62, "y": 0.40, "w": 0.04, "h": 0.03, "score": 0.9},
        {"x": 0.62, "y": 0.90, "w": 0.04, "h": 0.03, "score": 0.9},
    ]

    def fake_matches(_image, key, _region, _threshold, **_options):
        return [] if key == cv_module.RANK_UP_QUEST_ROW_TEMPLATE else cost_anchors

    monkeypatch.setattr(_screen_detection, "_find_all_template_matches", fake_matches)
    result = cv_module._find_rank_up_quest_rows(image)

    assert len(result["rows"]) == 1
    assert result["rows"][0]["region"]["y"] == pytest.approx(0.316)


@pytest.mark.parametrize("size", ((2560, 1440), (1920, 1080)))
def test_rank_up_quest_signature_tracks_selected_row_after_list_shift(size, tmp_path):
    from mash_cv import cv as cv_module

    _load_rank_up_quest_assets()
    test_data_dir = Path(__file__).with_name("test_data")
    reference_path = (
        test_data_dir / "screenshots" / "rank-up-quest" / "bright-cn.png"
    )
    shifted_path = (
        test_data_dir
        / "screenshots"
        / "rank-up-quest"
        / "shifted-after-run-cn.png"
    )
    reference = _rank_up_quest_fixture("bright-cn.png")
    shifted = _rank_up_quest_fixture("shifted-after-run-cn.png")
    if (shifted.shape[1], shifted.shape[0]) != size:
        shifted = cv2.resize(shifted, size, interpolation=cv2.INTER_AREA)
        current_path = tmp_path / "shifted.png"
        cv2.imwrite(str(current_path), shifted)
    else:
        current_path = shifted_path

    reference_rows = cv_module._find_rank_up_quest_rows(reference)["rows"]
    current_rows = cv_module._find_rank_up_quest_rows(shifted)["rows"]
    assert len(reference_rows) == 3
    assert len(current_rows) == 3

    # The task selected in the second row moves to the third visible row after
    # one quest. Match its portrait, name, and class icon instead of reusing Y.
    selected = reference_rows[1]
    weights = (0.45, 0.40, 0.15)
    scores = []
    for row in current_rows:
        score = 0.0
        for region, template_crop, weight in zip(
            row["signatureRegions"], selected["signatureRegions"], weights
        ):
            match = cv_module._handle_find_region_command(
                {
                    "imagePath": str(current_path),
                    "templatePath": str(reference_path),
                    "region": region,
                    "templateCrop": template_crop,
                    # Resize the full reference frame before cropping the
                    # selected row's signature block.
                    "templateSize": {"w": size[0], "h": size[1]},
                    "threshold": 0.0,
                }
            )
            score += float(match["score"]) * weight
        scores.append(score)

    assert int(np.argmax(scores)) == 2
    assert scores[2] >= 0.70
    assert max(scores[:2]) < 0.70
