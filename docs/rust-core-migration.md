# ALEMBIC 纯 Rust 后端迁移计划

## 1. 当前进度与交接

**更新于 2026-12-23 · M3 本机回放通过，干净机验收待完成 · M4 未开始**

独立 Rust EXE 提供标准输入输出模式、HTTP 与 SSE。当前源码的 Electron 外壳已改用 Rust。原有 `scripts/dev.ps1` 和 CLI 仍使用 Python。独立 Rust 联调使用 `scripts/dev-rust.ps1`。

| 范围 | 状态 | 已有证据或缺口 |
| --- | --- | --- |
| 独立工程、JSON 行协议、只读工具注册与路径保护 | 已验证 | `rust/backend/` 可独立构建，进程测试清空 PATH |
| 内置工具 | 39 / 39，已核对注册表并离线回放 | 按第 4 节记录已验证范围。注册数不代表全部行为对齐，Skills 和派生入口另计 |
| M1 能对话 | 已通过离线验收 | 独立进程、旧数据样本、模拟供应商、Vue 新建与切换、停止、刷新及进程重启 |
| M2 能工作 | 已通过 Windows x64 离线验收 | 三协议、权限、受限进程、子代理、扩展、自动化、旧数据隔离导入与 Vue 联调，差异见第 4 节 |
| M3 能发布 | 进行中 | Rust 桌面启动与 NSIS 构建已接入，干净机安装升级和回退仍待验证 |
| M4 清理旧版 Python 后端 | 未开始 | M3 整体验收通过后才允许删除旧入口、源码和依赖。保留 Agent 内置 Python |

早期回归通过 43 项默认 Rust 测试、3 项显式启用的 Windows 原生沙盒测试和独立进程 HTTP 回放。39 是当前 `tools.registry.TOOL_SPECS` 展开并去重后的内置工具名数量。它只用于统计工具覆盖率，不代表整体进度。动态插件、MCP 和派生的延迟调用入口单独验收。

**下一次从这里开始**

下一步在可还原的 Windows x64 测试机上完成 M3 安装、升级、卸载和回退演练。不要让两套后端共同写入正式数据。

**目标边界**：最终由 Electron 启动一个独立的 `alembic-backend.exe`。核心后端、内置工具、模型适配、会话、审批、沙盒和存储均由 Rust 实现。保留 Vue 和 Electron。用户工作区内置的 Python、Node.js 命令运行时与后端运行依赖分开管理。


| 路径 | 当前职责 | 后续处理 |
| --- | --- | --- |
| `rust/backend/Cargo.toml` | 独立 Rust 工程，有单独的 Cargo.lock、库和可执行入口 | 新迁移的唯一目标 |
| `rust/Cargo.toml`、`rust/src/` | Python 使用的旧动态库，已有估算、预算、事件和工具决策代码 | 按模块复用经过验证的算法，移除 C ABI 与宿主依赖后再验收 |
| `agents/`、`tools/`、`web/` 等 | 当前正式运行的 Python 后端和行为对照 | 保留到对应能力完成验证、正式切换并验证回退 |

旧动态库的测试与性能数据只描述混合架构。独立程序不连接旧进程、不导入旧库，也不会在工具未实现时转发给 Python。桌面版使用独立目录，不自动接管旧数据。

## 2. 运行与验收

### 一键启动 Rust 和 Vue

Windows 下在仓库根目录打开 PowerShell。需要 Rust、Node.js 和前端依赖。首次缺少依赖时在 `frontend` 目录运行 `npm ci`，再回到仓库根目录。

```powershell
.\scripts\dev-rust.ps1
```

脚本编译独立 Release 后端，启动本机 8001 端口的 API 和 5174 端口的 Vite，生成临时访问令牌并打开浏览器。按 Ctrl+C 结束。首次运行需要在设置里添加供应商、模型和测试工作区。配置和历史保存在 `%LOCALAPPDATA%\Alembic-Rust-Dev`，不复制正式数据。**文件工具会实际修改所选工作区**，请为联调准备独立目录。

- `-SkipBuild` 直接使用已有 Release EXE，修改 Rust 后应重新编译。
- `-NoBrowser` 仅打印带令牌的临时访问链接，请勿转发。
- `-BackendPort 8101 -FrontendPort 5274` 可更换两个端口。
- `-Check` 使用临时数据验证健康检查、Vite 反代和启动鉴权后退出，不打开浏览器。
- 如果本机禁止执行脚本，可用 `powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\dev-rust.ps1` 单次运行。

### 离线编译与测试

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

### HTTP 与 Vue 离线回放

仓库根目录执行。Node 只负责测试编排、模拟上游与静态页面，后端子进程 PATH 为空。测试使用 `rust/backend/target/tmp` 下的独立数据和工作区。浏览器测试需已有 `frontend/dist`，可先在前端目录运行 `npm run build`。

