from pathlib import Path

import cv2
import pytest

from mash_cv import cv
from mash_cv.host.io import read_image

ROOT = Path(__file__).resolve().parents[3]
SCREENS = ["Enhancement", "ServantEnhancement"]


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_cn_enhancement_pages_and_servant_list(width):
    assets = ROOT / "src-tauri/resources/servers/cn"
    cv._load_config(str(assets / "cv.json"))
    cv._load_templates(str(assets / "templates"))
    for name, screen, variant in [
        ("terminal", "Unknown", None),
        ("menu", "Enhancement", None),
        ("main", "ServantEnhancement", "main"),
        ("list", "ServantEnhancement", "servantSelect"),
    ]:
        frame = read_image(str(Path(__file__).parent / "test_data/cn_enhancement" / f"{name}.png"))
        frame = cv2.resize(frame, (width, width * 9 // 16))
        assert cv._detect_screen(frame, SCREENS)["screen"] == screen
        if variant:
            for candidate in ("main", "servantSelect"):
                assert cv._find_element_by_name(frame, screen, f"variants.{candidate}.detect")["found"] == (candidate == variant)


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_cn_navigation_buttons_are_specific_to_their_menu(width):
    assets = ROOT / "src-tauri/resources/servers/cn"
    cv._load_config(str(assets / "cv.json"))
    cv._load_templates(str(assets / "templates"))
    cases = {
        "terminal": {"terminalTitle", "terminalMenu"},
        "open_menu": {"terminalTitle", "terminalEnhance"},
        "menu": {"servantEntry"},
        "shifted_menu": {"servantEntry"},
        "main": set(),
        "list": set(),
    }
    for name, expected in cases.items():
        frame = read_image(str(Path(__file__).parent / "test_data/cn_enhancement" / f"{name}.png"))
        frame = cv2.resize(frame, (width, width * 9 // 16))
        detected = {
            element for element in ("terminalTitle", "terminalMenu", "terminalEnhance", "servantEntry")
            if cv._find_element_by_name(frame, "Enhancement", element)["found"]
        }
        assert detected == expected, (name, detected)
        dimmed = cv2.convertScaleAbs(frame, alpha=0.52)
        for button in expected - {"terminalTitle"}:
            assert not cv._find_element_by_name(dimmed, "Enhancement", button)["found"]


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_cn_craft_essence_entry_and_page(width):
    resources = ROOT / "src-tauri/resources/servers"
    cv._load_config(str(resources / "shared/cv.json"))
    cv._load_config(str(resources / "cn/cv.json"), merge=True)
    cv._load_templates(str(resources / "shared/templates"), key_prefix="shared")
    cv._load_templates(str(resources / "cn/templates"), append=True)
    page = ("icon_enhancement_result", "element_enhancement_ce_stripe")
    for name, has_entry, has_page in [
        ("menu", False, False), ("menu_campaign", True, False), ("craft_essence", False, True),
        ("terminal", False, False), ("open_menu", False, False), ("main", False, False),
        ("list", False, False), ("selected_low", False, False), ("bond-scroll1", False, False),
    ]:
        frame = read_image(str(Path(__file__).parent / "test_data/cn_enhancement" / f"{name}.png"))
        frame = cv2.resize(frame, (width, width * 9 // 16))
        entry = cv._find_element_by_name(frame, "Enhancement", "craftEssenceEntry")
        assert entry["found"] == has_entry, (name, entry["score"])
        found = [cv._find_element_by_name(frame, "CraftEssenceEnhancement", key)["found"] for key in page]
        assert all(found) == has_page, (name, found)
        if has_entry:
            dimmed = cv2.convertScaleAbs(frame, alpha=0.52)
            assert not cv._find_element_by_name(dimmed, "Enhancement", "craftEssenceEntry")["found"]


@pytest.mark.parametrize("width", [1280, 1920, 2560])
def test_cn_selected_level_requires_an_active_target(width):
    assets = ROOT / "src-tauri/resources/servers/cn"
    cv._load_config(str(assets / "cv.json"))
    cv._load_templates(str(assets / "templates"))
    for name in ("selected_low", "selected_cap", "main", "list"):
        frame = read_image(str(Path(__file__).parent / "test_data/cn_enhancement" / f"{name}.png"))
        frame = cv2.resize(frame, (width, width * 9 // 16))
        matches = [cv._find_element_by_name(frame, "ServantEnhancement", key)["found"]
                   for key in ("detect", "variants.main.detect", "targetSelected", "levelSlash")]
        assert all(matches) == name.startswith("selected"), (width, name, matches)


@pytest.mark.parametrize("name,expected", [
    ("scroll1", {"synthesisMenuTitle", "bondEntry"}),
    ("targets", {"bondTitle", "bondEmpty"}),
    ("selection", {"bondTitle", "bondSelect"}),
    ("preview", {"bondTitle", "bondReselect"}),
])
def test_cn_bond_limit_menu_and_target_variants(name, expected):
    assets = ROOT / "src-tauri/resources/servers/cn"
    cv._load_config(str(assets / "cv.json"))
    cv._load_templates(str(assets / "templates"))
    frame = read_image(str(Path(__file__).parent / "test_data/cn_enhancement" / f"bond-{name}.png"))
    keys = ("synthesisMenuTitle", "bondEntry", "bondTitle", "bondEmpty", "bondSelect", "bondReselect")
    assert {k for k in keys if cv._find_element_by_name(frame, "Enhancement", k)["found"]} == expected
