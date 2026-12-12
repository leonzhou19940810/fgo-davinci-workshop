"""Normalized template matching, scaling, masks and source lookup.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from mash_cv.recognition_diagnostics import record_match
from typing import Optional
import cv2
import numpy as np
import os
from mash_cv.battle_layout import (
    BATTLE_SPEED_TEMPLATE_KEYS,
    BATTLE_SPEED_TEMPLATE_REFERENCE_WIDTH,
    COMMAND_CARD_STATUS_TEMPLATE_REFERENCE_WIDTH,
    COMMAND_CARD_STATUS_TEMPLATE_SCALES,
    STATIC_TEMPLATE_REFERENCE_WIDTH,
)
from mash_cv.bond_reading import (
    BOND_LEVEL_TEMPLATE_SCALES,
)


def _match_template_region(
    img: np.ndarray,
    tmpl: np.ndarray,
    region: dict,
    threshold: float,
    template_key: Optional[str] = None,
    template_reference_width: Optional[float] = None,
) -> dict:
    """Find template region and return a normalized box."""
    original_size = {"w": tmpl.shape[1], "h": tmpl.shape[0]}
    if len(tmpl.shape) == 3:
        tmpl = cv2.cvtColor(tmpl, cv2.COLOR_BGR2GRAY)
    tmpl = _scale_static_template_for_image(
        tmpl, img, template_key, template_reference_width
    )

    def finish(result):
        return record_match(result, template_key, original_size,
                            {"w": tmpl.shape[1], "h": tmpl.shape[0]}, region,
                            threshold, _effective_template_reference_width(template_key, template_reference_width))

    h, w = img.shape[:2]
    rx = int(region["x"] * w)
    ry = int(region["y"] * h)
    rw = int(region["w"] * w)
    rh = int(region["h"] * h)

    roi = img[ry : ry + rh, rx : rx + rw]
    if roi.size == 0:
        return finish({"found": False, "score": 0.0, "failReason": "empty_search_region"})

    gray_roi = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    th, tw = tmpl.shape[:2]
    if tw > gray_roi.shape[1] or th > gray_roi.shape[0]:
        return finish({"found": False, "score": 0.0, "failReason": "template_larger_than_region"})

    result = cv2.matchTemplate(gray_roi, tmpl, cv2.TM_CCOEFF_NORMED)
    _, max_val, _, max_loc = cv2.minMaxLoc(result)

    score = float(max_val)
    left = rx + max_loc[0]
    top = ry + max_loc[1]
    cx = left + tw // 2
    cy = top + th // 2
    return finish({
        "found": score >= threshold,
        "x": cx / w,
        "y": cy / h,
        "score": score,
        "region": {
            "x": left / w,
            "y": top / h,
            "w": tw / w,
            "h": th / h,
        },
    })


def _score_template_region(
    img: np.ndarray,
    tmpl: np.ndarray,
    region: dict,
    threshold: float,
    template_key: Optional[str] = None,
    template_scale: float = 1.0,
    template_reference_width: Optional[float] = None,
) -> dict:
    """Find the best template location and always return its normalized box."""
    from mash_cv import cv as _runtime

    original_size = {"w": tmpl.shape[1], "h": tmpl.shape[0]}
    if len(tmpl.shape) == 3:
        tmpl = cv2.cvtColor(tmpl, cv2.COLOR_BGR2GRAY)
    tmpl = _scale_static_template_for_image(
        tmpl, img, template_key, template_reference_width
    )
    mask = _runtime.template_masks.get(template_key) if template_key else None
    if mask is not None:
        mask = _scale_static_template_for_image(
            mask, img, template_key, template_reference_width
        )
        # Defensive: if the rescaled mask diverges in shape from the rescaled
        # template (rounding mismatch), fall back to no-mask matching rather
        # than throw — the bug only suppresses the alpha-aware boost on that
        # frame, it does not corrupt scoring.
        if mask.shape[:2] != tmpl.shape[:2]:
            mask = None

    if template_scale != 1.0:
        height, width = tmpl.shape[:2]
        scaled_w = max(1, int(round(width * template_scale)))
        scaled_h = max(1, int(round(height * template_scale)))
        interpolation = cv2.INTER_AREA if template_scale < 1.0 else cv2.INTER_CUBIC
        tmpl = cv2.resize(tmpl, (scaled_w, scaled_h), interpolation=interpolation)
        if mask is not None:
            mask = cv2.resize(mask, (scaled_w, scaled_h), interpolation=interpolation)

    def finish(result):
        return record_match(result, template_key, original_size,
                            {"w": tmpl.shape[1], "h": tmpl.shape[0]}, region,
                            threshold, _effective_template_reference_width(template_key, template_reference_width), mask is not None)

    h, w = img.shape[:2]
    rx = max(0, int(round(region["x"] * w)))
    ry = max(0, int(round(region["y"] * h)))
    rw = max(1, min(int(round(region["w"] * w)), w - rx))
    rh = max(1, min(int(round(region["h"] * h)), h - ry))

    roi = img[ry : ry + rh, rx : rx + rw]
    if roi.size == 0:
        return finish({"found": False, "score": 0.0, "region": None, "x": 0.0, "y": 0.0, "failReason": "empty_search_region"})

    gray_roi = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    th, tw = tmpl.shape[:2]
    if tw > gray_roi.shape[1] or th > gray_roi.shape[0]:
        return finish({"found": False, "score": 0.0, "region": None, "x": 0.0, "y": 0.0, "failReason": "template_larger_than_region"})

    if mask is not None:
        result = cv2.matchTemplate(
            gray_roi, tmpl, cv2.TM_CCOEFF_NORMED, mask=mask
        )
        # matchTemplate emits NaN/inf at positions where the masked region
        # has zero variance; ignore those instead of letting them dominate
        # ``minMaxLoc``.
        if not np.isfinite(result).all():
            result = np.where(np.isfinite(result), result, -1.0)
    else:
        result = cv2.matchTemplate(gray_roi, tmpl, cv2.TM_CCOEFF_NORMED)
    _, max_val, _, max_loc = cv2.minMaxLoc(result)
    score = float(max_val)
    left = rx + max_loc[0]
    top = ry + max_loc[1]
    return finish({
        "found": score >= threshold,
        "x": (left + tw / 2.0) / w,
        "y": (top + th / 2.0) / h,
        "score": score,
        "region": {
            "x": left / w,
            "y": top / h,
            "w": tw / w,
            "h": th / h,
        },
    })


def _crop_template(tmpl: np.ndarray, crop: dict | None) -> np.ndarray:
    if not crop:
        return tmpl
    h, w = tmpl.shape[:2]
    x = max(0, int(float(crop.get("x", 0.0)) * w))
    y = max(0, int(float(crop.get("y", 0.0)) * h))
    cw = max(1, int(float(crop.get("w", 1.0)) * w))
    ch = max(1, int(float(crop.get("h", 1.0)) * h))
    return tmpl[y : min(h, y + ch), x : min(w, x + cw)]


def _resize_template(tmpl: np.ndarray, size: dict | None) -> np.ndarray:
    if not size:
        return tmpl
    width = int(size.get("w", 0) or size.get("width", 0) or 0)
    height = int(size.get("h", 0) or size.get("height", 0) or 0)
    if width <= 0 or height <= 0:
        return tmpl
    interpolation = cv2.INTER_AREA
    if width > tmpl.shape[1] or height > tmpl.shape[0]:
        interpolation = cv2.INTER_CUBIC
    return cv2.resize(tmpl, (width, height), interpolation=interpolation)


def _effective_template_reference_width(template_key, template_reference_width=None):
    from mash_cv import cv as _runtime

    if not template_key or template_key not in _runtime.static_template_keys:
        return None
    reference_width = template_reference_width
    if reference_width is None or reference_width <= 0:
        reference_width = (
            BATTLE_SPEED_TEMPLATE_REFERENCE_WIDTH
            if template_key in BATTLE_SPEED_TEMPLATE_KEYS
            else (
                COMMAND_CARD_STATUS_TEMPLATE_REFERENCE_WIDTH
                if template_key in COMMAND_CARD_STATUS_TEMPLATE_SCALES
                else STATIC_TEMPLATE_REFERENCE_WIDTH
            )
        )
    return reference_width


def _scale_static_template_for_image(
    tmpl: np.ndarray,
    img: np.ndarray,
    template_key: Optional[str],
    template_reference_width: Optional[float] = None,
) -> np.ndarray:
    """Scale bundled templates from their configured reference width."""
    from mash_cv import cv as _runtime

    if not template_key or template_key not in _runtime.static_template_keys:
        return tmpl
    frame_w = int(img.shape[1])
    if frame_w <= 0:
        return tmpl
    reference_width = _effective_template_reference_width(template_key, template_reference_width)
    scale = frame_w / float(reference_width)
    if abs(scale - 1.0) < 0.02:
        return tmpl
    height, width = tmpl.shape[:2]
    scaled_w = max(1, int(round(width * scale)))
    scaled_h = max(1, int(round(height * scale)))
    if scaled_w == width and scaled_h == height:
        return tmpl
    interpolation = cv2.INTER_AREA if scale < 1.0 else cv2.INTER_CUBIC
    return cv2.resize(tmpl, (scaled_w, scaled_h), interpolation=interpolation)


def _template_path_for_key(template_key: str) -> Optional[str]:
    from mash_cv import cv as _runtime

    if not _runtime.template_dirs:
        return None
    key = str(template_key).replace("\\", "/").strip("/")
    if not key or key.startswith(".") or "/../" in f"/{key}/":
        return None
    for directory in reversed(_runtime.template_dirs):
        path = os.path.normpath(os.path.join(directory, f"{key}.png"))
        root = os.path.abspath(directory)
        full = os.path.abspath(path)
        if os.path.commonpath([root, full]) != root:
            continue
        if os.path.isfile(full):
            return full
    return None


def _template_source_path_for_key(template_key: str) -> Optional[str]:
    """Locate diagnostic source files without confusing logical keys with paths."""
    from mash_cv import cv as _runtime

    return _runtime._template_source_paths.get(template_key) or _template_path_for_key(template_key)


def _template_load_error(
    template_key: Optional[str] = None,
    template_path: Optional[str] = None,
) -> dict:
    target = template_key or template_path or "unknown"
    detail = f"template load failed: {target}"
    if template_key and template_path:
        detail += f" ({template_path})"
    result = {"errorCode": "template_load_failed", "error": detail}
    if template_key is not None:
        result["templateKey"] = template_key
    if template_path is not None:
        result["templatePath"] = template_path
    return result


def _match_template_region_multiscale(
    img: np.ndarray,
    tmpl: np.ndarray,
    region: dict,
    threshold: float,
    *,
    scales: tuple[float, ...] = BOND_LEVEL_TEMPLATE_SCALES,
    mask: Optional[np.ndarray] = None,
) -> dict:
    """Best normalized template match in ``region`` across explicit scales."""
    if len(tmpl.shape) == 3:
        tmpl = cv2.cvtColor(tmpl, cv2.COLOR_BGR2GRAY)
    if mask is not None and mask.shape[:2] != tmpl.shape[:2]:
        mask = None

    h, w = img.shape[:2]
    rx = max(0, int(round(float(region.get("x", 0.0)) * w)))
    ry = max(0, int(round(float(region.get("y", 0.0)) * h)))
    rw = max(1, min(int(round(float(region.get("w", 0.0)) * w)), w - rx))
    rh = max(1, min(int(round(float(region.get("h", 0.0)) * h)), h - ry))
    roi = img[ry : ry + rh, rx : rx + rw]
    if roi.size == 0:
        return {"found": False, "score": 0.0, "region": None, "x": 0.0, "y": 0.0}

    gray_roi = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    best: dict = {"found": False, "score": 0.0, "region": None, "x": 0.0, "y": 0.0}
    seen_sizes: set[tuple[int, int]] = set()
    for scale in scales:
        if scale <= 0:
            continue
        tw = max(1, int(round(tmpl.shape[1] * float(scale))))
        th = max(1, int(round(tmpl.shape[0] * float(scale))))
        if (tw, th) in seen_sizes:
            continue
        seen_sizes.add((tw, th))
        if tw > gray_roi.shape[1] or th > gray_roi.shape[0]:
            continue
        interpolation = cv2.INTER_AREA if scale < 1.0 else cv2.INTER_CUBIC
        scaled = cv2.resize(tmpl, (tw, th), interpolation=interpolation)
        scaled_mask = None
        method = cv2.TM_CCOEFF_NORMED
        if mask is not None:
            scaled_mask = cv2.resize(mask, (tw, th), interpolation=cv2.INTER_AREA)
            method = cv2.TM_CCORR_NORMED
        result = cv2.matchTemplate(gray_roi, scaled, method, mask=scaled_mask)
        # Masked normalized correlation is undefined on zero-energy windows.
        # Ignore those locations rather than letting NaN/Inf hide a real match.
        result[~np.isfinite(result)] = -1.0
        _, max_val, _, max_loc = cv2.minMaxLoc(result)
        score = float(max_val)
        if score <= float(best["score"]):
            continue
        left = rx + max_loc[0]
        top = ry + max_loc[1]
        best = {
            "found": score >= threshold,
            "x": (left + tw / 2.0) / w,
            "y": (top + th / 2.0) / h,
            "score": score,
            "scale": float(scale),
            "region": {
                "x": left / w,
                "y": top / h,
                "w": tw / w,
                "h": th / h,
            },
        }
    return best
