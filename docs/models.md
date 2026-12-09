# 模型协议与生图

## 协议模式

供应商条目的 `api_mode` 决定请求走哪条线，空值表示按供应商默认：

| 模式 | 端点 | 客户端 |
| --- | --- | --- |
| `openai` | `POST {base}/chat/completions` | `ChatOpenAI`；DeepSeek 供应商用 `ChatDeepSeek` |
| `anthropic` | `POST {base}/v1/messages` | `ChatAnthropicMessages`，带显式缓存断点 |
| `openai-responses` | `POST {base}/v1/responses` | `ChatResponses` |

实现位置：`agents/model_factory.py` 负责解析模式、Base URL 和客户端；`config/store.py` 负责持久化与取值；`agents/model_usage.py` 归一化流式用量。

OpenAI 兼容的流式响应通常只在最后一个分片上报 `usage`，但个别供应商（例如 SiliconFlow 的 Qwen）会在每个分片重复携带提示词用量并累加输出。LangChain 合并分片时会相加这些用量，客户端只保留最后一个分片的样本，避免提示词被分片数乘大。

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
