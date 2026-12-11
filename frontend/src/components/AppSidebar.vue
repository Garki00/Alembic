<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { SessionSummary, WorkspaceInfo } from '../api/types'
import { errorMessage } from '../api/client'
import { beginResize } from '../lib/resize'
import { edgeScrollDelta, SIDEBAR_SNAP_DISTANCE } from '../lib/sidebar-sort'
import { useChatStore } from '../stores/chat'
import { useUiStore } from '../stores/ui'
import { useWorkspaceStore } from '../stores/workspace'
import { useRolesStore } from '../stores/roles'
import SessionRow from './SessionRow.vue'
import WorkspaceGroup from './WorkspaceGroup.vue'
import AutomationSidebar from './AutomationSidebar.vue'
import RoleSidebar from './RoleSidebar.vue'
import SunIcon from './SunIcon.vue'
import ChevronIcon from './ChevronIcon.vue'

const ui = useUiStore()
const workspace = useWorkspaceStore()
const chat = useChatStore()
const roles = useRolesStore()

const viewMenuOpen = ref(false)
const searchInput = ref<HTMLInputElement | null>(null)
const listEl = ref<HTMLElement | null>(null)

interface SortItem {
  kind: 'workspace' | 'session'
  id: string
  groupId: string | null
}

interface SortPointer extends SortItem {
  scope: HTMLElement
  pointerId: number
  startX: number
  startY: number
  offsetX: number
  offsetY: number
  x: number
  y: number
  width: number
  height: number
  title: string
}

interface SortPreview extends SortItem {
  beforeId: string | null
  snapped: boolean
  width: number
  height: number
  title: string
}

const sortPreview = ref<SortPreview | null>(null)
const sortDragPosition = ref<{ x: number; y: number } | null>(null)
const sortSlotId = computed(() => sortPreview.value?.snapped ? sortPreview.value.id : '')
let sortPointer: SortPointer | null = null
let sortFrame = 0
let sortListeners: AbortController | null = null

const toolbar = ref<HTMLElement | null>(null)

function onResize(event: PointerEvent): void {
  const sidebar = (event.currentTarget as HTMLElement).parentElement
  if (!sidebar) return
  const left = sidebar.getBoundingClientRect().left
  beginResize('left', event, (width) => ui.setSidebarWidth(width - left))
}

function byTime(a: SessionSummary, b: SessionSummary): number {
  return String(b.updated_at || '').localeCompare(String(a.updated_at || ''))
}

function ordered(list: SessionSummary[]): SessionSummary[] {
  const pinned = list.filter((item) => item.pinned).sort(byTime)
  const rest = list.filter((item) => !item.pinned)
  if (ui.sessionSort === 'manual' && ui.manualOrder.length) {
    const index = new Map(ui.manualOrder.map((id, position) => [id, position]))
    rest.sort((a, b) => {
      const left = index.get(a.id) ?? Number.MAX_SAFE_INTEGER
      const right = index.get(b.id) ?? Number.MAX_SAFE_INTEGER
      return left === right ? byTime(a, b) : left - right
    })
  } else {
    rest.sort(byTime)
  }
  return [...pinned, ...rest]
}

const query = computed(() => ui.search.trim().toLowerCase())
const archivedSessions = computed(() => ordered(
  workspace.sessions.filter((item) => item.archived),
))

function matchesWorkspace(item: WorkspaceInfo): boolean {
  return !query.value
    || item.name.toLowerCase().includes(query.value)
    || item.path.toLowerCase().includes(query.value)
}

interface WorkspaceGroupView {
  workspace: WorkspaceInfo
  sessions: SessionSummary[]
  total: number
}

