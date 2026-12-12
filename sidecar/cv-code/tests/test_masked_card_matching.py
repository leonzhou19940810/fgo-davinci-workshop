"""Selected-servant identity templates ignore the temporary bottom ribbon."""

from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv.cv import _match_template_region_multiscale


@pytest.mark.parametrize("width,height", [(960, 540), (1920, 1080), (2560, 1440)])
def test_card_match_survives_changed_ribbon_and_zero_energy_background(width, height):
    image = cv2.imread(str(Path(__file__).parent / "test_data/cn_ember_batch/servants.png"))
    assert image is not None
    card = image[144:280, 49:177].copy()
    mask = np.full(card.shape[:2], 255, dtype=np.uint8)
    mask[96:] = 0
    image[240:280, 49:177] = 220
    # A second identical card must remain discoverable outside the first hit.
    image[144:280, 196:324] = image[144:280, 49:177]
    image = cv2.resize(image, (width, height), interpolation=cv2.INTER_AREA)
    size = (round(128 / 960 * width), round(136 / 540 * height))
    card = cv2.resize(card, size, interpolation=cv2.INTER_AREA)
    mask = cv2.resize(mask, size, interpolation=cv2.INTER_AREA)
    for left, expected_left in [(49, 49), (178, 196)]:
        result = _match_template_region_multiscale(
            image, card,
            {"x": left / 960, "y": 132 / 540, "w": (746 - left) / 960, "h": 398 / 540},
            0.95, scales=(1.0,), mask=mask,
        )
        assert result["found"] is True
        assert np.isfinite(result["score"])
        assert result["score"] > 0.99
        assert result["region"]["x"] == pytest.approx(expected_left / 960, abs=1 / width)
        assert result["region"]["y"] == pytest.approx(144 / 540, abs=1 / height)


def test_masked_card_on_black_background_is_a_finite_miss():
    image = np.zeros((140, 150, 3), dtype=np.uint8)
    card = np.arange(20 * 30, dtype=np.uint8).reshape(20, 30)
    result = _match_template_region_multiscale(
        image, card, {"x": 0, "y": 0, "w": 1, "h": 1}, 0.95,
        scales=(1.0,), mask=np.full_like(card, 255),
    )
    assert result["found"] is False
    assert np.isfinite(result["score"])
