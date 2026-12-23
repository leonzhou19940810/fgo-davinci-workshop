"""Console-free child processes and frozen-runtime isolation on Windows."""

from contextlib import contextmanager
import ctypes
import os
import subprocess
import sys
import threading


_dll_lock = threading.Lock()


def hidden_process_options() -> dict:
    if sys.platform == "win32":
        return {"creationflags": subprocess.CREATE_NO_WINDOW}
    return {}


def clean_external_env() -> dict[str, str]:
    env = os.environ.copy()
    for key in ("DYLD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH", "LD_LIBRARY_PATH"):
        original = env.pop(f"{key}_ORIG", None)
        if original is None:
            env.pop(key, None)
        else:
            env[key] = original
    bundle = getattr(sys, "_MEIPASS", None)
    if sys.platform == "win32" and bundle:
        root = os.path.normcase(os.path.abspath(bundle))
        env["PATH"] = os.pathsep.join(
            part for part in env.get("PATH", "").split(os.pathsep)
            if not (os.path.normcase(os.path.abspath(part)) == root
                    or os.path.normcase(os.path.abspath(part)).startswith(root + os.sep))
        )
    return env


def _get_dll_directory() -> str:
    api = ctypes.windll.kernel32.GetDllDirectoryW
    length = api(0, None)
    buffer = ctypes.create_unicode_buffer(length + 1)
    api(len(buffer), buffer)
    return buffer.value


def _set_dll_directory(directory: str | None) -> None:
    api = ctypes.windll.kernel32.SetDllDirectoryW
    api.argtypes = [ctypes.c_wchar_p]
    if not api(directory):
        raise ctypes.WinError()


@contextmanager
def external_process_scope():
    # Only external tools (ADB) need the host DLL search path. OCR workers
    # must retain the frozen runtime's DLL directory. Restore it when this
    # scope exits, including when the external process fails.
    if sys.platform != "win32" or not getattr(sys, "frozen", False):
        yield
        return
    with _dll_lock:
        previous = _get_dll_directory()
        _set_dll_directory(None)
        try:
            yield
        finally:
            _set_dll_directory(previous or None)


def can_stage_ocr_worker() -> bool:
    """Only overlap workers when the host reports adequate memory."""
    gib = 1 << 30
    try:
        if sys.platform == "win32":
            class MemoryStatus(ctypes.Structure):
                _fields_ = [("size", ctypes.c_uint32), ("load", ctypes.c_uint32),
                            ("total", ctypes.c_uint64), ("available", ctypes.c_uint64),
                            ("rest", ctypes.c_uint64 * 5)]
            info = MemoryStatus()
            info.size = ctypes.sizeof(info)
            if not ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(info)):
                return False
            return info.total >= 8 * gib and info.available >= 2 * gib
        if sys.platform == "darwin":
            libc = ctypes.CDLL(None)
            total = ctypes.c_uint64()
            size = ctypes.c_size_t(ctypes.sizeof(total))
            if libc.sysctlbyname(b"hw.memsize", ctypes.byref(total), ctypes.byref(size), None, 0):
                return False
            # macOS can report a zero process budget on unrestricted desktops.
            # Kernel pressure accounts for reclaimable pages and compression.
            pressure = ctypes.c_int()
            size = ctypes.c_size_t(ctypes.sizeof(pressure))
            if libc.sysctlbyname(b"kern.memorystatus_vm_pressure_level", ctypes.byref(pressure),
                                 ctypes.byref(size), None, 0):
                return False
            return total.value >= 8 * gib and pressure.value == 1
        return (os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE") >= 8 * gib
                and os.sysconf("SC_AVPHYS_PAGES") * os.sysconf("SC_PAGE_SIZE") >= 2 * gib)
    except (AttributeError, OSError, ValueError):
        return False
