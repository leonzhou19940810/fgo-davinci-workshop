"""CN story / Main Interlude quest list recognition tests across resolutions."""
import json
from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv import runtime
from mash_cv.cn_quest_cost import _template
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


NINE_PHASES = Path(__file__).with_name("test_data") / "real_feedback" / "images" / "cn_lb6_nine_phase_story_card_real.jpg"


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720), (2560, 1440)])
def test_nine_squeezed_arrows_are_one_running_card(size):
    view = read_cn_story_list(_load(NINE_PHASES, size), lambda *_: {"fragments": []})
    assert [(r["progress"], r["total"], r["cleared"]) for r in view["rows"]] == [(3, 9, False)]


EIGHT_PHASES = NINE_PHASES.with_name("cn_final_eight_phase_story_card_real.jpg")


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720), (2560, 1440)])
def test_eight_squeezed_arrows_end_before_the_full_width(size):
    view = read_cn_story_list(_load(EIGHT_PHASES, size), lambda *_: {"fragments": []})
    assert [(r["progress"], r["total"], r["cleared"]) for r in view["rows"]] == [(0, 8, False)]


@pytest.mark.parametrize("hidden", range(8))
def test_a_hidden_arrow_of_eight_stays_unread(hidden):
    img = _load(EIGHT_PHASES)
    x = round(1354 + hidden * 31.9)
    img[290:362, x : x + 34] = (225, 225, 225)
    rows = read_cn_story_list(img, lambda *_: {"fragments": []})["rows"]
    assert [(r["progress"], r["total"], r["cleared"]) for r in rows] == [(None, None, None)]


def _fill_squeezed(img, count):
    arrow = cv2.resize(_template("arrow"), None, fx=0.9, fy=0.9, interpolation=cv2.INTER_AREA)
    h, w = arrow.shape[:2]
    gray = cv2.cvtColor(arrow, cv2.COLOR_BGR2GRAY)
    mask = (gray > 65) & (gray < 170)
    for idx in range(count):
        x = round(1354 + idx * 31.9)
        img[298 : 298 + h, x : x + w][mask] = (220, 175, 65)
    return img


@pytest.mark.parametrize("filled, expected", [(3, (3, 8, False)), (7, (7, 8, False)), (8, (None, None, None))])
def test_eight_filled_arrows_alone_are_no_proof_of_a_clear(filled, expected):
    # A ninth arrow that was missed would leave the same picture.
    img = _fill_squeezed(_load(EIGHT_PHASES), filled)
    rows = read_cn_story_list(img, lambda *_: {"fragments": []})["rows"]
    assert [(r["progress"], r["total"], r["cleared"]) for r in rows] == [expected]


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720)])
@pytest.mark.parametrize("cover", [0, 128, 200, 225, 255, "faint"])
def test_a_covered_ninth_arrow_is_not_an_empty_place(cover, size):
    # Seven of nine read as seven of eight would end the quest one phase early.
    img = _fill_squeezed(_load(NINE_PHASES), 7)
    assert _squeezed_progress(img, size) == [(7, 9, False)]
    spot = img[290:362, 1609:1643]
    img[290:362, 1609:1643] = (spot * 0.2 + 225 * 0.8).astype(np.uint8) if cover == "faint" else cover
    assert _squeezed_progress(img, size) == [(None, None, None)]


def _squeezed_progress(img, size):
    rows = read_cn_story_list(cv2.resize(img, size), lambda *_: {"fragments": []})["rows"]
    return [(r["progress"], r["total"], r["cleared"]) for r in rows]


@pytest.mark.parametrize("hidden", range(9))
def test_a_hidden_squeezed_arrow_never_shortens_the_quest(hidden):
    img = _load(NINE_PHASES)
    x = round(1354 + hidden * 31.9)
    img[290:362, x : x + 34] = (225, 225, 225)
    rows = read_cn_story_list(img, lambda *_: {"fragments": []})["rows"]
    # A card that vanished would be taken for a finished quest.
    assert [(r["progress"], r["total"], r["cleared"]) for r in rows] == [(None, None, None)]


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


def test_the_terminal_marks_the_next_chapter_with_the_same_sign():
    from mash_cv.cn_story_quest import find_cn_map_next_marker

    img = _load(INTERLUDE_CN_DATA / "terminal-next-chapter.jpg", (1920, 1080))
    for size in [(1280, 720), (1920, 1080), (2560, 1440)]:
        result = find_cn_map_next_marker(cv2.resize(img, size, interpolation=cv2.INTER_AREA))
        assert result["found"] is True and result["score"] >= 0.8, f"{size}: {result}"
        assert abs(result["markerX"] - 0.599) < 0.01 and abs(result["markerY"] - 0.391) < 0.01

    # Without the sign the rest of the terminal is not taken for it.
    img[350:480, 1050:1250] = 128
    assert find_cn_map_next_marker(img)["found"] is False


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


def _oc2_cost(text="APO", conf=.9847):
    return _frag(text, .611, 304/1080, .040, 43/1080, conf)


def _oc2_ap(*fragments, retry=(), free=False):
    from mash_cv.cn_quest_cost import _parse_ap_observation

    return _parse_ap_observation(
        np.zeros((1080, 1920, 3), np.uint8),
        [f for f in fragments if f["ocrConfidence"] >= .88], list(fragments), 175,
        lambda *_: {"fragments": retry}, is_free_quest=free,
    )


@pytest.mark.parametrize("price,score", [(1, .85), (24, .86), (25, .91), (40, .87)])
@pytest.mark.parametrize("stage", ["row", "pill", "tight", "wide"])
def test_explicit_paid_story_price_on_dim_card(stage, price, score):
    from mash_cv.cn_quest_cost import _verify_ap

    token = _oc2_cost(f"消耗 AP：{price}", score)
    row = [token] if stage == "row" else [] if stage == "pill" else [_oc2_cost("AP")]
    def retry(_, area):
        kind = "pill" if area["x"] == .595 else "tight" if area["x"] == .632 else "wide"
        return {"fragments": [dict(token, region=dict(token["region"], x=.634))] if kind == stage else []}

    reading = _verify_ap(np.zeros((1080, 1920, 3), np.uint8),
                         [f for f in row if f["ocrConfidence"] >= .88], row, 175, retry)
    assert reading.ap == price and not reading.conflict


def test_weak_paid_story_quote_needs_consistent_ap_prefix_and_no_item():
    paid = _oc2_cost("AP24", .86)
    for token in ["0", "24", "AP0", "AP:0", "AP41", "AP240"]:
        assert _oc2_ap(retry=[_oc2_cost(token, .86)])[0] is None
    assert _oc2_ap(retry=[_oc2_cost("AP24", .849)])[0] is None
    assert _oc2_ap(retry=[paid], free=True)[0] is None
    for marker in ["入场券2", "御铃行灯", "风暴罐"]:
        assert _oc2_ap(paid, _oc2_cost(marker))[0] is None
        assert _oc2_ap(retry=[paid, _oc2_cost(marker)])[0] is None
    for conflict in ["0", "25", "AP0", "AP:0", "AP25", "4O"]:
        assert _oc2_ap(paid, retry=[_oc2_cost(conflict)])[0] is None
        assert _oc2_ap(retry=[paid, _oc2_cost(conflict)])[0] is None


