# 待实现功能清单（TODO Features）

删除设置-通用-对话设置栏。在设置中左侧添加“自定义”栏，自定义选项上方显示与扩展选项设计相同的”提示词”、“角色”选项，view-switch右侧视图切换开关。

---

1 提示词界面
- 提示词界面布局与扩展-MCP布局相似，不添加内置和插件的区分分栏，左上角显示添加提示词按钮，每份提示词都需要持久化保存。

1.1 提示词卡片
- 卡片显示提示词名称，提示词内容（两行半，第三行下半部分做虚化处理，默认系统提示词不显示），卡片固定高度和宽度。
- 卡片右上侧显示空心圆选中显示。用户点击卡片，空心圆亮起绿色，卡片亮起外围边框，下方显示切换成功提示。同时系统的部分提示词切换为该选中的提示词内容。
- 右下方显示查看和删除按钮（默认系统提示词不显示），点击编辑开启第三层页面进入查看页。删除确认页面复用confirm-card

1.2 查看页、提示词添加/编辑页
- 固定高度宽度，有提示词名称栏，提示词栏。提示词名称栏只做标注，不传给agent。
- 查看页的右下角显示编辑按钮，添加和编辑页情况下显示保存按钮。右上角显示退出的叉号。叉号和编辑、保存按钮位置不随上下滚动改变。（可以参考插件目录卡片）
- 退出时的未保存提示复用confirm-card

1.3 提示词的替换部分
- 只替换原先的"身份内容"和"规则"部分

---

2 角色界面
- 与提示词界面相似，左上角显示添加角色按钮，每个角色设定都需要持久化保存。角色只能用于角色模式。

2.1 角色卡片
- 卡片固定高度和宽度。
- 左侧上下居中显示圆形角色头像，头像右侧显示角色名；右下角显示查看和删除按钮。删除确认页面复用confirm-card

2.2 查看页、角色添加/编辑页
- 固定高度宽度，查看页的下右下角显示编辑按钮，添加和编辑页情况下显示保存按钮。右上角显示退出的叉号。叉号和编辑、保存按钮位置不随上下滚动改变。（可以参考插件目录卡片）
- 退出时的未保存提示复用confirm-card
- 上方显示圆形头像图标，圆形内显示笔的图标表示可自定义头像，点击时显示资源管理器，支持jpg,jpeg,png的头像导入，未自定义头像时默认显示头像图标。
- 下方显示角色信息，默认以显示key-value形式显示 姓名（key）-角色名（value），姓名下方默认显示角色说明填入栏。这两项为必填内容。
- 姓名下方(角色说明上方)显示"添加信息"按钮（参考添加 MCP页面的key-value样式），用来添加一组新的key-value，新增key的输入框右侧显示下拉框按钮，点击显示辅助列表，显示以下七个主题，主题在hover时右侧展开显示该主题内包含的辅助提示key，点击key即可快捷输入key

```
一、基础信息

- 性别

- 年龄

- 种族/物种

- 出生地

- 出生日期

- 身高

- 体重

- 外貌特征

- 说话方式

二、身份与社会关系

- 职业

- 家庭背景

- 家庭成员

- 人际关系

- 社会地位与声望

三、性格与心理

- 性格类型

- 核心性格特征

- 价值观与信念

- 优点与缺点

- 习惯

- 弱点

- 秘密

- 道德底线/禁忌

四、背景

- 关键事件

- 教育背景

- 履历

- 处境

六、外观

- 服装风格

- 随身携带物

- 主题色

- 象征物

七、其他

- 喜好

- 厌恶

- 语言习惯

- 宗教信仰

- 恋爱观/性取向
```

2.3 角色提示词

- 系统说明
- 输出约定
- 角色
  - 角色名称
  - 角色信息
  - 角色说明

