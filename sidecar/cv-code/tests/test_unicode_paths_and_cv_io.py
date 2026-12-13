"""Guard against raw cv2.imread calls that break on Unicode Windows paths."""
from __future__ import annotations

import re
import shutil
from pathlib import Path

import cv2

from mash_cv.cn_free_quest import _template
from mash_cv.cn_story_quest import _cn_map_next_mask
from mash_cv.host.io import read_image


MASH_CV_DIR = Path(__file__).resolve().parents[1] / "mash_cv"
ASSETS_DIR = MASH_CV_DIR / "assets"


def test_no_production_python_module_calls_raw_cv2_imread():
    """Every production image load must go through mash_cv.host.io.read_image
    so Chinese/Unicode Windows user directories never fail with empty imread."""
    offenders: list[str] = []
    for py_file in sorted(MASH_CV_DIR.rglob("*.py")):
        text = py_file.read_text(encoding="utf-8")
        for lineno, line in enumerate(text.splitlines(), start=1):
            stripped = line.lstrip()
            if stripped.startswith("#"):
                continue
            if re.search(r"\bcv2\.imread\s*\(", line):
                rel = py_file.relative_to(MASH_CV_DIR.parent).as_posix()
                offenders.append(f"{rel}:{lineno}: {stripped}")
    assert not offenders, (
        "Direct cv2.imread() breaks on Unicode Windows paths; use mash_cv.host.io.read_image:\n"
        + "\n".join(offenders)
    )


def test_bundled_cn_quest_templates_load_cleanly_including_unicode_paths(tmp_path: Path):
    # Verify real bundled templates load cleanly through their production loaders.
    for name in ("arrow", "infinity", "crystal"):
        img = _template(name)
        assert img is not None and img.size > 0
    mask = _cn_map_next_mask()
    assert mask is not None and mask.ndim == 2 and mask.size > 0

    # Simulate a Chinese Windows install path (e.g. C:\\Users\\张三\\达·芬奇工房\\...)
    unicode_dir = tmp_path / "中文用户目录" / "达·芬奇工房" / "cn_free_quest"
    unicode_dir.mkdir(parents=True)
    for src in (
        ASSETS_DIR / "cn_free_quest" / "arrow.png",
        ASSETS_DIR / "cn_free_quest" / "infinity.png",
        ASSETS_DIR / "cn_free_quest" / "crystal.png",
        ASSETS_DIR / "cn_map_next_mask.png",
    ):
        dst = unicode_dir / src.name
        shutil.copy2(src, dst)
        flags = cv2.IMREAD_GRAYSCALE if src.name == "cn_map_next_mask.png" else cv2.IMREAD_COLOR
        decoded = read_image(str(dst), flags)
        assert decoded is not None and decoded.size > 0, f"failed to decode {dst}"
