import io
import json
import os
import socket
import struct
import subprocess
import sys
from pathlib import Path

import numpy as np
import pytest

from mash_cv.scrcpy_control import ScrcpyControl, touch_packet
from mash_cv import cv, scrcpy_control
from mash_cv.stream import ScrcpyStream


def gesture():
    return [
        {"action": 0, "x": 10, "y": 20, "atMs": 0},
        {"action": 2, "x": 30, "y": 40, "atMs": 100},
        {"action": 2, "x": 30, "y": 40, "atMs": 280},
        {"action": 1, "x": 30, "y": 40, "atMs": 280},
    ]


def test_wire_packet_matches_scrcpy_27_big_endian_layout():
    packet = touch_packet(0, 256, 512, 1920, 1080)
    assert packet.hex() == "02000000000000000000000001000000020007800438ffff0000000000000000"
    assert len(packet) == 32
    assert struct.unpack(">BBQiiHHHII", touch_packet(1, 256, 512, 1920, 1080)) == (
        2, 1, 0, 256, 512, 1920, 1080, 0, 0, 0,
    )


def test_gesture_uses_absolute_deadlines_and_real_socket(monkeypatch):
    now = [0.0]
    waits = []
    monkeypatch.setattr(scrcpy_control.time, "monotonic", lambda: now[0])

    def sleep(seconds):
        waits.append(seconds)
        now[0] += seconds

    monkeypatch.setattr(scrcpy_control.time, "sleep", sleep)
    writer, reader = socket.socketpair()
    reader.settimeout(1)
    control = ScrcpyControl(writer)
    try:
        control.send(gesture(), 1920, 1080)
        data = bytearray()
        while len(data) < 128:
            data.extend(reader.recv(128 - len(data)))
        packets = [struct.unpack(">BBQiiHHHII", data[offset:offset + 32]) for offset in range(0, 128, 32)]
        assert [packet[1] for packet in packets] == [0, 2, 2, 1]
        assert [(packet[3], packet[4]) for packet in packets] == [(10, 20), (30, 40), (30, 40), (30, 40)]
        assert waits == pytest.approx([0.1, 0.18])
    finally:
        control.close()
        reader.close()


def test_scheduler_stall_does_not_burst_moves_or_shorten_the_hold(monkeypatch):
    now = [0.0]
    sent = []
    waits = []
    monkeypatch.setattr(scrcpy_control.time, "monotonic", lambda: now[0])

    def sleep(seconds):
        waits.append(seconds)
        now[0] += seconds
        if len(waits) == 1:
            now[0] += 0.2  # Simulate the host waking up late.

    class Socket:
        def send(self, packet):
            sent.append((packet[1], now[0]))
            if len(sent) == 2:
                now[0] += 0.05  # A slow write must not consume the next gap.
            return len(packet)

    monkeypatch.setattr(scrcpy_control.time, "sleep", sleep)
    events = [
        {"action": 0, "x": 0, "y": 0, "atMs": 0},
        {"action": 2, "x": 10, "y": 0, "atMs": 16},
        {"action": 2, "x": 20, "y": 0, "atMs": 32},
        {"action": 2, "x": 20, "y": 0, "atMs": 282},
        {"action": 1, "x": 20, "y": 0, "atMs": 282},
    ]
    ScrcpyControl(Socket()).send(events, 1920, 1080)
    assert sent[1][1] == pytest.approx(0.216)
    assert sent[2][1] - sent[1][1] >= 0.065
    assert sent[3][1] - sent[2][1] == pytest.approx(0.25)
    assert sent[-1][1] == pytest.approx(0.532)


class RecordingSocket:
    def __init__(self, fail_at=None):
        self.packets = []
        self.fail_at = fail_at

    def send(self, packet):
        self.packets.append(bytes(packet))
        if len(self.packets) == self.fail_at:
            raise BrokenPipeError("test disconnect")
        return len(packet)


def test_interrupted_gesture_releases_contact_and_rejects_replay(monkeypatch):
    monkeypatch.setattr(scrcpy_control.time, "sleep", lambda _: None)
    sock = RecordingSocket(fail_at=2)
    control = ScrcpyControl(sock)
    with pytest.raises(BrokenPipeError):
        control.send(gesture(), 1920, 1080)
    assert [packet[1] for packet in sock.packets] == [0, 2, 1]
    with pytest.raises(RuntimeError, match="restart"):
        control.send(gesture(), 1920, 1080)
    assert len(sock.packets) == 3


