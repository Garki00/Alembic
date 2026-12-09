// Role-play characters and their private conversation history.

import { api } from './client'
import type { HistoryMessage, SessionSummary, UsageInfo } from './types'

export interface RoleAttribute {
  key: string
  value: string
}

export interface RoleInfo {
  id: string
  name: string
  description: string
  attributes: RoleAttribute[]
  avatar: string
  created_at: string
  updated_at: string
}

export interface RoleState {
  roles: RoleInfo[]
}

export interface RoleMessages {
  session_id: string
  messages: HistoryMessage[]
  turns: number
  compactions: number
  tokens: number
  token_source: string
  max_tokens: number
  context_window?: number
  usage: UsageInfo
}

export function getRoles(): Promise<RoleState> {
  return api<RoleState>('/api/roles')
}

export function createRole(payload: {
  name: string
  description: string
  attributes: RoleAttribute[]
  avatar: string
}): Promise<RoleState> {
  return api<RoleState>('/api/roles', { method: 'POST', body: payload })
}

export function updateRole(
  id: string,
  payload: { name: string; description: string; attributes: RoleAttribute[]; avatar: string },
): Promise<RoleState> {
  return api<RoleState>(`/api/roles/${encodeURIComponent(id)}`, { method: 'PUT', body: payload })
}

export function deleteRoleApi(id: string): Promise<RoleState> {
  return api<RoleState>(`/api/roles/${encodeURIComponent(id)}`, { method: 'DELETE' })
}

export function getRoleSessions(id: string): Promise<{ sessions: SessionSummary[] }> {
  return api<{ sessions: SessionSummary[] }>(`/api/roles/${encodeURIComponent(id)}/sessions`)
}

export function getRoleMessages(id: string, sessionId: string): Promise<RoleMessages> {
  return api<RoleMessages>(
    `/api/roles/${encodeURIComponent(id)}/sessions/${encodeURIComponent(sessionId)}/messages`,
  )
}

export function updateRoleSession(
  id: string,
  sessionId: string,
  payload: { title?: string; pinned?: boolean },
): Promise<{ session: SessionSummary }> {
  return api<{ session: SessionSummary }>(
    `/api/roles/${encodeURIComponent(id)}/sessions/${encodeURIComponent(sessionId)}`,
    { method: 'PATCH', body: payload },
  )
}

export function deleteRoleSession(id: string, sessionId: string): Promise<{ ok: boolean }> {
  return api<{ ok: boolean }>(
    `/api/roles/${encodeURIComponent(id)}/sessions/${encodeURIComponent(sessionId)}`,
    { method: 'DELETE' },
  )
}
