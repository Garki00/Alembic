# ALEMBIC 仓库约定

## 核心原则

- 以当前检出的源码、`pyproject.toml`、`frontend/package.json`、`desktop/package.json` 和实际脚本为准。文档与实现不一致时，先核对实现，再同步文档。
- 行为改动先补测试，再改实现；后端测试全部离线，不调用真实模型、不访问外网。
- 先定位再修改。结合源码、日志与可复现步骤区分「已确认原因」和「待验证假设」，不按时间或模块接近推断根因。
- 保留与任务无关的本地改动；不恢复已删除的模块、旧入口或旧配置字段。
- 用户数据只写入 `settings.app_home`。安装后的代码目录可能只读，任何写入都走数据目录。
- 面向模型的文本（提示词、工具描述、工具返回值、Python docstring、前端 JSDoc）用英文；界面文案、CLI 提示、日志用中文。

## 仓库结构

| 路径 | 职责 |
| --- | --- |
| `main.py` | CLI 入口（argparse + `ChatCLI`），含 `/status`、`/compact`、`/approvals` 等命令 |
| `run_backend.py` | PyInstaller 入口，等价于 `python -m web` |
| `agents/` | 模型/工具/引擎装配、会话与压缩、审批、用量与缓存、可选文本 ReAct、`agents/subagents/` 子代理 |
| `config/` | 环境变量与路径解析、数据目录迁移、供应商/工具/工作区/偏好/提示词/角色持久化 |
| `prompts/` | 分层系统提示词（`sections/` + `builder.py`）、角色模式提示词（`role.py`）、项目上下文加载、Git 快照、ReAct 模板 |
| `tools/` | 工具实现与注册表、路径与命令策略、终端与进程、`tools/sandbox/` 命令沙盒 |
| `rust/backend/` | 独立纯 Rust 后端。新迁移在这里实现，工具通过 `src/tools/mod.rs` 注册。父目录 `rust/src/` 是既有 Python 兼容库 |
| `web/` | FastAPI：`/api` 路由、SSE、审批与提问中继、后台任务事件、鉴权 |
| `extensions/` | 原生插件、MCP 服务器、Skills 的发现与配置 |
| `frontend/` | Vue 3 + Vite + TypeScript + Pinia 界面 |
| `desktop/` | Electron 外壳：窗口、静态前端服务器、`/api` 反代、sidecar 生命周期、卸载界面 |
| `packaging/` | PyInstaller spec、发布编排、NSIS 脚本与安装位图、可移植运行时锁 |
| `scripts/` | 开发启动、配置重置、运行时下载；旧沙盒脚本归档在 `scripts/archive/` |
| `tests/` | `*_test.py`，全部离线 |
| `docs/` | 扩展、运行时、打包等专题说明 |
| `utils/` | 通用并行/缓存/性能辅助 |

`runtimes/`、`dist/`、`build/`、`desktop/dist/`、`.venv/`、`.tmp/` 是构建产物或本地缓存，不提交。

## 常用命令

从仓库根目录执行：

| 用途 | 命令 |
| --- | --- |
| 安装 Python 依赖 | `uv sync` |
| 安装前端依赖 | `cd frontend; npm install; cd ..` |
| 一键开发（后端 8000 + 前端 5173） | `.\scripts\dev.ps1` |
| 仅后端 | `.\.venv\Scripts\python.exe -m web` |
| 仅前端 | `cd frontend; npm run dev` |
| 前端类型检查与生产构建 | `cd frontend; npm run build`（`vue-tsc --noEmit && vite build`） |
| 后端测试 | `.\.venv\Scripts\python.exe -m unittest discover -s tests -p "*_test.py"` |
| 独立 Rust 后端测试 | `cargo test --manifest-path rust/backend/Cargo.toml --locked --offline`（首次先运行 `cargo fetch --manifest-path rust/backend/Cargo.toml --locked`） |
| 可移植运行时下载 / 离线校验 | `.\.venv\Scripts\python.exe scripts\provision_runtimes.py` / `--offline --verify` |
| 重置配置（保留会话） | `.\scripts\reset-config.ps1 -DryRun` / `-Backup` / `-IncludeSessions` / `-Force` |
| 构建 Windows 安装包 | `packaging\build-release.cmd` 或 `powershell -ExecutionPolicy Bypass -File packaging\build-release.ps1` |
| 仅构建后端产物 | `powershell -ExecutionPolicy Bypass -File packaging\build.ps1` |

