# Rust 核心 + TypeScript 外壳迁移计划

本文描述把 ALEMBIC 的后端从 Python/FastAPI 迁移到 Rust 核心，同时保留 Electron + Vue 外壳与全部对外契约的工程计划。计划规定范围、顺序、交付物与验收门禁。

## 1. 目标与非目标

### 目标

- 后端收敛为一个 Rust 单二进制，作为 Electron 的 sidecar 运行，直接监听本地回环端口，提供现有 REST 与 SSE。
- Electron 继续负责窗口、托盘、静态前端、`/api` 反代、安装器与卸载；Vue 前端零改动或仅类型来源调整。
- 对外契约（URL、JSON 字段、SSE 帧、错误码）保持兼容，桌面壳的启动参数与端口文件协议保持兼容。
- 保留现有安全语义：工作区边界、审批失败关闭、命令沙盒、密钥不回显、取消可传播。
- 分发形态简化为“Electron + 一个核心二进制”，不再携带 Python 解释器与后端依赖。

### 非目标

- 不重写前端与交互设计。
- 不改变会话数据的用户可见含义；压缩、子代理、审批的产品行为保持一致。
- 不强制一次性移除 `runtimes/win32-x64`：这是提供给被操作用户命令的 Python/Node/pnpm，与核心实现语言无关。
- 不在迁移期间引入新的产品能力。

## 2. 现状基线

### 2.1 运行形态

- Electron `desktop/main.js` 生成随机 `ALEMBIC_TOKEN`，以 `ALEMBIC_PORT=0`、`ALEMBIC_PORT_FILE=<dir>/sidecar.json` 启动 `dist/alembic-backend/alembic-backend.exe`，读取端口文件后加载页面。
- `desktop/frontend-server.js` 提供 `frontend/dist` 并把 `/api` 反代到 sidecar；首个 `/?token=` 写入 HttpOnly Cookie，API 同时接受 Bearer。
- 后端入口 `web/__main__.py`：绑定端口、输出 `ALEMBIC_PORT=`、写 `sidecar.json`、交给 uvicorn 运行 FastAPI。
- 每轮对话在服务端工作线程内跑 agent，事件经 `queue.Queue` 交给主线程写 SSE；审批与提问靠工具线程阻塞等待浏览器回执。

### 2.2 模块与接口盘点

- 工具：`tools/registry.py` 汇总 39 个 `ToolSpec`（39 个模型可见工具名），含文件、补丁、文档、图片、网页、命令、进程、Git、待办、提问、子代理、天气、Mock。
- Agent：LangChain `create_agent`（LangGraph）+ 自定义中间件（重试、重复调用提醒、暴露/延迟执行、审批、并行闸门、工具超时）；另有可选文本 ReAct 引擎。
- 会话：`agents/context.py` 维护模型上下文与 `display_messages`，落盘 `memory/<session>.json`；压缩走前缀回放摘要。
- 子代理：`agents/subagents/` 负责任务表、前台/后台、审批路由、完成通知与内部续跑；子级深度 1。
- 配置：`config/settings.py` 读环境变量；`config/store.py` 持久化供应商、工具、工作区、偏好、权限、提示词、角色。
- 扩展：`extensions/` 包含 MCP、Skills、以及以 Python 文件为入口的原生插件（受信代码，默认禁用）。
- Web：`web/server.py` 约 70 条路由；三条 SSE 流：`/api/chat`、`/api/processes/events`、`/api/subagents/events`。
- 打包：`packaging/backend.spec` 用 PyInstaller 产出 `dist/alembic-backend/`，随包带 `runtimes/win32-x64`；`build-release.ps1` 校验 `resources/backend/alembic-backend.exe` 与运行时清单。
- 测试：`tests/*_test.py` 全离线，当前 813 个用例。

### 2.3 迁移期间必须保持的语义

