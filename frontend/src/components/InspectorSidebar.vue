<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { beginResize } from '../lib/resize'
import { edgeScrollDelta, SIDEBAR_SNAP_DISTANCE } from '../lib/sidebar-sort'
import { useInspectorStore, type InspectorTab } from '../stores/inspector'
import BrowserView from './BrowserView.vue'
import FileExplorer from './FileExplorer.vue'
import FileViewer from './FileViewer.vue'
import SubagentConversation from './SubagentConversation.vue'

const inspector = useInspectorStore()
const addOpen = ref(false)
const tabsEl = ref<HTMLElement | null>(null)
const clippedLeft = ref(false)
const clippedRight = ref(false)
const addMenu = ref<HTMLElement | null>(null)
const activeTab = computed(() => inspector.activeTab)
interface TabPointer {
  id: string
  pointerId: number
  startX: number
  startY: number
  x: number
  y: number
  offsetX: number
  offsetY: number
  width: number
  height: number
}

interface TabPreview {
  id: string
  beforeId: string | null
  snapped: boolean
  width: number
  height: number
}

let tabPointer: TabPointer | null = null
let dragFrame = 0
let pointerListeners: AbortController | null = null
const tabPreview = ref<TabPreview | null>(null)
const tabDragPosition = ref<{ x: number; y: number } | null>(null)
const visibleTabs = computed(() => {
  const preview = tabPreview.value
  if (!preview) return inspector.tabs
  const dragged = inspector.tabs.find((tab) => tab.id === preview.id)
  if (!dragged) return inspector.tabs
  const tabs = inspector.tabs.filter((tab) => tab.id !== preview.id)
  if (preview.snapped) {
    const before = tabs.findIndex((tab) => tab.id === preview.beforeId)
    tabs.splice(before < 0 ? tabs.length : before, 0, dragged)
  }
  return tabs
})
const floatingTab = computed(() => {
  const preview = tabPreview.value
  return preview ? inspector.tabs.find((tab) => tab.id === preview.id) : null
})

function tabIcon(tab: InspectorTab): string {
  if (tab.kind === 'files') return '▤'
  if (tab.kind === 'subagent') return '◫'
  if (tab.kind === 'browser') return '◎'
  return tab.diff ? '±' : '·'
}

watch(
  () => inspector.activeId,
  () => {
    nextTick(() => {
      const container = tabsEl.value
      const active = container?.querySelector<HTMLElement>('.inspector-tab.active')
      if (!container || !active || tabPreview.value) return
      const left = active.offsetLeft
      const right = left + active.offsetWidth
      if (left < container.scrollLeft) {
        container.scrollLeft = Math.max(0, left - 6)
      } else if (right > container.scrollLeft + container.clientWidth) {
        container.scrollLeft = right - container.clientWidth + 6
      }
    })
  },
  { flush: 'post' },
)

function updateTabEdges(): void {
  const tabs = tabsEl.value
  const track = tabs?.firstElementChild
  if (!tabs || !track || !tabs.clientWidth) {
    clippedLeft.value = false
    clippedRight.value = false
    return
  }
  // 直接比较轨道与视口边缘，避免整数列宽与小数滚动位置造成残留提示。
  const bounds = tabs.getBoundingClientRect()
  const content = track.getBoundingClientRect()
  clippedLeft.value = content.left < bounds.left - 0.5
  clippedRight.value = content.right > bounds.right + 0.5
}

watch(tabsEl, (tabs, _previous, onCleanup) => {
  updateTabEdges()
  if (!tabs) return
  const observer = new ResizeObserver(updateTabEdges)
  observer.observe(tabs)
  if (tabs.firstElementChild) observer.observe(tabs.firstElementChild)
  onCleanup(() => observer.disconnect())
}, { flush: 'post' })

watch(
  () => inspector.tabs.map((tab) => tab.id),
  (ids) => {
    if (tabPointer && !ids.includes(tabPointer.id)) endTabDrag()
  },
)

