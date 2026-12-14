# ALEMBIC 纯 Rust 后端迁移计划

## 1. 当前进度与交接

**更新于 2026-12-14 · 正在推进 M1「能对话」 · 下一个任务 M1.1「配置与会话只读兼容」**

当前独立 EXE 通过标准输入输出调用文件工具。它尚未提供 HTTP、SSE 或模型请求能力，Vue 和 Electron 仍连接 Python 后端。**先打通一轮可取消、可恢复的对话，再批量移植其余工具。**

| 范围 | 状态 | 已有证据或缺口 |
| --- | --- | --- |
| 独立工程、JSON 行协议、只读工具注册与路径保护 | 已验证 | `rust/backend/` 可独立构建，进程测试清空 PATH |
| 内置工具 | 独立实现 5 / 39 | 五个工具见第 3 节，尚未由模型发起调用。余下 34 个暂缓批量移植 |
| M1 能对话 | 已有基础，尚未验收 | 缺配置与会话存储、HTTP 鉴权、模型适配、Agent 循环和 Vue 联调 |
| M2 能工作 | 已有五个只读实现，尚未验收 | 缺完整权限、沙盒、工具执行、扩展和高级会话能力 |
| M3 能发布 | 未开始 | Electron 启动、安装与升级仍走 Python 方案 |

本次复核通过独立工程 **2 项单元测试和 9 项独立进程测试**。39 是当前 `tools.registry.TOOL_SPECS` 展开并去重后的内置工具名数量。它只用于统计工具覆盖率，不代表整体进度。动态插件、MCP 和派生的延迟调用入口单独验收。

**下一次从这里开始**

1. 在 `rust/backend/tests/` 先写不含真实密钥和会话的临时目录样本，覆盖已有配置、全新数据目录、损坏 JSON 和旧会话。读写均指向测试数据根目录。
2. 在 `rust/backend/src/` 提取统一的数据路径解析，复用 `workspace.rs` 现有应用数据目录保护。实现只读配置加载、供应商脱敏、会话摘要和历史读取，详见 M1.1。先不扩展写工具，不接管真实数据。
3. 运行第 2 节检查，记录通过项、失败项和下一步。M1.1 验收后再进入 M1.2。若已有后续改动，先检查实际源码和测试，按已验证进度更新本页。

**目标边界**：最终由 Electron 启动一个独立的 `alembic-backend.exe`。核心后端、内置工具、模型适配、会话、审批、沙盒和存储均由 Rust 实现。保留 Vue 和 Electron。用户工作区内置的 Python、Node.js 命令运行时与后端运行依赖分开管理。


| 路径 | 当前职责 | 后续处理 |
| --- | --- | --- |
| `rust/backend/Cargo.toml` | 独立 Rust 工程，有单独的 Cargo.lock、库和可执行入口 | 新迁移的唯一目标 |
| `rust/Cargo.toml`、`rust/src/` | Python 使用的旧动态库，已有估算、预算、事件和工具决策代码 | 按模块复用经过验证的算法，移除 C ABI 与宿主依赖后再验收 |
| `agents/`、`tools/`、`web/` 等 | 当前正式运行的 Python 后端和行为对照 | 保留到对应能力完成验证、正式切换并验证回退 |

旧动态库的测试与性能数据只描述混合架构。独立程序不连接旧进程、不导入旧库，也不会在工具未实现时转发给 Python。当前没有替换 Electron 启动入口、修改安装包或接管用户数据。

## 2. 运行与验收

在仓库根目录执行。首次联网获取锁定依赖，之后离线构建和测试。使用 Rust 2024 edition 稳定工具链，Windows x64 使用 MSVC。

```powershell
cargo fetch --manifest-path rust/backend/Cargo.toml --locked
cargo fmt --manifest-path rust/backend/Cargo.toml -- --check
cargo clippy --manifest-path rust/backend/Cargo.toml --locked --offline --all-targets -- -D warnings
cargo test --manifest-path rust/backend/Cargo.toml --locked --offline
cargo build --manifest-path rust/backend/Cargo.toml --locked --offline --release
```

可用 Rust 工程本身作为只读工作区做冒烟测试。

