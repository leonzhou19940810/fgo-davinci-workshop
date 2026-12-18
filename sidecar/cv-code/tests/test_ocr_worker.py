import io
import os
import queue
from pathlib import Path
from types import SimpleNamespace

import numpy as np
import pytest

from mash_cv import cv
from mash_cv import ocr_client as ocr_client_module
from mash_cv.ocr_client import OcrWorkerClient, _prepare_images
from mash_cv.ocr_protocol import read_message, write_message
from mash_cv.ocr_worker import _decode_images, serve


class _FakeEngine:
    def __init__(self, server: str) -> None:
        self.server = server

    def detect(self, image: np.ndarray) -> list[list]:
        return [[[[0, 0], [2, 0], [2, 1], [0, 1]], self.server, float(image.mean())]]

    def recognize_batch(self, images: list[np.ndarray]) -> list[list]:
        return [[f"{self.server}:{image.shape[1]}", 0.9] for image in images]


def _request_bytes(requests: list[tuple[dict, list[np.ndarray]]]) -> io.BytesIO:
    stream = io.BytesIO()
    for header, images in requests:
        prepared = _prepare_images(images)
        write_message(
            stream,
            {**header, "images": prepared.descriptors},
            prepared.payload_parts,
        )
    stream.seek(0)
    return stream


def test_binary_protocol_round_trips_multiple_images() -> None:
    images = [
        np.arange(18, dtype=np.uint8).reshape(2, 3, 3),
        np.full((4, 5), 7, dtype=np.uint8),
    ]
    prepared = _prepare_images(images)
    wire = io.BytesIO()
    write_message(wire, {"images": prepared.descriptors}, prepared.payload_parts)
    wire.seek(0)

    header, payload = read_message(wire)
    decoded = _decode_images(header, payload)

    assert len(decoded) == 2
    assert np.array_equal(decoded[0], images[0])
    assert np.array_equal(decoded[1], images[1])


def test_worker_serves_detect_recognize_and_quit() -> None:
    reader = _request_bytes(
        [
            (
                {"id": 1, "action": "detect", "server": "JP"},
                [np.full((2, 3, 3), 4, dtype=np.uint8)],
            ),
            (
                {"id": 2, "action": "recognize_batch", "server": "JP"},
                [
                    np.zeros((2, 5, 3), dtype=np.uint8),
                    np.zeros((2, 7, 3), dtype=np.uint8),
                ],
            ),
            ({"id": 3, "action": "quit"}, []),
        ]
    )
    writer = io.BytesIO()

    serve(reader, writer, engine_factory=_FakeEngine)
    writer.seek(0)

    detect, payload = read_message(writer)
    assert payload == b""
    assert detect["id"] == 1
    assert detect["ok"] is True
    assert detect["result"][0][1] == "JP"

    recognize, payload = read_message(writer)
    assert payload == b""
    assert recognize["result"] == [["JP:5", 0.9], ["JP:7", 0.9]]

    quit_response, payload = read_message(writer)
    assert payload == b""
    assert quit_response == {"id": 3, "ok": True}


def test_worker_rebuilds_engine_when_server_changes() -> None:
    created: list[str] = []

    def factory(server: str) -> _FakeEngine:
        created.append(server)
        return _FakeEngine(server)

    reader = _request_bytes(
        [
            ({"id": 1, "action": "recognize_batch", "server": "JP"}, [np.zeros((1, 2), dtype=np.uint8)]),
            ({"id": 2, "action": "recognize_batch", "server": "CN"}, [np.zeros((1, 2), dtype=np.uint8)]),
            ({"id": 3, "action": "quit"}, []),
        ]
    )
    writer = io.BytesIO()

    serve(reader, writer, engine_factory=factory)

    assert created == ["JP", "CN"]


