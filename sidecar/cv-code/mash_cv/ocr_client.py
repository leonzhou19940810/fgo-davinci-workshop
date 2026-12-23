"""Lifecycle and IPC proxy for the disposable mash-cv OCR worker."""

from __future__ import annotations

import os
import queue
import subprocess
import sys
import threading
import time
from contextlib import contextmanager
from dataclasses import dataclass
from typing import Iterator, Optional

import numpy as np

from mash_cv.ocr_protocol import read_message, write_message
from mash_cv.host.process import can_stage_ocr_worker, hidden_process_options


OCR_WORKER_MAX_REQUESTS = 200
OCR_WORKER_MAX_DETECT_REQUESTS = 25
OCR_WORKER_FULL_FRAME_PIXELS = 1920.0 * 1080.0
OCR_WORKER_MIN_DETECT_WEIGHT = 0.15
OCR_WORKER_MAX_LIFETIME_SECONDS = 30 * 60
OCR_WORKER_IDLE_TIMEOUT_SECONDS = 180.0
# Shared end-to-end budget across an entire sidecar command (covering cold
# spawn, ping, multiple region OCR calls, retry, and cleanup) stays inside
# Rust's 60-second recoverable OCR command timeout.
OCR_WORKER_TOTAL_BUDGET_SECONDS = 50.0
OCR_WORKER_PING_TIMEOUT_SECONDS = 10.0
OCR_WORKER_REQUEST_TIMEOUT_SECONDS = 22.0
# Leave room to kill a stuck worker and reap its pipes before the RPC deadline.
_CLEANUP_RESERVE = 0.15
_RETURN_RESERVE = 0.03

_command_budget_state = threading.local()


@contextmanager
def ocr_command_budget(seconds: float = OCR_WORKER_TOTAL_BUDGET_SECONDS) -> Iterator[float]:
    """Bind a shared monotonic deadline across all OCR calls inside one sidecar command."""
    prev = getattr(_command_budget_state, "deadline", None)
    prev_start = getattr(_command_budget_state, "start", None)
    start = time.monotonic()
    new_deadline = start + max(0.0, float(seconds))
    effective = min(prev, new_deadline) if prev is not None else new_deadline
    _command_budget_state.deadline = effective
    _command_budget_state.start = prev_start if effective == prev else start
    if prev is None:
        _command_budget_state.timeout = None
        _command_budget_state.samples = []
    try:
        yield effective
        # A domain reader may catch a failed digit crop and continue scanning
        # other rows. No result from that expired safety snapshot can authorize input.
        if _command_budget_state.timeout is not None:
            raise TimeoutError(_command_budget_state.timeout)
    finally:
        _command_budget_state.deadline = prev
        _command_budget_state.start = prev_start
        if prev is None:
            _command_budget_state.timeout = None
            _command_budget_state.samples = None


def command_samples() -> list:
    return getattr(_command_budget_state, "samples", None) or []


def _active_command_deadline() -> Optional[float]:
    return getattr(_command_budget_state, "deadline", None)


def ocr_budget_remaining() -> Optional[float]:
    """Seconds left in the current command, or None outside a shared budget."""
    deadline = _active_command_deadline()
    return None if deadline is None else max(0.0, deadline - time.monotonic())


@dataclass
class _PreparedImages:
    descriptors: list[dict]
    arrays: list[np.ndarray]

    @property
    def payload_parts(self) -> list[memoryview]:
        return [memoryview(array).cast("B") for array in self.arrays]


def _prepare_images(images: list[np.ndarray]) -> _PreparedImages:
    descriptors: list[dict] = []
    arrays: list[np.ndarray] = []
    offset = 0
    for image in images:
        array = np.ascontiguousarray(image)
        if array.dtype != np.uint8 or array.ndim not in (2, 3):
            raise ValueError(
                f"OCR image must be a 2D/3D uint8 array, got shape={array.shape} dtype={array.dtype}"
            )
        length = int(array.nbytes)
        descriptors.append(
            {
                "offset": offset,
                "length": length,
                "shape": list(array.shape),
                "dtype": array.dtype.str,
            }
        )
        arrays.append(array)
        offset += length
    return _PreparedImages(descriptors, arrays)


