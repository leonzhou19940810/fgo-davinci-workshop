"""Fresh, immutable-in-time navigation observations and original ROI coordinates."""
import numpy as np
import pytest

from mash_cv import cv, runtime


def test_freeze_pins_one_frame_until_clear_and_never_reuses_stale_frames(monkeypatch):
    class Stream:
        live = True
        counter = 9

        def is_stream_live(self):
            return self.live

        def wait_for_new_snapshot(self, after, timeout):
            assert timeout == .45
            return np.full((4, 8, 3), self.counter), dict(frameId=self.counter, width=8, height=4)

        def wait_for_frame(self, timeout):
            return np.full((4, 8, 3), self.counter)

    stream = Stream()
    monkeypatch.setattr(cv, "stream", stream)
    monkeypatch.setattr(cv, "_frozen_snapshot", None)
    cmd = dict(waitSeconds=.45, afterFrameId=8, requireNewer=True)
    assert cv._freeze_stream_frame(cmd)["frameId"] == 9
    stream.counter = 10
    img, err = cv._load_frame({})
    assert err is None and img[0, 0, 0] == 9
    assert cv._load_frame({})[0] is img
    monkeypatch.setattr(cv, "_detect_screen", lambda image, _: {"pixel": int(image[0, 0, 0])})
    assert cv._handle_detect({})["pixel"] == 9
    cv._clear_frozen_frame()
    assert cv._load_frame({})[0][0, 0, 0] == 10
    assert not cv._freeze_stream_frame(dict(cmd, afterFrameId=10))["ok"]
    assert cv._frozen_snapshot is None
    stream.live = False
    assert not cv._freeze_stream_frame(cmd)["streamAlive"]


@pytest.mark.parametrize("width,height", [(1280, 720), (1600, 900), (1920, 1080), (2560, 1440), (3840, 2160), (1440, 2560)])
def test_uhd_ocr_limits_long_side_and_maps_rounded_roi_axes(monkeypatch, width, height):
    def recognize(image):
        h, w = image.shape[:2]
        assert max(h, w) == 1280
        return [([[0, 0], [w, 0], [w, h], [0, h]], "ⅠⅡⅢⅣⅤⅥⅦⅧ AP 0 风暴罐 3", .98)], None

    monkeypatch.setattr(runtime, "_get_ocr", lambda: recognize)
    region = dict(x=.18, y=.10, w=.64, h=.78)
    frame = np.zeros((height, width, 3), np.uint8)
    frame[height // 2, width // 2] = 255
    result = cv._ocr_region(frame, region, scale=2)
    assert result["fragments"][0]["region"] == pytest.approx(region, abs=.0008)
    assert "Ⅷ AP 0" in result["fullText"]


@pytest.mark.parametrize("width", [320, 640])
def test_small_cost_line_preserves_requested_2x_scale(monkeypatch, width):
    def recognize(image):
        assert image.shape[:2] == (80, 2 * width)
        return [], None

    monkeypatch.setattr(runtime, "_get_ocr", lambda: recognize)
    frame = np.zeros((40, width, 3), np.uint8)
    frame[20, 10] = 255
    cv._ocr_region(frame, dict(x=0, y=0, w=1, h=1), scale=2)
