"""CV regression tests: ocr; exercised through the public facade."""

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
    _clear_state,
    _make_bgr_image,
)


class TestOcrRegion:
    def test_chapter_map_opt_in_keeps_original_crop_coordinates(self, monkeypatch):
        from mash_cv import cv
        frame = np.zeros((1080, 1920, 3), np.uint8)
        frame[200, 200] = 255
        calls = []

        class Worker:
            def detect(self, crop, *, chapter_map):
                calls.append((crop.shape, chapter_map))
                return [([[0, 0], [1280, 0], [1280, 633], [0, 633]], "炎之馆", .99)], 0

            def __call__(self, crop, *, text_score=None):
                calls.append((crop.shape, text_score))
                return [], 0

        monkeypatch.setattr(cv, "_get_ocr", Worker)
        monkeypatch.setattr(cv, "_load_frame", lambda _: (frame, None))
        region = {"x": .025, "y": .115, "w": .95, "h": .835}
        cmd = {"region": region, "chapterMap": True}
        result = cv._handle_ocr_region(cmd)
        assert result["fullText"] == "炎之馆"
        assert result["fragments"][0]["region"] == pytest.approx(region, abs=.001)
        cv._handle_ocr_region({"region": region})
        cv._handle_ocr_region({**cmd, "minScore": 0.0})
        assert calls == [((633, 1280, 3), flag) for flag in (True, None, 0.0)]

    def test_returns_fragments_and_joined_text(self, monkeypatch):
        img = _make_bgr_image(200, 100, bgr=(255, 255, 255))

        img[0, 0] = 0

        class FakeOcr:
            def __call__(self, _crop):
                return (
                    [
                        (
                            [[10, 10], [50, 10], [50, 30], [10, 30]],
                            "MENU",
                            0.98,
                        ),
                        (
                            [[60, 10], [120, 10], [120, 30], [60, 30]],
                            "強化",
                            0.97,
                        ),
                    ],
                    None,
                )

        from mash_cv import cv as _cv_module

        monkeypatch.setattr(_cv_module, "_get_ocr", lambda: FakeOcr())
        result = mash_cv._ocr_region(
            img, {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0}
        )
        assert result["fullText"] == "MENU\n強化"
        assert len(result["fragments"]) == 2
        assert result["fragments"][0]["text"] == "MENU"

    def test_loads_png_files(self, tmp_path):
        tmpl = np.zeros((20, 30), dtype=np.uint8)
        cv2.imwrite(str(tmp_path / "btn_ok.png"), tmpl)
        cv2.imwrite(str(tmp_path / "btn_cancel.png"), tmpl)

        result = mash_cv._load_templates(str(tmp_path))
        assert result == {"ok": True, "count": 2}
        assert "btn_ok" in mash_cv.templates
        assert "btn_cancel" in mash_cv.templates

    def test_ignores_non_png(self, tmp_path):
        (tmp_path / "readme.txt").write_text("hello")
        tmpl = np.zeros((20, 30), dtype=np.uint8)
        cv2.imwrite(str(tmp_path / "icon.png"), tmpl)

        result = mash_cv._load_templates(str(tmp_path))
        assert result["count"] == 1

    def test_loads_subdirectory_templates_by_configured_relative_key(self, tmp_path):
        sub = tmp_path / "sub"
        sub.mkdir()
        tmpl = np.zeros((10, 10), dtype=np.uint8)
        cv2.imwrite(str(sub / "deep.png"), tmpl)

        result = mash_cv._load_templates(str(tmp_path))
        assert result["count"] == 1
        assert "deep" not in mash_cv.templates
        assert "sub/deep" in mash_cv.templates

        loaded = mash_cv._get_template("sub/deep")
        assert loaded is not None
        assert "sub/deep" in mash_cv.templates


class TestSetServer:
    """Direct unit tests for ``_set_server`` — no subprocess, no OCR.

    These cover the contract the Rust side relies on: response shape,
    case normalization, JP-default for unknown values, and the
    invariant that flipping the server invalidates the cached OCR
    engine so the next ``find_supports`` rebuilds against the right
    rec model.
    """

    def setup_method(self):
        from mash_cv import cv as _cv_module
        # Pin to JP at the top of every test so case-by-case
        # transitions are easy to reason about.
        _cv_module._current_server = "JP"
        _cv_module._ocr_engine = None

    def test_set_server_to_cn_normalizes_and_resets_ocr(self):
        from mash_cv import cv as _cv_module

        # Pretend an OCR engine was already built — flipping servers
        # must drop it so the next call rebuilds against the new model.
        sentinel = object()
        _cv_module._ocr_engine = sentinel

        resp = _cv_module._set_server("cn")
        assert resp == {"ok": True, "server": "CN", "ocrReset": True}
        assert _cv_module._current_server == "CN"
        assert _cv_module._ocr_engine is None

    def test_set_server_no_op_keeps_ocr_cache(self):
        from mash_cv import cv as _cv_module
        sentinel = object()
        _cv_module._ocr_engine = sentinel

        # Same server -> ocrReset=False, cached engine survives.
        resp = _cv_module._set_server("JP")
        assert resp == {"ok": True, "server": "JP", "ocrReset": False}
        assert _cv_module._ocr_engine is sentinel

    def test_set_server_unknown_value_falls_back_to_jp(self):
        from mash_cv import cv as _cv_module
        # An older Rust build that sends "us" should not crash the
        # sidecar; we coerce to JP and keep going.
        resp = _cv_module._set_server("us")
        assert resp["ok"] is True
        assert resp["server"] == "JP"
        assert _cv_module._current_server == "JP"

    def test_set_server_closes_worker_before_reset(self):
        from mash_cv import cv as _cv_module

        class Worker:
            reason = None

            def close(self, reason):
                self.reason = reason

        worker = Worker()
        _cv_module._ocr_engine = worker

        _cv_module._set_server("CN")

        assert worker.reason == "server-changed"
        assert _cv_module._ocr_engine is None


@pytest.mark.parametrize("value", [0, 128, 255, (11, 21, 31)])
def test_blank_region_skips_worker(monkeypatch, value):
    from mash_cv import cv
    monkeypatch.setattr(cv, "_get_ocr", lambda: pytest.fail("unexpected OCR"))
    image = np.full((50, 60, 3), value, np.uint8)
    assert cv._ocr_region(image, cv.DEFAULT_REGION) == {"fragments": [], "fullText": ""}


@pytest.mark.parametrize("contrast", [1, 7, 8])
@pytest.mark.parametrize("shape", [(30, 40), (30, 40, 3)])
def test_low_contrast_region_still_reaches_worker(monkeypatch, contrast, shape):
    from mash_cv import cv
    calls = []

    def worker(crop):
        calls.append(crop)
        return [], None

    monkeypatch.setattr(cv, "_get_ocr", lambda: worker)
    image = np.full(shape, 100, np.uint8)
    image[15, 20] += contrast
    cv._ocr_region(image, cv.DEFAULT_REGION)
    assert len(calls) == 1
    np.testing.assert_array_equal(calls[0], image)