```powershell
cargo build --manifest-path rust/backend/Cargo.toml --locked --offline
node rust/backend/tests/chat.mjs
$env:M1_BROWSER = 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe'
node rust/backend/tests/chat.mjs
Remove-Item Env:M1_BROWSER
```

- 手动启动用 `rust/backend/target/release/alembic-backend.exe --http`。先把 `ALEMBIC_HOME` 指向独立测试副本，设置非空随机 `ALEMBIC_TOKEN` 和 `WEB_PORT`（默认 8000，0 为动态端口）。仅监听 127.0.0.1，标准输出首行是地址。Vite 使用 `VITE_BACKEND_URL` 指向该地址。前端首次打开时用 `?token=` 传入令牌，后续使用 Bearer。除健康检查外也接受 `sa_token` Cookie。后端不提供静态资源。
- 支持新建和管理供应商、工作区与会话。缺少模型文件时返回 first_run 和 needs_setup，不自动写默认配置。目录与配置文件覆盖路径必须留在应用数据目录。按文件原始字节检测生成期间的外部变更，同目录临时文件替换。此检测不提供跨进程写锁，禁止与 Python 共写。
- 支持 `openai`、`anthropic`、`openai-responses`。可选自定义提示词，角色独立构建提示。后台子代理通知支持一次性内部续跑。思考、正文、工具事件、用量和停止状态可回放。取消或断流关闭上游，保留已生成文本，未完成的工具调用组不写入模型历史。
- HTTP 对话可执行写操作，使用临时工作区。用户和项目规则在工具执行前及审批后检查。标准输入协议保持只读。缺少工作区时不发送工具。进程与子代理通过独立 SSE 传递状态，后台审批走子代理订阅。尚未验证真实供应商、全量历史格式、安装和升级。
- 本轮修复了已有文件路径附加目录分隔符导致的读取失败。系统临时目录在当前环境拒绝写入，测试改用工程内临时目录。首次依赖获取和部分构建脚本需要在沙盒外执行，后续验证使用锁文件离线运行。

### 标准输入输出进程契约

- 启动参数显式指定一个工作区。打开失败、缺少参数或工作区在应用数据目录内时退出。工作区只在启动时绑定，工具参数不能切换根目录。
- 标准输入和输出使用 UTF-8，每行一个 JSON 对象。一个请求对应一个响应。请求 ID 为整数或字符串，成功返回 `id` 与 `result`，失败返回 `id` 与 `error.code`、`error.message`。不能识别的请求 ID 返回 null。单帧最多 1 MiB，超长帧丢弃至行尾。输入关闭时退出。
- `tools/list` 返回已实现的工具及 schema。`tools/call` 接受 `name` 和对象类型的 `arguments`。日志和 CLI 提示使用中文，模型可见描述、输出和错误使用英文。当前协议仅用于本地开发和回放，不监听端口，不作为 MCP 服务或现有 HTTP 接口使用。
- 进程级测试在临时目录中执行，清空子进程 PATH，直接调用新 EXE。新增模块先写正常、异常、越界和资源限制测试。模型和外部服务用本地样本回放，常规命令测试使用假沙盒，Windows 实机测试仅使用独立临时目录。任何失败不得降级为宿主执行。

## 3. 模块边界与第一批实现

| 模块 | 职责 |
| --- | --- |
| `src/main.rs` | 启动、帧边界、标准输入输出，HTTP 模式选择 |
| `src/lib.rs` | 请求与错误结构、分派，两端均为类型化的 Rust 调用 |
| `src/http.rs` | 回环监听、鉴权、API、会话互斥、取消和 SSE |
| `src/store.rs` | 配置公开字段、权限过滤、旧会话读取与原子保存 |
| `src/chat.rs` | Chat Completions 分片解析、只读工具循环与历史生成 |
| `tests/chat.mjs`、`tests/vue.mjs` | 模拟供应商、HTTP 回放和可选浏览器联调 |
| `src/workspace.rs` | 目录句柄、路径边界、敏感文件与数据目录保护、目录枚举 |
| `src/tools/mod.rs` | 只读工具契约、注册表、schema 和执行入口 |
| `src/tools/files.rs`、`text.rs` | 列目录、文件元数据、流式行处理和读取预算 |
| `src/tools/search.rs` | 共享遍历、文件名匹配、正则搜索和结果限制 |
| `tests/standalone.rs` | 独立二进制的黑盒契约测试 |

新工具用 Rust 类型声明参数，使用 Serde 校验，从同一类型生成 JSON Schema。名称、说明和执行函数与实现放在一起，按类型注册一次。写工具经 HTTP 专用目录注册，在对话中执行权限检查，标准输入入口不暴露写工具。

### 已完成的只读能力与差异

