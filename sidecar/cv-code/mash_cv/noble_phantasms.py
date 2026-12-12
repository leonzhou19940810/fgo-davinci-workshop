"""Noble Phantasm card readiness and gauge recognition.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from mash_cv.battle_digit_policy import compare_np_sequence
from mash_cv.battle_digit_policy import decode_np_gauge
from mash_cv.digit_classifier import DigitPrediction
from mash_cv.digit_classifier import get_digit_classifier
from mash_cv.digit_regions import BATTLE_SEQUENCE_REGIONS
from mash_cv.digit_regions import DEFAULT_NP_GAUGE_DIGIT_REGIONS
from mash_cv.digit_regions import DEFAULT_NP_GAUGE_DIGIT_SLOT_REGIONS
from mash_cv.sequence_classifier import SequencePrediction
from typing import Optional
import cv2
import numpy as np
import sys
from mash_cv import battle_digits as _battle_digits
from mash_cv import recognition_geometry as _recognition_geometry
from mash_cv.battle_layout import (
    NP_CANNY_HIGH,
    NP_CANNY_LOW,
    NP_EMPTY_EDGE_HINT,
    NP_GAUGE_GLOW_H,
    NP_GAUGE_GLOW_OFFSET_X,
    NP_GAUGE_GLOW_OFFSET_Y,
    NP_GAUGE_GLOW_READY_THRESHOLD,
    NP_GAUGE_GLOW_W,
    NP_GAUGE_HUNDREDS_GLYPH_HEIGHT_RATIOS,
    NP_GAUGE_HUNDREDS_TEMPLATE_MIN_SCORE,
    NP_READY_BASELINE_RATIO,
    NP_READY_BRIGHT_MIN,
    NP_READY_EDGE_HIGH,
    NP_READY_EDGE_LOW,
    NP_READY_STD_BGR,
)


def _np_gauge_digit_slot_visible(img: np.ndarray, region: dict) -> bool:
    """Return whether one fixed NP-gauge digit slot contains a digit body."""
    h, w = img.shape[:2]
    rx = max(0, int(round(region["x"] * w)))
    ry = max(0, int(round(region["y"] * h)))
    rw = max(1, min(int(round(region["w"] * w)), w - rx))
    rh = max(1, min(int(round(region["h"] * h)), h - ry))
    roi = img[ry : ry + rh, rx : rx + rw]
    if roi.size == 0:
        return False

    gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    min_width = max(2, int(rw * 0.07))
    min_height = max(10, int(rh * 0.45))
    max_height = max(min_height, int(rh * 1.05))
    min_area = max(18, int(rw * rh * 0.065))
    max_area = int(rw * rh * 0.75)
    max_top_y = int(rh * 0.42)
    min_bottom_y = int(rh * 0.45)

    for threshold in (100, 120, 140, 160):
        mask = cv2.inRange(gray, threshold, 255)
        count, _labels, stats, _centroids = cv2.connectedComponentsWithStats(mask, 8)
        for idx in range(1, count):
            x, y, cw, ch, area = [int(v) for v in stats[idx]]
            if cw < min_width:
                continue
            if ch < min_height or ch > max_height:
                continue
            if area < min_area or area > max_area:
                continue
            if y > max_top_y:
                continue
            if y + ch < min_bottom_y:
                continue
            return True
    return False


def _np_gauge_hundreds_slot_visible_legacy(img: np.ndarray, region: dict) -> bool:
    if not _np_gauge_digit_slot_visible(img, region):
        return False

    template_refs = _battle_digits._load_crit_digit_templates("digit/digit_", "")

    digit, score = _battle_digits._best_crit_digit_in_region(
        img, region, template_refs,
        glyph_height_ratios=NP_GAUGE_HUNDREDS_GLYPH_HEIGHT_RATIOS,
    )
    return (
        digit is not None
        and 1 <= digit <= 5
        and score >= NP_GAUGE_HUNDREDS_TEMPLATE_MIN_SCORE
    )


def _np_gauge_hundreds_slot_visible_model(
    img: np.ndarray, region: dict
) -> tuple[Optional[bool], DigitPrediction]:
    prediction = _battle_digits._predict_digit_in_region(img, region)
    if prediction.digit is not None:
        return prediction.digit in (1, 2, 3), prediction
    classifier = get_digit_classifier()
    confidently_invalid = (
        prediction.label == classifier.invalid_label
        and prediction.confidence >= classifier.minimum_confidence
        and prediction.margin >= classifier.minimum_margin
    )
    return (False if confidently_invalid else None), prediction


def _np_gauge_hundreds_slot_visible(
    img: np.ndarray, region: dict
) -> Optional[bool]:
    from mash_cv import cv as _runtime

    visible, _prediction, mismatch = _np_gauge_hundreds_slot_read(img, region)
    if mismatch is not None:
        raise _runtime.DigitRecognitionMismatch(mismatch)
    return visible


def _np_gauge_hundreds_slot_read(
    img: np.ndarray, region: dict
) -> tuple[Optional[bool], Optional[DigitPrediction], Optional[str]]:
    from mash_cv import cv as _runtime

    legacy = _np_gauge_hundreds_slot_visible_legacy(img, region)
    if _runtime._digit_recognition_mode == "disabled":
        return legacy, None, None

    model, prediction = _np_gauge_hundreds_slot_visible_model(img, region)
    if _runtime._digit_recognition_mode == "shadow" and model != legacy:
        return model, prediction, (
            "图像识别影子模式不一致：宝具百位 "
            f"现有={'有' if legacy else '无'}，"
            f"模型={'未识别' if model is None else '有' if model else '无'} "
            f"(类别={prediction.label}, 置信度={prediction.confidence:.3f}, "
            f"差值={prediction.margin:.3f})"
        )
    return model, prediction, None


def _np_gauge_glow_region(region: dict) -> dict:
    return {
        "x": region["x"] + NP_GAUGE_GLOW_OFFSET_X,
        "y": region["y"] + NP_GAUGE_GLOW_OFFSET_Y,
        "w": NP_GAUGE_GLOW_W,
        "h": NP_GAUGE_GLOW_H,
    }


def _np_gauge_glow_score(img: np.ndarray, region: dict) -> Optional[float]:
    h, w = img.shape[:2]
    rx = max(0, int(round(region["x"] * w)))
    ry = max(0, int(round(region["y"] * h)))
    if rx >= w or ry >= h:
        return None
    rw = max(1, min(int(round(region["w"] * w)), w - rx))
    rh = max(1, min(int(round(region["h"] * h)), h - ry))
    roi = img[ry : ry + rh, rx : rx + rw]
    if roi.size == 0:
        return None

    gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    return float(gray.mean() / 255.0)


def _read_np_gauge_digit_count(
    img: np.ndarray,
    region: dict,
    hundreds_visible: Optional[bool],
) -> Optional[int]:
    """Return the stable two- or three-digit shape of one NP gauge.

    The bottom gauge uses fixed right-aligned digit slots. Values below
    100 populate tens + ones, while 100% and overcharge values also populate
    the hundreds slot. Any partial or contradictory pattern is reported as
    unknown so the runner can retry after transient overlays disappear.
    """
    digit_regions = [
        _recognition_geometry._child_norm_rect(region, digit_region)
        for digit_region in DEFAULT_NP_GAUGE_DIGIT_SLOT_REGIONS
    ]
    digits = [
        hundreds_visible,
        _np_gauge_digit_slot_visible(img, digit_regions[1]),
        _np_gauge_digit_slot_visible(img, digit_regions[2]),
    ]
    if all(digits):
        return 3
    if not digits[0] and digits[1] and digits[2]:
        return 2
    return None


def _decide_np_card_ready(
    edge_fracs: list[float],
    std_bgrs: list[float],
    bright_fracs: Optional[list[float]] = None,
    edge_threshold: float | None = None,
) -> tuple[list[bool], float]:
    if edge_threshold is not None:
        return ([e >= edge_threshold for e in edge_fracs], edge_threshold)

    if not edge_fracs:
        return ([], NP_READY_EDGE_HIGH)
    if bright_fracs is None:
        bright_fracs = [1.0 for _ in edge_fracs]

    baseline = min(edge_fracs)
    if baseline < NP_EMPTY_EDGE_HINT:
        edge_thr = max(NP_READY_EDGE_LOW, baseline * NP_READY_BASELINE_RATIO)
    else:
        edge_thr = NP_READY_EDGE_HIGH

    flags = [
        ((e >= edge_thr) or (s >= NP_READY_STD_BGR))
        and (b >= NP_READY_BRIGHT_MIN)
        for e, s, b in zip(edge_fracs, std_bgrs, bright_fracs)
    ]
    return (flags, edge_thr)


def _find_noble_phantasms(
    img: np.ndarray,
    np_regions: list[dict],
    np_gauge_regions: Optional[list[dict]] = None,
    include_digit_model_debug: bool = False,
    include_sequence_recognition: bool = False,
) -> dict:
    """Measure each fixed NP slot for the runner's chosen readiness rule.

    The default ``ready`` flag represents the gauge glow. Battle HUD reads
    also use the full percentage to populate ``gaugeHundredsVisible`` for
    pre-attack sampling, with fixed-slot recognition as the fallback.
    """
    from mash_cv import cv as _runtime

    h, w = img.shape[:2]
    if h == 0 or w == 0 or not np_regions:
        return {"slots": [], "edgeThreshold": 0.0}

    gauge_regions = np_gauge_regions or list(DEFAULT_NP_GAUGE_DIGIT_REGIONS)

    measurements: list[tuple[int, int, int, int, float, float, float]] = []
    for region in np_regions:
        sx, sy, sw, sh = _recognition_geometry._slot_to_pixels(region, w, h)
        roi = img[sy : sy + sh, sx : sx + sw]
        if roi.size == 0:
            edge_frac = 0.0
            std_bgr = 0.0
            bright_frac = 0.0
        else:
            gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
            edges = cv2.Canny(gray, NP_CANNY_LOW, NP_CANNY_HIGH)
            edge_frac = float((edges > 0).mean())
            std_bgr = float(roi.std())
            bright_frac = float((gray > 200).mean())
        measurements.append((sx, sy, sw, sh, edge_frac, std_bgr, bright_frac))

    edge_fracs = [m[4] for m in measurements]
    std_bgrs = [m[5] for m in measurements]
    bright_fracs = [m[6] for m in measurements]
    card_ready_flags, edge_thr = _decide_np_card_ready(
        edge_fracs, std_bgrs, bright_fracs, None
    )

    sequence_mode = _runtime._sequence_recognition_mode if include_sequence_recognition else "disabled"
    sequence_debug = sequence_mode != "disabled" or include_digit_model_debug
    prefer_sequence = (
        include_sequence_recognition
        and sequence_mode == "disabled"
        and _runtime._digit_recognition_mode == "disabled"
    )
    collect_model_digits = (
        _runtime._digit_recognition_mode == "shadow"
        or sequence_mode == "shadow"
        or include_digit_model_debug
    )
    gauge_sequences: list[SequencePrediction] = []
    if prefer_sequence or sequence_debug:
        gauge_count = min(len(measurements), len(gauge_regions))
        try:
            gauge_sequences = [
                _battle_digits._predict_sequence_in_region(img, region)
                for region in BATTLE_SEQUENCE_REGIONS["np_gauge"][:gauge_count]
            ]
        except (OSError, ValueError, RuntimeError, cv2.error) as error:
            if not prefer_sequence or sequence_debug:
                raise
            print(
                f"[mash-cv] NP sequence recognition failed; using fixed digit slots: {error}",
                file=sys.stderr,
            )
    slots: list[dict] = []
    shadow_turn_count = (
        _battle_digits._read_turn_count_model_label(img)
        if collect_model_digits
        else None
    )
    sequence_turn = (
        _battle_digits._predict_sequence_in_region(img, BATTLE_SEQUENCE_REGIONS["turn_count"][0])
        if sequence_debug
        else None
    )
    shadow_gauge_digit_labels: list[list[str]] = []
    shadow_mismatches: list[str] = []
    for slot, (measurement, card_ready) in enumerate(zip(measurements, card_ready_flags)):
        sx, sy, sw, sh, edge_frac, std_bgr, _bright_frac = measurement
        gauge_digit_count: Optional[int] = None
        gauge_hundreds_visible: Optional[bool] = None
        gauge_digit_model_labels: Optional[list[str]] = None
        gauge_sequence = gauge_sequences[slot] if slot < len(gauge_sequences) else None
        gauge_candidate = decode_np_gauge(gauge_sequence) if gauge_sequence is not None else None
        use_sequence = gauge_candidate is not None and (
            sequence_mode == "enabled" or (prefer_sequence and gauge_candidate.usable)
        )
        gauge_region = None
        if slot < len(gauge_regions):
            gauge_region = gauge_regions[slot]
            if not use_sequence or collect_model_digits:
                digit_regions = [
                    _recognition_geometry._child_norm_rect(gauge_region, digit_region)
                    for digit_region in DEFAULT_NP_GAUGE_DIGIT_SLOT_REGIONS
                ]
                gauge_hundreds_visible, prediction, mismatch = (
                    _np_gauge_hundreds_slot_read(img, digit_regions[0])
                )
                if collect_model_digits:
                    if prediction is None:
                        prediction = _battle_digits._predict_digit_in_region(img, digit_regions[0])
                    gauge_digit_model_labels = [
                        _battle_digits._model_digit_label(prediction),
                        _battle_digits._model_digit_label(_battle_digits._predict_digit_in_region(img, digit_regions[1])),
                        _battle_digits._model_digit_label(_battle_digits._predict_digit_in_region(img, digit_regions[2])),
                    ]
                    shadow_gauge_digit_labels.append(gauge_digit_model_labels)
                if mismatch is not None:
                    shadow_mismatches.append(f"槽位{slot + 1}: {mismatch}")

            if use_sequence:
                gauge_hundreds_visible = gauge_candidate.hundreds_visible
                gauge_digit_count = gauge_candidate.digit_count
            else:
                gauge_digit_count = _read_np_gauge_digit_count(
                    img, gauge_region, gauge_hundreds_visible,
                )

            if sequence_mode == "shadow" and gauge_candidate is not None:
                comparison = compare_np_sequence(
                    gauge_digit_model_labels, gauge_hundreds_visible, gauge_candidate,
                )
                if comparison.mismatch_kind == "full":
                    shadow_mismatches.append(
                        f"槽位{slot + 1}: CNN-CTC 影子模式不一致：宝具完整数字 "
                        f"单字={comparison.single_value}，序列={gauge_candidate.value or '未识别'} "
                        f"(置信度={gauge_sequence.confidence:.3f})"
                    )
                elif comparison.mismatch_kind == "hundreds":
                    shadow_mismatches.append(
                        f"槽位{slot + 1}: CNN-CTC 影子模式不一致：宝具百位 "
                        f"现有={gauge_hundreds_visible}，序列={gauge_candidate.hundreds_visible} "
                        f"(原始={gauge_sequence.value or '未识别'}, "
                        f"置信度={gauge_sequence.confidence:.3f})"
                    )
        glow_region = _np_gauge_glow_region(gauge_region) if gauge_region else None
        glow_score = (
            _np_gauge_glow_score(img, glow_region)
            if glow_region is not None
            else None
        )
        glow_ready = (
            glow_score >= NP_GAUGE_GLOW_READY_THRESHOLD
            if glow_score is not None
            else None
        )
        slots.append({
            "slot": slot,
            "cardRegion": {
                "x": sx / w,
                "y": sy / h,
                "w": sw / w,
                "h": sh / h,
            },
            "ready": bool(glow_ready),
            "edgeFrac": edge_frac,
            "stdBgr": std_bgr,
            "edgeThreshold": edge_thr,
            "cardReady": bool(card_ready),
            "readySource": "glow" if glow_ready is not None else "unknown",
            "gaugeDigitCount": gauge_digit_count,
            "gaugeHundredsVisible": gauge_hundreds_visible,
            "gaugeDigitModelLabels": gauge_digit_model_labels,
            "turnCountModelLabel": shadow_turn_count,
            "gaugeSequenceValue": gauge_sequence.value if gauge_sequence else None,
            "gaugeSequenceConfidence": gauge_sequence.confidence if gauge_sequence else None,
            "gaugeSequenceAccepted": gauge_candidate.usable if gauge_candidate is not None else None,
            "turnSequenceValue": sequence_turn.value if sequence_turn else None,
            "turnSequenceConfidence": sequence_turn.confidence if sequence_turn else None,
            "turnSequenceAccepted": sequence_turn.accepted if sequence_turn else None,
            "gaugeRegion": gauge_region,
            "npGlowRegion": glow_region,
            "npGlowScore": glow_score,
            "npGlowReady": glow_ready,
        })

    if shadow_mismatches:
        summary = _battle_digits._format_shadow_battle_digit_summary(
            shadow_turn_count or "未识别",
            shadow_gauge_digit_labels,
        )
        if gauge_sequences:
            sequence_summary = "；".join(
                f"宝具{slot['slot'] + 1}={slot['gaugeSequenceValue'] or '未识别'}"
                f"({slot['gaugeSequenceConfidence'] or 0.0:.3f}"
                f"{' 已接受' if slot['gaugeSequenceAccepted'] else ' 拒绝'})"
                for slot in slots
            )
            summary += (
                f"；CNN-CTC 数字验证：回合="
                f"{sequence_turn.value if sequence_turn and sequence_turn.value else '未识别'}"
                f"；{sequence_summary}"
            )
        return {
            "slots": [],
            "edgeThreshold": edge_thr,
            "error": summary + "；" + "；".join(shadow_mismatches),
        }

    return {"slots": slots, "edgeThreshold": edge_thr}
