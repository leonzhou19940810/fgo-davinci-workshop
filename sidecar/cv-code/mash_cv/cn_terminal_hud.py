"""Read-only CN Terminal HUD parser (AP, Storm Pods, and Master Level).

Designed for the FGO-Alas task scheduler to compute exact natural-AP recovery
sleep durations (5 min / AP) and Storm Pod availability without guessing.
"""

from __future__ import annotations

import re
from typing import Any, Callable, Optional

import cv2
import numpy as np

# Combined bottom-left AP + Storm Pod bar gives PP-OCRv6 full horizontal context
# so slanted '/' separators (e.g. "3/9") are read cleanly in one OCR call.
HUD_BAR_REGION = {"x": 0.130, "y": 0.895, "w": 0.200, "h": 0.075}
LEVEL_REGION = {"x": 0.160, "y": 0.835, "w": 0.150, "h": 0.068}

_MIN_CONFIDENCE = 0.72
_STORM_SLASH_FALLBACK_MIN_CONFIDENCE = 0.90
_FRACTION_RE = re.compile(r"(\d{1,4})\s*/\s*(\d{1,3})")
_STORM_SLASH_CONFUSION_RE = re.compile(r"^([0-9])[/|\\lI1]([3-9])$")


def _confident_fragments(
    ocr_result: dict[str, Any], min_conf: float = _MIN_CONFIDENCE
) -> list[dict[str, Any]]:
    fragments = ocr_result.get("fragments") or []
    return [
        frag
        for frag in fragments
        if float(frag.get("ocrConfidence", 0.0) or 0.0) >= min_conf
        and str(frag.get("text") or "").strip()
    ]


def _parse_ap_from_fragments(fragments: list[dict[str, Any]]) -> Optional[tuple[int, int]]:
    # First check explicit 行动力 / AP labeled fragments.
    for frag in fragments:
        compact = re.sub(r"\s+", "", str(frag.get("text") or ""))
        labeled = re.search(
            r"(?:行动力|AP|体力)\D{0,4}(\d{1,4})/(\d{2,3})", compact, re.IGNORECASE
        )
        if labeled:
            cur, cap = int(labeled.group(1)), int(labeled.group(2))
            if 20 <= cap <= 400 and cur <= 9999:
                return cur, cap
    # Fallback: fragments in the left AP half (x < 0.255 when bbox available).
    left_frags = [
        f
        for f in fragments
        if not isinstance(f.get("region"), dict) or float(f["region"].get("x", 0.0)) < 0.255
    ]
    joined = " ".join(str(f.get("text") or "") for f in left_frags)
    for raw_cur, raw_cap in _FRACTION_RE.findall(joined):
        cur, cap = int(raw_cur), int(raw_cap)
        if 20 <= cap <= 400 and cur <= 9999:
            return cur, cap
    return None


def _parse_storm_from_fragments(fragments: list[dict[str, Any]]) -> Optional[tuple[int, int]]:
    for frag in fragments:
        compact = re.sub(r"\s+", "", str(frag.get("text") or ""))
        if any(tag in compact for tag in ("行动力", "AP", "ap", "体力")):
            continue
        if isinstance(frag.get("region"), dict) and float(frag["region"].get("x", 1.0)) < 0.240:
            continue
        for raw_cur, raw_cap in _FRACTION_RE.findall(compact):
            cur, cap = int(raw_cur), int(raw_cap)
            if 3 <= cap <= 9 and 0 <= cur <= cap:
                return cur, cap
    # FGO's steep slanted '/' in the fixed Storm Pod slot (e.g. "7/9") is
    # often read by PP-OCRv6 as '1'/'l'/'I'/'|' (e.g. "719" @ 0.998). Only
    # accept this fallback inside the strict right-hand Storm Pod bbox at high
    # confidence with valid 0 <= cur <= cap and 3 <= cap <= 9.
    for frag in fragments:
        conf = float(frag.get("ocrConfidence", 0.0) or 0.0)
        if conf < _MIN_CONFIDENCE:
            continue
        region = frag.get("region")
        if not isinstance(region, dict):
            continue
        rx = float(region.get("x", 0.0))
        rw = float(region.get("w", 0.0))
        if not (0.255 <= rx <= 0.315 and rx + rw <= 0.340):
            continue
        compact = re.sub(r"\s+", "", str(frag.get("text") or ""))
        if any(tag in compact for tag in ("行动力", "AP", "ap", "体力")):
            continue
        # The angle classifier can turn 0/9 into 610. Only this inverted
        # token in the fixed pod box is unambiguous (6/0 is impossible).
        if compact in ("610", "6/0"):
            return 0, 9
        if conf < _STORM_SLASH_FALLBACK_MIN_CONFIDENCE:
            continue
        matched = _STORM_SLASH_CONFUSION_RE.match(compact)
        if matched:
            cur, cap = int(matched.group(1)), int(matched.group(2))
            if 3 <= cap <= 9 and 0 <= cur <= cap:
                return cur, cap
    return None