def test_full_list_ocr_reuses_current_support_search_worker() -> None:
    class Ocr:
        calls = 0

        def __call__(self, _image):
            self.calls += 1
            return [], 0.0

    ocr = Ocr()

    assert cv._support_full_list_ocr(ocr, np.zeros((2, 2, 3), dtype=np.uint8)) == (
        [],
        0.0,
    )
    assert ocr.calls == 1


def test_client_reuses_worker_until_explicit_release(monkeypatch) -> None:
    workers = []

    class Worker:
        def __init__(self, generation: int) -> None:
            self.generation = generation
            self.process = SimpleNamespace(pid=9000 + generation)
            self.closed = False
            workers.append(self)

        def request(self, header, _payload_parts, _timeout):
            return {"id": header["id"], "ok": True, "result": [], "elapsed": 0.0}

        def close(self):
            self.closed = True

    monkeypatch.setattr(ocr_client_module, "_WorkerProcess", Worker)
    client = OcrWorkerClient("JP")

    client(np.zeros((2, 2, 3), dtype=np.uint8))
    client.text_recognizer([np.zeros((1, 3, 3), dtype=np.uint8)])

    assert len(workers) == 1
    assert workers[0].closed is False
    client.close("support-search-complete")
    assert workers[0].closed is True


def test_client_retries_once_with_a_fresh_worker(monkeypatch) -> None:
    workers = []
    request_timeouts = []

    class Worker:
        def __init__(self, generation: int) -> None:
            self.generation = generation
            self.process = SimpleNamespace(pid=1000 + generation)
            self.closed = False
            workers.append(self)

        def request(self, header, _payload_parts, timeout):
            action = header["action"]
            if action in ("ping", "quit"):
                return {"id": header["id"], "ok": True}
            request_timeouts.append(timeout)
            if self.generation == 1:
                raise RuntimeError("simulated worker crash")
            return {"id": header["id"], "ok": True, "result": [], "elapsed": 0.0}

        def close(self):
            self.closed = True

    monkeypatch.setattr(ocr_client_module, "_WorkerProcess", Worker)
    client = OcrWorkerClient("JP")

    result, _elapsed = client(np.zeros((2, 2, 3), dtype=np.uint8))

    assert result == []
    assert len(workers) == 2
    assert request_timeouts == [ocr_client_module.OCR_WORKER_REQUEST_TIMEOUT_SECONDS] * 2
    assert workers[0].closed is True
    client.close()


def test_worker_timeout_names_the_wait_instead_of_a_blank_error(monkeypatch) -> None:
    """A slow worker used to surface as "OCR worker failed after retry: " with nothing after it."""
    worker = object.__new__(ocr_client_module._WorkerProcess)
    worker.process = SimpleNamespace(poll=lambda: None, stdin=object())
    worker.responses = queue.Queue()
    monkeypatch.setattr(ocr_client_module, "write_message", lambda *_args: None)
    with pytest.raises(TimeoutError, match="did not answer within 0.01s"):
        worker.request({"id": 1, "action": "detect"}, [], 0.01)

    class Slow:
        def __init__(self, generation: int) -> None:
            self.generation = generation
            self.process = SimpleNamespace(pid=2000 + generation)

        def request(self, header, _payload_parts, timeout):
            if header["action"] in ("ping", "quit"):
                return {"id": header["id"], "ok": True}
            raise TimeoutError(f"OCR worker did not answer within {timeout:g}s")

        def close(self):
            pass

    monkeypatch.setattr(ocr_client_module, "_WorkerProcess", Slow)
    client = OcrWorkerClient("CN")
    timeout = ocr_client_module.OCR_WORKER_REQUEST_TIMEOUT_SECONDS
    with pytest.raises(
        RuntimeError,
        match=f"failed after retry: OCR worker did not answer within {timeout:g}s",
    ):
        client(np.zeros((2, 2, 3), dtype=np.uint8))
    client.close()


