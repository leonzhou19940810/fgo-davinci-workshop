"""
mash-cv: OpenCV-based screen detection sidecar for mash.

Long-running process. Reads JSON commands from stdin (one per line),
writes JSON responses to stdout (one per line). Every request may carry an
``id`` field; if present, the response echoes the same ``id`` so the caller
can ignore stale responses left over from a previously timed-out request.

Protocol
--------
Lifecycle / streaming:
→ {"cmd":"ping"}                                    ← {"ok":true}
→ {"cmd":"load_templates","dir":"..."}              ← {"ok":true,"count":3}
→ {"cmd":"load_config","path":"..."}                ← {"ok":true,"screens":4}
→ {"cmd":"set_server","server":"JP"|"CN"|"TW"}      ← {"ok":true,"server":"CN","ocrReset":true}
→ {"cmd":"set_digit_recognition_mode","mode":"disabled"|"enabled"|"shadow"}
→ {"cmd":"set_sequence_recognition_mode","mode":"disabled"|"enabled"|"shadow"}
                                                    ← {"ok":true,"mode":"shadow"}
→ {"cmd":"start_stream","adbPath":"...","jarPath":"...","serial":"...","displayId":0,"maxSize":1920,"bitRate":12000000,"maxFps":15}
                                                    ← {"ok":true,"width":1080,"height":1920,"displayId":0}
→ {"cmd":"stop_stream"}                             ← {"ok":true,"running":false}
→ {"cmd":"release_ocr"}                             ← {"ok":true,"released":true}
→ {"cmd":"get_frame","quality":85,"waitSeconds":10} ← {"ok":true,"jpegB64":"...","width":w,"height":h}
→ {"cmd":"quit"}                                    (process exits)

CV (every CV command also accepts ``imagePath``; if omitted the latest scrcpy
stream frame is used):

→ {"cmd":"detect"}                                  ← {"screen":"TeamConfirm","score":0.91}
→ {"cmd":"find_element","templateKey":"attack_button",
    "region":{"x":0.0,"y":0.75,"w":1.0,"h":0.25},"threshold":0.8}
                                                    ← {"found":true,"x":0.45,"y":0.32,"score":0.87,"region":{...}}
→ {"cmd":"find_element_by_name","screen":"Battle","element":"attackButton"}
                                                    ← {"found":true,"x":0.82,"y":0.88,"score":0.89,"region":{...}}
→ {"cmd":"probe_order_change_selection","slotX":0.264,"slotY":0.25556,"server":"JP"}
                                                    ← {"ok":true,"selected":true,"brightCount":1,
                                                       "sampleLumas":[...]}
→ {"cmd":"read_battle_scene","region":{...},"debug":false}
                                                    ← {"scene":1,"total":3}  (both null if anchor misses;
                                                       when "debug":true the response also carries a
                                                       "diagnostics" object with anchorScore, stripRegion,
                                                       per-digit candidates+kept lists, splitAt, bestGap,
                                                       avgWidth, and a failReason enum.)
→ {"cmd":"find_noble_phantasms"}                    ← {"slots":[{"slot":0,"cardRegion":{...},
                                                                  "ready":true,"readySource":"glow",
                                                                  "npGlowScore":0.61}, ...]}
→ {"cmd":"find_supports","expectedName":"アルトリア・キャスター",
    "expectedNames":["アルトリア・キャスター","キャストリア"],
    "expectedNpNames":["きみをいだく希望の星"]}
                                                    ← {"supports":[{"rowRegion":{...},"tap":{...},
                                                                    "nameText":"...","npText":"...",
                                                                    "nameScore":..,"npScore":..,...}],
                                                       "diagnostics":{"listRegion":{...},
                                                                      "nameCandidates":[...],
                                                                      "npCandidates":[...],
                                                                      "fragments":[...],
                                                                      "fragmentCount":N,
                                                                      "nameOnlyFallback":bool,
                                                                      "nameOnlyReason":"..."}}
→ {"cmd":"ocr_region","region":{...}}
                                                    ← {"fragments":[{"text":"...","region":{...},
                                                                      "ocrConfidence":0.98}, ...],
                                                       "fullText":"..."}
→ {"cmd":"read_bond_level_up","debug":false}        ← {"ok":true,"bondLevelAfter":6,
                                                       "servantNameMatched":"歌果",...}
→ {"cmd":"read_level_digits","region":{...},"debug":false}
                                                    ← {"found":true,"current":90,"max":90,
                                                       "text":"90/90"}
→ {"cmd":"read_craft_essence_grid","region":{...}}
                                                    ← {"found":true,"cells":[{"row":0,"col":0,
                                                       "level":32,"levelCap":50,"rarity":1,
                                                       "limitBreaks":4,"locked":true,
                                                       "lockScore":0.99,"artFingerprint":"..."}]}
→ {"cmd":"verify_support_ce","region":{...},
    "templatePath":"/.../assets/ces/{id}/card_ce.png","threshold":0.7}
                                                    ← {"score":0.81,"passed":true}
"""

import base64
import difflib
import hashlib
import json
import os
import pathlib
import re
import sys
import time
import traceback
import unicodedata
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from functools import lru_cache, partial
from typing import TYPE_CHECKING, Any, Optional

import cv2
from mash_cv.ember_materials import find_ember_materials
from mash_cv.ember_stock import read_ember_stock
from mash_cv.teapot import read_quest_items, read_teapot
from mash_cv.host.io import configure_stdio, read_image
import numpy as np

from mash_cv.battle_digit_policy import (
    compare_np_sequence,
    decode_battle_progress,
    decode_np_gauge,
    select_recognition,
)
from mash_cv.digit_classifier import DigitPrediction, get_digit_classifier
from mash_cv.digit_regions import (
    BATTLE_SEQUENCE_REGIONS,
    DEFAULT_NP_GAUGE_DIGIT_REGIONS,
    DEFAULT_NP_GAUGE_DIGIT_SLOT_REGIONS,
)
from mash_cv.interlude import INTERLUDE_REFERENCE_WIDTH, find_interlude_rows
from mash_cv.recognition_diagnostics import RecognitionDiagnostics, begin_candidate, record_match
from mash_cv.sequence_classifier import SequencePrediction, get_sequence_classifier

