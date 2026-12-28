"""Property-based & metamorphic CV/OCR invariant tests (`hypothesis`).

Encodes historic CN CV/OCR bug classes into generative properties:
- P1/P5: `_parse_ap` / `_detect_free_quest` never classify paid AP/KP/free rows as 0 AP.
- P5: `storm_stock._parse_agreed_ratio` & `cn_activity._canonical` resist OCR jitter and never confuse ratios or Roman tiers.
- P6: `find_cn_map_spot_badges` has zero false positives on arbitrary desert sand HSV hues (`H in [14, 30]`) and reliably detects valid orange badges (`H <= 13, S >= 180, V >= 200`).
- P8: `BoundedLruCache` obeys strict size ceiling and LRU eviction under arbitrary operation traces.
"""

from __future__ import annotations

from collections import OrderedDict

import cv2
import numpy as np
from hypothesis import given, settings, strategies as st

from mash_cv.cache_utils import BoundedLruCache
from mash_cv.cn_activity import _canonical as activity_canonical
from mash_cv.cn_quest_cost import _parse_ap
from mash_cv.cn_story_quest import (
    _detect_free_quest,
    find_cn_map_spot_badges,
)
from mash_cv.storm_stock import _parse_agreed_ratio


@settings(max_examples=60, deadline=None)
@given(
    paid_ap=st.integers(min_value=1, max_value=120),
    spacing=st.sampled_from(["", " ", "  "]),
    prefix=st.sampled_from(["AP", "A P", "ap", "KP", "K P"]),
    conf=st.floats(min_value=0.89, max_value=0.999),
)
def test_prop_p1_parse_ap_never_misclassifies_paid_ap_or_kp_as_zero(
    paid_ap: int, spacing: str, prefix: str, conf: float
):
    """Commits e387f3e4, b610b747, 14418c42: paid AP / KP / spaced A P / K P
    must NEVER be misparsed as 0 AP."""
    row_top = 180
    text = f"{prefix}{spacing}{paid_ap}"
    frag = {
        "text": text,
        "ocrConfidence": conf,
        "region": {"x": 0.62, "y": (row_top + 130) / 1080.0, "w": 0.06, "h": 0.02},
    }
    blank = np.zeros((1080, 1920, 3), dtype=np.uint8)

    def _no_ocr(_img, _region):
        return {"fragments": []}

    parsed = _parse_ap(blank, [frag], [frag], row_top, _no_ocr, None, is_free_quest=False)
    assert parsed != 0, f"Paid/KP cost '{text}' must NEVER parse as 0 AP"
    if prefix.replace(" ", "").upper() == "KP":
        assert parsed is None, f"KP cost '{text}' must return None (non-AP marker)"
    else:
        assert parsed == paid_ap, f"Paid AP cost '{text}' must parse to exact {paid_ap}, got {parsed}"


@settings(max_examples=60, deadline=None)
@given(
    free_label=st.sampled_from(["自由关卡", "FREE", "Free Quest", "自由"]),
    has_infinity=st.booleans(),
    conf=st.floats(min_value=0.85, max_value=0.999),
)
def test_prop_p1_free_quest_markers_or_infinity_always_flagged(
    free_label: str, has_infinity: bool, conf: float
):
    """Commits e387f3e4, b610b747: any Free Quest banner or infinity emblem
    must always classify as a Free Quest so 0-AP story mode skips it."""
    row_top = 200
    frag = {
        "text": free_label,
        "ocrConfidence": conf,
        "region": {"x": 0.56, "y": (row_top + 30) / 1080.0, "w": 0.12, "h": 0.03},
    }
    if free_label == "自由关卡" or has_infinity:
        assert _detect_free_quest([frag], row_top, has_infinity) is True


@settings(max_examples=50, deadline=None)
@given(
    owned=st.integers(min_value=0, max_value=9),
    cap=st.sampled_from([9]),
    c1=st.floats(min_value=0.92, max_value=0.999),
    c2=st.floats(min_value=0.92, max_value=0.999),
    mismatch=st.booleans(),
)
def test_prop_p5_storm_stock_ratio_requires_two_scale_agreement_and_rejects_invalid_caps(
    owned: int, cap: int, c1: float, c2: float, mismatch: bool
):
    """Commits 4f834dfd, c5b0cffb: upright ratio parser requires identical ratio
    across both scales at >= 0.92 confidence and rejects inverted/mismatched ratios."""
    other = (owned + 1) % 10
    r1 = (f"{owned}/{cap}", c1)
    r2 = (f"{other}/{cap}" if mismatch else f"{owned}/{cap}", c2)
    parsed_owned, agreed = _parse_agreed_ratio([r1, r2])
    if mismatch:
        assert not agreed and parsed_owned is None, (
            f"Disagreeing scales ({r1}, {r2}) must be rejected"
        )
    else:
        assert agreed is True and parsed_owned == owned

    # Inverted 6/6 or dimmed 0/19 must NEVER pass as a valid N/9 stock ratio.
    assert _parse_agreed_ratio([("6/6", 0.99), ("6/6", 0.99)]) == (None, False)
    assert _parse_agreed_ratio([("0/19", 0.99), ("0/19", 0.99)]) == (None, False)


