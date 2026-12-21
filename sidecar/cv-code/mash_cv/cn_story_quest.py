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
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path
from typing import Callable, Literal, NamedTuple

import cv2
import numpy as np

from .cn_free_quest import _FIRST_ARROW_X, _template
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
_INFINITY_THRESHOLD = 0.80
_ROW_MIN_TOP = 110
_ROW_MAX_TOP = 815

_TITLE_NOISE = {"推荐", "职阶", "倾向", "新", "上次执行", "自由", "关卡", "FREE", "QUEST", "EVENT", "MAIN", "NEXT", "进行度", "任务进行度"}
_RESTRICTION_MARKERS = ("编制需符合要求", "编成制限", "出击限制", "编队制限", "只能选择")
_SUPPORT_ONLY_MARKERS = ("仅限助战可出击", "仅限支援可出击", "仅限助战")
_LOCKED_MARKERS = ("后开放", "后解锁", "未开放", "以上开放", "条件未达成", "需达成")
_NON_AP_COST_MARKERS = ("风暴罐", "消耗道具", "KP", "虚数道具", "御铃行灯", "御鈴行燈")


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
    # Read contiguous slots to the card edge. Stopping at six turns a
    # partially completed 6/7 strip into a false clear (6/6).
    for idx in range(int((_REF_WIDTH - base_x) / _ARROW_STRIDE_PX) + 1):
        x = round(base_x + idx * _ARROW_STRIDE_PX)
        matched, filled = _arrow_state(image, x, arrow_y)
        if not matched:
            # A missing slot followed by a real arrow is not a shorter,
            # completed quest. Never infer the colour of the missing slot.
            following = round(base_x + (idx + 1) * _ARROW_STRIDE_PX)
            if _arrow_state(image, following, arrow_y)[0]:
                return None, None, _has_infinity(image, last_x, arrow_y)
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


_FULL_CROP = {"x": 0., "y": 0., "w": 1., "h": 1.}