def test_split_ap_letters_require_adjacent_paid_digit_on_same_line():
    a = _frag("A", .606, .28, .012)
    p = _frag("P", .619, .28, .012)
    price = _frag("24", .635, .281, .025, conf=.91)
    assert _oc2_ap(a, p, price)[0] == 24
    for parts in [(p, price), (a, price), (a, p, dict(price, text="0")),
                  (a, p, _frag("24", .635, .245, .025)), (a, p, _oc2_cost("入场券2"))]:
        assert _oc2_ap(*parts)[0] is None


@pytest.mark.parametrize("token", ["APO", "APC", "AP"])
@pytest.mark.parametrize("color", [(0, 205, 255), (242, 242, 242)])
def test_fixed_cost_box_reads_digit_inside_label_without_campaign_text(token, color):
    from mash_cv import cv as mcv

    img = _load(INTERLUDE_CN_DATA / "returned.jpg")
    img[290:361, 1180:1355] = 85
    # OC II: the zero is *inside* the merged label, not after its right edge.
    cv2.ellipse(img, (1231, 325), (8, 13), 0, 0, 360, color, 4)
    # Progress-strip blue in the crop must not widen the yellow digit mask.
    img[310:340, 1310:1325] = (251, 179, 62)

    def recognize(_, area):
        if area["h"] < 1:
            return {"fragments": []}
        return {"fragments": [
            _frag("难以忘怀之物", .605, 195/1080), _oc2_cost(token),
            _frag("开放条件缓和中！剩余12日", .731, 357/1080, .219, 44/1080),
        ]}

    row = read_cn_story_list(img, recognize, text_recognizer=mcv._get_ocr().text_recognizer)["rows"][0]
    assert (row["title"], row["ap"], row["itemCost"]) == ("难以忘怀之物", 0, False)


def test_free_quest_reads_fixed_box_when_low_resolution_detector_misses():
    from mash_cv import cv as mcv
    from mash_cv.cn_free_quest import read_cn_free_quest

    img = _load(FREE_DATA / "oc3-pending.png", (540, 304))
    img[102:118, 335:] = 0  # Remove the entire campaign line.

    def recognize(image, area):
        if area["w"] == .48:
            return {"fragments": [_oc2_cost()]}
        if image.shape[:2] == (1080, 1920):
            return {"fragments": []}
        return mcv._ocr_region(image, area)

    result = read_cn_free_quest(img, _frag("幻想巡游", .61, 197/1080)["region"], recognize)
    assert result["ap"] == 0 and not result["apConflict"]


@pytest.mark.parametrize("file,top,expected", [
    ("oc3-pending.png", 184, 0), ("oc2-claimed.png", 184, 21), ("oc2-claimed.png", 465, 22),
])
def test_direct_letter_o_needs_a_numeric_reread_of_the_entire_mask(file, top, expected):
    from mash_cv import cv as mcv
    from mash_cv.cn_quest_cost import _recognize_ap_digit

    img = _load(FREE_DATA / file)
    area = dict(x=.632, y=(top + 117)/1080, w=.058, h=66/1080)
    assert _recognize_ap_digit(img, area, lambda _: ([("O", .999)], 0)) is None

    def misread_gray(crops):
        if np.any((crops[0] > 0) & (crops[0] < 255)):
            return [("O", .999)], 0
        return mcv._get_ocr().text_recognizer(crops)

    assert _recognize_ap_digit(img, area, misread_gray) == expected


@pytest.mark.parametrize("banner", [
    "消耗APO！举办期间12日", "消耗AP〇举办期间12日", "首次通关前消耗AP为O!举办期间5日",
    "消耗 AP 为 〇期间", "消耗AP０！举办期间12日",
])
def test_same_card_campaign_needs_explicit_ap_and_delimited_zero(banner):
    promo = _frag(banner, .731, 357/1080, .219, 44/1080, .9404)
    assert _oc2_ap(_oc2_cost(), promo)[0] == 0
    assert _oc2_ap(_oc2_cost("AP"), promo, free=True)[0] == 0
    assert _oc2_ap(promo)[0] is None
    assert _oc2_ap(_oc2_cost(), dict(promo, ocrConfidence=.87))[0] is None
    assert _oc2_ap(_oc2_cost(), _frag(banner, .731, 650/1080))[0] is None


@pytest.mark.parametrize("suffix", ["10", "40", "01", "O1", "〇４", "O", "〇", "OFF", "O.5"])
def test_ambiguous_or_nonzero_banner_is_not_zero(suffix):
    assert _oc2_ap(_oc2_cost(), _frag("消耗AP" + suffix, .731, 357/1080))[0] is None


def test_story_discount_pill_needs_fixed_ap_and_cannot_be_a_refund():
    pill = _frag("消耗 全剧情无消耗", .61, 267/1080, .1)
    assert _oc2_ap(_oc2_cost(), pill)[0] == 0
    assert _oc2_ap(_oc2_cost("AP"), pill)[0] == 0
    assert _oc2_ap(pill)[0] is None
    assert _oc2_ap(_oc2_cost(), dict(pill, ocrConfidence=.87))[0] is None
    assert _oc2_ap(_oc2_cost(), _frag("全剧情无消耗", .75, 357/1080))[0] is None
    assert _oc2_ap(_oc2_cost(), _frag("失败时无消耗", .63, 267/1080))[0] is None
    assert _oc2_ap(_oc2_cost(), pill, _frag("消耗AP40！", .731, 357/1080, conf=.79))[0] is None


@pytest.mark.parametrize("price", ["1", "5", "10", "20", "21", "40", "４０", "4O"])
@pytest.mark.parametrize("score", [.75, .87, .99])
def test_discount_cannot_overrule_nonzero_cost_or_neighbor(price, score):
    labels = [_frag("全剧情无消耗", .64, 267/1080), _frag("消耗APO！举办期间12日", .731, 357/1080)]
    paid = _oc2_cost("AP " + price, score)
    neighbor = _frag(price, .642, 310/1080, .021, .03, score)
    zero = _frag("0", .638, 310/1080, .015)
    for parts in ([paid], [_oc2_cost(), paid], [_oc2_cost(), neighbor], [_oc2_cost("AP0"), neighbor]):
        assert _oc2_ap(*parts, *labels, retry=[zero])[0] != 0
    assert _oc2_ap(_oc2_cost(), *labels, retry=[neighbor])[0] != 0


@pytest.mark.parametrize("marker", [
    "K P", "风暴罐", "虚数道具", "虚数之鱼鳞", "御铃行灯", "消耗道具", "入场券×2",
])
def test_discount_and_zero_retry_cannot_waive_item_cost(marker):
    evidence = [
        _frag(marker, .64, 267/1080, .08, .03, .80),
        _frag("全剧情无消耗", .61, 267/1080), _frag("消耗APO！举办期间12日", .731, 357/1080),
    ]
    retry = [_frag("0", .64, 310/1080, .02)]
    assert _oc2_ap(_oc2_cost(), *evidence, retry=retry)[0] is None
    # Free Quest has no itemCost field. Missing alone would let Rust's AP0 win.
    assert _oc2_ap(_oc2_cost("AP0"), *evidence, free=True)[:2] == (None, True)
    tight = [_frag(marker, .64, 310/1080, .024, conf=.81), *retry]
    assert _oc2_ap(_oc2_cost(), evidence[-1], retry=tight)[0] is None
    assert _oc2_ap(_oc2_cost(), evidence[-1], retry=tight, free=True)[:2] == (None, True)


