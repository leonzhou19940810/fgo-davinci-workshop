"""Recognition state shared by the REPL and image readers."""

import hashlib
import json
import os
import sys
from functools import lru_cache
from typing import Any, Callable, Optional

import cv2
import numpy as np

from mash_cv.digit_classifier import get_digit_classifier
from mash_cv.host.io import read_image
from mash_cv.sequence_classifier import get_sequence_classifier
from mash_cv.support_layout import SUPPORT_ROW_ANCHOR_REGION


templates: dict[str, np.ndarray] = {}
# Per-template alpha mask. Only populated for templates whose source PNG has a
# non-fully-opaque alpha channel (e.g. ``icon_mlb_mark``, ``icon_grand_bond_ce``,
# ``icon_grand_bond_ce_np``). When present, ``_score_template_region`` passes
# the mask to ``cv2.matchTemplate`` so transparent corners no longer count as
# black pixels — that mismatch otherwise sinks the MLB-star score whenever the
# star sits on a busy / non-dark background (e.g. character art).
template_masks: dict[str, np.ndarray] = {}
static_template_keys: set[str] = set()
# Last directory passed to ``_load_templates``. Used by ``_ensure_icon_color_sigs``
# to re-read RGBA icons with their alpha mask preserved.
templates_dir: Optional[str] = None
template_dirs: list[str] = []
# Exact source for each loaded key, including keyPrefix namespaces. Diagnostic
# export must use the loader's mapping rather than rebuilding a path from a key.
_template_source_paths: dict[str, str] = {}
config: dict = {"screens": {}}
_servant_catalog_cache: Optional[list[dict]] = None

# Per-suit BGR signature: mean color of the opaque template pixels.
# Populated by ``_ensure_icon_color_sigs`` from the RGBA icon PNGs and
# consumed by ``_classify_suit_in_slot``. Cosine similarity against the
# slot's saturation-weighted mean BGR picks the suit.
_icon_color_sig: dict[str, np.ndarray] = {}


DIGIT_RECOGNITION_MODES = frozenset(("disabled", "enabled", "shadow"))
_digit_recognition_mode = "disabled"
_sequence_recognition_mode = "disabled"


class DigitRecognitionMismatch(RuntimeError):
    """Raised when shadow inference disagrees with the legacy reader."""


def _set_digit_recognition_mode(mode: str) -> dict:
    global _digit_recognition_mode
    normalized = str(mode).strip().lower()
    if normalized not in DIGIT_RECOGNITION_MODES:
        return {"ok": False, "error": f"unsupported digit recognition mode: {mode}"}
    if normalized != "disabled":
        try:
            get_digit_classifier()
        except Exception as exc:  # noqa: BLE001
            return {"ok": False, "error": f"failed to load digit classifier: {exc}"}
    _digit_recognition_mode = normalized
    return {"ok": True, "mode": normalized}


def _set_sequence_recognition_mode(mode: str) -> dict:
    global _sequence_recognition_mode
    normalized = str(mode).strip().lower()
    if normalized not in DIGIT_RECOGNITION_MODES:
        return {"ok": False, "error": f"unsupported sequence recognition mode: {mode}"}
    if normalized != "disabled":
        try:
            get_sequence_classifier()
        except Exception as exc:  # noqa: BLE001
            return {"ok": False, "error": f"failed to load sequence classifier: {exc}"}
    _sequence_recognition_mode = normalized
    return {"ok": True, "mode": normalized}


DEFAULT_REGION = {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0}


# Diagnostics identify the protocol entry file even when a domain collects them.
_CV_FILE = os.path.join(os.path.dirname(__file__), "cv.py")


def _cv_code_fingerprint() -> str:
    try:
        with open(_CV_FILE, "rb") as fh:
            return hashlib.sha256(fh.read()).hexdigest()[:12]
    except OSError:
        return "unknown"


def _support_diagnostics_meta() -> dict:
    return {
        "cvFile": _CV_FILE,
        "cvFingerprint": _cv_code_fingerprint(),
        "supportSkillContourSplit": True,
        "supportRowAnchorSearchRegion": dict(SUPPORT_ROW_ANCHOR_REGION),
    }


def _template_path_for_key(template_key: str) -> Optional[str]:
    if not template_dirs:
        return None
    key = str(template_key).replace("\\", "/").strip("/")
    if not key or key.startswith(".") or "/../" in f"/{key}/":
        return None
    for directory in reversed(template_dirs):
        path = os.path.normpath(os.path.join(directory, f"{key}.png"))
        root = os.path.abspath(directory)
        full = os.path.abspath(path)
        if os.path.commonpath([root, full]) != root:
            continue
        if os.path.isfile(full):
            return full
    return None


def _template_source_path_for_key(template_key: str) -> Optional[str]:
    """Locate diagnostic source files without confusing logical keys with paths."""
    return _template_source_paths.get(template_key) or _template_path_for_key(template_key)


