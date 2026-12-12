"""Support name normalization and variant matching.
"""

from typing import Optional
import difflib
import unicodedata
from mash_cv.support_layout import (
    SUPPORT_NP_BELOW_NAME_MIN_DY,
)


def _normalize_jp_text(s: str) -> str:
    """Aggressively normalize an OCR fragment for fuzzy comparison.

    NFKC folds full-width / half-width forms (the JP rec model emits both
    "Lv" and "Ｌv" interchangeably), then we drop whitespace and a few
    cosmetic separators that shift between captures.
    """
    s = unicodedata.normalize("NFKC", s)
    drop = " \t\u3000・·.,。、;:!?-_／/|·()（）[]【】「」『』〔〕"
    return "".join(ch for ch in s if ch not in drop).lower()


def _fuzzy_score(haystack: str, needle: str) -> float:
    """Return the best substring-similarity score of ``needle`` against
    ``haystack``. We use the maximum of the full-string ratio and the
    sliding-window ratio so a longer OCR fragment that contains the needle
    plus extra noise (e.g. a trailing ``Lv.2``) still scores high.
    """
    h = _normalize_jp_text(haystack)
    n = _normalize_jp_text(needle)
    if not h or not n:
        return 0.0
    full = difflib.SequenceMatcher(None, h, n).ratio()
    if len(h) <= len(n):
        return full
    best = full
    step = max(1, (len(h) - len(n)) // 8)
    for start in range(0, len(h) - len(n) + 1, step):
        window = h[start : start + len(n)]
        score = difflib.SequenceMatcher(None, window, n).ratio()
        if score > best:
            best = score
    return best


def _expected_names_or_single(expected_name: str, expected_names: Optional[list[str]]) -> list[str]:
    names: list[str] = []
    fallback = str(expected_name).strip()
    if fallback:
        names.append(fallback)
    for name in expected_names or []:
        text = str(name).strip()
        if text and text not in names:
            names.append(text)
    return names


def _best_fuzzy_name(text: str, expected_names: list[str]) -> tuple[float, str]:
    best_score = 0.0
    best_name = ""
    candidate = _normalize_support_name_text(text)
    for name in expected_names:
        score = _fuzzy_score(candidate, name)
        if score > best_score:
            best_score = float(score)
            best_name = name
    return best_score, best_name


def _normalize_support_name_text(text: str) -> str:
    """Remove stable UI labels before matching a servant display name."""
    normalized = _normalize_jp_text(text)
    for prefix in ("从者", "サーヴァント"):
        if normalized.startswith(prefix):
            return normalized[len(prefix) :]
    return normalized


def _name_matches_excluded_variant(
    text: str,
    matched_name: str,
    positive_score: float,
    excluded_names: list[str],
) -> tuple[bool, float, str]:
    """Reject text that identifies a sibling variant more strongly.

    Some servants share one collection id while their variants have
    different display names and skills. The ordinary sliding-window score
    intentionally accepts extra OCR text, but that also lets a short name
    such as ``Ｕ－オルガマリー`` match inside the longer sibling name
    ``オルガマリー・アニムスフィア``. Negative candidates preserve the
    tolerant OCR behavior while requiring evidence unique to the selected
    variant whenever the OCR fragment is common to both names.
    """
    if not excluded_names:
        return False, 0.0, ""

    excluded_score, excluded_name = _best_fuzzy_name(text, excluded_names)
    if excluded_score > positive_score + 1e-6:
        return True, excluded_score, excluded_name

    normalized_text = _normalize_support_name_text(text)
    normalized_match = _normalize_support_name_text(matched_name)
    if normalized_text and normalized_text in normalized_match:
        for name in excluded_names:
            normalized_excluded = _normalize_support_name_text(name)
            if (
                normalized_excluded != normalized_match
                and normalized_text in normalized_excluded
            ):
                return True, excluded_score, name

    return False, excluded_score, excluded_name


def _support_np_can_pair_with_name(name_cand: dict, np_cand: dict) -> bool:
    """Return whether an NP OCR fragment can belong to a name fragment's row."""
    nr = name_cand["region"]
    npr = np_cand["region"]
    same_box = (
        abs(nr["x"] - npr["x"]) < 1e-6
        and abs(nr["y"] - npr["y"]) < 1e-6
        and abs(nr["w"] - npr["w"]) < 1e-6
        and abs(nr["h"] - npr["h"]) < 1e-6
    )
    if same_box:
        return False
    return np_cand["yc"] > name_cand["yc"] + SUPPORT_NP_BELOW_NAME_MIN_DY
