<script setup lang="ts">
import { onMounted, ref } from 'vue'
import type { PromptItem } from '../api/prompts'
import { createPrompt, deletePrompt, getPrompts, selectPrompt, updatePrompt } from '../api/prompts'
import type { RoleAttribute, RoleInfo } from '../api/roles'
import { errorMessage } from '../api/client'
import { useRolesStore } from '../stores/roles'
import { useUiStore } from '../stores/ui'
import ConfirmDialog from './ConfirmDialog.vue'
import PromptCard from './PromptCard.vue'
import PromptSheet from './PromptSheet.vue'
import RoleCard from './RoleCard.vue'
import RoleSheet from './RoleSheet.vue'

type Tab = 'prompts' | 'roles'
type SheetMode = 'view' | 'create' | 'edit'
type RoleDraft = { name: string; description: string; attributes: RoleAttribute[]; avatar: string }

const TABS: Array<{ id: Tab; label: string }> = [
  { id: 'prompts', label: '提示词' },
  { id: 'roles', label: '角色' },
]

const ui = useUiStore()
const roles = useRolesStore()
const tab = ref<Tab>('prompts')
const view = ref<'grid' | 'list'>('grid')
const prompts = ref<PromptItem[]>([])
const selected = ref('')
const loading = ref(false)
const loadError = ref('')
const saving = ref(false)
const sheetOpen = ref(false)
const sheetMode = ref<SheetMode>('view')
const active = ref<PromptItem | null>(null)
const deleteTarget = ref<PromptItem | null>(null)
const roleSheetOpen = ref(false)
const roleSheetMode = ref<SheetMode>('view')
const activeRole = ref<RoleInfo | null>(null)
const roleDeleteTarget = ref<RoleInfo | null>(null)

async function load(): Promise<void> {
  loading.value = true
  loadError.value = ''
  try {
    const state = await getPrompts()
    prompts.value = state.prompts
    selected.value = state.selected
    await roles.load(true)
  } catch (error) {
    loadError.value = errorMessage(error)
  } finally {
    loading.value = false
  }
}

async function choose(id: string): Promise<void> {
  if (selected.value === id) return
  try {
    const state = await selectPrompt(id)
    prompts.value = state.prompts
    selected.value = state.selected
    ui.showToast('提示词已切换')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  }
}

function startCreate(): void {
  active.value = null
  sheetMode.value = 'create'
  sheetOpen.value = true
}

function openView(prompt: PromptItem): void {
  active.value = prompt
  sheetMode.value = 'view'
  sheetOpen.value = true
}

function startEdit(): void {
  sheetMode.value = 'edit'
}

async function save(name: string, content: string): Promise<void> {
  saving.value = true
  try {
    const state = sheetMode.value === 'create'
      ? await createPrompt(name, content)
      : await updatePrompt(active.value?.id || '', name, content)
    prompts.value = state.prompts
    selected.value = state.selected
    sheetOpen.value = false
    ui.showToast('提示词已保存')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    saving.value = false
  }
}

async function confirmDelete(): Promise<void> {
  const target = deleteTarget.value
  if (!target) return
  saving.value = true
  try {
    const state = await deletePrompt(target.id)
    prompts.value = state.prompts
    selected.value = state.selected
    deleteTarget.value = null
    ui.showToast('提示词已删除')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    saving.value = false
  }
}

function startRoleCreate(): void {
  activeRole.value = null
  roleSheetMode.value = 'create'
  roleSheetOpen.value = true
}

function openRoleView(role: RoleInfo): void {
  activeRole.value = role
  roleSheetMode.value = 'view'
  roleSheetOpen.value = true
}

function startRoleEdit(): void {
  roleSheetMode.value = 'edit'
}

async function saveRole(draft: RoleDraft): Promise<void> {
  saving.value = true
  try {
    if (roleSheetMode.value === 'create') await roles.create(draft)
    else await roles.update(activeRole.value?.id || '', draft)
    roleSheetOpen.value = false
    ui.showToast('角色已保存')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    saving.value = false
  }
}

async function confirmRoleDelete(): Promise<void> {
  const target = roleDeleteTarget.value
  if (!target) return
  saving.value = true
  try {
    await roles.remove(target.id)
    if (ui.activeRoleId === target.id) ui.activeRoleId = ''
    roleDeleteTarget.value = null
    ui.showToast('角色已删除')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    saving.value = false
  }
}

onMounted(() => { void load() })
</script>