`dev.ps1` 支持 `-BackendPort`、`-FrontendPort`、`-NoBrowser`、`-SkipInstall`，首次运行会在缺少 `frontend/node_modules` 时安装依赖（`--ignore-scripts`，源可用 `ALEMBIC_NPM_REGISTRY` 覆盖）。

## 实现与验证

- 后端使用 `unittest`。新增或修改模块时，在 `tests/` 增加或更新对应 `*_test.py`；沙盒相关用例用 `tests/sandbox_fake.py` 的假后端，不依赖已初始化的沙盒。
- 前端改动必须通过 `npm run build`；没有前端单测，界面行为由类型检查、构建和手动路径验证覆盖。
- 桌面外壳或打包脚本改动，至少执行 `packaging\build-release.ps1 -Plan`，并核对 `desktop/package.json` 的 `files` / `extraResources`、`packaging/nsis/installer.nsh`、`packaging/install/nsis-postinstall.ps1` 三处同步。不能完整构建时如实说明原因，不把未执行写成通过。
- 配置、权限、沙盒、路径校验的改动按失败关闭处理：新增分支要有拒绝路径，不允许「出错就退回宿主机/跳过校验」。
- 修复缺陷时在代码里用中文注释说明原因与依据；不靠增加兜底分支掩盖同步问题。
- 含非 ASCII 内容的 PowerShell 脚本必须保存为「UTF-8 with BOM」：Windows PowerShell 5.1 会把无 BOM 文件按当前 ANSI 代码页解析，中文会破坏引号与花括号配对，报出与真实逻辑无关的语法错误。
- 提交前检查 `git status`，确认没有把密钥、`data/`、`memory/`、`runtimes/`、`dist/` 或本机日志带进变更。

## 后端边界

- 纯 Rust 迁移以独立进程在无 Python 环境下完成真实调用为验收条件。新增实现和测试放在 `rust/backend/`。不通过调用 Python、扩展旧 DLL 或仅新增同名文件计算迁移进度。Python 版继续维护既有运行链，正式切换前不得混用两个后端写入同一份数据。

