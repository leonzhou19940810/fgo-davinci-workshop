"""CN story / Main Interlude quest list recognition tests across resolutions."""
import json
from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv.cn_free_quest import _template
from mash_cv.cn_story_quest import read_cn_story_list

FREE_DATA = Path(__file__).with_name("test_data") / "cn_free_quest"
INTERLUDE_CN_DATA = Path(__file__).with_name("test_data") / "screenshots" / "interlude-cn"


def _load(path: Path, size=(1920, 1080)):
    img = cv2.imread(str(path))
    assert img is not None, f"missing fixture: {path}"
    return cv2.resize(img, size, interpolation=cv2.INTER_AREA)


def _frag(text: str, x: float, y: float, w: float = 0.06, h: float = 0.032, conf: float = 0.99):
    return {
        "text": text,
        "ocrConfidence": conf,
        "region": {"x": x, "y": y, "w": w, "h": h},
    }


def _row_mock_recognizer(rows_by_top: dict[int, list[dict]], digit_reply: list[dict] | None = None):
    def recognize(_img, region):
        # Tight digit crop re-read for yellow zero ("APO").
        if region["w"] < 0.10:
            return {"fragments": digit_reply or []}
        row_top = round(region["y"] * 1080)
        closest = min(rows_by_top.keys(), key=lambda top: abs(top - row_top))
        if abs(closest - row_top) <= 30:
            return {"fragments": rows_by_top[closest]}
        return {"fragments": []}

    return recognize


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720), (2560, 1440)])
def test_free_quest_cards_are_flagged_and_never_treated_as_story(size):
    img = _load(FREE_DATA / "oc3-pending.png", size)
    rec = _row_mock_recognizer(
        {
            184: [
                _frag("幻想巡游", 0.608, 0.192),
                _frag("Free", 0.498, 0.197, 0.09, 0.09),
                _frag("Quest", 0.505, 0.262, 0.09, 0.06),
                _frag("APO", 0.613, 0.292, 0.037, 0.036, conf=0.974),
                _frag("首次报酬", 0.863, 0.224),
            ]
        },
        digit_reply=[_frag("0", 0.638, 0.292, 0.02, 0.036, conf=0.989)],
    )
    view = read_cn_story_list(img, rec)
    assert len(view["rows"]) == 1
    row = view["rows"][0]
    assert row["title"] == "幻想巡游"
    assert row["isFreeQuest"] is True
    assert row["ap"] == 0
    assert (row["progress"], row["total"]) == (0, 2)


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720), (2560, 1440)])
def test_restricted_story_list_reads_variable_phases_zero_ap_and_restriction(size):
    img = _load(INTERLUDE_CN_DATA / "restricted-list.jpg", size)
    rec = _row_mock_recognizer(
        {
            167: [
                _frag("虽然只是如果", 0.608, 0.176),
                _frag("APO", 0.613, 0.277, 0.037, 0.035, conf=0.982),
            ],
            448: [
                _frag("午后迦勒底畅所欲言雏罂", 0.607, 0.436),
                _frag("APO", 0.613, 0.536, 0.038, 0.036, conf=0.982),
                _frag("编制需符合要求", 0.498, 0.558, 0.10, 0.031, conf=1.0),
            ],
            730: [
                _frag("绳锯木断，水滴石穿", 0.607, 0.697),
                _frag("APO", 0.613, 0.797, 0.038, 0.036, conf=0.981),
            ],
        },
        digit_reply=[
            _frag("0", 0.638, 0.277, 0.02, 0.035, conf=0.981),
            _frag("0", 0.638, 0.536, 0.02, 0.036, conf=0.981),
            _frag("0", 0.638, 0.797, 0.02, 0.036, conf=0.981),
        ],
    )
    view = read_cn_story_list(img, rec)
    assert len(view["rows"]) == 3
    assert [(r["progress"], r["total"]) for r in view["rows"]] == [(0, 1), (0, 3), (0, 2)]
    assert [r["restricted"] for r in view["rows"]] == [False, True, False]
    assert [r["isFreeQuest"] for r in view["rows"]] == [False, False, False]
    assert [r["ap"] for r in view["rows"]] == [0, 0, 0]
    assert [r["cleared"] for r in view["rows"]] == [False, False, False]


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720), (2560, 1440)])
def test_mixed_map_separates_in_progress_story_row_from_completed_free_quest(size):
    img = _load(INTERLUDE_CN_DATA / "returned.jpg", size)
    rec = _row_mock_recognizer(
        {
            175: [
                _frag("战斗的理由", 0.607, 0.182),
                _frag("APO", 0.613, 0.283, 0.039, 0.036, conf=0.989),
            ],
            456: [
                _frag("宅邸残迹", 0.607, 0.443),
                _frag("自由关卡", 0.612, 0.488, 0.047, 0.024, conf=1.0),
                _frag("AP3", 0.613, 0.544, 0.039, 0.036, conf=1.0),
                _frag("已获取", 0.860, 0.518, 0.064, 0.049, conf=0.996),
                _frag("-完成-", 0.509, 0.590, 0.082, 0.051, conf=0.934),
            ],
        },
        digit_reply=[_frag("0", 0.638, 0.283, 0.02, 0.036, conf=0.978)],
    )
    view = read_cn_story_list(img, rec)
    assert len(view["rows"]) == 2
    story, free = view["rows"]
    assert story["title"] == "战斗的理由"
    assert story["isFreeQuest"] is False
    assert story["ap"] == 0
    assert (story["progress"], story["total"]) == (1, 2)
    assert story["cleared"] is False

    assert free["title"] == "宅邸残迹"
    assert free["isFreeQuest"] is True
    assert free["ap"] == 3
    assert free["cleared"] is True


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720), (2560, 1440)])
def test_five_phase_and_six_phase_story_rows_and_main_quest_label(size):
    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg", (1920, 1080))
    # Paint a 6th arrow and fill the first 2 arrows blue on the 5-phase top row (y=347).
    arrow = _template("arrow")
    h, w = arrow.shape[:2]
    gray = cv2.cvtColor(arrow, cv2.COLOR_BGR2GRAY)
    mask = (gray > 65) & (gray < 170) & (np.ptp(arrow.astype(np.int16), axis=2) < 28)
    sixth_x = round(1355 + 5 * 39.3)
    img[347 : 347 + h, sixth_x : sixth_x + w] = arrow
    for idx in (0, 1):
        ax = round(1355 + idx * 39.3)
        img[347 : 347 + h, ax : ax + w][mask] = (220, 175, 65)

    resized = cv2.resize(img, size, interpolation=cv2.INTER_AREA)
    rec = _row_mock_recognizer(
        {
            227: [
                _frag("第3节 Beach Area", 0.607, 0.232),
                _frag("Main", 0.505, 0.240),
                _frag("Quest", 0.505, 0.295),
                _frag("战斗前编队", 0.660, 0.295),
                _frag("AP 0", 0.613, 0.335, 0.039, 0.036, conf=0.99),
            ],
            790: [
                _frag("第4节 终幕", 0.607, 0.752),
                _frag("AP 5", 0.613, 0.855, 0.039, 0.036, conf=0.99),
            ],
        }
    )
    view = read_cn_story_list(resized, rec)
    assert len(view["rows"]) == 2
    first, second = view["rows"]
    assert first["isFreeQuest"] is False  # Bare "Quest" from "Main Quest" must NOT flag Free Quest.
    assert first["preBattleFormation"] is True
    assert first["ap"] == 0
    assert (first["progress"], first["total"]) == (2, 6)
    assert first["cleared"] is False

    assert second["ap"] == 5
    assert (second["progress"], second["total"]) == (0, 1)


