#!/usr/bin/env python3
"""Build a deterministic PNG-8 slim offline assets bundle with production-parity CV guards.

Reads an official lossless assets ZIP (e.g. davinci-assets-v24.zip), keeps every
non-PNG file bit-for-bit identical (all JSON catalogs and assets-version.json),
and quantizes eligible PNG assets to 256-color palette PNGs while verifying exact
production CV pipelines across common resolutions (720p / 1080p / 1440p):

1. Exact image dimensions (H, W) are preserved; exact `alpha == 0` pixels are
   pinned to a dedicated transparent palette entry whose RGB matches the source's
   transparent-region mean RGB (preventing white halo bleed under INTER_AREA).
2. OpenCV `cv2.IMREAD_UNCHANGED` still returns 4-channel BGRA whenever the source
   has transparency or sits under `icons/command-codes/` (required by
   `mash_cv/command_codes.py`).
3. Production-parity matching checks:
   - `servants/*/card_servant_*.png`: `servant_faces._load_face_template_pair`
     primary (0.0..0.5, rel 0.90) & fallback (0.2..0.5, rel 0.95) across 720p/1080p/1440p.
   - `servants/*/narrow_servant_*.png`: `team_verification._artwork_score`
     interior upper-body crop across 720p/1080p/1440p.
   - `servants/*/face_servant_*.png`: `cn_bond_faces.find_faces` dual-band mask
     across all production scales (117..123 px).
   - `ces/*/*.png`: `support_ce._load_ce_template` (top/bottom crop 13px, right 0px,
     full artwork occlusion mask + center/top_right variants) and `team_verification`
     CE crop across 720p/1080p/1440p.
   - `icons/command-codes/*/*.png`: `command_codes._load_icon_templates` across all
     7 production `ICON_WIDTHS = (36, 39, 42, 44, 46, 49, 52)` (4-channel BGRA,
     scaled `alpha >= 229` agreement >= 0.980, scaled BGR NCC >= 0.985).
4. Cross-platform deterministic ZIP headers (`create_system=3`, fixed timestamp,
   explicit LF line endings for sidecar files) and strict upfront path-collision checks.

Any PNG that fails any guard or hits any decode/encode exception automatically falls
back to its exact original lossless PNG bytes.
"""

from __future__ import annotations

import argparse
from concurrent.futures import ProcessPoolExecutor
from dataclasses import dataclass
import hashlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import zipfile
from typing import Optional

import cv2
import numpy as np
from PIL import Image

FIXED_ZIP_DATE_TIME = (1980, 1, 1, 0, 0, 0)
FIXED_ZIP_CREATE_SYSTEM = 3  # Unix, ensures identical SHA-256 on macOS & Windows
FIXED_ZIP_VERSION = 20

DEFAULT_MIN_GRAY_NCC = 0.990
DEFAULT_MIN_CC_BGR_NCC = 0.985
DEFAULT_MIN_ALPHA32_AGREE = 0.985
DEFAULT_MIN_CC_ALPHA229_AGREE = 0.980

# Exact production constants mirrored from mash_cv modules (tested for drift in pytest).
PROD_RESOLUTIONS = ((1280, 720), (1920, 1080), (2560, 1440))
CARD_SLOT_W_FRAC = 0.2
FACE_RESIZE_CARD_REL = 0.9
FACE_FALLBACK_RESIZE_CARD_REL = 0.95
FACE_CROP_REL_H = 0.5
FACE_FALLBACK_CROP_REL_Y0 = 0.2
FACE_FALLBACK_CROP_REL_Y1 = 0.5
TEAM_SLOT_WIDTH_FRAC = 0.147
BOND_FACE_SIZES = (117, 118, 119, 120, 121, 122, 123)
CE_TEMPLATE_TOP_CROP = 13
CE_TEMPLATE_BOTTOM_CROP = 13
CE_TEMPLATE_RIGHT_CROP = 0
CE_ICON_W_FRAC = 312.0 / 2560.0
CE_ICON_H_FRAC = 88.0 / 1440.0
CE_OCCLUSION_CENTER_LEFT_CROP_PX = 26
CE_OCCLUSION_CENTER_RIGHT_CROP_PX = 30
CE_OCCLUSION_TOP_RIGHT_LEFT_CROP_PX = 26
CE_OCCLUSION_TOP_RIGHT_BOTTOM_CROP_PX = 22
CE_FULL_ARTWORK_OCCLUSIONS = (
    {"x": 0.0, "y": 0.60, "w": 0.40, "h": 0.40},
    {"x": 0.82, "y": 0.50, "w": 0.18, "h": 0.50},
)
COMMAND_CODE_ICON_WIDTHS = (36, 39, 42, 44, 46, 49, 52)


@dataclass(frozen=True)
class PngResult:
    name: str
    data: bytes
    orig_size: int
    out_size: int
    compressed: bool
    fallback_reason: Optional[str]
    ncc: float
    alpha_agree: float


def _norm_path(name: str) -> str:
    return name.replace("\\", "/").lstrip("/")