const groups = computed<WorkspaceGroupView[]>(() => {
  const result: WorkspaceGroupView[] = []
  for (const item of workspace.workspaces) {
    const all = workspace.sessionsOf(item.id).filter((session) => !session.archived)
    const workspaceHit = matchesWorkspace(item)
    const hits = query.value
      ? all.filter((session) => (session.title || '').toLowerCase().includes(query.value))
      : all
    if (!workspaceHit && !hits.length) continue
    result.push({
      workspace: item,
      sessions: ordered(workspaceHit ? all : hits),
      total: all.length,
    })
  }
  result.sort((a, b) => {
    if (ui.sessionSort === 'manual' && ui.workspaceOrder.length) {
      const left = ui.workspaceOrder.indexOf(a.workspace.id)
      const right = ui.workspaceOrder.indexOf(b.workspace.id)
      if (left !== right) {
        if (left < 0) return 1
        if (right < 0) return -1
        return left - right
      }
    }
    const latest = (sessions: SessionSummary[]): string => sessions.reduce(
      (value, session) => (String(session.updated_at || '') > value ? String(session.updated_at) : value),
      '',
    )
    return latest(b.sessions).localeCompare(latest(a.sessions))
  })
  return result
})

const flatSessions = computed(() => {
  const workspaceNames = new Map(workspace.workspaces.map((item) => [item.id, item]))
  const list = workspace.sessions.filter((session) => !session.archived).filter((session) => {
    if (!query.value) return true
    if ((session.title || '').toLowerCase().includes(query.value)) return true
    const owner = workspaceNames.get(session.workspace_id)
    return Boolean(owner && (
      owner.name.toLowerCase().includes(query.value)
      || owner.path.toLowerCase().includes(query.value)
    ))
  })
  return ordered(list)
})

function previewOrder<T>(items: T[], key: (item: T) => string, preview: SortPreview): T[] {
  const source = items.find((item) => key(item) === preview.id)
  if (!source) return items
  const rest = items.filter((item) => key(item) !== preview.id)
  if (!preview.snapped) return rest
  const index = preview.beforeId === null ? rest.length : rest.findIndex((item) => key(item) === preview.beforeId)
  if (index < 0) return items
  rest.splice(index, 0, source)
  return rest
}

const previewGroups = computed(() => {
  const preview = sortPreview.value
  if (!preview) return groups.value
  if (preview.kind === 'workspace') return previewOrder(groups.value, (group) => group.workspace.id, preview)
  return groups.value.map((group) => group.workspace.id === preview.groupId
    ? { ...group, sessions: previewOrder(group.sessions, (session) => session.id, preview) }
    : group)
})

const previewFlatSessions = computed(() => {
  const preview = sortPreview.value
  return preview?.kind === 'session' && preview.groupId === null
    ? previewOrder(flatSessions.value, (session) => session.id, preview)
    : flatSessions.value
})

const isEmpty = computed(() => (
  ui.sessionGrouping === 'flat'
    ? !flatSessions.value.length
    : !groups.value.length
))

function openSession(session: SessionSummary): void {
  const fallback = workspace.workspaces[0]?.id || ''
  const target = session.workspace_id || fallback
  if (target) {
    ui.expanded[target] = true
    if (workspace.activeWorkspaceId !== target) void workspace.activateWorkspace(target)
  }
  void chat.openSession(session.id)
    .then(() => { ui.sidebarOpen = false })
    .catch((error) => { ui.showToast(errorMessage(error), true) })
}

/** 在当前选中的工作区开一个还没落库的「新对话」占位。 */
function newChat(): void {
  if (ui.roleMode) {
    const roleId = ui.activeRoleId || roles.roles[0]?.id || ''
    if (!roleId) {
      ui.showToast('先在设置中添加角色', true)
      return
    }
    ui.activeRoleId = roleId
    chat.startRoleDraft(roleId)
    ui.focusComposer()
    return
  }
  const target = workspace.activeWorkspace?.id || ''
  if (!target) {
    ui.openWorkspaceModal()
    return
  }
  ui.expanded[target] = true
  chat.startDraft(target)
  ui.sidebarOpen = false
  ui.focusComposer()
}

function openDraft(): void {
  const target = chat.draftWorkspaceId
  if (target) {
    ui.expanded[target] = true
    if (workspace.activeWorkspaceId !== target) void workspace.activateWorkspace(target)
    chat.startDraft(target)
  }
  ui.focusComposer()
}

function isDraftWorkspace(workspaceId: string): boolean {
  return chat.draftWorkspaceId === workspaceId
}

