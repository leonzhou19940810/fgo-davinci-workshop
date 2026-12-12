# Reqable API key 自动导入

Reqable 3.3.9 及以上使用按 ADB 设备保存的访问令牌。普通抓包与「同步迦勒底」共享验证、私有存储和剪贴板接收底座，首次取得令牌的交互不同。

## 同步迦勒底：自动初始化

用户确认首次环境配置后，同步通过 `start_capture_preserving_game` 启动：

1. 已保存的令牌先调用状态接口验证，有效时直接复用，不打开令牌设置。
2. 缺少令牌、认证失败或 API 服务未开启时，临时建立 scrcpy 控制连接，由 UIAutomator 读取 Reqable 自身界面，找到 Settings → API Service 并确认已启用。
3. 进入 Manage Access Tokens，优先复用已有的 `Mash-Sync`。不存在时创建同名专用令牌，再点击该条目，让 Reqable 将令牌复制到模拟器剪贴板。Mash 不读写 Reqable 令牌数据库，也不修改 Data Masking 等无关设置。
4. 私有剪贴板连接接收候选值，确认 Reqable 在前台后，仅向当前设备经 ADB 转发的 `/capture/live/status` 验证。验证成功才按设备保存并继续抓包；令牌不会经由前端或电脑剪贴板传递。

导航使用实际界面标签与控件边界，支持当前英文界面及对应中文标签。未知页面、用户正在编辑其他内容、未接受的许可协议会保留现场并明确提示重试，不盲点、不覆盖输入、不代替用户接受协议。设置导航最多 120 秒，复制后的读取最多 30 秒，期间支持取消。

此入口不会启动、停止或重启 FGO；新登录响应由同步工作流等待用户正常登录取得。初始化访问令牌本身不调用抓包开始接口。设备互斥、仅捕获所选 FGO、开始后的活动状态验证与停止清理沿用原实现。

## 普通抓包：保留复制导入

原抓包页面点击「开始」时保持以下流程：

1. 读取当前 ADB 设备对应的已保存 key，通过 Reqable 状态接口验证；有效时直接复用。
2. 没有 key，或已保存的 key 认证失败时，建立临时 scrcpy 2.7 控制连接。页面提示用户在 Reqable 开启 API 服务、创建 API key 并点击「复制」。
3. 等待模拟器的剪贴板变化，忽略空文本、无关格式及重复的无效 key，并确认当前 Android 焦点窗口属于 Reqable。候选值只发送到当前设备经 ADB 转发的 Reqable 状态接口，用 Bearer 认证验证，不修改捕获状态。
4. 验证成功后关闭剪贴板连接，按设备保存 key，再继续原有抓包启动流程。启动、结果读取及停止请求均携带认证。

Reqable 3.3.5–3.3.8 保持原有无 key 流程。服务未开启、设备断开、存储失败等情况明确报错，不覆盖原有 key。普通抓包等待复制最多 120 秒，等待期间可以点击「停止」。

前台检查先查询 `dumpsys window displays`，缺少焦点字段时回退到完整 `dumpsys window`；不使用部分模拟器不提供焦点字段的 `dumpsys window windows`。两次查询仍无法取得焦点信息时明确报错，不将缺失字段当作「Reqable 不在前台」而静默丢弃 key。页面分别显示复制内容格式无效、Reqable 不在前台、正在验证以及认证失败等进度，均不包含 key 内容。

## 连接与存储

- 控制连接单独使用随机 scrcpy 会话、远端临时 JAR 和动态 ADB 转发端口，不启用视频、音频或 CV sidecar，不受触摸控制模式影响。
- 仅在上述等待窗口接收复制事件。key 验证成功、取消、超时或异常退出时关闭连接、回收子进程并移除本次转发及临时 JAR。
- 临时连接的 `clipboard_autosync=true` 只将模拟器复制事件发送给本次连接，不与电脑剪贴板同步，不注入复制、剪切或粘贴按键。
- key 存储在应用数据目录下的 `packet-capture/api-keys.json`，按 ADB serial 区分，使用现有私有临时文件及原子替换机制保存。这是本地配置文件存储，不是系统钥匙串加密存储。
- key 不包含在 Tauri 返回值、页面进度、抓包历史或日志中；Authorization 头标记为 sensitive，HTTP 错误不回显远端响应正文。

## 验证范围

Rust 测试覆盖剪贴板消息分片/边界、UTF-8、读取上限、版本边界、按设备持久化、复用有效 key、候选值验证、取消/超时/断开、Bearer 请求头以及抓包会话认证隔离。前端测试覆盖等待提示、成功后的取消订阅、停止及迟到事件隔离。

新增离线测试回放当前 Reqable 的脱敏 UIAutomator 样本，覆盖自动启用服务、创建专用令牌、复用现有令牌、避免误改 Data Masking、拒绝其他应用、取消、保留用户输入和许可协议不自动接受。只读预检的命令探针测试确认不会启动应用、提升 ADB 权限或修改配置；保留游戏的抓包入口测试确认不会启动或重启游戏，且不跳过捕获范围和取消清理。

2026-12-03 在 BlueStacks Air / Android 13 / Reqable 3.3.17 上的真实结果：用户自行处理许可协议后，ADB 已完成启用 API Service、创建 `Mash-Sync`；Rust 自动初始化 helper 随后实测复用该令牌、通过状态接口认证并保存到权限为 `0600` 的独立本地测试文件。该实测未开始抓包、未操作 FGO。首次创建的自动 helper 路径以实际界面样本回放验证，尚未以删除真实令牌后重建的方式重测。普通抓包的手动复制入口没有重跑；完整账户捕获与导入验收单独记录在本地开发验收文档。

设备验证测试 `initialize_api_on_authorized_device_without_starting_capture` 默认忽略，仅在已获首次配置授权且显式提供 `MASH_API_SETUP_DEVICE`、`MASH_API_KEY_STORE` 时运行；它不会打印令牌或请求开始抓包。当前模拟器 `windows` 查询缺少 `mCurrentFocus`，已确认 `displays` 查询可取得 Reqable 焦点信息。

协议参考：[scrcpy 2.7](https://github.com/Genymobile/scrcpy/tree/v2.7/server/src/main/java/com/genymobile/scrcpy/control)、[Reqable 官方 API 客户端](https://github.com/reqable/reqable-mcp-server/blob/main/lib/api/client.dart)。