def _is_command_code(name: str) -> bool:
    norm = _norm_path(name)
    return norm.startswith("icons/command-codes/") or "/icons/command-codes/" in norm


def _is_ce_image(name: str) -> bool:
    norm = _norm_path(name)
    return norm.startswith("ces/") or "/ces/" in norm


def _is_card_servant(name: str) -> bool:
    norm = _norm_path(name)
    base = os.path.basename(norm)
    return (norm.startswith("servants/") or "/servants/" in norm) and base.startswith("card_servant_")


def _is_narrow_servant(name: str) -> bool:
    norm = _norm_path(name)
    base = os.path.basename(norm)
    return (norm.startswith("servants/") or "/servants/" in norm) and base.startswith("narrow_servant_")


def _is_face_servant(name: str) -> bool:
    norm = _norm_path(name)
    base = os.path.basename(norm)
    return (norm.startswith("servants/") or "/servants/" in norm) and base.startswith("face_servant_")


def _quantize_png_preserve_transparent_rgb(raw: bytes, *, colors: int = 256) -> bytes:
    """Quantize PNG to <=256-color palette while keeping exact alpha==0 and transparent RGB.

    When an image contains fully transparent (`alpha == 0`) pixels, we reserve slot 255
    exclusively for `alpha == 0` with RGB set to the source's transparent-region mean RGB,
    and quantize the remaining pixels into at most 255 palette entries. That guarantees:
    1. Exact 100% preservation of `alpha == 0` pixels (never leaking to alpha=1).
    2. No white (255, 255, 255) background bleed under OpenCV INTER_AREA downscaling.
    """
    with Image.open(io.BytesIO(raw)) as im:
        rgba = im.convert("RGBA")
        arr = np.array(rgba)

    alpha = arr[:, :, 3]
    trans_mask = alpha == 0
    has_trans = bool(trans_mask.any())
    has_opaque = bool((~trans_mask).any())

    if has_trans and has_opaque and colors >= 2:
        bg_rgb = np.round(arr[trans_mask, :3].mean(axis=0)).astype(np.uint8).tolist()
        # Replace transparent pixels temporarily with an opaque sample color so
        # FASTOCTREE does not waste bins or smear alpha==0 into semi-transparent slots.
        first_opaque = arr[~trans_mask][0]
        work = arr.copy()
        work[trans_mask] = first_opaque
        q_opaque = Image.fromarray(work, mode="RGBA").quantize(
            colors=min(colors - 1, 255),
            method=Image.Quantize.FASTOCTREE,
            dither=Image.Dither.NONE,
        )
        tmp = io.BytesIO()
        q_opaque.save(tmp, format="PNG")
        with Image.open(io.BytesIO(tmp.getvalue())) as reopened:
            idx_arr = np.array(reopened, dtype=np.uint8)
            pal = list(reopened.getpalette() or [])
            if len(pal) < 256 * 3:
                pal.extend([0] * (256 * 3 - len(pal)))
            raw_trns = reopened.info.get("transparency")
            if isinstance(raw_trns, bytes):
                trns = list(raw_trns)
            else:
                trns = []
            if len(trns) < 256:
                trns.extend([255] * (256 - len(trns)))
            # Reserve slot 255 exclusively for exact alpha==0 pixels.
            pal[255 * 3 : 255 * 3 + 3] = bg_rgb
            trns[255] = 0
            # Ensure no non-255 slot accidentally gets alpha==0.
            for slot in range(255):
                if trns[slot] == 0:
                    trns[slot] = 1
            idx_arr[trans_mask] = 255
            out_im = Image.fromarray(idx_arr, mode="P")
            out_im.putpalette(pal[: 256 * 3])
            out = io.BytesIO()
            out_im.save(out, format="PNG", optimize=True, transparency=bytes(trns[:256]))
            return out.getvalue()

    q = Image.fromarray(arr, mode="RGBA").quantize(
        colors=colors,
        method=Image.Quantize.FASTOCTREE,
        dither=Image.Dither.NONE,
    )
    out = io.BytesIO()
    q.save(out, format="PNG", optimize=True)
    return out.getvalue()


def _to_gray(img: np.ndarray, *, premultiply_alpha: bool) -> np.ndarray:
    if img.ndim == 2:
        return img
    if img.shape[2] == 4:
        if premultiply_alpha:
            bgr = img[:, :, :3].astype(np.float32)
            alpha = img[:, :, 3:4].astype(np.float32) / 255.0
            composed = (bgr * alpha).astype(np.uint8)
            return cv2.cvtColor(composed, cv2.COLOR_BGR2GRAY)
        return cv2.cvtColor(img[:, :, :3], cv2.COLOR_BGR2GRAY)
    return cv2.cvtColor(img[:, :, :3], cv2.COLOR_BGR2GRAY)