def test_ambiguous_apo_without_confirmed_zero_digit_never_guesses_zero():
    img = _load(INTERLUDE_CN_DATA / "restricted-list.jpg")
    rec = _row_mock_recognizer(
        {
            167: [
                _frag("第1节", 0.608, 0.176),
                _frag("APO", 0.613, 0.277, 0.037, 0.035, conf=0.982),
            ],
            448: [
                _frag("第2节", 0.607, 0.436),
                _frag("APO", 0.613, 0.536, 0.038, 0.036, conf=0.982),
            ],
            730: [
                _frag("第3节", 0.607, 0.697),
                _frag("风暴罐", 0.613, 0.797, 0.050, 0.036, conf=0.99),
            ],
        },
        # Empty / low-confidence digit re-read must keep AP as None, never 0.
        digit_reply=[_frag("0", 0.638, 0.277, 0.02, 0.035, conf=0.80)],
    )
    view = read_cn_story_list(img, rec)
    assert [r["ap"] for r in view["rows"]] == [None, None, None]


def test_conflicting_reward_and_clear_markers_remain_unknown():
    img = _load(INTERLUDE_CN_DATA / "restricted-list.jpg")
    rec = _row_mock_recognizer(
        {
            167: [
                _frag("第1节", 0.608, 0.176),
                _frag("AP 0", 0.613, 0.277, 0.037, 0.035, conf=0.99),
                _frag("首次报酬", 0.860, 0.220, 0.06, 0.032, conf=0.99),
                _frag("完成", 0.510, 0.340, 0.07, 0.032, conf=0.99),
            ],
            448: [],
            730: [],
        }
    )
    view = read_cn_story_list(img, rec)
    assert view["rows"][0]["cleared"] is None


def test_find_cn_map_next_marker_detects_gold_silhouette_across_resolutions():
    from mash_cv.cn_story_quest import _cn_map_next_mask, find_cn_map_next_marker

    tmpl = _cn_map_next_mask()
    canvas = np.full((1080, 1920, 3), (120, 110, 95), dtype=np.uint8)
    # Paint the exact gold-yellow silhouette (BGR for HSV H≈25, S≈230, V≈250) at (x=880, y=260).
    h, w = tmpl.shape[:2]
    y0, x0 = 260, 880
    roi = canvas[y0 : y0 + h, x0 : x0 + w]
    roi[tmpl > 0] = (30, 210, 250)

    for size in [(1280, 720), (1920, 1080), (2560, 1440)]:
        scaled = cv2.resize(canvas, size, interpolation=cv2.INTER_AREA)
        result = find_cn_map_next_marker(scaled)
        assert result["found"] is True, f"missed at {size}: {result}"
        assert result["score"] >= 0.85
        assert abs(result["tapX"] - (x0 + w / 2) / 1920) < 0.01
        assert 0.43 <= result["tapY"] <= 0.48

    blank = np.full((1080, 1920, 3), (120, 110, 95), dtype=np.uint8)
    assert find_cn_map_next_marker(blank)["found"] is False


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720), (2560, 1440)])
def test_tinted_event_story_arrows_and_support_only_badge(size):
    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg", (1920, 1080))
    # Simulate a lavender Event Quest card (like OC3 / Dubai Main Interlude):
    # first 2 arrows filled cyan-blue, remaining 3 arrows lavender-tinted gray.
    arrow = _template("arrow")
    h, w = arrow.shape[:2]
    gray = cv2.cvtColor(arrow, cv2.COLOR_BGR2GRAY)
    mask = (gray > 65) & (gray < 170) & (np.ptp(arrow.astype(np.int16), axis=2) < 28)
    for idx in (0, 1):
        ax = round(1355 + idx * 39.3)
        img[347 : 347 + h, ax : ax + w][mask] = (248, 170, 82)
    for idx in (2, 3, 4):
        ax = round(1355 + idx * 39.3)
        img[347 : 347 + h, ax : ax + w][mask] = (149, 114, 122)

    resized = cv2.resize(img, size, interpolation=cv2.INTER_AREA)
    rec = _row_mock_recognizer(
        {
            227: [
                _frag("第1节「 Welcome To Dubai 」", 0.607, 0.232),
                _frag("Event", 0.611, 0.273, 0.057, 0.020),
                _frag("Quest", 0.677, 0.274, 0.062, 0.018),
                _frag("战斗前编队", 0.651, 0.295),
                _frag("仅限助战可出击", 0.505, 0.355, 0.085, 0.027, conf=1.0),
                _frag("APO", 0.613, 0.335, 0.037, 0.036, conf=0.99),
            ],
            790: [],
        },
        digit_reply=[_frag("0", 0.638, 0.335, 0.02, 0.036, conf=0.99)],
    )
    view = read_cn_story_list(resized, rec)
    row = view["rows"][0]
    assert row["title"] == "第1节「 Welcome To Dubai 」"
    assert row["ap"] == 0
    assert (row["progress"], row["total"]) == (2, 5)
    assert row["cleared"] is False
    assert row["restricted"] is False
    assert row["preBattleFormation"] is True
    assert row["supportOnly"] is True
    assert "仅限助战可出击" in row["evidence"]


def test_yellow_apo_uses_direct_digit_recognizer_and_zero_ap_ribbon_when_detector_empty():
    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg", (1920, 1080))
    # Paint a bright yellow digit patch inside the APO digit crop (row_top=227, y=0.335).
    y0, x0 = round(0.335 * 1080), round(0.640 * 1920)
    img[y0 : y0 + 36, x0 : x0 + 26] = (40, 225, 250)

    rec = _row_mock_recognizer(
        {
            227: [
                _frag("第1节「 Welcome To Dubai 」", 0.607, 0.232),
                _frag("APO", 0.613, 0.335, 0.037, 0.036, conf=0.98),
            ],
            790: [],
        },
        digit_reply=[],
    )
    # Without text_recognizer or zero-AP ribbon, APO remains None (never guessed).
    assert read_cn_story_list(img, rec)["rows"][0]["ap"] is None

    # With high-confidence direct digit recognition, yellow "0" resolves to 0.
    view_direct = read_cn_story_list(
        img, rec, text_recognizer=lambda crops: ([("0", 0.999)], 0.01)
    )
    assert view_direct["rows"][0]["ap"] == 0

    # Non-zero direct digit recognition returns the exact non-zero AP (never 0).
    view_nonzero = read_cn_story_list(
        img, rec, text_recognizer=lambda crops: ([("20", 0.999)], 0.01)
    )
    assert view_nonzero["rows"][0]["ap"] == 20

    # Explicit same-card `消耗AP0` ribbon corroborates `APO` when detector is empty.
    rec_ribbon = _row_mock_recognizer(
        {
            227: [
                _frag("第1节「 Welcome To Dubai 」", 0.607, 0.232),
                _frag("APO", 0.613, 0.335, 0.037, 0.036, conf=0.98),
                _frag("消耗AP0！举办期间11日", 0.733, 0.380, 0.18, 0.03, conf=0.96),
            ],
            790: [],
        },
        digit_reply=[],
    )
    assert read_cn_story_list(img, rec_ribbon)["rows"][0]["ap"] == 0


