"""Regression tests for scripts/shared/slim-assets-pack.py."""

from __future__ import annotations

import importlib.util
import io
import json
from pathlib import Path
import sys
import zipfile

import cv2
import numpy as np
from PIL import Image
import pytest

from mash_cv import battle_layout, command_codes, support_ce, team_verification


REPO_ROOT = Path(__file__).resolve().parents[3]
SCRIPT_PATH = REPO_ROOT / "scripts" / "shared" / "slim-assets-pack.py"


def _load_module():
    spec = importlib.util.spec_from_file_location("slim_assets_pack", SCRIPT_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def _encode_png(rgba: np.ndarray) -> bytes:
    buf = io.BytesIO()
    Image.fromarray(rgba, mode="RGBA").save(buf, format="PNG")
    return buf.getvalue()


def _make_textured_rgba(h: int, w: int, *, transparent_corners: bool = True, opaque_only: bool = False) -> np.ndarray:
    """Create smooth illustration-like RGBA artwork (gradients + shapes + dark transparent bg)."""
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    nx, ny = xx / max(1, w - 1), yy / max(1, h - 1)
    r = np.clip(45 + 170 * nx + 25 * np.sin(ny * 8.0), 0, 255).astype(np.uint8)
    g = np.clip(55 + 150 * ny + 25 * np.cos(nx * 6.0), 0, 255).astype(np.uint8)
    b = np.clip(90 + 110 * (1.0 - nx) + 30 * np.sin((nx + ny) * 5.0), 0, 255).astype(np.uint8)
    cv2.circle(r, (w // 2, h // 3), max(4, min(h, w) // 6), 235, -1)
    cv2.circle(g, (w // 2, h // 3), max(4, min(h, w) // 6), 195, -1)
    cv2.circle(b, (w // 2, h // 3), max(4, min(h, w) // 6), 180, -1)
    cv2.rectangle(r, (w // 4, h // 2), (3 * w // 4, 3 * h // 4), 70, -1)
    cv2.rectangle(g, (w // 4, h // 2), (3 * w // 4, 3 * h // 4), 105, -1)
    cv2.rectangle(b, (w // 4, h // 2), (3 * w // 4, 3 * h // 4), 190, -1)
    a = np.full((h, w), 255, dtype=np.uint8)
    if transparent_corners and not opaque_only:
        dist = np.hypot(xx - w / 2.0, yy - h / 2.0)
        a[dist > min(h, w) * 0.44] = 0
        # Add thin semi-transparent halo to verify alpha==0 pixels never leak to alpha=1.
        halo = (dist > min(h, w) * 0.42) & (dist <= min(h, w) * 0.44)
        a[halo] = 2
        r[a == 0] = 28
        g[a == 0] = 24
        b[a == 0] = 32
    return np.stack([r, g, b, a], axis=-1)


def _make_high_entropy_noise_rgba(h: int, w: int) -> np.ndarray:
    rng = np.random.default_rng(7)
    rgb = rng.integers(0, 256, size=(h, w, 3), dtype=np.uint8)
    a = np.full((h, w, 1), 255, dtype=np.uint8)
    return np.concatenate([rgb, a], axis=-1)


def test_slim_pack_guard_constants_match_production_cv_modules():
    """Lock slim-assets-pack.py crops/scales to mash_cv production constants."""
    mod = _load_module()
    assert mod.CE_TEMPLATE_TOP_CROP == support_ce.CE_TEMPLATE_TOP_CROP
    assert mod.CE_TEMPLATE_BOTTOM_CROP == support_ce.CE_TEMPLATE_BOTTOM_CROP
    assert mod.CE_TEMPLATE_RIGHT_CROP == support_ce.CE_TEMPLATE_RIGHT_CROP
    assert mod.CE_ICON_W_FRAC == support_ce.CE_ICON_W_FRAC
    assert mod.CE_ICON_H_FRAC == support_ce.CE_ICON_H_FRAC
    assert mod.CE_OCCLUSION_CENTER_LEFT_CROP_PX == support_ce.CE_OCCLUSION_CENTER_LEFT_CROP_PX
    assert mod.CE_OCCLUSION_CENTER_RIGHT_CROP_PX == support_ce.CE_OCCLUSION_CENTER_RIGHT_CROP_PX
    assert mod.CE_OCCLUSION_TOP_RIGHT_LEFT_CROP_PX == support_ce.CE_OCCLUSION_TOP_RIGHT_LEFT_CROP_PX
    assert mod.CE_OCCLUSION_TOP_RIGHT_BOTTOM_CROP_PX == support_ce.CE_OCCLUSION_TOP_RIGHT_BOTTOM_CROP_PX
    assert mod.CE_FULL_ARTWORK_OCCLUSIONS == support_ce.CE_FULL_ARTWORK_OCCLUSIONS
    assert mod.COMMAND_CODE_ICON_WIDTHS == command_codes.ICON_WIDTHS
    assert mod.FACE_CROP_REL_H == battle_layout.FACE_CROP_REL_H
    assert mod.FACE_FALLBACK_CROP_REL_Y0 == battle_layout.FACE_FALLBACK_CROP_REL_Y0
    assert mod.FACE_FALLBACK_CROP_REL_Y1 == battle_layout.FACE_FALLBACK_CROP_REL_Y1
    assert mod.FACE_RESIZE_CARD_REL == battle_layout.FACE_RESIZE_CARD_REL
    assert mod.FACE_FALLBACK_RESIZE_CARD_REL == battle_layout.FACE_FALLBACK_RESIZE_CARD_REL
    assert mod.TEAM_SLOT_WIDTH_FRAC == team_verification.SLOT_WIDTH


def test_slim_png_preserves_alpha4_exact_zero_alpha_and_transparent_rgb():
    mod = _load_module()

    orig_rgba = _make_textured_rgba(256, 256, transparent_corners=True)
    card_raw = _encode_png(orig_rgba)
    card_res = mod.slim_png_bytes("servants/312/card_servant_1.png", card_raw)
    assert card_res.compressed is True
    assert card_res.out_size < card_res.orig_size
    assert card_res.ncc >= mod.DEFAULT_MIN_GRAY_NCC
    decoded = cv2.imdecode(np.frombuffer(card_res.data, np.uint8), cv2.IMREAD_UNCHANGED)
    assert decoded is not None and decoded.shape == (256, 256, 4)
    orig_zero = orig_rgba[:, :, 3] == 0
    cand_zero = decoded[:, :, 3] == 0
    assert orig_zero.any()
    # Exact alpha==0 mask preserved 100% (no leak to alpha==1) and dark RGB preserved.
    assert np.array_equal(orig_zero, cand_zero)
    assert float(decoded[cand_zero, :3].mean()) < 80.0

    # Command code with transparency keeps 4-channel BGRA across all ICON_WIDTHS.
    cc_raw = _encode_png(_make_textured_rgba(128, 128, transparent_corners=True))
    cc_res = mod.slim_png_bytes("icons/command-codes/cn/8400010.png", cc_raw)
    assert cc_res.compressed is True
    cc_cv = cv2.imdecode(np.frombuffer(cc_res.data, np.uint8), cv2.IMREAD_UNCHANGED)
    assert cc_cv is not None and cc_cv.shape == (128, 128, 4)

    # Fully opaque command code MUST keep 4-channel BGRA (fallback if palette drops tRNS).
    cc_opaque_raw = _encode_png(_make_textured_rgba(128, 128, opaque_only=True))
    cc_opaque_res = mod.slim_png_bytes("icons/command-codes/cn/8400099.png", cc_opaque_raw)
    cc_opaque_cv = cv2.imdecode(np.frombuffer(cc_opaque_res.data, np.uint8), cv2.IMREAD_UNCHANGED)
    assert cc_opaque_cv is not None and cc_opaque_cv.shape == (128, 128, 4)
    if not cc_opaque_res.compressed:
        assert cc_opaque_res.fallback_reason == "lost_alpha4"


def test_build_slim_assets_zip_cross_platform_deterministic_and_path_safe(tmp_path: Path):
    mod = _load_module()

    in_zip = tmp_path / "base-v24.zip"
    version_json = json.dumps({"version": 24}).encode("utf-8")
    catalog_json = json.dumps({"servants": [1, 312]}, ensure_ascii=False).encode("utf-8")
    files = {
        "assets-version.json": version_json,
        "catalogs/servants-cn.json": catalog_json,
        "servants/312/card_servant_1.png": _encode_png(_make_textured_rgba(256, 256, transparent_corners=True)),
        "servants/312/narrow_servant_1.png": _encode_png(_make_textured_rgba(375, 148, transparent_corners=True)),
        "servants/312/face_servant_1.png": _encode_png(_make_textured_rgba(128, 128, opaque_only=True)),
        "ces/1893/card_ce.png": _encode_png(_make_textured_rgba(68, 150, opaque_only=True)),
        "icons/command-codes/cn/8400010.png": _encode_png(_make_textured_rgba(128, 128, transparent_corners=True)),
    }
    with zipfile.ZipFile(in_zip, "w", compression=zipfile.ZIP_DEFLATED) as z:
        for name, data in files.items():
            z.writestr(name, data)

    out1 = tmp_path / "slim-1.zip"
    out2 = tmp_path / "slim-2.zip"
    rep1 = tmp_path / "slim-1.report.json"

    # Reject path collisions upfront (including case-folded aliases on macOS/Windows).
    with pytest.raises(ValueError):
        mod.build_slim_assets_zip(in_zip, in_zip, workers=1)
    with pytest.raises(ValueError):
        mod.build_slim_assets_zip(in_zip, out1, report_path=out1, workers=1)
    with pytest.raises(ValueError):
        mod.build_slim_assets_zip(in_zip, out1, report_path=in_zip, workers=1)
    with pytest.raises(ValueError):
        mod.build_slim_assets_zip(in_zip, out1, report_path=tmp_path / "BASE-V24.ZIP", workers=1)
    with pytest.raises(ValueError):
        mod.build_slim_assets_zip(in_zip, out1, report_path=tmp_path / "SLIM-1.ZIP", workers=1)

    # Input named `<output>.tmp` MUST NOT be deleted or harmed.
    tmp_named_in = tmp_path / "slim-from-tmp.zip.tmp"
    tmp_named_in.write_bytes(in_zip.read_bytes())
    out_from_tmp = tmp_path / "slim-from-tmp.zip"
    mod.build_slim_assets_zip(tmp_named_in, out_from_tmp, workers=1)
    assert tmp_named_in.is_file() and out_from_tmp.is_file()

    r1 = mod.build_slim_assets_zip(in_zip, out1, report_path=rep1, workers=1)
    r2 = mod.build_slim_assets_zip(in_zip, out2, workers=1)

    assert r1["sha256"] == r2["sha256"]
    assert out1.read_bytes() == out2.read_bytes()
    assert r1["assetsVersion"] == 24
    assert r1["totalFiles"] == len(files)
    assert r1["pngCompressed"] >= 4
    assert r1["outputZipBytes"] < r1["inputZipBytes"]
    assert rep1.is_file()
    # LF-only line endings in companion .sha256 file across all platforms.
    sha_bytes = Path(r1["sha256File"]).read_bytes()
    assert b"\r\n" not in sha_bytes and sha_bytes.endswith(b"\n")

    with zipfile.ZipFile(out1, "r") as z:
        assert z.read("assets-version.json") == version_json
        assert z.read("catalogs/servants-cn.json") == catalog_json
        assert sorted(z.namelist()) == sorted(files.keys())
        # Cross-platform ZipInfo headers must be pinned identically (Unix create_system=3).
        for info in z.infolist():
            assert info.create_system == mod.FIXED_ZIP_CREATE_SYSTEM
            assert info.date_time == mod.FIXED_ZIP_DATE_TIME
            assert info.flag_bits == 0


def test_slim_png_gracefully_falls_back_on_noise_empty_and_16bit_pngs():
    mod = _load_module()

    noise_raw = _encode_png(_make_high_entropy_noise_rgba(128, 128))
    res = mod.slim_png_bytes("servants/1/face_servant_1.png", noise_raw)
    assert res.compressed is False
    assert res.data == noise_raw
    assert res.fallback_reason in {"gray_ncc_low", "face_bond_ncc_low", "not_smaller"}

    # Empty PNG bytes never crash the builder.
    empty_res = mod.slim_png_bytes("servants/1/empty.png", b"")
    assert empty_res.compressed is False
    assert empty_res.fallback_reason == "empty_png"

    # 16-bit PNG falls back safely to original bytes without OpenCV exception.
    img16 = np.full((64, 64), 40000, dtype=np.uint16)
    ok, enc16 = cv2.imencode(".png", img16)
    assert ok
    raw16 = enc16.tobytes()
    res16 = mod.slim_png_bytes("icons/items/raw16.png", raw16)
    assert res16.compressed is False
    assert res16.data == raw16
    assert res16.fallback_reason is not None and res16.fallback_reason.startswith("unsupported_dtype")