def _match_ncc(
    orig: np.ndarray,
    cand: np.ndarray,
    mask: Optional[np.ndarray] = None,
) -> float:
    if orig.shape != cand.shape or orig.size == 0:
        return -1.0
    if mask is not None:
        if mask.shape[:2] != orig.shape[:2]:
            return -1.0
        if cv2.countNonZero(mask) == 0:
            return 1.0
        masked_orig = orig[mask > 0]
        masked_cand = cand[mask > 0]
        if float(np.std(masked_orig)) < 1e-6:
            diff = float(np.max(np.abs(masked_orig.astype(np.float32) - masked_cand.astype(np.float32))))
            return 1.0 if diff <= 2.0 else 0.0
        res = cv2.matchTemplate(orig, cand, cv2.TM_CCOEFF_NORMED, mask=mask)
    else:
        if float(np.std(orig)) < 1e-6:
            diff = float(np.max(np.abs(orig.astype(np.float32) - cand.astype(np.float32))))
            return 1.0 if diff <= 2.0 else 0.0
        res = cv2.matchTemplate(orig, cand, cv2.TM_CCOEFF_NORMED)
    val = float(res[0, 0])
    return val if np.isfinite(val) else -1.0


def _card_servant_crop_ncc(
    orig_cv: np.ndarray,
    cand_cv: np.ndarray,
    y0_rel: float,
    y1_rel: float,
    target_w: int,
) -> tuple[float, float]:
    """Mirror mash_cv.servant_faces._load_face_template_pair crop+resize+mask pipeline."""
    def _prep(img: np.ndarray) -> tuple[np.ndarray, Optional[np.ndarray]]:
        if img.ndim == 3 and img.shape[2] == 4:
            gray = cv2.cvtColor(img[:, :, :3], cv2.COLOR_BGR2GRAY)
            mask: Optional[np.ndarray] = img[:, :, 3]
        elif img.ndim == 3:
            gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
            mask = None
        else:
            gray = img
            mask = None
        y0 = max(0, min(gray.shape[0] - 1, int(round(gray.shape[0] * y0_rel))))
        y1 = max(y0 + 1, min(gray.shape[0], int(round(gray.shape[0] * y1_rel))))
        gray = gray[y0:y1, :]
        if mask is not None:
            mask = mask[y0:y1, :]
        if target_w > 0 and gray.shape[1] != target_w:
            target_h = max(1, int(round(target_w * gray.shape[0] / gray.shape[1])))
            gray = cv2.resize(gray, (target_w, target_h), interpolation=cv2.INTER_AREA)
            if mask is not None:
                mask = cv2.resize(mask, (target_w, target_h), interpolation=cv2.INTER_AREA)
        if mask is not None:
            mask = (mask > 32).astype(np.uint8) * 255
            if not mask.any() or mask.all():
                mask = None
        return gray, mask

    g1, m1 = _prep(orig_cv)
    g2, m2 = _prep(cand_cv)
    mask_agree = 1.0
    if m1 is not None and m2 is not None:
        mask_agree = float((m1 == m2).mean())
    elif (m1 is None) != (m2 is None):
        mask_agree = 0.0
    return _match_ncc(g1, g2, mask=m1), mask_agree


def _card_servant_all_resolutions_check(
    orig_cv: np.ndarray,
    cand_cv: np.ndarray,
) -> tuple[float, float]:
    """Verify card_servant primary & fallback crops at 720p, 1080p, and 1440p."""
    worst_ncc = 1.0
    worst_mask = 1.0
    for width, _ in PROD_RESOLUTIONS:
        slot_w = width * CARD_SLOT_W_FRAC
        primary_w = int(round(slot_w * FACE_RESIZE_CARD_REL))
        fallback_w = int(round(slot_w * FACE_FALLBACK_RESIZE_CARD_REL))
        for y0, y1, tw in (
            (0.0, FACE_CROP_REL_H, primary_w),
            (FACE_FALLBACK_CROP_REL_Y0, FACE_FALLBACK_CROP_REL_Y1, fallback_w),
        ):
            ncc, m_agree = _card_servant_crop_ncc(orig_cv, cand_cv, y0, y1, tw)
            worst_ncc = min(worst_ncc, ncc)
            worst_mask = min(worst_mask, m_agree)
    return worst_ncc, worst_mask


def _narrow_servant_team_ncc(orig_raw: bytes, cand_raw: bytes) -> float:
    """Mirror mash_cv.team_verification._artwork_score across 720p / 1080p / 1440p."""
    g1 = cv2.imdecode(np.frombuffer(orig_raw, np.uint8), cv2.IMREAD_GRAYSCALE)
    g2 = cv2.imdecode(np.frombuffer(cand_raw, np.uint8), cv2.IMREAD_GRAYSCALE)
    if g1 is None or g2 is None or g1.shape != g2.shape:
        return -1.0
    worst = 1.0
    for width, _ in PROD_RESOLUTIONS:
        card_width = max(1, round(TEAM_SLOT_WIDTH_FRAC * width))
        size = (card_width, max(1, round(g1.shape[0] * card_width / g1.shape[1])))
        s1 = cv2.resize(g1, size, interpolation=cv2.INTER_AREA)
        s2 = cv2.resize(g2, size, interpolation=cv2.INTER_AREA)
        th = s1.shape[0]
        c1 = s1[round(0.16 * th) : round(0.43 * th), round(0.2 * card_width) : round(0.85 * card_width)]
        c2 = s2[round(0.16 * th) : round(0.43 * th), round(0.2 * card_width) : round(0.85 * card_width)]
        worst = min(worst, _match_ncc(c1, c2))
    return worst