def _template_load_error(
    template_key: Optional[str] = None,
    template_path: Optional[str] = None,
) -> dict:
    target = template_key or template_path or "unknown"
    detail = f"template load failed: {target}"
    if template_key and template_path:
        detail += f" ({template_path})"
    result = {"errorCode": "template_load_failed", "error": detail}
    if template_key is not None:
        result["templateKey"] = template_key
    if template_path is not None:
        result["templatePath"] = template_path
    return result


class TemplateLoadError(RuntimeError):
    """A template required by the current runtime request cannot be loaded."""

    def __init__(self, template_key: Optional[str] = None, template_path: Optional[str] = None):
        self.response = _template_load_error(template_key, template_path)
        super().__init__(self.response["error"])


def _read_template_image(
    path: str,
    flags: int = cv2.IMREAD_UNCHANGED,
    template_key: Optional[str] = None,
) -> np.ndarray:
    """Read a selected template. Missing/corrupt templates always fail."""
    image = read_image(path, flags)
    if image is None:
        raise TemplateLoadError(template_key, path)
    return image


def _available_template_key(*keys: str) -> str:
    """Resolve an explicitly supported alias before loading the selected key."""
    return next((key for key in keys if key in templates or _template_path_for_key(key)), keys[0])


def _get_template(template_key: str) -> np.ndarray:
    tmpl = templates.get(template_key)
    if tmpl is not None:
        return tmpl
    path = _template_path_for_key(template_key)
    if path is None:
        raise TemplateLoadError(template_key)
    gray, mask = _read_template_png(path, template_key)
    _template_source_paths[template_key] = path
    templates[template_key] = gray
    if mask is not None:
        template_masks[template_key] = mask
    static_template_keys.add(template_key)
    return gray


def _servants_json_path() -> Optional[str]:
    env_path = os.environ.get("MASH_CV_SERVANTS_JSON_PATH")
    if env_path and os.path.isfile(env_path):
        return env_path
    return None


def _load_servant_catalog() -> list[dict]:
    global _servant_catalog_cache
    if _servant_catalog_cache is not None:
        return _servant_catalog_cache
    path = _servants_json_path()
    if not path:
        _servant_catalog_cache = []
        return _servant_catalog_cache
    try:
        with open(path, "r", encoding="utf-8") as f:
            loaded = json.load(f)
    except Exception as exc:  # noqa: BLE001
        print(f"[mash-cv] failed to load servants.json: {exc}", file=sys.stderr)
        _servant_catalog_cache = []
        return _servant_catalog_cache
    _servant_catalog_cache = loaded if isinstance(loaded, list) else []
    return _servant_catalog_cache


@lru_cache(maxsize=1)
def _load_bond_identity_aliases() -> dict[tuple[int, int], list[str]]:
    path = os.path.join(os.path.dirname(__file__), "assets", "servant_identity_aliases.json")
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError) as exc:
        print(f"[mash-cv] failed to load servant identity aliases: {exc}", file=sys.stderr)
        return {}
    if not isinstance(data, dict) or data.get("schemaVersion") != 1:
        return {}
    entries = data.get("entries")
    if not isinstance(entries, list):
        return {}
    aliases: dict[tuple[int, int], list[str]] = {}
    for entry in entries:
        if not isinstance(entry, dict):
            continue
        identity = (entry.get("collectionNo"), entry.get("atlasId"))
        if any(type(value) is not int or value <= 0 for value in identity):
            continue
        names = entry.get("cnNames")
        if not isinstance(names, list):
            continue
        target = aliases.setdefault(identity, [])
        for name in names:
            if isinstance(name, str) and name.strip() and name.strip() not in target:
                target.append(name.strip())
    return aliases


# ---------------------------------------------------------------------------
# Support-select OCR detector
# ---------------------------------------------------------------------------

# Lazy proxy to a disposable OCR worker. RapidOCR/ONNX is never imported in
# this long-running process; recycling the worker releases its native arenas.
_ocr_engine: Any = None

# Active game server. Drives which OCR model `_get_ocr()` pins.
# Updated by the `set_server` REPL command (sent by the Rust side after
# `load_templates` / `load_config`). Defaults to "JP" so older Rust
# binaries that don't issue `set_server` keep their original behaviour.
_current_server: str = "JP"


def _set_server(server: str) -> dict:
    """REPL handler for ``{"cmd":"set_server","server":"JP"|"CN"|"TW"}``.

    Normalizes the value, drops the cached OCR engine so the next
    ``find_supports`` rebuilds against the matching rec model, and
    returns the resolved server in the response so the Rust side can log
    what stuck. Unknown values are coerced to ``"JP"`` rather than
    erroring — keeping the sidecar boot-resilient against a future Rust
    binary sending a server token this build doesn't know about.
    """
    global _current_server, _ocr_engine
    requested = (server or "").strip().upper()
    resolved = requested if requested in ("JP", "CN", "TW") else "JP"
    changed = resolved != _current_server
    _current_server = resolved
    if changed:
        close = getattr(_ocr_engine, "close", None)
        if callable(close):
            close("server-changed")
        _ocr_engine = None
    print(
        f"[mash-cv] set_server -> {resolved} (requested={requested!r}, "
        f"ocr_reset={changed})",
        file=sys.stderr,
    )
    return {"ok": True, "server": resolved, "ocrReset": changed}


