# Mash 深度瘦身评估（Phase-4 可选方案 · 按 2A 原则需拍板后再实施）

本文件记录 S0–S3 已落地并测量的体积与内存收益，并对剩余约 861 MiB 运行期用户数据给出可量化的 Phase-4 深度瘦身选项、收益估算与上游兼容性边界。**按既定 2A 原则，方案 4A 与 4B 涉及上游清单或资源格式变更，未在 S4 擅自修改，待用户拍板后再实施；方案 4C 100% 兼容上游，可按需直接追加。**

## 1. S0–S3 已落地体积与内存账单（统一采用二进制 MiB / KiB，`du -sm` / `tauri build` 口径）

| 指标 | 升级前基线（S0 前记录） | S0 (`d488fcc5`) | S2 (`4c5c1998`) | S3 (`33a8e641`) | 累计变化 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `~/Applications/Mash.app` | 193 MiB | 63 MiB | 61.88 MiB | **56.17 MiB** | **-70.9%** |
| 主程序 `Contents/MacOS/mash` | 165 MiB | 34 MiB | 34 MiB | **29 MiB** | **-82.4%** |
| 前端产物 `dist/`（`du -sh`） | 9.4 MiB | 9.4 MiB | 9.4 MiB | **3.4 MiB** | **-63.8%** |
| 首屏 JS `index.js`（Vite 十进制 kB） | 1,170 kB | 1,170 kB | 1,170 kB | **822.6 kB** | **-29.7%** |
| 样式包 `index.css`（Vite 十进制 kB） | 1,064 kB | 1,064 kB | 1,064 kB | **942.1 kB** | **-11.5%** |
| `Application Support/com.xiaotongx.mash` | ~1,543 MiB | 923 MiB | 923 MiB | **~923 MiB** | **-620 MiB**（清 `.downloads` 残留） |
| Rust 目录缓存 + Sidecar 空闲内存 | 常驻不释放 | 149 MiB RSS + OCR 60s 回收 | + Sidecar 3min 休眠 | + 16 张静态表空闲释放 | 闲置零常驻 Python 进程与反序列化目录 |

> 注：历史基线（升级前 193 MiB / 165 MiB / 1,543 MiB / 182 MiB RSS）取自 S0 实施前本机实测留档；S3 安装包（`56.17 MiB` / 二进制 `29 MiB`）与下文 `Application Support` 各项容量均在 S3–S4 当轮实盘 `du -sh` / `ls -lh` 复测确认。

## 2. 剩余磁盘占用实测拆解（`~/Library/Application Support/com.xiaotongx.mash`）

总计约 **923 MiB**，其中 **93.3%** 来自两处上游分发包：

1. **`assets/`：570 MiB（20,321 个文件：10,354 个 JSON + 9,967 张 PNG）**
   - `assets/servants/`：**410 MiB**（71.9%）
   - `assets/ces/`：**94 MiB**（16.5%）
   - `assets/icons/`：**31 MiB**（5.4%）
   - `assets/mystic-codes/`：**26 MiB**（4.6%）
   - `assets/catalogs/`：`5.6 MiB`、`events/`：`1.8 MiB`、`skills/`：`408 KiB`
2. **`runtime/mash-cv/runtime/0.2.0/`：291 MiB**（由 `src-tauri/resources/runtime-manifest.json` 固定双平台压缩包 SHA-256 指向 `mash.xiaotongx.com`）
   - `cv2/.dylibs/`：**75 MiB**（含 `libavcodec.61` 9.8 MiB、`libx265` 4.7 MiB、`libcrypto` 4.6 MiB、`libaom` 3.8 MiB、`libavfilter.10` 3.0 MiB、`libSvtAv1Enc.3.0.2` 3.0 MiB）
   - `onnxruntime/`：**60 MiB**（`onnxruntime_pybind11_state.so` 33 MiB + `libonnxruntime.1.24.4.dylib` 26 MiB）
   - `av/.dylibs/`：**38 MiB**（重复携带第二套 FFmpeg：`libavcodec.62` 12 MiB、`libx265` 5.9 MiB、`libSvtAv1Enc.3.1.2` 3.9 MiB、`libavfilter.11` 3.5 MiB）
   - `mash_cv/models/`：**30 MiB**（PP-OCRv6 rec 20 MiB + det 9.5 MiB）
   - `PIL/.dylibs/`：**10 MiB**、`Python.framework` + `mash-cv` + `cv2.abi3.so` + 其余依赖：~78 MiB
