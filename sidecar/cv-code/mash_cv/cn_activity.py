"""Resolve CN activity titles and confirmation costs from their own pixels."""
import re
import unicodedata
import cv2
import numpy as np


def _canonical(text):
    return "".join(c for c in unicodedata.normalize("NFKC", text) if c.isalnum())


def _verify_cost_batch(image, rows, anchors, recognize):
    """Check all three unambiguous live quantities in one recognizer batch.

    Detecting six padded lines separately is expensive. When detection already
    separated every number, recognize each label/value twice, using different
    horizontal margins and the original pixels. Never split a merged number.
    """
    h, w = image.shape[:2]
    boxes = []
    for name in ("AP消耗", "风暴罐消耗", "风暴罐持有"):
        matching = [r for r in anchors if _canonical(r["text"]) == name]
        if len(matching) != 1:
            return False
        label = matching[0]
        r = label["region"]
        cy = r["y"] + r["h"]/2
        right = r["x"] + r["w"]
        # Include weak and non-numeric neighbours in the ambiguity check.
        # A split digit, tall merged 09, or touching row needs isolated OCR.
        nearby = [p for p in rows if right < p["region"]["x"] < right+.15
                  and abs(p["region"]["y"]+p["region"]["h"]/2-cy)
                  <= max(r["h"]*.4, p["region"]["h"]/2)]
        if len(nearby) != 1:
            return False
        number = nearby[0]
        q = number["region"]
        if (not re.fullmatch(r"0|[1-9][0-9]*", number["text"].strip())
                or number.get("ocrConfidence", 0) < .88
                or not 0 < q["h"] <= 1.6*r["h"]
                or abs(q["y"]+q["h"]/2-cy) > .4*r["h"]
                or q["x"]+q["w"] > right+.15):
            return False
        boxes.extend((label, number))
    crops = []
    for box in boxes:
        r = box["region"]
        y1, y2 = round(r["y"]*h), round((r["y"]+r["h"])*h)
        for margin in (.06, .18):
            pad = margin*r["h"]*h
            x1 = max(0, round(r["x"]*w-pad))
            x2 = min(w, round((r["x"]+r["w"])*w+pad))
            if x2 <= x1 or y2 <= y1:
                return False
            crops.append(image[y1:y2, x1:x2])
    readings, _ = recognize(crops)
    if len(readings) != len(crops):
        return False
    scores = []
    for i, box in enumerate(boxes):
        pair = readings[2*i:2*i+2]
        expected = box["text"].strip() if i % 2 else _canonical(box["text"])
        for text, score in pair:
            actual = text.strip() if i % 2 else _canonical(text)
            if actual != expected or not score >= .88:
                return False
        scores.append(min(score for _, score in pair))
    for box, score in zip(boxes, scores):
        box["ocrConfidence"] = float(score)
    return True