def _release_ocr(reason: str = "released") -> dict:
    """Stop the disposable OCR worker while keeping stream/template state."""
    global _ocr_engine
    worker = _ocr_engine
    _ocr_engine = None
    close = getattr(worker, "close", None)
    if callable(close):
        close(reason)
        return {"ok": True, "released": True}
    return {"ok": True, "released": False}


def _get_ocr() -> Optional[Any]:
    """Return a lazy RapidOCR-compatible proxy backed by a child process."""
    global _ocr_engine
    if _ocr_engine is not None:
        return _ocr_engine
    from mash_cv.ocr_client import OcrWorkerClient

    _ocr_engine = OcrWorkerClient(_current_server)
    return _ocr_engine


# The REPL supplies the region reader during package initialization. All
# readers use this entry point and the same lazy worker above.
_ocr_region: Callable[..., dict]


# ---------------------------------------------------------------------------
# Template / config loading
# ---------------------------------------------------------------------------


def _normalize_template_key_prefix(prefix: str) -> str:
    prefix = str(prefix or "").replace("\\", "/").strip("/")
    return f"{prefix}/" if prefix else ""


def _load_templates(directory: str, append: bool = False, key_prefix: str = "") -> dict:
    global templates_dir
    key_prefix = _normalize_template_key_prefix(key_prefix)
    if not append:
        templates.clear()
        template_masks.clear()
        static_template_keys.clear()
        template_dirs.clear()
        _template_source_paths.clear()
        _icon_color_sig.clear()
    count = 0
    if not os.path.isdir(directory):
        raise TemplateLoadError(template_path=directory)
    directory = os.path.abspath(directory)
    for root, _, files in os.walk(directory):
        for fname in files:
            if not fname.lower().endswith(".png"):
                continue
            path = os.path.join(root, fname)
            relative = os.path.relpath(path, directory).replace(os.sep, "/")
            key = f"{key_prefix}{os.path.splitext(relative)[0]}"
            gray, mask = _read_template_png(path, key)
            _template_source_paths[key] = path
            templates[key] = gray
            if mask is not None:
                template_masks[key] = mask
            else:
                template_masks.pop(key, None)
            static_template_keys.add(key)
            count += 1
    templates_dir = directory
    if directory in template_dirs:
        template_dirs.remove(directory)
    template_dirs.append(directory)
    response = {"ok": True, "count": count}
    if append:
        response["append"] = True
    if key_prefix:
        response["keyPrefix"] = key_prefix
    return response


def _read_template_png(
    path: str, template_key: Optional[str] = None,
) -> tuple[np.ndarray, Optional[np.ndarray]]:
    """Load a template PNG into a (grayscale, alpha_mask) pair.

    The mask is returned only when the PNG's alpha channel has at least one
    non-fully-opaque pixel — fully opaque alpha is equivalent to no mask, so
    we save the memory and let callers run the cheaper unmasked path. The
    grayscale matrix is BGR→GRAY of the colour channels (alpha is **not**
    pre-multiplied into the gray, since pre-multiplication onto black is
    exactly the bug we are working around — the transparent corners would
    otherwise be baked into the template and dragged the score down for any
    on-screen instance whose surroundings were not also black).
    """
    raw = _read_template_image(path, cv2.IMREAD_UNCHANGED, template_key)
    if raw.ndim == 2:
        return raw, None
    if raw.ndim != 3:
        raise TemplateLoadError(template_key, path)
    if raw.shape[2] == 4:
        bgr = raw[:, :, :3]
        alpha = raw[:, :, 3]
        gray = cv2.cvtColor(bgr, cv2.COLOR_BGR2GRAY)
        mask = alpha if (alpha < 255).any() else None
        return gray, mask
    if raw.shape[2] == 3:
        return cv2.cvtColor(raw, cv2.COLOR_BGR2GRAY), None
    raise TemplateLoadError(template_key, path)


def _deep_merge_dict(base: dict, override: dict) -> dict:
    merged = dict(base)
    for key, value in override.items():
        existing = merged.get(key)
        if isinstance(existing, dict) and isinstance(value, dict):
            merged[key] = _deep_merge_dict(existing, value)
        else:
            merged[key] = value
    return merged


def _load_config(path: str, merge: bool = False) -> dict:
    global config
    try:
        with open(path, "r", encoding="utf-8") as f:
            loaded = json.load(f)
    except Exception as exc:
        return {"ok": False, "error": f"failed to load config: {exc}"}
    if merge:
        config = _deep_merge_dict(config, loaded)
    else:
        config = loaded
    screens = len(config.get("screens", {}))
    response = {"ok": True, "screens": screens}
    if merge:
        response["merge"] = True
    return response
