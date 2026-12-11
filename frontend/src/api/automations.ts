import { api } from './client'
import type { ThinkingLevel } from './types'

export const SCHEDULE_OPTIONS = {
  once: '仅一次', monthly: '每月', weekly: '每周', weekdays: '工作日',
  daily: '每天', hours: '每 X 小时', minutes: '每 X 分钟',
} as const

export const TASK_STATUS = { enabled: '已开启', paused: '已暂停', ended: '已结束' } as const

export interface AutomationConfig {
  name: string
  prompt: string
  new_conversation: boolean
  workspace_id: string
  provider_id: string
  model_id: string
  thinking: ThinkingLevel
  schedule: keyof typeof SCHEDULE_OPTIONS
  start_at: string
  timezone: string
  interval: number
  time_of_day?: string | null
  month_day?: number | null
  weekdays?: number[] | null
}

export interface AutomationTask extends AutomationConfig {
  id: string
  status: keyof typeof TASK_STATUS
  next_at: number | null
  last_at: number | null
  created_at: number
  queued: boolean
  running?: boolean
}

export interface AutomationRun {
  id: string
  session_id: string
  started_at: number
  finished_at: number | null
  status: 'running' | 'completed' | 'failed'
}

export interface AutomationResult {
  output: string
  error: string
}

export interface AutomationDetail extends AutomationTask {
  runs: AutomationRun[]
}

const root = '/api/automations'
const path = (id: string) => `${root}/${encodeURIComponent(id)}`

export const loadAutomations = () => api<{ tasks: AutomationTask[] }>(root)
export const loadAutomationResult = (task: string, run: string) =>
  api<AutomationResult>(`${path(task)}/runs/${encodeURIComponent(run)}`)
export const loadAutomation = (id: string) => api<AutomationDetail>(path(id))
export const saveAutomation = (config: AutomationConfig, id: string) => api<AutomationTask>(id ? path(id) : root, {
  method: id ? 'PUT' : 'POST', body: config,
})
export const queueAutomation = (id: string) => api(`${path(id)}/run`, { method: 'POST' })
export const pauseAutomation = (id: string, paused: boolean) => api(`${path(id)}/pause`, {
  method: 'POST', body: { paused },
})
export const deleteAutomation = (id: string) => api(path(id), { method: 'DELETE' })