- `list_dir`、`file_stat`、`read_file`、`find_files`、`search_files` 直接通过 Rust 目录句柄访问文件。直接调用、列目录和递归搜索共用路径保护。拒绝父级跳转、链接、Windows 重解析点和数据流路径。应用数据目录按 `ALEMBIC_HOME`、兼容环境变量和平台默认值解析。目录枚举隐藏受保护项。
- 整文件读取上限为 256 KiB，正文预算为估算 25,000 tokens。范围读取按块扫描并保留选中的行，超限返回错误。为返回总行数仍需扫描到文件末尾。搜索跳过超过 256 KiB 的单行并报告数量。递归搜索最多检查 3,000 个文件。
- Rust 正则不支持前后查找和反向引用，这些表达式返回 `bad_pattern`。跨平台 glob 行为、换行、编码和长文本分页需要保留差异样例。HTTP 读取凭据仅对完整且未截断的文件生效。

## 4. 迁移路线与验收

### M1 能对话（离线验收通过）

验收场景是现有 Vue 前端连接独立 Rust 后端，选择已有工作区与对话模型，新建会话并发送消息，收到流式正文与思考，完成一次只读工具调用，中途停止另一轮，重启后恢复历史。先用离线事件和模拟供应商验证完整路径。真实供应商联调单独安排，自动化测试不得调用真实模型。

| 任务 | 状态 | 实现与验收条件 |
| --- | --- | --- |
| M1.0 独立入口 | 已验证 | 保留现有 JSON 行协议和 5 个工具作为回归基线。同一份 Rust 业务代码供后续 HTTP 和 CLI 调用 |
| M1.1 基础类型与只读存储 | 已验证 | 统一数据路径、错误和日志脱敏。读取模型、工作区、偏好、工具设置和旧会话。临时样本可还原当前选中项、会话顺序、展示历史及压缩记录。缺失与损坏可区分，不覆盖原文件，不回显密钥 |
| M1.2 HTTP、鉴权与启动 | 已验证 | 引入异步运行时与 HTTP 服务，绑定回环地址，保留标准输入模式。实现健康检查、令牌校验、启动数据和会话读取。Vue 在测试数据目录能进入已有工作区并打开历史 |
| M1.3 会话写入 | 已验证 | 创建会话，原子保存和重载，隔离并发会话。使用临时副本验证写失败、相同长度外部修改、历史与展示记录分离。首次启动写默认配置前先判定 first_run |
| M1.4 单一模型链路 | 已验证 | 先实现 `api_mode=openai` 的 Chat Completions，请求、正文、思考、工具分片和用量均用离线样本校验。其他协议明确报不支持，禁止静默切换模型 |
| M1.5 最小 Agent 循环与 SSE | 已验证 | 系统提示、模型调用、增量事件、取消、错误、结束和落盘贯通。停止后关闭上游、保留部分回复与停止标记。已发送正文时不得为溢出恢复而重复输出 |
| M1.6 Vue 联调与只读闭环 | 已验证 | 先验证纯文本，再按工作区、用户启用项及权限筛选现有五个工具。模型提出调用、Rust 执行、结果回传、模型续答。未支持的权限或工具拒绝执行。验证刷新、切换、断流和重启恢复 |

#### M1.1 对照清单

- `config/settings.py` 的 `resolve_app_home`、`DATA_DIR`、`MEMORY_DIR` 和各配置文件路径。数据目录与当前工作区是两个概念。把路径解析集中在一处，避免配置加载器与工具的敏感目录判断分叉。
- `config/store.py` 的 `ModelStore`、`WorkspaceStore`、`PreferencesStore` 及工具设置。区分内部配置和公开响应类型。密钥对外保持空值与设置状态、提示信息，测试用哨兵字符串确认响应及错误中均无明文。
- `agents/context.py` 的 `SessionStore`、`web/server.py` 的 `_session_summary`、`bootstrap` 和消息路由。旧会话允许缺少可选字段。角色、子代理和自动化私有会话不得混入普通会话列表。
- **完成判据**：同一组脱敏样本产生与当前公开字段兼容的结果；读取前后比较目录清单和文件内容，确认没有写入；现有只读工具测试继续通过。前端另由 M1.6 验证。

#### M1 接口与测试入口

| 用途 | 必要契约 | 对照实现 |
| --- | --- | --- |
| 启动与鉴权 | `GET /api/health`、`GET /api/bootstrap`。健康检查豁免，其他请求按当前令牌与 Cookie 规则校验 | `web/auth.py`、`web/server.py`、`frontend/src/api/client.ts`、`frontend/src/api/types.ts` 中的 `BootstrapData` |
| 工作区与会话 | `GET /api/workspaces`、`POST /api/workspaces/{id}/activate`、`GET/POST /api/sessions`、`GET /api/sessions/{id}/messages` 和 `/todos` | `frontend/src/stores/workspace.ts`、`frontend/src/stores/chat.ts` |
| 对话与停止 | `POST /api/chat`、`POST /api/sessions/{id}/cancel`。SSE 帧以空行结束。切换会话使用 `background=0`，旧流不得污染新会话 | `frontend/src/api/chat.ts`、`web/server.py` 中的 `ChatPayload`、`chat_events`、`_sse` |
| 模型与事件 | 请求、推理、工具、用量、错误、停止及结束顺序 | `agents/model_factory.py`、`agents/context.py`、`agents/model_cancel.py`、`agents/usage.py` |

