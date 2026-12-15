"""Read visible CN story / Main Interlude quest rows from the current quest list.

Every row observation is grounded purely in live screen pixels and OCR:
- Progress arrows (1..6) are read by matching arrow.png left-to-right and
  classifying filled (blue) vs unfilled (gray) pixels.
- Free Quests (infinity.png or Free/自由关卡 markers) are flagged so Story Mode
  never taps a Free Quest row by mistake.
- Formation-restricted badges (编制需符合要求) are flagged so linear story runs
  pause cleanly for manual handling.
- AP is parsed strictly (including yellow zero "APO" re-verification on a tight
  digit crop); unreadable or ambiguous AP stays None and is never guessed as 0.
"""
from __future__ import annotations

import re
from functools import lru_cache
from pathlib import Path
from typing import Callable

import cv2
import numpy as np

from .cn_free_quest import _template
from .host.io import read_image
from .ocr_client import ocr_budget_remaining
from .interlude import (
    _FORMATION_RESTRICTION,
    _FORMATION_MATCH_THRESHOLD,
    _region,
    _scroll_edges,
)

_REF_WIDTH = 1920
_REF_HEIGHT = 1080
_ARROW_SCAN_X0 = 1320
_ARROW_SCAN_X1 = 1620
_ARROW_SCAN_Y0 = 180
_ARROW_SCAN_Y1 = 980
_ARROW_DETECT_THRESHOLD = 0.76
_ARROW_STRIDE_PX = 39.3
_MAX_STORY_PHASES = 6
_INFINITY_THRESHOLD = 0.80
_ROW_MIN_TOP = 110
_ROW_MAX_TOP = 815

_TITLE_NOISE = {"推荐", "职阶", "倾向", "新", "上次执行", "自由", "关卡", "FREE", "QUEST", "EVENT", "MAIN"}
_RESTRICTION_MARKERS = ("编制需符合要求", "编成制限", "出击限制", "编队制限", "只能选择")
_SUPPORT_ONLY_MARKERS = ("仅限助战可出击", "仅限支援可出击", "仅限助战")
_LOCKED_MARKERS = ("后开放", "后解锁", "未开放", "以上开放", "条件未达成", "需达成")
_NON_AP_COST_MARKERS = ("风暴罐", "消耗道具", "KP")


def _key(text: str) -> str:
    return re.sub(r"[\s！!。.—\-·:：]", "", text).upper()


def _point_text(fragments: list[dict]) -> str:
    # Preserve grouping commas in a number, ignore punctuation between words.
    text = "".join(_key(str(f.get("text", ""))) for f in fragments)
    return re.sub(r"(?<!\d)[,，]|[,，](?!\d)", "", text)


def _arrow_state(image: np.ndarray, x: int, y: int) -> tuple[bool, bool | None]:
    """Return (matched, filled) for one arrow slot around (x, y) in 1920x1080."""
    template = _template("arrow")
    h, w = template.shape[:2]
    left, top = max(0, x - 7), max(0, y - 7)
    roi = image[top : y + h + 7, left : x + w + 7]
    if roi.shape[0] < h or roi.shape[1] < w:
        return False, None
    gray = cv2.cvtColor(template, cv2.COLOR_BGR2GRAY)
    score = cv2.matchTemplate(
        cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY), gray, cv2.TM_CCOEFF_NORMED
    )
    _, confidence, _, (dx, dy) = cv2.minMaxLoc(score)
    if confidence < _ARROW_DETECT_THRESHOLD:
        return False, None
    sample = roi[dy : dy + h, dx : dx + w].astype(np.int16)
    mask = (gray > 65) & (gray < 170) & (np.ptp(template.astype(np.int16), axis=2) < 28)
    if mask.sum() < 40:
        return True, None
    colors = sample[mask]
    is_blue = (colors[:, 0] - colors[:, 2] > 32) & (colors[:, 1] - colors[:, 2] > 20)
    blue = float(np.mean(is_blue))
    # Unfilled arrows are semi-transparent dark gray over the quest card; colored
    # Event / Main Story cards (e.g. lavender Event Quest cards) impart a subtle
    # tint (~30-45 RGB spread), so classify muted non-blue arrows as unfilled.
    muted_unfilled = float(
        np.mean((~is_blue) & (np.ptp(colors, axis=1) < 60) & (colors.mean(axis=1) < 200))
    )
    if blue > 0.72:
        return True, True
    if muted_unfilled > 0.72:
        return True, False
    return True, None


def _has_infinity(image: np.ndarray, last_arrow_x: int, arrow_y: int) -> bool:
    template = _template("infinity")
    h, w = template.shape[:2]
    left = max(0, last_arrow_x + 28)
    right = min(_REF_WIDTH, last_arrow_x + 155)
    top = max(0, arrow_y - 12)
    bottom = min(_REF_HEIGHT, arrow_y + h + 14)
    roi = image[top:bottom, left:right]
    if roi.shape[0] < h or roi.shape[1] < w:
        return False
    score = cv2.matchTemplate(
        cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY),
        cv2.cvtColor(template, cv2.COLOR_BGR2GRAY),
        cv2.TM_CCOEFF_NORMED,
    ).max()
    return float(score) >= _INFINITY_THRESHOLD


def _discover_arrow_rows(image: np.ndarray) -> list[tuple[int, int]]:
    """Return sorted (base_x, arrow_y) anchors for each visible quest card."""
    arrow = _template("arrow")
    arrow_gray = cv2.cvtColor(arrow, cv2.COLOR_BGR2GRAY)
    roi = cv2.cvtColor(
        image[_ARROW_SCAN_Y0:_ARROW_SCAN_Y1, _ARROW_SCAN_X0:_ARROW_SCAN_X1],
        cv2.COLOR_BGR2GRAY,
    )
    if roi.shape[0] < arrow_gray.shape[0] or roi.shape[1] < arrow_gray.shape[1]:
        return []
    res = cv2.matchTemplate(roi, arrow_gray, cv2.TM_CCOEFF_NORMED)
    ys, xs = np.where(res >= _ARROW_DETECT_THRESHOLD)
    if len(xs) == 0:
        return []
    candidates = sorted(
        zip(res[ys, xs], xs + _ARROW_SCAN_X0, ys + _ARROW_SCAN_Y0), reverse=True
    )
    kept: list[tuple[int, int]] = []
    for _, x, y in candidates:
        if all(abs(int(x) - kx) > 18 or abs(int(y) - ky) > 18 for kx, ky in kept):
            kept.append((int(x), int(y)))
    kept.sort(key=lambda pt: pt[1])

    clusters: list[list[tuple[int, int]]] = []
    for x, y in kept:
        if clusters and abs(y - clusters[-1][0][1]) <= 18:
            clusters[-1].append((x, y))
        else:
            clusters.append([(x, y)])

    rows: list[tuple[int, int]] = []
    for cluster in clusters:
        arrow_y = round(sum(y for _, y in cluster) / len(cluster))
        base_x = min(x for x, _ in cluster)
        if not 1330 <= base_x <= 1410:
            continue
        row_top = arrow_y - 120
        if not _ROW_MIN_TOP <= row_top <= _ROW_MAX_TOP:
            continue
        rows.append((base_x, arrow_y))
    return rows


