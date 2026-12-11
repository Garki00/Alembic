<script setup lang="ts">
import { ref } from 'vue'
import { errorMessage } from '../api/client'
import { useChatStore } from '../stores/chat'
import { useInspectorStore } from '../stores/inspector'
import { useRolesStore } from '../stores/roles'
import { useUiStore } from '../stores/ui'
import { useWorkspaceStore } from '../stores/workspace'

const ui = useUiStore()
const chat = useChatStore()
const inspector = useInspectorStore()
const roles = useRolesStore()
const workspace = useWorkspaceStore()
const switching = ref(false)
function openAutomations(): void {
  ui.automationMode = true
  inspector.hide()
  if (window.alembic && window.matchMedia('(max-width: 960px)').matches) ui.sidebarOpen = true
}

async function selectMode(roleMode: boolean): Promise<void> {
  if (switching.value) return
  ui.automationMode = false
  if (ui.roleMode === roleMode) return
  switching.value = true
  try {
    await toggleMode()
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    switching.value = false
  }
}

async function toggleMode(): Promise<void> {
  if (ui.roleMode) {
    ui.roleMode = false
    ui.activeRoleId = ''
    const target = workspace.activeWorkspace?.id || ''
    if (target) chat.startDraft(target)
    else {
      chat.sessionId = null
      chat.resetConversation()
    }
    return
  }
  await roles.load()
  const active = ui.activeRoleId ? roles.roleById(ui.activeRoleId) : undefined
  const roleId = active?.id || roles.roles[0]?.id || ''
  if (!roleId) {
    ui.showToast('先在设置中添加角色', true)
    return
  }
  await roles.refreshAllSessions()
  ui.roleMode = true
  ui.activeRoleId = roleId
  ui.sidebarCollapsed = false
  inspector.hide()
  if (window.alembic && window.matchMedia('(max-width: 960px)').matches) ui.sidebarOpen = true
  let latest: { roleId: string; sessionId: string; updatedAt: string } | undefined
  for (const role of roles.roles) {
    for (const session of roles.sessionsOf(role.id)) {
      const updatedAt = String(session.updated_at || '')
      if (!latest || updatedAt > latest.updatedAt) {
        latest = { roleId: role.id, sessionId: session.id, updatedAt }
      }
    }
  }
  if (latest) {
    ui.activeRoleId = latest.roleId
    try {
      await chat.openRoleSession(latest.roleId, latest.sessionId)
    } catch (error) {
      ui.showToast(errorMessage(error), true)
      chat.startRoleDraft(latest.roleId)
    }
  } else {
    chat.startRoleDraft(roleId)
  }
}

</script>

<template>
  <nav class="app-navigation" aria-label="应用导航">
    <div class="app-mode-switch" role="group" aria-label="工作模式">
      <button type="button" :class="{ active: !ui.automationMode && !ui.roleMode }" :aria-pressed="!ui.automationMode && !ui.roleMode" title="聊天模式" aria-label="聊天模式" :disabled="switching" @click="selectMode(false)">
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <rect x="2.4" y="3.4" width="11.2" height="9.2" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.3" />
          <path d="M2.8 6.2h10.4M5.6 9.2h4.8" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" />
        </svg>
      </button>
      <button type="button" :class="{ active: !ui.automationMode && ui.roleMode }" :aria-pressed="!ui.automationMode && ui.roleMode" title="角色模式" aria-label="角色模式" :disabled="switching" @click="selectMode(true)">
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <circle cx="8" cy="5.4" r="2.6" fill="none" stroke="currentColor" stroke-width="1.3" />
          <path d="M3.4 13.2c.5-2.4 2.3-3.8 4.6-3.8s4.1 1.4 4.6 3.8" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
        </svg>
      </button>
    </div>
    <button type="button" class="panel-toggle" title="定时任务" aria-label="定时任务" :class="{ 'navigation-active': ui.automationMode }" :aria-pressed="ui.automationMode" :disabled="switching" @click="openAutomations">
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" aria-hidden="true">
        <circle cx="8" cy="8" r="5.5" />
        <path d="M8 5v3l2 1.2" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
    </button>
    <button type="button" class="panel-toggle navigation-settings" title="设置" aria-label="设置" @click="ui.openSettings()">
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" aria-hidden="true">
        <path d="m6.7 2-.4 1.6-1.1.6-1.6-.4-1.3 2.3L3.5 7v1.4l-1.2 1 1.3 2.3 1.6-.5 1.1.7.4 1.6h2.6l.4-1.6 1.1-.7 1.6.5 1.3-2.3-1.2-1V7l1.2-.9-1.3-2.3-1.6.4-1.1-.6L9.3 2Z" stroke-linejoin="round" />
        <circle cx="8" cy="7.8" r="1.8" />
      </svg>
    </button>
  </nav>
</template>
