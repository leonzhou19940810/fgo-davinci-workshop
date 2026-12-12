from pathlib import Path

import numpy as np

from mash_cv.ember_stock import read_ember_stock
from mash_cv.host.io import read_image


def test_inventory_distinguishes_empty_and_unreadable_cells():
    frame = np.zeros((1080, 1920, 3), np.uint8)
    def unreadable(_frame, _region):
        return {"fragments": []}
    assert "error" in read_ember_stock(frame, unreadable)
    frame[258:1040, 1550:1920] = read_image(str(Path(__file__).parent / "test_data/cn_enhancement/stock-sidebar.png"))
    rows = read_ember_stock(frame, unreadable)["rows"]
    occupied = {(1, 0), (4, 0), (5, 1), (6, 0), (7, 0)}
    assert rows == [[None if (r, c) in occupied else 0 for c in range(5)] for r in range(8)]
