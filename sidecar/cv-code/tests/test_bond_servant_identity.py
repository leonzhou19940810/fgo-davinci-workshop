"""Bond rewards must resolve the complete displayed name to the right servant."""

from mash_cv import bond_reading as _bond_reading
from mash_cv import template_matching as _template_matching
import json
from pathlib import Path
import numpy as np
import pytest
from mash_cv import cv, runtime


@pytest.fixture
def servant_catalog(monkeypatch):
    # Public catalog metadata only; no account data or device captures.
    catalog = [
        {"id": 704000, "collectionNo": 309, "nameCN": "摩根", "nameJP": "モルガン"},
        {
            "id": 505300,
            "collectionNo": 385,
            "nameCN": "雨之魔女梣",
            "nameJP": "雨の魔女トネリコ",
            "overWriteServantNames": [
                {"ids": [2], "nameCN": "救世主梣", "nameJP": "救世主トネリコ"},
                {"ids": [3, 4], "nameCN": "水妃摩根", "nameJP": "水妃モルガン"},
            ],
        },
        {"id": 503300, "collectionNo": 192, "nameCN": "喀耳刻", "nameJP": "キルケー"},
    ]
    monkeypatch.setattr(runtime, "_load_servant_catalog", lambda: catalog)
    return catalog


@pytest.mark.parametrize(
    ("text", "field", "expected_id", "expected_no"),
    [
        ("水妃摩根", "nameCN", 505300, 385),
        ("救世主梣", "nameCN", 505300, 385),
        ("雨之魔女梣", "nameCN", 505300, 385),
        ("摩根", "nameCN", 704000, 309),
        ("水妃モルガン", "nameJP", 505300, 385),
        ("モルガン", "nameJP", 704000, 309),
        ("喀耳刻", "nameCN", 503300, 192),
    ],
)
def test_bond_servant_identity_uses_ascension_names(
    servant_catalog, text, field, expected_id, expected_no
):
    result = cv._best_servant_match(text, field)
    assert result["id"] == expected_id
    assert result["collectionNo"] == expected_no
    assert result["name"] == text
    assert result["score"] == 1.0


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("从者币（水妃摩根）×40获得(+12,036)", "水妃摩根"),
        ("从者币（喀耳刻）×20获得748(+15.986)48(+12,036)", "喀耳刻"),
        ("サーヴァントコイン（スパルタクス）×5獲得", "スパルタクス"),
        ("8サーヴァントコイン（スパルタクス）×5獲得", "スパルタクス"),
        ("从者币（贞德〔Alter〕）×20获得", "贞德〔Alter〕"),
        ("从者币 水妃摩根 ×40 获得 (+12,036)", "水妃摩根"),
    ],
)
def test_bond_coin_name_ends_before_reward_and_background_numbers(text, expected):
    result = cv._extract_bond_servant_name(text, ["从者币", "サーヴァントコイン"])
    assert result == expected


@pytest.mark.parametrize("text", ["未知水妃摩根", "水妃摩根未知", "水妃", "未知摩根"])
def test_bond_unknown_variant_does_not_select_a_known_substring(servant_catalog, text):
    result = cv._best_servant_match(text, "nameCN")
    assert result["score"] < cv.BOND_LEVEL_SERVANT_MATCH_THRESHOLD


def test_bond_match_keeps_small_ocr_error_tolerance(servant_catalog):
    result = cv._best_servant_match("水妃摩楣", "nameCN")
    assert result["id"] == 505300
    assert result["score"] >= cv.BOND_LEVEL_SERVANT_MATCH_THRESHOLD


def test_bond_match_accepts_server_name_and_snake_case_aliases(servant_catalog):
    servant_catalog.append({
        "id": 10,
        "collectionNo": 10,
        "nameCN": "旧显示名",
        "name_cn_server": "当前显示名",
        "over_write_servant_names": [{"name_cn": "当前灵基名"}],
    })
    for name in ("当前显示名", "当前灵基名"):
        result = cv._best_servant_match(name, "nameCN")
        assert result["id"] == 10
        assert result["name"] == name
        assert result["score"] == 1.0