def test_client_retries_once_when_worker_spawn_ping_times_out(monkeypatch) -> None:
    attempts = []

    class FlakySpawnWorker:
        def __init__(self, generation: int) -> None:
            self.generation = generation
            self.process = SimpleNamespace(pid=3000 + generation)
            self.closed = False
            attempts.append(generation)

        def request(self, header, _payload_parts, timeout):
            if header["action"] == "ping" and self.generation == 1:
                raise TimeoutError(f"OCR worker did not answer within {timeout:g}s")
            return {"id": header["id"], "ok": True, "result": [], "elapsed": 0.0}

        def close(self):
            self.closed = True

    monkeypatch.setattr(ocr_client_module, "_WorkerProcess", FlakySpawnWorker)
    client = OcrWorkerClient("CN")
    result, _elapsed = client(np.zeros((2, 2, 3), dtype=np.uint8))
    assert result == []
    assert attempts == [1, 2]
    client.close()


def test_small_crop_detects_do_not_thrash_worker_while_full_frames_still_recycle(monkeypatch) -> None:
    workers = []

    class Worker:
        def __init__(self, generation: int) -> None:
            self.generation = generation
            self.process = SimpleNamespace(pid=4000 + generation)
            self.closed = False
            workers.append(self)

        def request(self, header, _payload_parts, _timeout):
            return {"id": header["id"], "ok": True, "result": [], "elapsed": 0.0}

        def close(self):
            self.closed = True

    monkeypatch.setattr(ocr_client_module, "_WorkerProcess", Worker)
    client = OcrWorkerClient("CN")
    small_crop = np.zeros((120, 240, 3), dtype=np.uint8)
    for _ in range(40):
        client.detect(small_crop)
    assert len(workers) == 1, "40 small OCR region crops should not kill and respawn the worker"

    full_frame = np.zeros((1080, 1920, 3), dtype=np.uint8)
    for _ in range(ocr_client_module.OCR_WORKER_MAX_DETECT_REQUESTS):
        client.detect(full_frame)
    assert workers[0].closed is True, "full-frame detects must still honor recycle cap"
    client.close()


def test_two_slow_attempts_share_total_budget_inside_rust_timeout(monkeypatch) -> None:
    now = [100.0]
    seen_timeouts: list[tuple[int, str, float]] = []

    monkeypatch.setattr(ocr_client_module.time, "monotonic", lambda: now[0])

    class SlowBudgetWorker:
        def __init__(self, generation: int) -> None:
            self.generation = generation
            self.process = SimpleNamespace(pid=5000 + generation)

        def request(self, header, _payload_parts, timeout):
            action = header["action"]
            seen_timeouts.append((self.generation, action, timeout))
            if action == "ping":
                cost = 9.0 if self.generation == 1 else 6.0
                if cost > timeout:
                    now[0] += timeout
                    raise TimeoutError(f"OCR worker did not answer within {timeout:g}s")
                now[0] += cost
                return {"id": header["id"], "ok": True}
            if self.generation == 1:
                now[0] += timeout
                raise TimeoutError(f"OCR worker did not answer within {timeout:g}s")
            # Second attempt must strictly fit inside the remaining shared budget.
            cost = 12.0
            if cost > timeout:
                now[0] += timeout
                raise TimeoutError(f"OCR worker did not answer within {timeout:g}s")
            now[0] += cost
            return {"id": header["id"], "ok": True, "result": [], "elapsed": cost}

        def close(self):
            pass

    monkeypatch.setattr(ocr_client_module, "_WorkerProcess", SlowBudgetWorker)
    client = OcrWorkerClient("CN")
    result, _ = client(np.zeros((2, 2, 3), dtype=np.uint8))
    assert result == []
    assert now[0] - 100.0 <= ocr_client_module.OCR_WORKER_TOTAL_BUDGET_SECONDS
    assert seen_timeouts[0][1] == "ping" and seen_timeouts[0][2] == 10.0
    assert seen_timeouts[1][1] == "detect" and seen_timeouts[1][2] == 22.0
    assert seen_timeouts[2][1] == "ping" and seen_timeouts[2][2] == pytest.approx(19.0 * 0.35)
    assert seen_timeouts[3][1] == "detect" and seen_timeouts[3][2] == pytest.approx(13.0)
    client.close()