def _read_progress_strip(
    image: np.ndarray, base_x: int, arrow_y: int
) -> tuple[int | None, int | None, bool]:
    states: list[bool | None] = []
    last_x = base_x
    for idx in range(_MAX_STORY_PHASES):
        x = round(base_x + idx * _ARROW_STRIDE_PX)
        matched, filled = _arrow_state(image, x, arrow_y)
        if not matched:
            break
        states.append(filled)
        last_x = x
    has_inf = _has_infinity(image, last_x, arrow_y)
    if not states or None in states:
        return None, None, has_inf
    bool_states = [bool(s) for s in states]
    if any(not bool_states[i] and bool_states[i + 1] for i in range(len(bool_states) - 1)):
        return None, None, has_inf
    return sum(bool_states), len(bool_states), has_inf


def _recognize_ap_digit_from_mask(
    crop: np.ndarray,
    ys: np.ndarray,
    xs: np.ndarray,
    text_recognizer: Callable[[list[np.ndarray]], tuple],
    low_conf_out: set[int] | None = None,
) -> int | None:
    if len(xs) < 20:
        return None
    bw = int(xs.max() - xs.min() + 1)
    bh = int(ys.max() - ys.min() + 1)
    if not (10 <= bw <= 90 and 18 <= bh <= 65):
        return None
    pad = 6
    dx0 = max(0, int(xs.min()) - pad)
    dx1 = min(crop.shape[1], int(xs.max()) + pad + 1)
    dy0 = max(0, int(ys.min()) - pad)
    dy1 = min(crop.shape[0], int(ys.max()) + pad + 1)
    digit_crop = crop[dy0:dy1, dx0:dx1]
    if digit_crop.size == 0:
        return None
    try:
        res = text_recognizer([digit_crop])
    except Exception:
        return None
    items = res[0] if isinstance(res, tuple) and res else res
    if not items or len(items) != 1:
        return None
    raw, conf = items[0]
    text = _normalize_ap_token(str(raw).strip())
    if text.isdigit():
        if float(conf) >= 0.95:
            return int(text)
        if low_conf_out is not None:
            low_conf_out.add(int(text))
    return None


def _recognize_ap_digit(
    image: np.ndarray,
    area: dict,
    text_recognizer: Callable[[list[np.ndarray]], tuple] | None,
    low_conf_out: set[int] | None = None,
) -> int | None:
    if text_recognizer is None:
        return None
    h, w = image.shape[:2]
    x1 = max(0, int(round(area["x"] * w)))
    y1 = max(0, int(round(area["y"] * h)))
    x2 = min(w, int(round((area["x"] + area["w"]) * w)))
    y2 = min(h, int(round((area["y"] + area["h"]) * h)))
    crop = image[y1:y2, x1:x2]
    if crop.size == 0:
        return None
    hsv = cv2.cvtColor(crop, cv2.COLOR_BGR2HSV)
    # 1. Discounted AP digits render in vivid yellow over the muted gray AP bar.
    ys, xs = np.where((hsv[:, :, 1] > 75) & (hsv[:, :, 2] > 135))
    val = _recognize_ap_digit_from_mask(crop, ys, xs, text_recognizer, low_conf_out)
    if val is not None:
        return val
    # 2. Naturally 0-AP pure-story quests and non-discounted quests render the
    # AP digit in bright white (V > 205, S < 55) while the gray `AP` label sits
    # dimmer (V ~ 140..175) on the left. Restrict white fallback to digit-sized
    # connected components past the `AP` letters (x >= 0.630) so thin horizontal
    # card borders at the top/bottom of the crop never widen the bounding box.
    min_digit_x = max(0, int(round(0.630 * w)) - x1)
    white_mask = (hsv[:, :, 1] < 55) & (hsv[:, :, 2] > 205)
    if min_digit_x > 0:
        white_mask[:, :min_digit_x] = False
    num_labels, labels, stats, _ = cv2.connectedComponentsWithStats(
        white_mask.astype(np.uint8)
    )
    digit_mask = np.zeros_like(white_mask, dtype=bool)
    for lbl in range(1, num_labels):
        _, _, cw, ch, area = stats[lbl]
        if 6 <= cw <= 45 and 16 <= ch <= 55 and area >= 25:
            digit_mask |= labels == lbl
    wys, wxs = np.where(digit_mask)
    return _recognize_ap_digit_from_mask(crop, wys, wxs, text_recognizer, low_conf_out)


_recognize_yellow_ap_digit = _recognize_ap_digit


_FULLWIDTH_DIGITS = str.maketrans("０１２３４５６７８９", "0123456789")
_AMBIGUOUS_ZERO_GLYPHS = {"O", "Q", "D", "〇"}


def _normalize_ap_token(text: str) -> str:
    return text.translate(_FULLWIDTH_DIGITS).replace(" ", "").upper()


def _parse_ap(
    image: np.ndarray,
    fragments: list[dict],
    raw_fragments: list[dict],
    row_top: int,
    recognize: Callable[[np.ndarray, dict], dict],
    text_recognizer: Callable[[list[np.ndarray]], tuple] | None = None,
    is_free_quest: bool = False,
) -> int | None:
    # A retry skipped for lack of time is unknown evidence, not an empty
    # digit crop that can be corroborated by the discount ribbon.
    budget_exhausted = False

    def check_budget():
        nonlocal budget_exhausted
        remaining = ocr_budget_remaining()
        if budget_exhausted or (remaining is not None and remaining < 4.0):
            budget_exhausted = True
            raise TimeoutError("insufficient OCR command budget for AP verification")

    def retry(img, area):
        check_budget()
        return recognize(img, area)

    def recognize_digit(crops):
        nonlocal budget_exhausted
        check_budget()
        try:
            return text_recognizer(crops)
        except (TimeoutError, RuntimeError) as exc:
            budget_exhausted = isinstance(exc, TimeoutError) or isinstance(exc.__cause__, TimeoutError)
            raise

    try:
        ap, _ = _parse_ap_result(
            image,
            fragments,
            raw_fragments,
            row_top,
            retry,
            recognize_digit if text_recognizer is not None else None,
            is_free_quest=is_free_quest,
        )
        # The direct digit reader catches recognizer errors internally.
        return None if budget_exhausted else ap
    except TimeoutError:
        return None
    except RuntimeError as exc:
        if isinstance(exc.__cause__, TimeoutError):
            return None
        raise