@pytest.mark.parametrize("field,value", [("action", 0), ("x", 1920), ("y", -1), ("atMs", 99), ("atMs", 60001), ("atMs", True)])
def test_entire_gesture_is_validated_before_down(field, value):
    events = gesture()
    events[-1][field] = value
    sock = RecordingSocket()
    with pytest.raises(ValueError):
        ScrcpyControl(sock).send(events, 1920, 1080)
    assert not sock.packets


def test_stream_rejects_stale_session_and_changed_dimensions_before_sending(monkeypatch):
    stream = ScrcpyStream("unused", control=True)
    sock = RecordingSocket()
    stream._control = ScrcpyControl(sock)
    stream._publish_frame(np.zeros((1080, 1920, 3), dtype=np.uint8))
    monkeypatch.setattr(stream, "is_decoder_alive", lambda: True)
    command = {"streamId": "old-session", "width": 1920, "height": 1080, "events": gesture()}
    with pytest.raises(ValueError, match="stale"):
        stream.send_touch(command)
    command["streamId"] = stream.control_info()["streamId"]
    command["width"] = 2560
    with pytest.raises(RuntimeError, match="dimensions"):
        stream.send_touch(command)
    assert not sock.packets


@pytest.mark.parametrize("failure,error", [
    ("stale_session", "stale scrcpy stream session"),
    ("changed_dimensions", "scrcpy frame dimensions changed or stream stopped; restart the stream"),
    ("stopped_decoder", "scrcpy frame dimensions changed or stream stopped; restart the stream"),
    ("unavailable_control", "scrcpy control unavailable"),
    ("invalid_events", "expected a complete scrcpy gesture"),
    ("broken_socket", "test disconnect"),
])
def test_repl_touch_failure_preserves_stream_and_handles_following_requests(
    monkeypatch, capsys, failure, error,
):
    stream = ScrcpyStream("unused", control=True)
    sock = RecordingSocket(fail_at=1 if failure == "broken_socket" else None)
    stream._control = ScrcpyControl(sock)
    stream._publish_frame(np.zeros((1080, 1920, 3), dtype=np.uint8))
    monkeypatch.setattr(stream, "is_decoder_alive", lambda: failure != "stopped_decoder")
    command = {
        "cmd": "scrcpy_touch", "id": 41,
        "streamId": stream.control_info()["streamId"],
        "width": 1920, "height": 1080, "events": gesture(),
    }
    if failure == "stale_session":
        command["streamId"] = "old-session"
    elif failure == "changed_dimensions":
        command["width"] = 2560
    elif failure == "unavailable_control":
        stream._control = None
    elif failure == "invalid_events":
        command["events"] = []
    commands = [command, {"cmd": "ping", "id": 42},
                {"cmd": "get_frame", "format": "png", "id": 43}]
    monkeypatch.setattr(cv, "stream", stream)
    monkeypatch.setattr(cv.sys, "stdin", io.StringIO("\n".join(json.dumps(c) for c in commands)))

    cv._main_repl()

    responses = [json.loads(line) for line in capsys.readouterr().out.splitlines()]
    assert responses[0] == {"ok": False, "error": error, "id": 41}
    assert responses[1] == {"ok": True, "recognitionDiagnosticsVersion": 1, "id": 42}
    assert responses[2]["id"] == 43
    assert responses[2]["ok"] is True
    assert responses[2]["pngB64"]
    assert cv.stream is stream
    assert not stream._stop_event.is_set()
    if failure == "broken_socket":
        assert [packet[1] for packet in sock.packets] == [0, 1]
    else:
        assert not sock.packets