- SSE 帧格式 `event: xxx\ndata: {json}\n\n`，未知事件忽略。
- 事件名与载荷保持不变：`meta`、`delta`、`thought`、`tool`、`tool_output`、`tool_result`、`approval`、`question`、`question_timeout`、`question_expired`、`todo`、`compacted`、`compaction_started/completed/failed`、`done`、`error`、`cancelled`、`image_started/image/image_failed`、`subagent_started/progress/backgrounded/completed`、`praise`。
- 中间件顺序：retry → 重复调用提醒 → 暴露/延迟执行 → approval → 并行闸门 → 工具超时；不设单轮模型/工具调用次数上限。
- 审批无超时，流关闭按拒绝；提问默认阻塞，`QUESTION_MODE=timed` 时超时返回 pending 且问题仍可回答。
- 子代理：深度 1、同父会话模型请求 FIFO、前台超时转后台、完成通知触发一次内部续跑、`wait_agent` 不消费通知不转后台。
- 命令执行只能经沙盒启动；沙盒不可用时 `sandbox_unavailable`，不回退宿主机。
- 会话上下文与 `display_messages` 分离；图片不进历史；压缩只改模型上下文。

## 3. 目标架构

### 3.1 进程与职责

> 术语：本文的“TypeScript 外壳”指 Electron 主进程与外壳脚本层（窗口、托盘、静态服务、sidecar 生命周期）。它当前是 JavaScript（`desktop/main.js` 等），可迁移到 TypeScript。Vue 是渲染层，和外壳不是同一层；两者都跑 JavaScript/TypeScript 生态，但职责不同。

```text
Electron main (Node；可迁移到 TypeScript)
  ├─ 窗口 / 托盘 / 安装器 / 卸载 / 自动启动
  ├─ frontend-server (静态资源 + /api 反代 + Cookie)
  └─ spawn alembic-core.exe（loopback HTTP + SSE）

alembic-core (Rust)
  ├─ axum 路由与 SSE
  ├─ agent 循环、中间件、压缩
  ├─ 模型协议（OpenAI / Anthropic / Responses）
  ├─ 工具执行、审批、提问、子代理
  ├─ Windows 沙盒与进程树
  └─ 配置 / 会话 / 日志 / 度量

frontend (Vue 3 + TypeScript) —— 仅通过现有 /api 契约访问
```

### 3.2 Cargo 工作区

```text
crates/
  alembic-core/        # main、启动、装配、sidecar 端口文件、版本握手
  alembic-config/      # 环境变量、路径、数据目录迁移
  alembic-store/       # models/tools/workspace/preferences/permissions/prompts/roles
  alembic-session/     # 会话文件、display 上下文、压缩记录
  alembic-llm/         # 三种协议、流式解析、用量与缓存桶、重试
  alembic-agent/       # 循环、中间件、并行闸门、超时、重复提醒
  alembic-tools/       # 文件/补丁/搜索/网页/文档/图片/Git/待办/天气/Mock
  alembic-policy/      # 权限规则、审批策略、命令策略、只读判定
  alembic-subagents/   # 任务表、准入、通知、审批路由
  alembic-sandbox-win/ # 受限令牌、完整性、ACL、Job Object、临时目录
  alembic-ext/         # MCP、Skills、插件宿主边界
  alembic-prompts/     # 系统提示词分段与角色提示词
  alembic-proto/       # REST/SSE 契约类型与 JSON Schema
  alembic-cli/         # 与 main.py 对等的命令行入口
```

### 3.3 通信与进程契约

- 保持 HTTP + SSE，不引入 stdio RPC：前端契约、反代、鉴权、调试工具都可直接复用。
- 启动参数保持 `ALEMBIC_TOKEN`、`ALEMBIC_PORT=0`、`ALEMBIC_PORT_FILE`；核心写出同样的 `sidecar.json`。
- `/api/health` 增加 `core_version` 与 `contract_version`；Electron 在加载页面前校验，不匹配则显示明确错误而不是静默降级。
- 旧前端在迁移期可同时连接 Python 与 Rust 核心（双端口），便于双跑对比。

