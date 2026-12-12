"""Support skill-panel geometry and star-map score reading.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from typing import Optional
import cv2
import numpy as np
import re
from mash_cv import support_anchors as _support_anchors
from mash_cv import support_rows as _support_rows
from mash_cv.support_layout import (
    SUPPORT_BUTTON_ANCHOR_TO_SCORE_TOP_DY,
    SUPPORT_GRAND_STAR_MAP_SCORE_MAX,
    SUPPORT_PANEL_ANCHOR_TO_SCORE_TOP_DY,
    SUPPORT_SCORE_ANCHOR_H,
    SUPPORT_SCORE_ANCHOR_W,
    SUPPORT_SCORE_ANCHOR_X,
    SUPPORT_SCORE_GRAND_LEFT_X1,
    SUPPORT_SCORE_GRAND_RIGHT_X0,
    SUPPORT_SCORE_PANEL_APPEND_MIN_SAT,
    SUPPORT_SCORE_PANEL_OWNED_MAX_SAT,
    SUPPORT_SCORE_PANEL_PROBE_DX,
    SUPPORT_SCORE_PANEL_PROBE_DY,
    SUPPORT_SCORE_PANEL_PROBE_H,
    SUPPORT_SCORE_PANEL_PROBE_W,
    SUPPORT_SCORE_SLOT_H,
    SUPPORT_SCORE_SLOT_W,
    SUPPORT_SCORE_TO_SKILL_DY,
    SUPPORT_SCORE_TO_SKILL_OFFSETS_APPEND,
    SUPPORT_SCORE_TO_SKILL_OFFSETS_OWNED,
    SUPPORT_SCORE_VALUE_Y0,
    SUPPORT_SCORE_VALUE_Y1,
    SUPPORT_STAR_MAP_SCORE_MAX,
)


def _support_skill_slots_from_anchor(anchor: dict, panel: Optional[str]) -> list[dict]:
    offsets = (
        SUPPORT_SCORE_TO_SKILL_OFFSETS_APPEND
        if panel == "append"
        else SUPPORT_SCORE_TO_SKILL_OFFSETS_OWNED
    )
    ax = float(anchor["x"]) + float(anchor["w"]) / 2.0
    ay = float(anchor["y"]) + float(anchor["h"]) / 2.0
    return [
        {
            "x": ax + dx - SUPPORT_SCORE_SLOT_W / 2.0,
            "y": ay + SUPPORT_SCORE_TO_SKILL_DY - SUPPORT_SCORE_SLOT_H / 2.0,
            "w": SUPPORT_SCORE_SLOT_W,
            "h": SUPPORT_SCORE_SLOT_H,
        }
        for dx in offsets
    ]


def _support_score_anchor_from_row_anchor(anchor: dict) -> dict:
    dy = (
        SUPPORT_BUTTON_ANCHOR_TO_SCORE_TOP_DY
        if anchor.get("source") in {"buttonTemplate", "button"}
        else SUPPORT_PANEL_ANCHOR_TO_SCORE_TOP_DY
    )
    return {
        "x": SUPPORT_SCORE_ANCHOR_X,
        "y": float(anchor["y"]) + dy,
        "w": SUPPORT_SCORE_ANCHOR_W,
        "h": SUPPORT_SCORE_ANCHOR_H,
    }


def _support_parse_score_text(text: str) -> tuple[Optional[int], Optional[int]]:
    """Parse one ordinary ``+N`` or Grand ``+N/+N`` support score line."""
    normalized = str(text).translate(str.maketrans("０１２３４５６７８９", "0123456789"))
    values = [int(value) for value in re.findall(r"\d{1,3}", normalized)]
    if not values:
        return None, None
    star_map_score = values[0]
    if not 0 <= star_map_score <= SUPPORT_STAR_MAP_SCORE_MAX:
        return None, None
    grand_star_map_score = values[1] if len(values) >= 2 else None
    if grand_star_map_score is not None and not (
        0 <= grand_star_map_score <= SUPPORT_GRAND_STAR_MAP_SCORE_MAX
    ):
        grand_star_map_score = None
    return star_map_score, grand_star_map_score


def _support_parse_score_segment(
    text: str, maximum: int, *, take_last: bool = False
) -> Optional[int]:
    normalized = str(text).translate(str.maketrans("０１２３４５６７８９", "0123456789"))
    values = re.findall(r"\d{1,3}", normalized)
    if not values:
        return None
    value = int(values[-1] if take_last else values[0])
    return value if 0 <= value <= maximum else None


def _support_read_grand_score_segments(
    ocr, value_crop: np.ndarray
) -> tuple[Optional[int], Optional[int]]:
    """Read Grand score values separately so the slash cannot become a digit."""
    width = value_crop.shape[1]
    left_x1 = max(1, min(width, int(round(SUPPORT_SCORE_GRAND_LEFT_X1 * width))))
    right_x0 = max(0, min(width - 1, int(round(SUPPORT_SCORE_GRAND_RIGHT_X0 * width))))
    try:
        # Run these independently. RapidOCR normalizes a recognition batch to
        # its widest aspect ratio; mixing the two segments can make the slash
        # remnant in the left crop look like an extra ``1`` again.
        left_results, _left_elapsed = ocr.text_recognizer([value_crop[:, :left_x1]])
        right_results, _right_elapsed = ocr.text_recognizer([value_crop[:, right_x0:]])
        if not left_results or not right_results:
            return None, None
        left = _support_parse_score_segment(
            left_results[0][0], SUPPORT_STAR_MAP_SCORE_MAX
        )
        right = _support_parse_score_segment(
            right_results[0][0], SUPPORT_GRAND_STAR_MAP_SCORE_MAX, take_last=True
        )
        return left, right
    except (AttributeError, IndexError, TypeError, ValueError):
        return None, None


def _support_read_score_info(img: np.ndarray, row_anchor: dict) -> dict:
    """Read the concrete support score(s) projected from a row button anchor."""
    from mash_cv import cv as _runtime

    region = _support_score_anchor_from_row_anchor(row_anchor)
    crop = _support_rows._support_crop(img, region)
    info = {
        "starMapScore": None,
        "grandStarMapScore": None,
        "scoreText": "",
        "scoreConfidence": 0.0,
        "scoreRegion": dict(region),
    }
    if crop.size == 0:
        return info
    h = crop.shape[0]
    y0 = max(0, min(h, int(SUPPORT_SCORE_VALUE_Y0 * h)))
    y1 = max(y0 + 1, min(h, int(SUPPORT_SCORE_VALUE_Y1 * h)))
    value_crop = crop[y0:y1, :]
    if value_crop.size == 0:
        return info

    ocr = _runtime._get_ocr()
    if ocr is None:
        return info
    try:
        results, _elapsed = ocr.text_recognizer([value_crop])
        if results:
            text, confidence = results[0]
            info["scoreText"] = str(text)
            info["scoreConfidence"] = float(confidence)
    except (AttributeError, IndexError, TypeError, ValueError):
        # Keep the support row usable if a future OCR backend does not expose
        # RapidOCR's recognition-only entry point.
        return info

    star_map_score, grand_star_map_score = _support_parse_score_text(
        info["scoreText"]
    )
    if grand_star_map_score is not None:
        split_star_map_score, split_grand_star_map_score = (
            _support_read_grand_score_segments(ocr, value_crop)
        )
        if split_star_map_score is not None and split_grand_star_map_score is not None:
            star_map_score = split_star_map_score
            grand_star_map_score = split_grand_star_map_score
    info["starMapScore"] = star_map_score
    info["grandStarMapScore"] = grand_star_map_score
    return info


def _support_panel_kind_from_anchor(
    img: np.ndarray, anchor: dict
) -> Optional[str]:
    """Return ``"append"``/``"owned"``/``None`` by sampling the
    append-only slot beside the score badge.

    The slot at ``SUPPORT_SCORE_PANEL_PROBE_DX`` (-0.037) only carries
    a coloured icon on append rows; on owned rows the same coordinates
    fall on the desaturated panel background. Mean saturation cleanly
    separates the two on every checked-in support fixture.
    """
    h, w = img.shape[:2]
    if h == 0 or w == 0:
        return None
    ax = float(anchor["x"]) + float(anchor["w"]) / 2.0
    ay = float(anchor["y"]) + float(anchor["h"]) / 2.0
    cx = ax + SUPPORT_SCORE_PANEL_PROBE_DX
    cy = ay + SUPPORT_SCORE_PANEL_PROBE_DY
    pw = SUPPORT_SCORE_PANEL_PROBE_W
    ph = SUPPORT_SCORE_PANEL_PROBE_H
    x0 = max(0, int(round((cx - pw / 2.0) * w)))
    y0 = max(0, int(round((cy - ph / 2.0) * h)))
    x1 = min(w, int(round((cx + pw / 2.0) * w)))
    y1 = min(h, int(round((cy + ph / 2.0) * h)))
    if x1 <= x0 or y1 <= y0:
        return None
    crop = img[y0:y1, x0:x1]
    if crop.size == 0 or crop.ndim != 3:
        return None
    hsv = cv2.cvtColor(crop, cv2.COLOR_BGR2HSV)
    sat_mean = float(hsv[:, :, 1].mean())
    if sat_mean >= SUPPORT_SCORE_PANEL_APPEND_MIN_SAT:
        return "append"
    if sat_mean <= SUPPORT_SCORE_PANEL_OWNED_MAX_SAT:
        return "owned"
    return None


def _support_find_skill_slots(img: np.ndarray, row_region: dict) -> list[dict]:
    """Derive skill-icon slot rectangles for ``row_region`` by anchoring
    on the row's right-side "助战编队确认" button, then projecting the
    fixed score-badge / skill-icon coordinates from that button top.
    Returns ``[]`` when no anchor matches the row — callers should treat
    that as "skills not recognised" rather than falling back to fixed
    coordinates.
    """
    anchors = _support_anchors._support_find_confirm_button_anchors(img)
    row_anchor = _support_anchors._pick_confirm_button_anchor_for_row(anchors, row_region)
    if row_anchor is None:
        return []
    anchor = _support_score_anchor_from_row_anchor(row_anchor)
    panel = _support_panel_kind_from_anchor(img, anchor)
    return _support_skill_slots_from_anchor(anchor, panel)
