"""End-to-end real-screenshot regression suite using REAL PP-OCRv6 and production CV detectors.

Every case in `tests/test_data/real_feedback/cases.json` comes from a real sanitized
game frame stored strictly under `tests/test_data/real_feedback/images/` and runs
against real OpenCV templates + real RapidOCR (PP-OCRv6) rather than mocked OCR lambdas.
"""

from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import sys

import cv2
import numpy as np
from PIL import Image
import pytest

from mash_cv import runtime
from mash_cv import cn_activity, cn_free_quest, cn_story_quest, cv
from mash_cv.host.io import read_image


TESTS_DIR = Path(__file__).resolve().parent
REPO_ROOT = TESTS_DIR.parents[2]
REAL_FEEDBACK_DIR = TESTS_DIR / "test_data" / "real_feedback"
IMAGES_DIR = REAL_FEEDBACK_DIR / "images"
CASES_PATH = REAL_FEEDBACK_DIR / "cases.json"
INGEST_SCRIPT = REPO_ROOT / "scripts" / "shared" / "ingest-feedback-screenshot.py"

CASES_DATA = json.loads(CASES_PATH.read_text(encoding="utf-8"))
CASES = CASES_DATA["cases"]


def _load_ingest_module():
    spec = importlib.util.spec_from_file_location("ingest_feedback_screenshot", INGEST_SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def _extract_row_quantity(result: dict, label: str, *, min_conf: float = 0.88) -> int:
    """Row-aligned independent integer extractor matching `test_cn_activity_costs.py`.

    Prevents substring false passes (e.g. `"0"` matching `"40"`) by requiring
    an exact standalone ASCII integer fragment strictly to the right of `label`
    on the same horizontal band.
    """
    canonical = lambda text: "".join(c for c in text if c.isalnum())
    label_rows = [r for r in result["fragments"] if canonical(r["text"]) == label]
    assert len(label_rows) == 1, f"expected exactly 1 label {label!r}, got {label_rows}"
    row = label_rows[0]
    assert float(row["ocrConfidence"]) >= min_conf, row
    box = row["region"]
    matches = [
        r
        for r in result["fragments"]
        if r["text"].isascii()
        and r["text"].isdigit()
        and float(r["ocrConfidence"]) >= min_conf
        and float(r["region"]["x"]) > float(box["x"]) + float(box["w"])
        and float(r["region"]["h"]) <= float(box["h"]) * 1.6
        and abs(
            float(r["region"]["y"])
            + float(r["region"]["h"]) / 2.0
            - float(box["y"])
            - float(box["h"]) / 2.0
        )
        <= float(box["h"]) * 0.4
    ]
    assert len(matches) == 1, f"expected 1 aligned integer for {label!r}, got {matches}"
    return int(matches[0]["text"])


@pytest.fixture(scope="module")
def real_cn_cv_env():
    prior_server = runtime._current_server
    prior_ocr = runtime._ocr_engine
    prior_templates = dict(runtime.templates)
    prior_masks = dict(runtime.template_masks)
    prior_static_keys = set(runtime.static_template_keys)
    prior_template_dirs = list(runtime.template_dirs)
    prior_templates_dir = runtime.templates_dir
    prior_source_paths = dict(runtime._template_source_paths)
    prior_icon_sigs = dict(runtime._icon_color_sig)
    prior_config = runtime.config

    try:
        # Isolate OCR instance created by this module without tearing down a pre-existing one.
        runtime._ocr_engine = None
        cv._set_server("CN")
        cv._load_templates(str(REPO_ROOT / "src-tauri/resources/servers/shared/templates"))
        cv._load_templates(str(REPO_ROOT / "src-tauri/resources/servers/cn/templates"), append=True)
        cv._load_config(str(REPO_ROOT / "src-tauri/resources/servers/shared/cv.json"))
        cv._load_config(str(REPO_ROOT / "src-tauri/resources/servers/cn/cv.json"), merge=True)
        yield
    finally:
        cv._release_ocr("real-feedback-regression-complete")
        runtime._ocr_engine = prior_ocr
        runtime._current_server = prior_server
        runtime.templates.clear()
        runtime.templates.update(prior_templates)
        runtime.template_masks.clear()
        runtime.template_masks.update(prior_masks)
        runtime.static_template_keys.clear()
        runtime.static_template_keys.update(prior_static_keys)
        runtime.template_dirs[:] = prior_template_dirs
        runtime.templates_dir = prior_templates_dir
        runtime._template_source_paths.clear()
        runtime._template_source_paths.update(prior_source_paths)
        runtime._icon_color_sig.clear()
        runtime._icon_color_sig.update(prior_icon_sigs)
        runtime.config = prior_config


def _real_ocr(img: np.ndarray, region: dict, **kwargs) -> dict:
    return cv._ocr_region(img, region, **kwargs)


def test_real_feedback_fixture_hygiene_and_privacy_invariants():
    mod = _load_ingest_module()
    assert len(CASES) >= 14
    seen_ids: set[str] = set()
    referenced_images: set[Path] = set()
    resolved_images_dir = IMAGES_DIR.resolve()

    for case in CASES:
        cid = mod.validate_case_id(case["id"])
        mod.validate_kind(case["kind"])
        assert cid not in seen_ids, f"duplicate case id: {cid}"
        seen_ids.add(cid)
        assert case.get("issue"), f"missing issue provenance for {cid}"
        assert case.get("usesRealOcr") is True, f"case {cid} must explicitly declare usesRealOcr=true"

        img_path = (REAL_FEEDBACK_DIR / case["image"]).resolve()
        # Every case image MUST reside inside real_feedback/images/ (no cross-dir escape).
        img_path.relative_to(resolved_images_dir)
        assert img_path.is_file(), f"missing fixture image for {cid}: {img_path}"
        referenced_images.add(img_path)

        assert img_path.stat().st_size <= 320 * 1024, (
            f"Fixture {img_path.name} exceeds 320KB budget: {img_path.stat().st_size} bytes"
        )
        with Image.open(img_path) as im:
            assert len(im.getexif()) == 0, f"EXIF metadata must be stripped from {img_path.name}"

        img = read_image(str(img_path))
        assert img is not None and img.shape[0] > 0 and img.shape[1] > 0

        # Pixel-verify every declared redaction mask actually hides content with uniform dark fill.
        h, w = img.shape[:2]
        for box in case.get("sanitizedMasks", []):
            x0, y0, x1, y1 = box
            ix0 = max(0, min(w - 1, int(round(x0 * w)) + 2))
            iy0 = max(0, min(h - 1, int(round(y0 * h)) + 2))
            ix1 = max(ix0 + 1, min(w, int(round(x1 * w)) - 2))
            iy1 = max(iy0 + 1, min(h, int(round(y1 * h)) - 2))
            patch = img[iy0:iy1, ix0:ix1]
            assert float(patch.mean()) < 45.0, f"mask {box} in {cid} is not dark redacted"
            assert float(patch.std()) < 12.0, f"mask {box} in {cid} is not uniform redacted"

    # No orphan unreferenced images sitting anywhere inside real_feedback/images/ (recursive).
    on_disk = {p.resolve() for p in IMAGES_DIR.rglob("*") if p.is_file()}
    assert on_disk == referenced_images, f"unreferenced images: {on_disk - referenced_images}"


@pytest.mark.parametrize("case", CASES, ids=lambda c: c["id"])
def test_real_feedback_case_end_to_end(case: dict, real_cn_cv_env):
    img_path = (REAL_FEEDBACK_DIR / case["image"]).resolve()
    img = read_image(str(img_path))
    assert img is not None, f"unreadable fixture: {img_path}"

    kind = case["kind"]
    exp = case["expected"]

    if kind == "ooku_no_skip_dialogue":
        dialogue = cv._find_element_by_name(img, "InterludeStory", "dialogue")
        skip = cv._find_element_by_name(img, "InterludeStory", "skip")
        body = _real_ocr(img, {"x": 0.05, "y": 0.72, "w": 0.85, "h": 0.25})
        joined = "".join(f["text"].replace(" ", "") for f in body["fragments"])
        assert dialogue["found"] is exp["dialogueTemplateFound"], dialogue
        assert dialogue["score"] >= exp["dialogueMinScore"], dialogue
        assert skip["found"] is exp["skipTemplateFound"], skip
        for token in exp["bodyContains"]:
            assert token in joined, f"expected {token!r} in real OCR {joined!r}"

    elif kind == "safety_dialog_ocr":
        res = _real_ocr(img, case["region"])
        min_conf = float(exp.get("minConfidence", 0.75))
        joined = "".join(
            f["text"].replace(" ", "")
            for f in res["fragments"]
            if float(f.get("ocrConfidence", 0.0)) >= min_conf
        )
        for token in exp["containsAll"]:
            assert token in joined, f"safety keyword {token!r} missing from real OCR {joined!r}"

    elif kind == "cn_story_and_free_quest":
        story = cn_story_quest.read_cn_story_list(img, _real_ocr)
        assert story["rows"], f"expected story row in {case['id']}"
        row = story["rows"][0]
        assert exp["storyTitleContains"] in row["title"], row
        assert row["ap"] == exp["storyAp"], row
        assert row["isFreeQuest"] is exp["isFreeQuest"], row

        header_frags = _real_ocr(img, {"x": 0.45, "y": 0.14, "w": 0.50, "h": 0.25})["fragments"]
        title_region = next(
            f["region"] for f in header_frags if case["titleMatch"] in f["text"]
        )
        fq = cn_free_quest.read_cn_free_quest(img, title_region, _real_ocr)
        assert fq["ap"] == exp["freeQuestAp"], fq
        assert fq["rewardClaimed"] is exp["rewardClaimed"], fq
        assert fq["firstClearCrystal"] is exp["firstClearCrystal"], fq
        assert (fq["progress"], fq["total"]) == (exp["progress"], exp["total"]), fq

    elif kind == "cn_free_quest_only":
        frags = _real_ocr(img, case["titleSearchRegion"])["fragments"]
        title_region = next(
            f["region"] for f in frags if case["titleMatch"] in f["text"]
        )
        fq = cn_free_quest.read_cn_free_quest(img, title_region, _real_ocr)
        assert fq["rewardClaimed"] is exp["rewardClaimed"], fq
        if "firstClearCrystal" in exp:
            assert fq["firstClearCrystal"] is exp["firstClearCrystal"], fq
        assert (fq["progress"], fq["total"]) == (exp["progress"], exp["total"]), fq
        assert fq["ap"] == exp["freeQuestAp"], fq

    elif kind == "cn_story_list_empty":
        story = cn_story_quest.read_cn_story_list(img, _real_ocr)
        assert len(story["rows"]) == exp["rowCount"], story
        notice = _real_ocr(img, case["lockNoticeRegion"])
        joined = "".join(f["text"].replace(" ", "") for f in notice["fragments"])
        assert exp["lockNoticeContains"] in joined, joined

    elif kind == "cn_story_list_rows":
        story = cn_story_quest.read_cn_story_list(img, _real_ocr)
        rows = story["rows"]
        assert len(rows) == exp["rowCount"], rows
        if exp.get("allZeroAp"):
            assert all(r["ap"] == 0 for r in rows), rows
        if "ap" in exp:
            assert [r["ap"] for r in rows] == exp["ap"], rows
        for idx in exp.get("restrictedIndices", []):
            assert rows[idx].get("restricted") is True, rows[idx]
        if "progress" in exp:
            assert [[r["progress"], r["total"]] for r in rows] == exp["progress"], rows
            assert not any(r["cleared"] for r in rows), rows

    elif kind == "cn_map_badges":
        badges = cn_story_quest.find_cn_map_spot_badges(img)
        assert len(badges) >= exp["minBadgeCount"], badges
        lo_x, hi_x = exp["badgeXRange"]
        lo_y, hi_y = exp["badgeYRange"]
        assert any(lo_x <= b["badgeX"] <= hi_x and lo_y <= b["badgeY"] <= hi_y for b in badges), badges
        header = _real_ocr(img, case["headerRegion"])
        joined = "".join(f["text"].replace(" ", "") for f in header["fragments"])
        assert exp["headerContains"] in joined, joined

    elif kind == "cn_map_next_and_badges":
        badges = cn_story_quest.find_cn_map_spot_badges(img)
        marker = cn_story_quest.find_cn_map_next_marker(img)
        assert len(badges) >= exp["minBadgeCount"], badges
        assert marker["found"] is exp["nextFound"], marker
        assert marker["score"] >= exp["minNextScore"], marker
        header = _real_ocr(img, case["headerRegion"])
        joined = "".join(f["text"].replace(" ", "") for f in header["fragments"])
        assert exp["headerContains"] in joined, joined
        if "spotRegion" in case:
            spot_ocr = _real_ocr(img, case["spotRegion"])
            min_conf = float(exp.get("spotMinConfidence", 0.85))
            spot_texts = [
                f["text"].replace(" ", "")
                for f in spot_ocr["fragments"]
                if float(f.get("ocrConfidence", 0.0)) >= min_conf
            ]
            assert any(
                token in text
                for text in spot_texts
                for token in exp["spotContainsAny"]
            ), f"expected one of {exp['spotContainsAny']} in {spot_ocr}"

    elif kind == "cn_activity_cost_dialog":
        ocr_kwargs = {"scale": case["ocrScale"]} if "ocrScale" in case else {}
        raw = _real_ocr(img, case["region"], **ocr_kwargs)
        # Ensure dialog button "任务开始" is in the OCR pass so complete_cost_rows genuinely executes.
        assert any("任务开始" in f["text"].replace(" ", "") for f in raw["fragments"]), raw
        res = cn_activity.complete_titles(img, raw, _real_ocr, target_title=case.get("targetTitle"))
        res = cn_activity.complete_cost_rows(img, res, _real_ocr)
        joined_titles = "".join(
            c for f in res["fragments"] for c in f["text"] if c.isalnum()
        )
        for token in exp["titleContainsAll"]:
            assert token in joined_titles, f"missing title {token!r} in {joined_titles!r}"
        assert _extract_row_quantity(res, "AP消耗") == exp["apCost"], res
        assert _extract_row_quantity(res, "风暴罐消耗") == exp["stormPodCost"], res
        assert _extract_row_quantity(res, "风暴罐持有") == exp["stormPodStock"], res
        for forbidden in exp.get("forbidMergedTokens", []):
            assert not any(r["text"] == forbidden for r in res["fragments"]), res

    elif kind == "cn_activity_list":
        res = cn_activity.complete_titles(img, _real_ocr(img, case["region"]), _real_ocr)
        titles = [
            f["text"]
            for f in res["fragments"]
            if "冠位" in f["text"] or "钻研" in f["text"] or "认定" in f["text"]
        ]
        assert len(titles) >= exp["minTitleCount"], titles
        joined = " ".join(titles)
        for token in exp["joinedContainsAll"]:
            assert token in joined, joined

    else:
        raise AssertionError(f"Unsupported regression case kind: {kind!r}")


_CASES_BY_ID = {c["id"]: c for c in CASES}


@pytest.mark.parametrize("width", [1280, 1600, 1920, 2560])
@pytest.mark.parametrize(
    "case_id",
    [
        "cn_revive_retreat_confirm_dialog_real",
        "cn_lb5_olympus_frontline_underground_0ap_real",
        "cn_oc3_non_zero_ap_free_quest_real",
    ],
)
def test_real_feedback_multi_resolution_golden_matrix(case_id: str, width: int, real_cn_cv_env):
    """Replay representative real sanitized fixtures across common emulator resolutions
    (720p, 900p LDPlayer, 1080p Full HD, 1440p QHD) to prevent resolution-only OCR regressions.
    """
    case = _CASES_BY_ID[case_id]
    img_path = (REAL_FEEDBACK_DIR / case["image"]).resolve()
    raw = read_image(str(img_path))
    assert raw is not None, f"unreadable fixture: {img_path}"
    height = width * 9 // 16
    img = cv2.resize(raw, (width, height), interpolation=cv2.INTER_AREA if width < raw.shape[1] else cv2.INTER_LINEAR)
    exp = case["expected"]

    if case["kind"] == "safety_dialog_ocr":
        res = _real_ocr(img, case["region"])
        min_conf = float(exp.get("minConfidence", 0.75))
        joined = "".join(
            f["text"].replace(" ", "")
            for f in res["fragments"]
            if float(f.get("ocrConfidence", 0.0)) >= min_conf
        )
        for token in exp["containsAll"]:
            assert token in joined, f"[{width}x{height}] safety keyword {token!r} missing from {joined!r}"
    elif case["kind"] == "cn_free_quest_only":
        frags = _real_ocr(img, case["titleSearchRegion"])["fragments"]
        title_region = next(
            f["region"] for f in frags if case["titleMatch"] in f["text"]
        )
        fq = cn_free_quest.read_cn_free_quest(img, title_region, _real_ocr)
        assert fq["ap"] == exp["freeQuestAp"], (width, fq)
        assert fq["rewardClaimed"] is exp["rewardClaimed"], (width, fq)
        assert fq["firstClearCrystal"] is exp["firstClearCrystal"], (width, fq)
        assert (fq["progress"], fq["total"]) == (exp["progress"], exp["total"]), (width, fq)
    elif case["kind"] == "cn_story_and_free_quest":
        story = cn_story_quest.read_cn_story_list(img, _real_ocr)
        assert story["rows"], f"[{width}x{height}] expected story row"
        row = story["rows"][0]
        assert exp["storyTitleContains"] in row["title"], (width, row)
        assert row["ap"] == exp["storyAp"], (width, row)
        assert row["isFreeQuest"] is exp["isFreeQuest"], (width, row)
        header_frags = _real_ocr(img, {"x": 0.45, "y": 0.14, "w": 0.50, "h": 0.25})["fragments"]
        title_region = next(
            f["region"] for f in header_frags if case["titleMatch"] in f["text"]
        )
        fq = cn_free_quest.read_cn_free_quest(img, title_region, _real_ocr)
        assert fq["ap"] == exp["freeQuestAp"], (width, fq)
        assert fq["rewardClaimed"] is exp["rewardClaimed"], (width, fq)
        assert fq["firstClearCrystal"] is exp["firstClearCrystal"], (width, fq)
        assert (fq["progress"], fq["total"]) == (exp["progress"], exp["total"]), (width, fq)
    else:
        raise AssertionError(f"Unhandled matrix kind: {case['kind']!r}")


def test_ocr_region_min_score_zero_retains_low_confidence_danger_fragments(monkeypatch, tmp_path):
    """B1 regression: `_handle_ocr_region` without `minScore` leaves RapidOCR at
    its default `text_score=0.50` (dropping 0.40 fragments), whereas explicit
    `minScore=0.0` (used by `cn_nav::probe_cn_modal_with_fragments` safety rescan)
    must forward `text_score=0.0` without treating `0.0` as falsy."""

    calls: list[object] = []

    class _StubRapidOcr:
        def __call__(self, _crop, *, text_score=None):
            calls.append(text_score)
            threshold = 0.50 if text_score is None else float(text_score)
            rows = [
                ([[10, 10], [100, 10], [100, 40], [10, 40]], "玩法说明", 0.96),
                ([[10, 80], [150, 80], [150, 110], [10, 110]], "消耗圣晶石", 0.40),
                ([[40, 180], [120, 180], [120, 210], [40, 210]], "关闭", 0.97),
            ]
            return ([r for r in rows if r[2] >= threshold], None)

    monkeypatch.setattr(runtime, "_get_ocr", lambda: _StubRapidOcr())
    frame_path = tmp_path / "modal.png"
    frame = np.zeros((300, 400, 3), dtype=np.uint8)
    frame[10:40, 10:100] = 255
    cv2.imwrite(str(frame_path), frame)
    region = {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0}

    default_res = cv._handle_ocr_region({"imagePath": str(frame_path), "region": region})
    default_texts = [f["text"] for f in default_res["fragments"]]
    assert "玩法说明" in default_texts and "关闭" in default_texts
    assert "消耗圣晶石" not in default_texts

    safety_res = cv._handle_ocr_region(
        {"imagePath": str(frame_path), "region": region, "minScore": 0.0}
    )
    safety_texts = [f["text"] for f in safety_res["fragments"]]
    assert "消耗圣晶石" in safety_texts
    assert calls == [None, 0.0]


def test_row_quantity_extractor_rejects_missing_zero_and_merged_tokens():
    """Negative test proving `_extract_row_quantity` cannot false-pass when '0' disappears."""
    base_fragments = [
        {"text": "AP 消耗：", "ocrConfidence": 0.99, "region": {"x": 0.39, "y": 0.37, "w": 0.10, "h": 0.04}},
        {"text": "40", "ocrConfidence": 0.99, "region": {"x": 0.57, "y": 0.37, "w": 0.04, "h": 0.04}},
        {"text": "风暴罐消耗：", "ocrConfidence": 0.99, "region": {"x": 0.45, "y": 0.49, "w": 0.12, "h": 0.04}},
        {"text": "风暴罐持有：", "ocrConfidence": 0.99, "region": {"x": 0.45, "y": 0.54, "w": 0.12, "h": 0.04}},
        {"text": "9", "ocrConfidence": 0.99, "region": {"x": 0.63, "y": 0.54, "w": 0.02, "h": 0.04}},
    ]
    # 1. Missing standalone "0" MUST fail even though "40" contains "0".
    with pytest.raises(AssertionError):
        _extract_row_quantity({"fragments": base_fragments}, "风暴罐消耗")

    # 2. Merged "09" spanning both rows (tall bbox) MUST fail.
    merged = list(base_fragments) + [
        {"text": "09", "ocrConfidence": 0.96, "region": {"x": 0.63, "y": 0.49, "w": 0.03, "h": 0.09}},
    ]
    with pytest.raises(AssertionError):
        _extract_row_quantity({"fragments": merged}, "风暴罐消耗")

    # 3. Duplicate label rows MUST be rejected (aligned with production Rust).
    dup_label = list(base_fragments) + [
        {"text": "风暴罐消耗：", "ocrConfidence": 0.99, "region": {"x": 0.45, "y": 0.60, "w": 0.12, "h": 0.04}},
        {"text": "0", "ocrConfidence": 0.99, "region": {"x": 0.63, "y": 0.49, "w": 0.02, "h": 0.04}},
    ]
    with pytest.raises(AssertionError):
        _extract_row_quantity({"fragments": dup_label}, "风暴罐消耗")

    # 4. Genuine aligned "0" passes with exact value 0.
    genuine = list(base_fragments) + [
        {"text": "0", "ocrConfidence": 0.99, "region": {"x": 0.63, "y": 0.49, "w": 0.02, "h": 0.04}},
    ]
    assert _extract_row_quantity({"fragments": genuine}, "AP消耗") == 40
    assert _extract_row_quantity({"fragments": genuine}, "风暴罐消耗") == 0
    assert _extract_row_quantity({"fragments": genuine}, "风暴罐持有") == 9


def test_ingest_feedback_screenshot_guards_paths_masks_and_transactions(tmp_path: Path, monkeypatch):
    mod = _load_ingest_module()
    raw_path = tmp_path / "raw_with_exif.jpg"
    im = Image.fromarray(np.full((720, 1280, 3), 200, dtype=np.uint8), mode="RGB")
    exif = Image.Exif()
    exif[271] = "PrivateCameraBrand"
    im.save(raw_path, format="JPEG", exif=exif)

    images_dir = tmp_path / "images"
    cases_file = tmp_path / "cases.json"

    # 1. Reject invalid case IDs, unknown kinds, out-of-library output, and input==output upfront.
    with pytest.raises(ValueError):
        mod.validate_case_id("../escape")
    with pytest.raises(ValueError):
        mod.validate_kind("nonexistent_kind")
    escaped_out = tmp_path / "outside.jpg"
    with pytest.raises(ValueError):
        mod._validate_register_paths(raw_path, escaped_out, cases_file, images_dir, case_id="sample_case")
    assert not escaped_out.exists()
    with pytest.raises(ValueError):
        mod.sanitize_screenshot(raw_path, raw_path)

    # 2. Full registration creates a hygiene-valid entry with usesRealOcr=True + kind defaults.
    meta = mod.ingest_and_register(
        input_path=raw_path,
        case_id="sample_case",
        issue="test safety dialog",
        kind="safety_dialog_ocr",
        cases_path=cases_file,
        images_dir=images_dir,
        masks=["0.5,0.4,0.65,0.5", "0.0,0.7,0.4,1.0"],
        max_width=800,
        register=True,
    )
    out_path = images_dir / "sample_case.jpg"
    assert meta["outputSize"][0] == 800
    assert out_path.is_file()
    with Image.open(out_path) as clean:
        assert len(clean.getexif()) == 0
    loaded = json.loads(cases_file.read_text(encoding="utf-8"))
    assert len(loaded["cases"]) == 1
    entry = loaded["cases"][0]
    assert entry["usesRealOcr"] is True
    assert entry["region"] == mod.DEFAULT_KIND_FIELDS["safety_dialog_ocr"]["region"]
    assert len(entry["sanitizedMasks"]) == 2

    # Populate expected assertions, then re-ingest with ONLY ONE mask -> MUST inherit both masks & expected!
    entry["expected"] = {"containsAll": ["撤退"]}
    cases_file.write_text(json.dumps(loaded, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    # Changing --crop on a case that already has masks without --replace-masks MUST fail.
    with pytest.raises(ValueError):
        mod.ingest_and_register(
            input_path=raw_path,
            case_id="sample_case",
            issue="cropped update",
            kind="safety_dialog_ocr",
            cases_path=cases_file,
            images_dir=images_dir,
            crop="100,50,1100,650",
            register=True,
        )

    re_meta = mod.ingest_and_register(
        input_path=raw_path,
        case_id="sample_case",
        issue="updated without repeating AP mask",
        kind="safety_dialog_ocr",
        cases_path=cases_file,
        images_dir=images_dir,
        masks=["0.0,0.7,0.4,1.0"],
        max_width=800,
        register=True,
    )
    assert len(re_meta["masks"]) == 2
    arr = read_image(str(out_path))
    assert arr is not None
    h, w = arr.shape[:2]
    # Inherited center-AP mask (0.5..0.65, 0.4..0.5) MUST STILL be dark redacted!
    ap_patch = arr[int(h * 0.42) : int(h * 0.48), int(w * 0.52) : int(w * 0.63)]
    assert float(ap_patch.mean()) < 45.0
    # Existing expected assertions MUST STILL be preserved!
    reloaded = json.loads(cases_file.read_text(encoding="utf-8"))
    assert reloaded["cases"][0]["expected"] == {"containsAll": ["撤退"]}

    # 3. Another case ID targeting sample_case's image MUST be rejected without overwriting it.
    before_bytes = out_path.read_bytes()
    with pytest.raises(ValueError):
        mod.ingest_and_register(
            input_path=raw_path,
            case_id="other_case",
            issue="collision",
            kind="safety_dialog_ocr",
            output_path=out_path,
            cases_path=cases_file,
            images_dir=images_dir,
            register=True,
        )
    assert out_path.read_bytes() == before_bytes

    # 4. Simulated cases.json write failure MUST roll back the replaced image cleanly.
    alt_raw = tmp_path / "alt_raw.jpg"
    Image.fromarray(np.full((720, 1280, 3), 50, dtype=np.uint8), mode="RGB").save(alt_raw, format="JPEG")

    def boom(*_args, **_kwargs):
        raise OSError("disk full")

    monkeypatch.setattr(mod, "upsert_case", boom)
    with pytest.raises(OSError):
        mod.ingest_and_register(
            input_path=alt_raw,
            case_id="sample_case",
            issue="rollback test",
            kind="safety_dialog_ocr",
            cases_path=cases_file,
            images_dir=images_dir,
            register=True,
        )
    assert out_path.read_bytes() == before_bytes

    # 5. Non-register preview MUST default outside images_dir and reject writing inside images_dir.
    preview_meta = mod.ingest_and_register(
        input_path=alt_raw,
        case_id="sample_case",
        issue="preview outside library",
        kind="safety_dialog_ocr",
        cases_path=cases_file,
        images_dir=images_dir,
        register=False,
    )
    preview_path = Path(preview_meta["outputPath"])
    try:
        assert preview_path.is_file()
        assert not mod._is_within_dir(preview_path, images_dir)
        assert out_path.read_bytes() == before_bytes
    finally:
        if preview_path.exists():
            preview_path.unlink()

    # Non-register explicit --output pointing anywhere inside library root (root, subdir, images/,
    # or case alias) MUST fail without modifying existing files.
    for blocked_target in [
        out_path,
        images_dir / "other_new.jpg",
        images_dir.parent / images_dir.name.upper() / out_path.name,
        cases_file.parent / "preview.jpg",
        cases_file.parent / "extra_dir" / "preview.jpg",
    ]:
        with pytest.raises(ValueError):
            mod.ingest_and_register(
                input_path=alt_raw,
                case_id="sample_case",
                issue="bypass attempt",
                kind="safety_dialog_ocr",
                output_path=blocked_target,
                cases_path=cases_file,
                images_dir=images_dir,
                register=False,
            )
    assert out_path.read_bytes() == before_bytes
    assert not (cases_file.parent / "preview.jpg").exists()
    assert not (cases_file.parent / "extra_dir" / "preview.jpg").exists()

    # 6. Registered extension migration (--ext png) rolls back cleanly on cases.json error,
    #    and removes the old .jpg on success so zero orphan files remain in images_dir.
    monkeypatch.setattr(mod, "upsert_case", boom)
    png_path = images_dir / "sample_case.png"
    with pytest.raises(OSError):
        mod.ingest_and_register(
            input_path=raw_path,
            case_id="sample_case",
            issue="failed png migration",
            kind="safety_dialog_ocr",
            cases_path=cases_file,
            images_dir=images_dir,
            ext="png",
            register=True,
        )
    assert not png_path.exists()
    assert out_path.is_file() and out_path.read_bytes() == before_bytes

    monkeypatch.undo()
    mod.ingest_and_register(
        input_path=raw_path,
        case_id="sample_case",
        issue="migrated to png",
        kind="safety_dialog_ocr",
        cases_path=cases_file,
        images_dir=images_dir,
        ext="png",
        register=True,
    )
    assert png_path.is_file()
    assert not out_path.exists(), "old jpg must be removed after png migration"
    migrated = json.loads(cases_file.read_text(encoding="utf-8"))
    assert migrated["cases"][0]["image"] == "images/sample_case.png"
    assert len(migrated["cases"][0]["sanitizedMasks"]) == 2
    assert migrated["cases"][0]["expected"] == {"containsAll": ["撤退"]}

    # Subsequent registered update without --ext MUST reuse the existing .png path (no orphan .jpg).
    mod.ingest_and_register(
        input_path=raw_path,
        case_id="sample_case",
        issue="re-ingest existing png without --ext",
        kind="safety_dialog_ocr",
        cases_path=cases_file,
        images_dir=images_dir,
        register=True,
    )
    assert {p.resolve() for p in images_dir.rglob("*") if p.is_file()} == {png_path.resolve()}

    # 7. Registered migration into a nested subdirectory under images/ rolls back cleanly
    #    on failure and leaves zero orphans (recursive scan) on success.
    nested_png = images_dir / "lb6" / "salisbury.png"
    monkeypatch.setattr(mod, "upsert_case", boom)
    with pytest.raises(OSError):
        mod.ingest_and_register(
            input_path=raw_path,
            case_id="sample_case",
            issue="failed nested migration",
            kind="safety_dialog_ocr",
            output_path=nested_png,
            cases_path=cases_file,
            images_dir=images_dir,
            register=True,
        )
    assert not nested_png.exists()
    assert png_path.is_file()

    monkeypatch.undo()
    mod.ingest_and_register(
        input_path=raw_path,
        case_id="sample_case",
        issue="nested subdir migration",
        kind="safety_dialog_ocr",
        output_path=nested_png,
        cases_path=cases_file,
        images_dir=images_dir,
        register=True,
    )
    assert nested_png.is_file()
    assert not png_path.exists()
    nested_cases = json.loads(cases_file.read_text(encoding="utf-8"))
    assert nested_cases["cases"][0]["image"] == "images/lb6/salisbury.png"
    assert {p.resolve() for p in images_dir.rglob("*") if p.is_file()} == {nested_png.resolve()}