def test_command_budget_bounds_cumulative_multi_row_ocr_calls(monkeypatch) -> None:
    now = [300.0]
    monkeypatch.setattr(ocr_client_module.time, "monotonic", lambda: now[0])

    # Exercise 6 sequential row OCR calls (like restricted-list.jpg) each taking 12s
    # under one shared 50s command budget: cumulative elapsed stays strictly <= 50s (<60s Rust cap).
    class SixRowSlowWorker:
        def __init__(self, generation: int) -> None:
            self.generation = generation
            self.process = SimpleNamespace(pid=7000 + generation)

        def request(self, header, _payload_parts, timeout):
            cost = 1.0 if header["action"] == "ping" else 12.0
            if cost > timeout:
                now[0] += timeout
                raise TimeoutError(f"OCR worker did not answer within {timeout:g}s")
            now[0] += cost
            return {"id": header["id"], "ok": True, "result": [], "elapsed": cost}

        def close(self):
            pass

    monkeypatch.setattr(ocr_client_module, "_WorkerProcess", SixRowSlowWorker)
    client = OcrWorkerClient("CN")
    with pytest.raises(RuntimeError, match=r"OCR worker failed after retry: .*50s total budget .*50.000s elapsed"):
        with ocr_client_module.ocr_command_budget():
            for _ in range(6):
                client(np.zeros((2, 2, 3), dtype=np.uint8))
    assert now[0] - 300.0 <= ocr_client_module.OCR_WORKER_TOTAL_BUDGET_SECONDS + 0.01
    client.close()


def test_cv_image_path_cache_returns_copy_and_invalidates_on_overwrite_or_delete(tmp_path) -> None:
    import cv2

    img_path = tmp_path / "frame.png"
    first = np.full((16, 16, 3), 42, dtype=np.uint8)
    cv2.imwrite(str(img_path), first)

    a = cv._read_cached_image(str(img_path))
    assert a is not None and int(a[0, 0, 0]) == 42
    a[:] = 0  # mutating caller buffer must never corrupt cached frame
    b = cv._read_cached_image(str(img_path))
    assert b is not None and int(b[0, 0, 0]) == 42

    # Overwriting with different size/mtime invalidates cache immediately.
    second = np.full((24, 24, 3), 180, dtype=np.uint8)
    cv2.imwrite(str(img_path), second)
    c = cv._read_cached_image(str(img_path))
    assert c is not None and c.shape[:2] == (24, 24) and int(c[0, 0, 0]) == 180

    # Deleting the file clears cache and returns None cleanly.
    img_path.unlink()
    assert cv._read_cached_image(str(img_path)) is None


def test_client_recycles_immediately_after_large_detector_request(monkeypatch) -> None:
    workers = []

    class Worker:
        def __init__(self, generation: int) -> None:
            self.generation = generation
            self.process = SimpleNamespace(pid=2000 + generation)
            self.closed = False
            workers.append(self)

        def request(self, header, _payload_parts, _timeout):
            return {"id": header["id"], "ok": True, "result": [], "elapsed": 0.0}

        def close(self):
            self.closed = True

    monkeypatch.setattr(ocr_client_module, "_WorkerProcess", Worker)
    client = OcrWorkerClient("JP")

    client.detect(np.zeros((2, 2, 3), dtype=np.uint8), recycle_after=True)

    assert workers[0].closed is True
    assert client._worker is None


def test_development_models_live_in_sibling_runtime_directory(tmp_path, monkeypatch):
    from mash_cv import ocr_worker

    package = tmp_path / "cv-code" / "mash_cv"
    package.mkdir(parents=True)
    models = tmp_path / "cv-runtime" / "models"
    models.mkdir(parents=True)
    monkeypatch.setattr(ocr_worker, "__file__", str(package / "ocr_worker.py"))
    monkeypatch.delenv("MASH_CV_MODELS_DIR", raising=False)
    assert Path(ocr_worker._models_dir()).resolve() == models

    installed_models = tmp_path / "installed-models"
    installed_models.mkdir()
    monkeypatch.setenv("MASH_CV_MODELS_DIR", str(installed_models))
    assert ocr_worker._models_dir() == str(installed_models)


