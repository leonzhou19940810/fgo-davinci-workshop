"""CV regression tests: support selection; exercised through the public facade."""

from mash_cv import runtime
from mash_cv import support_anchors as _support_anchors
from mash_cv import support_rows as _support_rows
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
    _REPO_ROOT,
    _SUPPORT_FIXTURES_DIR,
    _TEST_SCREENSHOTS_DIR,
    _clear_state,
    _load_cn_support_select_assets,
    _load_cn_support_templates,
)


def test_find_supports_matches_overwrite_name_alias_with_np_pair(monkeypatch):
    import mash_cv.cv as cv

    img = np.zeros((1000, 1000, 3), dtype=np.uint8)
    box_name = [[100, 100], [240, 100], [240, 130], [100, 130]]
    box_np = [[120, 185], [340, 185], [340, 215], [120, 215]]

    def fake_ocr(_crop):
        return (
            [
                (box_name, "伟大的石像神", 0.98),
                (box_np, "肉弹啊明天再开始努力吧", 0.97),
            ],
            None,
        )

    monkeypatch.setattr(runtime, "_get_ocr", lambda: fake_ocr)
    monkeypatch.setattr(_support_anchors, "_support_find_confirm_button_anchors", lambda _img: [])
    monkeypatch.setattr(_support_anchors, "_support_grand_badge_scores_per_anchor", lambda _img, _anchors: None)

    result = cv._find_supports(
        img,
        {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
        "吉娜可·加里吉利",
        ["肉弹啊，明天再开始努力吧"],
        0.7,
        0.7,
        0.2,
        expected_names=["吉娜可·加里吉利", "伟大的石像神"],
    )

    assert len(result["supports"]) == 1
    row = result["supports"][0]
    assert row["nameText"] == "伟大的石像神"
    assert row["nameMatchedName"] == "伟大的石像神"
    assert row["npMatchedName"] == "肉弹啊，明天再开始努力吧"
    assert result["diagnostics"]["nameCandidates"][0]["matchedName"] == "伟大的石像神"
    assert result["diagnostics"]["fragments"][0]["matchedName"] == "伟大的石像神"


def test_find_supports_uses_anchor_row_recognition_without_full_detector(monkeypatch):
    import mash_cv.cv as cv

    class FakeOcr:
        def __call__(self, _crop):
            raise AssertionError("whole-list text detector should not run")

        def text_recognizer(self, crops):
            assert len(crops) == 3
            return [
                ("Lv.100/100", 0.99),
                ("阿尔托莉雅·Caster", 0.98),
                ("为你纺织的时光之轮等级5", 0.97),
            ], None

    img = np.zeros((1000, 1000, 3), dtype=np.uint8)
    img[281:397, 270:640] = (170, 140, 110)
    anchors = [{"x": 0.85, "y": 0.20, "w": 0.07, "h": 0.06}]
    ocr = FakeOcr()
    monkeypatch.setattr(runtime, "_get_ocr", lambda: ocr)
    monkeypatch.setattr(
        _support_anchors, "_support_find_confirm_button_anchors", lambda _img: anchors
    )
    monkeypatch.setattr(
        _support_anchors,
        "_support_grand_badge_scores_per_anchor",
        lambda _img, _anchors: None,
    )

    result = cv._find_supports(
        img,
        cv.SUPPORT_LIST_REGION,
        "阿尔托莉雅·Caster",
        ["为你纺织的时光之轮"],
        cv.SUPPORT_NAME_THRESHOLD,
        cv.SUPPORT_NP_THRESHOLD,
        cv.SUPPORT_ROW_PAIR_DY,
    )

    assert len(result["supports"]) == 1
    assert result["supports"][0]["npText"].endswith("等级5")
    assert result["diagnostics"]["fragmentCount"] == 3


@pytest.mark.parametrize("size", [(1920, 1080), (2560, 1440)])
def test_find_supports_reads_grand_rows_with_and_without_friend_message(size, monkeypatch):
    import mash_cv.cv as cv

    cv._set_server("CN")
    _load_cn_support_templates()
    panels = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "cn_grand_text_panels.png"))
    assert panels is not None
    image = np.zeros((1080, 1920, 3), dtype=np.uint8)
    image[479:1005, 522:1772] = panels
    image = cv2.resize(image, size, interpolation=cv2.INTER_LINEAR)

    def unexpected_fallback(_ocr, _crop):
        pytest.fail("the two visible panels should both use the fast OCR path")

    monkeypatch.setattr(_support_rows, "_support_full_list_ocr", unexpected_fallback)
    for name, np_level in (("雨之魔女梣", 5), ("救世主梣", 1)):
        result = cv._find_supports(
            image,
            cv.SUPPORT_LIST_REGION,
            name,
            ["圣剑遥远梦之遗痕"],
            cv.SUPPORT_NAME_THRESHOLD,
            cv.SUPPORT_NP_THRESHOLD,
            cv.SUPPORT_ROW_PAIR_DY,
            require_np_match=True,
        )
        assert len(result["supports"]) == 1, result["diagnostics"]
        row = result["supports"][0]
        assert cv._normalize_support_name_text(row["nameText"]) == name
        assert row["npText"].endswith(f"圣剑遥远梦之遗痕等级{np_level}")
        assert row["scoreAnchor"] is not None