### 3.4 数据兼容

- 会话文件继续写 `memory/<session>.json`，字段名与嵌套结构以现有 `SessionStore` 为准；新增字段必须可选。
- 配置继续写 `data/*.json`；首次迁移沿用现有“只复制不删除”的规则。
- 写文件采用临时文件 + 原子替换；读取兼容旧版本字段，未知字段原样保留。
- 压缩记录 `compaction_log`、`display_messages`、`meta` 的顺序与语义不变。

## 4. 迁移策略

采用绞杀者模式，原则如下：

1. **契约先行**：先把 REST/SSE/数据格式固化为 schema 与 golden fixture，再写实现。
2. **只读先行**：先替换无副作用的读接口与只读工具，任何写路径最后迁移。
3. **不双写**：同一时刻只有一个核心拥有会话写入权；双跑只做影子对比，不并行写盘。
4. **按风险推进**：文件读 → 文件写 → 命令 → 沙盒 → 子代理 → 扩展。
5. **随时可回退**：Electron 通过环境变量或配置选择核心实现；Python 后端在 P8 前保持可构建、可运行。
6. **测试即契约**：Python 侧用例逐步转为黑盒契约测试；Rust 侧保留单元测试与集成测试。

双跑方式：

- 录制：Python 核心在测试环境记录请求、响应、SSE 帧序列。
- 回放：同一请求打到 Rust 核心，按事件类型与字段做归一化比对。
- 只对只读接口启用影子流量；写接口只做单测与显式集成测试。

## 5. 阶段计划

每个阶段以“退出条件”为门禁；未满足不得进入下一阶段。

### P0 契约冻结与基线

**范围**

- 生成 REST 路由清单、请求/响应 schema、SSE 事件清单与字段表。
- 固化会话与配置文件的样例 fixture，覆盖压缩、子代理、审批、提问、图片事件。
- 建立性能基线：冷启动、空闲内存、单轮 SSE 延迟、并行工具吞吐、50 并发 SSE 连接。
- 确认扩展面策略：MCP + Skills 为主，Python 插件宿主作过渡（见 6.6）。

**交付物**

- `alembic-proto` 的 schema 与 TypeScript 类型生成方案。
- `tests/contract/` 录制/回放工具与首批 fixture。
- 基线报告（数值入库，不含排期）。

**退出条件**

- 任一接口字段变更必须同时更新 schema 与 fixture，CI 检查失败即阻断。
- Python 核心与录制器在固定 fixture 上稳定复现。

### P1 Rust 核心骨架与进程契约

**范围**

- axum 服务、token 鉴权、端口绑定、`sidecar.json`、`/api/health`、`/api/bootstrap` 骨架。
- 配置与路径解析、数据目录初始化与迁移（只复制不删除）。
- 日志与 tracing：写入 `%LOCALAPPDATA%/Alembic/logs`，密钥与请求头脱敏。

**交付物**

- `alembic-core.exe` 可被 Electron 拉起并完成健康检查。
- 版本握手与不匹配提示。

**退出条件**

- Electron 使用 Rust 核心可打开空会话页面，`/api/health`、`/api/bootstrap` 通过契约测试。
- 冷启动与空闲内存达到 P0 基线设定的目标区间。

### P2 配置、数据与会话只读 API

**范围**

- 供应商/模型、工具设置、工作区、偏好、权限、提示词、角色的读写（先读后写）。
- 会话列表、历史消息、todo、附件元数据的读取。
- 工作区文件浏览与单文件读取。
- 密钥字段的 `value_set`、`clear`、`hint` 语义。

**交付物**

- 与 Python 核心字段一致的 JSON 输出。
- 数据往返测试：读旧文件 → 写回 → 再读，字段不丢。

**退出条件**

- 所有只读端点契约测试通过；写配置的用例在隔离目录中通过。
- 旧数据目录可直接启动，无需手工迁移。

### P3 只读工具与文档/网页能力

