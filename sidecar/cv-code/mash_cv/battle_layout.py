"""Normalized battle-card layout and recognition constants.
"""



# The in-battle Order Change screen draws a bright SELECT marker at these
# server-independent detection centers in the 2560x1440 reference frame.
ORDER_CHANGE_SELECTION_POINT_Y = 368 / 1440
ORDER_CHANGE_SELECTION_SAMPLE_W = 10 / 2560
ORDER_CHANGE_SELECTION_SAMPLE_H = 10 / 1440
ORDER_CHANGE_SELECTION_GLOW_LUMA = 90.0
STATIC_TEMPLATE_REFERENCE_WIDTH = 2560
BATTLE_SPEED_TEMPLATE_REFERENCE_WIDTH = 1920
BATTLE_SPEED_TEMPLATE_KEYS = {
    "battle/button_battle_speed_1",
    "battle/button_battle_speed_2",
}
COMMAND_CARD_STATUS_TEMPLATE_REFERENCE_WIDTH = 1920
COMMAND_CARD_STATUS_TEMPLATE_SCALES = {
    "shared/battle/command_seal_a": 1.75,
    "shared/battle/command_seal_b": 1.75,
    "shared/battle/command_seal_q": 1.75,
    "shared/battle/command_sleep": 0.75,
    "shared/battle/command_stun": 1.875,
}

# ---------------------------------------------------------------------------
# Command-card layout
# ---------------------------------------------------------------------------
# The five attack-screen card slots live at fixed positions on the device
# (calibrated against 2560x1440 BlueStacks captures via the `region` tool).
# Detection is therefore a per-slot lookup rather than an icon NMS sweep:
# for every slot we (a) pick the suit whose icon template scores highest
# inside the slot, and (b) match candidate servant faces inside the slot's
# upper portion.
#
# Override at runtime by passing ``cardRegions`` in the ``find_command_cards``
# command if a future device reports different coordinates.
DEFAULT_COMMAND_CARD_SLOTS: tuple[dict, ...] = (
    {"x": 0.0, "y": 0.46, "w": 0.2, "h": 0.4},
    {"x": 0.2, "y": 0.46, "w": 0.2, "h": 0.4},
    {"x": 0.4, "y": 0.46, "w": 0.2, "h": 0.4},
    {"x": 0.6, "y": 0.46, "w": 0.2, "h": 0.4},
    {"x": 0.8, "y": 0.46, "w": 0.2, "h": 0.4},
)

# Suits we consider for each slot. Ordering only matters as a deterministic
# tie-breaker if two suits score identically (extremely unlikely).
COMMAND_CARD_SUITS = ("a", "b", "q")

# Card subregions are expressed relative to each command-card slot. The
# base slot y is calibrated to the highest animation position; live cards
# can bob downward by ~0.011 screen-height, so y-only padding is applied
# when sampling subregions.
COMMAND_CARD_Y_WOBBLE_SCREEN = 0.012
COMMAND_CARD_SUBREGION_X_OFFSETS: tuple[float, ...] = (0.0, 0.0, 0.0, 0.001, 0.005)
NP_CARD_REVEAL_GRACE_MS = 100
CARD_PRESENTATION_TIMEOUT = 1.0
NP_REVEAL_MAX_MS = 400
# The crit percentage is rendered right-aligned with each digit pinned to a
# fixed slot-relative x position. Reading each digit inside its own tight
# ROI is much more robust than scanning the whole strip — neighbouring
# digits, the trailing "%" glyph, and the gold "暴击星" subtitle below can
# no longer collide via NMS, and an empty hundreds slot just falls through
# to the 2-digit interpretation at validation time. Slot order is
# (hundreds, tens, ones); only "100" populates the narrow hundreds slot.
COMMAND_CARD_CRIT_DIGIT_REGIONS: tuple[dict, ...] = (
    {"x": 0.23, "y": 0.09, "w": 0.08, "h": 0.118},
    {"x": 0.311, "y": 0.09, "w": 0.117, "h": 0.118},
    {"x": 0.428, "y": 0.09, "w": 0.105, "h": 0.118},
)
COMMAND_CARD_SUPPORT_ICON_TEMPLATE = "battle/icon_support"
COMMAND_CARD_SUPPORT_ICON_THRESHOLD = 0.70
COMMAND_CARD_SUPPORT_ICON_REFERENCE_SIZE = (1920, 1080)
COMMAND_CARD_SUPPORT_ICON_SIZE = (50, 36)
# Calibrated from the user-provided second-slot ROI:
# x=0.35, y=0.560, w=0.035, h=0.058 on a screen where slot 2 is
# x=0.2, y=0.46, w=0.2, h=0.4. Other slots only shift horizontally with
# the fixed slot pitch, while vertical wobble still follows the card.
COMMAND_CARD_SUPPORT_ICON_REGION = {
    "x": 0.75,
    "y": 0.25,
    "w": 0.175,
    "h": 0.145,
}
COMMAND_CARD_STUN_TEMPLATE_KEYS = (
    # Command-card seal varies with the card suit; sleep and stun use their
    # own icons. The templates are shared by the JP and CN clients.
    "shared/battle/command_seal_a",
    "shared/battle/command_seal_b",
    "shared/battle/command_seal_q",
    "shared/battle/command_sleep",
    "shared/battle/command_stun",
)
COMMAND_CARD_STUN_THRESHOLD = 0.70

