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
from mash_cv.host.process import hidden_process_options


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

_command_budget_state = threading.local()


@contextmanager
def ocr_command_budget(seconds: float = OCR_WORKER_TOTAL_BUDGET_SECONDS) -> Iterator[float]:
    """Bind a shared monotonic deadline across all OCR calls inside one sidecar command."""
    prev = getattr(_command_budget_state, "deadline", None)
    prev_start = getattr(_command_budget_state, "start", None)
    start = time.monotonic()
    new_deadline = start + max(0.5, float(seconds))
    effective = min(prev, new_deadline) if prev is not None else new_deadline
    _command_budget_state.deadline = effective
    _command_budget_state.start = prev_start if effective == prev else start
    try:
        yield effective
    finally:
        _command_budget_state.deadline = prev
        _command_budget_state.start = prev_start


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
    ) -> dict:
        if self.process.poll() is not None:
            raise RuntimeError(f"OCR worker exited with code {self.process.returncode}")
        assert self.process.stdin is not None
        write_message(self.process.stdin, header, payload_parts)
        try:
            response = self.responses.get(timeout=timeout)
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
        return response_header

    def close(self) -> None:
        if self.process.poll() is None:
            try:
                self.request({"id": 0, "action": "quit"}, [], 1.0)
            except Exception:  # noqa: BLE001 - termination below is authoritative
                pass
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=1.0)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=1.0)
        for pipe in (self.process.stdin, self.process.stdout, self.process.stderr):
            if pipe is not None:
                pipe.close()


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
        if worker is not None:
            worker.close()

    def _spawn(self, *, ping_timeout: float = OCR_WORKER_PING_TIMEOUT_SECONDS) -> _WorkerProcess:
        self._generation += 1
        worker = _WorkerProcess(self._generation)
        try:
            response = worker.request(
                {"id": 0, "action": "ping"},
                [],
                ping_timeout,
            )
            if not response.get("ok"):
                raise RuntimeError(str(response.get("error", "OCR worker ping failed")))
        except Exception:
            worker.close()
            raise
        self._worker = worker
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
        ping_timeout: float = OCR_WORKER_PING_TIMEOUT_SECONDS,
    ) -> _WorkerProcess:
        if self._worker is not None and (
            self._request_count >= OCR_WORKER_MAX_REQUESTS
            or self._detect_request_count >= OCR_WORKER_MAX_DETECT_REQUESTS
            or time.monotonic() - self._started_at >= OCR_WORKER_MAX_LIFETIME_SECONDS
        ):
            self.close("limit")
        return self._worker or self._spawn(ping_timeout=ping_timeout)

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
    ) -> dict:
        prepared = _prepare_images(images)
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

        def budget_error() -> str:
            return (f"OCR worker exhausted {deadline - started:g}s total budget "
                    f"({time.monotonic() - started:.3f}s elapsed across requests and retries)")

        with self._idle_lock:
            self._busy = True
            self._cancel_idle_timer_locked()
        try:
            for attempt in range(2):
                remaining = deadline - time.monotonic()
                if remaining <= (1.0 if attempt > 0 else 0.25):
                    if last_error is None:
                        last_error = TimeoutError(budget_error())
                    break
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
                try:
                    worker = self._ensure_worker(ping_timeout=ping_timeout)
                    remaining_for_req = deadline - time.monotonic()
                    if remaining_for_req <= 0.25:
                        raise TimeoutError(budget_error())
                    req_timeout = min(
                        OCR_WORKER_REQUEST_TIMEOUT_SECONDS,
                        remaining_for_req,
                    )
                    response = worker.request(
                        header,
                        prepared.payload_parts,
                        req_timeout,
                    )
                    if not response.get("ok"):
                        raise RuntimeError(str(response.get("error", "OCR worker request failed")))
                    self._request_count += 1
                    if action == "detect":
                        self._detect_request_count += self._detect_weight(images)
                    if recycle_after:
                        self.close("large-detect")
                    elif self._request_count >= OCR_WORKER_MAX_REQUESTS:
                        self.close("request-limit")
                    elif self._detect_request_count >= OCR_WORKER_MAX_DETECT_REQUESTS:
                        self.close("detect-limit")
                    elif time.monotonic() - self._started_at >= OCR_WORKER_MAX_LIFETIME_SECONDS:
                        self.close("lifetime-limit")
                    return response
                except Exception as exc:  # noqa: BLE001 - retry once with a fresh worker
                    last_error = exc
                    self.close(f"request-failed-attempt-{attempt + 1}")
            detail = str(last_error) or type(last_error).__name__
            if isinstance(last_error, TimeoutError) and deadline - time.monotonic() <= 1.0:
                detail = budget_error()
            raise RuntimeError(f"OCR worker failed after retry: {detail}") from last_error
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
    ):
        response = self._request(
            "detect",
            [image],
            recycle_after=recycle_after,
            text_score=text_score,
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

    def close(self, reason: str = "requested") -> None:
        with self._idle_lock:
            worker = self._detach_worker_locked(reason)
        if worker is not None:
            worker.close()
