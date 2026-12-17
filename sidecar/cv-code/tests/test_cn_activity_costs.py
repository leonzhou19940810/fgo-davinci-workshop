"""Confirmation costs are independent rows, including a genuine zero cost."""
import copy
import json
import os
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


@pytest.mark.parametrize("width", [1280, 1600, 1920, 2560, 3840])
@pytest.mark.parametrize("name,title,pods", [
    ("grand-cost-dialog", "冠位钻研战〔弓兵〕Ⅰ", 1),
    ("grand-caster-zero-cost-dialog", "冠位钻研战〔魔术师〕VII", 0),
])
def test_compact_live_confirmation_recognizes_tier_price_and_tap_point(
        monkeypatch, width, name, title, pods):
    import time
    import unicodedata

    cv._set_server("CN")
    image = cv2.resize(read_image(str(DATA / f"{name}.png")), (width, width*9//16))
    monkeypatch.setattr(cv, "_frozen_snapshot", (image, {"frameId": 42}))
    started = time.perf_counter()
    result = cv._handle_ocr_region({
        "region": dict(x=.18, y=.10, w=.64, h=.78), "scale": 2,
        "completeActivityTitles": True, "targetTitle": title,
    })

    if width == 1920 and not os.environ.get("CI"):
        # Match the fast-confirm expiry on desktop hardware; shared 2-vCPU CI VMs
        # are covered deterministically by the 1280px input cap and call-count tests.
        assert time.perf_counter() - started < 8.0

    def canonical(text):
        return "".join(c for c in unicodedata.normalize("NFKC", text) if c.isalnum())

    visible = [row for row in result["fragments"] if row["ocrConfidence"] >= .85]
    header, = [r["region"] for r in visible if canonical(r["text"]) == canonical(title)]
    assert .2 <= header["x"] < .8 and .10 <= header["y"] < .23
    assert quantity(result, "AP消耗") == 40
    assert quantity(result, "风暴罐消耗") == pods
    assert quantity(result, "风暴罐持有") == 9
    button, = [r["region"] for r in visible if r["text"] == "任务开始"]
    assert .5 <= button["x"] < .8 and .65 <= button["y"] < .85


def live_cost_rows():
    def part(text, x, y, width):
        return {"text": text, "ocrConfidence": .99,
                "region": dict(x=x, y=y, w=width, h=.04)}

    rows = [part("任务开始", .6, .73, .09)]
    for name, amount, y in [("AP消耗", "40", .36), ("风暴罐消耗", "0", .49), ("风暴罐持有", "9", .54)]:
        rows += [part(name, .44, y, .13), part(amount, .61, y, .035)]
    return {"fragments": rows}


def test_live_cost_batch_checks_both_crops_of_all_six_fields_without_redetection():
    image = np.zeros((720, 1280, 3), np.uint8)
    dialog = live_cost_rows()
    calls = []

    def recognize(crops):
        calls.append(len(crops))
        assert all(crops[i].shape[1] < crops[i+1].shape[1] for i in range(0, 12, 2))
        return [(r["text"], .97) for r in dialog["fragments"][1:] for _ in range(2)], 0.

    result = complete_cost_rows(image, dialog, lambda *_a, **_k: pytest.fail("extra detection"), recognize)
    assert calls == [12]
    assert [quantity(result, key) for key in ["AP消耗", "风暴罐消耗", "风暴罐持有"]] == [40, 0, 9]


@pytest.mark.parametrize("problem", ["merged", "tall", "duplicate", "conflict", "weak", "partial"])
def test_ambiguous_or_inconsistent_batch_never_authorizes_a_zero_cost(problem):
    image = np.zeros((720, 1280, 3), np.uint8)
    dialog = live_cost_rows()
    rows = dialog["fragments"]
    if problem == "merged":
        rows[4]["text"] = "09"
    if problem == "tall":
        rows[4]["region"]["h"] = .09
    if problem == "duplicate":
        rows.append(copy.deepcopy(rows[4]))

    def recognize(_crops):
        assert problem in {"conflict", "weak", "partial"}
        result = [(r["text"], .97) for r in rows[1:] for _ in range(2)]
        if problem == "partial":
            return result[:-1], 0.
        result[7] = ("1", .99) if problem == "conflict" else ("0", .87)
        return result, 0.

    result = complete_cost_rows(image, dialog, lambda *_a, **_k: {"fragments": []}, recognize)
    assert next(r for r in result["fragments"] if r["text"] == "风暴罐消耗")["ocrConfidence"] == 0
    assert not any(r["text"] in {"0", "09"} for r in result["fragments"])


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
        assert _image.shape[0] < 150 and _image.shape[1] < 700
        y = .29
        value, score = values[call] if call < 2 else ("9", .99)
        call += 1
        parts = [{"text": label, "ocrConfidence": .99,
                  "region": {"x": .09, "y": y, "w": .39, "h": .43}}]
        if value:
            parts.append({"text": value, "ocrConfidence": score,
                          "region": {"x": .61, "y": y+.04, "w": .06, "h": .35}})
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


@pytest.mark.parametrize("width", [1909, 1920])
def test_archer_vii_pixels_recover_lost_stroke_and_missing_gold_zero(width):
    image = np.zeros((1058, 1909, 3), np.uint8)
    for name, x, y in [("header", 665, 125), ("prices", 735, 376)]:
        crop = read_image(str(DATA / f"archer-vii-{name}.png"))
        image[y:y+crop.shape[0], x:x+crop.shape[1]] = crop
    if width == 1920:
        image = cv2.resize(image, (1920, 1080))
    cv._set_server("CN")
    recog = cv._get_ocr().text_recognizer

    def part(text, x, y, w, h, score=.97):
        return dict(text=text, ocrConfidence=score, region=dict(x=x, y=y, w=w, h=h))

    def no_detection(*_args, **_kwargs):
        pytest.fail("Clean single-line crops should use the batch recognizer")

    title = part("冠位钻研战[弓兵〕VI", .36, .132, .289, .06, .856)
    for dx, dy in [(0, 0), (.2, .30)]:
        shifted = cv2.warpAffine(image, np.float32([[1, 0, round(width*dx)],
                                                   [0, 1, round(image.shape[0]*dy)]]),
                                 (width, image.shape[0]))
        row = copy.deepcopy(title)
        row["region"]["x"] += dx
        row["region"]["y"] += dy
        result = complete_titles(shifted, {"fragments": [row]}, no_detection,
                                 "冠位钻研战〔弓兵〕 Ⅶ", recog)
        assert result["fullText"] == "冠位钻研战〔弓兵〕VII"
        assert row["ocrConfidence"] >= .85
    dialog = {"fragments": [
        part("任务开始", .61, .769, .099, .052),
        part("AP 消耗:", .396, .366, .100, .050, .872),
        part("40", .575, .366, .04, .054, .773),
        part("AP 当前：", .396, .414, .100, .049),
        part("风暴罐消耗：", .464, .494, .129, .049),
        part("风暴罐持有：", .463, .540, .129, .049),
        part("0", .632, .534, .022, .054),
    ]}
    result = complete_cost_rows(image, dialog, no_detection, recog)
    assert [quantity(result, k) for k in ("AP消耗", "风暴罐消耗", "风暴罐持有")] == [40, 0, 0]
