"""Screen detection and named element probes."""

from mash_cv.recognition_diagnostics import begin_candidate
from typing import Optional
import cv2
import numpy as np
import re
from mash_cv import runtime as _runtime
from mash_cv import template_matching as _template_matching
from mash_cv.battle_layout import (
    ORDER_CHANGE_SELECTION_GLOW_LUMA,
    ORDER_CHANGE_SELECTION_POINT_Y,
    ORDER_CHANGE_SELECTION_SAMPLE_H,
    ORDER_CHANGE_SELECTION_SAMPLE_W,
)


# ---------------------------------------------------------------------------
# Template matching
# ---------------------------------------------------------------------------

AP_RECOVERY_ENABLED_ROW_X = 0.35
AP_RECOVERY_ENABLED_ROW_W = 0.40
AP_RECOVERY_ENABLED_ROW_HALF_H = 0.055
AP_RECOVERY_DISABLED_DARK_LUMA = 95
AP_RECOVERY_DISABLED_DARK_FRACTION = 0.55


def _ap_recovery_row_enabled(img: np.ndarray, match: dict) -> dict:
    """Classify whether the AP recovery row around a matched icon is enabled.

    Depleted rows keep the item icon on screen, but the game covers the whole
    row with a stable dark overlay. Looking at the text/description band avoids
    false positives from the icon artwork itself and works for both CN/JP text.
    """
    region = match.get("region") or {}
    h, w = img.shape[:2]
    cy = float(region.get("y", match.get("y", 0.0))) + float(region.get("h", 0.0)) / 2.0
    x1 = max(0, int(round(AP_RECOVERY_ENABLED_ROW_X * w)))
    x2 = min(w, int(round((AP_RECOVERY_ENABLED_ROW_X + AP_RECOVERY_ENABLED_ROW_W) * w)))
    y1 = max(0, int(round((cy - AP_RECOVERY_ENABLED_ROW_HALF_H) * h)))
    y2 = min(h, int(round((cy + AP_RECOVERY_ENABLED_ROW_HALF_H) * h)))
    roi = img[y1:y2, x1:x2]
    if roi.size == 0:
        return {"enabled": False, "darkFraction": 1.0, "meanLuma": 0.0}

    gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    dark_fraction = float(np.mean(gray < AP_RECOVERY_DISABLED_DARK_LUMA))
    mean_luma = float(np.mean(gray))
    return {
        "enabled": dark_fraction < AP_RECOVERY_DISABLED_DARK_FRACTION,
        "darkFraction": dark_fraction,
        "meanLuma": mean_luma,
        "region": {
            "x": x1 / w,
            "y": y1 / h,
            "w": (x2 - x1) / w,
            "h": (y2 - y1) / h,
        },
    }


def _read_region_luma(img: np.ndarray, region: dict) -> dict:
    h, w = img.shape[:2]
    rx = max(0, int(round(float(region.get("x", 0.0)) * w)))
    ry = max(0, int(round(float(region.get("y", 0.0)) * h)))
    rw = max(1, min(int(round(float(region.get("w", 0.0)) * w)), w - rx))
    rh = max(1, min(int(round(float(region.get("h", 0.0)) * h)), h - ry))
    roi = img[ry : ry + rh, rx : rx + rw]
    if roi.size == 0:
        return {
            "ok": False,
            "error": "empty_region",
            "meanLuma": 0.0,
            "meanSaturation": 0.0,
            "meanValue": 0.0,
        }

    gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    hsv = cv2.cvtColor(roi, cv2.COLOR_BGR2HSV)
    return {
        "ok": True,
        "meanLuma": float(np.mean(gray)),
        "meanSaturation": float(np.mean(hsv[:, :, 1])),
        "meanValue": float(np.mean(hsv[:, :, 2])),
        "region": {
            "x": rx / w,
            "y": ry / h,
            "w": rw / w,
            "h": rh / h,
        },
    }


SKILL_ICON_HALF_WIDTH = 33
SKILL_ICON_EDGE_SEARCH = 5
SKILL_ICON_EDGE_STEP = 20


def _read_skill_icon_edges(img: np.ndarray, points: list[dict]) -> dict:
    """How complete the icon frame around each servant skill slot is, 0 to 1.

    An icon, cooling down or not, has a straight edge along both sides. A skill
    the servant has not unlocked shows no icon at all, only the portrait behind.
    """
    view = cv2.resize(img, (1280, 720), interpolation=cv2.INTER_AREA)
    gray = cv2.cvtColor(view, cv2.COLOR_BGR2GRAY).astype(np.int16)
    step = gray[:, 2:] - gray[:, :-2]

    def side(column: int, row: int) -> float:
        first = max(0, column - SKILL_ICON_EDGE_SEARCH - 1)
        band = step[max(0, row - 27) : row + 9, first : column + SKILL_ICON_EDGE_SEARCH]
        if band.size == 0:
            return 0.0
        return float(
            max(
                (band >= SKILL_ICON_EDGE_STEP).mean(axis=0).max(),
                (band <= -SKILL_ICON_EDGE_STEP).mean(axis=0).max(),
            )
        )

    edges = []
    for point in points:
        x, y = round(float(point["x"]) * 1280), round(float(point["y"]) * 720)
        edges.append(min(side(x - SKILL_ICON_HALF_WIDTH, y), side(x + SKILL_ICON_HALF_WIDTH, y)))
    return {"ok": True, "edges": edges}


