"""CV regression tests: support anchors; exercised through the public facade."""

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
    _PROD_CN_TEMPLATES_DIR,
    _PROD_TEMPLATES_DIR,
    _SUPPORT_FIXTURES_DIR,
    _TEST_SCREENSHOTS_DIR,
    _clear_state,
    _load_cn_support_templates,
)


def test_support_find_score_anchors_locates_one_per_visible_row():
    """Anchor-helper smoke test: every fixture has either two or three
    visible support rows and the helper must surface a badge anchor for
    each, sitting inside the score strip with a roughly square bbox.
    """
    import mash_cv.cv as cv

    cases = [
        ("debug_1_skill_5_10_4.png", 2),
        ("debug_2_append_5_skill.png", 2),
        ("debug_2-10-1.png", 2),
        ("debug_3.png", 2),
        ("error_10_10_1.png", 2),
        ("error_2_no_skill.png", 2),
    ]
    for fixture, min_anchors in cases:
        img = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, fixture))
        assert img is not None, fixture
        anchors = cv._support_find_score_anchors(img)
        assert len(anchors) >= min_anchors, (fixture, anchors)
        for anchor in anchors:
            cx = anchor["x"] + anchor["w"] / 2.0
            strip = cv.SUPPORT_SCORE_STRIP_REGION
            assert strip["x"] <= cx <= strip["x"] + strip["w"], (fixture, anchor)
            assert cv.SUPPORT_SCORE_BBOX_MIN_W <= anchor["w"] <= cv.SUPPORT_SCORE_BBOX_MAX_W
            assert cv.SUPPORT_SCORE_BBOX_MIN_H <= anchor["h"] <= cv.SUPPORT_SCORE_BBOX_MAX_H
            aspect = anchor["w"] / anchor["h"]
            assert (
                cv.SUPPORT_SCORE_BBOX_MIN_ASPECT
                <= aspect
                <= cv.SUPPORT_SCORE_BBOX_MAX_ASPECT
            )


def test_support_score_text_parser_handles_ordinary_and_grand_values():
    import mash_cv.cv as cv

    assert cv._support_parse_score_text("+40") == (40, None)
    assert cv._support_parse_score_text("+14/+16") == (14, 16)
    assert cv._support_parse_score_text("１４＋１６") == (14, 16)
    assert cv._support_parse_score_text("+63/+16") == (None, None)
    assert cv._support_parse_score_text("+62/+17") == (62, None)


def test_support_score_right_segment_takes_last_number():
    import mash_cv.cv as cv

    # The overlapping right crop can retain the tail of the ordinary score;
    # for ``3/+16`` the Grand value is the final number, not the first one.
    assert (
        cv._support_parse_score_segment(
            "3/+16", cv.SUPPORT_GRAND_STAR_MAP_SCORE_MAX, take_last=True
        )
        == 16
    )


@pytest.mark.parametrize(
    ("fixture", "expected"),
    [
        ("support_score_cn_40_62.png", [(40, None), (62, None)]),
        ("support_score_cn_62_1.png", [(62, None), (1, None)]),
    ],
)
def test_support_scores_read_concrete_cn_values(fixture, expected):
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    try:
        img = cv2.imread(os.path.join(_TEST_SCREENSHOTS_DIR, fixture))
        assert img is not None, fixture
        anchors = cv._support_find_confirm_button_anchors(img)
        scores = [
            (
                info["starMapScore"],
                info["grandStarMapScore"],
            )
            for info in (
                cv._support_read_score_info(img, anchor) for anchor in anchors
            )
            if info["starMapScore"] is not None
        ]
        assert scores[:2] == expected
    finally:
        cv._set_server("JP")


@pytest.mark.parametrize(
    ("fixture", "expected"),
    [
        ("support_score_grand_jp_14_16_62_16.png", [(14, 16), (62, 16)]),
        ("support_score_grand_jp_31_16_0_16.png", [(31, 16), (0, 16)]),
        ("support_score_grand_jp_9_15_5_8.png", [(9, 15), (5, 8)]),
    ],
)
def test_support_scores_read_both_grand_values_at_native_and_1080p(
    fixture, expected
):
    import mash_cv.cv as cv

    cv._set_server("JP")
    cv._load_templates(_PROD_TEMPLATES_DIR)
    img = cv2.imread(os.path.join(_TEST_SCREENSHOTS_DIR, fixture))
    assert img is not None, fixture

    for frame in (
        img,
        cv2.resize(img, (1920, 1080), interpolation=cv2.INTER_AREA),
    ):
        anchors = cv._support_find_confirm_button_anchors(frame)
        scores = [
            (
                info["starMapScore"],
                info["grandStarMapScore"],
            )
            for info in (
                cv._support_read_score_info(frame, anchor) for anchor in anchors
            )
            if info["starMapScore"] is not None
        ]
        assert scores[:2] == expected