- 后端只提供 JSON 与 SSE，不提供 HTML/静态资源。不要在 `web/server.py` 挂 `StaticFiles` 或返回 `index.html`；桌面版由 `desktop/frontend-server.js` 提供前端并反代 `/api`。
- 工具清单只有一处：各工具模块里的 `TOOL_ENTRIES`（`ToolSpec` 声明与实现放在同一文件），`tools/registry.py` 只按固定顺序汇总为 `TOOL_SPECS`。前端设置面板、CLI、网页对话都从它派生，不在其他位置另写工具名或工具描述列表。
- 工作区依赖是隐式提示段（`prompts/sections/dependencies.py`），不是模型可调用工具，也不进入工具设置；存在命令工具时，它把内置 Python / Node.js / pnpm 的绝对路径和版本写入系统提示词。路径统一由 `tools.runtimes.bundled_runtimes()` 解析，打包后随 frozen 后端定位到 `runtimes/win32-x64`。
- 工具的模型可见描述与参数说明写在工具的 docstring 里，工具模块不再经过第二份描述表改写；UI 字段写在同一条 `ToolSpec.fields`。
- 请求暴露分「常驻 / 延迟」：`ToolSpec.defer` 决定 schema 是否随请求下发；延迟工具先在系统提示词里公布名称，由 `tools_search` 返回完整 schema，再经 `deferred_tool_call` 执行（执行时按真实工具名走审批）。
- 工具失败返回字符串 `Error: [code] message`，可选第二行提示，不抛异常。错误码为稳定的 lowercase snake_case。
- 文件与命令工具必须经过 `tools/paths.resolve_in_workspace`；越界返回 `path_escape`。覆盖已有文件前必须读过（`read_required`），读后被外部改动返回 `stale_read`。
- 中间件顺序固定为 retry → 重复调用提醒 → 工具暴露/延迟执行 → approval → 每步并行闸门 → 按工具声明的合作式超时。并行闸门按 `MAX_PARALLEL_TOOL_CALLS`（默认 10）限制同一批工具调用，超时在最内层、只覆盖工具自身执行。单轮不设模型/工具调用次数上限，循环由模型结束或用户取消。
- 重复调用提醒只提示不阻断：同一工具以完全相同参数连续调用时，在第 3/5/8 次（`REPEAT_TOOL_REMINDER_THRESHOLDS`）注入一条提醒。`ToolSpec.timeout` 声明单次调用的合作式预算，工具可用 `tools.context.current_tool_call_cancel()` 提前停止；未声明预算的工具不受影响。
- 一轮对话在服务端工作线程里跑 agent，事件经 `queue.Queue` 交给主线程写 SSE。不要在生成器里直接跑 agent：审批需要工具线程阻塞等待浏览器回执。
- 停止生成：前端先 `POST /api/sessions/{id}/cancel` 再断开 SSE；服务端置位 `threading.Event`，前台命令按进程树结束，同时停止当前会话的后台任务。`ChatSession` 在模型流的下一个分片处检查该事件；web 运行时还给模型 `_stream` 安装取消包装器，在下一分片抛出 `ModelStreamCancelled`（`BaseException`，避免被重试中间件重试），直接关闭上游 HTTP 流，而不是等 LangGraph 的模型任务跑完。已生成的部分回复会随本轮落盘并带 `alembic_stopped` 标记。切换会话只断开旧流时用 `?background=0`。
- 上下文压缩：`ChatSession.compact()` 通过 `on_compaction` 发送 `compaction_started` / `compaction_completed` / `compaction_failed`，完成后把条数、摘要与 `after_message` 位置写入 `SessionMeta.compaction_log`；前端以独立压缩提示渲染，刷新后按位置恢复，摘要可展开查看。手动压缩接口 `/api/sessions/{id}/compact` 返回同一个 `compaction` 记录；历史条数不足保留预算时，手动压缩会保留最后一条作为尾部、压缩其余，避免“点了压缩但什么都没发生”。
- 系统提示词由 `prompts/sections/` 的分段构建，`prompts/builder.py` 按「稳定 → 动态」排序后拼成一条 system 消息；用户选中的提示词（`data/prompts.json`）替换身份与规则两段，前缀、界面约定、工具指导与运行时公告仍然生效。工具描述不写进系统提示词，随请求的 `tools` 字段下发。每轮的当前时间附在用户消息末尾（`ChatSession._begin_turn`），系统提示词只保留时区，避免时间变化破坏整段历史的前缀缓存。
- 会话历史写 `memory/<session>.json`；压缩只替换模型上下文，`display_messages` 保留用户可见原文。不新增第二条写入路径。
- 供应商与模型以「供应商 + 模型列表」为单位；密钥字段永不回显（`value=""` + `value_set` + `hint`），空值表示保持原值，清空走 `clear`。
- 上游协议由 `api_mode` 决定：`openai`（chat completions）、`anthropic`（Messages）、`openai-responses`（Responses）。新增协议必须同时更新 `config.store.API_MODES`、`agents/model_factory.py`、供应商编辑器的模式选项与对应测试。
- 模型 `kind` 只有 `chat` 与 `image`：生图模型不参与对话选择，也不会被激活；`ModelStore.active_image()` 按当前供应商优先、其次全局的顺序取生图模型。
- `generate_image` 的工具声明、参考图校验和事件都在 `tools/imagegen.py`：参考图最多 4 张、单张 8 MB、必须位于工作区，结果写入 `.alembic/generated/`，事件为 `image_started` / `image` / `image_failed`。
- 带图片的用户消息只在本轮模型请求中注入图片内容块，持久化历史仍保存纯文本；需要图片时由 `read_image` 重新读取，不要把 base64 写进会话文件。
- 扩展：原生插件与 MCP 属于受信宿主代码，默认禁用；`allowed-tools` 不授予权限。发现阶段不导入插件代码。

## 命令执行与沙盒