@pytest.mark.parametrize("marker", ["KP", "风暴罐", "虚数道具", "御铃行灯"])
def test_explicit_ap_zero_does_not_authorize_other_prices(marker):
    img = _load(INTERLUDE_CN_DATA / "returned.jpg")
    row = read_cn_story_list(img, _row_mock_recognizer({
        175: [_oc2_cost("AP0"), _frag(marker, .64, 267/1080, .08, .03, .80)],
    }))["rows"][0]
    assert row["ap"] is None or row["itemCost"]


def _both_cost_readers(monkeypatch, row, retry, *, image=None, direct=None, arrow=1355, top=184):
    from mash_cv import cn_story_quest as story
    from mash_cv.cn_free_quest import read_cn_free_quest

    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: [(arrow, top + 120)])
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 3, False))
    if image is None:
        image = np.zeros((1080, 1920, 3), np.uint8)
    title = _frag("幻想巡游", .61, (top + 23)/1080, .08, 34/1080)

    def recognize(pixels, area):
        # A full-width binary digit crop is not a full-frame list pass.
        fragments = [title, *row] if pixels.shape[0] == 1080 and area["w"] >= .48 else retry(area)
        return {"fragments": fragments}

    story_row, = read_cn_story_list(image, recognize, text_recognizer=direct)["rows"]
    free = read_cn_free_quest(image, title["region"], recognize, direct)
    return story_row, free


def _discount_row():
    return [
        _frag("APO", .611, 313/1080, .040, 43/1080),
        _frag("消耗APO！举办期间12日", .731, 365/1080, .21, conf=.94),
    ]


@pytest.mark.parametrize("source,expected", [
    ("explicit", 0), ("yellow", 0), ("campaign", 0), ("paid", 22), ("missing", None),
])
def test_story_refund_badge_preserves_verified_ap_only(monkeypatch, source, expected):
    parts = [_frag("第六特异点", .77, .072), _frag("消耗失败时无消耗", .609, .246, .098, .031)]
    frame = np.zeros((1080, 1920, 3), np.uint8)
    if source == "explicit":
        parts.append(_oc2_cost("AP 0"))
    elif source == "paid":
        parts.append(_oc2_cost("AP22", .86))
    elif source != "missing":
        parts.append(_oc2_cost("APO"))
    if source == "yellow":
        frame[312:337, 1225:1243] = (0, 225, 255)
        # The bottom of the refund badge bleeds into the padded crop.
        frame[293:296, 1316:1321] = (0, 225, 255)
    if source in ("campaign", "missing"):
        parts.append(_frag("消耗AP0！举办期间10日", .729, .328, .219, .043))
    row, free = _both_cost_readers(
        monkeypatch, parts, lambda _: [], image=frame, direct=lambda _: ([("0", .99)], 0),
    )
    assert row["ap"] == expected and not row["apConflict"] and not row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("stage", ["paid", "pill", "digit", "masked"])
def test_refund_in_ap_retry_is_incompatible_only_for_free_quest(monkeypatch, stage):
    badge = _frag("失败时无消耗", .635, .289, .03, .015, conf=.81)
    apo, promo = _discount_row()
    frame = np.zeros((1080, 1920, 3), np.uint8)
    if stage == "masked":
        frame[322:347, 1225:1243] = (0, 225, 255)

    def retry(area):
        if stage == "paid":
            return [badge]
        if stage == "pill" and area["x"] == .595:
            return [badge, _oc2_cost("AP22", .86)]
        if stage == "digit" and area["x"] == .632:
            return [badge, _frag("0", .64, .30, .015)]
        return []

    parts = {"paid": [_oc2_cost("AP24", .86)], "pill": [promo]}.get(stage, [apo, promo])
    parts.append(_frag("奥尔良", .88, .03))
    row, free = _both_cost_readers(
        monkeypatch, parts, retry,
        image=frame, direct=lambda _: ([("失败时无消耗", .99)], 0),
    )
    assert row["ap"] == {"paid": 24, "pill": 22}.get(stage, 0)
    assert not row["apConflict"] and not row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("price", [["消耗2"], ["×", "2"], ["入场券2"], ["虚数之鱼鳞"]])
def test_story_refund_in_ap_crop_cannot_hide_a_price(monkeypatch, price):
    retry = [_oc2_cost(t) for t in ["消耗失败时无消耗", *price]]
    row, free = _both_cost_readers(monkeypatch, [_oc2_cost("AP22", .86)], lambda _: retry)
    assert row["ap"] is None and row["itemCost"] and row["apConflict"]
    assert free["ap"] is None and free["apConflict"]


def test_merged_refund_and_paid_retry_veto_a_different_quote(monkeypatch):
    parts = [_frag("卡美洛", .88, .03), _oc2_cost("AP24", .86)]
    row, free = _both_cost_readers(
        monkeypatch, parts, lambda _: [_oc2_cost("失败时无消耗AP40")],
    )
    assert row["ap"] is None and row["apConflict"] and row["apObserved"] == [24, 40]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("gap", [12, 13])
def test_real_ocr_broken_white_ten_reads_as_punctuated_zero(monkeypatch, gap):
    from mash_cv import cn_quest_cost, cv as mcv
    from mash_cv.cn_free_quest import read_cn_free_quest

    # Simulate AP 10 on a pending card. Use the real 1 from AP 21 and
    # the red channel of the yellow 0 for white ink, retaining the banner.
    paid = _load(FREE_DATA / "oc2-claimed.png")
    pending = _load(FREE_DATA / "oc3-pending.png")
    frame = pending.copy()
    frame[300:356, 1160:1326] = paid[300:356, 1160:1326]
    frame[317:352, 1222:1270] = 116
    frame[318:351, 1225:1240] = paid[318:351, 1245:1260]
    frame[318:351, 1242:1262] = pending[318:351, 1224:1244, 2, None]
    frame[329:329 + gap, 1224:1240] = 116
    small = cv2.resize(frame, (540, 304), interpolation=cv2.INTER_AREA)
    monkeypatch.setattr(runtime, "_current_server", "CN")
    direct = mcv._get_ocr().text_recognizer
    detections = []

    def recognize(image, area):
        result = mcv._ocr_region(image, area)
        if area["w"] in (.53, .48):
            detections.append(any(f["text"] == "AP:0" and f["ocrConfidence"] >= .88
                                  for f in result["fragments"]))
        return result

    row = read_cn_story_list(small, recognize, text_recognizer=direct)["rows"][0]
    free = read_cn_free_quest(small, {"y": 204/1080, "h": 40/1080}, recognize, direct)
    assert detections == [True, True]
    assert row["ap"] is None and not row["itemCost"]
    assert free["ap"] is None and free["apConflict"]
    # Even a second OCR pass reading just the final 0 cannot clear the price.
    enlarged = cv2.resize(small, (1920, 1080), interpolation=cv2.INTER_AREA)
    assert cn_quest_cost._partial_price(enlarged, 184, .690)
    row, free = _both_cost_readers(
        monkeypatch, _discount_row(), lambda _: [_frag("0", .642, .29, .016)], image=small,
    )
    assert row["ap"] is None and free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("token", ["AP:0", "AP：0", "AP.0", "AP·0", "消耗 AP：０"])