@pytest.mark.parametrize(
    ("server", "shift", "name", "np_name"),
    [
        ("CN", 210, "雨之魔女梣", "圣剑遥远梦之遗痕"),
        ("JP", 225, "教えて！シエル先生", "第七聖典"),
    ],
)
def test_find_supports_keeps_fast_ocr_with_bottom_row_cut_off(
    server, shift, name, np_name, monkeypatch
):
    import mash_cv.cv as cv

    cv._set_server(server)
    servers = Path(_REPO_ROOT) / "src-tauri/resources/servers"
    cv._load_templates(str(servers / "shared/templates"), key_prefix="shared")
    cv._load_templates(str(servers / server.lower() / "templates"), append=True)
    if server == "CN":
        panels = cv2.imread(os.path.join(_SUPPORT_FIXTURES_DIR, "cn_grand_text_panels.png"))
        assert panels is not None
        image = np.zeros((1080, 1920, 3), dtype=np.uint8)
        image[479:1005, 522:1772] = panels
    else:
        image = cv2.imread(
            os.path.join(_TEST_SCREENSHOTS_DIR, "support_score_grand_jp_9_15_5_8.png")
        )
        assert image is not None
        image = cv2.resize(image, (1920, 1080), interpolation=cv2.INTER_AREA)
    scrolled = np.zeros_like(image)
    scrolled[shift:] = image[:-shift]

    def unexpected_fallback(_ocr, _crop):
        pytest.fail("the complete upper row should use the fast OCR path")

    monkeypatch.setattr(_support_rows, "_support_full_list_ocr", unexpected_fallback)
    result = cv._find_supports(
        scrolled,
        cv.SUPPORT_LIST_REGION,
        name,
        [np_name],
        cv.SUPPORT_NAME_THRESHOLD,
        cv.SUPPORT_NP_THRESHOLD,
        cv.SUPPORT_ROW_PAIR_DY,
        require_np_match=True,
    )
    anchors = result["diagnostics"]["confirmButtonAnchors"]
    assert len(anchors) == 2 and anchors[-1]["y"] > 0.9
    assert len(result["supports"]) == 1, result["diagnostics"]
    row = result["supports"][0]
    assert row["nameMatchedName"] == name
    assert row["npMatchedName"] == np_name
    assert row["scoreAnchor"]["y"] == anchors[0]["y"]


def test_support_text_right_trim_removes_blank_tail_but_keeps_final_glyph_padding():
    import mash_cv.cv as cv

    crop = np.full((60, 500, 3), 150, dtype=np.uint8)
    crop[10:50, 20:221] = 20

    trimmed = cv._support_trim_text_right(crop)

    assert 221 + 32 <= trimmed.shape[1] < crop.shape[1]
    assert np.array_equal(trimmed[:, :221], crop[:, :221])


