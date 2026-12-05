# Rust 后端绞杀者迁移计划

本文规定如何把 ALEMBIC 的 Python 后端逐步替换为 Rust，同时保持 Electron + Vue 前端与全部对外契约不变。它依据当前源码编写；第 9 节记录了每条结论的依据；其中 9.2 列出的仍未核实，不当作事实使用。

## 0. 项目现状与目标状态

### 0.1 现状（决定迁移期可以省略什么）

项目目前处于开发阶段：**只有作者一人使用，还没有对外发布过任何版本，没有第三方插件**。据此，迁移期可以明确不做：

- 面向已安装用户的升级/降级/回退演练——因为不存在已发布版本，没有旧数据要救。
- Rust 侧的旧格式迁移逻辑。作者本机的 `%APPDATA%\Alembic\data` 已核对为当前格式（`workspace.json`、`preferences.json`、`prompts.json`、`models.json` 都是新版结构，`preferences.custom_system_prompt` 为空），`workspace.json` 旧的 `current/recent` 格式、`custom_system_prompt` 一次性迁移、`SMART_AGENT_*` 旧别名、会话缺字段兼容都不会触发。**第一个对外版本就是基线**，不需要为它之前的历史兜底。
- 为不存在的插件生态保留兼容层（见 0.3）。

### 0.2 目标状态（决定发布前必须补齐什么）

**目标是把 ALEMBIC 做成一个可分发的产品**，不是只在本机跑通的开发件。所以迁移不是终点，它是“让分发物从 Python 解释器 + PyInstaller 目录变成一个自包含二进制”的手段。

由此，以下内容**不因当前没有用户而删除，只是推迟到发布前**，集中在第 8.2 节「发布前检查清单」逐项验收：

| 关注点 | 迁移期 | 发布前 |
| --- | --- | --- |
| 数据格式 | 只需 Python 能读、前端行为一致 | 成为**对外契约**：跨版本向后兼容，新增字段只能可选，不得破坏性改名 |
| 升级/降级 | 不需要 | 从 v1 升到 v2 必须保留用户数据；降级只保证读旧数据 |
| 安装/卸载 | 不改打包 | NSIS 安装、覆盖升级、卸载（含删除数据选项）必须跑通 |
| 契约版本 | `/api/health` 追加字段即可 | `contract_version` 不匹配时外壳给出明确提示，而不是静默降级 |
| 签名 | 不需要 | 核心二进制与安装包签名；未签名会触发 SmartScreen 警告，需要说明 |
| 安全边界 | **现在就要求**（单写者、失败关闭、沙盒不降级、密钥不回显、审批无超时） | 同左，并作为发布门禁复查 |

### 0.3 由此产生的三个决定

1. **原生 Python 插件能力移除，扩展面只保留 MCP 与 Skills。** 理由不是“反正没人用”，而是：分发一个 Rust 单二进制时，任何进程内 Python 执行路径都会把 Python 重新拉回安装包，使“不再携带解释器”这个目标失效。作者本机 `extensions/tools` 为空（9.1 第 6 条），此时移除零成本；对外发布时 MCP 与 Skills 已是完整的扩展面。
2. **不实现旧数据迁移，但第一个发布版本之后立刻进入兼容模式。** 即：迁移期写出的格式可以不考虑更早的版本（没有更早版本），但**发布后的每一次格式变更都要能读回上一版数据**，并在 `version` 字段上体现。
3. **保留 Python 路径可随时回退。** 迁移要持续很长时间，作者每天还要用这个工具；这是开发期手段，不是对用户的发布承诺。

### 0.4 尚未决定的分发范围

「可分发」有两层含义，本文没有替你决定，需要你在 S10 之前明确：

1. **只发给 Windows x64 用户**（现状）：安装包、签名的对象都只有 `win-x64`，沙盒继续只做 `alembic-sandbox-win`。工作量最小。
2. **也要 macOS / Linux**：会显著扩大范围。当前 POSIX 原生沙盒后端**尚未实现**（没有可用沙盒时命令工具一律 `sandbox_unavailable`，这是仓库既有约定，不是迁移引入的）；要么先接受“macOS/Linux 上不能执行命令”，要么把 POSIX 沙盒（`sandbox-exec` / `seccomp` / Landlock）也纳入计划。打包也要从 NSIS 扩到 dmg / AppImage。

本文按第 1 层写；选第 2 层时，需要新增阶段并把 S7 的沙盒范围拆成 win / posix 两条，回到本节修订。

### 0.5 什么时候回来修订本文

开始对外发布、或出现第二个使用者时，把 0.2 的表格与第 8.2 节从“计划”提升为“已完成”，并在每份发布说明里记录数据格式与 `contract_version` 的变化。决定分发平台范围时，先修订 0.4。

## 1. 目标与原则

### 目标

- **产出一个可分发的产品**：最终后端是一个 Rust 二进制，安装包不再携带 Python 解释器与 PyInstaller 产物，用户机器上不需要预装 Python。
- 迁移过程中任何时刻开发环境都能构建、运行，并能把单条路由切回 Python。
- 迁移完成时同时满足第 8.2 节的发布前清单：可安装、可升级、可卸载、数据跨版本兼容、契约版本可校验。
- 前端 `frontend/` 原则上不因后端迁移而改动。只有两处例外，且都是独立的、可先行的改动：目录选择改由 Electron 提供（S4），以及删除插件设置入口（S10）。
- Electron 外壳只在进程定位与打包校验处变动；改 TypeScript 是另一条独立的线（第 7 节）。

### 原则

1. **路由级接管**：Rust 在最前面，已迁移的路由由 Rust 处理，其余原样转发给 Python。迁移就是把一条路由从“转发”改为“自己处理”。
2. **单写者**：任何一份持久化数据在任意时刻只有一个进程写。所有权按“数据文件”划分，不按路由划分。
3. **契约先行**：先把 Python 当前行为录成 golden fixture，再写 Rust，用差分测试证明等价。
4. **先读后写，先边缘后核心**：无状态与单文件配置先行；Agent 循环、沙盒、子代理最后。
5. **失败关闭**：沿用仓库既有约定。沙盒不可用返回 `sandbox_unavailable`，审批通道异常按拒绝，不得因为迁移引入“出错就放行”的分支。
6. **不夹带功能**：迁移期间不新增产品能力，不重构接口字段。

### 非目标

- 不重写前端与交互。
- 不改变会话与配置文件对用户的含义。
- 不在本计划内实现 macOS / Linux 支持（见 0.4；选第 2 层时需另开阶段）。
- 不处理 `runtimes/win32-x64`（提供给用户命令的 Python/Node/pnpm），它与后端实现语言无关；是否随包分发在 8.2 单独决策。
- 迁移期间不要求 Rust 输出与 Python 逐字节相同，只要求 Python 能读、前端行为一致（见 5.3）；发布后按 5.3 发布期条款保证跨版本兼容。

## 2. 现状基线（已对照源码）

### 2.1 进程契约

- 桌面外壳 `desktop/main.js` 的 `startBackend()` 生成随机 token，以环境变量 `ALEMBIC_TOKEN`、`ALEMBIC_PORT=0`、`ALEMBIC_PORT_FILE=<runtimeDir>/sidecar.json` 启动后端，等待端口文件出现后再加载页面；后端日志写 `<runtimeDir>/backend.log`。
- `web/__main__.py`：绑定 `settings.web_host`，向 stdout 打印 `ALEMBIC_PORT=<port>`，端口文件内容为 `{"port": <int>, "url": "http://<host>:<port>"}`。`SMART_AGENT_*` 是旧别名。
- `desktop/main.js` 通过 `taskkill /pid <pid> /T /F` 结束后端进程树，所以**后端自己拉起的子进程会随之结束**。
- 后端定位：`ALEMBIC_BACKEND` 显式指定 → 本地构建 `dist/alembic-backend/alembic-backend.exe` → 安装包 `resources/backend/alembic-backend.exe`。
- `desktop/frontend-server.js` 提供 `frontend/dist`，把 `/api` 反代到后端（直接 `pipe`，SSE 不缓冲，浏览器断开时同时销毁上游连接），并在 `/?token=` 时写 `sa_token` HttpOnly Cookie。

