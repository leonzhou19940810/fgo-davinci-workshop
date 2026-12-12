"""CV regression tests: item grid; exercised through the public facade."""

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
    _PROD_TEMPLATES_DIR,
    _TEST_SCREENSHOTS_DIR,
    _ce_enhancement_fixture,
    _clear_state,
    _load_craft_essence_enhancement_assets,
    _make_bgr_image,
)


class TestFindEnhancementServantGrid:
    def _load(self):
        result = mash_cv._load_templates(_PROD_TEMPLATES_DIR)
        assert result["ok"] is True
        assert "text_servant_avatar_bottom_line" in mash_cv.templates

    def test_servant_select_partial_grid_infers_reference_col_two(self):
        self._load()
        img = cv2.imread(
            os.path.join(_TEST_SCREENSHOTS_DIR, "servant_select_partial_grid.png")
        )
        assert img is not None

        result = mash_cv._find_enhancement_servant_grid(img, {"faceTemplatePaths": []})

        assert result["diagnostics"]["failReason"] == "no_face_templates"
        assert len(result["anchors"]) >= 2
        assert result["referenceAnchor"]["col"] == 2
        assert len(result["gridCells"]) >= 21
        assert [c["col"] for c in result["gridCells"][:7]] == list(range(7))

    def test_no_anchor_returns_clear_diagnostics(self):
        self._load()
        img = _make_bgr_image(800, 600, bgr=(32, 32, 32))

        result = mash_cv._find_enhancement_servant_grid(img, {"faceTemplatePaths": []})

        assert result["found"] is False
        assert result["diagnostics"]["failReason"] == "no_anchors"
        assert result["anchors"] == []
        assert result["gridCells"] == []


@pytest.mark.parametrize("width", (1920, 2560))
def test_find_item_grid_returns_first_craft_essence_cell(width):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_select_ce.png")
    if width != img.shape[1]:
        img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])))

    result = mash_cv._find_item_grid(
        img,
        {
            "anchorTemplateKey": "enhancement_ce/item_ce_bar_bronze",
            "anchorTemplateReferenceWidth": 1920,
            "region": {"x": 0.055, "y": 0.251, "w": 0.755, "h": 0.747},
        },
    )

    assert result["found"]
    assert len(result["anchors"]) == 21
    assert len(result["gridCells"]) == 21
    first = result["gridCells"][0]
    assert (first["row"], first["col"]) == (0, 0)
    assert first["region"]["x"] == pytest.approx(0.0564, abs=0.002)
    assert first["region"]["y"] == pytest.approx(0.2616, abs=0.002)