联调时同时核对启动后的进程与子代理事件订阅。尚未实现的能力不得报告为可用。后端只提供 JSON 与 SSE，静态页面仍由前端开发服务器或 Electron 提供。

### M2 能工作（P1 与 P2，Windows x64 离线验收通过）

#### 本轮实现和证据

- `policy.rs`、`chat.rs`、`tools/mod.rs` 负责能力、规则、审批、会话授权和延迟加载。测试覆盖无效回执、回执重放、审批中途出现项目拒绝、计划模式拒绝写入、用户与项目规则优先级。只读批次按 MAX_PARALLEL_TOOL_CALLS 闸门并发，混合与写入批次按顺序执行。搜索、读行和遍历有取消检查点。协作超时只对有预算的调用生效。
- `workspace_mut.rs`、`patch.rs` 负责文件操作。凭据绑定会话、工作区、文件句柄、修改时间及内容，最多缓存 128 份。单文件上限 256 KiB。测试覆盖部分读取不授权、等长修改、同内容文件替换、批量预检和提交中途冲突回滚。`tree.rs` 支持目录移动、复制和删除。移动和复制目录要求目标不存在，禁止放入源目录内部。每个文件都要完整读取，非空目录删除须传 recursive=true。最多 512 个条目（含根），子项路径最多 64 层。逐项检查源和目标权限，审批后重新枚举，拒绝新增、敏感、链接或已变化的条目。创建目录要求父级存在。补丁支持修改 UTF-8 文件及通过 /dev/null 新增和删除。多文件回滚不保证断电恢复。
- `protocol.rs`、`attachments.rs`、`questions.rs`、`settings_api.rs`、`http.rs` 覆盖三协议文本与用量、附件、角色会话、手动摘要、分支、提问、模型列表与设置。图片数据仅进入当前请求。普通会话和角色会话分目录。模型列表只向已保存的原地址转发已有凭据。工作区删除先暂存关联会话，再提交配置，不删除工作区文件。
- `extensions.rs` 负责目录配置、Skills 发现和读取、MCP 清单及脱敏。发现时不加载插件代码，MCP 仅连接用户保存并明确启用的配置，支持 Streamable HTTP、同源 SSE 与 Windows 受限 stdio。
- `windows-sandbox/` 隔离 Win32 调用。受限令牌、低完整性、私有临时目录、显式继承句柄和 Job Object 在恢复子进程前准备。失败不降级。真实执行会持久修改工作区 ACL 和低完整性标签，包括工作区 SID 写入和删除权限、Everyone 的 FILE_DELETE_CHILD 拒绝项。读取和网络仍受系统权限控制。ready 只表示令牌探测成功。
- `src/sandbox/windows.rs` 支持 CMD 和 Windows PowerShell。`src/sandbox/git.rs` 直接执行 Program Files 下的 Git，要求工作区根含普通 .git 目录，禁用全局和系统配置、钩子与交互，提交需仓库本地身份。状态和差异也按命令审批。提交包含已暂存内容，失败后不自动回滚已暂存文件。
- `src/processes.rs` 提供会话内启动、列表、日志、等待与停止，HTTP 提供进程事件、详情和取消。使用 Tokio watch 通知等待者，VecDeque 保留最近 1 MiB 日志，重启后不恢复。切换会话时 background=0 保留后台任务。
- Windows 在允许创建受限令牌的环境中先运行 `cargo build --manifest-path rust/backend/Cargo.toml --locked --offline`，再运行 `cargo test --manifest-path rust/backend/Cargo.toml --offline --locked --test windows_sandbox --test commands -- --ignored` 和 `node rust/backend/tests/chat.mjs`。Git 回放需安装 C:/Program Files/Git/cmd/git.exe，否则跳过 Git 分支。测试只给临时工作区设置 ACL。
- `tests/chat.mjs` 直接运行清空 PATH 的独立 EXE。模拟模型回放八个写工具、时间和时区、待办、提问、延迟读取图片、加载 Skill，检查落盘和权限拒绝。加上原五项只读工具、命令、五项后台进程工具和三项 Git 工具，构成此前 27 项。测试只用隔离数据与回环供应商。工具具体声明以 Rust 注册代码和 Python 各模块为准。

#### 2026-12-17 自动化与运行时

