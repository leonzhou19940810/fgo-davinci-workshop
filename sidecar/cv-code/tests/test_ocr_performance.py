"""Compact ordinary OCR must not affect cost reads or reuse stale evidence."""
from types import SimpleNamespace
import threading

import numpy as np
import pytest

from mash_cv import cv, ocr_client, runtime
from mash_cv.ocr_client import OcrWorkerClient


def test_dialog_cache_is_one_live_frame_and_one_input_epoch(monkeypatch):
    pixels = np.zeros((80, 120, 3), np.uint8)
    pixels[25, 35] = 190
    head = {"frameId": 7}
    stream = SimpleNamespace(get_probe_snapshot=lambda *_: (pixels, head, True))
    monkeypatch.setattr(cv, "stream", stream)
    monkeypatch.setattr(cv, "_dialog_cache", None)
    monkeypatch.setattr(cv, "_frozen_snapshot", None)
    monkeypatch.setattr(cv, "_load_frame", lambda _: (pixels, None))
    reads = []

    class Engine:
        def detect(self, crop, *, det_limit):
            reads.append(det_limit["side"])
            return [], 0.1

        def __call__(self, crop, *, text_score=None):
            reads.append(text_score)
            return [], 0.2

    monkeypatch.setattr(runtime, "_get_ocr", Engine)
    cmd = dict(compactDialog=True, inputEpoch=0, region=dict(x=.12, y=.1, w=.76, h=.8))
    read = lambda **kw: cv._dispatch_command("ocr_region", {**cmd, **kw})
    assert not read().get("ocrCacheHit")
    assert read()["ocrCacheHit"]
    assert not read(inputEpoch=1).get("ocrCacheHit")
    head["frameId"] += 1
    assert not read(inputEpoch=1).get("ocrCacheHit")
    assert read(inputEpoch=1)["ocrCacheHit"]
    read(minScore=0.0)
    read(compactDialog=False)
    head.clear()
    read()
    read()
    read(imagePath="still.png")
    read(imagePath="still.png")
    assert reads == [832, 832, 832, 0, None, 832, 832, 832, 832]
    stream.get_probe_snapshot = lambda *_: (pixels, head, False)
    assert "error" in read()


@pytest.mark.parametrize("overlap", [True, False])
def test_staged_worker_warms_real_sessions_and_never_spends_a_foreground_read(monkeypatch, overlap):
    workers, calls = [], []
    ready = threading.Event()

    class Worker:
        def __init__(self, generation):
            self.generation = generation
            self.process = SimpleNamespace(pid=generation)
            self.closed = False
            if not overlap:
                assert all(w.closed for w in workers)
            workers.append(self)

        def request(self, header, parts, timeout, *, deadline):
            calls.append((self.generation, header["action"]))
            if header["action"] == "warmup":
                assert header["server"] == "CN" and not parts
                ready.set()
            return dict(ok=True, elapsed=.12, coldStart=self.generation == 1)

        def close(self, *, deadline=None):
            self.closed = True

    monkeypatch.setattr(ocr_client, "_WorkerProcess", Worker)
    monkeypatch.setattr(ocr_client, "can_stage_ocr_worker", lambda: overlap)
    monkeypatch.setattr(ocr_client, "OCR_WORKER_MAX_REQUESTS", 5)
    client = OcrWorkerClient("CN", idle_timeout_seconds=0)
    original = client._preheat
    done = threading.Event()

    def stage(token):
        original(token)
        done.set()

    monkeypatch.setattr(client, "_preheat", stage)
    pixels = np.zeros((48, 128, 3), np.uint8)
    for _ in range(4):
        client.detect(pixels)
    if overlap:
        assert done.wait(2)
    else:
        assert not ready.is_set()
    assert client.recycle_ocr_if_due()
    assert ready.is_set()
    assert workers[0].closed
    with ocr_client.ocr_command_budget():
        client.detect(pixels)
        assert ocr_client.command_samples() == [[120, 0]]
    assert calls[-2:] == [(2, "warmup"), (2, "detect")]
    assert not client.recycle_ocr_if_due()
    client.close()
    assert all(w.closed for w in workers)


def test_late_preheat_cannot_repopulate_released_client(monkeypatch):
    client = OcrWorkerClient("CN", idle_timeout_seconds=0)
    closed = []
    worker = SimpleNamespace(close=lambda: closed.append(True))
    client._preparing = 2

    def delayed(*_):
        client.close()
        return worker

    monkeypatch.setattr(client, "_warm_worker", delayed)
    client._preheat(2)
    assert closed == [True] and client._standby is None and client._worker is None


def test_real_compact_and_full_reads_keep_dialog_identity_and_limits(monkeypatch):
    from pathlib import Path
    from mash_cv.ocr_worker import RapidOcrEngine
    from mash_cv.host.io import read_image
    engine = RapidOcrEngine("CN")
    detector = engine._engine._load_det_model()
    normal = detector.limit_type, detector.limit_side_len
    area = dict(x=.12, y=.10, w=.76, h=.80)
    seen = []
    real = detector.session

    def capture(tensor):
        seen.append(max(tensor.shape[-2:]))
        return real(tensor)

    class Reader:
        def detect(self, crop, *, det_limit):
            return engine.detect(crop, det_limit=det_limit), 0

        def __call__(self, crop, *, text_score):
            return engine.detect(crop, text_score=text_score), 0

    monkeypatch.setattr(detector, "session", capture)
    monkeypatch.setattr(runtime, "_get_ocr", Reader)
    data = Path(__file__).with_name("test_data")
    for kind in ("gold", "silver", "bronze", "copper", "saint_quartz", "enabled_row"):
        name = kind if kind == "enabled_row" else kind + "_dialog"
        frame = read_image(str(data / "screenshots" / f"ap_recovery_cn_{name}.png"))
        compact = cv._ocr_region(frame, area, det_limit={"type": "max", "side": 832})
        assert seen[-1] <= 832
        assert "行动力" in compact["fullText"]
        assert (detector.limit_type, detector.limit_side_len) == normal
        if kind in ("silver", "saint_quartz"):
            result = cv._ocr_region(frame, area, min_score=0.0)
            assert seen[-1] > 832
            assert "决定" in result["fullText"].replace("決", "决")
    frame = read_image(str(data / "real_feedback/images/cn_revive_retreat_confirm_dialog_real.jpg"))
    text = cv._ocr_region(frame, area, det_limit={"type": "max", "side": 832})["fullText"]
    assert "圣晶石" in text and "续关" in text and "令咒" in text

def test_hud_detector_limit_requires_explicit_narrow_non_safety_read(monkeypatch):
    opts = []
    image = np.zeros((128, 256, 3), np.uint8)
    monkeypatch.setattr(cv, "_load_frame", lambda _: (image, None))

    def read(img, region, **kw):
        opts.append(kw)
        return {"fragments": [], "fullText": ""}

    monkeypatch.setattr(runtime, "_ocr_region", read)
    region = dict(x=0, y=0, w=0.8, h=0.16)
    hud = dict(type="max", side=1088)
    request = {"region": region, "detLimit": hud, "imagePath": "hud.png"}
    cv._handle_ocr_region(request)
    assert opts.pop().get("det_limit") == hud
    for override in ({"minScore": 0}, {"minScore": 0.5}, {"region": dict(region, h=0.21)},
                     {"detLimit": {"type": "max", "side": 832}}, {"chapterMap": True},
                     {"targetTitle": "quest"}, {"detLimit": None}):
        cv._handle_ocr_region({**request, **override})
        assert opts.pop().get("det_limit") is None