@pytest.mark.parametrize("stage", ["row", "pill"])
def test_punctuated_zero_needs_independent_digits_even_with_discount(monkeypatch, token, stage):
    apo, banner = _discount_row()
    suspect = dict(apo, text=token, ocrConfidence=.961)
    parts = [banner, _frag("全剧情无消耗", .61, 267/1080)]
    if stage == "row":
        parts.append(suspect)

    def read(digits):
        def retry(area):
            return [suspect] if area["x"] == .595 else digits
        return _both_cost_readers(monkeypatch, parts, retry)

    for digits in ([], [_frag("0", .642, .29, .016, conf=.89)], [suspect], [_frag("10", .64, .29, .02)]):
        row, free = read(digits)
        assert row["ap"] is None and free["ap"] is None and free["apConflict"]
    row, free = read([_frag("0", .642, .29, .016, conf=.99)])
    assert row["ap"] == free["ap"] == 0 and not free["apConflict"]


def test_punctuated_zero_can_be_confirmed_by_a_clean_single_glyph(monkeypatch):
    from mash_cv import cv as mcv

    apo, _ = _discount_row()
    parts = [dict(apo, text="AP:0")]
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] is None and free["ap"] is None and free["apConflict"]
    row, free = _both_cost_readers(
        monkeypatch, parts, lambda _: [],
        image=_load(FREE_DATA / "oc3-pending.png"), direct=mcv._get_ocr().text_recognizer,
    )
    assert row["ap"] == free["ap"] == 0 and not free["apConflict"]


@pytest.mark.parametrize("price", ["10", "20", "40"])
@pytest.mark.parametrize("white", [True, False])
def test_broken_tens_at_540x304_cannot_leave_a_free_trailing_zero(monkeypatch, price, white):
    from mash_cv import cv as mcv
    from mash_cv.cn_quest_cost import _recognize_ap_digit

    # Preserve the real downsampled AP 2 from AP 21 for the white AP 20 case.
    image = _load(FREE_DATA / "oc2-claimed.png", (540, 304))
    image[88:101, 349:362] = 79
    ink = (255, 255, 255) if white else (0, 215, 255)
    if price != "20" or not white:
        image[89:100, 343:350] = 75
        cv2.putText(image, price[0], (343, 98), cv2.FONT_HERSHEY_SIMPLEX, .32, ink, 1)
        image[93:95, 343:350] = 75
    cv2.ellipse(image, (352, 94), (2, 4), 0, 0, 360, ink, 2)
    direct = mcv._get_ocr().text_recognizer if white and price == "20" else lambda _: ([("0", .99)], 0)
    frame = cv2.resize(image, (1920, 1080), interpolation=cv2.INTER_AREA)
    area = dict(x=.632, y=302/1080, w=.058, h=65/1080)
    assert _recognize_ap_digit(frame, area, direct) is None
    row, free = _both_cost_readers(
        monkeypatch, _discount_row(), lambda _: [], image=image, direct=direct,
    )
    assert row["ap"] is None
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("case", ["left_clipped", "clipped_tip", "residual_stroke", "shifted"])
def test_incomplete_price_vetoes_a_confident_zero_crop(monkeypatch, case):
    image = np.full((1080, 1920, 3), 80, np.uint8)
    center = 1254 if case == "shifted" else 1236
    cv2.ellipse(image, (center, 334), (8, 13), 0, 0, 360, (255, 255, 255), 3)
    if case == "left_clipped":
        image[322:346, 1210:1217] = 245
    if case == "clipped_tip":
        image[318:324, 1210:1217] = 245
    if case == "residual_stroke":
        image[329:340, 1220:1223] = 245
    row, free = _both_cost_readers(
        monkeypatch, _discount_row(), lambda _: [_frag("0", .64, 315/1080, .015)], image=image,
    )
    assert row["ap"] is None and free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("source", ["standalone", "split", "split_price", "banner"])
@pytest.mark.parametrize("zero_pass", ["row", "pill", "tight", "direct", "campaign"])
def test_paid_evidence_survives_every_zero_path(monkeypatch, source, zero_pass):
    apo, promo = _discount_row()
    parts = [promo]
    if source == "banner":
        parts.append(_frag("消耗AP40！举办期间12日", .731, 365/1080, .21, conf=.79))
    else:
        if source == "split":
            parts.extend([_frag("A", .611, .29, .012), _frag("P", .623, .29, .012)])
        if source == "split_price":
            parts.extend([_frag("A", .611, .29, .012), _frag("P20", .623, .29, .038, conf=.85)])
        else:
            parts.append(_frag("20", .638, .29, .023, conf=.85))
    if zero_pass == "row":
        parts.append(dict(apo, text="AP0"))
    elif zero_pass != "pill" and source == "banner":
        parts.append(apo)

    def retry(area):
        if area["x"] == .595:
            return [dict(apo, text="AP0" if zero_pass == "pill" else "APO")]
        return [_frag("0", .64, .29, .015)] if zero_pass == "tight" else []

    image = np.zeros((1080, 1920, 3), np.uint8)
    if zero_pass == "direct":
        image[322:347, 1225:1243] = (0, 225, 255)
    row, free = _both_cost_readers(
        monkeypatch, parts, retry, image=image, direct=lambda _: ([("0", .99)], 0),
    )
    assert row["ap"] is None
    assert free["ap"] is None and free["apConflict"]
    assert (40 if source == "banner" else 20) in free["apObserved"]


@pytest.mark.parametrize("price,expected", [("20", 20), ("４O", 40)])
def test_unconfirmed_standalone_price_is_retained_without_authorizing_entry(monkeypatch, price, expected):
    parts = [_frag(price, .638, .29, .023, conf=.85)]
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] is None and free["ap"] is None
    assert free["apObserved"] == [expected] and not free["apConflict"]


