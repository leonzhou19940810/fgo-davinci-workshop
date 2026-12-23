"""Resolve CN activity titles and confirmation costs from their own pixels."""
import re
import unicodedata
import cv2
import numpy as np


def _canonical(text):
    return "".join(c for c in unicodedata.normalize("NFKC", text) if c.isalnum())


def _cost_digits(image, label, anchors):
    """Find the complete white or limited-price gold number, never split it."""
    h, w = image.shape[:2]
    r = label["region"]
    cy = r["y"] + r["h"]/2
    half = min([r["h"]*.55] + [
        abs(cy-q["y"]-q["h"]/2)/2 for other in anchors if other is not label
        for q in [other["region"]]])
    x = round((r["x"]+r["w"]+.005)*w)
    y = round((cy-half)*h)
    roi = image[y:round((cy+half)*h), x:x+round(.145*w)]
    if not roi.size:
        return None
    b, g, red = cv2.split(roi)
    ink = ((roi.min(axis=2) > 165) | ((red > 200) & (g > 125) & (b < 100)))
    left, top, width, height = cv2.boundingRect(ink.astype(np.uint8))
    if (not .4*r["h"]*h < height < 1.1*r["h"]*h or width > 3*height
            or top == 0 or top+height == roi.shape[0] or not left or left+width == roi.shape[1]):
        return None
    return dict(x=(x+left)/w, y=(y+top)/h, w=width/w, h=height/h)


