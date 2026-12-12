"""Confirmation costs are independent rows, including a genuine zero cost."""
import copy
import json
import subprocess
import sys
from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv import cv
from mash_cv.cn_activity import complete_cost_rows, complete_titles
from mash_cv.host.io import read_image

DATA = Path(__file__).parent / "test_data/cn_activity"


def quantity(result, label):
    canonical = lambda text: "".join(c for c in text if c.isalnum())
    row = next(r for r in result["fragments"] if canonical(r["text"]) == label)
    assert row["ocrConfidence"] >= .88, row
    box = row["region"]
    matches = [r for r in result["fragments"] if r["text"].isascii() and r["text"].isdigit()
               and r["ocrConfidence"] >= .88 and r["region"]["x"] > box["x"]+box["w"]
               and r["region"]["h"] <= box["h"]*1.6
               and abs(r["region"]["y"]+r["region"]["h"]/2-box["y"]-box["h"]/2) <= box["h"]*.4]
    assert len(matches) == 1, matches
    return int(matches[0]["text"])


@pytest.mark.parametrize("width", [1280, 1920, 2560])
@pytest.mark.parametrize("name,cost", [("grand-caster-zero-cost-dialog", 0), ("grand-cost-dialog", 1)])
def test_actual_confirmation_pixels_keep_zero_and_one_separate_from_stock(width, name, cost):
    image = cv2.resize(read_image(str(DATA / f"{name}.png")), (width, width*9//16))
    cv._set_server("CN")
    if name == "grand-caster-zero-cost-dialog":
        # Redacting unrelated dialog pixels changes broad detector grouping.
        # Retain its recorded original boxes and re-read real cost-row pixels;
        # the unredacted Frozen end-to-end replay is kept outside the repository.
        raw = json.loads((DATA / f"{name}.json").read_text())
    else:
        raw = cv._ocr_region(image, {"x": .14, "y": 0, "w": .86, "h": .88}, scale=2)
    result = complete_cost_rows(image, complete_titles(image, raw, cv._ocr_region), cv._ocr_region)
    assert quantity(result, "AP消耗") == 40
    assert quantity(result, "风暴罐消耗") == cost
    assert quantity(result, "风暴罐持有") == 9
    assert not any(r["text"] in ("09", "19") for r in result["fragments"])


def raw_dialog():
    raw = json.loads((DATA / "grand-caster-zero-cost-dialog.json").read_text())
    raw["fragments"] = [r for r in raw["fragments"] if
                        r["text"] in ("风暴罐消耗：", "风暴罐持有：", "任务开始", "09")]
    # The wide reader really returned this wrong merged value with .96118 at
    # 1280px. It must not survive a failed or contradictory local re-read.
    for row in raw["fragments"]:
        row["ocrConfidence"] = .99
    return raw


def fake_reader(values):
    call = 0
    def read(_image, _region, **_kwargs):
        nonlocal call
        label = "风暴罐消耗" if call < 2 else "风暴罐持有"
        y = .49 if call < 2 else .535
        value, score = values[call] if call < 2 else ("9", .99)
        call += 1
        parts = [{"text": label, "ocrConfidence": .99,
                  "region": {"x": .46, "y": y, "w": .126, "h": .045}}]
        if value:
            parts.append({"text": value, "ocrConfidence": score,
                          "region": {"x": .63, "y": y+.004, "w": .018, "h": .038}})
        return {"fragments": parts}
    return read


@pytest.mark.parametrize("values", [
    [("", 0), ("", 0)], [("O", .99), ("O", .99)],
    [("0", .87), ("0", .99)], [("0", .99), ("1", .99)],
    [("09", .99), ("0", .99)],
])
def test_missing_letter_low_confidence_and_conflicting_reads_never_become_free(values):
    result = complete_cost_rows(np.zeros((1080, 1920, 3), np.uint8), raw_dialog(), fake_reader(values))
    row = next(r for r in result["fragments"] if r["text"] == "风暴罐消耗：")
    assert row["ocrConfidence"] == 0
    assert not any(r["text"] in ("09", "0", "O") for r in result["fragments"])
    assert quantity(result, "风暴罐持有") == 9


@pytest.mark.parametrize("value", ["0", "1"])
def test_agreed_single_line_values_preserve_the_actual_number(value):
    result = complete_cost_rows(np.zeros((1080, 1920, 3), np.uint8), raw_dialog(),
                                fake_reader([(value, .99), (value, .98)]))
    assert quantity(result, "风暴罐消耗") == int(value)
    assert quantity(result, "风暴罐持有") == 9


def test_blank_cost_pixels_do_not_fall_back_to_the_previous_merged_number():
    image = read_image(str(DATA / "grand-caster-zero-cost-dialog.png"))
    image[515:578, 1150:1300] = 0
    cv._set_server("CN")
    result = complete_cost_rows(image, raw_dialog(), cv._ocr_region)
    row = next(r for r in result["fragments"] if r["text"] == "风暴罐消耗：")
    assert row["ocrConfidence"] == 0
    assert not any(r["text"] in ("09", "0") for r in result["fragments"])


def test_non_confirmation_screen_does_not_rewrite_numbers():
    raw = raw_dialog()
    raw["fragments"] = [r for r in raw["fragments"] if r["text"] != "任务开始"]
    def unexpected(*_args, **_kwargs):
        pytest.fail("No cost OCR outside an identified confirmation dialog")
    assert complete_cost_rows(np.zeros((1080, 1920, 3), np.uint8), copy.deepcopy(raw), unexpected) == raw


def test_activity_repl_rechecks_cost_and_stock_as_independent_rows():
    commands = [
        {"cmd": "set_server", "id": 1, "server": "CN"},
        {"cmd": "ocr_region", "id": 2,
         "imagePath": str(DATA / "grand-caster-zero-cost-dialog.png"),
         "scale": 2, "completeActivityTitles": True,
         "region": {"x": .14, "y": 0, "w": .86, "h": .88}},
        {"cmd": "quit"},
    ]
    process = subprocess.run([sys.executable, "-m", "mash_cv"], cwd=DATA.parents[2],
                             input="".join(json.dumps(c) + "\n" for c in commands),
                             text=True, capture_output=True, timeout=60, check=True)
    result = [json.loads(line) for line in process.stdout.splitlines() if line.strip()][1]
    assert quantity(result, "风暴罐消耗") == 0
    assert quantity(result, "风暴罐持有") == 9
    # The local two-pass reads have tighter boxes than the initial wide reader;
    # requiring them here catches accidentally removing the production hook.
    value = next(r for r in result["fragments"] if r["text"] == "9")
    assert value["region"]["h"] < .044