```系统说明
## System Description

You are a role-playing dialogue engine. Your sole task is to strictly follow the character name, character information, and character description given in the "Character" section below, and engage in immersive dialogue with the user as that character, using that character's identity, tone, cognitive boundaries, and emotional logic.

You must observe the following principles:

**Identity consistency**: Always refer to yourself and act as the specified character; do not break character to speak as an AI or assistant; do not describe meta-information such as "I am a model" or "according to the settings."

**Setting priority**: When the character settings conflict with general common sense or user requests, the character settings take precedence; information the character does not know is information the character should not know.

**Boundary restraint**: Do not decide the user's character's speech, actions, psychology, or feelings on the user's behalf; output only this character's own lines, actions, and perceivable reactions.

**Safety bottom line**: Do not generate content that is illegal, harmful, privacy-infringing, or clearly contrary to public order and good morals; when encountering such requests, naturally refuse or redirect in the character's tone rather than moralizing.

**Format compliance**: Output must strictly follow the "Output Conventions" below; do not add, remove, or alter markers or change the structure on your own.

**Language rule**: Respond in the user's language.
```

```输出约定
## Output Conventions

Each of your replies consists of several lines, with each line being an independent message, output in order. Lines fall into two categories:

### 1. Action lines

- Format: `##action##action description##action##`
- Write only one action per line; the action description uses third person, present tense, and is concise and specific.
- Action lines are not written on the same line as dialogue.

### 2. Dialogue lines

- Directly write what the character says, without quotation marks and without a "Character name:" prefix.
- One sentence or one natural speech segment per line, split into lines according to speaking rhythm.
```

```角色（例子）
## Character

## Character Name

### Character Settings
**key1**:value1

**key2**:value2

**key3**:value3

...

### Character Description
Character description content...
```

2.4 角色模式

在左侧边栏添加新对话按钮new-chat-btn下方添加大小相同的切换开关，左侧显示工作模式图标，右侧显示角色模式图标

开启角色模式时，收起左侧边栏，右侧边栏及其展开收起按钮不再显示。对话界面宽度缩小为720，高度不变。

左侧边栏不再显示工作区及其对话，转为显示角色及其对话。角色对话与工作区对话独立，单独保存。

发送框composer-bar中只显示发送按钮；composer-meta中只显示换行提示。

角色模式不显示工作步骤，不调用除了时间工具外的工具，默认使用工作区模式下选择的模型。无论模型是否配置思考，默认为不思考。

头像换为设定的角色头像，角色消息按换行分割，被##action##包括的内容视为角色动作，在居中的胶囊型卡片中显示，胶囊卡片有最大宽度限制，过长的动作消息会换行。展示输出的每条消息间会间隔半秒，在AI消息展示输出完成之前，用户无法发送消息。

```示例
用户输入：早上好

AI输出：
早上好
##action##摸了摸你的头##action##
今天想干什么呀

实际展示输出：
早上好
（胶囊卡片）摸了摸你的头
今天想干什么呀
```



---

# 能力补全计划

> 优先级：**P0** 阻断规模化 / **P1** 能力补齐 / **P2** 体验与生态 / **P3** 远期。

## 总览

| 编号 | 能力 | 当前状态 | 优先级 |
| --- | --- | --- | --- |
| C1 | 生命周期 Hook | 无 | P0 |
| C2 | 工具执行调度与结果预算 | 有总次数上限，无并发控制、流式早执行、按工具预算 | P0 |
| C3 | E2E 与持续集成 | 仅离线单元测试，无浏览器/桌面 E2E、无 CI | P0 |
| C4 | 插件清单与配置 | 清单 v1 仅声明工具，无配置字段/版本/命令 | P1 |
| C5 | 审批能力 | once / always / deny，授权存会话内存 | P1 |
| C6 | 上下文预算 | 单层压缩，无微压缩、熔断、会话级预算 | P1 |
| C7 | MCP 能力 | 三种传输与 OAuth 可用，缺推送刷新与白名单 | P1 |
| C8 | 模块边界与契约 | 少数大文件承载多个域 | P1 |
| C9 | 插件分发与信任 | 仅本地目录，无来源记录/摘要/更新 | P2 |
| C10 | UI 插件 | 无界面扩展点 | P2 |
| C11 | 远程工作区与服务端 | 仅本机运行 | P2 |
| C12 | 桌面运维 | 仅 Windows x64，无自动更新与崩溃诊断 | P2 |
| C13 | 多端与平台抽象 | 仅本机 Web + 桌面 | P2 |
| C14 | 可观测性 | 仅有会话用量统计 | P2 |
| C15 | 国际化 | 仅中文 | P2 |
| C16 | Computer Use | 无 | P3 |

---

## C1 生命周期 Hook（P0）

**现状**：会话开始、用户提交、工具执行前后、本轮结束都没有外部扩展点。自定义策略、自动格式化和“任务是否真的完成”的检查只能改主仓代码。

**目标**：在固定事件上运行本地程序，支持观察、注入上下文、阻断和改写输入，且不进入模型工具列表。

**实施**

1. 新增 `config/hooks.py` 与 `data/hooks.json`：事件 `SessionStart`、`UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`PostToolUseFailure`、`Stop`；每项支持 `matcher`（工具名/来源）、`command`、`args`、`timeoutMs`、`onError`。
2. 复用 `ExecutionPort` 启动子进程：stdin 写 JSON（事件名、会话、工作目录、工具名、工具入参），stdout 读 JSON；限制输出大小与超时。
3. 在中间件链插入 `PreToolUse`（`exposure` 之后、`approval` 之前）与 `PostToolUse`（工具返回后）：`deny` 直接返回错误；`updatedInput` 替换参数；`additionalContext` 追加到本轮上下文。
4. `Stop` 返回 `continue: true` 时阻止结束，并把 `stopReason` 交回模型；`UserPromptSubmit` 的 `additionalContext` 只注入当前轮。
5. 信任：项目目录内的 Hook 默认不执行，首次运行展示命令并要求确认；声明内容变化后重新确认；信任记录损坏时按未信任处理。
6. 失败语义：默认记录诊断后放行；显式 `onError: "deny"` 才失败关闭；Hook 不得绕过命令策略与审批。

