"""Support candidate selection and diagnostics.

Runtime services are imported inside readers to keep the protocol facade
responsible for the single template/config/OCR/stream lifecycle.
"""

from typing import Optional
import numpy as np
from mash_cv import recognition_geometry as _recognition_geometry
from mash_cv import support_anchors as _support_anchors
from mash_cv import support_rows as _support_rows
from mash_cv import support_skills as _support_skills
from mash_cv import support_text as _support_text
from mash_cv.support_layout import (
    SUPPORT_NAME_ONLY_ROW_H,
    SUPPORT_TEXT_PANEL_DEFAULT_TOP_DY,
    SUPPORT_TEXT_X,
)


def _find_supports(
    img: np.ndarray,
    list_region: dict,
    expected_name: str,
    expected_np_names: list[str],
    name_threshold: float,
    np_threshold: float,
    pair_dy: float,
    include_support_details: bool = False,
    expected_names: Optional[list[str]] = None,
    excluded_names: Optional[list[str]] = None,
    require_np_match: bool = False,
    support_full_list_ocr_fallback: bool = False,
    _force_full_list_ocr: bool = False,
    match_any_servant: bool = False,
) -> dict:
    """OCR the support-select list region and return matched support rows.

    A row is considered a match iff a name fragment that fuzzy-matches
    one of ``expected_names`` and an NP fragment that fuzzy-matches one of
    ``expected_np_names`` are detected with their y-centers within
    ``pair_dy`` of each other. Synthesized row bbox = union of the pair,
    expanded horizontally to the full ``list_region`` width so the
    downstream tap point lands on the row's tap target.

    Always returns rich diagnostics (every name/NP candidate that crossed
    its threshold, plus the raw fragment count) so the debug UI can show
    misses as well as hits.
    """
    from mash_cv import cv as _runtime

    expected_name_candidates = _support_text._expected_names_or_single(expected_name, expected_names)
    normalized_expected_names = {
        _support_text._normalize_jp_text(name) for name in expected_name_candidates if name
    }
    excluded_name_candidates = [
        str(name).strip()
        for name in excluded_names or []
        if str(name).strip()
        and _support_text._normalize_jp_text(str(name)) not in normalized_expected_names
    ]
    h, w = img.shape[:2]
    diag: dict = {
        "listRegion": dict(list_region),
        "nameCandidates": [],
        "npCandidates": [],
        "fragmentCount": 0,
        # Every OCR fragment with its fuzzy score against the expected
        # name + its best score across the expected NP list. Surfaced
        # so the debug UI can show *why* a match failed (typically the
        # closest fragment scored 0.4-0.5, just under threshold) without
        # round-tripping back to lower the threshold and re-run.
        "fragments": [],
        # True when we synthesized rows from name candidates alone —
        # either because ``expected_np_names`` was empty (CN servants
        # whose NPs didn't survive translation) or because no OCR
        # fragment cleared ``np_threshold``. Surfacing the reason lets
        # the runner / debug UI flag rows that skipped the NP
        # cross-check so the operator can spot bad data.
        "nameOnlyFallback": False,
        "nameOnlyReason": "",
        "requireNpMatch": bool(require_np_match),
        # Every "助战编队确认" button currently visible on the page,
        # top-to-bottom. Surfaced so the runner can size its scroll
        # swipe so the lowest visible button ends up near the top of
        # the next view (avoids the fixed-distance swipe overshooting
        # and pushing the bottom-row button off-screen on layouts
        # where rows are pitched tighter than the default delta).
        "confirmButtonAnchors": [],
        # Whether at least one Grand servant ("冠位从者") row is
        # currently visible — derived by probing the fixed-offset
        # craft-essence icon next to each detected confirm-button anchor.
        # ``None`` when the active server bundle doesn't ship the
        # icon template (callers fall back to scroll-bar-end).
        "isGrandSectionVisible": None,
        # Per-anchor craft-essence icon match scores aligned 1-1 with
        # ``confirmButtonAnchors``. Each entry is the
        # TM_CCOEFF_NORMED max within that anchor's badge ROI, or
        # ``None`` when the ROI clipped past the frame edge / the
        # template is unavailable. Compare against
        # ``SUPPORT_GRAND_BADGE_MATCH_THRESHOLD`` (currently 0.80) to
        # classify each row independently — the aggregate
        # ``isGrandSectionVisible`` is just ``any(score >= threshold)``
        # and loses the per-row breakdown the debug overlay needs.
        "grandIconAnchorScores": [],
        **_runtime._support_diagnostics_meta(),
    }
    if h == 0 or w == 0:
        return {"supports": [], "diagnostics": diag}

    # Detect confirm-button anchors up front so they're always reported
    # in diagnostics (even on the "no name match" paths the runner uses
    # to decide whether and how far to scroll).
    confirm_anchors = _support_anchors._support_find_confirm_button_anchors(img)
    diag["confirmButtonAnchors"] = [
        {
            "x": float(a["x"]),
            "y": float(a["y"]),
            "w": float(a["w"]),
            "h": float(a["h"]),
        }
        for a in confirm_anchors
    ]
    grand_scores = _support_anchors._support_grand_badge_scores_per_anchor(img, confirm_anchors)
    diag["isGrandSectionVisible"] = _support_anchors._support_grand_section_visible_from_scores(
        grand_scores
    )
    diag["grandIconAnchorScores"] = grand_scores or []

    rx = max(0, int(round(list_region["x"] * w)))
    ry = max(0, int(round(list_region["y"] * h)))
    rw = max(1, min(int(round(list_region["w"] * w)), w - rx))
    rh = max(1, min(int(round(list_region["h"] * h)), h - ry))
    crop = img[ry : ry + rh, rx : rx + rw]
    if crop.size == 0:
        return {"supports": [], "diagnostics": diag}

    ocr = _runtime._get_ocr()
    if ocr is None:
        return {
            "supports": [],
            "diagnostics": diag,
            "error": "RapidOCR not available",
        }

    used_anchor_row_ocr = False
    if _force_full_list_ocr:
        # Shape/template anchor detection can be unavailable on old resource
        # bundles or unusual layouts. Preserve the proven whole-list detector
        # as a correctness fallback instead of turning those pages into an
        # unconditional miss.
        text_panels = [None] * len(confirm_anchors)
        raw, _ = _support_rows._support_full_list_ocr(ocr, crop)
    else:
        text_panels = [
            _support_rows._support_text_panel_position(img, float(anchor["y"]))
            for anchor in confirm_anchors
        ]
        raw = _support_rows._support_recognize_anchor_rows(
            img,
            ocr,
            confirm_anchors,
            text_panels,
            crop_origin=(rx, ry),
            list_bottom=ry + rh,
        )
        used_anchor_row_ocr = bool(raw)
        if not raw:
            # Shape/template anchor detection can be unavailable on old resource
            # bundles or unusual layouts. Preserve the proven whole-list detector
            # as a correctness fallback instead of turning those pages into an
            # unconditional miss.
            raw, _ = _support_rows._support_full_list_ocr(ocr, crop)
    if not raw:
        return {"supports": [], "diagnostics": diag}

    def fallback_to_full_list(result: dict) -> dict:
        """Optionally retry a fast anchor-row miss with full-list OCR."""
        if (
            support_full_list_ocr_fallback
            and used_anchor_row_ocr
            and not result["supports"]
        ):
            return _find_supports(
                img,
                list_region,
                expected_name,
                expected_np_names,
                name_threshold,
                np_threshold,
                pair_dy,
                include_support_details,
                expected_names,
                excluded_names,
                require_np_match,
                _force_full_list_ocr=True,
                match_any_servant=match_any_servant,
            )
        return result

    diag["fragmentCount"] = int(len(raw))

    name_cands: list[dict] = []
    np_cands: list[dict] = []
    fragments: list[dict] = []
    for box, text, conf in raw:
        # Map crop-local polygon to full-image normalized rect.
        pts = np.asarray(box, dtype=np.float32) + np.array(
            [rx, ry], dtype=np.float32
        )
        region = _recognition_geometry._poly_to_norm_rect(pts, w, h)

        ns, matched_name = _support_text._best_fuzzy_name(text, expected_name_candidates)
        is_excluded, excluded_score, excluded_name = _support_text._name_matches_excluded_variant(
            str(text),
            matched_name,
            ns,
            excluded_name_candidates,
        )
        if ns >= name_threshold and not is_excluded:
            name_cands.append(
                {
                    "text": str(text),
                    "score": float(ns),
                    "matchedName": matched_name,
                    "region": region,
                    "yc": region["y"] + region["h"] / 2.0,
                }
            )

        # Track the best NP fuzzy score for *every* fragment, not just
        # the ones above threshold. Sub-threshold scores are what the
        # debug UI renders to surface "OCR read this text and its best
        # NP match was 0.42 against '业已无法抵达的理想乡'" — the typical
        # smoking gun for bad mooncell translations vs. live game text.
        best_np_text: str = ""
        best_np_score: float = 0.0
        for npn in expected_np_names:
            if not npn:
                continue
            s = _support_text._fuzzy_score(text, npn)
            if s > best_np_score:
                best_np_score = float(s)
                best_np_text = npn
        if best_np_score >= np_threshold:
            np_cands.append(
                {
                    "text": str(text),
                    "score": best_np_score,
                    "matchedName": best_np_text,
                    "region": region,
                    "yc": region["y"] + region["h"] / 2.0,
                }
            )

        fragments.append(
            {
                "text": str(text),
                "region": region,
                "ocrConfidence": float(conf) if conf is not None else 0.0,
                "nameScore": float(ns),
                "matchedName": matched_name,
                "excludedNameScore": float(excluded_score),
                "excludedMatchedName": excluded_name,
                "excludedVariant": bool(is_excluded),
                "bestNpScore": float(best_np_score),
                "bestNpName": best_np_text,
            }
        )

    diag["nameCandidates"] = [
        {
            "text": c["text"],
            "score": c["score"],
            "matchedName": c["matchedName"],
            "region": c["region"],
        }
        for c in name_cands
    ]
    diag["npCandidates"] = [
        {
            "text": c["text"],
            "score": c["score"],
            "matchedName": c["matchedName"],
            "region": c["region"],
        }
        for c in np_cands
    ]
    diag["fragments"] = fragments

    if match_any_servant:
        # With no pinned servant, the confirm buttons provide stable row
        # anchors. Associate the recognized name/NP strips with each anchor
        # without applying a servant-name or NP-name filter; the runner can
        # then use the equipped CE as the sole selection requirement.
        rows: list[dict] = []
        for anchor, panel in zip(confirm_anchors, text_panels, strict=True):
            anchor_y = float(anchor.get("y", 0.0))
            if panel is None:
                panel = (anchor_y + SUPPORT_TEXT_PANEL_DEFAULT_TOP_DY, SUPPORT_TEXT_X)
            default_name, default_np = _support_rows._support_row_text_regions(*panel)
            name_center = default_name["y"] + default_name["h"] / 2.0
            np_center = default_np["y"] + default_np["h"] / 2.0
            name_fragment = min(
                fragments,
                key=lambda item: abs(
                    float(item["region"]["y"]) + float(item["region"]["h"]) / 2.0 - name_center
                ),
                default=None,
            )
            if name_fragment is not None and abs(
                float(name_fragment["region"]["y"])
                + float(name_fragment["region"]["h"]) / 2.0
                - name_center
            ) > 0.045:
                name_fragment = None
            np_fragment = min(
                fragments,
                key=lambda item: abs(
                    float(item["region"]["y"]) + float(item["region"]["h"]) / 2.0 - np_center
                ),
                default=None,
            )
            if np_fragment is not None and abs(
                float(np_fragment["region"]["y"])
                + float(np_fragment["region"]["h"]) / 2.0
                - np_center
            ) > 0.045:
                np_fragment = None
            name_region = (
                name_fragment["region"]
                if name_fragment is not None
                else default_name
            )
            np_region = (
                np_fragment["region"]
                if np_fragment is not None
                else default_np
            )
            y0 = min(float(name_region["y"]), float(np_region["y"]))
            y1 = max(
                float(name_region["y"]) + float(name_region["h"]),
                float(np_region["y"]) + float(np_region["h"]),
            )
            row_x = float(list_region["x"])
            row_w = float(list_region["w"])
            rows.append(
                {
                    "rowRegion": {"x": row_x, "y": y0, "w": row_w, "h": y1 - y0},
                    "tap": {"x": row_x + row_w / 2.0, "y": (y0 + y1) / 2.0},
                    "nameText": str(name_fragment["text"]) if name_fragment is not None else "",
                    "nameScore": 1.0 if name_fragment is not None else 0.0,
                    "nameMatchedName": str(name_fragment["text"]) if name_fragment is not None else None,
                    "nameRegion": name_region,
                    "npText": str(np_fragment["text"]) if np_fragment is not None else "",
                    "npScore": 1.0 if np_fragment is not None else 0.0,
                    "npRegion": np_region,
                    "npMatchedName": str(np_fragment["text"]) if np_fragment is not None else "",
                }
            )
        rows.sort(key=lambda row: row["rowRegion"]["y"])
        _support_skills._support_attach_score_anchors(img, rows, confirm_anchors)
        if include_support_details:
            _support_skills._support_add_details(img, rows, fragments)
        return {"supports": rows, "diagnostics": diag}

    # Name-only fallback. We synthesize one row per above-threshold name
    # candidate (expanded horizontally to the full list region) instead
    # of returning ``[]`` whenever the strict pairing path can't run:
    #
    # 1. ``expected_np_names`` is empty — happens for CN servants whose
    #    Atlas JP NP names didn't survive the JP→CN translation step.
    # 2. ``expected_np_names`` is non-empty but no OCR fragment cleared
    #    ``np_threshold`` for any of them — happens when mooncell's
    #    ``name_cn`` for the NP doesn't match the in-game CN string
    #    (different official translation, different word order, etc.).
    #
    # Either way, blocking the run on a metadata bug we already know
    # about is worse than proceeding without the NP cross-check.
    # ``nameOnlyFallback`` + ``nameOnlyReason`` flag the degraded path
    # so the debug UI can warn the operator and the runner can decide
    # whether to still trust the row (e.g. by leaning harder on the CE
    # icon verification that runs after the row is selected).
    # ``npText`` / ``npScore`` / ``npMatchedName`` stay empty so a
    # consumer can always tell name-only rows apart from paired ones.
    if not name_cands:
        # No name match at all — there's nothing to fall back to.
        # Return empty supports with full diagnostics so the debug UI
        # can show the closest sub-threshold name fragment.
        return fallback_to_full_list({"supports": [], "diagnostics": diag})

    if require_np_match and (not expected_np_names or not np_cands):
        diag["nameOnlyReason"] = "npMatchRequired"
        return fallback_to_full_list({"supports": [], "diagnostics": diag})

    if not expected_np_names or not np_cands:
        diag["nameOnlyFallback"] = True
        diag["nameOnlyReason"] = (
            "noNpExpected" if not expected_np_names else "noNpAboveThreshold"
        )
        rows: list[dict] = []
        for nc in name_cands:
            nr = nc["region"]
            row_x = list_region["x"]
            row_w = list_region["w"]
            row_region = {
                "x": float(row_x),
                "y": float(nr["y"]),
                "w": float(row_w),
                "h": float(max(nr["h"], SUPPORT_NAME_ONLY_ROW_H)),
            }
            tap = {
                "x": float(row_x + row_w / 2.0),
                "y": float(nr["y"] + row_region["h"] / 2.0),
            }
            rows.append(
                {
                    "rowRegion": row_region,
                    "tap": tap,
                    "nameText": nc["text"],
                    "nameScore": float(nc["score"]),
                    "nameMatchedName": nc["matchedName"],
                    "nameRegion": nr,
                    "npText": "",
                    "npScore": 0.0,
                    "npRegion": dict(nr),
                    "npMatchedName": "",
                }
            )
        rows.sort(key=lambda s: s["rowRegion"]["y"])
        _support_skills._support_attach_score_anchors(img, rows, confirm_anchors)
        if include_support_details:
            _support_skills._support_add_details(img, rows, fragments)
        return {"supports": rows, "diagnostics": diag}

    # Greedy proximity pairing. Sort name candidates strongest-first so the
    # most confident name wins its NP if two names compete for the same one.
    name_cands_sorted = sorted(name_cands, key=lambda c: -c["score"])
    used_np: set[int] = set()
    supports: list[dict] = []
    for nc in name_cands_sorted:
        best_idx = -1
        best_dy = pair_dy
        best_score = -1.0
        for i, npc in enumerate(np_cands):
            if i in used_np:
                continue
            if not _support_text._support_np_can_pair_with_name(nc, npc):
                continue
            dy = abs(npc["yc"] - nc["yc"])
            if dy > pair_dy:
                continue
            # Prefer the closer fragment, breaking ties by NP score.
            if dy < best_dy - 1e-6 or (
                abs(dy - best_dy) <= 1e-6 and npc["score"] > best_score
            ):
                best_idx = i
                best_dy = dy
                best_score = npc["score"]
        if best_idx < 0:
            continue
        npc = np_cands[best_idx]
        used_np.add(best_idx)

        # Synthesize the row bbox: union of the two fragment rects,
        # expanded horizontally to the full list_region width so the tap
        # point lands on the visual row, not just on the text.
        nr = nc["region"]
        npr = npc["region"]
        y0 = min(nr["y"], npr["y"])
        y1 = max(nr["y"] + nr["h"], npr["y"] + npr["h"])
        row_x = list_region["x"]
        row_w = list_region["w"]
        row_region = {
            "x": float(row_x),
            "y": float(y0),
            "w": float(row_w),
            "h": float(y1 - y0),
        }
        tap = {
            "x": float(row_x + row_w / 2.0),
            "y": float((y0 + y1) / 2.0),
        }
        supports.append(
            {
                "rowRegion": row_region,
                "tap": tap,
                "nameText": nc["text"],
                "nameScore": float(nc["score"]),
                "nameMatchedName": nc["matchedName"],
                "nameRegion": nr,
                "npText": npc["text"],
                "npScore": float(npc["score"]),
                "npRegion": npr,
                "npMatchedName": npc["matchedName"],
            }
        )

    # Stable order: top-down so the runner can pick "first visible match".
    supports.sort(key=lambda s: s["rowRegion"]["y"])
    _support_skills._support_attach_score_anchors(img, supports, confirm_anchors)
    if include_support_details:
        _support_skills._support_add_details(img, supports, fragments)
    return fallback_to_full_list({"supports": supports, "diagnostics": diag})