### 2.2 鉴权与跨域（`web/auth.py`、`web/server.py`）

- 仅在设置了 token 时启用；未设置则“本机打开即用”。
- 接受 Cookie `sa_token` 或 `Authorization: Bearer <token>`，用常量时间比较。
- 豁免：`OPTIONS` 与 `/api/health`。
- 未授权：`/api/*` 返回 `401 {"detail": "未授权"}`，其他路径返回纯文本。
- CORS 中间件在最外层（后于 auth 加入），因此 401 与预检也带 CORS 头；来源取自 `settings.cors_origins`，`allow_credentials=True`。

### 2.3 接口面

- **路由（已用运行时 `app.routes` 实测核对）**：共 73 条，其中 68 条在 `/api` 下、每条只有一个方法；其余 5 条是 `GET /`、`/docs`、`/redoc`、`/openapi.json`、`/docs/oauth2-redirect`（后四条由 FastAPI 自动生成）。分组：`health`、`bootstrap`、`providers*`、`tools*`、`preferences`、`prompts*`、`roles*`、`role-chat`、`permissions`、`workspaces*`、`workspace/*`、`sessions*`、`chat`、`approvals*`、`questions/*`、`processes*`、`subagents*`、`extensions*`、`sandbox/status`。
- **工具清单（实测）**：`len(TOOL_SPECS) == 41`。默认关闭的有 `praise_subagent`、`get_weather`、`mock_data`；延迟暴露（`defer=True`）的有 11 个：`read_document`、`read_image`、`download_file`、`list_processes`、`read_process_logs`、`wait_process`、`git_status`、`git_diff`、`git_commit`、`get_weather`、`mock_data`。完整名单以运行时导出为准，不在文档里复制第二份。
- **SSE 共四条**（`StreamingResponse` 四处）：`POST /api/chat`、`POST /api/role-chat`、`GET /api/processes/events`、`GET /api/subagents/events`。
- `GET /api/health` 返回 `{ok, model, time}`，其中 `model` 来自 Python 的模型配置，所以健康检查不是无状态的。
- `GET /api/bootstrap` 是聚合接口：供应商、工具、工作区、会话摘要、偏好、沙盒状态、可用终端一次返回；它还会在读取时写盘（`ensure_saved()`、`_restore_workspaces_from_sessions`）。

### 2.4 持久化

- `config/store.py` 的 `_JsonFile`：**已改为按文件 `(mtime_ns, size)` 判断是否重读**（见 5.1）。改动前是“读过一次就永远用内存那份”，那样 Python 会看不到 Rust 刚写入的值。写入始终走 `*.tmp` + `os.replace`，读者只会看到完整文件。
- 解析失败或根不是对象时静默使用默认值；读取后会做归一化（如 `_normalize_preferences`）。校验失败会抛出带中文提示的错误（如 `theme 只能是 light / dark / system`），这些 `detail` 文本属于接口契约。
- 会话由 `agents/context.py` 的 `SessionStore` 写 `memory/<session>.json`，同样用 `*.tmp` + `os.replace`。会话文件由正在跑对话的那个进程写。

### 2.5 规模（行数，仅作工作量参考）

| 区域 | 行数 | 说明 |
| --- | --- | --- |
| `web/` | 约 2300 | `server.py` 一个文件 1879 行 |
| `config/` | 约 2100 | `store.py` 1635 行，含全部配置存储 |
| `agents/` | 约 7800 | `context.py` 1651、`subagents/manager.py` 1325、模型协议适配 ~1300 |
| `tools/` | 约 13400 | 41 个工具；`readonly_policy.py` 1655、`time.py` 1136、`files.py` 1029、`fetch.py` 929；沙盒 `windows_acl.py` 1163 |
| `extensions/` | 约 1200 | MCP、Skills、插件 |
| `prompts/` | 约 1000 | |
| `tests/` | 70 个 `*_test.py` | 全部离线 |
| `desktop/` | 约 1750 | `main.js` 1371 行 |

## 3. 目标架构

### 3.1 过渡期（本计划绝大部分时间处于这个形态）

```text
Electron main
  ├─ frontend-server（静态资源 + /api 反代 + Cookie）  ── 不变
  └─ spawn alembic-core.exe                            ── 外壳看到的“后端”
        ├─ Rust 网关：鉴权、CORS、路由表
        │     ├─ 已迁移路由 → Rust 自己处理
        │     └─ 其余请求   → 带内部 token 流式转发给 Python
        └─ spawn alembic-backend.exe（Python，仅监听回环、仅接受内部 token）
```

要点：

- **Rust 拉起 Python，而不是 Electron 拉起两个。** 理由：Electron 只认一个“后端”、一个端口文件、一条退出路径；`taskkill /T` 已能连带结束子进程；`desktop/main.js` 几乎不用改。（这与我此前口头倾向的“Electron 拉两个”不同，以此处为准。）
- Rust 为 Python 生成独立的内部 token，转发时以 `Authorization: Bearer` 附带；外部 token 只在 Rust 层校验。这样 Python 只有 Rust 能访问，端口被别的本地进程发现也无法直接调用。
- Python 沿用现有契约启动：`ALEMBIC_PORT=0`、`ALEMBIC_PORT_FILE=<另一个文件>`，Rust 读端口文件。无需改 Python 的启动代码。
- 开发模式：`ALEMBIC_UPSTREAM_URL` 指向已运行的 Python（如 `scripts/dev.ps1` 起的 8000 端口）时，Rust 不再拉起 Python。

### 3.2 终态（即对外发布形态）

Python 与转发层都删除，`alembic-core.exe` 单进程；Electron 与 Vue 不变。核心中不保留任何 Python 执行路径，原生插件能力按 S10 直接移除，扩展只保留 MCP 与 Skills。

发布物是「Electron 外壳 + `alembic-core.exe` + `frontend/dist`」，用户机器上不需要 Python；安装/升级/卸载与数据兼容按第 8.2 节的清单验收。

### 3.3 Cargo 工作区

只建当前阶段需要的 crate，不预建空壳：

```text
Cargo.toml            # 虚拟工作区；workspace.dependencies；workspace.lints
rust-toolchain.toml
crates/
  alembic-core/       # bin：启动、装配、端口文件、拉起 Python
  alembic-server/     # lib：axum 路由、鉴权、CORS、SSE、转发层
  alembic-config/     # lib：环境变量与路径（对齐 config/settings.py 与 ALEMBIC_HOME 规则）
  alembic-proto/      # lib：接口类型（serde）
```

后续按阶段增加：`alembic-store`（配置存储）、`alembic-session`、`alembic-tools`、`alembic-policy`、`alembic-llm`、`alembic-agent`、`alembic-sandbox-win`、`alembic-subagents`、`alembic-ext`。`alembic-server` 与 bin 分开，便于集成测试直接起服务而不拉进程。

约定：

- `[workspace.lints]` 开启 clippy 警告并设 `unsafe_code = "forbid"`；仅 `alembic-sandbox-win` 单独放开，把 unsafe 限制在一个 crate。
- release profile：`lto = "thin"`、`codegen-units = 1`、`panic = "abort"`、`strip = true`。
- `target/` 加入 `.gitignore`。
- 验证命令：`cargo fmt --check`、`cargo clippy --workspace -- -D warnings`、`cargo test --workspace`。

## 4. 路由所有权表

迁移进度看板放在本文第 10 节。规则：

- 每条路由只有一个“所有者”：`py`（转发）或 `rust`（自处理）。
- 所有权表在代码里是一张显式的路由表；环境变量 `ALEMBIC_FORCE_PY=<路由或分组,...>` 可把指定路由强制转回 Python，用于回退与影子对比。
- Python 侧的对应路由代码在迁移后保留到该路由在日常使用中稳定为止（由作者判断），再删除；删除前确认 `ALEMBIC_FORCE_PY` 不再需要。

数据文件所有权单独成表，与路由表同步翻转：