# Stable public facade: runtime state stays here; recognition domains own their algorithms.
from mash_cv.battle_cards import (
    _command_card_support_icon_region_bbox,
    _command_card_stun_region_bbox,
    _command_card_is_stunned,
    _resize_command_card_support_template,
    _find_command_cards,
    _command_cards_upright,
    _np_cards_revealing,
)
from mash_cv.battle_digits import (
    BATTLE_LABEL_THRESHOLD,
    BATTLE_DIGIT_THRESHOLD,
    BATTLE_DIGIT_COHESION_GAP_RATIO,
    _load_crit_digit_templates,
    _best_crit_digit_in_region,
    _read_crit_digits,
    _read_battle_scene_legacy,
    _distinct_battle_scene_digits,
    _partition_battle_scene_digits,
    _parse_battle_scene_digits,
    _battle_hud_digit_components,
    _read_battle_scene_model,
    _format_optional_scene,
    _read_battle_scene_digit,
    _read_battle_scene,
    _predict_digit_in_region,
    _predict_sequence_in_region,
    _model_digit_label,
    _read_turn_count_model_label,
    _format_shadow_battle_digit_summary,
)
from mash_cv.battle_layout import (
    ORDER_CHANGE_SELECTION_POINT_Y,
    ORDER_CHANGE_SELECTION_SAMPLE_W,
    ORDER_CHANGE_SELECTION_SAMPLE_H,
    ORDER_CHANGE_SELECTION_GLOW_LUMA,
    STATIC_TEMPLATE_REFERENCE_WIDTH,
    BATTLE_SPEED_TEMPLATE_REFERENCE_WIDTH,
    BATTLE_SPEED_TEMPLATE_KEYS,
    COMMAND_CARD_STATUS_TEMPLATE_REFERENCE_WIDTH,
    COMMAND_CARD_STATUS_TEMPLATE_SCALES,
    DEFAULT_COMMAND_CARD_SLOTS,
    COMMAND_CARD_SUITS,
    COMMAND_CARD_Y_WOBBLE_SCREEN,
    COMMAND_CARD_SUBREGION_X_OFFSETS,
    NP_CARD_REVEAL_GRACE_MS,
    CARD_PRESENTATION_TIMEOUT,
    NP_REVEAL_MAX_MS,
    COMMAND_CARD_CRIT_DIGIT_REGIONS,
    COMMAND_CARD_SUPPORT_ICON_TEMPLATE,
    COMMAND_CARD_SUPPORT_ICON_THRESHOLD,
    COMMAND_CARD_SUPPORT_ICON_REFERENCE_SIZE,
    COMMAND_CARD_SUPPORT_ICON_SIZE,
    COMMAND_CARD_SUPPORT_ICON_REGION,
    COMMAND_CARD_STUN_TEMPLATE_KEYS,
    COMMAND_CARD_STUN_THRESHOLD,
    COMMAND_CARD_STUN_REGION,
    COMMAND_CARD_VALID_CRIT_CHANCES,
    COMMAND_CARD_FACE_REGION,
    COMMAND_CARD_SUIT_REGION,
    FACE_RESIZE_CARD_REL,
    FACE_FALLBACK_RESIZE_CARD_REL,
    FACE_CROP_REL_H,
    FACE_FALLBACK_CROP_REL_Y0,
    FACE_FALLBACK_CROP_REL_Y1,
    DEFAULT_NP_CARD_SLOTS,
    TURN_COUNT_DIGIT_REGION,
    NP_READY_EDGE_HIGH,
    NP_READY_EDGE_LOW,
    NP_EMPTY_EDGE_HINT,
    NP_READY_BASELINE_RATIO,
    NP_READY_STD_BGR,
    NP_READY_BRIGHT_MIN,
    NP_CANNY_LOW,
    NP_CANNY_HIGH,
    NP_READY_EDGE_THRESHOLD,
    NP_GAUGE_HUNDREDS_TEMPLATE_MIN_SCORE,
    NP_GAUGE_HUNDREDS_GLYPH_HEIGHT_RATIOS,
    NP_GAUGE_GLOW_OFFSET_X,
    NP_GAUGE_GLOW_OFFSET_Y,
    NP_GAUGE_GLOW_W,
    NP_GAUGE_GLOW_H,
    NP_GAUGE_GLOW_READY_THRESHOLD,
)
from mash_cv.bond_reading import (
    BOND_LEVEL_UP_SCREEN,
    BOND_LEVEL_DIGIT_TEMPLATE_PREFIX,
    BOND_LEVEL_DIGIT_THRESHOLD,
    BOND_LEVEL_DIGIT_SCORE_MARGIN,
    BOND_LEVEL_DIGIT_MIN_HEIGHT,
    BOND_LEVEL_SERVANT_MATCH_THRESHOLD,
    BOND_LEVEL_TEMPLATE_SCALES,
    _bond_level_read_config,
    _bond_level_digit_candidates,
    _read_bond_level_after,
    _bond_normalize_text,
    _ocr_rows,
    _row_matches_keyword,
    _extract_bond_servant_name,
    _bond_servant_names,
    _best_servant_match,
    _read_bond_level_up,
)
from mash_cv.ce_enhancement import (
    CE_GRID_LOCK_TEMPLATE,
    CE_GRID_LOCK_TEMPLATE_REFERENCE_WIDTH,
    CE_GRID_LOCK_THRESHOLD,
    CE_GRID_UNLOCKED_MAX_SCORE,
    CE_GRID_SAME_TARGET_MIN_SCORE,
    CE_GRID_SAME_TARGET_OCR_MIN_CONFIDENCE,
    CE_GRID_LEVEL_CAPS,
    CE_MAIN_TARGET_LEVEL_CAPS,
    CE_MAIN_LEVEL_OCR_MIN_CONFIDENCE,
    _parse_ce_level_text,
    _parse_ce_main_level_text,
    _parse_ce_main_cap_only_text,
    _read_craft_essence_main_target,
    _ce_cell_level_region,
    _ce_cell_level_fallback_region,
    _best_ce_level_read,
    _recognize_ce_cell_levels,
    _ce_cell_lock_region,
    _ce_art_fingerprint,
    _ce_same_target_marker_region,
    _ce_same_target_score,
    _ce_same_target_marker_text,
    _ce_cell_has_anchor,
    _ce_cell_fully_visible,
    _ce_scrollbar_thumb_geometry,
    _ce_scrollbar_thumb_y,
    _read_craft_essence_grid,
)
from mash_cv.item_grid import (
    ITEM_GRID_DEFAULT_ANCHOR_TEMPLATE,
    ITEM_GRID_COLUMNS,
    ITEM_GRID_COL_PITCH,
    ITEM_GRID_ROW_PITCH,
    ITEM_GRID_ANCHOR_COL0_X,
    ITEM_GRID_CARD_W,
    ITEM_GRID_CARD_H,
    ITEM_GRID_ANCHOR_OFFSET_X,
    ITEM_GRID_ANCHOR_OFFSET_Y,
    ITEM_GRID_DEFAULT_REGION,
    _detect_item_grid_anchors,
    _infer_item_grid_cells,
    _find_item_grid,
    _find_enhancement_servant_grid,
)
from mash_cv.level_digits import (
    LEVEL_DIGIT_TEMPLATE_PREFIX,
    LEVEL_DIGIT_TEMPLATE_SUFFIX,
    LEVEL_DIGIT_BRIGHT_THRESHOLD,
    LEVEL_DIGIT_MIN_COMPONENT_AREA,
    LEVEL_DIGIT_MIN_SCORE,
    LEVEL_DIGIT_SEPARATOR_GAP_RATIO,
    _digit_template_key,
    _load_digit_template_masks,
    _classify_digit_glyph,
    _read_level_digits,
    _read_integer_digits,
)
from mash_cv.noble_phantasms import (
    _np_gauge_digit_slot_visible,
    _np_gauge_hundreds_slot_visible_legacy,
    _np_gauge_hundreds_slot_visible_model,
    _np_gauge_hundreds_slot_visible,
    _np_gauge_hundreds_slot_read,
    _np_gauge_glow_region,
    _np_gauge_glow_score,
    _read_np_gauge_digit_count,
    _decide_np_card_ready,
    _find_noble_phantasms,
)
from mash_cv.quest_rows import (
    RANK_UP_QUEST_ROW_TEMPLATE,
    RANK_UP_QUEST_COST_TEMPLATE,
    RANK_UP_QUEST_LIST_REGION,
    RANK_UP_QUEST_ANCHOR_THRESHOLD,
    RANK_UP_QUEST_PAIR_DY_MIN,
    RANK_UP_QUEST_PAIR_DY_MAX,
    RANK_UP_QUEST_PAIR_DX_MAX,
    RANK_UP_QUEST_COST_ROW_X_OFFSET,
    RANK_UP_QUEST_COST_ROW_Y_OFFSET,
    RANK_UP_QUEST_ROW_W,
    RANK_UP_QUEST_ROW_H,
    RANK_UP_QUEST_VISIBLE_TOP,
    RANK_UP_QUEST_VISIBLE_BOTTOM,
    RANK_UP_QUEST_ACTIONABLE_LUMA,
    RANK_UP_QUEST_ACTIONABLE_VALUE,
    _rank_up_quest_row_color_stats,
    _find_rank_up_quest_rows,
    _find_interlude_rows,
)
from mash_cv.recognition_geometry import (
    _norm_rect_from_px,
    _clamp_norm_rect,
    _nms_candidates,
    _slot_to_pixels,
    _relative_region_bbox,
    _norm_rect_from_pixels,
    _child_norm_rect,
    _poly_to_norm_rect,
)
from mash_cv.screen_detection import (
    AP_RECOVERY_ENABLED_ROW_X,
    AP_RECOVERY_ENABLED_ROW_W,
    AP_RECOVERY_ENABLED_ROW_HALF_H,
    AP_RECOVERY_DISABLED_DARK_LUMA,
    AP_RECOVERY_DISABLED_DARK_FRACTION,
    _ap_recovery_row_enabled,
    _read_region_luma,
    _probe_order_change_selection,
    _probe_skill_use_dialog,
    _find_element,
    _find_all_template_matches,
    _named_targets,
    _find_named_target,
    _find_element_by_name,
    _detect_screen,
)
from mash_cv.servant_faces import (
    _face_cache,
    _icon_color_sig,
    _ensure_icon_color_sigs,
    _list_servant_face_files,
    _load_face_template_pair,
    _load_face_template,
    _suit_sample_bbox,
    _classify_suit_in_slot,
    _face_search_bbox,
    _command_card_face_region_bbox,
    _identify_servant_in_slot,
    _ascension_from_filename,
)
from mash_cv.support_anchors import (
    _support_find_score_anchors,
    _pick_score_anchor_for_row,
    _pick_confirm_button_anchor_for_row,
    _support_find_confirm_button_template_anchors,
    _support_find_confirm_button_shape_anchors,
    _support_find_confirm_button_anchors,
    _dedupe_support_anchors,
    _support_find_panel_anchors,
    _support_find_row_anchors,
    _support_grand_badge_scores_per_anchor,
    _support_grand_section_visible_from_scores,
)
from mash_cv.support_ce import (
    _ce_template_cache,
    CE_TEMPLATE_TOP_CROP,
    CE_TEMPLATE_BOTTOM_CROP,
    CE_TEMPLATE_RIGHT_CROP,
    CE_ICON_W_FRAC,
    CE_ICON_H_FRAC,
    CE_MLB_ICON_TEMPLATE,
    CE_GRAND_BOND_TEMPLATE,
    CE_GRAND_BOND_NP_TEMPLATE,
    CE_DECORATION_ICON_THRESHOLD,
    CE_OCCLUSION_CENTER_LEFT_CROP_PX,
    CE_OCCLUSION_CENTER_RIGHT_CROP_PX,
    CE_OCCLUSION_TOP_RIGHT_LEFT_CROP_PX,
    CE_OCCLUSION_TOP_RIGHT_BOTTOM_CROP_PX,
    CE_OCCLUSION_SAFE_MIN_FULL_SCORE,
    CE_FULL_ARTWORK_OCCLUSIONS,
    BOND_CE_ARTWORK_INSET_FRAC,
    BOND_CE_ARTWORK_THRESHOLD,
    _load_ce_template,
    _ce_full_artwork_mask,
    _ce_artwork_match_templates,
    _verify_support_ce,
    _verify_ce_decoration_icon,
)
from mash_cv.support_layout import (
    SUPPORT_LIST_REGION,
    SUPPORT_ROW_PAIR_DY,
    SUPPORT_NP_BELOW_NAME_MIN_DY,
    SUPPORT_NAME_THRESHOLD,
    SUPPORT_NP_THRESHOLD,
    SUPPORT_TEXT_PANEL_SEARCH_TOP_DY,
    SUPPORT_TEXT_PANEL_SEARCH_BOTTOM_DY,
    SUPPORT_TEXT_PANEL_PROBE_X,
    SUPPORT_TEXT_PANEL_MIN_BLUE_HEIGHT,
    SUPPORT_TEXT_PANEL_DEFAULT_TOP_DY,
    SUPPORT_TEXT_X,
    SUPPORT_GRAND_TEXT_X,
    SUPPORT_ROW_NAME_REGION_RIGHT,
    SUPPORT_ROW_NAME_REGION_DY,
    SUPPORT_ROW_NAME_REGION_H,
    SUPPORT_ROW_NP_REGION_RIGHT,
    SUPPORT_ROW_NP_REGION_DY,
    SUPPORT_ROW_NP_REGION_H,
    SUPPORT_ROW_LEVEL_REGION_X,
    SUPPORT_ROW_LEVEL_REGION_Y_OFFSET,
    SUPPORT_ROW_LEVEL_REGION_W,
    SUPPORT_ROW_LEVEL_REGION_H,
    SUPPORT_SERVANT_LEVEL_MAX,
    SUPPORT_SKILL_LEVEL_MIN_SCORE,
    SUPPORT_SKILL_LEVEL_TEN_MIN_SCORE,
    SUPPORT_SKILL_LEVEL_DEDICATED_MIN_SCORE,
    SUPPORT_SKILL_LEVEL_DEDICATED_MIN_MARGIN,
    SUPPORT_SKILL_LEVEL_ZERO_MIN_SCORE,
    SUPPORT_SKILL_LEVEL_GENERIC_MIN_MARGIN,
    SUPPORT_SKILL_LEVEL_ZERO_ROI,
    SUPPORT_SKILL_LEVEL_ZERO_WIDE_ROI,
    SUPPORT_SKILL_LEVEL_DIGIT_ROI,
    SUPPORT_NAME_ONLY_ROW_H,
    SUPPORT_SCORE_STRIP_REGION,
    SUPPORT_SCORE_HSV_LOW,
    SUPPORT_SCORE_HSV_HIGH,
    SUPPORT_SCORE_ANCHOR_X,
    SUPPORT_SCORE_ANCHOR_W,
    SUPPORT_SCORE_ANCHOR_H,
    SUPPORT_SCORE_VALUE_Y0,
    SUPPORT_SCORE_VALUE_Y1,
    SUPPORT_SCORE_GRAND_LEFT_X1,
    SUPPORT_SCORE_GRAND_RIGHT_X0,
    SUPPORT_STAR_MAP_SCORE_MAX,
    SUPPORT_GRAND_STAR_MAP_SCORE_MAX,
    SUPPORT_SCORE_BBOX_MIN_W,
    SUPPORT_SCORE_BBOX_MAX_W,
    SUPPORT_SCORE_BBOX_MIN_H,
    SUPPORT_SCORE_BBOX_MAX_H,
    SUPPORT_SCORE_BBOX_MIN_ASPECT,
    SUPPORT_SCORE_BBOX_MAX_ASPECT,
    SUPPORT_SCORE_SCAN_X,
    SUPPORT_SCORE_SCAN_W,
    SUPPORT_SCORE_SCAN_MIN_BLUE_FRACTION,
    SUPPORT_SCORE_SCAN_MIN_RUN_ROWS,
    SUPPORT_ROW_ANCHOR_REGION,
    SUPPORT_ROW_ANCHOR_X,
    SUPPORT_ROW_ANCHOR_W,
    SUPPORT_ROW_ANCHOR_MIN_W,
    SUPPORT_ROW_ANCHOR_MIN_H,
    SUPPORT_ROW_ANCHOR_MIN_AREA,
    SUPPORT_CONFIRM_BUTTON_MIN_W,
    SUPPORT_CONFIRM_BUTTON_MAX_W,
    SUPPORT_CONFIRM_BUTTON_MIN_H,
    SUPPORT_CONFIRM_BUTTON_MAX_H,
    SUPPORT_CONFIRM_BUTTON_MIN_ASPECT,
    SUPPORT_CONFIRM_BUTTON_MAX_ASPECT,
    SUPPORT_CONFIRM_BUTTON_MIN_AREA,
    SUPPORT_CONFIRM_BUTTON_TEMPLATE,
    SUPPORT_CONFIRM_BUTTON_TEMPLATE_THRESHOLD,
    SUPPORT_CONFIRM_BUTTON_TO_ROW_TOP_DY,
    SUPPORT_CONFIRM_BUTTON_ROW_MATCH_TOLERANCE,
    SUPPORT_PANEL_ANCHOR_TO_SCORE_TOP_DY,
    SUPPORT_BUTTON_ANCHOR_TO_SCORE_TOP_DY,
    SUPPORT_GRAND_BADGE_TEMPLATE,
    SUPPORT_GRAND_BADGE_DX,
    SUPPORT_GRAND_BADGE_DY,
    SUPPORT_GRAND_BADGE_W,
    SUPPORT_GRAND_BADGE_H,
    SUPPORT_GRAND_BADGE_ROI_PAD_X,
    SUPPORT_GRAND_BADGE_ROI_PAD_Y,
    SUPPORT_GRAND_BADGE_MATCH_THRESHOLD,
    SUPPORT_SCORE_NMS_DY,
    SUPPORT_SCORE_ROW_MATCH_ABOVE_DY,
    SUPPORT_SCORE_ROW_MATCH_BELOW_DY,
    SUPPORT_SCORE_TO_SKILL_OFFSETS_OWNED,
    SUPPORT_SCORE_TO_SKILL_OFFSETS_APPEND,
    SUPPORT_SCORE_TO_SKILL_DY,
    SUPPORT_SCORE_SLOT_W,
    SUPPORT_SCORE_SLOT_H,
    SUPPORT_SCORE_PANEL_PROBE_DX,
    SUPPORT_SCORE_PANEL_PROBE_DY,
    SUPPORT_SCORE_PANEL_PROBE_W,
    SUPPORT_SCORE_PANEL_PROBE_H,
    SUPPORT_SCORE_PANEL_APPEND_MIN_SAT,
    SUPPORT_SCORE_PANEL_OWNED_MAX_SAT,
)
from mash_cv.support_rows import (
    _support_trim_text_right,
    _support_text_panel_position,
    _support_row_text_regions,
    _support_recognize_anchor_rows,
    _support_full_list_ocr,
    _support_parse_np_level_text,
    _support_parse_servant_level_text,
    _support_extract_servant_level,
    _support_extract_np_level,
    _support_crop,
)
from mash_cv.support_scores import (
    _support_skill_slots_from_anchor,
    _support_score_anchor_from_row_anchor,
    _support_parse_score_text,
    _support_parse_score_segment,
    _support_read_grand_score_segments,
    _support_read_score_info,
    _support_panel_kind_from_anchor,
    _support_find_skill_slots,
)
from mash_cv.support_selection import (
    _find_supports,
)
from mash_cv.support_skills import (
    _support_attach_score_anchors,
    _support_level_template_refs,
    _support_dedicated_level_template_refs,
    _support_dedicated_digit_template,
    _support_digit_template_mask,
    _support_template_match_score,
    _support_skill_level_glyph,
    _support_match_level_refs,
    _support_ten_template_score,
    _support_has_zero_component,
    _read_support_skill_level_info_from_icon,
    _read_support_skill_level_from_icon,
    _support_read_skill_level,
    _support_read_skill_level_info,
    _support_extract_skill_details,
    _support_extract_skill_details_with_diagnostics,
    _support_add_details,
)
from mash_cv.support_text import (
    _normalize_jp_text,
    _fuzzy_score,
    _expected_names_or_single,
    _best_fuzzy_name,
    _normalize_support_name_text,
    _name_matches_excluded_variant,
    _support_np_can_pair_with_name,
)
from mash_cv.template_matching import (
    _match_template_region,
    _score_template_region,
    _crop_template,
    _resize_template,
    _effective_template_reference_width,
    _scale_static_template_for_image,
    _template_path_for_key,
    _template_source_path_for_key,
    _template_load_error,
    _match_template_region_multiscale,
)

