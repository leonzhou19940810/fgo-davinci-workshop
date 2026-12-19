"""Read CN free-quest reward and three-phase progress from the selected row.

Catalog phases are deliberately not an input: these are observations of pixels.
An absent reward or an unreadable progress strip never means cleared.
"""
from functools import lru_cache
from pathlib import Path
import re

import cv2
import numpy as np

from .host.io import read_image


@lru_cache(maxsize=4)
def _template(name):
    image = read_image(str(Path(__file__).with_name("assets") / "cn_free_quest" / f"{name}.png"))
    if image is None:
        raise ValueError(f"missing free-quest template: {name}")
    return image


def _glyph_state(image, name, x, y):
    """Return filled/unfilled only if the glyph itself was matched."""
    template = _template(name)
    h, w = template.shape[:2]
    left, top = max(0, x - 7), max(0, y - 7)
    roi = image[top:y + h + 7, left:x + w + 7]
    if roi.shape[0] < h or roi.shape[1] < w:
        return None
    gray = cv2.cvtColor(template, cv2.COLOR_BGR2GRAY)
    score = cv2.matchTemplate(cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY), gray, cv2.TM_CCOEFF_NORMED)
    _, confidence, _, (dx, dy) = cv2.minMaxLoc(score)
    if confidence < .80:
        return None
    sample = roi[dy:dy+h, dx:dx+w].astype(np.int16)
    mask = (gray > 65) & (gray < 170) & (np.ptp(template.astype(np.int16), axis=2) < 28)
    if mask.sum() < 40:
        return None
    colors = sample[mask]
    is_blue = (colors[:, 0] - colors[:, 2] > 32) & (colors[:, 1] - colors[:, 2] > 20)
    blue = np.mean(is_blue)
    muted_unfilled = np.mean((~is_blue) & (np.ptp(colors, axis=1) < 60) & (colors.mean(axis=1) < 200))
    if blue > .75:
        return True
    if muted_unfilled > .75:
        return False
    return None


_FIRST_ARROW_X = 1355


def _progress(image, row_top):
    # Free Quest shows two arrows followed by infinity for its third phase.
    states = [_glyph_state(image, "arrow", x, row_top + 120) for x in (_FIRST_ARROW_X, 1394)]
    states.append(_glyph_state(image, "infinity", 1447, row_top + 121))
    if None in states or any(not states[i] and states[i+1] for i in range(2)):
        return None, None
    return sum(states), 3


def read_cn_free_quest(image, title_region, recognize, text_recognizer=None):
    result = {"progress": None, "total": None, "rewardClaimed": None,
              "firstClearCrystal": None, "rewardConflict": False,
              "ap": None, "apConflict": False,
              "apObserved": [], "evidence": "未能确认自由关首通状态"}
    try:
        cy = float(title_region["y"]) + float(title_region["h"]) / 2
    except (KeyError, TypeError, ValueError):
        return result
    row_top = round(cy * 1080 - 40)
    if not 135 <= row_top <= 855:
        return result
    img = cv2.resize(image, (1920, 1080), interpolation=cv2.INTER_AREA)
    # The completed ribbon sits just below the card. Do not include the next row.
    region = {"x": .485, "y": row_top/1080, "w": .48, "h": min(245, 1080-row_top)/1080}
    fragments = recognize(img, region).get("fragments", [])
    confident = [f for f in fragments if f.get("ocrConfidence", 0) >= .90]
    def key(text):
        return re.sub(r"[\s！!。.—-]", "", text).upper()
    def in_row(f):
        rect = f["region"]
        y = (rect["y"] + rect["h"]/2) * 1080
        return row_top <= y <= row_top+245
    row_raw = [f for f in fragments if in_row(f)]
    confident = [f for f in confident if in_row(f)]
    ap_confident = [f for f in row_raw if f.get("ocrConfidence", 0) >= .88]
    from .cn_story_quest import _verify_ap
    reading = _verify_ap(
        img,
        ap_confident,
        row_raw,
        row_top,
        recognize,
        text_recognizer,
        is_free_quest=True,
        arrow_x=_FIRST_ARROW_X,
    )
    result["ap"] = reading.ap
    result["apConflict"] = reading.conflict
    result["apObserved"] = reading.observed
    pending = any(key(f["text"]) == "首次报酬" and f["region"]["x"] > .83 for f in confident)
    acquired = any(key(f["text"]) == "已获取" and f["region"]["x"] > .83 for f in confident)
    completed = any(key(f["text"]) in ("CLEAR", "完成") and .485 <= f["region"]["x"] < .61
                    and row_top+175 <= (f["region"]["y"]+f["region"]["h"]/2)*1080 <= row_top+245
                    for f in confident)
    cleared = acquired or completed
    if pending and cleared:
        result["rewardConflict"] = True
        result["evidence"] = "首次报酬与已完成读数冲突，请重新核对"
        return result
    progress, total = _progress(img, row_top)
    result.update(progress=progress, total=total)
    if pending:
        template = _template("crystal")
        roi = img[row_top+75:row_top+195, 1640:1785]
        h, w = template.shape[:2]
        if roi.shape[0] >= h and roi.shape[1] >= w:
            score = cv2.matchTemplate(roi, template, cv2.TM_CCOEFF_NORMED).max()
            result["firstClearCrystal"] = True if score >= .86 else None
        result["rewardClaimed"] = False
        result["evidence"] = "画面显示首次报酬" + ("圣晶石" if result["firstClearCrystal"] else "，奖励图标待核对")
    elif cleared:
        result["rewardClaimed"] = True
        result["evidence"] = "画面明确显示" + ("奖励已获取" if acquired else "完成标记")
    if progress is not None:
        result["evidence"] += f"；任务进度 {progress}/{total}"
    return result