def test_support_text_right_trim_keeps_uncertain_or_full_width_content():
    import mash_cv.cv as cv

    blank = np.full((60, 500, 3), 150, dtype=np.uint8)
    long_text = blank.copy()
    long_text[10:50, 20:495] = 20

    assert cv._support_trim_text_right(blank).shape == blank.shape
    assert cv._support_trim_text_right(long_text).shape == long_text.shape


@pytest.mark.parametrize("panel_visible", [True, False])
def test_find_supports_falls_back_to_full_list_ocr_after_anchor_miss(monkeypatch, panel_visible):
    import mash_cv.cv as cv

    class FakeOcr:
        def __init__(self):
            self.full_list_calls = 0
            self.recognizer_calls = 0

        def __call__(self, _crop):
            self.full_list_calls += 1
            return (
                [
                    ([[100, 20], [240, 20], [240, 50], [100, 50]], "Target", 0.98),
                    ([[120, 90], [340, 90], [340, 120], [120, 120]], "Target NP", 0.97),
                ],
                None,
            )

        def text_recognizer(self, _crops):
            self.recognizer_calls += 1
            return [("unrelated", 0.98), ("still unrelated", 0.97)], None

    ocr = FakeOcr()
    img = np.zeros((1000, 1000, 3), dtype=np.uint8)
    if panel_visible:
        img[281:397, 270:640] = (170, 140, 110)
    anchors = [{"x": 0.85, "y": 0.20, "w": 0.07, "h": 0.06}]
    panel_probes = []
    probe_panel = _support_rows._support_text_panel_position

    def count_panel_probe(image, anchor_y):
        panel_probes.append(anchor_y)
        return probe_panel(image, anchor_y)

    monkeypatch.setattr(_support_rows, "_support_text_panel_position", count_panel_probe)
    monkeypatch.setattr(runtime, "_get_ocr", lambda: ocr)
    monkeypatch.setattr(
        _support_anchors, "_support_find_confirm_button_anchors", lambda _img: anchors
    )
    monkeypatch.setattr(
        _support_anchors,
        "_support_grand_badge_scores_per_anchor",
        lambda _img, _anchors: None,
    )

    result = cv._find_supports(
        img,
        cv.SUPPORT_LIST_REGION,
        "Target",
        ["Target NP"],
        0.7,
        0.7,
        0.2,
        support_full_list_ocr_fallback=panel_visible,
    )

    assert len(result["supports"]) == 1
    assert ocr.full_list_calls == 1
    assert ocr.recognizer_calls == int(panel_visible)
    assert panel_probes == [anchors[0]["y"]]