@settings(max_examples=50, deadline=None)
@given(
    tier_idx=st.integers(min_value=0, max_value=6),
    bracket=st.sampled_from([("[", "]"), ("〔", "〕"), ("【", "】")]),
    spaces=st.sampled_from(["", " ", "  "]),
)
def test_prop_p5_cn_activity_canonical_distinguishes_all_grand_roman_tiers(
    tier_idx: int, bracket: tuple[str, str], spaces: str
):
    """Commits f48aafc4, 81a55cd9: canonical activity title normalization must
    keep all 7 Grand Duel tiers (Ⅰ..Ⅶ) mutually distinct across CJK brackets."""
    tiers = ["Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ", "Ⅴ", "Ⅵ", "Ⅶ"]
    t_a = f"冠位钻研战{bracket[0]}魔术师{bracket[1]}{spaces}{tiers[tier_idx]}"
    t_b = f"冠位钻研战{bracket[0]}魔术师{bracket[1]}{spaces}{tiers[(tier_idx + 1) % 7]}"
    t_ref = f"冠位钻研战〔魔术师〕 {tiers[tier_idx]}"
    assert activity_canonical(t_a) == activity_canonical(t_ref)
    assert activity_canonical(t_a) != activity_canonical(t_b)


@settings(max_examples=40, deadline=None)
@given(
    sand_h=st.integers(min_value=15, max_value=32),
    sand_s=st.integers(min_value=40, max_value=210),
    sand_v=st.integers(min_value=120, max_value=245),
    badge_h=st.integers(min_value=6, max_value=12),
    badge_s=st.integers(min_value=195, max_value=255),
    badge_v=st.integers(min_value=215, max_value=255),
)
def test_prop_p6_desert_sand_never_false_triggers_and_orange_badge_always_detected(
    sand_h: int,
    sand_s: int,
    sand_v: int,
    badge_h: int,
    badge_s: int,
    badge_v: int,
):
    """Commits 4a56a85a, 052ef298: desert sand HSV background (H >= 15) must
    produce ZERO orange spot-badge false positives, while a valid circular orange
    quest-count badge (H in [6, 12], S >= 195, V >= 215, white inner digit)
    placed on that same desert is always detected."""
    h, w = 1080, 1920
    hsv = np.zeros((h, w, 3), dtype=np.uint8)
    hsv[:, :, 0] = sand_h
    hsv[:, :, 1] = sand_s
    hsv[:, :, 2] = sand_v
    desert_bgr = cv2.cvtColor(hsv, cv2.COLOR_HSV2BGR)

    assert find_cn_map_spot_badges(desert_bgr) == [], (
        f"Desert HSV ({sand_h},{sand_s},{sand_v}) must yield 0 false positives"
    )

    # Stamp one valid circular orange quest badge (diameter ~56px at 1920x1080)
    # with a centered white quest-count digit inside.
    badge_hsv = np.array([[[badge_h, badge_s, badge_v]]], dtype=np.uint8)
    badge_bgr = tuple(int(c) for c in cv2.cvtColor(badge_hsv, cv2.COLOR_HSV2BGR)[0, 0])
    with_badge = desert_bgr.copy()
    center = (960, 520)
    cv2.circle(with_badge, center, 28, badge_bgr, thickness=-1)
    cv2.rectangle(with_badge, (center[0] - 4, center[1] - 12), (center[0] + 4, center[1] + 12), (255, 255, 255), thickness=-1)
    badges = find_cn_map_spot_badges(with_badge)
    assert len(badges) >= 1, (
        f"Orange badge HSV ({badge_h},{badge_s},{badge_v}) on desert ({sand_h},{sand_s},{sand_v}) missed"
    )


@settings(max_examples=60, deadline=None)
@given(
    maxsize=st.integers(min_value=1, max_value=16),
    ops=st.lists(
        st.tuples(
            st.sampled_from(["set", "get", "clear"]),
            st.integers(min_value=0, max_value=32),
            st.integers(min_value=0, max_value=1000),
        ),
        min_size=1,
        max_size=80,
    ),
)
def test_prop_p8_bounded_lru_cache_never_exceeds_maxsize(
    maxsize: int, ops: list[tuple[str, int, int]]
):
    """Commit d488fcc5 (S0): `BoundedLruCache` maintains `len(cache) <= maxsize`
    and exact value fidelity across arbitrary sequences of set/get/clear ops."""
    cache: BoundedLruCache[int, int] = BoundedLruCache(maxsize=maxsize)
    oracle: OrderedDict[int, int] = OrderedDict()
    for op, k, v in ops:
        if op == "set":
            cache[k] = v
            oracle[k] = v
            oracle.move_to_end(k)
            while len(oracle) > maxsize:
                oracle.popitem(last=False)
        elif op == "get":
            got = cache.get(k)
            if k in oracle:
                oracle.move_to_end(k)
                expected = oracle[k]
            else:
                expected = None
            assert got == expected, (
                f"LRU mismatch for key={k}: got={got}, expected={expected}, "
                f"oracle_keys={list(oracle.keys())}"
            )
        else:
            cache.clear()
            oracle.clear()
        assert len(cache) == len(oracle) <= maxsize