<template>
  <section id="tab-custom" class="settings-page" aria-label="自定义" :aria-busy="loading">
    <header class="settings-page-header">
      <div class="settings-page-heading"><h3>提示词与角色</h3></div>
      <div class="settings-page-toolbar">
        <div class="custom-tabs" role="group" aria-label="自定义类型">
          <button
            v-for="item in TABS"
            :key="item.id"
            type="button"
            :aria-pressed="tab === item.id"
            @click="tab = item.id"
          >{{ item.label }}</button>
        </div>
        <div class="settings-page-actions">
          <button
            type="button"
            class="btn-primary settings-page-action"
            :disabled="loading"
            @click="tab === 'prompts' ? startCreate() : startRoleCreate()"
          >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3.2v9.6M3.2 8h9.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
            {{ tab === 'prompts' ? '添加提示词' : '添加角色' }}
          </button>
          <div class="view-switch" :class="{ list: view === 'list' }" role="group" aria-label="视图">
            <button type="button" class="view-switch-btn" :class="{ active: view === 'grid' }" :aria-pressed="view === 'grid'" aria-label="网格视图" title="网格视图" @click="view = 'grid'">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 2h5v5H2zm7 0h5v5H9zM2 9h5v5H2zm7 0h5v5H9z" fill="currentColor" /></svg>
            </button>
            <button type="button" class="view-switch-btn" :class="{ active: view === 'list' }" :aria-pressed="view === 'list'" aria-label="列表视图" title="列表视图" @click="view = 'list'">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 3h2v2H2zm4 0h8v2H6zM2 7h2v2H2zm4 0h8v2H6zM2 11h2v2H2zm4 0h8v2H6z" fill="currentColor" /></svg>
            </button>
          </div>
        </div>
      </div>
    </header>

    <div class="settings-page-body">
      <section v-if="tab === 'prompts'" aria-label="提示词">
        <p v-if="loadError" class="custom-error" role="alert">
          {{ loadError }}
          <button type="button" class="link-btn" :disabled="loading" @click="load">重试</button>
        </p>
        <div v-else class="prompt-list" :class="view">
          <PromptCard :prompt="null" :selected="selected === ''" @select="choose('')" />
          <PromptCard
            v-for="prompt in prompts"
            :key="prompt.id"
            :prompt="prompt"
            :selected="selected === prompt.id"
            @select="choose(prompt.id)"
            @view="openView(prompt)"
            @remove="deleteTarget = prompt"
          />
        </div>
      </section>
      <section v-else aria-label="角色">
        <p v-if="roles.error" class="custom-error" role="alert">{{ roles.error }}</p>
        <p v-else-if="loading && !roles.roles.length" class="muted" role="status">正在读取角色…</p>
        <div v-else-if="!roles.roles.length" class="settings-page-empty">
          <h4>还没有角色</h4>
          <p class="muted">添加角色后，可以在角色模式中与其对话。</p>
        </div>
        <div v-else class="prompt-list" :class="view">
          <RoleCard
            v-for="role in roles.roles"
            :key="role.id"
            :role="role"
            @view="openRoleView(role)"
            @remove="roleDeleteTarget = role"
          />
        </div>
      </section>
    </div>

    <PromptSheet
      v-if="sheetOpen"
      :mode="sheetMode"
      :prompt="active"
      :busy="saving"
      @save="save"
      @edit="startEdit"
      @close="sheetOpen = false"
    />

    <RoleSheet
      v-if="roleSheetOpen"
      :mode="roleSheetMode"
      :role="activeRole"
      :busy="saving"
      @save="saveRole"
      @edit="startRoleEdit"
      @close="roleSheetOpen = false"
    />

    <ConfirmDialog
      :open="deleteTarget !== null"
      title="删除提示词"
      :message="`删除提示词「${deleteTarget?.name || ''}」？此操作不可恢复。`"
      :busy="saving"
      @cancel="deleteTarget = null"
      @confirm="confirmDelete"
    />

    <ConfirmDialog
      :open="roleDeleteTarget !== null"
      title="删除角色"
      :message="`删除角色「${roleDeleteTarget?.name || ''}」及其全部对话？此操作不可恢复。`"
      :busy="saving"
      @cancel="roleDeleteTarget = null"
      @confirm="confirmRoleDelete"
    />
  </section>
</template>

<style scoped>
.custom-tabs {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 4px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--paper-deep);
}
.custom-tabs button {
  border: 1px solid transparent;
  border-radius: 4px;
  padding: 4px 12px;
  background: transparent;
  color: var(--muted);
  font-size: 12px;
}
.custom-tabs button:hover { color: var(--ink); }
.custom-tabs button[aria-pressed='true'] {
  border-color: var(--border);
  background: var(--card);
  color: var(--ink);
  font-weight: 600;
}
.prompt-list { display: grid; gap: 12px; }
.prompt-list.grid { grid-template-columns: repeat(auto-fill, minmax(min(100%, 240px), 280px)); align-items: start; }
.prompt-list.list { grid-template-columns: minmax(0, 1fr); }
.custom-error {
  margin: 0;
  padding: 10px 12px;
  border: 1px solid var(--danger-border);
  border-radius: 6px;
  background: var(--danger-bg);
  color: var(--danger);
  font-size: 11px;
  overflow-wrap: anywhere;
}
</style>
