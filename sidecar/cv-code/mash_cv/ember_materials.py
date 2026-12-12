"""Identify EXP cards from their central artwork, independently of the class badge."""
from functools import lru_cache
from pathlib import Path

import cv2
import numpy as np

from mash_cv.host.io import read_image


@lru_cache(maxsize=2)
def _art(stars):
    return read_image(str(Path(__file__).parent / "assets" / f"ember-card-{stars}.png"))


@lru_cache(maxsize=1)
def _empty_slot():
    return read_image(str(Path(__file__).parent / "assets" / "ember-empty-slot.png"))


def find_ember_materials(frame, area):
    image = cv2.resize(frame, (960, 540), interpolation=cv2.INTER_AREA)
    # Confirmation thumbnails are half the size of cards on the material list.
    if area == "list":
        x, y, right, bottom, scale = 48, 133, 748, 540, 1.
    elif area == "confirmation":
        x, y, right, bottom, scale = 140, 111, 822, 310, .5
    elif area == "tray":
        x, y, right, bottom, scale = 291, 136, 951, 285, .5
    else:
        raise ValueError("未知的种火区域")
    region = image[y:bottom, x:right]
    cards = []
    for stars in (5, 4):
        template = cv2.resize(_art(stars), None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
        h, w = template.shape[:2]
        scores = cv2.matchTemplate(region, template, cv2.TM_CCOEFF_NORMED)
        # Suppress duplicate matches on the same card.
        while True:
            _, score, _, (left, top) = cv2.minMaxLoc(scores)
            if score < (.90 if area == "list" else .84):
                break
            scores[max(0, top-h//2):top+h//2+1, max(0, left-w//2):left+w//2+1] = -1.
            card = region[top:top+h, left:left+w]
            if np.abs(card.astype(np.float32)-template).mean() > 26:
                continue
            cx, cy = x+left+w/2, y+top+h/2
            selected = False
            if area == "list":
                # Only offer fully visible rows. Selected cards have a cyan border.
                if cy-63 < y or cy+71 > bottom:
                    continue
                edge = image[round(cy-62):round(cy-56), round(cx-59):round(cx-39)]
                hsv = cv2.cvtColor(edge, cv2.COLOR_BGR2HSV)
                selected = bool(np.mean((hsv[:,:,0] >= 67) & (hsv[:,:,0] <= 101)
                                        & (hsv[:,:,1] >= 70) & (hsv[:,:,2] >= 140)) > .20)
            # Preserve the class emblem as well as the rarity. Two cards of the same
            # rarity but different classes can grant different EXP to this servant.
            badge = image[round(cy-57*scale):round(cy-33*scale),
                          round(cx-56*scale):round(cx-32*scale)]
            badge = cv2.cvtColor(cv2.resize(badge, (12, 12), interpolation=cv2.INTER_AREA),
                                 cv2.COLOR_BGR2GRAY)
            cards.append({"badge": badge.flatten().tolist(), "stars": stars, "selected": selected, "point": {"x": cx/960, "y": cy/540}})
    portrait = []
    empty = scroll = None
    if area == "tray":
        portrait = cv2.resize(image[110:431, 43:243], (10, 12), interpolation=cv2.INTER_AREA).flatten().tolist()
        plus = _empty_slot()
        empty = 0
        for row in (177, 249):
            for col in range(10):
                cx = round(325 + col * 65.55)
                patch = image[row-19:row+19, cx-19:cx+19]
                if cv2.matchTemplate(patch, plus, cv2.TM_CCOEFF_NORMED).max() > .92:
                    empty += 1
    elif area == "list":
        # The white scroll thumb travels from top to bottom alongside the cards.
        bar = image[145:535, 754:765]
        white = np.mean(np.min(bar, axis=2) > 217, axis=1) > .65
        positions = np.flatnonzero(white)
        scroll = int(positions[-1]) if len(positions) else None
    return {"cards": sorted(cards, key=lambda c: (round(c["point"]["y"]*50), c["point"]["x"])),
            "portrait": portrait, "empty": empty, "scroll": scroll}
