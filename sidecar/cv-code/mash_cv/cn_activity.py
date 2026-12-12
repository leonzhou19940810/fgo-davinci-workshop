"""Resolve CN activity titles and confirmation costs from their own pixels."""
import re
import unicodedata
import cv2
import numpy as np


def _canonical(text):
    return "".join(c for c in unicodedata.normalize("NFKC", text) if c.isalnum())


def complete_cost_rows(image, result, read_ocr):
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


def _verify_high_tier(image, row, match, read_ocr, suffix_pattern=r"VI{0,3}", extend_right=0.0):
    # The wide list recognizer can lose a thin I (VII -> VI) or drop a short
    # Roman suffix completely (V -> blank). A tighter title crop separates its
    # suffix into an independent, high-confidence OCR box.
    # Do not retain an unverified broad suffix: it could select the wrong difficulty.
    h, w = image.shape[:2]
    r = row["region"]
    candidates = []
    # Two small padding variants tolerate detection-box rounding at 720/1080/
    # 1440p. Any conflicting confident suffix rejects the row instead of guessing.
    for padding in (.3, .25):
        pad = r["h"] * padding
        extra_w = extend_right
        region = {"x": max(0, r["x"] - pad*h/w), "y": max(0, r["y"] - pad),
                  "w": min(1.0 - max(0, r["x"] - pad*h/w), r["w"] + 2*pad*h/w + extra_w),
                  "h": r["h"] + 2*pad}
        focused = read_ocr(image, region, scale=4*1920/w)
        matches = []
        for part in focused.get("fragments", []):
            text = unicodedata.normalize("NFKC", part["text"]).replace(" ", "")
            box = part["region"]
            if (re.fullmatch(suffix_pattern, text) and part.get("ocrConfidence", 0) >= .85
                    and box["x"] >= r["x"] + .75*r["w"]
                    and box["x"] + box["w"] <= r["x"] + r["w"] + 2*pad*h/w + extra_w
                    and r["y"] - pad <= box["y"] + box["h"]/2 <= r["y"] + r["h"] + pad):
                matches.append((text, part["ocrConfidence"]))
        if len(matches) > 1:
            row["ocrConfidence"] = 0
            return
        candidates.extend(matches)
    if candidates and len({text for text, _ in candidates}) == 1:
        suffix = candidates[0][0]
        confidence = min(conf for _, conf in candidates)
        row["text"] = match.group(1) + suffix
        row["ocrConfidence"] = min(row.get("ocrConfidence", 0), confidence)
    else:
        row["ocrConfidence"] = 0


def complete_titles(image, result, read_ocr=None, target_title=None):
    h, w = image.shape[:2]
    target_norm = (
        unicodedata.normalize("NFKC", target_title).replace(" ", "")
        if target_title
        else None
    )
    target_high = (
        re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】])(VI{0,3})", target_norm)
        if target_norm
        else None
    )
    target_mid = (
        re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】])(II|III|IV|V)", target_norm)
        if target_norm
        else None
    )
    target_canonical = _canonical(target_norm) if target_norm else None
    verified_target = False
    for row in result.get("fragments", []):
        normalized = unicodedata.normalize("NFKC", row["text"]).replace(" ", "")
        high_tier = re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】])VI{0,3}", normalized)
        if high_tier and read_ocr is not None:
            if target_norm is not None and (
                target_high is None
                or high_tier.group(2) != target_high.group(2)
                or (verified_target and _canonical(normalized) != target_canonical)
            ):
                continue
            _verify_high_tier(image, row, high_tier, read_ocr)
            if (
                target_canonical is not None
                and row.get("ocrConfidence", 0) >= .85
                and _canonical(row["text"]) == target_canonical
            ):
                verified_target = True
            continue
        bare_tier = re.fullmatch(r"(冠位钻研战[〔\[【]([^〕\]】]+)[〕\]】])", normalized)
        if not bare_tier:
            continue
        # When specifically seeking II/III/IV/V and broad OCR dropped the short
        # Roman suffix after the closing bracket, recheck the right edge at 4x.
        if (
            read_ocr is not None
            and target_mid is not None
            and bare_tier.group(2) == target_mid.group(2)
            and not verified_target
        ):
            _verify_high_tier(
                image,
                row,
                bare_tier,
                read_ocr,
                suffix_pattern=r"I{1,3}|IV|VI{0,3}",
                extend_right=0.06,
            )
            if (
                target_canonical is not None
                and row.get("ocrConfidence", 0) >= .85
                and _canonical(row["text"]) == target_canonical
            ):
                verified_target = True
            continue
        r = row["region"]
        right, y = round((r["x"] + r["w"]) * w), round(r["y"] * h)
        rh = round(r["h"] * h)
        # DB detection sometimes includes the I even when recognition omits it.
        # Inspect both inside the final glyphs and just beyond the detection box.
        x = max(0, right - round(1.8 * rh))
        roi = image[y:y+rh, x:right+round(.06*w)]
        if roi.size == 0:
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
            continue
        px, _, pw, _, _ = strokes[0]
        # I is the last glyph. II/III yield multiple strokes; IV/IX have ink
        # after it. Brackets and diagonal glyphs fail the slender-solid test.
        if (right-rh <= x+px <= right+rh and
                not any(s[0] > px+pw and s[3] > .4*rh for s in parts)):
            row["text"] += " Ⅰ"
    result["fullText"] = " ".join(row["text"] for row in result.get("fragments", []))
    return result