def complete_cost_rows(image, result, read_ocr, recognize_batch=None):
    """Re-read separate cost lines: wide OCR can merge vertical 0 + 9 as 09.

    Only operates on a recognized confirmation dialog. Isolate each line before
    adding detection padding, so its numeric crop cannot include the next row.
    Two independent reads must agree; missing/ambiguous pixels stay unknown.
    """
    rows = result.get("fragments", [])
    if not any(_canonical(r["text"]) == "任务开始" and r.get("ocrConfidence", 0) >= .85
               and .5 <= r["region"]["x"] < .8
               and .65 <= r["region"]["y"] < .85 for r in rows):
        return result
    names = {"AP消耗", "AP当前", "风暴罐消耗", "风暴罐持有"}
    anchors = [r for r in rows if _canonical(r["text"]) in names
               and r.get("ocrConfidence", 0) >= .8
               and .25 < r["region"]["x"] < .65
               and .25 < r["region"]["y"] < .65]
    if recognize_batch is not None and _verify_cost_batch(image, rows, anchors, recognize_batch):
        return result
    h, w = image.shape[:2]
    additions, remove = [], set()
    for row in anchors:
        label = _canonical(row["text"])
        if label == "AP当前" or sum(_canonical(r["text"]) == label for r in anchors) != 1:
            continue
        r = row["region"]
        cy = r["y"] + r["h"]/2
        top, bottom = r["y"] - .008, r["y"] + r["h"] + .008
        for other in anchors:
            q = other["region"]
            oy = q["y"] + q["h"]/2
            if oy < cy:
                top = max(top, (cy + oy)/2)
            elif oy > cy:
                bottom = min(bottom, (cy + oy)/2)
        left, right = max(0, r["x"]-.015), min(1, r["x"]+r["w"]+.15)
        isolated = np.zeros_like(image)
        y1, y2 = max(0, round(top*h)), min(h, round(bottom*h))
        x1, x2 = round(left*w), round(right*w)
        isolated[y1:y2, x1:x2] = image[y1:y2, x1:x2]
        region = {"x": max(0, left-.015), "y": max(0, top-.025),
                  "w": min(1, right+.015)-max(0, left-.015), "h": bottom-top+.05}
        readings = []
        for scale in (2, 3):
            parts = read_ocr(isolated, region, scale=scale*1920/w).get("fragments", [])
            labels = sorted([p for p in parts if
                             p["region"]["x"] + p["region"]["w"]/2 < r["x"]+r["w"]+.01],
                            key=lambda p: p["region"]["x"])
            values = [p for p in parts if re.fullmatch(r"[0-9]+", p["text"].strip())
                      and p.get("ocrConfidence", 0) >= .88
                      and p["region"]["x"] > r["x"]+r["w"]
                      and 0 < p["region"]["h"] <= 1.6*r["h"]
                      and abs(p["region"]["y"]+p["region"]["h"]/2-cy) <= .4*r["h"]]
            if (_canonical("".join(p["text"] for p in labels)) == label
                    and all(p.get("ocrConfidence", 0) >= .88 for p in labels)
                    and len(values) == 1):
                readings.append((values[0], min(p["ocrConfidence"] for p in labels)))
        # Remove broad numeric candidates, including one tall box spanning both
        # quantity rows. Never leave the old 09 around if the local read fails.
        for index, old in enumerate(rows):
            q = old["region"]
            if (q["x"] > r["x"]+r["w"] and q["x"] < right
                    and q["y"] < bottom and q["y"]+q["h"] > top):
                remove.add(index)
        row["ocrConfidence"] = 0
        if len(readings) == 2 and readings[0][0]["text"].strip() == readings[1][0]["text"].strip():
            value = dict(readings[0][0])
            value["ocrConfidence"] = min(p[0]["ocrConfidence"] for p in readings)
            row["ocrConfidence"] = min(p[1] for p in readings)
            additions.append(value)
    result["fragments"] = [r for i, r in enumerate(rows) if i not in remove] + additions
    result["fullText"] = " ".join(r["text"] for r in result["fragments"])
    return result


_ROMAN_TIER_RE = re.compile(r"I{1,3}|IV|VI{0,3}")
_SUFFIX_TOKEN_RE = re.compile(r"[0-9A-Za-z|丨!]{1,6}")
_GRAND_TITLE_ANY_RE = re.compile(
    r"^(冠位(钻研战|认定战)[〔\[【]([^〕\]】]+)[〕\]】]([地火水风]?))(.*)$"
)
_BRACKET_CLASS_RE = re.compile(r"[〔\[【]([^〕\]】]+)[〕\]】]([地火水风]?)")
_BRACKET_SEAM_NOISE = {"1", "]", "〕", "】", "|", "丨", "l"}
_KNOWN_GRAND_CLASSES = {
    "剑士", "弓兵", "枪兵", "骑兵", "魔术师", "暗匿者", "狂战士",
    "裁定者", "复仇者", "他人格", "月癌", "降临者", "伪装者", "兽",
    "EX1", "EX2", "EXTRA", "EXI", "EXII",
}


def _same_row_right_siblings(rows, row_index):
    row = rows[row_index]
    r = row["region"]
    cy = r["y"] + r["h"] / 2
    siblings = []
    for index, other in enumerate(rows):
        if index == row_index or other.get("ocrConfidence", 0) < .85:
            continue
        q = other["region"]
        ocy = q["y"] + q["h"] / 2
        if abs(ocy - cy) > max(r["h"], q["h"], .02) * .9:
            continue
        if not (q["x"] >= r["x"] + .70 * r["w"] and q["x"] <= r["x"] + r["w"] + .08):
            continue
        sib_text = unicodedata.normalize("NFKC", other["text"]).replace(" ", "")
        if _ROMAN_TIER_RE.fullmatch(sib_text) or _SUFFIX_TOKEN_RE.fullmatch(sib_text):
            siblings.append(index)
    return siblings