function openSearch(): void {
  ui.searchOpen = true
  void nextTick(() => searchInput.value?.focus())
}

function closeSearch(): void {
  ui.searchOpen = false
  ui.search = ''
}

function chooseGrouping(grouping: 'workspace' | 'flat'): void {
  ui.setSessionGrouping(grouping)
  viewMenuOpen.value = false
}

function chooseSort(sort: 'recent' | 'manual'): void {
  ui.setSessionSort(sort)
  viewMenuOpen.value = false
}

function displayOrderIds(): string[] {
  if (ui.sessionGrouping === 'flat') return flatSessions.value.map((item) => item.id)
  return groups.value.flatMap((group) => group.sessions.map((item) => item.id))
}

function sessionSortIds(groupId: string | null): string[] {
  const sessions = groupId === null ? flatSessions.value
    : groups.value.find((group) => group.workspace.id === groupId)?.sessions ?? []
  return sessions.filter((session) => !session.pinned).map((session) => session.id)
}

function sortableIds(item: SortItem): string[] {
  return item.kind === 'workspace' ? groups.value.map((group) => group.workspace.id)
    : sessionSortIds(item.groupId)
}

function commitSidebarSort(preview: SortPreview): void {
  const visible = sortableIds(preview)
  if (!visible.includes(preview.id)) return
  const moved = previewOrder(visible, (id) => id, preview)
  if (moved.every((id, index) => id === visible[index])) return

  const workspaceSort = preview.kind === 'workspace'
  const stored = workspaceSort ? ui.workspaceOrder : ui.manualOrder
  const base = [...new Set([...stored, ...(workspaceSort ? visible : displayOrderIds())])]
  // 仅替换本次参与排序的位置，保留筛选隐藏的项目和其他工作区的会话顺序。
  const visibleSet = new Set(visible)
  let index = 0
  const merged = base.map((id) => visibleSet.has(id) ? moved[index++] : id)
  if (workspaceSort) {
    if (ui.sessionSort !== 'manual') ui.setSessionSort('manual')
    ui.setWorkspaceOrder(merged)
  } else {
    ui.setManualOrder(merged)
  }
}

function sidebarInsertion(pointer: SortPointer, bounds: DOMRect): string | null {
  const position = pointer.y - bounds.top + pointer.scope.scrollTop
  for (const row of pointer.scope.children) {
    if (!(row instanceof HTMLElement)) continue
    const id = pointer.kind === 'workspace' ? row.dataset.id : row.dataset.sortSession
    if (!id || id === pointer.id) continue
    // 使用布局坐标，避免重排动画中的视觉偏移影响吸附点。
    if (position < row.offsetTop + row.offsetHeight / 2) return id
  }
  return null
}

function renderSidebarSort(allowScroll = true): void {
  sortFrame = 0
  const list = listEl.value
  const pointer = sortPointer
  const current = sortPreview.value
  if (!list || !pointer || !current || !list.contains(pointer.scope)) return

  const bounds = list.getBoundingClientRect()
  const { x, y, kind, id, groupId, width, height, title, offsetX, offsetY } = pointer
  const distance = SIDEBAR_SNAP_DISTANCE
  const nearList = x >= bounds.left - distance && x <= bounds.right + distance
    && y >= bounds.top - distance && y <= bounds.bottom + distance
  let scope = pointer.scope.getBoundingClientRect()
  const previousScroll = list.scrollTop
  if (allowScroll && nearList) {
    const delta = edgeScrollDelta(y, bounds.top, bounds.bottom)
    const step = kind === 'workspace' ? delta : delta < 0
      ? Math.max(delta, Math.min(0, scope.top - bounds.top))
      : Math.min(delta, Math.max(0, scope.bottom - bounds.bottom))
    if (step) {
      list.scrollTop += step
      scope = pointer.scope.getBoundingClientRect()
    }
  }
  const snapped = nearList && scope.height > 0
    && y >= scope.top - distance && y <= scope.bottom + distance
  const beforeId = snapped ? sidebarInsertion(pointer, scope) : null
  // 保留插入槽和插入线，实际的拖动项在列表上方沿垂直方向跟手。
  sortDragPosition.value = { x: (snapped ? pointer.startX : x) - offsetX, y: y - offsetY }
  if (snapped !== current.snapped || current.beforeId !== beforeId) {
    sortPreview.value = { kind, id, groupId, beforeId, snapped, width, height, title }
  }
  if (list.scrollTop !== previousScroll) sortFrame = requestAnimationFrame(() => renderSidebarSort())
}