@pytest.mark.parametrize("stage", ["pill", "tight", "wide"])
@pytest.mark.parametrize("split", [False, True])
def test_ticket_visible_only_on_cost_retry_is_a_row_item_cost(monkeypatch, stage, split):
    apo, promo = _discount_row()
    parts = [promo] if stage == "pill" else [apo, promo]
    price = [_frag("入场券2", .636, .29, .045, conf=.98)]
    if split:
        price = [_frag("入场券", .636, .29, .03), _frag("2", .669, .29, .012)]

    def retry(area):
        kind = "pill" if area["x"] == .595 else "tight" if area["x"] == .632 else "wide"
        if kind != stage:
            return []
        return [*price, apo if stage == "pill" else _frag("0", .64, .29, .014)]

    row, free = _both_cost_readers(monkeypatch, parts, retry)
    assert row["itemCost"] and row["ap"] is None and "消耗活动道具" in row["evidence"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("via_detector", [True, False])
def test_item_seen_only_on_masked_reread_stops_both_readers(monkeypatch, via_detector):
    from mash_cv import cn_story_quest as story
    from mash_cv.cn_free_quest import read_cn_free_quest

    monkeypatch.setattr(story, "_discover_arrow_rows", lambda _: [(1355, 304)])
    monkeypatch.setattr(story, "_read_progress_strip", lambda *_: (0, 3, False))
    frame = _load(FREE_DATA / "oc3-pending.png")
    title = _frag("幻想巡游", .61, 204/1080, .08, 40/1080)

    def recognize(image, area):
        if image.shape[0] != 1080:
            return {"fragments": [_frag("入场券2", .1, .2, .8, .6, .98)]}
        return {"fragments": [title, *_discount_row()] if area["w"] >= .48 else []}

    direct = None if via_detector else lambda _: ([("入场券2", .98)], 0)
    row, = read_cn_story_list(frame, recognize, text_recognizer=direct)["rows"]
    free = read_cn_free_quest(frame, title["region"], recognize, direct)
    assert row["itemCost"] and row["ap"] is None
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("error", [TimeoutError, RuntimeError, ValueError])
@pytest.mark.parametrize("file,top", [
    (FREE_DATA / "oc3-pending.png", 184),
    (FREE_DATA.parent / "real_feedback/images/cn_lb5_olympus_frontline_underground_0ap_real.jpg", 176),
])
def test_failed_digit_retry_never_uses_discount(monkeypatch, error, file, top):
    calls = []

    def fail(crops):
        calls.append(len(crops))
        raise error("digit worker failed")

    row, free = _both_cost_readers(
        monkeypatch, _discount_row(), lambda _: [], image=_load(file), direct=fail, top=top,
    )
    assert calls == [1, 1]
    assert row["ap"] is None and free["ap"] is None and free["apConflict"]


def test_free_quest_skipped_digit_retry_is_not_missing_evidence(monkeypatch):
    from mash_cv import cn_quest_cost
    monkeypatch.setattr(cn_quest_cost, "ocr_budget_remaining", lambda: 3.5)
    row, free = _both_cost_readers(
        monkeypatch, _discount_row(), lambda _: pytest.fail("retry called after budget expired"),
    )
    assert row["ap"] is None and free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("size", [(1280, 800), (1920, 1080), (2340, 1080)])
def test_cost_crops_exclude_progress_reward_and_adjacent_rows(monkeypatch, size):
    areas = []
    noise = [
        _frag("任务进行度", .682, .25, .08), _frag("1/3", .692, .29, .03),
        _frag("x3", .899, .309, .025), _frag("40", .64, .55, .02),
        _frag("消耗AP40！", .73, .61, .16),
    ]
    def retry(area):
        areas.append(area)
        return noise

    row, free = _both_cost_readers(
        monkeypatch, [*_discount_row(), *noise], retry,
        image=np.zeros((size[1], size[0], 3), np.uint8), arrow=1330,
    )
    assert row["ap"] == free["ap"] == 0 and not free["apConflict"]
    assert len(areas) >= 4 and all(a["x"] + a["w"] < .682 for a in areas)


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
    low_paid = read_cn_story_list(img, rec_low_conf_ap40)["rows"][0]
    assert low_paid["ap"] is None and low_paid["itemCost"]
    assert low_paid["apObserved"] == [1, 40]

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
    kp = read_cn_story_list(img, rec_low_conf_kp)["rows"][0]
    assert kp["ap"] is None and kp["itemCost"]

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
        spaced = read_cn_story_list(img, rec_spaced)["rows"][0]
        assert spaced["ap"] is None and spaced["itemCost"]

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
    ambiguous = read_cn_story_list(img, rec_ap1_tight)["rows"][0]
    assert ambiguous["ap"] is None and ambiguous["apConflict"] and not ambiguous["itemCost"]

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
    assert olympus["apObserved"] == [1] and not olympus["apConflict"]

    # A missing header cannot rule out Ooku. Keep a confirmed lantern as an item.
    rec_non_ooku = ooku_recognizer(
        [
            _frag("其他活动道具关", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
        ],
        header_frags=[],
        tight_cost_frags=ooku_tight_cost,
    )
    other = read_cn_story_list(img, rec_non_ooku)["rows"][0]
    assert other["ap"] is None and other["itemCost"]
    assert other["apObserved"] == [1] and not other["apConflict"]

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
    paid = read_cn_story_list(img, rec_ap40)["rows"][0]
    assert paid["ap"] == 40 and paid["itemCost"]

    rec_pod = ooku_recognizer(
        [
            _frag("白纸化关卡", 0.608, 0.232),
            _frag("消耗失败时无消耗", 0.611, 0.295, 0.12, 0.025, conf=0.98),
            _frag("风暴罐", 0.613, 0.335, 0.05, 0.036, conf=0.99),
        ],
        header_frags=ooku_header,
        tight_cost_frags=ooku_tight_cost,
    )
    pod = read_cn_story_list(img, rec_pod)["rows"][0]
    assert pod["ap"] is None and pod["itemCost"]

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
    assert free_row["ap"] is None and free_row["apConflict"]


@pytest.mark.parametrize("header", ["大奥", "德川回天迷宫", "德川回天", "奥", "德川", "回天", "迷宫", ""])
@pytest.mark.parametrize("has_zero", [False, True])
def test_ooku_refund_without_lantern_reading_stays_blocked(monkeypatch, header, has_zero):
    parts = [_frag(header, .89, .03), _frag("消耗失败时无消耗", .61, .25, .10)]
    if has_zero:
        parts.append(_oc2_cost("AP 0"))
    row, _ = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] is None and row["apConflict"] and not row["itemCost"]


@pytest.mark.parametrize("wide,tight,expected", [
    ([], [], "unknown"), (["德川"], [], "unknown"), (["回天"], [], "unknown"),
    (["迷宫"], [], "unknown"), (["菜单", "AP"], [], "unknown"),
    (["大"], ["大"], "unknown"), (["任务进行度"], [], "unknown"),
    (["德川回天"], [], "unknown"), (["德川"], ["回天"], "unknown"), ([], ["奥"], "ooku"),
    (["德川", "回天迷宫"], [], "ooku"), (["大奥"], [], "ooku"),
    (["天迷", "主线物语"], ["天迷"], "unknown"),
    (["主线", "物语"], ["活动", "任务", "自由关卡"], "unknown"),
    (["主", "线物", "语"], ["管理", "室", "通知", "返回", "菜单", "关闭"], "unknown"),
    (["活动关卡"], ["主线任务"], "unknown"),
    (["奥"], ["奥尔良"], "other"), (["奥"], ["林匹斯"], "other"),
    (["奥", "尔良"], [], "other"), (["邪龙百年战争奥尔良"], ["奥"], "other"),
    *[([name], [], "other") for name in (
        "卡美洛", "奥尔良", "魔剑强袭后篇", "第七特异点 巴比伦尼亚", "第四特异点 伦敦",
        "特异点F", "亚种特异点", "异闻带", "Lostbelt No.7", "奏章", "A.D.1273",
        "B.C.2655", "SE.RA.PH", "虚数大海战", "通古斯卡", "迪拜", "圣诞节2018",
    )],
])
def test_ooku_header_needs_chapter_evidence(wide, tight, expected):
    from mash_cv.cn_quest_cost import _classify_ooku_header

    header = [_frag(t, .74 + i * .05, .03) for i, t in enumerate(wide)]
    def recognize(_, area):
        return {"fragments": [_frag(t, .88, .03) for t in tight]}

    assert _classify_ooku_header(None, recognize, header) == expected


@pytest.mark.parametrize("fragment", ["天迷", "川回", "宫大"])
@pytest.mark.parametrize("has_zero", [False, True])
@pytest.mark.parametrize("lantern", [False, True])
def test_repeated_ooku_fragment_never_clears_a_refund(monkeypatch, fragment, has_zero, lantern):
    header = _frag(fragment, .88, .03)
    badge = _frag("消耗失败时无消耗", .61, .25, .10)
    parts = [header, badge]
    if has_zero:
        parts.append(_oc2_cost("AP0"))

    def retry(area):
        if area["x"] == .87:
            return [header]
        if area["x"] == .59 and lantern:
            return [badge, _frag("1", .63, .29, .018)]
        return []

    row, _ = _both_cost_readers(monkeypatch, parts, retry)
    assert row["itemCost"] is lantern
    if not lantern:
        assert row["ap"] is None and row["apConflict"]


@pytest.mark.parametrize("hint", ["大奥", "奥", "主线奥", "德川回天迷宫", "天迷", "川回", "宫大"])
@pytest.mark.parametrize("tight_hint", [False, True])
def test_dim_ooku_hint_survives_navigation_and_other_header_text(monkeypatch, hint, tight_hint):
    from mash_cv.cn_quest_cost import _classify_ooku_header

    nav = [_frag("主线", .62, .03), _frag("物语", .68, .03)]
    dim = [_frag(hint, .88, .03, conf=.70)]
    wide, tight = (nav, dim) if tight_hint else (nav + dim, [])

    def retry(area):
        return tight if area["x"] == .87 else []

    assert _classify_ooku_header(None, lambda _, a: {"fragments": retry(a)}, wide) == "unknown"
    # Even a readable era cannot erase an Ooku hint from either OCR pass.
    for header in (wide, [*wide, _frag("A.D.1670", .79, .08)]):
        parts = [*header, _frag("消耗失败时无消耗", .61, .25, .10), _oc2_cost("AP0")]
        row, _ = _both_cost_readers(monkeypatch, parts, retry)
        assert row["ap"] is None and row["apConflict"] and not row["itemCost"]


@pytest.mark.parametrize("wide", [["奥", "尔良"], ["邪龙百年战争奥尔良"], ["奥林匹斯"]])
def test_split_orleans_and_olympus_override_a_tight_single_ao(monkeypatch, wide):
    parts = [_frag(t, .75 + i * .06, .03) for i, t in enumerate(wide)]
    parts.extend([_frag("消耗失败时无消耗", .61, .25, .10), _oc2_cost("AP 0")])
    row, _ = _both_cost_readers(monkeypatch, parts, lambda _: [_frag("奥", .89, .03)])
    assert row["ap"] == 0 and not row["apConflict"] and not row["itemCost"]


@pytest.mark.parametrize("lantern", [False, True])
@pytest.mark.parametrize("header", [None, "卡美洛"])
def test_missing_or_dim_header_cannot_clear_a_refund_with_ap_zero(monkeypatch, lantern, header):
    badge = _frag("消耗失败时无消耗", .61, .25, .10)
    parts = [badge, _oc2_cost("AP 0")]
    if header:
        parts.append(_frag(header, .88, .03, conf=.70))

    def retry(area):
        if area["x"] == .87:
            return [_frag("卡美洛", .88, .03, conf=.70)]
        # The tall refund box can overlap the top of the quantity band.
        return [_frag("消耗失败时无消耗", .61, .262, .10), _frag("1", .63, .29, .018)] if lantern else []

    row, _ = _both_cost_readers(monkeypatch, parts, retry)
    assert row["itemCost"] is lantern
    if not lantern:
        assert row["ap"] is None and row["apConflict"]


@pytest.mark.parametrize("stage", ["pill", "digit", "wide", "mask", "binary"])
@pytest.mark.parametrize("lantern", [False, True])
def test_ooku_refund_first_seen_on_retry_still_checks_lantern(monkeypatch, stage, lantern):
    apo, promo = _discount_row()
    parts = [_frag("大奥", .89, .03), promo]
    if stage != "pill":
        parts.append(apo)
    frame = np.zeros((1080, 1920, 3), np.uint8)
    if stage in ("mask", "binary"):
        frame[322:347, 1225:1243] = (0, 225, 255)
    badge = _frag("失败时无消耗", .635, .29, .03, .015)

    def retry(area):
        if area["x"] == .59:
            return ([_frag("消耗失败时无消耗", .61, .25, .10),
                     _frag("1", .63, .29, .018)] if lantern else [])
        if stage == "pill" and area["x"] == .595:
            return [badge, _oc2_cost("AP0")]
        if (stage == "digit" and area["x"] == .632) or (stage == "wide" and .595 < area["x"] < .632):
            return [badge, _frag("0", .64, .30, .015)]
        if stage == "binary" and area["w"] == 1:
            return [badge]
        return []

    direct = (lambda _: ([("失败时无消耗", .99)], 0)) if stage == "mask" else None
    row, free = _both_cost_readers(monkeypatch, parts, retry, image=frame, direct=direct)
    assert row["itemCost"] is lantern
    if not lantern:
        assert row["ap"] is None and row["apConflict"]
    assert free["ap"] is None and free["apConflict"]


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

    # 4) Full-width digit "AP０" and nonzero "消耗AP:5" parse directly.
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
    runtime._current_server = "CN"
    ocr = mcv._get_ocr()
    text_rec = getattr(ocr, "text_recognizer", None) if ocr is not None else None
    view = read_cn_story_list(img, mcv._ocr_region, text_recognizer=text_rec)
    assert len(view["rows"]) == 3
    assert [r["ap"] for r in view["rows"]] == [0, 0, 0]


def test_white_pure_story_zero_ap_and_low_conf_detector_and_wei_zero_banner():
    from mash_cv.cn_quest_cost import _recognize_ap_digit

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
    from mash_cv.cn_quest_cost import _parse_ap_result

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

    conflict = read_cn_story_list(img, rec_conflict_with_ooku_label)["rows"][0]
    assert conflict["ap"] is None and conflict["apConflict"] and conflict["apObserved"] == [0, 40]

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
    from mash_cv import cn_quest_cost

    parts = [_frag("AP 0", .55, .28), _frag("入场券", .63, .28)]
    for x, y in ((.83, .28), (.71, .21)):
        assert not cn_quest_cost._has_item_cost(None, parts + [_frag("2", x, y)], 150, None)
    assert cn_quest_cost._has_item_cost(None, [_frag("2", .71, .28), *parts], 150, None)


def test_mixed_list_progress_above_ticket_does_not_split_price(monkeypatch):
    from mash_cv import cv as mcv

    monkeypatch.setattr(runtime, "_current_server", "CN")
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
    for danger in ("消耗虚数之鳞", "可使用续关道具！", "持有×23"):
        assert read(*modal, _frag("无消耗", .42, .53), _frag(danger, .4, .6))["kind"] == "blocked"
    room = [_frag("德川回天迷宫 大奥", .7, .03), _frag("未通关房间", .4, .5)]
    assert not read(*room)
    room.append(_frag("AP0", .41, .53))
    assert read(*room)["kind"] == "ookuRoom"
    for text in ("死胡同", "机关", "御铃行灯×1", "可使用续关道具！", "持有×23"):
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


@pytest.mark.parametrize("size", [(1920, 1080), (1280, 720), (2560, 1440)])
def test_section_15_seventh_arrow_and_next_badge_are_not_a_clear(size):
    img = _load(INTERLUDE_CN_DATA / "mixed-list.jpg")
    arrow = _template("arrow")
    h, w = arrow.shape[:2]
    gray = cv2.cvtColor(arrow, cv2.COLOR_BGR2GRAY)
    mask = (gray > 65) & (gray < 170) & (np.ptp(arrow.astype(np.int16), axis=2) < 28)
    for idx in range(7):
        x = round(1355 + idx * 39.3)
        slot = img[347:347 + h, x:x + w]
        slot[:] = arrow
        if idx < 6:
            slot[mask] = (220, 175, 65)
    fragments = [
        _frag("NEXT", .596, .232), _frag("第15节", .623, .232),
        _frag("散热大公", .71, .232), _frag("任务进行度", .712, .308),
        _frag("AP 0", .613, .335, .039, .036),
        _frag("自由关卡", .50, .752), _frag("已获取", .87, .801),
        _frag("AP 5", .613, .855, .039, .036),
    ]
    view = read_cn_story_list(cv2.resize(img, size, interpolation=cv2.INTER_AREA),
                              lambda *_: {"fragments": fragments})
    first, last = view["rows"]
    assert first["title"] == "第15节 散热大公"
    assert (first["progress"], first["total"], first["cleared"]) == (6, 7, False)
    assert not first["isFreeQuest"] and first["ap"] == 0
    assert last["isFreeQuest"] and last["cleared"]


@pytest.mark.parametrize("later_arrow", [True, False])
def test_gap_after_six_arrows_does_not_invent_a_clear_or_count_neighbour(later_arrow):
    from mash_cv.cn_story_quest import _read_progress_strip

    img = np.zeros((1080, 1920, 3), dtype=np.uint8)
    arrow = _template("arrow")
    h, w = arrow.shape[:2]
    filled = arrow.copy()
    gray = cv2.cvtColor(arrow, cv2.COLOR_BGR2GRAY)
    mask = (gray > 65) & (gray < 170) & (np.ptp(arrow.astype(np.int16), axis=2) < 28)
    filled[mask] = (220, 175, 65)
    for idx in range(6):
        x = round(1355 + idx * 39.3)
        img[347:347+h, x:x+w] = filled
    start = round(1355 + 6 * 39.3)
    cv2.circle(img, (start + w//2, 347 + h//2), 9, (220, 170, 75), 3)
    x = round(1355 + 7 * 39.3)
    if later_arrow:
        img[347:347+h, x:x+w] = arrow
    else:
        cv2.rectangle(img, (x, 347), (x+w, 347+h), (220, 170, 75), 3)
    progress, total, _ = _read_progress_strip(img, 1355, 347)
    assert (progress, total) == ((None, None) if later_arrow else (6, 6))


@pytest.mark.parametrize("actual", [10, 20, 40])
@pytest.mark.parametrize("source", ["row", "pill"])
def test_broken_tens_cannot_authorize_weak_leading_digit(monkeypatch, actual, source):
    from mash_cv import cn_quest_cost

    monkeypatch.setattr(cn_quest_cost, "_partial_price", lambda *_: True)
    price = _oc2_cost(f"AP{actual // 10}", .86)
    row, _ = _both_cost_readers(
        monkeypatch, [price] if source == "row" else [_oc2_cost("AP?", .7)],
        lambda _: [price] if source == "pill" else [],
    )
    assert row["ap"] is None and row["apConflict"]
    assert actual // 10 in row["apObserved"]


@pytest.mark.parametrize("parts", [["×2"], ["x2"], ["Ｘ2"], ["×", "2"]])
def test_standalone_item_multiplier_in_price_retry_vetoes_paid_quote(monkeypatch, parts):
    row, free = _both_cost_readers(
        monkeypatch, [_oc2_cost("AP24", .86)], lambda _: [_oc2_cost(part, .99) for part in parts]
    )
    assert row["ap"] is None and row["itemCost"] and row["apConflict"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("multiplier", ["×2", "x2", "Ｘ2"])
def test_full_row_item_multiplier_survives_empty_retry(monkeypatch, multiplier):
    parts = [
        _oc2_cost("AP24", .86),
        _frag(multiplier, .72, 330 / 1080, .03, .032, .99),
    ]
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] is None and row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("multiplier", ["×2", "x2", "Ｘ2"])
def test_full_row_standalone_item_multiplier_blocks_manual_entry(monkeypatch, multiplier):
    row, free = _both_cost_readers(
        monkeypatch, [_frag(multiplier, .65, 330 / 1080, .03, .032, .99)], lambda _: []
    )
    assert row["ap"] is None and row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


def test_cost_box_standalone_multiplier_blocks_manual_entry_without_retry(monkeypatch):
    row, free = _both_cost_readers(monkeypatch, [_oc2_cost("×2", .99)], lambda _: [])
    assert row["ap"] is None and row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("label", ["任务进行度", "通关报酬", "奖励"])
def test_full_row_multiplier_on_progress_or_reward_line_is_not_item_cost(monkeypatch, label):
    parts = [
        _oc2_cost("AP24", .86),
        _frag(label, .72, 330 / 1080, .07, .032, .99),
        _frag("×2", .80, 330 / 1080, .03, .032, .99),
    ]
    row, _ = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] == 24 and not row["itemCost"]


@pytest.mark.parametrize("multiplier", ["x5", "×5", "×3"])
@pytest.mark.parametrize("x", [.834, .835, .840, .855, .899])
def test_unlabelled_first_clear_reward_is_not_a_price(monkeypatch, multiplier, x):
    parts = [_oc2_cost("AP 0"), _frag(multiplier, x, .309, .024, .022)]
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] == 0 and not row["itemCost"] and not row["apConflict"]
    assert free["ap"] == 0 and not free["apConflict"]


@pytest.mark.parametrize("name", ["入场券", "消耗"])
@pytest.mark.parametrize("x", [.834, .835, .840, .850])
def test_edge_multiplier_belongs_to_adjacent_price_label(monkeypatch, name, x):
    parts = [_oc2_cost("AP 0"), _frag(name, .766, .29), _frag("×2", x, .29, .024)]
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] == 0 and row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("name", ["入场券", "消耗"])
@pytest.mark.parametrize("x", [.834, .835, .840])
@pytest.mark.parametrize("inventory_count", [True, False])
def test_ticket_claim_precedes_overlapping_inventory(monkeypatch, name, x, inventory_count):
    def part(text, left, cy, width):
        return _frag(text, left, (184 + cy - 15) / 1080, width, 30 / 1080)

    parts = [
        part("AP 0", .610, 155, .04), part(name, .766, 155, .06),
        part("×2", x, 168, .024), part("持有", .778, 180, .04),
    ]
    if inventory_count:
        parts.append(part("×23", .865, 180, .03))
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] == 0 and row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("reverse", [False, True])
def test_inventory_prefers_its_own_baseline_over_a_closer_price(monkeypatch, reverse):
    parts = [
        _oc2_cost("AP0"), _frag("持有", .778, .32, .04),
        _frag("×2", .805, .32 - 12 / 1080, .024), _frag("×23", .865, .32, .03),
    ]
    row, free = _both_cost_readers(monkeypatch, parts[::-1] if reverse else parts, lambda _: [])
    assert row["itemCost"] and free["apConflict"] and free["ap"] is None