def _verify_high_tier(
    image,
    row,
    match,
    read_ocr,
    extend_right=0.0,
    zero_on_empty=True,
):
    # The wide list recognizer can lose a thin I (VII -> VI) or drop a short
    # Roman suffix completely (V/VI -> blank). A tighter title crop separates its
    # suffix into an independent, high-confidence OCR box (or reads the full
    # bracketed title + suffix cleanly at 4x).
    # Always inspect ALL Roman tiers I..VIII plus quest-kind / wrong-class /
    # merged-bracket tails / malformed tokens so conflicting local evidence is
    # never ignored.
    # Returns ("verified", suffix), ("conflict", None), or ("empty", None).
    h, w = image.shape[:2]
    r = row["region"]
    expected_kind = "钻研战" if "钻研战" in match.group(1) else "认定战"
    expected_class = match.group(2)
    expected_elem = match.group(1)[-1] if match.group(1)[-1] in "地火水风" else ""
    candidates = []
    conflict = False
    # Two small padding variants tolerate detection-box rounding at 720/1080/
    # 1440p. Any conflicting confident suffix, wrong kind/class/element, or
    # malformed tail token rejects the row instead of guessing.
    for padding in (.3, .25):
        pad = r["h"] * padding
        extra_w = extend_right
        x0 = max(0, r["x"] - pad * h / w)
        region = {
            "x": x0,
            "y": max(0, r["y"] - pad),
            "w": min(1.0 - x0, r["w"] + 2 * pad * h / w + extra_w),
            "h": r["h"] + 2 * pad,
        }
        right_limit = r["x"] + r["w"] + 2 * pad * h / w + extra_w + .01
        focused = read_ocr(image, region, scale=4 * 1920 / w)
        band_parts = []
        weak_band_parts = []
        class_right = None
        for part in focused.get("fragments", []):
            text = unicodedata.normalize("NFKC", part["text"]).replace(" ", "")
            if not text:
                continue
            box = part["region"]
            cy = box["y"] + box["h"] / 2
            if not (r["y"] - pad <= cy <= r["y"] + r["h"] + pad):
                continue
            conf = part.get("ocrConfidence", 0)
            if conf >= .50:
                weak_band_parts.append((text, box, conf))
            if conf < .85:
                continue
            band_parts.append((text, box, conf))
            if text == expected_class:
                right_edge = box["x"] + box["w"]
                class_right = right_edge if class_right is None else max(class_right, right_edge)

        crop_matches = []
        for text, box, conf in band_parts:
            full_m = _GRAND_TITLE_ANY_RE.fullmatch(text)
            if full_m is not None:
                kind, cls, elem, tail = (
                    full_m.group(2),
                    full_m.group(3),
                    full_m.group(4),
                    full_m.group(5),
                )
                if kind != expected_kind or cls != expected_class or elem != expected_elem:
                    conflict = True
                    break
                if tail:
                    if _ROMAN_TIER_RE.fullmatch(tail):
                        crop_matches.append((tail, conf))
                    else:
                        conflict = True
                        break
                continue
            # Catch split quest-kind tokens (`认定战`, `认定`, `钻研战`, `钻研`) anywhere on
            # the same row before accepting any suffix.
            if ("认定" in text and expected_kind != "认定战") or (
                "钻研" in text and expected_kind != "钻研战"
            ):
                conflict = True
                break
            bracket_m = _BRACKET_CLASS_RE.search(text)
            if bracket_m is not None:
                cls, elem = bracket_m.group(1), bracket_m.group(2)
                if cls != expected_class or (elem and elem != expected_elem):
                    conflict = True
                    break
                tail = text[bracket_m.end():]
                if tail:
                    if _ROMAN_TIER_RE.fullmatch(tail):
                        crop_matches.append((tail, conf))
                    else:
                        conflict = True
                        break
                continue
            if text in ("冠位", "冠位钻研战", "冠位认定战", "钻研战", "认定战"):
                continue
            if text in _KNOWN_GRAND_CLASSES:
                if text != expected_class:
                    conflict = True
                    break
                continue
            if text in ("地", "火", "水", "风"):
                if text != expected_elem:
                    conflict = True
                    break
                continue
            if text in ("〕", "]", "】", "〔", "[", "【"):
                continue
            # On 1080p/1296p crops, the closing bracket `〕` overlapping the right
            # edge of the split class box (`魔术师`) can be read as a 1-char vertical
            # glyph (`1` / `|`). Ignore it ONLY when it sits directly on that
            # closing-bracket seam (`box.x <= class_right + 0.005`) and a Roman
            # suffix glyph (even slightly below 0.85 on this padding pass) appears
            # strictly further right in the same crop.
            if (
                class_right is not None
                and text in _BRACKET_SEAM_NOISE
                and box["x"] <= class_right + .005
                and box["w"] <= .025
                and any(
                    _ROMAN_TIER_RE.fullmatch(other_text) and other_box["x"] > box["x"] + box["w"]
                    for other_text, other_box, _ in weak_band_parts
                )
            ):
                continue
            if box["x"] >= r["x"] + .75 * r["w"] and box["x"] + box["w"] <= right_limit:
                if _ROMAN_TIER_RE.fullmatch(text):
                    crop_matches.append((text, conf))
                else:
                    conflict = True
                    break
        if conflict or len(crop_matches) > 1:
            row["ocrConfidence"] = 0
            return "conflict", None
        candidates.extend(crop_matches)
    if candidates and len({text for text, _ in candidates}) == 1:
        suffix = candidates[0][0]
        confidence = min(conf for _, conf in candidates)
        row["text"] = match.group(1) + suffix
        row["ocrConfidence"] = min(row.get("ocrConfidence", 0), confidence)
        return "verified", suffix
    if candidates:
        row["ocrConfidence"] = 0
        return "conflict", None
    if zero_on_empty:
        row["ocrConfidence"] = 0
    return "empty", None


