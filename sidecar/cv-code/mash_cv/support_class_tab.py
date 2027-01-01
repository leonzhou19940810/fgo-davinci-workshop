"""Which class tab of the CN support page is selected.

The selected tab has a bright blue line around its diamond. A tap while the page still
loads is lost, and the page then opens on whatever class it likes.
"""

import numpy as np

# 全, 剑, 弓, 枪, 骑, 术, 杀, 狂, EXTRA, 合. Middle of each diamond at 16:9.
TABS = ("all", "saber", "archer", "lancer", "rider", "caster", "assassin", "berserker", "extra", "mix")
_X = tuple(0.0719 + 0.05274 * i for i in range(len(TABS)))
_Y = 0.178
# The line runs at this distance from the middle, measured along x.
_NEAR, _FAR = 0.0270, 0.0385
# Recorded: 200 and more when selected, 115 at most otherwise, orange EXTRA included.
_SELECTED, _LEAD = 160.0, 50.0


def _edge(blue: np.ndarray, x: float, sx: int, sy: int) -> float:
    """Blueness of one edge of the diamond: the line is found where it is brightest."""
    h, w = blue.shape
    best = 0.0
    for reach in np.linspace(_NEAR, _FAR, 15):
        points = [
            blue[
                min(h - 1, max(0, round((_Y + sy * reach * (1 - t) * 16 / 9) * h))),
                min(w - 1, max(0, round((x + sx * reach * t) * w))),
            ]
            for t in (0.35, 0.45, 0.55, 0.65)
        ]
        best = max(best, float(np.median(points)))
    return best


def read_support_class_tab(img: np.ndarray) -> dict:
    """{"tab": name or None, "scores": [...]}. None when no tab stands out."""
    blue = img[:, :, 0].astype(np.float32) - img[:, :, 2].astype(np.float32)
    # Class arrows and the staff of 术 hide up to two edges.
    scores = [
        float(np.mean(sorted(_edge(blue, x, sx, sy) for sx in (-1, 1) for sy in (-1, 1))[2:]))
        for x in _X
    ]
    order = np.argsort(scores)[::-1]
    clear = scores[order[0]] >= _SELECTED and scores[order[0]] - scores[order[1]] >= _LEAD
    return {"tab": TABS[order[0]] if clear else None, "scores": [round(s, 1) for s in scores]}
