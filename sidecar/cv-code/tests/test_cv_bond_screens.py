"""CV regression tests: bond screens; exercised through the public facade."""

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


class TestDetectScreen:
    @pytest.mark.parametrize("server", ["cn", "jp"])
    def test_battle_result_bond_level_up_template_is_bundled(self, server):
        """Bond level-up overlays hide the normal bond label, so each
        server must ship a separate screen with its own search region."""
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", server, "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", server, "cv.json"
        )
        if not (os.path.isdir(templates_dir) and os.path.isfile(cv_json)):
            pytest.skip(f"{server} server resources not available in this checkout")

        normal_path = os.path.join(templates_dir, "battle-result/text_battle_result_bond.png")
        level_up_path = os.path.join(
            templates_dir, "battle-result/text_battle_result_bond_level_up.png"
        )
        assert os.path.isfile(normal_path), normal_path
        assert os.path.isfile(level_up_path), level_up_path

        with open(cv_json, "r", encoding="utf-8") as f:
            cfg = json.load(f)
        bond_detect = cfg["screens"]["BattleResultBond"]["detect"]
        bond_keys = bond_detect.get("templates") or [bond_detect.get("template")]
        assert "battle-result/text_battle_result_bond" in bond_keys

        level_up_detect = cfg["screens"]["BattleResultBondLevelUp"]["detect"]
        level_up_keys = level_up_detect.get("templates") or [
            level_up_detect.get("template")
        ]
        assert "battle-result/text_battle_result_bond_level_up" in level_up_keys
        assert level_up_detect["priority"] > 0

    @pytest.mark.parametrize(
        ("server", "expected_keyword", "expected_name_field", "expected_anchor_threshold"),
        [
            ("cn", "从者币", "nameCN", 0.82),
            ("jp", "サーヴァントコイン", "nameJP", 0.9),
        ],
    )
    def test_battle_result_bond_level_up_read_config_is_bundled(
        self, server, expected_keyword, expected_name_field, expected_anchor_threshold
    ):
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", server, "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", server, "cv.json"
        )
        if not (os.path.isdir(templates_dir) and os.path.isfile(cv_json)):
            pytest.skip(f"{server} server resources not available in this checkout")

        anchor_path = os.path.join(
            templates_dir, "battle-result/text_battle_result_bond_level_up_anchor.png"
        )
        assert os.path.isfile(anchor_path), anchor_path

        with open(cv_json, "r", encoding="utf-8") as f:
            cfg = json.load(f)
        read = cfg["screens"]["BattleResultBondLevelUp"]["read"]
        assert read["anchor"]["template"] == "battle-result/text_battle_result_bond_level_up_anchor"
        assert read["anchor"]["threshold"] == expected_anchor_threshold
        assert read["servantOcrRegion"] == {
            "x": 0.497,
            "y": 0.526,
            "w": 0.481,
            "h": 0.342,
        }
        assert read["afterLevelRegion"] == {
            "x": 0.84,
            "yOffsetFromAnchor": -0.065,
            "w": 0.073,
            "h": 0.13,
        }
        assert expected_keyword in read["servantCoinKeywords"]
        assert read["servantNameField"] == expected_name_field

    @pytest.mark.parametrize("expected_level", [1, 10, 11])
    @pytest.mark.parametrize("width", [1920, 2560])
    def test_bond_level_reader_distinguishes_repeated_digits_in_real_captures(
        self, monkeypatch, expected_level, width
    ):
        resources = Path(__file__).resolve().parents[3] / "src-tauri/resources/servers/cn"
        mash_cv._load_templates(str(resources / "templates"))
        mash_cv._load_config(str(resources / "cv.json"))
        screenshot = Path(__file__).with_name("test_data") / "screenshots" / (
            f"battle_result_bond_level_up_cn_level_{expected_level}.jpg"
        )
        image = cv2.imread(str(screenshot))
        assert image is not None
        if image.shape[1] != width:
            image = cv2.resize(image, (width, width * 9 // 16), interpolation=cv2.INTER_CUBIC)
        monkeypatch.setattr(
            mash_cv.cv, "_ocr_region", lambda _img, _region: {"fragments": [], "fullText": ""}
        )

        detected = mash_cv._detect_screen(
            image, ["Battle", "BattleResultBond", "BattleResultBondLevelUp"]
        )
        result = mash_cv._read_bond_level_up(image, debug=True)

        assert detected["screen"] == "BattleResultBondLevelUp"
        assert result["ok"] is True, result.get("diagnostics")
        assert result["bondLevelAfter"] == expected_level, result.get("diagnostics")
        assert result["confidence"]["bondLevelAfter"] >= 0.85

    @pytest.mark.parametrize("server", ["cn", "jp"])
    @pytest.mark.parametrize("level", [1, 9, 10, 11, 12, 13, 14, 15])
    @pytest.mark.parametrize("width", [1920, 2560])
    def test_bond_level_digits_preserve_one_and_two_digit_levels(self, server, level, width):
        resources = Path(__file__).resolve().parents[3] / "src-tauri/resources/servers" / server
        mash_cv._load_templates(str(resources / "templates"))
        image = _make_bgr_image(1920, 1080)
        region = {"x": 0.84, "y": 0.40, "w": 0.073, "h": 0.13}
        x = round(region["x"] * 1920) + 5
        y = round(region["y"] * 1080) + 10
        for digit in str(level):
            template = mash_cv._get_template(f"digit/digit_{digit}")
            glyph = cv2.resize(template, None, fx=2.0, fy=2.0, interpolation=cv2.INTER_CUBIC)
            h, w = glyph.shape[:2]
            image[y:y + h, x:x + w] = cv2.cvtColor(glyph, cv2.COLOR_GRAY2BGR)
            x += w + 8
        if width != 1920:
            image = cv2.resize(image, (width, width * 9 // 16), interpolation=cv2.INTER_CUBIC)

        result = mash_cv.cv._read_bond_level_after(image, region, debug=True)

        assert result["found"] is True, result.get("diagnostics")
        assert result["value"] == level, result.get("diagnostics")

    @pytest.mark.parametrize(
        ("server", "screenshot_rel", "expected_level", "expected_name"),
        [
            (
                "cn",
                ("test_data", "screenshots", "battle_result_bond_level_up_cn_level_2_jalter_santa_lily.png"),
                2,
                "贞德·Alter·Santa·Lily",
            ),
            (
                "cn",
                ("test_data", "screenshots", "battle_result_bond_level_up_cn_level_6.png"),
                6,
                "歌果",
            ),
            (
                "cn",
                (
                    "test_data",
                    "screenshots",
                    "battle_result_bond_level_up_cn_multi_level.png",
                ),
                5,
                "赫费斯提翁",
            ),
            (
                "jp",
                ("test_data", "screenshots", "battle_result_bond_level_up_jp_level_2_spartacus.png"),
                2,
                "スパルタクス",
            ),
        ],
    )
    def test_battle_result_bond_level_up_reader_real_captures(
        self, server, screenshot_rel, expected_level, expected_name
    ):
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", server, "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", server, "cv.json"
        )
        screenshot = os.path.join(os.path.dirname(__file__), *screenshot_rel)
        if not (
            os.path.isdir(templates_dir)
            and os.path.isfile(cv_json)
            and os.path.isfile(screenshot)
        ):
            pytest.skip(f"{server} resources or bond-level screenshot not available")

        mash_cv._load_templates(templates_dir)
        mash_cv._load_config(cv_json)
        from mash_cv import cv as _cv_module
        _cv_module._set_server(server.upper())
        img = cv2.imread(screenshot)
        assert img is not None

        result = mash_cv._read_bond_level_up(img, debug=True)
        assert result["ok"] is True, result.get("diagnostics")
        assert result["bondLevelAfter"] == expected_level
        assert result["servantNameMatched"] == expected_name
        assert result["confidence"]["anchor"] >= 0.9
        assert result["confidence"]["bondLevelAfter"] >= 0.85
        assert result["servantMatchScore"] >= 0.72

    def test_cn_bond_level_reader_tolerates_soft_1080p_anchor(self, monkeypatch):
        """Small CN anchor text varies enough at 1080p to fall below 0.9.

        Keep accepting a softened level-up overlay while proving that an
        ordinary bond result still cannot clear the relaxed anchor threshold.
        """
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "cv.json"
        )
        screenshots_dir = os.path.join(os.path.dirname(__file__), "test_data", "screenshots")
        level_up_path = os.path.join(screenshots_dir, "battle_result_bond_level_up_cn.jpg")
        normal_bond_path = os.path.join(screenshots_dir, "battle_result_bond.png")
        if not all(
            os.path.exists(path)
            for path in (templates_dir, cv_json, level_up_path, normal_bond_path)
        ):
            pytest.skip("CN production resources or bond-result fixtures not available")

        mash_cv._load_templates(templates_dir)
        mash_cv._load_config(cv_json)
        from mash_cv import cv as _cv_module

        monkeypatch.setattr(
            _cv_module,
            "_ocr_region",
            lambda _img, _region: {"fragments": [], "fullText": ""},
        )
        level_up = cv2.imread(level_up_path)
        assert level_up is not None
        softened = cv2.GaussianBlur(level_up, (7, 7), 0)

        result = mash_cv._read_bond_level_up(softened, debug=True)

        anchor_threshold = _cv_module.config["screens"]["BattleResultBondLevelUp"]["read"][
            "anchor"
        ]["threshold"]
        assert result["ok"] is True, result.get("diagnostics")
        assert result["bondLevelAfter"] == 6
        assert anchor_threshold <= result["confidence"]["anchor"] < 0.9
        assert result["confidence"]["bondLevelAfter"] >= 0.85

        normal_bond = cv2.imread(normal_bond_path)
        assert normal_bond is not None
        normal_result = mash_cv._read_bond_level_up(normal_bond, debug=True)
        assert normal_result["ok"] is False
        assert normal_result["reason"] == "anchor_not_found"

    def test_bond_level_reader_keeps_level_when_servant_ocr_is_not_ready(self, monkeypatch):
        """Delayed coin-row reveal must not discard a correctly read level."""
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "cv.json"
        )
        screenshot = os.path.join(
            os.path.dirname(__file__),
            "test_data",
            "screenshots",
            "battle_result_bond_level_up_cn_level_6.png",
        )
        if not (
            os.path.isdir(templates_dir)
            and os.path.isfile(cv_json)
            and os.path.isfile(screenshot)
        ):
            pytest.skip("CN production resources or fixture not available")

        mash_cv._load_templates(templates_dir)
        mash_cv._load_config(cv_json)
        img = cv2.imread(screenshot)
        assert img is not None
        monkeypatch.setattr(
            mash_cv.cv,
            "_ocr_region",
            lambda _img, _region: {"fragments": [], "fullText": ""},
        )

        result = mash_cv._read_bond_level_up(img, debug=True)

        assert result["ok"] is True, result.get("diagnostics")
        assert result["bondLevelAfter"] == 6
        assert result.get("servantNameMatched") is None
        assert result["diagnostics"]["servantReadReason"] == "servant_coin_row_not_found"

    @pytest.mark.parametrize(
        "screenshot_name",
        [
            "battle_result_bond_level_up_cn.jpg",
            "battle_result_bond_level_up_cn_multi_level.png",
        ],
    )
    def test_cn_battle_result_bond_level_up_detects_real_capture(
        self, screenshot_name
    ):
        """Both compact and multi-level overlays must beat the battle HUD."""
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "cv.json"
        )
        screenshot = os.path.join(
            os.path.dirname(__file__),
            "test_data",
            "screenshots",
            screenshot_name,
        )
        if not (
            os.path.isdir(templates_dir)
            and os.path.isfile(cv_json)
            and os.path.isfile(screenshot)
        ):
            pytest.skip("CN production resources or fixture not available")

        mash_cv._load_templates(templates_dir)
        mash_cv._load_config(cv_json)
        img = cv2.imread(screenshot)
        assert img is not None

        result = mash_cv._detect_screen(img, ["Battle", "Attack", "BattleResultBond", "BattleResultBondLevelUp", "BattleResultExp", "BattleResultExpLevelUp", "BattleResultMasterLevelUp", "BattleResultLoot", "BattleResultLootEvent"])
        assert result["screen"] == "BattleResultBondLevelUp"
        assert result["score"] >= 0.85

    def test_jp_battle_result_bond_level_up_detects_real_capture(self):
        """JP bond level-up text sits higher than CN, while the battle HUD
        remains visible; the dedicated result screen must still win."""
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "jp", "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "jp", "cv.json"
        )
        screenshot = os.path.join(
            os.path.dirname(__file__),
            "test_data",
            "screenshots",
            "battle_result_bond_level_up_jp_level_2_spartacus.png",
        )
        if not (
            os.path.isdir(templates_dir)
            and os.path.isfile(cv_json)
            and os.path.isfile(screenshot)
        ):
            pytest.skip("JP production resources or fixture not available")

        mash_cv._load_templates(templates_dir)
        mash_cv._load_config(cv_json)
        img = cv2.imread(screenshot)
        assert img is not None

        result = mash_cv._detect_screen(img)
        assert result["screen"] == "BattleResultBondLevelUp"
        assert result["score"] >= 0.85

    def test_cn_battle_result_exp_level_up_detects_real_capture(self):
        """The EXP level-up overlay leaves the battle HUD visible, so the
        dedicated result screen must beat the base Battle screen."""
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "cv.json"
        )
        screenshot = os.path.join(
            os.path.dirname(__file__),
            "test_data",
            "screenshots",
            "battle_result_exp_level_up_cn.png",
        )
        if not (
            os.path.isdir(templates_dir)
            and os.path.isfile(cv_json)
            and os.path.isfile(screenshot)
        ):
            pytest.skip("CN production resources or fixture not available")

        mash_cv._load_templates(templates_dir)
        mash_cv._load_config(cv_json)
        img = cv2.imread(screenshot)
        assert img is not None

        result = mash_cv._detect_screen(img, ["Battle", "Attack", "BattleResultBond", "BattleResultBondLevelUp", "BattleResultExp", "BattleResultExpLevelUp", "BattleResultMasterLevelUp", "BattleResultLoot", "BattleResultLootEvent"])
        assert result["screen"] == "BattleResultExpLevelUp"
        assert result["score"] >= 0.85

    def test_jp_battle_result_master_level_up_detects_real_capture(self):
        """The JP master-level template comes from a 1920-wide capture and
        must detect at both its native size and a 2560-wide stream."""
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "jp", "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "jp", "cv.json"
        )
        screenshot = os.path.join(
            os.path.dirname(__file__),
            "test_data",
            "screenshots",
            "battle_result_master_level_up_jp.png",
        )
        if not (
            os.path.isdir(templates_dir)
            and os.path.isfile(cv_json)
            and os.path.isfile(screenshot)
        ):
            pytest.skip("JP production resources or fixture not available")

        mash_cv._load_templates(templates_dir)
        mash_cv._load_config(cv_json)
        img = cv2.imread(screenshot)
        assert img is not None

        for frame in (
            img,
            cv2.resize(img, (2560, 1440), interpolation=cv2.INTER_CUBIC),
        ):
            result = mash_cv._detect_screen(frame)
            assert result["screen"] == "BattleResultMasterLevelUp"
            assert result["score"] >= 0.85

    def test_cn_battle_result_loot_event_detects_real_capture(self):
        """CN events can insert a rewards page after the normal loot page.

        It uses a different label position, so it has its own CV screen and
        Rust maps that screen back to the normal BattleResultLoot handler.
        """
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        templates_dir = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "templates"
        )
        cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "cv.json"
        )
        screenshot = os.path.join(
            os.path.dirname(__file__),
            "test_data",
            "screenshots",
            "battle_result_loot_event_cn.png",
        )
        if not (
            os.path.isdir(templates_dir)
            and os.path.isfile(cv_json)
            and os.path.isfile(screenshot)
        ):
            pytest.skip("CN production resources or loot-event fixture not available")

        mash_cv._load_templates(templates_dir)
        mash_cv._load_config(cv_json)
        img = cv2.imread(screenshot)
        assert img is not None

        for frame in (
            img,
            cv2.resize(img, (1920, 1080), interpolation=cv2.INTER_AREA),
        ):
            result = mash_cv._detect_screen(frame, ["Battle", "Attack", "BattleResultBond", "BattleResultBondLevelUp", "BattleResultExp", "BattleResultExpLevelUp", "BattleResultMasterLevelUp", "BattleResultLoot", "BattleResultLootEvent"])
            assert result["screen"] == "BattleResultLootEvent"
            assert result["score"] >= 0.85

    def test_jp_battle_result_loot_event_detects_real_capture(self):
        """JP event rewards use a localized label and search region."""
        repo_root = Path(__file__).resolve().parents[3]
        templates_dir = (
            repo_root
            / "src-tauri"
            / "resources"
            / "servers"
            / "jp"
            / "templates"
        )
        cv_json = (
            repo_root
            / "src-tauri"
            / "resources"
            / "servers"
            / "jp"
            / "cv.json"
        )
        template = templates_dir / "battle-result/text_battle_result_loot_event.png"
        screenshot = (
            Path(__file__).resolve().parent
            / "test_data"
            / "screenshots"
            / "battle_result_loot_event_jp.png"
        )

        assert template.is_file(), template
        with cv_json.open(encoding="utf-8") as f:
            detect = json.load(f)["screens"]["BattleResultLootEvent"]["detect"]
        assert detect == {
            "template": "battle-result/text_battle_result_loot_event",
            "region": {"x": 0.12, "y": 0.681, "w": 0.282, "h": 0.091},
            "threshold": 0.85,
        }

        assert screenshot.is_file(), screenshot

        mash_cv._load_templates(str(templates_dir))
        mash_cv._load_config(str(cv_json))
        img = cv2.imread(str(screenshot))
        assert img is not None

        for frame in (
            img,
            cv2.resize(img, (1920, 1080), interpolation=cv2.INTER_AREA),
        ):
            result = mash_cv._detect_screen(frame)
            assert result["screen"] == "BattleResultLootEvent"
            assert result["score"] >= 0.85


def test_bond_servant_match_prefers_exact_variant_over_perfect_substring(monkeypatch):
    from mash_cv import cv
    monkeypatch.setattr(cv, "_load_servant_catalog", lambda: [
        {"nameCN": "贞德〔Alter〕", "id": 1},
        {"nameCN": "贞德·Alter·Santa·Lily", "id": 2},
    ])
    result = cv._best_servant_match("贞德·Alter·Santa·Lily", "nameCN")
    assert result["id"] == 2
    assert result["score"] == 1.0
