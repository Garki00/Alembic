/**
 * Model provider templates.
 *
 * All provider-related UI (setup wizard, Settings → Providers) is derived from here:
 * - baseUrl / hint feed form autofill and help text;
 * - modelPlaceholder / modelExamples are template metadata only; the UI does not
 *   show "common models" options;
 * - every provider except Anthropic speaks an OpenAI-compatible protocol;
 *   Anthropic uses its native Messages API so explicit cache breakpoints work.
 *   The cache policy itself is resolved from the model id on the backend.
 */

export type ApiMode = 'openai' | 'anthropic' | 'openai-responses'

export interface ProviderTemplate {
  id: string
  /** Display name shown in the UI (Chinese for some built-in providers). */
  name: string
  /** Short English name, e.g. "DeepSeek". */
  short: string
  baseUrl: string
  modelPlaceholder: string
  modelExamples: string[]
  hint: string
  color: string
  /** Wire protocols this provider can speak; the first one is the default. */
  apiModes?: ApiMode[]
  /** Base URL used when the Anthropic protocol is selected. */
  anthropicBaseUrl?: string
  /** Base URL used when the OpenAI protocol differs from `baseUrl`. */
  openaiBaseUrl?: string
}

export const PROVIDERS: ProviderTemplate[] = [
  {
    id: 'deepseek',
    name: '深度求索',
    short: 'DeepSeek',
    baseUrl: 'https://api.deepseek.com',
    anthropicBaseUrl: 'https://api.deepseek.com/anthropic',
    apiModes: ['openai', 'anthropic'],
    modelPlaceholder: '例如 deepseek-chat',
    modelExamples: ['deepseek-chat', 'deepseek-reasoner'],
    hint: 'DeepSeek 官方 API',
    color: '#4d6bfe',
  },
  {
    id: 'openai',
    name: 'OpenAI',
    short: 'OpenAI',
    baseUrl: 'https://api.openai.com/v1',
    modelPlaceholder: '例如 gpt-4.1-mini',
    modelExamples: ['gpt-4.1', 'gpt-4.1-mini', 'gpt-4o-mini'],
    hint: 'OpenAI 官方 API',
    color: '#10a37f',
  },
  {
    id: 'anthropic',
    name: 'Anthropic Claude',
    short: 'Claude',
    baseUrl: 'https://api.anthropic.com',
    openaiBaseUrl: 'https://api.anthropic.com/v1',
    apiModes: ['anthropic', 'openai'],
    modelPlaceholder: '例如 claude-sonnet-4-5',
    modelExamples: ['claude-sonnet-4-5', 'claude-opus-4-1', 'claude-haiku-4-5'],
    hint: '原生 Messages API，支持显式缓存断点',
    color: '#c96442',
  },
  {
    id: 'qwen',
    name: '阿里云千问',
    short: 'Qwen',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    modelPlaceholder: '例如 qwen-plus',
    modelExamples: ['qwen-plus', 'qwen-max', 'qwen-turbo'],
    hint: 'DashScope 兼容模式',
    color: '#615ced',
  },
  {
    id: 'siliconflow',
    name: '硅基流动',
    short: 'SiliconFlow',
    baseUrl: 'https://api.siliconflow.cn/v1',
    modelPlaceholder: '例如 deepseek-ai/DeepSeek-V3',
    modelExamples: ['deepseek-ai/DeepSeek-V3', 'Qwen/Qwen3-235B-A22B'],
    hint: 'SiliconCloud 托管模型',
    color: '#0f9d8a',
  },
  {
    id: 'xai',
    name: 'xAI',
    short: 'xAI',
    baseUrl: 'https://api.x.ai/v1',
    modelPlaceholder: '例如 grok-4',
    modelExamples: ['grok-4', 'grok-3', 'grok-3-mini'],
    hint: 'xAI 官方 API',
    color: '#1f2937',
  },
  {
    id: 'google',
    name: 'Google Gemini',
    short: 'Gemini',
    baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai',
    modelPlaceholder: '例如 gemini-2.5-pro',
    modelExamples: ['gemini-2.5-pro', 'gemini-2.5-flash'],
    hint: 'Google AI Studio 官方 API',
    color: '#4285f4',
  },
  {
    id: 'moonshot',
    name: '月之暗面',
    short: 'Moonshot',
    baseUrl: 'https://api.moonshot.cn/v1',
    anthropicBaseUrl: 'https://api.moonshot.cn/anthropic',
    apiModes: ['openai', 'anthropic'],
    modelPlaceholder: '例如 kimi-k2-0905-preview',
    modelExamples: ['kimi-k2-0905-preview', 'moonshot-v1-128k'],
    hint: 'Moonshot 官方 API',
    color: '#4b5563',
  },
  {
    id: 'zhipu',
    name: '智谱',
    short: 'Zhipu',
    baseUrl: 'https://open.bigmodel.cn/api/paas/v4',
    anthropicBaseUrl: 'https://open.bigmodel.cn/api/anthropic',
    apiModes: ['openai', 'anthropic'],
    modelPlaceholder: '例如 glm-4.6',
    modelExamples: ['glm-4.6', 'glm-4.5-air'],
    hint: '智谱开放平台 API',
    color: '#1d4ed8',
  },
  {
    id: 'volcengine',
    name: '火山引擎',
    short: 'Volcengine',
    baseUrl: 'https://ark.cn-beijing.volces.com/api/v3',
    modelPlaceholder: '例如 doubao-seed-1-6-250615',
    modelExamples: ['doubao-seed-1-6-250615', 'doubao-1-5-pro-32k'],
    hint: '方舟平台 API，可用推理接入点 ID',
    color: '#1664ff',
  },
  {
    id: 'minimax',
    name: 'MiniMax',
    short: 'MiniMax',
    baseUrl: 'https://api.minimax.chat/v1',
    anthropicBaseUrl: 'https://api.minimax.chat/anthropic',
    apiModes: ['openai', 'anthropic'],
    modelPlaceholder: '例如 MiniMax-M1',
    modelExamples: ['MiniMax-M1', 'abab6.5s-chat'],
    hint: 'MiniMax 官方 API',
    color: '#e8590c',
  },
  {
    id: 'custom',
    name: '自定义供应商',
    short: 'Custom',
    baseUrl: '',
    apiModes: ['openai', 'anthropic'],
    modelPlaceholder: '填写上游模型 ID',
    modelExamples: [],
    hint: 'OpenAI 或 Anthropic 兼容接口，需填 Base URL',
    color: '#65735f',
  },
]