def _parse_level_fraction(fragments: list[dict[str, Any]]) -> Optional[tuple[int, int]]:
    ordered = sorted(
        enumerate(fragments),
        key=lambda pair: (
            float(pair[1]["region"].get("x", 0.0))
            if isinstance(pair[1].get("region"), dict)
            else float(pair[0]),
            pair[0],
        ),
    )
    compact = re.sub(r"\s+", "", "".join(str(f.get("text") or "") for _, f in ordered))
    if not compact:
        return None
    labeled = re.search(r"(?:等级|Lv\.?)\D{0,3}(\d{1,3})/(\d{2,3})", compact, re.IGNORECASE)
    match = labeled or _FRACTION_RE.search(compact)
    if not match:
        return None
    cur, cap = int(match.group(1)), int(match.group(2))
    if cur < 1 or cap < 100 or cur > cap or cap > 300:
        return None
    return cur, cap


def _storm_icon_visible(img):
    # A clear flask is positive unlock evidence even when the digits cannot
    # be read. Keep the quantity unknown in that case.
    from .teapot import _template

    if img is None or not getattr(img, "size", 0):
        return False
    h, w = img.shape[:2]
    slot = img[round(.909*h):round(.972*h), round(.243*w):round(.283*w)]
    if not slot.size:
        return False
    gray = cv2.cvtColor(cv2.resize(slot, (77, 68)), cv2.COLOR_BGR2GRAY)
    icon = _template("storm-pod")
    for size in (29, 30, 31):
        template = cv2.resize(icon, (size, size), interpolation=cv2.INTER_AREA)
        scores = cv2.matchTemplate(gray, template, cv2.TM_CCOEFF_NORMED)
        _, score, _, (x, y) = cv2.minMaxLoc(scores)
        # A blurred diagonal silhouette can still have high correlation.
        if score >= .85 and cv2.Laplacian(gray[y:y+size, x:x+size], cv2.CV_32F).var() >= 120:
            return True
    return False


def _clear_empty_slot(img, bar_rows):
    # OCR silence alone is never evidence of an unowned item. Require a
    # sharp AP fraction and visible, textured background all across the
    # adjacent icon/digits. Reject even low-score text in the slot.
    if img is None or not getattr(img, "size", 0):
        return False
    if any((f.get("region") or {}).get("x", 0) >= .25 and str(f.get("text") or "").strip()
           for f in bar_rows):
        return False
    h, w = img.shape[:2]
    bar = img[round(.895*h):round(.97*h), round(.13*w):round(.31*w)]
    if not bar.size:
        return False
    gray = cv2.cvtColor(cv2.resize(bar, (346, 81)), cv2.COLOR_BGR2GRAY)
    ap = gray[21:71, 10:205]
    if np.ptp(ap) < 120 or cv2.Laplacian(ap, cv2.CV_32F).var() < 120:
        return False
    slot = gray[32:66, 238:328]
    for tile in np.hsplit(slot, 3):
        if not (35 < tile.mean() < 225 and 3 < tile.std() < 22):
            return False
        if np.mean(cv2.Canny(tile, 60, 130) > 0) > .055:
            return False
    return True


