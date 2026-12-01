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
  <section class="tab-panel custom-panel" id="tab-custom" :aria-busy="loading">
    <div class="custom-head">
      <div class="custom-tabs" role="tablist" aria-label="自定义类型">
        <button
          v-for="item in TABS"
          :key="item.id"
          type="button"
          role="tab"
          :aria-selected="tab === item.id"
          :class="{ active: tab === item.id }"
          @click="tab = item.id"
        >
          {{ item.label }}
        </button>
      </div>
      <div class="view-switch" :class="{ list: view === 'list' }" role="group" aria-label="视图">
        <button type="button" class="view-switch-btn" :class="{ active: view === 'grid' }" :aria-pressed="view === 'grid'" aria-label="网格视图" @click="view = 'grid'">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 2h5v5H2zm7 0h5v5H9zM2 9h5v5H2zm7 0h5v5H9z" fill="currentColor" /></svg>
        </button>
        <button type="button" class="view-switch-btn" :class="{ active: view === 'list' }" :aria-pressed="view === 'list'" aria-label="列表视图" @click="view = 'list'">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 3h2v2H2zm4 0h8v2H6zM2 7h2v2H2zm4 0h8v2H6zM2 11h2v2H2zm4 0h8v2H6z" fill="currentColor" /></svg>
        </button>
      </div>
    </div>

    <template v-if="tab === 'prompts'">
      <div class="prompt-toolbar">
        <button type="button" class="custom-action" :disabled="loading" @click="startCreate">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3.2v9.6M3.2 8h9.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
          <span>添加提示词</span>
        </button>
      </div>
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
    </template>
    <template v-else>
      <div class="prompt-toolbar">
        <button type="button" class="custom-action" :disabled="loading" @click="startRoleCreate">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3.2v9.6M3.2 8h9.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
          <span>添加角色</span>
        </button>
      </div>
      <p v-if="roles.error" class="custom-error" role="alert">{{ roles.error }}</p>
      <div v-else class="prompt-list" :class="view">
        <RoleCard
          v-for="role in roles.roles"
          :key="role.id"
          :role="role"
          @view="openRoleView(role)"
          @remove="roleDeleteTarget = role"
        />
      </div>
      <p v-if="!roles.roles.length" class="custom-empty">还没有角色</p>
    </template>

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
.custom-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
}
.custom-tabs { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
.custom-tabs button {
  border: 1px solid transparent;
  border-radius: 5px;
  padding: 6px 12px;
  background: transparent;
  color: var(--muted);
  font-size: 12px;
}
.custom-tabs button.active { color: var(--emerald); background: var(--paper-deep); border-color: var(--border); }
.prompt-toolbar { display: flex; align-items: center; margin: 12px 0 2px; }
.custom-action {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 9px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--card);
  color: var(--muted);
  font-size: 11px;
  line-height: 1.6;
}
.custom-action svg { width: 13px; height: 13px; flex: none; }
.custom-action:hover:not(:disabled) { border-color: var(--accent-border); color: var(--emerald); background: var(--surface-tint); }
.custom-action:disabled { opacity: 0.5; cursor: default; }
.prompt-list { display: grid; gap: 12px; margin-top: 12px; }
.prompt-list.grid { grid-template-columns: repeat(auto-fill, minmax(240px, 280px)); align-items: start; }
.prompt-list.list { grid-template-columns: minmax(0, 1fr); }
.custom-error { margin: 12px 0 0; color: var(--danger); font-size: 11px; overflow-wrap: anywhere; }
.custom-empty {
  margin: 48px 0 0;
  text-align: center;
  color: var(--soft);
  font-size: 12px;
}
</style>
