<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import type { PermissionBehavior, PermissionRuleInfo, PermissionRulesetInfo } from '../api/types'
import { errorMessage } from '../api/client'
import { getPermissionRules, savePermissionRules } from '../api/permissions'
import { useUiStore } from '../stores/ui'
import { useWorkspaceStore } from '../stores/workspace'

const store = useWorkspaceStore()
const ui = useUiStore()

const BEHAVIORS: Array<{ value: PermissionBehavior; title: string; description: string }> = [
  { value: 'deny', title: '拒绝', description: '直接阻止匹配的调用。' },
  { value: 'ask', title: '询问', description: '匹配时请求你的批准。' },
  { value: 'allow', title: '允许', description: '放行匹配的调用，仍受计划模式限制。' },
]

const ANY_TOOL = '*'
const draft = reactive<Record<PermissionBehavior, PermissionRuleInfo[]>>({
  allow: [],
  ask: [],
  deny: [],
})
const projectRules = ref<PermissionRulesetInfo | null>(null)
const loading = ref(false)
const saving = ref(false)

const toolOptions = computed(() => {
  const names = new Set<string>()
  for (const tool of store.tools) {
    for (const name of tool.tool_names) {
      if (name) names.add(name)
    }
  }
  return [...names].sort((a, b) => a.localeCompare(b))
})

function toolLabel(name: string): string {
  return name === ANY_TOOL ? '全部工具' : name
}

function addRule(behavior: PermissionBehavior): void {
  draft[behavior].push({ tool: ANY_TOOL, content: '' })
}

function removeRule(behavior: PermissionBehavior, index: number): void {
  draft[behavior].splice(index, 1)
}

const visibleProjectRules = computed(() => {
  const rules = projectRules.value?.rules
  if (!rules) return []
  return (['deny', 'ask'] as PermissionBehavior[]).flatMap((behavior) =>
    (rules[behavior] || []).map((rule) => ({ behavior, rule })),
  )
})

function applyRules(data: { rules: PermissionRulesetInfo; project_rules: PermissionRulesetInfo }): void {
  for (const behavior of ['allow', 'ask', 'deny'] as PermissionBehavior[]) {
    draft[behavior] = (data.rules?.rules?.[behavior] || []).map((rule) => ({ ...rule }))
  }
  projectRules.value = data.project_rules
}

async function load(): Promise<void> {
  loading.value = true
  try {
    if (!store.tools.length) await store.fetchTools()
    applyRules(await getPermissionRules(store.activeWorkspaceId || ''))
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    loading.value = false
  }
}

async function save(): Promise<void> {
  saving.value = true
  try {
    const payload = {
      allow: draft.allow.map((rule) => ({ tool: rule.tool, content: (rule.content || '').trim() })),
      ask: draft.ask.map((rule) => ({ tool: rule.tool, content: (rule.content || '').trim() })),
      deny: draft.deny.map((rule) => ({ tool: rule.tool, content: (rule.content || '').trim() })),
    }
    await savePermissionRules(payload)
    await load()
    ui.showToast('权限规则已保存')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    saving.value = false
  }
}

onMounted(load)
</script>