if TYPE_CHECKING:
    from mash_cv.stream import ScrcpyStream


# ---------------------------------------------------------------------------
# State
# ---------------------------------------------------------------------------

recognition_diagnostics = RecognitionDiagnostics()

templates: dict[str, np.ndarray] = {}
# Per-template alpha mask. Only populated for templates whose source PNG has a
# non-fully-opaque alpha channel (e.g. ``icon_mlb_mark``, ``icon_grand_bond_ce``,
# ``icon_grand_bond_ce_np``). When present, ``_score_template_region`` passes
# the mask to ``cv2.matchTemplate`` so transparent corners no longer count as
# black pixels — that mismatch otherwise sinks the MLB-star score whenever the
# star sits on a busy / non-dark background (e.g. character art).
template_masks: dict[str, np.ndarray] = {}
static_template_keys: set[str] = set()
# Last directory passed to ``_load_templates``. Used by ``_ensure_icon_cache``
# to re-read RGBA icons with their alpha mask preserved.
templates_dir: Optional[str] = None
template_dirs: list[str] = []
# Exact source for each loaded key, including keyPrefix namespaces. Diagnostic
# export must use the loader's mapping rather than rebuilding a path from a key.
_template_source_paths: dict[str, str] = {}
config: dict = {"screens": {}}
_servant_catalog_cache: Optional[list[dict]] = None
# Populated once start_stream succeeds. The stream module is imported lazily
# inside _start_stream so commands that never touch live video don't load
# PyAV's FFmpeg stack.
stream: Optional["ScrcpyStream"] = None

DIGIT_RECOGNITION_MODES = frozenset(("disabled", "enabled", "shadow"))
_digit_recognition_mode = "disabled"
_sequence_recognition_mode = "disabled"


class DigitRecognitionMismatch(RuntimeError):
    """Raised when shadow inference disagrees with the legacy reader."""


def _set_digit_recognition_mode(mode: str) -> dict:
    global _digit_recognition_mode
    normalized = str(mode).strip().lower()
    if normalized not in DIGIT_RECOGNITION_MODES:
        return {"ok": False, "error": f"unsupported digit recognition mode: {mode}"}
    if normalized != "disabled":
        try:
            get_digit_classifier()
        except Exception as exc:  # noqa: BLE001
            return {"ok": False, "error": f"failed to load digit classifier: {exc}"}
    _digit_recognition_mode = normalized
    return {"ok": True, "mode": normalized}


def _set_sequence_recognition_mode(mode: str) -> dict:
    global _sequence_recognition_mode
    normalized = str(mode).strip().lower()
    if normalized not in DIGIT_RECOGNITION_MODES:
        return {"ok": False, "error": f"unsupported sequence recognition mode: {mode}"}
    if normalized != "disabled":
        try:
            get_sequence_classifier()
        except Exception as exc:  # noqa: BLE001
            return {"ok": False, "error": f"failed to load sequence classifier: {exc}"}
    _sequence_recognition_mode = normalized
    return {"ok": True, "mode": normalized}

DEFAULT_REGION = {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0}


def _cv_code_fingerprint() -> str:
    try:
        with open(__file__, "rb") as fh:
            return hashlib.sha256(fh.read()).hexdigest()[:12]
    except OSError:
        return "unknown"


def _support_diagnostics_meta() -> dict:
    return {
        "cvFile": __file__,
        "cvFingerprint": _cv_code_fingerprint(),
        "supportSkillContourSplit": True,
        "supportRowAnchorSearchRegion": dict(SUPPORT_ROW_ANCHOR_REGION),
    }


class TemplateLoadError(RuntimeError):
    """A template required by the current runtime request cannot be loaded."""

    def __init__(self, template_key: Optional[str] = None, template_path: Optional[str] = None):
        self.response = _template_load_error(template_key, template_path)
        super().__init__(self.response["error"])


def _read_template_image(
    path: str,
    flags: int = cv2.IMREAD_UNCHANGED,
    template_key: Optional[str] = None,
) -> np.ndarray:
    """Read a selected template. Missing/corrupt templates always fail."""
    image = read_image(path, flags)
    if image is None:
        raise TemplateLoadError(template_key, path)
    return image


def _available_template_key(*keys: str) -> str:
    """Resolve an explicitly supported alias before loading the selected key."""
    return next((key for key in keys if key in templates or _template_path_for_key(key)), keys[0])


