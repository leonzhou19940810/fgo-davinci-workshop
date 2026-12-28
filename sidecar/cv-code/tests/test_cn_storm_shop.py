"""Actual shop count crops must survive the production Rust ROI and scaling."""

import json
from pathlib import Path
import re

import cv2
import numpy as np
import pytest

from mash_cv import cv, runtime
from mash_cv.host.io import read_image


ROOT = Path(__file__).resolve().parents[3]
DATA = Path(__file__).parent / "test_data/cn_storm_shop"
AUTOMATION = ROOT / "src-tauri/src/commands/automation"
RUST = AUTOMATION / "cn_storm_pod_shop/readings.rs"
READINGS = json.loads(
    (AUTOMATION / "fixtures/storm-shop/list-owned-counts.json").read_text()
)


def production_region(title_y):
    # Bind the replay to the actual reader, rather than a duplicated test-only
    # rectangle that could still pass after production crops the digit again.
    reader = re.search(r"fn list_owned_bounds\([^}]+\}", RUST.read_text())
    assert reader, "Update the image replay when the production stock reader moves"
    body = reader.group()
    values = re.search(
        r"area\(([\d.]+), title_y \+ ([\d.]+), ([\d.]+), ([\d.]+)\)", body
    )
    assert values, "Update the image replay when the production ROI changes shape"
    x, offset, width, height = map(float, values.groups())
    return dict(x=x, y=title_y + offset, w=width, h=height)


@pytest.fixture(scope="module", autouse=True)
def cn_ocr():
    prior = runtime._current_server
    cv._set_server("CN")
    yield
    cv._release_ocr("storm-shop-test-complete")
    cv._set_server(prior)


@pytest.mark.parametrize("width", [1280, 1920, 2560])
@pytest.mark.parametrize("reading", READINGS, ids=lambda row: f"owned-{row['expected']}")
def test_real_shop_inventory_crop_at_production_region(reading, width):
    source_width, source_height = reading["sourceSize"]
    frame = np.zeros((source_height, source_width, 3), dtype=np.uint8)
    crop = read_image(str(DATA / reading["crop"]))
    assert crop is not None
    x, y = reading["cropOrigin"]
    height, crop_width = crop.shape[:2]
    frame[y:y + height, x:x + crop_width] = crop
    if width != source_width:
        frame = cv2.resize(
            frame, (width, round(source_height * width / source_width)),
            interpolation=cv2.INTER_AREA if width < source_width else cv2.INTER_CUBIC,
        )
    result = cv._ocr_region(frame, production_region(reading["titleY"]))
    values = [
        int(row["text"])
        for row in result["fragments"]
        if row["ocrConfidence"] >= 0.92 and row["text"].isascii() and row["text"].isdigit()
    ]
    assert values == [reading["expected"]], result
