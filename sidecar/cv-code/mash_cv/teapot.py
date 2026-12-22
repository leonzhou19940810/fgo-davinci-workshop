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
    tea_offset, pod_offset = (189, 43), (177, 44)
    tea = _read_switch(frame, "teapot", area, tea_offset, True)
    pod = _read_switch(frame, "storm-pod", area, pod_offset, True)
    # Only a verified switch (artwork, colour and glyph) can explain a
    # weak match. Never replace a positive ON/OFF reading of either item.
    if pod["state"] == "unknown" and "point" in tea:
        pod = _read_switch(frame, "storm-pod", area, pod_offset, True,
                           (tea["point"], "teapot", tea_offset), mask_help=not repeat)
    elif tea["state"] == "unknown" and "point" in pod:
        tea = _read_switch(frame, "teapot", area, tea_offset, True,
                           (pod["point"], "storm-pod", pod_offset), mask_help=not repeat)
    return {
        "teapot": tea,
        "stormPod": pod,
        "teapotIconVisible": tea.get("iconVisible", False) or "point" in tea,
        "stormPodIconVisible": pod.get("iconVisible", False) or "point" in pod,
    }


def _exclude_occupied_slot(matches, frame, occupied, scale, origin, size, *, mask_help=False):
    point, name, offset = occupied
    x = round(point["x"] * frame.shape[1])
    y = round(point["y"] * frame.shape[0])
    left, top = x - round(offset[0] * scale), y - round(offset[1] * scale)
    h, w = (round(n * scale) for n in _template(name).shape)
    # A confirmed glyph and artwork already identify this slot, even under
    # the limited-formation dimmer. matchTemplate indexes top-left corners.
    # Exclude only candidates overlapping this icon, caption or switch rim,
    # never the adjacent slot. Strong artwork matches bypass this mask.
    radius = round(42 * scale)
    x0 = left - origin[0] - size[0] // 2
    y0 = min(top, y-radius) - origin[1] - size[1] // 2
    x1 = max(left+w, x+radius) - origin[0]
    y1 = max(top+h, y+radius) - origin[1]
    matches[max(0, y0):max(0, y1), max(0, x0):max(0, x1)] = -1
    if mask_help:
        # Only TeamConfirm has a (?) beside the rotating slot. These offsets
        # already describe candidate top-lefts relative to the confirmed icon.
        u, v = left - origin[0], top - origin[1]
        x0, x1 = u - round(140 * scale), u - round(75 * scale)
        # The lower rim also peaks near (-138, +51), extending to +56.
        y0, y1 = v - round(10 * scale), v + round(56 * scale)
        matches[max(0, y0):max(0, y1+1), max(0, x0):max(0, x1+1)] = -1


def _read_switch(frame, name, area, offset, check_text, occupied=None, *, mask_help=False):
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
    if occupied and matches.max() < 0.83:
        _exclude_occupied_slot(matches, frame, occupied, scale, (x0, y0), size, mask_help=mask_help)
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
        return {"state": "unknown", "iconVisible": True}
    hsv = cv2.cvtColor(frame[y-radius:y+radius, x-radius:x+radius], cv2.COLOR_BGR2HSV)
    hue, saturation, value = cv2.split(hsv)
    vivid = (saturation > 85) & (value > 95)
    if np.mean(vivid & (hue >= 8) & (hue <= 36)) >= 0.43:
        state = "on"
    elif np.mean(vivid & (hue >= 90) & (hue <= 125)) >= 0.43:
        state = "off"
    else:
        return {"state": "unknown", "iconVisible": True}
    if check_text:
        glyph = cv2.resize(_template("switch-" + state), None, fx=scale, fy=scale)
        patch = cv2.cvtColor(frame[y-radius:y+radius, x-radius:x+radius], cv2.COLOR_BGR2GRAY)
        if float(cv2.matchTemplate(patch, glyph, cv2.TM_CCOEFF_NORMED).max()) < 0.72:
            return {"state": "unknown", "iconVisible": True}
    return {"state": state, "point": {"x": x / width, "y": y / height}}