def _get_template(template_key: str) -> np.ndarray:
    tmpl = templates.get(template_key)
    if tmpl is not None:
        return tmpl
    path = _template_path_for_key(template_key)
    if path is None:
        raise TemplateLoadError(template_key)
    gray, mask = _read_template_png(path, template_key)
    _template_source_paths[template_key] = path
    templates[template_key] = gray
    if mask is not None:
        template_masks[template_key] = mask
    static_template_keys.add(template_key)
    return gray


def _servants_json_path() -> Optional[str]:
    env_path = os.environ.get("MASH_CV_SERVANTS_JSON_PATH")
    if env_path and os.path.isfile(env_path):
        return env_path
    return None


def _load_servant_catalog() -> list[dict]:
    global _servant_catalog_cache
    if _servant_catalog_cache is not None:
        return _servant_catalog_cache
    path = _servants_json_path()
    if not path:
        _servant_catalog_cache = []
        return _servant_catalog_cache
    try:
        with open(path, "r", encoding="utf-8") as f:
            loaded = json.load(f)
    except Exception as exc:  # noqa: BLE001
        print(f"[mash-cv] failed to load servants.json: {exc}", file=sys.stderr)
        _servant_catalog_cache = []
        return _servant_catalog_cache
    _servant_catalog_cache = loaded if isinstance(loaded, list) else []
    return _servant_catalog_cache


@lru_cache(maxsize=1)
def _load_bond_identity_aliases() -> dict[tuple[int, int], list[str]]:
    path = os.path.join(os.path.dirname(__file__), "assets", "servant_identity_aliases.json")
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError) as exc:
        print(f"[mash-cv] failed to load servant identity aliases: {exc}", file=sys.stderr)
        return {}
    if not isinstance(data, dict) or data.get("schemaVersion") != 1:
        return {}
    entries = data.get("entries")
    if not isinstance(entries, list):
        return {}
    aliases: dict[tuple[int, int], list[str]] = {}
    for entry in entries:
        if not isinstance(entry, dict):
            continue
        identity = (entry.get("collectionNo"), entry.get("atlasId"))
        if any(type(value) is not int or value <= 0 for value in identity):
            continue
        names = entry.get("cnNames")
        if not isinstance(names, list):
            continue
        target = aliases.setdefault(identity, [])
        for name in names:
            if isinstance(name, str) and name.strip() and name.strip() not in target:
                target.append(name.strip())
    return aliases


# ---------------------------------------------------------------------------
# Support-select OCR detector
# ---------------------------------------------------------------------------

# Lazy proxy to a disposable OCR worker. RapidOCR/ONNX is never imported in
# this long-running process; recycling the worker releases its native arenas.
_ocr_engine: Any = None

# Active game server. Drives which OCR model `_get_ocr()` pins.
# Updated by the `set_server` REPL command (sent by the Rust side after
# `load_templates` / `load_config`). Defaults to "JP" so older Rust
# binaries that don't issue `set_server` keep their original behaviour.
_current_server: str = "JP"


def _set_server(server: str) -> dict:
    """REPL handler for ``{"cmd":"set_server","server":"JP"|"CN"|"TW"}``.

    Normalizes the value, drops the cached OCR engine so the next
    ``find_supports`` rebuilds against the matching rec model, and
    returns the resolved server in the response so the Rust side can log
    what stuck. Unknown values are coerced to ``"JP"`` rather than
    erroring — keeping the sidecar boot-resilient against a future Rust
    binary sending a server token this build doesn't know about.
    """
    global _current_server, _ocr_engine
    requested = (server or "").strip().upper()
    resolved = requested if requested in ("JP", "CN", "TW") else "JP"
    changed = resolved != _current_server
    _current_server = resolved
    if changed:
        close = getattr(_ocr_engine, "close", None)
        if callable(close):
            close("server-changed")
        _ocr_engine = None
    print(
        f"[mash-cv] set_server -> {resolved} (requested={requested!r}, "
        f"ocr_reset={changed})",
        file=sys.stderr,
    )
    return {"ok": True, "server": resolved, "ocrReset": changed}


def _release_ocr(reason: str = "released") -> dict:
    """Stop the disposable OCR worker while keeping stream/template state."""
    global _ocr_engine
    worker = _ocr_engine
    _ocr_engine = None
    close = getattr(worker, "close", None)
    if callable(close):
        close(reason)
        return {"ok": True, "released": True}
    return {"ok": True, "released": False}


def _get_ocr() -> Optional[Any]:
    """Return a lazy RapidOCR-compatible proxy backed by a child process."""
    global _ocr_engine
    if _ocr_engine is not None:
        return _ocr_engine
    from mash_cv.ocr_client import OcrWorkerClient

    _ocr_engine = OcrWorkerClient(_current_server)
    return _ocr_engine


def _ocr_region(
    img: np.ndarray,
    region: dict,
    *,
    scale: float = 1.0,
    min_score: Optional[float] = None,
    chapter_map: bool = False,
    det_limit: Optional[dict] = None,
) -> dict:
    """Run OCR inside ``region`` and return raw fragments + joined text."""
    h, w = img.shape[:2]
    if h == 0 or w == 0:
        return {"fragments": [], "fullText": ""}

    rx = max(0, int(round(region["x"] * w)))
    ry = max(0, int(round(region["y"] * h)))
    rw = max(1, min(int(round(region["w"] * w)), w - rx))
    rh = max(1, min(int(round(region["h"] * h)), h - ry))
    crop = img[ry : ry + rh, rx : rx + rw]
    if crop.size == 0 or np.all(crop == crop[0, 0]):
        return {"fragments": [], "fullText": ""}

    ocr = _get_ocr()
    if ocr is None:
        return {
            "fragments": [],
            "fullText": "",
            "error": "RapidOCR not available",
        }

    # Cap the requested output, including magnification of sub-1280 ROIs.
    scale = min(max(1.0, float(scale)), 1280.0 / max(rw, rh))
    target = (max(1, round(rw * scale)), max(1, round(rh * scale)))
    if scale < 1:
        ocr_crop = cv2.resize(crop, target, interpolation=cv2.INTER_AREA)
    elif scale > 1:
        # Preserve thin Roman strokes on low-resolution dialogs. Small line
        # rereads retain cubic 2x; slight enlargement needs no sharpening.
        interpolation = cv2.INTER_CUBIC
        if max(rw, rh) > 640:
            interpolation = cv2.INTER_LANCZOS4 if scale >= 1.5 and rh * 3 > rw else cv2.INTER_LINEAR
        ocr_crop = cv2.resize(crop, target, interpolation=interpolation)
    else:
        ocr_crop = crop
    if min_score is not None:
        raw, _ = ocr(ocr_crop, text_score=min_score)
    elif chapter_map:
        raw, _ = ocr.detect(ocr_crop, chapter_map=True)
    elif det_limit is not None:
        raw, _ = ocr.detect(ocr_crop, det_limit=det_limit)
    else:
        raw, _ = ocr(ocr_crop)
    if not raw:
        return {"fragments": [], "fullText": ""}

    fragments: list[dict] = []
    texts: list[str] = []
    for box, text, conf in raw:
        pts = np.asarray(box, dtype=np.float32) * np.array(
            [rw / target[0], rh / target[1]], dtype=np.float32
        )
        np.clip(pts, [0, 0], [rw, rh], out=pts)
        pts += np.array([rx, ry], dtype=np.float32)
        norm_region = _poly_to_norm_rect(pts, w, h)
        text_str = str(text).strip()
        if text_str:
            texts.append(text_str)
        fragments.append(
            {
                "text": text_str,
                "region": norm_region,
                "ocrConfidence": float(conf) if conf is not None else 0.0,
            }
        )

    return {"fragments": fragments, "fullText": "\n".join(texts)}


# ---------------------------------------------------------------------------
# Template / config loading
# ---------------------------------------------------------------------------


def _normalize_template_key_prefix(prefix: str) -> str:
    prefix = str(prefix or "").replace("\\", "/").strip("/")
    return f"{prefix}/" if prefix else ""


def _load_templates(directory: str, append: bool = False, key_prefix: str = "") -> dict:
    global templates_dir
    key_prefix = _normalize_template_key_prefix(key_prefix)
    if not append:
        templates.clear()
        template_masks.clear()
        static_template_keys.clear()
        template_dirs.clear()
        _template_source_paths.clear()
        _icon_color_sig.clear()
    count = 0
    if not os.path.isdir(directory):
        raise TemplateLoadError(template_path=directory)
    directory = os.path.abspath(directory)
    for root, _, files in os.walk(directory):
        for fname in files:
            if not fname.lower().endswith(".png"):
                continue
            path = os.path.join(root, fname)
            relative = os.path.relpath(path, directory).replace(os.sep, "/")
            key = f"{key_prefix}{os.path.splitext(relative)[0]}"
            gray, mask = _read_template_png(path, key)
            _template_source_paths[key] = path
            templates[key] = gray
            if mask is not None:
                template_masks[key] = mask
            else:
                template_masks.pop(key, None)
            static_template_keys.add(key)
            count += 1
    templates_dir = directory
    if directory in template_dirs:
        template_dirs.remove(directory)
    template_dirs.append(directory)
    response = {"ok": True, "count": count}
    if append:
        response["append"] = True
    if key_prefix:
        response["keyPrefix"] = key_prefix
    return response


def _read_template_png(
    path: str, template_key: Optional[str] = None,
) -> tuple[np.ndarray, Optional[np.ndarray]]:
    """Load a template PNG into a (grayscale, alpha_mask) pair.

    The mask is returned only when the PNG's alpha channel has at least one
    non-fully-opaque pixel — fully opaque alpha is equivalent to no mask, so
    we save the memory and let callers run the cheaper unmasked path. The
    grayscale matrix is BGR→GRAY of the colour channels (alpha is **not**
    pre-multiplied into the gray, since pre-multiplication onto black is
    exactly the bug we are working around — the transparent corners would
    otherwise be baked into the template and dragged the score down for any
    on-screen instance whose surroundings were not also black).
    """
    raw = _read_template_image(path, cv2.IMREAD_UNCHANGED, template_key)
    if raw.ndim == 2:
        return raw, None
    if raw.ndim != 3:
        raise TemplateLoadError(template_key, path)
    if raw.shape[2] == 4:
        bgr = raw[:, :, :3]
        alpha = raw[:, :, 3]
        gray = cv2.cvtColor(bgr, cv2.COLOR_BGR2GRAY)
        mask = alpha if (alpha < 255).any() else None
        return gray, mask
    if raw.shape[2] == 3:
        return cv2.cvtColor(raw, cv2.COLOR_BGR2GRAY), None
    raise TemplateLoadError(template_key, path)


