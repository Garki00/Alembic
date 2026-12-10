<script setup lang="ts">
import { computed } from 'vue'
import type {
  CollapseTiming,
  LinkTarget,
  PermissionMode,
  Preferences,
  TerminalKind,
  ThemeMode,
  TranscriptViewMode,
} from '../api/types'
import { errorMessage } from '../api/client'
import {
  COLLAPSE_TIMINGS,
  COMPACTION_MODES,
  LINK_TARGETS,
  PERMISSION_MODES,
  TERMINALS,
  THEMES,
  TRANSCRIPT_MODES,
} from '../lib/preferences'
import { useUiStore } from '../stores/ui'
import { useWorkspaceStore } from '../stores/workspace'

const store = useWorkspaceStore()
const ui = useUiStore()

const preferences = computed(() => store.preferences)
const sandbox = computed(() => store.sandbox)

const MODES = TRANSCRIPT_MODES
const TIMINGS = COLLAPSE_TIMINGS
const PERMISSIONS = PERMISSION_MODES
const LINKS = LINK_TARGETS
const COMPACTIONS = COMPACTION_MODES
const compactionMode = computed(() => (
  store.preferences.compact_keep_first_turn ? 'keep_first_turn' : 'default'
))

const terminalOptions = computed(() => {
  const available = new Map(store.terminals.map((item) => [item.value, item]))
  return TERMINALS.map((item) => {
    const state = available.get(item.value)
    return {
      ...item,
      available: state?.available ?? true,
      detail: state?.detail || '',
    }
  })
})

const currentTerminalHint = computed(() => (
  terminalOptions.value.find((item) => item.value === preferences.value.terminal)?.hint
  || ''
))

const currentLinkHint = computed(() => (
  LINKS.find((item) => item.value === preferences.value.link_target)?.hint || ''
))

const subagentModelOptions = computed(() => {
  const options: Array<{ value: string; label: string }> = []
  for (const provider of store.providers) {
    for (const model of provider.models) {
      if ((model.kind || 'chat') !== 'chat') continue
      options.push({
        value: `${provider.id}/${model.id}`,
        label: `${provider.name} · ${model.name || model.model}`,
      })
    }
  }
  return options
})

async function setSubagentModel(key: string, event: Event): Promise<void> {
  const element = event.target as HTMLSelectElement
  const value = element.value
  const next = { ...(preferences.value.subagent_models || {}) }
  if (value) next[key] = value
  else delete next[key]
  if (!(await save({ subagent_models: next }, '子代理模型已更新'))) {
    element.value = preferences.value.subagent_models?.[key] || ''
  }
}

async function save(patch: Partial<Preferences>, message: string): Promise<boolean> {
  try {
    await store.savePreferences(patch)
    ui.showToast(message)
    return true
  } catch (error) {
    ui.showToast(errorMessage(error), true)
    return false
  }
}

async function setTheme(event: Event): Promise<void> {
  const element = event.target as HTMLSelectElement
  const value = element.value as ThemeMode
  if (!(await save({ theme: value }, '外观已更新'))) {
    element.value = store.preferences.theme
  }
}

async function setMode(event: Event): Promise<void> {
  const element = event.target as HTMLSelectElement
  const value = element.value as TranscriptViewMode
  if (!(await save({ transcript_view: value }, '工作步骤展示已更新'))) {
    element.value = store.preferences.transcript_view
  }
}

async function setTiming(event: Event): Promise<void> {
  const element = event.target as HTMLSelectElement
  const value = element.value as CollapseTiming
  if (!(await save({ collapse_timing: value }, '收起时机已更新'))) {
    element.value = store.preferences.collapse_timing
  }
}

async function setPermission(event: Event): Promise<void> {
  const element = event.target as HTMLSelectElement
  const value = element.value as PermissionMode
  if (!(await save({ permission_mode: value }, '权限设置已更新'))) {
    element.value = store.preferences.permission_mode
  }
}

async function setTerminal(event: Event): Promise<void> {
  const element = event.target as HTMLSelectElement
  const value = element.value as TerminalKind
  if (!(await save({ terminal: value }, '终端偏好已更新'))) {
    element.value = store.preferences.terminal
  }
}

