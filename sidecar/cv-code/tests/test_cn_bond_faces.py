"""Replay the actual CN list without ADB or a JP-only anchor template."""
from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv import cv, runtime
from mash_cv.cn_bond_faces import find_faces

DATA = Path(__file__).parent / "test_data/cn_bond"


@pytest.mark.parametrize("width", [960, 1280, 1920, 2560])
def test_catalog_face_survives_cn_openable_text_and_scaling(width):
    frame = cv2.imread(str(DATA / "list.png"))
    frame = cv2.resize(frame, (width, width * 9 // 16))
    result = cv._find_enhancement_servant_grid(frame, dict(
        layout="cn_bond", faceTemplatePaths=[str(DATA / "artoria.png")]))
    assert result["found"]
    assert len(result["matches"]) == 1
    hit = result["matches"][0]
    assert hit["score"] > .94
    assert .40 < hit["x"] < .43 and .36 < hit["y"] < .41


def test_other_art_and_wrong_page_do_not_select():
    frame = cv2.imread(str(DATA / "list.png"))
    assert not find_faces(frame, dict(faceTemplatePaths=[str(DATA / "other_art.png")]))["found"]
    frame[:] = 127
    assert not find_faces(frame, dict(faceTemplatePaths=[str(DATA / "artoria.png")]))["found"]


def test_repeated_catalog_faces_merge_but_distinct_owned_copies_do_not():
    frame = cv2.imread(str(DATA / "list.png"))
    paths = [str(DATA / "artoria.png")] * 2
    assert len(find_faces(frame, dict(faceTemplatePaths=paths))["matches"]) == 1
    # Simulated second owned copy at another slot; preserve both candidates so
    # the backend cannot arbitrarily spend a lantern on one of them.
    frame[292:566, 958:1208] = frame[292:566, 676:926]
    result = find_faces(frame, dict(faceTemplatePaths=paths))
    assert len(result["matches"]) == 2


def _captured_cards(name):
    # Lossless normalized crops of the two reported lists. Only the named
    # cards are retained; no desktop, profile, currencies, or other UI.
    frame = np.zeros((540, 960, 3), np.uint8)
    cards = cv2.imread(str(DATA / f"{name}.png"))
    top = 238 if name == "seven" else 137
    frame[top:top + len(cards), 49:749] = cards
    return frame


@pytest.mark.parametrize("name,face,x,y", [
    ("seven", "37_4", 499, 293),
    ("five", "444_1", 680, 209),
    ("five", "artoria", 257, 209),
    ("five", "37_2", 398, 209),
    ("five", "16_4", 116, 359),
])
@pytest.mark.parametrize("width", [960, 1920])
def test_live_bond_cards_have_one_correct_match(name, face, x, y, width):
    image = cv2.resize(_captured_cards(name), (width, width * 9 // 16))
    result = cv._find_enhancement_servant_grid(image, dict(
        layout="cn_bond", faceTemplatePaths=[str(DATA / f"{face}.png"), str(DATA / "other_art.png")]))
    hit, = result["matches"]
    assert hit["template"] == face + ".png"
    assert hit["score"] > .94
    assert abs(hit["x"] * 960 - x) < 2 and abs(hit["y"] * 540 - y) < 2


@pytest.mark.parametrize("size,columns", [(80, 7), (83, 7), (86, 7),
                                          (96, 6), (100, 6), (103, 6), (117, 5), (123, 5)])
def test_adjacent_copies_and_outer_columns_survive_coarse_search(size, columns):
    frame = np.zeros((540, 960, 3), np.uint8)
    # Resample a captured eligible portrait including the central banner.
    source = _captured_cards("five")[149:268, 338:457]
    card = cv2.resize(source, (size, size), interpolation=cv2.INTER_AREA)
    paths = [str(DATA / "37_2.png")] * 2
    pitch = 700 // columns
    for index in (0, 1, columns - 1):
        x = 49 + (pitch - size) // 2 + index * pitch
        frame[143:143+size, x:x+size] = card
    hits = find_faces(frame, dict(faceTemplatePaths=paths))["matches"]
    assert len(hits) == 3
    assert sorted(round((m["x"] * 960 - 49) / pitch - .5) for m in hits) == [0, 1, columns - 1]


def test_ineligible_copy_and_openable_copy_do_not_conflict():
    frame = _captured_cards("seven")
    path = str(DATA / "16_4.png")
    # Actual row 3 column 6 is 12/13. Its face alone scores above 0.98.
    result = find_faces(frame, dict(faceTemplatePaths=[path]))
    assert result["score"] > .97 and not result["matches"] and not result["found"]
    frame[146:265, 56:175] = _captured_cards("five")[299:418, 56:175]
    hit, = find_faces(frame, dict(faceTemplatePaths=[path]))["matches"]
    assert hit["x"] < .2


def test_dimmed_copy_needs_explicit_limit_and_uncertain_copy_remains(monkeypatch):
    frame = _captured_cards("seven")
    frame[355:446, 555:645] //= 2
    command = dict(faceTemplatePaths=[str(DATA / "16_4.png")])
    def labels(*texts):
        return {"fragments": [{"text": t, "ocrConfidence": .99} for t in texts]}
    monkeypatch.setattr(runtime, "_ocr_region", lambda *_: labels("已到达", "牵绊等级上限"))
    assert not find_faces(frame, command)["matches"]
    hit, = cv._find_enhancement_servant_grid(frame, dict(
        command, layout="cn_bond", checkBondEligibility=False))["matches"]
    assert hit["found"] and hit["score"] > .90
    for text in ["", "13/13", "可以开放"]:
        monkeypatch.setattr(runtime, "_ocr_region", lambda *_: labels(text))
        assert len(find_faces(frame, command)["matches"]) == 1


@pytest.mark.parametrize("name,x,y", [("enhance_five", 118, 397), ("enhance_seven", 299, 296)])
def test_enhancement_cards_are_matched_beside_their_stars(name, x, y):
    # The same servant on large and small cards, 2026-12-26. Two rows of stars
    # cover the lower face area used for the Dream Lantern list.
    frame = np.zeros((540, 960, 3), np.uint8)
    frame[136:536, 49:749] = cv2.imread(str(DATA / f"{name}.png"))
    command = dict(layout="cn_bond", faceTemplatePaths=[str(DATA / "109_4.png")])
    hit, = cv._find_enhancement_servant_grid(
        frame, dict(command, checkBondEligibility=False))["matches"]
    assert hit["score"] > .93
    assert abs(hit["x"] * 960 - x) < 3 and abs(hit["y"] * 540 - y) < 3
    assert find_faces(frame, command)["score"] < .90
    other = dict(command, faceTemplatePaths=[str(DATA / "other_art.png")], checkBondEligibility=False)
    assert not find_faces(frame, other)["matches"]