def _probe_order_change_selection(
    img: np.ndarray,
    slot_x: float,
    slot_y: float = ORDER_CHANGE_SELECTION_POINT_Y,
    server: str | None = None,
) -> dict:
    """Check the exact server-independent SELECT marker center."""
    sample = _read_region_luma(
        img,
        {
            "x": float(slot_x) - ORDER_CHANGE_SELECTION_SAMPLE_W / 2,
            "y": float(slot_y) - ORDER_CHANGE_SELECTION_SAMPLE_H / 2,
            "w": ORDER_CHANGE_SELECTION_SAMPLE_W,
            "h": ORDER_CHANGE_SELECTION_SAMPLE_H,
        },
    )
    if not sample.get("ok"):
        return {
            "ok": False,
            "selected": False,
            "brightCount": 0,
            "sampleLumas": [],
            "error": sample.get("error", "empty_region"),
        }
    samples = [float(sample["meanLuma"])]

    bright_count = sum(
        luma >= ORDER_CHANGE_SELECTION_GLOW_LUMA for luma in samples
    )
    selected = bright_count >= 1
    return {
        "ok": True,
        "selected": selected,
        "brightCount": bright_count,
        "sampleLumas": samples,
    }


def _probe_skill_use_dialog(
    img: np.ndarray,
    template_key: str,
    dialog_region: dict,
    dialog_threshold: float,
    confirm_region: dict,
) -> dict:
    tmpl = _runtime._get_template(template_key)

    match = _template_matching._match_template_region(
        img,
        tmpl,
        dialog_region,
        dialog_threshold,
        template_key,
    )
    if not match.get("found"):
        return {
            "found": False,
            "score": float(match.get("score", 0.0)),
            "meanLuma": 0.0,
            "region": match.get("region"),
        }

    luma = _read_region_luma(img, confirm_region)
    return {
        "found": True,
        "score": float(match.get("score", 0.0)),
        "meanLuma": float(luma.get("meanLuma", 0.0)),
        "region": match.get("region"),
        "lumaRegion": luma.get("region"),
    }


def _find_element(
    img: np.ndarray,
    template_key: str,
    region: dict,
    threshold: float,
    require_ap_recovery_enabled: bool = False,
    template_reference_width: Optional[float] = None,
) -> dict:
    tmpl = _runtime._get_template(template_key)
    result = _template_matching._match_template_region(
        img,
        tmpl,
        region,
        threshold,
        template_key,
        template_reference_width,
    )
    if result.get("found") and require_ap_recovery_enabled:
        enabled = _ap_recovery_row_enabled(img, result)
        result["apRecoveryRow"] = enabled
        if not enabled["enabled"]:
            result["found"] = False
    return result