| 数据 | 初始所有者 | 翻转条件 |
| --- | --- | --- |
| `preferences.json` 等配置文件 | Python | 对应读写路由全部迁到 Rust，且 Python 已具备外部变更感知（5.1）；`tools.json` 例外，见下行 |
| `tools.json` | Python | 工具清单（`TOOL_SPECS`）随 Agent 循环在 S8 一起迁移，避免清单出现两份 |
| `workspace.json` | Python | S4 只迁读；写权随 `bootstrap` 在 S8 一起翻转 |
| `memory/<session>.json` | Python | 会话写入随 Agent 循环在 S8 整体翻转 |
| `memory/roles/**` | Python | 角色对话随 `/api/role-chat` 迁移 |

## 5. 通用机制

### 5.1 Python 侧前置改动：外部变更感知（已实现）

一旦某个配置文件的写权交给 Rust，Python 的 Agent 运行时仍会读它（模型、工具、权限、偏好都在对话中被读取）。改动前 `_JsonFile` 读过一次就永不失效，会一直读到旧值；一旦翻转写权就会出现“设置保存了但不生效”。所以这一步必须在 S2 之前完成。

**实现（`config/store.py` 的 `_JsonFile`）**

- `load` 先取文件 `(st_mtime_ns, st_size)` 作为戳记，与缓存戳记不一致就重读；缺失文件回落到 `default`，与改动前一致。
- `save` 成功后刷新戳记并清除 `dirty`；写盘失败（只读目录）时置 `dirty`，之后 `load` 继续用内存态，不拿磁盘旧内容覆盖它。这样“只读安装目录”这条老行为没有回归。
- **重读失败时保留上一次的好缓存**（这条是加固，不是可选项）：读不到（另一个进程正在 `os.replace`，Windows 共享冲突）时返回旧缓存、不推进戳记，下次重试；内容坏掉（含非 UTF-8）时返回旧缓存并推进戳记，避免反复读同一份坏内容。否则一次瞬时读失败就会把供应商、偏好、工具设置静默重置成默认值。
- 覆盖的存储共六个，全部走 `_JsonFile`：`ModelStore`、`ToolStore`、`WorkspaceStore`、`PreferencesStore`、`PromptStore`，以及 `RoleStore`（`config/roles.py` 从这里 import `_JsonFile`）。改一处即全部生效。
- 已知限制：判据是时间戳 + 大小；NTFS 上精度足够，若数据目录落到时间戳很粗的文件系统（部分网络盘），同一长度、同一时刻的两次改写可能漏检。

**实测成本**（本机，`stat` 走 Windows 文件系统并受杀软影响，38 µs/次）

| 接口 | 每次请求的 `load` 次数 | 戳记开销 | 占该接口耗时 |
| --- | --- | --- | --- |
| `/api/bootstrap`（最重） | 19 | 0.73 ms | 4.2% |
| `/api/providers` | 7 | 0.27 ms | 5.3% |
| `/api/tools` | 2 | 0.08 ms | 0.8% |
| `/api/preferences`、`/api/prompts`、`/api/roles`、`/api/health` | ≤2 | ≤0.08 ms | ≤1.5% |
| `/api/sessions` | 0 | 0 | 0% |

结论：最坏情况每个请求多 0.7 ms，典型不到 0.1 ms，相对一轮模型请求（秒级）可忽略。**单进程自用阶段功能上没有任何变化**——本进程写入会同时更新缓存与戳记，`load` 仍然命中缓存；只有另一个进程写文件时才触发重读。

**测试**：`tests/json_file_test.py`，10 个用例覆盖外部改写、外部删除、同长度改写、缺失文件后出现、返回副本、保存后命中缓存、非法 JSON 回落再恢复、读失败保留好缓存、外部写坏内容保留好缓存、写盘失败保留内存态。全量 `823` 个用例通过（3 skipped）。

**未受影响的存储**

- `PermissionRulesStore` 每次 `get()` 都直接读盘、无缓存；`SessionStore` 同样每次读盘（9.1 第 2 条）。
- `ExtensionManager` 在构造时读一次 `extensions.json`，之后只靠自己的 `refresh()` 与 `_save()`。扩展配置不能在 S2 之前交给 Rust，要放到 S10 与扩展一并迁移。

### 5.2 转发层要求

- 流式转发请求体与响应体，不整体缓冲；SSE 的 `: connected` 注释行与分帧原样透传。
- 不设总超时、不设读超时：审批等待没有超时，`/api/chat` 可持续很久。
- 客户端断开时立即丢弃上游响应，使 Python 侧感知断流（与 `frontend-server.js` 的 `res.on("close", upstream.destroy)` 等价）。
- 逐跳头（`connection`、`keep-alive`、`transfer-encoding`、`upgrade`、`proxy-*` 等）两个方向都剥离，规则对齐 `desktop/frontend-server.js` 的 `HOP_BY_HOP`。
- 不压缩响应。
- Rust 是最外层：自己做 CORS，并**剥离上游的 `Access-Control-*` 头**，避免与 Python 的 CORS 中间件重复。
- 层次顺序与 Python 一致：CORS 最外层 → 鉴权 → 路由。`OPTIONS` 与 `/api/health` 豁免；401 响应带 CORS 头。
- 未设置 `ALEMBIC_TOKEN` 时不启用鉴权，保持 `python -m web` 的开箱即用行为。
- 非 `/api` 路径同样转发（保留 `/` 的 API 描述与手动模式的行为）。

### 5.3 数据兼容

分两段，分界线是「Python 退役 / 第一个对外版本发布」。

**迁移期（Python 仍在）**

- Rust 写出的 JSON 必须能被 Python 读回并通过其归一化；格式与 Python 一致：UTF-8、`ensure_ascii=false`、2 空格缩进。
- Rust 不得引入 Python 读不了的新字段结构；新增字段只能是可选的。
- 读取时未知字段原样保留，往返不丢字段。
- 写入统一 `*.tmp` + 原子替换；写盘失败不要静默吞掉：Rust 版应把错误返回给调用方（Python 现状是保留内存态并继续，这是只读安装目录时代留下的行为，当前没有这个场景，作为已知差异登记）。

**发布期（Python 退役之后）**

数据文件从内部实现细节变成**对外契约**，因为用户数据在升级时必须活下来：

- 每个文件保留 `version` 字段作为格式版本；读取时按版本做向前兼容（读旧写新），不要靠“猜字段是否存在”。
- 只增不改：新增字段必须可选、且缺省时有明确默认值；不重命名、不改变既有字段的类型与语义。
- 破坏性变更必须带迁移函数，并在同一版本内把旧文件升级到新格式；不允许“让用户删配置重来”。
- 会话文件同理：`messages` / `display_messages` 里的消息体是 LangChain `messages_to_dict` 形状，字段集可能随历史变化，读取时必须容忍未知与缺失字段（S5 已要求把它当 `serde_json::Value` 处理，不要建强类型）。
- 每个发布版本在发布说明里记录：数据格式版本、`contract_version`、是否需要迁移。

### 5.4 契约测试

- 录制器：对 Python 后端在隔离数据目录上执行一组请求，保存请求、状态码、响应体、SSE 帧序列，作为 golden fixture（存放 `tests/contract/`）。
- 回放：同一请求打 Rust，按字段归一化后比对；时间戳、随机 ID 在归一化时忽略；`detail` 错误文案逐字比对。
- 每条迁移路由合入前，fixture 必须覆盖：成功、校验失败、未授权、资源不存在。
- 写路由的比对在隔离数据目录上进行，两个后端各用独立副本，禁止共享同一目录并发写。
- Python 的 `tests/*_test.py`：模块仍在 Python 时继续作为判据；模块迁走后，对应用例要么转成针对 HTTP 契约的黑盒测试，要么随模块删除，并在 PR 说明去向。
- 发布前额外要求：每个数据文件各留一份“上一版格式”的 fixture，用于验证新版本仍能读取（对应 5.3 的发布期条款）。

## 6. 阶段计划

每个阶段以“退出条件”为门禁。阶段之间可以并行的只有互不共享数据文件的部分。

