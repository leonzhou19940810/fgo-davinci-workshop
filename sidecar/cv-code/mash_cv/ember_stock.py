"""Read the visible CN servant-selection EXP inventory. Columns run from 5★ to 1★."""
import cv2
import numpy as np

from mash_cv.teapot import _template


def _quantity(cell, recognize):
    gray = cv2.cvtColor(cell, cv2.COLOR_BGR2GRAY)
    zero = _template("cn-ember-zero")
    # Empty cells dim both the art and the count. Match the actual centred 0;
    # the light digits in a populated cell must never be treated as empty.
    if gray.max() < 175 and cv2.matchTemplate(gray, zero, cv2.TM_CCOEFF_NORMED).max() >= 0.89:
        return 0

    # The white count has a black stroke; discard highlights in the card art.
    near_white = ((cell.min(axis=2) >= 184) & (np.ptp(cell, axis=2) <= 32)).astype(np.uint8)
    num, labels, stats, _ = cv2.connectedComponentsWithStats(near_white)
    digits = np.zeros_like(near_white)
    components = 0
    for i in range(1, num):
        _, y, w, h, area = stats[i]
        if not (13 <= h <= 31 and 3 <= w <= 28 and y + h >= 23 and area >= 30):
            continue
        mask = (labels == i).astype(np.uint8)
        ring = cv2.dilate(mask, np.ones((5, 5), np.uint8)) != mask
        if ring.any() and np.mean(gray[ring] < 120) > 0.55:
            digits |= mask
            components += 1
    if not components:
        return None
    # Give the recognizer an isolated line at a legible scale.
    line = cv2.resize((1 - digits) * 255, None, fx=3, fy=3, interpolation=cv2.INTER_CUBIC)
    padded = cv2.copyMakeBorder(line, 20, 20, 32, 32, cv2.BORDER_CONSTANT, value=255)
    canvas = cv2.cvtColor(padded, cv2.COLOR_GRAY2BGR)
    result = recognize(canvas, {"x": 0., "y": 0., "w": 1., "h": 1.})
    fragments = result.get("fragments", [])
    if len(fragments) == 1:
        f = fragments[0]
        value = f["text"].strip()
        if value.isascii() and value.isdecimal() and not value.startswith("0") and len(value) == components and f["ocrConfidence"] >= 0.90:
            return int(value)
    return None


def read_ember_stock(frame, recognize):
    img = cv2.resize(frame, (1920, 1080), interpolation=cv2.INTER_LINEAR)
    tab = _template("cn-ember-tab")
    header = img[258:399, 1550:1730]
    score = cv2.matchTemplate(cv2.cvtColor(header, cv2.COLOR_BGR2GRAY), tab, cv2.TM_CCOEFF_NORMED)
    _, confidence, _, (x, y) = cv2.minMaxLoc(score)
    # A white inactive tab has the same text. Require the selected blue fill.
    button = header[y+58:y+97, x+9:x+98].mean(axis=(0, 1))
    if confidence < .88 or button[0] - button[2] < 40:
        return {"error": "请打开国服从者强化的从者选择页，点右侧「从者（经验值）」"}
    dx, dy = x - 18, y - 14
    rows = []
    for row in range(8):
        top = round(425 + 82.45 * row) + dy
        values = []
        for col in range(5):
            left = round(1615 + 58.4 * col) + dx
            values.append(_quantity(img[top:top+33, left:left+56], recognize))
        rows.append(values)
    return {"rows": rows}
