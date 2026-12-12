"""Normalized image coordinates and candidate suppression.
"""

from typing import Any
import numpy as np


def _norm_rect_from_px(x: float, y: float, width: float, height: float, img_w: int, img_h: int) -> dict:
    return {"x": x / img_w, "y": y / img_h, "w": width / img_w, "h": height / img_h}


def _clamp_norm_rect(region: dict) -> dict:
    x = max(0.0, min(1.0, float(region.get("x", 0.0))))
    y = max(0.0, min(1.0, float(region.get("y", 0.0))))
    w = max(0.0, min(float(region.get("w", 0.0)), 1.0 - x))
    h = max(0.0, min(float(region.get("h", 0.0)), 1.0 - y))
    return {"x": x, "y": y, "w": w, "h": h}


def _nms_candidates(candidates: list[dict], overlap_w: float, overlap_h: float) -> list[dict]:
    candidates.sort(key=lambda c: (-float(c["score"]), float(c["y"]), float(c["x"])))
    kept: list[dict] = []
    for cand in candidates:
        cx = float(cand["x"]) + float(cand["w"]) / 2.0
        cy = float(cand["y"]) + float(cand["h"]) / 2.0
        if any(
            abs(cx - (float(k["x"]) + float(k["w"]) / 2.0)) < overlap_w
            and abs(cy - (float(k["y"]) + float(k["h"]) / 2.0)) < overlap_h
            for k in kept
        ):
            continue
        kept.append(cand)
    kept.sort(key=lambda c: (float(c["y"]), float(c["x"])))
    return kept


def _slot_to_pixels(
    slot: dict, img_w: int, img_h: int
) -> tuple[int, int, int, int]:
    """Convert a normalized slot bbox to integer pixel ``(x, y, w, h)``,
    clipped to the image bounds and guaranteed to be at least 1x1."""
    sx = max(0, min(int(round(slot["x"] * img_w)), img_w - 1))
    sy = max(0, min(int(round(slot["y"] * img_h)), img_h - 1))
    sw = max(1, min(int(round(slot["w"] * img_w)), img_w - sx))
    sh = max(1, min(int(round(slot["h"] * img_h)), img_h - sy))
    return sx, sy, sw, sh


def _relative_region_bbox(
    slot_px: tuple[int, int, int, int],
    rel: dict,
    *,
    img_w: int,
    img_h: int,
    pad_y_screen: float = 0.0,
    offset_x_screen: float = 0.0,
) -> tuple[int, int, int, int]:
    """Convert a slot-relative subregion to clipped image pixels."""
    sx, sy, sw, sh = slot_px
    pad_y = int(round(pad_y_screen * img_h))
    offset_x = int(round(offset_x_screen * img_w))
    x = sx + int(round(float(rel["x"]) * sw)) + offset_x
    y = sy + int(round(float(rel["y"]) * sh)) - pad_y
    width = max(1, int(round(float(rel["w"]) * sw)))
    height = max(1, int(round(float(rel["h"]) * sh))) + pad_y * 2
    x = max(0, min(x, img_w - 1))
    y = max(0, min(y, img_h - 1))
    width = max(1, min(width, img_w - x))
    height = max(1, min(height, img_h - y))
    return x, y, width, height


def _norm_rect_from_pixels(
    bbox: tuple[int, int, int, int], img_w: int, img_h: int
) -> dict:
    x, y, width, height = bbox
    return {
        "x": x / img_w,
        "y": y / img_h,
        "w": width / img_w,
        "h": height / img_h,
    }


def _child_norm_rect(parent: dict, child: dict) -> dict:
    return {
        "x": parent["x"] + parent["w"] * child["x"],
        "y": parent["y"] + parent["h"] * child["y"],
        "w": parent["w"] * child["w"],
        "h": parent["h"] * child["h"],
    }


def _poly_to_norm_rect(box: Any, img_w: int, img_h: int) -> dict:
    """Convert a RapidOCR 4-point polygon to a normalized {x,y,w,h}."""
    pts = np.asarray(box, dtype=np.float32)
    x0 = float(pts[:, 0].min())
    y0 = float(pts[:, 1].min())
    x1 = float(pts[:, 0].max())
    y1 = float(pts[:, 1].max())
    return {
        "x": max(0.0, x0 / img_w),
        "y": max(0.0, y0 / img_h),
        "w": max(0.0, (x1 - x0) / img_w),
        "h": max(0.0, (y1 - y0) / img_h),
    }
