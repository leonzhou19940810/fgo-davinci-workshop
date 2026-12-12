"""Support-list layout and recognition thresholds.
"""


# ---------------------------------------------------------------------------
# Support-select OCR layout
# ---------------------------------------------------------------------------
# The support-select screen lists the user's friends' available servants in a
# vertical, scrollable column. Row count and y-positions are unknown at
# runtime (the user can scroll), so instead of fixed slot regions we OCR the
# whole list area in a single pass and pair name/NP fragments by vertical
# proximity.
#

SUPPORT_LIST_REGION = {"x": 0.177, "y": 0.233, "w": 0.466, "h": 0.76}

# Two text fragments belong to the same support row iff their y-centers are
# within this fraction of the image height. In the reference screenshot the
# servant-name line sits ~0.05 of image height above the NP-name line; rows
# are spaced ~0.28 apart. 0.10 leaves comfortable margin both ways.
SUPPORT_ROW_PAIR_DY = 0.10

# NP text sits on the lower line of a support row. This keeps servants whose
# display name equals their NP name from pairing the same OCR fragment with
# itself as both "name" and "NP".
SUPPORT_NP_BELOW_NAME_MIN_DY = 0.005

# Fuzzy-match thresholds for OCR'd Japanese. Game OCR is lossy (the model
# occasionally substitutes look-alike kana / drops trailing characters), so
# 0.65 lets through the typical 1-2 character error per name without
# admitting unrelated fragments.
SUPPORT_NAME_THRESHOLD = 0.65
SUPPORT_NP_THRESHOLD = 0.65

# The blue name/NP panel moves within the row when a friend message is shown.
# Search near the button-relative position, then measure the text strips from
# the panel itself. Values are normalized to the full frame.
SUPPORT_TEXT_PANEL_SEARCH_TOP_DY = 0.072
SUPPORT_TEXT_PANEL_SEARCH_BOTTOM_DY = 0.130
SUPPORT_TEXT_PANEL_PROBE_X = (0.580, 0.630)
SUPPORT_TEXT_PANEL_MIN_BLUE_HEIGHT = 0.012
SUPPORT_TEXT_PANEL_DEFAULT_TOP_DY = 0.081
SUPPORT_TEXT_X = 0.272
SUPPORT_GRAND_TEXT_X = 0.300
SUPPORT_ROW_NAME_REGION_RIGHT = 0.615
SUPPORT_ROW_NAME_REGION_DY = 0.009
SUPPORT_ROW_NAME_REGION_H = 0.048
# The NP strip includes the trailing Lv. / 等级 before the skill panel.
SUPPORT_ROW_NP_REGION_RIGHT = 0.640
SUPPORT_ROW_NP_REGION_DY = 0.057
SUPPORT_ROW_NP_REGION_H = 0.050
# The servant's current level is rendered above the portrait, to the left of
# the name/NP strips. The y-position is derived from the matched name row so
# it remains valid after scrolling.
SUPPORT_ROW_LEVEL_REGION_X = 0.030
SUPPORT_ROW_LEVEL_REGION_Y_OFFSET = -0.140
SUPPORT_ROW_LEVEL_REGION_W = 0.140
SUPPORT_ROW_LEVEL_REGION_H = 0.125
SUPPORT_SERVANT_LEVEL_MAX = 120

SUPPORT_SKILL_LEVEL_MIN_SCORE = 0.34
SUPPORT_SKILL_LEVEL_TEN_MIN_SCORE = 0.56
SUPPORT_SKILL_LEVEL_DEDICATED_MIN_SCORE = 0.62
SUPPORT_SKILL_LEVEL_DEDICATED_MIN_MARGIN = 0.06
SUPPORT_SKILL_LEVEL_ZERO_MIN_SCORE = 0.70
SUPPORT_SKILL_LEVEL_GENERIC_MIN_MARGIN = 0.12
SUPPORT_SKILL_LEVEL_ZERO_ROI = {"x": 0.323, "y": 0.431, "w": 0.431, "h": 0.569}
SUPPORT_SKILL_LEVEL_ZERO_WIDE_ROI = {"x": 0.25, "y": 0.431, "w": 0.55, "h": 0.569}
SUPPORT_SKILL_LEVEL_DIGIT_ROI = {"x": 0.015, "y": 0.462, "w": 0.446, "h": 0.538}
SUPPORT_NAME_ONLY_ROW_H = 0.083