### S0 契约冻结与 Python 前置改动

范围：

- 路由清单（方法、路径、请求/响应字段、状态码、错误 `detail`）与四条 SSE 的事件清单，由源码派生并存档。
- 录制器与首批 fixture（`health`、`preferences`、`prompts`、`roles`）。
- 实现 5.1 的外部变更感知，并补测试。（**已完成**：`config/store.py` 的 `_JsonFile` + `tests/json_file_test.py` 10 个用例，全量 823 用例通过）
- 清零 9.2 的未决项，结论写回本文。需要实际运行才能确认的项（路由与工具清单已用第 12 节的探针闭合；剩下打包 501、`reqwest` 行为差异、启动延迟基线）要在不受沙盒管道限制的终端里执行。
- 建立基线：冷启动时间、空闲内存、`/api/bootstrap` 延迟。数值入库，不写排期。安装包体积只在 S10 之后对比一次，不作过程指标。

退出条件：fixture 在 Python 上可稳定复现；5.1 的测试通过；9.2 清零。

### S1 Rust 网关，零路由接管

范围：

- 工作区骨架（3.3）、进程契约（端口文件、`ALEMBIC_PORT=` 输出、token）、拉起并监督 Python、内部 token、5.2 的全部转发要求。
- `/api/health`：转发上游结果，并**追加** `core_version` 与 `contract_version` 字段（追加字段对前端兼容）。上游尚未就绪时返回 503（前端对启动期 502/503/504 已有重试）。
- 拉起 Python 的方式（依据 9.1 第 9 条）：stdout/stderr 重定向到文件而不是管道；显式覆盖 `ALEMBIC_TOKEN`、`ALEMBIC_PORT`、`ALEMBIC_PORT_FILE`；用 Windows Job Object（`KILL_ON_JOB_CLOSE`）把 Python 绑到 Rust 进程，Rust 被强杀时不留孤儿进程。
- 日志写 `%LOCALAPPDATA%\Alembic` 下的运行日志目录，Authorization 与密钥字段脱敏。
- Electron：`resolveBackend()` 增加 `alembic-core.exe` 的定位，`ALEMBIC_BACKEND` 仍可显式覆盖。
- 打包：迁移期见第 8.1 节，发布前见第 8.2 节。

退出条件：所有功能经由 Rust 转发后行为与直连 Python 一致，包括取消生成、审批、提问、三条以外的第四条 SSE；手动验证“停止生成”时 Python 侧确实收到断流；终止 Electron 后无遗留 Python 进程。**这一阶段没有任何业务逻辑迁移，却是后面全部阶段的地基，必须单独合入并在日常使用中确认稳定后再继续。**

### S2 单文件配置存储

顺序：`preferences` → `prompts` → `roles`（不含角色会话）→ `permissions`。

**`tools.json` 不在这里迁。** `ToolStore` 的 `state()` 与 `update()` 都直接遍历 `tools/registry.py` 的 `TOOL_SPECS`（工具名、`default_enabled`、`fields` 的 key 与默认值）并处理 `LEGACY_TOOL_GROUPS` 别名，提前搬到 Rust 会让工具清单出现第二份，违反 AGENTS.md「工具清单只有一处」的约定。它要等工具清单本身迁过去（S8），详见那一节。

每个存储一次翻转：Rust 同时接管读写路由与文件写权；Python 通过 5.1 感知变更。重点：

- 校验与归一化逻辑逐条对照 `config/store.py` / `config/permission_rules.py` / `config/roles.py`，`detail` 文案一致。
- `permissions` 要保持“工作区 `.alembic/permissions.json` 只读取 deny / ask”的规则。
- 不实现 `custom_system_prompt` 的旧版迁移（`PromptStore.migrate_legacy`）：作者数据里该字段为空，且 `prompts.json` 已存在，该逻辑在本机永远不会触发。该字段在 `preferences.json` 里仍要原样读写保留，不能丢。

退出条件：每个存储的 fixture 与往返测试（Python 写 → Rust 读 → Rust 写 → Python 读）通过；用作者当前的数据目录副本启动无需手工修改。

### S3 供应商与模型

- `providers*` 路由，包括 `POST /api/providers/fetch`（向上游拉模型列表，涉及外网与密钥）。
- 密钥语义严格保持：永不回显（`value=""` + `value_set` + `hint`），空值保持原值，清空走 `clear`。
- 日志与错误信息不得带出密钥。

退出条件：密钥相关的回归用例通过；`models.json` 往返无字段丢失。

### S4 工作区与文件浏览（只读）

**本阶段只接管读路径。** 原因是单写者约束：`workspace.json` 在 Python 一侧有两个写入口——`POST/PATCH/DELETE/activate` 路由，以及 `GET /api/bootstrap` 里的 `_restore_workspaces_from_sessions`（它会 `add`/`set_active`）。只要 bootstrap 还在 Python 手里，`workspace.json` 的写权就不能提前交给 Rust，否则两个进程都会写它。

本阶段迁移：

- `GET /api/workspaces`、`GET /api/workspaces/browse`、`GET /api/workspace/files`、`GET /api/workspace/file`。
- 路径校验沿用 `tools/paths.resolve_in_workspace` 的语义（越界拒绝），失败关闭。注意 `GET /api/workspace/file` 用的是更宽的 `resolve_readable_path`（侧栏允许预览工作区外文件，但仍屏蔽凭据文件与数据目录），两者不要混用。
- `GET /api/workspace/files` 跳过 `.git`、`node_modules`、`.venv`、`__pycache__`、`.tmp`、`.idea`、`.alembic`，最多 500 条，并按目录优先、名称小写排序。
- `workspace/file` 的二进制判定、图片 8 MB 上限、Markdown 标记、`truncated` 字段都要逐项对齐（实现在 `web/server.py` 的 `read_workspace_file`）。

明确留到后面：

- `POST /api/workspaces`、`PATCH`、`DELETE`、`activate`：写 `workspace.json`，随 S8 一起翻转。
- `DELETE /api/workspaces/{id}` 会连带删除该工作区的会话文件，并残留待办文件（现有行为，9.1 第 3 条），必须与会话写权一起处理。
- `GET /api/bootstrap` 保持转发，直到 S8 把 `workspace.json` 与会话文件的写权一并翻转。
- `POST /api/workspaces/pick`、`POST /api/extensions/pick-directory`：Python 现用 `tkinter` 弹窗，而 `packaging/backend.spec` 把 `tkinter` 列入 `excludes`，据此推断打包后返回 501「当前环境无法打开系统文件选择器」（推断，未在打包产物上验证，见 9.1 第 4 条；前端已用 toast 显示该错误，不会崩）。**不在 Rust 里复刻这个行为**，改为由 Electron 主进程提供目录选择（`dialog.showOpenDialog`），经 `desktop/preload.js` 暴露，并让前端调用它。这属于前端与外壳改动，可以独立于本阶段先做；在此之前这两条保持转发。

退出条件：四条读路由对 fixture 输出一致，包含越界路径、二进制文件、超大图片、500 条截断。

### S5 会话只读路径