- 所有命令只能经 `ToolContext.sandbox.spawn(...)` 启动。`tools/shell.py` 与 `tools/processes.py` 不允许直接 `subprocess.Popen`。
- 没有可用沙盒后端时返回 `sandbox_unavailable`，不回退到宿主机执行；POSIX 原生后端尚未实现，同样失败关闭。
- Windows 后端（`tools/sandbox/windows_acl.py`）用 `WRITE_RESTRICTED` 受限令牌 + Low 完整性：restricting SIDs 含 Everyone、工作区 SID、本次任务的临时目录 SID 与 logon SID；工作区 ACE 与临时 ACE 只授予写与删除，根目录对 Everyone 拒绝 `FILE_DELETE_CHILD` 并标记 Low。
- 工作区 SID 由规范化路径的 SHA-256 派生，同一工作区跨进程稳定；临时目录按 spawn 新建、结束即删除。
- 标签被拒绝（Win32 5）时，先给当前用户补一条最小的 `WRITE_OWNER` ACE 再重试；所有者或拥有 `WRITE_DAC` 的普通用户不需要提权或手动 icacls。
- 读取与网络不受沙盒的路径策略限制，但仍受 Windows ACL 与完整性级别约束；子进程的 `TMP` / `TEMP` 指向本次任务的私有临时目录。
- 子进程环境变量走 `tools/env.py` 白名单，模型密钥不继承；内置运行时目录排在 PATH 最前。
- 沙盒准备时会给内置 `runtimes/win32-x64` 补当前用户的读/执行 ACE，保证受限令牌能加载 Python DLL 和执行 Node/pnpm。
- `sandbox_access` 是任何模式都必须审批的只读动态授权：为工作区外的一个已存在目录补当前用户读/执行 ACE，写入仍只允许工作区和任务临时目录；整盘根目录与 Windows 系统目录拒绝授权。
- 命令策略（`tools/command_policy.py`）在审批之外：不可恢复的高危命令直接拒绝，可恢复的危险操作把原因带进审批卡片。它按文本匹配，不是 shell 解释器，也不是文件隔离边界。

## 审批与权限

- 判定顺序固定为：拒绝规则 → 询问规则 → 计划闸门 → alwaysAsk → 免审批放行 → 允许规则 → 模式默认。规则按「工具 + 命令 / 路径 / 域名」匹配，支持 `prefix:*`、`*` 通配与 `*` 工具名。
- 权限模式决定是否弹审批：计划 / 构建（默认）/ 编辑 / 免审批。计划模式在审批前拒绝非只读能力；编辑模式豁免工作区内 `permission_name=edit` 的文件编辑，并放行未被命令策略标记为 elevated 的命令；免审批仍受规则、命令策略与工作区路径限制。
- 工具能力矩阵（`read_only` / `destructive` / `side_effect_scope` / `risk_level` / `needs_approval` / `always_ask` / `allowed_in_plan_mode` / `permission_name`）的基行由工具声明的 `risk` 派生，覆盖字段写在工具模块的 `ToolSpec.capability`；`tools/registry.py` 只负责派发。新增工具必须给出准确 `risk`，不要在各处另写工具风险表。
- `run_command` 会尝试按命令内容判定只读：仅 Git Bash / WSL（POSIX）生效，解析器 + 命令/参数白名单，任何动态语法、未知命令或写选项都失败关闭；判定通过时本次调用按只读能力处理，规则仍优先。
- 用户规则存 `data/permissions.json`（可 allow / ask / deny）；工作区 `.alembic/permissions.json` 只读取 deny / ask，项目不能给自己授权。网页端在「设置 → 权限」编辑，接口为 `GET/PUT /api/permissions`。
- 模式属于会话：输入框右侧的模式按钮只改当前会话，设置里的权限模式是新会话的默认值；`POST /api/chat` 可带 `permission_mode` 单轮覆盖。
- `APPROVAL_ENABLED=false` 只去掉人工通道：模式或能力产生的询问按放行处理，显式询问规则按拒绝处理。
- 审批选项：允许本次 / 始终允许（本会话「工具 + 对象」）/ 拒绝。授权键按对象区分，写文件两种工具共用文件键，删除、移动、复制、建目录、下载各自独立。
- 审批等待没有超时：一直等到用户决定或对话流关闭；通道异常、断流、EOF 一律按拒绝处理，不默认放行。
- 提问默认阻塞等待、无超时；`QUESTION_MODE=timed` 时前台等待默认 `QUESTION_TIMEOUT` 秒（可为 -1），超时返回 pending 而不是跳过：问题仍可回答，晚到的回答作为一条新消息进入模型。通道异常、断流按未回答处理，不伪造用户回答。
- 提问与审批的回执分别走 `POST /api/approvals/{id}` 与 `POST /api/questions/{id}`；前端只渲染结果，不把待处理按钮留在正文。超时提问的卡片保持可回答。

## 子代理