def _face_servant_bond_ncc(orig_raw: bytes, cand_raw: bytes) -> float:
    """Mirror mash_cv.cn_bond_faces.find_faces across all production scales (117..123)."""
    g1 = cv2.imdecode(np.frombuffer(orig_raw, np.uint8), cv2.IMREAD_GRAYSCALE)
    g2 = cv2.imdecode(np.frombuffer(cand_raw, np.uint8), cv2.IMREAD_GRAYSCALE)
    if g1 is None or g2 is None or g1.shape != g2.shape:
        return -1.0
    worst = 1.0
    for size in BOND_FACE_SIZES:
        t1 = cv2.resize(g1, (size, size), interpolation=cv2.INTER_LINEAR)
        t2 = cv2.resize(g2, (size, size), interpolation=cv2.INTER_LINEAR)
        mask = np.zeros((size, size), dtype=np.uint8)
        mask[round(0.24 * size) : round(0.43 * size), round(0.25 * size) : round(0.96 * size)] = 255
        mask[round(0.64 * size) : round(0.82 * size), round(0.12 * size) : round(0.96 * size)] = 255
        worst = min(worst, _match_ncc(t1, t2, mask=mask))
    return worst


def _ce_full_artwork_mask(h: int, w: int) -> np.ndarray:
    mask = np.full((h, w), 255, dtype=np.uint8)
    for region in CE_FULL_ARTWORK_OCCLUSIONS:
        x0 = int(round(region["x"] * w))
        y0 = int(round(region["y"] * h))
        x1 = int(round((region["x"] + region["w"]) * w))
        y1 = int(round((region["y"] + region["h"]) * h))
        mask[y0:y1, x0:x1] = 0
    return mask