@pytest.mark.parametrize("name_x,dy", [(.70, 0), (.766, 19)])
def test_edge_multiplier_does_not_borrow_a_remote_name(monkeypatch, name_x, dy):
    parts = [_oc2_cost("AP 0"), _frag("入场券", name_x, .29 - dy / 1080),
             _frag("×2", .835, .29, .024)]
    row, _ = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] == 0 and not row["itemCost"]


@pytest.mark.parametrize("top", [175, 227, 710, 790])
def test_price_and_inventory_alignment_limits_apply_on_every_row(monkeypatch, top):
    def part(text, x, cy, width):
        return _frag(text, x, (top + cy - 15) / 1080, width, 30 / 1080)

    base = [part("AP0", .61, 145, .04)]
    inventory = [part("持有", .68, 180, .04), part("×23", .78, 168, .03)]
    ticket = [part("入场券", .745, 140, .045), part("×2", .835, 158, .024)]
    for extra, expected in [(inventory, False), (ticket, True)]:
        row, free = _both_cost_readers(monkeypatch, base + extra, lambda _: [], top=top)
        assert row["itemCost"] is expected and free["apConflict"] is expected


@pytest.mark.parametrize("x,expected", [(.58, True), (.83, True), (.84, False), (.855, False)])
def test_standalone_multiplier_must_fit_the_price_column(monkeypatch, x, expected):
    parts = [_oc2_cost("AP 0"), _frag("×2", x, .29, .024)]
    row, _ = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["itemCost"] is expected


