"""CV regression tests: probes; exercised through the public facade."""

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
from .cv_test_support import (
    _clear_state,
    _make_bgr_image,
)


class TestReadRegionLuma:
    def test_reads_bright_and_dark_regions(self):
        img = _make_bgr_image(100, 100, bgr=(0, 0, 0))
        img[0:50, 0:50] = (240, 240, 240)
        bright = mash_cv._read_region_luma(img, {"x": 0.0, "y": 0.0, "w": 0.5, "h": 0.5})
        dark = mash_cv._read_region_luma(img, {"x": 0.5, "y": 0.5, "w": 0.5, "h": 0.5})

        assert bright["ok"] is True
        assert dark["ok"] is True
        assert bright["meanLuma"] > 230.0
        assert dark["meanLuma"] < 10.0
        assert bright["meanSaturation"] < 1.0
        assert bright["meanValue"] > 230.0

    def test_cn_skill_use_screenshots_separate_used_and_confirm_states(self):
        screenshots_dir = Path(__file__).resolve().parent / "test_data" / "screenshots"
        use_path = screenshots_dir / "battle_skill_use_dialog_cn_confirm.png"
        used_path = screenshots_dir / "battle_skill_use_dialog_cn_already_used.png"

        use_img = cv2.imread(str(use_path))
        used_img = cv2.imread(str(used_path))
        assert use_img is not None
        assert used_img is not None

        region = {"x": 0.566, "y": 0.565, "w": 0.039, "h": 0.044}
        use_result = mash_cv._read_region_luma(use_img, region)
        used_result = mash_cv._read_region_luma(used_img, region)

        assert use_result["meanLuma"] > 210.0
        assert used_result["meanLuma"] < 210.0


SKILL_XS = (0.058, 0.127, 0.196, 0.305, 0.374, 0.443, 0.553, 0.622, 0.691)


@pytest.mark.parametrize("width", (960, 1280, 1920, 2560))
@pytest.mark.parametrize(
    ("capture", "locked"),
    (
        # Caesar has only his first skill in these three.
        ("battle.png", {4, 5}),
        ("battle_equipment.png", {4, 5}),
        ("turn_six.png", {4, 5}),
        ("battle_action_menu_cn_real_capture.png", set()),
        # Every skill is cooling down.
        ("battle_attack_button_cn_alt_layout.png", set()),
        ("battle_attack_button_cn_six_enemies.png", set()),
        ("battle_scene_cn.png", set()),
    ),
)
def test_locked_skills_have_no_icon_frame(capture, locked, width):
    img = cv2.imread(str(Path(__file__).parent / "test_data" / "screenshots" / capture))
    img = cv2.resize(img, (width, round(img.shape[0] * width / img.shape[1])))
    points = [{"x": x, "y": 0.807} for x in SKILL_XS]
    edges = mash_cv.cv._read_skill_icon_edges(img, points)["edges"]
    for slot, edge in enumerate(edges):
        # The runner skips below 0.6 and wants 0.9 for the first skill.
        assert edge < 0.55 if slot in locked else edge >= 0.95, (slot, edge)


@pytest.mark.parametrize("width", (1280, 1920, 2560))
def test_order_change_selection_probe_uses_glow_points_without_templates(width):
    fixture = (
        Path(__file__).resolve().parent
        / "test_data"
        / "screenshots"
        / "order_change_confirm_jp.png"
    )
    img = cv2.imread(str(fixture))
    assert img is not None
    if width != img.shape[1]:
        img = cv2.resize(img, (width, round(img.shape[0] * width / img.shape[1])))

    slot_xs = (0.107, 0.264, 0.420, 0.576, 0.732, 0.888)
    expected = (False, True, False, True, False, False)
    for slot_x, selected in zip(slot_xs, expected):
        result = mash_cv._probe_order_change_selection(img, slot_x)
        assert result["ok"] is True
        assert result["selected"] is selected, (slot_x, result)
        assert len(result["sampleLumas"]) == 1
        assert result["brightCount"] == (1 if selected else 0)


@pytest.mark.parametrize("width", (1280, 1920, 2560))
def test_order_change_selection_probe_supports_cn_marker_layout(width):
    fixture = (
        Path(__file__).resolve().parent
        / "test_data"
        / "screenshots"
        / "order_change_confirm_cn.png"
    )
    img = cv2.imread(str(fixture))
    assert img is not None
    if width != img.shape[1]:
        img = cv2.resize(img, (width, round(img.shape[0] * width / img.shape[1])))

    slot_xs = (0.107, 0.264, 0.420, 0.576, 0.732, 0.888)
    expected = (False, True, False, True, False, False)
    for slot_x, selected in zip(slot_xs, expected):
        result = mash_cv._probe_order_change_selection(img, slot_x, server="CN")
        assert result["ok"] is True
        assert result["selected"] is selected, (slot_x, result)
        assert len(result["sampleLumas"]) == 1
        assert result["brightCount"] == (1 if selected else 0)


@pytest.mark.parametrize("width", (1280, 1920, 2560))
def test_order_change_selection_probe_matches_current_jp_capture(width):
    fixture = (
        Path(__file__).resolve().parent
        / "test_data"
        / "screenshots"
        / "order_change_confirm_jp_current.png"
    )
    img = cv2.imread(str(fixture))
    assert img is not None
    if width != img.shape[1]:
        img = cv2.resize(img, (width, round(img.shape[0] * width / img.shape[1])))

    slot_xs = (0.107, 0.264, 0.420, 0.576, 0.732, 0.888)
    expected = (True, False, False, True, False, False)
    for slot_x, selected in zip(slot_xs, expected):
        result = mash_cv._probe_order_change_selection(img, slot_x, server="JP")
        assert result["ok"] is True
        assert result["selected"] is selected, (slot_x, result)
        assert len(result["sampleLumas"]) == 1
        assert result["brightCount"] == (1 if selected else 0)


