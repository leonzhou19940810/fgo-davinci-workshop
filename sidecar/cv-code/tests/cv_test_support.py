"""Shared fixtures/helpers for the split CV regression domains.

The reset fixture is explicitly imported by those modules only; existing
unrelated tests retain their original fixture scope.
"""

import json
import os
import subprocess
import sys
from pathlib import Path
import cv2
import numpy as np
import pytest
import mash_cv
from mash_cv.cv import TemplateLoadError


@pytest.fixture(autouse=True)
def _clear_state():
    """Reset global template + config state between tests."""
    mash_cv.templates.clear()
    mash_cv._set_config({"screens": {}})
    mash_cv._face_cache.clear()
    mash_cv._icon_color_sig.clear()
    from mash_cv import cv as _cv_module
    _cv_module._release_ocr()
    _cv_module._current_server = "JP"
    _cv_module._ce_template_cache.clear()
    _cv_module._servant_catalog_cache = None
    _cv_module.static_template_keys.clear()
    _cv_module.template_dirs.clear()
    _cv_module._template_source_paths.clear()
    _cv_module.templates_dir = None
    yield
    mash_cv.templates.clear()
    mash_cv._set_config({"screens": {}})
    mash_cv._face_cache.clear()
    mash_cv._icon_color_sig.clear()
    _cv_module._ce_template_cache.clear()
    _cv_module._servant_catalog_cache = None
    _cv_module.static_template_keys.clear()
    _cv_module.template_dirs.clear()
    _cv_module._template_source_paths.clear()
    _cv_module.templates_dir = None
    _cv_module._release_ocr()
    _cv_module._current_server = "JP"


def _make_bgr_image(width: int, height: int, bgr=(0, 0, 0)) -> np.ndarray:
    img = np.zeros((height, width, 3), dtype=np.uint8)
    img[:] = bgr
    return img


def _save_image(img: np.ndarray, path: str):
    cv2.imwrite(path, img)


def _gradient_patch(size: int = 20) -> np.ndarray:
    """Grayscale patch with non-zero variance (so template matching is stable)."""
    return np.tile(np.arange(size, dtype=np.uint8) * 12, (size, 1))


def _load_rank_up_quest_assets():
    test_data_dir = Path(__file__).with_name("test_data")
    template_dir = test_data_dir / "templates" / "rank-up-quest"
    for key, filename in (
        ("rank-up-quest/text_rank_up_quest_page", "text_rank_up_quest_page.png"),
        ("rank-up-quest/text_rank_up_quest_anchor", "text_rank_up_quest_anchor.png"),
        ("rank-up-quest/text_cost", "text_cost.png"),
    ):
        template = cv2.imread(str(template_dir / filename), cv2.IMREAD_GRAYSCALE)
        assert template is not None
        mash_cv.templates[key] = template
        from mash_cv import cv as cv_module
        cv_module.static_template_keys.add(key)


def _rank_up_quest_fixture(filename: str) -> np.ndarray:
    path = (
        Path(__file__).with_name("test_data")
        / "screenshots"
        / "rank-up-quest"
        / filename
    )
    image = cv2.imread(str(path), cv2.IMREAD_COLOR)
    assert image is not None
    return image


BATTLE_SCENE_REGION = {"x": 0.587, "y": 0.0, "w": 0.16, "h": 0.062}


_TEST_TEMPLATES_DIR = os.path.join(
    os.path.dirname(__file__), "test_data", "templates"
)


_TEST_SCREENSHOTS_DIR = os.path.join(
    os.path.dirname(__file__), "test_data", "screenshots"
)


_SUPPORT_FIXTURES_DIR = os.path.join(
    os.path.dirname(__file__), "test_data", "support"
)


_PROD_TEMPLATES_DIR = os.path.normpath(
    os.path.join(
        os.path.dirname(__file__),
        "..", "..", "..",
        "src-tauri", "resources", "servers", "jp", "templates",
    )
)


_REPO_ROOT = os.path.normpath(
    os.path.join(os.path.dirname(__file__), "..", "..", "..")
)


_PROD_CN_TEMPLATES_DIR = os.path.normpath(
    os.path.join(
        os.path.dirname(__file__),
        "..", "..", "..",
        "src-tauri", "resources", "servers", "cn", "templates",
    )
)


def _load_cn_support_templates():
    from mash_cv import cv

    cv._load_templates(
        os.path.join(_REPO_ROOT, "src-tauri/resources/servers/shared/templates"),
        key_prefix="shared",
    )
    cv._load_templates(_PROD_CN_TEMPLATES_DIR, append=True)