def _reconcile_same_row_siblings(rows, row_index, verified_suffix, remove_indices):
    """Deduplicate identical same-row detached Roman suffixes; reject conflicts."""
    row = rows[row_index]
    siblings = _same_row_right_siblings(rows, row_index)
    if not siblings:
        return True
    matching = []
    for idx in siblings:
        sib_text = unicodedata.normalize("NFKC", rows[idx]["text"]).replace(" ", "")
        if verified_suffix is not None and sib_text == verified_suffix:
            matching.append(idx)
        else:
            row["ocrConfidence"] = 0
            rows[idx]["ocrConfidence"] = 0
            return False
    for idx in matching:
        row["ocrConfidence"] = min(row.get("ocrConfidence", 0), rows[idx].get("ocrConfidence", 0))
        remove_indices.add(idx)
    return True


def complete_titles(image, result, read_ocr=None, target_title=None):
    h, w = image.shape[:2]
    target_norm = (
        unicodedata.normalize("NFKC", target_title).replace(" ", "")
        if target_title
        else None
    )
    target_high = (
        re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】][地火水风]?)(VI{0,3})", target_norm)
        if target_norm
        else None
    )
    target_mid = (
        re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】][地火水风]?)(II|III|IV|V)", target_norm)
        if target_norm
        else None
    )
    target_roman = target_mid or target_high
    target_canonical = _canonical(target_norm) if target_norm else None
    verified_target = False
    rows = result.get("fragments", [])
    remove_indices = set()
    for row_index, row in enumerate(rows):
        if row_index in remove_indices:
            continue
        normalized = unicodedata.normalize("NFKC", row["text"]).replace(" ", "")
        high_tier = re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】][地火水风]?)VI{0,3}", normalized)
        if high_tier and read_ocr is not None:
            if target_norm is not None and (
                target_high is None
                or high_tier.group(2) != target_high.group(2)
                or (verified_target and _canonical(normalized) != target_canonical)
            ):
                continue
            status, suffix = _verify_high_tier(image, row, high_tier, read_ocr)
            if status == "verified":
                if not _reconcile_same_row_siblings(rows, row_index, suffix, remove_indices):
                    continue
                if (
                    target_canonical is not None
                    and row.get("ocrConfidence", 0) >= .85
                    and _canonical(row["text"]) == target_canonical
                ):
                    verified_target = True
            elif status == "conflict":
                for idx in _same_row_right_siblings(rows, row_index):
                    rows[idx]["ocrConfidence"] = 0
            continue
        bare_tier = re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】][地火水风]?)", normalized)
        if not bare_tier:
            continue
        r = row["region"]
        targeted_bare = (
            read_ocr is not None
            and target_roman is not None
            and bare_tier.group(2) == target_roman.group(2)
            and not verified_target
        )
        untargeted_bare = (
            read_ocr is not None
            and target_norm is None
            and (0.20 <= r["x"] <= 0.65 and 0.10 <= r["y"] <= 0.23
                 or 0.47 <= r["x"] <= 0.94 and 0.12 <= r["y"] <= 0.89)
        )
        # When seeking II..VIII (including VI/VII/VIII!) or checking an untargeted
        # confirmation-dialog header, recheck the right edge at 4x. Keep
        # zero_on_empty=False so a genuine Roman I (which OCR drops at 4x too) can
        # still fall through to the single-stroke pixel detector when no conflict exists.
        if targeted_bare or untargeted_bare:
            status, suffix = _verify_high_tier(
                image,
                row,
                bare_tier,
                read_ocr,
                extend_right=0.08,
                zero_on_empty=False,
            )
            if status == "verified":
                if not _reconcile_same_row_siblings(rows, row_index, suffix, remove_indices):
                    continue
                if (
                    target_canonical is not None
                    and row.get("ocrConfidence", 0) >= .85
                    and _canonical(row["text"]) == target_canonical
                ):
                    verified_target = True
                continue
            if status == "conflict":
                for idx in _same_row_right_siblings(rows, row_index):
                    rows[idx]["ocrConfidence"] = 0
                continue
        # Do not guess a single-stroke `Ⅰ` if a same-row right sibling already
        # carries another high-confidence token.
        siblings = _same_row_right_siblings(rows, row_index)
        if siblings:
            if targeted_bare:
                sib_texts = [
                    unicodedata.normalize("NFKC", rows[idx]["text"]).replace(" ", "")
                    for idx in siblings
                ]
                if not (len(sib_texts) == 1 and _ROMAN_TIER_RE.fullmatch(sib_texts[0])):
                    row["ocrConfidence"] = 0
            continue
        right, y = round((r["x"] + r["w"]) * w), round(r["y"] * h)
        rh = round(r["h"] * h)
        # DB detection sometimes includes the I even when recognition omits it.
        # Inspect both inside the final glyphs and just beyond the detection box.
        x = max(0, right - round(1.8 * rh))
        roi = image[y:y+rh, x:right+round(.06*w)]
        if roi.size == 0:
            if targeted_bare:
                row["ocrConfidence"] = 0
            continue
        # Downsampling a one-pixel white glyph lowers its peak luminance.
        mask = ((roi.min(axis=2) > 165) &
                (roi.max(axis=2) - roi.min(axis=2) < 55)).astype(np.uint8)
        _, _, stats, _ = cv2.connectedComponentsWithStats(mask)
        parts = [s for s in stats[1:] if s[4] >= max(3, rh*.2)]
        strokes = [s for s in parts if
                   .45*rh < s[3] < 1.05*rh and
                   s[2] <= max(2, .12*s[3]) and s[4] >= .75*s[2]*s[3]]
        if len(strokes) != 1:
            if targeted_bare:
                row["ocrConfidence"] = 0
            continue
        px, _, pw, _, _ = strokes[0]
        # I is the last glyph. II/III yield multiple strokes; IV/IX have ink
        # after it. Brackets and diagonal glyphs fail the slender-solid test.
        if (right-rh <= x+px <= right+rh and
                not any(s[0] > px+pw and s[3] > .4*rh for s in parts)):
            row["text"] += " Ⅰ"
        elif targeted_bare:
            row["ocrConfidence"] = 0
    if remove_indices:
        result["fragments"] = [r for i, r in enumerate(rows) if i not in remove_indices]
    result["fullText"] = " ".join(row["text"] for row in result.get("fragments", []))
    return result
