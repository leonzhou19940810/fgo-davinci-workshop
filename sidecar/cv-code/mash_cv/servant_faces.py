"""Servant face templates, artwork caches and card suit recognition.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from typing import Optional
import cv2
import numpy as np
import os
from mash_cv import recognition_geometry as _recognition_geometry
from mash_cv.cache_utils import BoundedLruCache
from mash_cv.battle_layout import (
    COMMAND_CARD_FACE_REGION,
    COMMAND_CARD_SUITS,
    COMMAND_CARD_SUIT_REGION,
    COMMAND_CARD_Y_WOBBLE_SCREEN,
    FACE_CROP_REL_H,
    FACE_FALLBACK_CROP_REL_Y0,
    FACE_FALLBACK_CROP_REL_Y1,
    FACE_FALLBACK_RESIZE_CARD_REL,
    FACE_RESIZE_CARD_REL,
)


# ---------------------------------------------------------------------------
# Command-card detection
# ---------------------------------------------------------------------------

# Cache: maps (path, target_size) -> grayscale ndarray. Populated lazily on
# the first servant-id lookup so a 300-servant assets dir doesn't pay any
# cost upfront. Resized variants are cached separately because the on-screen
# face size is derived from the icon match and varies slightly between
# devices.
_face_cache: BoundedLruCache[
    tuple[str, int, float, float], tuple[np.ndarray, Optional[np.ndarray]]
] = BoundedLruCache(maxsize=128)

# Per-suit BGR signature: mean color of the opaque template pixels.
# Populated by ``_ensure_icon_color_sigs`` from the RGBA icon PNGs and
# consumed by ``_classify_suit_in_slot``. Cosine similarity against the
# slot's saturation-weighted mean BGR picks the suit.
_icon_color_sig: dict[str, np.ndarray] = {}


def _ensure_icon_color_sigs(templates_dir_hint: Optional[str] = None) -> None:
    """Populate :data:`_icon_color_sig` from the RGBA suit-icon templates.

    ``_load_templates`` stores grayscale versions and discards alpha + color,
    both of which are needed here. We re-read the original PNGs with
    ``IMREAD_UNCHANGED`` once and remember the mean BGR of every opaque
    pixel for each suit.
    """
    from mash_cv import cv as _runtime

    if all(suit in _icon_color_sig for suit in COMMAND_CARD_SUITS):
        return

    candidate_dirs: list[str] = []
    if templates_dir_hint and os.path.isdir(templates_dir_hint):
        candidate_dirs.append(templates_dir_hint)
    candidate_dirs.extend(
        directory
        for directory in reversed(_runtime.template_dirs)
        if directory not in candidate_dirs and os.path.isdir(directory)
    )
    candidate_dirs.extend(
        os.path.join(directory, "battle")
        for directory in list(candidate_dirs)
        if os.path.isdir(os.path.join(directory, "battle"))
    )

    for suit in COMMAND_CARD_SUITS:
        if suit in _icon_color_sig:
            continue
        path = None
        for d in candidate_dirs:
            cand = os.path.join(d, f"command_icon_{suit}.png")
            if os.path.isfile(cand):
                path = cand
                break
        if path is None:
            raise _runtime.TemplateLoadError(f"shared/battle/command_icon_{suit}")
        raw = _runtime._read_template_image(path, cv2.IMREAD_UNCHANGED)
        if raw.ndim == 3 and raw.shape[2] == 4:
            bgr = raw[:, :, :3]
            opaque = raw[:, :, 3] > 128
        elif raw.ndim == 3:
            bgr = raw
            opaque = np.ones(raw.shape[:2], dtype=bool)
        else:
            # Single-channel template — degenerate, skip color sig.
            continue
        if not opaque.any():
            continue
        _icon_color_sig[suit] = bgr[opaque].mean(axis=0).astype(np.float32)


def _list_servant_face_files(assets_dir: str, servant_id: int) -> list[str]:
    """Return absolute paths of every ``card_servant_*.png`` under
    ``{assets_dir}/{servant_id}/``. Returns ``[]`` if the folder is missing
    so callers can iterate the full candidate list without try/except."""
    folder = os.path.join(assets_dir, str(servant_id))
    if not os.path.isdir(folder):
        return []
    out: list[str] = []
    for name in sorted(os.listdir(folder)):
        if name.startswith("card_servant_") and name.lower().endswith(".png"):
            out.append(os.path.join(folder, name))
    return out


def _load_face_template_pair(
    path: str,
    target_w: int,
    crop_y0_rel: float = 0.0,
    crop_y1_rel: float = FACE_CROP_REL_H,
) -> tuple[np.ndarray, Optional[np.ndarray]]:
    """Load, top-crop, and grayscale-resize a servant face PNG plus mask.

    The template is cropped vertically by ``crop_y0_rel..crop_y1_rel`` of
    the source portrait, then scaled so its width is ``target_w``.
    Transparent source pixels are returned as an OpenCV match mask instead
    of being composited into black corners, which otherwise suppresses
    scores for portraits with large transparent areas.
    """
    from mash_cv import cv as _runtime

    crop_y0_rel = max(0.0, min(crop_y0_rel, 0.99))
    crop_y1_rel = max(crop_y0_rel + 0.01, min(crop_y1_rel, 1.0))
    key = (path, target_w, crop_y0_rel, crop_y1_rel)
    cached = _face_cache.get(key)
    if cached is not None:
        return cached

    img = _runtime._read_template_image(path, cv2.IMREAD_UNCHANGED)
    if img.ndim == 3 and img.shape[2] == 4:
        gray = cv2.cvtColor(img[:, :, :3], cv2.COLOR_BGR2GRAY)
        mask: Optional[np.ndarray] = img[:, :, 3]
    elif img.ndim == 3:
        gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
        mask = None
    else:
        gray = img
        mask = None

    crop_y0 = max(0, min(gray.shape[0] - 1, int(round(gray.shape[0] * crop_y0_rel))))
    crop_y1 = max(crop_y0 + 1, min(gray.shape[0], int(round(gray.shape[0] * crop_y1_rel))))
    gray = gray[crop_y0:crop_y1, :]
    if mask is not None:
        mask = mask[crop_y0:crop_y1, :]

    if target_w > 0 and gray.shape[1] != target_w:
        target_h = max(1, int(round(target_w * gray.shape[0] / gray.shape[1])))
        gray = cv2.resize(gray, (target_w, target_h), interpolation=cv2.INTER_AREA)
        if mask is not None:
            mask = cv2.resize(mask, (target_w, target_h), interpolation=cv2.INTER_AREA)

    if mask is not None:
        mask = (mask > 32).astype(np.uint8) * 255
        if not mask.any() or mask.all():
            mask = None

    _face_cache[key] = (gray, mask)
    return gray, mask


def _load_face_template(path: str, target_w: int) -> np.ndarray:
    """Load, top-crop, and grayscale-resize a servant face PNG.

    Kept as a thin compatibility wrapper for tests and callers that only
    need the grayscale template.
    """
    pair = _load_face_template_pair(path, target_w)
    gray, _ = pair
    return gray


def _suit_sample_bbox(
    slot_px: tuple[int, int, int, int],
    img_w: int,
    img_h: int,
    offset_x_screen: float = 0.0,
) -> tuple[int, int, int, int]:
    """Crop the slot bbox down to the calibrated suit-color sample."""
    return _recognition_geometry._relative_region_bbox(
        slot_px,
        COMMAND_CARD_SUIT_REGION,
        img_w=img_w,
        img_h=img_h,
        pad_y_screen=COMMAND_CARD_Y_WOBBLE_SCREEN,
        offset_x_screen=offset_x_screen,
    )


def _classify_suit_in_slot(
    bgr_img: np.ndarray,
    slot_px: tuple[int, int, int, int],
    offset_x_screen: float = 0.0,
) -> Optional[tuple[str, float, tuple[int, int, int, int]]]:
    """Identify the suit by color signature.

    The three icon templates share the same X-shape — masked grayscale
    template matching scores them nearly identically and finds the X at
    noisy positions. Instead we compute a saturation-weighted mean BGR
    over the lower portion of the slot (where the colored suit ribbon +
    icon dominate, away from the muted face circle) and return the suit
    whose pre-computed template-color signature has the highest cosine
    similarity to that mean.

    Returns ``(suit, score, sample_bbox)`` or ``None`` if no signatures
    were loaded or the sample area is empty / colorless.
    """
    if not _icon_color_sig:
        return None

    sample_bbox = _suit_sample_bbox(
        slot_px,
        bgr_img.shape[1],
        bgr_img.shape[0],
        offset_x_screen,
    )
    sx, by, sw, bh = sample_bbox
    roi = bgr_img[by : by + bh, sx : sx + sw]
    if roi.size == 0:
        return None

    # Saturation-weighted mean BGR: saturated pixels (the icon + ribbon)
    # dominate the average, while the muted face circle is down-weighted.
    hsv = cv2.cvtColor(roi, cv2.COLOR_BGR2HSV)
    sat = hsv[:, :, 1].astype(np.float32)
    total = float(sat.sum())
    if total <= 0.0:
        return None

    weights = (sat / total).reshape(-1)
    bgr_flat = roi.astype(np.float32).reshape(-1, 3)
    weighted_mean = (bgr_flat * weights[:, None]).sum(axis=0)
    norm_w = float(np.linalg.norm(weighted_mean))
    if norm_w < 1e-6:
        return None

    best: Optional[tuple[str, float]] = None
    for suit in COMMAND_CARD_SUITS:
        sig = _icon_color_sig.get(suit)
        if sig is None:
            continue
        denom = norm_w * float(np.linalg.norm(sig)) + 1e-9
        score = float(np.dot(weighted_mean, sig) / denom)
        if best is None or score > best[1]:
            best = (suit, score)

    if best is None:
        return None
    return best[0], best[1], sample_bbox


def _face_search_bbox(
    slot_px: tuple[int, int, int, int],
    img_w: Optional[int] = None,
    img_h: Optional[int] = None,
) -> tuple[int, int, int, int]:
    """Crop the slot bbox down to the broad portrait-template search area."""
    if img_w is None:
        img_w = slot_px[0] + slot_px[2]
    if img_h is None:
        img_h = slot_px[1] + slot_px[3]
    sx, sy, sw, sh = slot_px
    pad_y = int(round(COMMAND_CARD_Y_WOBBLE_SCREEN * img_h))
    fx = sx
    fy = max(0, sy - pad_y)
    fw = sw
    fh = max(1, int(round(sh * 0.65)) + pad_y * 2)
    return (
        max(0, min(fx, img_w - 1)),
        max(0, min(fy, img_h - 1)),
        max(1, min(fw, img_w - fx)),
        max(1, min(fh, img_h - fy)),
    )


def _command_card_face_region_bbox(
    slot_px: tuple[int, int, int, int],
    img_w: int,
    img_h: int,
    offset_x_screen: float = 0.0,
) -> tuple[int, int, int, int]:
    """Return the calibrated visual face region for debug overlays."""
    return _recognition_geometry._relative_region_bbox(
        slot_px,
        COMMAND_CARD_FACE_REGION,
        img_w=img_w,
        img_h=img_h,
        pad_y_screen=COMMAND_CARD_Y_WOBBLE_SCREEN,
        offset_x_screen=offset_x_screen,
    )


def _identify_servant_in_slot(
    gray_img: np.ndarray,
    slot_px: tuple[int, int, int, int],
    servant_ids: list[int],
    assets_dir: str,
    threshold: float,
) -> Optional[dict]:
    """Match every candidate face PNG inside the slot's face-search bbox
    and return the best ``{"servantId":..,"ascension":..,"faceScore":..}``
    above threshold, or ``None`` if nothing matched."""
    fx, fy, fw, fh = _face_search_bbox(slot_px, gray_img.shape[1], gray_img.shape[0])
    roi = gray_img[fy : fy + fh, fx : fx + fw]
    if roi.size == 0:
        return None

    def match_candidate_templates(
        resize_rel: float,
        crop_y0_rel: float,
        crop_y1_rel: float,
    ) -> Optional[dict]:
        target_w = int(round(slot_px[2] * resize_rel))
        if target_w < 16:
            return None

        best: Optional[dict] = None
        for sid in servant_ids:
            for path in _list_servant_face_files(assets_dir, sid):
                pair = _load_face_template_pair(path, target_w, crop_y0_rel, crop_y1_rel)
                tmpl, mask = pair
                if tmpl.shape[0] > roi.shape[0] or tmpl.shape[1] > roi.shape[1]:
                    continue
                res = cv2.matchTemplate(roi, tmpl, cv2.TM_CCOEFF_NORMED, mask=mask)
                _, mv, _, _ = cv2.minMaxLoc(res)
                score = float(mv)
                if not np.isfinite(score):
                    continue
                if best is None or score > best["faceScore"]:
                    ascension = _ascension_from_filename(os.path.basename(path))
                    best = {
                        "servantId": int(sid),
                        "ascension": ascension,
                        "faceScore": score,
                        "facePath": path,
                    }
        return best

    best = match_candidate_templates(FACE_RESIZE_CARD_REL, 0.0, FACE_CROP_REL_H)
    if best is not None and best["faceScore"] >= threshold:
        return best

    fallback = match_candidate_templates(
        FACE_FALLBACK_RESIZE_CARD_REL,
        FACE_FALLBACK_CROP_REL_Y0,
        FACE_FALLBACK_CROP_REL_Y1,
    )
    if fallback is not None and fallback["faceScore"] >= threshold:
        return fallback

    return None


def _ascension_from_filename(name: str) -> Optional[int]:
    """Extract the integer suffix from ``card_servant_2.png`` -> ``2``."""
    stem = os.path.splitext(name)[0]
    if stem.startswith("card_servant_"):
        try:
            return int(stem[len("card_servant_") :])
        except ValueError:
            return None
    return None