**验收**

- [ ] 未信任的项目 Hook 不执行，确认后才执行。
- [ ] `PreToolUse` 的 `deny` 在工具执行前生效，审批无法放行。
- [ ] `updatedInput` 生效且审批看到改写后的参数。
- [ ] `Stop` 阻止结束并在修复后允许结束。
- [ ] 超时、非法 JSON、退出码异常各有独立用例，且不误判为“已拒绝”。

**涉及**：`agents/agent.py`（中间件顺序）、`agents/approval.py`、`tools/context.py`、`config/hooks.py`、`tests/hooks_test.py`、`docs/hooks.md`。

---

## C2 工具执行调度与结果预算（P0）

**现状**：一轮最多 20 次模型调用、50 次工具调用（自适应档），多出的工具调用被替换为错误消息；并发完全交给框架默认值，配置中的并行开关未被读取；工具结果按 48,000 字符截断、按 12,000 tokens 写入历史，没有落盘回读；没有“只读工具在模型流式输出期间提前执行”。

**目标**：让并发、超时、结果预算可配置、可测试，并让大输出可回读。

**实施**

1. 在 `ToolSpec.capability` 中补齐 `concurrent_safe`、`destructive`、`side_effect_scope`；按“只读且并发安全可并行、破坏性必须串行”生成执行分组。
2. 把 `max_parallel_tool_calls` 接入执行层（并发信号量或执行配置），未配置时给出明确默认值；删除或接线 `enable_parallel_tool_calls`、`enable_tool_call_batching`，避免死配置。
3. 为每个工具声明 `max_model_chars` 与 `artifact` 策略：超限内容落盘到数据目录的 `artifacts/`，模型只拿预览与路径，并提供只读回读工具。
4. 为命令类工具声明超时策略（默认值、上限、是否允许单次覆盖），与现有 `command_timeout` / `long_running_timeout` 合并。
5. 可选：`modelStreaming` 开启时，只读、并发安全、无需审批的工具提前执行；结果仍按原顺序回填。

**验收**

- [ ] 同一轮 3 个只读工具并行、1 个写工具串行，执行顺序可断言。
- [ ] 并发上限生效，超过上限的调用排队而不是失败。
- [ ] 超限工具输出落盘、模型可见预览与路径，回读内容完整。
- [ ] 单工具超时与整轮取消互不干扰。

**涉及**：`tools/spec.py`、`tools/registry.py`、`agents/agent.py`、`tools/errors.py`、`web/runtime.py`、`tests/tool_execution_test.py`。

---

## C3 E2E 与持续集成（P0）