def test_locked_story_row_and_orange_map_spot_badge_detection():
    from mash_cv.cn_story_quest import find_cn_map_spot_badges

    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg", (1920, 1080))
    rec = _row_mock_recognizer(
        {
            227: [
                _frag("主线关卡第3节", 0.607, 0.232),
                _frag("幸福计数值达500以上后开放", 0.620, 0.285, 0.22, 0.032, conf=1.0),
                _frag("AP 0", 0.613, 0.335, 0.037, 0.036, conf=0.99),
            ],
            790: [],
        }
    )
    row = read_cn_story_list(img, rec)["rows"][0]
    assert row["locked"] is True
    assert "未开放" in row["evidence"]

    # Draw a synthetic FGO orange circular spot badge (1) at (1200, 420) + white digit inside.
    canvas = np.full((1080, 1920, 3), (110, 145, 195), dtype=np.uint8)
    cv2.circle(canvas, (1200, 420), 30, (255, 255, 255), -1)
    cv2.circle(canvas, (1200, 420), 27, (30, 105, 240), -1)
    cv2.putText(canvas, "1", (1190, 434), cv2.FONT_HERSHEY_SIMPLEX, 1.1, (255, 255, 255), 3)
    # Also draw a bottom-HUD badge inside y > 840 that must be ignored.
    cv2.circle(canvas, (760, 930), 27, (30, 105, 240), -1)
    cv2.putText(canvas, "8", (750, 944), cv2.FONT_HERSHEY_SIMPLEX, 1.1, (255, 255, 255), 3)

    badges = find_cn_map_spot_badges(canvas)
    assert len(badges) == 1
    assert abs(badges[0]["badgeX"] - 1200 / 1920) < 0.01
    assert abs(badges[0]["badgeY"] - 420 / 1080) < 0.01
    assert badges[0]["tapX"] < badges[0]["badgeX"]
    assert badges[0]["tapY"] > badges[0]["badgeY"]

    # Orange badge next to vivid orange desert sand (e.g. OC3 郊外的沙漠) must stay isolated.
    desert = np.full((1080, 1920, 3), (75, 140, 225), dtype=np.uint8)
    cv2.ellipse(desert, (490, 315), (75, 42), 0, 0, 360, (35, 130, 235), -1)
    cv2.circle(desert, (557, 278), 30, (255, 255, 255), -1)
    cv2.circle(desert, (557, 278), 27, (25, 100, 245), -1)
    cv2.putText(desert, "1", (547, 292), cv2.FONT_HERSHEY_SIMPLEX, 1.1, (255, 255, 255), 3)
    # Dimmer ocean-side badge (e.g. V ~ 208 on 迪拜海滩) must also be detected cleanly.
    cv2.circle(desert, (900, 420), 30, (255, 255, 255), -1)
    cv2.circle(desert, (900, 420), 27, (40, 108, 208), -1)
    cv2.putText(desert, "2", (890, 434), cv2.FONT_HERSHEY_SIMPLEX, 1.1, (255, 255, 255), 3)
    desert_badges = find_cn_map_spot_badges(desert)
    assert len(desert_badges) == 2
    assert abs(desert_badges[0]["badgeX"] - 557 / 1920) < 0.01
    assert abs(desert_badges[0]["badgeY"] - 278 / 1080) < 0.01
    assert abs(desert_badges[1]["badgeX"] - 900 / 1920) < 0.01
    assert abs(desert_badges[1]["badgeY"] - 420 / 1080) < 0.01