class _WorkerProcess:
    _pending = False

    def __init__(self, generation: int) -> None:
        env = os.environ.copy()
        env["MASH_CV_PROCESS_MODE"] = "ocr-worker"
        env["PYTHONUNBUFFERED"] = "1"
        command = (
            [sys.executable]
            if getattr(sys, "frozen", False)
            else [sys.executable, "-m", "mash_cv"]
        )
        self.process = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            bufsize=0,
            **hidden_process_options(),
        )
        self.generation = generation
        self.responses: queue.Queue[tuple[dict, bytes] | BaseException] = queue.Queue()
        threading.Thread(target=self._read_stdout, daemon=True).start()
        threading.Thread(target=self._read_stderr, daemon=True).start()

    def _read_stdout(self) -> None:
        assert self.process.stdout is not None
        try:
            while True:
                self.responses.put(read_message(self.process.stdout))
        except BaseException as exc:  # EOF wakes a request waiting on the worker
            self.responses.put(exc)

    def _read_stderr(self) -> None:
        assert self.process.stderr is not None
        for raw in iter(self.process.stderr.readline, b""):
            line = raw.decode("utf-8", errors="replace").strip()
            if line:
                print(f"[mash-cv-ocr stderr] {line}", file=sys.stderr, flush=True)

    def request(
        self,
        header: dict,
        payload_parts: list[memoryview],
        timeout: float,
        *,
        deadline: Optional[float] = None,
    ) -> dict:
        expires = time.monotonic() + timeout
        if deadline is not None:
            expires = min(expires, deadline - _CLEANUP_RESERVE)
        if self.process.poll() is not None:
            raise RuntimeError(f"OCR worker exited with code {self.process.returncode}")
        assert self.process.stdin is not None
        # A synchronous write can block indefinitely on a full Windows pipe.
        # Never send quit behind a partial frame. Killing the child unblocks
        # its writer, which owns only this request's payload and pipe.
        written: queue.Queue[Optional[Exception]] = queue.Queue()

        def send() -> None:
            try:
                write_message(self.process.stdin, header, payload_parts)
            except Exception as error:
                written.put(error)
            else:
                written.put(None)

        def remaining() -> float:
            left = expires - time.monotonic()
            if left <= 0:
                raise queue.Empty
            return left

        self._pending = True
        try:
            remaining()
            threading.Thread(target=send, daemon=True).start()
            failure = written.get(timeout=remaining())
            if failure is not None:
                raise failure
            response = self.responses.get(timeout=remaining())
            remaining()  # A queued reply can be consumed after the deadline.
        except queue.Empty:
            # queue.Empty has no message, which left the reported error blank.
            raise TimeoutError(f"OCR worker did not answer within {timeout:g}s") from None
        if isinstance(response, BaseException):
            raise RuntimeError(f"OCR worker response failed: {response}") from response
        response_header, response_payload = response
        if response_payload:
            raise RuntimeError("OCR worker returned an unexpected binary payload")
        if response_header.get("id") != header.get("id"):
            raise RuntimeError(
                f"OCR worker response id mismatch: expected {header.get('id')}, "
                f"got {response_header.get('id')}"
            )
        self._pending = False
        return response_header

    def close(self, *, deadline: Optional[float] = None) -> None:
        if deadline is None:
            deadline = time.monotonic() + 3.0
        if (not self._pending and self.process.poll() is None
                and time.monotonic() < deadline - _CLEANUP_RESERVE):
            try:
                self.request({"id": 0, "action": "quit"}, [], 1.0, deadline=deadline)
            except Exception:  # noqa: BLE001 - termination below is authoritative
                pass
        if self.process.poll() is None:
            self.process.kill()

        def reap() -> None:
            self.process.wait()
            for pipe in (self.process.stdin, self.process.stdout, self.process.stderr):
                if pipe is not None:
                    pipe.close()

        # Process exit and closing a pipe with an outstanding write can both
        # block. Let the reaper finish independently if the budget runs out.
        reaper = threading.Thread(target=reap, daemon=True)
        reaper.start()
        reaper.join(min(1.0, max(0.0, deadline - time.monotonic() - _RETURN_RESERVE)))