**范围**

- 文件读、搜索、查找、`file_stat`、`read_image`、`read_document`（PDF/Office/文本）、`fetch_url`、`web_search`、`download_file`、`todo_write`、时间与天气、Mock。
- 工具注册表单一来源：`ToolSpec` 等价物（描述、字段、能力矩阵、暴露策略、超时）与实现同文件。
- 请求暴露：常驻/延迟、`tools_search`、`deferred_tool_call`。

**交付物**

- 文档解析与网页抽取的 fixture 对比报告（同一输入输出差异清单）。
- 网络访问策略：内网地址拒绝、重定向上限、响应大小上限、注入提示。

**退出条件**

- 只读工具契约与 fixture 全部通过；不触发审批或写盘。
- 浏览器渲染路径（如启用）只经显式配置，失败关闭。

### P4 模型协议与 Agent 循环

**范围**

- OpenAI Chat Completions、Anthropic Messages、OpenAI Responses 三种流式协议；工具调用增量拼装、思考档位、用量与缓存桶。
- Agent 循环：单轮可多步、无次数上限、取消在下个分片生效、已生成内容落盘并带停止标记。
- 压缩：前缀回放摘要、触发比例、保留预算、失败重试。
- 中间件：重试、重复提醒、并行闸门、工具超时；先只读工具。

**交付物**

- 录制流回放测试：分片边界、工具调用分片、错误与重试。
- 取消测试：命令/子代理未涉及，仅模型流与工具调用。

**退出条件**

- 三种协议的录制回放全部通过；取消后会话文件与事件序列符合既有语义。
- 前缀缓存行为通过请求字节比对（同一历史两次请求的稳定前缀一致）。

### P5 写工具、审批与会话写路径

**范围**

- 写文件、编辑、补丁、批量编辑、建目录、删除、移动、复制、Git 操作、图片生成。
- 审批引擎：规则顺序、模式默认、命令策略、风险分级、始终允许键、失败关闭。
- 会话写入：用户消息、附件、分支、标题、压缩记录、删除。
- 子代理之外的提问通道（阻塞模式）。

**交付物**

- 审批矩阵测试：允许/询问/拒绝/计划模式/编辑模式/免审批。
- 路径逃逸、读后写、stale read、覆盖保护等安全用例。

**退出条件**

- 所有写工具与审批契约通过；不存在未审批即执行的路径。
- 取消、断流、EOF 全部按拒绝或未回答收口。

### P6 命令执行、Windows 沙盒、后台进程与子代理

**范围**

- `run_command`、后台进程管理、日志与停止、进程树结束。
- Windows 沙盒：受限令牌、Low 完整性、ACL、工作区 SID、任务临时目录、允许工作区外只读授权。
- 子代理：任务表、深度 1、模型请求 FIFO、前台转后台、完成通知、审批路由、取消传播。
- `wait_agent`：收件箱等待、10s–1h、不消费通知、不转后台。

**交付物**

- 沙盒一致性测试矩阵：写入允许/拒绝、删除、临时目录、环境变量白名单、无沙盒时失败关闭。
- 子代理并发与取消测试：父轮取消、单任务停止、后台完成续跑。

**退出条件**

- 命令工具在无沙盒环境一律返回 `sandbox_unavailable`。
- 子代理行为与既有事件、通知、审批路径一致；父轮正常结束不置位取消事件。

### P7 提问 timed 模式、扩展与 CLI

**范围**

- 提问：`QUESTION_MODE=blocking|timed`、`timeout` 参数、`-1`、pending 结果、晚回答进入模型、`question_timeout` / `question_expired` 事件。
- 扩展：MCP 客户端（stdio / streamable HTTP / SSE）、Skills 发现与加载、插件宿主 v1 与协议、`extensions.json` 兼容读写。
- CLI：单轮、交互、会话列表/切换/清理、`/status`、`/compact`、`/approvals`。

**交付物**