def _find_all_template_matches(
    img: np.ndarray,
    template_key: str,
    region: dict,
    threshold: float,
    width_scales: tuple[float, ...] = (1.0,),
    template_reference_width: Optional[float] = None,
) -> list[dict]:
    """Return vertically distinct matches for one static UI label."""
    tmpl = _runtime._get_template(template_key)
    tmpl = _template_matching._scale_static_template_for_image(tmpl, img, template_key, template_reference_width)
    h, w = img.shape[:2]
    rx = max(0, int(round(float(region["x"]) * w)))
    ry = max(0, int(round(float(region["y"]) * h)))
    rw = max(1, min(int(round(float(region["w"]) * w)), w - rx))
    rh = max(1, min(int(round(float(region["h"]) * h)), h - ry))
    crop = img[ry : ry + rh, rx : rx + rw]
    if crop.size == 0:
        return []
    gray = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY) if crop.ndim == 3 else crop
    matches: list[dict] = []
    for scale in width_scales:
        th, base_w = tmpl.shape[:2]
        tw = max(1, round(base_w * scale))
        if tw > gray.shape[1] or th > gray.shape[0]:
            continue
        scaled = tmpl if tw == base_w else cv2.resize(
            tmpl, (tw, th),
            interpolation=cv2.INTER_AREA if scale < 1.0 else cv2.INTER_CUBIC,
        )
        result = cv2.matchTemplate(gray, scaled, cv2.TM_CCOEFF_NORMED)
        while True:
            _, max_val, _, max_loc = cv2.minMaxLoc(result)
            score = float(max_val)
            if score < threshold:
                break
            x, y = max_loc
            matches.append({
                "x": (rx + x) / w, "y": (ry + y) / h,
                "w": tw / w, "h": th / h, "score": score,
            })
            x0 = max(0, x - tw // 2)
            y0 = max(0, y - th)
            x1 = min(result.shape[1], x + tw // 2)
            y1 = min(result.shape[0], y + th)
            result[y0:y1, x0:x1] = -1.0
    if len(width_scales) == 1:
        return sorted(matches, key=lambda match: (match["y"], match["x"]))
    # Different title widths can match the same row. Keep its strongest match.
    distinct: list[dict] = []
    for match in sorted(matches, key=lambda match: match["score"], reverse=True):
        if not any(abs(match["y"] - other["y"]) < match["h"] for other in distinct):
            distinct.append(match)
    return sorted(distinct, key=lambda match: (match["y"], match["x"]))


def _named_targets(screen: dict) -> list[tuple[str, dict]]:
    targets: list[tuple[str, dict]] = []
    detect = screen.get("detect")
    if isinstance(detect, dict):
        targets.append(("detect", detect))
        template = detect.get("template")
        if template:
            targets.append((str(template), detect))
    for element_name, element in screen.get("elements", {}).items():
        if isinstance(element, dict):
            targets.append((str(element_name), element))

    for variant_name, variant in screen.get("variants", {}).items():
        if not isinstance(variant, dict):
            continue
        prefix = f"variants.{variant_name}"
        variant_detect = variant.get("detect")
        if isinstance(variant_detect, dict):
            targets.append((f"{prefix}.detect", variant_detect))
            template = variant_detect.get("template")
            if template:
                targets.append((str(template), variant_detect))
                targets.append((f"{prefix}.{template}", variant_detect))
        for element_name, element in variant.get("elements", {}).items():
            if isinstance(element, dict):
                targets.append((str(element_name), element))
                targets.append((f"{prefix}.{element_name}", element))
                targets.append((f"{prefix}.elements.{element_name}", element))
    return targets


def _find_named_target(screen: dict, element_name: str) -> dict | None:
    matches = [target for name, target in _named_targets(screen) if name == element_name]
    if matches:
        return matches[0]
    return None


def _find_element_by_name(
    img: np.ndarray,
    screen_name: str,
    element_name: str,
) -> dict:
    screen = _runtime.config.get("screens", {}).get(screen_name)
    if not screen:
        return {"found": False, "error": f"unknown screen: {screen_name}"}
    element = _find_named_target(screen, element_name)
    if not element:
        return {
            "found": False,
            "error": f"unknown element: {screen_name}.{element_name}",
        }
    if pattern := element.get("textPattern"):
        fragments = _runtime._ocr_region(img, element["region"]).get("fragments", [])
        for fragment in fragments:
            content = re.sub(r"\s+", "", fragment["text"])
            score = fragment["ocrConfidence"]
            if score >= 0.8 and re.fullmatch(pattern, content):
                box = fragment["region"]
                return {
                    "found": True,
                    "score": score,
                    "x": box["x"] + box["w"] / 2,
                    "y": box["y"] + box["h"] / 2,
                    "region": box,
                }
        return {"found": False}
    if element.get("templateOptions"):
        return _match_template_options(img, element, 0.8)
    return _match_element_template(img, element)


def _match_template_options(img: np.ndarray, rule: dict, threshold: float) -> dict:
    # Match in declared order. In particular the single speed arrow can
    # occur inside the double arrow. Each option owns its reference width.
    defaults = {"threshold": threshold, **rule}
    for option in rule["templateOptions"]:
        if not isinstance(option, dict) or not option.get("template"):
            continue
        result = _match_element_template(img, {**defaults, **option})
        if result.get("found"):
            return result
    return {"found": False}


def _match_element_template(img: np.ndarray, element: dict) -> dict:
    template_key = element.get("template")
    if not template_key:
        return {"found": False, "error": "element missing 'template'"}
    if element.get("masked"):
        tmpl = _runtime._get_template(template_key)
        return _template_matching._score_template_region(
            img,
            tmpl,
            element.get("region", _runtime.DEFAULT_REGION),
            float(element.get("threshold", 0.8)),
            template_key,
            template_scale=float(element.get("templateScale", 1.0)),
            template_reference_width=element.get("templateReferenceWidth"),
        )
    result = _find_element(
        img,
        template_key,
        element.get("region", _runtime.DEFAULT_REGION),
        float(element.get("threshold", 0.8)),
        template_reference_width=element.get("templateReferenceWidth"),
    )
    # Normalized correlation also matches a button darkened behind a dialog.
    if result.get("found") and (minimum := element.get("minimumLumaRatio")):
        crop = _template_matching._crop_template(img, result["region"])
        gray = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY) if crop.ndim == 3 else crop
        result["found"] = bool(gray.mean() >= minimum * _runtime._get_template(template_key).mean())
    return result


# ---------------------------------------------------------------------------
# Screen detection (template-based, driven by config)
# ---------------------------------------------------------------------------


def _cn_apple_slider(img: np.ndarray) -> Optional[dict]:
    """Identify the foreground quantity dialog over the still-visible battle HUD."""
    h, w = img.shape[:2]
    if img.ndim != 3 or img.shape[2] != 3 or w < 192 or h < 108:
        return None

    # Sample the interiors of the red minus and blue plus triangles above
    # their white glyphs. Coordinates are relative to the CN 1920x1080 card.
    def control(x: int):
        patch = img[round(420*h/1080):round(435*h/1080),
                    round(x*w/1920):round((x+22)*w/1920)]
        return cv2.mean(patch)[:3]

    b, g, r = control(551)
    if r < 150 or r - max(b, g) < 75:
        return None
    b, g, r = control(1341)
    if b < 95 or b - r < 75 or b - g < 20:
        return None

    # Both fixed and slider dialogs use button_dialog. Require the lower
    # button centre and exactly one matching foreground item as well.
    button = _find_element(img, "shared/button_dialog",
                           dict(x=0.675, y=0.763, w=0.079, h=0.092), 0.90)
    if not button["found"] or not 0.798 <= button["y"] <= 0.819:
        return None
    icons = []
    for key in ("items/item_apple_silver", "items/item_apple_bronzed_cobalt",
                "items/item_apple_bronze"):
        item = _find_element(img, "shared/" + key,
                             dict(x=0.24, y=0.15, w=0.105, h=0.17), 0.90)
        if item["found"]:
            icons.append((key, item["score"]))
    if len(icons) != 1:
        return None
    key, score = icons[0]
    return {"screen": "APRecovery", "score": min(score, button["score"]),
            "apSliderTemplate": key}


def _detect_screen(
    img: np.ndarray,
    screen_names: Optional[list[str]] = None,
) -> dict:
    best_name = "Unknown"
    best_score = 0.0
    best_priority = 0
    for screen_name, spec in _runtime.config.get("screens", {}).items():
        if screen_names is not None and screen_name not in screen_names:
            continue
        det = spec.get("detect")
        if not det:
            continue
        begin_candidate(screen_name, det)
        threshold = float(det.get("threshold", 0.85))
        region = det.get("region", _runtime.DEFAULT_REGION)
        template_options = det.get("templateOptions")
        required_templates = det.get("requiredTemplates")
        if isinstance(template_options, list) and template_options:
            result = _match_template_options(img, det, threshold)
            screen_score = float(result.get("score", 0.0))
        elif isinstance(required_templates, list) and required_templates:
            required_scores: list[float] = []
            for required in required_templates:
                if not isinstance(required, dict):
                    required_scores = []
                    break
                if required.get("templateOptions"):
                    result = _match_template_options(img, required, threshold)
                else:
                    result = _match_element_template(img, {"threshold": threshold, **required})
                if not result.get("found"):
                    required_scores = []
                    break
                required_scores.append(float(result.get("score", 0.0)))
            screen_score = min(required_scores) if required_scores else 0.0
        # Accept either a single ``template`` string or a ``templates``
        # list. The list form lets one screen carry multiple variant
        # templates (e.g. CN's friend-request prompt has both a light and
        # a dark background skin) — we run all variants and keep the
        # highest score, treating them as alternatives. Falls back to the
        # legacy single-template form if neither is present.
        else:
            keys: list[str] = []
            if isinstance(det.get("templates"), list):
                keys = [str(k) for k in det["templates"] if k]
            elif det.get("template"):
                keys = [str(det["template"])]
            screen_score = 0.0
            for key in keys:
                tmpl = _runtime._get_template(key)
                result = _template_matching._match_template_region(
                    img,
                    tmpl,
                    region,
                    threshold,
                    key,
                    det.get("templateReferenceWidth"),
                )
                if result.get("found"):
                    score = float(result.get("score", 0.0))
                    if score > screen_score:
                        screen_score = score
        priority = int(det.get("priority", 0))
        if screen_score > 0.0 and (
            priority > best_priority
            or (priority == best_priority and screen_score > best_score)
        ):
            best_score = screen_score
            best_name = screen_name
            best_priority = priority
    # The slider can hide the AP title while leaving any underlying page
    # visible. Keep the caller's detection scope and require all slider probes.
    if (_runtime._current_server == "CN"
            and "APRecovery" in _runtime.config.get("screens", {})
            and (screen_names is None or "APRecovery" in screen_names)):
        slider = _cn_apple_slider(img)
        if slider is not None:
            return slider
    return {"screen": best_name, "score": best_score}
