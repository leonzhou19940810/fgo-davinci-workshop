"""CN Dream Lantern list: match catalog portraits beneath the eligibility overlay."""
from pathlib import Path

import cv2
import numpy as np

from .host.io import read_image


def find_faces(image, command):
    # CN's large-card list is five columns, measured from the captured menu.
    # Normalize first so both matching cost and the mask remain resolution independent.
    frame = cv2.resize(image, (960, 540), interpolation=cv2.INTER_AREA)
    gray = cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY)
    left, top, right, bottom = 49, 136, 746, 536
    roi = gray[top:bottom, left:right]
    threshold = float(command.get("faceThreshold", 0.90))
    matches = []
    best = None
    for path in command.get("faceTemplatePaths", []):
        raw = read_image(str(path), cv2.IMREAD_GRAYSCALE)
        if raw is None:
            continue
        for size in (117, 118, 119, 120, 121, 122, 123):
            template = cv2.resize(raw, (size, size), interpolation=cv2.INTER_LINEAR)
            mask = np.zeros(template.shape, dtype=np.uint8)
            # Exclude level/class, "可以开放", stars, and the frame, keeping two
            # independent bands of the catalog illustration. No JP anchor is used.
            mask[round(.24*size):round(.43*size), round(.25*size):round(.96*size)] = 255
            mask[round(.64*size):round(.82*size), round(.12*size):round(.96*size)] = 255
            scores = cv2.matchTemplate(roi, template, cv2.TM_CCOEFF_NORMED, mask=mask)
            scores[~np.isfinite(scores)] = -1
            _, score, _, point = cv2.minMaxLoc(scores)
            item = dict(template=Path(path).name, templatePath=str(path), row=0, col=0,
                        found=score >= threshold, score=float(score),
                        x=(left+point[0]+size/2)/960, y=(top+point[1]+size/2)/540,
                        region=dict(x=(left+point[0])/960, y=(top+point[1])/540,
                                    w=size/960, h=size/540))
            if best is None or score > best["score"]:
                best = item
            ys, xs = np.where(scores >= threshold)
            for y, x in zip(ys, xs):
                matches.append({**item, "found": True, "score": float(scores[y, x]),
                                "x": (left+x+size/2)/960, "y": (top+y+size/2)/540,
                                "region": dict(x=(left+x)/960, y=(top+y)/540, w=size/960, h=size/540)})
    # Merge the same card detected by adjacent scales / duplicate catalog faces,
    # retaining distinct owned copies so Rust can refuse an ambiguous selection.
    unique = []
    for item in sorted(matches, key=lambda m: -m["score"]):
        if not any(abs(item["x"]-p["x"]) < .05 and abs(item["y"]-p["y"]) < .09 for p in unique):
            unique.append(item)
    return dict(found=bool(unique), x=best["x"] if best else 0, y=best["y"] if best else 0,
                score=best["score"] if best else 0, best=best, matches=unique,
                anchors=[], referenceAnchor=None, gridCells=[],
                diagnostics=dict(failReason=None if unique else "face_below_threshold",
                                 layout="cn_bond", faceThreshold=threshold))