- 提问的阻塞/超时/晚回答端到端测试。
- MCP 与 Skills 的契约测试 fixture；fixture 插件的宿主调用、取消、超时与崩溃测试。
- 扩展设置页的“兼容模式”状态与宿主缺失提示；默认安装包不含 Python 与宿主文件。

**退出条件**

- timed 模式在超时后问题可回答，且晚回答以内部消息交给模型。
- MCP 与 Skills 行为与现状一致；插件工具默认禁用、延迟、需审批。
- 宿主未启用或缺失时插件工具失败关闭，核心不出现任何进程内 Python 执行路径。

### P8 外壳切换、打包与 Python 退役

**范围**

- Electron 默认启动 Rust 核心；保留 `ALEMBIC_BACKEND` 兼容开关用于回退。
- 打包：`packaging/` 产出 `alembic-core.exe`；`resources/backend` 布局、NSIS 校验、安装后脚本、卸载流程同步。
- 可选插件宿主作为独立载荷发布，默认安装包不包含；安装器与卸载器不依赖它。
- 数据与设置兼容窗口：新核心可读旧数据；旧核心不要求读新数据。
- 删除 Python 后端、PyInstaller spec 与相关依赖；保留 `runtimes/win32-x64` 供用户命令使用。

**交付物**

- 安装包体积、启动时间、空闲内存的前后对比。
- 升级/降级演练记录：安装、覆盖升级、回退到上一版本、卸载（含删除用户数据选项）。

**退出条件**

- 安装包可安装、可启动、可卸载；核心二进制签名校验通过。
- 全部契约测试、沙盒测试、子代理测试与安全回归通过。

## 6. 关键设计决策

### 6.1 通信

选择 loopback HTTP + SSE。理由：复用现有前端契约、反代与鉴权；SSE 天然支持逐事件推送；调试可用普通 HTTP 工具。不采用 stdio RPC，避免为流式事件再设计一套帧协议。

### 6.2 并发模型

- 全局 tokio 运行时；每会话一个串行执行权（对应现有会话锁）。
- 每轮持有取消令牌；工具、模型流、子代理都观察同一令牌。
- 每步并行工具数由信号量限制（默认 10）；工具声明超时用合作式取消事件。
- 子代理模型请求按父会话 FIFO 准入；子代理深度固定 1。

### 6.3 会话与上下文

- 模型上下文与 `display_messages` 分开存储，压缩只替换前者。
- 幂等写入：临时文件 + rename；进程崩溃后以最后一次完整写入为准。
- 事件序列号与前端恢复逻辑保持兼容。

### 6.4 模型协议

- 每个协议一个流式解析器，输出统一的内部分片（文本、思考、工具调用增量、用量、结束原因）。
- 工具调用按 index 拼装；参数 JSON 容错规则与现状一致。
- 错误分类：网络、限流、鉴权、上下文溢出；重试只对可重试类别生效，取消不重试。

### 6.5 Windows 沙盒

- 直接调用 Win32：`CreateRestrictedToken`、`SetTokenInformation`、ACL 编辑、Job Object 绑定、完整性级别。
- 临时目录按任务创建并在结束后删除；环境变量白名单；模型密钥不继承。
- 任何准备失败返回 `sandbox_unavailable`，不降级到宿主机。

### 6.6 扩展面：MCP + Skills 为主，Python 插件宿主作过渡

**决策**

- 长期主路径只有两条：**MCP**（stdio / streamable HTTP / SSE）承载外部工具，**Skills**（`SKILL.md` + 资源）承载可复用的指令与工作流。
- 原生 Python 插件不再进入 Rust 核心进程，只通过独立的 `alembic-plugin-host` 子进程执行。该宿主是**过渡组件**：默认关闭、不进入默认安装包、不参与核心启动，存量插件迁移完成后移除。

**职责边界**