def test_find_supports_name_only_fallback_uses_overwrite_name_alias(monkeypatch):
    import mash_cv.cv as cv

    img = np.zeros((1000, 1000, 3), dtype=np.uint8)
    box_name = [[100, 100], [240, 100], [240, 130], [100, 130]]

    def fake_ocr(_crop):
        return ([(box_name, "大いなる石像神", 0.98)], None)

    monkeypatch.setattr(runtime, "_get_ocr", lambda: fake_ocr)
    monkeypatch.setattr(_support_anchors, "_support_find_confirm_button_anchors", lambda _img: [])
    monkeypatch.setattr(_support_anchors, "_support_grand_badge_scores_per_anchor", lambda _img, _anchors: None)

    result = cv._find_supports(
        img,
        {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
        "ジナコ＝カリギリ",
        [],
        0.7,
        0.7,
        0.2,
        expected_names=["ジナコ＝カリギリ", "大いなる石像神"],
    )

    assert result["diagnostics"]["nameOnlyFallback"] is True
    assert len(result["supports"]) == 1
    assert result["supports"][0]["nameMatchedName"] == "大いなる石像神"


@pytest.mark.parametrize(
    ("observed_np", "should_match"),
    [
        ("王之书库", True),
        ("月所未知久远之光", False),
        (None, False),
    ],
)
def test_find_supports_requires_variant_np_for_same_name_siblings(
    monkeypatch, observed_np, should_match
):
    import mash_cv.cv as cv

    img = np.zeros((1000, 1000, 3), dtype=np.uint8)
    box_name = [[100, 100], [260, 100], [260, 130], [100, 130]]
    box_np = [[120, 185], [340, 185], [340, 215], [120, 215]]

    def fake_ocr(_crop):
        fragments = [(box_name, "托勒密", 0.98)]
        if observed_np is not None:
            fragments.append((box_np, observed_np, 0.97))
        return (fragments, None)

    monkeypatch.setattr(runtime, "_get_ocr", lambda: fake_ocr)
    monkeypatch.setattr(_support_anchors, "_support_find_confirm_button_anchors", lambda _img: [])
    monkeypatch.setattr(_support_anchors, "_support_grand_badge_scores_per_anchor", lambda _img, _anchors: None)

    result = cv._find_supports(
        img,
        {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
        "托勒密",
        ["王之书库"],
        0.7,
        0.7,
        0.2,
        expected_names=["托勒密"],
        require_np_match=True,
    )

    assert bool(result["supports"]) is should_match
    assert result["diagnostics"]["requireNpMatch"] is True
    assert result["diagnostics"]["nameOnlyFallback"] is False
    if not should_match:
        assert result["diagnostics"]["nameOnlyReason"] == "npMatchRequired"


@pytest.mark.parametrize(
    ("target_name", "excluded_name", "observed_name", "should_match"),
    [
        ("Ｕ－奥尔加玛丽", "奥尔加玛丽·阿尼姆斯菲亚", "Ｕ－奥尔加玛丽", True),
        ("Ｕ－奥尔加玛丽", "奥尔加玛丽·阿尼姆斯菲亚", "奥尔加玛丽·阿尼姆斯菲亚", False),
        ("Ｕ－奥尔加玛丽", "奥尔加玛丽·阿尼姆斯菲亚", "奥尔加玛丽", False),
        ("Ｕ－オルガマリー", "オルガマリー・アニムスフィア", "Ｕ－オルガマリー", True),
        ("Ｕ－オルガマリー", "オルガマリー・アニムスフィア", "オルガマリー・アニムスフィア", False),
        ("Ｕ－オルガマリー", "オルガマリー・アニムスフィア", "オルガマリー", False),
    ],
)
def test_find_supports_distinguishes_sibling_servant_variants(
    monkeypatch,
    target_name,
    excluded_name,
    observed_name,
    should_match,
):
    import mash_cv.cv as cv

    img = np.zeros((1000, 1000, 3), dtype=np.uint8)
    box_name = [[100, 100], [340, 100], [340, 130], [100, 130]]

    def fake_ocr(_crop):
        return ([(box_name, observed_name, 0.98)], None)

    monkeypatch.setattr(runtime, "_get_ocr", lambda: fake_ocr)
    monkeypatch.setattr(_support_anchors, "_support_find_confirm_button_anchors", lambda _img: [])
    monkeypatch.setattr(_support_anchors, "_support_grand_badge_scores_per_anchor", lambda _img, _anchors: None)

    result = cv._find_supports(
        img,
        {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
        target_name,
        [],
        0.65,
        0.7,
        0.2,
        expected_names=[target_name],
        excluded_names=[excluded_name],
    )

    assert bool(result["supports"]) is should_match
    assert result["diagnostics"]["fragments"][0]["excludedVariant"] is (not should_match)


def test_find_supports_diagnostics_include_confirm_button_anchors(monkeypatch):
    """`_find_supports` must surface every confirm-button anchor it
    detected in `diagnostics.confirmButtonAnchors`, even when the OCR
    layer returns no matches. The runner relies on this list to size
    its scroll swipe so the lowest visible button lands near the top
    of the next view — without it the runner falls back to a fixed
    delta that can push the bottom row off-screen.
    """
    import mash_cv.cv as cv

    _load_cn_support_templates()
    tmpl = cv._get_template(cv.SUPPORT_CONFIRM_BUTTON_TEMPLATE)
    assert tmpl is not None

    img = np.full((1440, 2560, 3), 96, dtype=np.uint8)
    stamp_positions = [(2178, 666), (2178, 1066)]
    for x, y in stamp_positions:
        h, w = tmpl.shape[:2]
        img[y : y + h, x : x + w] = cv2.cvtColor(tmpl, cv2.COLOR_GRAY2BGR)

    # Force OCR off so we exercise the no-rows path (this is the path
    # the runner hits while scrolling for a yet-unseen servant).
    monkeypatch.setattr(runtime, "_get_ocr", lambda: None)

    result = cv._find_supports(
        img,
        cv.SUPPORT_LIST_REGION,
        "アルトリア・キャスター",
        ["きみをいだく希望の星"],
        cv.SUPPORT_NAME_THRESHOLD,
        cv.SUPPORT_NP_THRESHOLD,
        cv.SUPPORT_ROW_PAIR_DY,
    )

    assert result["supports"] == []
    anchors = result["diagnostics"]["confirmButtonAnchors"]
    assert len(anchors) == 2
    # Sidecar reports anchors top-to-bottom.
    assert anchors[0]["y"] == pytest.approx(666 / 1440, abs=1e-6)
    assert anchors[1]["y"] == pytest.approx(1066 / 1440, abs=1e-6)
    assert anchors[0]["x"] == pytest.approx(2178 / 2560, abs=1e-6)


def test_find_supports_confirm_button_anchors_empty_when_no_buttons(monkeypatch):
    import mash_cv.cv as cv

    _load_cn_support_templates()
    img = np.full((1440, 2560, 3), 96, dtype=np.uint8)

    monkeypatch.setattr(runtime, "_get_ocr", lambda: None)

    result = cv._find_supports(
        img,
        cv.SUPPORT_LIST_REGION,
        "アルトリア・キャスター",
        ["きみをいだく希望の星"],
        cv.SUPPORT_NAME_THRESHOLD,
        cv.SUPPORT_NP_THRESHOLD,
        cv.SUPPORT_ROW_PAIR_DY,
    )

    assert result["diagnostics"]["confirmButtonAnchors"] == []


def test_grand_badge_scores_fail_when_required_icon_is_missing(monkeypatch):
    from mash_cv import cv
    monkeypatch.setattr(runtime, "templates", {})
    img = np.full((1440, 2560, 3), 96, dtype=np.uint8)
    anchors = [{"x": 0.85, "y": 0.43, "w": 0.07, "h": 0.06}]
    with pytest.raises(TemplateLoadError, match="icon_grand_craft_essence"):
        cv._support_grand_badge_scores_per_anchor(img, anchors)


@pytest.mark.skipif(
    not os.path.isdir(_PROD_CN_TEMPLATES_DIR),
    reason="CN production templates dir not available",
)
def test_find_supports_surfaces_grand_section_diagnostics(monkeypatch):
    """`_find_supports` must publish both ``isGrandSectionVisible``
    (the runner's aggregate signal) and ``grandIconAnchorScores``
    (the debug overlay's per-row breakdown). Pin both fields — the
    Rust serde / TS DTO mirror them by exact name."""
    import mash_cv.cv as cv

    fixture = os.path.join(_TEST_SCREENSHOTS_DIR, "grand_support_bond.png")
    if not os.path.isfile(fixture):
        pytest.skip("grand_support_bond.png fixture not available")

    _load_cn_support_templates()
    img = cv2.imread(fixture, cv2.IMREAD_COLOR)
    monkeypatch.setattr(runtime, "_get_ocr", lambda: None)
    result = cv._find_supports(
        img,
        cv.SUPPORT_LIST_REGION,
        "アルトリア・キャスター",
        ["きみをいだく希望の星"],
        cv.SUPPORT_NAME_THRESHOLD,
        cv.SUPPORT_NP_THRESHOLD,
        cv.SUPPORT_ROW_PAIR_DY,
    )
    diag = result["diagnostics"]
    assert diag["isGrandSectionVisible"] is True
    anchors = diag["confirmButtonAnchors"]
    scores = diag["grandIconAnchorScores"]
    assert len(scores) == len(anchors), (scores, anchors)
    # At least one row must clear the threshold (the fixture is the
    # Grand-section capture). Per-row hits drive the overlay colour.
    hits = [
        s is not None and s >= cv.SUPPORT_GRAND_BADGE_MATCH_THRESHOLD
        for s in scores
    ]
    assert all(hits), scores


@pytest.mark.parametrize("width", (1920, 2560))
def test_cn_extra_class_filter_dialog_probe_hits_real_capture(width):
    _load_cn_support_select_assets()
    fixture = (
        Path(__file__).parent
        / "test_data"
        / "screenshots"
        / "support_extra_class_filter_cn.png"
    )
    img = cv2.imread(str(fixture))
    assert img is not None
    if width != img.shape[1]:
        img = cv2.resize(
            img,
            (width, int(img.shape[0] * width / img.shape[1])),
            interpolation=cv2.INTER_CUBIC,
        )

    result = mash_cv._find_element_by_name(
        img,
        "SupportSelect",
        "dialog_extra_class_filter",
    )

    assert result["found"] is True
    assert result["score"] >= 0.98


@pytest.mark.parametrize("width", (1920, 2560))
def test_cn_extra_class_filter_dialog_probe_rejects_closed_support_page(width):
    _load_cn_support_select_assets()
    fixture = (
        Path(__file__).parent
        / "test_data"
        / "screenshots"
        / "support_extra_class_filter_closed_cn.png"
    )
    img = cv2.imread(str(fixture))
    assert img is not None
    if width != img.shape[1]:
        img = cv2.resize(
            img,
            (width, int(img.shape[0] * width / img.shape[1])),
            interpolation=cv2.INTER_CUBIC,
        )

    result = mash_cv._find_element_by_name(
        img,
        "SupportSelect",
        "dialog_extra_class_filter",
    )

    assert result["found"] is False
    assert result["score"] < 0.2


_RAPIDOCR_AVAILABLE = True


try:
    import rapidocr  # noqa: F401
except Exception:  # noqa: BLE001
    _RAPIDOCR_AVAILABLE = False


_SUPPORT_SCREENSHOT = os.path.join(_TEST_SCREENSHOTS_DIR, "support_select.png")


@pytest.mark.skipif(
    not _RAPIDOCR_AVAILABLE,
    reason="rapidocr not installed",
)
@pytest.mark.skipif(
    not os.path.isfile(_SUPPORT_SCREENSHOT),
    reason="support_select.png fixture not available",
)
class TestFindSupports:
    """Exercise the OCR-based support-row detector against a real
    support-select capture (2560x1440) showing two visible rows
    (Altria Caster + Marlin) plus a partial third row (Altria Caster
    name only — its NP line is below the visible area).
    """

    EXPECTED_NAME_ALTRIA = "アルトリア・キャスター"
    EXPECTED_NP_ALTRIA = "きみをいだく希望の星"
    EXPECTED_NAME_MARLIN = "マーリン"
    EXPECTED_NP_MARLIN = "永久に閉ざされた理想郷"

    def _img(self):
        from mash_cv.cv import (
            SUPPORT_LIST_REGION,
            SUPPORT_NAME_THRESHOLD,
            SUPPORT_NP_THRESHOLD,
            SUPPORT_ROW_PAIR_DY,
        )
        img = cv2.imread(_SUPPORT_SCREENSHOT)
        assert img is not None, f"failed to read {_SUPPORT_SCREENSHOT}"
        return (
            img,
            SUPPORT_LIST_REGION,
            SUPPORT_NAME_THRESHOLD,
            SUPPORT_NP_THRESHOLD,
            SUPPORT_ROW_PAIR_DY,
        )

    def _call(self, name, np_names):
        from mash_cv.cv import _find_supports, _load_templates

        resources = os.path.join(
            os.path.dirname(__file__),
            "..",
            "..",
            "..",
            "src-tauri",
            "resources",
            "servers",
        )
        _load_templates(
            os.path.join(resources, "shared", "templates"),
            key_prefix="shared",
        )
        _load_templates(os.path.join(resources, "jp", "templates"), append=True)
        img, region, nt, npt, dy = self._img()
        return _find_supports(img, region, name, list(np_names), nt, npt, dy)

    def test_altria_caster_pairs_first_row(self):
        result = self._call(self.EXPECTED_NAME_ALTRIA, [self.EXPECTED_NP_ALTRIA])
        # Only the topmost Altria row has both name AND NP visible — the
        # bottom row (third on screen) has its name but its NP is below
        # the viewport, so it must NOT match (proves we require the pair).
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        assert row["npMatchedName"] == self.EXPECTED_NP_ALTRIA
        # The matched row sits in the top half of the list (~y=0.39).
        assert row["rowRegion"]["y"] < 0.5
        # The OCR should still surface the unmatched name candidate so the
        # debug UI can visualize the partially visible third row.
        diag = result["diagnostics"]
        assert diag["fragmentCount"] > 0
        assert len(diag["nameCandidates"]) >= 2

    def test_marlin_pairs_middle_row(self):
        result = self._call(self.EXPECTED_NAME_MARLIN, [self.EXPECTED_NP_MARLIN])
        assert len(result["supports"]) == 1
        row = result["supports"][0]
        # Marlin sits between the two Altria rows (~y=0.67).
        assert 0.5 < row["rowRegion"]["y"] < 0.85

    def test_cross_paired_name_and_np_yields_no_match(self):
        # Pairing Altria's name with Marlin's NP must yield zero matches:
        # they sit on different rows, and proximity pairing should reject
        # the cross combination even though both fragments are detected.
        result = self._call(
            self.EXPECTED_NAME_ALTRIA, [self.EXPECTED_NP_MARLIN]
        )
        assert result["supports"] == []

    def test_unknown_servant_yields_no_match(self):
        # Confirm that fuzzy matching doesn't admit completely unrelated
        # text under our default thresholds.
        result = self._call("ジャンヌ・ダルク", ["紅蓮の聖女"])
        assert result["supports"] == []

    def test_empty_np_names_falls_back_to_name_only_mode(self):
        # CN servants whose Atlas JP NP names didn't survive the JP→CN
        # translation step land here with an empty ``expectedNpNames``.
        # In that case we can't pair name + NP, so each above-threshold
        # name candidate should become its own row with empty NP fields.
        # The fixture shows three rows where Altria's name appears (top
        # full row + bottom partial row) — both name candidates must
        # surface as standalone rows even though only the top row had a
        # paired NP in the strict-pairing test above.
        result = self._call(self.EXPECTED_NAME_ALTRIA, [])
        rows = result["supports"]
        assert len(rows) >= 1
        # Every name-only row carries the name fields from the OCR fragment
        # but empty NP fields — that's the contract downstream consumers
        # use to tell name-only rows apart from paired ones.
        for row in rows:
            assert row["nameText"]
            assert row["nameScore"] >= 0.7
            assert row["npText"] == ""
            assert row["npScore"] == 0.0
            assert row["npMatchedName"] == ""
            # Synthesized rowRegion spans the full list_region width.
            assert row["rowRegion"]["w"] >= 0.3
        # Diagnostics: name candidates populated, NP candidates stay
        # empty (the loop that fills npCandidates still runs but found
        # nothing because ``expected_np_names`` was empty).
        assert len(result["diagnostics"]["nameCandidates"]) == len(rows)
        assert result["diagnostics"]["npCandidates"] == []
        # Reason flag distinguishes the two name-only paths.
        diag = result["diagnostics"]
        assert diag["nameOnlyFallback"] is True
        assert diag["nameOnlyReason"] == "noNpExpected"

    def test_unmatched_np_falls_back_to_name_only_mode(self):
        # The "Morgan + 业已无法抵达的理想乡" scenario: caller supplies an
        # NP name that the OCR fragments don't match closely enough
        # (because the in-game CN string differs from the mooncell
        # translation). Strict pairing produces 0 supports, but the
        # graceful fallback should still emit name-only rows so the
        # runner doesn't refresh forever — and the diagnostics must
        # advertise the degraded path so the operator can spot bad data.
        result = self._call(
            self.EXPECTED_NAME_ALTRIA, ["完全に無関係な架空宝具"]
        )
        rows = result["supports"]
        assert len(rows) >= 1, "expected name-only fallback rows"
        for row in rows:
            assert row["nameText"]
            assert row["npText"] == ""
            assert row["npScore"] == 0.0
        diag = result["diagnostics"]
        assert diag["nameOnlyFallback"] is True
        assert diag["nameOnlyReason"] == "noNpAboveThreshold"
        # The npCandidates list is empty (nothing cleared np_threshold),
        # but the closest *fragment* should still surface in the new
        # `fragments` array so the user can see what OCR actually read.
        assert diag["npCandidates"] == []
        assert len(diag["fragments"]) > 0

    def test_no_name_match_returns_empty_without_fallback(self):
        # Last sanity check: if the name itself doesn't match (e.g. wrong
        # servant id supplied), the fallback must NOT kick in — there's
        # nothing to fall back *to*. Returning rows here would let the
        # runner tap a stranger's row.
        result = self._call("完全に存在しないサーヴァント", ["何かの宝具"])
        assert result["supports"] == []
        diag = result["diagnostics"]
        assert diag["nameOnlyFallback"] is False
        assert diag["nameOnlyReason"] == ""

    def test_diagnostics_fragments_carries_subthreshold_text(self):
        # The whole point of the new `fragments` array is to surface
        # OCR text that DIDN'T clear the fuzzy threshold — typically the
        # only feedback path for diagnosing a 0-row CN run. Pass a
        # deliberately wrong NP and confirm at least one fragment shows
        # a non-zero best-NP score (proving we're scoring every fragment,
        # not just the ones above threshold).
        result = self._call(
            self.EXPECTED_NAME_ALTRIA, ["完全に無関係な架空宝具"]
        )
        diag = result["diagnostics"]
        assert "fragments" in diag
        frags = diag["fragments"]
        assert len(frags) == diag["fragmentCount"]
        # Every fragment exposes the four diagnostic fields the debug UI
        # consumes so a missing field would silently render as NaN.
        for f in frags:
            assert "text" in f
            assert "region" in f
            assert "ocrConfidence" in f
            assert "nameScore" in f
            assert "bestNpScore" in f
            assert "bestNpName" in f
            # Fields are floats, not None — protocol guarantees defaults.
            assert isinstance(f["nameScore"], float)
            assert isinstance(f["bestNpScore"], float)
            assert 0.0 <= f["nameScore"] <= 1.0
            assert 0.0 <= f["bestNpScore"] <= 1.0
        # At least one fragment should match the expected NAME (the OCR
        # found "アルトリア" somewhere); that fragment should score >= 0.5
        # but the bestNpScore for the made-up NP must stay sub-threshold
        # everywhere — otherwise our fixture or threshold drifted.
        max_name = max(f["nameScore"] for f in frags)
        max_np = max(f["bestNpScore"] for f in frags)
        assert max_name >= 0.5, f"expected to find Altria's name; max name score = {max_name}"
        assert max_np < 0.65, f"made-up NP unexpectedly matched; max np score = {max_np}"

    def test_diagnostics_fragments_empty_np_list_keeps_zero_np_scores(self):
        # When the caller passes no expected NPs, every fragment's
        # ``bestNpScore`` / ``bestNpName`` should be 0.0 / "" — there's
        # nothing to score against, but the array shape must stay stable
        # so frontend renderers don't have to special-case the field.
        result = self._call(self.EXPECTED_NAME_ALTRIA, [])
        for f in result["diagnostics"]["fragments"]:
            assert f["bestNpScore"] == 0.0
            assert f["bestNpName"] == ""