@pytest.mark.parametrize("inventory", [
    ["持有×23"], ["持有 23"], ["持有", "×23"], ["持有", "23"],
    ["可使用续关道具！", "持有", "×23"], ["续关道具", "持有×23剩余10日"],
])
@pytest.mark.parametrize("price", [None, "×2", "入场券×2", "消耗通行证×2"])
def test_continue_inventory_never_masks_a_ticket(monkeypatch, inventory, price):
    parts = [_oc2_cost("AP 0")]
    if price:
        parts.append(_frag(price, .72, (184 + 145 - 15) / 1080, .04, 30 / 1080))
    # Even if the ribbon drifts up into the item band, its line is 35 px below the price.
    parts.extend(_frag(t, .68 + i * .065, (184 + 180 - 15) / 1080, .05, 30 / 1080)
                 for i, t in enumerate(inventory))
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] == 0 and row["itemCost"] is (price is not None)
    assert free["apConflict"] is (price is not None)


@pytest.mark.parametrize("gap", [20, 26, 27, 28, 35])
@pytest.mark.parametrize("split", [True, False])
def test_ticket_above_continue_ribbon_survives_close_baselines(monkeypatch, gap, split):
    y = (184 + 180 - 15) / 1080
    parts = [
        _frag("AP 0", .610, y - gap / 1080, .04, 30/1080),
        _frag("×2", .720, y - gap / 1080, .03, 30/1080),
        _frag("可使用续关道具！", .621, y, .115, 30/1080),
    ]
    if split:
        parts.extend([_frag("持有", .778, y, .04, 30/1080), _frag("×23", .82, y, .03, 30/1080)])
    else:
        parts.append(_frag("持有×23", .778, y, .08, 30/1080))
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] == 0 and row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("countdown", [True, False])
@pytest.mark.parametrize("y", [.329, .306])
def test_split_leyline_inventory_with_or_without_days(monkeypatch, countdown, y):
    parts = [_oc2_cost("AP 0"), _frag("可使用续关道具！", .621, y + .001, .115, .041),
             _frag("持有", .778, y, .044, .043), _frag("×23", .82, y, .036, .043)]
    if countdown:
        parts.append(_frag("剩余10日", .86, y, .09, .043))
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] == 0 and not row["itemCost"] and not row["apConflict"]
    assert free["ap"] == 0 and not free["apConflict"]


