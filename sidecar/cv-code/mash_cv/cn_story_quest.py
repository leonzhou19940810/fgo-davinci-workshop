"""Read visible CN story / Main Interlude quest rows from the current quest list.

Every row observation is grounded purely in live screen pixels and OCR:
- Progress arrows are read by matching arrow.png left-to-right and classifying
  filled (blue) vs unfilled (gray) pixels. Eight or more phases use smaller arrows.
- Free Quests (infinity.png or Free/自由关卡 markers) are flagged so Story Mode
  never taps a Free Quest row by mistake.
- Formation-restricted badges (编制需符合要求) are flagged so linear story runs
  pause cleanly for manual handling.
- AP is parsed strictly (including yellow zero "APO" re-verification on a tight
  digit crop); unreadable or ambiguous AP stays None and is never guessed as 0.

Screen and row point gates ignore both colon forms and keep digit grouping.

>>> [_point_text([{"text": f"点数{sep}达8,000"}]) for sep in ":："]
['点数达8,000', '点数达8,000']
"""
from __future__ import annotations

import re
from functools import lru_cache
from pathlib import Path
from typing import Callable

import cv2
import numpy as np

from . import cn_quest_cost as _cost
from .cn_quest_cost import _REF_HEIGHT, _REF_WIDTH, _key, _point_text, _template
from .host.io import read_image
from .ocr_client import ocr_budget_remaining
from .interlude import (
    _FORMATION_RESTRICTION,
    _FORMATION_MATCH_THRESHOLD,
    _region,
    _scroll_edges,
)

_ARROW_SCAN_X0 = 1320
_ARROW_SCAN_X1 = 1620
_ARROW_SCAN_Y0 = 180
_ARROW_SCAN_Y1 = 980
_ARROW_DETECT_THRESHOLD = 0.76
_ARROW_STRIDE_PX = 39.3
_INFINITY_THRESHOLD = 0.80
# The strip holds seven arrows at the normal stride. From the eighth phase on the
# game draws smaller, overlapping arrows. Eight of them keep the stride of nine, so
# the strip starts at the same place and ends one arrow short of the full width.
_SQUEEZED_MIN_PHASES = 8
_SQUEEZED_SCALE = 0.9
_SQUEEZED_STRIDE_PX = 31.9
_SQUEEZED_BLANK_THRESHOLD = 0.3
_SQUEEZED_BLANK_TOLERANCE = 9
_STRIP_START_X = 1354
_STRIP_END_X = 1641
_ROW_MIN_TOP = 110
_ROW_MAX_TOP = 815

_TITLE_NOISE = {"推荐", "职阶", "倾向", "新", "上次执行", "自由", "关卡", "FREE", "QUEST", "EVENT", "MAIN", "NEXT", "进行度", "任务进行度"}
_RESTRICTION_MARKERS = ("编制需符合要求", "编成制限", "出击限制", "编队制限", "只能选择")
_SUPPORT_ONLY_MARKERS = ("仅限助战可出击", "仅限支援可出击", "仅限助战")
_LOCKED_MARKERS = ("后开放", "后解锁", "未开放", "以上开放", "条件未达成", "需达成")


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
    return True, _arrow_filled(roi[dy : dy + h, dx : dx + w], template)


def _arrow_filled(glyph: np.ndarray, template: np.ndarray) -> bool | None:
    gray = cv2.cvtColor(template, cv2.COLOR_BGR2GRAY)
    sample = glyph.astype(np.int16)
    mask = (gray > 65) & (gray < 170) & (np.ptp(template.astype(np.int16), axis=2) < 28)
    if mask.sum() < 40:
        return None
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
        return True
    if muted_unfilled > 0.72:
        return False
    return None


@lru_cache(maxsize=1)
def _squeezed_arrow() -> np.ndarray:
    return cv2.resize(
        _template("arrow"), None, fx=_SQUEEZED_SCALE, fy=_SQUEEZED_SCALE,
        interpolation=cv2.INTER_AREA,
    )