def test_ooku_lantern_is_an_item_cost_not_a_zero_ap_reading():
    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg", (1920, 1080))

    def ooku_recognizer(row_frags, *, header_frags=None, tight_cost_frags=None):
        def rec(_image, region):
            if region["x"] >= 0.85 and region["y"] <= 0.02:
                return {"fragments": header_frags or []}
            if region["x"] >= 0.58 and region["w"] <= 0.16:
                return {"fragments": tight_cost_frags or []}
            row_top = round(region["y"] * 1080)
            if abs(row_top - 227) < 40:
                return {"fragments": row_frags}
            return {"fragments": []}

        return rec

    ooku_header = [_frag("奥", 0.893, 0.032, 0.07, 0.096, conf=0.89)]
    ooku_tight_cost = [
        _frag("消耗", 0.611, 0.295, 0.028, 0.025, conf=0.999),
        _frag("失败时无消耗", 0.639, 0.295, 0.069, 0.028, conf=0.992),
        _frag("1", 0.630, 0.330, 0.018, 0.037, conf=0.999),
    ]

    # The tight lantern reading must survive even when the broad pass has no quantity.
    rec_ooku = ooku_recognizer(
        [
            _frag("冰冷的走廊", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
            _frag("只能选择3骑出击", 0.493, 0.355, 0.11, 0.028, conf=1.0),
        ],
        header_frags=ooku_header,
        tight_cost_frags=ooku_tight_cost,
    )
    row = read_cn_story_list(img, rec_ooku)["rows"][0]
    assert row["ap"] is None and row["itemCost"] is True
    assert "消耗活动道具" in row["evidence"]
    assert row["restricted"] is True

    # Codex blocking counterexample 1: low-confidence (0.87) AP40 alongside 0.98 失败时无消耗 MUST stay None.
    rec_low_conf_ap40 = ooku_recognizer(
        [
            _frag("某消耗关卡", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
            _frag("AP40", 0.613, 0.335, 0.05, 0.036, conf=0.87),
        ],
        header_frags=ooku_header,
        tight_cost_frags=ooku_tight_cost,
    )
    assert read_cn_story_list(img, rec_low_conf_ap40)["rows"][0]["ap"] is None

    # Codex blocking counterexample 2: low-confidence (0.87) KP alongside 0.98 失败时无消耗 MUST stay None.
    rec_low_conf_kp = ooku_recognizer(
        [
            _frag("某KP关卡", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
            _frag("KP", 0.613, 0.335, 0.05, 0.036, conf=0.87),
        ],
        header_frags=ooku_header,
        tight_cost_frags=ooku_tight_cost,
    )
    assert read_cn_story_list(img, rec_low_conf_kp)["rows"][0]["ap"] is None

    # Codex Round-2 counterexamples: spaced/split low-confidence `A P 40`, `K P`,
    # split `["A", "P", "40"]`, split `["K", "P"]`, and `AP 1` inside tight cost MUST stay None.
    for spaced_case in (
        [_frag("A P 40", 0.613, 0.335, 0.07, 0.036, conf=0.87)],
        [_frag("K P", 0.613, 0.335, 0.05, 0.036, conf=0.87)],
        [
            _frag("A", 0.610, 0.335, 0.018, 0.036, conf=0.87),
            _frag("P", 0.630, 0.335, 0.018, 0.036, conf=0.87),
            _frag("40", 0.652, 0.335, 0.025, 0.036, conf=0.87),
        ],
        [
            _frag("K", 0.610, 0.335, 0.018, 0.036, conf=0.87),
            _frag("P", 0.630, 0.335, 0.018, 0.036, conf=0.87),
        ],
    ):
        rec_spaced = ooku_recognizer(
            [
                _frag("某消耗关卡", 0.608, 0.232),
                _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
                *spaced_case,
            ],
            header_frags=ooku_header,
            tight_cost_frags=ooku_tight_cost,
        )
        assert read_cn_story_list(img, rec_spaced)["rows"][0]["ap"] is None

    # Tight cost pill containing an AP 1 indicator (ASCII letters) MUST NOT pass as 0 AP.
    rec_ap1_tight = ooku_recognizer(
        [
            _frag("AP1测试关", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
        ],
        header_frags=ooku_header,
        tight_cost_frags=[
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
            _frag("A", 0.605, 0.332, 0.012, 0.030, conf=0.60),
            _frag("1", 0.636, 0.332, 0.016, 0.036, conf=0.99),
        ],
    )
    assert read_cn_story_list(img, rec_ap1_tight)["rows"][0]["ap"] is None

    # Olympus header (`奥林匹斯`) MUST NOT trigger the Ooku lantern detector.
    rec_olympus = ooku_recognizer(
        [
            _frag("奥林匹斯关卡", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
        ],
        header_frags=[_frag("奥林匹斯", 0.88, 0.04, 0.09, 0.05, conf=0.99)],
        tight_cost_frags=ooku_tight_cost,
    )
    olympus = read_cn_story_list(img, rec_olympus)["rows"][0]
    assert olympus["ap"] is None and not olympus["itemCost"]

    # Outside Ooku (missing `奥` header) MUST stay None even with `失败时无消耗` + `1`.
    rec_non_ooku = ooku_recognizer(
        [
            _frag("其他活动道具关", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
        ],
        header_frags=[],
        tight_cost_frags=ooku_tight_cost,
    )
    other = read_cn_story_list(img, rec_non_ooku)["rows"][0]
    assert other["ap"] is None and not other["itemCost"]

    # High-confidence AP40, Storm Pod, and Free Quest rows MUST NEVER be read as 0 AP.
    rec_ap40 = ooku_recognizer(
        [
            _frag("某高难关", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
            _frag("AP 40", 0.613, 0.335, 0.05, 0.036, conf=0.99),
        ],
        header_frags=ooku_header,
        tight_cost_frags=ooku_tight_cost,
    )
    assert read_cn_story_list(img, rec_ap40)["rows"][0]["ap"] == 40

    rec_pod = ooku_recognizer(
        [
            _frag("白纸化关卡", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
            _frag("风暴罐", 0.613, 0.335, 0.05, 0.036, conf=0.99),
        ],
        header_frags=ooku_header,
        tight_cost_frags=ooku_tight_cost,
    )
    assert read_cn_story_list(img, rec_pod)["rows"][0]["ap"] is None

    rec_free = ooku_recognizer(
        [
            _frag("Free Quest", 0.550, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
        ],
        header_frags=ooku_header,
        tight_cost_frags=ooku_tight_cost,
    )
    free_row = read_cn_story_list(img, rec_free)["rows"][0]
    assert free_row["isFreeQuest"] is True
    assert free_row["ap"] is None


def test_split_ap_o_bare_ap_and_non_numeric_tight_crop_recover_zero_ap_safely():
    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg", (1920, 1080))
    y0, x0 = round(0.335 * 1080), round(0.640 * 1920)
    img[y0 : y0 + 36, x0 : x0 + 26] = (40, 225, 250)

    # 1) Tight crop returns non-digit "O" instead of empty list -> must still fall through
    #    to direct yellow-digit recognizer and same-card `消耗AP0` banner corroboration.
    rec_o_reply = _row_mock_recognizer(
        {
            227: [
                _frag("虚数属性：ε", 0.607, 0.232),
                _frag("APO", 0.613, 0.335, 0.037, 0.036, conf=0.91),
            ],
            790: [],
        },
        digit_reply=[_frag("O", 0.638, 0.335, 0.02, 0.036, conf=0.97)],
    )
    assert read_cn_story_list(img, rec_o_reply)["rows"][0]["ap"] is None
    assert (
        read_cn_story_list(
            img, rec_o_reply, text_recognizer=lambda crops: ([("0", 0.99)], 0.01)
        )["rows"][0]["ap"]
        == 0
    )

    # 2) Split "AP" + "O" across two fragments recovers via numeric tight-crop read.
    rec_split = _row_mock_recognizer(
        {
            227: [
                _frag("虚数属性：ε", 0.607, 0.232),
                _frag("AP", 0.613, 0.335, 0.022, 0.036, conf=0.99),
                _frag("O", 0.638, 0.335, 0.016, 0.036, conf=0.96),
            ],
            790: [],
        },
        digit_reply=[_frag("0", 0.638, 0.335, 0.02, 0.036, conf=0.99)],
    )
    assert read_cn_story_list(img, rec_split)["rows"][0]["ap"] == 0

    # 3) Bare "AP" (detector dropped bright yellow zero) recovers via direct recognizer or banner,
    #    and stays None if neither provides explicit confirmation.
    rec_bare = _row_mock_recognizer(
        {
            227: [
                _frag("虚数属性：ε", 0.607, 0.232),
                _frag("AP", 0.613, 0.335, 0.022, 0.036, conf=0.99),
            ],
            790: [],
        },
        digit_reply=[],
    )
    assert read_cn_story_list(img, rec_bare)["rows"][0]["ap"] is None
    assert (
        read_cn_story_list(
            img, rec_bare, text_recognizer=lambda crops: ([("0", 0.995)], 0.01)
        )["rows"][0]["ap"]
        == 0
    )

    # 4) Full-width digit "AP０" and "消耗AP:0" parse directly.
    rec_fw = _row_mock_recognizer(
        {
            227: [
                _frag("虚数属性：ε", 0.607, 0.232),
                _frag("AP０", 0.613, 0.335, 0.037, 0.036, conf=0.99),
            ],
            790: [
                _frag("第4节", 0.607, 0.752),
                _frag("消耗AP:5", 0.613, 0.855, 0.060, 0.036, conf=0.99),
            ],
        }
    )
    rows = read_cn_story_list(img, rec_fw)["rows"]
    assert [r["ap"] for r in rows] == [0, 5]


def test_real_ppocrv6_reads_all_zero_ap_rows_on_restricted_list_screenshot():
    from mash_cv import cv as mcv

    img = _load(INTERLUDE_CN_DATA / "restricted-list.jpg", (1920, 1080))
    mcv._current_server = "CN"
    ocr = mcv._get_ocr()
    text_rec = getattr(ocr, "text_recognizer", None) if ocr is not None else None
    view = read_cn_story_list(img, mcv._ocr_region, text_recognizer=text_rec)
    assert len(view["rows"]) == 3
    assert [r["ap"] for r in view["rows"]] == [0, 0, 0]


def test_white_pure_story_zero_ap_and_low_conf_detector_and_wei_zero_banner():
    from mash_cv.cn_story_quest import _recognize_ap_digit

    # 1) Real white AP digits on oc2-claimed.png (AP 21, AP 22) and returned.jpg (AP 3)
    #    must be isolated by the white fallback mask inside _recognize_ap_digit.
    oc2 = _load(FREE_DATA / "oc2-claimed.png", (1920, 1080))
    seen_crops: list[np.ndarray] = []

    def fake_white_rec(crops):
        seen_crops.extend(crops)
        return ([("21", 0.99)], 0.01)

    val = _recognize_ap_digit(oc2, {"x": 0.632, "y": 0.285, "w": 0.058, "h": 0.055}, fake_white_rec)
    assert val == 21
    assert len(seen_crops) == 1

    # 2) Low-confidence detector digit (0.88 < 0.95) must STILL invoke direct
    #    _recognize_ap_digit (strict >= 0.95) while STILL blocking text-ribbon override.
    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg", (1920, 1080))
    y0, x0 = round(0.335 * 1080), round(0.640 * 1920)
    img[y0 : y0 + 36, x0 : x0 + 26] = (245, 245, 245)  # bright white pure-story 0

    rec_low = _row_mock_recognizer(
        {
            227: [
                _frag("奏章I 第1节", 0.607, 0.232),
                _frag("APO", 0.613, 0.335, 0.037, 0.036, conf=0.80),  # dim gray AP
                _frag("首次通关前消耗AP为0！举办期间 5日", 0.635, 0.380, 0.26, 0.03, conf=0.98),
            ],
            790: [],
        },
        digit_reply=[_frag("0", 0.638, 0.335, 0.02, 0.036, conf=0.88)],
    )
    # Without direct text_recognizer, low-conf digit blocks ribbon override -> None.
    assert read_cn_story_list(img, rec_low)["rows"][0]["ap"] is None
    # With strict >= 0.95 direct text_recognizer on the white digit -> 0.
    assert (
        read_cn_story_list(
            img, rec_low, text_recognizer=lambda crops: ([("0", 0.992)], 0.01)
        )["rows"][0]["ap"]
        == 0
    )

    # 3) Banner with 「消耗AP为0」 corroborates APO when tight-crop detector returns empty.
    rec_wei_banner = _row_mock_recognizer(
        {
            227: [
                _frag("幻想巡游", 0.607, 0.232),
                _frag("消耗AP", 0.565, 0.335, 0.055, 0.036, conf=0.82),
                _frag("首次通关前消耗AP为0！举办期间 5日", 0.635, 0.380, 0.26, 0.03, conf=0.98),
            ],
            790: [],
        },
        digit_reply=[],
    )
    assert read_cn_story_list(img, rec_wei_banner)["rows"][0]["ap"] == 0

    # 4) Whole-row OCR missed gray `AP` completely -> fixed AP pill fallback recovers AP0.
    def rec_pill_rescue(_image, region):
        if region["w"] < 0.10:
            return {"fragments": [_frag("AP0", 0.613, 0.335, 0.04, 0.036, conf=0.96)]}
        row_top = round(region["y"] * 1080)
        if abs(row_top - 227) < 30:
            return {"fragments": [_frag("奏章I 第2节", 0.607, 0.232)]}
        return {"fragments": []}

    assert read_cn_story_list(img, rec_pill_rescue)["rows"][0]["ap"] == 0


def test_ap_fallback_never_overrides_conflicting_low_conf_nonzero_evidence():
    from mash_cv.cn_story_quest import _parse_ap_result

    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg", (1920, 1080))
    y0, x0 = round(0.335 * 1080), round(0.640 * 1920)
    img[y0 : y0 + 36, x0 : x0 + 26] = (245, 245, 245)

    # 1) Whole-row AP40@0.87 + pill AP0@0.96 -> conflict -> must stay None (never 0).
    def rec_pill_conflict(_image, region):
        if region["w"] < 0.10:
            return {"fragments": [_frag("AP0", 0.613, 0.335, 0.04, 0.036, conf=0.96)]}
        row_top = round(region["y"] * 1080)
        if abs(row_top - 227) < 30:
            return {
                "fragments": [
                    _frag("奏章I 第3节", 0.607, 0.232),
                    _frag("AP40", 0.613, 0.335, 0.045, 0.036, conf=0.87),
                ]
            }
        return {"fragments": []}

    assert read_cn_story_list(img, rec_pill_conflict)["rows"][0]["ap"] is None
    raw_ap40 = [_frag("AP40", 0.613, 0.335, 0.045, 0.036, conf=0.87)]
    assert _parse_ap_result(img, [], raw_ap40, 227, rec_pill_conflict) == (None, True)

    # 2) APO + primary tight crop 40@0.88 + wide crop 0@0.98 -> conflict -> must stay None.
    def rec_primary_wide_conflict(_image, region):
        if abs(region["x"] - 0.632) < 1e-3 and abs(region["w"] - 0.058) < 1e-3:
            return {"fragments": [_frag("40", 0.642, 0.335, 0.025, 0.036, conf=0.88)]}
        if region["w"] < 0.15:
            return {"fragments": [_frag("0", 0.642, 0.335, 0.020, 0.036, conf=0.98)]}
        row_top = round(region["y"] * 1080)
        if abs(row_top - 227) < 30:
            return {
                "fragments": [
                    _frag("奏章I 第4节", 0.607, 0.232),
                    _frag("APO", 0.600, 0.335, 0.037, 0.036, conf=0.95),
                ]
            }
        return {"fragments": []}

    assert read_cn_story_list(img, rec_primary_wide_conflict)["rows"][0]["ap"] is None

    # 3) Same conflicting APO + 40@0.88 + wide 0@0.98 alongside Ooku 「失败时无消耗」 -> must stay None.
    def rec_conflict_with_ooku_label(_image, region):
        if abs(region["x"] - 0.632) < 1e-3 and abs(region["w"] - 0.058) < 1e-3:
            return {"fragments": [_frag("40", 0.642, 0.335, 0.025, 0.036, conf=0.88)]}
        if region["w"] < 0.15:
            return {"fragments": [_frag("0", 0.642, 0.335, 0.020, 0.036, conf=0.98)]}
        row_top = round(region["y"] * 1080)
        if abs(row_top - 227) < 30:
            return {
                "fragments": [
                    _frag("大奥 房间", 0.607, 0.232),
                    _frag("消耗 失败时无消耗", 0.590, 0.300, 0.12, 0.028, conf=0.98),
                    _frag("APO", 0.600, 0.335, 0.037, 0.036, conf=0.95),
                ]
            }
        return {"fragments": []}

    assert read_cn_story_list(img, rec_conflict_with_ooku_label)["rows"][0]["ap"] is None

    # 4) APO + primary 40@0.88 + direct recognizer 0@0.99 -> conflict -> must stay None.
    rec_direct_conflict = _row_mock_recognizer(
        {
            227: [
                _frag("奏章I 第5节", 0.607, 0.232),
                _frag("APO", 0.613, 0.335, 0.037, 0.036, conf=0.95),
            ],
            790: [],
        },
        digit_reply=[_frag("40", 0.638, 0.335, 0.025, 0.036, conf=0.88)],
    )
    assert (
        read_cn_story_list(
            img,
            rec_direct_conflict,
            text_recognizer=lambda crops: ([("0", 0.995)], 0.01),
        )["rows"][0]["ap"]
        is None
    )

    # 5) Consistent low-conf AP0@0.84 corroborated by pill AP0@0.96 -> recovers 0.
    def rec_consistent_low_zero(_image, region):
        if region["w"] < 0.10:
            return {"fragments": [_frag("AP0", 0.613, 0.335, 0.04, 0.036, conf=0.96)]}
        row_top = round(region["y"] * 1080)
        if abs(row_top - 227) < 30:
            return {
                "fragments": [
                    _frag("奏章I 第6节", 0.607, 0.232),
                    _frag("AP0", 0.613, 0.335, 0.04, 0.036, conf=0.84),
                ]
            }
        return {"fragments": []}

    assert read_cn_story_list(img, rec_consistent_low_zero)["rows"][0]["ap"] == 0

    # 6) High-conf bare `AP@0.99` + low-conf split neighbor `40@0.87` + tight crop `0@0.99`
    #    must detect the split non-zero conflict and return None.
    rec_split_conflict = _row_mock_recognizer(
        {
            227: [
                _frag("奏章I 第7节", 0.607, 0.232),
                _frag("AP", 0.613, 0.335, 0.022, 0.036, conf=0.99),
                _frag("40", 0.638, 0.335, 0.024, 0.036, conf=0.87),
            ],
            790: [],
        },
        digit_reply=[_frag("0", 0.638, 0.335, 0.020, 0.036, conf=0.99)],
    )
    assert read_cn_story_list(img, rec_split_conflict)["rows"][0]["ap"] is None

    # 7) Direct recognizer yellow mask reads low-conf `40@0.88`, then white mask reads `0@0.99`
    #    must detect conflict across masks and return None.
    img_both = img.copy()
    img_both[y0 : y0 + 36, x0 : x0 + 26] = (0, 220, 255)  # yellow pixels
    img_both[y0 : y0 + 36, x0 + 30 : x0 + 52] = (245, 245, 245)  # white pixels
    calls = {"n": 0}

    def fake_two_mask_rec(crops):
        calls["n"] += 1
        if calls["n"] == 1:
            return ([("40", 0.88)], 0.01)
        return ([("0", 0.995)], 0.01)

    rec_apo_empty = _row_mock_recognizer(
        {
            227: [
                _frag("奏章I 第8节", 0.607, 0.232),
                _frag("APO", 0.613, 0.335, 0.037, 0.036, conf=0.96),
            ],
            790: [],
        },
        digit_reply=[],
    )
    assert (
        read_cn_story_list(img_both, rec_apo_empty, text_recognizer=fake_two_mask_rec)["rows"][0]["ap"]
        is None
    )
    assert calls["n"] == 2


def test_read_cn_story_list_captures_confident_top_chapter_header():
    img = _load(INTERLUDE_CN_DATA / "restricted-list.jpg", (1920, 1080))
    base_rec = _row_mock_recognizer(
        {
            167: [
                _frag("第一幕 不可知的暗礁(1/2)", 0.608, 0.176),
                _frag("APO", 0.613, 0.277, 0.037, 0.035, conf=0.982),
            ],
        },
        digit_reply=[_frag("0", 0.638, 0.277, 0.02, 0.035, conf=0.981)],
    )

    def rec_with_header(image, region):
        if region["y"] == 0.0 and region["h"] <= 0.13:
            return {
                "fragments": [
                    _frag("凹型虚数怪理 幻想海沟", 0.62, 0.03, 0.25, 0.05, conf=0.96),
                    _frag("噪点", 0.50, 0.03, 0.05, 0.03, conf=0.60),
                ]
            }
        return base_rec(image, region)

    view = read_cn_story_list(img, rec_with_header)
    assert view["chapterHeader"] == "凹型虚数怪理 幻想海沟"


@pytest.mark.parametrize("cost,token,expected,retries", [
    (12, "AP0", 0, 0),
    (12, "APO", 0, 1),
    (47, "APO", None, 0),
    (47, "AP", None, 0),
])
def test_slow_four_row_ocr_uses_one_shared_pass(monkeypatch, cost, token, expected, retries):
    from mash_cv import cn_story_quest as story, ocr_client

    now = [100.0]
    monkeypatch.setattr(ocr_client.time, "monotonic", lambda: now[0])
    tops = [110, 360, 610, 860]
    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: [(1400, t + 120) for t in tops])
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 1, False))
    calls = []
    fragments = [_frag("主线", 0.62, 0.03), _frag("噪音", 0.55, 0.04, conf=0.80)]
    for i, top in enumerate(tops):
        fragments.extend([
            _frag(f"第{i + 1}节", 0.61, (top + 20) / 1080),
            _frag(token if not i else f"AP{i}", 0.61, (top + 120) / 1080),
        ])
    fragments.append(_frag("消耗AP为0", 0.65, (tops[0] + 180) / 1080))

    def slow_ocr(_, area):
        calls.append(area)
        now[0] += cost
        if len(calls) == 1:
            return {"fragments": fragments}
        return {"fragments": [_frag("0", 0.64, (tops[0] + 120) / 1080, w=0.02)]}

    with ocr_client.ocr_command_budget():
        view = read_cn_story_list(np.zeros((1080, 1920, 3), np.uint8), slow_ocr)
        assert ocr_client.ocr_budget_remaining() == 50 - cost * (1 + retries)
    assert ocr_client.ocr_budget_remaining() is None
    assert calls[0] == {"x": 0.47, "y": 0.0, "w": 0.53, "h": 1.0}
    assert len(calls) == 1 + retries
    assert view["chapterHeader"] == "主线"
    assert [r["ap"] for r in view["rows"]] == [expected, 1, 2, 3]
    assert [r["title"] for r in view["rows"]] == ["第1节", "第2节", "第3节", "第4节"]


@pytest.mark.parametrize("tops,expected_calls", [([], 1), ([160, 440, 720], 1)])
def test_unreadable_costs_do_not_trigger_unbounded_row_scans(monkeypatch, tops, expected_calls):
    from mash_cv import cn_story_quest as story, ocr_client

    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: [(1420, t + 120) for t in tops])
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 1, False))
    calls = []

    def recognize(_, area):
        calls.append(area)
        return {"fragments": [_frag("剧情", 0.62, (t + 20) / 1080) for t in tops]}

    with ocr_client.ocr_command_budget():
        view = read_cn_story_list(np.zeros((1080, 1920, 3), np.uint8), recognize)
    assert len(calls) == expected_calls
    assert [r["ap"] for r in view["rows"]] == [None] * len(tops)


def test_digit_worker_timeout_cannot_turn_discount_banner_into_zero(monkeypatch):
    from mash_cv import cn_story_quest as story, ocr_client

    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: [(1420, 280)])
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 1, False))
    image = np.zeros((1080, 1920, 3), np.uint8)
    image[286:312, 1225:1245] = (0, 220, 255)
    calls = []

    def recognize(_, area):
        if area["h"] < 1.0:
            return {"fragments": []}
        return {"fragments": [
            _frag("第一节", 0.61, 0.17),
            _frag("APO", 0.61, 0.26),
            _frag("首次通关前消耗AP为0", 0.66, 0.32),
        ]}

    def timed_out(crops):
        calls.append(len(crops))
        raise RuntimeError("OCR worker failed after retry") from TimeoutError()

    with ocr_client.ocr_command_budget():
        view = read_cn_story_list(image, recognize, text_recognizer=timed_out)
    assert view["rows"][0]["ap"] is None
    assert calls == [1]


