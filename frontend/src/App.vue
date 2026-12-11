<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import AppNavigation from './components/AppNavigation.vue'
import AppSidebar from './components/AppSidebar.vue'
import AppTitlebar from './components/AppTitlebar.vue'
import AutomationOutput from './components/AutomationOutput.vue'
import ChatComposer from './components/ChatComposer.vue'
import ChatTopbar from './components/ChatTopbar.vue'
import ChatTranscript from './components/ChatTranscript.vue'
import GlobalTooltip from './components/GlobalTooltip.vue'
import InspectorSidebar from './components/InspectorSidebar.vue'
import OnboardingModal from './components/OnboardingModal.vue'
import PanelToggle from './components/PanelToggle.vue'
import ProcessPanel from './components/ProcessPanel.vue'
import SettingsModal from './components/SettingsModal.vue'
import SubagentApprovalBar from './components/SubagentApprovalBar.vue'
import SubagentPanel from './components/SubagentPanel.vue'
import TodoPanel from './components/TodoPanel.vue'
import ToastHost from './components/ToastHost.vue'
import WorkspaceModal from './components/WorkspaceModal.vue'
import { errorMessage } from './api/client'
import { applyTheme, watchSystemTheme } from './lib/theme'
import { useChatStore } from './stores/chat'
import { useInspectorStore } from './stores/inspector'
import { useProcessStore } from './stores/processes'
import { useSubagentStore } from './stores/subagents'
import { SIDEBAR_MIN, useUiStore } from './stores/ui'
import { useWorkspaceStore } from './stores/workspace'

const workspace = useWorkspaceStore()
const chat = useChatStore()
const ui = useUiStore()
const inspector = useInspectorStore()
const processes = useProcessStore()
const subagents = useSubagentStore()

const bootError = ref('')
const mainEl = ref<HTMLElement | null>(null)
const composerDock = ref<HTMLElement | null>(null)
const inspectorOverlay = ref(false)
let dockObserver: ResizeObserver | null = null
let stopSystemThemeWatch: (() => void) | null = null

const MIN_CHAT_WIDTH = 560
const NAVIGATION_WIDTH = 48
const isDesktop = Boolean(window.alembic)
const narrowLayout = window.matchMedia('(max-width: 960px)')
const stackedWebLayout = window.matchMedia('(max-width: 700px)')
const sidebarFloats = ref(narrowLayout.matches)
let layoutFrame = 0

function toggleSidebar(): void {
  if (sidebarFloats.value) ui.sidebarOpen = !ui.sidebarOpen
  else ui.toggleSidebarCollapsed()
}

/** Keep the conversation column readable when both panels are resized. */
function clampLayout(): void {
  const viewport = (window.innerWidth || document.documentElement.clientWidth) - NAVIGATION_WIDTH
  sidebarFloats.value = narrowLayout.matches
  const sidebarInGrid = isDesktop ? !sidebarFloats.value && !ui.sidebarCollapsed : !stackedWebLayout.matches
  const sidebarWidth = sidebarInGrid ? ui.sidebarWidth : 0
  const available = viewport - sidebarWidth
  const inspectorMin = inspector.open ? inspector.activeMinWidth : 0
  inspectorOverlay.value = inspector.open && available < MIN_CHAT_WIDTH + inspectorMin
  if (inspectorOverlay.value || (!isDesktop && stackedWebLayout.matches)) return

  let inspectorWidth = inspector.open ? inspector.width : 0
  let overflow = sidebarWidth + inspectorWidth + MIN_CHAT_WIDTH - viewport
  if (overflow <= 0) return

  if (inspector.open) {
    const target = Math.max(inspectorMin, inspectorWidth - overflow)
    if (target !== inspectorWidth) {
      inspector.setWidth(target)
      overflow -= inspectorWidth - target
      inspectorWidth = target
    }
  }

  if (overflow > 0 && sidebarInGrid) {
    const target = Math.max(SIDEBAR_MIN, sidebarWidth - overflow)
    if (target !== sidebarWidth) {
      ui.setSidebarWidth(target)
      overflow -= sidebarWidth - target
    }
  }

  if (overflow <= 0) return
  if (inspector.open) {
    inspector.hide()
  } else if (isDesktop && sidebarInGrid) {
    ui.sidebarCollapsed = true
  }
}

function queueClamp(): void {
  if (layoutFrame) return
  layoutFrame = window.requestAnimationFrame(() => {
    layoutFrame = 0
    clampLayout()
  })
}

watch(
  () => [ui.sidebarWidth, ui.sidebarCollapsed, inspector.open, inspector.width],
  queueClamp,
  { flush: 'post' },
)

watch(
  () => inspector.activeId,
  () => {
    // 切换标签不应改写侧栏宽度；宽度只在用户拖动或打开时按可用空间收敛。
    queueClamp()
  },
  { flush: 'post' },
)

// 打开侧栏时先按可用宽度收敛，避免先按保存宽度展开再回缩的抖动。
watch(
  () => inspector.open,
  (open) => {
    if (open) clampLayout()
  },
  { flush: 'pre' },
)

watch(
  () => chat.sessionId,
  () => {
    void subagents.refresh()
  },
)

watch(
  () => workspace.ready,
  (ready) => {
    if (ready) queueClamp()
  },
)

// 外观：偏好里的 light / dark / system 直接映射到 <html data-theme>
applyTheme(workspace.preferences?.theme)
watch(
  () => workspace.preferences?.theme,
  (mode) => { applyTheme(mode) },
)