def _arrow_peaks(image: np.ndarray, template: np.ndarray, x0: int, x1: int, y0: int, y1: int):
    """Return (x, y) of separate arrow matches inside the box, best match first."""
    roi = cv2.cvtColor(image[y0:y1, x0:x1], cv2.COLOR_BGR2GRAY)
    gray = cv2.cvtColor(template, cv2.COLOR_BGR2GRAY)
    if roi.shape[0] < gray.shape[0] or roi.shape[1] < gray.shape[1]:
        return []
    res = cv2.matchTemplate(roi, gray, cv2.TM_CCOEFF_NORMED)
    ys, xs = np.where(res >= _ARROW_DETECT_THRESHOLD)
    kept: list[tuple[int, int]] = []
    for _, x, y in sorted(zip(res[ys, xs], xs + x0, ys + y0), reverse=True):
        if all(abs(int(x) - kx) > 18 or abs(int(y) - ky) > 18 for kx, ky in kept):
            kept.append((int(x), int(y)))
    return kept


def _squeezed_slot_is_blank(image: np.ndarray, x: int, y: int) -> bool:
    """Prove that no arrow belongs at (x, y): bare card, the same as below the last arrow.

    A weak match alone is no proof. Whatever covers an arrow also hides its shape.
    """
    template = cv2.cvtColor(_squeezed_arrow(), cv2.COLOR_BGR2GRAY)
    h, w = template.shape
    roi = cv2.cvtColor(image[y - 7 : y + h + 7, x - 7 : x + w + 7], cv2.COLOR_BGR2GRAY)
    if cv2.matchTemplate(roi, template, cv2.TM_CCOEFF_NORMED).max() >= _SQUEEZED_BLANK_THRESHOLD:
        return False
    # The tip of the last arrow reaches into the left part of the place.
    place = image[y + 4 : y + 54, x + 13 : x + 31].astype(np.int16)
    card = np.median(image[y + 56 : y + 61, x - 40 : x - 8].reshape(-1, 3), axis=0)
    return float(np.mean(np.abs(place - card).max(axis=2) <= _SQUEEZED_BLANK_TOLERANCE)) >= 0.95