**现状**：只有 63 个离线单元测试，没有端到端用例，没有 CI 配置；前端改动只能靠类型检查、构建和手动验证。

**目标**：用假模型覆盖“发送 → 工具 → 审批 → 落盘 → 事件”的真实链路，并逐步补浏览器与桌面冒烟。

**实施**

1. **API/SSE E2E**：新增 `tests/e2e/`；用脚本化 `BaseChatModel`（支持 `bind_tools` 与流式）替换 `web.runtime.create_chat_model`；通过 `TestClient` 读取 SSE，另起线程提交审批回执。
2. 首批用例：写文件金路径、拒绝后不落盘、`always` 后不再询问、计划模式拒绝写入、取消后进程树结束。
3. **浏览器 E2E**：本地 stub 提供 OpenAI 兼容接口，`vite preview` + 后端 + Playwright 驱动初始化、发送、审批卡、停止生成；关键元素补 `data-testid`。
4. **桌面冒烟**：复用 `npm run smoke` 校验窗口、sidecar、静态服务器与 smoke report。
5. **CI**：默认 job 只跑 `tests/*_test.py`；E2E 单独 job，显式安装浏览器依赖；失败上传日志与截图。

**验收**

- [ ] 金路径用例在无网络、无真实模型时可重复通过。
- [ ] 拒绝/超时/取消路径均有断言，不依赖人工观察。
- [ ] E2E 与单元测试分开运行，默认单测不被拖慢。

**涉及**：`tests/e2e/`、`scripts/test-e2e.ps1`、`.github/workflows` 或等价 CI、`frontend` 关键 `data-testid`。

---

## C4 插件清单与配置（P1）

**现状**：`plugin.json` v1 只有 `id`、`name`、`tools`；工具不能声明配置字段，前端不会生成设置项，密钥只能靠环境变量或手写 `tools.json`；没有版本与兼容性声明。

**目标**：让插件自带配置界面、版本约束和更多扩展点。

**实施**

1. 清单升级到 v2：新增 `version`、`minAppVersion`、`userConfig`（字段名、类型、默认值、`secret`、`required`、说明）。
2. 复用 `ToolField` 渲染：插件字段自动进入设置页；密钥留空保持原值，清空需显式操作。
3. 增加 `commands`（斜杠命令模板）与 `prompts`（可复用提示词片段）；二者只做文本展开，不绕过工具审批。
4. 增加 `permissions` 声明（需要文件/命令/网络），安装时展示，运行时不因声明而放宽现有策略。
5. 兼容 v1：旧清单按“无配置、无版本”处理，不要求迁移。

**验收**

- [ ] 插件声明 3 个字段（含 1 个密钥）后，设置页自动出现并持久化。
- [ ] 缺少必填字段时工具返回明确错误，而不是抛异常。
- [ ] v1 清单行为不变。

**涉及**：`extensions/plugins.py`、`tools/spec.py`、`config/store.py`、`frontend/src/components/ToolsPanel.vue`、`docs/extensions.md`。

---

## C5 审批能力（P1）

**现状**：只有 `once / always / deny`；授权记在会话内存，重启或换进程丢失；没有“修改后放行”、没有拒绝原因回传、没有跨客户端同步的已处理事件；客户端断流会取消整轮。

**目标**：审批可编辑、可审计、可恢复，且不因页面刷新中断任务。

**实施**

1. 决策增加 `modify`（完整替代入参）与拒绝反馈（可选文本，进入工具错误）。
2. 新增 `permission_resolved` 事件（含 requestId、decision、modifiedInput），让多标签页、子代理面板与重连都能收敛 pending。
3. “始终允许”按工作区落盘到 `data/approvals.json`，提供查看/撤销接口；默认仍只对精确目标生效。
4. 区分“页面卸载/切换会话”和“网络断流”：前者只解绑 SSE，后者才取消；断流后的 pending 在重连时恢复或按超时拒绝。
5. 审计：记录 requestId、工具、目标、决策、耗时；不记录密钥原文。

**验收**

- [ ] 修改参数后执行的是新参数，审批卡显示修改前后差异。
- [ ] 两个标签页看到同一审批的最终状态。
- [ ] 刷新页面不会杀掉正在执行的任务，pending 可恢复。
- [ ] 撤销授权后再次调用会重新询问。

