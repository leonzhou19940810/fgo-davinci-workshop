"""Unit and REPL integration tests for CN Terminal HUD AP / Storm Pod / Master Level recognition."""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import numpy as np
from mash_cv import cv as cv_mod
from mash_cv.cn_terminal_hud import (
    HUD_BAR_REGION,
    LEVEL_REGION,
    find_cn_terminal_banner_badges,
    read_cn_terminal_hud,
)

REPO_ROOT = Path(__file__).resolve().parents[3]
SERVERS_DIR = REPO_ROOT / "src-tauri" / "resources" / "servers"
TERMINAL_FIXTURE = Path(__file__).resolve().parent / "test_data" / "cn_enhancement" / "terminal.png"
GRAND_TERMINAL_FIXTURE = (
    Path(__file__).resolve().parent / "test_data" / "cn_activity" / "grand-terminal.png"
)


def _ocr_stub(mapping: dict[tuple[float, float], list[tuple[str, float]]]):
    def _fn(_img, region, scale=1.0):
        key = (round(region["x"], 3), round(region["y"], 3))
        items = mapping.get(key, [])
        return {
            "fragments": [
                {"text": text, "ocrConfidence": conf}
                for text, conf in items
            ],
            "fullText": " ".join(text for text, _ in items),
        }

    return _fn


def _find_stub(menu: bool, title: bool):
    def _fn(_img, screen, element):
        if screen == "Enhancement" and element == "terminalMenu":
            return {"found": menu, "x": 0.92, "y": 0.90, "score": 0.99 if menu else 0.1}
        if screen == "Enhancement" and element == "terminalTitle":
            return {"found": title, "x": 0.08, "y": 0.06, "score": 0.99 if title else 0.1}
        return {"found": False}

    return _fn


def test_reads_ap_storm_pods_and_master_level_on_cn_terminal():
    img = np.zeros((1080, 1920, 3), dtype=np.uint8)
    ocr = _ocr_stub(
        {
            (HUD_BAR_REGION["x"], HUD_BAR_REGION["y"]): [
                ("行动力149/149", 0.984),
                ("3/9", 0.990),
            ],
            (LEVEL_REGION["x"], LEVEL_REGION["y"]): [("等级 186/190", 0.998)],
        }
    )
    res = read_cn_terminal_hud(img, ocr, _find_stub(True, True))
    assert res["onTerminal"] is True
    assert res["apCurrent"] == 149
    assert res["apMax"] == 149
    assert res["stormPods"] == 3
    assert res["stormPodsMax"] == 9
    assert res["masterLevel"] == 186
    assert res["masterLevelCap"] == 190
    assert "AP 149/149" in res["evidence"]
    assert "风暴罐 3/9" in res["evidence"]


def test_supports_overflow_ap_and_accounts_without_storm_pods():
    img = np.zeros((1080, 1920, 3), dtype=np.uint8)
    ocr = _ocr_stub(
        {
            (HUD_BAR_REGION["x"], HUD_BAR_REGION["y"]): [("行动力 328/145", 0.99)],
            (LEVEL_REGION["x"], LEVEL_REGION["y"]): [("等级140/170", 0.98)],
        }
    )
    res = read_cn_terminal_hud(img, ocr, _find_stub(True, False))
    assert res["onTerminal"] is True
    assert res["apCurrent"] == 328
    assert res["apMax"] == 145
    assert res["stormPods"] is None
    assert res["stormPodsMax"] is None
    assert res["masterLevel"] == 140


def test_rejects_non_terminal_frames_and_low_confidence_digits():
    img = np.zeros((1080, 1920, 3), dtype=np.uint8)
    ocr_non_terminal = _ocr_stub(
        {
            (HUD_BAR_REGION["x"], HUD_BAR_REGION["y"]): [("149/149", 0.95)],
            (LEVEL_REGION["x"], LEVEL_REGION["y"]): [],
        }
    )
    res = read_cn_terminal_hud(img, ocr_non_terminal, _find_stub(False, False))
    assert res["onTerminal"] is False
    assert "菜单按钮相似度" in res["evidence"]
    assert "读到「149/149」" in res["evidence"]
    assert res["apCurrent"] is None
    assert res["stormPods"] is None

    ocr_noisy = _ocr_stub(
        {
            (HUD_BAR_REGION["x"], HUD_BAR_REGION["y"]): [
                ("行动力", 0.98),
                ("149/149", 0.40),
                ("99/999", 0.99),
            ],
            (LEVEL_REGION["x"], LEVEL_REGION["y"]): [("等级", 0.95)],
        }
    )
    res2 = read_cn_terminal_hud(img, ocr_noisy, _find_stub(True, True))
    assert res2["onTerminal"] is True
    assert res2["apCurrent"] is None
    assert res2["stormPods"] is None


