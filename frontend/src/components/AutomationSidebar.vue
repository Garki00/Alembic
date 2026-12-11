<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { deleteAutomation, pauseAutomation, queueAutomation, TASK_STATUS, type AutomationTask } from '../api/automations'
import { errorMessage } from '../api/client'
import { useAutomationsStore } from '../stores/automations'
import { useUiStore } from '../stores/ui'
import { useWorkspaceStore } from '../stores/workspace'
import ConfirmDialog from './ConfirmDialog.vue'
import FloatingMenu from './FloatingMenu.vue'

const automations = useAutomationsStore()
const ui = useUiStore()
const workspace = useWorkspaceStore()
const now = ref(Date.now() / 1000)
const menuTask = ref<AutomationTask | null>(null)
const menuAnchor = ref<HTMLElement | null>(null)
const deleting = ref<AutomationTask | null>(null)
const busy = ref(false)
const deleteError = ref('')
let timer = 0

onMounted(() => { timer = window.setInterval(() => { now.value = Date.now() / 1000 }, 1000) })
onBeforeUnmount(() => window.clearInterval(timer))

const groups = computed(() => {
  const grouped = new Map<string, { label: string; tasks: AutomationTask[] }>()
  if (automations.groupBy === 'status') {
    for (const [key, label] of Object.entries(TASK_STATUS)) grouped.set(key, { label, tasks: [] })
  }
  for (const task of automations.tasks) {
    const grouping = automations.groupBy
    const key = grouping === 'status' ? task.status : grouping === 'workspace' ? task.workspace_id : 'all'
    if (!grouped.has(key)) {
      const label = grouping === 'all' ? '' : !key ? '默认工作区'
        : workspace.workspaces.find((item) => item.id === key)?.name || '已移除的工作区'
      grouped.set(key, { label, tasks: [] })
    }
    grouped.get(key)?.tasks.push(task)
  }
  return [...grouped.entries()].filter(([, group]) => group.tasks.length)
})

function countdown(task: AutomationTask): string {
  if (task.running) return '执行中'
  if (task.queued) return '等待执行'
  if (task.next_at === null) return TASK_STATUS[task.status]
  const remaining = Math.ceil(task.next_at - now.value)
  if (remaining <= 0) return '等待执行'
  const minutes = Math.floor(remaining / 60)
  const hours = Math.floor(minutes / 60)
  const days = Math.floor(hours / 24)
  if (days) return `${days} 天 ${hours % 24} 小时后`
  if (hours) return `${hours} 小时 ${minutes % 60} 分钟后`
  if (minutes) return `${minutes} 分钟后`
  return `${remaining} 秒后`
}

function select(task: AutomationTask): void {
  void automations.select(task.id)
  ui.sidebarOpen = false
}

function openMenu(task: AutomationTask, event: MouseEvent): void {
  menuTask.value = task
  menuAnchor.value = event.currentTarget as HTMLElement
}

function edit(task: AutomationTask): void {
  menuTask.value = null
  automations.editor = { task }
}

async function act(task: AutomationTask, operation: 'run' | 'pause'): Promise<void> {
  menuTask.value = null
  try {
    if (operation === 'run') {
      await queueAutomation(task.id)
      select(task)
    } else {
      await pauseAutomation(task.id, task.status !== 'paused')
    }
    await automations.refresh()
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  }
}

function confirmDelete(task: AutomationTask): void {
  menuTask.value = null
  deleteError.value = ''
  deleting.value = task
}

async function remove(): Promise<void> {
  if (!deleting.value || busy.value) return
  busy.value = true
  deleteError.value = ''
  try {
    await deleteAutomation(deleting.value.id)
    deleting.value = null
    await automations.refresh()
  } catch (error) {
    deleteError.value = errorMessage(error)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="sidebar-inner">
    <button type="button" class="new-chat-btn" @click="automations.editor = {}">
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" aria-hidden="true">
        <rect x="2.5" y="3.5" width="11" height="10" rx="2" />
        <path d="M5 2.2v2.5m6-2.5v2.5M2.5 6.5h11M8 8v4m-2-2h4" stroke-linecap="round" />
      </svg>
      新建自动化任务
    </button>
    <label class="field">
      <span>任务分组</span>
      <select class="automation-choice" v-model="automations.groupBy">
        <option value="status">按状态</option>
        <option value="workspace">按工作区</option>
        <option value="all">全部</option>
      </select>
    </label>
    <nav class="workspace-list" aria-label="自动化任务列表">
      <p v-if="!groups.length" class="muted ws-empty">{{ !automations.listLoaded && automations.refreshing ? '加载中…' : '还没有自动化任务' }}</p>
      <section v-for="[key, group] in groups" :key="key" class="ws-group">
        <div v-if="group.label" class="ws-head"><span class="ws-name">{{ group.label }}</span></div>
        <div v-for="task in group.tasks" :key="task.id" class="session-item automation-row" :class="{ active: task.id === automations.selectedId }">
          <button type="button" class="automation-select session-main" :aria-current="task.id === automations.selectedId" @click="select(task)">
            <span class="session-title">{{ task.name }}</span>
            <small class="muted">{{ countdown(task) }}</small>
          </button>
          <button type="button" class="icon-btn" :aria-label="`${task.name}的更多操作`" title="更多操作" :aria-expanded="menuTask?.id === task.id" @click="openMenu(task, $event)">
            <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
              <circle cx="4" cy="8" r="1" /><circle cx="8" cy="8" r="1" /><circle cx="12" cy="8" r="1" />
            </svg>
          </button>
        </div>
      </section>
    </nav>
    <FloatingMenu :open="Boolean(menuTask)" :anchor="menuAnchor" @close="menuTask = null">
      <template v-if="menuTask">
        <button type="button" class="session-menu-item" @click="edit(menuTask)">编辑任务</button>
        <button type="button" class="session-menu-item" :disabled="menuTask.running || menuTask.queued" @click="act(menuTask, 'run')">立即执行</button>
        <button type="button" class="session-menu-item" :disabled="menuTask.status === 'ended'" @click="act(menuTask, 'pause')">
          {{ menuTask.status === 'paused' ? '恢复执行' : '暂停执行' }}
        </button>
        <button type="button" class="session-menu-item danger" :disabled="menuTask.running" @click="confirmDelete(menuTask)">删除任务</button>
      </template>
    </FloatingMenu>
    <ConfirmDialog
      :open="Boolean(deleting)" title="删除自动化任务"
      :message="`删除「${deleting?.name || ''}」及其执行记录？`"
      :busy="busy" :error="deleteError" @cancel="deleting = null" @confirm="remove"
    />
  </div>
</template>

<style scoped>
.automation-row { padding-block: 2px; }
.automation-select {
  padding: 4px 0;
  border: 0;
  background: transparent;
  color: inherit;
  text-align: left;
}
.automation-select small { font-size: 11px; }
.automation-row .icon-btn { flex: none; }
.automation-row svg { width: 16px; height: 16px; }
</style>
