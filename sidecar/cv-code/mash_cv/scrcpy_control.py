"""scrcpy 2.7 touch wire format and execution of Rust-scheduled events.

Requests carry a complete gesture or a watchdog-bounded contact in video
coordinates. Rust owns the gesture policy and polls CV between DOWN and UP.
Protocol: Genymobile/scrcpy, tag v2.7, app/src/control_msg.c.
"""

import socket
import struct
import sys
import threading
import time
from collections.abc import Callable
from contextlib import suppress


def touch_packet(action: int, x: int, y: int, width: int, height: int) -> bytes:
    # type, action, pointer id, x/y, video width/height, pressure, buttons.
    # A nonnegative pointer id represents a finger (not scrcpy's mouse id -1).
    return struct.pack(
        ">BBQiiHHHII", 2, action, 0, x, y, width, height,
        0 if action == 1 else 0xFFFF, 0, 0,
    )


def validate_events(events: list, width: int, height: int) -> None:
    if not (0 < width <= 65535 and 0 < height <= 65535):
        raise ValueError("invalid scrcpy video dimensions")
    if not isinstance(events, list) or not 2 <= len(events) <= 604:
        raise ValueError("expected a complete scrcpy gesture")
    previous = 0
    for index, event in enumerate(events):
        if not isinstance(event, dict):
            raise ValueError("invalid scrcpy touch event")
        action, x, y, at_ms = (event.get(key) for key in ("action", "x", "y", "atMs"))
        if any(type(value) is not int for value in (action, x, y, at_ms)):
            raise ValueError("touch event fields must be integers")
        expected = 0 if index == 0 else 1 if index == len(events) - 1 else 2
        if action != expected or not (0 <= x < width and 0 <= y < height):
            raise ValueError("invalid scrcpy contact sequence or coordinates")
        if not previous <= at_ms <= 60_000 or (index == 0 and at_ms != 0):
            raise ValueError("invalid scrcpy touch schedule")
        previous = at_ms