function scrollTabs(event: WheelEvent): void {
  const mode = event.deltaMode
  if (event.ctrlKey || Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return
  const tabs = tabsEl.value
  if (!tabs || tabs.scrollWidth <= tabs.clientWidth) return

  const step = mode === WheelEvent.DOM_DELTA_PAGE ? tabs.clientWidth
    : mode === WheelEvent.DOM_DELTA_LINE ? parseFloat(getComputedStyle(tabs).lineHeight)
    : 1
  const left = tabs.scrollLeft
  tabs.scrollLeft += event.deltaY * step
  // 列宽会取整，滚动位置可能有小数。以实际移动结果判定是否已到边缘。
  if (tabs.scrollLeft !== left) event.preventDefault()
}

function tabInsertion(tabs: HTMLElement, id: string, x: number): string | null {
  const position = x - tabs.getBoundingClientRect().left + tabs.scrollLeft
  const track = tabs.firstElementChild
  if (!track) return null
  for (const tab of track.children) {
    if (!(tab instanceof HTMLElement) || !tab.dataset.tabId || tab.dataset.tabId === id) continue
    // 过渡动画使用 transform，布局坐标保持稳定，避免在两个插入位置之间反复跳动。
    if (position < tab.offsetLeft + tab.offsetWidth / 2) return tab.dataset.tabId
  }
  return null
}

function scrollDragEdge(tabs: HTMLElement, rect: DOMRect, x: number): boolean {
  const before = tabs.scrollLeft
  tabs.scrollLeft += edgeScrollDelta(x, rect.left, rect.right)
  return tabs.scrollLeft !== before
}

function renderTabDrag(): void {
  dragFrame = 0
  const tabs = tabsEl.value
  const pointer = tabPointer
  const current = tabPreview.value
  if (!tabs || !pointer || !current) return
  const rect = tabs.getBoundingClientRect()
  const { id, x, y, offsetX, offsetY, width, height } = pointer
  const snapDistance = SIDEBAR_SNAP_DISTANCE
  const snapped = x >= rect.left - snapDistance && x <= rect.right + snapDistance
    && y >= rect.top - snapDistance && y <= rect.bottom + snapDistance
  const scrolled = snapped && scrollDragEdge(tabs, rect, x)
  const beforeId = snapped ? tabInsertion(tabs, id, x) : null
  // 吸附时只固定垂直位置，标签沿横向继续跟随鼠标。
  tabDragPosition.value = { x: x - offsetX, y: snapped ? rect.top + (rect.height - height) / 2 : y - offsetY }
  if (snapped !== current.snapped || beforeId !== current.beforeId) {
    tabPreview.value = { id, beforeId, snapped, width, height }
  }
  if (scrolled) dragFrame = requestAnimationFrame(renderTabDrag)
}

function moveTabPointer(event: PointerEvent): void {
  const pointer = tabPointer
  if (!pointer || event.pointerId !== pointer.pointerId) return
  if (!(event.buttons & 1)) {
    endTabDrag()
    return
  }
  pointer.x = event.clientX
  pointer.y = event.clientY
  if (!tabPreview.value) {
    if (Math.hypot(pointer.x - pointer.startX, pointer.y - pointer.startY) < 5) return
    const index = inspector.tabs.findIndex((tab) => tab.id === pointer.id)
    tabPreview.value = {
      id: pointer.id, beforeId: inspector.tabs[index + 1]?.id ?? null, snapped: true,
      width: pointer.width, height: pointer.height,
    }
    tabDragPosition.value = { x: pointer.x - pointer.offsetX, y: pointer.startY - pointer.offsetY }
    document.documentElement.classList.add('sidebar-pointer-reordering')
    window.getSelection()?.removeAllRanges()
  }
  const tabs = tabsEl.value
  // 达到拖动阈值才捕获指针。窗口内仍由全局事件跟踪，捕获丢失时可以恢复。
  if (tabs && !tabs.hasPointerCapture(pointer.pointerId)) tabs.setPointerCapture(pointer.pointerId)
  if (!dragFrame) dragFrame = requestAnimationFrame(renderTabDrag)
}

function finishTabPointer(event: PointerEvent): void {
  const pointer = tabPointer
  if (!pointer || event.pointerId !== pointer.pointerId) return
  if (event.type === 'pointerup' && tabPreview.value) {
    pointer.x = event.clientX
    pointer.y = event.clientY
    cancelAnimationFrame(dragFrame)
    renderTabDrag()
    const preview = tabPreview.value
    if (preview.snapped) inspector.moveTab(pointer.id, preview.beforeId)
  }
  endTabDrag(false)
}

function endTabDrag(releaseCapture = true): void {
  const pointer = tabPointer
  const tabs = tabsEl.value
  cancelAnimationFrame(dragFrame)
  dragFrame = 0
  pointerListeners?.abort()
  pointerListeners = null
  tabPointer = null
  tabPreview.value = null
  tabDragPosition.value = null
  document.documentElement.classList.remove('sidebar-pointer-reordering')
  if (releaseCapture && pointer && tabs?.hasPointerCapture(pointer.pointerId)) {
    tabs.releasePointerCapture(pointer.pointerId)
  }
}

function startTabPointer(event: PointerEvent, id: string): void {
  if (tabPointer || event.button !== 0 || event.pointerType === 'touch') return
  if (event.target instanceof Element && event.target.closest('button')) return
  const tab = event.currentTarget as HTMLElement
  const rect = tab.getBoundingClientRect()
  const { clientX: x, clientY: y, pointerId } = event
  tabPointer = {
    id, pointerId, startX: x, startY: y, x, y,
    offsetX: x - rect.left, offsetY: y - rect.top, width: rect.width, height: rect.height,
  }
  pointerListeners = new AbortController()
  const options = { signal: pointerListeners.signal }
  window.addEventListener('pointermove', moveTabPointer, options)
  window.addEventListener('pointerup', finishTabPointer, options)
  window.addEventListener('pointercancel', finishTabPointer, options)
  window.addEventListener('blur', () => endTabDrag(), options)
}

function onResize(event: PointerEvent): void {
  beginResize('right', event, (width) => inspector.setWidth(width))
}

function chooseFiles(): void {
  addOpen.value = false
  inspector.openFiles()
}

function chooseBrowser(): void {
  addOpen.value = false
  inspector.openBrowser()
}

/** A click anywhere outside the add menu closes it. */
function onDocumentPointer(event: PointerEvent): void {
  if (!addOpen.value) return
  const root = addMenu.value
  if (root && event.target instanceof Node && root.contains(event.target)) return
  addOpen.value = false
}

function onDocumentKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape') return
  addOpen.value = false
  if (tabPointer) endTabDrag()
}