def test_repl_touch_success_preserves_request_id(monkeypatch, capsys):
    stream = ScrcpyStream("unused", control=True)
    sock = RecordingSocket()
    stream._control = ScrcpyControl(sock)
    stream._publish_frame(np.zeros((1080, 1920, 3), dtype=np.uint8))
    monkeypatch.setattr(stream, "is_decoder_alive", lambda: True)
    command = {
        "cmd": "scrcpy_touch", "id": 41,
        "streamId": stream.control_info()["streamId"],
        "width": 1920, "height": 1080, "events": gesture(),
    }
    monkeypatch.setattr(scrcpy_control.time, "sleep", lambda _: None)
    monkeypatch.setattr(cv, "stream", stream)
    monkeypatch.setattr(cv.sys, "stdin", io.StringIO(json.dumps(command)))

    cv._main_repl()

    assert json.loads(capsys.readouterr().out) == {"ok": True, "id": 41}
    assert [packet[1] for packet in sock.packets] == [0, 2, 2, 1]


def test_repl_reports_unavailable_control_and_preserves_request_id():
    command = {"cmd": "scrcpy_touch", "id": 41, "events": gesture()}
    result = subprocess.run(
        [sys.executable, "-m", "mash_cv"],
        input=json.dumps(command) + '\n{"cmd":"quit"}\n',
        text=True, capture_output=True, timeout=30,
        env={**os.environ, "PYTHONPATH": str(Path(__file__).parents[1])},
    )
    assert result.returncode == 0
    response = json.loads(result.stdout.splitlines()[0])
    assert response == {"ok": False, "error": "stream not started", "id": 41}


def test_hold_validates_all_fields_before_disturbing_contact():
    sock = RecordingSocket()
    control = ScrcpyControl(sock)
    valid = (10, 20, 1920, 1080, 3500)
    control.hold_start(*valid)
    try:
        for i, invalid in enumerate([(-1, 1920), (-1, 1080), (0, 65536), (0, 65536), (99, 10001)]):
            for value in (*invalid, True, float(valid[i]), None):
                args = list(valid)
                args[i] = value
                with pytest.raises(ValueError):
                    control.hold_start(*args)
        assert sock.packets == [touch_packet(0, *valid[:4])]
    finally:
        control.hold_end()
    control.hold_end()
    assert sock.packets == [touch_packet(action, *valid[:4]) for action in (0, 1)]


def test_hold_replacement_stale_timer_and_gesture_release(monkeypatch):
    monkeypatch.setattr(scrcpy_control.time, "sleep", lambda _: None)
    sock = RecordingSocket()
    control = ScrcpyControl(sock)
    control.hold_start(1, 2, 1920, 1080, 10_000)
    old = control._hold_token
    control.hold_start(3, 4, 1920, 1080, 3500)
    control._auto_release(old)
    assert sock.packets == [touch_packet(0, 1, 2, 1920, 1080),
                            touch_packet(1, 1, 2, 1920, 1080),
                            touch_packet(0, 3, 4, 1920, 1080)]
    control.send(gesture(), 1920, 1080)
    assert sock.packets[3] == touch_packet(1, 3, 4, 1920, 1080)
    assert [p[1] for p in sock.packets[4:]] == [0, 2, 2, 1]
    assert control._hold_timer is None


def test_hold_watchdog_and_close_release_without_rust():
    writer, reader = socket.socketpair()
    reader.settimeout(2)
    control = ScrcpyControl(writer)
    with reader:
        try:
            control.hold_start(0, 0, 1, 1, 100)
            assert reader.recv(32, socket.MSG_WAITALL) == touch_packet(0, 0, 0, 1, 1)
            assert reader.recv(32, socket.MSG_WAITALL) == touch_packet(1, 0, 0, 1, 1)
            control.hold_start(0, 0, 1, 1, 3500)
        finally:
            control.close()
        assert reader.recv(64, socket.MSG_WAITALL) == b"".join(
            touch_packet(action, 0, 0, 1, 1) for action in (0, 1)
        )
        assert reader.recv(1) == b""


@pytest.mark.parametrize("fail_at", [1, 2])
def test_hold_transport_failure_releases_and_rejects_replay(fail_at):
    sock = RecordingSocket(fail_at=fail_at)
    control = ScrcpyControl(sock)
    with pytest.raises(BrokenPipeError):
        control.hold_start(1, 2, 10, 20, 3500)
        control.hold_end()
    control.hold_end()
    with pytest.raises(RuntimeError, match="restart"):
        control.hold_start(1, 2, 10, 20, 3500)
    # This mock records attempted writes, including the rejected one.
    assert [p[1] for p in sock.packets] == ([0, 1] if fail_at == 1 else [0, 1, 1])