- `sessions` 列表、`sessions/{id}/messages`、`todos`、附件元数据的读取。
- 会话文件仍由 Python 写；Rust 只读，依赖原子替换保证读到完整文件。已核实 `SessionStore` 无缓存、每次读盘，`ChatSession` 只在一轮结束时（`_finish_turn`）与压缩后落盘，所以对话进行中读到的是“上一轮结束时的完整落盘”，Python 自己也是如此，行为一致。
- 文件名规则必须逐字对齐：`session_slug` 按 `[^0-9A-Za-z_.\-]+` 替换为 `_`，去掉首尾 `._-`，截断到 64 字符；只要 slug 与原始 ID 不同，就追加 `-` 加原始 ID 的 UTF-8 SHA-1 前 8 位十六进制。`tools/todo.py` 的 `_slug` 是同一规则的第二份拷贝，Rust 只实现一份。
- 消息体是 LangChain `messages_to_dict` 格式：每项为 `{"type": ..., "data": {content, additional_kwargs, response_metadata, type, name, id, ...}}`，AI 消息另有 `tool_calls`、`invalid_tool_calls`、`usage_metadata`。`additional_kwargs` 里有 Alembic 自己的字段（如 `alembic_time`、`alembic_stopped`）。Rust 读取时把 `data` 当作带未知字段保留的 `serde_json::Value`，不要为每种消息建强类型结构，否则往返会丢字段。
- 会话文件顶层字段（核实自实际文件）：`session_id`、`created_at`、`updated_at`、`turns`、`compactions`、`message_count`、`last_compaction_turn`、`workspace_id`、`workspace_path`、`title`、`pinned`、`archived`、`usage`、`compaction_log`、`messages`、`display_messages`。`list_sessions()` 每次都完整解析所有会话文件；`GET /api/bootstrap` 与 `GET /api/sessions` 都调用它。本机样本很小（6 个文件、共约 0.63 MB），但没有分页，Rust 实现要避免同样的全量解析，可以只解析顶层元数据。
- `GET /api/sessions/{id}/messages` 返回的 `tokens`、`token_source` 来自 `context_tokens`（`agents/context.py`），它依赖 `estimate_tokens` 的估算规则；Rust 要复刻同一估算，否则前端显示的上下文用量会变。先读 `estimate_tokens` 与 `context_tokens` 再动手。
- `display_messages` 与模型上下文分离、压缩记录 `compaction_log` 的结构保持原样读出（`load` 只保留最近 50 条记录）。

退出条件：对 fixture 与真实历史会话（脱敏副本）的输出字段逐一一致。

### S6 只读/低风险工具的桥接执行

目的：在不迁移 Agent 循环的前提下先迁移工具，避免“循环 + 一万三千行工具”一次性大爆炸。

- 在 Rust 增加仅监听回环、仅接受内部 token 的工具执行端点（`/internal/tools/{name}`）。Python 的工具包装器对已迁移的工具改为调用该端点，其余仍在 Python 执行。
- `ToolSpec`（描述、字段、风险、暴露策略、审批）**继续留在 Python**，Rust 只提供执行实现。这样 AGENTS.md 中“工具清单只有一处”的约定在过渡期仍然成立；Rust 侧不另写工具清单，`tools.json` 也继续由 Python 写（见 S8）。
- 取消与超时：桥接调用要带可取消的请求，工具超时与 `current_tool_call_cancel` 的语义由 Python 中间件继续负责，Rust 端在请求被丢弃时中止工作。
- 工具顺序：`file_stat`/读文件/搜索 → `read_image`/`read_document` → `fetch_url`/`web_search`/`download_file` → `todo_write`、时间与天气。网络工具必须保留 SSRF 防护、重定向与大小上限。
- 文档解析（PDF/Office）与网页抽取在 Rust 没有等价库，以 fixture 对比为准，接受“可读性等价”，每种格式单独验收；不可靠的格式保留在 Python 到最后。
- 写类工具（写文件、补丁、编辑、删除、移动）在这一阶段**不迁**，需要审批链完整后再进入 S8。

退出条件：已迁移工具的结果字符串与 `Error: [code] message` 错误码和 Python 一致；工具失败仍以字符串返回而不是抛异常；桥接端点无法被无 token 的请求访问。

### S7 Windows 沙盒与命令执行

- `alembic-sandbox-win`：对照 `tools/sandbox/windows_acl.py` 实现 `WRITE_RESTRICTED` 令牌、Low 完整性、工作区 SID（规范化路径的 SHA-256 派生，必须与现有算法逐字节一致，保证跨进程稳定）、任务临时目录 SID、Job Object。
- `GET /api/sandbox/status` 随之迁移。
- 沙盒一致性矩阵：写入允许/拒绝、删除、临时目录隔离、环境变量白名单、`sandbox_access` 授权、无后端时 `sandbox_unavailable`。
- `run_command`、后台进程管理与 `processes*` 路由（含 SSE `GET /api/processes/events`）作为整体迁移，因为进程表是内存状态，不能拆在两个进程里。
- 命令策略与只读判定（`command_policy.py`、`readonly_policy.py`）迁入 `alembic-policy`，两者“失败关闭”的特性保持：任何动态语法、未知命令、写选项都不得判为只读。

退出条件：矩阵全绿；无沙盒环境下命令工具一律失败关闭；父轮取消与单任务停止能结束整个进程树。

### S8 审批、写工具与 Agent 循环

这是最难的一步，只有在 S2 到 S7 都稳定后才开始。

- **本阶段一并翻转的最后几块写权**：
  - `workspace.json` 的写路由（`POST/PATCH/DELETE/activate`）与 `GET /api/bootstrap`。它们和会话文件互相影响：`_restore_workspaces_from_sessions` 会改写会话文件，`DELETE /api/workspaces/{id}` 会删除会话文件。翻转后 Python 不再写 `workspace.json` 与任何会话文件；`bootstrap` 的 `ensure_saved()` 与恢复逻辑在 Rust 侧重实现，并保持“不改变用户当前选中的工作区”这一行为。
  - `tools.json`：工具清单（`TOOL_SPECS` 的工具名、`default_enabled`、`fields`）此时随工具实现一起迁入 Rust，`LEGACY_TOOL_GROUPS` 别名映射同步迁移。清单迁走后，Rust 成为唯一来源，`GET /api/tools`、`PUT /api/tools/{name}` 与前端设置面板都从它派生。核对基准是运行时导出的 41 条（2.3 节，探针见第 12 节），逐条比对工具名、`default_enabled`、`fields` 的 key 与默认值。
- 模型协议：OpenAI Chat Completions、Anthropic Messages、OpenAI Responses 三种流式解析器，输出统一内部分片；工具调用增量拼装、参数 JSON 容错、思考档位、用量与缓存桶。每种协议用录制流做回放测试（分片边界、工具调用分片、错误、重试）。
- Agent 循环与中间件，顺序固定：retry → 重复调用提醒 → 工具暴露/延迟执行 → approval → 每步并行闸门 → 合作式超时。单轮不设模型/工具调用次数上限。
- 取消：模型流的下一个分片处观察取消事件；已生成内容随本轮落盘并带 `alembic_stopped` 标记；取消不被重试中间件重试。
- 审批与提问：判定顺序、模式默认、`始终允许` 键、无超时等待、通道异常/断流/EOF 一律按拒绝或未回答；`QUESTION_MODE=timed` 的 pending 语义与晚回答。
- 压缩：`compaction_started/completed/failed`、`SessionMeta.compaction_log`、手动压缩保留尾部的行为。
- 提示词：`prompts/` 的分段构建与稳定前缀；同一历史两次请求的稳定前缀必须字节一致（前缀缓存），用请求字节比对验证。
- 会话写权在本阶段整体转给 Rust：`sessions` 的创建、重命名、删除、分支、`attachments`、`compact`、`cancel`、`chat` 与 `role-chat` 一起翻转。翻转前后不允许同一会话被两个进程写。`PATCH /api/sessions/{id}` 与正在进行的一轮对话之间的覆盖问题（9.1 第 2 条）在本阶段一次性定下语义：建议 Rust 侧对同一会话的“元数据修改”与“整轮落盘”取同一把会话锁，元数据修改只回写元数据字段而不是整份覆盖。
- 写类工具（写文件、补丁、编辑、删除、移动、复制、Git、图片生成）此时迁入，读后写（`read_required`/`stale_read`）、路径逃逸（`path_escape`）等安全用例必须齐全。
- 事件名与载荷保持不变：`meta`、`delta`、`thought`、`tool`、`tool_output`、`tool_result`、`approval`、`question`、`question_timeout`、`question_expired`、`todo`、`compacted`、`compaction_*`、`done`、`error`、`cancelled`、`image_*`、`subagent_*`、`praise`；未知事件前端忽略。

退出条件：三种协议录制回放通过；审批矩阵（允许/询问/拒绝/计划/编辑/免审批）通过；不存在未经审批链即执行的路径；取消后的会话文件与事件序列符合现有语义。