function endSidebarSort(releaseCapture = true): void {
  const pointer = sortPointer
  const list = listEl.value
  cancelAnimationFrame(sortFrame)
  sortFrame = 0
  sortListeners?.abort()
  sortListeners = null
  sortPointer = null
  sortPreview.value = null
  sortDragPosition.value = null
  document.documentElement.classList.remove('sidebar-pointer-reordering')
  if (releaseCapture && pointer && list?.hasPointerCapture(pointer.pointerId)) {
    list.releasePointerCapture(pointer.pointerId)
  }
}

function moveSidebarPointer(event: PointerEvent): void {
  const pointer = sortPointer
  if (!pointer || pointer.pointerId !== event.pointerId) return
  if (!(event.buttons & 1)) {
    endSidebarSort()
    return
  }
  pointer.x = event.clientX
  pointer.y = event.clientY
  if (!sortPreview.value) {
    if (Math.hypot(pointer.x - pointer.startX, pointer.y - pointer.startY) < 5) return
    const ids = sortableIds(pointer)
    const { kind, id, groupId, startX, y, offsetX, offsetY, width, height, title } = pointer
    sortPreview.value = { kind, id, groupId, width, height, title, snapped: true, beforeId: ids[ids.indexOf(id) + 1] ?? null }
    sortDragPosition.value = { x: startX - offsetX, y: y - offsetY }
    document.documentElement.classList.add('sidebar-pointer-reordering')
    window.getSelection()?.removeAllRanges()
  }
  const list = listEl.value
  if (list && !list.hasPointerCapture(pointer.pointerId)) list.setPointerCapture(pointer.pointerId)
  if (!sortFrame) sortFrame = requestAnimationFrame(() => renderSidebarSort())
}

function finishSidebarPointer(event: PointerEvent): void {
  const pointer = sortPointer
  if (!pointer || pointer.pointerId !== event.pointerId) return
  if (event.type === 'pointerup' && sortPreview.value) {
    pointer.x = event.clientX
    pointer.y = event.clientY
    cancelAnimationFrame(sortFrame)
    renderSidebarSort(false)
    if (sortPreview.value.snapped) commitSidebarSort(sortPreview.value)
  }
  endSidebarSort(false)
}

function startSidebarPointer(event: PointerEvent): void {
  if (event.button !== 0 || event.pointerType === 'touch' || sortPointer || !(event.target instanceof Element)) return
  if (event.target.closest('button, input, a, textarea, select')) return
  const row = event.target.closest<HTMLElement>('[data-sort-workspace], [data-sort-session]')
  const list = listEl.value
  if (!row || !list) return
  const kind = row.dataset.sortWorkspace ? 'workspace' : 'session'
  const id = row.dataset.sortWorkspace || row.dataset.sortSession
  const scope = kind === 'workspace' ? list : row.parentElement
  const groupId = kind === 'session' ? row.closest<HTMLElement>('.ws-group[data-id]')?.dataset.id ?? null : null
  if (!id || !scope || sortableIds({ kind, id, groupId }).length < 2) return
  const rect = row.getBoundingClientRect()
  const title = row.querySelector('.ws-name, .session-title')?.textContent?.trim() || ''
  const { clientX: x, clientY: y, pointerId } = event
  sortPointer = {
    kind, id, groupId, scope, title, pointerId, startX: x, startY: y, x, y,
    offsetX: x - rect.left, offsetY: y - rect.top, width: rect.width, height: rect.height,
  }
  sortListeners = new AbortController()
  const options = { signal: sortListeners.signal }
  window.addEventListener('pointermove', moveSidebarPointer, options)
  window.addEventListener('pointerup', finishSidebarPointer, options)
  window.addEventListener('pointercancel', finishSidebarPointer, options)
  window.addEventListener('blur', () => endSidebarSort(), options)
  window.addEventListener('keydown', (key) => {
    if (key.key !== 'Escape') return
    if (sortPreview.value) {
      key.preventDefault()
      key.stopPropagation()
    }
    endSidebarSort()
  }, { ...options, capture: true })
}

