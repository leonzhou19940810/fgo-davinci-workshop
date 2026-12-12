"""Tests for zero-base64 lossless stream capture, liveness checks, and frame IDs."""

import os
import threading

import cv2
import numpy as np

from mash_cv import cv
from mash_cv.stream import ScrcpyStream


def _live_stream_with_frame(frame: np.ndarray, *, handshake=(1920, 1080)) -> tuple[ScrcpyStream, threading.Event]:
    stream = ScrcpyStream(
        jar_path="/tmp/scrcpy-server.jar",
        adb_path="/opt/platform-tools/adb",
        serial="emulator-5554",
    )
    stream.width, stream.height = handshake
    release = threading.Event()
    decoder = threading.Thread(target=release.wait, daemon=True)
    decoder.start()
    stream._decode_thread = decoder
    stream._publish_frame(frame)
    return stream, release


def test_get_frame_output_path_uses_real_encoder_and_actual_snapshot_dimensions(
    monkeypatch, tmp_path
):
    frame = np.zeros((120, 200, 3), dtype=np.uint8)
    frame[10:40, 20:80] = (17, 134, 240)
    stream, release = _live_stream_with_frame(frame, handshake=(1920, 1080))
    try:
        monkeypatch.setattr(cv, "stream", stream)
        target = tmp_path / "cn_frame.png"
        # Pre-populate target to verify atomic overwrite on same path (incl. Windows semantics).
        target.write_bytes(b"stale-bytes")

        resp = cv._get_frame(
            {
                "format": "png",
                "waitSeconds": 0.5,
                "requireLive": True,
                "outputPath": str(target),
            }
        )
        assert resp["ok"] is True
        assert resp["written"] is True
        assert resp["streamAlive"] is True
        assert "pngB64" not in resp
        # Must report exact snapshot dimensions (200x120), NOT stale handshake (1920x1080).
        assert resp["width"] == 200
        assert resp["height"] == 120
        assert resp["frameId"] == 1
        assert target.is_file()
        assert list(tmp_path.glob(".*.tmp")) == []

        decoded = cv2.imread(str(target), cv2.IMREAD_COLOR)
        assert decoded is not None
        assert np.array_equal(decoded, frame)
    finally:
        release.set()


def test_get_frame_rejects_stale_cached_frame_after_decoder_dies(monkeypatch, tmp_path):
    frame = np.zeros((90, 160, 3), dtype=np.uint8)
    stream, release = _live_stream_with_frame(frame)
    release.set()
    stream._decode_thread.join(timeout=1.0)
    monkeypatch.setattr(cv, "stream", stream)

    target = tmp_path / "dead.png"
    resp = cv._get_frame(
        {
            "format": "png",
            "waitSeconds": 0.2,
            "requireLive": True,
            "outputPath": str(target),
        }
    )
    assert resp["ok"] is False
    assert resp["streamAlive"] is False
    assert not target.exists()


def test_get_frame_after_frame_id_requires_fresh_frame_and_distinguishes_static_screen(
    monkeypatch, tmp_path
):
    frame1 = np.zeros((90, 160, 3), dtype=np.uint8)
    frame2 = np.full((90, 160, 3), 210, dtype=np.uint8)
    stream, release = _live_stream_with_frame(frame1)
    try:
        monkeypatch.setattr(cv, "stream", stream)
        target = tmp_path / "fresh.png"

        first = cv._get_frame({"format": "png", "waitSeconds": 0.2, "outputPath": str(target)})
        assert first["ok"] is True
        first_id = first["frameId"]

        # Without any newer frame published, afterFrameId must NOT reuse the stale frame.
        static_resp = cv._get_frame(
            {
                "format": "png",
                "waitSeconds": 0.05,
                "afterFrameId": first_id,
                "outputPath": str(target),
            }
        )
        assert static_resp["ok"] is False
        assert static_resp["streamAlive"] is True

        # Once a newer frame arrives, afterFrameId succeeds with the new frame and ID.
        stream._publish_frame(frame2)
        second = cv._get_frame(
            {
                "format": "png",
                "waitSeconds": 0.2,
                "afterFrameId": first_id,
                "outputPath": str(target),
            }
        )
        assert second["ok"] is True
        assert second["frameId"] == first_id + 1
        assert np.array_equal(cv2.imread(str(target), cv2.IMREAD_COLOR), frame2)
    finally:
        release.set()


def test_get_frame_cleans_temp_file_when_replace_fails(monkeypatch, tmp_path):
    frame = np.zeros((64, 64, 3), dtype=np.uint8)
    stream, release = _live_stream_with_frame(frame)
    try:
        monkeypatch.setattr(cv, "stream", stream)

        def fail_replace(_src, _dst):
            raise OSError("simulated replace failure")

        monkeypatch.setattr(os, "replace", fail_replace)
        target = tmp_path / "fail.png"
        resp = cv._get_frame({"format": "png", "waitSeconds": 0.2, "outputPath": str(target)})
        assert resp["ok"] is False
        assert "failed to write frame" in resp["error"]
        assert list(tmp_path.glob(".*.tmp")) == []
    finally:
        release.set()


def test_get_frame_rejects_snapshot_if_decoder_exits_during_encode(monkeypatch, tmp_path):
    frame = np.zeros((90, 160, 3), dtype=np.uint8)
    stream, release = _live_stream_with_frame(frame)
    real_imencode = cv2.imencode

    def imencode_while_decoder_dies(ext, img, params=None):
        release.set()
        stream._decode_thread.join(timeout=1.0)
        return real_imencode(ext, img, params) if params is not None else real_imencode(ext, img)

    monkeypatch.setattr(cv, "stream", stream)
    monkeypatch.setattr(cv2, "imencode", imencode_while_decoder_dies)

    target = tmp_path / "mid_encode_die.png"
    resp = cv._get_frame(
        {
            "format": "png",
            "waitSeconds": 0.2,
            "requireLive": True,
            "outputPath": str(target),
        }
    )
    assert resp["ok"] is False
    assert resp["streamAlive"] is False
    assert not target.exists()


def test_load_frame_rejects_cached_frame_after_decoder_exits(monkeypatch):
    frame = np.zeros((90, 160, 3), dtype=np.uint8)
    stream, release = _live_stream_with_frame(frame)
    release.set()
    stream._decode_thread.join(timeout=1.0)
    monkeypatch.setattr(cv, "stream", stream)

    loaded, err = cv._load_frame({})
    assert loaded is None
    assert err is not None and "stream is dead" in err
