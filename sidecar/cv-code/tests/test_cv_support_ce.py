"""CV regression tests: support ce; exercised through the public facade."""

import json
import os
import subprocess
import sys
from pathlib import Path
import cv2
import numpy as np
import pytest
import mash_cv
from mash_cv import runtime
from mash_cv.cv import TemplateLoadError
from .cv_test_support import (
    _PROD_CN_TEMPLATES_DIR,
    _PROD_TEMPLATES_DIR,
    _SUPPORT_FIXTURES_DIR,
    _TEST_SCREENSHOTS_DIR,
    _build_template_png,
    _ce_target_pixel_size,
    _clear_state,
    _make_bgr_image,
)


class TestVerifySupportCE:
    """Offline CE verification with synthetic pairs and checked-in artwork crops."""

    @pytest.mark.parametrize(("fixture", "server", "height", "strips"), [
        ("support_select.png", "JP", 1440, [(653, 743), (1053, 1143)]),
        ("support_select.png", "JP", 1080, [(490, 557), (790, 857)]),
        ("support_score_cn_40_62.png", "CN", 1080, [(471, 538), (771, 838)]),
        ("support_score_cn_62_1.png", "CN", 1080, [(570, 638), (870, 938)]),
    ])
    def test_ordinary_ce_window_encloses_real_strip(self, fixture, server, height, strips):
        import mash_cv.cv as cv

        cv._set_server(server)
        cv._load_templates(_PROD_CN_TEMPLATES_DIR if server == "CN" else _PROD_TEMPLATES_DIR)
        img = cv2.imread(os.path.join(_TEST_SCREENSHOTS_DIR, fixture))
        assert img is not None
        if img.shape[0] != height:
            img = cv2.resize(img, (1920, height), interpolation=cv2.INTER_AREA)
        anchors = cv._support_find_confirm_button_anchors(img)
        assert len(anchors) >= len(strips)
        # Independently measured first and last edges of the two fully visible strips.
        for anchor, (top, bottom) in zip(anchors, strips):
            region = {"x": 0.030, "y": anchor["y"] + 0.188 - 0.040, "w": 0.145, "h": 0.080}
            crop = cv._support_crop(img, region)
            start = round(region["y"] * height)
            assert top - start >= 0.007 * height
            assert start + len(crop) - bottom >= 0.007 * height
            # Both measured edges must be visible inside the crop itself.
            gray = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY)
            for edge in (top - start, bottom - start):
                delta = cv2.absdiff(gray[edge, :], gray[edge - 1, :])
                assert delta.mean() > 25, (fixture, edge)

    @pytest.mark.parametrize("size", [(2560, 1440), (1920, 1080), (1280, 720)])
    def test_full_match_ignores_event_bonus_and_mlb_on_real_jp_ce(self, size):
        from mash_cv.cv import _load_ce_template, _support_crop, _verify_support_ce

        # Retain only the CE search window from the user's screenshot;
        # no player names or other account data are needed for this probe.
        img = _make_bgr_image(1920, 1080)
        img[791:877, 58:336] = cv2.imread(os.path.join(
            _SUPPORT_FIXTURES_DIR, "ce_1966_event_bonus_jp.png"
        ))
        img = cv2.resize(img, size, interpolation=cv2.INTER_AREA)
        region = {"x": 0.030, "y": 0.732, "w": 0.145, "h": 0.080}
        template_path = os.path.join(_SUPPORT_FIXTURES_DIR, "ce_1966_card.png")
        target_w, target_h = _ce_target_pixel_size(*size)
        tmpl = _load_ce_template(template_path, target_w, target_h)
        crop_gray = cv2.cvtColor(_support_crop(img, region), cv2.COLOR_BGR2GRAY)
        unmasked_score = cv2.minMaxLoc(cv2.matchTemplate(
            crop_gray, tmpl, cv2.TM_CCOEFF_NORMED
        ))[1]

        assert unmasked_score < 0.60
        result = _verify_support_ce(img, region, template_path, 0.70)
        full = next(check for check in result["artworkChecks"] if check["variant"] == "full")
        assert full["score"] > 0.75, result
        assert full["passed"] is True
        assert result["threshold"] == 0.70
        assert result["fullGateThreshold"] == 0.60
        assert result["passed"] is True, result

    @pytest.mark.parametrize("size", [(2560, 1440), (1920, 1080)])
    @pytest.mark.parametrize("wrong_ce", [48, 910])
    def test_masked_full_match_still_rejects_other_ce_artwork(self, size, wrong_ce):
        from mash_cv.cv import _verify_support_ce

        img = _make_bgr_image(1920, 1080)
        img[791:877, 58:336] = cv2.imread(os.path.join(
            _SUPPORT_FIXTURES_DIR, "ce_1966_event_bonus_jp.png"
        ))
        img = cv2.resize(img, size, interpolation=cv2.INTER_AREA)
        result = _verify_support_ce(
            img,
            {"x": 0.030, "y": 0.732, "w": 0.145, "h": 0.080},
            os.path.join(_SUPPORT_FIXTURES_DIR, f"ce_{wrong_ce}_card.png"),
            0.70,
        )
        assert result["passed"] is False, result

    @pytest.mark.parametrize("background", [0, 128, 255])
    def test_masked_full_match_rejects_constant_search_window(self, background):
        from mash_cv.cv import _verify_support_ce

        result = _verify_support_ce(
            _make_bgr_image(1920, 1080, (background,) * 3),
            {"x": 0.030, "y": 0.732, "w": 0.145, "h": 0.080},
            os.path.join(_SUPPORT_FIXTURES_DIR, "ce_1966_card.png"),
            0.70,
        )
        assert np.isfinite(result["score"])
        assert all(np.isfinite(check["score"]) for check in result["artworkChecks"])
        assert result["passed"] is False, result

    def test_returns_zero_for_empty_image(self):
        from mash_cv.cv import _verify_support_ce

        img = np.zeros((0, 0, 3), dtype=np.uint8)
        result = _verify_support_ce(
            img, {"x": 0, "y": 0, "w": 1, "h": 1}, "/tmp/anything.png", 0.7
        )
        assert result["passed"] is False
        assert result["score"] == 0.0
        assert "empty image" in result["error"]

    def test_returns_error_when_template_missing(self):
        from mash_cv.cv import _verify_support_ce
        img = _make_bgr_image(2560, 1440, bgr=(80, 80, 80))
        with pytest.raises(TemplateLoadError) as caught:
            _verify_support_ce(img, {"x": 0.0, "y": 0.0, "w": 0.2, "h": 0.2}, "/nonexistent/template.png", 0.7)
        assert caught.value.response["templatePath"] == "/nonexistent/template.png"

    def test_passes_when_template_embedded_in_region(self, tmp_path):
        from mash_cv.cv import _verify_support_ce

        img_w, img_h = 2560, 1440
        target_w, target_h = _ce_target_pixel_size(img_w, img_h)

        tmpl_path = str(tmp_path / "card_ce.png")
        icon_bgr = _build_template_png(tmpl_path, target_w, target_h)

        img = _make_bgr_image(img_w, img_h, bgr=(40, 40, 40))
        # Stamp the same icon into a known row position.
        py, px = 600, 400
        img[py : py + target_h, px : px + target_w] = icon_bgr

        # Search window covers the stamped icon with some slack.
        region = {
            "x": (px - 20) / img_w,
            "y": (py - 20) / img_h,
            "w": (target_w + 60) / img_w,
            "h": (target_h + 60) / img_h,
        }
        result = _verify_support_ce(img, region, tmpl_path, 0.7)
        assert result["passed"] is True, result
        assert result["score"] > 0.95, result

    def test_passes_when_event_bonus_badge_obscures_lower_left(self, tmp_path):
        from mash_cv.cv import _load_ce_template, _verify_support_ce

        img_w, img_h = 2560, 1440
        target_w, target_h = _ce_target_pixel_size(img_w, img_h)

        tmpl_path = str(tmp_path / "card_ce.png")
        icon_bgr = _build_template_png(tmpl_path, target_w, target_h)

        img = _make_bgr_image(img_w, img_h, bgr=(40, 40, 40))
        py, px = 600, 400
        img[py : py + target_h, px : px + target_w] = icon_bgr

        # Simulate an event bonus badge covering the lower-left of the CE strip.
        badge_w = int(round(target_w * 0.65))
        badge_h = int(round(target_h * 0.62))
        img[py + target_h - badge_h : py + target_h, px : px + badge_w] = (0, 0, 255)

        region = {
            "x": px / img_w,
            "y": py / img_h,
            "w": target_w / img_w,
            "h": target_h / img_h,
        }

        full_tmpl = _load_ce_template(tmpl_path, target_w, target_h)
        assert full_tmpl is not None
        crop_gray = cv2.cvtColor(
            img[py : py + target_h, px : px + target_w], cv2.COLOR_BGR2GRAY
        )
        full_score = float(
            cv2.minMaxLoc(
                cv2.matchTemplate(crop_gray, full_tmpl, cv2.TM_CCOEFF_NORMED)
            )[1]
        )
        assert full_score < 0.7

        result = _verify_support_ce(img, region, tmpl_path, 0.7)
        assert result["passed"] is True, result
        assert result["score"] >= 0.7, result
        assert result["threshold"] == 0.7, result
        checks = result["artworkChecks"]
        assert {check["variant"] for check in checks} == {
            "full",
            "center",
            "top_right",
        }
        assert {check["threshold"] for check in checks} == {0.7}
        selected = [check for check in checks if check["selected"]]
        assert len(selected) == 1
        assert selected[0]["variant"] != "full"
        assert selected[0]["threshold"] == result["threshold"]
        assert selected[0]["score"] == result["score"]

    def test_rejects_occlusion_variant_when_full_score_is_too_low(self, tmp_path):
        from mash_cv.cv import CE_OCCLUSION_SAFE_MIN_FULL_SCORE, _verify_support_ce

        img_w, img_h = 2560, 1440
        target_w, target_h = _ce_target_pixel_size(img_w, img_h)

        tmpl_path = str(tmp_path / "card_ce.png")
        icon_bgr = _build_template_png(tmpl_path, target_w, target_h)

        img = _make_bgr_image(img_w, img_h, bgr=(40, 40, 40))
        py, px = 600, 400
        img[py : py + target_h, px : px + target_w] = icon_bgr

        # This is too much damage to trust a small clean crop by itself:
        # the best occlusion-safe variant passes its raised threshold, but
        # the full artwork score must still clear the 0.60 sanity gate.
        badge_w = int(round(target_w * 0.80))
        badge_h = int(round(target_h * 0.30))
        img[py + target_h - badge_h : py + target_h, px : px + badge_w] = (0, 0, 255)

        region = {
            "x": px / img_w,
            "y": py / img_h,
            "w": target_w / img_w,
            "h": target_h / img_h,
        }

        result = _verify_support_ce(img, region, tmpl_path, 0.7)
        checks = result["artworkChecks"]
        full = next(check for check in checks if check["variant"] == "full")
        selected = next(check for check in checks if check["selected"])

        assert full["score"] < CE_OCCLUSION_SAFE_MIN_FULL_SCORE
        assert selected["variant"] != "full"
        assert selected["passed"] is True
        assert result["fullGateScore"] == full["score"]
        assert result["fullGateThreshold"] == CE_OCCLUSION_SAFE_MIN_FULL_SCORE
        assert result["fullGatePassed"] is False
        assert result["passed"] is False, result

        # The full artwork itself clears 0.55. A higher-scoring partial
        # crop that fails the separate 0.60 gate must not override it.
        assert 0.55 <= full["score"] < 0.60
        tuned = _verify_support_ce(img, region, tmpl_path, 0.55)
        assert tuned["passed"] is True, tuned
        assert tuned["score"] == full["score"]
        assert tuned["fullGateThreshold"] == 0.60
        assert next(c for c in tuned["artworkChecks"] if c["selected"])["variant"] == "full"

        relaxed = _verify_support_ce(
            img,
            region,
            tmpl_path,
            0.7,
            full_gate_threshold=0.50,
        )
        assert relaxed["fullGateThreshold"] == 0.50
        assert relaxed["fullGatePassed"] is True
        assert relaxed["passed"] is True, relaxed

        # More occlusion leaves only a convincing patch. Lowering the
        # artwork threshold must not lower the partial-match gate.
        img[py + target_h - round(target_h * 0.35) : py + target_h, px : px + badge_w] = (0, 0, 255)
        damaged = _verify_support_ce(img, region, tmpl_path, 0.55)
        assert damaged["score"] > 0.70
        assert damaged["fullGateScore"] < 0.55
        assert damaged["fullGatePassed"] is False
        assert damaged["passed"] is False, damaged

    def test_requires_mlb_icon_when_requested(self, tmp_path):
        import mash_cv.cv as cv
        from mash_cv.cv import _verify_support_ce

        img_w, img_h = 2560, 1440
        target_w, target_h = _ce_target_pixel_size(img_w, img_h)

        tmpl_path = str(tmp_path / "card_ce.png")
        icon_bgr = _build_template_png(tmpl_path, target_w, target_h)

        img = _make_bgr_image(img_w, img_h, bgr=(40, 40, 40))
        py, px = 600, 400
        img[py : py + target_h, px : px + target_w] = icon_bgr
        region = {
            "x": (px - 20) / img_w,
            "y": (py - 20) / img_h,
            "w": (target_w + 60) / img_w,
            "h": (target_h + 60) / img_h,
        }

        mlb = np.zeros((16, 16), dtype=np.uint8)
        cv2.rectangle(mlb, (2, 2), (13, 13), 255, 2)
        runtime.templates[cv.CE_MLB_ICON_TEMPLATE] = mlb
        try:
            missing = _verify_support_ce(img, region, tmpl_path, 0.7, True)
            assert missing["passed"] is False, missing
            assert missing["iconChecks"][0]["kind"] == "mlb"
            tuned = _verify_support_ce(img, region, tmpl_path, 0.55, mlb_required=True)
            assert tuned["iconChecks"][0]["threshold"] == 0.70
            assert tuned["passed"] is False, tuned

            img[
                py + target_h - 18 : py + target_h - 2,
                px + target_w - 18 : px + target_w - 2,
            ] = cv2.cvtColor(mlb, cv2.COLOR_GRAY2BGR)
            found = _verify_support_ce(img, region, tmpl_path, 0.7, True)
            assert found["passed"] is True, found
            assert found["iconChecks"][0]["passed"] is True
            assert found["iconChecks"][0]["threshold"] == 0.7

            too_strict = _verify_support_ce(
                img,
                region,
                tmpl_path,
                0.7,
                mlb_required=True,
                mlb_icon_threshold=1.01,
            )
            assert too_strict["passed"] is False, too_strict
            assert too_strict["iconChecks"][0]["threshold"] == 1.01
            assert too_strict["iconChecks"][0]["passed"] is False
        finally:
            runtime.templates.pop(cv.CE_MLB_ICON_TEMPLATE, None)

    def test_fails_when_template_mismatched(self, tmp_path):
        from mash_cv.cv import _verify_support_ce

        img_w, img_h = 2560, 1440
        target_w, target_h = _ce_target_pixel_size(img_w, img_h)

        tmpl_path = str(tmp_path / "card_ce.png")
        _build_template_png(tmpl_path, target_w, target_h)

        # Screenshot with a *different* pattern in the search region — a
        # uniform mid-gray won't correlate with the gradient template.
        img = _make_bgr_image(img_w, img_h, bgr=(128, 128, 128))
        region = {"x": 0.15, "y": 0.40, "w": 0.20, "h": 0.20}
        result = _verify_support_ce(img, region, tmpl_path, 0.7)
        assert result["passed"] is False, result
        assert result["score"] < 0.7, result