@pytest.mark.parametrize("anchors", [[], [(1420, 280)]])
@pytest.mark.parametrize("sep", ["", "：", " :  ", "·", "，"])
def test_point_lock_survives_missing_progress_arrows_and_split_ocr(monkeypatch, anchors, sep):
    from mash_cv import cn_story_quest as story
    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: anchors)
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 1, False))
    def recognize(_, area):
        header = [_frag("其他标题", .58, .02)] if anchors else []
        return {"fragments": [
            _frag("虚数探查", .61, .24), *header, _frag(f"点数{sep}达8,000以上后开放", .72, .24),
        ]}
    view = read_cn_story_list(np.zeros((1080, 1920, 3), np.uint8), recognize)
    assert "虚数探查点数达8,000以上后开放" in view["pointGateText"]
    if anchors:
        assert view["rows"][0]["locked"]


@pytest.mark.parametrize("parts,expected", [
    (["消耗", "×2"], True),
    (["消耗 x ３"], True),
    (["消耗", "虚数之鱼鳞"], True),
    (["消耗", "12"], True),
    (["消耗道具"], True),
    (["AP 0 ×2"], True),
    (["消耗AP0×２"], True),
    (["消耗虚数之鱼鳞 AP0"], True),
    (["消耗AP为0！举办期间5日"], False),
    (["御铃行灯×1"], True),
    (["消耗"], False),
    (["消耗", "AP"], False),
    (["失败时无消耗", "×2"], False),
    (["消耗 AP", "?"], False),
    (["虚数之鱼鳞", "×3"], True),
    (["虚数之鱼鳞", "3"], True),
    (["消耗", "入场券×1"], True),
    (["入场券×1"], True),
    (["入场券", "2"], True),
    (["消耗XX×1"], True),
    (["推荐等级90"], False),
    (["通关报酬", "圣晶石×1"], False),
    (["通关报酬", "消耗御铃行灯"], True),
])
def test_item_cost_requires_non_ap_evidence_in_the_same_cost_band(monkeypatch, parts, expected):
    from mash_cv import cn_story_quest as story

    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: [(1400, 300), (1400, 565)])
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 1, False))
    fragments = [
        _frag("冰冷的走廊", .61, 200/1080),
        _frag("消耗×9", .86, 300/1080),
        _frag("消耗×9", .60, 380/1080),
        _frag("另一关", .61, 465/1080),
        _frag("消耗AP0", .61, 565/1080),
    ]
    fragments.extend(_frag(text, .57 + i*.09, 300/1080) for i, text in enumerate(parts))
    view = read_cn_story_list(np.zeros((1080, 1920, 3), np.uint8),
                              lambda *_: {"fragments": fragments})
    row, ordinary = view["rows"]
    assert row["title"] == "冰冷的走廊" and row["ap"] is None
    assert row["itemCost"] is expected
    assert ("消耗活动道具" in row["evidence"]) is expected
    assert row["cleared"] is False
    assert ordinary["ap"] == 0 and not ordinary["itemCost"]


