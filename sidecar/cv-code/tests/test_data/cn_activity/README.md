# CN activity regression fixtures

`grand-caster-vii-list.png` preserves only two generic quest-title strips from a
1920×1080 read-only ADB capture on 2026-12-04. Everything else is blacked out:
no account HUD, inventory, currency, clear counts, servant or player information.
The original pixels say `冠位钻研战〔魔术师〕VII`; the broad production OCR read
`冠位钻研战〔魔术师]VI`. The adjacent JSON stores those original OCR title rows.

Tests run the actual OCR pipeline on this image at 1280/1920/2560 widths, then
verify the suffix independently using a close-up title crop. The VI negative
is **synthetic**: the final I is removed from the VII image in memory. It is not
a captured VI game screen. Empty, low-confidence and conflicting close-up reads
must not authorize selection from the wrong broad VI result.

The Rust `fixtures/activity/grand-caster-vii-list.json` contains only these same
generic title rows from the installed Frozen runtime's final full-frame replay
at all three resolutions, for production navigation decisions. Full original
captures and raw OCR are deliberately outside the repository.

`grand-caster-zero-cost-dialog.png` retains only the generic quest title, AP
cost, current-AP label (without its value), storm-pod cost/stock rows and start button from the user-provided
2026-12-04 confirmation screenshot. The account HUD, current AP value, currencies,
player and surrounding quest list are blacked out. The retained cost is 0 and
stock is 9: wide OCR incorrectly merged these vertically into `09`; the JSON
captures the original rows. The cost is read from those pixels, never inferred
from an event banner, date, selected quest or expected value. The older
`grand-cost-dialog.png` independently supplies an actual cost of 1 for regression.
Blackout changes broad OCR grouping, so the new fixture's local pixel tests use
the recorded original broad boxes; a separate REPL test covers cost/stock hook
integration. The full original confirmation was also replayed through the
installed Frozen runtime at 1280/1920/2560 widths outside the repository.
