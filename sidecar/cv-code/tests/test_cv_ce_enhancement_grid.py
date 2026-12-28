"""CV regression tests: ce enhancement grid; exercised through the public facade."""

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
    _ce_enhancement_fixture,
    _clear_state,
    _load_craft_essence_enhancement_assets,
)


def test_read_craft_essence_grid_reads_level_breaks_lock_and_art():
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_inventory_strategy.png")

    result = mash_cv._read_craft_essence_grid(
        img,
        {
            "anchorTemplateKey": "enhancement_ce/item_ce_bar_bronze",
            "anchorTemplateReferenceWidth": 1920,
            "region": {"x": 0.055, "y": 0.251, "w": 0.755, "h": 0.747},
        },
    )

    assert result["found"] is True
    assert result["diagnostics"]["invalidCellCount"] == 0
    assert len(result["cells"]) == 21
    assert [
        (cell["level"], cell["levelCap"], cell["rarity"], cell["limitBreaks"])
        for cell in result["cells"][:11]
    ] == [
        (44, 50, 1, 4),
        (11, 55, 2, 4),
        (11, 55, 2, 4),
        (9, 55, 2, 4),
        (9, 55, 2, 4),
        (9, 55, 2, 4),
        (6, 50, 1, 4),
        (6, 50, 1, 4),
        (6, 50, 1, 4),
        (6, 50, 1, 4),
        (6, 50, 1, 4),
    ]
    assert [cell["locked"] for cell in result["cells"]] == [True] * 11 + [False] * 10
    assert min(cell["lockScore"] for cell in result["cells"][:11]) >= 0.70
    assert max(cell["lockScore"] for cell in result["cells"][11:]) <= 0.45
    assert result["cells"][0]["artFingerprint"] == result["cells"][6]["artFingerprint"]
    assert result["cells"][0]["artFingerprint"] != result["cells"][1]["artFingerprint"]
    assert result["diagnostics"]["scrollbarThumbY"] < 0.40
    assert result["diagnostics"]["scrollbarThumbTopY"] == pytest.approx(
        0.275, abs=0.005
    )


def test_recognize_ce_cell_levels_reads_whole_labels_at_2560px():
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_inventory_strategy.png")
    cmd = {
        "anchorTemplateKey": "enhancement_ce/item_ce_bar_bronze",
        "anchorTemplateReferenceWidth": 1920,
        "region": {"x": 0.055, "y": 0.251, "w": 0.755, "h": 0.747},
    }
    grid = mash_cv._find_item_grid(img, cmd)
    cells = grid["gridCells"]
    img = cv2.resize(img, (2560, 1440))
    levels = mash_cv.cv._recognize_ce_cell_levels(img, cells)
    assert len(levels) == 21
    assert [levels[index][0] for index in range(11)] == (
        [(44, 50)] + [(11, 55)] * 2 + [(9, 55)] * 3 + [(6, 50)] * 5
    )
    assert all(levels[index][0] == (1, 15) for index in range(11, 21))


def test_recognize_ce_cell_levels_requires_complete_confident_known_levels(monkeypatch):
    reads = [
        ("级11/55", 0.99),
        ("等级1/15", 0.95),
        ("等级11/55", 0.79),
        ("等级56/55", 0.99),
        ("等级1/99", 0.99),
        ("1155", 0.99),
        ("级11 1/55", 0.99),
        ("11/55 1/55", 0.99),
    ]

    class FakeOCR:
        def text_recognizer(self, crops):
            assert len(crops) == len(reads)
            assert all(crop.size for crop in crops)
            return reads, 0.01

    monkeypatch.setattr(runtime, "_get_ocr", FakeOCR)
    cells = [{"region": {"x": 0.1, "y": 0.2, "w": 0.1, "h": 0.2}}] * len(reads)
    assert mash_cv.cv._recognize_ce_cell_levels(
        np.zeros((1080, 1920, 3), dtype=np.uint8), cells
    ) == {
        0: ((11, 55), 0.99, "级11/55"),
        1: ((1, 15), 0.95, "等级1/15"),
    }


@pytest.mark.parametrize("mode", ("missing", "failure", "short_batch"))
def test_recognize_ce_cell_levels_preserves_detector_fallback(monkeypatch, mode):
    class FakeOCR:
        def text_recognizer(self, _crops):
            if mode == "failure":
                raise RuntimeError("worker failed")
            return [], 0.01

    monkeypatch.setattr(runtime, "_get_ocr", lambda: None if mode == "missing" else FakeOCR())
    cells = [{"region": {"x": 0.1, "y": 0.2, "w": 0.1, "h": 0.2}}]
    assert mash_cv.cv._recognize_ce_cell_levels(
        np.zeros((1080, 1920, 3), dtype=np.uint8), cells
    ) == {}