def read_cn_terminal_hud(
    img: Any,
    ocr_region_fn: Callable[..., dict[str, Any]],
    find_element_fn: Optional[Callable[[Any, str, str], dict[str, Any]]] = None,
) -> dict[str, Any]:
    """Read live AP, Storm Pods, and Master Level from a CN Terminal frame.

    Returns ``onTerminal: False`` with ``None`` counts whenever Terminal anchors
    cannot be verified, preventing the scheduler from acting on stale or non-Terminal UI.
    """
    menu_found = False
    title_found = False
    menu_score = 0.0
    if find_element_fn is not None:
        menu_res = find_element_fn(img, "Enhancement", "terminalMenu") or {}
        title_res = find_element_fn(img, "Enhancement", "terminalTitle") or {}
        menu_found = bool(menu_res.get("found"))
        menu_score = float(menu_res.get("score") or 0.0)
        title_found = bool(title_res.get("found"))

    bar = ocr_region_fn(img, HUD_BAR_REGION, scale=2.5)
    bar_frags = _confident_fragments(bar)
    bar_text = " ".join(str(f.get("text") or "") for f in bar_frags)
    ap_has_label = ("行动力" in bar_text) or ("AP" in bar_text.upper())
    ap_parsed = _parse_ap_from_fragments(bar_frags)

    level_frags = _confident_fragments(ocr_region_fn(img, LEVEL_REGION, scale=1.5))
    level_text = " ".join(str(f.get("text") or "") for f in level_frags)
    level_has_label = ("等级" in level_text) or ("LV" in level_text.upper())
    level_parsed = _parse_level_fraction(level_frags)

    on_terminal = bool(
        (menu_found and (title_found or ap_has_label or level_has_label))
        or (ap_has_label and level_has_label and ap_parsed is not None)
    )
    if not on_terminal:
        seen = "、".join(t for t in (bar_text, level_text) if t)[:40]
        return {
            "onTerminal": False,
            "apCurrent": None,
            "apMax": None,
            "stormPods": None,
            "stormPodsSlotState": "unknown",
            "stormPodsMax": None,
            "masterLevel": None,
            "masterLevelCap": None,
            "evidence": "当前画面未确认处于国服终端主界面"
                        f"（菜单按钮相似度 {menu_score:.2f}，读到「{seen or '无文字'}」）",
        }

    storm_parsed = _parse_storm_from_fragments(bar_frags)
    slot_state = "present"
    if storm_parsed is None:
        # At scale=2.5, RapidOCR's angle classifier can flip short "7/9" text
        # 180 degrees into "61L". One bounded scale=2.0 re-read recovers clean
        # upright orientation on the verified Terminal frame.
        retry = ocr_region_fn(img, HUD_BAR_REGION, scale=2.0)
        bar_frags_s2 = _confident_fragments(retry)
        storm_parsed = _parse_storm_from_fragments(bar_frags_s2)

        if storm_parsed is None and not _storm_icon_visible(img):
            bar_rows = (bar.get("fragments") or []) + (retry.get("fragments") or [])
            empty = (ap_has_label and ap_parsed is not None
                     and not bar.get("error") and not retry.get("error")
                     and _parse_ap_from_fragments(bar_frags_s2) == ap_parsed
                     and _clear_empty_slot(img, bar_rows))
            slot_state = "absent" if empty else "unknown"
    parts = []
    if ap_parsed is not None:
        parts.append(f"AP {ap_parsed[0]}/{ap_parsed[1]}")
    if storm_parsed is not None:
        parts.append(f"风暴罐 {storm_parsed[0]}/{storm_parsed[1]}")
    if level_parsed is not None:
        parts.append(f"等级 {level_parsed[0]}/{level_parsed[1]}")

    evidence = "终端 HUD：" + " · ".join(parts) if parts else "已确认终端界面，但未读清体力数字"

    return {
        "onTerminal": True,
        "apCurrent": ap_parsed[0] if ap_parsed else None,
        "apMax": ap_parsed[1] if ap_parsed else None,
        "stormPodsSlotState": slot_state,
        "stormPods": storm_parsed[0] if storm_parsed else None,
        "stormPodsMax": storm_parsed[1] if storm_parsed else None,
        "masterLevel": level_parsed[0] if level_parsed else None,
        "masterLevelCap": level_parsed[1] if level_parsed else None,
        "evidence": evidence,
    }


_TERMINAL_BADGE_REF_W = 1920
_TERMINAL_BADGE_REF_H = 1080