- Windows MSVC 已使用锁定的 rusqlite 0.44 和 bundled SQLite 编译。HTTP 模式下，`src/automations/` 提供 `/api/automations` 列表、新建、详情、编辑、删除、暂停与恢复、立即运行和单次结果查询。新建返回 201，立即运行返回 202，正在执行时再次运行或删除返回 409。
- **只在独立的测试数据目录启动调度器。** 与平台默认 Alembic 目录重叠时，自动化路由返回 503，不打开数据库。独立副本中的到期任务会真正执行，不能直接用正式任务库联调。锁文件 `data/automations.lock` 仅协调 Rust 实例，不能阻止 Python 写入。数据库 `data/automations.sqlite3` 沿用 Python 的 tasks、runs 表和秒级 Unix 时间。进程启动前独占锁，启动时将中断记录标记为失败，不重放中断的那次执行。
- 支持单次、每月、每周、工作日、每天、按小时和按分钟调度。使用 IANA 时区，月末按当月天数截断，间隔计划锚定首次执行时间。事务内领取任务并推进计划，最多同时运行四个不同任务。暂停时允许手动执行，保留暂停状态。用户选择的模型和工作区在保存与运行前均验证。
- 自动化会话放在 `memory/automations/`。未指定工作区时，仅自动化能打开专用的 `data/automation-workspace/`。任务不复用交互授权，遇到询问规则或需要审批的操作立即拒绝，不提供交互提问、后台进程、子代理、待办和外部目录授权。自动化使用独立的单轮读取凭据。当前未验证 Python 正式数据升级、异常断电后的跨文件一致性及真实模型。
- 通过 `tests/chat.mjs` 的独立进程回放验证三协议工具结果、上游错误、取消与 503 重试。自动化使用临时 SQLite 和回环供应商，覆盖默认目录拒绝、暂停、手动执行、复用和新开会话、到期执行、审批拒绝、运行中冲突、强制退出后恢复与删除。任务会校验模型推理档位，协议回放检查推理强度和输出预算映射。
- `src/sandbox/runtimes.rs` 使用后端 EXE 同级的 `runtimes/win32-x64`。临时文件测试验证路径、版本提示和不完整目录拒绝。独立 EXE 同级真实运行时已通过空 PATH 受限进程测试，安装包另在 M3 验证，详见 [内置运行时](runtimes.md)。

#### 2026-12-15 暂停检查点

- 核对 Python 注册表，27 项基础工具加 read_document、fetch_url、web_search、download_file、get_weather、mock_lookup、generate_image、agent、send_message、wait_agent、sandbox_access 和原已实现的 tools_search，共 39 项入口。praise_subagent 是实验设置，deferred_tool_call 是派生工具，两者不计入分母。入口覆盖率不等于完成率。
- 文档解析使用 Calamine、ZIP、Quick XML 和 pdf-extract。独立进程覆盖中文分页、Word、幻灯片排序、损坏文件及路径拒绝。正常 PDF 和 Excel 样本仍待增加。
- 网络使用 Reqwest 0.13 和 Scraper，校验并固定公网地址，禁用代理和重定向。网页上限 2 MiB，下载上限 16 MiB，覆盖仍检查读取凭据。搜索仅 Bing，天气为和风 JWT 与 v7。网络只做本地样本和拒绝测试，未访问真实服务。生图仅验证 OpenAI 兼容的 base64 响应，参考图走 multipart，未验证 URL 返回。
- 自动压缩在已声明上下文窗口的工作区轮次开始前触发，保留显示历史。摘要请求不带工具。模型仅在响应流开始前重试连接和部分短暂 HTTP 错误。重复调用按 3/5/8 次提醒。
- Windows sandbox_access 对目录句柄进行审批与复核，免审批模式也逐次确认。授权会持久修改当前用户的读取和执行 ACL。只在临时目录验收。插件目录选择使用 rfd，测试仅验证未鉴权拒绝，没有弹窗实测。
- 本次未运行桌面打包、生产数据导入或真实模型。离线验证使用 cargo test --manifest-path rust/backend/Cargo.toml --locked --offline 和 node rust/backend/tests/chat.mjs。外层沙盒有时阻止构建脚本或独立子进程启动，需区分启动错误和用例失败。

#### M2 整体验收与差异记录

在仓库根目录运行 `node rust/backend/tests/acceptance.mjs`。需要 Windows x64、MSVC Rust 工具链和已缓存的锁定依赖、已同步的 .venv、已构建的 frontend/dist、已准备的锁定运行时、Program Files 下的 Git 和 Chrome（可用 M1_BROWSER 指定浏览器）。脚本检测缺失项并在任一步失败时退出。加 `--pickers` 可复测原生窗口，先选择初始 M2-workspace，再取消扩展目录选择。两个窗口已单独实测。Python 仅供测试端读取参考注册表和校验运行时，后端进程清空 PATH。供应商、MCP 和网络使用本机样本，未使用真实密钥或外部服务。