class TestProbeSkillUseDialog:
    def test_missing_template_key_returns_error(self):
        img = _make_bgr_image(100, 100)
        with pytest.raises(TemplateLoadError, match="missing"):
            mash_cv._probe_skill_use_dialog(
                img, "missing",
                {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0}, 0.8,
                {"x": 0.0, "y": 0.0, "w": 0.5, "h": 0.5},
            )

    def test_cn_skill_use_screenshots_return_confirm_luma_on_same_probe(self):
        repo_root = Path(__file__).resolve().parents[3]
        template_dir = repo_root / "src-tauri" / "resources" / "servers" / "cn" / "templates"
        screenshots_dir = Path(__file__).resolve().parent / "test_data" / "screenshots"
        use_path = screenshots_dir / "battle_skill_use_dialog_cn_confirm.png"
        used_path = screenshots_dir / "battle_skill_use_dialog_cn_already_used.png"

        assert mash_cv._load_templates(str(template_dir))["ok"] is True
        dialog_region = {"x": 0.421, "y": 0.211, "w": 0.135, "h": 0.08}
        confirm_region = {"x": 0.566, "y": 0.565, "w": 0.039, "h": 0.044}

        use_img = cv2.imread(str(use_path))
        used_img = cv2.imread(str(used_path))
        use_result = mash_cv._probe_skill_use_dialog(
            use_img, "battle/dialog_skill_use", dialog_region, 0.8, confirm_region
        )
        used_result = mash_cv._probe_skill_use_dialog(
            used_img, "battle/dialog_skill_use", dialog_region, 0.8, confirm_region
        )

        assert use_result["found"] is True
        assert used_result["found"] is True
        assert use_result["meanLuma"] > 210.0
        assert used_result["meanLuma"] < 210.0


@pytest.mark.parametrize("capture", [
    "battle_skill_use_dialog_cn_confirm",
    "battle_skill_use_dialog_cn_already_used",
    "battle_action_menu_cn_real_capture",
])
def test_battle_probes_reuse_one_static_live_frame(monkeypatch, capture):
    from mash_cv import cv
    from mash_cv.stream import ScrcpyStream

    resources = Path(__file__).resolve().parents[3] / "src-tauri/resources/servers"
    cv._load_templates(str(resources / "shared/templates"), key_prefix="shared")
    cv._load_templates(str(resources / "cn/templates"), append=True)
    cv._load_config(str(resources / "shared/cv.json"))
    cv._load_config(str(resources / "cn/cv.json"), merge=True)
    img = cv2.imread(str(Path(__file__).parent / "test_data/screenshots" / f"{capture}.png"))
    stream = ScrcpyStream("unused")
    monkeypatch.setattr(stream, "is_decoder_alive", lambda: True)
    monkeypatch.setattr(cv, "stream", stream)
    stream._publish_frame(img)
    cmd = {
        "waitSeconds": 0, "afterFrameId": 1,
        "slotRegion": {"x": 0.12, "y": 0.71, "w": 0.044, "h": 0.05},
        "dialogTemplate": "battle/dialog_skill_use",
        "dialogRegion": {"x": 0.421, "y": 0.211, "w": 0.135, "h": 0.08},
        "dialogThreshold": 0.8,
        "confirmRegion": {"x": 0.566, "y": 0.565, "w": 0.039, "h": 0.044},
        "menuScreen": "Battle", "menuElement": "battle_action_menu",
    }
    for op in ("imencode", "imdecode", "imwrite"):
        monkeypatch.setattr(cv2, op, lambda *_: pytest.fail("probe used disk or compression"))
    result = cv._dispatch_command("sample_skill_state", cmd)
    assert result["ok"] and result["staticFrame"] and result["streamAlive"]
    assert result["frameId"] == 1 and result["coreLuma"] >= 12
    assert result["slotLuma"] == cv._read_region_luma(img, cmd["slotRegion"])["meanLuma"]
    assert result["menuFound"] == cv._find_element_by_name(img, "Battle", "battle_action_menu")["found"]
    assert result["dialogProbe"] == cv._probe_skill_use_dialog(
        img, cmd["dialogTemplate"], cmd["dialogRegion"], 0.8, cmd["confirmRegion"]
    )
    if "dialog" in capture:
        assert result["dialogProbe"]["found"]
        assert (result["dialogProbe"]["meanLuma"] > 210) == capture.endswith("confirm")
    ready = cv._dispatch_command("probe_battle_ready", {"waitSeconds": 0})
    assert ready["menuFound"] == result["menuFound"]
    assert ready["attackFound"] == cv._find_element_by_name(img, "Battle", "attack_button")["found"]
    stream._publish_frame(img)
    fresh = cv._dispatch_command("sample_skill_state", {**cmd, "slotRegion": None})
    assert fresh["frameId"] == 2 and not fresh["staticFrame"] and fresh["slotLuma"] is None
    monkeypatch.setattr(stream, "is_decoder_alive", lambda: False)
    dead = cv._dispatch_command("sample_skill_state", cmd)
    assert dead["ok"] is False and dead["streamAlive"] is False
    assert "dialogProbe" not in dead and "coreLuma" not in dead
    assert cv._dispatch_command("probe_battle_ready", {})["ok"] is False