### S9 子代理

- 任务表、深度固定 1、同父会话共享模型请求 FIFO 准入、前台等待转后台、完成通知触发一次 `internal` 续跑、`wait_agent` 不消费通知也不转后台。
- 父轮正常结束时不得置位父轮取消事件（否则后台子代理在第一次工具调用后停止，表现为只有思考没有最终报告）。
- 子代理会话存放在 `memory/subagents/<父会话>/`，事件走 `subagent` hub 与 `GET /api/subagents/events`。
- profile 解析中“模型/档位解析不到必须失败”的规则保持。

退出条件：前台转后台、完成通知续跑、父轮取消、单任务停止、`wait_agent` 不消费通知这几条路径的端到端用例通过；子代理会话不混入父会话或会话列表。

### S10 扩展、CLI 与退役

- MCP（stdio / streamable HTTP / SSE）与 Skills 迁入 `alembic-ext`；MCP server 属于外部进程，核心只做客户端，不在核心内执行任何被扩展的代码。
- 原生 Python 插件：**直接移除，不做插件宿主，也不做兼容模式。** 理由见 0.3：分发 Rust 单二进制时任何进程内 Python 执行路径都会把 Python 拉回安装包。作者本机 `extensions/tools` 为空（9.1 第 6 条），此刻移除零成本。Rust 核心中不保留任何 Python 执行路径，`extensions/plugins.py` 对应的发现、注册、审批与设置页“插件目录”相关能力一并删除；前端设置页里的对应入口与 `/api/extensions/*` 中只服务插件的部分同步移除（先核对前端 `ToolsPanel.vue` 的实际用法，再删，属于前端改动）。对外发布时扩展面就是 MCP 与 Skills。
- CLI（`main.py`）直接 import `agents/*`，不经网关；它最后迁移，对应 `alembic-cli`。
- 退役：删除转发层与所有 `py` 路由、`packaging/backend.spec`、Python 依赖与 `pyproject.toml`。

退出条件：全部契约测试、沙盒矩阵、子代理与安全回归通过；开发环境与打包产物都不含 Python 后端；**第 8.2 节发布前检查清单全表通过**（自用期可先只勾「安装与卸载」「基本可用性」，对外发布前一版必须全表通过）。

## 7. 与 TypeScript 外壳的关系

Electron 外壳（`desktop/`，约 1750 行 JS）改成 TypeScript 与后端迁移**没有依赖**，是独立的一条线：

- 不与任何核心阶段放在同一个 PR。
- 建议在 S1 稳定后再做，那时外壳对后端的假设（端口文件、token、`/api/health`、进程树结束）已固定。
- 迁移方式：先加 `tsconfig` 与 `// @ts-check`/JSDoc 类型，再逐文件改后缀；不改变行为。

Vue 前端不属于迁移对象，类型来源保持 `frontend/src/api/types.ts`。接口类型从 Rust 生成（`alembic-proto` 导出 JSON Schema 或 TS 类型）可作为后期优化，不阻塞任何阶段。

## 8. 打包与分发

### 8.1 迁移期（不必改打包）

打包在迁移期不必动。开发期验证 Rust 核心的方式是：先 `cargo build --release`，再把 `ALEMBIC_BACKEND` 指向 `target\release\alembic-core.exe`，由 Electron 直接拉起。`scripts/dev.ps1` 与现有打包链路保持原样，继续只产 Python 版本。

等 S1 在日常使用中稳定、并且你希望双击应用就能跑 Rust 核心时，再改打包，需要同步以下位置（均已核实现有引用）：

- `desktop/main.js`：`resolveBackend()` 增加 `alembic-core.exe` 的候选路径；`BACKEND_EXE` 相关常量。
- `desktop/package.json`：`files` / `extraResources`，把 Rust 可执行文件放到 `resources/backend/`。
- `packaging/build-release.ps1`：必需文件校验（现有 `dist\alembic-backend\alembic-backend.exe` 与 `resources\backend\alembic-backend.exe`）增加 Rust 产物；增加 `cargo build --release` 步骤，并让 `-Plan` 能列出它。
- `packaging/nsis/installer.nsh`：静默安装前的 `taskkill /IM "alembic-backend.exe"` 增加 `alembic-core.exe`。
- `packaging/install/uninstall-worker.ps1`：停止进程名列表（现有 `@("ALEMBIC", "alembic-backend")`）增加 `alembic-core`。
- `packaging/install/nsis-postinstall.ps1`：安装后校验。
- `docs/packaging.md` 与 `README` 的构建说明。

退役阶段反向清理上述项，并删除 `packaging/backend.spec`。每次修改按仓库约定至少执行 `packaging\build-release.ps1 -Plan`；无法完整构建时如实说明，不把未执行写成通过。

### 8.2 发布前检查清单

目标是可分发，所以下面每一项都是**第一个对外版本**的门禁，不是可选项。S10 的退出条件以本表为准。

**安装与卸载**

- [ ] NSIS 安装包可全新安装、可覆盖升级安装、可卸载；卸载时“删除用户数据”选项生效。
- [ ] 安装失败可回滚（快捷方式、注册表项、沙盒项的清理与现状一致）。
- [ ] 安装后运行时校验通过：`packaging/install/nsis-postinstall.ps1` 检查核心二进制存在且可执行。
- [ ] 安装包内不含 Python 解释器、`packaging/backend.spec` 产物与 PyInstaller 目录；`runtimes/win32-x64` 是否保留单独决策（它是给用户命令用的 Python/Node/pnpm，不是后端）。

**升级与数据**

- [ ] 从上一版升级后，`data/*.json`、`memory/*.json`、`memory/subagents/`、`memory/roles/` 全部可读，不丢会话、不丢设置、不丢密钥。
- [ ] 每个数据文件保留“上一版格式”的 fixture，并有自动测试证明新版本能读（5.3 发布期条款）。
- [ ] 破坏性格式变更带迁移函数，在同一版本内完成升级，不需要用户删配置。

**契约与兼容**

- [ ] `/api/health` 返回 `core_version` 与 `contract_version`，外壳在加载页面前校验；不一致时给出明确提示，不静默降级。
- [ ] 前端与核心可以独立升级（至少能检测出不匹配）。

**签名与信任**

- [ ] 核心二进制与安装包签名。未签名时 Windows SmartScreen 会告警，需在 README 与首次启动时说明原因与绕过方式（右键属性 → 解除锁定，或“仍要运行”）。
- [ ] 若暂不签名，必须在发布说明里明确写出，不能默认用户可以静默安装。

**安全复查**

- [ ] 密钥不回显、日志脱敏（`%LOCALAPPDATA%\Alembic` 下的运行日志不含 Authorization 与 API Key）。
- [ ] 沙盒在无后端时一律失败关闭，不回退宿主机。
- [ ] 审批通道异常、断流、EOF 一律按拒绝处理。

**基本可用性**

- [ ] 冷启动时间、空闲内存、单轮首帧延迟相对 Python 版本有可复现的对比数据。
- [ ] 首次启动的初始化向导、数据目录迁移（仓库 `data/`、`memory/` → 用户数据目录，只复制不删除）在新安装上正确执行。
- [ ] 崩溃或异常退出后，用户数据不损坏（原子写 + 最后完整写入为准）。

**回退与降级**

- [ ] 降级到上一版只保证能读旧数据；在新版写过新字段时不得静默丢数据，应有明确提示。

作者当前自用期只需要勾选「安装与卸载」和「基本可用性」；对外发布前一版必须全表通过。

### 8.3 迁移期回退（开发自用）

任何阶段都可以通过 `ALEMBIC_FORCE_PY` 把路由转回 Python；整体回退可用 `ALEMBIC_BACKEND` 指向 Python 可执行文件（Electron 直连，跳过网关）。只要 5.3 迁移期条款成立，数据无需转换。数据在每个翻转点之前由作者备份：可以用现成的 `scripts\reset-config.ps1 -Backup` 的思路，或直接复制 `%APPDATA%\Alembic\data` 与 `memory`。

## 9. S0 核实记录

