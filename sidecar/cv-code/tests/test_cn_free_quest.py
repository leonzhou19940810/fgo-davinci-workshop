"""Real sanitized pending frame; recolored phases and OCR completion are simulations."""
from pathlib import Path
import json
import cv2
import numpy as np
import pytest
from mash_cv.cn_free_quest import read_cn_free_quest, _template

DATA = Path(__file__).with_name("test_data") / "cn_free_quest"
TITLE = {"x": .6, "y": 207/1080, "w": .07, "h": 34/1080}


def recognize(*texts):
    return lambda *_: {"fragments": [{"text": t, "ocrConfidence": .99,
        "region": {"x": .86 if t in ("首次报酬", "已获取") else .51,
                   "y": .35 if t in ("CLEAR", "完成") else .28,
                   "w": .07, "h": .03}} for t in texts]}


def frame(size=(1920,1080)):
    img = cv2.imread(str(DATA / "oc3-pending.png"))
    assert img is not None
    return cv2.resize(img, size, interpolation=cv2.INTER_AREA)


@pytest.mark.parametrize("size", [(1920,1080),(1280,720),(2560,1440)])
def test_real_pending_frame_has_crystal_and_zero_of_three_phases(size):
    result = read_cn_free_quest(frame(size), TITLE, recognize("首次报酬"))
    assert result["rewardClaimed"] is False
    assert result["firstClearCrystal"] is True
    assert (result["progress"],result["total"]) == (0,3)


@pytest.mark.parametrize("count", [1,2,3])
@pytest.mark.parametrize("size", [(1920,1080),(1280,720),(2560,1440)])
def test_simulated_blue_progress_is_read_from_pixels_not_catalog(count,size):
    img=frame()
    for name,x,y in [("arrow",1355,304),("arrow",1394,304),("infinity",1447,305)][:count]:
        template=_template(name);h,w=template.shape[:2]
        gray=cv2.cvtColor(template,cv2.COLOR_BGR2GRAY)
        mask=(gray>65)&(gray<170)&(np.ptp(template.astype(np.int16),axis=2)<28)
        img[y:y+h,x:x+w][mask]=(220,175,65)
    result=read_cn_free_quest(cv2.resize(img,size,interpolation=cv2.INTER_AREA),TITLE,recognize("首次报酬"))
    assert (result["progress"],result["total"]) == (count,3)


def test_no_reward_text_never_implies_claimed_and_new_is_not_evidence():
    for texts in [(),("新！",),("Clearance",)]:
        result=read_cn_free_quest(frame(),TITLE,recognize(*texts))
        assert result["rewardClaimed"] is None
        assert result["firstClearCrystal"] is None


def test_explicit_clear_ocr_is_required_and_conflict_is_unknown():
    result=read_cn_free_quest(frame(),TITLE,recognize("CLEAR"))
    assert result["rewardClaimed"] is True
    assert result["firstClearCrystal"] is None
    conflict=read_cn_free_quest(frame(),TITLE,recognize("CLEAR","首次报酬"))
    assert conflict["rewardClaimed"] is None


def test_missing_crystal_and_unreadable_progress_remain_unknown():
    img=frame();img[285:380,1350:1785]=0
    result=read_cn_free_quest(img,TITLE,recognize("首次报酬"))
    assert result["rewardClaimed"] is False
    assert result["firstClearCrystal"] is None
    assert result["progress"] is None
    assert result["total"] is None


@pytest.mark.parametrize("size", [(1920,1080),(1280,720),(2560,1440)])
@pytest.mark.parametrize("title", ["相遇的十字路口", "伫立的摩天大楼"])
def test_real_claimed_rows_have_completed_pixels_and_acquired_reward(size, title):
    img=cv2.imread(str(DATA / "oc2-claimed.png"))
    observation=json.loads((DATA / "oc2-claimed-ocr.json").read_text())
    title_region=next(f["region"] for f in observation["fragments"] if f["text"]==title)
    # Recorded native OCR of this real screenshot, not generated completion text.
    result=read_cn_free_quest(cv2.resize(img,size,interpolation=cv2.INTER_AREA), title_region,
                              lambda *_: observation)
    assert result["rewardClaimed"] is True
    assert (result["progress"],result["total"]) == (3,3)


def test_reward_marker_on_another_row_does_not_mark_this_row_claimed():
    observation=recognize("已获取")(None,None)
    observation["fragments"][0]["region"]["y"] += .26
    result=read_cn_free_quest(frame(),TITLE,lambda *_:observation)
    assert result["rewardClaimed"] is None


def test_nonsequential_progress_is_unknown():
    img=frame();template=_template("arrow");h,w=template.shape[:2]
    gray=cv2.cvtColor(template,cv2.COLOR_BGR2GRAY)
    mask=(gray>65)&(gray<170)&(np.ptp(template.astype(np.int16),axis=2)<28)
    img[304:304+h,1394:1394+w][mask]=(220,175,65)
    result=read_cn_free_quest(img,TITLE,recognize("首次报酬"))
    assert result["progress"] is None
    assert result["total"] is None