# Score-badge anchor — replaces the old contour-based skill-icon detector.
# The "分值 +N" badge always lives in this narrow vertical strip on the
# right side of every visible support row; the strip excludes the colored
# rarity cards / handshake icon to its left and right.
SUPPORT_SCORE_STRIP_REGION = {"x": 0.796, "y": 0.232, "w": 0.060, "h": 0.768}

# The badge is rendered as a compact saturated mid-blue rounded square
# with stacked "分值" / "+N" text. Pure grayscale Canny on the strip
# can't distinguish it from the also-rounded "X分钟前" /
# "友情点 +25" labels nearby (their outlines have similar aspects), so
# we first threshold the strip in HSV to keep only the badge's blue
# pixels, then run findContours on the binary mask. The threshold is
# wide enough to cover both the dark-blue active state and the slightly
# washed-out variant seen at smaller event-CE values like "+0" / "+2".
SUPPORT_SCORE_HSV_LOW = (95, 80, 110)
SUPPORT_SCORE_HSV_HIGH = (130, 255, 255)

SUPPORT_SCORE_ANCHOR_X = 0.799
# Include the complete right-most digit. The previous 0.0355 crop clipped
# the right edge of Grand score ``6`` on 2560x1440 support rows, which made
# RapidOCR alternate between ``0`` and ``2`` for otherwise identical text.
SUPPORT_SCORE_ANCHOR_W = 0.038
SUPPORT_SCORE_ANCHOR_H = 0.063
# The numeric score line occupies the lower half of the compact badge.
# Feeding this tight line directly to RapidOCR's recognizer is materially
# more stable than asking the detector to rediscover the tiny text box,
# especially for JP Grand scores such as ``+14/+16``.
SUPPORT_SCORE_VALUE_Y0 = 0.50
SUPPORT_SCORE_VALUE_Y1 = 0.94
# Grand values are re-read as two overlapping segments after the full-line
# OCR establishes that the badge contains two scores. This keeps the slash
# out of each numeric token: at small values such as ``+5/+8`` the JP model
# can otherwise turn the narrow slash into an extra ``1`` (``-51+8``).
SUPPORT_SCORE_GRAND_LEFT_X1 = 0.50
SUPPORT_SCORE_GRAND_RIGHT_X0 = 0.35
SUPPORT_STAR_MAP_SCORE_MAX = 62
SUPPORT_GRAND_STAR_MAP_SCORE_MAX = 16
SUPPORT_SCORE_BBOX_MIN_W = 0.025
SUPPORT_SCORE_BBOX_MAX_W = 0.045
SUPPORT_SCORE_BBOX_MIN_H = 0.045
SUPPORT_SCORE_BBOX_MAX_H = 0.080
SUPPORT_SCORE_BBOX_MIN_ASPECT = 0.45
SUPPORT_SCORE_BBOX_MAX_ASPECT = 1.40
SUPPORT_SCORE_SCAN_X = 0.799
SUPPORT_SCORE_SCAN_W = 0.0355
SUPPORT_SCORE_SCAN_MIN_BLUE_FRACTION = 0.22
SUPPORT_SCORE_SCAN_MIN_RUN_ROWS = 4
SUPPORT_ROW_ANCHOR_REGION = {"x": 0.846, "y": 0.242, "w": 0.079, "h": 0.758}
SUPPORT_ROW_ANCHOR_X = 0.846
SUPPORT_ROW_ANCHOR_W = 0.079
SUPPORT_ROW_ANCHOR_MIN_W = 0.055
SUPPORT_ROW_ANCHOR_MIN_H = 0.080
SUPPORT_ROW_ANCHOR_MIN_AREA = 3500.0
SUPPORT_CONFIRM_BUTTON_MIN_W = 0.055
SUPPORT_CONFIRM_BUTTON_MAX_W = 0.085
SUPPORT_CONFIRM_BUTTON_MIN_H = 0.038
SUPPORT_CONFIRM_BUTTON_MAX_H = 0.082
SUPPORT_CONFIRM_BUTTON_MIN_ASPECT = 1.5
SUPPORT_CONFIRM_BUTTON_MAX_ASPECT = 3.5
SUPPORT_CONFIRM_BUTTON_MIN_AREA = 1800.0
SUPPORT_CONFIRM_BUTTON_TEMPLATE = "screen_support/button_support_form_confirm"
SUPPORT_CONFIRM_BUTTON_TEMPLATE_THRESHOLD = 0.70
SUPPORT_CONFIRM_BUTTON_TO_ROW_TOP_DY = 0.116
SUPPORT_CONFIRM_BUTTON_ROW_MATCH_TOLERANCE = 0.035
SUPPORT_PANEL_ANCHOR_TO_SCORE_TOP_DY = 0.1667
SUPPORT_BUTTON_ANCHOR_TO_SCORE_TOP_DY = 0.147

