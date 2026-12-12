"""Command card status, identity assembly and presentation detection.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from concurrent.futures import ThreadPoolExecutor
from typing import Optional
import cv2
import numpy as np
import os
from mash_cv import battle_digits as _battle_digits
from mash_cv.command_codes import match_command_codes
from mash_cv import recognition_geometry as _recognition_geometry
from mash_cv import servant_faces as _servant_faces
from mash_cv import template_matching as _template_matching
from mash_cv.battle_layout import (
    COMMAND_CARD_CRIT_DIGIT_REGIONS,
    COMMAND_CARD_STATUS_TEMPLATE_SCALES,
    COMMAND_CARD_STUN_REGION,
    COMMAND_CARD_STUN_TEMPLATE_KEYS,
    COMMAND_CARD_STUN_THRESHOLD,
    COMMAND_CARD_SUBREGION_X_OFFSETS,
    COMMAND_CARD_SUPPORT_ICON_REFERENCE_SIZE,
    COMMAND_CARD_SUPPORT_ICON_REGION,
    COMMAND_CARD_SUPPORT_ICON_SIZE,
    COMMAND_CARD_SUPPORT_ICON_TEMPLATE,
    COMMAND_CARD_SUPPORT_ICON_THRESHOLD,
    COMMAND_CARD_Y_WOBBLE_SCREEN,
    DEFAULT_NP_CARD_SLOTS,
    NP_CANNY_HIGH,
    NP_CANNY_LOW,
    NP_READY_BRIGHT_MIN,
    NP_READY_STD_BGR,
)


def _command_card_support_icon_region_bbox(
    slot_px: tuple[int, int, int, int],
    img_w: int,
    img_h: int,
) -> tuple[int, int, int, int]:
    """Return the calibrated support-badge search region for one card slot."""
    return _recognition_geometry._relative_region_bbox(
        slot_px,
        COMMAND_CARD_SUPPORT_ICON_REGION,
        img_w=img_w,
        img_h=img_h,
        pad_y_screen=COMMAND_CARD_Y_WOBBLE_SCREEN,
    )


def _command_card_stun_region_bbox(
    slot_px: tuple[int, int, int, int],
    img_w: int,
    img_h: int,
    offset_x_screen: float = 0.0,
) -> tuple[int, int, int, int]:
    """Return the card-local region containing the unable-to-act marker."""
    return _recognition_geometry._relative_region_bbox(
        slot_px,
        COMMAND_CARD_STUN_REGION,
        img_w=img_w,
        img_h=img_h,
        pad_y_screen=COMMAND_CARD_Y_WOBBLE_SCREEN,
        offset_x_screen=offset_x_screen,
    )


def _command_card_is_stunned(
    img: np.ndarray,
    region: dict,
) -> bool:
    """Whether any shared unable-to-act marker appears in ``region``."""
    from mash_cv import cv as _runtime

    for template_key in COMMAND_CARD_STUN_TEMPLATE_KEYS:
        tmpl = _runtime._get_template(template_key)
        if _template_matching._score_template_region(
            img,
            tmpl,
            region,
            COMMAND_CARD_STUN_THRESHOLD,
            template_key=template_key,
            template_scale=COMMAND_CARD_STATUS_TEMPLATE_SCALES.get(template_key, 1.0),
        ).get("found", False):
            return True
    return False


def _resize_command_card_support_template(
    tmpl: np.ndarray,
    img: np.ndarray,
) -> np.ndarray:
    """Resize the cropped badge template to its rendered command-card size."""
    frame_h, frame_w = img.shape[:2]
    reference_w, reference_h = COMMAND_CARD_SUPPORT_ICON_REFERENCE_SIZE
    target_w, target_h = COMMAND_CARD_SUPPORT_ICON_SIZE
    scaled_w = max(1, int(round(target_w * frame_w / reference_w)))
    scaled_h = max(1, int(round(target_h * frame_h / reference_h)))
    if tmpl.shape[:2] == (scaled_h, scaled_w):
        return tmpl
    interpolation = (
        cv2.INTER_AREA
        if scaled_w < tmpl.shape[1] or scaled_h < tmpl.shape[0]
        else cv2.INTER_CUBIC
    )
    return cv2.resize(tmpl, (scaled_w, scaled_h), interpolation=interpolation)


def _find_command_cards(
    img: np.ndarray,
    card_regions: list[dict],
    servant_ids: list[int],
    assets_dir: Optional[str],
    face_threshold: float = 0.5,
    include_critical_chance: bool = True,
    command_codes: Optional[dict] = None,
) -> dict:
    """Identify the suit and (optionally) servant occupying each fixed
    command-card slot.

    For every slot in ``card_regions`` we:

    1. Sample the lower portion of the slot in BGR and pick the suit
       whose template-color signature has the highest cosine similarity
       to the saturation-weighted slot color.
    2. Crop the upper portion of the slot and template-match every
       candidate face PNG (``card_servant_*.png``) under
       ``{assets_dir}/{servant_id}/`` to identify the servant.

    Returns one record per slot regardless of match quality so callers can
    visualize empty slots / debug low scores. ``servantId`` is only set
    when a face match cleared ``face_threshold`` and assets were provided.
    """
    from mash_cv import cv as _runtime

    h, w = img.shape[:2]
    if h == 0 or w == 0 or not card_regions:
        return {"cards": []}
    gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)

    _servant_faces._ensure_icon_color_sigs(_runtime.templates_dir)

    can_identify = bool(servant_ids) and bool(assets_dir) and os.path.isdir(assets_dir)

    cards: list[dict] = []
    pending_faces: list[tuple[dict, tuple[int, int, int, int]]] = []
    for slot, region in enumerate(card_regions):
        slot_px = _recognition_geometry._slot_to_pixels(region, w, h)
        sx, sy, sw, sh = slot_px
        subregion_x_offset = (
            COMMAND_CARD_SUBREGION_X_OFFSETS[slot]
            if slot < len(COMMAND_CARD_SUBREGION_X_OFFSETS)
            else 0.0
        )

        record: dict = {
            "slot": slot,
            # Tap point: slot center.
            "x": (sx + sw / 2.0) / w,
            "y": (sy + sh / 2.0) / h,
            "cardRegion": {
                "x": sx / w,
                "y": sy / h,
                "w": sw / w,
                "h": sh / h,
            },
        }

        stun_region = _recognition_geometry._norm_rect_from_pixels(
            _command_card_stun_region_bbox(
                slot_px, w, h, subregion_x_offset
            ),
            w,
            h,
        )
        record["isStunned"] = _command_card_is_stunned(img, stun_region)

        suit_match = _servant_faces._classify_suit_in_slot(img, slot_px, subregion_x_offset)
        if suit_match is not None:
            suit, sscore, sample_bbox = suit_match
            bx, by, bw, bh = sample_bbox
            record["suit"] = suit
            # Field name kept for backwards compatibility with the Rust
            # struct + frontend overlay; semantically this is now a color
            # cosine similarity in [-1, 1] (always positive in practice).
            record["iconScore"] = sscore
            record["iconRegion"] = {
                "x": bx / w,
                "y": by / h,
                "w": bw / w,
                "h": bh / h,
            }

        face_bbox = _servant_faces._command_card_face_region_bbox(slot_px, w, h, subregion_x_offset)
        record["faceRegion"] = _recognition_geometry._norm_rect_from_pixels(face_bbox, w, h)

        if include_critical_chance:
            crit_digit_regions = [
                _recognition_geometry._norm_rect_from_pixels(
                    _recognition_geometry._relative_region_bbox(
                        slot_px,
                        digit_rel,
                        img_w=w,
                        img_h=h,
                        pad_y_screen=COMMAND_CARD_Y_WOBBLE_SCREEN,
                        offset_x_screen=subregion_x_offset,
                    ),
                    w,
                    h,
                )
                for digit_rel in COMMAND_CARD_CRIT_DIGIT_REGIONS
            ]
            record["critDigitRegions"] = crit_digit_regions
            crit_value, crit_reads = _battle_digits._read_crit_digits(img, crit_digit_regions)
            record["critDigitReads"] = crit_reads
            if crit_value is not None:
                record["critChance"] = int(crit_value)

        support_tmpl = _runtime._get_template(COMMAND_CARD_SUPPORT_ICON_TEMPLATE)
        if support_tmpl is not None:
            support_tmpl = _resize_command_card_support_template(support_tmpl, img)
            support_region = _recognition_geometry._norm_rect_from_pixels(
                _command_card_support_icon_region_bbox(slot_px, w, h), w, h
            )
            support_match = _template_matching._score_template_region(
                img,
                support_tmpl,
                support_region,
                COMMAND_CARD_SUPPORT_ICON_THRESHOLD,
            )
            record["isSupport"] = bool(support_match.get("found", False))
            record["supportIconScore"] = float(support_match.get("score", 0.0))
            if support_match.get("region") is not None:
                record["supportIconRegion"] = support_match["region"]
            else:
                record["supportIconRegion"] = support_region
        else:
            record["isSupport"] = False

        # Unable-to-act markers cover the portrait, and their final positional
        # fallback only needs the slot coordinates. Do not let an unreliable
        # face match block the runner's owner-detection retry loop.
        if can_identify and not record["isStunned"]:
            pending_faces.append((record, slot_px))
        cards.append(record)

    def match_slot(slot_px):
        return _servant_faces._identify_servant_in_slot(gray, slot_px, servant_ids, assets_dir, face_threshold)

    worker_count = min(3, len(pending_faces), os.cpu_count() or 1)
    slots = [slot_px for _, slot_px in pending_faces]
    if worker_count > 1:
        with ThreadPoolExecutor(max_workers=worker_count) as executor:
            matches = list(executor.map(match_slot, slots))
    else:
        matches = [match_slot(slot_px) for slot_px in slots]
    for (record, _), ident in zip(pending_faces, matches):
        if ident is not None:
            record["servantId"] = ident["servantId"]
            record["ascension"] = ident["ascension"]
            record["faceScore"] = ident["faceScore"]

    response = {"cards": cards}
    if command_codes is not None:
        matches, loaded_ids = match_command_codes(img, card_regions, command_codes)
        response["loadedCommandCodeIds"] = loaded_ids
        for card, match in zip(cards, matches):
            if match is not None:
                card["commandCode"] = match
    return response


def _command_cards_upright(img: np.ndarray, regions: list[dict]) -> bool:
    """Detect the long vertical left border of every flipped command card."""
    gray = cv2.cvtColor(cv2.resize(img, (960, 540), interpolation=cv2.INTER_AREA), cv2.COLOR_BGR2GRAY)
    for region in regions:
        # The left border remains visible under support, seal and stun overlays.
        # Include slightly inset borders in the upper portrait, away from
        # the moving suit text.
        x, y, width, height = _recognition_geometry._relative_region_bbox(
            _recognition_geometry._slot_to_pixels(region, 960, 540),
            {"x": 30 / 192, "y": 0.27, "w": 24 / 192, "h": 0.27},
            img_w=960,
            img_h=540,
        )
        strip = gray[y:y + height, x:x + width]
        if min(strip.shape) < 2:
            return False
        edges = (np.abs(cv2.Sobel(strip, cv2.CV_16S, 1, 0)) >= 55).astype(np.uint8)
        # Give the compressed/antialiased edge a one-pixel horizontal tolerance.
        edges = cv2.dilate(edges, np.ones((1, 3), dtype=np.uint8))
        if edges.sum(axis=0).max() < 0.68 * height:
            return False
    return bool(regions)


def _np_cards_revealing(img: np.ndarray) -> bool:
    """The bright reveal fills an NP slot before the card gains visible detail."""
    h, w = img.shape[:2]
    for region in DEFAULT_NP_CARD_SLOTS:
        x, y, width, height = _recognition_geometry._slot_to_pixels(region, w, h)
        roi = img[y:y + height, x:x + width]
        if not roi.size or roi.std() < NP_READY_STD_BGR:
            continue
        gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
        if (gray > 200).mean() >= NP_READY_BRIGHT_MIN:
            edges = cv2.Canny(gray, NP_CANNY_LOW, NP_CANNY_HIGH)
            if (edges > 0).mean() < 0.06:
                return True
    return False