| 层 | 负责 | 不负责 |
| --- | --- | --- |
| Rust 核心 `alembic-ext` | 扩展发现与配置、MCP 客户端、Skills 目录与加载、工具注册、审批与暴露策略 | 不导入、不执行任何 Python 插件代码 |
| `alembic-plugin-host` | 按 `plugin.json` 的 `entrypoint` 执行一个插件函数，返回文本结果 | 不发现插件、不注册工具、不访问模型、不继承密钥 |
| Electron / Vue | 扩展设置页、启用开关、宿主缺失提示 | 不直接执行插件 |

**核心侧行为**

- 继续读取 `data/extensions.json`，保持 `tools` / `mcp` / `skills` 三组配置与现有默认目录（`ALEMBIC_HOME/extensions/{tools,mcp,skills}`）不变。
- 插件发现规则保持现状：只读 `plugin.json`，校验 `version=1`、`id`、工具名、`inputSchema`、`entrypoint` 必须在插件目录内且为 `file.py:function`；发现阶段不导入代码。
- 插件工具仍以 `source="plugin"` 注册，默认禁用、默认延迟（schema 不随请求下发）、风险等级 `exec`、执行前必须审批；`allowed-tools` 不授予权限。
- 核心调用宿主时传入：`plugin_id`、`tool`、`entrypoint`、插件根目录、参数 JSON、工作区路径、超时；不传模型密钥与无关环境变量。

**宿主协议 v1（stdio JSON-RPC 2.0）**

| 方法 | 方向 | 说明 |
| --- | --- | --- |
| `initialize` | 核心 → 宿主 | 协商协议版本、宿主版本，返回支持的能力 |
| `ping` | 核心 → 宿主 | 存活检查，用于懒启动后的就绪确认 |
| `call` | 核心 → 宿主 | 执行一个插件工具，带 `call_id`、`timeout_ms`、`cwd`、`args` |
| `cancel` | 核心 → 宿主 | 按 `call_id` 请求停止；宿主应尽快返回取消错误 |
| `shutdown` | 核心 → 宿主 | 退出；核心在应用退出、卸载、禁用插件时调用 |

- stdout 只承载协议帧，stderr 只写日志并脱敏；协议帧一行一个 JSON。
- 结果统一为 `{content: [{type: "text", text}], is_error: bool}`；宿主异常映射为 `plugin_host_error`，崩溃映射为 `plugin_host_unavailable`。
- 超时按“先 `cancel`、再等待、最后结束进程”的顺序收口；超时与取消都不算成功。

**生命周期与失败关闭**

- 懒启动：第一次调用插件工具时才启动宿主；空闲后退出；下次调用重新启动。
- 宿主缺失、版本不匹配、启动失败时，插件工具返回 `plugin_host_unavailable` / `plugin_host_version_mismatch`，并提示迁移到 MCP 或安装兼容组件；不静默跳过、不回退到进程内执行。
- 宿主崩溃时，所有在途调用失败；同一会话内不自动重试，避免重复副作用。
- 应用退出、卸载、关闭插件组时，核心必须结束宿主进程；插件根目录不可写、路径逃逸、schema 非法继续按现有规则拒绝。

**分发与开关**

- 默认安装包不包含 Python 与插件宿主：MCP + Skills 开箱即用。
- 兼容组件单独分发（`plugin-host/` 载荷或独立安装项），由设置项 `extensions.plugin_host.enabled`（默认 `false`）与显式路径启用；核心只在启用且检测到插件时启动。
- 设置页保留三组扩展；插件组标注“兼容模式”，宿主未安装时给出安装入口，不阻塞 MCP 与 Skills。
- 宿主组件有自己的版本号，与核心协议版本分别校验；核心不为旧宿主做兼容分支。

**迁移与退出**

- 新装用户只见 MCP + Skills；存量插件用户在升级后看到一次迁移提示，可选择安装宿主继续使用，或把插件改写为 MCP server / Skill。
- 宿主代码独立于核心仓库发布节奏；当存量插件迁移完成后，删除宿主载荷与核心中的宿主启动分支，核心不再保留任何 Python 执行路径。

