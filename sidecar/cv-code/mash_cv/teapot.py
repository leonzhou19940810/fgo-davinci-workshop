"""Read the teapot control on an already identified team-confirmation frame."""
from functools import lru_cache
from pathlib import Path

import cv2
import numpy as np

from mash_cv.host.io import read_image


@lru_cache(maxsize=8)
def _template(name):
    icon = read_image(str(Path(__file__).parent / "assets" / (name + ".png")), cv2.IMREAD_GRAYSCALE)
    if icon is None:
        raise ValueError(f"缺少模板 {name}")
    return icon


def read_teapot(frame):
    return _read_switch(frame, "teapot", (0.43, 0.85, 0.83, 1.0), (189, 43), False)


def read_quest_items(frame, repeat):
    if repeat:
        # The repeat dialog lays out the available items side by side, or
        # centres a single item. Locate each by artwork, never by column.
        area = (0.16, 0.50, 0.83, 0.82)
    else:
        area = (0.43, 0.85, 0.83, 1.0)
    return {
        "teapot": _read_switch(frame, "teapot", area, (189, 43), True),
        "stormPod": _read_switch(frame, "storm-pod", area, (177, 44), True),
    }


def _read_switch(frame, name, area, offset, check_text):
    height, width = frame.shape[:2]
    x0, y0, x1, y1 = [round(n * s) for n, s in zip(area, (width, height, width, height))]
    gray = cv2.cvtColor(frame[y0:y1, x0:x1], cv2.COLOR_BGR2GRAY)
    icon = _template(name)
    # FGO scales the landscape HUD to fit the game viewport.
    scale = min(width / 1920, height / 1080)
    size = (max(1, round(icon.shape[1] * scale)), max(1, round(icon.shape[0] * scale)))
    if gray.shape[0] < size[1] or gray.shape[1] < size[0]:
        return {"state": "unknown"}
    template = cv2.resize(icon, size, interpolation=cv2.INTER_AREA)
    matches = cv2.matchTemplate(gray, template, cv2.TM_CCOEFF_NORMED)
    _, score, _, (left, top) = cv2.minMaxLoc(matches)
    if score < 0.62:
        return {"state": "absent"}
    if score < 0.83:
        return {"state": "unknown"}

    # Offset from the flask to the centre of the switch, measured on the
    # 1920x1080 HUD. Sample its coloured body, excluding rim and expiry text.
    x = x0 + left + round(offset[0] * scale)
    y = y0 + top + round(offset[1] * scale)
    radius = max(1, round(24 * scale))
    if x-radius < 0 or x+radius >= width or y-radius < 0 or y+radius >= height:
        return {"state": "unknown"}
    hsv = cv2.cvtColor(frame[y-radius:y+radius, x-radius:x+radius], cv2.COLOR_BGR2HSV)
    hue, saturation, value = cv2.split(hsv)
    vivid = (saturation > 85) & (value > 95)
    if np.mean(vivid & (hue >= 8) & (hue <= 36)) >= 0.43:
        state = "on"
    elif np.mean(vivid & (hue >= 90) & (hue <= 125)) >= 0.43:
        state = "off"
    else:
        return {"state": "unknown"}
    if check_text:
        glyph = cv2.resize(_template("switch-" + state), None, fx=scale, fy=scale)
        patch = cv2.cvtColor(frame[y-radius:y+radius, x-radius:x+radius], cv2.COLOR_BGR2GRAY)
        if float(cv2.matchTemplate(patch, glyph, cv2.TM_CCOEFF_NORMED).max()) < 0.72:
            return {"state": "unknown"}
    return {"state": state, "point": {"x": x / width, "y": y / height}}