export const CUSTOM_PROVIDER = PROVIDERS[PROVIDERS.length - 1]

/** Older saved providers used ``claude``; the template id is ``anthropic``. */
const PROVIDER_ALIASES: Record<string, string> = { claude: 'anthropic' }

export function providerOf(id: string): ProviderTemplate {
  const raw = (id || '').trim().toLowerCase()
  const key = PROVIDER_ALIASES[raw] || raw
  return PROVIDERS.find((item) => item.id === key) ?? {
    ...CUSTOM_PROVIDER,
    id: key || 'custom',
    name: key || CUSTOM_PROVIDER.name,
    short: key || CUSTOM_PROVIDER.short,
  }
}

export function providerName(id: string): string {
  return providerOf(id).name
}

/** Wire protocols this provider can speak; the first entry is the default. */
export function providerApiModes(id: string): ApiMode[] {
  return providerOf(id).apiModes ?? ['openai']
}

export function providerDefaultApiMode(id: string): ApiMode {
  return providerApiModes(id)[0] ?? 'openai'
}

/** Default base URL for one protocol of a provider. */
export function providerBaseUrl(id: string, mode: ApiMode): string {
  const template = providerOf(id)
  if (mode === 'anthropic') return template.anthropicBaseUrl || template.baseUrl
  return template.openaiBaseUrl || template.baseUrl
}