def _verify_cost_batch(image, rows, anchors, recognize):
    """Check all labels and values at two margins in one recognizer batch."""
    h, w = image.shape[:2]
    boxes, additions = [], []
    for name in ("AP消耗", "风暴罐消耗", "风暴罐持有"):
        matching = [r for r in anchors if _canonical(r["text"]) == name]
        if len(matching) != 1:
            return False
        label = matching[0]
        r = label["region"]
        cy = r["y"] + r["h"]/2
        right = r["x"] + r["w"]
        nearby = [p for p in rows if right < p["region"]["x"] < right+.15
                  and abs(p["region"]["y"]+p["region"]["h"]/2-cy)
                  <= max(r["h"]*.4, p["region"]["h"]/2)]
        if not nearby:
            q = _cost_digits(image, label, anchors)
            if not q:
                return False
            number = {"region": q, "text": ""}
            additions.append(number)
            nearby.append(number)
        if len(nearby) != 1:
            return False
        number = nearby[0]
        q = number["region"]
        if ((number not in additions and not re.fullmatch(r"0|[1-9][0-9]*", number["text"].strip()))
                or not 0 < q["h"] <= 1.6*r["h"]
                or abs(q["y"]+q["h"]/2-cy) > .4*r["h"]
                or q["x"]+q["w"] > right+.15):
            return False
        boxes.extend((label, number))
    crops = []
    for box in boxes:
        r = box["region"]
        y1, y2 = round(r["y"]*h), round((r["y"]+r["h"])*h)
        for margin in (.22, .28):
            pad = margin*r["h"]*h
            x1 = max(0, round(r["x"]*w-pad))
            x2 = min(w, round((r["x"]+r["w"])*w+pad))
            if x2 <= x1 or y2 <= y1:
                return False
            dy = round(pad) if box in additions else 0
            crops.append(image[max(0, y1-dy):y2+dy, x1:x2])
    readings, _ = recognize(crops)
    if len(readings) != len(crops):
        return False
    scores = []
    for i, box in enumerate(boxes):
        pair = readings[2*i:2*i+2]
        expected = box["text"].strip() if i % 2 else _canonical(box["text"])
        if box in additions:
            expected = pair[0][0].strip()
            if not re.fullmatch(r"0|[1-9][0-9]*", expected):
                return False
            box["text"] = expected
        for text, score in pair:
            actual = text.strip() if i % 2 else _canonical(text)
            if actual != expected or not score >= .88:
                return False
        scores.append(min(score for _, score in pair))
    for box, score in zip(boxes, scores):
        box["ocrConfidence"] = float(score)
    for label, number in zip(boxes[::2], boxes[1::2]):
        digits = _cost_digits(image, label, anchors)
        if digits and number["region"]["x"] <= digits["x"] <= number["region"]["x"] + number["region"]["w"]:
            number["region"] = digits
    rows.extend(additions)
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
        result["fullText"] = " ".join(row["text"] for row in rows)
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
        y1, y2 = max(0, round(top*h)), min(h, round(bottom*h))
        x1, x2 = round(left*w), round(right*w)
        px, py = round(.015*w), round(.025*h)
        isolated = cv2.copyMakeBorder(image[y1:y2, x1:x2], py, py, px, px, cv2.BORDER_CONSTANT)
        region = dict(x=0, y=0, w=1, h=1)
        readings = []
        for scale in (2, 3):
            parts = read_ocr(isolated, region, scale=scale*1920/w).get("fragments", [])
            # Local detection coordinates must go back to the source frame.
            ih, iw = isolated.shape[:2]
            for part in parts:
                q = part["region"]
                part["region"] = dict(x=(x1-px+q["x"]*iw)/w, y=(y1-py+q["y"]*ih)/h,
                                      w=q["w"]*iw/w, h=q["h"]*ih/h)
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
_SUFFIX_TOKEN_RE = re.compile(r"[地火水风]?[0-9A-Za-z|丨!]{1,6}|[地火水风]")
_ELEMENT_TIER_RE = re.compile(r"([地火水风])(I{1,3}|IV|VI{0,3})")
_GRAND_TITLE_ANY_RE = re.compile(
    r"^(冠位(钻研战|认定战)[〔\[【]([^〕\]】]+)[〕\]】]([地火水风]?))(.*)$"
)
_BRACKET_CLASS_RE = re.compile(r"[〔\[【]([^〕\]】]+)[〕\]】]([地火水风]?)")
_BRACKET_SEAM_NOISE = {"1", "]", "〕", "】", "|", "丨", "l"}
_KNOWN_GRAND_CLASSES = {
    "剑士", "弓兵", "枪兵", "骑兵", "魔术师", "暗匿者", "狂战士",
    "裁定者", "复仇者", "他人格", "月癌", "降临者", "伪装者", "兽",
    "EX1", "EX2", "EXTRA", "EXI", "EXII", "额外职阶I", "额外职阶II",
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
    sibling_suffix="",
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
    extra_class = expected_class.startswith("额外职阶")
    detached_tier = _ELEMENT_TIER_RE.fullmatch(sibling_suffix)
    elements = {expected_elem} if expected_elem else set()
    if detached_tier:
        elements.add(detached_tier.group(1))
    element_scores = []
    candidates = []
    saw_horizontal_mark = False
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
        horizontal_mark = False
        for text, box, conf in band_parts:
            full_m = _GRAND_TITLE_ANY_RE.fullmatch(text)
            if full_m is not None:
                kind, cls, elem, tail = (
                    full_m.group(2),
                    full_m.group(3),
                    full_m.group(4),
                    full_m.group(5),
                )
                if kind != expected_kind or cls != expected_class:
                    conflict = True
                    break
                if elem:
                    elements.add(elem)
                    element_scores.append(conf)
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
                if cls != expected_class:
                    conflict = True
                    break
                if elem:
                    elements.add(elem)
                    element_scores.append(conf)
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
                elements.add(text)
                element_scores.append(conf)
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
                element_tier = _ELEMENT_TIER_RE.fullmatch(text)
                if element_tier:
                    elements.add(element_tier.group(1))
                    element_scores.append(conf)
                    crop_matches.append((element_tier.group(2), conf))
                elif _ROMAN_TIER_RE.fullmatch(text):
                    crop_matches.append((text, conf))
                elif not zero_on_empty and text == "一" and not horizontal_mark and not sibling_suffix:
                    # A 720p bare title can produce this isolated mark. Only
                    # the pixel detector below can establish a single stroke.
                    horizontal_mark = True
                else:
                    conflict = True
                    break
        saw_horizontal_mark |= horizontal_mark
        # Two boxes in one crop can be a split II. Repeated observations
        # across different paddings, on the other hand, can corroborate I.
        if (conflict or len(crop_matches) > 1 or len(elements) > 1
                or (elements and not extra_class)
                or (saw_horizontal_mark and (crop_matches or candidates or elements))):
            row["ocrConfidence"] = 0
            return "conflict", None
        candidates.extend(crop_matches)
    if candidates and len({text for text, _ in candidates}) == 1:
        # The broad title may already include the element. Append it only
        # when the crop actually recovered a missing one, never from the target.
        prefix = next(iter(elements), "") if not expected_elem else ""
        roman = candidates[0][0]
        suffix = prefix + roman
        confidence = min([conf for _, conf in candidates] + element_scores)
        row["text"] = match.group(1) + suffix
        row["ocrConfidence"] = min(row.get("ocrConfidence", 0), confidence)
        return "verified", expected_elem + suffix
    if candidates:
        row["ocrConfidence"] = 0
        return "conflict", None
    if zero_on_empty:
        row["ocrConfidence"] = 0
    return "empty", None


def _reconcile_same_row_siblings(rows, row_index, verified_suffix, remove_indices):
    """Each suffix component may appear in at most one wide-pass box."""
    row = rows[row_index]
    siblings = _same_row_right_siblings(rows, row_index)
    if not siblings:
        return True
    elem_tier = _ELEMENT_TIER_RE.fullmatch(verified_suffix)
    remaining = set(elem_tier.groups()) if elem_tier else {verified_suffix}
    for idx in siblings:
        sib_text = unicodedata.normalize("NFKC", rows[idx]["text"]).replace(" ", "")
        # A combined 火Ⅶ box accounts for both components. A second I
        # could be part of II, even when a tight crop saw just one I.
        parts = set(elem_tier.groups()) if elem_tier and sib_text == verified_suffix else {sib_text}
        if not parts.issubset(remaining):
            row["ocrConfidence"] = 0
            for sibling in siblings:
                rows[sibling]["ocrConfidence"] = 0
            return False
        remaining.difference_update(parts)
    for idx in siblings:
        row["ocrConfidence"] = min(row.get("ocrConfidence", 0), rows[idx].get("ocrConfidence", 0))
        remove_indices.add(idx)
    return True


def _v_tier_from_strokes(image, row, recognize):
    """Recheck a bracketed V..VIII suffix against its original thin strokes."""
    h, w = image.shape[:2]
    r = row["region"]
    right, y, rh = round((r["x"]+r["w"])*w), round(r["y"]*h), round(r["h"]*h)
    x = max(0, right-2*rh)
    roi = image[y:y+rh, x:right+rh//2]
    if not roi.size:
        return None
    mask = ((roi.min(axis=2) > 165) &
            (roi.max(axis=2)-roi.min(axis=2) < 55)).astype(np.uint8)
    parts = sorted((tuple(map(int, s)) for s in cv2.connectedComponentsWithStats(mask)[2][1:]
                    if s[3] >= .32*rh))
    # The closing bracket separates the class from a V and up to three
    # equally tall vertical strokes. A broken glyph falls back to full OCR.
    if len(parts) < 2:
        return None
    i = len(parts)-1
    while i > 0 and parts[i][2] <= .18*parts[i][3]:
        i -= 1
    vx, vy, vw, vh, _ = parts[i]
    if (i == 0 or len(parts)-i > 4 or not .5*rh <= vh <= .95*rh
            or not .45*vh < vw < .9*vh or vx-parts[i-1][0]-parts[i-1][2] < .2*vh):
        return None
    v = mask[vy:vy+vh, vx:vx+vw]
    if (not v[:vh//4, :vw//3].any() or not v[:vh//4, -vw//3:].any()
            or v[-vh//4:, :vw//5].any() or v[-vh//4:, -max(1, vw//5):].any()):
        return None
    end = vx+vw
    for sx, sy, sw, sh, area in parts[i+1:]:
        if (abs(sh-vh) > .12*vh or abs(sy-vy) > .1*vh or area < .7*sh*sw
                or not 0 < sx-end < .25*vh):
            return None
        end = sx+sw
    if mask[:, end:].sum() > .15*vh:
        return None
    expected = "V" + "I"*(len(parts)-i-1)
    crops = []
    for margin in (.16, .22):
        pad = round(vh*margin)
        crop = image[max(0,y+vy-pad):y+vy+vh+pad, max(0,x+vx-pad):x+end+pad]
        crops.append(cv2.resize(crop, None, fx=3, fy=3, interpolation=cv2.INTER_CUBIC))
    readings, _ = recognize(crops)
    if len(readings) == 2 and all(_canonical(t) == expected and c >= .85 for t, c in readings):
        return expected, min(c for _, c in readings)
    return None


def _recheck_raid_cost(image, rows, target, recognize):
    """Re-read a weak whole-frame AP label, never infer an amount from the quest."""
    titles = [r for r in rows if _canonical(r["text"]) == target
              and .47 <= r["region"]["x"] < .96]
    if len(titles) != 1 or not titles[0]["ocrConfidence"] >= .85:
        return
    title = titles[0]["region"]
    costs = [r for r in rows if r["text"].strip().startswith("AP")
             and .47 <= r["region"]["x"] < .94
             and title["y"] < r["region"]["y"] < title["y"] + .18]
    if len(costs) != 1 or not .80 <= costs[0]["ocrConfidence"] < .88:
        return
    cost = costs[0]
    text = cost["text"].replace(" ", "")
    if not re.fullmatch(r"AP[1-9][0-9]*", text):
        return
    r = cost["region"]
    h, w = image.shape[:2]
    crops = []
    for margin in (.10, .20):
        pad = margin * r["h"] * h
        x1, x2 = round(r["x"] * w - 2 * pad), round((r["x"] + r["w"]) * w + 2 * pad)
        y1, y2 = round(r["y"] * h - pad), round((r["y"] + r["h"]) * h + pad)
        if not (0 <= x1 < x2 <= w and 0 <= y1 < y2 <= h):
            return
        crops.append(image[y1:y2, x1:x2])
    readings, _ = recognize(crops)
    if len(readings) == 2 and all(t.replace(" ", "") == text and s >= .88 for t, s in readings):
        cost["ocrConfidence"] = float(min(s for _, s in readings))


def complete_titles(image, result, read_ocr=None, target_title=None, recognize_batch=None):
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
        re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】][地火水风]?)(I{1,3}|IV|V)", target_norm)
        if target_norm
        else None
    )
    target_roman = target_mid or target_high
    target_canonical = _canonical(target_norm) if target_norm else None
    verified_target = False
    rows = result.get("fragments", [])
    if recognize_batch is not None and target_canonical and re.search(r"追忆战[αβγδεζ]$", target_canonical):
        _recheck_raid_cost(image, rows, target_canonical, recognize_batch)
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
            strokes = None
            if (recognize_batch is not None and high_tier.group(2) in _KNOWN_GRAND_CLASSES
                    and not high_tier.group(2).startswith("额外职阶")
                    and high_tier.group(1)[-1] not in "地火水风"
                    and not _same_row_right_siblings(rows, row_index)):
                strokes = _v_tier_from_strokes(image, row, recognize_batch)
            if strokes:
                suffix, score = strokes
                row["ocrConfidence"] = min(row["ocrConfidence"], score)
                row["text"] = f"冠位钻研战〔{high_tier.group(2)}〕{suffix}"
                status = "verified"
            else:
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
        siblings = _same_row_right_siblings(rows, row_index)
        tokens = [unicodedata.normalize("NFKC", rows[i]["text"]).replace(" ", "")
                  for i in sorted(siblings, key=lambda i: rows[i]["region"]["x"])]
        detached = tokens[0] if len(tokens) == 1 else ""
        if len(tokens) == 2 and tokens[0] in ("地", "火", "水", "风") and _ROMAN_TIER_RE.fullmatch(tokens[1]):
            detached = "".join(tokens)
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
        # When seeking I..VIII or checking an untargeted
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
                sibling_suffix=detached,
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
        if siblings:
            if targeted_bare or untargeted_bare:
                needs_element = (bare_tier.group(2).startswith("额外职阶")
                                 and bare_tier.group(1)[-1] not in "地火水风")
                valid = _ELEMENT_TIER_RE if needs_element else _ROMAN_TIER_RE
                if valid.fullmatch(detached):
                    row["text"] = bare_tier.group(1) + detached
                    _reconcile_same_row_siblings(rows, row_index, detached, remove_indices)
                else:
                    row["ocrConfidence"] = 0
                    for idx in siblings:
                        rows[idx]["ocrConfidence"] = 0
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
