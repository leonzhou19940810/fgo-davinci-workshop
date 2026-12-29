"""Real sanitized pending frame; recolored phases and OCR completion are simulations."""
from pathlib import Path
import json
import cv2
import numpy as np
import pytest
from mash_cv.cn_free_quest import _progress, read_cn_free_quest
from mash_cv.cn_quest_cost import _template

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


@pytest.mark.parametrize("size", [(1920,1080),(1280,720),(2560,1440)])
@pytest.mark.parametrize("name", ["interlude-cn/cleared-map.jpg", "interlude/map.jpg", "interlude/other-map.jpg"])
def test_blue_marks_on_a_real_beige_card_are_read(size, name):
    """Played cards are beige. Reports of stopping after two of three phases."""
    img=cv2.resize(cv2.imread(str(DATA.parent / "screenshots" / name)),(1920,1080),interpolation=cv2.INTER_AREA)
    top={"interlude-cn/cleared-map.jpg":175,"interlude/map.jpg":458,"interlude/other-map.jpg":456}[name]
    assert _progress(cv2.resize(cv2.resize(img,size,interpolation=cv2.INTER_AREA),(1920,1080),interpolation=cv2.INTER_AREA),top)==(3,3)
    # The same card before its last phase: the third mark is still grey.
    template=_template("infinity");h,w=template.shape[:2]
    grey=cv2.cvtColor(template,cv2.COLOR_BGR2GRAY)
    y,x=top+121,1447
    paper=img[y+h//2,1560].astype(np.uint8)
    img[y:y+h,x:x+w]=np.where((grey<200)[...,None],template,paper)
    assert _progress(cv2.resize(cv2.resize(img,size,interpolation=cv2.INTER_AREA),(1920,1080),interpolation=cv2.INTER_AREA),top)==(2,3)


def test_no_reward_text_never_implies_claimed_and_new_is_not_evidence():
    for texts in [(),("新！",),("Clearance",)]:
        result=read_cn_free_quest(frame(),TITLE,recognize(*texts))
        assert result["rewardClaimed"] is None
        assert result["firstClearCrystal"] is None


def test_explicit_clear_ocr_is_required_and_conflict_is_unknown():
    result=read_cn_free_quest(frame(),TITLE,recognize("CLEAR"))
    assert result["rewardClaimed"] is True
    assert result["firstClearCrystal"] is None
    assert result["rewardConflict"] is False
    conflict=read_cn_free_quest(frame(),TITLE,recognize("CLEAR","首次报酬"))
    assert conflict["rewardClaimed"] is None
    assert conflict["rewardConflict"] is True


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


def test_free_quest_reads_zero_ap_via_direct_digit_recognizer_when_detector_misses():
    def rec_apo(_img, region):
        if region["w"] < 0.10:
            return {"fragments": []}
        return {
            "fragments": [
                {"text": "首次报酬", "ocrConfidence": 0.99, "region": {"x": 0.86, "y": 0.22, "w": 0.07, "h": 0.03}},
                {"text": "APO", "ocrConfidence": 0.97, "region": {"x": 0.613, "y": 0.292, "w": 0.037, "h": 0.036}},
            ]
        }

    # Without text_recognizer, ambiguous APO stays None.
    assert read_cn_free_quest(frame((1280, 720)), TITLE, rec_apo)["ap"] is None
    # With strict >= 0.95 direct digit recognizer, 720p yellow 0 resolves to 0.
    res = read_cn_free_quest(
        frame((1280, 720)),
        TITLE,
        rec_apo,
        text_recognizer=lambda crops: ([("0", 0.995)], 0.01),
    )
    assert res["ap"] == 0
    assert res["apConflict"] is False


def test_free_quest_flags_ap_conflict_and_blocks_zero_override():
    def rec_conflict(_img, region):
        if region["w"] < 0.10:
            return {
                "fragments": [
                    {"text": "AP0", "ocrConfidence": 0.96, "region": {"x": 0.613, "y": 0.292, "w": 0.04, "h": 0.036}}
                ]
            }
        return {
            "fragments": [
                {"text": "首次报酬", "ocrConfidence": 0.99, "region": {"x": 0.86, "y": 0.22, "w": 0.07, "h": 0.03}},
                {"text": "AP40", "ocrConfidence": 0.87, "region": {"x": 0.613, "y": 0.292, "w": 0.045, "h": 0.036}},
            ]
        }

    res = read_cn_free_quest(frame((1280, 720)), TITLE, rec_conflict)
    assert res["ap"] is None
    assert res["apConflict"] is True
    assert 40 in res["apObserved"]

    # Low-conf AP40@0.87 + sub-threshold pill AP0@0.74 -> apConflict=True and apObserved=[0, 40].
    def rec_dual_low_conflict(_img, region):
        if region["w"] < 0.10:
            return {
                "fragments": [
                    {"text": "AP0", "ocrConfidence": 0.74, "region": {"x": 0.613, "y": 0.292, "w": 0.04, "h": 0.036}}
                ]
            }
        return {
            "fragments": [
                {"text": "首次报酬", "ocrConfidence": 0.99, "region": {"x": 0.86, "y": 0.22, "w": 0.07, "h": 0.03}},
                {"text": "AP40", "ocrConfidence": 0.87, "region": {"x": 0.613, "y": 0.292, "w": 0.045, "h": 0.036}},
            ]
        }

    res2 = read_cn_free_quest(frame((1280, 720)), TITLE, rec_dual_low_conflict)
    assert res2["ap"] is None
    assert res2["apConflict"] is True
    assert res2["apObserved"] == [0, 40]

    # Single unconfirmed AP40@0.87 with empty pill -> exposes apObserved=[40] so Rust merge cannot accept 0.
    def rec_single_low_40(_img, region):
        if region["w"] < 0.10:
            return {"fragments": []}
        return {
            "fragments": [
                {"text": "首次报酬", "ocrConfidence": 0.99, "region": {"x": 0.86, "y": 0.22, "w": 0.07, "h": 0.03}},
                {"text": "AP40", "ocrConfidence": 0.87, "region": {"x": 0.613, "y": 0.292, "w": 0.045, "h": 0.036}},
            ]
        }

    res3 = read_cn_free_quest(frame((1280, 720)), TITLE, rec_single_low_40)
    assert res3["ap"] is None
    assert res3["apObserved"] == [40]