| 对照面 | 结果与边界 |
| --- | --- |
| 路由和 Vue | `tests/audit.mjs` 对照 Python 装饰器与 Rust 路由的 HTTP 方法和路径，归一化参数名后 77 组相同。扫描 Vue 源码得到 58 个路径，包含自动化组合路径。静态检查不验证全部响应字段。独立进程回放覆盖设置、供应商、工作区、角色、会话、工具、审批、提问、进程、子代理、扩展和自动化。Chrome 验证对话、切换、停止和刷新。 |
| 工具 | 从 bootstrap 对照 39 个 Python 设置项的工具名、默认开关、延迟标记、超时。agent 包含 send_message，mock_data 对应 mock_lookup，praise_subagent 仅为设置。另有两个 Skill 读取入口和派生的 deferred_tool_call。Git 状态与差异因准备 ACL 仍按命令审批。仅支持 CMD 与 PowerShell，无 POSIX 只读命令豁免。 |
| CLI | main.py 仍属 Python。/new、/session、/sessions 对应会话创建、选择和列表，/history、/todos、/compact 对应 messages、todos、compact，/approvals 对应审批接口，/status 可通过 health、bootstrap 和沙盒状态查询。/debug、/help、/exit、/quit 是本地界面操作。Rust 标准输入仍只提供只读工具协议，完整对话使用 HTTP。 |
| 旧数据 | 先停止源端写入并准备离线副本。指定空的独立 ALEMBIC_HOME，运行 `alembic-backend.exe --import <含 data 或 memory 的副本根目录>`。拒绝目标与源或默认目录重叠、非空目标、链接、残留 SQLite 日志和损坏的顶层 JSON。复制后转换扁平模型与自定义提示，保留角色历史，禁用 MCP、暂停未结束任务、清除排队标记。测试验证源文件不变和重复导入拒绝。工作区路径仍指向原位置，运行前须改为隔离工作区。未覆盖所有历史版本。 |
| 扩展和网络 | 自定义 profile、显式模型或档位失败、前后台审批、报告隔离、可选点评与通知续跑均离线回放。send_message 用于续接已结束的子会话。MCP 不支持 OAuth，stdio 仅接受受限 Windows EXE。未加载 Python 原生插件。PDF 和 Excel 正常样本已补齐。搜索只接入 Bing，天气为和风；网络用本地响应与非法地址拒绝验证，生图回放 base64 与参考图。 |

#### M2 验收结果


| 任务 | 状态 | 完成判据 |
| --- | --- | --- |
| M2.1 完整工具框架与审批 | 已验证权限模式、显式规则、回执异常、重试与流中断边界 | 统一能力声明、常驻和延迟加载、真实工具名审批、规则优先级、会话授权、并发、合作式超时和取消。审批通道异常与未知回执均拒绝 |
| M2.2 写工具与读取凭据 | 已验证文件、补丁、目录递归、子项拒绝及审批后变化 | 按会话和工作区隔离读取凭据，覆盖未读、过期、等长改写、路径替换、部分读取与批量回滚。依次实现写入、编辑、目录、移动、复制、删除和补丁 |
| M2.3 沙盒、命令、进程与 Git | 受限命令、进程树、越界拒绝、临时目录清理和 Git、命令策略和内置运行时均已实测 | 先验证 Windows 受限令牌、低完整性、ACL、环境白名单与进程树。假沙盒覆盖拒绝、超时和取消，实机验收通过后开放执行。禁止宿主降级 |
| M2.4 模型与会话补齐 | 三协议的文本、工具、错误、取消和重试均已回放，实际供应商另行联调 | Anthropic Messages、OpenAI Responses、上下文压缩、分支、附件、角色与用量统计。逐协议回放成功、错误、取消和重试 |
| M2.5 其余工具与扩展 | 已验证 profile、后台审批、三种 MCP 传输、自动化及工具离线样本 | 时间、待办、文档、图像、下载、联网、天气、交互、子代理工具等逐项验收。完成 Skills、MCP、子代理、后台通知与自动化。保留单层子代理与共享审批 |
| M2.6 功能对齐 | 已验证 API、原生选择器与导入样本，差异见上表 | 补齐设置、供应商管理、工作区、导入迁移及其他 API。按实际工具与路由清单逐项对照 Vue、CLI 和旧数据，记录全部差异 |

### M3 能发布（P2）