onMounted(() => {
  document.addEventListener('pointerdown', onDocumentPointer)
  document.addEventListener('keydown', onDocumentKeydown)
})

onBeforeUnmount(() => {
  endTabDrag()
  document.removeEventListener('pointerdown', onDocumentPointer)
  document.removeEventListener('keydown', onDocumentKeydown)
})
</script>

<template>
  <aside id="inspector" class="inspector" :class="{ 'inspector-file-view': activeTab?.kind === 'file' }">
    <div
      class="inspector-resizer"
      role="separator"
      aria-orientation="vertical"
      aria-label="调整右侧栏宽度"
      title="拖动调整右侧栏宽度"
      @pointerdown="onResize"
    ></div>
    <header class="inspector-bar">
      <div
        v-if="inspector.tabs.length"
        class="inspector-tabs-viewport"
        :class="{ 'clipped-left': clippedLeft, 'clipped-right': clippedRight }"
      >
        <div
          ref="tabsEl"
          class="inspector-tabs"
          @wheel="scrollTabs"
          @scroll.passive="updateTabEdges"
        >
          <TransitionGroup tag="div" name="inspector-tabs-order" class="inspector-tab-track">
            <div
              v-for="tab in visibleTabs"
              :key="tab.id"
              class="inspector-tab"
              :class="{ active: tab.id === inspector.activeId, 'inspector-tab-slot': tab.id === tabPreview?.id }"
              :data-tab-id="tab.id"
              @pointerdown="startTabPointer($event, tab.id)"
              :title="tab.kind === 'file' ? tab.path : tab.title"
              @click="inspector.setActive(tab.id)"
            >
              <span class="inspector-tab-icon">
                {{ tabIcon(tab) }}
              </span>
              <span class="inspector-tab-title">{{ tab.title }}</span>
              <button
                type="button"
                class="inspector-tab-close"
                title="关闭标签页"
                @click.stop="inspector.closeTab(tab.id)"
              >
                ×
              </button>
            </div>
          </TransitionGroup>
        </div>
      </div>
      <span v-else class="inspector-bar-spacer"></span>
      <div v-if="inspector.canAddTab" ref="addMenu" class="inspector-add">
        <button
          type="button"
          class="icon-btn inspector-add-btn"
          title="新建标签页"
          aria-label="新建标签页"
          :aria-expanded="addOpen"
          @click.stop="addOpen = !addOpen"
        >
          <svg class="icon-plus" viewBox="0 0 16 16" aria-hidden="true">
            <path
              d="M8 3.2v9.6M3.2 8h9.6"
              fill="none"
              stroke="currentColor"
              stroke-width="1.5"
              stroke-linecap="round"
            />
          </svg>
        </button>
        <div v-if="addOpen" class="inspector-add-menu">
          <button type="button" @click="chooseFiles">工作区文件</button>
          <button type="button" @click="chooseBrowser">浏览器</button>
        </div>
      </div>
    </header>

    <div class="inspector-body">
      <div v-if="!activeTab" class="inspector-options">
        <button type="button" class="inspector-option" @click="chooseFiles">
          <span class="inspector-option-icon">▤</span>
          <span>
            <strong>工作区文件</strong>
            <small>浏览并预览当前工作区的文件</small>
          </span>
        </button>
        <button type="button" class="inspector-option" @click="chooseBrowser">
          <span class="inspector-option-icon">◎</span>
          <span>
            <strong>浏览器</strong>
            <small>在侧边栏打开网页</small>
          </span>
        </button>
      </div>

      <FileExplorer v-else-if="activeTab.kind === 'files'" />
      <FileViewer v-else-if="activeTab.kind === 'file'" :path="activeTab.path" :diff="activeTab.diff" />
      <SubagentConversation v-else-if="activeTab.kind === 'subagent'" :agent-id="activeTab.agentId" />
      <BrowserView v-else :tab="activeTab" />
    </div>
  </aside>
  <Teleport to="body">
    <div
      v-if="floatingTab && tabPreview && tabDragPosition"
      class="inspector-tab inspector-tab-floating"
      aria-hidden="true"
      :style="{
        width: `${tabPreview.width}px`,
        height: `${tabPreview.height}px`,
        transform: `translate3d(${tabDragPosition.x}px, ${tabDragPosition.y}px, 0)`,
      }"
    >
      <span class="inspector-tab-icon">{{ tabIcon(floatingTab) }}</span>
      <span class="inspector-tab-title">{{ floatingTab.title }}</span>
      <span class="inspector-tab-close">×</span>
    </div>
  </Teleport>
</template>