def test_stream_hold_requires_live_dimensions_but_up_only_requires_same_session(monkeypatch):
    stream = ScrcpyStream("unused", control=True)
    sock = RecordingSocket()
    stream._control = ScrcpyControl(sock, stream._control_frame_size)
    stream._publish_frame(np.zeros((20, 10, 3), dtype=np.uint8))
    monkeypatch.setattr(stream, "is_decoder_alive", lambda: True)
    session = stream.control_info()["streamId"]
    cmd = dict(streamId=session, mode="down", x=3, y=4, width=10, height=20, maxMs=3500)
    with pytest.raises(ValueError):
        stream.send_touch(dict(cmd, mode="unknown"))
    with pytest.raises(ValueError):
        stream.send_touch(dict(cmd, streamId="stale"))
    with pytest.raises(RuntimeError):
        stream.send_touch(dict(cmd, width=11))
    stream.send_touch(cmd)
    monkeypatch.setattr(stream, "is_decoder_alive", lambda: False)
    with pytest.raises(RuntimeError):
        stream.send_touch(cmd)
    stream._publish_frame(np.zeros((10, 20, 3), dtype=np.uint8))
    with pytest.raises(ValueError):
        stream.send_touch(dict(streamId="stale", mode="up"))
    assert sock.packets == [touch_packet(0, 3, 4, 10, 20)]
    stream.send_touch(dict(streamId=session, mode="up"))
    assert sock.packets[-1] == touch_packet(1, 6, 2, 20, 10)


def test_blocked_up_keeps_contact_until_one_complete_retry():
    writer, reader = socket.socketpair()
    with writer, reader:
        reader.settimeout(2)
        control = ScrcpyControl(writer)
        point = (3, 4, 10, 20)
        control.hold_start(*point, 10_000)
        assert reader.recv(32, socket.MSG_WAITALL) == touch_packet(0, *point)
        writer.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, 4096)
        writer.setblocking(False)
        # Fill the actual socket buffer, then account for every byte drained.
        filled = 0
        while True:
            try:
                filled += writer.send(b"x" * 32)
            except BlockingIOError:
                break
        for _ in range(2):
            with pytest.raises(BlockingIOError):
                control.hold_end()
            assert control._pressed == point and control._failed
            assert isinstance(control._release_error, BlockingIOError)
        with pytest.raises(RuntimeError, match="restart"):
            control.hold_start(*point, 3500)
        while filled:
            chunk = reader.recv(filled)
            assert chunk and chunk == b"x" * len(chunk)
            filled -= len(chunk)
        reader.setblocking(False)
        with pytest.raises(BlockingIOError):
            reader.recv(1)
        reader.settimeout(2)
        writer.settimeout(2)
        control.hold_end()
        control.hold_end()
        assert control._pressed is None and control._release_error is None
        with pytest.raises(RuntimeError, match="restart"):
            control.hold_start(*point, 3500)
        control.close()
        assert reader.recv(64, socket.MSG_WAITALL) == touch_packet(1, *point)
        assert reader.recv(1) == b""


class LimitedWriter:
    """Forward real bytes in short writes, optionally stall at an exact offset."""

    def __init__(self, sock, remaining=None):
        self.sock = sock
        self.remaining = remaining
        self.attempts = 0

    def send(self, data):
        self.attempts += 1
        if self.remaining == 0:
            raise TimeoutError("control write stalled")
        count = self.sock.send(data[:self.remaining][:7])
        if self.remaining is not None:
            self.remaining -= count
        return count

    def shutdown(self, how):
        self.sock.shutdown(how)

    def close(self):
        self.sock.close()


def wait_for_watchdog(control):
    timer = control._hold_timer
    if timer is not None:
        timer.join(2)
        assert not timer.is_alive()