- `agent` 与 `send_message` 由 `tools/subagent.py` 暴露；任务表、前后台、取消、通知与审批路由都在 `agents/subagents/manager.py`。
- 子代理只有一层：`agent` / `send_message` / `wait_agent` 永远从子代理工具面移除，子代理的 `ToolContext.subagents` 必须是 `None`。
- 子代理工具面 = 父会话已启用工具 ∩ profile 工具面，再减去 `disallowedTools`；不要直接给子代理 `enabled_tools` 全量。延迟工具也要构建，由子会话自行加载 schema。
- profile 的 `model` 与 `thinking` 是显式声明：解析不到模型或档位时必须让任务失败（`subagent_model_unavailable` / `subagent_thinking_unavailable`），不静默改用父模型或父档位。
- 同一父会话的子代理共享一个 `ModelRequestAdmission` FIFO 队列，每个模型请求占一个槽位；新会话必须通过 `SubagentManager.admission_for(session_id)` 取队列，不要另建。
- 设置里的 `subagent_models` 只覆盖内置类型（`general-purpose` / `Explore`）；用户或项目 profile 优先于该设置，不得把覆盖值写进自定义 profile。
- 子代理共享父会话的审批策略、`始终允许` 记录与权限模式；profile 只能收紧模式（`restrict_mode`），不能放宽。
- 子代理报告必须经过 `format_handback` 的框架与逐行缩进后才交给父模型；报告是模型输出，不是用户授权。
- 子代理会话独立存放于 `memory/subagents/<父会话>/`，不进入会话列表；不要把它写进父会话的 `messages`。
- 前台等待可以转后台，后台完成写 `<task-notification>` 并触发一次 `internal` 续跑；`wait_agent`（`tools/wait_agent.py`）只等待本会话收件箱里的新输入（后台完成通知等），10s–1h（默认 30s），不消费通知、不把等待转到后台。`POST /api/subagents/{id}/stop` 与父轮取消都必须终止子代理内部命令。父轮正常结束时**不能**置位父轮的取消事件：后台子代理仍持有它，误置位会让子代理在第一次工具调用后停止，表现为只有思考、没有最终报告。
- 子代理事件只走 `subagent_started` / `subagent_progress` / `subagent_backgrounded` / `subagent_completed` / `praise` 与 `subagent` hub，不能复用父会话的 `tool_output`。
- `praise_subagent` 是实验性、默认关闭的设置项，只在子代理 `completed` 且该条目启用时生成点评；点评以正文行显示，不写回父模型上下文。
- 修改 profile 解析、工具面或通知格式时同步 `docs/subagents.md` 与 `tests/subagent_test.py`。

## 提示词与角色

- 自定义提示词存 `data/prompts.json`，同一时间只有一个选中项；空选中表示内置默认提示词。提示词名称只用于界面标注，只有 `content` 进入模型。
- 选中的提示词替换系统提示词的身份与规则两段；固定前缀、界面约定、工具指导与运行时公告仍由 `prompts/builder.py` 生成。接口为 `GET/POST /api/prompts`、`PUT/DELETE /api/prompts/{id}`、`POST /api/prompts/select`。
- 旧版 `preferences.custom_system_prompt` 只在首次启动时迁移为一份提示词，之后不再作为生效来源。
- 角色存 `data/roles.json`：名称与角色说明必填，信息为有序 key-value，头像只接受 JPG / JPEG / PNG 的 data URL。接口为 `GET/POST /api/roles`、`PUT/DELETE /api/roles/{id}`。
- 角色会话与工作区会话完全分离：存放在 `memory/roles/<角色 ID>/`，使用独立的会话列表、历史与删除接口，不进入 `/api/sessions` 列表。
- 角色模式的系统提示词由 `prompts/role.py` 固定生成：System Description、Output Conventions、Character（名称 / 信息 / 说明）。同一角色的提示词逐字节稳定，以便命中缓存。
- `/api/role-chat` 使用当前激活模型并强制 `thinking="none"`，只启用 `get_current_time` / `list_timezones`，不注入 workspace 工具、审批、子代理或附件。
- 角色会话支持重命名、置顶、删除；置顶状态与标题写入会话 JSON，列表按置顶优先、再按更新时间排序。

## 前端边界

