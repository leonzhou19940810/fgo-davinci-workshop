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


@pytest.mark.parametrize("width", [1920, 2560])
@pytest.mark.parametrize("recheck,accepted", [
    ([("AP40", .99), ("AP 40", .97)], True),
    ([("AP40", .99), ("AP 40", .87)], False),
    ([("AP40", .99), ("AP 20", .99)], False),
    ([("AP20", .99), ("AP20", .99)], False),
    ([("AP40", .99)], False),
])
def test_raid_cost_only_rescores_two_matching_reads(width, recheck, accepted):
    # Measured 1080p replay after a clear, with the 上次执行 flag visible.
    title = dict(text="大蛇·冻土追忆战α", ocrConfidence=.999,
                 region=dict(x=.606, y=.243, w=.139, h=.036))
    cost = dict(text="AP 40", ocrConfidence=.869,
                region=dict(x=.611, y=.344, w=.050, h=.040))
    image = np.zeros((width * 9 // 16, width, 3), np.uint8)

    def verify(crops):
        assert len(crops) == 2 and crops[0].shape[1] < crops[1].shape[1]
        return recheck, None

    result = complete_titles(image, {"fragments": [title, cost]},
                             target_title="大蛇·冻土 追忆战α", recognize_batch=verify)
    assert result["fragments"][1]["text"] == "AP 40"
    assert result["fragments"][1]["ocrConfidence"] == (.97 if accepted else .869)


@pytest.mark.parametrize("target,text,score,y", [
    ("大蛇·冻土追忆战β", "AP 40", .86, .344),
    ("大蛇·冻土追忆战α", "AP 40", .98, .344),
    ("大蛇·冻土追忆战α", "AP 4?", .86, .344),
    ("大蛇·冻土追忆战α", "AP 40", .86, .647),
])
def test_raid_cost_ignores_other_targets_clear_or_unrelated_readings(target, text, score, y):
    rows = [dict(text="大蛇·冻土追忆战α", ocrConfidence=.999,
                 region=dict(x=.606, y=.243, w=.139, h=.036)),
            dict(text=text, ocrConfidence=score, region=dict(x=.611, y=y, w=.05, h=.04))]
    complete_titles(np.zeros((1080, 1920, 3), np.uint8), {"fragments": rows},
                    target_title=target, recognize_batch=lambda _: pytest.fail("unexpected reread"))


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


@pytest.mark.parametrize("width", [1280, 1920, 2560])
@pytest.mark.parametrize("name", ["grand-archer-list", "grand-list-wide-box"])
def test_targeted_archer_one_uses_production_ocr_and_keeps_confidence(width, name):
    frame = read_image(str(DATA / f"{name}.png"))
    frame = cv2.resize(frame, (width, width * 9 // 16))
    cv._set_server("CN")
    raw = cv._ocr_region(frame, {"x": .14, "y": 0, "w": .86, "h": .88}, scale=2)
    target = "冠位钻研战〔弓兵〕Ⅰ"
    result = complete_titles(frame, raw, cv._ocr_region, target_title=target)
    # Rust's canonical() discards OCR bracket and space variants.
    def canonical(text):
        return "".join(c for c in unicodedata.normalize("NFKC", text) if c.isalnum())

    matches = [r for r in result["fragments"] if canonical(r["text"]) == canonical(target)]
    assert len(matches) == 1 and matches[0]["ocrConfidence"] >= .85, result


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

    # Confirmation dialog header for Archer VI (`冠位钻研战〔弓兵〕 Ⅵ`): broad OCR drops
    # the detached `Ⅵ`, and 4x focused OCR reads either detached `VI` or full `冠位钻研战〔弓兵〕VI`.
    def read_archer_vi_detached(_image, region, **_kwargs):
        return {"fragments": [{
            "text": "VI",
            "ocrConfidence": .97,
            "region": {"x": .62, "y": region["y"] + .01, "w": .025, "h": .05},
        }]}

    dropped_archer_vi = {"fragments": [{
        "text": "冠位钻研战〔弓兵]",
        "ocrConfidence": .93,
        "region": {"x": .356, "y": .134, "w": .255, "h": .059},
    }]}
    res_vi = complete_titles(
        blank,
        copy.deepcopy(dropped_archer_vi),
        read_archer_vi_detached,
        target_title="冠位钻研战〔弓兵〕 Ⅵ",
    )
    assert res_vi["fragments"][0]["text"] == "冠位钻研战〔弓兵]VI"
    assert res_vi["fragments"][0]["ocrConfidence"] >= .85

    def read_archer_vi_merged(_image, region, **_kwargs):
        return {"fragments": [{
            "text": "冠位钻研战〔弓兵〕VI",
            "ocrConfidence": .96,
            "region": {"x": .356, "y": region["y"] + .01, "w": .29, "h": .055},
        }]}

    res_vi_merged = complete_titles(
        blank,
        copy.deepcopy(dropped_archer_vi),
        read_archer_vi_merged,
        target_title="冠位钻研战〔弓兵〕 Ⅵ",
    )
    assert res_vi_merged["fragments"][0]["text"] == "冠位钻研战〔弓兵]VI"
    assert res_vi_merged["fragments"][0]["ocrConfidence"] >= .85

    # If the dialog actually shows a DIFFERENT tier (`I`) while seeking `Ⅵ`, 4x recheck
    # completes `I` honestly so Rust fails closed with ConfirmedMismatch instead of guessing.
    def read_archer_i_mismatch(_image, region, **_kwargs):
        return {"fragments": [{
            "text": "I",
            "ocrConfidence": .95,
            "region": {"x": .62, "y": region["y"] + .01, "w": .015, "h": .05},
        }]}

    res_mismatch = complete_titles(
        blank,
        copy.deepcopy(dropped_archer_vi),
        read_archer_i_mismatch,
        target_title="冠位钻研战〔弓兵〕 Ⅵ",
    )
    assert res_mismatch["fragments"][0]["text"] == "冠位钻研战〔弓兵]I"
    assert res_mismatch["fragments"][0]["ocrConfidence"] >= .85


def test_verify_high_tier_rejects_all_local_conflicts_and_sibling_contradictions():
    blank = np.zeros((1080, 1920, 3), dtype=np.uint8)
    archer_vi = {"fragments": [{
        "text": "冠位钻研战〔弓兵〕VI",
        "ocrConfidence": .97,
        "region": {"x": .35, "y": .13, "w": .28, "h": .055},
    }]}
    archer_bare = {"fragments": [{
        "text": "冠位钻研战〔弓兵〕",
        "ocrConfidence": .97,
        "region": {"x": .35, "y": .13, "w": .25, "h": .055},
    }]}

    def seq_reader(crops):
        idx = 0
        def read(_image, _region, **_kwargs):
            nonlocal idx
            frags = crops[min(idx, len(crops) - 1)]
            idx += 1
            return {"fragments": frags}
        return read

    # Case 1: broad `弓兵 VI`, local crop1=`完整弓兵 VI`, crop2=`IV` -> must reject.
    r1 = complete_titles(
        blank,
        copy.deepcopy(archer_vi),
        seq_reader([
            [{"text": "冠位钻研战〔弓兵〕VI", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .28, "h": .055}}],
            [{"text": "IV", "ocrConfidence": .96, "region": {"x": .61, "y": .13, "w": .025, "h": .05}}],
        ]),
        target_title="冠位钻研战〔弓兵〕 Ⅵ",
    )
    assert r1["fragments"][0]["ocrConfidence"] == 0

    # Case 2: broad `弓兵 VI`, local crop1=`完整弓兵 VI`, crop2=`V1` -> malformed suffix must reject.
    r2 = complete_titles(
        blank,
        copy.deepcopy(archer_vi),
        seq_reader([
            [{"text": "冠位钻研战〔弓兵〕VI", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .28, "h": .055}}],
            [{"text": "V1", "ocrConfidence": .96, "region": {"x": .61, "y": .13, "w": .025, "h": .05}}],
        ]),
        target_title="冠位钻研战〔弓兵〕 Ⅵ",
    )
    assert r2["fragments"][0]["ocrConfidence"] == 0

    # Case 3: broad `弓兵裸标题`, crop1=`VI`, crop2=`完整剑士 VII` -> wrong class must reject.
    r3 = complete_titles(
        blank,
        copy.deepcopy(archer_bare),
        seq_reader([
            [{"text": "VI", "ocrConfidence": .97, "region": {"x": .61, "y": .13, "w": .025, "h": .05}}],
            [{"text": "冠位钻研战〔剑士〕VII", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .29, "h": .055}}],
        ]),
        target_title="冠位钻研战〔弓兵〕 Ⅵ",
    )
    assert r3["fragments"][0]["ocrConfidence"] == 0

    # Case 4: broad `弓兵裸标题`, both crops emit `剑士前缀` + detached `VI` -> wrong class must reject.
    r4 = complete_titles(
        blank,
        copy.deepcopy(archer_bare),
        seq_reader([[
            {"text": "冠位钻研战〔剑士〕", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .25, "h": .055}},
            {"text": "VI", "ocrConfidence": .97, "region": {"x": .61, "y": .13, "w": .025, "h": .05}},
        ]]),
        target_title="冠位钻研战〔弓兵〕 Ⅵ",
    )
    assert r4["fragments"][0]["ocrConfidence"] == 0

    # Case 5: broad emits bare `弓兵` + detached sibling `VII`, while local reads `VI` -> sibling conflict rejects both.
    bare_plus_vii = {"fragments": [
        {"text": "冠位钻研战〔弓兵〕", "ocrConfidence": .95, "region": {"x": .35, "y": .13, "w": .25, "h": .055}},
        {"text": "VII", "ocrConfidence": .96, "region": {"x": .62, "y": .13, "w": .03, "h": .055}},
    ]}
    r5 = complete_titles(
        blank,
        bare_plus_vii,
        seq_reader([[{"text": "VI", "ocrConfidence": .97, "region": {"x": .62, "y": .13, "w": .025, "h": .05}}]]),
        target_title="冠位钻研战〔弓兵〕 Ⅵ",
    )
    assert all(f["ocrConfidence"] == 0 for f in r5["fragments"])

    # Cases 6-10: merged bracket-class + suffix (`〔弓兵〕VII/IV/V1/VI|`) and wrong
    # quest kind (`冠位认定战〔弓兵〕`) MUST reject on BOTH targeted and untargeted paths.
    merged_conflicts = [
        [
            {"text": "冠位钻研战", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .15, "h": .055}},
            {"text": "〔弓兵〕VII", "ocrConfidence": .97, "region": {"x": .50, "y": .13, "w": .13, "h": .055}},
        ],
        [
            {"text": "冠位钻研战", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .15, "h": .055}},
            {"text": "〔弓兵〕IV", "ocrConfidence": .97, "region": {"x": .50, "y": .13, "w": .13, "h": .055}},
        ],
        [
            {"text": "冠位钻研战", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .15, "h": .055}},
            {"text": "〔弓兵〕V1", "ocrConfidence": .97, "region": {"x": .50, "y": .13, "w": .13, "h": .055}},
        ],
        [
            {"text": "冠位钻研战", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .15, "h": .055}},
            {"text": "〔弓兵〕VI|", "ocrConfidence": .97, "region": {"x": .50, "y": .13, "w": .13, "h": .055}},
        ],
        [
            {"text": "冠位认定战〔弓兵〕", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .25, "h": .055}},
        ],
        [
            {"text": "冠位", "ocrConfidence": .97, "region": {"x": .35, "y": .13, "w": .06, "h": .055}},
            {"text": "认定战", "ocrConfidence": .97, "region": {"x": .41, "y": .13, "w": .09, "h": .055}},
            {"text": "〔弓兵〕", "ocrConfidence": .97, "region": {"x": .50, "y": .13, "w": .10, "h": .055}},
        ],
    ]
    for second_crop in merged_conflicts:
        for target in ("冠位钻研战〔弓兵〕 Ⅵ", None):
            res = complete_titles(
                blank,
                copy.deepcopy(archer_bare),
                seq_reader([
                    [{"text": "VI", "ocrConfidence": .97, "region": {"x": .61, "y": .13, "w": .025, "h": .05}}],
                    second_crop,
                ]),
                target_title=target,
            )
            assert res["fragments"][0]["ocrConfidence"] == 0, (target, second_crop, res)


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_real_roman_one_dialog_keeps_single_stroke_completion_when_targeting_high_tier(width):
    frame = read_image(str(DATA / "grand-cost-dialog.png"))
    frame = cv2.resize(frame, (width, width * 9 // 16))
    cv._set_server("CN")
    raw = cv._ocr_region(frame, {"x": .14, "y": 0, "w": .86, "h": .88}, scale=2)
    result = complete_titles(frame, raw, cv._ocr_region, target_title="冠位钻研战〔弓兵〕 Ⅵ")
    headers = [
        r for r in result["fragments"]
        if r["ocrConfidence"] >= .85 and .2 <= r["region"]["x"] < .8 and .10 <= r["region"]["y"] < .23
    ]
    assert len(headers) == 1, headers
    assert headers[0]["text"].endswith(" Ⅰ"), headers


@pytest.mark.parametrize("width", [1280, 1920, 2304, 2560])
def test_real_caster_zero_cost_dialog_all_resolutions_verify_vii_without_duplicate_sibling(width):
    frame = read_image(str(DATA / "grand-caster-zero-cost-dialog.png"))
    frame = cv2.resize(frame, (width, width * 9 // 16))
    cv._set_server("CN")
    raw = cv._ocr_region(frame, {"x": .14, "y": 0, "w": .86, "h": .88}, scale=2)
    result = complete_titles(frame, raw, cv._ocr_region, target_title="冠位钻研战〔魔术师〕 Ⅵ")
    headers = [
        r for r in result["fragments"]
        if r["ocrConfidence"] >= .85 and .2 <= r["region"]["x"] < .8 and .10 <= r["region"]["y"] < .23
    ]
    assert len(headers) == 1, headers
    assert unicodedata.normalize("NFKC", headers[0]["text"]).endswith("VII"), headers


def _complete_split_title(title, target, siblings=(), crops=((), ())):
    def box(text, x, w=.025, confidence=.91):
        return {"text": text, "ocrConfidence": confidence,
                "region": {"x": x, "y": .38, "w": w, "h": .035}}

    rows = [box(title, .59, .18, .97)]
    rows.extend(box(text, .78 + .03*i, confidence=score) for i, (text, score) in enumerate(siblings))
    passes = iter(crops)

    def read(image, area, scale):
        assert scale == 4
        return {"fragments": [box(t, .775 + .03*i) for i, t in enumerate(next(passes))]}

    return complete_titles(np.zeros((1080, 1920, 3), np.uint8),
                           {"fragments": rows}, read, target_title=target)


@pytest.mark.parametrize("suffix", ["Ⅱ", "Ⅲ", "Ⅳ", "Ⅴ", "Ⅵ", "Ⅶ", "Ⅷ"])
def test_bare_title_recovers_a_single_roman_sibling_after_empty_crops(suffix):
    title = "冠位钻研战〔弓兵〕"
    result = _complete_split_title(title, title + suffix, [(suffix, .85)])
    assert len(result["fragments"]) == 1
    assert result["fragments"][0]["ocrConfidence"] == .85
    assert result["fullText"] == unicodedata.normalize("NFKC", title + suffix)


@pytest.mark.parametrize("cls,element,tier", [
    ("Ⅰ", "火", "Ⅶ"), ("Ⅰ", "地", "Ⅰ"), ("Ⅱ", "风", "Ⅲ"), ("Ⅱ", "水", "Ⅵ"),
])
def test_extra_class_recovers_element_and_roman_without_guessing_target(cls, element, tier):
    title = f"冠位钻研战〔额外职阶{cls}〕"
    suffix = element + tier
    for parts in [(title + suffix,), (suffix,), (element, tier), (title + element, tier)]:
        result = _complete_split_title(title, title + suffix, crops=(parts, (suffix,)))
        assert result["fullText"] == unicodedata.normalize("NFKC", title + suffix)
        assert result["fragments"][0]["ocrConfidence"] == .91
    result = _complete_split_title(title, title + suffix, [(suffix, .86)])
    assert len(result["fragments"]) == 1
    assert result["fragments"][0]["ocrConfidence"] == .86
    assert result["fullText"] == unicodedata.normalize("NFKC", title + suffix)


@pytest.mark.parametrize("siblings,crops", [
    ([("火Ⅶ", .95), ("地Ⅶ", .98)], ((), ())),
    ([("地Ⅶ", .97)], (("火",), ())),
    ([("火Ⅵ", .97)], (("火Ⅶ",), ())),
    ([], (("火Ⅶ",), ("地Ⅶ",))),
    ([], (("火", "Ⅶ"), ("火", "Ⅵ"))),
    ([], (("火", "地", "Ⅶ"), ())),
    ([("火V1", .95)], ((), ())),
])
def test_extra_class_rejects_contradictory_or_malformed_suffixes(siblings, crops):
    title = "冠位钻研战〔额外职阶Ⅰ〕"
    result = _complete_split_title(title, title + "火Ⅶ", siblings, crops)
    assert result["fragments"][0]["ocrConfidence"] == 0


@pytest.mark.parametrize("siblings", [[("Ⅶ", .84)], [("Ⅶ", .95), ("Ⅵ", .95)], [("V1", .95)]])
def test_bare_title_rejects_weak_ambiguous_or_invalid_siblings(siblings):
    title = "冠位钻研战〔弓兵〕"
    result = _complete_split_title(title, title + "Ⅶ", siblings)
    assert result["fragments"][0]["ocrConfidence"] == 0


@pytest.mark.parametrize("crops", [
    (("I", "I"), ("I",)), (("I",), ("I", "I")), (("一", "I"), ()),
    (("一",), ("Ⅱ",)), (("一", "一"), ()), (("二",), ()),
])
def test_independent_suffix_boxes_or_conflicting_marks_are_unsafe(crops):
    title = "冠位钻研战〔弓兵〕"
    row = _complete_split_title(title, title + "Ⅰ", crops=crops)["fragments"][0]
    assert row["ocrConfidence"] == 0


@pytest.mark.parametrize("cls,suffix,siblings", [
    ("弓兵", "I", ["I", "I"]),
    ("弓兵", "I", ["Ⅰ", "II"]),
    ("额外职阶Ⅰ", "火Ⅶ", ["火", "火"]),
    ("额外职阶Ⅰ", "火Ⅶ", ["火", "Ⅶ", "VII"]),
    ("额外职阶Ⅰ", "火Ⅶ", ["火Ⅶ", "火"]),
    ("额外职阶Ⅰ", "火Ⅶ", ["火Ⅶ", "Ⅶ"]),
    ("额外职阶Ⅰ", "火Ⅶ", ["地", "Ⅶ"]),
])
def test_wide_suffix_conflict_rejects_entire_row_despite_verified_crop(cls, suffix, siblings):
    title = f"冠位钻研战〔{cls}〕"
    result = _complete_split_title(title, title + suffix, [(s, .96) for s in siblings],
                                   crops=((suffix,), ()))
    assert len(result["fragments"]) == len(siblings) + 1
    assert all(r["ocrConfidence"] == 0 for r in result["fragments"])


@pytest.mark.parametrize("crops", [(("火Ⅶ",), ()), (("Ⅶ",), ()), ((), ())])
def test_wide_single_element_and_single_roman_are_one_valid_suffix(crops):
    title = "冠位钻研战〔额外职阶Ⅰ〕"
    result = _complete_split_title(title, title + "火Ⅶ", [("火", .94), ("Ⅶ", .86)], crops)
    row, = result["fragments"]
    assert row["text"] == unicodedata.normalize("NFKC", title + "火Ⅶ")
    assert row["ocrConfidence"] == .86


def test_repeated_padding_result_is_one_suffix_but_horizontal_mark_alone_is_not_one():
    title = "冠位钻研战〔弓兵〕"
    row = _complete_split_title(title, title + "Ⅰ", crops=(("I",), ("I",)))["fragments"][0]
    assert row["text"] == title + "I" and row["ocrConfidence"] == .91
    # No white vertical stroke in these pixels. OCR alone must never invent I.
    row = _complete_split_title(title, title + "Ⅰ", crops=(("一",), ("一",)))["fragments"][0]
    assert row["text"] == title and row["ocrConfidence"] == 0
    row = _complete_split_title(title, title + "Ⅱ", [("Ⅱ", .96)], (("一",), ()))["fragments"][0]
    assert row["ocrConfidence"] == 0
