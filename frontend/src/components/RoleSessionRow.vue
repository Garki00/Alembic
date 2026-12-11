<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import type { SessionSummary } from '../api/types'
import { deleteRoleSession, getRoleMessages, updateRoleSession } from '../api/roles'
import { errorMessage } from '../api/client'
import { downloadConversationMarkdown } from '../lib/conversation-markdown'
import { relativeTime } from '../lib/time'
import { useChatStore } from '../stores/chat'
import { useUiStore } from '../stores/ui'
import ConfirmDialog from './ConfirmDialog.vue'
import ExportConversationMenuItem from './ExportConversationMenuItem.vue'
import FloatingMenu from './FloatingMenu.vue'

const props = defineProps<{ roleId: string; session: SessionSummary; active: boolean }>()
const emit = defineEmits<{ (event: 'select'): void; (event: 'changed'): void }>()

const chat = useChatStore()
const ui = useUiStore()
const menuOpen = ref(false)
const exporting = ref(false)
const menuPoint = ref<{ x: number; y: number } | null>(null)

function openContextMenu(event: MouseEvent): void {
  if (renaming.value) return
  event.preventDefault()
  menuPoint.value = { x: event.clientX, y: event.clientY }
  menuOpen.value = true
}

function toggleMoreMenu(): void {
  menuPoint.value = null
  menuOpen.value = !menuOpen.value
}

async function exportMarkdown(): Promise<void> {
  if (exporting.value) return
  exporting.value = true
  menuOpen.value = false
  const name = title.value
  try {
    const data = await getRoleMessages(props.roleId, props.session.id)
    downloadConversationMarkdown(name, data.messages)
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    exporting.value = false
  }
}
const renaming = ref(false)
const renameValue = ref('')
const renameInput = ref<HTMLInputElement | null>(null)
const moreButton = ref<HTMLButtonElement | null>(null)
const confirming = ref(false)

const title = computed(() => props.session.title || '新对话')
const pinned = computed(() => Boolean(props.session.pinned))
const timeText = computed(() => relativeTime(props.session.updated_at))

function onClick(): void {
  if (renaming.value || menuOpen.value) return
  emit('select')
}

async function patch(payload: { title?: string; pinned?: boolean }): Promise<void> {
  try {
    await updateRoleSession(props.roleId, props.session.id, payload)
    emit('changed')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  }
}

async function togglePin(): Promise<void> {
  menuOpen.value = false
  await patch({ pinned: !pinned.value })
}

function startRename(): void {
  menuOpen.value = false
  renaming.value = true
  renameValue.value = title.value
  void nextTick(() => {
    renameInput.value?.focus()
    renameInput.value?.select()
  })
}

async function finishRename(save: boolean): Promise<void> {
  if (!renaming.value) return
  renaming.value = false
  const value = renameValue.value.trim()
  if (!save || !value || value === title.value) return
  await patch({ title: value })
}

function remove(): void {
  menuOpen.value = false
  confirming.value = true
}

async function confirmRemove(): Promise<void> {
  confirming.value = false
  try {
    await deleteRoleSession(props.roleId, props.session.id)
    if (chat.sessionId === props.session.id) {
      chat.sessionId = null
      chat.resetConversation()
    }
    emit('changed')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  }
}
</script>

<template>
  <div
    class="session-item"
    :class="{ active, pinned }"
    role="button"
    tabindex="0"
    :aria-current="active ? 'page' : undefined"
    @click="onClick"
    @contextmenu="openContextMenu"
    @keydown.enter.prevent="onClick"
  >
    <input
      v-if="renaming"
      ref="renameInput"
      v-model="renameValue"
      class="session-rename"
      @click.stop
      @keydown.enter.prevent="finishRename(true)"
      @keydown.esc.prevent="finishRename(false)"
      @blur="finishRename(true)"
    />
    <span v-else class="session-title-wrap">
      <span class="session-title">{{ title }}</span>
    </span>

    <span class="session-time">{{ timeText }}</span>

    <span class="session-actions">
      <button
        ref="moreButton"
        type="button"
        class="session-icon"
        title="更多"
        @click.stop="toggleMoreMenu"
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <circle cx="8" cy="3.2" r="1.2" fill="currentColor" />
          <circle cx="8" cy="8" r="1.2" fill="currentColor" />
          <circle cx="8" cy="12.8" r="1.2" fill="currentColor" />
        </svg>
      </button>
    </span>

    <FloatingMenu :open="menuOpen" :anchor="moreButton" :point="menuPoint" :height="166" @close="menuOpen = false">
      <ExportConversationMenuItem :busy="exporting" @export="exportMarkdown" />
      <button type="button" class="session-menu-item" @click="togglePin">
        <svg class="menu-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path
            d="M9.6 2.2 13.8 6.4l-1.6.4-2.6 2.6-.3 2.5-1.6 1.6-2.1-2.1-3 3-.6-.6 3-3-2.1-2.1 1.6-1.6 2.5-.3 2.6-2.6.4-1.6Z"
            fill="none"
            stroke="currentColor"
            stroke-width="1.1"
            stroke-linejoin="round"
          />
        </svg>
        <span>{{ pinned ? '取消置顶' : '置顶对话' }}</span>
      </button>
      <button type="button" class="session-menu-item" @click="startRename">
        <svg class="menu-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M10.4 2.9 13.1 5.6 5.9 12.8 2.9 13.1l.3-3z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" />
          <path d="m9.2 4.1 2.7 2.7" fill="none" stroke="currentColor" stroke-width="1.1" />
        </svg>
        <span>重命名</span>
      </button>
      <button type="button" class="session-menu-item danger" @click="remove">
        <svg class="menu-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M3.6 4.8h8.8M6.2 4.8V3.4h3.6v1.4M5 4.8l.6 8h4.8l.6-8" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" />
        </svg>
        <span>删除对话</span>
      </button>
    </FloatingMenu>

    <ConfirmDialog
      :open="confirming"
      title="删除角色对话"
      :message="`删除对话「${title}」？此操作不可恢复。`"
      @cancel="confirming = false"
      @confirm="confirmRemove"
    />
  </div>
</template>