class OcrWorkerClient:
    """RapidOCR-compatible facade backed by a disposable child process."""

    def __init__(
        self,
        server: str,
        *,
        idle_timeout_seconds: float = OCR_WORKER_IDLE_TIMEOUT_SECONDS,
    ) -> None:
        self.server = server if server in ("JP", "CN", "TW") else "JP"
        self._worker: Optional[_WorkerProcess] = None
        self._preparing: Optional[int] = None
        self._standby: Optional[_WorkerProcess] = None
        self._warm_failed = False
        self._next_id = 1
        self._generation = 0
        self._request_count = 0
        self._detect_request_count = 0.0
        self._started_at = 0.0
        self._idle_timeout_seconds = max(0.0, float(idle_timeout_seconds))
        self._idle_lock = threading.Lock()
        self._idle_timer: Optional[threading.Timer] = None
        self._idle_token = 0
        self._busy = False

    def _cancel_idle_timer_locked(self) -> None:
        self._idle_token += 1
        timer = self._idle_timer
        self._idle_timer = None
        if timer is not None:
            timer.cancel()

    def _schedule_idle_reap_locked(self) -> None:
        self._cancel_idle_timer_locked()
        if self._idle_timeout_seconds <= 0.0 or self._worker is None:
            return
        token = self._idle_token
        timer = threading.Timer(
            self._idle_timeout_seconds,
            self._reap_if_idle,
            args=(token,),
        )
        timer.daemon = True
        self._idle_timer = timer
        timer.start()

    def _reap_if_idle(self, token: int) -> None:
        with self._idle_lock:
            if (
                self._busy
                or self._worker is None
                or self._idle_token != token
            ):
                return
            self._idle_timer = None
            worker = self._detach_worker_locked("idle-timeout")
            spare = self._cancel_preheat_locked()
        if worker is not None:
            worker.close()
        if spare is not None:
            spare.close()

    def _due(self) -> bool:
        return self._worker is not None and (
            self._request_count >= 0.8 * OCR_WORKER_MAX_REQUESTS
            or self._detect_request_count >= 0.8 * OCR_WORKER_MAX_DETECT_REQUESTS
            or time.monotonic() - self._started_at >= 0.8 * OCR_WORKER_MAX_LIFETIME_SECONDS
        )

    def _cancel_preheat_locked(self) -> Optional[_WorkerProcess]:
        self._preparing = None
        standby, self._standby = self._standby, None
        return standby

    def _warm_worker(self, generation: int, deadline: float) -> _WorkerProcess:
        worker = _WorkerProcess(generation)
        try:
            response = worker.request(
                {"id": 0, "action": "warmup", "server": self.server}, [],
                max(0.0, deadline - time.monotonic()), deadline=deadline,
            )
            if not response.get("ok"):
                raise RuntimeError("OCR model warmup failed")
            return worker
        except Exception:
            worker.close(deadline=deadline)
            raise

    def _preheat(self, generation: int) -> None:
        # A warmup failure never replaces the live reader or its safety deadline.
        worker = None
        try:
            worker = self._warm_worker(generation, time.monotonic() + OCR_WORKER_PING_TIMEOUT_SECONDS)
        except Exception as exc:
            print(f"[mash-cv-ocr] preheat unavailable: {exc}", file=sys.stderr, flush=True)
        with self._idle_lock:
            if generation == self._preparing:
                self._preparing = None
                self._warm_failed = worker is None
                self._standby, worker = worker, None
        if worker is not None:
            worker.close()

    def _schedule_preheat(self) -> None:
        if (not self._due() or self._preparing is not None or self._standby is not None
                or self._warm_failed or not can_stage_ocr_worker()):
            return
        with self._idle_lock:
            self._generation += 1
            self._preparing = self._generation
            task = threading.Thread(target=self._preheat, args=(self._generation,), daemon=True)
        try:
            task.start()
        except RuntimeError:
            with self._idle_lock:
                self._preparing = None
                self._warm_failed = True

    def _adopt_ready(self, deadline: float) -> bool:
        with self._idle_lock:
            if self._standby is None or not self._due():
                return False
            previous = self._detach_worker_locked("preheated")
            self._worker, self._standby = self._standby, None
            self._started_at = time.monotonic()
            self._warm_failed = False
        if previous is not None:
            previous.close(deadline=deadline)
        return True

    def recycle_ocr_if_due(self) -> bool:
        """Loading/settlement gap. Low-memory hosts never overlap two engines."""
        deadline = min(_active_command_deadline() or float("inf"),
                       time.monotonic() + OCR_WORKER_PING_TIMEOUT_SECONDS)
        with self._idle_lock:
            if self._busy or not self._due():
                return False
            self._cancel_idle_timer_locked()
            self._busy = True
        try:
            if self._adopt_ready(deadline):
                return True
            if self._preparing is not None:
                return False
            if not self._warm_failed and can_stage_ocr_worker():
                self._schedule_preheat()
                return False
            self.close("safe-gap", deadline=deadline)
            self._generation += 1
            self._worker = self._warm_worker(self._generation, deadline)
            self._started_at = time.monotonic()
            self._warm_failed = False
            return True
        finally:
            with self._idle_lock:
                self._busy = False
                self._schedule_idle_reap_locked()

    def _spawn(self, *, deadline: float, ping_timeout: float) -> _WorkerProcess:
        self._generation += 1
        worker = _WorkerProcess(self._generation)
        try:
            response = worker.request(
                {"id": 0, "action": "ping"},
                [],
                ping_timeout,
                deadline=deadline,
            )
            if not response.get("ok"):
                raise RuntimeError(str(response.get("error", "OCR worker ping failed")))
        except Exception:
            worker.close(deadline=deadline)
            raise
        self._worker = worker
        self._warm_failed = False
        self._request_count = 0
        self._detect_request_count = 0.0
        self._started_at = time.monotonic()
        print(
            f"[mash-cv-ocr] spawned pid={worker.process.pid} generation={self._generation} "
            f"server={self.server}",
            file=sys.stderr,
            flush=True,
        )
        return worker

    def _ensure_worker(
        self,
        *,
        deadline: float,
        ping_timeout: float,
    ) -> _WorkerProcess:
        self._adopt_ready(deadline)
        if self._worker is not None and (
            self._request_count >= OCR_WORKER_MAX_REQUESTS
            or self._detect_request_count >= OCR_WORKER_MAX_DETECT_REQUESTS
            or time.monotonic() - self._started_at >= OCR_WORKER_MAX_LIFETIME_SECONDS
        ):
            self.close("limit", deadline=deadline)
        return self._worker or self._spawn(deadline=deadline, ping_timeout=ping_timeout)

    def _detect_weight(self, images: list[np.ndarray]) -> float:
        pixels = sum(int(img.shape[0]) * int(img.shape[1]) for img in images if img.ndim >= 2)
        return max(
            OCR_WORKER_MIN_DETECT_WEIGHT,
            min(1.0, pixels / OCR_WORKER_FULL_FRAME_PIXELS),
        )

    def _request(
        self,
        action: str,
        images: list[np.ndarray],
        *,
        recycle_after: bool = False,
        text_score: Optional[float] = None,
        chapter_map: bool = False,
        det_limit: Optional[dict] = None,
    ) -> dict:
        if getattr(_command_budget_state, "timeout", None) is not None:
            raise TimeoutError(_command_budget_state.timeout)
        retry_on_timeout = chapter_map and action == "detect" and text_score is None
        compact_map_retry = False
        last_error: Optional[BaseException] = None
        started = time.monotonic()
        local_deadline = started + OCR_WORKER_TOTAL_BUDGET_SECONDS
        active_deadline = _active_command_deadline()
        deadline = (
            min(local_deadline, active_deadline)
            if active_deadline is not None
            else local_deadline
        )
        if active_deadline == deadline:
            started = _command_budget_state.start
        prepared = _prepare_images(images)
        io_deadline = deadline - _CLEANUP_RESERVE

        def budget_error() -> str:
            return (f"OCR worker exhausted {deadline - started:g}s total budget "
                    f"({time.monotonic() - started:.3f}s elapsed across requests and retries)")

        with self._idle_lock:
            self._busy = True
            self._cancel_idle_timer_locked()
        try:
            for attempt in range(2):
                remaining = deadline - time.monotonic()
                if remaining <= _CLEANUP_RESERVE:
                    raise TimeoutError(budget_error())
                ping_timeout = min(
                    OCR_WORKER_PING_TIMEOUT_SECONDS,
                    max(0.5, remaining * 0.35),
                )
                request_id = self._next_id
                self._next_id += 1
                header = {
                    "id": request_id,
                    "action": action,
                    "server": self.server,
                    "images": prepared.descriptors,
                }
                if text_score is not None:
                    header["textScore"] = max(0.0, min(1.0, float(text_score)))
                if det_limit is not None and text_score is None and not chapter_map:
                    header["detLimit"] = det_limit
                if compact_map_retry:
                    header["compactMap"] = True
                try:
                    worker = self._ensure_worker(deadline=deadline, ping_timeout=ping_timeout)
                    remaining_for_req = io_deadline - time.monotonic()
                    if remaining_for_req <= 0:
                        raise TimeoutError(budget_error())
                    req_timeout = min(
                        OCR_WORKER_REQUEST_TIMEOUT_SECONDS,
                        remaining_for_req,
                    )
                    try:
                        response = worker.request(
                            header, prepared.payload_parts, req_timeout, deadline=deadline,
                        )
                        if time.monotonic() >= io_deadline:
                            raise TimeoutError(budget_error())
                    except TimeoutError:
                        # Ping only checks IPC. The first request includes lazy model loading.
                        print(
                            f"[mash-cv-ocr] timeout action={action} attempt={attempt + 1} "
                            f"shape={images[0].shape if images else None} count={len(images)} "
                            f"chapter_map={chapter_map} compact={compact_map_retry} "
                            f"wait={req_timeout:g}s", file=sys.stderr, flush=True,
                        )
                        compact_map_retry = retry_on_timeout
                        raise
                    if not response.get("ok"):
                        raise RuntimeError(str(response.get("error", "OCR worker request failed")))
                    samples = getattr(_command_budget_state, "samples", None)
                    if samples is not None:
                        samples.append([round(float(response.get("elapsed", 0)) * 1000, 3),
                                        int(response.get("coldStart", False))])
                    self._request_count += 1
                    if action == "detect":
                        self._detect_request_count += self._detect_weight(images)
                    if recycle_after:
                        self.close("large-detect", deadline=deadline)
                    elif self._adopt_ready(deadline):
                        pass
                    elif self._request_count >= OCR_WORKER_MAX_REQUESTS:
                        self.close("request-limit", deadline=deadline)
                    elif self._detect_request_count >= OCR_WORKER_MAX_DETECT_REQUESTS:
                        self.close("detect-limit", deadline=deadline)
                    elif time.monotonic() - self._started_at >= OCR_WORKER_MAX_LIFETIME_SECONDS:
                        self.close("lifetime-limit", deadline=deadline)
                    else:
                        self._schedule_preheat()
                    if time.monotonic() >= deadline:
                        raise TimeoutError(budget_error())
                    return response
                except Exception as exc:  # noqa: BLE001 - recycle before retry or propagation
                    last_error = exc
                    self.close(f"request-failed-attempt-{attempt + 1}", deadline=deadline)
                    if time.monotonic() >= io_deadline:
                        raise TimeoutError(budget_error()) from exc
                    if isinstance(exc, TimeoutError) and (not retry_on_timeout or attempt == 1):
                        raise
            detail = str(last_error) or type(last_error).__name__
            raise RuntimeError(f"OCR worker failed after retry: {detail}") from last_error
        except TimeoutError as exc:
            if active_deadline is not None:
                _command_budget_state.timeout = str(exc)
            raise
        finally:
            with self._idle_lock:
                self._busy = False
                if self._worker is not None:
                    self._schedule_idle_reap_locked()

    def __call__(self, image: np.ndarray, *, text_score: Optional[float] = None):
        return self.detect(image, text_score=text_score)

    def detect(
        self,
        image: np.ndarray,
        *,
        recycle_after: bool = False,
        text_score: Optional[float] = None,
        chapter_map: bool = False,
        det_limit: Optional[dict] = None,
    ):
        response = self._request(
            "detect",
            [image],
            recycle_after=recycle_after,
            text_score=text_score,
            chapter_map=chapter_map,
            det_limit=det_limit,
        )
        result = [tuple(item) for item in response.get("result", [])]
        return result, float(response.get("elapsed", 0.0))

    def text_recognizer(self, images: list[np.ndarray]):
        response = self._request("recognize_batch", images)
        result = [tuple(item) for item in response.get("result", [])]
        return result, float(response.get("elapsed", 0.0))

    def _detach_worker_locked(self, reason: str = "requested") -> Optional[_WorkerProcess]:
        self._cancel_idle_timer_locked()
        worker = self._worker
        self._worker = None
        if worker is None:
            return None
        lifetime = max(0.0, time.monotonic() - self._started_at)
        print(
            f"[mash-cv-ocr] recycling pid={worker.process.pid} generation={worker.generation} "
            f"reason={reason} requests={self._request_count} "
            f"detects={self._detect_request_count:.2f} lifetime={lifetime:.1f}s",
            file=sys.stderr,
            flush=True,
        )
        self._request_count = 0
        self._detect_request_count = 0.0
        self._started_at = 0.0
        return worker

    def close(self, reason: str = "requested", *, deadline: Optional[float] = None) -> None:
        with self._idle_lock:
            worker = self._detach_worker_locked(reason)
            spare = self._cancel_preheat_locked()
        for process in (worker, spare):
            if process is not None:
                process.close(deadline=deadline if deadline is not None else _active_command_deadline())