```powershell
@'
{"id":1,"method":"tools/list"}
{"id":2,"method":"tools/call","params":{"name":"read_file","arguments":{"path":"Cargo.toml","limit":4}}}
{"id":3,"method":"tools/call","params":{"name":"search_files","arguments":{"path":"src","pattern":"^pub struct Workspace","glob":"*.rs"}}}
'@ | .\rust\backend\target\release\alembic-backend.exe --workspace .\rust\backend
```

### 本地进程契约

- 启动参数显式指定一个工作区。打开失败、缺少参数或工作区在应用数据目录内时退出。工作区只在启动时绑定，工具参数不能切换根目录。
- 标准输入和输出使用 UTF-8，每行一个 JSON 对象。一个请求对应一个响应。请求 ID 为整数或字符串，成功返回 `id` 与 `result`，失败返回 `id` 与 `error.code`、`error.message`。不能识别的请求 ID 返回 null。单帧最多 1 MiB，超长帧丢弃至行尾。输入关闭时退出。
- `tools/list` 返回已实现的工具及 schema。`tools/call` 接受 `name` 和对象类型的 `arguments`。日志和 CLI 提示使用中文，模型可见描述、输出和错误使用英文。当前协议仅用于本地开发和回放，不监听端口，不作为 MCP 服务或现有 HTTP 接口使用。
- 进程级测试在临时目录中执行，清空子进程 PATH，直接调用新 EXE。新增模块先写正常、异常、越界和资源限制测试。模型和外部服务用本地样本回放，命令使用假沙盒。任何失败不得降级为宿主执行。

## 3. 模块边界与第一批实现

| 模块 | 职责 |
| --- | --- |
| `src/main.rs` | 启动、帧边界、标准输入输出，后续 HTTP 入口可复用库 |
| `src/lib.rs` | 请求与错误结构、分派，两端均为类型化的 Rust 调用 |
| `src/workspace.rs` | 目录句柄、路径边界、敏感文件与数据目录保护、目录枚举 |
| `src/tools/mod.rs` | 只读工具契约、注册表、schema 和执行入口 |
| `src/tools/files.rs`、`text.rs` | 列目录、文件元数据、流式行处理和读取预算 |
| `src/tools/search.rs` | 共享遍历、文件名匹配、正则搜索和结果限制 |
| `tests/standalone.rs` | 独立二进制的黑盒契约测试 |

新工具用 Rust 类型声明参数，使用 Serde 校验，从同一类型生成 JSON Schema。名称、说明和执行函数与实现放在一起，按类型注册一次。将来增加写操作前先引入能力声明和审批执行器，禁止让可写工具实现只读接口。

### 已完成的只读能力与差异

- `list_dir`、`file_stat`、`read_file`、`find_files`、`search_files` 直接通过 Rust 目录句柄访问文件。直接调用、列目录和递归搜索共用路径保护。拒绝父级跳转、链接、Windows 重解析点和数据流路径。应用数据目录按 `ALEMBIC_HOME`、兼容环境变量和平台默认值解析。目录枚举隐藏受保护项。
- 整文件读取上限为 256 KiB，正文预算为估算 25,000 tokens。范围读取按块扫描并保留选中的行，超限返回错误。为返回总行数仍需扫描到文件末尾。搜索跳过超过 256 KiB 的单行并报告数量。递归搜索最多检查 3,000 个文件。
- Rust 正则不支持前后查找和反向引用，这些表达式返回 `bad_pattern`。跨平台 glob 行为、换行、编码和长文本分页需要保留差异样例。独立版本暂不记录后续写操作所需的读取凭据。

## 4. 迁移路线与验收

### M1 能对话（当前优先级 P0）

验收场景是现有 Vue 前端连接独立 Rust 后端，选择已有工作区与对话模型，新建会话并发送消息，收到流式正文与思考，完成一次只读工具调用，中途停止另一轮，重启后恢复历史。先用离线事件和模拟供应商验证完整路径。真实供应商联调单独安排，自动化测试不得调用真实模型。

