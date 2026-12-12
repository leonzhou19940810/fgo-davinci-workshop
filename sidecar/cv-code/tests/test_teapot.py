from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv.host.io import read_image
from mash_cv.teapot import read_teapot

DATA = Path(__file__).parent / "test_data"


@pytest.mark.parametrize("state", ["on", "off"])
@pytest.mark.parametrize("width", [1920, 1280, 2560])
def test_teapot_reads_button_from_real_cn_control_crops(state, width):
    crop = read_image(str(DATA / f"teapot/{state}.png"))
    frame = np.zeros((1080, 1920, 3), np.uint8)
    frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop
    result = read_teapot(cv2.resize(frame, (width, width * 9 // 16)))
    assert result["state"] == state
    assert result["point"]["x"] == pytest.approx(0.69, abs=0.008)
    assert result["point"]["y"] == pytest.approx(0.94, abs=0.012)


def test_teapot_absent_and_unreadable_are_distinct():
    frame = read_image(str(DATA / "screenshots/team_confirm.png"))
    assert read_teapot(frame)["state"] == "off"  # JP OFF, empty inventory
    unavailable = read_image(str(DATA / "screenshots/team_confirm_cn_olga.png"))
    assert read_teapot(unavailable)["state"] == "absent"
    crop = read_image(str(DATA / "teapot/on.png"))
    frame = np.zeros((1080, 1920, 3), np.uint8)
    frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop
    frame[982:1055, 1290:1360] = 90
    assert read_teapot(frame)["state"] == "unknown"


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_distinguishes_storm_pod_and_teapot_on_actual_cn_screens(width):
    from mash_cv.teapot import read_quest_items

    def resize(image):
        return cv2.resize(image, (width, width * 9 // 16))

    frame = np.zeros((1080, 1920, 3), np.uint8)
    crop = read_image(str(DATA / "teapot/repeat-controls.png"))
    frame[590:800, 590:1300] = crop
    controls = read_quest_items(resize(frame), True)
    assert controls["stormPod"]["state"] == controls["teapot"]["state"] == "off"
    assert controls["stormPod"]["point"]["x"] < controls["teapot"]["point"]["x"]
    single = read_image(str(DATA / "screenshots/team_confirm_cn_olga.png"))
    controls = read_quest_items(resize(single), False)
    assert controls["stormPod"]["state"] == "on"
    assert controls["teapot"]["state"] == "absent"