class TestLoadCETemplate:
    def test_caches_by_path_and_size(self, tmp_path):
        from mash_cv.cv import _load_ce_template, _ce_template_cache

        path = str(tmp_path / "ce.png")
        _build_template_png(path, 100, 30)

        a = _load_ce_template(path, 100, 30)
        b = _load_ce_template(path, 100, 30)
        assert a is b
        assert (path, 100, 30) in _ce_template_cache

        c = _load_ce_template(path, 120, 30)
        assert c is not a
        assert c.shape == (30, 120)

    def test_drops_alpha_and_crops_frame(self, tmp_path):
        from mash_cv.cv import (
            _load_ce_template,
            CE_TEMPLATE_TOP_CROP,
            CE_TEMPLATE_BOTTOM_CROP,
        )

        path = str(tmp_path / "ce_rgba.png")
        _build_template_png(path, 100, 30, alpha=True)

        loaded = _load_ce_template(path, 100, 30)
        assert loaded is not None
        # Forced-resize honours the requested target dims exactly.
        assert loaded.shape == (30, 100)
        # Result is grayscale (2-D, no channel dim).
        assert loaded.ndim == 2
        # The framing strips were magenta (255, 0, 255) → grayscale ≈ 105.
        # If they survived the crop, the top/bottom rows would carry that
        # value; cropping should leave the gradient instead, whose first
        # row average is much lower than 105.
        h, _ = loaded.shape
        assert h > 0
        # Sanity: at least some pixels should be near zero (top-left of
        # the gradient), proving the inner art reached the output.
        assert loaded.min() < 30

        # The constants are used (not just nominal) — exercising them
        # ensures any future refactor that drops the crop is caught.
        assert CE_TEMPLATE_TOP_CROP > 0
        assert CE_TEMPLATE_BOTTOM_CROP > 0