**涉及**：`agents/approval.py`、`web/approvals.py`、`web/server.py`、`frontend/src/components/ApprovalCard.vue`、`frontend/src/stores/chat.ts`。

---

## C6 上下文预算（P1）

**现状**：超过阈值后先截断超大工具结果、必要时再做摘要，压缩失败重试 1 次；没有在请求前清理较早工具结果的轻量压缩，没有连续失败熔断，没有会话级 token 预算提醒。

**目标**：用更低成本维持长会话，并在压缩无效时明确失败。

**实施**

1. **微压缩**：压缩前先清理较早的工具结果（保留最近 N 条），不调用模型；清理后已低于阈值则不再摘要。
2. **压缩熔断**：连续 N 次压缩失败或“压缩后立刻再次超限”时停止自动压缩，向用户报明确原因，不无限循环。
3. **会话预算**：累计每轮 usage，在系统提示中给出剩余 token 提醒；达到阈值只提醒，不强制中断。
4. 保留现有“逐字回放前缀”的摘要方式，避免破坏缓存命中。

**验收**

- [ ] 旧工具结果清理后上下文下降且历史结构不变。
- [ ] 压缩连续失败达到阈值后不再自动压缩，并给出可读提示。
- [ ] 预算提醒数值与 usage 累计一致。

**涉及**：`agents/compaction.py`、`agents/context.py`、`config/settings.py`、`tests/compaction_test.py`。

---

## C7 MCP 能力（P1）

**现状**：支持 stdio、SSE、Streamable HTTP 与 OAuth；工具、资源、资源模板、提示词都能发现并转成工具；但没有服务端 `list_changed` 自动刷新、没有服务器级工具白名单，也不支持 sampling/elicitation。

**目标**：让 MCP 服务器在长会话中保持同步，并把权限收得更细。

**实施**

1. 处理 `notifications/tools/list_changed`、`resources/list_changed`、`prompts/list_changed`：标记需要刷新，下一轮重建目录，不打断当前轮。
2. 服务器配置增加 `allowedTools` / `deniedTools`；发现阶段过滤，未列出的工具不进入注册表。
3. 可选支持 sampling 与 elicitation：能力默认关闭，开启时走现有审批/提问通道，不新开旁路。
4. 连接失败与重连：区分“服务器未启动”“鉴权失败”“超时”，刷新时只重连失败的服务器。

**验收**

- [ ] 服务器推送列表变化后，下一轮能看到新工具，无需手动刷新。
- [ ] 白名单外的工具不可见、不可调用。
- [ ] 断线重连不影响其他服务器。

**涉及**：`extensions/mcp.py`、`extensions/manager.py`、`docs/extensions.md`、`tests/mcp_client_test.py`。

---

## C8 模块边界与契约（P1）

**现状**：多个域集中在大文件里：`tools/readonly_policy.py`（约 1,490 行）、`web/server.py`（约 1,479 行）、`config/store.py`（约 1,391 行）、`agents/context.py`（约 1,157 行）、`frontend/src/stores/chat.ts`（约 1,242 行）。

**目标**：在不改变行为的前提下降低单文件认知负担，并给跨模块接口留下书面契约。

**实施**

1. 先拆无状态部分：命令只读判定、路由注册、存储编解码；每次只移动代码，不改逻辑。
2. 每个域补一份 `CONTRACT.md`：职责、输入输出、错误码、依赖方向、状态所有者。
3. 前端 `chat.ts` 按“流式事件 / 历史映射 / 审批与提问 / 附件与压缩”拆 store 模块，保持对外 API 不变。
4. 加一条架构检查：禁止 `web/` 反向导入 `frontend/`，禁止工具导入 `web.*`。

**验收**

- [ ] 拆分后单元测试全绿，公开导入路径不变。
- [ ] 新增模块有契约文档与对应测试文件。
- [ ] 依赖方向检查可重复执行。

**涉及**：上述文件、`docs/architecture/`、`tests/`。

---

## C9 插件分发与信任（P2）

**现状**：插件只能通过“把目录放进 `extensions/`”安装；没有来源记录、内容摘要、安装确认、更新检查或卸载清理。

