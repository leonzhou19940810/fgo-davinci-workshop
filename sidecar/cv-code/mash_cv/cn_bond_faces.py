"""CN Dream Lantern selector. Catalog identity and eligibility are separate checks."""
from pathlib import Path

import cv2
import numpy as np

from . import runtime
from .host.io import read_image


# All coordinates below refer to the normalized 960 x 540 game viewport.
# The first and last small cards span x=55..143 and 655..743. Keep the
# complete portraits, but never include the scrollbar or the preview pane.
_LEFT, _TOP, _RIGHT, _BOTTOM = 49, 136, 749, 536
_SCALES = (range(117, 124), range(96, 104), range(80, 87))
_STEP = 4


# Clear parts of a card as (top, bottom, left, right). Both lists cover the class,
# level and frame. The Dream Lantern list also puts "可以开放" across the middle.
_BOND = ((.24, .43, .25, .96), (.64, .82, .12, .96))
# The enhancement list has no banner, but two rows of stars from .69 down. With the
# areas above, two thirds of 30 owned servants stayed below .90 there. With this one
# all scored .94 or more on large cards, and no other card reached .84 (2026-12-26).
_ENHANCEMENT = ((.23, .66, .13, .96),)


def _scores(image, template, clear):
    size = len(template)
    mask = np.zeros_like(template)
    for top, bottom, left, right in clear:
        mask[round(top*size):round(bottom*size), round(left*size):round(right*size)] = 255
    scores = cv2.matchTemplate(image, template, cv2.TM_CCOEFF_NORMED, mask=mask)
    scores[~np.isfinite(scores)] = -1
    return scores


def _peaks(small, raw, sizes, clear):
    # Search 1/16 of the pixels. Keep *all* plausible local maxima, not just
    # the best face: an adjacent copy may be slightly less sharp.
    n = round((sizes.start + sizes.stop - 1) / (2 * _STEP))
    coarse = _scores(small, cv2.resize(raw, (n, n), interpolation=cv2.INTER_AREA), clear)
    maxima = cv2.dilate(coarse, np.ones((n, n), np.uint8))
    ys, xs = np.where((coarse >= .62) & (coarse == maxima))
    for y, x in zip(ys, xs):
        yield (int(x) + n / 2) * _STEP, (int(y) + n / 2) * _STEP


def _refine(roi, raw, sizes, cx, cy, clear):
    best = None
    for size in sizes:
        x, y = round(cx - size / 2), round(cy - size / 2)
        left, top = max(0, x - 5), max(0, y - 5)
        patch = roi[top:y+size+6, left:x+size+6]
        if min(patch.shape) < size:
            continue
        template = cv2.resize(raw, (size, size), interpolation=cv2.INTER_LINEAR)
        _, score, _, (dx, dy) = cv2.minMaxLoc(_scores(patch, template, clear))
        if best is None or score > best[0]:
            best = score, left + dx + _LEFT, top + dy + _TOP, size
    return best


def _unavailable(frame, hit):
    # Correlation is invariant to dimming. Only discard a copy on positive
    # evidence. A missing gold banner alone is inconclusive (compression,
    # animation); retain uncertain copies for the backend ambiguity check.
    box = hit["region"]
    x, y, n = round(box["x"] * 960), round(box["y"] * 540), round(box["w"] * 960)
    card = frame[y:y+n, x:x+n]
    band = np.s_[round(.47*n):round(.61*n), round(.23*n):round(.77*n)]
    raw = read_image(hit["templatePath"], cv2.IMREAD_GRAYSCALE)
    if raw is None:
        return False
    portrait = cv2.resize(raw, (n, n), interpolation=cv2.INTER_LINEAR)[band]
    observed = cv2.cvtColor(card[band], cv2.COLOR_BGR2GRAY)
    uncovered = cv2.matchTemplate(observed, portrait, cv2.TM_CCOEFF_NORMED)[0, 0] >= .80
    b, g, r = cv2.split(card[band])
    if not uncovered and np.mean((r > 165) & (g > 110) & (b < 110) & (r > g)) > .06:
        return False
    # Read only the rare same-face candidate without the gold overlay.
    # Some sort orders show cost instead of bond, so require a complete pair.
    crop = cv2.resize(card, (320, 320), interpolation=cv2.INTER_CUBIC)
    rows = runtime._ocr_region(crop, dict(x=0, y=0, w=1, h=.78))["fragments"]
    text = "".join(row["text"].replace(" ", "") for row in rows)
    if "可以开放" in text:
        return False
    confident = [row["text"].replace(" ", "") for row in rows if row["ocrConfidence"] >= .92]
    if "已到达牵绊等级上限" in "".join(confident):
        return True
    for label in confident:
        level, sep, cap = label.removeprefix("牵绊等级").removeprefix("级").partition("/")
        if (uncovered and sep and level.isdecimal() and cap.isdecimal()
                and 0 <= int(level) < int(cap) <= 15):
            return True
    return False


def find_faces(image, command):
    frame = cv2.resize(image, (960, 540), interpolation=cv2.INTER_AREA)
    roi = cv2.cvtColor(frame[_TOP:_BOTTOM, _LEFT:_RIGHT], cv2.COLOR_BGR2GRAY)
    small = cv2.resize(roi, None, fx=1/_STEP, fy=1/_STEP, interpolation=cv2.INTER_AREA)
    threshold = float(command.get("faceThreshold", 0.90))
    bond = command.get("checkBondEligibility") is not False
    clear = _BOND if bond else _ENHANCEMENT
    matches = []
    best = None
    for path in dict.fromkeys(command.get("faceTemplatePaths", [])):
        raw = read_image(str(path), cv2.IMREAD_GRAYSCALE)
        if raw is None:
            continue
        for sizes in _SCALES:
            for cx, cy in _peaks(small, raw, sizes, clear):
                result = _refine(roi, raw, sizes, cx, cy, clear)
                if result is None:
                    continue
                score, x, y, size = result
                item = dict(template=Path(path).name, templatePath=str(path), row=0, col=0,
                            found=score >= threshold, score=float(score),
                            x=(x+size/2)/960, y=(y+size/2)/540,
                            region=dict(x=x/960, y=y/540, w=size/960, h=size/540))
                if best is None or score > best["score"]:
                    best = item
                if item["found"]:
                    matches.append(item)
    unique = []
    for item in sorted(matches, key=lambda m: -m["score"]):
        if not any(abs(item["x"]-p["x"]) < .05 and abs(item["y"]-p["y"]) < .09 for p in unique):
            unique.append(item)
    # Servant enhancement shares the three CN card sizes, but has no bond requirement.
    eligible = [m for m in unique if not _unavailable(frame, m)] if bond else unique
    if eligible:
        best = eligible[0]
    elif best:
        best["found"] = False
    return dict(found=bool(eligible), x=best["x"] if best else 0, y=best["y"] if best else 0,
                score=best["score"] if best else 0, best=best, matches=eligible,
                anchors=[], referenceAnchor=None, gridCells=[],
                diagnostics=dict(failReason=None if eligible else "not_openable" if unique else "face_below_threshold",
                                 layout="cn_bond", faceThreshold=threshold))