class ScrcpyControl:
    def __init__(
        self, sock: socket.socket, size_provider: Callable[[], tuple[int, int] | None] | None = None,
    ):
        self._sock = sock
        self._size_provider = size_provider
        self._pressed = None
        self._failed = False
        self._framed_broken = False
        self._release_error: OSError | None = None
        self._lock = threading.Lock()
        self._hold_timer = None
        self._hold_token = 0

    def _write_packet(self, packet: bytes) -> None:
        # sendall cannot tell us whether a failed packet left a prefix on
        # the wire. Only a zero-byte failure permits a fresh UP packet.
        view = memoryview(packet)
        sent = 0
        try:
            while sent < len(view):
                count = self._sock.send(view[sent:])
                if count == 0:
                    raise BrokenPipeError("scrcpy control socket stopped accepting data")
                sent += count
        except OSError as exc:
            self._failed = True
            self._release_error = exc
            if sent:
                self._framed_broken = True
                self._close_socket_locked()
            raise

    def hold_start(self, x: int, y: int, width: int, height: int, max_ms: int) -> None:
        if (any(type(v) is not int for v in (x, y, width, height, max_ms))
                or not (0 <= x < width <= 65535 and 0 <= y < height <= 65535)
                or not 100 <= max_ms <= 10_000):
            raise ValueError("invalid scrcpy hold coordinates, dimensions or duration")
        with self._lock:
            if self._failed:
                raise RuntimeError("scrcpy control connection failed; restart the stream")
            self._release_locked()
            self._pressed = (x, y, width, height)
            try:
                self._write_packet(touch_packet(0, *self._pressed))
                self._hold_timer = threading.Timer(
                    max_ms / 1000.0, self._auto_release, args=(self._hold_token,),
                )
                self._hold_timer.daemon = True
                self._hold_timer.start()
            except Exception:
                self._abort_gesture_locked()
                raise

    def _auto_release(self, token: int) -> None:
        with self._lock:
            # A cancelled timer may already be waiting on this lock.
            if token != self._hold_token:
                return
            self._hold_timer = None
            try:
                self._release_locked()
            except OSError as exc:
                # The timer has no caller. The failed contact and error remain
                # pending for the next synchronous UP or stream shutdown.
                print(f"[scrcpy-control] watchdog UP failed: {exc}", file=sys.stderr, flush=True)

    def hold_end(self) -> None:
        with self._lock:
            self._release_locked()

    def send(self, events: list, width: int, height: int) -> None:
        with self._lock:
            self._send_locked(events, width, height)

    def _send_locked(self, events: list, width: int, height: int) -> None:
        validate_events(events, width, height)  # Validate everything before DOWN.
        if self._failed:
            raise RuntimeError("scrcpy control connection failed; restart the stream")
        self._release_locked()
        deadline = time.monotonic()
        previous_ms = 0
        try:
            for event in events:
                deadline += (event["atMs"] - previous_ms) / 1000
                remaining = deadline - time.monotonic()
                if remaining > 0:
                    time.sleep(remaining)
                self._pressed = (event["x"], event["y"], width, height)
                if event["action"] == 1:
                    break
                self._write_packet(touch_packet(event["action"], *self._pressed))
                # scrcpy timestamps events on receipt. Never burst overdue
                # MOVE events or shorten the stationary tail after a host
                # scheduling stall / slow write; let the gesture run longer.
                deadline = max(deadline, time.monotonic())
                previous_ms = event["atMs"]
        except Exception:
            self._abort_gesture_locked()
            raise
        self._release_locked()

    def _abort_gesture_locked(self) -> None:
        self._failed = True
        # Keep the original DOWN/MOVE error. A failed cleanup is retained
        # separately, and a partially written packet has already forced EOF.
        if not self._framed_broken:
            with suppress(OSError):
                self._release_locked()

    def release(self) -> None:
        self.hold_end()

    def _cancel_timer_locked(self) -> None:
        self._hold_token += 1
        if self._hold_timer is not None:
            self._hold_timer.cancel()
            self._hold_timer = None

    def _current_valid_size(self) -> tuple[int, int] | None:
        if self._size_provider is None:
            return None
        size = self._size_provider()
        if size is None:
            return None
        cur_w, cur_h = size
        if (type(cur_w) is int and type(cur_h) is int
                and 0 < cur_w <= 65535 and 0 < cur_h <= 65535):
            return cur_w, cur_h
        return None

    def _release_locked(self) -> None:
        if self._framed_broken or self._sock is None:
            if self._release_error is not None:
                raise self._release_error
            return
        if self._pressed is None:
            return
        orig_x, orig_y, orig_w, orig_h = self._pressed
        # Reproject from the original contact on every attempt. If a video
        # rotation publishes new dimensions while a complete UP packet is
        # blocked in socket.send(), scrcpy 2.7 may drop the stale-dimension UP;
        # send a bounded compensating UP in the latest dimensions before
        # clearing _pressed. Partial writes still break framing and close the
        # socket immediately inside _write_packet().
        max_attempts = 4
        for attempt in range(max_attempts):
            size = self._current_valid_size()
            if size is not None and size != (orig_w, orig_h):
                width, height = size
                x = min(width - 1, orig_x * width // orig_w)
                y = min(height - 1, orig_y * height // orig_h)
            else:
                x, y, width, height = orig_x, orig_y, orig_w, orig_h
            self._write_packet(touch_packet(1, x, y, width, height))
            after = self._current_valid_size()
            if after is None or after == (width, height):
                self._pressed = None
                self._release_error = None
                self._cancel_timer_locked()
                return
            if attempt + 1 == max_attempts:
                err = OSError("scrcpy frame dimensions kept changing during UP release")
                self._failed = True
                self._release_error = err
                raise err

    def _close_socket_locked(self) -> None:
        self._failed = True
        self._cancel_timer_locked()
        sock, self._sock = self._sock, None
        with suppress(OSError):
            sock.shutdown(socket.SHUT_RDWR)
        sock.close()

    def close(self) -> None:
        with self._lock:
            if self._sock is None:
                return
            try:
                self._release_locked()
            finally:
                if self._sock is not None:
                    self._close_socket_locked()