- [x] 本机隔离回放。验证 Windows x64 启动、鉴权、SSE、取消、托盘创建与退出函数、真实沙盒、旧数据导入、后端异常退出后重启和数据副本回退。
- [ ] 在可还原的干净 Windows x64 环境实测 NSIS 全新安装、跨版本升级、正式程序崩溃后恢复、托盘菜单退出、保留数据与清除数据两种卸载及重新安装旧版回退。记录系统版本、安装包哈希、快捷方式、卸载项、数据目录和残留进程。
- [x] 切换 Electron 启动契约与安装资源，同步 `desktop/package.json`、发布脚本、NSIS、安装后校验、卸载流程和打包文档。任一时刻只有一个后端负责写入。
- [x] 本机验证空 PATH、无内置运行库的独立后端，核对加载模块、启动耗时、工作集、包体积与锁定依赖的许可材料。保留回退版本。
- [ ] 在无系统 Python 的干净机复核完整安装版和 Agent 内置 Python，补测首次启动与稳定工作集。保留原始记录，不用本机热缓存结果替代。

#### 桌面启动与构建验证

- Electron 使用 `--desktop`、随机 ALEMBIC_TOKEN、WEB_PORT=0 和独立 ALEMBIC_HOME。只接受标准输出首行的 `http://127.0.0.1:<port>`。父进程关闭标准输入管道时后端退出。`--http` 仍可独立运行。
- 默认写入 `%APPDATA%\Alembic-Rust`。Rust 解析实际路径后拒绝与 Python 默认目录重叠。导入和回退见[打包文档](packaging.md)。发布构建校验打包前后 EXE 哈希，拒绝旧 _internal。构建端 Python 校验命令运行时。
- 以下回放均使用临时数据。最后一条要求具备运行管理员清单程序的权限。

```powershell
$env:M3_EXE = "$PWD\desktop\dist\win-unpacked\resources\backend\alembic-backend.exe"
node rust/backend/tests/desktop.mjs $env:M3_EXE
node rust/backend/tests/chat.mjs
Remove-Item Env:M3_EXE
node rust/backend/tests/electron.mjs
node rust/backend/tests/electron.mjs desktop/dist/win-unpacked/ALEMBIC.exe
```

- 设置 M1_BROWSER 为 Chrome 的绝对路径后，desktop.mjs 还会在空数据目录打开 Vue 向导，留空供应商显示名称，手动添加模型并完成两步初始化。离线测试不发起模型请求。
- 在仓库根目录执行 `$env:M3_SLOW_SPLASH='1'; node rust/backend/tests/electron.mjs` 可模拟后端先就绪的场景。测试将启动页导航延后 1.5 秒，检测重叠加载，并验证主界面鉴权及托盘退出。正常启动和慢启动均已通过。延迟仅在测试中生效。
- 隔离导入与代理测试在空 PATH 下完成两次启动，至健康检查分别为 845 ms 和 47 ms，bootstrap 后工作集分别为 12.9 和 12.8 MiB。未加载 Python 或旧核心 DLL。没有清空系统缓存，不能推断与 Python 版的性能差异。Rust EXE 约 20.2 MiB，未压缩应用目录约 697 MiB。
- 早期本地 Electron 和单独构建的 asInvoker 测试版均已验证页面鉴权、托盘创建与退出函数触发的后端回收。普通进程直接启动带管理员清单的主程序返回 EACCES。正式安装版仍需实测托盘菜单交互和崩溃恢复。
- 2026-12-19 实测 44 项默认 Rust 测试、8 项打包与卸载测试通过。完整构建生成约 203 MiB 的未签名 NSIS 安装包，补充目录保护后复用前端重新打包。安装包和包内后端的 SHA-256 均与 release.json 匹配。包内 EXE 已通过 chat.mjs 的鉴权、SSE、取消、工具与真实沙盒回放。未执行安装器。
#### 2026-12-23 本机验收记录

- 基线为 Windows 11 家庭版 x64、非管理员，源码基于 612dba6，另含本轮许可清单生成及验收改动。完整构建后复用前端重打包，未执行安装器。最终未签名安装包 ALEMBIC-Setup-0.1.0-x64.exe 共 216577349 字节，SHA-256 为 e6f9b1f212074512969d359298528d5079cf54d4b97b82c44d5ff2368f38c6c3。解压应用约 706.6 MiB。安装器与 release.json、SHA256SUMS.txt 一致，从 NSIS 内层压缩包提取的后端、许可、Python、Git Bash、pasta、app.asar 和安装脚本与未压缩目录逐一匹配。
- 包内后端 SHA-256 为 e0b0a9ad1821f7ab55370c945d7ec933d50dd96121ac67fe0f07b2f2c60c6cf6。空 PATH 新建临时目录，Chrome 初始化、鉴权、SSE、取消、四终端工具回放通过。三次启动至健康检查为 52 / 23 / 23 ms，bootstrap 后工作集 13.2 / 12.7 / 12.8 MiB。未清系统缓存，不代表干净机冷启动。普通与延迟启动的本地 Electron 均通过托盘创建、退出和后端回收。
- 10 项打包、发布和卸载脚本测试通过。独立运行库回放验证 Node 26.13.1、Python 3.13.18、pnpm 12.21.0。内置 Python 仅供 Agent 命令使用。
- 从 28144f8 和本轮安装包提取后端，独立目录不带运行库。设置 M3_PREVIOUS_EXE 为旧后端绝对路径再执行 desktop.mjs，验证旧版导入、备份、新版读取、强制结束后重新启动、旧版读取备份。两个包同为 0.1.0，不计入 NSIS 跨版本升级。前一安装包 SHA-256 为 07f289b4a1e84bbb0b23fd5f86c1eee0af6c577d26f87b5fdcbb67dbbdfaf6f4。
- 核对七个缺少独立许可文件的 crate。match_token 使用同版本 html5ever 的 MIT 正文，已比对上游。selectors 按源码声明附 MPL-2.0。mac、fxhash 附 Apache-2.0 和已知源文件声明。adobe-cmap-parser、pdf-extract、type1-encoding-parser 按 Cargo 声明列明作者和 MIT 条款，未推定版权年份或持有人。node rust/backend/tests/release-notices.mjs 可指定包内 rust-notices.txt，验证正文标记与来源。此为工程核对，不代替分发合规审查。