def test_bond_ambiguous_name_does_not_choose_by_catalog_order(servant_catalog):
    servant_catalog.append({"id": 10, "collectionNo": 10, "nameCN": "水妃摩根"})
    result = cv._best_servant_match("水妃摩根", "nameCN")
    assert (result["id"], result["collectionNo"]) == (None, None)
    assert (result["name"], result["score"]) == ("水妃摩根", 1.0)
    # A misread name that is equally near to both stays unknown.
    result = cv._best_servant_match("水妃摩楣", "nameCN")
    assert result["score"] < cv.BOND_LEVEL_SERVANT_MATCH_THRESHOLD


def test_bond_identity_preserves_x_in_servant_names(servant_catalog):
    servant_catalog.extend([
        {"id": 1, "collectionNo": 1, "nameCN": "谜之女主角X"},
        {"id": 2, "collectionNo": 2, "nameCN": "谜之女主角XX"},
    ])
    assert cv._best_servant_match("谜之女主角X", "nameCN")["id"] == 1
    assert cv._best_servant_match("谜之女主角XX", "nameCN")["id"] == 2


def test_bond_identity_uses_shared_verified_short_name(servant_catalog):
    result = cv._best_servant_match("梣", "nameCN")
    assert result["id"] == 505300
    assert result["collectionNo"] == 385
    assert result["name"] == "梣"
    assert result["score"] == 1.0
    assert cv._best_servant_match("摩根", "nameCN")["id"] == 704000
    assert cv._best_servant_match("梣", "nameJP")["score"] < cv.BOND_LEVEL_SERVANT_MATCH_THRESHOLD


@pytest.mark.parametrize("mismatch_field", ["id", "collectionNo"])
def test_bond_shared_alias_requires_both_catalog_ids(servant_catalog, mismatch_field):
    servant_catalog[1][mismatch_field] = 999
    result = cv._best_servant_match("梣", "nameCN")
    assert result["score"] < cv.BOND_LEVEL_SERVANT_MATCH_THRESHOLD


def test_bond_shared_alias_cannot_supply_a_missing_catalog_identity(servant_catalog):
    servant_catalog.pop(1)
    result = cv._best_servant_match("梣", "nameCN")
    assert result["score"] < cv.BOND_LEVEL_SERVANT_MATCH_THRESHOLD


def test_bond_shared_alias_reads_all_names_without_crossing_identity(
    monkeypatch, servant_catalog, tmp_path
):
    assets = tmp_path / "assets"
    assets.mkdir()
    (assets / "servant_identity_aliases.json").write_text(json.dumps({
        "schemaVersion": 1,
        "entries": [{"collectionNo": 385, "atlasId": 505300, "cnNames": ["梣", "术阶别名"]}],
    }), encoding="utf-8")
    monkeypatch.setattr(runtime, "__file__", str(tmp_path / "runtime.py"))
    runtime._load_bond_identity_aliases.cache_clear()
    try:
        for name in ("梣", "术阶别名"):
            result = cv._best_servant_match(name, "nameCN")
            assert result["id"] == 505300
            assert result["name"] == name
        assert "梣" not in cv._bond_servant_names(servant_catalog[0], "nameCN")
        assert "术阶别名" not in cv._bond_servant_names(servant_catalog[0], "nameCN")
    finally:
        runtime._load_bond_identity_aliases.cache_clear()