# The red craft-essence icon above the three Grand CE slots is a
# fixed UI element, unlike the avatar ribbon's text and bright flourish.
# Dimensions/offsets come from the 2560×1440 fixture. Search only the
# icon's projected position in each confirmed support row.
SUPPORT_GRAND_BADGE_TEMPLATE = "shared/icon_grand_craft_essence"
SUPPORT_GRAND_BADGE_DX = -0.678125
SUPPORT_GRAND_BADGE_DY = -0.01597222222222222
SUPPORT_GRAND_BADGE_W = 43 / 2560
SUPPORT_GRAND_BADGE_H = 50 / 1440
SUPPORT_GRAND_BADGE_ROI_PAD_X = 0.006
SUPPORT_GRAND_BADGE_ROI_PAD_Y = 0.008
# Real Grand rows score 0.939–1.000 at 2560/1920/1280 widths;
# ordinary rows in the negative fixtures peak at 0.264.
SUPPORT_GRAND_BADGE_MATCH_THRESHOLD = 0.80

# Per-row NMS y-distance — rows are pitched ~0.28 apart in the list,
# so 0.05 collapses any duplicate masks (which only ever occur from
# morphology-induced contour splits at the same row).
SUPPORT_SCORE_NMS_DY = 0.05

# Vertical search window for matching a badge anchor to an OCR-detected
# row. The OCR row centres on the servant-name / NP-name text band at
# the *top* of the support card, while the badge lives in the lower
# half (alongside the skill icons), so the anchor centre y typically
# sits ~0.13 below the OCR row centre. We accept any anchor whose
# centre y lies in [row.y - 0.03, row.y + row.h + 0.18] — that fully
# spans the card while leaving > 0.05 of clearance to the next row
# (rows are pitched ~0.28 apart).
SUPPORT_SCORE_ROW_MATCH_ABOVE_DY = 0.03
SUPPORT_SCORE_ROW_MATCH_BELOW_DY = 0.18

# x/y-offsets from the badge centre to each skill-icon centre, for the
# two panel layouts. Empirically derived by running Canny + bbox
# detection on the visible skill icons of every checked-in support
# fixture (debug_2-10-1, debug_3, error_*, debug_1_skill_5_10_4,
# debug_2_append_5_skill) and averaging the (icon_cx - anchor_cx,
# icon_cy - anchor_cy) deltas. Owned skills are pitched ~0.0355 apart
# (matching the 3-icon row), append skills are pitched ~0.0295 apart
# (matching the denser 5-icon row).
SUPPORT_SCORE_TO_SKILL_OFFSETS_OWNED = [-0.155, -0.120, -0.084]
SUPPORT_SCORE_TO_SKILL_OFFSETS_APPEND = [-0.155, -0.125, -0.096, -0.067, -0.037]
SUPPORT_SCORE_TO_SKILL_DY = 0.008
SUPPORT_SCORE_SLOT_W = 0.029
SUPPORT_SCORE_SLOT_H = 0.056

# Anchor-driven panel detection — discriminates owned (3 icons) from
# append (5 icons) by sampling the slot position that ONLY exists in
# the append layout (-0.037 from the badge centre, the rightmost append
# icon, sitting just left of the badge). On an append row this slot
# holds a saturated coloured icon; on an owned row it falls on the
# desaturated panel background between the rightmost owned icon and
# the badge. Empirically the mean HSV saturation in this slot stays
# below ~70 for every checked-in owned fixture and above ~110 for
# every checked-in append fixture, so a 90 threshold separates them
# robustly without hitting locked-icon edge cases (locked icons keep
# their saturated frame even when the inner art is greyed out).
SUPPORT_SCORE_PANEL_PROBE_DX = -0.037
SUPPORT_SCORE_PANEL_PROBE_DY = 0.008
SUPPORT_SCORE_PANEL_PROBE_W = 0.024
SUPPORT_SCORE_PANEL_PROBE_H = 0.044
SUPPORT_SCORE_PANEL_APPEND_MIN_SAT = 90.0
SUPPORT_SCORE_PANEL_OWNED_MAX_SAT = 70.0