_PROD_SERVANTS_DIR = os.path.normpath(
    os.path.join(
        os.path.dirname(__file__),
        "..", "..", "..",
        "src-tauri", "assets", "servants",
    )
)


LEVEL_DIGIT_REGION = {"x": 0.345, "y": 0.626, "w": 0.12, "h": 0.075}


def _load_cn_support_select_assets():
    repo_root = Path(__file__).resolve().parents[3]
    shared = repo_root / "src-tauri" / "resources" / "servers" / "shared"
    cn = repo_root / "src-tauri" / "resources" / "servers" / "cn"
    mash_cv._load_templates(str(shared / "templates"), key_prefix="shared")
    mash_cv._load_templates(str(cn / "templates"), append=True)
    assert mash_cv._load_config(str(shared / "cv.json"))["ok"]
    assert mash_cv._load_config(str(cn / "cv.json"), merge=True)["ok"]


def _ce_target_pixel_size(img_w: int, img_h: int) -> tuple[int, int]:
    """Mirror the target-size math inside ``_verify_support_ce``."""
    from mash_cv.cv import CE_ICON_W_FRAC, CE_ICON_H_FRAC

    target_w = max(8, int(round(CE_ICON_W_FRAC * img_w)))
    target_h = max(8, int(round(CE_ICON_H_FRAC * img_h)))
    return target_w, target_h


def _make_ce_icon(target_w: int, target_h: int) -> np.ndarray:
    """A spatially-rich BGR patch of the requested size. matchTemplate
    needs non-uniform texture or every region scores the same."""
    grad_x = np.tile(
        np.linspace(0, 255, target_w, dtype=np.uint8), (target_h, 1)
    )
    grad_y = np.tile(
        np.linspace(0, 255, target_h, dtype=np.uint8).reshape(-1, 1),
        (1, target_w),
    )
    b = grad_x
    g = grad_y
    r = ((grad_x.astype(np.uint16) + grad_y.astype(np.uint16)) // 2).astype(
        np.uint8
    )
    return cv2.merge([b, g, r])


def _build_template_png(
    path: str, target_w: int, target_h: int, alpha: bool = False
) -> np.ndarray:
    """Write a 150x68 CE-style template to ``path`` whose *inner* art
    (after the 16px top/bottom strips are cropped) matches what
    ``_make_ce_icon(target_w, target_h)`` would produce on screen.

    Returns the icon BGR array so callers can stamp the same pixels into
    a synthetic screenshot.
    """
    from mash_cv.cv import CE_TEMPLATE_TOP_CROP, CE_TEMPLATE_BOTTOM_CROP

    icon_bgr = _make_ce_icon(target_w, target_h)
    inner_h = 68 - CE_TEMPLATE_TOP_CROP - CE_TEMPLATE_BOTTOM_CROP
    inner_w = 150
    inner_bgr = cv2.resize(
        icon_bgr, (inner_w, inner_h), interpolation=cv2.INTER_AREA
    )

    full = np.zeros((68, 150, 3), dtype=np.uint8)
    # Frame strips (top + bottom): a distinct color so a buggy crop
    # leaks obvious noise into the matched template.
    full[:CE_TEMPLATE_TOP_CROP, :] = (255, 0, 255)
    full[68 - CE_TEMPLATE_BOTTOM_CROP :, :] = (255, 0, 255)
    full[CE_TEMPLATE_TOP_CROP : 68 - CE_TEMPLATE_BOTTOM_CROP, :] = inner_bgr

    if alpha:
        bgra = cv2.cvtColor(full, cv2.COLOR_BGR2BGRA)
        bgra[:, :, 3] = 255
        cv2.imwrite(path, bgra)
    else:
        cv2.imwrite(path, full)
    return icon_bgr


def _load_craft_essence_enhancement_assets():
    shared = os.path.join(_REPO_ROOT, "src-tauri", "resources", "servers", "shared")
    cn = os.path.join(_REPO_ROOT, "src-tauri", "resources", "servers", "cn")
    assert mash_cv._load_templates(
        os.path.join(shared, "templates"), key_prefix="shared"
    )["ok"]
    assert mash_cv._load_templates(os.path.join(cn, "templates"), append=True)["ok"]
    assert mash_cv._load_config(os.path.join(shared, "cv.json"))["ok"]
    assert mash_cv._load_config(os.path.join(cn, "cv.json"), merge=True)["ok"]


def _ce_enhancement_fixture(name):
    return cv2.imread(
        os.path.join(
            _TEST_SCREENSHOTS_DIR,
            "enhancement_ce",
            name,
        )
    )