3. 其余目录：`debug/` 42 MiB（诊断记录有界上限 200 MiB / 10 条）、`packet-capture/` 9.0 MiB、`quest-guide/` 5.8 MiB、`chaldea-account.json` 3.2 MiB、`operation-log*.jsonl` 1.56 MiB。

> 注：本机还存在两份历史测试隔离目录 `com.xiaotongx.mash.chaldeaqa1203`（~420 MiB）与 `com.xiaotongx.mash.questqa1202`（~422 MiB），属于独立测试配置目录，默认不自动删除；用户若不再需要可手工清理立刻回收 ~840 MiB。

## 3. Phase-4 可选方案与取舍矩阵

| 方案 | 目标对象 | 预计可再省空间 | 上游兼容性影响 | 风险与前提 |
| --- | --- | ---: | --- | --- |
| **方案 4A：WebP 资源包 + 合并 JSON 索引** | `assets/{servants,ces,icons,mystic-codes}`（570 MiB） | **-360 ~ -420 MiB**（降至 ~150–210 MiB，文件数从 20,321 降至 <100 或按需懒下载） | **中断上游增量补丁**：`commands/assets/download.rs` 校验上游整包 ZIP 的 SHA-256，`commands/assets/patches` 与 `assets-version.json` 依赖上游 `.png` 与单实体 `.json` 路径名 | 需维护独立自主资源构建管线（可与自主 Atlas CN + Chaldea 目录管线合并）；界面识别模板实际位于 `src-tauri/resources/servers/{cn,jp,shared}/templates`（不受 `assets/` 影响），但从者头像与助战礼装匹配若改为 WebP 须验证模板得分不回退 |
| **方案 4B：精简双平台 CV Runtime（单 FFmpeg + 剔除编码器）** | `mash-cv-runtime`（291 MiB） | **-80 ~ -110 MiB**（降至 ~180–210 MiB） | **中断上游 CDN 清单**：`runtime-manifest.json` 绑定 `mash.xiaotongx.com` 的双平台整包 SHA-256，须自建 GitHub Releases / R2 托管 `darwin-aarch64` + `windows-x86_64` 双平台包 | OpenCV 改用无 FFmpeg 轮子或仅保留解码器（Mash 仅做 H.264 解码，不需要 `libx265` / `libSvtAv1Enc` / `libaom` 等视频编码器，单编码库即占 25+ MiB），须在 macOS + Windows CI 双平台跑通冻结包冒烟测试 |
| **方案 4C：低风险本地可选清理（不破坏上游兼容）** | 用户可控清理入口 | 按需回收 | **100% 兼容上游** | 在「设置 → 资源管理」展示 `assets/`、`runtime/`、`debug/` 实占空间，提供「一键清空诊断缓存」与旧测试目录提示，零破坏风险 |

## 4. 推荐决策路径

- **若计划继续兼容上游资源包与 CV Runtime 更新**：保持当前 S3 成果（安装包已减 **70.9%**，启动已自动回收 **620 MiB** 残留压缩包），仅在需要时追加低风险的 **方案 4C**。
- **若计划全面走自主发行路线（接上自主 Atlas CN + Chaldea 离线数据管线）**：优先落地 **方案 4A（WebP + 按需头像缓存）** 一次性再砍掉 **~400 MiB** 磁盘与两万小文件，其次再评估 **方案 4B（无编码器单 FFmpeg Runtime）**。
