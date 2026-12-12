"""Replay the actual CN list without ADB or a JP-only anchor template."""
from pathlib import Path

import cv2
import pytest

from mash_cv import cv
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
