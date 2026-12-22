from pathlib import Path

import cv2
import numpy as np
import pytest

from mash_cv.host.io import read_image
from mash_cv.teapot import read_teapot

DATA = Path(__file__).parent / "test_data"


@pytest.mark.parametrize("state", ["on", "off"])
@pytest.mark.parametrize("width", [1920, 1280, 2560])
def test_teapot_reads_button_from_real_cn_control_crops(state, width):
    crop = read_image(str(DATA / f"teapot/{state}.png"))
    frame = np.zeros((1080, 1920, 3), np.uint8)
    frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop
    result = read_teapot(cv2.resize(frame, (width, width * 9 // 16)))
    assert result["state"] == state
    assert result["point"]["x"] == pytest.approx(0.69, abs=0.008)
    assert result["point"]["y"] == pytest.approx(0.94, abs=0.012)


def test_teapot_absent_and_unreadable_are_distinct():
    frame = read_image(str(DATA / "screenshots/team_confirm.png"))
    assert read_teapot(frame)["state"] == "off"  # JP OFF, empty inventory
    unavailable = read_image(str(DATA / "screenshots/team_confirm_cn_olga.png"))
    assert read_teapot(unavailable)["state"] == "absent"
    crop = read_image(str(DATA / "teapot/on.png"))
    frame = np.zeros((1080, 1920, 3), np.uint8)
    frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop
    frame[982:1055, 1290:1360] = 90
    assert read_teapot(frame)["state"] == "unknown"


def test_repeat_keeps_visible_teapot_when_switch_is_unreadable():
    from mash_cv.teapot import read_quest_items

    frame = np.zeros((1080, 1920, 3), np.uint8)
    crop = read_image(str(DATA / "teapot/off.png"))
    frame[620:620+crop.shape[0], 780:780+crop.shape[1]] = crop
    before = read_quest_items(frame, True)
    assert before["teapotIconVisible"] and not before["stormPodIconVisible"]
    point = before["teapot"]["point"]
    x, y = round(point["x"] * 1920), round(point["y"] * 1080)
    frame[y-30:y+30, x-30:x+30] = 90
    after = read_quest_items(frame, True)
    assert after["teapot"] == {"state": "unknown", "iconVisible": True}
    assert after["teapotIconVisible"] and not after["stormPodIconVisible"]


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_distinguishes_storm_pod_and_teapot_on_actual_cn_screens(width):
    from mash_cv.teapot import read_quest_items

    def resize(image):
        return cv2.resize(image, (width, width * 9 // 16))

    frame = np.zeros((1080, 1920, 3), np.uint8)
    crop = read_image(str(DATA / "teapot/repeat-controls.png"))
    frame[590:800, 590:1300] = crop
    controls = read_quest_items(resize(frame), True)
    assert controls["stormPod"]["state"] == controls["teapot"]["state"] == "off"
    assert controls["stormPod"]["point"]["x"] < controls["teapot"]["point"]["x"]
    single = read_image(str(DATA / "screenshots/team_confirm_cn_olga.png"))
    controls = read_quest_items(resize(single), False)
    assert controls["stormPod"]["state"] == "on"
    assert controls["teapot"]["state"] == "absent"


@pytest.mark.parametrize("width", [1280, 1920, 2560])
@pytest.mark.parametrize("state", ["on", "off"])
def test_teapot_only_and_empty_bar_have_no_storm_pod(width, state):
    from mash_cv.teapot import read_quest_items

    frame = np.zeros((1080, 1920, 3), np.uint8)
    assert read_quest_items(frame, False)["stormPod"]["state"] == "absent"
    crop = read_image(str(DATA / f"teapot/{state}.png"))
    frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop
    result = read_quest_items(cv2.resize(frame, (width, width * 9 // 16)), False)
    assert result["teapot"]["state"] == state
    assert result["stormPod"]["state"] == "absent"


@pytest.mark.parametrize("anchor", ["teapot", "storm-pod"])
@pytest.mark.parametrize("extra_peak", [False, True])
def test_only_weak_peaks_on_confirmed_item_are_excluded(monkeypatch, anchor, extra_peak):
    from mash_cv import teapot

    if anchor == "teapot":
        crop = read_image(str(DATA / "teapot/on.png"))
        frame = np.zeros((1080, 1920, 3), np.uint8)
        frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop
        other, confirmed, weak = "storm-pod", "teapot", "stormPod"
    else:
        frame = cv2.resize(read_image(str(DATA / "screenshots/team_confirm_cn_olga.png")), (1920, 1080))
        other, confirmed, weak = "teapot", "stormPod", "teapot"

    real_match = cv2.matchTemplate

    def match(roi, template, method):
        peaks = real_match(roi, template, method)
        if np.array_equal(template, teapot._template(other)):
            # Same artwork, its switch rim, and optionally a distinct slot.
            peaks[55, 316] = .78
            peaks[90, 474] = .74
            if anchor == "teapot":
                # Both rims of the help button, relative to the icon at (311, 56).
                peaks[56+15, 311-108] = .7081
                peaks[56+51, 311-138] = .7021
                peaks[56+56, 311-140] = .63
            if extra_peak:
                peaks[55, 60] = .70
        return peaks

    monkeypatch.setattr(cv2, "matchTemplate", match)
    result = teapot.read_quest_items(frame, False)
    assert result[confirmed]["state"] == "on"
    assert result[weak]["state"] == ("unknown" if extra_peak else "absent")


def test_dimmed_confirmed_slot_masks_caption_but_keeps_independent_icon():
    from mash_cv.teapot import _exclude_occupied_slot, _template

    frame = np.zeros((1080, 1920, 3), np.uint8)
    point = dict(x=.6906, y=.9417)
    origin = (826, 918)
    scores = np.zeros((120, 700), np.float32)
    scores[60, [70, 310, 425, 522]] = .75
    _exclude_occupied_slot(scores, frame, (point, "teapot", (189, 43)),
                           1., origin, _template("storm-pod").shape[::-1])
    assert scores[60, 70] == .75
    assert all(scores[60, x] < 0 for x in [310, 425, 522])


@pytest.mark.parametrize("size", [(1280, 720), (1768, 995), (1920, 1080), (2560, 1440)])
@pytest.mark.parametrize("repeat", [False, True])
def test_weak_help_button_match_is_excluded_only_on_team_confirm(size, repeat):
    from mash_cv.teapot import read_quest_items

    frame = np.zeros((1080, 1920, 3), np.uint8)
    crop = read_image(str(DATA / "teapot/off.png"))
    top = 620 if repeat else 965
    frame[top:top+crop.shape[0], 1120:1120+crop.shape[1]] = crop
    # The crop's teapot starts at (1135, top+5). The lower-right rim of
    # this synthetic help button gives a weak pod peak at about (-108, +15).
    x, y = 1036, top + 25
    cv2.circle(frame, (x, y), 30, (220,)*3, -1, cv2.LINE_AA)
    cv2.circle(frame, (x, y), 30, (140,)*3, 2, cv2.LINE_AA)
    cv2.putText(frame, "?", (x-11, y+12), cv2.FONT_HERSHEY_SIMPLEX, 1, (35,)*3, 3, cv2.LINE_AA)
    result = read_quest_items(cv2.resize(frame, size), repeat)
    assert result["teapot"]["state"] == "off"
    assert result["stormPod"]["state"] == ("unknown" if repeat else "absent")
    assert not result["stormPodIconVisible"]

    # Without a confirmed switch the very same peak must remain ambiguous.
    frame[:, 1120:] = 0
    assert read_quest_items(cv2.resize(frame, size), repeat)["stormPod"]["state"] == "unknown"


@pytest.mark.parametrize("dx,obscured", [(-108, False), (-180, True)])
def test_team_confirm_keeps_strong_pod_over_help_and_weak_pod_outside_it(dx, obscured):
    from mash_cv.teapot import _template, read_quest_items

    frame = np.zeros((1080, 1920, 3), np.uint8)
    crop = read_image(str(DATA / "teapot/off.png"))
    frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop
    pod = _template("storm-pod")
    x, y = 1135 + dx, 970 + 15
    frame[y:y+pod.shape[0], x:x+pod.shape[1]] = pod[:, :, None] * .55
    if obscured:
        frame[y:y+12, x:x+pod.shape[1]] = 50
    result = read_quest_items(frame, False)
    assert result["teapot"]["state"] == "off"
    assert result["stormPod"]["state"] == "unknown"
    assert result["stormPodIconVisible"] == (not obscured)


def test_dimmed_teapot_and_a_pod_with_obscured_switch():
    from mash_cv.teapot import read_quest_items

    frame = np.zeros((1080, 1920, 3), np.uint8)
    crop = read_image(str(DATA / "teapot/off.png"))
    frame[965:965+crop.shape[0], 1120:1120+crop.shape[1]] = crop * .55
    result = read_quest_items(frame, False)
    assert result["teapot"]["state"] == "off"
    assert result["stormPod"]["state"] == "absent"
    assert not result["stormPodIconVisible"]

    frame = cv2.resize(read_image(str(DATA / "screenshots/team_confirm_cn_olga.png")), (1920, 1080))
    point = read_quest_items(frame, False)["stormPod"]["point"]
    x, y = round(point["x"]*1920), round(point["y"]*1080)
    frame[y-30:y+30, x-30:x+30] = 90
    result = read_quest_items(frame, False)
    assert result["stormPod"]["state"] == "unknown"
    assert result["stormPodIconVisible"]