**验收**

- MCP：stdio 与 streamable HTTP 的发现、调用、取消、超时、鉴权头与错误映射与现状一致。
- Skills：目录发现、启用开关、目录渲染、`load_skill`、`read_skill_resource`、资源大小与路径限制与现状一致。
- 插件宿主：用 fixture 插件验证发现、审批、调用、取消、超时、崩溃、缺失宿主、版本不匹配；默认安装包中确认不存在 Python 与宿主文件。


### 6.7 文档与网页

- PDF、DOCX、PPTX、XLSX、HTML 正文抽取以 fixture 对比为准；允许“可读性等价”而不要求逐字节一致。
- 动态渲染用 CDP 驱动已安装的 Chromium/Edge；不可用时返回明确错误，不静默降级为静态抓取。
- 渲染与网络访问沿用现有 SSRF 防护与大小上限。

## 7. 测试与验收

### 契约测试

- REST：路径、方法、状态码、字段、错误码。
- SSE：事件顺序、必填字段、结束哨兵、断流行为。
- 数据：会话与配置文件的读旧写新、未知字段保留。

### 行为测试

- 审批矩阵、路径安全、命令策略、取消与断流、压缩触发与失败、子代理并发与通知、提问 timed 与晚回答。
- 沙盒矩阵：允许写、拒绝越界、临时目录、环境变量、无后端失败关闭。

### 双跑对比

- 只读端点与只读工具做影子对比；差异按字段归一化后必须为空，或登记为已知差异并附原因。
- SSE 对比忽略时间戳与随机 ID，保留事件顺序与语义字段。

### 性能验收（数值以 P0 基线为准）

- 冷启动、空闲内存、单轮首帧延迟、工具调用开销、50 并发 SSE 下的稳定性。
- 二进制体积与安装包体积。

### 安全回归

- 密钥不回显、日志脱敏、路径逃逸、审批失败关闭、沙盒不降级、插件默认禁用。

## 8. 分发与升级

- 产物：`alembic-core.exe` + 数据目录 + 前端静态资源；Electron 仍是唯一入口。
- 安装器：NSIS 的必需文件校验、安装后运行时校验、卸载清理同步改为核心二进制；安装失败回滚逻辑保持。
- 兼容：`/api/health` 的 `contract_version` 不匹配时，外壳提示“核心与界面版本不一致”，不进入对话。
- 回退：安装包保留上一版本核心文件的回退路径；配置与数据向后兼容，降级只保证读旧数据。
- 签名：核心二进制与安装包统一签名；校验失败拒绝启动。
- 可选组件：插件宿主单独分发与签名，不改变默认安装内容；缺失时只影响插件工具。

## 9. 风险登记

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| 文档解析与 Python 库结果不一致 | 用户可见内容差异 | fixture 对比、允许等价差异、逐格式验收 |
| 浏览器渲染依赖 | 网页抓取退化 | CDP 驱动本机浏览器；不可用时明确报错 |
| Windows 沙盒细节遗漏 | 安全边界失效 | 沙盒矩阵测试、失败关闭、与现有实现逐项对照 |
| 模型流式边界差异 | 工具调用丢失、重复输出 | 录制回放、分片级测试、三种协议分别验收 |
| 会话文件字节不兼容 | 历史丢失或无法加载 | 只读旧格式、原子写、未知字段保留、往返测试 |
| 原生插件不可用 | 存量用户功能缺失 | MCP + Skills 为主；独立 Python 宿主作过渡，默认关闭、失败关闭、迁移后移除 |
| 宿主进程重新引入 Python 依赖 | 分发与安全回归 | 宿主不进默认安装包；独立版本与载荷；默认关闭；卸载与退出必须结束进程 |
| 双跑期间行为漂移 | 难以定位差异 | 契约冻结、只读影子对比、差异登记 |
| 打包遗漏文件 | 安装后无法启动 | 安装后校验、Plan/冒烟、升级与卸载演练 |
| 团队 Rust 经验不足 | 缺陷率上升 | 先做只读与工具层，核心循环最后切换；统一错误与日志规范 |

