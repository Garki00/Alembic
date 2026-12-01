import { defineStore } from 'pinia'
import type { SessionSummary } from '../api/types'
import {
  createRole,
  deleteRoleApi,
  getRoleSessions,
  getRoles,
  updateRole,
  type RoleAttribute,
  type RoleInfo,
} from '../api/roles'
import { errorMessage } from '../api/client'

interface RoleDraft {
  name: string
  description: string
  attributes: RoleAttribute[]
  avatar: string
}

export const useRolesStore = defineStore('roles', {
  state: () => ({
    roles: [] as RoleInfo[],
    sessions: {} as Record<string, SessionSummary[]>,
    loaded: false,
    loading: false,
    error: '',
  }),

  getters: {
    roleById(state) {
      return (id: string): RoleInfo | undefined => state.roles.find((role) => role.id === id)
    },
    sessionsOf(state) {
      return (id: string): SessionSummary[] => state.sessions[id] || []
    },
  },

  actions: {
    async load(force = false): Promise<void> {
      if (this.loading || (this.loaded && !force)) return
      this.loading = true
      this.error = ''
      try {
        this.roles = (await getRoles()).roles
        this.loaded = true
      } catch (error) {
        this.error = errorMessage(error)
      } finally {
        this.loading = false
      }
    },

    async refreshSessions(roleId: string): Promise<void> {
      try {
        this.sessions[roleId] = (await getRoleSessions(roleId)).sessions
      } catch (error) {
        this.sessions[roleId] = []
        this.error = errorMessage(error)
      }
    },

    async refreshAllSessions(): Promise<void> {
      await Promise.all(this.roles.map((role) => this.refreshSessions(role.id)))
    },

    async create(draft: RoleDraft): Promise<RoleInfo | null> {
      try {
        this.roles = (await createRole(draft)).roles
        this.loaded = true
        return this.roles[this.roles.length - 1] || null
      } catch (error) {
        this.error = errorMessage(error)
        throw error
      }
    },

    async update(id: string, draft: RoleDraft): Promise<boolean> {
      try {
        this.roles = (await updateRole(id, draft)).roles
        return true
      } catch (error) {
        this.error = errorMessage(error)
        throw error
      }
    },

    async remove(id: string): Promise<void> {
      try {
        this.roles = (await deleteRoleApi(id)).roles
        delete this.sessions[id]
      } catch (error) {
        this.error = errorMessage(error)
        throw error
      }
    },
  },
})