def _recognize_ap_digit_from_mask(
    crop: np.ndarray,
    ys: np.ndarray,
    xs: np.ndarray,
    text_recognizer: Callable[[list[np.ndarray]], tuple] | None,
    low_conf_out: set[int] | None = None,
    detect: Callable | None = None,
    *,
    checks: _ApCropChecks,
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

    # A lone yellow digit on gray may have no detection box or still read
    # as O. Keep every stroke (including a possible leading 1) and retry
    # with black on white. Never substitute the letter itself for a digit.
    def binary_crop():
        binary = np.full((bh + 2 * pad, bw + 2 * pad, 3), 255, np.uint8)
        binary[ys - ys.min() + pad, xs - xs.min() + pad] = 0
        return binary

    if text_recognizer is not None:
        def read(pixels):
            res = text_recognizer([pixels])
            return res[0] if isinstance(res, tuple) and res else res

        items = read(digit_crop)
        if not items or (len(items) == 1 and _normalize_ap_token(str(items[0][0])) in ("O", "〇")):
            items = read(binary_crop())
        if items:
            # Batch recognition has no boxes. Each result covers the entire crop.
            checks.check([{"text": str(raw), "region": _FULL_CROP} for raw, _ in items])
    elif detect is not None:
        parts = detect(binary_crop(), _FULL_CROP).get("fragments", [])
        checks.check(parts)
        items = [(f["text"], f["ocrConfidence"]) for f in parts]
    else:
        return None
    if not items or len(items) != 1:
        if items and low_conf_out is not None:
            for raw, _ in items:
                _collect_nonzero_hint(_normalize_ap_token(str(raw)), low_conf_out)
        return None
    raw, conf = items[0]
    text = _normalize_ap_token(str(raw).strip())
    if text.isdigit():
        if float(conf) >= 0.95:
            return int(text)
        if low_conf_out is not None:
            low_conf_out.add(int(text))
    elif low_conf_out is not None:
        _collect_nonzero_hint(text, low_conf_out)
    return None


def _partial_price(image: np.ndarray, row_top: int, right: float) -> bool:
    """Look for a clipped or lost tens digit in the *unfiltered* 1080p box."""
    left = round(.632 * _REF_WIDTH)
    box = image[row_top + 126:row_top + 176, left:round(right * _REF_WIDTH)]
    if not box.size:
        return False
    hsv = cv2.cvtColor(box, cv2.COLOR_BGR2HSV)
    ink = cv2.inRange(hsv, (10, 76, 136), (40, 255, 255))
    ink |= cv2.inRange(hsv, (0, 0, 206), (180, 54, 255))
    # At 540x304 both digits can break into pieces too small for the
    # component filter. Project *all* strokes vertically, past the P tip.
    # A gap separating two groups of ink that extend into the second digit
    # column is evidence of a price like 10, even if OCR saw only AP:0.
    digit_start = 1220 - left
    second_column = 1246 - left
    columns = np.count_nonzero(ink, axis=0)
    columns[:digit_start] = 0
    if columns[second_column:].sum() >= 4:
        before = columns.cumsum()
        if np.any((columns == 0) & (before >= 4) & (before[-1] - before >= 4)):
            return True

    # The tip of P can reach x=1219. A taller stroke cut by the left
    # edge, or a full digit in the second column, is not a lone zero.
    for x, y, w, h, area in cv2.connectedComponentsWithStats(ink)[2][1:]:
        if x <= 1 and area >= 4 and (h >= 18 or x + w > 7 or y < 11 or y + h > 34):
            return True
        if w < 6 or h < 16 or area < 25:
            continue
        if x + w / 2 >= second_column or w > 32:
            return True
        # Count even disconnected pieces that would be discarded by the
        # white recognizer's width/height filter. Exclude the label itself.
        if np.count_nonzero(ink[y:y + h, digit_start:x]) >= 4:
            return True
    return False


def _recognize_ap_digit(
    image: np.ndarray,
    area: dict,
    text_recognizer: Callable[[list[np.ndarray]], tuple] | None,
    low_conf_out: set[int] | None = None,
    detect: Callable | None = None,
    *,
    partial_price: bool | None = None,
    checks: _ApCropChecks | None = None,
) -> int | None:
    if text_recognizer is None and detect is None:
        return None
    h, w = image.shape[:2]
    x1 = max(0, int(round(area["x"] * w)))
    y1 = max(0, int(round(area["y"] * h)))
    x2 = min(w, int(round((area["x"] + area["w"]) * w)))
    y2 = min(h, int(round((area["y"] + area["h"]) * h)))
    crop = image[y1:y2, x1:x2]
    if crop.size == 0:
        return None
    if partial_price is None:
        partial_price = _partial_price(image, round((y1 + y2) / 2) - 150, x2 / w)
    hsv = cv2.cvtColor(crop, cv2.COLOR_BGR2HSV)
    # Saturation alone also selects the blue progress strip and the green pill.
    yellow = cv2.inRange(hsv, (10, 76, 136), (40, 255, 255))
    ys, xs = np.where(yellow)
    if checks is None:
        checks = _ApCropChecks()
    val = _recognize_ap_digit_from_mask(
        crop, ys, xs, text_recognizer, low_conf_out, detect, checks=checks,
    )
    if val is not None:
        return None if val == 0 and partial_price else val
    # Naturally 0-AP pure-story quests and non-discounted quests render the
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
    val = _recognize_ap_digit_from_mask(
        crop, wys, wxs, text_recognizer, low_conf_out, detect, checks=checks,
    )
    return None if val == 0 and partial_price else val


_recognize_yellow_ap_digit = _recognize_ap_digit


_FULLWIDTH_DIGITS = str.maketrans("０１２３４５６７８９", "0123456789")
_AMBIGUOUS_ZERO_GLYPHS = {"O", "Q", "D", "〇"}
_EXPLICIT_AP = re.compile(r"(?:消耗)?AP[:：·.]?(\d+)")
_PUNCTUATED_ZERO = re.compile(r"(?:消耗)?AP[:：·.]0+")
_REFUND_BADGE = re.compile(r"(?:消耗)?失败时无消耗")


def _normalize_ap_token(text: str) -> str:
    token = re.sub(r"\s+", "", text.translate(_FULLWIDTH_DIGITS)).upper()
    # OCR can join the badge and AP quote. Keep the raw badge for safety
    # checks, and never turn a badge plus an unlabelled count into an AP quote.
    return _REFUND_BADGE.sub("", token) if "AP" in token else token


def _collect_nonzero_hint(text: str, observed: set[int]) -> None:
    # "4O" cannot confirm 40, but it must veto a later read of just the 0.
    match = re.fullmatch(r"(?:(?:消耗)?A?P[:：·.为]?)?([0-9O〇]*[1-9][0-9O〇]*)", text)
    if match:
        observed.add(int(re.sub("[O〇]", "0", match[1])))


def _cost_labels(fragments: list[dict], row_top: int) -> list[dict]:
    # The label above the digits may start higher than the numeric band.
    return [
        f for f in fragments
        if .55 <= f["region"]["x"] < .73
        and row_top + 60 <= (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
        <= row_top + 185
    ]


def _item_price_text(text: str) -> bool:
    return any(m in text for m in (*_NON_AP_COST_MARKERS, "虚数之")) or _explicit_item_cost(text)


def _zero_discount(labels: list[dict], fragments: list[dict], row_top: int) -> bool:
    corroborated = any(
        f.get("ocrConfidence", 0) >= .92
        and _key(f["text"]) in ("全剧情无消耗", "消耗全剧情无消耗")
        for f in labels
    )
    for f in fragments:
        cy = (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT
        if not (row_top + 150 <= cy <= row_top + 245 and f["region"]["x"] >= .62):
            continue
        text = _normalize_ap_token(f["text"])
        # A truncated O/〇 or the O in OFF is not a complete price.
        if f.get("ocrConfidence", 0) >= .92 and re.search(
            r"消耗AP为?(?:0(?![\dO〇]|\.\d)|[O〇](?=[！!，,。；：\u4e00-\u9fff]))", text
        ):
            corroborated = True
    return corroborated


class _ApReading(NamedTuple):
    ap: int | None
    conflict: bool
    observed: list[int]
    crop_item_cost: bool = False
    crop_refund: bool = False


class _ApRetryFailed(Exception):
    """The OCR pass was not completed, so a missing result is not evidence."""


class _ApCropItem(Exception):
    """An AP retry revealed a different currency, even if row OCR missed it."""


@dataclass
class _ApCropChecks:
    """One row's evidence, shared by the pill, digit and masked OCR passes."""

    is_free_quest: bool = False
    refund: bool = False

    def check(self, parts: list[dict]) -> None:
        text = _point_text(parts)
        self.refund |= "失败时无消耗" in text
        price = _REFUND_BADGE.sub("", text)
        # The crop is clipped to the price box. A ticket icon may leave
        # only a multiplier, including a split multiplication sign and count.
        multiplier = re.fullmatch(r"[×XＸ]\d+", price) or any(
            re.fullmatch(r"[×XＸ]\d+", _key(f["text"])) for f in parts
        )
        if (multiplier or _item_price_text(text) or _unmarked_item_cost(parts)
                or re.fullmatch(r"消耗[1-9]\d*", price)):
            raise _ApCropItem()
        if self.is_free_quest and self.refund:
            raise _ApRetryFailed()


def _cost_right(fragments: list[dict], row_top: int, arrow_x: int) -> float:
    # All coordinates refer to the resized 1920x1080 frame. Allow a gap
    # before the actual arrow or an earlier progress/reward label.
    right = min(.690, (arrow_x - 3) / _REF_WIDTH)
    for f in _cost_labels(fragments, row_top):
        x = f["region"]["x"]
        if x >= .65 and re.search(r"进度|进行度|报酬|已获取|奖励|/|^[×XＸ]", _key(f["text"])):
            right = min(right, x - 3 / _REF_WIDTH)
    return right


def _verify_ap(
    image: np.ndarray,
    fragments: list[dict],
    raw_fragments: list[dict],
    row_top: int,
    recognize: Callable[[np.ndarray, dict], dict],
    text_recognizer: Callable | None = None,
    is_free_quest: bool = False,
    *,
    arrow_x: int = _FIRST_ARROW_X,
    item_cost: bool | None = None,
) -> _ApReading:
    def checked(fn, *args):
        remaining = ocr_budget_remaining()
        if remaining is not None and remaining < 4.0:
            raise _ApRetryFailed()
        try:
            result = fn(*args)
        except Exception as exc:
            raise _ApRetryFailed() from exc
        if isinstance(result, dict) and result.get("error"):
            raise _ApRetryFailed()
        return result

    price_fragments = _strip_continue_inventory_fragments(raw_fragments)
    if price_fragments is not raw_fragments:
        fragments = [f for f in fragments if f in price_fragments]
        raw_fragments = price_fragments
    right = _cost_right(raw_fragments, row_top, arrow_x)
    observed: set[int] = set()
    checks = _ApCropChecks(is_free_quest)
    try:
        reading = _read_ap(
            image, fragments, raw_fragments, row_top,
            lambda img, area: checked(recognize, img, area),
            (lambda crops: checked(text_recognizer, crops)) if text_recognizer else None,
            checks, right, observed, item_cost,
        )
    except _ApCropItem:
        reading = _ApReading(None, True, sorted(observed), crop_item_cost=True)
    except _ApRetryFailed:
        # Free Quest must not merge a failed verification as Missing + Unique(0).
        reading = _ApReading(None, True, sorted(observed))
    return reading._replace(crop_refund=checks.refund)


def _parse_ap(
    image: np.ndarray,
    fragments: list[dict],
    raw_fragments: list[dict],
    row_top: int,
    recognize: Callable[[np.ndarray, dict], dict],
    text_recognizer: Callable[[list[np.ndarray]], tuple] | None = None,
    is_free_quest: bool = False,
) -> int | None:
    return _verify_ap(
        image, fragments, raw_fragments, row_top, recognize, text_recognizer, is_free_quest
    ).ap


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
    return _verify_ap(
        image, fragments, raw_fragments, row_top, recognize, text_recognizer, is_free_quest
    )[:3]


def _read_ap(
    image: np.ndarray,
    fragments: list[dict],
    raw_fragments: list[dict],
    row_top: int,
    recognize: Callable,
    text_recognizer: Callable | None,
    checks: _ApCropChecks,
    right: float,
    low_conf_values: set[int],
    item_cost: bool | None,
) -> _ApReading:
    is_free_quest = checks.is_free_quest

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
    labels = _cost_labels(raw_fragments, row_top)
    label_text = _point_text(labels)
    item_counts = list(_unmarked_item_counts(_item_band(raw_fragments, row_top)))
    # Uncleared story cards normally show this refund badge above the AP pill.
    incompatible = _item_price_text(label_text) or (is_free_quest and "失败时无消耗" in label_text)
    _BARE_AP_TOKENS = ("AP", "AP:", "AP：", "AP.", "消耗AP", "消耗AP:", "消耗AP：")
    # At low resolution PP-OCRv6 can truncate the final loop to C or I.
    # These are anchors for numeric verification only, never evidence of zero.
    merged_ap = re.compile(r"(?:消耗)?AP[:：·.]?[OQD〇CI]")
    requires_digit = False

    def _observe_punctuation(text: str) -> None:
        nonlocal requires_digit
        if _PUNCTUATED_ZERO.fullmatch(text):
            # Even a high-confidence colon can be the two ends of a 1.
            # Keep a conflicting price visible, but never authorize this 0.
            requires_digit = True
            low_conf_values.add(0)

    # Keep weaker *explicit paid* quotes provisional through the existing
    # crops. A later conflicting digit or ticket still vetoes the quote.
    paid_quotes: set[int] = set()

    def _observe_paid(parts: list[dict]) -> None:
        if is_free_quest or incompatible or item_counts:
            return
        band = sorted((f for f in parts if _in_cost_band(f)
                       and f["region"]["x"] + f["region"]["w"] / 2 < right),
                      key=lambda f: f["region"]["x"])
        for i, part in enumerate(band):
            token = _normalize_ap_token(part["text"])
            score = part.get("ocrConfidence", 0)
            if token == "A" and i + 2 < len(band):
                group = band[i:i + 3]
                boxes = [f["region"] for f in group]
                if (_normalize_ap_token(group[1]["text"]) == "P"
                        and min(f.get("ocrConfidence", 0) for f in group) >= .88
                        and all(abs(b["y"] - boxes[0]["y"]) <= .012 for b in boxes)
                        and all(-.004 <= b["x"] - a["x"] - a["w"] <= .012
                                for a, b in zip(boxes, boxes[1:]))):
                    token = "AP" + _normalize_ap_token(group[2]["text"])
            match = _EXPLICIT_AP.fullmatch(token)
            if match and score >= .85 and 1 <= int(match[1]) <= 40:
                paid_quotes.add(int(match[1]))
                low_conf_values.add(int(match[1]))

    # Collect vetoes even when OCR dropped the AP label or split A and P.
    # A lone number can contradict a quote but cannot authorize a price.
    for f in raw_fragments:
        r = f["region"]
        cy = (r["y"] + r["h"] / 2) * _REF_HEIGHT - row_top
        text = _normalize_ap_token(f["text"])
        if 150 <= cy <= 245 and r["x"] >= .62:
            for price in re.findall(r"消耗AP[:：为]?([0-9O〇]+)", text):
                _collect_nonzero_hint(price, low_conf_values)
        if not _in_cost_band(f):
            continue
        _observe_punctuation(text)
        direct = _EXPLICIT_AP.fullmatch(text)
        if direct and f.get("ocrConfidence", 0) < .88:
            low_conf_values.add(int(direct[1]))
        elif not direct and "AP" in text:
            _collect_nonzero_hint(text, low_conf_values)
        # A quantity already paired to an item is not a standalone AP digit.
        # A story card can explicitly quote both prices, never a free entry.
        if 110 <= cy <= 182 and .595 <= r["x"] + r["w"] / 2 < right and f not in item_counts:
            _collect_nonzero_hint(text, low_conf_values)
            if text.isdigit():
                low_conf_values.add(int(text))

    # Free Quest has no separate itemCost flag. Missing can be overridden by
    # Rust's other OCR pass, so incompatible cost evidence must be a conflict.
    if item_cost is None and not incompatible:
        item_cost = _has_item_cost(image, raw_fragments, row_top, recognize)
    if is_free_quest and (incompatible or item_cost):
        return _ApReading(None, True, sorted(low_conf_values))
    if any(m in label_text for m in _NON_AP_COST_MARKERS):
        return _ApReading(None, False, sorted(low_conf_values))

    # Inspect the raw pixels once, before any component can be filtered out.
    partial_price = _partial_price(image, row_top, right)

    def _accept_value(val: int) -> _ApReading:
        if any(lv != val for lv in low_conf_values):
            return _ApReading(None, True, sorted(low_conf_values | {val}))
        # Either surviving digit of a broken 10/20/40 can look complete.
        # A second single-digit read of the same damaged box proves nothing.
        if partial_price and val < 10:
            return _ApReading(None, True, sorted(low_conf_values | {val}))
        return _ApReading(val, False, sorted(low_conf_values))

    values: list[int] = []
    ambiguous_apo: list[dict] = []
    bare_ap_frags: list[dict] = []
    for f in cost_line:
        text = _normalize_ap_token(f["text"])
        direct_match = _EXPLICIT_AP.fullmatch(text)
        if direct_match:
            value = int(direct_match[1])
            if requires_digit and value == 0:
                ambiguous_apo.append(f)
            else:
                values.append(value)
            continue
        if merged_ap.fullmatch(text):
            ambiguous_apo.append(f)
            continue
        if text in _BARE_AP_TOKENS:
            matched_neighbor = False
            for number in cost_line:
                if (
                    abs(number["region"]["y"] - f["region"]["y"]) < 0.025
                    and number["region"]["x"] + number["region"]["w"] / 2 < right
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
        return _ApReading(None, True, sorted(low_conf_values | set(unique)))

    # Story rows retain an explicit AP quote independently of itemCost.
    # Never infer a missing AP value from an item quantity or refund label.
    if incompatible:
        return _ApReading(None, False, sorted(low_conf_values))

    _observe_paid(raw_fragments)

    # Dim gray `AP` labels on dark/busy quest cards occasionally score 0.75..0.87.
    # These anchors trigger a digit retry, never a numeric value by themselves.
    if not ambiguous_apo and not bare_ap_frags:
        for f in raw_fragments:
            if not (0.75 <= f.get("ocrConfidence", 0) < 0.88 and _in_cost_band(f)):
                continue
            text = _normalize_ap_token(f["text"])
            if merged_ap.fullmatch(text) or text in _BARE_AP_TOKENS or _PUNCTUATED_ZERO.fullmatch(text):
                ambiguous_apo.append(f)

    def _cost_crop(area: dict) -> list[dict]:
        parts = [
            f for f in recognize(image, area).get("fragments", [])
            if area["x"] <= f["region"]["x"] + f["region"]["w"] / 2 <= area["x"] + area["w"]
            and area["y"] <= f["region"]["y"] + f["region"]["h"] / 2 <= area["y"] + area["h"]
        ]

        checks.check(parts)
        _observe_paid(parts)
        for part in parts:
            token = _normalize_ap_token(part["text"])
            _observe_punctuation(token)
            match = _EXPLICIT_AP.fullmatch(token)
            if match or token.isdigit():
                low_conf_values.add(int(match[1] if match else token))
        return parts

    # When whole-row OCR missed the gray `AP` box, run one tight OCR pass
    # on the fixed CN AP pill `[0.595..0.690]`. Require an explicit `AP`
    # glyph inside the pill so non-AP item/lantern rows never match.
    if not ambiguous_apo and not bare_ap_frags:
        pill_area = {
            "x": 0.595,
            "y": max(0.0, (row_top + 110) / _REF_HEIGHT),
            "w": right - .595,
            "h": min(1.0, 72 / _REF_HEIGHT),
        }
        in_pill = _cost_crop(pill_area)
        pill_vals: list[int] = []
        pill_ap_hits: list[dict] = []
        for pf in in_pill:
            pt = _normalize_ap_token(pf["text"])
            _collect_nonzero_hint(pt, low_conf_values)
            dm = _EXPLICIT_AP.fullmatch(pt)
            if dm:
                value = int(dm[1])
                if pf.get("ocrConfidence", 0) >= 0.92 and not (requires_digit and value == 0):
                    pill_vals.append(value)
                else:
                    low_conf_values.add(value)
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
            elif pf.get("ocrConfidence", 0) >= 0.75 and merged_ap.fullmatch(pt):
                pill_ap_hits.append(pf)
        unique_pill = sorted(set(pill_vals))
        if len(unique_pill) == 1:
            return _accept_value(unique_pill[0])
        if len(unique_pill) > 1:
            return _ApReading(None, True, sorted(low_conf_values | set(unique_pill)))
        if len(pill_ap_hits) == 1:
            ambiguous_apo.append(pill_ap_hits[0])

    # Discounted yellow zero or white pure-story zero is frequently OCR'd as
    # "APO", split into "AP"+"O", or dropped entirely next to bare "AP".
    # Always try the calibrated tight crop first, then shifted wide crop, then
    # direct single-digit recognition (yellow + white, requiring conf >= 0.95).
    # Text corroboration is only considered after the fixed box was checked.
    retry_candidates = ambiguous_apo if ambiguous_apo else bare_ap_frags
    if requires_digit and partial_price:
        return _ApReading(None, True, sorted(low_conf_values))
    if len(retry_candidates) == 1:
        ap_frag = retry_candidates[0]
        primary_area = {
            "x": 0.632,
            "y": max(0.0, ap_frag["region"]["y"] - 0.01),
            "w": right - .632,
            "h": min(1.0, ap_frag["region"]["h"] + 0.02),
        }
        x0 = min(0.632, max(0.58, ap_frag["region"]["x"] + ap_frag["region"]["w"] * 0.45))
        wide_area = {
            "x": x0,
            "y": primary_area["y"],
            "w": right - x0,
            "h": primary_area["h"],
        }

        areas = [primary_area]
        if x0 < primary_area["x"] - 1e-4:
            areas.append(wide_area)
        weak_digits = False
        for area in areas:
            parts = _cost_crop(area)
            digits: set[int] = set()
            for part in parts:
                raw = _normalize_ap_token(part["text"])
                if raw.isdigit():
                    if part.get("ocrConfidence", 0) >= .95:
                        digits.add(int(raw))
                    else:
                        low_conf_values.add(int(raw))
                        weak_digits = True
                else:
                    _collect_nonzero_hint(raw, low_conf_values)
            if len(digits) == 1:
                return _accept_value(next(iter(digits)))
            if len(digits) > 1:
                return _ApReading(None, True, sorted(low_conf_values | digits))

        for area in areas:
            # The refund badge can leave yellow pixels in the upper padding.
            # Keep both full OCR passes above, but exclude that padding from
            # the mask without clipping the AP box or any price strokes.
            if checks.refund or "失败时无消耗" in label_text:
                top = min(ap_frag["region"]["y"], (row_top + 120) / _REF_HEIGHT)
                if top > area["y"]:
                    area = dict(area, y=top, h=area["h"] - (top - area["y"]))
            direct = _recognize_ap_digit(
                image, area, text_recognizer, low_conf_values, recognize, partial_price=partial_price,
                checks=checks,
            )
            if direct is not None:
                return _accept_value(direct)
            if partial_price and not paid_quotes:
                return _ApReading(None, True, sorted(low_conf_values))

        if (
            not paid_quotes
            and not requires_digit
            and (not weak_digits or any(low_conf_values))
            and re.fullmatch(r"(?:消耗)?AP[:：·.]?[O〇]?", _normalize_ap_token(ap_frag["text"]))
            and not item_cost
            and _zero_discount(labels, raw_fragments, row_top)
        ):
            return _accept_value(0)

    if len(paid_quotes) == 1 and not item_cost:
        return _accept_value(next(iter(paid_quotes)))

    conflict = requires_digit or partial_price or len(low_conf_values) > 1
    return _ApReading(None, conflict, sorted(low_conf_values))


_HeaderKind = Literal["ooku", "other", "unknown"]
_HEADER_NOISE = re.compile(
    r"主线|记录\d*|物语|活动|关卡|自由|任务|返回|关闭|菜单|通知|管理室|下一个|"
    r"推荐|职阶|倾向|上次执行|进行度|进度|FREE|QUEST|EVENT|MAIN|NEXT|(?<![A-Z])AP(?![A-Z])\d*"
)
_OOKU_TITLE = "德川回天迷宫大奥"
_OOKU_PAIRS = tuple(_OOKU_TITLE[i:i + 2] for i in range(len(_OOKU_TITLE) - 1))


def _classify_ooku_header(image, recognize, header=()) -> _HeaderKind:
    # A narrow pass can reveal an Ooku hint even if the wide pass read
    # an era. Join adjacent words within each pass only, never across crops.
    tight = recognize(image, {"x": .87, "y": 0., "w": .11, "h": .14}).get("fragments", [])
    partial = other_title = False
    lone_ao = confident_ao = other_ao = False
    for parts in (header, tight):
        words = []
        for f in parts:
            token = re.sub(r"[^\u4e00-\u9fffA-Z0-9]", "", _key(f["text"]))
            words.append((_HEADER_NOISE.sub("", token), f.get("ocrConfidence", 0)))
        # Strip controls after joining too, e.g. 主 / 线物 / 语.
        raw = _HEADER_NOISE.sub("", "".join(word for word, _ in words))
        title = _HEADER_NOISE.sub("", "".join(word for word, score in words if score >= .85))
        if "大奥" in title or "德川回天迷宫" in title:
            return "ooku"
        # Every longer truncation contains at least one adjacent pair.
        # Even a dim pair vetoes using unrelated text to rule out Ooku.
        partial |= any(pair in raw for pair in _OOKU_PAIRS)
        other_ao |= "奥林" in raw or "奥尔良" in raw or raw in ("林匹斯", "尔良")
        lone_ao |= raw == "奥" or any(word == "奥" for word, _ in words)
        confident_ao |= title == "奥" or any(word == "奥" and score >= .85 for word, score in words)
        other_title |= len(title) >= 2 and not title.isdigit() and title not in _OOKU_TITLE

    if lone_ao and not other_ao:
        return "ooku" if confident_ao else "unknown"
    if partial or not other_title:
        return "unknown"
    return "other"


def _has_ooku_lantern_cost(image, row_top: int, recognize, *, header_kind: _HeaderKind | None = None) -> bool:
    # The lantern icon can be the only indication of the currency. Its quantity
    # is never an AP reading, even if the broad pass also reported AP 0.
    if header_kind is None:
        header_kind = _classify_ooku_header(image, recognize)
    if header_kind == "other":
        return False
    tight = recognize(image, {
        "x": .59, "y": (row_top + 75) / _REF_HEIGHT,
        "w": .14, "h": 105 / _REF_HEIGHT,
    }).get("fragments", [])
    if _explicit_item_cost(_point_text(tight)) or _unmarked_item_cost(tight):
        return True
    values = [
        f for f in tight
        if row_top + 110 <= _center_y(f) <= row_top + 178
        and _key(f["text"]) not in ("消耗", "失败时无消耗", "消耗失败时无消耗")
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
_CONTINUE_INVENTORY = re.compile(r"(?:可使用)?续关道具|持有(?:[×XＸ]?\d+)?")
_ITEM_MULTIPLIER = re.compile(r"[×XＸ][1-9]\d*")


def _center_y(fragment: dict) -> float:
    rect = fragment["region"]
    # Undo floating-point drift from normalized box coordinates. Inclusive
    # alignment limits must not depend on the card's position in the list.
    return round((rect["y"] + rect["h"] / 2) * _REF_HEIGHT, 6)


def _horizontal_gap(left: dict, right: dict) -> float:
    return round(right["region"]["x"] - left["region"]["x"] - left["region"]["w"], 9)


def _strip_continue_inventory_fragments(fragments: list[dict]) -> list[dict]:
    """Remove only the ribbon's own inventory before grouping price lines."""
    removed = set()
    for i, label in enumerate(fragments):
        if "持" not in label["text"] and "续" not in label["text"]:
            continue
        token = _key(label["text"])
        if not re.fullmatch(r"(?:(?:可使用)?续关道具)?持有(?:[×XＸ]?\d+)?(?:剩余\d+日)?", token):
            if token in ("可使用续关道具", "续关道具"):
                removed.add(i)
            continue
        removed.add(i)
        rect = label["region"]
        # Price and inventory baselines can overlap. Reserve ticket counts
        # first, then match at most one inventory count by baseline and x.
        candidates = []
        for j, part in enumerate(fragments):
            x = part["region"]["x"]
            dy = abs(_center_y(part) - _center_y(label))
            if j == i or x < rect["x"] or dy > 12:
                continue
            text = _key(part["text"])
            if re.fullmatch(r"剩余\d+日", text):
                removed.add(j)
            elif (token.endswith("持有") and _horizontal_gap(label, part) <= .06
                  and re.fullmatch(r"[×XＸ]?\d+(?:剩余\d+日)?", text)
                  and not _has_price_label(part, fragments)):
                candidates.append((dy, x, j))
        if candidates:
            removed.add(min(candidates)[2])
    if not removed:
        return fragments
    return [f for i, f in enumerate(fragments) if i not in removed]


def _explicit_item_cost(text: str) -> bool:
    # A reward can have its own name and multiplier. Only resume looking
    # for a price at an explicit cost label after a reward.
    # Preserve a boundary so removing the ribbon cannot attach its count
    # to an AP quote, or an inventory prefix to a separate ticket name.
    text = _CONTINUE_INVENTORY.sub(" ", _NO_COST.sub("", _key(text)))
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
    return any(_unmarked_item_counts(fragments))


def _item_lines(fragments: list[dict]):
    # At 1080p the progress label sits about 44 px above the AP / item row.
    # Bound each line's full height spread so a stray box cannot bridge rows.
    lines: list[list[dict]] = []
    for fragment in sorted(fragments, key=_center_y):
        if not lines or _center_y(fragment) - _center_y(lines[-1][0]) > 27:
            lines.append([])
        lines[-1].append(fragment)
    for line in lines:
        yield sorted(line, key=lambda f: f["region"]["x"])


def _unmarked_item_counts(fragments: list[dict]):
    for line in _item_lines(fragments):
        yield from _unmarked_line_counts(line)


def _unmarked_line_counts(fragments: list[dict]):
    # Keep the name and count local. Joining the entire band loses both the
    # boundary after AP 0 and the distinction between prices and reward rows.
    reward = False
    previous_name = None
    for fragment in fragments:
        rect = fragment["region"]
        token = _CONTINUE_INVENTORY.sub("", _NO_COST.sub("", _key(fragment["text"])))
        token = token.translate(_FULLWIDTH_DIGITS)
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
        if previous_name and token == "0" and rect["x"] < previous_name["x"] + previous_name["w"]:
            # An overlapping zero detection must not split 入场券 from its count.
            continue
        if previous_name and re.fullmatch(r"[1-9]\d*", token):
            gap = rect["x"] - (previous_name["x"] + previous_name["w"])
            if gap <= .045:
                yield fragment
        previous_name = None
        match = re.fullmatch(r"([\u4e00-\u9fff]{2,}|KP)([1-9]\d*)?", token)
        if match and match[1] not in ("活动", "剧情", "助战", "进度", "通关", "关卡"):
            if match[2]:
                yield fragment
            else:
                previous_name = rect


def _in_multiplier_column(rect: dict) -> bool:
    return .58 <= rect["x"] <= .84 and rect["x"] + rect["w"] / 2 <= .845


def _has_price_label(multiplier: dict, band: list[dict]) -> bool:
    """Use the same price ownership test at the inventory and reward edges."""
    x = multiplier["region"]["x"]
    for label in band:
        if (label["region"]["x"] >= x or _horizontal_gap(label, multiplier) > .045
                or abs(_center_y(label) - _center_y(multiplier)) > 18):
            continue
        name = _key(label["text"])
        if "AP" in name or _NO_COST.search(name) or _CONTINUE_INVENTORY.search(name):
            continue
        if _explicit_item_cost(name + _key(multiplier["text"])):
            return True
    return False


def _item_band(fragments: list[dict], row_top: int) -> list[dict]:
    band = [
        f for f in fragments
        if .48 <= f["region"]["x"] <= .85 and row_top + 60 <= _center_y(f) <= row_top + 185
    ]
    return [
        f for f in band
        if f["region"]["x"] + f["region"]["w"] / 2 <= .845
        or not _ITEM_MULTIPLIER.fullmatch(_key(f["text"]))
        or _has_price_label(f, band)
    ]


def _standalone_item_multiplier(fragments: list[dict], row_top: int) -> bool:
    # The unlabelled stack near x=.90 is the first-clear reward. Only use
    # context on the price line, clear of progress and the continue ribbon.
    for fragment in fragments:
        rect = fragment["region"]
        if not (
            _in_multiplier_column(rect)
            and row_top + 120 <= _center_y(fragment) <= row_top + 185
        ):
            continue
        if not _ITEM_MULTIPLIER.fullmatch(_key(fragment["text"])):
            continue
        line = [f for f in fragments if abs(_center_y(f) - _center_y(fragment)) <= 27]
        line_text = _point_text(line)
        if (
            _NO_COST.search(line_text)
            or _REWARD_LABEL.search(line_text)
            or _ROW_LABEL.search(line_text)
        ):
            continue
        return True
    return False


def _has_item_cost(image, fragments: list[dict], row_top: int, recognize, *, header_kind=None) -> bool:
    fragments = _strip_continue_inventory_fragments(fragments)
    band = _item_band(fragments, row_top)
    lines = list(_item_lines(band))
    line_texts = [_point_text(line) for line in lines]
    text = "".join(line_texts)
    if not _REWARD_LABEL.search(text):
        local = _point_text(sorted(_cost_labels(band, row_top), key=lambda f: f["region"]["x"]))
        if any(m in local for m in (*_NON_AP_COST_MARKERS, "虚数之")):
            return True
        if len(lines) > 1 and any(_explicit_item_cost(line) for line in line_texts):
            return True
    if _explicit_item_cost(text) or re.fullmatch(r"消耗[1-9]\d*", text):
        return True
    for line in lines:
        if any(_unmarked_line_counts(line)):
            return True
    if _standalone_item_multiplier(fragments, row_top):
        return True
    if "失败时无消耗" in _point_text([f for f in band if .55 <= f["region"]["x"] <= .74]):
        return _has_ooku_lantern_cost(image, row_top, recognize, header_kind=header_kind)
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
    # Keep weak fragments for lantern safety only. The exported chapter
    # identity below still requires a confident reading.
    header = [
        f for f in all_fragments
        if (f["region"]["y"] + f["region"]["h"] / 2) <= .12
        and str(f.get("text", "")).strip()
    ]
    header_kind = None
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
        # A dim Free label must still exclude this card at the lowest
        # confidence at which a paid story quote could be accepted.
        is_free_quest = _detect_free_quest(
            [f for f in raw_fragments if f.get("ocrConfidence", 0) >= .85], row_top, has_infinity
        )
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

        price_fragments = _strip_continue_inventory_fragments(raw_fragments)
        cost_labels = _cost_labels(price_fragments, row_top)
        cost_text = _point_text(cost_labels)
        refund = "失败时无消耗" in cost_text
        if refund and header_kind is None:
            header_kind = _classify_ooku_header(img, recognize, header)
        item_cost = _has_item_cost(
            img, price_fragments, row_top, recognize, header_kind=header_kind,
        )
        # A campaign price may trigger a pill read when the AP label is
        # missing. It cannot authorize entry by itself. Skip title-only rows.
        has_cost_hint = refund or any(
            "AP" in _normalize_ap_token(f["text"])
            or (.595 <= f["region"]["x"] + f["region"]["w"] / 2 < .690
                and re.fullmatch(r"P?[0-9O〇]+", _normalize_ap_token(f["text"])))
            for f in cost_labels
        ) or any(
            f["region"]["x"] >= .62
            and (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT >= row_top + 150
            and "消耗AP" in _normalize_ap_token(f["text"])
            for f in raw_fragments
        )
        if has_cost_hint or (row_only and raw_fragments):
            reading = _verify_ap(
                img,
                [f for f in price_fragments if f.get("ocrConfidence", 0) >= .88],
                price_fragments,
                row_top,
                recognize,
                text_recognizer,
                is_free_quest=is_free_quest,
                arrow_x=base_x,
                item_cost=item_cost,
            )
        else:
            # Even when OCR drops the entire AP label, broken-price pixels
            # must not be exported as a clean missing quote.
            right = _cost_right(price_fragments, row_top, base_x)
            reading = _ApReading(None, _partial_price(img, row_top, right), [])

        ap = reading.ap
        item_cost = item_cost or reading.crop_item_cost
        if reading.crop_refund and not refund:
            refund = True
            if header_kind is None:
                header_kind = _classify_ooku_header(img, recognize, header)
            item_cost = item_cost or _has_ooku_lantern_cost(
                img, row_top, recognize, header_kind=header_kind,
            )
        # A missing header or quantity cannot rule out a lantern. Block
        # both automatic zero-AP entry and manual confirmation in that case.
        uncertain_lantern = refund and header_kind != "other" and not item_cost and ap in (None, 0)
        if uncertain_lantern:
            ap = None
        conflict = reading.conflict or uncertain_lantern or (
            not item_cost and ap is None and _item_price_text(cost_text)
        )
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
                "apConflict": conflict,
                "apObserved": reading.observed,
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

    chapter_header = " ".join(
        str(f["text"]).strip() for f in header if f.get("ocrConfidence", 0) >= .85
    ) if rows else ""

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