核实方式是阅读源码、检查本机数据目录，并用第 12 节的探针实际构造过一次 `create_app(...)`（读取了 `app.routes` 与 `TOOL_SPECS`，但没有启动 HTTP 服务、没有发出请求）。标注“未验证”的是推断。

> 补充说明：第一次尝试直接在沙盒里运行 `python.exe` 失败，因为 DSH 沙盒拒绝它的管道 stdio（`spawn EPERM`），需要文件重定向 + 一次性提权才能跑通。后续 S0 的录制器与基线测量同样会遇到这个问题，相关命令要按附录 12 的方式运行。

### 9.1 已得出结论

1. **缓存分布**
   - 带“读一次、之后不再看磁盘”缓存的有：`TodoStore`（按会话缓存，`clear`/`save` 才更新）、`ExtensionManager`（构造时读一次 `extensions.json`）。`_JsonFile`（`ModelStore`、`ToolStore`、`WorkspaceStore`、`PreferencesStore`、`PromptStore`、`RoleStore`）在 5.1 之后已改为按文件戳记重读。
   - 无缓存、每次读盘的有：`PermissionRulesStore`、`SessionStore`。
   - `ProcessManager` 的进程表只在内存，日志写磁盘，没有持久化的进程记录。
   - 对话请求每次都重新读 `models.active()`、`preferences.get()`、`tools.enabled_tools()`、权限规则、选中的提示词，所以 5.1 的外部变更感知生效后，Rust 改的值在下一轮对话就能被 Python 看到。
   - `TodoStore` 的缓存有同样问题：若 S6 把 `todo_write` 迁到 Rust，`GET /api/sessions/{id}/todos` 与 `todo_write` 必须由同一方持有，不能一个在 Python、一个在 Rust。

2. **会话读写时机**
   - `SessionStore` 无缓存、无内部锁。`ChatSession` 构造时读一次文件，之后在内存里累积，只在一轮结束（`_finish_turn`，含取消收尾）和压缩完成后用 `_persist()` 整份覆盖写。所以对话进行中读文件，看到的是上一次落盘的状态，Rust 只读不会出错。
   - **既有风险**：`PATCH /api/sessions/{id}`（重命名、置顶、归档）先 `load` 再 `save`，没有取会话锁，而 `compact` 取了锁。若此时有一轮对话在跑，这次修改会被该轮结束时的整份覆盖写丢掉（反过来也可能覆盖对话结果）。这是现状，不是迁移引入的；迁移期间不要顺手“修”它，但 S8 把会话写权交给 Rust 时要明确选一种语义。
   - 因此会话写权必须整体翻转（S8），不能让 Rust 在 S8 之前写任何会话文件，否则会被 Python 的整份覆盖写吞掉。

3. **工作区删除与恢复**
   - `DELETE /api/workspaces/{id}` 列出该工作区下所有会话并逐个删除会话文件；它**没有**像 `DELETE /api/sessions/{id}` 那样调用 `todos.clear`，所以待办文件会残留。Rust 实现时要显式决定是否保持这一差异，登记为已知差异。
   - `_restore_workspaces_from_sessions` 会遍历全部会话、可能新增工作区，并通过 `SessionStore.update_workspace` 改写会话文件里的 `workspace_id`/`workspace_path`。已核实**只有一个生产调用点**：`GET /api/bootstrap`（`web/server.py:767`）；其余出现在 `tests/web_test.py` 里。所以它和 bootstrap 的写盘行为一起归入 S8。
   - `GET /api/bootstrap` 因此是“读路径里带写盘”：`ensure_saved()` 在文件不存在时创建默认配置，`ModelStore._load`/`WorkspaceStore._migrate` 在旧格式时也会写。影子比对 bootstrap 时必须用隔离数据目录。

4. **目录选择器**
   - `POST /api/workspaces/pick` 与 `POST /api/extensions/pick-directory` 都调用 `_pick_directory`，它用 `tkinter` 弹系统对话框，导入失败返回 501「当前环境无法打开系统文件选择器」。
   - `packaging/backend.spec` 的 `excludes` 含 `tkinter`，据此**推断**打包后的后端总是返回 501（未在打包产物上验证；`dist/alembic-backend/runtimes/.../python` 里有 `tkinter`，那是给用户命令用的运行时，不是后端自己的）。
   - 前端 `WorkspaceModal.vue` 与 `ToolsPanel.vue` 都 `catch` 后用 toast 显示错误，不会崩。`desktop/preload.js` 目前只暴露窗口控制与 About，没有目录选择。
   - 结论：不在 Rust 里复刻 `tkinter` 行为；这两条路由保持转发 Python，等 S4 改由 Electron `dialog.showOpenDialog` 提供。

5. **HTTP 行为**
   - `fetch_url`（`tools/fetch.py`）：`requests.Session`、`trust_env=False`（不读代理环境变量）、`allow_redirects=False` 手动跟随最多 5 次、每一跳都 `_validate_target`（协议、禁用户名密码、元数据地址、回环、`getaddrinfo` 解析出的每个 IP 是否私有/保留）、流式读取并限制大小。正文抽取依赖 `trafilatura` 与 `readability-lxml`，动态渲染依赖 `playwright`。
   - **发现**：在已读到的代码里，校验时的 `getaddrinfo` 与 `requests` 实际连接时的解析是两次独立解析，没有固定 IP。Rust 版不要照搬这个间隙，应当解析一次后按该 IP 连接；这一点会让行为比 Python 更严，需要登记为有意的差异。
   - `POST /api/providers/fetch` 用 `httpx.Client(timeout=20)`，默认 `trust_env=True`（读代理环境变量）。`search.py` 的三处 `httpx.Client` 用 `follow_redirects=True`，`download.py` 用 `False`，`weather.py` 用 `requests.get`。各处的代理与重定向策略不一致，S3、S6 按调用点逐个对齐，不要统一成一个客户端配置。
   - `reqwest` 在代理、TLS 根证书（Windows 证书库与环境变量）上的默认行为是否与 `httpx`/`requests` 一致，**未验证**，在 S3 开始前用小程序实测。

6. **存量插件**：本机数据目录 `%APPDATA%\Alembic\extensions\{tools,mcp,skills}` 三个目录都是空的，没有 `plugin.json`；`extensions.json` 里只有一条被标记为已删除的 MCP 记录。作者确认项目只有一人使用、尚未对外发布、没有外部插件，所以 **S10 直接移除原生插件能力，不做宿主**（理由见 0.3，不是“反正没人用”，而是分发物里不能留 Python 执行路径）。

7. **`/docs`（实测）**：`app.docs_url=/docs`、`app.redoc_url=/redoc`、`app.openapi_url=/openapi.json`，三条都启用（外加 `/docs/oauth2-redirect`）。前端源码没有引用；引用它的只有 `docs/README_DETAILS.md` 第 832 行的说明与 `GET /` 返回体里的 `"docs": "/docs"`。网关对非 `/api` 路径转发，所以迁移期间它继续由 Python 提供；Python 退役时要同步改这两处文档。启用 token 时 `/docs` 需要授权，这一点由网关的鉴权保持。

8. **前端容忍度**
   - 前端 `api()` 只做 `response.json() as T`，`package.json` 里没有 zod、valibot、ajv 等运行时校验库，所以响应里多出的字段不会被拒绝。
   - 前端**没有**调用 `/api/health`；唯一的调用方是 `desktop/main.js` 的 `waitForHealth`，只检查状态码是否为 200，超时 90 秒（`START_TIMEOUT_MS`）。因此给 `/api/health` 追加 `core_version`、`contract_version` 是安全的，健康检查返回 200 前返回 503 也符合现有重试逻辑。
   - 前端 `bootstrap()` 对 502/503/504 与 `TypeError` 最多重试 60 秒，每次间隔 300 毫秒。Python 冷启动耗时还没有测量，S0 的基线里要包含它，保证网关加 Python 的总启动时间不超过这个 60 秒窗口。
   - 错误展示依赖响应体的 `detail`（字符串或 FastAPI 校验错误数组）；Rust 的 4xx 响应必须保持 `{"detail": ...}` 形状，包括 422 的数组形式。这一点要在 5.4 的 fixture 里覆盖。