def test_v6_adapter_uses_shared_local_models_and_preserves_wire_results(monkeypatch):
    import rapidocr
    from mash_cv.ocr_worker import RapidOcrEngine

    calls = []
    result = SimpleNamespace(
        boxes=np.array([[[0, 0], [2, 0], [2, 1], [0, 1]]]),
        txts=("文字",), scores=[np.float32(0.9)],
    )

    class Engine:
        def __init__(self, params):
            calls.append(params)

        def _load_rec_model(self):
            def recognize(request):
                assert len(request.img) == 2
                return SimpleNamespace(txts=("中文", "日本語"), scores=[0.8, 0.9])
            return recognize

        def __call__(self, image):
            return result

    monkeypatch.setattr(rapidocr, "RapidOCR", Engine)
    cn, jp = RapidOcrEngine("CN"), RapidOcrEngine("JP")
    assert calls[0] == calls[1]
    assert Path(calls[0]["Rec.model_path"]).name == "PP-OCRv6_rec_small.onnx"
    from mash_cv.ocr_worker import OCR_INTRA_OP_THREADS
    assert OCR_INTRA_OP_THREADS == min(2, os.cpu_count() or 1)
    assert calls[0]["EngineConfig.onnxruntime.intra_op_num_threads"] == OCR_INTRA_OP_THREADS
    assert calls[0]["EngineConfig.onnxruntime.inter_op_num_threads"] == 1
    images = [np.zeros((8, 16, 3), dtype=np.uint8)] * 2
    assert cn.recognize_batch(images) == [["中文", 0.8], ["日本語", 0.9]]
    assert jp.recognize_batch([]) == []
    assert cn.detect(images[0])[0][1] == "文字"
    # numpy scalar scores/boxes must be JSON serializable through worker IPC.
    import json
    json.dumps(cn.detect(images[0]))
    result.boxes = None
    result.txts = None
    assert cn.detect(images[0]) == []


def test_v6_missing_models_fail_without_downloading_or_silent_fallback(tmp_path, monkeypatch):
    import pytest
    import rapidocr
    from mash_cv import ocr_worker

    monkeypatch.setattr(ocr_worker, "_models_dir", lambda: str(tmp_path))
    def unexpected(*args, **kwargs):
        raise AssertionError("must validate local models before constructing RapidOCR")
    monkeypatch.setattr(rapidocr, "RapidOCR", unexpected)
    with pytest.raises(FileNotFoundError, match="matching CV runtime"):
        ocr_worker.RapidOcrEngine("CN")


def test_v6_real_worker_recognizes_cn_jp_batches_and_detects_without_network(monkeypatch):
    import cv2
    import requests

    def unexpected(*args, **kwargs):
        raise AssertionError("bundled OCR must work offline")
    monkeypatch.setattr(requests.sessions.Session, "request", unexpected)
    # Existing real screenshots, manually checked names. Use both languages
    # in the same batch to pin multilingual weights and output ordering.
    fixtures = Path(__file__).parent / "test_data"
    cases = [
        (fixtures / "support/debug_1_skill_5_10_4.png", (542, 436, 963, 482), "伊斯坎达尔"),
        (fixtures / "screenshots/support_score_grand_jp_14_16_62_16.png",
         (949, 560, 1628, 625), "ジャンヌ・ダルク〔オルタ〕"),
    ]
    images = []
    for path, (x0, y0, x1, y1), _text in cases:
        frame = cv2.imread(str(path))
        images.append(frame[y0:y1, x0:x1])
    writer = io.BytesIO()
    serve(_request_bytes([
        ({"id": 1, "action": "recognize_batch", "server": "CN"}, images),
        ({"id": 2, "action": "recognize_batch", "server": "JP"}, images),
        ({"id": 3, "action": "detect", "server": "JP"}, [images[1]]),
        ({"id": 4, "action": "quit"}, []),
    ]), writer)
    writer.seek(0)
    for request_id in (1, 2):
        response, _ = read_message(writer)
        assert response["ok"], response
        assert response["id"] == request_id
        assert [r[0] for r in response["result"]] == [case[2] for case in cases]
    response, _ = read_message(writer)
    assert response["ok"], response
    assert response["result"]
    assert "ジャンヌ" in "".join(row[1] for row in response["result"])


