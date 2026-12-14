# 真实反馈截图回归库（Real-Feedback Regression Fixtures）

本目录沉淀来自真机实测与社区真实 Bug 反馈的**全自包含脱敏游戏画面**，由
`sidecar/cv-code/tests/test_real_feedback_regression.py` 驱动**真实 PP-OCRv6 + 生产 CV 管道**做端到端回归，防止“离线模拟通过但真机画面/OCR 翻车”。

## 隐私与仓库体积铁律

1. **绝不收录账号隐私或反馈者身份**：所有样本一律位于本目录 `images/` 下（禁止跨目录逃逸），裁掉桌面/模拟器边框/社交平台界面，并用深色遮罩抹除御主等级、圣晶石、当前 AP、礼物盒、日常任务计数、棱镜余额等账号信息；清单描述不记录反馈者昵称。
2. **自动像素与元数据守卫**：测试会对 `cases.json` 引用的**全部**图片统一检查：必须位于 `images/` 内、体积 `<= 320 KB`、零 EXIF 元数据、且每个 `sanitizedMasks` 区域像素确实为均匀深色遮罩。
3. **只录真图、拒绝子串假通过**：全部 14 条用例均运行真实 `PP-OCRv6` 与生产检测器；费用弹窗采用同行坐标对齐 + 独立数字精确断言（不会出现 `"0"` 误匹配 `"40"` 的假通过）。

## 收录新 Bug 截图（一键命令）

每次收到玩家报错截图后，执行一次收录脚本即可自动校验 ID/路径、裁切、打码、剥离 EXIF 并原子写入 `cases.json`（更新已有 ID 时默认保留原有 `expected` 断言）：

```bash
sidecar/cv-runtime/.venv/bin/python scripts/shared/ingest-feedback-screenshot.py \
  --input /path/to/user_bug.png \
  --id cn_new_bug_case_real \
  --issue "v0.37.x 社区反馈：简述问题现象" \
  --kind safety_dialog_ocr \
  --mask 0.0,0.68,0.48,1.0 \
  --register
```

随后在 `cases.json` 补齐 `expected` 断言并运行：

```bash
sidecar/cv-runtime/.venv/bin/pytest -q sidecar/cv-code/tests/test_real_feedback_regression.py
```

## 当前 14 条全自包含脱敏样本

- `images/lb6_salisbury_map_real_ocr.jpg`：社区反馈「LB6 索尔兹伯里被 PP-OCRv6 读成异体字 `索尔茲伯里`」，裁切纯 16:9 地图视口并遮罩左下御主信息区与右下悬浮提示。

- `images/ooku_no_skip_dialogue_real.jpg`：社区反馈「大奥单条无跳过剧情框」，仅保留右侧纯游戏视口（575×324，无窗口边框与桌面信息）。
- `images/cn_revive_retreat_confirm_dialog_real.jpg`：实机续关/撤退确认弹窗，已遮罩右上角背景圣晶石数字。
- `images/cn_retreated_notice_dialog_real.jpg`：实机已从任务中撤退弹窗，无任何账号信息。
- `images/cn_oc3_non_zero_ap_free_quest_real.jpg`、`images/cn_oc3_locked_story_card_real.jpg`、`images/cn_oc4_map_spot_badge_real.jpg`、`images/cn_tunguska_map_next_marker_real.jpg`：实机地图/关卡画面，左下角御主信息区已打码脱敏。
- `images/grand_cost_dialog_real_ocr.jpg`、`images/grand_caster_zero_cost_dialog_real_ocr.jpg`、`images/grand_archer_list_real_ocr.jpg`、`images/oc3_zero_ap_free_quest_real_ocr.jpg`、`images/oc2_claimed_free_quest_real_ocr.jpg`、`images/interlude_restricted_0ap_list_real_ocr.jpg`：从既有实机样本统一脱敏（额外遮罩 `AP 当前` 与礼物盒/日常计数）并压缩至 `<= 270 KB` 的全自包含副本，全部走真实 `PP-OCRv6` 端到端核验。