@pytest.mark.parametrize("phase", ["down", "move", "up", "watchdog"])
def test_partial_packet_forces_eof_and_never_replays_misaligned_bytes(phase):
    writer, reader = socket.socketpair()
    with writer, reader:
        reader.settimeout(2)
        point = (10, 20, 1920, 1080)
        prefix = b"" if phase == "down" else touch_packet(0, *point)
        partial = {
            "down": touch_packet(0, *point),
            "move": touch_packet(2, 30, 40, 1920, 1080),
        }.get(phase, touch_packet(1, *point))
        sock = LimitedWriter(writer, len(prefix) + 11)
        control = ScrcpyControl(sock)
        if phase == "watchdog":
            control.hold_start(*point, 100)
            wait_for_watchdog(control)
        else:
            with pytest.raises(TimeoutError, match="control write stalled"):
                if phase == "move":
                    control.send(gesture(), 1920, 1080)
                else:
                    control.hold_start(*point, 3500)
                    control.hold_end()
        assert control._failed and control._framed_broken
        assert reader.recv(128, socket.MSG_WAITALL) == prefix + partial[:11]
        assert reader.recv(1) == b""
        attempts = sock.attempts
        sock.remaining = None
        for _ in range(2):
            with pytest.raises(TimeoutError, match="control write stalled"):
                control.hold_end()
        with pytest.raises(RuntimeError, match="restart"):
            control.hold_start(*point, 3500)
        control.close()
        control.close()
        assert sock.attempts == attempts


@pytest.mark.parametrize("recover", [True, False])
def test_close_retries_aligned_up_and_reports_persistent_failure(recover):
    writer, reader = socket.socketpair()
    with writer, reader:
        reader.settimeout(2)
        point = (10, 20, 1920, 1080)
        sock = LimitedWriter(writer, 32)
        control = ScrcpyControl(sock)
        control.hold_start(*point, 3500)
        with pytest.raises(TimeoutError):
            control.hold_end()
        expected = touch_packet(0, *point)
        if recover:
            sock.remaining = None
            control.close()
            expected += touch_packet(1, *point)
        else:
            with pytest.raises(TimeoutError):
                control.close()
            with pytest.raises(TimeoutError):
                control.hold_end()
        control.close()
        assert reader.recv(128, socket.MSG_WAITALL) == expected
        assert reader.recv(1) == b""


def test_watchdog_failed_up_reaches_rust_reply_then_retries_after_rotation(monkeypatch):
    writer, reader = socket.socketpair()
    with writer, reader:
        reader.settimeout(2)
        sock = LimitedWriter(writer, 32)
        stream = ScrcpyStream("unused", control=True)
        stream._control = ScrcpyControl(sock, stream._control_frame_size)
        stream._publish_frame(np.zeros((20, 10, 3), dtype=np.uint8))
        monkeypatch.setattr(stream, "is_decoder_alive", lambda: True)
        monkeypatch.setattr(cv, "stream", stream)
        session = stream.control_info()["streamId"]
        down = dict(streamId=session, mode="down", x=3, y=4, width=10, height=20, maxMs=100)
        up = dict(streamId=session, mode="up")
        assert cv._scrcpy_touch(down) == {"ok": True}
        wait_for_watchdog(stream._control)
        assert isinstance(stream._control._release_error, TimeoutError)
        assert stream._control._pressed == (3, 4, 10, 20)
        assert cv._scrcpy_touch(up) == {"ok": False, "error": "control write stalled"}
        assert reader.recv(32, socket.MSG_WAITALL) == touch_packet(0, 3, 4, 10, 20)
        reader.setblocking(False)
        with pytest.raises(BlockingIOError):
            reader.recv(1)
        reader.settimeout(2)
        stream._publish_frame(np.zeros((10, 20, 3), dtype=np.uint8))
        sock.remaining = None
        assert cv._scrcpy_touch(up) == {"ok": True}
        assert cv._scrcpy_touch(up) == {"ok": True}
        assert stream._control._release_error is None
        next_down = dict(down, width=20, height=10)
        assert "restart the stream" in cv._scrcpy_touch(next_down)["error"]
        stream.stop()
        assert reader.recv(64, socket.MSG_WAITALL) == touch_packet(1, 6, 2, 20, 10)
        assert reader.recv(1) == b""


