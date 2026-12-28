"""CV regression tests: ce enhancement target; exercised through the public facade."""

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
)


@pytest.mark.parametrize(
    ("text", "expected"),
    (
        ("等级44/50", (44, 50)),
        ("等级11/\n55", (11, 55)),
        ("等级9755", (9, 55)),
        ("等级1715", (1, 15)),
        ("等级6/550", None),
        ("755", None),
        ("等级1/100", (1, 100)),
        ("999/100", None),
    ),
)
def test_parse_ce_level_text_is_limited_to_known_strategy_caps(text, expected):
    assert mash_cv.cv._parse_ce_level_text(text) == expected


@pytest.mark.parametrize(
    ("text", "expected"),
    (
        ("等级1/10", (1, 10)),
        ("1110", (1, 10)),
        ("32150", (32, 50)),
        ("等级15/100", (15, 100)),
        ("151100", (15, 100)),
        ("991100", (99, 100)),
        ("100/100", (100, 100)),
        ("10/2 120", (10, 20)),
        ("等级10/2\n120", (10, 20)),
        ("等级1/15", None),
        ("32/55", None),
        ("32155", None),
        ("999/100", None),
        ("10/3 120", None),
        ("10/2 150", None),
        ("10/2 125", None),
        ("10/2120", None),
        ("10/2 120 50", None),
        ("30/2 120", None),
    ),
)
def test_parse_ce_main_level_text_only_accepts_strategy_target_caps(text, expected):
    assert mash_cv.cv._parse_ce_main_level_text(text) == expected


@pytest.mark.parametrize(
    ("text", "expected"),
    (
        ("110", 10),
        ("120", 20),
        ("31 120", 20),
        ("150", 50),
        ("1100", 100),
        ("31 120 120", 20),
        ("110 120", None),
        ("199", None),
        ("3120", None),
        ("1203", None),
        ("等级120", None),
        ("120/20", None),
    ),
)
def test_parse_ce_main_cap_only_requires_unique_exact_token(text, expected):
    assert mash_cv.cv._parse_ce_main_cap_only_text(text) == expected


def test_read_craft_essence_main_reads_non_five_star_target():
    img = _ce_enhancement_fixture("enhancement_ce_main_selected_not_ready.png")
    result = mash_cv._read_craft_essence_main_target(img)

    assert result["found"] is True
    assert result["level"] == 32
    assert result["levelCap"] == 50


def test_read_craft_essence_main_reads_one_star_base(monkeypatch):
    monkeypatch.setattr(
        runtime,
        "_ocr_region",
        lambda _img, _region, **_kwargs: {
            "fragments": [{"text": "等级1/10", "ocrConfidence": 0.99}],
            "fullText": "等级1/10",
        },
    )

    result = mash_cv._read_craft_essence_main_target(
        np.zeros((1080, 1920, 3), dtype=np.uint8)
    )

    assert result["found"] is True
    assert result["level"] == 1
    assert result["levelCap"] == 10


def test_read_craft_essence_main_recovers_split_repeated_level_ocr(monkeypatch):
    monkeypatch.setattr(
        runtime,
        "_ocr_region",
        lambda _img, _region, **_kwargs: {
            "fragments": [
                {"text": "10/2", "ocrConfidence": 0.99},
                {"text": "120", "ocrConfidence": 0.99},
            ],
            "fullText": "10/2 120",
        },
    )

    result = mash_cv._read_craft_essence_main_target(
        np.zeros((1080, 1920, 3), dtype=np.uint8)
    )

    assert result["found"] is True
    assert result["level"] == 10
    assert result["levelCap"] == 20


def test_read_craft_essence_main_retries_incomplete_ocr_with_upscale(
    monkeypatch,
):
    scales = []

    def fake_ocr(_img, _region, *, scale=1.0):
        scales.append(scale)
        text = "120" if scale == 1.0 else "等级13/20"
        return {
            "fragments": [{"text": text, "ocrConfidence": 0.99}],
            "fullText": text,
        }

    monkeypatch.setattr(runtime, "_ocr_region", fake_ocr)

    result = mash_cv._read_craft_essence_main_target(
        np.zeros((1080, 1920, 3), dtype=np.uint8)
    )

    assert result["found"] is True
    assert result["level"] == 13
    assert result["levelCap"] == 20
    assert scales == [1.0, 1.5]


def test_read_craft_essence_main_reports_cap_from_incomplete_upscaled_reads(
    monkeypatch,
):
    scales = []

    def fake_ocr(_img, _region, *, scale=1.0):
        scales.append(scale)
        return {
            "fragments": [{"text": "120", "ocrConfidence": 0.99}],
            "fullText": "120",
        }

    monkeypatch.setattr(runtime, "_ocr_region", fake_ocr)

    result = mash_cv._read_craft_essence_main_target(
        np.zeros((1080, 1920, 3), dtype=np.uint8)
    )

    assert result["found"] is False
    assert result["level"] is None
    assert result["levelCap"] == 20
    assert result["text"] == "120"
    assert scales == [1.0, 1.5, 2.5]


def test_read_craft_essence_main_reports_cap_from_split_ocr_tokens(
    monkeypatch,
):
    monkeypatch.setattr(
        runtime,
        "_ocr_region",
        lambda _img, _region, **_kwargs: {
            "fragments": [
                {"text": "31", "ocrConfidence": 0.99},
                {"text": "120", "ocrConfidence": 0.99},
            ],
            "fullText": "31 120",
        },
    )

    result = mash_cv._read_craft_essence_main_target(
        np.zeros((1080, 1920, 3), dtype=np.uint8)
    )

    assert result["found"] is False
    assert result["level"] is None
    assert result["levelCap"] == 20
    assert result["text"] == "31 120"


def test_read_craft_essence_main_rejects_ambiguous_cap_only_evidence(
    monkeypatch,
):
    def fake_ocr(_img, _region, *, scale=1.0):
        text = "120" if scale == 1.0 else "150"
        return {
            "fragments": [{"text": text, "ocrConfidence": 0.99}],
            "fullText": text,
        }

    monkeypatch.setattr(runtime, "_ocr_region", fake_ocr)

    result = mash_cv._read_craft_essence_main_target(
        np.zeros((1080, 1920, 3), dtype=np.uint8)
    )

    assert result["found"] is False
    assert result["level"] is None
    assert result["levelCap"] is None


def test_read_craft_essence_main_rejects_unknown_cap(monkeypatch):
    monkeypatch.setattr(
        runtime,
        "_ocr_region",
        lambda _img, _region, **_kwargs: {
            "fragments": [{"text": "等级1/99", "ocrConfidence": 0.99}],
            "fullText": "等级1/99",
        },
    )

    result = mash_cv._read_craft_essence_main_target(
        np.zeros((1080, 1920, 3), dtype=np.uint8)
    )

    assert result["found"] is False
    assert result["level"] is None
    assert result["levelCap"] is None