## 10. 附录

### 10.1 Python 模块到 Rust crate 映射

| 现有模块 | 目标 |
| --- | --- |
| `config/settings.py`、`config/storage.py` | `alembic-config` |
| `config/store.py`、`config/permission_rules.py`、`config/roles.py` | `alembic-store`、`alembic-policy` |
| `agents/agent.py`、`agents/loop_guard.py`、`agents/context.py`、`agents/compaction.py` | `alembic-agent`、`alembic-session` |
| `agents/model_factory.py`、`agents/anthropic_messages.py`、`agents/responses_messages.py`、`agents/usage.py`、`agents/prompt_cache.py` | `alembic-llm` |
| `agents/approval.py`、`agents/permission_service.py` | `alembic-policy` |
| `agents/subagents/*` | `alembic-subagents` |
| `tools/*` | `alembic-tools` |
| `tools/sandbox/*` | `alembic-sandbox-win` |
| `prompts/*` | `alembic-prompts` |
| `extensions/mcp.py`、`extensions/skills.py` | `alembic-ext` |
| `extensions/plugins.py` | `alembic-ext`（发现/注册/校验）+ `alembic-plugin-host`（可选过渡组件，见 6.6） |
| `web/server.py`、`web/runtime.py`、`web/approvals.py`、`web/questions.py`、`web/event_hub.py` | `alembic-server` |
| `main.py` | `alembic-cli` |
| `desktop/*`、`frontend/*` | 保持 TypeScript/Vue，仅改核心定位与版本握手 |
| `packaging/*` | 改为校验与打包 Rust 核心 |

### 10.2 REST 路由分组

`/api/health`、`/api/bootstrap`、`/api/providers*`、`/api/tools*`、`/api/preferences`、`/api/prompts*`、`/api/roles*`、`/api/role-chat`、`/api/permissions`、`/api/workspaces*`、`/api/workspace/*`、`/api/sessions*`、`/api/chat`、`/api/approvals*`、`/api/questions/*`、`/api/processes*`、`/api/subagents*`、`/api/extensions*`、`/api/sandbox/status`。

### 10.3 三条 SSE 流

| 流 | 事件 |
| --- | --- |
| `POST /api/chat` | `meta`、`delta`、`thought`、`tool`、`tool_output`、`tool_result`、`approval`、`question`、`question_timeout`、`question_expired`、`todo`、`compacted`、`compaction_*`、`image_*`、`subagent_*`、`praise`、`cancelled`、`done`、`error` |
| `GET /api/processes/events` | `process_started`、`process_completed` |
| `GET /api/subagents/events` | `subagent_started`、`subagent_progress`、`subagent_backgrounded`、`subagent_completed`、`approval`、`praise` |

### 10.4 迁移期开关

- `ALEMBIC_BACKEND`：显式指定核心可执行文件，沿用现有开发用法。
- 外壳配置或环境变量选择 Python/Rust 核心（迁移期临时能力，P8 删除）。
- 双跑脚本只读、独立数据目录、独立端口，不与生产数据混用。

### 10.5 扩展面迁移状态

| 扩展面 | 核心支持 | 默认状态 | 迁移后处置 |
| --- | --- | --- | --- |
| MCP（stdio / streamable HTTP / SSE） | Rust 原生客户端 | 按用户配置，工具默认延迟 | 长期保留 |
| Skills（`SKILL.md` + 资源） | Rust 原生发现与读取 | 按用户配置 | 长期保留 |
| 原生 Python 插件 | Rust 负责发现与注册，执行走独立宿主 | 插件默认禁用；宿主默认不安装、不启动 | 存量迁移完成后移除宿主与核心启动分支 |

`extensions.json` 保持三组配置结构；插件宿主只增加可选开关与路径，不改变 MCP / Skills 的字段与默认值。

