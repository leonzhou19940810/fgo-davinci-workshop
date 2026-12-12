from pathlib import Path

import cv2
import pytest

from mash_cv.ember_materials import find_ember_materials
from mash_cv.host.io import read_image


@pytest.mark.parametrize("width", [1280, 1920])
@pytest.mark.parametrize("file,area,stars,chosen,empty", [
    ("list", "list", [4, 4, 5, 5], 1, None),
    ("servants", "list", [], 0, None),
    ("tray", "tray", [5, 5, 4, 4], 0, 16),
    ("confirm", "confirmation", [5] * 9, 0, None),
])
def test_recognizes_only_ember_art_and_counts_every_material(file, area, stars, chosen, empty, width):
    path = Path(__file__).parent / "test_data/cn_ember_batch" / f"{file}.png"
    image = cv2.resize(read_image(str(path)), (width, width * 9 // 16))
    view = find_ember_materials(image, area)
    assert [c["stars"] for c in view["cards"]] == stars
    assert sum(c["selected"] for c in view["cards"]) == chosen
    assert view["empty"] == empty