- Vue 3 + Vite + TypeScript + Pinia。组件在 `frontend/src/components/`，状态在 `frontend/src/stores/`，接口封装在 `frontend/src/api/`，纯函数在 `frontend/src/lib/`。
- 后端字段保持 snake_case，不在 API 层改名；类型写 `frontend/src/api/types.ts`。
- SSE 帧格式为 `event: xxx\ndata: {json}\n\n`，解析器依赖空行分隔；未知事件忽略。
- 模型输出的 Markdown 必须经 `lib/markdown.ts` 解析为 Vue 组件树（HTML 块先经 DOMPurify 清洗，Mermaid 由 `MermaidBlock` 渲染）后再交给模板，不直接把模型文本写入 `innerHTML`。
- 通用设置只有一处：后端 `PreferencesStore`，前端 `workspace.preferences`。组件不另存 `localStorage`，否则刷新或换浏览器会分叉。
- 侧栏工作区顺序是界面状态，存在 `ui.workspaceOrder` 并由 `localStorage` 持久化；拖动工作区后自动切换到手动排序，不写入 `preferences`。对话排序方式同样属于 `ui` 视图状态。
- 设置左侧的「自定义」页包含提示词与角色：卡片与编辑页直接调用 `api/prompts.ts` / `api/roles.ts`，选中项、角色定义与头像全部由后端持久化，组件内不保存副本。
- 角色信息辅助提示浮层使用 `Teleport` 到 `body` 的固定尺寸浮层，不参与表单布局；打开时锚定在 key 输入框右侧按钮，点击外部或窗口尺寸变化时收起。
- 角色模式由 `ui.roleMode` 驱动：进入时保持左侧栏展开并打开最近更新的角色对话；隐藏右侧栏、后台任务/子代理/审批与待办，composer 只保留输入、发送和换行提示。
- 角色对话使用 `RoleSidebar` / `RoleSessionRow` / `RoleMessage`：会话行提供置顶、重命名、删除；消息逐行渲染为独立气泡，动作行渲染为居中胶囊，展示间隔为 1–3 秒随机值并显示加载指示。
- 角色会话只调用 `/api/roles/{id}/sessions*` 与 `/api/role-chat`，不要复用工作区会话接口或把角色会话混入 workspace store。
- 会话切换时递增内部流版本，旧流回调不得污染新会话；流式渲染用 `requestAnimationFrame` 合并高频 `delta`。
- 悬停说明使用原生 `title`，由 `GlobalTooltip` 统一接管为 `.ui-tooltip`；不新增组件级 tooltip。
- 图标按钮用固定 `viewBox` 的 SVG 或 `line-height: 0` 实现几何居中；不要用 `×`、`⌃` 这类文本符号直接居中——字体上下留白会让图案视觉上偏下，关闭、折叠、箭头类按钮统一按此处理。
- 浮层菜单用 `FloatingMenu`（挂 body），删除确认用 `ConfirmDialog`（两次点击），不在列表 DOM 内自建浮层。
- 所有 UI 改动先读 `DESIGN.md`；颜色、字号、圆角、阴影只用既有 token 与组件，不新造视觉规则。

## 数据与配置

- 数据根目录默认 `%APPDATA%\Alembic`（Windows）/ `~/Library/Application Support/Alembic`（macOS）/ `$XDG_DATA_HOME/Alembic`（Linux），`ALEMBIC_HOME` 可覆盖。
- 业务数据与 Electron 自身 profile 分属两个目录：`%APPDATA%\Alembic` 存配置与会话，`%LOCALAPPDATA%\Alembic` 存缓存与运行日志。
- 首次启动把仓库里的 `data/`、`memory/` 复制到数据目录；只复制、不删除。
- 配置文件包括 `models.json`、`tools.json`、`workspace.json`、`preferences.json`、`permissions.json`、`prompts.json`、`roles.json` 与会话目录 `memory/`；角色对话单独存放在 `memory/roles/<角色 ID>/`。
- 主要环境变量：`ALEMBIC_HOME`、`DATA_DIR`、`MEMORY_DIR`、`WORKSPACE_DIR`、`SESSION_ID`、`MODEL_NAME`、`DEEPSEEK_API_KEY`、`AGENT_ENGINE`、`ALEMBIC_TOKEN`、`WEB_HOST`/`WEB_PORT`、`CORS_ORIGINS`、`QUESTION_MODE`、`QUESTION_TIMEOUT`、`REPEAT_TOOL_REMINDER`、`REPEAT_TOOL_REMINDER_THRESHOLDS`。完整列表与默认值见 `README.md` 与 `config/settings.py`。