def _deep_merge_dict(base: dict, override: dict) -> dict:
    merged = dict(base)
    for key, value in override.items():
        existing = merged.get(key)
        if isinstance(existing, dict) and isinstance(value, dict):
            merged[key] = _deep_merge_dict(existing, value)
        else:
            merged[key] = value
    return merged


def _load_config(path: str, merge: bool = False) -> dict:
    global config
    try:
        with open(path, "r", encoding="utf-8") as f:
            loaded = json.load(f)
    except Exception as exc:
        return {"ok": False, "error": f"failed to load config: {exc}"}
    if merge:
        config = _deep_merge_dict(config, loaded)
    else:
        config = loaded
    screens = len(config.get("screens", {}))
    response = {"ok": True, "screens": screens}
    if merge:
        response["merge"] = True
    return response


def _respond(obj: dict) -> None:
    """Write a JSON response line. Kept for tests / direct callers; the REPL
    uses :func:`_reply` so it can echo the request id."""
    print(json.dumps(obj), flush=True)


def _reply(req_id, obj: dict) -> None:
    """Write a response line, attaching the request ``id`` so the Rust client
    can ignore stale responses from previously timed-out requests."""
    if req_id is not None and "id" not in obj:
        obj = {**obj, "id": req_id}
    print(json.dumps(obj), flush=True)


# ---------------------------------------------------------------------------
# Frame source: either an explicit `imagePath` (tests, legacy) or the scrcpy
# stream started via `start_stream`.
# ---------------------------------------------------------------------------


_last_image_path_cache: Optional[tuple[str, int, int, np.ndarray]] = None


def _read_cached_image(image_path: str) -> Optional[np.ndarray]:
    global _last_image_path_cache
    try:
        st = os.stat(image_path)
    except OSError:
        _last_image_path_cache = None
        return read_image(image_path)
    cached = _last_image_path_cache
    if (
        cached is not None
        and cached[0] == image_path
        and cached[1] == st.st_mtime_ns
        and cached[2] == st.st_size
    ):
        return cached[3].copy()
    img = read_image(image_path)
    if img is None:
        _last_image_path_cache = None
        return None
    _last_image_path_cache = (image_path, st.st_mtime_ns, st.st_size, img)
    return img.copy()


_frozen_snapshot: Optional[tuple[np.ndarray, dict]] = None


def _clear_frozen_frame() -> dict:
    global _frozen_snapshot
    _frozen_snapshot = None
    return {"ok": True}


def _freeze_stream_frame(cmd: dict) -> dict:
    global _frozen_snapshot
    _clear_frozen_frame()
    dead = {"ok": False, "streamAlive": False, "error": "scrcpy stream is dead"}
    if stream is None or not stream.is_stream_live():
        return dead
    after = int(cmd.get("afterFrameId") or 0)
    if cmd.get("requireNewer") and not after:
        _, current = stream.get_latest_snapshot()
        if current is not None:
            after = int(current["frameId"])
    image, meta = stream.wait_for_new_snapshot(after, max(0.0, float(cmd["waitSeconds"])))
    if not stream.is_stream_live():
        return dead
    if image is None or meta is None or int(meta["frameId"]) <= after:
        return {"ok": False, "streamAlive": True, "error": "no newer frame available yet"}
    _frozen_snapshot = image, meta
    return {"ok": True, "streamAlive": True, **meta}


def _read_quest_items(cmd: dict) -> dict:
    repeat = cmd.get("repeat") is True
    if cmd.get("imagePath"):
        return _with_frame(cmd, lambda img: read_quest_items(img, repeat))
    if _frozen_snapshot is not None:
        image, meta = _frozen_snapshot
    elif stream is not None:
        # Pixels and id must come from the same publication, even during CV.
        image, meta, alive = stream.get_probe_snapshot(None, float(cmd.get("waitSeconds", 5.0)))
        if not alive:
            return {"error": "scrcpy decoder thread stopped (stream is dead)"}
    else:
        return {"error": "no frame available: stream not started and no imagePath provided"}
    if image is None or meta is None:
        return {"error": "no frame available yet from scrcpy stream"}
    return {**read_quest_items(image, repeat), "frameId": int(meta["frameId"])}


# The fixed gold and quartz cards have the same screen and no slider icon.
# In the CN fixtures their foreground name patches differ by >20 luma at
# both 720p and 1080p. A large change here vetoes even a retry. The actual
# acceptance tolerance remains 0.25 for every region.
_FIXED_COST_NAME = dict(x=0.493, y=0.278, w=0.112, h=0.05)


def _verify_confirmation(cmd: dict) -> dict:
    # A pinned OCR image is not evidence that the decoder is still alive.
    # Never block publication while running template matching or luma probes.
    def veto(reason):
        return {"ok": False, "error": "stale confirmation", "reason": reason}

    def valid_luma(value):
        return type(value) in (int, float) and 0 <= value <= 255

    def valid_region(region):
        return (isinstance(region, dict)
                and all(type(region.get(k)) in (int, float) and 0 <= region[k] <= 1
                        for k in ("x", "y", "w", "h"))
                and region["w"] > 0 and region["h"] > 0)

    source = stream
    after = cmd.get("afterFrameId")
    regions, baseline = cmd.get("regions"), cmd.get("baseline")
    expected, slider = cmd.get("screen"), cmd.get("apSliderTemplate")
    names = cmd.get("screenNames")
    if (source is None or type(after) is not int or after <= 0
            or expected not in ("APRecovery", "Unknown")
            or (slider is not None and (not isinstance(slider, str) or not slider))
            or (names is not None and (not isinstance(names, list)
                                       or not all(isinstance(name, str) for name in names)))
            or not isinstance(regions, list) or not regions
            or not isinstance(baseline, list) or len(regions) != len(baseline)
            or not all(valid_luma(value) for value in baseline)
            or not all(valid_region(region) for region in regions)):
        return veto("stream_error")
    head = source.live_frame_id()
    if stream is not source or type(head) is not int or head < after:
        return veto("stream_error")
    if head == after:
        return {"ok": True, "frameId": head}
    unstable = False

    def inspect_latest(*, allow_click: bool) -> Optional[dict]:
        nonlocal head, unstable
        image, meta = source.get_latest_snapshot()
        frame_id = meta.get("frameId") if isinstance(meta, dict) else None
        if stream is not source or image is None or type(frame_id) is not int or frame_id < head:
            return veto("stream_error")
        for region, original in zip(regions, baseline):
            reading = _read_region_luma(image, region)
            if not reading.get("ok") or not valid_luma(reading.get("meanLuma")):
                return veto("stream_error")
            delta = abs(reading["meanLuma"] - original)
            if slider is None and region == _FIXED_COST_NAME and delta > 10:
                return veto("item_mismatch")
            unstable |= delta > 0.25

        # Luma alone never authorizes a retry. Check the same snapshot's
        # foreground identity before classifying any drift as transient.
        try:
            detected = _detect_screen(image, names)
        except TemplateLoadError as exc:
            return {**exc.response, **veto("detect_error")}
        if detected.get("error"):
            return veto("detect_error")
        if detected.get("screen") != expected:
            return veto("screen_changed")
        if detected.get("apSliderTemplate") != slider:
            return veto("item_mismatch")
        head = source.live_frame_id()
        if stream is not source or type(head) is not int or head < frame_id:
            return veto("stream_error")
        if head > frame_id:
            return None
        if unstable or not allow_click:
            return veto("frame_unstable")
        return {"ok": True, "frameId": head}

    for _ in range(3):
        result = inspect_latest(allow_click=True)
        if result is not None:
            return result
    # The click is vetoed. Inspect one last publication only to decide
    # whether a retry is safe on a verified, unchanged foreground.
    return inspect_latest(allow_click=False) or veto("churn_unverified")


def _load_frame(cmd: dict) -> tuple[Optional[np.ndarray], Optional[str]]:
    image_path = cmd.get("imagePath")
    if image_path:
        img = _read_cached_image(image_path)
        if img is None:
            return None, f"failed to read image: {image_path}"
        return img, None

    if _frozen_snapshot is not None:
        return _frozen_snapshot[0], None
    if stream is None:
        return None, "no frame available: stream not started and no imagePath provided"

    if (
        hasattr(stream, "is_stream_live")
        and getattr(stream, "_decode_thread", None) is not None
        and not stream.is_stream_live()
    ):
        return None, "scrcpy decoder thread stopped (stream is dead)"

    # First frame can take several seconds after start_stream while the
    # device-side encoder warms up, especially on emulators. Wait briefly
    # instead of failing the CV call immediately.
    frame = stream.wait_for_frame(timeout=float(cmd.get("waitSeconds", 5.0)))
    if frame is None:
        # Distinguish "decoder thread died" from "no frame yet" so the runner
        # can fail fast instead of silently grinding on a dead stream.
        if not stream.is_decoder_alive():
            return None, "scrcpy decoder thread stopped (stream is dead)"
        return None, "no frame available yet from scrcpy stream"
    return frame, None


def _load_command_card_frame(cmd: dict, regions: list[dict]) -> tuple[Optional[np.ndarray], Optional[str]]:
    if cmd.get("imagePath") or not cmd.get("awaitCardPresentation") or stream is None:
        return _load_frame(cmd)
    frame, info = stream.get_latest_snapshot()
    if frame is None or info is None:
        return _load_frame(cmd)

    deadline = time.monotonic() + CARD_PRESENTATION_TIMEOUT
    upright_ms = None
    while True:
        if _command_cards_upright(frame, regions):
            decoded_ms = info["decodedAtMs"]
            if upright_ms is None:
                upright_ms = decoded_ms
            after_upright_ms = decoded_ms - upright_ms
            if after_upright_ms >= NP_CARD_REVEAL_GRACE_MS and (
                after_upright_ms >= NP_REVEAL_MAX_MS or not _np_cards_revealing(frame)
            ):
                return frame, None
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            break
        newer, new_info = stream.wait_for_new_snapshot(info["frameId"], remaining)
        if newer is None or new_info is None:
            break
        frame, info = newer, new_info

    # Special overlays or a paused stream can hide a card border. Leave actual
    # presence/ownership checks and recovery to the existing selection loop.
    print("[mash-cv] card presentation wait timed out; using latest frame", file=sys.stderr)
    return frame, None


