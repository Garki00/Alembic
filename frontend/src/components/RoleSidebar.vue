<script setup lang="ts">
import { onMounted } from 'vue'
import type { RoleInfo } from '../api/roles'
import type { SessionSummary } from '../api/types'
import { errorMessage } from '../api/client'
import { useChatStore } from '../stores/chat'
import { useRolesStore } from '../stores/roles'
import { useUiStore } from '../stores/ui'
import RoleAvatar from './RoleAvatar.vue'
import RoleSessionRow from './RoleSessionRow.vue'
import ChevronIcon from './ChevronIcon.vue'

const roles = useRolesStore()
const chat = useChatStore()
const ui = useUiStore()

function expanded(roleId: string): boolean {
  return ui.isExpanded(roleId)
}

function toggleRole(role: RoleInfo): void {
  ui.activeRoleId = role.id
  ui.expanded[role.id] = !expanded(role.id)
  if (expanded(role.id) && !chat.sessionId && chat.draftRoleId !== role.id) {
    chat.startRoleDraft(role.id)
  }
  void roles.refreshSessions(role.id)
}

function startRoleChat(role: RoleInfo): void {
  ui.activeRoleId = role.id
  ui.expanded[role.id] = true
  chat.startRoleDraft(role.id)
  ui.focusComposer()
}

async function openSession(role: RoleInfo, sessionId: string): Promise<void> {
  try {
    await chat.openRoleSession(role.id, sessionId)
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  }
}

/** Pinned conversations first, then most recently updated. */
function sessionsFor(roleId: string): SessionSummary[] {
  return [...roles.sessionsOf(roleId)].sort((a, b) => (
    Number(Boolean(b.pinned)) - Number(Boolean(a.pinned))
    || String(b.updated_at || '').localeCompare(String(a.updated_at || ''))
  ))
}

async function refresh(roleId: string): Promise<void> {
  await roles.refreshSessions(roleId)
}

onMounted(async () => {
  await roles.load()
  await roles.refreshAllSessions()
})
</script>

<template>
  <nav class="role-nav" aria-label="角色">
    <p v-if="roles.error" class="ws-empty">{{ roles.error }}</p>
    <p v-else-if="!roles.roles.length" class="ws-empty">还没有角色</p>
    <div v-for="role in roles.roles" :key="role.id" class="ws-group" :class="{ active: role.id === ui.activeRoleId }">
      <div class="ws-head role-head" @click="toggleRole(role)">
        <span class="ws-caret"><ChevronIcon :direction="expanded(role.id) ? 'down' : 'right'" /></span>
        <RoleAvatar :avatar="role.avatar" :size="22" />
        <span class="ws-name">{{ role.name }}</span>
        <button type="button" class="ws-action" title="新建角色对话" @click.stop="startRoleChat(role)">＋</button>
      </div>
      <div v-show="expanded(role.id)" class="ws-sessions">
        <RoleSessionRow
          v-for="session in sessionsFor(role.id)"
          :key="session.id"
          :role-id="role.id"
          :session="session"
          :active="session.id === chat.sessionId"
          @select="openSession(role, session.id)"
          @changed="refresh(role.id)"
        />
        <p v-if="!sessionsFor(role.id).length" class="ws-session-empty">还没有对话</p>
      </div>
    </div>
  </nav>
</template>

<style scoped>
.role-nav { display: flex; flex-direction: column; gap: 2px; overflow-y: auto; overflow-x: hidden; min-height: 0; padding-bottom: 6px; }
.role-head { gap: 7px; }
</style>
