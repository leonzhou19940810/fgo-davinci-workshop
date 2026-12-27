"""Bond level-up screen and servant identity recognition.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from typing import Optional
import difflib
import numpy as np
import re
import unicodedata
from mash_cv import recognition_geometry as _recognition_geometry
from mash_cv import support_text as _support_text
from mash_cv import template_matching as _template_matching

BOND_LEVEL_UP_SCREEN = "BattleResultBondLevelUp"
BOND_LEVEL_DIGIT_TEMPLATE_PREFIX = "digit/digit_"
BOND_LEVEL_DIGIT_THRESHOLD = 0.85
BOND_LEVEL_DIGIT_SCORE_MARGIN = 0.12
BOND_LEVEL_DIGIT_MIN_HEIGHT = 0.04
BOND_LEVEL_SERVANT_MATCH_THRESHOLD = 0.72
BOND_LEVEL_TEMPLATE_SCALES = (1.0, 1.4, 1.8, 2.0, 2.2, 2.4, 2.5, 2.6, 2.8, 3.0)


def _bond_level_read_config() -> Optional[dict]:
    from mash_cv import cv as _runtime

    screen = _runtime.config.get("screens", {}).get(BOND_LEVEL_UP_SCREEN)
    if not isinstance(screen, dict):
        return None
    read = screen.get("read")
    return read if isinstance(read, dict) else None


def _bond_level_digit_candidates(img: np.ndarray, region: dict) -> tuple[list[dict], list[int]]:
    from mash_cv import cv as _runtime

    refs: list[tuple[int, np.ndarray]] = []
    missing: list[int] = []
    for digit in range(10):
        tmpl = _runtime._get_template(f"{BOND_LEVEL_DIGIT_TEMPLATE_PREFIX}{digit}")
        if tmpl is None:
            missing.append(digit)
        else:
            refs.append((digit, tmpl))
    if missing:
        return [], missing

    candidates: list[dict] = []
    for digit, tmpl in refs:
        pending_regions = [region]
        while pending_regions:
            search_region = pending_regions.pop()
            match = _template_matching._match_template_region_multiscale(
                img,
                tmpl,
                search_region,
                BOND_LEVEL_DIGIT_THRESHOLD,
                scales=BOND_LEVEL_TEMPLATE_SCALES,
            )
            if not match["found"]:
                continue
            matched_region = match["region"]
            if float(matched_region["h"]) < BOND_LEVEL_DIGIT_MIN_HEIGHT:
                continue
            candidates.append(
                {
                    "digit": digit,
                    "score": float(match["score"]),
                    "x": float(matched_region["x"]),
                    "y": float(matched_region["y"]),
                    "w": float(matched_region["w"]),
                    "h": float(matched_region["h"]),
                    "region": matched_region,
                    "scale": float(match.get("scale", 1.0)),
                }
            )
            # Exclude this glyph and search both sides for repeated digits such as 11.
            left_width = float(matched_region["x"]) - float(search_region["x"])
            if left_width > 0:
                pending_regions.append({**search_region, "w": left_width})
            right_x = float(matched_region["x"]) + float(matched_region["w"])
            right_width = float(search_region["x"]) + float(search_region["w"]) - right_x
            if right_width > 0:
                pending_regions.append({**search_region, "x": right_x, "w": right_width})
    return candidates, []


def _read_bond_level_after(img: np.ndarray, region: dict, debug: bool) -> dict:
    candidates, missing = _bond_level_digit_candidates(img, region)
    diag = {
        "region": dict(region),
        "missingDigitTemplates": missing,
        "candidates": candidates,
        "digits": [],
        "failReason": None,
    }
    if missing:
        diag["failReason"] = "missing_digit_templates"
        return {"found": False, "value": None, "score": 0.0, "failReason": diag["failReason"], **({"diagnostics": diag} if debug else {})}
    if not candidates:
        diag["failReason"] = "no_digit_candidates"
        return {"found": False, "value": None, "score": 0.0, "failReason": diag["failReason"], **({"diagnostics": diag} if debug else {})}

    kept = _recognition_geometry._nms_candidates(candidates, overlap_w=0.018, overlap_h=0.08)
    best_score = max(float(c["score"]) for c in kept)
    kept = [c for c in kept if float(c["score"]) >= best_score - BOND_LEVEL_DIGIT_SCORE_MARGIN]
    kept.sort(key=lambda c: float(c["x"]))
    diag["digits"] = [
        {"value": int(c["digit"]), "score": float(c["score"]), "region": c["region"]}
        for c in kept
    ]
    if not kept:
        diag["failReason"] = "no_digits_after_filter"
        return {"found": False, "value": None, "score": 0.0, "failReason": diag["failReason"], **({"diagnostics": diag} if debug else {})}

    value = int("".join(str(int(c["digit"])) for c in kept))
    result = {
        "found": True,
        "value": value,
        "score": min(float(c["score"]) for c in kept),
    }
    if debug:
        result["diagnostics"] = diag
    return result


def _bond_normalize_text(text: str) -> str:
    text = unicodedata.normalize("NFKC", str(text))
    drop = " \t\n\r\u3000・·.,。、;:!?-_／/|()（）[]【】「」『』〔〕×+"
    return "".join(ch for ch in text if ch not in drop).lower()


def _ocr_rows(fragments: list[dict]) -> list[dict]:
    rows: list[dict] = []
    for frag in sorted(fragments, key=lambda f: (float(f["region"]["y"]), float(f["region"]["x"]))):
        region = frag.get("region") or {}
        cy = float(region.get("y", 0.0)) + float(region.get("h", 0.0)) / 2.0
        row = next((r for r in rows if abs(float(r["cy"]) - cy) <= 0.03), None)
        if row is None:
            row = {"cy": cy, "fragments": []}
            rows.append(row)
        row["fragments"].append(frag)
        row["cy"] = sum(float(f["region"]["y"]) + float(f["region"]["h"]) / 2.0 for f in row["fragments"]) / len(row["fragments"])
    for row in rows:
        row["fragments"].sort(key=lambda f: float(f["region"]["x"]))
        row["text"] = "".join(str(f.get("text", "")) for f in row["fragments"])
        row["confidence"] = min((float(f.get("ocrConfidence", 0.0)) for f in row["fragments"]), default=0.0)
    return rows


def _row_matches_keyword(row_text: str, keywords: list[str]) -> bool:
    normalized = _bond_normalize_text(row_text)
    for keyword in keywords:
        key = _bond_normalize_text(keyword)
        if key and (key in normalized or _support_text._fuzzy_score(normalized, key) >= 0.72):
            return True
    return False


def _extract_bond_servant_name(row_text: str, keywords: list[str]) -> str:
    text = unicodedata.normalize("NFKC", str(row_text))
    keyword_patterns = [re.escape(unicodedata.normalize("NFKC", k)) for k in keywords if k]
    keyword_patterns.extend((r"サーヴァントコイ[ン]?", "从者币"))
    coin_label = re.search("|".join(keyword_patterns), text)
    if coin_label:
        # OCR can include the coin icon or a background total before the label.
        text = text[coin_label.end():]
    # The transparent reward overlay can share an OCR row with background
    # bond totals. Stop at the reward suffix before removing it; otherwise
    # those totals become part of the servant name.
    text = re.split(r"[xX×]\s*\d+|获得|獲得|取得", text, maxsplit=1)[0]
    text = text.strip(" \t\n\r()（）[]【】「」『』")
    return text.strip()


def _bond_servant_names(servant: dict, name_field: str) -> list[str]:
    from mash_cv import cv as _runtime

    fields = {
        "nameCN": ("nameCNServer", "name_cn_server", "nameCN", "name_cn"),
        "nameJP": ("nameJP", "name_jp"),
    }.get(name_field, (name_field,))
    aliases = next((
        servant[key]
        for key in ("overWriteServantNames", "overwriteServantNames", "over_write_servant_names")
        if isinstance(servant.get(key), list)
    ), [])
    names: list[str] = []
    for entry in [servant, *aliases]:
        if not isinstance(entry, dict):
            continue
        for field in fields:
            name = entry.get(field)
            if isinstance(name, str) and name.strip() and name.strip() not in names:
                names.append(name.strip())
    if name_field == "nameCN":
        # Shared with Rust identity checks. Supplemental names can only enrich
        # an existing catalog identity whose collection and Atlas IDs both match.
        identity = (servant.get("collectionNo"), servant.get("id"))
        for name in _runtime._load_bond_identity_aliases().get(identity, []):
            if name not in names:
                names.append(name)
    return names


def _best_servant_match(candidate_text: str, name_field: str) -> dict:
    from mash_cv import cv as _runtime

    catalog = _runtime._load_servant_catalog()
    unmatched = {"name": "", "id": None, "collectionNo": None, "score": 0.0}
    best = unmatched
    ambiguous = False
    candidate = _bond_normalize_text(candidate_text)
    if not candidate:
        return best
    for servant in catalog:
        if not isinstance(servant, dict):
            continue
        for name in _bond_servant_names(servant, name_field):
            normalized_name = _bond_normalize_text(name)
            if not normalized_name:
                continue
            if candidate == normalized_name:
                score = 1.0
            elif candidate in normalized_name or normalized_name in candidate:
                # A missing/unknown ascension name must not resolve to a
                # different servant whose shorter name happens to occur in it.
                continue
            else:
                score = difflib.SequenceMatcher(None, candidate, normalized_name).ratio()
            if score > float(best["score"]):
                best = {
                    "name": name,
                    "id": servant.get("id"),
                    "collectionNo": servant.get("collectionNo"),
                    "score": float(score),
                }
                ambiguous = False
            elif score == float(best["score"]) and (
                servant.get("id"), servant.get("collectionNo")
            ) != (best["id"], best["collectionNo"]):
                ambiguous = True
    if ambiguous:
        # A costume or class variant carries the very same name (莫德雷德 is both
        # No.76 and No.132). The name was read right, so hand it on without an
        # ID: the runner resolves it among the servants in the bound party.
        if float(best["score"]) == 1.0:
            return {**best, "id": None, "collectionNo": None}
        return unmatched
    return best


def _read_bond_level_up(img: np.ndarray, debug: bool = False) -> dict:
    from mash_cv import cv as _runtime

    read = _bond_level_read_config()
    diag: dict = {"failReason": None}
    if read is None:
        return {"ok": False, "reason": "missing_read_config", **({"diagnostics": diag} if debug else {})}

    anchor_cfg = read.get("anchor") or {}
    anchor_key = str(anchor_cfg.get("template", ""))
    anchor_tmpl = _runtime._get_template(anchor_key)
    anchor = _template_matching._match_template_region_multiscale(
        img,
        anchor_tmpl,
        anchor_cfg.get("region", _runtime.DEFAULT_REGION),
        float(anchor_cfg.get("threshold", 0.9)),
    )
    diag["anchor"] = anchor
    if not anchor.get("found"):
        diag["failReason"] = "anchor_not_found"
        return {"ok": False, "reason": diag["failReason"], **({"diagnostics": diag} if debug else {})}

    after_cfg = read.get("afterLevelRegion") or {}
    after_region = _recognition_geometry._clamp_norm_rect({
        "x": float(after_cfg.get("x", 0.84)),
        "y": float(anchor["y"]) + float(after_cfg.get("yOffsetFromAnchor", -0.065)),
        "w": float(after_cfg.get("w", 0.073)),
        "h": float(after_cfg.get("h", 0.13)),
    })
    level = _read_bond_level_after(img, after_region, debug)
    diag["afterLevelRegion"] = after_region
    if debug and "diagnostics" in level:
        diag["bondLevelAfter"] = level["diagnostics"]
    if not level.get("found"):
        diag["failReason"] = "bond_level_not_found"
        return {"ok": False, "reason": diag["failReason"], **({"diagnostics": diag} if debug else {})}

    # The level itself is the only datum required to apply the max-level
    # stopping rule. Name OCR is useful context for logs/debugging but must
    # not turn a correctly read level into a failed result: coin rows can be
    # absent while their reveal animation is still running.
    out = {
        "ok": True,
        "bondLevelAfter": int(level["value"]),
        "confidence": {
            "anchor": float(anchor["score"]),
            "bondLevelAfter": float(level["score"]),
        },
    }

    ocr = _runtime._ocr_region(img, read.get("servantOcrRegion", _runtime.DEFAULT_REGION))
    diag["ocr"] = ocr
    keywords = [str(k) for k in read.get("servantCoinKeywords", []) if k]
    name_field = str(read.get("servantNameField", "nameJP"))
    rows = _ocr_rows(ocr.get("fragments", []))
    diag["ocrRows"] = rows
    coin_rows = [row for row in rows if _row_matches_keyword(str(row.get("text", "")), keywords)]
    if not coin_rows:
        diag["servantReadReason"] = "servant_coin_row_not_found"
        if debug:
            out["diagnostics"] = diag
        return out

    best_candidate: Optional[dict] = None
    for row in coin_rows:
        raw_name = _extract_bond_servant_name(str(row.get("text", "")), keywords)
        match = _best_servant_match(raw_name, name_field)
        candidate = {
            "rowText": row.get("text", ""),
            "rawName": raw_name,
            "ocrConfidence": float(row.get("confidence", 0.0)),
            "match": match,
        }
        if best_candidate is None or float(match["score"]) > float(best_candidate["match"]["score"]):
            best_candidate = candidate
    diag["servantCandidates"] = [best_candidate] if best_candidate else []
    if best_candidate is None or float(best_candidate["match"]["score"]) < BOND_LEVEL_SERVANT_MATCH_THRESHOLD:
        diag["servantReadReason"] = "servant_match_low_confidence"
        if debug:
            out["diagnostics"] = diag
        return out

    match = best_candidate["match"]
    out.update({
        "servantName": best_candidate["rawName"],
        "servantNameMatched": match["name"],
        "servantId": match["id"],
        "servantCollectionNo": match["collectionNo"],
        "servantMatchScore": float(match["score"]),
    })
    out["confidence"]["servantOcr"] = float(best_candidate["ocrConfidence"])
    if debug:
        out["diagnostics"] = diag
    return out