def test_ocr_worker_client_reaps_idle_worker_and_respawns_on_next_request(monkeypatch):
    import threading
    from types import SimpleNamespace
    from mash_cv import ocr_client

    closed_generations = []
    closed_event = threading.Event()

    class FakeWorker:
        def __init__(self, generation):
            self.generation = generation
            self.process = SimpleNamespace(pid=1000 + generation)

        def request(self, header, payload_parts, timeout):
            action = header["action"]
            if action == "ping":
                return {"id": header["id"], "ok": True}
            return {"id": header["id"], "ok": True, "result": [["ok", 0.99]], "elapsed": 0.01}

        def close(self):
            closed_generations.append(self.generation)
            closed_event.set()

    monkeypatch.setattr(ocr_client, "_WorkerProcess", FakeWorker)
    client = ocr_client.OcrWorkerClient("CN", idle_timeout_seconds=0.05)
    img = np.zeros((8, 16, 3), dtype=np.uint8)
    result, _ = client.text_recognizer([img])
    assert result == [("ok", 0.99)]
    assert client._worker is not None

    # Wait deterministically for the idle timer callback to complete close().
    assert closed_event.wait(timeout=1.0), "idle worker was not reaped in time"
    assert client._worker is None
    assert closed_generations == [1]

    # Subsequent request cleanly spawns generation 2.
    result2, _ = client.text_recognizer([img])
    assert result2 == [("ok", 0.99)]
    assert client._worker is not None and client._worker.generation == 2
    client.close("test-end")


def test_ocr_worker_stale_idle_callback_cannot_close_recently_used_worker(monkeypatch):
    from types import SimpleNamespace
    from mash_cv import ocr_client

    closed_generations = []

    class FakeWorker:
        def __init__(self, generation):
            self.generation = generation
            self.process = SimpleNamespace(pid=2000 + generation)

        def request(self, header, payload_parts, timeout):
            if header["action"] == "ping":
                return {"id": header["id"], "ok": True}
            return {"id": header["id"], "ok": True, "result": [["ok", 0.99]], "elapsed": 0.01}

        def close(self):
            closed_generations.append(self.generation)

    monkeypatch.setattr(ocr_client, "_WorkerProcess", FakeWorker)
    client = ocr_client.OcrWorkerClient("CN", idle_timeout_seconds=60.0)
    img = np.zeros((8, 16, 3), dtype=np.uint8)

    client.text_recognizer([img])
    stale_token = client._idle_token
    # A second request reuses the SAME worker generation but advances _idle_token.
    client.text_recognizer([img])
    assert client._worker is not None and client._worker.generation == 1
    assert client._idle_token != stale_token

    # Simulate an already-started old timer callback acquiring the lock after request #2.
    client._reap_if_idle(stale_token)
    assert client._worker is not None, "stale idle timer must not reap a freshly used worker"
    assert closed_generations == []
    client.close("test-end")