def _stream_retry_allowed(req_id) -> bool:
    # Rust holds the transport lock and answers this continuation before any
    # other request can reach the REPL.
    _reply(req_id, {"retryReady": True})
    try:
        decision = json.loads(sys.stdin.readline())
    except json.JSONDecodeError:
        return False
    return isinstance(decision, dict) and decision.get("id") == req_id and decision.get("retry") is True


def _start_stream(cmd: dict) -> dict:
    global stream
    _clear_frozen_frame()

    jar_path = cmd.get("jarPath")
    if not jar_path:
        return {"ok": False, "error": "missing 'jarPath'"}
    if not os.path.exists(jar_path):
        return {"ok": False, "error": f"jar not found: {jar_path}"}

    adb_path = cmd.get("adbPath") or "adb"

    if stream is not None:
        try:
            stream.stop()
        except Exception as exc:  # noqa: BLE001
            print(f"[mash-cv] previous stream stop error: {exc}", file=sys.stderr)
        stream = None

    try:
        from mash_cv.stream_startup import start_with_retry
    except Exception as exc:  # noqa: BLE001
        return {"ok": False, "error": f"failed to import stream module: {exc}"}

    serial = cmd.get("serial") or None
    max_size = int(cmd.get("maxSize", 0))
    bit_rate = int(cmd.get("bitRate", 8_000_000))
    max_fps = int(cmd.get("maxFps", 0))
    display_id = int(cmd.get("displayId", 0))

    stream_options = dict(
        adb_path=adb_path,
        jar_path=jar_path,
        serial=serial,
        max_size=max_size,
        bit_rate=bit_rate,
        max_fps=max_fps,
        display_id=display_id,
    )
    req_id = cmd.get("id")
    retry_allowed = None
    if cmd.get("confirmRetry") is True and type(req_id) is int:
        retry_allowed = lambda: _stream_retry_allowed(req_id)
    stream, result = start_with_retry(
        stream_options, cmd.get("control") is True, float(cmd.get("warmupSeconds", 15.0)),
        cmd.get("emulatorName"), cmd.get("mashVersion"), retry_allowed,
    )
    return result


def _scrcpy_touch(cmd: dict) -> dict:
    if stream is None:
        return {"ok": False, "error": "stream not started"}
    try:
        stream.send_touch(cmd)
    except (ValueError, RuntimeError, OSError) as exc:
        # Rejected input must not tear down the shared video/recognition process.
        # Do not replay: a socket failure may have delivered part of the gesture.
        return {"ok": False, "error": str(exc)}
    return {"ok": True}


def _stop_stream() -> dict:
    global stream
    _clear_frozen_frame()
    recognition_diagnostics.reset()
    if stream is None:
        return {"ok": True, "running": False}
    stopped, stream = stream, None
    try:
        stopped.stop()
    except Exception as exc:  # noqa: BLE001
        return {"ok": False, "running": False, "error": str(exc)}
    return {"ok": True, "running": False}


def _get_frame(cmd: dict) -> dict:
    if stream is None:
        return {"ok": False, "error": "stream not started"}
    wait = float(cmd.get("waitSeconds", 10.0))
    image_format = str(cmd.get("format", "jpeg")).lower()
    output_path = cmd.get("outputPath")
    raw_after = cmd.get("afterFrameId")
    after_frame_id = int(raw_after) if raw_after is not None else None
    require_live = bool(cmd.get("requireLive", False))
    if image_format == "png":
        encoded_field = "pngB64"
    elif image_format in ("jpeg", "jpg"):
        encoded_field = "jpegB64"
    else:
        return {"ok": False, "error": f"unsupported frame format: {image_format}"}

    status = {}
    frame_width = stream.width
    frame_height = stream.height
    frame_id = None
    stream_alive = True
    if hasattr(stream, "get_encoded_snapshot"):
        quality = int(cmd.get("quality", 85))
        encoded, meta, stream_alive = stream.get_encoded_snapshot(
            image_format,
            quality=quality,
            wait=wait,
            after_frame_id=after_frame_id,
            require_live=require_live,
        )
        if meta is not None:
            status = {key: meta[key] for key in ("frameBlack", "blackFrameDurationMs", "videoEncoder")
                      if key in meta}
            frame_width = int(meta["width"])
            frame_height = int(meta["height"])
            frame_id = int(meta["frameId"])
    else:
        if image_format == "png":
            encoded = stream.get_latest_png(wait=wait)
        else:
            quality = int(cmd.get("quality", 85))
            encoded = stream.get_latest_jpeg(quality=quality, wait=wait)
        if hasattr(stream, "is_decoder_alive"):
            stream_alive = bool(stream.is_decoder_alive())

    if encoded is None:
        if not stream_alive:
            return {
                "ok": False,
                "streamAlive": False,
                "error": "scrcpy decoder thread stopped (stream is dead)",
            }
        if after_frame_id is not None:
            return {
                "ok": False,
                "streamAlive": True,
                "error": "no newer frame available yet",
            }
        return {"ok": False, "streamAlive": True, "error": "no frame available yet"}

    if isinstance(output_path, str) and output_path.strip():
        target = pathlib.Path(output_path)
        tmp = target.with_name(f".{target.name}.{os.getpid()}.tmp")
        try:
            target.parent.mkdir(parents=True, exist_ok=True)
            tmp.write_bytes(encoded)
            os.replace(tmp, target)
        except OSError as exc:
            try:
                tmp.unlink(missing_ok=True)
            except OSError:
                pass
            return {
                "ok": False,
                "streamAlive": stream_alive,
                "error": f"failed to write frame to outputPath: {exc}",
            }
        resp = {
            "ok": True,
            **status,
            "written": True,
            "streamAlive": stream_alive,
            "width": frame_width,
            "height": frame_height,
        }
        if frame_id is not None:
            resp["frameId"] = frame_id
        return resp
    resp = {
        "ok": True,
        "streamAlive": stream_alive,
        **status,
        encoded_field: base64.b64encode(encoded).decode("ascii"),
        "width": frame_width,
        "height": frame_height,
    }
    if frame_id is not None:
        resp["frameId"] = frame_id
    return resp


# ---------------------------------------------------------------------------
# Main REPL
# ---------------------------------------------------------------------------


def _handle_find_region_command(cmd: dict) -> dict:
    """Handle the configurable debug/template matcher outside the REPL loop."""
    img, err = _load_frame(cmd)
    if img is None:
        return {"found": False, "error": err}

    use_alpha_mask = cmd.get("alphaMask") is True
    raw_tmpl = _read_template_image(
        cmd["templatePath"],
        cv2.IMREAD_UNCHANGED if use_alpha_mask else cv2.IMREAD_GRAYSCALE,
    )

    alpha_mask = None
    if use_alpha_mask and len(raw_tmpl.shape) == 3 and raw_tmpl.shape[2] == 4:
        alpha_mask = raw_tmpl[:, :, 3]
        alpha_background = cmd.get("alphaBackground")
        if isinstance(alpha_background, (int, float)):
            alpha = alpha_mask.astype(np.float32)[:, :, None] / 255.0
            background = float(np.clip(alpha_background, 0, 255))
            tmpl = cv2.cvtColor(
                (
                    raw_tmpl[:, :, :3].astype(np.float32) * alpha
                    + background * (1.0 - alpha)
                ).astype(np.uint8),
                cv2.COLOR_BGR2GRAY,
            )
            alpha_mask = None
        else:
            tmpl = cv2.cvtColor(raw_tmpl, cv2.COLOR_BGRA2GRAY)
    elif len(raw_tmpl.shape) == 3:
        tmpl = cv2.cvtColor(raw_tmpl, cv2.COLOR_BGR2GRAY)
    else:
        tmpl = raw_tmpl

    tmpl = _resize_template(tmpl, cmd.get("templateSize"))
    if alpha_mask is not None and cmd.get("templateSize"):
        alpha_mask = _resize_template(alpha_mask, cmd.get("templateSize"))
    tmpl = _crop_template(tmpl, cmd.get("templateCrop"))
    if alpha_mask is not None:
        alpha_mask = _crop_template(alpha_mask, cmd.get("templateCrop"))
    if tmpl.size == 0:
        return {"found": False, "error": "empty template crop"}

    raw_scales = cmd.get("scales")
    scales = (
        tuple(
            float(scale)
            for scale in raw_scales
            if isinstance(scale, (int, float)) and float(scale) > 0
        )
        if isinstance(raw_scales, list)
        else ()
    )
    if not scales:
        scales = (1.0,)
    matcher = (
        _match_template_region_multiscale
        if isinstance(raw_scales, list)
        else _match_template_region
    )
    kwargs = {"scales": scales} if matcher is _match_template_region_multiscale else {}
    if matcher is _match_template_region_multiscale and alpha_mask is not None:
        kwargs["mask"] = alpha_mask
    return matcher(
        img,
        tmpl,
        cmd.get("region", DEFAULT_REGION),
        cmd.get("threshold", 0.8),
        **kwargs,
    )


@contextmanager
def _template_request(cmd: dict):
    try:
        yield
    except TemplateLoadError as exc:
        _reply(cmd.get("id"), exc.response)
    except Exception as exc:  # noqa: BLE001 - keep REPL alive and surface actionable error
        traceback.print_exc(file=sys.stderr)
        _reply(cmd.get("id"), {"error": f"sidecar internal error ({type(exc).__name__}): {exc}"})


def _with_frame(cmd: dict, fn, error_payload=None) -> dict:
    """Load frame once and run `fn(img)` or return a structured frame-error reply."""
    img, err = _load_frame(cmd)
    if img is None:
        if callable(error_payload):
            return error_payload(err)
        payload = dict(error_payload) if error_payload is not None else {}
        payload["error"] = err if error_payload is not None else (err or "frame unavailable")
        return payload
    return fn(img)