<template>
  <section id="tab-permissions" class="permissions-panel" aria-label="权限">
    <div class="permissions-body">
      <header class="permissions-intro">
        <h3>工具调用规则</h3>
        <p class="muted">拒绝和询问规则优先判定。匹配条件可填写命令、路径或域名，留空匹配该工具的全部调用。</p>
      </header>

      <section v-for="item in BEHAVIORS" :key="item.value" class="permission-card">
        <header class="permission-header">
          <div>
            <h4 :class="{ 'permission-deny': item.value === 'deny' }">{{ item.title }}</h4>
            <p>{{ item.description }}</p>
          </div>
          <button
            type="button"
            class="btn-mini permission-add"
            :aria-label="`添加${item.title}规则`"
            :disabled="loading || saving"
            @click="addRule(item.value)"
          >
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M8 3v10M3 8h10" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
            </svg>
            添加规则
          </button>
        </header>
        <p v-if="!draft[item.value].length" class="permission-empty">
          {{ loading ? '正在读取…' : '暂无规则' }}
        </p>
        <div v-for="(rule, index) in draft[item.value]" :key="index" class="permission-row">
          <label class="permission-field">
            <span>工具</span>
            <select v-model="rule.tool" class="general-select" :disabled="loading || saving">
              <option :value="ANY_TOOL">{{ toolLabel(ANY_TOOL) }}</option>
              <option v-if="rule.tool !== ANY_TOOL && !toolOptions.includes(rule.tool)" :value="rule.tool">{{ rule.tool }}</option>
              <option v-for="name in toolOptions" :key="name" :value="name">{{ name }}</option>
            </select>
          </label>
          <label class="permission-field permission-match">
            <span>匹配条件</span>
            <input
              v-model="rule.content"
              class="general-select"
              type="text"
              maxlength="500"
              placeholder="全部调用"
              autocomplete="off"
              :disabled="loading || saving"
            />
          </label>
          <button
            type="button"
            class="icon-btn permission-remove"
            :aria-label="`删除${item.title}规则 ${index + 1}`"
            :disabled="loading || saving"
            title="删除规则"
            @click="removeRule(item.value, index)"
          >
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M3.2 3.2l9.6 9.6m0-9.6-9.6 9.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
            </svg>
          </button>
        </div>
      </section>

      <section class="permission-card">
        <header class="permission-header">
          <div>
            <h4>项目规则</h4>
            <p>来自工作区 <code>.alembic/permissions.json</code></p>
          </div>
          <span class="permission-badge">只读</span>
        </header>
        <p v-if="!visibleProjectRules.length" class="permission-empty">
          {{ loading ? '正在读取…' : '当前工作区没有项目规则' }}
        </p>
        <div v-for="(entry, index) in visibleProjectRules" :key="index" class="permission-project-row">
          <span class="permission-badge" :class="{ 'permission-deny': entry.behavior === 'deny' }">
            {{ entry.behavior === 'deny' ? '拒绝' : '询问' }}
          </span>
          <code>{{ toolLabel(entry.rule.tool) }}</code>
          <code class="permission-project-match">{{ entry.rule.content || '全部调用' }}</code>
        </div>
      </section>
    </div>

    <footer class="permissions-footer">
      <button type="button" class="btn-primary" :disabled="loading || saving" @click="save">
        {{ saving ? '保存中…' : '保存规则' }}
      </button>
    </footer>
  </section>
</template>

<style scoped>
.permissions-panel {
  display: grid;
  grid-template-rows: minmax(0, 1fr) auto;
  min-width: 0;
  min-height: 0;
}
.permissions-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 20px 24px 16px;
  overflow-y: auto;
  scrollbar-gutter: stable;
}
.permissions-intro h3 {
  margin: 0 0 4px;
  font: 400 18px var(--serif);
}
.permission-card {
  flex: none;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--card);
}
.permission-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 12px 14px;
}
.permission-header h4 {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
}
.permission-header p,
.permission-empty {
  color: var(--muted);
  font-size: 11px;
  overflow-wrap: anywhere;
}
.permission-header p { margin: 3px 0 0; }
.permission-add {
  display: inline-flex;
  align-items: center;
  flex: none;
  gap: 4px;
}
.permission-add svg,
.permission-remove svg { width: 13px; height: 13px; }
.permission-row,
.permission-project-row,
.permission-empty {
  border-top: 1px solid var(--border-soft);
  padding: 10px 14px;
}
.permission-empty { margin: 0; }
.permission-row {
  display: grid;
  grid-template-columns: minmax(0, 170px) minmax(0, 1fr) auto;
  align-items: end;
  gap: 8px;
}
.permission-field {
  display: grid;
  gap: 4px;
  min-width: 0;
  color: var(--muted);
  font-size: 11px;
}
.permission-field .general-select { width: 100%; min-width: 0; }
.permission-match input { font-family: var(--mono); }
.permission-remove:hover { color: var(--danger); }
.permission-project-row {
  display: flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 4px 8px;
  font-size: 11.5px;
  overflow-wrap: anywhere;
}
.permission-project-row code,
.permission-header code { font-family: var(--mono); }
.permission-project-match { color: var(--muted); }
.permission-badge {
  flex: none;
  border: 1px solid var(--border);
  border-radius: 999px;
  padding: 0 8px;
  color: var(--muted);
  font-size: 11px;
}
.permission-deny { color: var(--danger); }
.permissions-footer {
  display: flex;
  justify-content: flex-end;
  padding: 10px 24px 14px;
  border-top: 1px solid var(--border);
  background: var(--paper);
}
@media (max-width: 760px) {
  .permissions-body,
  .permissions-footer { padding-inline: 12px; }
  .permission-row { grid-template-columns: minmax(0, 1fr) auto; }
  .permission-field { grid-column: 1; }
  .permission-remove { grid-column: 2; grid-row: 2; }
}
</style>