| 任务 | 状态 | 实现与验收条件 |
| --- | --- | --- |
| M1.0 独立入口 | 已验证 | 保留现有 JSON 行协议和 5 个工具作为回归基线。同一份 Rust 业务代码供后续 HTTP 和 CLI 调用 |
| M1.1 基础类型与只读存储 | **下一步** | 统一数据路径、错误和日志脱敏。读取模型、工作区、偏好、工具设置和旧会话。临时样本可还原当前选中项、会话顺序、展示历史及压缩记录。缺失与损坏可区分，不覆盖原文件，不回显密钥 |
| M1.2 HTTP、鉴权与启动 | 待开始 | 引入异步运行时与 HTTP 服务，绑定回环地址，保留标准输入模式。实现健康检查、令牌校验、启动数据和会话读取。Vue 在测试数据目录能进入已有工作区并打开历史 |
| M1.3 会话写入 | 待开始 | 创建会话，原子保存和重载，隔离并发会话。使用临时副本验证写失败、相同长度外部修改、历史与展示记录分离。首次启动写默认配置前先判定 first_run |
| M1.4 单一模型链路 | 待开始 | 先实现 `api_mode=openai` 的 Chat Completions，请求、正文、思考、工具分片和用量均用离线样本校验。其他协议明确报不支持，禁止静默切换模型 |
| M1.5 最小 Agent 循环与 SSE | 待开始 | 系统提示、模型调用、增量事件、取消、错误、结束和落盘贯通。停止后关闭上游、保留部分回复与停止标记。已发送正文时不得为溢出恢复而重复输出 |
| M1.6 Vue 联调与只读闭环 | 待开始 | 先验证纯文本，再按工作区、用户启用项及权限筛选现有五个工具。模型提出调用、Rust 执行、结果回传、模型续答。未支持的权限或工具拒绝执行。验证刷新、切换、断流和重启恢复 |

#### M1.1 对照清单

- `config/settings.py` 的 `resolve_app_home`、`DATA_DIR`、`MEMORY_DIR` 和各配置文件路径。数据目录与当前工作区是两个概念。把路径解析集中在一处，避免配置加载器与工具的敏感目录判断分叉。
- `config/store.py` 的 `ModelStore`、`WorkspaceStore`、`PreferencesStore` 及工具设置。区分内部配置和公开响应类型。密钥对外保持空值与设置状态、提示信息，测试用哨兵字符串确认响应及错误中均无明文。
- `agents/context.py` 的 `SessionStore`、`web/server.py` 的 `_session_summary`、`bootstrap` 和消息路由。旧会话允许缺少可选字段。角色、子代理和自动化私有会话不得混入普通会话列表。
- **完成判据**：同一组脱敏样本产生与当前公开字段兼容的结果；读取前后比较目录清单和文件内容，确认没有写入；现有只读工具测试继续通过。此时仍不宣称前端已接通。

#### M1 接口与测试入口

| 用途 | 必要契约 | 对照实现 |
| --- | --- | --- |
| 启动与鉴权 | `GET /api/health`、`GET /api/bootstrap`。健康检查豁免，其他请求按当前令牌与 Cookie 规则校验 | `web/auth.py`、`web/server.py`、`frontend/src/api/client.ts`、`frontend/src/api/types.ts` 中的 `BootstrapData` |
| 工作区与会话 | `GET /api/workspaces`、`POST /api/workspaces/{id}/activate`、`GET/POST /api/sessions`、`GET /api/sessions/{id}/messages` 和 `/todos` | `frontend/src/stores/workspace.ts`、`frontend/src/stores/chat.ts` |
| 对话与停止 | `POST /api/chat`、`POST /api/sessions/{id}/cancel`。SSE 帧以空行结束。切换会话使用 `background=0`，旧流不得污染新会话 | `frontend/src/api/chat.ts`、`web/server.py` 中的 `ChatPayload`、`chat_events`、`_sse` |
| 模型与事件 | 请求、推理、工具、用量、错误、停止及结束顺序 | `agents/model_factory.py`、`agents/context.py`、`agents/model_cancel.py`、`agents/usage.py` |