### M4 清理旧版 Python 后端

**进入条件**：M3 所有验收项均有可复核的通过记录。记录候选安装包版本、SHA-256、测试机基线、升级前后状态、回退结果和可恢复的旧版本提交。任何未测或失败项均阻止进入 M4。

1. [ ] 固化行为基线。将工具注册表、权限、历史数据导入和协议差异转为无密钥的离线契约样本。移除验收脚本对 Python 注册表和虚拟环境的实时引用。
2. [ ] 切换开发和构建入口。将默认开发脚本切到 Rust，核对 CLI 的命令与退出行为，补齐仍需保留的功能。用 Rust 或 PowerShell 接管运行库下载、哈希验证和离线校验，验证干净环境无需系统 Python、uv 或 .venv。
3. [ ] 按引用关系清理旧 Python 服务、CLI、PyInstaller、LangChain、旧 DLL 工程及仅供旧版使用的依赖和测试。先迁移仍在使用的脚本、样本和资源，保留共享文档、插件协议、历史数据导入与回退说明。不得删除用户数据。
4. [ ] 保留 Agent 的 runtimes/win32-x64/python、运行库锁、许可、提示词、安装校验和沙盒执行权限。用空 PATH 验证 Agent 在工作区内运行内置 Python、拒绝越界写入、取消后回收子进程。普通后端启动和对话不得启动解释器。
5. [ ] 更新中英文 README、AGENTS.md、构建与运行库文档。在没有系统 Python 的 Windows x64 环境从干净检出构建，重跑 Rust 离线、前端、Electron、安装升级、回退与卸载验收，记录包体积和残留引用检查结果。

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

## Windows 终端实机验证

命令和后台任务通过 `terminal` 选择解释器。审批前固定终端，未指定时使用会话请求时的偏好。PowerShell 与 CMD 继续使用低完整性受限令牌。PowerShell 仅对完整匹配的 `wsl --status` 和附带固定退出码回显的查询调用系统状态接口，不放行任意 WSL 参数或追加命令。

Linux Bash 使用 `terminal: "wsl"`。本机验证环境为 WSL2 Ubuntu 24.04、默认非 root 用户、标准 /mnt 盘符映射。依赖可信的默认发行版、用户命名空间、unshare、mount、chroot、setpriv 和 Bash。隔离后仅挂载只读运行库、命令、有限设备、可写工作区和私有临时目录，独立网络命名空间通过 pasta 访问 IPv4 公网，未挂载宿主盘根目录。含符号链接或多重硬链接的工作区会拒绝启动。初始化失败不回退，状态列表检测 wsl.exe 和网络组件，实际能力在启动时检查。

Git Bash 使用 `terminal: "gitbash"`，依赖 Program Files 下的 Git for Windows 及固定版本的 Bash 和 MSYS。每次任务创建独立 Windows AppContainer 和程序副本，低完整性、移除可移除特权、仅当前工作区和 internetClient 两个能力、只读运行目录、私有 /tmp 和终止进程树的 Job Object。进程在挂起时校验容器身份、完整性和能力，任一失败均拒绝运行。MSYS 需要包身份才能创建信号管道，不能在普通 Windows 终端内嵌套启动。LPAC 实测会阻止 Bash 的 fork，故此处使用标准 AppContainer。Windows 安全策略可能使 MSYS 输出 LSA 查询警告，工具保留原始 stderr。

在仓库根目录运行 `cargo test --manifest-path rust/backend/Cargo.toml --locked --offline --test terminals -- --ignored --nocapture`，同一测试覆盖四终端、工作区与越界写入、Git Bash 跨工作区拒绝、Git 版本、私有临时目录、WSL 状态及两个 Bash 的取消回收。构建调试版后，设置 M3_TERMINALS=1 再运行 node rust/backend/tests/chat.mjs 可通过本地模型回放验证真实工具调用。
