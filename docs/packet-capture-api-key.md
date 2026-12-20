# Reqable API key 自动导入

Reqable 3.3.9 及以上使用按 ADB 设备保存的访问令牌。普通抓包与「同步迦勒底」共享验证、私有存储和剪贴板接收底座，首次取得令牌的交互不同。

## 同步迦勒底：自动初始化（含手动回退）

用户确认首次环境配置后，同步通过 `start_capture_preserving_game` 启动：

1. 已保存的令牌先调用状态接口验证，有效时直接复用，不打开令牌设置。
2. 缺少令牌、认证失败或 API 服务未开启时，临时建立 scrcpy 控制连接，由 UIAutomator 读取 Reqable 自身界面，找到设置页中的 API 服务开关（支持英文 `API Service`、简体中文无空格 `API服务` 与繁体中文 `API服務`）并确认已启用。
3. 进入访问令牌管理页（`Manage Access Tokens` / `管理访问令牌` / `管理存取權杖`），优先复用已有的 `Mash-Sync`。不存在时创建同名专用令牌。自动配置开始时和每次点击、滑动、输入名称前核对 Reqable 的顶层显示屏，副屏命令带 `input -d <屏号>`。焦点变化或无法确认屏号时停止自动输入并转手动授权。优先点击该行唯一的中英文复制按钮，无独立按钮且条目可点击时点条目。重名或无法定位复制控件时转手动授权，不重复创建。不读写 Reqable 令牌数据库，也不修改 `Data Masking` / `数据脱敏` 等无关设置。
4. 私有剪贴板连接接收候选值，确认 Reqable 在前台后，仅向当前设备经 ADB 转发的 `/capture/live/status` 验证。验证成功后再调用 `store.save()` 按设备原子保存并继续抓包；自动初始化成功路径下，令牌不会经由前端或电脑剪贴板传递。`store.save()` 写盘失败直接报错，不进入手动回退。
5. 若自动配置遇到未知界面、控件变动、剪贴板读取超时等非协议/非取消错误，不再直接中断同步，而是自动回退到共享的 `authorize_interactive`（`AuthorizationStore`）：后端继续监听模拟器剪贴板，同时「同步迦勒底」页面通过 `get_packet_capture_authorization` 弹出手动输入弹窗，用户可在模拟器内手动开启「API服务」并复制令牌，或通过既有 `submit_packet_capture_api_key` IPC 直接提交 API key。取消同步、切换配置或同步结束时，前端按请求代次与序号立即失效并忽略迟到回包，后端随即清除临时授权会话并拒绝过期 UUID。

导航使用去空白、大小写无关的实际界面标签及 `ScrollView` 容器边界（标题栏严格排除滚动区内容，开关与滚动手势约束在容器范围内，半屏裁切时采用小幅轻推滚动），覆盖英文、简体中文、繁体中文以及横屏/居中窄列布局。遇到未接受的许可协议（`License Agreement` / `许可协议` / `用户许可协议` / `用户协议` 及繁体对应标题）返回强类型错误并 fail-closed 中止，不盲点、不覆盖用户输入、不代替用户接受协议、不转入手动输入。设置导航最多 120 秒，复制后的自动读取最多 30 秒，手动回退等待最多 120 秒，期间均支持立即取消。

此入口不会启动、停止或重启 FGO；新登录响应由同步工作流等待用户正常登录取得。初始化访问令牌本身不调用抓包开始接口。设备互斥、仅捕获所选 FGO、开始后的活动状态验证与停止清理沿用原实现。

## 普通抓包：保留复制导入

原抓包页面点击「开始」时保持以下流程：

1. 读取当前 ADB 设备对应的已保存 key，通过 Reqable 状态接口验证；有效时直接复用。
2. 没有 key，或已保存的 key 认证失败时，建立临时 scrcpy 2.7 控制连接。页面提示用户在 Reqable 开启 API 服务、创建 API key 并点击「复制」。
3. 定时读取模拟器当前剪贴板，核对 Reqable 前台焦点。空文本不改变提示，非空无效内容提示格式错误，未在前台时提示切回 Reqable。同一自动候选值 3 秒内不重复验证。候选值只发送到当前设备经 ADB 转发的 Reqable 状态接口，用 Bearer 认证验证，不修改捕获状态。
4. 验证成功后关闭剪贴板连接，按设备保存 key，再继续原有抓包启动流程。启动、结果读取及停止请求均携带认证。