联调时同时核对启动后的进程与子代理事件订阅。尚未实现的能力不得报告为可用。后端只提供 JSON 与 SSE，静态页面仍由前端开发服务器或 Electron 提供。

### M2 能工作（P1 与 P2）

| 任务 | 状态 | 完成判据 |
| --- | --- | --- |
| M2.1 完整工具框架与审批 | 部分基础已具备 | 统一能力声明、常驻和延迟加载、真实工具名审批、规则优先级、会话授权、并发、合作式超时和取消。审批通道异常与未知回执均拒绝 |
| M2.2 写工具与读取凭据 | 待开始 | 按会话和工作区隔离读取凭据，覆盖未读、过期、等长改写、路径替换、部分读取与批量回滚。依次实现写入、编辑、目录、移动、复制、删除和补丁 |
| M2.3 沙盒、命令、进程与 Git | 待开始 | 先验证 Windows 受限令牌、低完整性、ACL、环境白名单与进程树。假沙盒覆盖拒绝、超时和取消，实机验收通过后开放执行。禁止宿主降级 |
| M2.4 模型与会话补齐 | 待开始 | Anthropic Messages、OpenAI Responses、上下文压缩、分支、附件、角色与用量统计。逐协议回放成功、错误、取消和重试 |
| M2.5 其余工具与扩展 | 待开始 | 时间、待办、文档、图像、下载、联网、天气、交互、子代理工具等逐项验收。完成 Skills、MCP、子代理、后台通知与自动化。保留单层子代理与共享审批 |
| M2.6 功能对齐 | 待开始 | 补齐设置、供应商管理、工作区、导入迁移及其他 API。按实际工具与路由清单逐项对照 Vue、CLI 和旧数据，记录全部差异 |

### M3 能发布（P2）

- [ ] 用隔离数据副本验证 Windows x64 上的启动、鉴权、SSE、取消、托盘退出、真实沙盒与旧数据升级。完成干净机器测试和回退演练。
- [ ] 切换 Electron 启动契约与安装资源，同步 `desktop/package.json`、发布脚本、NSIS、安装后校验、卸载流程和打包文档。任一时刻只有一个后端负责写入。
- [ ] 验证核心功能不依赖 Python 解释器、旧 DLL、LangChain 或 PyInstaller，核对许可证、冷启动、常驻内存和包体积。保留回退版本，验收后再移除旧入口和依赖。

## 5. 工程组织与交接规则

- 采用模块化单体，保留一个后端 EXE。当前在 `rust/backend/src/` 按职责增加模块。配置和存储先独立于 HTTP，模型协议通过统一事件与 Agent 交互，HTTP 与 CLI 只适配输入输出。等边界稳定后再按需要拆成 Cargo workspace，避免提前创建空 crate。不要把旧 DLL 工程当作新后端入口。
- 每次从第 1 节指定的任务开始。先读当前实现和前端调用方，再写离线契约测试，完成业务实现后运行第 2 节验证。记录实际命令、失败或跳过项、行为差异、变更路径和下一个可执行任务。
- 只有独立 Rust 可执行程序实际走通、对应回归测试通过的能力才标记为已验证。旧 DLL 代码可以作为算法来源，移植后仍需脱离 Python 验证。
- 保留现有工作区内与任务无关的改动。持久化、进程契约或接口变更时更新本文件及相关专题文档。迁移验证期间禁止双写真实用户数据或重复执行有副作用的工具。

## 6. 切换原则

1. 不把接口占位、Python 子进程代理、Rust 仅判断后交回旧工具执行的路径计入迁移进度。共享代码采用显式依赖，新增实现不链接旧动态库。
2. 原生 Python 插件需要单独处理兼容性。优先提供 Rust 或 MCP 替代方案。若保留旧插件兼容宿主，必须独立、可选、受信且默认关闭。核心后端不依赖它。
3. 每一阶段记录行为差异和失败测试。需要改变公开协议、数据格式或文件所有权时同步文档。切换前只对临时副本执行写入回放，不让两个后端重复执行有副作用的调用。
4. 正式发布前用相同工作区、模型回放和机器对比冷启动、空闲内存、文件扫描速度、长会话和安装体积。未实测的数据不作为迁移收益。