@pytest.mark.parametrize("label,x,dy,expected", [
    ("持有", .65, 12, False), ("持有", .62, 0, False),
    ("持有", .65, 13, True), ("持有", .58, 0, True),
    ("持有", .76, 0, True), ("续关道具", .65, 0, True),
])
def test_only_the_adjacent_inventory_count_is_exempt(monkeypatch, label, x, dy, expected):
    parts = [_oc2_cost("AP0"), _frag(label, x, .29 + dy / 1080, .04),
             _frag("×2", .72, .29, .025)]
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["itemCost"] is expected and free["apConflict"] is expected


def test_continue_inventory_and_progress_leave_ticket_visible_without_ap(monkeypatch):
    parts = [
        _frag("任务进行度", .712, .25), _frag("入场券×2", .66, .29),
        _frag("持有", .72, .322), _frag("×23", .79, .322),
    ]
    row, free = _both_cost_readers(monkeypatch, parts, lambda _: [])
    assert row["ap"] is None and row["itemCost"]
    assert free["ap"] is None and free["apConflict"]


@pytest.mark.parametrize("quote,retry,conflict,observed", [
    ("AP24", "AP50", True, [24, 50]),
    ("AP24", "AP99", True, [24, 99]),
    ("AP50", None, False, [50]),
    ("APO", None, False, []),
])
def test_story_row_exports_cost_vetoes_for_manual_confirmation(monkeypatch, quote, retry, conflict, observed):
    row, _ = _both_cost_readers(
        monkeypatch, [_oc2_cost(quote, .86)], lambda _: [_oc2_cost(retry, .99)] if retry else []
    )
    assert row["ap"] is None and not row["itemCost"]
    assert row["apConflict"] is conflict and row["apObserved"] == observed


def test_dim_free_label_without_infinity_excludes_paid_story_quote(monkeypatch):
    row, _ = _both_cost_readers(
        monkeypatch, [_frag("Free", .51, 210/1080, conf=.86), _oc2_cost("AP24", .86)], lambda _: []
    )
    assert row["isFreeQuest"] and row["ap"] is None


def test_story_missing_label_distinguishes_broken_price_from_refund(monkeypatch):
    image = np.zeros((1080, 1920, 3), np.uint8)
    image[316:345, 1224:1229] = 255
    image[316:345, 1250:1255] = 255
    broken, _ = _both_cost_readers(monkeypatch, [], lambda _: [], image=image)
    assert broken["ap"] is None and broken["apConflict"]
    refund, free = _both_cost_readers(
        monkeypatch, [_frag("卡美洛", .88, .03), _oc2_cost("失败时无消耗")], lambda _: [],
    )
    assert refund["ap"] is None and not refund["apConflict"] and not refund["itemCost"]
    assert free["ap"] is None and free["apConflict"]