def _sample_skill_state(cmd: dict) -> dict:
    if stream is None:
        return {"ok": False, "streamAlive": False, "error": "stream not started"}
    after = cmd.get("afterFrameId")
    after = int(after) if after is not None else None
    img, meta, alive = stream.get_probe_snapshot(after, float(cmd.get("waitSeconds", 0.06)))
    if not alive:
        return {"ok": False, "streamAlive": False, "error": "scrcpy stream is dead"}
    if img is None or meta is None:
        return {"ok": False, "streamAlive": True, "error": "no frame available yet"}

    menu = _find_element_by_name(img, cmd["menuScreen"], cmd["menuElement"])
    if menu.get("error"):
        return {"ok": False, "streamAlive": True, "error": menu["error"]}
    core = _read_region_luma(img, {"x": 0.1, "y": 0.1, "w": 0.8, "h": 0.8})
    slot = _read_region_luma(img, cmd["slotRegion"]) if cmd.get("slotRegion") else None
    dialog = _probe_skill_use_dialog(
        img, cmd["dialogTemplate"], cmd["dialogRegion"],
        float(cmd["dialogThreshold"]), cmd["confirmRegion"],
    )
    if not stream.is_stream_live():
        return {"ok": False, "streamAlive": False, "error": "scrcpy stream is dead"}
    return {
        "ok": True, "streamAlive": True, "frameId": meta["frameId"],
        "staticFrame": after is not None and meta["frameId"] <= after,
        "coreLuma": core["meanLuma"], "menuFound": menu["found"],
        "slotLuma": slot["meanLuma"] if slot and slot["ok"] else None,
        "dialogProbe": dialog,
    }


def _probe_battle_ready(cmd: dict) -> dict:
    if not cmd.get("imagePath") and (stream is None or not stream.is_stream_live()):
        return {"ok": False, "streamAlive": False, "error": "scrcpy stream is dead"}

    def probe(img):
        attack = _find_element_by_name(img, "Battle", "attack_button")
        menu = _find_element_by_name(img, "Battle", "battle_action_menu")
        error = attack.get("error") or menu.get("error")
        if error:
            return {"ok": False, "error": error}
        return {"ok": True, "attackFound": attack["found"], "menuFound": menu["found"]}

    return _with_frame(cmd, probe, {"ok": False})


def _handle_detect(cmd: dict) -> dict:
    metadata = None
    img = err = None
    if not cmd.get("imagePath"):
        if _frozen_snapshot is not None:
            img, metadata = _frozen_snapshot
        elif (hasattr(stream, "get_latest_snapshot")
              and (getattr(stream, "_decode_thread", None) is None or stream.is_stream_live())):
            img, metadata = stream.get_latest_snapshot()
    if img is None:
        img, err = _load_frame(cmd)
        if img is not None and cmd.get("diagnostics"):
            metadata = {"source": "image", "width": img.shape[1], "height": img.shape[0]}
    if img is None:
        if cmd.get("diagnostics"):
            recognition_diagnostics.no_frame(err or "frame unavailable")
        return {"screen": "Unknown", "score": 0.0, "error": err or "frame unavailable"}
    if cmd.get("diagnostics"):
        result = recognition_diagnostics.detect(img, metadata, _detect_screen, cmd.get("screenNames"))
    else:
        result = _detect_screen(img, cmd.get("screenNames"))
    if metadata and "frameBlack" in metadata:
        result.update(frameBlack=metadata["frameBlack"],
                      blackFrameDurationMs=metadata["blackFrameDurationMs"])
    return result


def _handle_find_command_cards(cmd: dict) -> dict:
    regions = cmd.get("cardRegions") or list(DEFAULT_COMMAND_CARD_SLOTS)
    img, err = _load_command_card_frame(cmd, regions)
    if img is None:
        return {"cards": [], "error": err}
    return _find_command_cards(
        img,
        regions,
        [int(s) for s in cmd.get("servantIds", []) if s is not None],
        cmd.get("assetsDir"),
        float(cmd.get("faceThreshold", 0.5)),
        bool(cmd.get("includeCriticalChance", True)),
        cmd.get("commandCodes"),
    )


def _handle_find_supports(cmd: dict) -> dict:
    return _with_frame(
        cmd,
        lambda img: _find_supports(
            img,
            cmd.get("listRegion") or SUPPORT_LIST_REGION,
            str(cmd.get("expectedName", "")),
            [str(n) for n in cmd.get("expectedNpNames", []) if n],
            float(cmd.get("nameThreshold", SUPPORT_NAME_THRESHOLD)),
            float(cmd.get("npThreshold", SUPPORT_NP_THRESHOLD)),
            float(cmd.get("pairDy", SUPPORT_ROW_PAIR_DY)),
            bool(cmd.get("includeSupportDetails", False)),
            [str(n) for n in (cmd.get("expectedNames") or []) if n],
            [str(n) for n in (cmd.get("excludedNames") or []) if n],
            bool(cmd.get("requireNpMatch", False)),
            bool(cmd.get("supportFullListOcrFallback", False)),
            False,
            bool(cmd.get("matchAnyServant", False)),
        ),
        lambda err: {
            "supports": [],
            "diagnostics": {
                "listRegion": SUPPORT_LIST_REGION,
                "nameCandidates": [],
                "npCandidates": [],
                "fragmentCount": 0,
                "fragments": [],
                "nameOnlyFallback": False,
                "nameOnlyReason": "",
                "requireNpMatch": bool(cmd.get("requireNpMatch", False)),
                **_support_diagnostics_meta(),
            },
            "error": err,
        },
    )


# One entry scoped to one live stream frame and one unbroken input epoch.
_dialog_cache = None


def _compact_dialog(cmd: dict) -> dict:
    global _dialog_cache
    limit = {"type": "max", "side": 832}
    region = cmd["region"]
    if cmd.get("imagePath"):
        return _with_frame(cmd, lambda img: _ocr_region(img, region, det_limit=limit))
    if stream is None:
        return {"error": "no frame available: stream not started"}
    if _frozen_snapshot is not None:
        img, meta = _frozen_snapshot
        alive = stream.is_stream_live()
    else:
        img, meta, alive = stream.get_probe_snapshot(None, float(cmd.get("waitSeconds", 5.0)))
    if not alive or img is None:
        _dialog_cache = None
        return {"error": "no live frame available for dialog check"}
    frame = (meta or {}).get("frameId")
    epoch = cmd.get("inputEpoch")
    key = None
    if isinstance(frame, int) and frame > 0 and isinstance(epoch, int):
        key = (_current_server, id(stream), frame, epoch, tuple(region[k] for k in "xywh"))
    if key is not None and _dialog_cache is not None and _dialog_cache[0] == key:
        return {**_dialog_cache[1], "ocrCacheHit": True}
    _dialog_cache = None
    result = _ocr_region(img, region, det_limit=limit)
    if key is not None and "error" not in result:
        _dialog_cache = (key, result)
    return dict(result)


def _handle_ocr_region(cmd: dict) -> dict:
    if (cmd.get("compactDialog") is True and cmd.get("minScore") is None
            and not cmd.get("completeActivityTitles") and not cmd.get("chapterMap")):
        return _compact_dialog(cmd)

    def _run(img):
        # Only an explicit, narrow HUD read may opt into the 1088 detector.
        # Keep the ordinary-dialog budget private to its separate entry point.
        region = cmd.get("region", DEFAULT_REGION)
        limit = cmd.get("detLimit")
        hud = (limit == {"type": "max", "side": 1088}
               and isinstance(region, dict) and 0 < float(region.get("h", 1.0)) <= 0.20
               and not any(cmd.get(k) for k in ("completeActivityTitles", "targetTitle", "chapterMap", "compactDialog"))
               and cmd.get("minScore") is None)
        raw_min_score = cmd.get("minScore")
        min_score = float(raw_min_score) if raw_min_score is not None else None
        result = _ocr_region(
            img,
            cmd.get("region", DEFAULT_REGION),
            scale=float(cmd.get("scale", 1.0)),
            min_score=min_score,
            chapter_map=cmd.get("chapterMap") is True and not cmd.get("completeActivityTitles"),
            **({"det_limit": limit} if hud else {}),
        )
        if cmd.get("completeActivityTitles", False):
            from .cn_activity import complete_cost_rows, complete_titles
            recognize = getattr(_get_ocr(), "text_recognizer", None)
            result = complete_titles(img, result, _ocr_region, target_title=cmd.get("targetTitle"),
                                     recognize_batch=recognize)
            result = complete_cost_rows(img, result, _ocr_region, recognize)
        return result

    return _with_frame(cmd, _run, {"fragments": [], "fullText": ""})


def _handle_recognize_owned_grand_ce(cmd: dict) -> dict:
    from mash_cv.owned_grand_ce import EMPTY_SLOT_NAMES, recognize_owned_grand_ce

    def _run(img):
        slots = cmd.get("slots")
        empty_templates = None
        if slots is not None:
            empty_templates = []
            for name in EMPTY_SLOT_NAMES:
                try:
                    empty_templates.append(_get_template(f"team_grand_ce/{name}"))
                except TemplateLoadError:
                    empty_templates.append(None)
        return recognize_owned_grand_ce(
            img,
            slots,
            _get_template("team_grand_ce/title"),
            _get_template("shared/button_dialog"),
            empty_templates,
        )

    return _with_frame(cmd, _run, {})


def _handle_verify_support_ce(cmd: dict) -> dict:
    def _run(img):
        template_path = cmd.get("templatePath")
        if not template_path:
            return {"score": 0.0, "passed": False, "error": "missing 'templatePath'"}
        return _verify_support_ce(
            img,
            cmd.get("region", DEFAULT_REGION),
            template_path,
            float(cmd.get("threshold", 0.7)),
            bool(cmd.get("mlbRequired", False)),
            cmd.get("grandBondCeMode"),
            float(cmd.get("fullGateThreshold", CE_OCCLUSION_SAFE_MIN_FULL_SCORE)),
            float(cmd.get("mlbIconThreshold", CE_DECORATION_ICON_THRESHOLD)),
            float(cmd.get("bondIconThreshold", CE_DECORATION_ICON_THRESHOLD)),
        )

    return _with_frame(cmd, _run, {"score": 0.0, "passed": False})


def _handle_grid_command(action: str, cmd: dict) -> dict:
    handlers = {
        "find_item_grid": _find_item_grid,
        "read_craft_essence_grid": _read_craft_essence_grid,
        "find_enhancement_servant_grid": _find_enhancement_servant_grid,
    }
    fn = handlers[action]
    deadline = time.monotonic() + float(cmd.get("retrySeconds", 0.0))
    interval = float(cmd.get("retryIntervalSeconds", 0.15))
    attempts = 0
    while True:
        img, err = _load_frame(cmd)
        attempts += 1
        if img is None:
            return {"found": False, "error": err}
        last_result = fn(img, cmd)
        last_result["diagnostics"]["attempts"] = attempts
        if (
            last_result["diagnostics"].get("anchorCount", 0) > 0
            or "imagePath" in cmd
            or time.monotonic() >= deadline
        ):
            return last_result
        time.sleep(max(0.02, interval))