def test_recovers_storm_pods_from_scale2_slash_confusion_and_sorts_level_fragments():
    img = np.zeros((1080, 1920, 3), dtype=np.uint8)
    storm_box = {"x": 0.271, "y": 0.917, "w": 0.031, "h": 0.039}
    ap_box = {"x": 0.134, "y": 0.915, "w": 0.118, "h": 0.043}

    def _ocr(_img, region, scale=1.0):
        key = (round(region["x"], 3), round(region["y"], 3))
        if key == (HUD_BAR_REGION["x"], HUD_BAR_REGION["y"]):
            if scale >= 2.4:
                # Reproduces live PP-OCRv6 180-deg flip of "7/9" -> "61L" at scale=2.5.
                return {
                    "fragments": [
                        {"text": "行动力150/150", "region": ap_box, "ocrConfidence": 0.999},
                        {"text": "61L", "region": storm_box, "ocrConfidence": 0.772},
                    ]
                }
            # At scale=2.0, upright orientation reads "7/9" with steep slash as "719".
            return {
                "fragments": [
                    {"text": "行动力150/150", "region": ap_box, "ocrConfidence": 0.999},
                    {"text": "719", "region": storm_box, "ocrConfidence": 0.998},
                ]
            }
        if key == (LEVEL_REGION["x"], LEVEL_REGION["y"]):
            # Unsorted y-order from live PP-OCRv6: "187" before "等级" before "/190".
            return {
                "fragments": [
                    {"text": "187", "region": {"x": 0.193, "y": 0.835, "w": 0.070, "h": 0.067}, "ocrConfidence": 0.999},
                    {"text": "等级", "region": {"x": 0.160, "y": 0.854, "w": 0.043, "h": 0.041}, "ocrConfidence": 0.999},
                    {"text": "/190", "region": {"x": 0.247, "y": 0.851, "w": 0.050, "h": 0.050}, "ocrConfidence": 0.981},
                ]
            }
        return {"fragments": []}

    res = read_cn_terminal_hud(img, _ocr, _find_stub(True, True))
    assert res["onTerminal"] is True
    assert res["apCurrent"] == 150
    assert res["apMax"] == 150
    assert res["stormPods"] == 7
    assert res["stormPodsMax"] == 9
    assert res["masterLevel"] == 187
    assert res["masterLevelCap"] == 190
    assert "风暴罐 7/9" in res["evidence"]
    assert "等级 187/190" in res["evidence"]


def test_storm_slash_confusion_rejects_invalid_bounds_low_conf_or_wrong_position():
    img = np.zeros((1080, 1920, 3), dtype=np.uint8)
    ap_frag = {"text": "行动力150/150", "region": {"x": 0.134, "y": 0.915, "w": 0.118, "h": 0.043}, "ocrConfidence": 0.999}
    storm_box = {"x": 0.271, "y": 0.917, "w": 0.031, "h": 0.039}
    bad_cases = [
        {"text": "817", "region": storm_box, "ocrConfidence": 0.99},  # cur > cap
        {"text": "712", "region": storm_box, "ocrConfidence": 0.99},  # cap < 3
        {"text": "150", "region": storm_box, "ocrConfidence": 0.99},  # not slash-like & cap < 3
        {"text": "719", "region": storm_box, "ocrConfidence": 0.82},  # below 0.90 fallback conf
        {"text": "719", "region": {"x": 0.180, "y": 0.917, "w": 0.031, "h": 0.039}, "ocrConfidence": 0.99},  # wrong x
    ]
    for bad in bad_cases:
        def _ocr(_img, region, scale=1.0, frag=bad):
            key = (round(region["x"], 3), round(region["y"], 3))
            if key == (HUD_BAR_REGION["x"], HUD_BAR_REGION["y"]):
                return {"fragments": [ap_frag, frag]}
            return {"fragments": [{"text": "等级187/190", "ocrConfidence": 0.99}]}

        res = read_cn_terminal_hud(img, _ocr, _find_stub(True, True))
        assert res["stormPods"] is None, f"must reject {bad}"


