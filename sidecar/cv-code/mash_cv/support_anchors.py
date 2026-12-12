"""Support row, confirmation-button and grand-badge anchors.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from typing import Optional
import cv2
import numpy as np
from mash_cv import template_matching as _template_matching
from mash_cv.support_layout import (
    SUPPORT_CONFIRM_BUTTON_MAX_ASPECT,
    SUPPORT_CONFIRM_BUTTON_MAX_H,
    SUPPORT_CONFIRM_BUTTON_MAX_W,
    SUPPORT_CONFIRM_BUTTON_MIN_AREA,
    SUPPORT_CONFIRM_BUTTON_MIN_ASPECT,
    SUPPORT_CONFIRM_BUTTON_MIN_H,
    SUPPORT_CONFIRM_BUTTON_MIN_W,
    SUPPORT_CONFIRM_BUTTON_ROW_MATCH_TOLERANCE,
    SUPPORT_CONFIRM_BUTTON_TEMPLATE,
    SUPPORT_CONFIRM_BUTTON_TEMPLATE_THRESHOLD,
    SUPPORT_CONFIRM_BUTTON_TO_ROW_TOP_DY,
    SUPPORT_GRAND_BADGE_DX,
    SUPPORT_GRAND_BADGE_DY,
    SUPPORT_GRAND_BADGE_H,
    SUPPORT_GRAND_BADGE_MATCH_THRESHOLD,
    SUPPORT_GRAND_BADGE_ROI_PAD_X,
    SUPPORT_GRAND_BADGE_ROI_PAD_Y,
    SUPPORT_GRAND_BADGE_TEMPLATE,
    SUPPORT_GRAND_BADGE_W,
    SUPPORT_ROW_ANCHOR_MIN_AREA,
    SUPPORT_ROW_ANCHOR_MIN_H,
    SUPPORT_ROW_ANCHOR_MIN_W,
    SUPPORT_ROW_ANCHOR_REGION,
    SUPPORT_ROW_ANCHOR_W,
    SUPPORT_ROW_ANCHOR_X,
    SUPPORT_SCORE_ANCHOR_H,
    SUPPORT_SCORE_ANCHOR_W,
    SUPPORT_SCORE_ANCHOR_X,
    SUPPORT_SCORE_HSV_HIGH,
    SUPPORT_SCORE_HSV_LOW,
    SUPPORT_SCORE_NMS_DY,
    SUPPORT_SCORE_ROW_MATCH_ABOVE_DY,
    SUPPORT_SCORE_ROW_MATCH_BELOW_DY,
    SUPPORT_SCORE_SCAN_MIN_BLUE_FRACTION,
    SUPPORT_SCORE_SCAN_MIN_RUN_ROWS,
    SUPPORT_SCORE_SCAN_W,
    SUPPORT_SCORE_SCAN_X,
    SUPPORT_SCORE_STRIP_REGION,
)


def _support_find_score_anchors(img: np.ndarray) -> list[dict]:
    """Locate every "分值 +N" badge inside ``SUPPORT_SCORE_STRIP_REGION``.

    Returns one normalized bbox per visible support row. The badge is a
    saturated mid-blue compact rounded square with stacked "分值"/"+N"
    text; we threshold a fixed x-range in HSV (``SUPPORT_SCORE_HSV_*``)
    and scan rows from top to bottom. The first row with enough blue
    pixels starts the button body; x/w/h are fixed to the known
    score-button column. This avoids contour fragmentation when Grand
    rows expose only part of the blue body or when "+N/+N" text below the
    button adds separate blue-shadow fragments. Per-row duplicates are
    collapsed by y-NMS (``SUPPORT_SCORE_NMS_DY``).

    Pure grayscale Canny is unreliable here: the "X分钟前" /
    "友情点 +25" labels nearby produce stronger edges and overlap the
    score badge in the strip, while the badge's own outline is too low
    contrast against the support card background to be picked up
    consistently across resolutions.
    """
    h, w = img.shape[:2]
    if h == 0 or w == 0:
        return []
    strip = SUPPORT_SCORE_STRIP_REGION
    sx = max(0, int(round(SUPPORT_SCORE_SCAN_X * w)))
    sy = max(0, int(round(strip["y"] * h)))
    sw = max(1, min(int(round(SUPPORT_SCORE_SCAN_W * w)), w - sx))
    sh = max(1, min(int(round(strip["h"] * h)), h - sy))
    crop = img[sy : sy + sh, sx : sx + sw]
    if crop.size == 0:
        return []

    bgr = crop if crop.ndim == 3 else cv2.cvtColor(crop, cv2.COLOR_GRAY2BGR)
    hsv = cv2.cvtColor(bgr, cv2.COLOR_BGR2HSV)
    mask = cv2.inRange(
        hsv, np.array(SUPPORT_SCORE_HSV_LOW), np.array(SUPPORT_SCORE_HSV_HIGH)
    )
    kernel = cv2.getStructuringElement(cv2.MORPH_RECT, (3, 3))
    mask = cv2.morphologyEx(mask, cv2.MORPH_CLOSE, kernel)

    candidates: list[dict] = []
    min_blue = max(1, int(round(sw * SUPPORT_SCORE_SCAN_MIN_BLUE_FRACTION)))
    min_run = max(1, SUPPORT_SCORE_SCAN_MIN_RUN_ROWS)
    row_counts = np.count_nonzero(mask, axis=1)
    y = 0
    while y < len(row_counts):
        if row_counts[y] < min_blue:
            y += 1
            continue
        start = y
        while y < len(row_counts) and row_counts[y] >= min_blue:
            y += 1
        if y - start < min_run:
            continue
        candidates.append(
            {
                "x": SUPPORT_SCORE_ANCHOR_X,
                "y": (sy + start) / h,
                "w": SUPPORT_SCORE_ANCHOR_W,
                "h": SUPPORT_SCORE_ANCHOR_H,
            }
        )

    candidates.sort(key=lambda c: (c["y"], c["x"]))
    anchors: list[dict] = []
    for cand in candidates:
        cy = cand["y"] + cand["h"] / 2.0
        if any(
            abs(cy - (a["y"] + a["h"] / 2.0)) < SUPPORT_SCORE_NMS_DY for a in anchors
        ):
            continue
        anchors.append(cand)
    return anchors


def _pick_score_anchor_for_row(
    anchors: list[dict], row_region: dict
) -> Optional[dict]:
    if not anchors:
        return None
    row_top = float(row_region["y"])
    row_h = float(row_region["h"])
    y_min = row_top - SUPPORT_SCORE_ROW_MATCH_ABOVE_DY
    y_max = row_top + row_h + SUPPORT_SCORE_ROW_MATCH_BELOW_DY
    row_cy = row_top + row_h / 2.0
    in_window: list[dict] = []
    for anchor in anchors:
        anchor_cy = float(anchor["y"]) + float(anchor["h"]) / 2.0
        if y_min <= anchor_cy <= y_max:
            in_window.append(anchor)
    if not in_window:
        return None
    candidates = (
        [a for a in in_window if a.get("source") == "buttonTemplate"]
        or [a for a in in_window if a.get("source") == "button"]
        or in_window
    )
    best: Optional[dict] = None
    best_dist = float("inf")
    for anchor in candidates:
        anchor_cy = float(anchor["y"]) + float(anchor["h"]) / 2.0
        dist = abs(anchor_cy - row_cy)
        if dist < best_dist:
            best = anchor
            best_dist = dist
    return best


def _pick_confirm_button_anchor_for_row(
    anchors: list[dict], row_region: dict
) -> Optional[dict]:
    if not anchors:
        return None
    expected_y = float(row_region["y"]) - SUPPORT_CONFIRM_BUTTON_TO_ROW_TOP_DY
    best: Optional[dict] = None
    best_dist = SUPPORT_CONFIRM_BUTTON_ROW_MATCH_TOLERANCE
    for anchor in anchors:
        dist = abs(float(anchor["y"]) - expected_y)
        if dist <= best_dist:
            best = anchor
            best_dist = dist
    return best


def _support_find_confirm_button_template_anchors(img: np.ndarray) -> list[dict]:
    """Locate the right-side "助战编队确认" buttons by template match."""
    from mash_cv import cv as _runtime

    tmpl = _runtime._get_template(SUPPORT_CONFIRM_BUTTON_TEMPLATE)
    h, w = img.shape[:2]
    if h == 0 or w == 0:
        return []
    tmpl = _template_matching._scale_static_template_for_image(tmpl, img, SUPPORT_CONFIRM_BUTTON_TEMPLATE)
    region = SUPPORT_ROW_ANCHOR_REGION
    sx = max(0, int(round(region["x"] * w)))
    sy = max(0, int(round(region["y"] * h)))
    sw = max(1, min(int(round(region["w"] * w)), w - sx))
    sh = max(1, min(int(round(region["h"] * h)), h - sy))
    crop = img[sy : sy + sh, sx : sx + sw]
    if crop.size == 0:
        return []
    gray = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY) if crop.ndim == 3 else crop
    th, tw = tmpl.shape[:2]
    if tw > gray.shape[1] or th > gray.shape[0]:
        return []

    result = cv2.matchTemplate(gray, tmpl, cv2.TM_CCOEFF_NORMED)
    candidates: list[dict] = []
    while True:
        _, max_val, _, max_loc = cv2.minMaxLoc(result)
        score = float(max_val)
        if score < SUPPORT_CONFIRM_BUTTON_TEMPLATE_THRESHOLD:
            break
        x, y = max_loc
        candidates.append(
            {
                "x": (sx + x) / w,
                "y": (sy + y) / h,
                "w": tw / w,
                "h": th / h,
                "source": "buttonTemplate",
                "score": score,
            }
        )

        x0 = max(0, x - tw // 2)
        y0 = max(0, y - th // 2)
        x1 = min(result.shape[1], x + tw // 2)
        y1 = min(result.shape[0], y + th // 2)
        result[y0:y1, x0:x1] = -1.0

    candidates.sort(key=lambda c: (c["y"], c["x"]))
    return _dedupe_support_anchors(candidates)


def _support_find_confirm_button_shape_anchors(img: np.ndarray) -> list[dict]:
    """Locate the right-side "助战编队确认" button rectangles by shape."""
    h, w = img.shape[:2]
    if h == 0 or w == 0:
        return []
    region = SUPPORT_ROW_ANCHOR_REGION
    sx = max(0, int(round(region["x"] * w)))
    sy = max(0, int(round(region["y"] * h)))
    sw = max(1, min(int(round(region["w"] * w)), w - sx))
    sh = max(1, min(int(round(region["h"] * h)), h - sy))
    crop = img[sy : sy + sh, sx : sx + sw]
    if crop.size == 0:
        return []

    gray = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY) if crop.ndim == 3 else crop
    edges = cv2.Canny(cv2.GaussianBlur(gray, (3, 3), 0), 50, 150)
    edges = cv2.dilate(
        edges, cv2.getStructuringElement(cv2.MORPH_RECT, (3, 3)), iterations=1
    )
    contours, _ = cv2.findContours(edges, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)

    candidates: list[dict] = []
    for contour in contours:
        x, y, cw, ch = cv2.boundingRect(contour)
        nw = cw / w
        nh = ch / h
        aspect = cw / max(1, ch)
        if not (SUPPORT_CONFIRM_BUTTON_MIN_W <= nw <= SUPPORT_CONFIRM_BUTTON_MAX_W):
            continue
        if not (SUPPORT_CONFIRM_BUTTON_MIN_H <= nh <= SUPPORT_CONFIRM_BUTTON_MAX_H):
            continue
        if not (
            SUPPORT_CONFIRM_BUTTON_MIN_ASPECT
            <= aspect
            <= SUPPORT_CONFIRM_BUTTON_MAX_ASPECT
        ):
            continue
        if cv2.contourArea(contour) < SUPPORT_CONFIRM_BUTTON_MIN_AREA:
            continue
        candidates.append(
            {
                "x": (sx + x) / w,
                "y": (sy + y) / h,
                "w": nw,
                "h": nh,
                "source": "button",
            }
        )

    candidates.sort(key=lambda c: (c["y"], c["x"]))
    return _dedupe_support_anchors(candidates)


def _support_find_confirm_button_anchors(img: np.ndarray) -> list[dict]:
    anchors = _support_find_confirm_button_template_anchors(img)
    if anchors:
        return anchors
    return _support_find_confirm_button_shape_anchors(img)


def _dedupe_support_anchors(candidates: list[dict]) -> list[dict]:
    anchors: list[dict] = []
    for cand in candidates:
        cy = cand["y"] + cand["h"] / 2.0
        duplicate_index = next(
            (
                index
                for index, anchor in enumerate(anchors)
                if abs(cy - (anchor["y"] + anchor["h"] / 2.0))
                < SUPPORT_SCORE_NMS_DY
            ),
            None,
        )
        if duplicate_index is not None:
            current_source = anchors[duplicate_index].get("source")
            cand_source = cand.get("source")
            if cand_source == "buttonTemplate" or (
                cand_source == "button"
                and current_source not in {"buttonTemplate", "button"}
            ):
                anchors[duplicate_index] = cand
            continue
        anchors.append(cand)
    return anchors


def _support_find_panel_anchors(img: np.ndarray) -> list[dict]:
    """Locate the right-side support row panels as a fallback.

    These panels are more stable than the score badge in Grand support
    mode: no overflowing numeric text, and their x column is fixed. The
    contour only provides the row's top edge; x/w/h are fixed from the
    known panel column so downstream geometry stays deterministic.
    """
    h, w = img.shape[:2]
    if h == 0 or w == 0:
        return []
    region = SUPPORT_ROW_ANCHOR_REGION
    sx = max(0, int(round(region["x"] * w)))
    sy = max(0, int(round(region["y"] * h)))
    sw = max(1, min(int(round(region["w"] * w)), w - sx))
    sh = max(1, min(int(round(region["h"] * h)), h - sy))
    crop = img[sy : sy + sh, sx : sx + sw]
    if crop.size == 0:
        return []

    bgr = crop if crop.ndim == 3 else cv2.cvtColor(crop, cv2.COLOR_GRAY2BGR)
    hsv = cv2.cvtColor(bgr, cv2.COLOR_BGR2HSV)
    mask = cv2.inRange(
        hsv, np.array(SUPPORT_SCORE_HSV_LOW), np.array(SUPPORT_SCORE_HSV_HIGH)
    )
    kernel = cv2.getStructuringElement(cv2.MORPH_RECT, (5, 5))
    mask = cv2.morphologyEx(mask, cv2.MORPH_CLOSE, kernel)
    contours, _ = cv2.findContours(mask, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)

    candidates: list[dict] = []
    for contour in contours:
        x, y, cw, ch = cv2.boundingRect(contour)
        nw = cw / w
        nh = ch / h
        if nw < SUPPORT_ROW_ANCHOR_MIN_W or nh < SUPPORT_ROW_ANCHOR_MIN_H:
            continue
        if cv2.contourArea(contour) < SUPPORT_ROW_ANCHOR_MIN_AREA:
            continue
        candidates.append(
            {
                "x": SUPPORT_ROW_ANCHOR_X,
                "y": (sy + y) / h,
                "w": SUPPORT_ROW_ANCHOR_W,
                "h": nh,
                "source": "panel",
            }
        )

    candidates.sort(key=lambda c: (c["y"], c["x"]))
    return _dedupe_support_anchors(candidates)


def _support_find_row_anchors(img: np.ndarray) -> list[dict]:
    buttons = _support_find_confirm_button_anchors(img)
    panels = _support_find_panel_anchors(img)
    return _dedupe_support_anchors(
        sorted(buttons + panels, key=lambda c: (c["y"], c["x"]))
    )


def _support_grand_badge_scores_per_anchor(
    img: np.ndarray, button_anchors: list[dict]
) -> list[Optional[float]]:
    """Per-row scores for the Grand layout's red craft-essence icon.

    Project a small search ROI from each confirm-button anchor, resize
    the shared template to the current frame's normalized icon size,
    and return its best TM_CCOEFF_NORMED score. A float is a completed
    probe; None means the ROI is too clipped to fit the template.
    Only this fixed row position can establish Grand visibility; a
    matching icon elsewhere on the screen is not sufficient.
    """
    from mash_cv import cv as _runtime

    h, w = img.shape[:2]
    scores: list[Optional[float]] = [None] * len(button_anchors)
    if h == 0 or w == 0 or not button_anchors:
        return scores
    template = _runtime._get_template(SUPPORT_GRAND_BADGE_TEMPLATE)
    target_tw = max(1, int(round(SUPPORT_GRAND_BADGE_W * w)))
    target_th = max(1, int(round(SUPPORT_GRAND_BADGE_H * h)))
    if target_tw <= 1 or target_th <= 1:
        return scores
    scaled_template = cv2.resize(
        template, (target_tw, target_th), interpolation=cv2.INTER_AREA
    )
    pad_x_px = int(round(SUPPORT_GRAND_BADGE_ROI_PAD_X * w))
    pad_y_px = int(round(SUPPORT_GRAND_BADGE_ROI_PAD_Y * h))
    for i, anchor in enumerate(button_anchors):
        try:
            ax = float(anchor["x"])
            ay = float(anchor["y"])
        except (KeyError, TypeError, ValueError):
            continue
        # Top-left of the expected badge in pixels, then expanded by
        # the slack pad in each direction so matchTemplate has room
        # to slide and absorb minor frame-to-frame jitter.
        badge_left_px = int(round((ax + SUPPORT_GRAND_BADGE_DX) * w))
        badge_top_px = int(round((ay + SUPPORT_GRAND_BADGE_DY) * h))
        x0 = max(0, badge_left_px - pad_x_px)
        y0 = max(0, badge_top_px - pad_y_px)
        x1 = min(w, badge_left_px + target_tw + pad_x_px)
        y1 = min(h, badge_top_px + target_th + pad_y_px)
        if x1 - x0 < target_tw or y1 - y0 < target_th:
            continue
        roi = img[y0:y1, x0:x1]
        if roi.size == 0:
            continue
        # Templates are stored grayscale (see ``_load_templates``), so
        # match the ROI's channel count or matchTemplate refuses with
        # a type-mismatch assert.
        if roi.ndim == 3:
            roi = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
        result = cv2.matchTemplate(roi, scaled_template, cv2.TM_CCOEFF_NORMED)
        scores[i] = float(result.max())
    return scores


def _support_grand_section_visible_from_scores(
    scores: Optional[list[Optional[float]]],
) -> Optional[bool]:
    """Aggregate the per-anchor scores into the runner's "is the Grand
    section still on screen?" bool. ``None`` flows through when no
    probe result was supplied. When no anchor cleared the
    threshold, returns ``False`` — that's the runner's "section
    exhausted" signal and is what lets it stop scrolling early."""
    if scores is None:
        return None
    return any(
        s is not None and s >= SUPPORT_GRAND_BADGE_MATCH_THRESHOLD for s in scores
    )