def _squeezed_strips(image: np.ndarray) -> list[tuple[int, int, int | None, int | None]]:
    """Read cards with eight or more phases as (base_x, arrow_y, progress, total).

    Only an evenly spaced strip that fills the whole width is counted, or eight
    arrows with an empty ninth place. Eight filled arrows stay unread, so one missed
    arrow can never turn a running quest into a shorter, cleared one. The card
    itself is still reported: a card that vanishes looks like a finished one.
    """
    template = _squeezed_arrow()
    height = template.shape[0]
    clusters: list[list[tuple[int, int]]] = []
    for x, y in sorted(
        _arrow_peaks(image, template, _ARROW_SCAN_X0, 1660, _ARROW_SCAN_Y0, _ARROW_SCAN_Y1),
        key=lambda pt: pt[1],
    ):
        if clusters and abs(y - clusters[-1][0][1]) <= 10:
            clusters[-1].append((x, y))
        else:
            clusters.append([(x, y)])

    strips = []
    for cluster in clusters:
        cluster.sort()
        if len(cluster) < 3:
            continue
        gaps = np.diff([x for x, _ in cluster])
        stride = float(gaps.mean())
        even = (
            len(cluster) >= _SQUEEZED_MIN_PHASES
            and np.abs(gaps - stride).max() <= 3
            and abs(cluster[0][0] - _STRIP_START_X) <= 8
        )
        full = even and abs(cluster[-1][0] + stride - _STRIP_END_X) <= 10
        short = (
            even and not full
            and len(cluster) == _SQUEEZED_MIN_PHASES
            and abs(stride - _SQUEEZED_STRIDE_PX) <= 1
            and _squeezed_slot_is_blank(image, round(cluster[-1][0] + stride), cluster[-1][1])
        )
        whole = full or short
        # Same card origin as the full-size arrow: both share the centre line.
        centre = sum(y for _, y in cluster) / len(cluster) + height / 2
        arrow_y = round(centre - _template("arrow").shape[0] / 2)
        if not _ROW_MIN_TOP <= arrow_y - 120 <= _ROW_MAX_TOP:
            continue
        states = [
            _arrow_filled(image[y : y + height, x : x + template.shape[1]], template)
            for x, y in cluster
        ]
        ordered = whole and None not in states and states == sorted(states, reverse=True)
        if short and all(states):
            ordered = False
        strips.append((
            cluster[0][0] if whole else _STRIP_START_X, arrow_y,
            sum(states) if ordered else None, len(states) if ordered else None,
        ))
    return strips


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
    kept = _arrow_peaks(
        image, _template("arrow"),
        _ARROW_SCAN_X0, _ARROW_SCAN_X1, _ARROW_SCAN_Y0, _ARROW_SCAN_Y1,
    )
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
            # Smaller arrows drift off the normal slots after a few phases. The
            # ones already counted are then not the whole strip.
            if _arrow_peaks(
                image, _squeezed_arrow(),
                last_x + 22, min(_REF_WIDTH, last_x + 110), max(0, arrow_y - 8), arrow_y + 74,
            ):
                return None, None, False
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
    normal = _discover_arrow_rows(img)
    # Normal arrows also resemble the small ones. A partial small strip counts
    # only where no normal strip was found.
    squeezed = {
        (x, y): (progress, total)
        for x, y, progress, total in _squeezed_strips(img)
        if total is not None or all(abs(a[1] - y) > 18 for a in normal)
    }
    anchors = sorted(
        [a for a in normal if all(abs(a[1] - y) > 18 for _, y in squeezed)]
        + list(squeezed),
        key=lambda pt: pt[1],
    )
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
        if (base_x, arrow_y) in squeezed:
            (progress, total), has_infinity = squeezed[base_x, arrow_y], False
        else:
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

        price_fragments = _cost._strip_continue_inventory_fragments(raw_fragments)
        cost_labels = _cost._cost_labels(price_fragments, row_top)
        cost_text = _point_text(cost_labels)
        refund = "失败时无消耗" in cost_text
        if refund and header_kind is None:
            header_kind = _cost._classify_ooku_header(img, recognize, header)
        item_cost = _cost._has_item_cost(
            img, price_fragments, row_top, recognize, header_kind=header_kind,
        )
        # A campaign price may trigger a pill read when the AP label is
        # missing. It cannot authorize entry by itself. Skip title-only rows.
        has_cost_hint = refund or any(
            "AP" in _cost._normalize_ap_token(f["text"])
            or (.595 <= f["region"]["x"] + f["region"]["w"] / 2 < .690
                and re.fullmatch(r"P?[0-9O〇]+", _cost._normalize_ap_token(f["text"])))
            for f in cost_labels
        ) or any(
            f["region"]["x"] >= .62
            and (f["region"]["y"] + f["region"]["h"] / 2) * _REF_HEIGHT >= row_top + 150
            and "消耗AP" in _cost._normalize_ap_token(f["text"])
            for f in raw_fragments
        )
        if has_cost_hint or (row_only and raw_fragments):
            reading = _cost._verify_ap(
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
            right = _cost._cost_right(price_fragments, row_top, base_x)
            reading = _cost._ApReading(None, _cost._partial_price(img, row_top, right), [])

        ap = reading.ap
        item_cost = item_cost or reading.crop_item_cost
        if reading.crop_refund and not refund:
            refund = True
            if header_kind is None:
                header_kind = _cost._classify_ooku_header(img, recognize, header)
            item_cost = item_cost or _cost._has_ooku_lantern_cost(
                img, row_top, recognize, header_kind=header_kind,
            )
        # A missing header or quantity cannot rule out a lantern. Block
        # both automatic zero-AP entry and manual confirmation in that case.
        uncertain_lantern = refund and header_kind != "other" and not item_cost and ap in (None, 0)
        if uncertain_lantern:
            ap = None
        conflict = reading.conflict or uncertain_lantern or (
            not item_cost and ap is None and _cost._item_price_text(cost_text)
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
