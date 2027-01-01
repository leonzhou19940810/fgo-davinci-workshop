"""The selected class tab, read from strips recorded in the CN game on 2027-01-01."""

from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv.support_class_tab import TABS, read_support_class_tab

SHOTS = Path(__file__).parent / "test_data" / "screenshots"
TOP, HEIGHT = 92, 72  # of a 720p page


def page(tab: int, width: int = 1280) -> np.ndarray:
    strips = cv2.imread(str(SHOTS / "support_class_tabs_cn.png"))
    full = np.zeros((720, 1280, 3), np.uint8)
    full[TOP : TOP + HEIGHT] = strips[tab * HEIGHT : (tab + 1) * HEIGHT]
    return cv2.resize(full, (width, width * 9 // 16), interpolation=cv2.INTER_CUBIC)


@pytest.mark.parametrize("width", [1280, 1600, 1920, 2560])
@pytest.mark.parametrize("tab", range(len(TABS)))
def test_every_selected_tab_is_named(tab, width):
    _, packed = cv2.imencode(".jpg", page(tab, width), [cv2.IMWRITE_JPEG_QUALITY, 70])
    assert read_support_class_tab(cv2.imdecode(packed, 1))["tab"] == TABS[tab]


@pytest.mark.parametrize(
    ("shot", "tab"),
    [
        ("support_select.png", "caster"),
        ("support_score_cn_40_62.png", "berserker"),
        ("support_score_cn_62_1.png", "berserker"),
        ("support_extra_class_filter_closed_cn.png", "extra"),
        ("support_score_grand_jp_14_16_62_16.png", "extra"),
        ("grand_support_bond.png", "saber"),
        # A dialog darkens the strip, and other pages have none.
        ("support_extra_class_filter_cn.png", None),
        ("battle_command_cn_sleep.png", None),
        ("battle_result_loot.png", None),
        ("battle_np_gauge_cn_100_obscured_90.png", None),
    ],
)
def test_older_captures(shot, tab):
    assert read_support_class_tab(cv2.imread(str(SHOTS / shot)))["tab"] == tab


def test_a_dimmed_or_empty_strip_names_nothing():
    assert read_support_class_tab((page(6) * 0.5).astype(np.uint8))["tab"] is None
    assert read_support_class_tab(np.zeros((720, 1280, 3), np.uint8))["tab"] is None