@pytest.mark.parametrize("parts,ap,item_cost", [
    (["消耗", "AP 0", "入场券", "2"], 0, True),
    (["AP 0", "虚数之鱼鳞", "3"], 0, True),
    (["AP 0", "特殊通行证２"], 0, True),
    (["入场券", "2", "AP 0"], 0, True),
    (["AP 0", "入场券", "0"], 0, False),
    (["AP 0", "入场券"], 0, False),
    (["AP 0", "任务", "进度", "2"], 0, False),
    (["AP 0", "仅限", "助战", "2"], 0, False),
    (["AP 0", "通关报酬", "圣晶石2"], 0, False),
    (["AP 0", "奖励", "消耗入场券", "2"], 0, True),
    *[(["AP 0", label, "入场券", "2"], 0, False)
      for label in ("报酬", "奖励", "掉落", "已获取")],
    *[(["AP 0", label, "5"], 0, False) for label in (
        "推荐等级", "剩余", "举办期间", "任务进度", "任务进行度", "仅限助战", "首次通关", "限定",
        "活动", "剧情", "自由关卡",
    )],
    (["消耗", "AP 0", "虚数之鱼鳞"], 0, True),
    (["消耗", "虚数之鱼鳞", "AP 0"], 0, True),
    (["消耗", "AP 0"], 0, False),
    *[(["消耗", "AP 0", label], 0, False) for label in (
        "剩余5日", "仅限助战", "自由关卡", "通关报酬", "推荐等级90", "活动",
        "首次通关", "剧情", "限定", "通关报酬 圣晶石×1", "仅限助战可出击",
    )],
    (["消耗", "AP减半"], None, False),
    (["消耗", "AP减半", "AP 0"], 0, False),
    (["消耗", "消费减半", "AP 0"], 0, False),
    (["消耗", "消耗减半", "AP 0"], 0, False),
    (["消耗", "AP 40", "失败时无消耗"], 40, False),
    (["首次通关前消耗AP为0！举办期间5日", "AP 0"], 0, False),
])
def test_named_item_is_independent_of_ap_box_order(monkeypatch, parts, ap, item_cost):
    from mash_cv import cn_story_quest as story

    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: [(1400, 300)])
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 1, False))
    fragments = [_frag(text, .55 + i * .07, 300/1080) for i, text in enumerate(parts)]
    view = read_cn_story_list(np.zeros((1080, 1920, 3), np.uint8),
                              lambda *_: {"fragments": fragments})
    row, = view["rows"]
    assert row["ap"] == ap
    assert row["itemCost"] is item_cost
    assert ("消耗活动道具" in row["evidence"]) is item_cost


