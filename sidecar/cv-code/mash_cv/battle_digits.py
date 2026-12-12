"""Battle progress, turn and critical digit recognition.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from mash_cv.battle_digit_policy import decode_battle_progress
from mash_cv.battle_digit_policy import select_recognition
from mash_cv.digit_classifier import DigitPrediction
from mash_cv.digit_classifier import get_digit_classifier
from mash_cv.digit_regions import BATTLE_SEQUENCE_REGIONS
from mash_cv.sequence_classifier import SequencePrediction
from mash_cv.sequence_classifier import get_sequence_classifier
from typing import Optional
import cv2
import numpy as np
from mash_cv import level_digits as _level_digits
from mash_cv import template_matching as _template_matching
from mash_cv.battle_layout import (
    COMMAND_CARD_VALID_CRIT_CHANCES,
    TURN_COUNT_DIGIT_REGION,
)


# ---------------------------------------------------------------------------
# Battle-scene OCR (template-matched digits next to the BATTLE label)
# ---------------------------------------------------------------------------


BATTLE_LABEL_THRESHOLD = 0.7
BATTLE_DIGIT_THRESHOLD = 0.8
# Cohesion cutoff used when trimming each side of the m/n split: the
# maximum allowed bbox-edge gap between two digits *inside the same
# number*, expressed as a multiple of the average glyph width. FGO
# kerns adjacent digits in the BATTLE m/n indicator very tight (~30%
# of glyph width), so a gap larger than ~60% of glyph width is almost
# certainly either the slash separator (handled separately) or a
# spurious detection from neighbouring UI text — drop the outlier.
BATTLE_DIGIT_COHESION_GAP_RATIO = 0.6


def _load_crit_digit_templates(
    prefix: str, suffix: str
) -> list[tuple[int, np.ndarray, Optional[np.ndarray]]]:
    """Load all 10 required crit-digit templates with their alpha masks."""
    from mash_cv import cv as _runtime

    refs: list[tuple[int, np.ndarray, Optional[np.ndarray]]] = []
    for digit in range(10):
        key = _level_digits._digit_template_key(digit, prefix, suffix)
        tmpl = _runtime._get_template(key)
        mask: Optional[np.ndarray] = None
        path = _template_matching._template_path_for_key(key)
        if path:
            raw = _runtime._read_template_image(path, cv2.IMREAD_UNCHANGED)
            if raw.ndim == 3 and raw.shape[2] == 4:
                mask = (raw[:, :, 3] > 32).astype(np.uint8) * 255
        refs.append((digit, tmpl, mask))
    return refs


def _best_crit_digit_in_region(
    img: np.ndarray,
    region: dict,
    template_refs: list[tuple[int, np.ndarray, Optional[np.ndarray]]],
    *,
    glyph_height_ratios: tuple[float, ...] = (),
) -> tuple[Optional[int], float]:
    """Best-matching digit (0..9) inside ``region`` and its raw score.

    Each slot region is sized to fit a single digit glyph plus a small
    margin, so we don't need NMS — we just pick the single best score
    across all (digit, scale) combinations. Returns ``(None, 0.0)`` only
    when the ROI is empty or no template can fit at any scale; otherwise
    returns ``(digit, score)`` and leaves threshold decisions to the
    caller so the raw signal can be surfaced in debug logs.
    """
    h, w = img.shape[:2]
    rx = max(0, int(round(region["x"] * w)))
    ry = max(0, int(round(region["y"] * h)))
    rw = max(1, min(int(round(region["w"] * w)), w - rx))
    rh = max(1, min(int(round(region["h"] * h)), h - ry))
    roi = img[ry : ry + rh, rx : rx + rw]
    if roi.size == 0:
        return None, 0.0
    gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)

    best_digit: Optional[int] = None
    best_score = -1.0
    for digit, tmpl, mask in template_refs:
        scales = (
            tuple(rh * ratio / tmpl.shape[0] for ratio in glyph_height_ratios)
            if glyph_height_ratios
            else (1.8, 1.7, 1.6, 1.5, 1.4, 1.3, 1.2, 1.1, 1.0, 0.9, 0.8)
        )
        for scale in scales:
            tw = max(1, int(round(tmpl.shape[1] * scale)))
            th = max(1, int(round(tmpl.shape[0] * scale)))
            if tw > rw or th > rh:
                continue
            resized = cv2.resize(tmpl, (tw, th), interpolation=cv2.INTER_AREA)
            resized_mask = None
            if mask is not None:
                resized_mask = cv2.resize(mask, (tw, th), interpolation=cv2.INTER_AREA)
                resized_mask = (resized_mask > 32).astype(np.uint8) * 255
            res = cv2.matchTemplate(
                gray, resized, cv2.TM_CCOEFF_NORMED, mask=resized_mask
            )
            _min_val, max_val, _min_loc, _max_loc = cv2.minMaxLoc(res)
            score = float(max_val)
            if not np.isfinite(score):
                continue
            if score > best_score:
                best_score = score
                best_digit = int(digit)
    if best_digit is None:
        return None, 0.0
    return best_digit, max(0.0, best_score)


def _read_crit_digits(
    img: np.ndarray,
    slot_regions: list[dict],
    *,
    prefix: str = "digit-type-crit/",
    suffix: str = "",
    min_score: float = 0.58,
) -> tuple[Optional[int], list[dict]]:
    """Read a command-card critical percentage by examining each digit slot
    independently.

    ``slot_regions`` is the per-card pixel-relative (hundreds, tens, ones)
    triple. Each slot ROI is small enough that whichever digit is rendered
    inside it dominates template matching, so we don't need to NMS across
    a wide strip. The combined value is validated against
    :data:`COMMAND_CARD_VALID_CRIT_CHANCES` — a 3-digit read that isn't
    100 (e.g. a spurious hundreds-slot hit on top of "70") is rejected,
    and we fall back to the 2-digit reading.

    Returns ``(value, reads)`` where ``reads`` is a per-slot list of
    ``{"digit": int | None, "score": float, "kept": bool}`` so callers
    can surface the raw recognition signal in debug logs even when the
    final assembled value is rejected. ``digit`` is the best-scoring
    template (always set when the slot ROI is non-empty);
    ``kept`` indicates whether it passed ``min_score`` and contributed
    to the assembled value.
    """
    empty_reads = [{"digit": None, "score": 0.0, "kept": False} for _ in slot_regions]
    if len(slot_regions) != 3:
        return None, empty_reads
    template_refs = _load_crit_digit_templates(prefix, suffix)

    reads: list[dict] = []
    kept_digits: list[Optional[int]] = []
    for region in slot_regions:
        digit, score = _best_crit_digit_in_region(img, region, template_refs)
        passed = digit is not None and score >= min_score
        reads.append(
            {
                "digit": digit,
                "score": float(score),
                "kept": bool(passed),
            }
        )
        kept_digits.append(digit if passed else None)

    value: Optional[int] = None
    # Prefer the 3-digit reading when every slot is confidently filled
    # (only valid combination is "100").
    if all(d is not None for d in kept_digits):
        candidate = kept_digits[0] * 100 + kept_digits[1] * 10 + kept_digits[2]
        if candidate in COMMAND_CARD_VALID_CRIT_CHANCES:
            value = candidate
    # Otherwise fall back to the 2-digit reading from the tens + ones
    # slots — the hundreds slot is empty for any value below 100.
    if value is None and kept_digits[1] is not None and kept_digits[2] is not None:
        candidate = kept_digits[1] * 10 + kept_digits[2]
        if candidate in COMMAND_CARD_VALID_CRIT_CHANCES:
            value = candidate
    return value, reads


def _read_battle_scene_legacy(
    img: np.ndarray, region: dict, debug: bool = False
) -> dict:
    """Recognize the ``BATTLE m/n`` indicator drawn inside ``region``.

    The strip is anchored on the left by the gold ``BATTLE`` label
    (``text_battle_label`` template). Digit glyphs ``digit_0`` .. ``digit_9``
    are matched to the right of that anchor and grouped on either side of
    the expected slash. Standard 1080p layouts use a fixed pixel band. If
    partitioning fails, the largest gap between adjacent matches is used.
    Returns
    ``{"scene": m, "total": n}`` on success or ``{"scene": None,
    "total": None}`` when the anchor misses (e.g. NP overlay) or fewer than
    two digits clear the threshold.

    When ``debug`` is true, the response additionally carries a
    ``diagnostics`` object describing every intermediate decision (anchor
    score & box, strip rect, every above-threshold digit candidate with
    its NMS-kept flag, the chosen split index + best gap, and a
    ``failReason`` enum so callers can render a precise root cause without
    having to mirror the threshold constants).
    """
    from mash_cv import cv as _runtime

    diag: dict = {
        "region": dict(region),
        "labelTemplateLoaded": False,
        "labelThreshold": BATTLE_LABEL_THRESHOLD,
        "digitThreshold": BATTLE_DIGIT_THRESHOLD,
        "anchorScore": 0.0,
        "anchorBox": None,
        "stripRegion": None,
        "candidates": [],
        "kept": [],
        "splitAt": None,
        "bestGap": 0.0,
        "avgWidth": 0.0,
        "missingDigitTemplates": [],
        "failReason": None,
    }

    def _wrap(scene, total, *, fail: Optional[str] = None) -> dict:
        if fail is not None:
            diag["failReason"] = fail
        out: dict = {"scene": scene, "total": total}
        if debug:
            out["diagnostics"] = diag
        return out

    h, w = img.shape[:2]
    rx, ry = int(region["x"] * w), int(region["y"] * h)
    rw, rh = int(region["w"] * w), int(region["h"] * h)
    roi = img[ry : ry + rh, rx : rx + rw]
    if roi.size == 0:
        return _wrap(None, None, fail="empty_region")
    gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)

    label_key = _runtime._available_template_key("battle/text_battle_label", "text_battle_label")
    label = _runtime._get_template(label_key)
    diag["labelTemplateLoaded"] = True
    label = _template_matching._scale_static_template_for_image(label, img, label_key)

    if label.shape[0] > gray.shape[0] or label.shape[1] > gray.shape[1]:
        return _wrap(None, None, fail="region_smaller_than_label")
    res = cv2.matchTemplate(gray, label, cv2.TM_CCOEFF_NORMED)
    _, mv, _, ml = cv2.minMaxLoc(res)
    diag["anchorScore"] = float(mv)
    diag["anchorBox"] = {
        "x": (rx + ml[0]) / w,
        "y": (ry + ml[1]) / h,
        "w": label.shape[1] / w,
        "h": label.shape[0] / h,
    }
    if mv < BATTLE_LABEL_THRESHOLD:
        return _wrap(None, None, fail="anchor_below_threshold")

    x_start = ml[0] + label.shape[1]
    if gray.shape[1] - x_start < 5:
        return _wrap(None, None, fail="strip_too_narrow")
    strip = gray[:, x_start:]
    diag["stripRegion"] = {
        "x": (rx + x_start) / w,
        "y": ry / h,
        "w": strip.shape[1] / w,
        "h": strip.shape[0] / h,
    }

    cands: list[_BattleDigitMatch] = []
    # (x, digit, score, w, h, y)
    for d in range(10):
        template_key = _runtime._available_template_key(f"digit/digit_{d}", f"digit_{d}")
        tmpl = _runtime._get_template(template_key)
        tmpl = _template_matching._scale_static_template_for_image(tmpl, img, template_key)
        th, tw = tmpl.shape[:2]
        if tw > strip.shape[1] or th > strip.shape[0]:
            continue
        dres = cv2.matchTemplate(strip, tmpl, cv2.TM_CCOEFF_NORMED)
        ys, xs = np.where(dres >= BATTLE_DIGIT_THRESHOLD)
        for y, x in zip(ys, xs):
            cands.append(
                (int(x), d, float(dres[y, x]), tw, th, int(y))
            )

    if debug:
        diag["candidates"] = [
            {
                "value": int(c[1]),
                "score": float(c[2]),
                "region": {
                    "x": (rx + x_start + c[0]) / w,
                    "y": (ry + c[5]) / h,
                    "w": c[3] / w,
                    "h": c[4] / h,
                },
            }
            for c in cands
        ]

    if not cands:
        return _wrap(None, None, fail="no_digit_candidates")

    partitioned = _partition_battle_scene_digits(
        cands, label_x=rx + ml[0], label_width=label.shape[1], image_size=(w, h)
    )
    scene, total, fail = None, None, None
    if partitioned is not None:
        kept, split_at = partitioned
        partition_diag: dict = {}
        scene, total, fail = _parse_battle_scene_digits(kept, w, partition_diag, split_at)
        if fail is None:
            diag.update(partition_diag)
    if scene is None:
        kept = _distinct_battle_scene_digits(cands)
        scene, total, fail = _parse_battle_scene_digits(kept, w, diag)

    if debug:
        diag["kept"] = [
            {
                "value": int(c[1]),
                "score": float(c[2]),
                "region": {
                    "x": (rx + x_start + c[0]) / w,
                    "y": (ry + c[5]) / h,
                    "w": c[3] / w,
                    "h": c[4] / h,
                },
            }
            for c in kept
        ]

    return _wrap(scene, total, fail=fail)


_BattleDigitMatch = tuple[int, int, float, int, int, int]


def _distinct_battle_scene_digits(candidates: list[_BattleDigitMatch]) -> list[_BattleDigitMatch]:
    # Greedy NMS on x-coordinate: keep the highest-scoring detection first
    # and drop any later candidate whose centre is within ~half a glyph.
    kept: list[_BattleDigitMatch] = []
    for c in sorted(candidates, key=lambda match: -match[2]):
        if any(abs(c[0] - k[0]) < max(c[3], k[3]) * 0.5 for k in kept):
            continue
        kept.append(c)

    kept.sort(key=lambda c: c[0])
    return kept


def _partition_battle_scene_digits(
    candidates: list[_BattleDigitMatch], *, label_x: int, label_width: int, image_size: tuple[int, int]
) -> Optional[tuple[list[_BattleDigitMatch], int]]:
    scale = image_size[0] / 1920
    # CN and JP share the same pixel band at 1080p. A displaced anchor
    # or a different frame size uses the band relative to the label instead.
    reference_label_x = 1181
    slash_left, slash_right = 1350, 1371
    if image_size != (1920, 1080) or abs(label_x - reference_label_x) > 1:
        slash_left = label_x + round((slash_left - reference_label_x) * scale)
        slash_right = label_x + round((slash_right - reference_label_x) * scale)

    strip_x = label_x + label_width
    slash_left -= strip_x
    slash_right -= strip_x
    # Ignore placements intersecting the slash before suppressing overlaps.
    left = _distinct_battle_scene_digits([d for d in candidates if d[0] + d[3] <= slash_left])
    right = _distinct_battle_scene_digits([d for d in candidates if d[0] >= slash_right])
    if not left or not right:
        return None

    # Keep the full-strip reader available when the digits sit elsewhere.
    left_gap = slash_left - (left[-1][0] + left[-1][3])
    right_gap = right[0][0] - slash_right
    if max(left_gap, right_gap) > round(18 * scale):
        return None
    return left + right, len(left)


def _parse_battle_scene_digits(
    kept: list[_BattleDigitMatch], image_width: int, diag: dict, split_at: Optional[int] = None
) -> tuple[Optional[int], Optional[int], Optional[str]]:
    if len(kept) < 2:
        return None, None, "fewer_than_two_digits"

    # Split into (m, n) by the largest gap between adjacent kept detections;
    # the gap must exceed half the average glyph width to be considered the
    # slash separator. A seam by the label can create a nearly equal gap
    # before the first digit. Allow a pixel of rounding at 1080p and compare
    # the weaker of the two adjacent matches when the gaps are that close.
    avg_w = sum(c[3] for c in kept) / len(kept)
    diag["avgWidth"] = float(avg_w)
    gaps = [right[0] - (left[0] + left[3]) for left, right in zip(kept, kept[1:])]
    if split_at is None:
        largest_gap = max(gaps)
        if largest_gap < avg_w * 0.5:
            diag["bestGap"] = float(max(0, largest_gap))
            return None, None, "no_separator_gap"

        min_gap = max(avg_w * 0.5, largest_gap - max(1.0, image_width / 1920))
        split_at = max(
            (i for i, gap in enumerate(gaps, start=1) if gap >= min_gap),
            key=lambda i: (min(kept[i - 1][2], kept[i][2]), gaps[i - 1]),
        )
    best_gap = gaps[split_at - 1]
    diag["bestGap"] = float(best_gap)
    diag["splitAt"] = split_at

    left_digits = kept[:split_at]
    right_digits = kept[split_at:]

    # Cohesion trim: digits inside a single number are kerned tight. Any
    # neighbour whose gap to the rest of its cluster exceeds
    # ``BATTLE_DIGIT_COHESION_GAP_RATIO * avg_w`` is a spurious detection
    # from adjacent UI text (e.g. a stray glyph after the BATTLE row that
    # the digit_N templates partially match). Trim from the outer edge of
    # each side inward so the side that abuts the slash stays anchored.
    cohesion_threshold = avg_w * BATTLE_DIGIT_COHESION_GAP_RATIO

    def _trim_left(side: list) -> list:
        """Drop leading digits whose gap to the *next* digit exceeds the
        cohesion threshold (the side closest to the slash is on the right
        end of the left cluster, so we trim from the front)."""
        while len(side) > 1:
            gap = side[1][0] - (side[0][0] + side[0][3])
            if gap > cohesion_threshold:
                side = side[1:]
            else:
                break
        return side

    def _trim_right(side: list) -> list:
        """Drop trailing digits whose gap to the *previous* digit exceeds
        the cohesion threshold (the side closest to the slash is on the
        left end of the right cluster, so we trim from the back)."""
        while len(side) > 1:
            gap = side[-1][0] - (side[-2][0] + side[-2][3])
            if gap > cohesion_threshold:
                side = side[:-1]
            else:
                break
        return side

    trimmed_left = _trim_left(left_digits)
    trimmed_right = _trim_right(right_digits)
    diag["trimmedLeft"] = len(left_digits) - len(trimmed_left)
    diag["trimmedRight"] = len(right_digits) - len(trimmed_right)

    if not trimmed_left or not trimmed_right:
        return None, None, "cohesion_trim_emptied_side"

    def _digits_value(side: list) -> int:
        return int("".join(str(c[1]) for c in side))

    try:
        total = _digits_value(trimmed_right)
    except ValueError:
        return None, None, "parse_error"

    # Semantic trim: ``BATTLE m/n`` can never have m > n. A narrow
    # ``digit_1`` template can occasionally match a HUD seam immediately
    # before the real scene digit, close enough to survive the cohesion
    # filter (observed as ``3/3`` → ``13/3`` on the JP client). When the
    # parsed scene is impossible, discard leading
    # digits from the outer edge of the left cluster until the suffix nearest
    # the slash becomes valid. Legitimate multi-digit readings such as
    # ``10/10`` remain untouched because they already satisfy the range.
    if total >= 1:
        while len(trimmed_left) > 1:
            try:
                scene = _digits_value(trimmed_left)
            except ValueError:
                return None, None, "parse_error"
            if 1 <= scene <= total:
                break
            trimmed_left = trimmed_left[1:]

    diag["trimmedLeft"] = len(left_digits) - len(trimmed_left)
    try:
        scene = _digits_value(trimmed_left)
    except ValueError:
        return None, None, "parse_error"
    if not (1 <= scene <= total):
        return None, None, "invalid_scene_range"
    return scene, total, None


def _battle_hud_digit_components(
    img: np.ndarray,
    region: dict,
) -> list[tuple[int, int, int, int]]:
    """Segment digit-sized bright components using the training crop rules."""

    height, width = img.shape[:2]
    rx = max(0, min(width - 1, round(float(region["x"]) * width)))
    ry = max(0, min(height - 1, round(float(region["y"]) * height)))
    right = max(rx + 1, min(width, round((float(region["x"]) + float(region["w"])) * width)))
    bottom = max(ry + 1, min(height, round((float(region["y"]) + float(region["h"])) * height)))
    roi = img[ry:bottom, rx:right]
    if roi.size == 0:
        return []

    gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    mask = cv2.inRange(gray, 140, 255)
    count, _labels, stats, _centroids = cv2.connectedComponentsWithStats(mask, 8)
    min_height = max(8, round(height * 0.015))
    max_height = max(min_height, round(height * 0.036))
    min_width = max(2, round(width * 0.0015))
    max_width = max(min_width, round(width * 0.017))
    min_area = max(12, round(width * height * 0.000012))

    boxes: list[tuple[int, int, int, int]] = []
    for index in range(1, count):
        x, y, component_width, component_height, area = [int(value) for value in stats[index]]
        if component_width < min_width or component_width > max_width:
            continue
        if component_height < min_height or component_height > max_height:
            continue
        if area < min_area:
            continue
        padding_x = max(2, round(component_width * 0.18))
        padding_y = max(2, round(component_height * 0.18))
        left = max(0, rx + x - padding_x)
        top = max(0, ry + y - padding_y)
        padded_right = min(width, rx + x + component_width + padding_x)
        padded_bottom = min(height, ry + y + component_height + padding_y)
        boxes.append((left, top, padded_right - left, padded_bottom - top))
    boxes.sort(key=lambda box: box[0])
    return boxes


def _read_battle_scene_model(
    img: np.ndarray,
    strip_region: Optional[dict],
) -> tuple[Optional[tuple[int, int]], dict]:
    diagnostics: dict = {"candidates": [], "splitAt": None, "failReason": None}
    if strip_region is None:
        diagnostics["failReason"] = "anchor_unavailable"
        return None, diagnostics

    candidates: list[dict] = []
    for x, y, width, height in _battle_hud_digit_components(img, strip_region):
        prediction = get_digit_classifier().predict(img[y : y + height, x : x + width])
        record = {
            "x": x,
            "y": y,
            "w": width,
            "h": height,
            "label": prediction.label,
            "confidence": prediction.confidence,
            "margin": prediction.margin,
            "accepted": prediction.accepted,
        }
        diagnostics["candidates"].append(record)
        if prediction.digit is not None:
            candidates.append({**record, "digit": prediction.digit})

    if len(candidates) < 2:
        diagnostics["failReason"] = "fewer_than_two_digits"
        return None, diagnostics

    average_width = sum(float(candidate["w"]) for candidate in candidates) / len(candidates)
    best_gap = float("-inf")
    split_at = -1
    for index in range(len(candidates) - 1):
        gap = float(candidates[index + 1]["x"]) - (
            float(candidates[index]["x"]) + float(candidates[index]["w"])
        )
        if gap > best_gap:
            best_gap = gap
            split_at = index + 1
    diagnostics["bestGap"] = best_gap
    diagnostics["averageWidth"] = average_width
    diagnostics["splitAt"] = split_at if split_at >= 1 else None
    if split_at < 1 or best_gap < average_width * 0.5:
        diagnostics["failReason"] = "no_separator_gap"
        return None, diagnostics

    left = candidates[:split_at]
    right = candidates[split_at:]
    scene = int("".join(str(candidate["digit"]) for candidate in left))
    total = int("".join(str(candidate["digit"]) for candidate in right))
    if not (1 <= scene <= total):
        diagnostics["failReason"] = "invalid_scene_range"
        return None, diagnostics
    return (scene, total), diagnostics


def _format_optional_scene(value: Optional[tuple[int, int]]) -> str:
    return "未识别" if value is None else f"{value[0]}/{value[1]}"


def _read_battle_scene_digit(
    img: np.ndarray, region: dict, debug: bool = False
) -> dict:
    from mash_cv import cv as _runtime

    if _runtime._digit_recognition_mode == "disabled":
        return _read_battle_scene_legacy(img, region, debug)

    legacy = _read_battle_scene_legacy(img, region, True)
    legacy_value = (
        (int(legacy["scene"]), int(legacy["total"]))
        if legacy.get("scene") is not None and legacy.get("total") is not None
        else None
    )
    strip_region = (legacy.get("diagnostics") or {}).get("stripRegion")
    model_value, model_diagnostics = _read_battle_scene_model(img, strip_region)

    choice = select_recognition(legacy_value, model_value, _runtime._digit_recognition_mode)
    if choice.mismatch:
        message = (
            "图像识别影子模式不一致：战斗场次 "
            f"现有={_format_optional_scene(legacy_value)}，"
            f"模型={_format_optional_scene(model_value)}"
        )
        result: dict = {"scene": None, "total": None, "error": message}
    else:
        selected = choice.value
        result = {
            "scene": selected[0] if selected is not None else None,
            "total": selected[1] if selected is not None else None,
        }
    if debug:
        result["diagnostics"] = legacy.get("diagnostics")
        result["modelDiagnostics"] = model_diagnostics
        result["digitRecognitionMode"] = _runtime._digit_recognition_mode
    return result


def _read_battle_scene(
    img: np.ndarray, region: dict, debug: bool = False
) -> dict:
    from mash_cv import cv as _runtime

    if _runtime._sequence_recognition_mode == "disabled":
        return _read_battle_scene_digit(img, region, debug)

    baseline = _read_battle_scene_digit(img, region, True)
    # A sequence crop outside Battle can still look like digits. Keep the
    # existing BATTLE anchor as the screen-presence gate.
    diagnostics = baseline.get("diagnostics") or {}
    if baseline.get("error") or diagnostics.get("anchorBox") is None:
        if not debug:
            baseline.pop("diagnostics", None)
            baseline.pop("modelDiagnostics", None)
        return baseline

    prediction = _predict_sequence_in_region(
        img, BATTLE_SEQUENCE_REGIONS["battle_progress"][0]
    )
    value = decode_battle_progress(prediction)
    baseline_value = (
        (int(baseline["scene"]), int(baseline["total"]))
        if baseline.get("scene") is not None and baseline.get("total") is not None
        else None
    )
    choice = select_recognition(baseline_value, value, _runtime._sequence_recognition_mode)
    if choice.mismatch:
        result = {
            "scene": None,
            "total": None,
            "error": (
                "CNN-CTC 影子模式不一致：战斗场次 "
                f"现有={_format_optional_scene(baseline_value)}，"
                f"模型={_format_optional_scene(value)} "
                f"(原始={prediction.value or '未识别'}, 置信度={prediction.confidence:.3f})"
            ),
        }
    else:
        selected = choice.value
        result = {
            "scene": selected[0] if selected is not None else None,
            "total": selected[1] if selected is not None else None,
        }
    if debug:
        result["diagnostics"] = diagnostics
        if "modelDiagnostics" in baseline:
            result["modelDiagnostics"] = baseline["modelDiagnostics"]
        result["sequenceDiagnostics"] = {
            "value": prediction.value,
            "confidence": prediction.confidence,
            "accepted": prediction.accepted,
        }
        result["sequenceRecognitionMode"] = _runtime._sequence_recognition_mode
    return result


def _predict_digit_in_region(img: np.ndarray, region: dict) -> DigitPrediction:
    height, width = img.shape[:2]
    x = max(0, min(width - 1, round(float(region["x"]) * width)))
    y = max(0, min(height - 1, round(float(region["y"]) * height)))
    right = max(x + 1, min(width, round((float(region["x"]) + float(region["w"])) * width)))
    bottom = max(y + 1, min(height, round((float(region["y"]) + float(region["h"])) * height)))
    return get_digit_classifier().predict(img[y:bottom, x:right])


def _predict_sequence_in_region(img: np.ndarray, region: dict) -> SequencePrediction:
    height, width = img.shape[:2]
    x = max(0, min(width - 1, round(float(region["x"]) * width)))
    y = max(0, min(height - 1, round(float(region["y"]) * height)))
    right = max(x + 1, min(width, round((float(region["x"]) + float(region["w"])) * width)))
    bottom = max(y + 1, min(height, round((float(region["y"]) + float(region["h"])) * height)))
    return get_sequence_classifier().predict(img[y:bottom, x:right])


def _model_digit_label(prediction: DigitPrediction) -> str:
    return str(prediction.digit) if prediction.digit is not None else "未识别"


def _read_turn_count_model_label(img: np.ndarray) -> str:
    digits: list[str] = []
    for x, y, width, height in _battle_hud_digit_components(
        img,
        TURN_COUNT_DIGIT_REGION,
    ):
        prediction = get_digit_classifier().predict(img[y : y + height, x : x + width])
        if prediction.digit is not None:
            digits.append(str(prediction.digit))
    return "".join(digits) if digits else "未识别"


def _format_shadow_battle_digit_summary(
    turn_count: str,
    gauge_digits: list[list[str]],
) -> str:
    gauges = "；".join(
        f"宝具{index + 1}[百={digits[0]} 十={digits[1]} 个={digits[2]}]"
        for index, digits in enumerate(gauge_digits)
        if len(digits) == 3
    )
    return f"影子模式数字验证：回合={turn_count}；{gauges}"