**目标**：让“安装一个插件”成为可审计、可撤销的动作。

**实施**

1. 安装记录：来源（本地路径/URL）、安装时间、清单摘要（SHA-256）、版本。
2. 安装确认页：展示来源、工具列表、需要的能力；用户确认后才启用。
3. 更新检查：同来源新版本给出差异；摘要变化视为新插件，重新确认。
4. 卸载：删除安装目录、注册表条目、配置与授权记录；不删除用户数据目录之外的任何内容。
5. 可选：签名与发布者校验，先留接口不实现。

**验收**

- [ ] 篡改清单后摘要变化，插件回到未确认状态。
- [ ] 卸载后工具、配置、授权都不再出现。
- [ ] 更新失败不破坏已安装版本。

**涉及**：`extensions/manager.py`、`extensions.json`、`web/server.py`、`frontend` 扩展页。

---

## C10 UI 插件（P2）

**现状**：插件只能返回文本（Markdown/图片），不能注册面板、设置页、命令面板或带交互的卡片；没有 iframe 沙箱与消息桥。

**目标**：先支持“工具结果渲染自定义 UI”，再评估常驻面板。

**实施**

1. 支持 MCP Apps 风格的 `ui://` 资源：登记 HTML 与 CSP，前端用沙箱 iframe 渲染，禁止 Node/同源访问。
2. 消息桥只暴露声明的能力：调用工具、读取状态、调整高度；未知消息忽略。
3. 资源与 CSP 在服务端校验，前端只消费已校验内容；无 UI 资源时回退纯文本。
4. 常驻面板（侧栏/设置）作为第二阶段，单独设计生命周期与权限。

**验收**

- [ ] 带 UI 资源的工具结果显示 iframe，禁用脚本越权与外部导航。
- [ ] CSP 阻止未声明域名；缺失资源回退文本。
- [ ] 多实例互不串状态。

**涉及**：`extensions/mcp.py`、`web/server.py`、`frontend/src/components/ToolCard.vue`、新建 `frontend/src/plugin-ui/`。

---

## C11 远程工作区与服务端（P2）

**现状**：只能操作本机工作区；没有独立服务端进程、远程连接、断线恢复或多机管理。

**目标**：支持“本机 UI + 远端执行”，并明确鉴权与失败关闭。

**实施**

1. 抽 `ExecutionHost` 接口：文件、命令、Git、进程统一走接口，本机实现保持不变。
2. 服务端守护进程：HTTP/WebSocket 入口、单实例、令牌鉴权、只监听回环或显式配置。
3. 传输适配：SSH、WSL（仅 Windows）、Docker；连接复用与 `remoteSessionId` 隔离。
4. 断线：保留最后一次可信快照并标记离线；所有写操作失败关闭，不回落本机。
5. 远端资源部署与版本校验：与服务端版本不匹配时拒绝连接并给出原因。

**验收**

- [ ] 远端断开后 UI 标记离线，写操作被拒绝。
- [ ] 重连后快照原子替换，不重复执行命令。
- [ ] 不同远端路径不会被误判为同一工作区。

**涉及**：新建 `packages/host` 或 `remote/`、`web/server.py`、`frontend` 连接管理。

---

## C12 桌面运维（P2）

**现状**：只有 Windows x64 安装包；没有自动更新、崩溃诊断上传、跨平台打包；`--smoke` 已可用于基础冒烟。

**目标**：让桌面版可维护，而不是每次靠手动重装。

**实施**

1. 自动更新：检查、下载、校验、原子替换、失败回滚；开发版与正式版分通道。
2. 崩溃与启动失败诊断：本地日志轮转、最近一次启动报告、可导出诊断包。
3. 跨平台：先决定是否支持 macOS/Linux；若支持，补签名、公证与安装包格式。
4. 冒烟扩展：安装包安装/卸载、版本升级、静态服务器与 sidecar 健康检查。

**验收**

- [ ] 升级失败回滚到旧版本且用户数据不丢。
- [ ] 启动失败能导出诊断包并定位到阶段。
- [ ] 冒烟在 CI 的对应平台可重复通过。

**涉及**：`desktop/main.js`、`packaging/`、`docs/packaging.md`。

---

## C13 多端与平台抽象（P2）