def test_bounded_lru_cache_evicts_oldest_and_refreshes_on_get():
    from mash_cv.cache_utils import BoundedLruCache
    from mash_cv.servant_faces import _face_cache
    from mash_cv.support_ce import _ce_template_cache

    assert isinstance(_face_cache, BoundedLruCache)
    assert isinstance(_ce_template_cache, BoundedLruCache)
    assert _face_cache.maxsize == 128
    assert _ce_template_cache.maxsize == 128

    cache: BoundedLruCache[str, int] = BoundedLruCache(maxsize=2)
    cache["a"] = 1
    cache["b"] = 2
    assert cache.get("a") == 1  # refreshes "a", so "b" is now LRU
    cache["c"] = 3
    assert list(cache.keys()) == ["a", "c"]
    assert "b" not in cache


def test_worker_text_score_override_preserves_low_conf_danger_fragments_without_leaking(
    monkeypatch,
) -> None:
    """B1-2 cross-layer regression: RapidOCR's default 0.50 text_score must be
    overridable down to 0.30 for safety scans, and the very next default call
    must restore 0.50 so low-confidence noise never leaks to unrelated callers.
    """
    from mash_cv.ocr_worker import RapidOcrEngine

    raw_items = [
        ([[0, 0], [10, 0], [10, 10], [0, 10]], "购买", 0.30),
        ([[12, 0], [22, 0], [22, 10], [12, 10]], "消耗道具", 0.35),
        ([[24, 0], [34, 0], [34, 10], [24, 10]], "复活", 0.40),
        ([[36, 0], [46, 0], [46, 10], [36, 10]], "圣晶石", 0.49),
        ([[48, 0], [58, 0], [58, 10], [48, 10]], "令咒", 0.50),
    ]

    class _StatefulRapidOcrStub:
        def __init__(self) -> None:
            self.text_score = 0.50

        def __call__(self, _image, text_score=None):
            # Mirror RapidOCR 3.10.0 update_params: mutate self.text_score when provided.
            if text_score is not None:
                self.text_score = text_score
            kept = [item for item in raw_items if item[2] >= self.text_score]
            return SimpleNamespace(
                boxes=np.asarray([item[0] for item in kept], dtype=np.float32) if kept else None,
                txts=tuple(item[1] for item in kept) if kept else None,
                scores=tuple(item[2] for item in kept) if kept else None,
            )

    def _make_engine(_server: str) -> RapidOcrEngine:
        engine = RapidOcrEngine.__new__(RapidOcrEngine)
        engine._engine = _StatefulRapidOcrStub()
        engine._default_text_score = 0.50
        engine._text_score_overridden = False
        return engine

    img = np.zeros((16, 64, 3), dtype=np.uint8)
    reader = _request_bytes(
        [
            ({"id": 1, "action": "detect", "server": "CN", "textScore": 0.30}, [img]),
            ({"id": 2, "action": "detect", "server": "CN"}, [img]),
            ({"id": 3, "action": "quit"}, []),
        ]
    )
    writer = io.BytesIO()
    serve(reader, writer, engine_factory=_make_engine)
    writer.seek(0)

    low_resp, _ = read_message(writer)
    assert low_resp["ok"] is True
    assert [row[1] for row in low_resp["result"]] == ["购买", "消耗道具", "复活", "圣晶石", "令咒"]

    default_resp, _ = read_message(writer)
    assert default_resp["ok"] is True
    assert [row[1] for row in default_resp["result"]] == ["令咒"]

    # Also verify _ocr_region forwards min_score via cv._handle_ocr_region cleanly.
    seen_scores: list[object] = []

    class _CapturingOcr:
        def __call__(self, _crop, *, text_score=None):
            seen_scores.append(text_score)
            return ([([[0, 0], [10, 0], [10, 10], [0, 10]], "消耗道具", 0.35)], 0.0)

    monkeypatch.setattr(cv, "_get_ocr", lambda: _CapturingOcr())
    img[0, 0] = 255
    out_low = cv._ocr_region(img, {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0}, min_score=0.30)
    out_default = cv._ocr_region(img, {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0})
    assert out_low["fragments"][0]["text"] == "消耗道具"
    assert out_default["fragments"][0]["text"] == "消耗道具"
    assert seen_scores == [0.30, None]