def test_nine_bond_before_coin_row_matches_runner_input(monkeypatch):
    monkeypatch.setattr(_bond_reading, "_bond_level_read_config", lambda: {
        "servantCoinKeywords": ["从者币"], "servantNameField": "nameCN",
    })
    monkeypatch.setattr(runtime, "_get_template", lambda _: np.zeros((1, 1)))
    monkeypatch.setattr(_template_matching, "_match_template_region_multiscale", lambda *args: {
        "found": True, "x": 0.54, "y": 0.58, "score": 0.90,
    })
    monkeypatch.setattr(_bond_reading, "_read_bond_level_after", lambda *args: {
        "found": True, "value": 9, "score": 0.96,
    })
    monkeypatch.setattr(runtime, "_ocr_region", lambda *args: {"fragments": []})
    result = cv._read_bond_level_up(np.zeros((1, 1, 3), dtype=np.uint8))
    fixture = Path(__file__).with_name("test_data") / "cn_bond_level_9_before_coins.json"
    assert result == json.loads(fixture.read_text(encoding="utf-8"))


@pytest.mark.parametrize("catalog_available", [True, False])
def test_bond10_reader_preserves_level_and_uses_correct_coin_identity(
    monkeypatch, servant_catalog, catalog_available
):
    if not catalog_available:
        servant_catalog.clear()
    monkeypatch.setattr(_bond_reading, "_bond_level_read_config", lambda: {
        "servantCoinKeywords": ["从者币"], "servantNameField": "nameCN",
    })
    monkeypatch.setattr(runtime, "_get_template", lambda _: np.zeros((1, 1)))
    monkeypatch.setattr(_template_matching, "_match_template_region_multiscale", lambda *args: {
        "found": True, "x": 0.54, "y": 0.58, "score": 0.90,
    })
    monkeypatch.setattr(_bond_reading, "_read_bond_level_after", lambda *args: {
        "found": True, "value": 10, "score": 0.96,
    })
    monkeypatch.setattr(runtime, "_ocr_region", lambda *args: {"fragments": [
        {
            "text": "从者币（水妃摩根）×40获得",
            "region": {"x": 0.55, "y": 0.70, "w": 0.30, "h": 0.05},
            "ocrConfidence": 0.99,
        },
        {
            "text": "(+12,036)",
            "region": {"x": 0.84, "y": 0.68, "w": 0.09, "h": 0.05},
            "ocrConfidence": 0.98,
        },
    ]})

    result = cv._read_bond_level_up(np.zeros((1, 1, 3), dtype=np.uint8), debug=True)

    assert result["ok"] is True
    assert result["bondLevelAfter"] == 10
    if catalog_available:
        assert result["servantName"] == "水妃摩根"
        assert result["servantNameMatched"] == "水妃摩根"
        assert result["servantId"] == 505300
        assert result["servantCollectionNo"] == 385
    else:
        assert "servantId" not in result


def test_bond10_hands_on_a_name_that_two_servants_share(monkeypatch, servant_catalog):
    # The run of 2026-12-27 19:19: 莫德雷德 (No.76) reached 10 and the farm stopped.
    servant_catalog.extend([
        {"id": 100900, "collectionNo": 76, "nameCN": "莫德雷德"},
        {"id": 401300, "collectionNo": 132, "nameCN": "莫德雷德"},
    ])
    monkeypatch.setattr(_bond_reading, "_bond_level_read_config", lambda: {
        "servantCoinKeywords": ["从者币"], "servantNameField": "nameCN",
    })
    monkeypatch.setattr(runtime, "_get_template", lambda _: np.zeros((1, 1)))
    monkeypatch.setattr(_template_matching, "_match_template_region_multiscale", lambda *args: {
        "found": True, "x": 0.54, "y": 0.58, "score": 0.90,
    })
    monkeypatch.setattr(_bond_reading, "_read_bond_level_after", lambda *args: {
        "found": True, "value": 10, "score": 0.96,
    })
    monkeypatch.setattr(runtime, "_ocr_region", lambda *args: {"fragments": [{
        "text": "从者币（莫德雷德）×40获得36(+6,152)",
        "region": {"x": 0.55, "y": 0.70, "w": 0.30, "h": 0.05},
        "ocrConfidence": 0.97,
    }]})
    result = cv._read_bond_level_up(np.zeros((1, 1, 3), dtype=np.uint8))
    assert result["ok"] is True
    assert result["servantNameMatched"] == "莫德雷德"
    assert result["servantId"] is None
