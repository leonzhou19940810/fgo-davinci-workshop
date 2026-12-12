`oc3-pending.png` is a real CN 1920×1080 capture of 幻想巡游 (93040412), 2026-12-03. Account HUD below y=800 is redacted. It shows AP 0, 首次报酬 Saint Quartz, and two gray chevrons plus gray infinity (0/3). The copy under mash_cv/assets/cn_free_quest is cropped from this same game row for glyph/crystal matching.

`oc2-claimed.png` is a real CN capture on the same date, with its account HUD below y=800 redacted. It shows two already-completed Free Quests at 西新宿: 相遇的十字路口 and 伫立的摩天大楼. Both show blue chevrons/infinity, the 完成 ribbon, and 已获取 on the reward. `oc2-claimed-ocr.json` is the native CV runtime's actual OCR of that sanitized image's quest list. Replaying the image through the native `read_cn_free_quest` command returned 3/3 and `rewardClaimed: true` for both rows.

`oc3-terminal.png` is the same day's real terminal menu, with the account HUD and character column redacted. Its native OCR is stored with the Rust chapter-navigation regression fixture at `src-tauri/src/commands/automation/fixtures/chapter-clear/oc3-terminal-ocr.json`.

Tests that recolor progress glyphs or supply CLEAR OCR are explicitly simulations, not claims of observed game completion. Missing first-reward text never establishes claimed status. No game resources are consumed by these tests.