def find_cn_terminal_banner_badges(image: np.ndarray) -> dict[str, Any]:
    """Locate circular orange unread-quest badges on CN Terminal chapter banners.

    Every chapter banner with at least one uncleared Main/Free/Sub quest renders
    a vivid orange circle with a white border and white count digit(s) centered
    at ``x ~= 0.942`` along the right-edge column. A cleared chapter shows
    ``-完成-`` with zero orange pixels in this column.

    Fail-safe bias: any unexplained orange cluster (>= 450 px at 1080p) inside
    the tight core column ``x in [0.926, 0.960]`` is also emitted with
    ``suspect=True`` so unusual animations or clipped badges never trigger a
    false chapter skip.
    """
    if image is None or getattr(image, "size", 0) == 0:
        return {"badges": []}
    resized = cv2.resize(
        image,
        (_TERMINAL_BADGE_REF_W, _TERMINAL_BADGE_REF_H),
        interpolation=cv2.INTER_AREA,
    )
    hsv = cv2.cvtColor(resized, cv2.COLOR_BGR2HSV)
    x0 = int(0.920 * _TERMINAL_BADGE_REF_W)
    x1 = int(0.966 * _TERMINAL_BADGE_REF_W)
    y0 = int(0.115 * _TERMINAL_BADGE_REF_H)
    y1 = int(0.865 * _TERMINAL_BADGE_REF_H)
    strip = hsv[y0:y1, x0:x1]
    orange_mask = (
        (strip[:, :, 0] >= 7)
        & (strip[:, :, 0] <= 17)
        & (strip[:, :, 1] >= 165)
        & (strip[:, :, 2] >= 185)
    ).astype(np.uint8) * 255
    # A 5x5 close bridges internal white count digits without crossing the 4px
    # white outer ring into adjacent red/orange banner borders (e.g. 主线记录 1.5).
    kernel = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (5, 5))
    closed = cv2.morphologyEx(orange_mask, cv2.MORPH_CLOSE, kernel)
    contours, _ = cv2.findContours(closed, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)

    badges: list[dict[str, Any]] = []
    covered_ys: list[float] = []
    for cnt in contours:
        area = float(cv2.contourArea(cnt))
        if not (1200.0 <= area <= 4500.0):
            continue
        rx, ry, rw, rh = cv2.boundingRect(cnt)
        if not (40 <= rw <= 78 and 40 <= rh <= 78 and 0.78 <= rw / rh <= 1.28):
            continue
        perim = float(cv2.arcLength(cnt, True))
        circ = 4.0 * float(np.pi) * area / (perim * perim) if perim > 0 else 0.0
        if circ < 0.72:
            continue
        inner = strip[ry + 8 : ry + rh - 8, rx + 8 : rx + rw - 8]
        if inner.size == 0:
            continue
        white_inner = float(((inner[:, :, 1] < 55) & (inner[:, :, 2] > 205)).mean())
        if white_inner < 0.025:
            continue
        cx = (x0 + rx + rw / 2.0) / _TERMINAL_BADGE_REF_W
        cy = (y0 + ry + rh / 2.0) / _TERMINAL_BADGE_REF_H
        covered_ys.append(cy)
        badges.append(
            {
                "x": round(cx, 4),
                "y": round(cy, 4),
                "w": round(rw / _TERMINAL_BADGE_REF_W, 4),
                "h": round(rh / _TERMINAL_BADGE_REF_H, 4),
                "circularity": round(circ, 4),
                "suspect": False,
            }
        )

    # Fail-safe pass: catch any partially clipped or non-standard orange cluster
    # inside the core badge column x in [0.926, 0.960] that wasn't already covered.
    core_left = int(0.926 * _TERMINAL_BADGE_REF_W) - x0
    core_right = int(0.960 * _TERMINAL_BADGE_REF_W) - x0
    core_mask = orange_mask[:, core_left:core_right]
    num_labels, _, stats, centroids = cv2.connectedComponentsWithStats(core_mask)
    for idx in range(1, num_labels):
        px_area = int(stats[idx, cv2.CC_STAT_AREA])
        if px_area < 450:
            continue
        rx = int(stats[idx, cv2.CC_STAT_LEFT])
        ry = int(stats[idx, cv2.CC_STAT_TOP])
        rw = int(stats[idx, cv2.CC_STAT_WIDTH])
        rh = int(stats[idx, cv2.CC_STAT_HEIGHT])
        # Ignore thin vertical banner border slivers (e.g. 主线记录 1.5 red edge).
        if rw < 22 or rh > 95:
            continue
        cx = (x0 + core_left + float(centroids[idx][0])) / _TERMINAL_BADGE_REF_W
        cy = (y0 + float(centroids[idx][1])) / _TERMINAL_BADGE_REF_H
        if any(abs(cy - seen) <= 0.045 for seen in covered_ys):
            continue
        covered_ys.append(cy)
        badges.append(
            {
                "x": round(cx, 4),
                "y": round(cy, 4),
                "w": round(rw / _TERMINAL_BADGE_REF_W, 4),
                "h": round(rh / _TERMINAL_BADGE_REF_H, 4),
                "circularity": 0.0,
                "suspect": True,
            }
        )

    badges.sort(key=lambda b: b["y"])
    return {"badges": badges}