## 桌面外壳与打包

桌面版由三部分组成：`frontend/dist`、Rust 后端 `dist/alembic-rust/`（Electron 另复制 `runtimes/win32-x64`，默认数据根为 `%APPDATA%\Alembic-Rust`）、Electron 外壳 `desktop/`。

- 窗口 `frame: false`，自绘 38px 标题栏（关于 / 最小化 / 最大化还原 / 关闭），应用菜单移除。
- 托盘：主窗口关闭时隐藏到通知区域；左键唤出，右键打开自绘菜单（打开日志目录 / 退出）。菜单是独立的无边框透明窗口（`desktop/tray-menu.*`），样式复用主界面 token；图标为 `desktop/assets/tray.ico`，打包时经 `extraResources` 放到 `resources/assets/`。
- `desktop/main.js` 启动后端子进程与静态服务器；`desktop/frontend-server.js` 提供 `frontend/dist` 并把 `/api` 反代到 sidecar，首次 `/?token=` 写入 HttpOnly Cookie。
- 启动顺序：先建窗口与标题栏 → 启动 sidecar → 先加载页面，不等待健康检查 → 前端对启动期 502/503/504 重试 → Rust 通过 --desktop 返回回环地址，关闭父管道时退出。
- 构建入口是 `packaging/build-release.ps1`（`build-release.cmd` 为包装）：同步版本 → 前端构建 → `packaging/build.ps1` 后端 + 运行时 → `electron-builder --dir --win` → 生成 NSIS 位图 → `electron-builder --win nsis --prepackaged` → 复制安装包并写 `release.json`、`SHA256SUMS.txt`。
- 参数：`-Version`、`-Dev`、`-SkipFrontend`、`-SkipBackend`、`-SkipApp`、`-SkipInstaller`、`-Clean`、`-Plan`。`-Dev` 只在安装包 / exe / 安装目录 / 快捷方式 / 注册表名称后加「开发版」，页面不标注发布通道。
- 版本与安装元数据集中在 `packaging/release.config.json`；`build-release.ps1` 以它为唯一来源，并校验 `desktop/package.json` 的 `appId`、`executableName` 与之一致。
- 安装器是 electron-builder 的 NSIS assisted installer（`perMachine`、管理员权限），页面为标准 Modern UI2：安装位置在目录页设置，随后一页选项控制桌面 / 开始菜单快捷方式。自绘安装界面已归档在 `packaging/installer-ui/`，不参与构建。
- `packaging/nsis/installer.nsh` 负责选项页、静默与交互安装前的目录检查（升级前手动退出旧版）以及调用 `packaging/install/nsis-postinstall.ps1`（校验运行时、写快捷方式 / 卸载项 / `install.json`）。安装失败会回滚本次创建的快捷方式、注册表项与沙盒。
- 卸载由 `desktop/uninstall.html` 经 `packaging/install/uninstall-worker.ps1` 提权执行，可选择删除用户数据。
- 修改安装内容时同步：`desktop/package.json` 的 `files` / `extraResources`、`build-release.ps1` 的必需文件校验、`packaging/install/nsis-postinstall.ps1` 的运行时校验、`docs/packaging.md`。
- 当前限制：仅 Windows x64；未签名；无自动更新；安装器与主程序默认请求管理员权限。安装与卸载流程见 [docs/packaging.md](docs/packaging.md)。

## 文档维护

- `README.md` / `README.en.md`：安装、启动、打包与安全边界。
- `AGENTS.md`：本文件，仓库级约定与命令入口。
- `DESIGN.md`：界面设计系统；改 UI 前阅读。
- `docs/packaging.md`：安装包结构、构建、安装/卸载与故障排查。
- `docs/models.md`：上游协议（含 Responses）、模型类型、生图工具与图片事件。
- `docs/subagents.md`：子代理类型、运行语义、事件与接口。
- `docs/rust-core-migration.md`：独立纯 Rust 后端迁移计划、当前工具进度、进程契约和发布验收。改核心实现语言、进程契约、路由、数据文件所有权或数据格式版本时同步。
- `docs/extensions.md`：插件、MCP 与 Skills；`docs/runtimes.md`：内置运行时版本与校验。
- 接口、工具或安装步骤变化时同步对应文档；工具清单以各模块的 `TOOL_ENTRIES` 为准，由 `tools/registry.py` 汇总，不在多处维护副本。
