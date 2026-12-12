"""Read the upright N/9 stock beside a verified storm-pod control."""
import re

import cv2

from mash_cv.teapot import read_quest_items


def _ratio_text(text):
    return "".join(text.split()).removeprefix("持有")


def _parse_agreed_ratio(readings):
    """Return `(owned, high_conf)` when both upright scales agree on `N/9`."""
    if len(readings) != 2:
        return None, False
    parsed = []
    min_conf = 1.0
    for text, confidence in readings:
        value = _ratio_text(text)
        if not re.fullmatch(r"[0-9]/9", value):
            return None, False
        parsed.append(int(value[0]))
        min_conf = min(min_conf, confidence)
    if parsed[0] != parsed[1]:
        return None, False
    return parsed[0], min_conf >= .92


def _read_upright_scales(frame, x1, y1, x2, y2, w, recognize):
    crop = frame[y1:y2, x1:x2]
    crops = []
    for normalized_scale in (2, 3):
        scale = max(1, normalized_scale*1920/w)
        crops.append(cv2.resize(crop, None, fx=scale, fy=scale, interpolation=cv2.INTER_LINEAR))
    # The existing recognition-only batch keeps pixels in their known upright
    # screen orientation. Do not change orientation policy for general OCR.
    readings, _ = recognize(crops)
    return _parse_agreed_ratio(readings)


def read_storm_stock(frame, repeat, read_ocr, recognize):
    control = read_quest_items(frame, repeat)["stormPod"]
    if control["state"] not in ("on", "off"):
        return {"owned": None}
    point = control["point"]
    h, w = frame.shape[:2]
    bounds = {"x": max(0, point["x"]-.10), "y": max(0, point["y"]-.02),
              "w": .09, "h": .09}
    # Generic OCR may rotate the near-symmetric ratio 180 degrees (9/9 ->
    # 6/6). Use it only to locate the ratio, never to infer the stock value.
    parts = read_ocr(frame, bounds, scale=max(1, 2*1920/w))["fragments"]
    candidates = [p for p in parts if p.get("ocrConfidence", 0) >= .85
                  and re.fullmatch(r"[0-9]+/[0-9]+", _ratio_text(p["text"]))]
    if len(candidates) != 1:
        return {"owned": None}
    box = candidates[0]["region"]
    x1, y1 = round(box["x"]*w), round(box["y"]*h)
    x2, y2 = round((box["x"]+box["w"])*w), round((box["y"]+box["h"])*h)
    if not (0 <= x1 < x2 <= w and 0 <= y1 < y2 <= h):
        return {"owned": None}
    owned, high_conf = _read_upright_scales(frame, x1, y1, x2, y2, w, recognize)
    if owned is None:
        return {"owned": None}
    if high_conf:
        return {"owned": owned}
    # Tightly clipped detector boxes (e.g. `2/9` on repeat dialog) can sit just
    # under 0.92 even when both scales agree on the exact upright `N/9` digit.
    # Re-read once with a small upright margin while keeping the 0.92 threshold
    # strict and requiring agreement with the tight-box digit.
    pad = max(1, round(4 * h / 1080))
    px1, py1 = max(0, x1 - pad), max(0, y1 - pad)
    px2, py2 = min(w, x2 + pad), min(h, y2 + pad)
    if (px1, py1, px2, py2) == (x1, y1, x2, y2):
        return {"owned": None}
    padded_owned, padded_high_conf = _read_upright_scales(
        frame, px1, py1, px2, py2, w, recognize
    )
    if padded_high_conf and padded_owned == owned:
        return {"owned": padded_owned}
    return {"owned": None}