def test_item_count_must_be_local_to_the_item_name():
    from mash_cv import cn_story_quest as story

    parts = [_frag("AP 0", .55, .28), _frag("入场券", .63, .28)]
    for x, y in ((.83, .28), (.71, .21)):
        assert not story._has_item_cost(None, parts + [_frag("2", x, y)], 150, None)
    assert story._has_item_cost(None, [_frag("2", .71, .28), *parts], 150, None)


def test_mixed_list_progress_above_ticket_does_not_split_price(monkeypatch):
    from mash_cv import cv as mcv

    monkeypatch.setattr(mcv, "_current_server", "CN")
    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg")
    text_rec = getattr(mcv._get_ocr(), "text_recognizer", None)

    def recognize(image, area):
        result = mcv._ocr_region(image, area)
        if area["h"] == 1.0:
            # Keep the real progress label between the two added boxes in x.
            assert any(
                f["text"] == "任务进行度" and .685 < f["region"]["x"] < .755
                and f["region"]["y"] < 350 / 1080 for f in result["fragments"]
            )
            result["fragments"].extend([
                _frag("入场券", .685, 360 / 1080),
                _frag("2", .755, 363 / 1080, w=.018),
            ])
        return result

    paid, ordinary = read_cn_story_list(img, recognize, text_recognizer=text_rec)["rows"]
    assert paid["ap"] == 0 and paid["itemCost"] is True
    assert ordinary["ap"] == 0 and ordinary["itemCost"] is False
    fixture = Path(__file__).with_name("test_data") / "cn_story_mixed_item_cost_row.json"
    assert paid == json.loads(fixture.read_text(encoding="utf-8"))


