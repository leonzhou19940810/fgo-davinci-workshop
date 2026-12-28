"""CV regression tests: screen detection; exercised through the public facade."""

import json
import os
import subprocess
import sys
from pathlib import Path
import cv2
import numpy as np
import pytest
import mash_cv
from mash_cv import runtime
from mash_cv.cv import TemplateLoadError
from .cv_test_support import (
    _clear_state,
    _gradient_patch,
    _load_cn_support_select_assets,
    _make_bgr_image,
    _save_image,
)


class TestDetectScreen:
    @pytest.mark.parametrize("detect", [
        {"template": "missing"},
        {"templates": ["missing"]},
        {"templateOptions": [{"template": "missing"}]},
        {"requiredTemplates": [{"template": "missing"}]},
    ])
    def test_runtime_detection_reports_missing_template(self, detect):
        mash_cv._set_config({"screens": {"Battle": {"detect": detect}}})
        with pytest.raises(TemplateLoadError) as caught:
            mash_cv._detect_screen(_make_bgr_image(200, 200), ["Battle"])
        assert caught.value.response["errorCode"] == "template_load_failed"
        assert caught.value.response["templateKey"] == "missing"

    def test_runtime_detection_ignores_other_workflows(self):
        patch = _gradient_patch(20)
        mash_cv.templates["battle"] = patch
        image = _make_bgr_image(200, 200)
        image[10:30, 10:30] = cv2.merge([patch, patch, patch])
        mash_cv._set_config({"screens": {
            "Main": {"detect": {"template": "missing"}},
            "Battle": {"detect": {"template": "battle"}},
        }})
        result = mash_cv._detect_screen(image, ["Battle"])
        assert result["screen"] == "Battle"
        assert "error" not in result

    def test_unknown_when_config_empty(self):
        img = _make_bgr_image(200, 200)
        assert mash_cv._detect_screen(img) == {"screen": "Unknown", "score": 0.0}

    def test_missing_template_raises_loading_error(self):
        mash_cv._set_config({
            "screens": {
                "Foo": {
                    "detect": {
                        "template": "missing_template",
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.5,
                    }
                }
            }
        })
        img = _make_bgr_image(200, 200)
        with pytest.raises(TemplateLoadError, match="missing_template"):
            mash_cv._detect_screen(img)

    def test_picks_matching_screen(self):
        patch = _gradient_patch(20)
        patch_3ch = cv2.merge([patch, patch, patch])
        img = _make_bgr_image(200, 200, bgr=(200, 200, 200))
        img[10:30, 10:30] = patch_3ch

        mash_cv.templates["tmpl_foo"] = patch.copy()
        mash_cv._set_config({
            "screens": {
                "Foo": {
                    "detect": {
                        "template": "tmpl_foo",
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.8,
                    }
                }
            }
        })
        result = mash_cv._detect_screen(img)
        assert result["screen"] == "Foo"
        assert result["score"] >= 0.8

    def test_best_score_wins(self):
        """When multiple screens match, the one with the highest score wins."""
        patch = _gradient_patch(20)
        patch_3ch = cv2.merge([patch, patch, patch])
        img = _make_bgr_image(200, 200, bgr=(200, 200, 200))
        img[10:30, 10:30] = patch_3ch

        noisy_patch = patch.copy()
        noisy_patch[0, 0] = 250

        mash_cv.templates["exact"] = patch.copy()
        mash_cv.templates["noisy"] = noisy_patch
        mash_cv._set_config({
            "screens": {
                "Noisy": {
                    "detect": {
                        "template": "noisy",
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.5,
                    }
                },
                "Exact": {
                    "detect": {
                        "template": "exact",
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.5,
                    }
                },
            }
        })
        result = mash_cv._detect_screen(img)
        assert result["screen"] == "Exact"

    def test_priority_wins_over_higher_score(self):
        """Higher-priority screens should win once their own threshold
        passes, even if a lower-priority template scores slightly higher.

        This covers FGO's attack-card page: the BATTLE label remains
        visible and can score higher than the card-page speed button, but
        the runner must dispatch the frame to ``Screen::Attack``.
        """
        exact = _gradient_patch(20)
        weaker = exact.copy()
        weaker[0, 0] = 250
        img = _make_bgr_image(200, 200, bgr=(200, 200, 200))
        img[10:30, 10:30] = cv2.merge([exact, exact, exact])

        mash_cv.templates["battle"] = exact.copy()
        mash_cv.templates["attack"] = weaker
        mash_cv._set_config({
            "screens": {
                "Battle": {
                    "detect": {
                        "template": "battle",
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.5,
                    }
                },
                "Attack": {
                    "detect": {
                        "template": "attack",
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.5,
                        "priority": 10,
                    }
                },
            }
        })

        result = mash_cv._detect_screen(img)
        assert result["screen"] == "Attack"

    @pytest.mark.parametrize("screenshot", [
        "support_score_cn_40_62.png",
        "grand_support_bond.png",
        "support_extra_class_filter_cn.png",
    ])
    def test_cn_support_select_with_channel_overlay(self, screenshot):
        _load_cn_support_select_assets()
        image = cv2.imread(str(Path(__file__).parent / "test_data/screenshots" / screenshot))
        assert image is not None
        h, w = image.shape[:2]
        # Keep the original left anchor usable independently of the new header.
        without_title = image.copy()
        without_title[:round(0.12 * h), round(0.78 * w):] = 0
        assert mash_cv._detect_screen(without_title)["screen"] == "SupportSelect"

        image[round(0.10 * h):round(0.28 * h), :round(0.08 * w)] = 0
        cv2.circle(
            image, (round(0.03 * w), round(0.18 * h)), round(0.04 * h),
            (80, 180, 240), -1,
        )
        for frame in (image, cv2.resize(image, (1280, 720), interpolation=cv2.INTER_AREA)):
            result = mash_cv._detect_screen(frame)
            assert result["screen"] == "SupportSelect", (frame.shape, result)
            assert result["score"] >= 0.85

    @pytest.mark.parametrize("width", [1280, 1920, 2560])
    @pytest.mark.parametrize("screenshot,battle_start", [
        ("team/cn_confirm_battle_start.png", True),
        ("team_confirm_cn_olga.png", False),
    ])
    def test_cn_team_confirm_start_options(self, screenshot, battle_start, width):
        from mash_cv import cv
        from mash_cv.recognition_diagnostics import RecognitionDiagnostics

        _load_cn_support_select_assets()
        cv._set_server("CN")
        image = cv2.imread(str(Path(__file__).parent / "test_data/screenshots" / screenshot))
        assert image is not None
        frame = cv2.resize(image, (width, width * 9 // 16), interpolation=cv2.INTER_AREA)
        assert cv._detect_screen(frame)["screen"] == "TeamConfirm"
        diagnostics = RecognitionDiagnostics()
        result = diagnostics.detect(frame, {}, cv._detect_screen, ["TeamConfirm"])
        assert result["screen"] == "TeamConfirm"
        probes = diagnostics.samples["last"][0]["candidates"][0]["probes"]
        assert [p["template"] for p in probes] == [
            "shared/screen_team_party", "screen_team_confirm/button_mission_start",
            "screen_team_confirm/button_battle_start",
        ]
        assert [p["passed"] for p in probes] == [True, not battle_start, battle_start]
        if battle_start:
            assert probes[2]["templateReferenceWidth"] == 1920
            assert probes[2]["scaledTemplateSize"]["w"] == width // 8
            # Retain the independent story formation probe.
            assert cv._find_element_by_name(frame, "TeamConfirmBattleStart", "battle_start")["found"]
        else:
            assert probes[2]["reason"] == "not_evaluated"
        button = cv._find_element_by_name(frame, "TeamConfirm", "mission_start")
        assert button["found"] and button["score"] >= 0.8
        assert button["x"] == pytest.approx(0.912, abs=0.005)
        assert button["y"] == pytest.approx(0.932, abs=0.005)

        # Neither a button alone nor a party marker alone proves TeamConfirm.
        no_party = frame.copy()
        # Remove the party marker alone. The independent story fallback
        # still requires its own return arrow and the battle-start button.
        height = frame.shape[0]
        no_party[round(height * 0.14):round(height * 0.20),
                 round(width * 0.165):round(width * 0.20)] = 0
        expected = "TeamConfirmBattleStart" if battle_start else "Unknown"
        assert cv._detect_screen(no_party)["screen"] == expected
        no_return = no_party.copy()
        no_return[:round(height * 0.14), :round(width * 0.16)] = 0
        assert cv._detect_screen(no_return)["screen"] == "Unknown"
        assert diagnostics.detect(no_party, {}, cv._detect_screen, ["TeamConfirm"])["screen"] == "Unknown"
        missed = diagnostics.samples["last"][0]["candidates"][0]["probes"]
        assert [p["reason"] for p in missed[1:]] == ["not_evaluated", "not_evaluated"]
        frame[round(frame.shape[0] * 0.85):, round(width * 0.81):] = 0
        assert cv._detect_screen(frame, ["TeamConfirm"])["screen"] == "Unknown"
        assert not cv._find_element_by_name(frame, "TeamConfirm", "mission_start")["found"]

    @pytest.mark.parametrize("screenshot", [
        "team_confirm_cn_olga.png",
        "battle_scene_cn.png",
        "ap_recovery_cn_silver_dialog.png",
    ])
    def test_cn_support_select_rejects_other_screens(self, screenshot):
        _load_cn_support_select_assets()
        image = cv2.imread(str(Path(__file__).parent / "test_data/screenshots" / screenshot))
        assert image is not None
        for frame in (image, cv2.resize(image, (1280, 720), interpolation=cv2.INTER_AREA)):
            # A higher-scoring correct screen must not hide a false positive.
            result = mash_cv._detect_screen(frame, ["SupportSelect"])
            assert result["screen"] == "Unknown", (frame.shape, result)

    @pytest.mark.parametrize("width", [1920, 1280])
    def test_cn_ap_foreground_beats_stronger_background(self, width):
        from mash_cv import cv, template_matching

        _load_cn_support_select_assets()
        cv._set_server("CN")
        folder = Path(__file__).parent / "test_data/screenshots"
        height = width * 9 // 16

        def read(name):
            image = cv2.imread(str(folder / name))
            assert image is not None
            return cv2.resize(image, (width, height), interpolation=cv2.INTER_AREA)

        for name in ("ap_recovery_cn_new_item_label.png", "ap_recovery_cn_gold_dialog.png",
                     "ap_recovery_cn_silver_dialog.png"):
            foreground = read(name)
            expected = cv._detect_screen(foreground, ["APRecovery"])
            assert expected["screen"] == "APRecovery"
            for base, capture in (("Battle", "battle_scene_cn.png"),
                                  ("TeamConfirm", "team_confirm_cn_olga.png"),
                                  ("Attack", "battle_speed_1_cn.png"),
                                  ("SupportSelect", "support_select.png"),
                                  ("BattleResultContinue", None)):
                # Reproduce simultaneous matches without changing the real AP
                # title, slider controls, foreground icon or lower button.
                image = foreground.copy()
                detect = runtime.config["screens"][base]["detect"]
                if capture:
                    background = read(capture)
                    for probe in detect.get("requiredTemplates") or detect.get("templateOptions") or [detect]:
                        r = probe["region"]
                        y, x = int(r["y"] * height), int(r["x"] * width)
                        area = np.s_[y:y+int(r["h"]*height), x:x+int(r["w"]*width)]
                        image[area] = background[area]
                else:
                    # The bundled Continue capture is JP. Use the CN text at
                    # the left of its search area, clear of the slider button.
                    key = detect["template"]
                    label = template_matching._scale_static_template_for_image(
                        cv._get_template(key), image, key)
                    if label.ndim == 2:
                        label = cv2.cvtColor(label, cv2.COLOR_GRAY2BGR)
                    y, x = int(0.77 * height), int(0.58 * width)
                    image[y:y+label.shape[0], x:x+label.shape[1]] = label
                underlying = cv._detect_screen(image, [base])
                assert underlying["screen"] == base, (name, base, underlying)
                if base in ("Battle", "BattleResultContinue") and "apSliderTemplate" not in expected:
                    assert underlying["score"] > expected["score"]
                result = cv._detect_screen(image)
                assert result["screen"] == "APRecovery", (name, base, result)
                assert result.get("apSliderTemplate") == expected.get("apSliderTemplate")

    def test_cn_ap_rejects_normal_battle_cards_results_and_team_frames(self):
        from mash_cv import cv

        _load_cn_support_select_assets()
        cv._set_server("CN")
        folder = Path(__file__).parent / "test_data/screenshots"
        paths = [*folder.glob("battle*.png"), *folder.glob("battle*.jpg"),
                 *folder.glob("team_confirm*.png"), folder / "team/cn_confirm_battle_start.png",
                 *folder.glob("interlude*/battle-ready.jpg"), *folder.glob("interlude*/result*.jpg"),
                 folder / "support_select.png"]
        for path in paths:
            image = cv2.imread(str(path))
            assert image is not None, path
            for frame in (image, cv2.resize(image, (1280, 720), interpolation=cv2.INTER_AREA)):
                assert cv._detect_screen(frame, ["APRecovery"])["screen"] == "Unknown", path

    @pytest.mark.parametrize("width", [1920, 1280])
    @pytest.mark.parametrize("fruit,icon", [
        ("silver", "items/item_apple_silver"),
        ("bronze", "items/item_apple_bronzed_cobalt"),
        ("copper", "items/item_apple_bronze"),
    ])
    def test_cn_apple_slider_over_battle_requires_the_same_foreground_item(self, monkeypatch, width, fruit, icon):
        from mash_cv import cv
        from mash_cv.stream import ScrcpyStream

        _load_cn_support_select_assets()
        cv._set_server("CN")
        folder = Path(__file__).parent / "test_data"
        def read(name):
            src = cv2.imread(str(folder / name))
            assert src is not None
            return cv2.resize(src, (width, width * 9 // 16), interpolation=cv2.INTER_AREA)

        image = read(f"screenshots/ap_recovery_cn_{fruit}_dialog.png")
        # The exposed wave counter still independently matches the battle template.
        assert cv._detect_screen(image, ["Battle"])["screen"] == "Battle"
        detected = cv._detect_screen(image)
        assert detected["screen"] == "APRecovery"
        assert detected["apSliderTemplate"] == icon

        source = ScrcpyStream("unused", serial="offline")
        monkeypatch.setattr(cv, "stream", source)
        monkeypatch.setattr(source, "is_decoder_alive", lambda: True)
        source._publish_frame(image)
        monkeypatch.setattr(cv, "_frozen_snapshot", source.get_latest_snapshot())
        assert cv._dispatch_command_inner("detect", {})["apSliderTemplate"] == icon
        region = dict(x=0.26, y=0.17, w=0.065, h=0.12)

        def verify(frame, expected_icon=icon):
            source._publish_frame(frame)
            # Give even a wrong frame matching luma to exercise the independent
            # screen + item check, not just the stale brightness veto.
            req = dict(afterFrameId=1, screen="APRecovery", apSliderTemplate=expected_icon,
                       regions=[region], baseline=[cv._read_region_luma(frame, region)["meanLuma"]])
            return cv._dispatch_command_inner("verify_confirmation", req)["ok"]

        assert verify(image)
        assert not verify(image, None)
        assert not verify(image, "items/item_apple_gold")
        other = "silver" if fruit != "silver" else "bronze"
        assert not verify(read(f"screenshots/ap_recovery_cn_{other}_dialog.png"))
        for fixed in ("gold", "saint_quartz"):
            frame = read(f"screenshots/ap_recovery_cn_{fixed}_dialog.png")
            assert cv._detect_screen(frame)["screen"] == "APRecovery"
            assert verify(frame, None)
            assert not verify(frame)
        for name in ("screenshots/battle_scene_cn.png",
                     "real_feedback/images/cn_revive_retreat_confirm_dialog_real.jpg"):
            frame = read(name)
            assert cv._detect_screen(frame)["screen"] == "Battle"
            assert not verify(frame)
            assert not verify(frame, None)
        for left, top, right, bottom in [(0.24, 0.15, 0.35, 0.32), (0.25, 0.35, 0.32, 0.48),
                                         (0.68, 0.35, 0.75, 0.48), (0.67, 0.76, 0.76, 0.86)]:
            incomplete = image.copy()
            h = image.shape[0]
            incomplete[round(top*h):round(bottom*h), round(left*width):round(right*width)] = 0
            assert not verify(incomplete)
        cv._set_server("JP")
        assert "apSliderTemplate" not in cv._detect_screen(image)

    def test_cn_speed_one_card_screen_detects_as_attack(self):
        repo_root = Path(__file__).resolve().parents[3]
        templates_dir = repo_root / "src-tauri/resources/servers/cn/templates"
        cv_json = repo_root / "src-tauri/resources/servers/cn/cv.json"
        screenshot = (
            Path(__file__).parent
            / "test_data/screenshots/battle_speed_1_cn.png"
        )

        mash_cv._load_templates(str(templates_dir))
        mash_cv._load_config(str(cv_json))
        img = cv2.imread(str(screenshot))
        assert img is not None

        for frame in (
            img,
            cv2.resize(img, (2560, 1440), interpolation=cv2.INTER_CUBIC),
        ):
            result = mash_cv._detect_screen(frame, ["Battle", "Attack", "BattleResultBond", "BattleResultBondLevelUp", "BattleResultExp", "BattleResultExpLevelUp", "BattleResultMasterLevelUp", "BattleResultLoot", "BattleResultLootEvent"])
            assert result["screen"] == "Attack"
            assert result["score"] >= 0.30

    def test_battle_speed_templates_probe_level_two_before_level_one(self):
        screenshots = Path(__file__).parent / "test_data/screenshots"
        speed_one = cv2.imread(str(screenshots / "battle_speed_1_cn.png"))
        speed_two = cv2.imread(str(screenshots / "battle_command.png"))
        assert speed_one is not None
        assert speed_two is not None

        repo_root = Path(__file__).resolve().parents[3]
        cn_resources = repo_root / "src-tauri/resources/servers/cn"
        mash_cv._load_templates(str(cn_resources / "templates"))
        mash_cv._load_config(str(cn_resources / "cv.json"))
        assert not mash_cv._find_element_by_name(
            speed_one, "Attack", "battle_speed_2"
        )["found"]
        assert mash_cv._find_element_by_name(
            speed_one, "Attack", "battle_speed_1"
        )["found"]

        jp_resources = repo_root / "src-tauri/resources/servers/jp"
        mash_cv._load_templates(str(jp_resources / "templates"))
        mash_cv._load_config(str(jp_resources / "cv.json"))
        assert mash_cv._find_element_by_name(
            speed_two, "Attack", "battle_speed_2"
        )["found"]
        assert mash_cv._detect_screen(speed_two)["screen"] == "Attack"

    @pytest.mark.parametrize(
        ("server", "screenshot_name", "level", "optimal_scale"),
        [
            ("cn", "battle_speed_1_cn.png", 1, 1.82),
            ("jp", "battle_command.png", 2, 1.86),
        ],
    )
    def test_battle_speed_template_scale_is_best_across_resolutions(
        self, server, screenshot_name, level, optimal_scale
    ):
        from mash_cv import cv as cv_module

        repo_root = Path(__file__).resolve().parents[3]
        resources = repo_root / "src-tauri/resources/servers" / server
        mash_cv._load_templates(str(resources / "templates"))
        key = f"battle/button_battle_speed_{level}"
        template = mash_cv.templates[key]
        region = (
            {"x": 0.873, "y": 0.056, "w": 0.026, "h": 0.060}
            if level == 1
            else {"x": 0.862, "y": 0.056, "w": 0.050, "h": 0.060}
        )
        screenshot = Path(__file__).parent / "test_data/screenshots" / screenshot_name
        original = cv2.imread(str(screenshot))
        assert original is not None
        alternate_size = (2560, 1440) if original.shape[1] == 1920 else (1920, 1080)
        interpolation = cv2.INTER_CUBIC if alternate_size[0] > original.shape[1] else cv2.INTER_AREA
        alternate = cv2.resize(original, alternate_size, interpolation=interpolation)

        candidate_scales = [1.0, 1.5, 1.7, 1.8, optimal_scale, 1.9, 2.0]
        minimum_scores = {}
        for scale in candidate_scales:
            minimum_scores[scale] = min(
                cv_module._score_template_region(
                    frame,
                    template,
                    region,
                    0.0,
                    key,
                    template_scale=scale,
                )["score"]
                for frame in (original, alternate)
            )

        assert max(minimum_scores, key=minimum_scores.get) == optimal_scale
        assert minimum_scores[optimal_scale] >= 0.97

    def test_templates_list_takes_best_variant(self):
        """A screen carrying multiple variant templates should match when
        *any* variant is present in the frame, and the reported score
        should be the best-matching variant's score.

        Mirrors the production layout where ``BattleResultFriendRequest``
        on CN ships both a light-background and a dark-background skin
        of the friend-request prompt under the same screen name."""
        patch = _gradient_patch(20)
        patch_3ch = cv2.merge([patch, patch, patch])
        img = _make_bgr_image(200, 200, bgr=(200, 200, 200))
        img[10:30, 10:30] = patch_3ch

        # ``light`` doesn't appear in ``img``; ``dark`` does. The detector
        # should still flag the screen because ``dark`` is a variant of
        # the same screen.
        light_only = _gradient_patch(20)
        light_only[:] = 0  # solid black, won't correlate with the patch
        mash_cv.templates["light"] = light_only
        mash_cv.templates["dark"] = patch.copy()
        mash_cv._set_config({
            "screens": {
                "FriendRequest": {
                    "detect": {
                        "templates": ["light", "dark"],
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.8,
                    }
                }
            }
        })
        result = mash_cv._detect_screen(img)
        assert result["screen"] == "FriendRequest"
        assert result["score"] >= 0.8

    def test_templates_list_skips_when_no_variant_matches(self):
        """If none of the listed variants are in the frame, the screen
        must stay Unknown — variants are alternatives, not 'either-or-also'."""
        # The frame contains a horizontal gradient; the variant templates
        # are inverted / vertical gradients, both with non-trivial
        # variance but anti-correlated with the patch in the frame.
        horizontal = _gradient_patch(20)
        vertical = horizontal.T.copy()
        inverted = (255 - horizontal).copy()
        mash_cv.templates["light"] = vertical
        mash_cv.templates["dark"] = inverted

        patch_3ch = cv2.merge([horizontal, horizontal, horizontal])
        img = _make_bgr_image(200, 200, bgr=(200, 200, 200))
        img[10:30, 10:30] = patch_3ch

        mash_cv._set_config({
            "screens": {
                "FriendRequest": {
                    "detect": {
                        "templates": ["light", "dark"],
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.95,
                    }
                }
            }
        })
        result = mash_cv._detect_screen(img)
        assert result["screen"] == "Unknown"

    def test_required_templates_all_must_match(self):
        """requiredTemplates are an AND condition for a single screen."""
        first = _gradient_patch(20)
        second = _gradient_patch(12)
        second = (255 - second).copy()
        img = _make_bgr_image(200, 200, bgr=(200, 200, 200))
        img[10:30, 10:30] = cv2.merge([first, first, first])
        img[80:92, 120:132] = cv2.merge([second, second, second])

        mash_cv.templates["left_anchor"] = first.copy()
        mash_cv.templates["refresh_button"] = second.copy()
        mash_cv._set_config({
            "screens": {
                "SupportSelect": {
                    "detect": {
                        "requiredTemplates": [
                            {
                                "template": "left_anchor",
                                "region": {"x": 0.0, "y": 0.0, "w": 0.5, "h": 0.5},
                                "threshold": 0.8,
                            },
                            {
                                "template": "refresh_button",
                                "region": {"x": 0.5, "y": 0.3, "w": 0.4, "h": 0.4},
                                "threshold": 0.8,
                            },
                        ]
                    }
                }
            }
        })

        result = mash_cv._detect_screen(img)
        assert result["screen"] == "SupportSelect"
        assert result["score"] >= 0.8

    def test_required_templates_skip_when_any_probe_misses(self):
        """A partial requiredTemplates match must not identify the screen."""
        patch = _gradient_patch(20)
        missing = (255 - patch).copy()
        img = _make_bgr_image(200, 200, bgr=(200, 200, 200))
        img[10:30, 10:30] = cv2.merge([patch, patch, patch])

        mash_cv.templates["left_anchor"] = patch.copy()
        mash_cv.templates["refresh_button"] = missing
        mash_cv._set_config({
            "screens": {
                "SupportSelect": {
                    "detect": {
                        "requiredTemplates": [
                            {
                                "template": "left_anchor",
                                "region": {"x": 0.0, "y": 0.0, "w": 0.5, "h": 0.5},
                                "threshold": 0.8,
                            },
                            {
                                "template": "refresh_button",
                                "region": {"x": 0.5, "y": 0.5, "w": 0.5, "h": 0.5},
                                "threshold": 0.8,
                            },
                        ]
                    }
                }
            }
        })

        result = mash_cv._detect_screen(img)
        assert result["screen"] == "Unknown"

    def test_templates_list_falls_back_to_legacy_template_key(self):
        """``template`` (singular) keeps working when ``templates`` is
        absent — the new schema is purely additive."""
        patch = _gradient_patch(20)
        patch_3ch = cv2.merge([patch, patch, patch])
        img = _make_bgr_image(200, 200, bgr=(200, 200, 200))
        img[10:30, 10:30] = patch_3ch

        mash_cv.templates["legacy"] = patch.copy()
        mash_cv._set_config({
            "screens": {
                "Legacy": {
                    "detect": {
                        "template": "legacy",
                        "region": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0},
                        "threshold": 0.8,
                    }
                }
            }
        })
        result = mash_cv._detect_screen(img)
        assert result["screen"] == "Legacy"
        assert result["score"] >= 0.8

    def test_load_templates_can_append_with_key_prefix(self, tmp_path):
        shared_dir = tmp_path / "shared"
        server_dir = tmp_path / "server"
        shared_dir.mkdir()
        server_dir.mkdir()

        shared_patch = _gradient_patch(20)
        server_patch = (255 - shared_patch).copy()
        _save_image(shared_patch, str(shared_dir / "screen_support_select.png"))
        _save_image(server_patch, str(server_dir / "screen_support_select.png"))

        result = mash_cv._load_templates(str(shared_dir), key_prefix="shared")
        assert result["ok"] is True
        assert "shared/screen_support_select" in mash_cv.templates

        result = mash_cv._load_templates(str(server_dir), append=True)
        assert result["ok"] is True
        assert "screen_support_select" in mash_cv.templates
        assert "shared/screen_support_select" in mash_cv.templates
        assert not np.array_equal(
            mash_cv.templates["screen_support_select"],
            mash_cv.templates["shared/screen_support_select"],
        )

    def test_load_config_can_merge_shared_and_server_screens(self, tmp_path):
        shared_path = tmp_path / "shared.json"
        server_path = tmp_path / "server.json"
        shared_path.write_text(
            json.dumps({
                "screens": {
                    "SupportSelect": {
                        "detect": {
                            "requiredTemplates": [
                                {
                                    "template": "shared/screen_support_select",
                                    "region": {"x": 0, "y": 0, "w": 0.045, "h": 0.233},
                                    "threshold": 0.75,
                                }
                            ]
                        }
                    }
                }
            }),
            encoding="utf-8",
        )
        server_path.write_text(
            json.dumps({
                "screens": {
                    "SupportSelect": {
                        "variants": {
                            "main": {
                                "elements": {
                                    "support_scroll_end": {
                                        "template": "support_scroll_end"
                                    }
                                }
                            }
                        }
                    }
                }
            }),
            encoding="utf-8",
        )

        assert mash_cv._load_config(str(shared_path))["ok"] is True
        assert mash_cv._load_config(str(server_path), merge=True)["ok"] is True

        support = mash_cv._get_config()["screens"]["SupportSelect"]
        assert "requiredTemplates" in support["detect"]
        assert "variants" in support

    def test_cn_friend_request_dark_template_is_bundled(self):
        """The dark-skin friend-request template must ship in the CN
        templates dir and be referenced in cn/cv.json — otherwise the
        dark prompt slips through and the runner stops tapping skip."""
        repo_root = os.path.normpath(
            os.path.join(os.path.dirname(__file__), "..", "..", "..")
        )
        cn_templates = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "templates"
        )
        cn_cv_json = os.path.join(
            repo_root, "src-tauri", "resources", "servers", "cn", "cv.json"
        )
        if not (os.path.isdir(cn_templates) and os.path.isfile(cn_cv_json)):
            pytest.skip("CN server resources not available in this checkout")

        light_path = os.path.join(
            cn_templates, "battle-result/text_battle_result_friend_request.png"
        )
        dark_path = os.path.join(
            cn_templates, "battle-result/text_battle_result_friend_request_dark.png"
        )
        assert os.path.isfile(light_path), light_path
        assert os.path.isfile(dark_path), dark_path

        with open(cn_cv_json, "r", encoding="utf-8") as f:
            cfg = json.load(f)
        detect = cfg["screens"]["BattleResultFriendRequest"]["detect"]
        keys = detect.get("templates") or [detect.get("template")]
        assert "battle-result/text_battle_result_friend_request" in keys
        assert "battle-result/text_battle_result_friend_request_dark" in keys
