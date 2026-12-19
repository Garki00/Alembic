# 模型协议与生图

首次配置与设置页共用 `POST /api/providers`。供应商显示名称 `name` 可省略或留空。新建时仍需填写 Base URL、API Key 和至少一个模型 ID。编辑时留空密钥只能在原地址沿用已保存的密钥。

## 协议模式

供应商条目的 `api_mode` 决定请求走哪条线，空值表示按供应商默认：

| 模式 | 端点 | 客户端 |
| --- | --- | --- |
| `openai` | `POST {base}/chat/completions` | `ChatOpenAI`；DeepSeek 供应商用 `ChatDeepSeek` |
| `anthropic` | `POST {base}/v1/messages` | `ChatAnthropicMessages`，带显式缓存断点 |
| `openai-responses` | `POST {base}/v1/responses` | `ChatResponses` |

实现位置：`agents/model_factory.py` 负责解析模式、Base URL 和客户端；`config/store.py` 负责持久化与取值；`agents/model_usage.py` 归一化流式用量。

OpenAI 兼容的流式响应通常只在最后一个分片上报 `usage`，但个别供应商（例如 SiliconFlow 的 Qwen）会在每个分片重复携带提示词用量并累加输出。LangChain 合并分片时会相加这些用量，客户端只保留最后一个分片的样本，避免提示词被分片数乘大。

### 模型请求失败

Anthropic Messages 和 OpenAI Responses 客户端把 401、403、429 和超时状态转换为 LangChain 的对应异常类型。401 表示密钥无效或已失效，403 表示密钥权限不足，两者都会立即结束当前模型调用。超时和限流按模型重试预算处理。重试耗尽后，异常进入会话的错误通道，在回复下方显示分类提示，供应商的原始响应只用于后端判定。

### 供应商图标与设置

初始化向导、供应商设置和对话模型菜单共用 [ProviderIcon.vue](../frontend/src/components/ProviderIcon.vue)。组件通过 [providers.ts](../frontend/src/lib/providers.ts) 解析供应商标识，再按标识从 [provider-icons](../frontend/src/assets/provider-icons/) 加载同名 SVG。历史标识 `claude` 会解析为 `anthropic`。自定义或没有对应图标的供应商显示通用连接图标。

- 11 个内置品牌 SVG 取自 [Lobe Icons](https://github.com/lobehub/lobe-icons) 的 `@lobehub/icons-static-svg@1.107.0`。文件按 ALEMBIC 的供应商标识存放，例如 Claude 使用 `anthropic.svg`、Gemini 使用 `google.svg`，SiliconCloud 使用 `siliconflow.svg`。 [来源与 MIT 许可证](../frontend/public/provider-icons-license.txt)
- Vite 将 SVG 一并打包，组件以 CSS 遮罩绘制轮廓，按供应商品牌色与当前主题调整前景和底色。运行时直接使用本地构建资源，无需访问 CDN。
- 增加供应商时，在 `providers.ts` 中维护模板和品牌色，并以相同标识放入 SVG。图标变更不会决定 API 协议。协议仍由 `api_mode` 和供应商默认值决定，设置中的协议名称始终单行显示。

### Responses 适配

`agents/responses_messages.py` 把 LangChain 消息映射到 Responses 的 item：

- system 消息合并为 `instructions`，不进入 `input`；
- 用户消息的文本与图片分别是 `input_text` / `input_image`，图片支持 data URL；
- assistant 文本是 `message` + `output_text`，工具调用是 `function_call`，工具结果是 `function_call_output`；
- 工具声明转换为 `{"type":"function", ...}`；
- 默认 `store=false`，会话历史由本地重放，不依赖服务端状态；
- 启用推理时发送 `reasoning.effort` 与 `reasoning.summary=auto`，请求 `reasoning.encrypted_content` 并在后续请求中回放 reasoning item；
- 推理模型不发送 `temperature`，避免采样参数被拒绝；
- 流式解析 `response.output_text.delta`、`function_call_arguments.*`、`reasoning_summary_text.delta` 与 `response.completed`；
- usage 读取 `input_tokens_details.cached_tokens` 与 `output_tokens_details.reasoning_tokens`，接入现有缓存命中率统计。

## 模型类型

模型条目有 `kind`：

- `chat`：对话模型，可被激活为当前模型；
- `image`：生图模型，不会出现在对话模型选择中，也不能被激活为当前模型。

生图模型优先取当前供应商下的第一个 `image` 模型，其次取任意供应商的第一个；两者都没有时生图工具返回 `image_unavailable`。

生图只支持 OpenAI 兼容的图片端点：

- 无参考图：`POST {base}/v1/images/generations`
- 有参考图：`POST {base}/v1/images/edits`（multipart，字段 `image[]`）

## 生图工具

工具 `generate_image(prompt, reference_images, size)` 的实现与声明都在 `tools/imagegen.py`：

- 参考图最多 4 张、单张不超过 8 MB，路径必须位于工作区内；
- 结果写入 `<workspace>/.alembic/generated/`，文件名包含 UTC 时间、随机后缀与提示词摘要；
- 能力声明为网络副作用、高风险、需要审批，权限名为 `image`；
- 失败返回 `Error: [image_unavailable|image_generation_failed|write_failed|...]`，不抛异常；
- 执行期间依次发送 SSE 事件：
  - `image_started`：`{id, prompt, size}`，前端据此显示骨架屏；
  - `image`：`{id, path, prompt, references}`，成功后显示图片；
  - `image_failed`：`{id, error}`，失败时移除骨架屏。

前端在生成位置显示呼吸骨架屏，图片加载后按真实宽高比淡入；点击图片进入全屏预览，可缩放、拖动和保存。

预览中的「编辑」进入标记编辑：

- 一级输入框填写整体修改；点击图片添加带序号的定位标，输入框切换为该标记的局部修改，左侧出现删除标记按钮，右侧对勾在有内容时可回到一级输入框；
- 已有带内容的定位标时，一级输入框上方的提示显示「n 处标记」；删除的标记不计数；
- 编辑期间图片仍可缩放和拖动，标记按图片百分比坐标跟随；
- 发送时把一级说明与各定位标拼成一条消息，并把被编辑图片作为附件发送：

  ```text
  一级输入框内容

  1.(x:50%y:50%)一号标记的局部修改

  2.(x:20%y:80%)二号标记的局部修改
  ```

- 编辑模式下点击图片外不会退出，只有右上角关闭按钮会退出预览。

## 多模态输入

用户附件里的图片在模型声明 `supports_images` 时，会以 `image_url` 内容块随本轮消息直接发送，最多 4 张；其余附件仍以路径清单形式出现在消息文本中。图片块只注入本轮请求的模型历史副本，持久化消息保持纯文本，后续轮次需要时可由 `read_image` 重新读取。

## 验证

- 后端：`tests/responses_test.py`、`tests/imagegen_test.py`、`tests/multimodal_test.py`、`tests/api_mode_test.py`。
- 前端：`cd frontend; npm run typecheck`。

## 独立 Rust 后端进度（2026-12-15）

Rust 端优先从当前供应商选择 image 模型，再查找其他供应商。已离线回放 OpenAI 兼容的 generations 和 edits 接口、base64 返回及图片事件。参考图最多四张，单张 8 MB，生成文件在工作区 .alembic/generated/，会话仅保存元数据。尚未支持仅返回 URL 的供应商。