@pytest.mark.parametrize("price", [
    [_frag("消耗", .60, 265/1080), _frag("×2", .72, 300/1080)],
    [_frag("消耗", .60, 265/1080), _frag("入场券", .69, 300/1080), _frag("2", .76, 300/1080)],
    [_frag("虚数之鱼鳞", .69, 300/1080), _frag("3", .76, 300/1080)],
])
def test_item_cost_wire_rows_consumed_by_story_phase(monkeypatch, price):
    from mash_cv import cn_story_quest as story

    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: [(1400, 300), (1400, 565)])
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 1, False))

    def recognize(_image, area):
        if area["x"] == .87:
            return {"fragments": [_frag("大奥", .89, .03)]}
        if area["x"] == .59:
            return {"fragments": [
                _frag("消耗", .61, 530/1080), _frag("失败时无消耗", .64, 530/1080),
                _frag("1", .63, 565/1080),
            ]}
        return {"fragments": [
            _frag("虚数海沟", .61, 200/1080), _frag("AP 0", .61, 300/1080), *price,
            _frag("冰冷的走廊", .61, 465/1080), _frag("消耗失败时无消耗", .61, 530/1080),
        ]}

    rows = read_cn_story_list(np.zeros((1080, 1920, 3), np.uint8), recognize)["rows"]
    assert [r["ap"] for r in rows] == [0, None]
    assert all(r["itemCost"] and "消耗活动道具" in r["evidence"] for r in rows)
    # Shared with the Rust list, map navigation and pre-tap regression tests.
    fixture = Path(__file__).with_name("test_data") / "cn_story_item_cost_rows.json"
    assert rows == json.loads(fixture.read_text(encoding="utf-8"))

    def with_conflicting_zero(image, area):
        result = recognize(image, area)
        if area["x"] == .47:
            result["fragments"].append(_frag("AP 0", .61, 565/1080))
        return result

    corridor = read_cn_story_list(np.zeros((1080, 1920, 3), np.uint8), with_conflicting_zero)["rows"][1]
    assert corridor["ap"] == 0 and corridor["itemCost"] is True


def _sea_grid(size, crosses=((720, 500),)):
    img = np.full((1080, 1920, 3), (35, 62, 10), dtype=np.uint8)
    for x in range(0, 1920, 100):
        cv2.line(img, (x, 0), (x, 1080), (80, 148, 18), 2)
    for y in range(0, 1080, 100):
        cv2.line(img, (0, y), (1920, y), (80, 148, 18), 2)
    for x, y in crosses:
        cv2.drawMarker(img, (x, y), (200, 255, 242), cv2.MARKER_CROSS, 34, 6)
    return cv2.resize(img, size)


@pytest.mark.parametrize("size", [(1280, 720), (1920, 1080), (2560, 1440)])
def test_sonar_requires_local_zero_price_grid_and_upper_left_sonar(size):
    gate = _frag("虚数探查点数达8000以上后开放", .66, .26)
    sonar = _frag("声呐扫描", .06, .08)
    price = [_frag("AP 0", .34, .49), _frag("无消耗", .36, .50)]
    def read(img, fragments):
        return read_cn_story_list(img, lambda *_: {"fragments": fragments})["mapAction"]
    img = _sea_grid(size)
    found = read(img, [gate, sonar, *price])
    assert found["kind"] == "sonarCell" and found["ap"] == 0 and found["noItemCost"]
    assert found["tap"]["x"] == pytest.approx(.375, abs=.003)
    assert not read(img, [gate, sonar, price[0]])
    assert not read(img, [gate, *price, _frag("声呐扫描", .65, .2)])
    assert not read(img, [gate, sonar, _frag("0AP", .7, .4), price[1]])
    assert not read(_sea_grid(size, ()), [gate, sonar, *price])
    assert not read(np.zeros_like(img), [gate, sonar, *price])
    for danger in ("虚数之鱼鳞×1", "消耗道具", "AP 5", "21 AP", "不免费", "请选择", "御铃行灯", "消耗 × 2"):
        assert read(img, [gate, sonar, *price, _frag(danger, .35, .4, conf=.34)])["kind"] == "blocked"


def test_sonar_modal_and_ooku_room_require_new_evidence():
    img = np.zeros((1080, 1920, 3), dtype=np.uint8)
    def read(*rows):
        return read_cn_story_list(img, lambda *_: {"fragments": list(rows)})["mapAction"]
    modal = [_frag("是否进行探查", .4, .32), _frag("确定", .6, .74), _frag("AP0", .42, .46)]
    assert read(*modal)["kind"] == "blocked"
    assert read(*modal, _frag("无消耗", .42, .53))["kind"] == "sonarConfirm"
    assert read(*modal, _frag("无消耗", .42, .53), _frag("消耗虚数之鳞", .4, .6))["kind"] == "blocked"
    room = [_frag("德川回天迷宫 大奥", .7, .03), _frag("未通关房间", .4, .5)]
    assert not read(*room)
    room.append(_frag("AP0", .41, .53))
    assert read(*room)["kind"] == "ookuRoom"
    for text in ("死胡同", "机关", "御铃行灯×1"):
        assert read(*room, _frag(text, .41, .56))["kind"] == "blocked"


def test_sonar_retains_negative_evidence_from_either_ocr_pass():
    from mash_cv import ocr_client

    img = _sea_grid((1280, 720))
    base = [_frag("虚数探查点数达8000以上后开放", .66, .26), _frag("声呐扫描", .06, .08),
            _frag("0AP", .34, .49), _frag("无消耗", .36, .50)]

    for negative_pass in (None, .30, -1):
        def recognize(_img, _region, *, min_score=None):
            extra = [_frag("虚数之鱼鳞", .35, .41, conf=.35)] if min_score == negative_pass else []
            return {"fragments": base + extra}

        with ocr_client.ocr_command_budget():
            view = read_cn_story_list(img, recognize)
        assert view["mapAction"]["kind"] == ("sonarCell" if negative_pass == -1 else "blocked")


def test_ooku_requires_a_unique_uncleared_room_without_direction_choice():
    img = np.zeros((1080, 1920, 3), dtype=np.uint8)
    rooms = [_frag("大奥", .74, .05), _frag("支线房间未通关", .32, .41), _frag("AP0", .32, .46),
             _frag("未完成走廊", .60, .52), _frag("0AP", .60, .57)]
    view = read_cn_story_list(img, lambda *_: {"fragments": rooms})
    assert view["mapAction"]["kind"] == "blocked"
    assert "手动选择" in view["mapAction"]["label"]