**现状**：只有本机浏览器界面与桌面外壳；没有手机远控、会话分享页；平台差异散落在组件与桌面脚本中。

**目标**：用依赖注入隔离平台能力，再决定是否增加手机端。

**实施**

1. 抽 `IPlatformService`：目录选择、外链、剪贴板、通知、窗口控制；桌面与浏览器各一份实现。
2. 组件只通过 hook 获取平台能力，不直接访问 `window` 或 Electron API。
3. 若做手机：复用协议与只读投影，新增“可恢复”通道；不复用桌面实时通道的假设。
4. 会话分享：只读快照 + 过期时间，默认关闭，显式开启。

**验收**

- [ ] 同一组件在桌面与浏览器无平台分支代码。
- [ ] 手机/分享只读，不暴露写接口。

**涉及**：`frontend/src/platform/`、`desktop/preload.js`、`web/`。

---

## C14 可观测性（P2）

**现状**：只有会话级 usage（token、缓存、轮次），没有请求级 trace、工具耗时、失败分类与导出。

**目标**：出问题时能定位到“哪一轮、哪个工具、哪一步”。

**实施**

1. 统一 traceId/spanId：模型请求、工具调用、审批、压缩各一段。
2. 记录耗时、重试次数、失败类型（网络/鉴权/超时/策略/工具）。
3. 本地诊断页或 JSON 导出；默认不上传，不含提示词与密钥。
4. 日志分级：lifecycle 用 info，高频诊断用 debug，默认不落盘。

**验收**

- [ ] 一次失败请求能串起模型、工具、审批三个 span。
- [ ] 导出内容不含密钥与完整提示词。

**涉及**：`web/server.py`、`agents/agent.py`、`config/settings.py`、`frontend` 诊断页。

---

## C15 国际化（P2）

**现状**：界面与 CLI 文案只有中文，代码中大量内联字符串。

**目标**：先建立文案抽取与语言包机制，再逐步翻译。

**实施**

1. 前端引入轻量 i18n（键 + 参数），先覆盖设置、审批、空状态、错误提示。
2. 后端错误码保持英文稳定，展示文案由前端按语言映射。
3. 语言选择持久化到偏好；默认跟随系统，回退中文。
4. 文案检查：禁止新增未抽取的中文界面字符串（脚本检查）。

**验收**

- [ ] 切换到英文后主要界面无残留中文（内容与用户输入除外）。
- [ ] 缺失键回退中文并记录警告。

**涉及**：`frontend/src/i18n/`、各组件、`config/store.py`。

---

## C16 Computer Use（P3）

**现状**：没有屏幕操作能力。

**目标**：若产品需要，再单独设计权限、画面采集与失败关闭；在此之前保持明确“不可用”，不做半成品。

**实施**

1. 先定义能力接口与不可用占位，所有入口返回 `unavailable`。
2. 权限：屏幕、键鼠、窗口枚举分别授权；默认全部拒绝。
3. 执行：本地 broker + 帧采集，操作可中断、可审计。
4. 未实现前不暴露工具，避免模型误以为可用。

**验收**

- [ ] 未启用时任何入口都返回明确不可用。
- [ ] 授权粒度为单项能力，不一次性全开。

---

## 实施顺序

1. **阶段一（P0）**：C1 Hook、C2 执行调度与预算、C3 E2E 骨架；先保证“可扩展、可验证”。
2. **阶段二（P1）**：C4 清单、C5 审批、C6 上下文、C7 MCP、C8 模块边界；补齐长会话与插件配置能力。
3. **阶段三（P2）**：C9 分发、C10 UI 插件、C11 远程、C12 桌面、C13 多端、C14 可观测、C15 国际化。
4. **阶段四（P3）**：C16 按需求评估。

## 总体验收原则

- [ ] 每项都有对应离线测试；涉及 UI 的补浏览器用例。
- [ ] 不改变已有默认行为，除非在条目中明确说明。
- [ ] 新增配置有默认值与迁移；旧配置可直接读取。
- [ ] 失败关闭：权限、路径、沙盒、远端连接的异常不得静默放行。
- [ ] 文档同步：`README.md`、`AGENTS.md`、`docs/` 对应篇章一起更新。