async function setLinkTarget(event: Event): Promise<void> {
  const element = event.target as HTMLSelectElement
  const value = element.value as LinkTarget
  if (!(await save({ link_target: value }, '链接打开方式已更新'))) {
    element.value = store.preferences.link_target
  }
}

async function setDeveloperTools(event: Event): Promise<void> {
  const element = event.target as HTMLInputElement
  const value = element.checked
  if (!(await save({ developer_tools: value }, value ? '已显示代码工作视图' : '已隐藏代码工作视图'))) {
    element.checked = store.preferences.developer_tools
  }
}

async function setCompaction(event: Event): Promise<void> {
  const element = event.target as HTMLSelectElement
  const value = element.value === 'keep_first_turn'
  if (!(await save({ compact_keep_first_turn: value }, '压缩选项已更新'))) {
    element.value = store.preferences.compact_keep_first_turn ? 'keep_first_turn' : 'default'
  }
}
</script>

<template>
  <section id="tab-general" class="settings-page" aria-label="通用">
    <header class="settings-page-header">
      <div class="settings-page-heading"><h3>通用偏好</h3></div>
      <p class="muted">修改后自动保存到本机。</p>
    </header>
    <div class="settings-page-body preferences-body">
      <section class="preferences-card">
        <h4>显示与链接</h4>
        <div class="general-list">
          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-theme">外观</div>
              <div class="general-desc">界面配色</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-theme" class="general-select" :value="preferences.theme || 'light'" @change="setTheme">
                <option v-for="theme in THEMES" :key="theme.value" :value="theme.value">
                  {{ theme.label }}
                </option>
              </select>
            </div>
          </div>

          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-transcript">工作步骤展示</div>
              <div class="general-desc">对话里显示多少执行细节</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-transcript" class="general-select" :value="preferences.transcript_view" @change="setMode">
                <option v-for="mode in MODES" :key="mode.value" :value="mode.value">
                  {{ mode.label }}
                </option>
              </select>
              <div class="general-hint">
                {{ MODES.find((mode) => mode.value === preferences.transcript_view)?.hint }}
              </div>
            </div>
          </div>

          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-collapse">工作步骤收起时机</div>
              <div class="general-desc">完成的步骤何时自动收起</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-collapse"
                class="general-select"
                :value="preferences.collapse_timing"
                :disabled="preferences.transcript_view === 'verbose'"
                @change="setTiming"
              >
                <option v-for="timing in TIMINGS" :key="timing.value" :value="timing.value">
                  {{ timing.label }}
                </option>
              </select>
              <div class="general-hint">
                {{ preferences.transcript_view === 'verbose'
                  ? '完全展开时不会自动收起'
                  : '只影响已完成的轮次' }}
              </div>
            </div>
          </div>

          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-link">网页链接打开方式</div>
              <div class="general-desc">点击回复里的链接时在哪打开</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-link" class="general-select" :value="preferences.link_target" @change="setLinkTarget">
                <option v-for="item in LINKS" :key="item.value" :value="item.value">
                  {{ item.label }}
                </option>
              </select>
              <div class="general-hint">{{ currentLinkHint }}</div>
            </div>
          </div>

          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-code-view">显示代码工作视图</div>
              <div class="general-desc">在对话里显示代码改动和命令记录</div>
            </div>
            <div class="general-control">
              <label class="switch">
                <input aria-labelledby="pref-code-view"
                  type="checkbox"
                  :checked="preferences.developer_tools"
                  @change="setDeveloperTools"
                />
                <span class="track"></span>
                <span>{{ preferences.developer_tools ? '已开启' : '已关闭' }}</span>
              </label>
            </div>
          </div>
        </div>
      </section>

      <section class="preferences-card">
        <h4>权限与执行</h4>
        <div class="general-list">
          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-permission">权限</div>
              <div class="general-desc">选择会话的默认权限模式</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-permission" class="general-select" :value="preferences.permission_mode" @change="setPermission">
                <option v-for="mode in PERMISSIONS" :key="mode.value" :value="mode.value">
                  {{ mode.label }}
                </option>
              </select>
              <div class="general-hint">
                {{ PERMISSIONS.find((mode) => mode.value === preferences.permission_mode)?.hint }}
              </div>
            </div>
          </div>

          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-terminal">终端偏好</div>
              <div class="general-desc">命令默认使用的终端</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-terminal" class="general-select" :value="preferences.terminal" @change="setTerminal">
                <option
                  v-for="item in terminalOptions"
                  :key="item.value"
                  :value="item.value"
                  :disabled="!item.available"
                >
                  {{ item.label }}{{ item.available ? '' : '（未检测到）' }}
                </option>
              </select>
              <div class="general-hint">{{ currentTerminalHint }}</div>
            </div>
          </div>
        </div>
      </section>

      <section class="preferences-card">
        <h4>上下文</h4>
        <div class="general-list">
          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-compaction">压缩选项</div>
              <div class="general-desc">上下文压缩时的策略</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-compaction" class="general-select" :value="compactionMode" @change="setCompaction">
                <option v-for="mode in COMPACTIONS" :key="mode.value" :value="mode.value">
                  {{ mode.label }}
                </option>
              </select>
              <div class="general-hint">
                {{ COMPACTIONS.find((mode) => mode.value === compactionMode)?.hint }}
              </div>
            </div>
          </div>
        </div>
      </section>

      <section class="preferences-card">
        <h4>子代理</h4>
        <div class="general-list">
          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-general-agent">通用子代理模型</div>
              <div class="general-desc">通用子代理使用的模型</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-general-agent"
                class="general-select"
                :value="preferences.subagent_models?.['general-purpose'] || ''"
                @change="setSubagentModel('general-purpose', $event)"
              >
                <option value="">继承当前模型</option>
                <option v-for="item in subagentModelOptions" :key="item.value" :value="item.value">
                  {{ item.label }}
                </option>
              </select>
            </div>
          </div>

          <div class="general-row">
            <div class="general-text">
              <div class="general-title" id="pref-explore-agent">检索子代理模型</div>
              <div class="general-desc">只读检索子代理使用的模型</div>
            </div>
            <div class="general-control">
              <select aria-labelledby="pref-explore-agent"
                class="general-select"
                :value="preferences.subagent_models?.['Explore'] || ''"
                @change="setSubagentModel('Explore', $event)"
              >
                <option value="">继承当前模型</option>
                <option v-for="item in subagentModelOptions" :key="item.value" :value="item.value">
                  {{ item.label }}
                </option>
              </select>
            </div>
          </div>
        </div>
      </section>

      <section class="preferences-card">
        <h4>命令沙盒</h4>
        <div class="general-list">
          <div class="general-row">
            <div class="general-text">
              <div class="general-title">运行状态</div>
              <div class="general-desc">命令在受限令牌下执行，只允许写入工作区和任务临时目录</div>
            </div>
            <div class="general-control">
              <span class="sandbox-status" :class="{ unavailable: sandbox && !sandbox.ready }">
                {{ sandbox ? (sandbox.ready ? '已就绪' : '不可用') : '状态未知' }}
              </span>
              <div v-if="sandbox?.detail" class="general-hint">{{ sandbox.detail }}</div>
              <div v-if="sandbox?.reasons?.length" class="general-hint">
                {{ sandbox.reasons.join('、') }}
              </div>
            </div>
          </div>
        </div>
      </section>
    </div>
  </section>
</template>

<style scoped>
.preferences-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.preferences-card {
  flex: none;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--card);
}
.preferences-card h4 {
  margin: 0;
  padding: 10px 14px;
  border-bottom: 1px solid var(--border);
  border-radius: 6px 6px 0 0;
  background: var(--paper-deep);
  font-size: 13px;
  font-weight: 600;
}
.preferences-card .general-list { border: 0; }
.preferences-card .general-row {
  grid-template-columns: minmax(0, 1fr) minmax(0, 220px);
  gap: 12px;
  align-items: center;
  padding: 12px 0;
}
.preferences-card .general-select { width: 100%; min-width: 0; }
.preferences-card .general-hint { max-width: none; overflow-wrap: anywhere; }
.sandbox-status {
  padding: 0 8px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: var(--paper-deep);
  color: var(--ink);
  font-size: 11px;
}
.sandbox-status.unavailable {
  border-color: var(--danger-border);
  background: var(--danger-bg);
  color: var(--danger);
}
@media (max-width: 760px) {
  .preferences-card .general-row { grid-template-columns: minmax(0, 1fr); gap: 6px; }
}
</style>