def _parse_ap_result(
    image: np.ndarray,
    fragments: list[dict],
    raw_fragments: list[dict],
    row_top: int,
    recognize: Callable[[np.ndarray, dict], dict],
    text_recognizer: Callable[[list[np.ndarray]], tuple] | None = None,
    is_free_quest: bool = False,
) -> tuple[int | None, bool]:
    ap, conflict, _ = _parse_ap_observation(
        image,
        fragments,
        raw_fragments,
        row_top,
        recognize,
        text_recognizer,
        is_free_quest=is_free_quest,
    )
    return ap, conflict


def _parse_ap_observation(
    image: np.ndarray,
    fragments: list[dict],
    raw_fragments: list[dict],
    row_top: int,
    recognize: Callable[[np.ndarray, dict], dict],
    text_recognizer: Callable[[list[np.ndarray]], tuple] | None = None,
    is_free_quest: bool = False,
) -> tuple[int | None, bool, list[int]]:
    def _in_cost_band(f: dict) -> bool:
        return (
            0.55 <= f["region"]["x"] < 0.73
            and row_top + 95
            <= (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
            <= row_top + 185
        )

    cost_line = [
        f for f in fragments if f.get("ocrConfidence", 0) >= 0.88 and _in_cost_band(f)
    ]
    if any(
        any(m in f["text"] for m in _NON_AP_COST_MARKERS)
        for f in raw_fragments
        if _in_cost_band(f)
    ):
        return None, False, []

    _BARE_AP_TOKENS = ("AP", "AP:", "AP：", "AP.", "消耗AP", "消耗AP:", "消耗AP：")

    # Collect EVERY sub-threshold numeric AP reading across the row cost band
    # BEFORE evaluating any primary or fallback return, including split cases
    # where the `AP` label is high-confidence (>=0.88) and its adjacent digit
    # is below threshold (<0.88, e.g. `AP@0.99` + `40@0.87`).
    low_conf_values: set[int] = set()
    raw_cost_band = [f for f in raw_fragments if _in_cost_band(f)]
    for f in raw_cost_band:
        text = _normalize_ap_token(f["text"])
        if f.get("ocrConfidence", 0) < 0.88:
            direct_low = re.fullmatch(r"(?:消耗)?AP[:：·.]?(\d+)", text)
            if direct_low:
                low_conf_values.add(int(direct_low.group(1)))
                continue
        if text in _BARE_AP_TOKENS:
            for number in raw_cost_band:
                if (
                    number is not f
                    and (
                        f.get("ocrConfidence", 0) < 0.88
                        or number.get("ocrConfidence", 0) < 0.88
                    )
                    and abs(number["region"]["y"] - f["region"]["y"]) < 0.025
                    and number["region"]["x"] >= f["region"]["x"] + f["region"]["w"] * 0.65
                    and number["region"]["x"] <= f["region"]["x"] + f["region"]["w"] + 0.045
                ):
                    raw = _normalize_ap_token(number["text"])
                    if raw.isdigit():
                        low_conf_values.add(int(raw))

    def _accept_value(val: int) -> tuple[int | None, bool, list[int]]:
        if any(lv != val for lv in low_conf_values):
            return None, True, sorted(low_conf_values | {val})
        return val, False, sorted(low_conf_values)

    values: list[int] = []
    ambiguous_apo: list[dict] = []
    bare_ap_frags: list[dict] = []
    for f in cost_line:
        text = _normalize_ap_token(f["text"])
        direct_match = re.fullmatch(r"(?:消耗)?AP[:：·.]?(\d+)", text)
        if direct_match:
            values.append(int(direct_match.group(1)))
            continue
        if (
            text in ("APO", "APQ", "APD", "AP〇", "消耗APO", "消耗AP〇")
            and 0.55 <= f["region"]["x"] < 0.73
        ):
            ambiguous_apo.append(f)
            continue
        if text in _BARE_AP_TOKENS:
            matched_neighbor = False
            for number in cost_line:
                if (
                    abs(number["region"]["y"] - f["region"]["y"]) < 0.025
                    and number["region"]["x"] >= f["region"]["x"] + f["region"]["w"] * 0.65
                    and number["region"]["x"] <= f["region"]["x"] + f["region"]["w"] + 0.045
                ):
                    raw = _normalize_ap_token(number["text"])
                    if raw.isdigit():
                        values.append(int(raw))
                        matched_neighbor = True
                    elif raw in _AMBIGUOUS_ZERO_GLYPHS:
                        ambiguous_apo.append(f)
                        matched_neighbor = True
            if not matched_neighbor:
                bare_ap_frags.append(f)

    unique = sorted(set(values))
    if len(unique) == 1:
        return _accept_value(unique[0])
    if len(unique) > 1:
        return None, True, sorted(low_conf_values | set(unique))

    has_ooku_refund_label = any(
        "失败时无消耗" in re.sub(r"\s+", "", str(f.get("text", "")))
        for f in raw_fragments
        if row_top + 60
        <= (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
        <= row_top + 165
    )

    # Dim gray `AP` labels on dark/busy quest cards occasionally score 0.75..0.87.
    # Never trust those directly as a numeric value, and never trigger on Ooku
    # `失败时无消耗` rows or low-confidence explicit `AP<digits>` fragments.
    if not ambiguous_apo and not bare_ap_frags and not has_ooku_refund_label:
        for f in raw_fragments:
            if not (0.75 <= f.get("ocrConfidence", 0) < 0.88 and _in_cost_band(f)):
                continue
            text = _normalize_ap_token(f["text"])
            if text in ("APO", "APQ", "APD", "AP〇", "消耗APO", "消耗AP〇") or text in _BARE_AP_TOKENS:
                ambiguous_apo.append(f)

    # When whole-row OCR completely missed the gray `AP` box on a busy card
    # (and there is no Ooku lantern `失败时无消耗` marker), run one tight OCR
    # pass on the fixed CN AP pill `[0.595..0.690]`. Require an explicit `AP`
    # glyph inside the pill so non-AP item/lantern rows never match.
    if not ambiguous_apo and not bare_ap_frags and not has_ooku_refund_label:
        pill_area = {
            "x": 0.595,
            "y": max(0.0, (row_top + 110) / _REF_HEIGHT),
            "w": 0.095,
            "h": min(1.0, 72 / _REF_HEIGHT),
        }
        pill_frags = recognize(image, pill_area).get("fragments", [])
        in_pill = [
            pf
            for pf in pill_frags
            if pill_area["x"]
            <= pf["region"]["x"] + pf["region"]["w"] / 2
            <= pill_area["x"] + pill_area["w"]
            and pill_area["y"]
            <= pf["region"]["y"] + pf["region"]["h"] / 2
            <= pill_area["y"] + pill_area["h"]
        ]
        pill_vals: list[int] = []
        pill_ap_hits: list[dict] = []
        for pf in in_pill:
            pt = _normalize_ap_token(pf["text"])
            dm = re.fullmatch(r"(?:消耗)?AP[:：·.]?(\d+)", pt)
            if dm:
                if pf.get("ocrConfidence", 0) >= 0.92:
                    pill_vals.append(int(dm.group(1)))
                else:
                    low_conf_values.add(int(dm.group(1)))
                    if pf.get("ocrConfidence", 0) >= 0.75:
                        pill_ap_hits.append(pf)
            elif pt in _BARE_AP_TOKENS:
                for number in in_pill:
                    if number is pf:
                        continue
                    raw = _normalize_ap_token(number["text"])
                    if raw.isdigit() and number["region"]["x"] >= pf["region"]["x"] + pf["region"]["w"] * 0.5:
                        if pf.get("ocrConfidence", 0) >= 0.88 and number.get("ocrConfidence", 0) >= 0.95:
                            pill_vals.append(int(raw))
                        else:
                            low_conf_values.add(int(raw))
                if pf.get("ocrConfidence", 0) >= 0.75:
                    pill_ap_hits.append(pf)
            elif pf.get("ocrConfidence", 0) >= 0.75 and re.fullmatch(
                r"(?:消耗)?AP[:：·.]?(?:O|Q|D|〇)", pt
            ):
                pill_ap_hits.append(pf)
        unique_pill = sorted(set(pill_vals))
        if len(unique_pill) == 1:
            return _accept_value(unique_pill[0])
        if len(unique_pill) > 1:
            return None, True, sorted(low_conf_values | set(unique_pill))
        if len(pill_ap_hits) == 1:
            ambiguous_apo.append(pill_ap_hits[0])

    # Discounted yellow zero or white pure-story zero is frequently OCR'd as
    # "APO", split into "AP"+"O", or dropped entirely next to bare "AP".
    # Always try the calibrated tight crop first, then shifted wide crop, then
    # direct single-digit recognition (yellow + white, requiring conf >= 0.95).
    # Never guess 0 without an explicit numeric read or same-card `消耗AP(为)0` ribbon.
    retry_candidates = ambiguous_apo if ambiguous_apo else bare_ap_frags
    if len(retry_candidates) == 1:
        ap_frag = retry_candidates[0]
        primary_area = {
            "x": 0.632,
            "y": max(0.0, ap_frag["region"]["y"] - 0.01),
            "w": 0.058,
            "h": min(1.0, ap_frag["region"]["h"] + 0.02),
        }
        x0 = min(0.632, max(0.58, ap_frag["region"]["x"] + ap_frag["region"]["w"] * 0.45))
        x1 = min(0.74, max(0.690, ap_frag["region"]["x"] + ap_frag["region"]["w"] + 0.055))
        wide_area = {
            "x": x0,
            "y": primary_area["y"],
            "w": max(0.058, x1 - x0),
            "h": primary_area["h"],
        }

        def _extract_confident_digits(area: dict) -> tuple[list[int], set[int]]:
            raw_digits = recognize(image, area).get("fragments", [])
            vals: list[int] = []
            low_vals: set[int] = set()
            for d in raw_digits:
                cx = d["region"]["x"] + d["region"]["w"] / 2
                cy = d["region"]["y"] + d["region"]["h"] / 2
                if not (
                    area["x"] <= cx <= area["x"] + area["w"]
                    and area["y"] <= cy <= area["y"] + area["h"]
                ):
                    continue
                raw = _normalize_ap_token(d["text"])
                if raw.isdigit():
                    if d.get("ocrConfidence", 0) >= 0.95:
                        vals.append(int(raw))
                    else:
                        low_vals.add(int(raw))
            return sorted(set(vals)), low_vals

        primary_digits, primary_low_vals = _extract_confident_digits(primary_area)
        low_conf_values.update(primary_low_vals)
        if len(primary_digits) == 1:
            return _accept_value(primary_digits[0])
        if len(primary_digits) > 1:
            return None, True, sorted(low_conf_values | set(primary_digits))

        wide_digits: list[int] = []
        wide_low_vals: set[int] = set()
        wide_differs = (
            abs(wide_area["x"] - primary_area["x"]) > 1e-4
            or abs(wide_area["w"] - primary_area["w"]) > 1e-4
        )
        if wide_differs:
            wide_digits, wide_low_vals = _extract_confident_digits(wide_area)
            low_conf_values.update(wide_low_vals)
            if len(wide_digits) == 1:
                return _accept_value(wide_digits[0])
            if len(wide_digits) > 1:
                return None, True, sorted(low_conf_values | set(wide_digits))

        direct = _recognize_ap_digit(image, primary_area, text_recognizer, low_conf_values)
        if direct is None and wide_differs:
            direct = _recognize_ap_digit(image, wide_area, text_recognizer, low_conf_values)
        if direct is not None:
            return _accept_value(direct)

        if (
            not primary_low_vals
            and not wide_low_vals
            and not any(lv != 0 for lv in low_conf_values)
        ):
            # Same-card discount banner (e.g. `消耗AP0！举办期间11日` or
            # `首次通关前消耗AP为0！举办期间 5日`) corroborates an already-observed
            # `APO` / `AP` cost fragment when digit detection misses or misreads `0`.
            for f in fragments:
                if f.get("ocrConfidence", 0) < 0.92:
                    continue
                cy = (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
                if not (row_top + 150 <= cy <= row_top + 245 and f["region"]["x"] >= 0.62):
                    continue
                if re.search(r"消耗\s*AP\s*(?:为\s*)?0(?![0-9])", _normalize_ap_token(f["text"])):
                    return 0, False, sorted(low_conf_values)

    return None, len(low_conf_values) > 1, sorted(low_conf_values)


def _has_ooku_lantern_cost(image, row_top: int, recognize) -> bool:
    # The lantern icon can be the only indication of the currency. Its quantity
    # is never an AP reading, even if the broad pass also reported AP 0.
    header = recognize(image, {"x": 0.87, "y": 0.0, "w": 0.11, "h": 0.14}).get("fragments", [])
    if "奥林" in _point_text(header) or not any(
        f.get("ocrConfidence", 0) >= .85 and
        (_key(f["text"]) == "奥" or "大奥" in _key(f["text"])) for f in header
    ):
        return False
    tight = recognize(image, {
        "x": .59, "y": (row_top + 75) / _REF_HEIGHT,
        "w": .14, "h": 105 / _REF_HEIGHT,
    }).get("fragments", [])
    if _explicit_item_cost(_point_text(tight)) or _unmarked_item_cost(tight):
        return True
    values = [
        f for f in tight
        if row_top + 110 <= (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
        <= row_top + 178
    ]
    return (
        any(f.get("ocrConfidence", 0) >= .92 and "失败时无消耗" in _key(f["text"]) for f in tight)
        and len(values) == 1 and _key(values[0]["text"]) == "1"
        and values[0].get("ocrConfidence", 0) >= .95
        and .615 <= values[0]["region"]["x"] <= .675
    )


_NO_COST = re.compile(r"(?:失败时)?(?:无|不|没有)消耗")
_REWARD_LABEL = re.compile(r"报酬|奖励|掉落|已获取")
_ROW_LABEL = re.compile(
    r"等级|推荐|剩余|期间|任务进(?:行)?度|仅限|首次通关|限定|自由关卡|减半|只能选择|出击限制"
)


def _explicit_item_cost(text: str) -> bool:
    # A reward can have its own name and multiplier. Only resume looking
    # for a price at an explicit cost label after a reward.
    text = _NO_COST.sub("", _key(text))
    text = re.sub(rf"(?:{_REWARD_LABEL.pattern}).*?(?=消耗|$)", "", text)
    if any(key in text for key in ("御铃行灯", "御鈴行燈", "消耗道具")):
        return True
    if "消耗" in text and any(name in text for name in ("虚数之", "虚数道具", "风暴罐", "KP")):
        return True
    # An icon-only price may leave just the multiplier beside the AP box.
    if re.search(r"(?:消耗|AP为?\d*)[×XＸ]\d+", text):
        return True
    return any(
        not _ROW_LABEL.search(match[1])
        for match in re.finditer(r"([\u4e00-\u9fffA-Z]{2,})[×XＸ]\d+", text)
    )


def _unmarked_item_cost(fragments: list[dict]) -> bool:
    # At 1080p the progress label sits about 44 px above the AP / item row.
    # Bound each line's full height spread so a stray box cannot bridge rows.
    def center_y(f):
        rect = f["region"]
        return (rect["y"] + rect["h"] / 2) * _REF_HEIGHT

    lines: list[list[dict]] = []
    for fragment in sorted(fragments, key=center_y):
        if not lines or center_y(fragment) - center_y(lines[-1][0]) > 27:
            lines.append([])
        lines[-1].append(fragment)
    return any(_unmarked_line_cost(sorted(line, key=lambda f: f["region"]["x"])) for line in lines)


def _unmarked_line_cost(fragments: list[dict]) -> bool:
    # Keep the name and count local. Joining the entire band loses both the
    # boundary after AP 0 and the distinction between prices and reward rows.
    reward = False
    previous_name = None
    for fragment in fragments:
        rect = fragment["region"]
        token = _NO_COST.sub("", _key(fragment["text"])).translate(_FULLWIDTH_DIGITS)
        if "消耗" in token:
            token = token.rsplit("消耗", 1)[-1]
            reward = False
            previous_name = None
        if _REWARD_LABEL.search(token):
            reward = True
        if reward or _ROW_LABEL.search(token):
            previous_name = None
            continue
        token = re.sub(r"^AP为?\d+|AP为?\d+$", "", token)
        if previous_name and re.fullmatch(r"[1-9]\d*", token):
            gap = rect["x"] - (previous_name["x"] + previous_name["w"])
            if gap <= .045:
                return True
        previous_name = None
        match = re.fullmatch(r"([\u4e00-\u9fff]{2,}|KP)([1-9]\d*)?", token)
        if match and match[1] not in ("活动", "剧情", "助战", "进度", "通关", "关卡"):
            if match[2]:
                return True
            previous_name = rect
    return False


def _has_item_cost(image, fragments: list[dict], row_top: int, recognize) -> bool:
    band = [
        f for f in fragments
        if 0.48 <= f["region"]["x"] <= 0.84
        and row_top + 60 <= (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
        <= row_top + 185
    ]
    band.sort(key=lambda f: f["region"]["x"])
    text = _point_text(band)
    if _explicit_item_cost(text) or _unmarked_item_cost(band) or re.fullmatch(r"消耗[1-9]\d*", text):
        return True
    if any("失败时无消耗" in _key(f["text"]) and f.get("ocrConfidence", 0) >= .92
           and .58 <= f["region"]["x"] <= .74 for f in band):
        if _has_ooku_lantern_cost(image, row_top, recognize):
            return True
    return False


def _extract_title(fragments: list[dict], row_top: int) -> str:
    parts = []
    for f in fragments:
        rect = f["region"]
        cy = (rect["y"] + rect["h"] / 2) * _REF_HEIGHT
        if not (row_top + 8 <= cy <= row_top + 70 and 0.59 <= rect["x"] < 0.855):
            continue
        k = _key(f["text"])
        if not k or k in _TITLE_NOISE or k.startswith("等级"):
            continue
        parts.append((rect["x"], f["text"].strip()))
    parts.sort(key=lambda item: item[0])
    return " ".join(text for _, text in parts).strip()


def _detect_free_quest(fragments: list[dict], row_top: int, has_infinity: bool) -> bool:
    if has_infinity:
        return True
    left_free = False
    left_quest = False
    for f in fragments:
        rect = f["region"]
        cy = (rect["y"] + rect["h"] / 2) * _REF_HEIGHT
        if rect["x"] >= 0.78 or cy > row_top + 125:
            continue
        k = _key(f["text"])
        if k in ("FREE", "FREEQUEST", "自由关卡"):
            return True
        if rect["x"] < 0.60 and k == "自由":
            left_free = True
        if rect["x"] < 0.60 and k == "关卡":
            left_quest = True
    return left_free and left_quest


def _green_grid_pluses(img: np.ndarray) -> list[tuple[float, float]]:
    """Return only isolated bright crosses inside the dark green grid, never HUD icons."""
    area = img[175:850, 175:1660]
    hsv = cv2.cvtColor(area, cv2.COLOR_BGR2HSV)
    green = cv2.inRange(hsv, (35, 45, 12), (100, 255, 155))
    if cv2.countNonZero(green) < green.size * .38:
        return []
    edges = cv2.Canny(hsv[:, :, 2], 22, 65)
    for axis in (0, 1):
        # Several long, distinct horizontal and vertical strokes are required.
        lines = np.flatnonzero(np.mean(edges > 0, axis=axis) > .22)
        if len(lines) == 0 or np.count_nonzero(np.diff(lines) > 12) < 2:
            return []
    bright = cv2.inRange(hsv, (0, 0, 198), (179, 255, 255))
    candidates = []
    for x, y, w, h, _ in cv2.connectedComponentsWithStats(bright)[2][1:]:
        if not (16 <= w <= 72 and 16 <= h <= 72 and .80 <= w / h <= 1.25):
            continue
        patch = cv2.resize(bright[y:y+h, x:x+w], (21, 21), interpolation=cv2.INTER_AREA)
        if min(patch[9:12, :].mean(), patch[:, 9:12].mean()) < 200:
            continue
        outer = np.r_[0:6, 15:21]
        if patch[np.ix_(outer, outer)].mean() > 18:
            continue
        cx, cy = x + w // 2, y + h // 2
        if cx < 48 or cy < 48 or green[cy-48:cy+48, cx-48:cx+48].mean() < 120:
            continue
        candidates.append(((175 + cx) / _REF_WIDTH, (175 + cy) / _REF_HEIGHT))
    return candidates


def _map_center(f: dict) -> tuple[float, float]:
    r = f["region"]
    return r["x"] + r["w"] / 2, r["y"] + r["h"] / 2


def _map_cost_or_choice(fragments):
    text = _point_text(fragments)
    danger = (
        r"御[铃鈴]行[灯燈]|虚数之|虚数道具|[×XＸ*]\d|\d+个|苹果|圣晶石|令咒|风暴罐|茶壶|"
        r"恢复|回复|复活|续关|购买|支付|所需道具|持有数|不足|死胡同|死路|机关|分岔|"
        r"选择路线|请选择|二选一|非免费|不免费|AP为?0*[1-9]|[1-9]\d*AP"
    )
    remainder = re.sub(r"失败时无消耗|无消耗|不消耗|消耗AP为?0(?!\d)|消耗0(?!\d)", "", text)
    return re.search(danger, text) or "消耗" in remainder


def _map_action(img, fragments, gate: str, recognize):
    """A price is local to one room/cell or modal. Never borrow it from a quest card."""
    def blocked(reason):
        return {"kind": "blocked", "label": reason}

    def action(kind, label, x, y):
        return {"kind": kind, "label": label, "tap": {"x": x, "y": y},
                "ap": 0, "noItemCost": True}

    def context(parts):
        confident = [f for f in parts if f.get("ocrConfidence", 0) >= .90]
        header = _point_text([f for f in confident if _map_center(f)[1] < .14])
        ooku = ("大奥" in header or "德川回天迷宫" in header) and "奥林" not in header
        confirm = re.search("是否开始探查|是否进行探查|是否进行声呐扫描|确认探查", _point_text(confident))
        return confident, ooku, bool(confirm)

    confident, ooku, confirm = context(fragments)
    if not (ooku or gate or confirm):
        return None
    if not confirm and ooku and ("下一个" in _point_text(fragments) or find_cn_map_next_marker(img)["found"]):
        return None
    danger_message = "地图有道具消耗、机关或不明分支，请手动核对"
    if _map_cost_or_choice(fragments):
        return blocked(danger_message)
    if ocr_budget_remaining() is not None:
        # Every live command has a shared budget, even without a text recognizer.
        fragments = recognize(img, {"x": 0., "y": 0., "w": 1., "h": 1.}, min_score=.30).get("fragments", [])
        confident, safety_ooku, safety_confirm = context(fragments)
        if (ooku, confirm) != (safety_ooku, safety_confirm) or _map_cost_or_choice(fragments):
            return blocked(danger_message)
    text = _point_text(fragments)

    def free_price(local):
        tokens = [_key(f["text"]) for f in local]
        return (any(re.fullmatch(r"(?:消耗)?(?:AP为?0|0AP)", t) for t in tokens)
                and any(t in ("无消耗", "不消耗", "无需道具", "道具消耗0", "免费") for t in tokens))

    if confirm:
        body = [f for f in confident if .2 < _map_center(f)[0] < .8 and .2 < _map_center(f)[1] < .68]
        buttons = [f for f in confident if .5 < _map_center(f)[0] < .82 and .68 < _map_center(f)[1] < .91
                   and _key(f["text"]) in ("确认", "决定", "确定", "是")]
        if free_price(body) and len(buttons) == 1 and re.search("是否开始探查|是否进行探查|是否进行声呐扫描|确认探查", _point_text(body)):
            return action("sonarConfirm", "探查确认", *_map_center(buttons[0]))
        return blocked("声呐确认框未能核实 0 AP 和无道具消耗")

    if ooku:
        # Normal Next navigation still has priority. A room plaque is a
        # navigation target only; its resulting quest is read independently.
        if "下一个" in text:
            return None
        rooms = []
        for f in confident:
            x, y = _map_center(f)
            label = _key(f["text"])
            if not (.10 < x < .87 and .17 < y < .76 and re.search("房间|支线|走廊|之室|之间", label)):
                continue
            nearby = _point_text([r for r in confident if abs(_map_center(r)[0]-x) < .08 and abs(_map_center(r)[1]-y) < .065])
            if re.search("未通关|未完成|NEW", nearby) and re.search(r"AP为?0(?!\d)|(?<!\d)0AP", nearby):
                rooms.append(action("ookuRoom", label, x, y))
        if len(rooms) == 1:
            return rooms[0]
        if rooms:
            return blocked("大奥存在多条支线，请手动选择房间")
        return None

    sonar = any(_map_center(f)[0] < .29 and _map_center(f)[1] < .24
                and _key(f["text"]) in ("声呐扫描", "声纳扫描", "声呐", "声纳") for f in confident)
    if not sonar:
        return None
    cells = []
    for x, y in _green_grid_pluses(img):
        local = [f for f in confident if abs(_map_center(f)[0]-x) <= .055 and abs(_map_center(f)[1]-y) <= .065]
        if free_price(local):
            cells.append(action("sonarCell", "声呐探查格", x, y))
    if len(cells) > 1:
        return blocked("声呐有多个可选探查格，请手动选择方向")
    return cells[0] if cells else None


def read_cn_story_list(
    image: np.ndarray,
    recognize: Callable[[np.ndarray, dict], dict],
    find_element: Callable[[np.ndarray, str, dict, float], dict] | None = None,
    text_recognizer: Callable[[list[np.ndarray]], tuple] | None = None,
) -> dict:
    img = cv2.resize(image, (_REF_WIDTH, _REF_HEIGHT), interpolation=cv2.INTER_AREA)
    anchors = _discover_arrow_rows(img)
    rows: list[dict] = []

    row_only = False
    if not anchors:
        # Grey locked cards may have no visible progress strip. Include the
        # map HUD and the next-card text in one bounded pass.
        all_fragments = recognize(
            img, {"x": 0.0, "y": 0.0, "w": 1.0, "h": 0.90}
        ).get("fragments", [])
    else:
        all_fragments = recognize(
            img, {"x": 0.47, "y": 0.0, "w": 0.53, "h": 1.0}
        ).get("fragments", [])
        # Standalone callers may supply a row-only recognizer. The live
        # command always has a shared budget and never re-scans empty pages.
        row_only = not all_fragments and ocr_budget_remaining() is None
        if row_only:
            all_fragments = []
            for _, arrow_y in anchors:
                top = arrow_y - 120
                all_fragments.extend(recognize(img, {
                    "x": 0.485, "y": top / _REF_HEIGHT, "w": 0.48,
                    "h": min(245, _REF_HEIGHT - top) / _REF_HEIGHT,
                }).get("fragments", []))
            all_fragments.extend(recognize(
                img, {"x": 0.47, "y": 0.0, "w": 0.53, "h": 0.12}
            ).get("fragments", []))

    gate_text = _point_text(all_fragments)
    for base_x, arrow_y in anchors:
        row_top = arrow_y - 120
        progress, total, has_infinity = _read_progress_strip(img, base_x, arrow_y)
        raw_fragments = [
            f for f in all_fragments
            if row_top <= (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
            <= row_top + 245
        ]
        confident = [f for f in raw_fragments if f.get("ocrConfidence", 0) >= 0.88]

        title = _extract_title(confident, row_top)
        is_free_quest = _detect_free_quest(confident, row_top, has_infinity)
        ocr_restricted = any(
            any(marker in _key(f["text"]) for marker in _RESTRICTION_MARKERS)
            for f in confident
        )
        template_restricted = bool(
            find_element is not None
            and find_element(
                img,
                "interlude/formation-restricted",
                _region(_FORMATION_RESTRICTION, row_top),
                _FORMATION_MATCH_THRESHOLD,
            ).get("found", False)
        )
        restricted = ocr_restricted or template_restricted
        pre_battle_formation = any("战斗前编队" in _key(f["text"]) for f in confident)
        support_only = any(
            any(marker in _key(f["text"]) for marker in _SUPPORT_ONLY_MARKERS)
            for f in confident
        )
        row_text = _point_text(raw_fragments)
        point_locked = "虚数探查点数达" in row_text
        if point_locked and "虚数探查点数达" not in gate_text:
            # OCR can interleave an unrelated header between two row fragments.
            gate_text = row_text
        locked = point_locked or any(
            any(marker in _key(f["text"]) for marker in _LOCKED_MARKERS)
            for f in confident
        )

        pending_reward = any(
            _key(f["text"]) == "首次报酬" and f["region"]["x"] > 0.83 for f in confident
        )
        acquired = any(
            _key(f["text"]) == "已获取" and f["region"]["x"] > 0.83 for f in confident
        )
        completed_ribbon = any(
            _key(f["text"]) in ("CLEAR", "完成")
            and 0.485 <= f["region"]["x"] < 0.61
            and row_top + 170
            <= (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
            <= row_top + 245
            for f in confident
        )
        all_filled = progress is not None and total is not None and total > 0 and progress >= total

        cleared: bool | None
        if pending_reward and (acquired or completed_ribbon):
            cleared = None
        elif acquired or completed_ribbon or all_filled:
            cleared = True
        elif progress is not None and total is not None and progress < total:
            cleared = False
        else:
            cleared = None

        # A title alone is not cost evidence. Do not run a detector again
        # on each row whose cost box was absent from the full-page result.
        has_cost_hint = any(
            row_top + 60 <= (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
            <= row_top + 185
            and ("AP" in _normalize_ap_token(f["text"]) or "失败时无消耗" in _key(f["text"]))
            for f in raw_fragments
        )
        ap = None
        if has_cost_hint or (row_only and raw_fragments):
            ap = _parse_ap(
                img,
                confident,
                raw_fragments,
                row_top,
                recognize,
                text_recognizer,
                is_free_quest=is_free_quest,
            )

        item_cost = _has_item_cost(img, raw_fragments, row_top, recognize)
        evidence_parts: list[str] = []
        if is_free_quest:
            evidence_parts.append("自由关卡")
        if restricted:
            evidence_parts.append("编制需符合要求")
        if pre_battle_formation:
            evidence_parts.append("战斗前编队")
        if support_only:
            evidence_parts.append("仅限助战可出击")
        if locked:
            evidence_parts.append("未开放")
        if item_cost:
            evidence_parts.append("消耗活动道具")
        else:
            evidence_parts.append(f"AP {ap}" if ap is not None else "AP 未读清")
        if progress is not None and total is not None:
            evidence_parts.append(f"任务进度 {progress}/{total}")
        else:
            evidence_parts.append("任务进度未读清")
        if cleared is True:
            evidence_parts.append("已完成")
        elif cleared is None and pending_reward and (acquired or completed_ribbon):
            evidence_parts.append("首通状态读数冲突")

        rows.append(
            {
                "title": title,
                "ap": ap,
                "itemCost": item_cost,
                "progress": progress,
                "total": total,
                "cleared": cleared,
                "isFreeQuest": is_free_quest,
                "restricted": restricted,
                "preBattleFormation": pre_battle_formation,
                "supportOnly": support_only,
                "locked": locked,
                "tap": {
                    "x": 0.70,
                    "y": round((row_top + 95) / _REF_HEIGHT, 4),
                },
                "rowTop": row_top,
                "evidence": "；".join(evidence_parts),
            }
        )

    chapter_header = ""
    if rows:
        chapter_header = " ".join(
            str(f.get("text", "")).strip()
            for f in all_fragments
            if f.get("ocrConfidence", 0) >= 0.85
            and (f["region"]["y"] + f["region"]["h"] / 2) <= 0.12
            and str(f.get("text", "")).strip()
        )

    # Keep lock evidence separate from the chapter identity used for buffs.
    if not any(key in gate_text for key in ("虚数探查点数达", "到达下个局面所需点数")):
        gate_text = ""
    map_action = None
    has_battle = any(
        not r["isFreeQuest"] and not r["locked"] and not r["itemCost"]
        and r["cleared"] is False and r["ap"] == 0 and r["progress"] is not None
        and r["total"] is not None and r["progress"] < r["total"]
        for r in rows
    )
    if not rows or (gate_text and not has_battle) or re.search(
        "是否开始探查|是否进行探查|是否进行声呐扫描|确认探查", _point_text(all_fragments)
    ):
        map_action = _map_action(img, all_fragments, gate_text, recognize)
    at_top, at_bottom = _scroll_edges(img)
    return {
        "mapAction": map_action,
        "rows": rows,
        "atTop": at_top,
        "atBottom": at_bottom,
        "chapterHeader": chapter_header,
        "pointGateText": gate_text,
    }


_NEXT_MARKER_ROI_X0 = int(0.05 * _REF_WIDTH)
_NEXT_MARKER_ROI_X1 = int(0.95 * _REF_WIDTH)
_NEXT_MARKER_ROI_Y0 = int(0.11 * _REF_HEIGHT)
_NEXT_MARKER_ROI_Y1 = int(0.86 * _REF_HEIGHT)
_NEXT_MARKER_THRESHOLD = 0.62


@lru_cache(maxsize=1)
def _cn_map_next_mask() -> np.ndarray:
    path = Path(__file__).resolve().parent / "assets" / "cn_map_next_mask.png"
    tmpl = read_image(str(path), cv2.IMREAD_GRAYSCALE)
    if tmpl is None:
        raise FileNotFoundError(f"missing CN map next marker mask: {path}")
    return tmpl


def find_cn_map_spot_badges(image: np.ndarray) -> list[dict]:
    """Locate circular orange quest-count badges (`(1)`, `(2)`, ...) on CN chapter maps.

    Every unlocked map spot (main story, side story, or OC3 special sightseeing
    quest) displays a vivid orange circle with a white digit on its top-right
    shoulder. Restricting to the safe playfield (`x in 120..1780, y in 115..840`)
    excludes bottom-left gift/mission badges and HUD icons cleanly.
    """
    resized = cv2.resize(image, (_REF_WIDTH, _REF_HEIGHT), interpolation=cv2.INTER_AREA)
    hsv = cv2.cvtColor(resized, cv2.COLOR_BGR2HSV)
    orange_mask = (
        (hsv[:, :, 0] >= 6)
        & (hsv[:, :, 0] <= 13)
        & (hsv[:, :, 1] >= 180)
        & (hsv[:, :, 2] >= 200)
    ).astype(np.uint8) * 255
    orange_mask[:100, :] = 0
    orange_mask[860:, :] = 0
    orange_mask[760:, :920] = 0
    orange_mask[820:, 1580:] = 0
    orange_mask[:, :110] = 0
    orange_mask[:, 1845:] = 0
    kernel = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (9, 9))
    closed = cv2.morphologyEx(orange_mask, cv2.MORPH_CLOSE, kernel)
    contours, _ = cv2.findContours(closed, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
    badges: list[dict] = []
    for cnt in contours:
        area = cv2.contourArea(cnt)
        if not (1400 <= area <= 4500):
            continue
        x, y, w, h = cv2.boundingRect(cnt)
        if not (42 <= w <= 78 and 42 <= h <= 78 and 0.80 <= w / h <= 1.25):
            continue
        perim = cv2.arcLength(cnt, True)
        circ = 4.0 * np.pi * area / (perim * perim) if perim > 0 else 0.0
        if circ < 0.78:
            continue
        inner = hsv[y + 8 : y + h - 8, x + 8 : x + w - 8]
        if inner.size == 0:
            continue
        white_inner = float(((inner[:, :, 1] < 45) & (inner[:, :, 2] > 215)).mean())
        if white_inner < 0.03:
            continue
        bx = (x + w / 2.0) / _REF_WIDTH
        by = (y + h / 2.0) / _REF_HEIGHT
        tap_x = min(0.90, max(0.08, bx - 0.041))
        tap_y = min(0.80, max(0.14, by + 0.082))
        fallback_tap_y = min(0.84, max(0.18, by + 0.140))
        badges.append(
            {
                "badgeX": round(bx, 4),
                "badgeY": round(by, 4),
                "tapX": round(tap_x, 4),
                "tapY": round(tap_y, 4),
                "fallbackTapY": round(fallback_tap_y, 4),
                "circularity": round(circ, 4),
            }
        )
    badges.sort(key=lambda b: (b["badgeY"], b["badgeX"]))
    return badges


def find_cn_map_next_marker(image: np.ndarray) -> dict:
    """Locate the floating gold '下一个' + chevron marker and orange spot badges on CN chapter maps.

    Matching on the HSV gold-yellow silhouette strips away busy map scenery
    (skyscrapers, oceans, caves) while staying invariant across 720p/1080p/1440p
    and the marker's idle vertical bobbing animation.
    """
    spot_badges = find_cn_map_spot_badges(image)
    resized = cv2.resize(image, (_REF_WIDTH, _REF_HEIGHT), interpolation=cv2.INTER_AREA)
    hsv = cv2.cvtColor(resized, cv2.COLOR_BGR2HSV)
    mask = cv2.inRange(hsv, (16, 140, 180), (35, 255, 255))
    mask[int(0.73 * _REF_HEIGHT) :, : int(0.49 * _REF_WIDTH)] = 0
    mask[int(0.78 * _REF_HEIGHT) :, int(0.80 * _REF_WIDTH) :] = 0
    roi = mask[_NEXT_MARKER_ROI_Y0:_NEXT_MARKER_ROI_Y1, _NEXT_MARKER_ROI_X0:_NEXT_MARKER_ROI_X1]
    tmpl = _cn_map_next_mask()
    if roi.shape[0] < tmpl.shape[0] or roi.shape[1] < tmpl.shape[1]:
        return {
            "found": False,
            "score": 0.0,
            "markerX": 0.0,
            "markerY": 0.0,
            "tapX": 0.0,
            "tapY": 0.0,
            "fallbackTapY": 0.0,
            "spotBadges": spot_badges,
        }
    res = cv2.matchTemplate(roi, tmpl, cv2.TM_CCOEFF_NORMED)
    _, max_val, _, max_loc = cv2.minMaxLoc(res)
    score = float(max_val)
    cx = (max_loc[0] + _NEXT_MARKER_ROI_X0 + tmpl.shape[1] / 2.0) / _REF_WIDTH
    cy = (max_loc[1] + _NEXT_MARKER_ROI_Y0 + tmpl.shape[0] / 2.0) / _REF_HEIGHT
    # The spot icon sits directly underneath the chevron (~0.165 screen height below
    # the marker center), with its name plaque lower (~0.245..0.29 below).
    tap_y = min(0.86, max(0.18, cy + 0.165))
    fallback_tap_y = min(0.90, max(0.22, cy + 0.245))
    return {
        "found": score >= _NEXT_MARKER_THRESHOLD,
        "score": round(score, 4),
        "markerX": round(cx, 4),
        "markerY": round(cy, 4),
        "tapX": round(cx, 4),
        "tapY": round(tap_y, 4),
        "fallbackTapY": round(fallback_tap_y, 4),
        "spotBadges": spot_badges,
    }