def test_repl_read_cn_terminal_hud_uses_named_element_lookup_without_crashing():
    """Guard against wiring `_find_element` instead of `_find_element_by_name` in cv.py REPL."""
    commands = [
        {
            "id": 1,
            "cmd": "load_templates",
            "dir": str(SERVERS_DIR / "shared" / "templates"),
            "append": False,
        },
        {
            "id": 2,
            "cmd": "load_templates",
            "dir": str(SERVERS_DIR / "cn" / "templates"),
            "append": True,
        },
        {
            "id": 3,
            "cmd": "load_config",
            "path": str(SERVERS_DIR / "shared" / "cv.json"),
            "merge": False,
        },
        {
            "id": 4,
            "cmd": "load_config",
            "path": str(SERVERS_DIR / "cn" / "cv.json"),
            "merge": True,
        },
        {"id": 5, "cmd": "set_server", "server": "CN"},
        {"id": 6, "cmd": "read_cn_terminal_hud", "imagePath": str(TERMINAL_FIXTURE)},
        {"id": 7, "cmd": "ping"},
        {"cmd": "quit"},
    ]
    env = dict(os.environ)
    env["PYTHONPATH"] = str(REPO_ROOT / "sidecar" / "cv-code")
    proc = subprocess.run(
        [sys.executable, "-m", "mash_cv"],
        input="\n".join(json.dumps(c) for c in commands) + "\n",
        capture_output=True,
        text=True,
        timeout=60,
        env=env,
    )
    assert proc.returncode == 0, f"sidecar crashed: {proc.stderr}"
    responses = [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]
    by_id = {resp["id"]: resp for resp in responses if "id" in resp}
    hud = by_id[6]
    assert "error" not in hud, f"unexpected sidecar error: {hud}"
    assert hud["onTerminal"] is True
    assert "evidence" in hud
    assert by_id[7]["ok"] is True


def test_template_request_surfaces_internal_error_instead_of_killing_repl(capsys):
    with cv_mod._template_request({"id": 42, "cmd": "read_cn_terminal_hud"}):
        raise TypeError("simulated signature mismatch")
    captured = capsys.readouterr()
    assert json.loads(captured.out.strip()) == {
        "id": 42,
        "error": "sidecar internal error (TypeError): simulated signature mismatch",
    }
    assert "TypeError: simulated signature mismatch" in captured.err


def test_find_cn_terminal_banner_badges_on_real_grand_terminal_fixture():
    import cv2

    img = cv2.imread(str(GRAND_TERMINAL_FIXTURE))
    assert img is not None
    result = find_cn_terminal_banner_badges(img)
    badges = result["badges"]
    # grand-terminal.png has exactly one unread (1) badge on 迦勒底之门 at (0.942, 0.406)
    # and must ignore the red 冠位戴冠战 banner and yellow Ordeal Call IV banner.
    assert len(badges) == 1, f"unexpected badges: {badges}"
    b = badges[0]
    assert b["suspect"] is False
    assert 0.935 <= b["x"] <= 0.950
    assert 0.390 <= b["y"] <= 0.420
    assert b["circularity"] >= 0.78

    # cn_enhancement/terminal.png has no unread badges in the visible Terminal strip -> 0.
    clean_img = cv2.imread(str(TERMINAL_FIXTURE))
    assert clean_img is not None
    assert find_cn_terminal_banner_badges(clean_img)["badges"] == []


def test_find_cn_terminal_banner_badges_synthetic_cleared_multi_res_and_suspect():
    import cv2

    # 1. Pure cleared canvas (including red/yellow banner borders left of x=0.920) -> 0 badges.
    blank = np.full((1080, 1920, 3), 235, dtype=np.uint8)
    # Draw red banner right border at x=0.900..0.918 (must not false-trigger).
    cv2.rectangle(blank, (1728, 250), (1762, 420), (20, 60, 230), -1)
    assert find_cn_terminal_banner_badges(blank)["badges"] == []

    # 2. Multi-resolution (720p, 1080p, 1440p) with two white-bordered orange badges.
    for w, h in [(1280, 720), (1920, 1080), (2560, 1440)]:
        canvas = np.full((h, w, 3), 235, dtype=np.uint8)
        for cy_norm, label in [(0.25, "10"), (0.58, "4")]:
            cx, cy = int(round(0.942 * w)), int(round(cy_norm * h))
            r_outer = int(round(0.031 * h))
            r_inner = int(round(0.026 * h))
            cv2.circle(canvas, (cx, cy), r_outer, (255, 255, 255), -1)
            cv2.circle(canvas, (cx, cy), r_inner, (25, 110, 240), -1)
            cv2.putText(
                canvas,
                label,
                (cx - int(r_inner * 0.65), cy + int(r_inner * 0.35)),
                cv2.FONT_HERSHEY_SIMPLEX,
                h / 1080.0 * 0.9,
                (255, 255, 255),
                max(2, int(round(3 * h / 1080.0))),
            )
        found = find_cn_terminal_banner_badges(canvas)["badges"]
        assert len(found) == 2, f"failed at {w}x{h}: {found}"
        assert abs(found[0]["y"] - 0.25) < 0.02
        assert abs(found[1]["y"] - 0.58) < 0.02
        assert all(not b["suspect"] for b in found)

    # 3. Fail-safe: irregular orange blob inside core column x=[0.926..0.960] -> suspect=True.
    weird = np.full((1080, 1920, 3), 235, dtype=np.uint8)
    cv2.rectangle(weird, (1792, 500), (1835, 535), (25, 110, 240), -1)
    suspects = find_cn_terminal_banner_badges(weird)["badges"]
    assert len(suspects) == 1
    assert suspects[0]["suspect"] is True