@pytest.mark.parametrize("release", ["up", "watchdog", "close"])
def test_stream_reprojects_release_into_latest_decoded_frame(monkeypatch, release):
    writer, reader = socket.socketpair()
    with writer, reader:
        reader.settimeout(2)
        stream = ScrcpyStream("unused", control=True)
        stream._control = ScrcpyControl(LimitedWriter(writer), stream._control_frame_size)
        assert stream._control_frame_size() is None
        stream._publish_frame(np.zeros((1080, 1920, 3), dtype=np.uint8))
        monkeypatch.setattr(stream, "is_decoder_alive", lambda: True)
        session = stream.control_info()["streamId"]
        stream.send_touch(dict(streamId=session, mode="down", x=1919, y=1079,
                               width=1920, height=1080, maxMs=250 if release == "watchdog" else 3500))
        stream._publish_frame(np.zeros((1920, 1080, 3), dtype=np.uint8))
        if release == "watchdog":
            wait_for_watchdog(stream._control)
        elif release == "up":
            stream.send_touch(dict(streamId=session, mode="up", width=1920, height=1080))
        stream.stop()
        assert reader.recv(128, socket.MSG_WAITALL) == (
            touch_packet(0, 1919, 1079, 1920, 1080) + touch_packet(1, 1079, 1918, 1080, 1920)
        )
        assert reader.recv(1) == b""


class RotatingOnUpWriter(LimitedWriter):
    """Trigger a callback while the first UP packet is in flight."""

    def __init__(self, sock, on_up_send, remaining=None):
        super().__init__(sock, remaining=remaining)
        self._on_up_send = on_up_send
        self._fired = False
        self._bytes_sent = 0

    def send(self, data):
        count = super().send(data)
        self._bytes_sent += count
        # First 32 bytes are DOWN; rotate mid-flight while the first UP is writing.
        if not self._fired and self._bytes_sent > 32:
            self._fired = True
            self._on_up_send()
        return count


@pytest.mark.parametrize("release", ["up", "watchdog", "close"])
def test_rotation_during_in_flight_up_sends_compensating_up(monkeypatch, release):
    writer, reader = socket.socketpair()
    with writer, reader:
        reader.settimeout(2)
        stream = ScrcpyStream("unused", control=True)
        sock = RotatingOnUpWriter(
            writer,
            lambda: stream._publish_frame(np.zeros((1920, 1080, 3), dtype=np.uint8)),
        )
        stream._control = ScrcpyControl(sock, stream._control_frame_size)
        stream._publish_frame(np.zeros((1080, 1920, 3), dtype=np.uint8))
        monkeypatch.setattr(stream, "is_decoder_alive", lambda: True)
        session = stream.control_info()["streamId"]
        stream.send_touch(dict(streamId=session, mode="down", x=1919, y=1079,
                               width=1920, height=1080, maxMs=200 if release == "watchdog" else 3500))
        if release == "watchdog":
            wait_for_watchdog(stream._control)
        elif release == "up":
            stream.send_touch(dict(streamId=session, mode="up", width=1920, height=1080))
        stream.stop()
        assert reader.recv(128, socket.MSG_WAITALL) == (
            touch_packet(0, 1919, 1079, 1920, 1080)
            + touch_packet(1, 1919, 1079, 1920, 1080)
            + touch_packet(1, 1079, 1918, 1080, 1920)
        )
        assert reader.recv(1) == b""


def test_continuous_rotation_during_up_is_bounded_and_preserves_contact():
    writer, reader = socket.socketpair()
    with writer, reader:
        reader.settimeout(2)
        sizes = iter([(1920, 1080), (1080, 1920), (1920, 1080), (1080, 1920),
                      (1920, 1080), (1080, 1920), (1920, 1080), (1080, 1920)])
        control = ScrcpyControl(LimitedWriter(writer), lambda: next(sizes, (1080, 1920)))
        control.hold_start(100, 200, 1920, 1080, 3500)
        with pytest.raises(OSError, match="kept changing"):
            control.hold_end()
        assert control._pressed == (100, 200, 1920, 1080)
        assert control._failed and isinstance(control._release_error, OSError)
        # Once dimensions stabilize, close() finishes the compensating UP cleanly.
        control.close()
        packets = reader.recv(256, socket.MSG_WAITALL)
        assert len(packets) == 32 * 6  # 1 DOWN + 4 rotating UPs + 1 stabilized close UP
        assert packets[:32] == touch_packet(0, 100, 200, 1920, 1080)
        assert packets[-32:] == touch_packet(1, 56, 355, 1080, 1920)
        assert reader.recv(1) == b""
