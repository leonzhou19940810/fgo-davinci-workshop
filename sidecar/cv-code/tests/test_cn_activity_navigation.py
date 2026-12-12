"""Offline replays of the actual CN activity screens; never controls a device."""
import copy
import json
import subprocess
import sys
import unicodedata
from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv import cv
from mash_cv.cn_activity import complete_titles
from mash_cv.host.io import read_image

ROOT = Path(__file__).resolve().parents[3]
DATA = Path(__file__).parent / "test_data/cn_activity"


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_real_grand_carousel_arrows_only_match_selector(width):
    assets = ROOT / "src-tauri/resources/servers/cn"
    cv._load_config(str(assets / "cv.json"))
    cv._load_templates(str(assets / "templates"))
    for name in ("grand-terminal", "grand-selector", "grand-archer-list", "grand-cost-dialog"):
        frame = read_image(str(DATA / f"{name}.png"))
        frame = cv2.resize(frame, (width, width * 9 // 16))
        for key in ("grandUp", "grandDown"):
            result = cv._find_element_by_name(frame, "ActivityNavigation", key)
            assert result["found"] == (name == "grand-selector"), (name, key, result)
            if name == "grand-selector":
                assert not cv._find_element_by_name(cv2.convertScaleAbs(frame, alpha=.5), "ActivityNavigation", key)["found"]


@pytest.mark.parametrize("width", [1280, 1920, 2560])
@pytest.mark.parametrize("name", ["grand-archer-list", "grand-cost-dialog", "grand-list-wide-box"])
def test_real_isolated_roman_one_is_completed_at_supported_resolutions(width, name):
    frame = read_image(str(DATA / f"{name}.png"))
    frame = cv2.resize(frame, (width, width * 9 // 16))
    original = json.loads((DATA / f"{name}.json").read_text())
    result = complete_titles(frame, copy.deepcopy(original))
    assert any(r["text"].endswith(" Ⅰ") for r in result["fragments"])
    for old, new in zip(original["fragments"], result["fragments"]):
        if "Ⅱ" in old["text"] or "Ⅲ" in old["text"]:
            assert new["text"] == old["text"]


def test_blank_and_multiple_strokes_are_not_guessed_as_roman_one():
    row = {"text": "冠位钻研战〔弓兵〕", "region": {"x": .1, "y": .1, "w": .2, "h": .1}}
    for strokes in (0, 2, 3):
        image = np.zeros((200, 400, 3), dtype=np.uint8)
        for i in range(strokes):
            image[23:38, 125+i*5:127+i*5] = 255
        result = complete_titles(image, {"fragments": [copy.deepcopy(row)]})
        assert result["fragments"][0]["text"] == row["text"]


def test_complete_activity_ocr_pipeline_reads_wide_detection_box_on_real_frame():
    # Exercise the real REPL request made by SidecarClient::ocr_activity, including
    # OCR detection/recognition. A fixed OCR box alone missed this regression.
    commands = [
        {"cmd": "set_server", "id": 1, "server": "CN"},
        {"cmd": "ocr_region", "id": 2, "imagePath": str(DATA / "grand-list-wide-box.png"),
         "scale": 2, "completeActivityTitles": True, "region": {"x": .14, "y": 0, "w": .86, "h": .88}},
        {"cmd": "ocr_region", "id": 3, "imagePath": str(DATA / "grand-caster-vii-list.png"),
         "scale": 2, "completeActivityTitles": True, "region": {"x": .14, "y": 0, "w": .86, "h": .88}},
        {"cmd": "quit"},
    ]
    process = subprocess.run([sys.executable, "-m", "mash_cv"],
                             cwd=ROOT / "sidecar/cv-code",
                             input="".join(json.dumps(c) + "\n" for c in commands),
                             text=True, capture_output=True, timeout=45, check=True)
    replies = [json.loads(line) for line in process.stdout.splitlines() if line.strip()]
    result = replies[1]
    matches = [r for r in result["fragments"] if r["text"].endswith(" Ⅰ")]
    assert len(matches) == 1 and matches[0]["ocrConfidence"] >= .85, result
    assert "弓兵" in matches[0]["text"]
    titles = [r for r in replies[2]["fragments"] if r["text"].startswith("冠位钻研战")]
    assert len(titles) == 1 and titles[0]["ocrConfidence"] >= .85, replies[2]
    assert titles[0]["text"].endswith("VII")


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_real_caster_vii_list_rechecks_the_difficulty_from_pixels(width):
    # This actual list lacks the carousel heading. Broad OCR read its VII as VI.
    frame = read_image(str(DATA / "grand-caster-vii-list.png"))
    frame = cv2.resize(frame, (width, width * 9 // 16))
    cv._set_server("CN")
    raw = cv._ocr_region(frame, {"x": .14, "y": 0, "w": .86, "h": .88}, scale=2)
    result = complete_titles(frame, raw, cv._ocr_region)
    titles = [r for r in result["fragments"] if r["text"].startswith("冠位钻研战")]
    assert len(titles) == 1 and titles[0]["ocrConfidence"] >= .85, result
    assert unicodedata.normalize("NFKC", titles[0]["text"]).endswith("VII"), result


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_synthetic_vi_negative_does_not_gain_an_extra_i(width):
    frame = read_image(str(DATA / "grand-caster-vii-list.png"))
    # Synthetic negative: remove only the last I from the actual VII title.
    # This is not a claim that a real VI screen was captured from the device.
    frame[268:302, 1482:1487] = frame[268:302, 1487:1488]
    frame = cv2.resize(frame, (width, width * 9 // 16))
    raw = json.loads((DATA / "grand-caster-vii-list.json").read_text())
    raw["fragments"][0]["text"] = "冠位钻研战〔魔术师〕VII"
    cv._set_server("CN")
    result = complete_titles(frame, raw, cv._ocr_region)
    row = result["fragments"][0]
    assert row["text"].endswith("〕VI") and row["ocrConfidence"] >= .85, result


@pytest.mark.parametrize("responses", [[], [("VII", .84)], [("VI", .99), ("VII", .99)]])
def test_unclear_or_conflicting_suffix_does_not_keep_wrong_broad_vi(responses):
    raw = json.loads((DATA / "grand-caster-vii-list.json").read_text())
    index = 0
    def read(_image, _region, **_kwargs):
        nonlocal index
        parts = []
        if responses:
            text, score = responses[min(index, len(responses)-1)]
            parts.append({"text": text, "ocrConfidence": score,
                          "region": {"x": .759, "y": .248, "w": .018, "h": .03}})
        index += 1
        return {"fragments": parts}
    result = complete_titles(np.zeros((1080, 1920, 3), dtype=np.uint8), raw, read)
    assert result["fragments"][0]["ocrConfidence"] < .85


def test_target_title_prunes_unrelated_high_tier_rechecks_without_losing_vi_safety():
    def make_rows():
        return {
            "fragments": [
                {"text": "冠位钻研战〔魔术师〕VI", "ocrConfidence": .99,
                 "region": {"x": .56, "y": .24, "w": .22, "h": .035}},
                {"text": "冠位钻研战〔魔术师〕VI", "ocrConfidence": .99,
                 "region": {"x": .56, "y": .44, "w": .22, "h": .035}},
                {"text": "冠位钻研战〔魔术师〕V", "ocrConfidence": .99,
                 "region": {"x": .56, "y": .64, "w": .22, "h": .035}},
            ]
        }

    # True pixels on screen: row 1 is VII, row 2 is VI, row 3 is V.
    def make_reader(calls):
        def read(_image, region, **_kwargs):
            calls.append(region["y"])
            if region["y"] < .35:
                suffix = "VII"
            elif region["y"] < .55:
                suffix = "VI"
            else:
                suffix = "V"
            return {"fragments": [{
                "text": suffix,
                "ocrConfidence": .99,
                "region": {"x": .74, "y": region["y"] + .01, "w": .02, "h": .03},
            }]}
        return read

    blank = np.zeros((1080, 1920, 3), dtype=np.uint8)

    # Targeting VII verifies row 1 (2 padding reads) and skips rows 2 & 3.
    calls_vii = []
    res_vii = complete_titles(blank, make_rows(), make_reader(calls_vii), target_title="冠位钻研战〔魔术师〕 VII")
    assert len(calls_vii) == 2
    assert res_vii["fragments"][0]["text"] == "冠位钻研战〔魔术师〕VII"
    assert res_vii["fragments"][0]["ocrConfidence"] >= .85

    # Targeting VI verifies row 1 (discovers it's VII, does not click it!),
    # verifies row 2 (confirms VI), and skips row 3 (V).
    calls_vi = []
    res_vi = complete_titles(blank, make_rows(), make_reader(calls_vi), target_title="冠位钻研战〔魔术师〕 VI")
    assert len(calls_vi) == 4
    assert res_vi["fragments"][0]["text"] == "冠位钻研战〔魔术师〕VII"
    assert res_vi["fragments"][1]["text"] == "冠位钻研战〔魔术师〕VI"

    # Targeting another class or a non-high tier skips all high-tier rechecks.
    for other_target in ("冠位钻研战〔弓兵〕 VII", "冠位钻研战〔魔术师〕 Ⅰ"):
        calls_other = []
        complete_titles(blank, make_rows(), make_reader(calls_other), target_title=other_target)
        assert calls_other == []


def test_cjk_lenticular_bracket_and_dropped_mid_tier_suffix_are_verified():
    blank = np.zeros((1080, 1920, 3), dtype=np.uint8)

    def read_vii(_image, region, **_kwargs):
        return {"fragments": [{
            "text": "VII",
            "ocrConfidence": .98,
            "region": {"x": .75, "y": region["y"] + .01, "w": .02, "h": .03},
        }]}

    lenticular = {"fragments": [{
        "text": "冠位钻研战【魔术师]VI",
        "ocrConfidence": .93,
        "region": {"x": .60, "y": .38, "w": .17, "h": .032},
    }]}
    res_vii = complete_titles(blank, lenticular, read_vii, target_title="冠位钻研战〔魔术师〕 Ⅶ")
    assert res_vii["fragments"][0]["text"] == "冠位钻研战【魔术师]VII"
    assert res_vii["fragments"][0]["ocrConfidence"] >= .85

    def read_v(_image, region, **_kwargs):
        return {"fragments": [{
            "text": "V",
            "ocrConfidence": .96,
            "region": {"x": .75, "y": region["y"] + .01, "w": .015, "h": .03},
        }]}

    dropped_v = {"fragments": [{
        "text": "冠位钻研战〔魔术师]",
        "ocrConfidence": .94,
        "region": {"x": .607, "y": .673, "w": .147, "h": .033},
    }]}
    res_v = complete_titles(blank, dropped_v, read_v, target_title="冠位钻研战〔魔术师〕 Ⅴ")
    assert res_v["fragments"][0]["text"] == "冠位钻研战〔魔术师]V"
    assert res_v["fragments"][0]["ocrConfidence"] >= .85