9. **环境变量与子进程**
   - Electron 现在给后端设置 `ALEMBIC_TOKEN`、`ALEMBIC_PORT=0`、`ALEMBIC_PORT_FILE`、`PYTHONUNBUFFERED=1`、`PYTHONIOENCODING=utf-8`，并把 stdout/stderr 重定向到文件描述符而不是管道（`desktop/main.js` 注释：受限环境里管道 stdio 会被拒，spawn 报 EPERM）。
   - 因此 Rust 拉起 Python 时：必须同样用文件重定向，不用管道；必须**显式覆盖** `ALEMBIC_TOKEN`、`ALEMBIC_PORT`、`ALEMBIC_PORT_FILE`，否则 Python 会继承外部 token；`PYTHONUNBUFFERED`、`PYTHONIOENCODING` 随环境继承即可，但不要假设一定存在，Rust 自己也要设置。
   - Electron 退出时只对 Rust 的 pid 执行 `taskkill /T /F`。若 Rust 异常崩溃，Python 子进程会成为孤儿。S1 要用 Windows Job Object（`KILL_ON_JOB_CLOSE`）把 Python 绑到 Rust 进程上，并补“Rust 被强杀后无遗留 Python”的验证。

### 9.2 仍未核实

- 打包后的后端是否真的返回 501（9.1 第 4 条的推断；需要从 `dist/alembic-backend/` 实际启动一次再请求这两条路由）。
- `reqwest` 与 `httpx`/`requests` 的代理、证书默认行为差异（9.1 第 5 条）。
- `estimate_tokens`、`context_tokens` 的具体算法（S5 要复刻，尚未阅读）。
- `GET /` 的 `?token=` 换 Cookie 并重定向的逻辑：Electron 的 `frontend-server.js` 自己已经做了这件事，后端的这一份只在手动模式（直接打开后端地址）下用到。网关是保留它还是只在 `/api` 上鉴权，需要在 S1 开始前定下来。
- 冷启动、空闲内存、`/api/bootstrap` 延迟的基线数值。

已通过运行 Python 实测闭合的项（探针脚本见附录 12）：路由总数与分组、`len(TOOL_SPECS)`、默认关闭与延迟暴露的工具、`/docs` 系列的 URL。

## 10. 进度看板

| 阶段 | 内容 | 状态 |
| --- | --- | --- |
| S0 | 契约冻结、录制器、Python 变更感知 | 进行中（静态核实、运行时探针、5.1 变更感知已完成，见第 9、12 节与 5.1；9.2 仍有 5 项未决；录制器、延迟基线未开始） |
| S1 | Rust 网关，零路由接管 | 未开始 |
| S2 | 单文件配置存储（preferences / prompts / roles / permissions） | 未开始 |
| S3 | 供应商与模型 | 未开始 |
| S4 | 工作区与文件浏览（只读） | 未开始 |
| S5 | 会话只读路径 | 未开始 |
| S6 | 工具桥接（只读/低风险） | 未开始 |
| S7 | Windows 沙盒与命令执行 | 未开始 |
| S8 | 审批、写工具与 Agent 循环 | 未开始 |
| S9 | 子代理 | 未开始 |
| S10 | 扩展、CLI 与退役；**发布前检查清单（8.2）** | 未开始 |

状态只能是：未开始 / 进行中 / 已稳定 / 已回退。变更时同步本表与对应阶段的退出条件勾选情况。“已稳定”指该阶段的路由已在日常使用中跑过一段时间，可以删除对应的 Python 代码。

## 11. 风险

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| Python 缓存导致读到旧配置 | 迁移后设置“保存了但不生效” | 已消除：5.1 让 `_JsonFile` 按文件戳记重读，并有 `tests/json_file_test.py` 覆盖 |
| 同一文件两个写者 | 数据覆盖丢失 | 数据文件所有权表；翻转与路由同步；契约测试用隔离目录 |
| 转发层缓冲或丢失断流 | SSE 卡顿、取消无效、后台子代理异常 | S1 单独合入并专项验证取消与审批 |
| 双 CORS 头、鉴权层次变化 | 开发模式跨域失败 | 5.2 规定剥离上游头、层次与 Python 一致 |
| 错误文案漂移 | 前端提示变化 | `detail` 逐字比对 |
| 沙盒实现遗漏 | 安全边界失效 | S7 矩阵测试，失败关闭，工作区 SID 算法逐字节对照 |
| 文档解析与网页抽取差异 | 读到的内容与以前不同 | fixture 对比，不可靠格式留在 Python 最后迁移；如果始终没有等价实现，评估是否作为 MCP 工具外置，而不是继续背着 Python |
| 模型流分片边界差异 | 工具调用丢失或重复输出 | 三种协议录制回放，前缀缓存字节比对 |
| 工具桥接复杂度超出收益 | 拖慢进度 | S6 先迁 3–4 个工具评估开销，不划算则合并入 S8 一起迁 |
| 打包遗漏文件 | 打包后无法启动 | 第 8.1 节清单、`-Plan`；打包改动推迟到需要双击运行 Rust 核心时再动，并在作者机器上验证 |
| 一个人维护两套后端 | 迁移拖长，两边行为漂移 | 小步合入，每步都有契约测试；原生插件直接删除不做宿主；Python 路由稳定后及时删除 |
| 作者对 Rust 的熟悉度 | 缺陷率上升 | 先做网关与配置存储，核心循环放最后 |
| 发布后升级破坏用户数据 | 用户丢会话/丢配置，口碑受损 | 5.3 发布期条款：数据文件版本化、只增不改、破坏性变更带迁移函数；每个文件留“上一版格式”fixture 做自动测试（8.2） |
| 未签名的安装包触发 SmartScreen | 首次安装被拦截，用户以为有问题 | 8.2 要求签名；暂不签名时在 README 与首次启动明确说明绕过方式 |
| 自用期跳过兼容性验证 | 对外发布时才发现数据读不回来 | 自用期也保持 5.3 迁移期条款；从 S10 起每个文件补齐上一版 fixture |
| 分发后 `runtimes/win32-x64` 体积 | 安装包偏大 | 单独决策：它不是后端，是给用户命令的 Python/Node/pnpm；按需裁剪或改为首次使用时下载 |

## 12. 附录：S0 实测探针

第 9.1 节里的路由数、工具数、默认关闭与延迟暴露的工具、`/docs` 系列 URL 都来自下面这个脚本。它用临时数据目录，不碰 `%APPDATA%\Alembic`。放在仓库根的 `.tmp/` 下运行（该目录不入库）；S0 建 `tests/contract/` 时把它收进去。

```python
# .tmp/s0probe/probe.py  —— 用 .venv 的 python 运行
import json, sys
from pathlib import Path

root = Path(__file__).resolve().parent
repo = root.parents[1]
sys.path.insert(0, str(repo))

from tools.registry import TOOL_SPECS   # noqa: E402
from web.server import create_app       # noqa: E402

app = create_app(data_dir=root / "data", memory_dir=root / "memory")
routes = [
    {"path": getattr(r, "path", ""), "methods": sorted(getattr(r, "methods", None) or [])}
    for r in app.routes
]
report = {
    "tool_count": len(TOOL_SPECS),
    "deferred": [n for n, s in TOOL_SPECS.items() if getattr(s, "defer", False)],
    "disabled_by_default": [n for n, s in TOOL_SPECS.items() if not s.default_enabled],
    "route_count": len(routes),
    "docs_url": app.docs_url,
    "redoc_url": app.redoc_url,
    "openapi_url": app.openapi_url,
    "routes": routes,
}
(root / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
```

注意：本机 DSH 沙盒会拒绝 `python.exe` 的管道 stdio（`spawn EPERM`），所以这个脚本要用文件重定向运行，例如 `& .\.venv\Scripts\python.exe .tmp\s0probe\probe.py *> .tmp\s0probe\probe.log`，或在不受沙盒限制的普通终端里运行。