function applyDeepLink(): void {
  const hash = window.location.hash.replace('#', '')
  if (hash === 'settings' || hash === 'settings-models' || hash === 'settings-add') {
    ui.openSettings('models')
  } else if (hash === 'settings-tools') {
    ui.openSettings('tools')
  } else if (hash === 'workspace') {
    ui.openWorkspaceModal()
  } else if (hash === 'welcome') {
    chat.sessionId = null
    chat.resetConversation()
  }
}

async function initialize(): Promise<void> {
  bootError.value = ''
  try {
    await workspace.bootstrap()

    if (!workspace.workspaces.length) {
      chat.sessionId = null
      chat.resetConversation()
      applyDeepLink()
      return
    }

    // 只自动打开还能在工作区列表里找到的会话：配置被重置后会残留一些指向已删除
    // 工作区的会话，它们不在侧栏里，绝不能凭空出现在对话区。
    const first = workspace.sessions.find(
      (item) => !item.workspace_id || workspace.workspaces.some((ws) => ws.id === item.workspace_id),
    )
    if (first) {
      const target = first.workspace_id || workspace.workspaces[0]?.id || ''
      if (target) {
        workspace.activeWorkspaceId = target
        ui.expanded[target] = true
      }
      await chat.openSession(first.id)
    } else {
      chat.sessionId = null
      chat.resetConversation()
    }

    applyDeepLink()
  } catch (error) {
    bootError.value = `初始化失败：${errorMessage(error)}`
    ui.showToast(bootError.value, true)
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape') return
  if (processes.panelOpen) {
    processes.closePanel()
    return
  }
  if (ui.settingsOpen || ui.workspaceModalOpen || ui.sidebarOpen) {
    ui.closeOverlays()
  }
}

watch(composerDock, (dock) => {
  dockObserver?.disconnect()
  if (!dock || typeof ResizeObserver === 'undefined') return
  dockObserver = new ResizeObserver(() => {
    mainEl.value?.style.setProperty('--composer-dock-height', `${dock.offsetHeight}px`)
  })
  dockObserver.observe(dock)
}, { flush: 'post' })

onMounted(() => {
  document.addEventListener('keydown', onKeydown)
  // 跟随系统时，系统切换深浅色要立刻生效
  stopSystemThemeWatch = watchSystemTheme(() => applyTheme(workspace.preferences?.theme))
  window.addEventListener('resize', queueClamp)
  queueClamp()
  processes.init()
  subagents.init()
  void initialize()
})

onBeforeUnmount(() => {
  document.removeEventListener('keydown', onKeydown)
  window.removeEventListener('resize', queueClamp)
  if (layoutFrame) {
    window.cancelAnimationFrame(layoutFrame)
    layoutFrame = 0
  }
  dockObserver?.disconnect()
  dockObserver = null
  stopSystemThemeWatch?.()
  processes.disconnectEvents()
  subagents.disconnectEvents()
})
</script>

<template>
  <div class="desktop-shell" :class="{ 'native-shell': isDesktop }">
    <AppTitlebar
      :sidebar-open="sidebarFloats ? ui.sidebarOpen : !ui.sidebarCollapsed"
      @toggle-sidebar="toggleSidebar"
    />
    <div
      class="app"
      :class="{
        'sidebar-open': isDesktop && sidebarFloats && ui.sidebarOpen,
        'sidebar-collapsed': isDesktop && !sidebarFloats && ui.sidebarCollapsed,
        'inspector-open': inspector.open && !ui.automationMode,
        'inspector-overlay': inspectorOverlay,
        'role-mode': ui.roleMode,
        'automation-mode': ui.automationMode,
      }"
      :style="{
        '--navigation-width': `${NAVIGATION_WIDTH}px`,
        '--sidebar-width': `${ui.sidebarWidth}px`,
        '--inspector-width': `${inspector.width}px`,
      }"
    >
      <AppNavigation />
      <AppSidebar :inert="isDesktop && (sidebarFloats ? !ui.sidebarOpen : ui.sidebarCollapsed)" />
      <PanelToggle
        v-if="!ui.roleMode && !ui.automationMode"
        class="inspector-toggle"
        side="right"
        :open="inspector.open"
        :aria-controls="inspector.open ? 'inspector' : undefined"
        @toggle="inspector.toggle()"
      />
      <main ref="mainEl" class="main">
        <AutomationOutput v-if="ui.automationMode" />
        <template v-else>
          <ChatTopbar />
          <ProcessPanel v-if="processes.panelOpen && !ui.roleMode" />
          <SubagentPanel v-if="subagents.panelOpen && !ui.roleMode" />
          <ChatTranscript />
          <div ref="composerDock" class="composer-dock">
            <TodoPanel v-if="chat.todos.length && !ui.roleMode" :items="chat.todos" />
            <ChatComposer />
          </div>
        </template>
      </main>
      <Transition name="pane">
        <InspectorSidebar v-if="inspector.open && !ui.roleMode && !ui.automationMode" />
      </Transition>
      <div
        v-if="isDesktop && sidebarFloats && ui.sidebarOpen"
        class="sidebar-backdrop"
        aria-hidden="true"
        @click="ui.sidebarOpen = false"
      ></div>
    </div>
  </div>

  <div v-if="bootError" class="boot-error">
    <span>{{ bootError }}</span>
    <button type="button" class="btn-mini" @click="initialize">重试</button>
  </div>

  <OnboardingModal v-if="workspace.ready && workspace.firstRun" />
  <SettingsModal v-else-if="ui.settingsOpen" />
  <WorkspaceModal v-if="ui.workspaceModalOpen" />
  <SubagentApprovalBar v-if="!ui.roleMode && !ui.automationMode" />
  <GlobalTooltip />
  <ToastHost />
</template>