def test_read_craft_essence_material_grid_never_marks_unlocked_food_as_locked():
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_select_exp.png")

    result = mash_cv._read_craft_essence_grid(
        img,
        {
            "anchorTemplateKey": "enhancement_ce/item_ce_bar_bronze",
            "anchorTemplateReferenceWidth": 1920,
            "region": {"x": 0.055, "y": 0.251, "w": 0.755, "h": 0.747},
        },
    )

    assert result["found"] is True
    assert (result["cells"][0]["level"], result["cells"][0]["levelCap"]) == (6, 50)
    assert result["cells"][0]["locked"] is True
    for cell in result["cells"][1:]:
        assert (cell["level"], cell["levelCap"], cell["rarity"]) == (1, 10, 1)
        assert cell["locked"] is False
        assert cell["lockScore"] < 0.70


def test_read_craft_essence_grid_drops_extrapolated_empty_bottom_slots():
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_inventory_bottom_sparse.png")

    result = mash_cv._read_craft_essence_grid(
        img,
        {
            "anchorTemplateKey": "enhancement_ce/item_ce_bar_bronze",
            "anchorTemplateReferenceWidth": 1920,
            "region": {"x": 0.055, "y": 0.251, "w": 0.755, "h": 0.747},
        },
    )

    assert result["found"] is True
    assert result["diagnostics"]["gridCellCount"] == 21
    assert result["diagnostics"]["visibleCellCount"] == 15
    assert result["diagnostics"]["invalidCellCount"] == 0
    assert result["diagnostics"]["scrollbarThumbY"] > 0.85
    assert result["diagnostics"]["scrollbarThumbTopY"] > 0.75
    assert len(result["cells"]) == 15
    assert sum(
        cell["level"] == 1
        and cell["levelCap"] == 10
        and cell["rarity"] == 1
        and not cell["locked"]
        for cell in result["cells"]
    ) == 5


def test_read_craft_essence_material_grid_marks_only_same_target_food():
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture("enhancement_ce_material_same_target_markers.png")

    result = mash_cv._read_craft_essence_grid(
        img,
        {
            "anchorTemplateKey": "enhancement_ce/item_ce_bar_bronze",
            "anchorTemplateReferenceWidth": 1920,
            "region": {"x": 0.055, "y": 0.251, "w": 0.755, "h": 0.747},
        },
    )

    assert result["found"] is True
    same_target = [cell for cell in result["cells"] if cell["sameAsTarget"]]
    assert len(same_target) == 4
    assert all(
        cell["level"] == 1
        and cell["levelCap"] == 10
        and cell["rarity"] == 1
        and not cell["locked"]
        and cell["sameAsTargetText"] == "突破极限"
        and cell["sameAsTargetConfidence"]
        >= result["diagnostics"]["sameTargetOcrMinConfidence"]
        and cell["sameAsTargetScore"]
        >= result["diagnostics"]["sameTargetMinScore"]
        for cell in same_target
    )
    assert max(
        cell["sameAsTargetScore"]
        for cell in result["cells"]
        if not cell["sameAsTarget"]
    ) < result["diagnostics"]["sameTargetMinScore"]


@pytest.mark.parametrize(
    "fixture",
    (
        "enhancement_ce_inventory_strategy.png",
        "enhancement_ce_select_ce_with_existing_target.png",
    ),
)
def test_read_craft_essence_grid_rejects_yellow_art_without_same_target_text(
    fixture,
):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture(fixture)

    result = mash_cv._read_craft_essence_grid(
        img,
        {
            "anchorTemplateKey": "enhancement_ce/item_ce_bar_bronze",
            "anchorTemplateReferenceWidth": 1920,
            "region": {"x": 0.055, "y": 0.251, "w": 0.755, "h": 0.747},
        },
    )

    assert result["found"] is True
    assert max(cell["sameAsTargetScore"] for cell in result["cells"]) >= (
        result["diagnostics"]["sameTargetMinScore"]
    )
    assert all(not cell["sameAsTarget"] for cell in result["cells"])
    assert all(cell["sameAsTargetText"] == "" for cell in result["cells"])


@pytest.mark.parametrize(
    "fixture",
    (
        "enhancement_ce_inventory_clipped_rows.png",
        "enhancement_ce_inventory_clipped_rows_live.png",
        "enhancement_ce_inventory_clipped_rows_next.png",
    ),
)
def test_read_craft_essence_grid_drops_clipped_rows_during_scroll(fixture):
    _load_craft_essence_enhancement_assets()
    img = _ce_enhancement_fixture(fixture)

    result = mash_cv._read_craft_essence_grid(
        img,
        {
            "anchorTemplateKey": "enhancement_ce/item_ce_bar_bronze",
            "anchorTemplateReferenceWidth": 1920,
            "region": {"x": 0.055, "y": 0.251, "w": 0.755, "h": 0.747},
        },
    )

    assert result["found"] is True
    assert result["diagnostics"]["invalidCellCount"] == 0
    assert len(result["cells"]) == 21
    assert all(
        cell["level"] == 1
        and cell["levelCap"] == 15
        and cell["rarity"] == 2
        and not cell["locked"]
        for cell in result["cells"]
    )