Reqable 3.3.5–3.3.8 保持原有无 key 流程。服务未开启、设备断开、存储失败等情况明确报错，不覆盖原有 key。普通抓包等待复制最多 120 秒，等待期间可以点击「停止」。

前台检查先查询 `dumpsys window displays`，缺少焦点字段时回退到完整 `dumpsys window`；不使用部分模拟器不提供焦点字段的 `dumpsys window windows`。多标签时按 `mTopFocusedDisplayId` 核对顶层显示屏的当前窗口。两次查询仍无法取得焦点信息时明确报错，不将缺失字段当作「Reqable 不在前台」而静默丢弃 key。交互授权弹窗通过请求状态显示复制内容格式无效、Reqable 不在前台、正在验证以及认证失败等进度，均不包含 key 内容。剪贴板返回后，后端在同一把会话锁内核对请求 ID、取消状态并选取待验证的 key。已经接收的手动输入优先，进入验证后拒绝重复提交。

## 连接与存储

- 控制连接单独使用随机 scrcpy 会话、远端临时 JAR 和动态 ADB 转发端口，不启用视频、音频或 CV sidecar，不受触摸控制模式影响。
- 仅在上述等待窗口读取模拟器剪贴板。key 验证成功、取消、超时或异常退出时关闭连接、回收子进程并移除本次转发及临时 JAR。
- 临时连接使用 `clipboard_autosync=false`，通过 scrcpy 2.7 的 `GET_CLIPBOARD`（`[8, 0]`）主动读取，收发期间核对前台。不自动同步电脑剪贴板，不注入复制、剪切或粘贴按键。手动输入框支持在自动验证期间粘贴草稿，待验证结束后再提交。
- key 存储在应用数据目录下的 `packet-capture/api-keys.json`，按 ADB serial 区分，使用现有私有临时文件及原子替换机制保存。这是本地配置文件存储，不是系统钥匙串加密存储。
- key 不包含在 Tauri 返回值、页面进度、抓包历史或日志中；Authorization 头标记为 sensitive，HTTP 错误不回显远端响应正文。

## 验证范围

Rust 测试覆盖剪贴板消息分片/边界、UTF-8、读取上限、版本边界、按设备持久化、复用有效 key、候选值验证、取消/超时/断开、Bearer 请求头以及抓包会话认证隔离。前端测试覆盖等待提示、成功后的取消订阅、停止及迟到事件隔离。

新增离线测试回放当前 Reqable 的脱敏 UIAutomator 样本，覆盖自动启用服务、创建专用令牌、复用现有令牌、避免误改 Data Masking、拒绝其他应用、取消、保留用户输入和许可协议不自动接受。只读预检的命令探针测试确认不会启动应用、提升 ADB 权限或修改配置；保留游戏的抓包入口测试确认不会启动或重启游戏，且不跳过捕获范围和取消清理。

2026-12-03 在 BlueStacks Air / Android 13 / Reqable 3.3.17（英文界面）与 2026-12-14 在同机 Reqable 3.3.17（简体中文界面，冷关闭 `API服务` 开关后从「调试」首页出发）均已通过 `initialize_api_on_authorized_device_without_starting_capture` 实测：自动打开侧边栏 → 进入「设置」 → 滚动定位无空格「API服务」并开启开关 → 进入「管理访问令牌」 → 复制 `Mash-Sync` → 通过状态接口认证并保存到权限为 `0600` 的独立测试文件。实测未开始抓包、未操作 FGO。新增脱敏简体/繁体中文真实 UIAutomator 样本与横屏居中列、顶部/底部裁切、协议 fail-closed 及自动失败转手动回退的前后端回归测试。

设备验证测试 `initialize_api_on_authorized_device_without_starting_capture` 默认忽略，仅在已获首次配置授权且显式提供 `MASH_API_SETUP_DEVICE`、`MASH_API_KEY_STORE` 时运行；它不会打印令牌或请求开始抓包。当前模拟器 `windows` 查询缺少 `mCurrentFocus`，已确认 `displays` 查询可取得 Reqable 焦点信息。

协议参考：[scrcpy 2.7](https://github.com/Genymobile/scrcpy/tree/v2.7/server/src/main/java/com/genymobile/scrcpy/control)、[Reqable 官方 API 客户端](https://github.com/reqable/reqable-mcp-server/blob/main/lib/api/client.dart)。