def _ce_pipelines_ncc(orig_cv: np.ndarray, cand_cv: np.ndarray, orig_raw: bytes, cand_raw: bytes) -> float:
    """Mirror exact support_ce._load_ce_template (crop 13/13/0 + occlusion mask + variants)
    and team_verification CE crop across 720p / 1080p / 1440p."""
    def _prep_support_cropped(img: np.ndarray) -> np.ndarray:
        gray = _to_gray(img, premultiply_alpha=True)
        h_full, w_full = gray.shape[:2]
        top = min(CE_TEMPLATE_TOP_CROP, max(0, h_full // 3))
        bot = min(CE_TEMPLATE_BOTTOM_CROP, max(0, h_full // 3))
        right = min(CE_TEMPLATE_RIGHT_CROP, max(0, w_full // 3))
        if h_full - top - bot > 0 and w_full - right > 0 and (top + bot + right) > 0:
            gray = gray[top : h_full - bot, : w_full - right]
        return gray

    base_o = _prep_support_cropped(orig_cv)
    base_c = _prep_support_cropped(cand_cv)
    worst = 1.0

    for width, height in PROD_RESOLUTIONS:
        tw = max(1, int(round(width * CE_ICON_W_FRAC)))
        th = max(1, int(round(height * CE_ICON_H_FRAC)))
        so = cv2.resize(base_o, (tw, th), interpolation=cv2.INTER_AREA)
        sc = cv2.resize(base_c, (tw, th), interpolation=cv2.INTER_AREA)
        # 1. Full artwork with production occlusion mask
        occ_mask = _ce_full_artwork_mask(th, tw)
        worst = min(worst, _match_ncc(so, sc, mask=occ_mask))
        # 2. Occlusion-safe center & top_right variants from support_ce._ce_artwork_match_templates
        min_w = max(8, int(round(tw * 0.45)))
        min_h = max(8, int(round(th * 0.45)))
        center_left = min(CE_OCCLUSION_CENTER_LEFT_CROP_PX, max(0, tw - 1))
        center_right = min(CE_OCCLUSION_CENTER_RIGHT_CROP_PX, max(0, tw - center_left - 1))
        center_x1 = tw - center_right
        if center_x1 - center_left >= min_w:
            worst = min(worst, _match_ncc(so[:, center_left:center_x1], sc[:, center_left:center_x1]))
        tr_left = min(CE_OCCLUSION_TOP_RIGHT_LEFT_CROP_PX, max(0, tw - 1))
        tr_bot = min(CE_OCCLUSION_TOP_RIGHT_BOTTOM_CROP_PX, max(0, th - 1))
        tr_y1 = th - tr_bot
        if tw - tr_left >= min_w and tr_y1 >= min_h:
            worst = min(worst, _match_ncc(so[:tr_y1, tr_left:], sc[:tr_y1, tr_left:]))

    # 3. team_verification CE interior crop across 720p / 1080p / 1440p
    g1 = cv2.imdecode(np.frombuffer(orig_raw, np.uint8), cv2.IMREAD_GRAYSCALE)
    g2 = cv2.imdecode(np.frombuffer(cand_raw, np.uint8), cv2.IMREAD_GRAYSCALE)
    if g1 is None or g2 is None or g1.shape != g2.shape:
        return -1.0
    for width, _ in PROD_RESOLUTIONS:
        card_width = max(1, round(TEAM_SLOT_WIDTH_FRAC * width))
        size = (card_width, max(1, round(card_width * 68 / 150)))
        s1 = cv2.resize(g1, size, interpolation=cv2.INTER_AREA)
        s2 = cv2.resize(g2, size, interpolation=cv2.INTER_AREA)
        th = s1.shape[0]
        c1 = s1[round(0.24 * th) : round(0.72 * th), round(0.12 * card_width) : round(0.88 * card_width)]
        c2 = s2[round(0.24 * th) : round(0.72 * th), round(0.12 * card_width) : round(0.88 * card_width)]
        worst = min(worst, _match_ncc(c1, c2))
    return worst


def slim_png_bytes(
    name: str,
    raw: bytes,
    *,
    colors: int = 256,
    min_gray_ncc: float = DEFAULT_MIN_GRAY_NCC,
    min_cc_bgr_ncc: float = DEFAULT_MIN_CC_BGR_NCC,
    min_alpha32_agree: float = DEFAULT_MIN_ALPHA32_AGREE,
    min_cc_alpha229_agree: float = DEFAULT_MIN_CC_ALPHA229_AGREE,
) -> PngResult:
    """Quantize a single PNG with production-parity OpenCV channel, alpha, and NCC verification."""
    if not raw:
        return PngResult(name, raw, 0, 0, False, "empty_png", 1.0, 1.0)
    try:
        orig_cv = cv2.imdecode(np.frombuffer(raw, np.uint8), cv2.IMREAD_UNCHANGED)
    except Exception as exc:
        return PngResult(name, raw, len(raw), len(raw), False, f"decode_orig_error:{exc}", 1.0, 1.0)
    if orig_cv is None or orig_cv.dtype != np.uint8:
        reason = "decode_orig_failed" if orig_cv is None else f"unsupported_dtype:{orig_cv.dtype}"
        return PngResult(name, raw, len(raw), len(raw), False, reason, 1.0, 1.0)

    is_cc = _is_command_code(name)
    is_ce = _is_ce_image(name)
    is_card = _is_card_servant(name)
    is_narrow = _is_narrow_servant(name)
    is_face = _is_face_servant(name)
    orig_has_alpha4 = orig_cv.ndim == 3 and orig_cv.shape[2] == 4
    orig_has_transparency = orig_has_alpha4 and int(orig_cv[:, :, 3].min()) < 255
    require_alpha4 = is_cc or orig_has_transparency

    try:
        cand_bytes = _quantize_png_preserve_transparent_rgb(raw, colors=colors)
    except Exception as exc:
        return PngResult(name, raw, len(raw), len(raw), False, f"encode_error:{exc}", 1.0, 1.0)

    if len(cand_bytes) >= len(raw):
        return PngResult(name, raw, len(raw), len(raw), False, "not_smaller", 1.0, 1.0)

    try:
        cand_cv = cv2.imdecode(np.frombuffer(cand_bytes, np.uint8), cv2.IMREAD_UNCHANGED)
        if cand_cv is None or cand_cv.dtype != np.uint8:
            return PngResult(name, raw, len(raw), len(raw), False, "decode_cand_failed", 1.0, 1.0)

        if cand_cv.shape[:2] != orig_cv.shape[:2]:
            return PngResult(name, raw, len(raw), len(raw), False, "shape_mismatch", 1.0, 1.0)

        cand_has_alpha4 = cand_cv.ndim == 3 and cand_cv.shape[2] == 4
        if require_alpha4 and not cand_has_alpha4:
            return PngResult(name, raw, len(raw), len(raw), False, "lost_alpha4", 1.0, 1.0)

        alpha_agree = 1.0
        if orig_has_alpha4 and cand_has_alpha4:
            orig_a0 = orig_cv[:, :, 3] == 0
            cand_a0 = cand_cv[:, :, 3] == 0
            if orig_a0.any() and not np.array_equal(orig_a0, cand_a0):
                a0_agree = float((orig_a0 == cand_a0).mean())
                return PngResult(name, raw, len(raw), len(raw), False, "alpha0_drift", 1.0, a0_agree)
            orig_a32 = orig_cv[:, :, 3] > 32
            cand_a32 = cand_cv[:, :, 3] > 32
            alpha_agree = float((orig_a32 == cand_a32).mean())
            if alpha_agree < min_alpha32_agree:
                return PngResult(name, raw, len(raw), len(raw), False, "alpha32_drift", 1.0, alpha_agree)
            if is_cc:
                orig_a229 = orig_cv[:, :, 3] >= 229
                cand_a229 = cand_cv[:, :, 3] >= 229
                alpha229_agree = float((orig_a229 == cand_a229).mean())
                alpha_agree = min(alpha_agree, alpha229_agree)
                if alpha229_agree < min_cc_alpha229_agree:
                    return PngResult(name, raw, len(raw), len(raw), False, "alpha229_drift", 1.0, alpha_agree)
                if int(cand_a229.sum()) == 0:
                    return PngResult(name, raw, len(raw), len(raw), False, "cc_empty_mask", 1.0, alpha_agree)

        if is_cc and orig_has_alpha4 and cand_has_alpha4:
            cc_mask = (orig_cv[:, :, 3] >= 229).astype(np.uint8) * 255
            bgr_ncc = _match_ncc(orig_cv[:, :, :3], cand_cv[:, :, :3], mask=cc_mask)
            if bgr_ncc < min_cc_bgr_ncc:
                return PngResult(name, raw, len(raw), len(raw), False, "cc_bgr_ncc_low", bgr_ncc, alpha_agree)
            worst_scaled_bgr = bgr_ncc
            for width in COMMAND_CODE_ICON_WIDTHS:
                h_sc = max(1, round(width * orig_cv.shape[0] / orig_cv.shape[1]))
                sc_o = cv2.resize(orig_cv, (width, h_sc), interpolation=cv2.INTER_AREA)
                sc_c = cv2.resize(cand_cv, (width, h_sc), interpolation=cv2.INTER_AREA)
                sc_o_mask = cv2.compare(sc_o[:, :, 3], 229, cv2.CMP_GE)
                sc_c_mask = cv2.compare(sc_c[:, :, 3], 229, cv2.CMP_GE)
                if cv2.countNonZero(sc_c_mask) == 0:
                    return PngResult(name, raw, len(raw), len(raw), False, "cc_scaled_empty_mask", 1.0, alpha_agree)
                sc_alpha_agree = float((sc_o_mask == sc_c_mask).mean())
                alpha_agree = min(alpha_agree, sc_alpha_agree)
                if sc_alpha_agree < min_cc_alpha229_agree:
                    return PngResult(name, raw, len(raw), len(raw), False, "cc_scaled_alpha229_drift", 1.0, alpha_agree)
                sc_ncc = _match_ncc(sc_o[:, :, :3], sc_c[:, :, :3], mask=sc_o_mask)
                worst_scaled_bgr = min(worst_scaled_bgr, sc_ncc)
                if sc_ncc < min_cc_bgr_ncc:
                    return PngResult(name, raw, len(raw), len(raw), False, "cc_scaled_bgr_ncc_low", sc_ncc, alpha_agree)
            gray_ncc = _match_ncc(
                _to_gray(orig_cv, premultiply_alpha=False),
                _to_gray(cand_cv, premultiply_alpha=False),
                mask=cc_mask,
            )
            ncc = min(worst_scaled_bgr, gray_ncc)
            if gray_ncc < min_gray_ncc:
                return PngResult(name, raw, len(raw), len(raw), False, "cc_gray_ncc_low", ncc, alpha_agree)
        else:
            orig_gray = _to_gray(orig_cv, premultiply_alpha=is_ce)
            cand_gray = _to_gray(cand_cv, premultiply_alpha=is_ce)
            mask: Optional[np.ndarray] = None
            if not is_ce and orig_has_alpha4:
                opaque = orig_cv[:, :, 3] > 32
                if opaque.any() and not opaque.all():
                    mask = opaque.astype(np.uint8) * 255
            ncc = _match_ncc(orig_gray, cand_gray, mask=mask)
            if ncc < min_gray_ncc:
                return PngResult(name, raw, len(raw), len(raw), False, "gray_ncc_low", ncc, alpha_agree)

            if is_card:
                crop_ncc, crop_mask = _card_servant_all_resolutions_check(orig_cv, cand_cv)
                alpha_agree = min(alpha_agree, crop_mask)
                ncc = min(ncc, crop_ncc)
                if crop_mask < min_alpha32_agree:
                    return PngResult(name, raw, len(raw), len(raw), False, "card_crop_mask_drift", ncc, alpha_agree)
                if crop_ncc < min_gray_ncc:
                    return PngResult(name, raw, len(raw), len(raw), False, "card_crop_ncc_low", ncc, alpha_agree)
            elif is_narrow:
                team_ncc = _narrow_servant_team_ncc(raw, cand_bytes)
                ncc = min(ncc, team_ncc)
                if team_ncc < min_gray_ncc:
                    return PngResult(name, raw, len(raw), len(raw), False, "narrow_team_ncc_low", ncc, alpha_agree)
            elif is_face:
                bond_ncc = _face_servant_bond_ncc(raw, cand_bytes)
                ncc = min(ncc, bond_ncc)
                if bond_ncc < min_gray_ncc:
                    return PngResult(name, raw, len(raw), len(raw), False, "face_bond_ncc_low", ncc, alpha_agree)
            elif is_ce:
                ce_ncc = _ce_pipelines_ncc(orig_cv, cand_cv, raw, cand_bytes)
                ncc = min(ncc, ce_ncc)
                if ce_ncc < min_gray_ncc:
                    return PngResult(name, raw, len(raw), len(raw), False, "ce_pipeline_ncc_low", ncc, alpha_agree)
    except Exception as exc:
        return PngResult(name, raw, len(raw), len(raw), False, f"verify_error:{exc}", 1.0, 1.0)

    return PngResult(
        name=name,
        data=cand_bytes,
        orig_size=len(raw),
        out_size=len(cand_bytes),
        compressed=True,
        fallback_reason=None,
        ncc=ncc,
        alpha_agree=alpha_agree,
    )


def _worker_slim_png(args: tuple[str, bytes, int, float, float, float, float]) -> PngResult:
    name, raw, colors, min_gray_ncc, min_cc_bgr_ncc, min_alpha32, min_cc_alpha229 = args
    return slim_png_bytes(
        name,
        raw,
        colors=colors,
        min_gray_ncc=min_gray_ncc,
        min_cc_bgr_ncc=min_cc_bgr_ncc,
        min_alpha32_agree=min_alpha32,
        min_cc_alpha229_agree=min_cc_alpha229,
    )


def _sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while True:
            chunk = f.read(1024 * 1024)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def _paths_alias(a: Path, b: Path) -> bool:
    if a == b:
        return True
    try:
        if a.exists() and b.exists() and a.samefile(b):
            return True
    except OSError:
        pass
    # Reject case-folded same-directory aliases (catches APFS/NTFS aliases even before creation).
    if a.name.casefold() == b.name.casefold():
        if a.parent == b.parent:
            return True
        try:
            if a.parent.exists() and b.parent.exists() and a.parent.samefile(b.parent):
                return True
        except OSError:
            pass
    return False


def _validate_non_conflicting_paths(
    input_zip: Path,
    output_zip: Path,
    sha_file: Path,
    report_path: Optional[Path] = None,
) -> None:
    named: list[tuple[str, Path]] = [
        ("input_zip", input_zip.resolve()),
        ("output_zip", output_zip.resolve()),
        ("sha256_file", sha_file.resolve()),
    ]
    if report_path is not None:
        named.append(("report_path", report_path.resolve()))

    for i, (label_a, path_a) in enumerate(named):
        for label_b, path_b in named[i + 1 :]:
            if _paths_alias(path_a, path_b):
                raise ValueError(
                    f"Path conflict: {label_a} ({path_a}) and {label_b} ({path_b}) refer to the same file"
                )


def _make_deterministic_zipinfo(name: str) -> zipfile.ZipInfo:
    zi = zipfile.ZipInfo(filename=name, date_time=FIXED_ZIP_DATE_TIME)
    zi.create_system = FIXED_ZIP_CREATE_SYSTEM
    zi.create_version = FIXED_ZIP_VERSION
    zi.extract_version = FIXED_ZIP_VERSION
    zi.flag_bits = 0
    zi.compress_type = zipfile.ZIP_DEFLATED
    zi.external_attr = 0o644 << 16
    return zi


def build_slim_assets_zip(
    input_zip: Path,
    output_zip: Path,
    *,
    report_path: Optional[Path] = None,
    workers: Optional[int] = None,
    colors: int = 256,
    min_gray_ncc: float = DEFAULT_MIN_GRAY_NCC,
    min_cc_bgr_ncc: float = DEFAULT_MIN_CC_BGR_NCC,
    min_alpha32_agree: float = DEFAULT_MIN_ALPHA32_AGREE,
    min_cc_alpha229_agree: float = DEFAULT_MIN_CC_ALPHA229_AGREE,
) -> dict:
    if not input_zip.is_file():
        raise FileNotFoundError(f"Input zip not found: {input_zip}")
    sha_file = output_zip.with_name(output_zip.name + ".sha256")
    _validate_non_conflicting_paths(input_zip, output_zip, sha_file, report_path)

    output_zip.parent.mkdir(parents=True, exist_ok=True)

    non_png_entries: list[tuple[str, bytes]] = []
    png_jobs: list[tuple[str, bytes, int, float, float, float, float]] = []
    input_non_png_hashes: dict[str, str] = {}
    all_input_names: list[str] = []

    with zipfile.ZipFile(input_zip, "r") as zin:
        infos = sorted(
            (info for info in zin.infolist() if not info.is_dir()),
            key=lambda i: i.filename,
        )
        for info in infos:
            name = info.filename
            raw = zin.read(info)
            all_input_names.append(name)
            if name.lower().endswith(".png"):
                png_jobs.append(
                    (
                        name,
                        raw,
                        colors,
                        min_gray_ncc,
                        min_cc_bgr_ncc,
                        min_alpha32_agree,
                        min_cc_alpha229_agree,
                    )
                )
            else:
                non_png_entries.append((name, raw))
                input_non_png_hashes[name] = hashlib.sha256(raw).hexdigest()

    worker_count = workers or max(1, min(os.cpu_count() or 1, 12))
    if worker_count > 1 and len(png_jobs) > 16:
        with ProcessPoolExecutor(max_workers=worker_count) as pool:
            png_results = list(pool.map(_worker_slim_png, png_jobs, chunksize=32))
    else:
        png_results = [_worker_slim_png(job) for job in png_jobs]

    entries: dict[str, bytes] = {name: data for name, data in non_png_entries}
    for res in png_results:
        entries[res.name] = res.data

    fd, tmp_name = tempfile.mkstemp(
        dir=str(output_zip.parent),
        prefix=f".{output_zip.name}.",
        suffix=".tmp",
    )
    os.close(fd)
    tmp_zip = Path(tmp_name)
    try:
        with zipfile.ZipFile(tmp_zip, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zout:
            for name in sorted(entries.keys()):
                zout.writestr(_make_deterministic_zipinfo(name), entries[name], compress_type=zipfile.ZIP_DEFLATED, compresslevel=6)

        with zipfile.ZipFile(tmp_zip, "r") as zcheck:
            bad = zcheck.testzip()
            if bad is not None:
                raise RuntimeError(f"Generated ZIP failed CRC check on entry: {bad}")
            out_names = sorted(info.filename for info in zcheck.infolist() if not info.is_dir())
            if out_names != sorted(all_input_names):
                raise RuntimeError("Output ZIP file list does not match input ZIP")
            for name, expected_hash in input_non_png_hashes.items():
                actual_hash = hashlib.sha256(zcheck.read(name)).hexdigest()
                if actual_hash != expected_hash:
                    raise RuntimeError(f"Non-PNG entry mutated unexpectedly: {name}")
            version_entry = next(
                (n for n in ("assets-version.json", "assets/assets-version.json") if n in entries),
                None,
            )
            assets_version = None
            if version_entry is not None:
                assets_version = json.loads(entries[version_entry].decode("utf-8")).get("version")

        os.chmod(tmp_zip, 0o644)
        os.replace(tmp_zip, output_zip)
    except Exception:
        if tmp_zip.exists():
            tmp_zip.unlink()
        raise

    out_sha256 = _sha256_file(output_zip)
    with sha_file.open("w", encoding="utf-8", newline="\n") as f:
        f.write(f"{out_sha256}  {output_zip.name}\n")

    fallback_counts: dict[str, int] = {}
    compressed_count = 0
    png_orig_total = 0
    png_out_total = 0
    min_ncc_seen = 1.0
    min_alpha_seen = 1.0
    for res in png_results:
        png_orig_total += res.orig_size
        png_out_total += res.out_size
        if res.compressed:
            compressed_count += 1
            min_ncc_seen = min(min_ncc_seen, res.ncc)
            min_alpha_seen = min(min_alpha_seen, res.alpha_agree)
        else:
            reason = res.fallback_reason or "unknown"
            fallback_counts[reason] = fallback_counts.get(reason, 0) + 1

    in_zip_bytes = input_zip.stat().st_size
    out_zip_bytes = output_zip.stat().st_size
    report = {
        "inputZip": str(input_zip),
        "outputZip": str(output_zip),
        "sha256": out_sha256,
        "sha256File": str(sha_file),
        "assetsVersion": assets_version,
        "totalFiles": len(entries),
        "nonPngFiles": len(non_png_entries),
        "pngFiles": len(png_results),
        "pngCompressed": compressed_count,
        "pngFallbackTotal": len(png_results) - compressed_count,
        "pngFallbackReasons": fallback_counts,
        "inputZipBytes": in_zip_bytes,
        "outputZipBytes": out_zip_bytes,
        "zipSavingsPercent": round((1.0 - out_zip_bytes / max(1, in_zip_bytes)) * 100.0, 2),
        "pngRawBytesBefore": png_orig_total,
        "pngRawBytesAfter": png_out_total,
        "worstCompressedGrayOrBgrNcc": round(min_ncc_seen, 6),
        "worstCompressedAlphaAgree": round(min_alpha_seen, 6),
    }
    if report_path is not None:
        report_path.parent.mkdir(parents=True, exist_ok=True)
        with report_path.open("w", encoding="utf-8", newline="\n") as f:
            f.write(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    return report


def main(argv: Optional[list[str]] = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(
        description="Build a PNG-8 slim offline FGO assets bundle with production-parity CV guards.",
    )
    parser.add_argument("input_zip", type=Path, help="Official lossless assets ZIP")
    parser.add_argument("output_zip", type=Path, help="Destination slim assets ZIP")
    parser.add_argument("--workers", type=int, default=None, help="Parallel worker processes")
    parser.add_argument("--report", type=Path, default=None, help="Optional path to write JSON report")
    args = parser.parse_args(argv)

    report = build_slim_assets_zip(
        args.input_zip,
        args.output_zip,
        report_path=args.report,
        workers=args.workers,
    )
    print(json.dumps(report, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