watch([query, () => ui.sessionGrouping, () => ui.roleMode, () => ui.automationMode], () => endSidebarSort())

function onDocumentClick(event: MouseEvent): void {
  if (!viewMenuOpen.value) return
  if (toolbar.value && event.target instanceof Node && toolbar.value.contains(event.target)) return
  viewMenuOpen.value = false
}

onMounted(() => document.addEventListener('click', onDocumentClick))
onBeforeUnmount(() => {
  endSidebarSort()
  document.removeEventListener('click', onDocumentClick)
})
</script>

<template>
  <aside class="sidebar" id="sidebar">
    <div class="brand">
      <SunIcon />
      <span class="brand-text">ALEMBIC</span>
    </div>

    <AutomationSidebar v-if="ui.automationMode" />
    <div v-else class="sidebar-inner">
      <button
        type="button"
        class="new-chat-btn"
        :title="ui.roleMode ? '在当前角色下新建对话' : '在当前工作区新建对话'"
        @click="newChat"
      >
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M8 3H4.4A1.4 1.4 0 0 0 3 4.4v5.2A1.4 1.4 0 0 0 4.4 11H5v2.4L8.1 11h3.5A1.4 1.4 0 0 0 13 9.6V8.2" />
          <path d="m7 8 .4-2.2 4-4a1 1 0 0 1 1.4 0l.4.4a1 1 0 0 1 0 1.4l-4 4L7 8Z" />
        </svg>
        <span>新对话</span>
      </button>

      <div v-if="!ui.roleMode" ref="toolbar" class="ws-toolbar">
        <Transition name="ws-search" mode="out-in">
          <div v-if="ui.searchOpen" key="search" class="ws-search-box">
            <input
              ref="searchInput"
              v-model="ui.search"
              class="ws-search"
              type="search"
              placeholder="搜索工作区或对话"
              autocomplete="off"
              aria-label="搜索工作区或对话"
              @keydown.esc.prevent="closeSearch"
            />
            <button type="button" class="ws-search-close" title="关闭搜索" @click="closeSearch">
              ×
            </button>
          </div>
          <div v-else key="tools" class="ws-tools">
          <button
            type="button"
            class="icon-btn ws-tool-btn"
            title="视图选项"
            aria-label="视图选项"
            @click.stop="viewMenuOpen = !viewMenuOpen"
          >
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M2.5 4.5h11M2.5 8h11M2.5 11.5h11" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
              <circle cx="5.5" cy="4.5" r="1.5" fill="none" stroke="currentColor" stroke-width="1.2" />
              <circle cx="10.5" cy="8" r="1.5" fill="none" stroke="currentColor" stroke-width="1.2" />
              <circle cx="7" cy="11.5" r="1.5" fill="none" stroke="currentColor" stroke-width="1.2" />
            </svg>
          </button>
          <button
            type="button"
            class="icon-btn ws-tool-btn"
            title="搜索"
            aria-label="搜索"
            @click="openSearch"
          >
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <circle cx="7" cy="7" r="4" fill="none" stroke="currentColor" stroke-width="1.4" />
              <path d="m10 10 3.4 3.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
            </svg>
          </button>
          <button
            type="button"
            class="icon-btn ws-tool-btn"
            title="添加工作区"
            aria-label="添加工作区"
            @click="ui.openWorkspaceModal()"
          >
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M8 3v10M3 8h10" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
            </svg>
          </button>
          </div>
        </Transition>

        <div v-if="viewMenuOpen" class="ws-menu view-menu" @click.stop>
          <div class="ws-menu-label">分组方式</div>
          <button
            type="button"
            class="ws-menu-item"
            :class="{ active: ui.sessionGrouping === 'workspace' }"
            @click="chooseGrouping('workspace')"
          >
            按工作区
          </button>
          <button
            type="button"
            class="ws-menu-item"
            :class="{ active: ui.sessionGrouping === 'flat' }"
            @click="chooseGrouping('flat')"
          >
            单列表
          </button>
          <div class="ws-menu-divider"></div>
          <div class="ws-menu-label">排序方式</div>
          <button
            type="button"
            class="ws-menu-item"
            :class="{ active: ui.sessionSort === 'recent' }"
            @click="chooseSort('recent')"
          >
            最近更新
          </button>
          <button
            type="button"
            class="ws-menu-item"
            :class="{ active: ui.sessionSort === 'manual' }"
            @click="chooseSort('manual')"
          >
            手动排序
          </button>
        </div>
      </div>

      <nav v-if="!ui.roleMode" ref="listEl" class="workspace-list sidebar-sort-list" aria-label="工作区与对话" @pointerdown="startSidebarPointer">
        <p v-if="isEmpty && !archivedSessions.length" class="muted ws-empty">
          {{ query ? '没有匹配的对话' : (workspace.workspaces.length ? '还没有对话' : '还没有工作区') }}
        </p>

        <template v-if="ui.sessionGrouping === 'flat'">
          <TransitionGroup tag="div" name="sidebar-order" class="flat-list">
            <button
              v-if="chat.draftWorkspaceId"
              key="draft"
              type="button"
              class="session-item draft"
              :class="{ active: !chat.sessionId }"
              title="新对话（发送第一条消息后才会保存）"
              @click="openDraft"
            >
              <span class="session-draft-dot" aria-hidden="true"></span>
              <span class="session-title">新对话</span>
            </button>
            <SessionRow
              v-for="session in previewFlatSessions"
              :key="session.id"
              :session="session"
              :active="session.id === chat.sessionId"
              :status="chat.statusOf(session.id)"
              :class="{ 'sidebar-sort-slot': sortPreview?.kind === 'session' && sortSlotId === session.id }"
              @select="openSession(session)"
            />
          </TransitionGroup>
        </template>
        <TransitionGroup v-else name="sidebar-order">
          <WorkspaceGroup
            v-for="group in previewGroups"
            :key="group.workspace.id"
            :workspace="group.workspace"
            :sessions="group.sessions"
            :total-count="group.total"
            :draft="isDraftWorkspace(group.workspace.id)"
            :class="{ 'sidebar-sort-slot': sortPreview?.kind === 'workspace' && sortSlotId === group.workspace.id }"
            :sorting-session-id="sortPreview?.kind === 'session' && sortPreview.groupId === group.workspace.id ? sortSlotId : ''"
            @session-select="openSession"
          />
        </TransitionGroup>

        <div v-if="archivedSessions.length" class="ws-group archived-group">
          <div class="ws-head" @click="ui.archivedOpen = !ui.archivedOpen">
            <span class="ws-caret"><ChevronIcon :direction="ui.archivedOpen ? 'down' : 'right'" /></span>
            <span class="ws-name">已归档</span>
            <span class="ws-count">{{ archivedSessions.length }}</span>
          </div>
          <div v-show="ui.archivedOpen" class="ws-sessions">
            <SessionRow
              v-for="session in archivedSessions"
              :key="session.id"
              :session="session"
              :active="session.id === chat.sessionId"
              :status="chat.statusOf(session.id)"
              archived
            />
          </div>
        </div>
      </nav>
      <RoleSidebar v-else />
    </div>
    <div
      class="sidebar-resizer"
      role="separator"
      aria-orientation="vertical"
      aria-label="调整左侧栏宽度"
      title="拖动调整左侧栏宽度"
      @pointerdown="onResize"
    ></div>
  </aside>
  <Teleport to="body">
    <div
      v-if="sortPreview && sortDragPosition"
      class="sidebar-sort-floating"
      aria-hidden="true"
      :style="{
        width: `${sortPreview.width}px`,
        height: `${sortPreview.height}px`,
        transform: `translate3d(${sortDragPosition.x}px, ${sortDragPosition.y}px, 0)`,
      }"
    >
      <span class="session-title">{{ sortPreview.title }}</span>
    </div>
  </Teleport>
</template>