def _handle_cn_story_list(cmd: dict) -> dict:
    from .ocr_client import ocr_command_budget

    def _run(img):
        from functools import partial
        from .cn_story_quest import read_cn_story_list

        find_el = partial(_find_element, template_reference_width=INTERLUDE_REFERENCE_WIDTH)
        ocr = _get_ocr()
        text_rec = getattr(ocr, "text_recognizer", None) if ocr is not None else None
        with ocr_command_budget():
            return read_cn_story_list(img, _ocr_region, find_el, text_rec)

    return _with_frame(cmd, _run)


def _dispatch_command(action: Optional[str], cmd: dict) -> dict:
    global _dialog_cache
    from .ocr_client import command_samples, ocr_command_budget

    if action in ("start_stream", "stop_stream", "set_server", "scrcpy_touch", "release_ocr"):
        _dialog_cache = None
    with ocr_command_budget():
        reply = _dispatch_command_inner(action, cmd)
        samples = command_samples()
        if samples and isinstance(reply, dict):
            reply = {**reply, "ocrSamples": samples}
        return reply


def _dispatch_command_inner(action: Optional[str], cmd: dict) -> dict:
    if action in ("find_item_grid", "find_enhancement_servant_grid", "read_craft_essence_grid"):
        return _handle_grid_command(action, cmd)
    handlers = {
        "ping": lambda c: {"ok": True, "recognitionDiagnosticsVersion": 1},
        "configure_recognition_diagnostics": lambda c: (
            recognition_diagnostics.reset(int(c.get("timeoutCount", 100))),
            {"ok": True},
        )[1],
        "get_recognition_diagnostics": lambda c: recognition_diagnostics.export(
            config, _template_source_path_for_key
        ),
        "load_templates": lambda c: _load_templates(
            c["dir"], bool(c.get("append", False)), str(c.get("keyPrefix", ""))
        ),
        "load_config": lambda c: _load_config(c["path"], bool(c.get("merge", False))),
        "set_server": lambda c: _set_server(str(c.get("server", ""))),
        "set_digit_recognition_mode": lambda c: _set_digit_recognition_mode(str(c.get("mode", ""))),
        "set_sequence_recognition_mode": lambda c: _set_sequence_recognition_mode(str(c.get("mode", ""))),
        "freeze_stream_frame": _freeze_stream_frame,
        "verify_confirmation": _verify_confirmation,
        "clear_frozen_frame": lambda c: _clear_frozen_frame(),
        "start_stream": _start_stream,
        "scrcpy_touch": _scrcpy_touch,
        "stop_stream": lambda c: _stop_stream(),
        "release_ocr": lambda c: _release_ocr(),
        "recycle_ocr_if_due": lambda c: {
            "ok": True, "recycled": _ocr_engine is not None and _ocr_engine.recycle_ocr_if_due()
        },
        "get_frame": _get_frame,
        "detect": _handle_detect,
        "find_element": lambda c: _with_frame(
            c,
            lambda img: _find_element(
                img,
                c["templateKey"],
                c.get("region", DEFAULT_REGION),
                c.get("threshold", 0.8),
                bool(c.get("requireApRecoveryEnabled", False)),
                c.get("templateReferenceWidth"),
            ),
            {"found": False},
        ),
        "find_element_by_name": lambda c: _with_frame(
            c, lambda img: _find_element_by_name(img, c["screen"], c["element"]), {"found": False}
        ),
        "find_rank_up_quest_rows": lambda c: _with_frame(
            c,
            _find_rank_up_quest_rows,
            {
                "rows": [],
                "diagnostics": {"rankUpAnchorCount": 0, "costAnchorCount": 0, "pairedRowCount": 0},
            },
        ),
        "find_interlude_rows": lambda c: _with_frame(
            c, lambda img: _find_interlude_rows(img, c["screen"]), {}
        ),
        "read_region_luma": lambda c: _with_frame(
            c,
            lambda img: _read_region_luma(img, c.get("region", DEFAULT_REGION)),
            {"ok": False, "meanLuma": 0.0, "meanSaturation": 0.0, "meanValue": 0.0},
        ),
        "find_ember_materials": lambda c: _with_frame(
            c, lambda img: find_ember_materials(img, c["area"])
        ),
        "read_ember_stock": lambda c: _with_frame(
            c, lambda img: read_ember_stock(img, _ocr_region)
        ),
        "read_quest_items": _read_quest_items,
        "read_storm_stock": lambda c: _with_frame(
            c,
            lambda img: __import__(
                "mash_cv.storm_stock", fromlist=["read_storm_stock"]
            ).read_storm_stock(img, c.get("repeat") is True, _ocr_region, _get_ocr().text_recognizer),
            lambda err: {"owned": None, "error": err or "frame unavailable"},
        ),
        "read_teapot": lambda c: _with_frame(c, read_teapot),
        "probe_order_change_selection": lambda c: _with_frame(
            c,
            lambda img: _probe_order_change_selection(
                img,
                float(c["slotX"]),
                float(c.get("slotY", ORDER_CHANGE_SELECTION_POINT_Y)),
                c.get("server"),
            ),
            {"ok": False, "selected": False, "brightCount": 0, "sampleLumas": []},
        ),
        "sample_skill_state": _sample_skill_state,
        "probe_battle_ready": _probe_battle_ready,
        "probe_skill_use_dialog": lambda c: _with_frame(
            c,
            lambda img: _probe_skill_use_dialog(
                img,
                c["templateKey"],
                c.get("dialogRegion", DEFAULT_REGION),
                float(c.get("dialogThreshold", 0.8)),
                c.get("confirmRegion", DEFAULT_REGION),
            ),
            {"found": False, "score": 0.0, "meanLuma": 0.0},
        ),
        "read_battle_scene": lambda c: _with_frame(
            c,
            lambda img: _read_battle_scene(
                img, c.get("region", DEFAULT_REGION), debug=bool(c.get("debug", False))
            ),
            {"scene": None, "total": None},
        ),
        "find_command_cards": _handle_find_command_cards,
        "find_noble_phantasms": lambda c: _with_frame(
            c,
            lambda img: _find_noble_phantasms(
                img,
                c.get("npRegions") or list(DEFAULT_NP_CARD_SLOTS),
                c.get("npGaugeRegions"),
                bool(c.get("includeDigitModelDebug", False)),
                bool(c.get("includeSequenceRecognition", False)),
            ),
            {"slots": []},
        ),
        "find_supports": _handle_find_supports,
        "read_cn_free_quest": lambda c: _with_frame(
            c,
            lambda img: __import__(
                "mash_cv.cn_free_quest", fromlist=["read_cn_free_quest"]
            ).read_cn_free_quest(
                img,
                c.get("titleRegion", {}),
                _ocr_region,
                getattr(_get_ocr(), "text_recognizer", None),
            ),
        ),
        "read_cn_story_list": _handle_cn_story_list,
        "find_cn_map_next_marker": lambda c: _with_frame(
            c,
            lambda img: __import__(
                "mash_cv.cn_story_quest", fromlist=["find_cn_map_next_marker"]
            ).find_cn_map_next_marker(img),
        ),
        "read_cn_terminal_hud": lambda c: _with_frame(
            c,
            lambda img: __import__(
                "mash_cv.cn_terminal_hud", fromlist=["read_cn_terminal_hud"]
            ).read_cn_terminal_hud(img, _ocr_region, _find_element_by_name),
        ),
        "find_cn_terminal_banner_badges": lambda c: _with_frame(
            c,
            lambda img: __import__(
                "mash_cv.cn_terminal_hud", fromlist=["find_cn_terminal_banner_badges"]
            ).find_cn_terminal_banner_badges(img),
            {"badges": []},
        ),
        "ocr_region": _handle_ocr_region,
        "read_bond_level_up": lambda c: _with_frame(
            c,
            lambda img: _read_bond_level_up(img, bool(c.get("debug", False))),
            {"ok": False, "reason": "frame_unavailable"},
        ),
        "read_level_digits": lambda c: _with_frame(
            c,
            lambda img: _read_level_digits(
                img,
                c.get("region", DEFAULT_REGION),
                bool(c.get("debug", False)),
                prefix=str(c.get("templatePrefix", LEVEL_DIGIT_TEMPLATE_PREFIX)),
                suffix=str(c.get("templateSuffix", LEVEL_DIGIT_TEMPLATE_SUFFIX)),
                bright_threshold=int(c.get("brightThreshold", LEVEL_DIGIT_BRIGHT_THRESHOLD)),
                min_score=float(c.get("minScore", LEVEL_DIGIT_MIN_SCORE)),
            ),
            {"found": False, "current": None, "max": None, "text": ""},
        ),
        "verify_team_slots": lambda c: _with_frame(
            c,
            lambda img: __import__(
                "mash_cv.team_verification", fromlist=["verify_team_slots"]
            ).verify_team_slots(img, c.get("targets", [])),
            {},
        ),
        "recognize_owned_grand_ce": _handle_recognize_owned_grand_ce,
        "verify_support_ce": _handle_verify_support_ce,
        "find_region": _handle_find_region_command,
        "read_craft_essence_main_target": lambda c: _with_frame(
            c, _read_craft_essence_main_target, {"found": False}
        ),
    }
    if not isinstance(action, str):
        return {"error": f"unknown command: {action}"}
    handler = handlers.get(action)
    if handler is None:
        return {"error": f"unknown command: {action}"}
    return handler(cmd)


def _main_repl() -> None:
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            cmd = json.loads(line)
        except json.JSONDecodeError as exc:
            # No id available when the line itself failed to parse.
            _respond({"error": f"invalid JSON: {exc}"})
            continue

        with _template_request(cmd):
            req_id = cmd.get("id")
            action = cmd.get("cmd")
            if action == "quit":
                if stream is not None:
                    try:
                        stream.stop()
                    except Exception:  # noqa: BLE001
                        pass
                break
            _reply(req_id, _dispatch_command(action, cmd))


def main() -> None:
    configure_stdio()
    if os.environ.get("MASH_CV_PROCESS_MODE") == "ocr-worker":
        from mash_cv.ocr_worker import main as ocr_worker_main

        ocr_worker_main()
        return

    try:
        _main_repl()
    finally:
        _release_ocr()
        if stream is not None:
            try:
                stream.stop()
            except Exception:  # noqa: BLE001 - process is already exiting
                pass
