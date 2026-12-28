"""Read live storm-pod stock without allowing angle classification to swap 9/6."""

import copy
import json
from pathlib import Path
import subprocess
import sys

import cv2
import numpy as np
import pytest

from mash_cv import cv, storm_stock, runtime
from mash_cv.host.io import read_image

DATA = Path(__file__).parent / "test_data"


def team_frame():
    frame = np.zeros((1080, 1920, 3), np.uint8)
    crop = read_image(str(DATA / "storm_stock/team-full-9-control.png"))
    frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop
    return frame


def repeat_frame(name="teapot/repeat-controls.png"):
    frame = np.zeros((1080, 1920, 3), np.uint8)
    frame[590:800, 590:1300] = read_image(str(DATA / name))
    return frame


@pytest.fixture(scope="module", autouse=True)
def cn_ocr():
    prior = runtime._current_server
    cv._set_server("CN")
    yield
    cv._release_ocr("storm-stock-test-complete")
    cv._set_server(prior)


def read(frame, repeat=False):
    return storm_stock.read_storm_stock(
        frame, repeat, cv._ocr_region, cv._get_ocr().text_recognizer
    )["owned"]


@pytest.mark.parametrize("width", [1280, 1920, 2560])
@pytest.mark.parametrize("repeat,owned", [(False, 9), (True, 6)])
def test_actual_controls_distinguish_six_from_nine_at_three_widths(width, repeat, owned):
    frame = repeat_frame() if repeat else team_frame()
    assert read(cv2.resize(frame, (width, width*9//16)), repeat) == owned


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_actual_repeat_two_of_nine_reads_with_upright_margin_at_three_widths(width):
    frame = repeat_frame("storm_stock/repeat-2-controls.png")
    assert read(cv2.resize(frame, (width, width*9//16)), True) == 2


@pytest.mark.parametrize("width,expected", [(1280, None), (1920, 0), (2560, 0)])
def test_actual_zero_stock_and_unreadable_dimmed_downscale(width, expected):
    # This pre-existing screenshot has a dimmed control behind an overlay.
    # At 1280 the denominator is ambiguous (0/19); never infer zero from it.
    frame = read_image(str(DATA / "screenshots/team_confirm_cn_olga.png"))
    assert read(cv2.resize(frame, (width, width*9//16))) == expected


def test_missing_control_and_blank_stock_do_not_become_zero():
    assert read(np.zeros((1080, 1920, 3), np.uint8)) is None
    frame = team_frame()
    frame[1012:1060, 1218:1290] = 0
    assert read(frame) is None


def test_repeated_page_never_reads_adjacent_teapot_as_storm_stock():
    frame = repeat_frame()
    # Keep the adjacent teapot's real stock (108), but remove storm stock.
    frame[711:762, 741:800] = 0
    assert read(frame, True) is None


def test_actual_upside_down_nine_ratio_is_invalid_six_over_six():
    frame = team_frame()
    # Synthetic negative: rotate only real 9/9 pixels, never the control.
    frame[1014:1057, 1222:1285] = cv2.rotate(
        frame[1014:1057, 1222:1285], cv2.ROTATE_180
    )
    assert read(frame) is None


def detected_ratio(text="6/6", confidence=.99):
    # Synthetic detector output reproduces the original wrong orientation.
    return {"text": text, "ocrConfidence": confidence,
            "region": {"x": .64, "y": .94, "w": .027, "h": .033}}


def synthetic_read(monkeypatch, readings, fragments=None):
    monkeypatch.setattr(storm_stock, "read_quest_items", lambda _frame, _repeat: {
        "stormPod": {"state": "on", "point": {"x": .69, "y": .94}}
    })
    fragments = [detected_ratio()] if fragments is None else fragments
    return storm_stock.read_storm_stock(
        team_frame(), False,
        lambda *_args, **_kwargs: {"fragments": fragments},
        lambda crops: (readings, 0),
    )["owned"]


@pytest.mark.parametrize("owned", [0, 1, 5, 6, 9])
def test_synthetic_agreed_original_orientation_preserves_number(monkeypatch, owned):
    assert synthetic_read(monkeypatch, [(f"{owned}/9", .99)]*2) == owned


@pytest.mark.parametrize("readings", [
    [("6/6", .99)]*2, [("0/8", .99)]*2, [("10/9", .99)]*2,
    [("0/19", .99)]*2, [("O/9", .99)]*2, [("108", .99)]*2,
    [("0/9", .91), ("0/9", .99)], [("0/9", .99), ("9/9", .99)],
    [("9/9", .99)], [], [("", .99)]*2,
])
def test_synthetic_bad_denominator_ambiguity_low_confidence_and_conflict_fail_closed(
    monkeypatch, readings
):
    assert synthetic_read(monkeypatch, readings) is None


@pytest.mark.parametrize("fragments", [
    [], [detected_ratio(confidence=.84)], [detected_ratio("108")],
    [detected_ratio("6/6"), detected_ratio("0/9")],
])
def test_absent_low_confidence_duplicate_or_non_ratio_detector_is_not_trusted(
    monkeypatch, fragments
):
    assert synthetic_read(monkeypatch, [("0/9", .99)]*2, fragments) is None


def test_synthetic_padded_retry_rejects_digit_disagreement(monkeypatch):
    monkeypatch.setattr(storm_stock, "read_quest_items", lambda _frame, _repeat: {
        "stormPod": {"state": "on", "point": {"x": .69, "y": .94}}
    })
    calls = iter([
        ([("2/9", .90), ("2/9", .91)], 0),
        ([("3/9", .98), ("3/9", .98)], 0),
    ])
    assert storm_stock.read_storm_stock(
        team_frame(), False,
        lambda *_args, **_kwargs: {"fragments": [detected_ratio("2/9")]},
        lambda _crops: next(calls),
    )["owned"] is None


def test_invalid_detector_bounds_are_not_cropped(monkeypatch):
    fragment = copy.deepcopy(detected_ratio())
    fragment["region"]["x"] = 1.01
    assert synthetic_read(monkeypatch, [("0/9", .99)]*2, [fragment]) is None


def test_repl_uses_original_orientation_reader_for_team_and_repeat(tmp_path):
    team, repeat = tmp_path / "team.png", tmp_path / "repeat.png"
    cv2.imwrite(str(team), team_frame())
    cv2.imwrite(str(repeat), repeat_frame())
    commands = [
        {"cmd": "set_server", "id": 1, "server": "CN"},
        {"cmd": "read_storm_stock", "id": 2, "imagePath": str(team)},
        {"cmd": "read_storm_stock", "id": 3, "imagePath": str(repeat), "repeat": True},
        {"cmd": "quit"},
    ]
    process = subprocess.run([sys.executable, "-m", "mash_cv"], cwd=DATA.parents[1],
                             input="".join(json.dumps(c) + "\n" for c in commands),
                             text=True, capture_output=True, timeout=60, check=True)
    replies = [json.loads(line) for line in process.stdout.splitlines() if line.strip()]
    assert replies[1]["owned"] == 9
    assert replies[2]["owned"] == 6