def test_repl_find_cn_terminal_banner_badges_command():
    commands = [
        {"id": 1, "cmd": "find_cn_terminal_banner_badges", "imagePath": str(GRAND_TERMINAL_FIXTURE)},
        {"cmd": "quit"},
    ]
    env = dict(os.environ)
    env["PYTHONPATH"] = str(REPO_ROOT / "sidecar" / "cv-code")
    proc = subprocess.run(
        [sys.executable, "-m", "mash_cv"],
        input="\n".join(json.dumps(c) for c in commands) + "\n",
        capture_output=True,
        text=True,
        timeout=30,
        env=env,
    )
    assert proc.returncode == 0, f"sidecar crashed: {proc.stderr}"
    responses = [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]
    res = next(r for r in responses if r.get("id") == 1)
    assert "error" not in res
    assert len(res["badges"]) == 1
    assert res["badges"][0]["suspect"] is False


def test_inverted_zero_and_unclear_slot_are_never_locked():
    import cv2
    img = np.zeros((1058, 1909, 3), dtype=np.uint8)
    img[960:1032, 252:585] = cv2.imread(str(GRAND_TERMINAL_FIXTURE.with_name("archer-vii-hud.png")))
    ap = dict(text="行动力66/140", ocrConfidence=.99, region=dict(x=.136))
    rows = [ap, dict(text="610", ocrConfidence=.83, region=dict(x=.27, w=.035))]

    def read():
        return read_cn_terminal_hud(img, lambda *a, **kw: {"fragments": rows}, _find_stub(True, True))

    assert (read()["stormPodsSlotState"], read()["stormPods"]) == ("present", 0)
    rows.pop()
    # The icon alone can revoke a lock but cannot supply a stock count.
    for frame in (img, cv2.resize(img, (1920, 1080)), cv2.resize(img, (1280, 720))):
        result = read_cn_terminal_hud(frame, lambda *a, **kw: {"fragments": rows}, _find_stub(True, True))
        assert (result["stormPodsSlotState"], result["stormPods"]) == ("present", None)
    img[962:1032, 480:580] = cv2.GaussianBlur(img[962:1032, 480:580], (33, 33), 0)
    assert read()["stormPodsSlotState"] == "unknown"
    # Clear, unobstructed background beside the sharp AP reading.
    img[968:1027, 480:580] = np.arange(75, 175, dtype=np.uint8)[None, :, None]
    assert read()["stormPodsSlotState"] == "absent"
    img[968:1027, 480:580] = 0
    assert read()["stormPodsSlotState"] == "unknown"
    assert read_cn_terminal_hud(img, _ocr_stub({}), _find_stub(False, False))["stormPodsSlotState"] == "unknown"


def test_real_zero_of_nine_hud_pixels_at_source_and_1080p():
    import cv2
    img = np.zeros((1058, 1909, 3), np.uint8)
    img[960:1032, 252:585] = cv2.imread(str(GRAND_TERMINAL_FIXTURE.with_name("archer-vii-hud.png")))
    cv_mod._set_server("CN")
    for frame in (img, cv2.resize(img, (1920, 1080))):
        result = read_cn_terminal_hud(frame, cv_mod._ocr_region, _find_stub(True, True))
        assert result["stormPodsSlotState"] == "present"
        assert (result["stormPods"], result["stormPodsMax"]) == (0, 9)
