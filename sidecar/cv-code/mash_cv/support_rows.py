"""Support name/NP text crops and servant/NP level reading.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from typing import Any
from typing import Optional
import cv2
import numpy as np
import re
import unicodedata
from mash_cv.support_layout import (
    SUPPORT_GRAND_TEXT_X,
    SUPPORT_ROW_LEVEL_REGION_H,
    SUPPORT_ROW_LEVEL_REGION_W,
    SUPPORT_ROW_LEVEL_REGION_X,
    SUPPORT_ROW_LEVEL_REGION_Y_OFFSET,
    SUPPORT_ROW_NAME_REGION_DY,
    SUPPORT_ROW_NAME_REGION_H,
    SUPPORT_ROW_NAME_REGION_RIGHT,
    SUPPORT_ROW_NP_REGION_DY,
    SUPPORT_ROW_NP_REGION_H,
    SUPPORT_ROW_NP_REGION_RIGHT,
    SUPPORT_SERVANT_LEVEL_MAX,
    SUPPORT_TEXT_PANEL_MIN_BLUE_HEIGHT,
    SUPPORT_TEXT_PANEL_PROBE_X,
    SUPPORT_TEXT_PANEL_SEARCH_BOTTOM_DY,
    SUPPORT_TEXT_PANEL_SEARCH_TOP_DY,
    SUPPORT_TEXT_X,
)


def _support_trim_text_right(crop: np.ndarray) -> np.ndarray:
    """Trim unused panel background after a support-row text value.

    The recognition-only model stretches every input to its fixed tensor
    width. A full-width support panel therefore turns a large blank blue tail
    into repeated dashes or kana. Dark glyph outlines give us a stable right
    edge on both CN and JP, while a generous height-relative pad preserves the
    final glyph and keeps long names at the original maximum boundary.

    If there is not enough ink evidence (for example during a transition),
    keep the original crop so the caller can still fall back normally.
    """
    if crop.size == 0 or crop.ndim < 2:
        return crop

    height, width = crop.shape[:2]
    if height <= 0 or width <= 0:
        return crop

    if crop.ndim == 2:
        gray = crop
    else:
        gray = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY)

    min_dark_pixels = max(3, int(round(height * 0.045)))
    ink_columns = (gray < 90).sum(axis=0) >= min_dark_pixels
    dense_ink = np.convolve(
        ink_columns.astype(np.uint8),
        np.ones(5, dtype=np.uint8),
        mode="same",
    ) >= 2
    active_columns = np.flatnonzero(dense_ink)
    if active_columns.size < 8:
        return crop

    right_padding = max(32, int(round(height * 0.75)))
    trimmed_width = min(width, int(active_columns[-1]) + 1 + right_padding)
    if trimmed_width >= width:
        return crop
    return crop[:, :trimmed_width]


def _support_text_panel_position(
    img: np.ndarray, anchor_y: float
) -> tuple[float, float] | None:
    """Find the top of the blue panel and choose the left edge for its strips."""
    h, w = img.shape[:2]
    if img.ndim != 3:
        return None

    y0 = max(0, round((anchor_y + SUPPORT_TEXT_PANEL_SEARCH_TOP_DY) * h))
    min_height = max(1, round(SUPPORT_TEXT_PANEL_MIN_BLUE_HEIGHT * h))
    y1 = min(h, round((anchor_y + SUPPORT_TEXT_PANEL_SEARCH_BOTTOM_DY) * h) + min_height)
    x0, x1 = (round(fraction * w) for fraction in SUPPORT_TEXT_PANEL_PROBE_X)
    probe = img[y0:y1, x0:x1]
    if probe.shape[0] < min_height or probe.shape[1] == 0:
        return None

    # The right side of the panel has room outside most names and lies to
    # the left of the skill icons. Require a continuous band of blue rows.
    blue = probe[:, :, 0].astype(np.int16) - probe[:, :, 2] >= 30
    blue_rows = np.mean(blue, axis=1) >= 0.8
    runs = np.convolve(
        blue_rows.astype(np.int16), np.ones(min_height, dtype=np.int16), mode="valid"
    )
    panel_starts = np.flatnonzero(runs == min_height)
    if not panel_starts.size:
        return None

    top = y0 + int(panel_starts[0])
    # On a Grand row this strip crosses the panel's left bevel, next to the
    # CE thumbnails. Ordinary rows have solid blue here and start text earlier.
    edge_x = round(SUPPORT_GRAND_TEXT_X * w)
    edge_w = max(1, round(0.004 * w))
    bevel = img[top + min_height // 3 : top + min_height, edge_x : edge_x + edge_w]
    solid_blue = bevel.size > 0 and (
        np.median(bevel[:, :, 0].astype(np.int16) - bevel[:, :, 2]) >= 60
    )
    return top / h, SUPPORT_TEXT_X if solid_blue else SUPPORT_GRAND_TEXT_X


def _support_row_text_regions(panel_top: float, text_x: float) -> tuple[dict, dict]:
    return (
        {
            "x": text_x,
            "y": panel_top + SUPPORT_ROW_NAME_REGION_DY,
            "w": SUPPORT_ROW_NAME_REGION_RIGHT - text_x,
            "h": SUPPORT_ROW_NAME_REGION_H,
        },
        {
            "x": text_x,
            "y": panel_top + SUPPORT_ROW_NP_REGION_DY,
            "w": SUPPORT_ROW_NP_REGION_RIGHT - text_x,
            "h": SUPPORT_ROW_NP_REGION_H,
        },
    )


def _support_recognize_anchor_rows(
    img: np.ndarray,
    ocr: Any,
    confirm_anchors: list[dict],
    text_panels: list[tuple[float, float] | None],
    *,
    crop_origin: tuple[int, int],
    list_bottom: int,
) -> list[tuple[list[list[float]], str, float]]:
    """Recognize support name/NP strips projected from row-button anchors.

    Returned boxes use the same crop-local coordinate system as RapidOCR's
    whole-list detector, so the existing candidate scoring and row-pairing
    pipeline can consume either source without branching.

    ``[]`` means the optimized path could not produce text. Callers should
    fall back to whole-list detection for layouts whose anchors or recognizer
    contract differ from the bundled CN/JP clients.
    """
    recognizer = getattr(ocr, "text_recognizer", None)
    if not confirm_anchors or not callable(recognizer):
        return []

    h, w = img.shape[:2]
    if h <= 0 or w <= 0:
        return []

    jobs: list[tuple[np.ndarray, tuple[int, int, int, int]]] = []
    for anchor, panel in zip(confirm_anchors, text_panels, strict=True):
        anchor_y = float(anchor.get("y", 0.0))
        if panel is None:
            earliest_np_bottom = (
                anchor_y + SUPPORT_TEXT_PANEL_SEARCH_TOP_DY
                + SUPPORT_ROW_NP_REGION_DY + SUPPORT_ROW_NP_REGION_H
            )
            if round(earliest_np_bottom * h) > list_bottom:
                # Even the highest plausible panel would be cut off here.
                continue
            return []
        name_region, np_region = _support_row_text_regions(*panel)
        if round((name_region["y"] + name_region["h"]) * h) > list_bottom:
            continue
        regions = (
            (
                {
                    "x": SUPPORT_ROW_LEVEL_REGION_X,
                    "y": anchor_y + SUPPORT_ROW_LEVEL_REGION_Y_OFFSET,
                    "w": SUPPORT_ROW_LEVEL_REGION_W,
                    "h": SUPPORT_ROW_LEVEL_REGION_H,
                },
                False,
            ),
            (name_region, True),
            (np_region, True),
        )
        for region, trim_text_right in regions:
            x0 = max(0, min(w, int(round(float(region["x"]) * w))))
            y0 = max(0, min(h, int(round(float(region["y"]) * h))))
            x1 = max(
                x0,
                min(
                    w,
                    int(round((float(region["x"]) + float(region["w"])) * w)),
                ),
            )
            y1 = round((float(region["y"]) + float(region["h"])) * h)
            if x1 <= x0 or y1 <= y0 or y1 > list_bottom:
                continue
            text_crop = img[y0:y1, x0:x1]
            if text_crop.size == 0:
                continue
            if trim_text_right:
                text_crop = _support_trim_text_right(text_crop)
                x1 = x0 + text_crop.shape[1]
            jobs.append((text_crop, (x0, y0, x1, y1)))

    if not jobs:
        return []

    try:
        results, _elapsed = recognizer([job[0] for job in jobs])
    except Exception:  # noqa: BLE001 - fall back to whole-list OCR below
        return []
    if not results:
        return []

    crop_x, crop_y = crop_origin
    raw: list[tuple[list[list[float]], str, float]] = []
    for (_text_crop, (x0, y0, x1, y1)), result in zip(jobs, results):
        if not result:
            continue
        text, confidence = result
        text_str = str(text).strip()
        if not text_str:
            continue
        box = [
            [float(x0 - crop_x), float(y0 - crop_y)],
            [float(x1 - crop_x), float(y0 - crop_y)],
            [float(x1 - crop_x), float(y1 - crop_y)],
            [float(x0 - crop_x), float(y1 - crop_y)],
        ]
        raw.append(
            (
                box,
                text_str,
                float(confidence) if confidence is not None else 0.0,
            )
        )
    return raw


def _support_full_list_ocr(ocr: Any, crop: np.ndarray):
    """Run the heavy detector inside the current support-search worker."""
    return ocr(crop)


def _support_parse_np_level_text(text: str) -> Optional[int]:
    normalized = unicodedata.normalize("NFKC", text)
    m = re.search(r"等级\s*([1-5])", normalized)
    if not m:
        # JP renders NP levels as ``Lv.5``. Whole-list OCR may lose the
        # narrow ``v``, read it as ``y``, or turn the dot into a comma.
        # Accept those observed variants while requiring a level prefix
        # and a final single digit (apart from NP-strength decorations).
        m = re.search(
            r"L\s*(?:[VY]\s*)?[.,]?\s*([1-5])(?=\D*$)",
            normalized,
            flags=re.IGNORECASE,
        )
    if m:
        return int(m.group(1))
    return None


def _support_parse_servant_level_text(text: str) -> Optional[int]:
    """Read the current level from ``Lv.120/120`` or ``等级120/120`` text.

    The crop is dedicated to the portrait's level label, so accepting the
    slash-less ``120`` fallback helps with OCR that drops ``Lv`` while the
    range guard prevents unrelated large numbers from becoming levels.
    """
    normalized = unicodedata.normalize("NFKC", str(text))
    match = re.search(
        r"(?:等级|L(?:V)?)\s*\.?\s*(\d{1,3})(?:\s*/\s*\d{1,3})?",
        normalized,
        flags=re.IGNORECASE,
    )
    if not match:
        # Chinese labels and digits are both word characters, so use digit boundaries.
        match = re.search(r"(?<!\d)(\d{1,3})\s*/\s*\d{1,3}(?!\d)", normalized)
    if not match:
        match = re.fullmatch(r"\s*(\d{1,3})\s*", normalized)
    if not match:
        return None
    level = int(match.group(1))
    return level if 1 <= level <= SUPPORT_SERVANT_LEVEL_MAX else None


def _support_portrait_header_metric(text: str) -> Optional[str]:
    normalized = unicodedata.normalize("NFKC", str(text)).upper()
    if "攻击" in normalized or "ATK" in normalized:
        return "atk"
    if "HP" in normalized:
        return "hp"
    return None


def _support_extract_servant_level_with_hint(
    img: np.ndarray, row_region: dict
) -> tuple[Optional[int], Optional[str]]:
    """OCR the label above the portrait for one matched support row.

    Returns ``(level, non_level_metric_hint)`` where ``non_level_metric_hint``
    is ``"atk"`` or ``"hp"`` when FGO's sort order displays ATK/HP instead of Lv.
    """
    from mash_cv import cv as _runtime

    ocr = _runtime._get_ocr()
    if ocr is None:
        return None, None
    h, w = img.shape[:2]
    row_y = float(row_region.get("y", 0.0))
    x0 = max(0, int(round(SUPPORT_ROW_LEVEL_REGION_X * w)))
    y0 = max(0, int(round((row_y + SUPPORT_ROW_LEVEL_REGION_Y_OFFSET) * h)))
    x1 = min(w, int(round((SUPPORT_ROW_LEVEL_REGION_X + SUPPORT_ROW_LEVEL_REGION_W) * w)))
    y1 = min(h, int(round((row_y + SUPPORT_ROW_LEVEL_REGION_Y_OFFSET + SUPPORT_ROW_LEVEL_REGION_H) * h)))
    if x1 <= x0 or y1 <= y0:
        return None, None
    crop = img[y0:y1, x0:x1]
    if crop.size == 0:
        return None, None
    try:
        results, _elapsed = ocr(crop)
    except Exception:  # noqa: BLE001 - level OCR is an optional filter detail
        return None, None
    candidates = []
    metric_hint: Optional[str] = None
    for result in results or []:
        if len(result) < 3:
            continue
        raw_text = str(result[1])
        if metric_hint is None:
            metric_hint = _support_portrait_header_metric(raw_text)
        level = _support_parse_servant_level_text(raw_text)
        if level is not None:
            candidates.append((float(result[2] or 0.0), level))
    if not candidates:
        return None, metric_hint
    return max(candidates, key=lambda item: item[0])[1], None


def _support_extract_servant_level(img: np.ndarray, row_region: dict) -> Optional[int]:
    """OCR the level label above the portrait for one matched support row."""
    level, _hint = _support_extract_servant_level_with_hint(img, row_region)
    return level


def _support_extract_np_level(fragments: list[dict], row_region: dict, np_text: str = "") -> Optional[int]:
    from_np_text = _support_parse_np_level_text(np_text)
    if from_np_text is not None:
        return from_np_text
    y0 = float(row_region["y"]) - 0.02
    y1 = float(row_region["y"]) + float(row_region["h"]) + 0.04
    for fragment in fragments:
        region = fragment.get("region") or {}
        yc = float(region.get("y", 0.0)) + float(region.get("h", 0.0)) / 2.0
        if yc < y0 or yc > y1:
            continue
        text = str(fragment.get("text", ""))
        level = _support_parse_np_level_text(text)
        if level is not None:
            return level
    return None


def _support_crop(img: np.ndarray, region: dict) -> np.ndarray:
    h, w = img.shape[:2]
    rx = max(0, int(round(region["x"] * w)))
    ry = max(0, int(round(region["y"] * h)))
    rw = max(1, min(int(round(region["w"] * w)), w - rx))
    rh = max(1, min(int(round(region["h"] * h)), h - ry))
    return img[ry : ry + rh, rx : rx + rw]