def test_support_find_confirm_button_anchors_prefers_cn_template():
    import mash_cv.cv as cv

    _load_cn_support_templates()
    tmpl = cv._get_template(cv.SUPPORT_CONFIRM_BUTTON_TEMPLATE)
    assert tmpl is not None

    img = np.full((1440, 2560, 3), 96, dtype=np.uint8)
    for x, y in [(2178, 666), (2178, 1066)]:
        h, w = tmpl.shape[:2]
        img[y : y + h, x : x + w] = cv2.cvtColor(tmpl, cv2.COLOR_GRAY2BGR)

    anchors = cv._support_find_confirm_button_anchors(img)
    assert len(anchors) == 2
    assert all(anchor["source"] == "buttonTemplate" for anchor in anchors)
    assert anchors[0]["score"] >= cv.SUPPORT_CONFIRM_BUTTON_TEMPLATE_THRESHOLD
    assert anchors[0]["x"] == pytest.approx(2178 / 2560)
    assert anchors[0]["y"] == pytest.approx(666 / 1440)


def test_grand_badge_scores_empty_when_no_anchors():
    """No confirm-button anchors → nothing to probe → empty list, and
    the aggregator must downgrade that to ``False`` so the runner
    records a "section exhausted" miss for this poll."""
    import mash_cv.cv as cv

    _load_cn_support_templates()
    img = np.full((1440, 2560, 3), 96, dtype=np.uint8)
    scores = cv._support_grand_badge_scores_per_anchor(img, [])
    assert scores == []
    assert cv._support_grand_section_visible_from_scores(scores) is False


@pytest.mark.skipif(
    not os.path.isdir(_PROD_CN_TEMPLATES_DIR),
    reason="CN production templates dir not available",
)
def test_grand_badge_scores_hit_on_real_grand_support_capture():
    """End-to-end: with the CN templates loaded and a real Grand
    support-select capture, at least one per-anchor score must clear
    the threshold. The fixture has three Grand rows (top one
    partial), so every detected button anchor should score high
    enough to flip its row to a hit."""
    import mash_cv.cv as cv

    fixture = os.path.join(_TEST_SCREENSHOTS_DIR, "grand_support_bond.png")
    if not os.path.isfile(fixture):
        pytest.skip("grand_support_bond.png fixture not available")

    _load_cn_support_templates()
    img = cv2.imread(fixture, cv2.IMREAD_COLOR)
    anchors = cv._support_find_confirm_button_anchors(img)
    assert len(anchors) >= 2, anchors
    scores = cv._support_grand_badge_scores_per_anchor(img, anchors)
    assert scores is not None and len(scores) == len(anchors)
    hits = [
        s is not None and s >= cv.SUPPORT_GRAND_BADGE_MATCH_THRESHOLD
        for s in scores
    ]
    assert all(hits), scores
    assert cv._support_grand_section_visible_from_scores(scores) is True


@pytest.mark.skipif(
    not os.path.isdir(_PROD_CN_TEMPLATES_DIR),
    reason="CN production templates dir not available",
)
def test_grand_badge_scores_hit_on_1920x1080_downscale():
    """Scale the reference icon to the 1920×1080 frame before matching."""
    import mash_cv.cv as cv

    fixture = os.path.join(_TEST_SCREENSHOTS_DIR, "grand_support_bond.png")
    if not os.path.isfile(fixture):
        pytest.skip("grand_support_bond.png fixture not available")

    _load_cn_support_templates()
    src = cv2.imread(fixture, cv2.IMREAD_COLOR)
    downscaled = cv2.resize(src, (1920, 1080), interpolation=cv2.INTER_AREA)
    anchors = cv._support_find_confirm_button_anchors(downscaled)
    assert len(anchors) >= 2, anchors
    scores = cv._support_grand_badge_scores_per_anchor(downscaled, anchors)
    assert scores is not None and len(scores) == len(anchors)
    assert cv._support_grand_section_visible_from_scores(scores) is True


@pytest.mark.skipif(
    not os.path.isdir(_PROD_CN_TEMPLATES_DIR),
    reason="CN production templates dir not available",
)
def test_grand_badge_scores_miss_on_ordinary_support_capture():
    """And the negative case: a regular non-Grand support-select page
    must NOT clear the per-anchor threshold. Every per-anchor score
    on this fixture sits well under 0.80; the aggregator must report
    ``False`` so the operator's overlay shows ✗ on every row."""
    import mash_cv.cv as cv

    fixture = os.path.join(_TEST_SCREENSHOTS_DIR, "support_select.png")
    if not os.path.isfile(fixture):
        pytest.skip("support_select.png fixture not available")

    _load_cn_support_templates()
    img = cv2.imread(fixture, cv2.IMREAD_COLOR)
    anchors = cv._support_find_confirm_button_anchors(img)
    scores = cv._support_grand_badge_scores_per_anchor(img, anchors)
    assert scores is not None
    for s in scores:
        if s is not None:
            assert s < cv.SUPPORT_GRAND_BADGE_MATCH_THRESHOLD, scores
    assert cv._support_grand_section_visible_from_scores(scores) is False