COMMAND_CARD_STUN_REGION = {
    "x": 0.0,
    "y": 0.465,
    "w": 248.0 / 512.0,
    "h": 188.0 / 576.0,
}
# Valid crit chances: 10, 20, ..., 100. Always multiples of 10, so the
# ones slot is always "0" in a real reading and the hundreds slot is
# only ever "1" (or empty). This set is used to reject false-positive
# combinations of per-slot reads.
COMMAND_CARD_VALID_CRIT_CHANCES = frozenset(range(10, 101, 10))
COMMAND_CARD_FACE_REGION = {"x": 0.211, "y": 0.266, "w": 0.578, "h": 0.306}
COMMAND_CARD_SUIT_REGION = {"x": 0.211, "y": 0.59, "w": 0.578, "h": 0.306}

# Suit classification works by color, not template-matching. The three
# icon templates share the same X-shape and only differ by hue + a small
# embedded letter, so masked grayscale TM_CCOEFF_NORMED scores them
# nearly identically (and finds the X at noisy positions). Instead we
# compute a saturation-weighted mean BGR over the calibrated suit region
# and pick the suit whose pre-computed template-color signature has the
# highest cosine similarity.

# Resize the source face PNG to this fraction of the slot width before
# template-matching. The search region stays broad because these source
# assets are full card portraits, not crops of COMMAND_CARD_FACE_REGION.
FACE_RESIZE_CARD_REL = 0.9
FACE_FALLBACK_RESIZE_CARD_REL = 0.95

# Crop the source face PNG to its top portion before matching. The bottom
# of the on-screen face circle is occluded by the suit icon overlay and
# the command text — comparing those occluded pixels against the full
# source portrait drives the score down. Keep only the upper N%, which is
# the part that's reliably visible on every card.
FACE_CROP_REL_H = 0.5
FACE_FALLBACK_CROP_REL_Y0 = 0.2
FACE_FALLBACK_CROP_REL_Y1 = 0.5


# ---------------------------------------------------------------------------
# Noble-Phantasm (NP) card layout
# ---------------------------------------------------------------------------
# The three NP card slots sit in the upper band of the attack screen and
# remain the tap targets once a slot is ready. Readiness itself is decided
# from the bottom NP-gauge percentage regions below.
DEFAULT_NP_CARD_SLOTS: tuple[dict, ...] = (
    {"x": 0.241, "y": 0.097, "w": 0.187, "h": 0.396},
    {"x": 0.410, "y": 0.097, "w": 0.187, "h": 0.396},
    {"x": 0.603, "y": 0.097, "w": 0.187, "h": 0.396},
)
# Bottom NP-gauge parent and fixed hundreds/tens/ones regions are loaded from
# one shared JSON config used by runtime recognition and training extraction.
# Full Battle-HUD row used by the training cropper for the current turn.
# Non-digit glyphs in this row are deliberately passed through the model and
# ignored unless they are accepted as a numeric class.
TURN_COUNT_DIGIT_REGION = {"x": 0.680, "y": 0.112, "w": 0.075, "h": 0.038}
NP_READY_EDGE_HIGH = 0.07
NP_READY_EDGE_LOW = 0.035
NP_EMPTY_EDGE_HINT = 0.03
NP_READY_BASELINE_RATIO = 2.0
NP_READY_STD_BGR = 60.0
NP_READY_BRIGHT_MIN = 0.08
NP_CANNY_LOW = 80
NP_CANNY_HIGH = 160
NP_READY_EDGE_THRESHOLD = NP_READY_EDGE_HIGH
NP_GAUGE_HUNDREDS_TEMPLATE_MIN_SCORE = 0.20
# The glyph occupies roughly 22 of the 30 slot pixels in a 1080p frame.
NP_GAUGE_HUNDREDS_GLYPH_HEIGHT_RATIOS = (0.68, 0.72, 0.76, 0.80)
NP_GAUGE_GLOW_OFFSET_X = 0.05329166666666668
NP_GAUGE_GLOW_OFFSET_Y = 0.026814814814814736
NP_GAUGE_GLOW_W = 0.00625
NP_GAUGE_GLOW_H = 0.011111111111111112
NP_GAUGE_GLOW_READY_THRESHOLD = 0.5
