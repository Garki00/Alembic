<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { loadAutomationResult, SCHEDULE_OPTIONS, TASK_STATUS, type AutomationResult } from '../api/automations'
import { errorMessage } from '../api/client'
import { useAutomationsStore } from '../stores/automations'
import AutomationEditor from './AutomationEditor.vue'
import MarkdownContent from './MarkdownContent.vue'

const automations = useAutomationsStore()
const selectedRun = ref('')
const result = ref<AutomationResult | null>(null)
const resultError = ref('')
const task = computed(() => automations.detail)
const run = computed(() => task.value?.runs.find((item) => item.id === selectedRun.value) || task.value?.runs[0])
const runStates = { running: '执行中', completed: '已完成', failed: '执行失败' }
const dates = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })
const format = (timestamp: number) => dates.format(timestamp * 1000)
const cadence = computed(() => {
  const config = task.value
  if (!config) return ''
  if (config.schedule === 'hours') return `每 ${config.interval} 小时`
  if (config.schedule === 'minutes') return `每 ${config.interval} 分钟`
  return SCHEDULE_OPTIONS[config.schedule]
})
let poll = 0
onMounted(() => {
  void automations.refresh()
  poll = window.setInterval(() => { void automations.refresh() }, 2000)
})
onBeforeUnmount(() => {
  window.clearInterval(poll)
  automations.editor = null
})
watch(() => automations.selectedId, () => { selectedRun.value = '' })
watch([() => task.value?.id, () => run.value?.id, () => run.value?.status], async ([taskId, runId, status], _, onCleanup) => {
  result.value = null
  resultError.value = ''
  if (!taskId || !runId || status === 'running') return
  let current = true
  onCleanup(() => { current = false })
  try {
    const response = await loadAutomationResult(taskId, runId)
    if (current) result.value = response
  } catch (error) {
    if (current) resultError.value = errorMessage(error)
  }
}, { immediate: true })
</script>

<template>
  <header class="topbar">
    <div class="topbar-title">{{ task?.name || '自动化任务' }}</div>
    <span v-if="task" class="automation-meta">{{ TASK_STATUS[task.status] }} · {{ cadence }}</span>
  </header>
  <section class="automation-output" aria-label="自动化任务输出">
    <p v-if="automations.error" class="automation-output-error" role="alert">{{ automations.error }}</p>
    <p v-else-if="!task" class="muted">{{ !automations.listLoaded && automations.refreshing ? '加载中…' : '请选择或新建自动化任务' }}</p>
    <template v-if="task">
      <header class="automation-output-header">
        <span v-if="task.next_at !== null" class="automation-meta">下次执行 {{ format(task.next_at) }}</span>
        <label v-if="task.runs.length" class="field">
          <span>执行记录</span>
          <select v-model="selectedRun">
            <option value="">最新一次</option>
            <option v-for="item in task.runs" :key="item.id" :value="item.id">{{ format(item.started_at) }} · {{ runStates[item.status] }}</option>
          </select>
        </label>
      </header>
      <details class="automation-prompt"><summary>任务内容</summary><p>{{ task.prompt }}</p></details>
      <article v-if="run" class="automation-result">
        <div class="automation-meta">{{ format(run.started_at) }} · {{ runStates[run.status] }}</div>
        <p v-if="resultError || result?.error" class="automation-output-error" role="alert">{{ resultError || result?.error }}</p>
        <MarkdownContent v-if="result?.output" :source="result.output" />
        <p v-else-if="result && run.status === 'completed'" class="muted">本次执行没有文本输出</p>
      </article>
      <p v-else class="muted">{{ task.queued ? '等待执行' : '暂无执行记录' }}</p>
    </template>
  </section>
  <AutomationEditor v-if="automations.editor" :task="automations.editor.task" @close="automations.editor = null" />
</template>

<style scoped>
.automation-output {
  width: min(100%, 812px);
  min-height: 0;
  justify-self: center;
  overflow: auto;
  padding: 20px 16px;
  font-size: 13px;
}
.automation-output-header { display: flex; flex-wrap: wrap; align-items: end; gap: 12px; margin-bottom: 12px; }
.automation-output-header .field { margin-left: auto; }
.automation-meta { color: var(--muted); font-size: 12px; }
.automation-prompt, .automation-result {
  margin-bottom: 12px;
  padding: 12px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--card);
}
.automation-prompt p { margin-bottom: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
.automation-prompt summary { cursor: pointer; color: var(--muted); }
.automation-result .prose { margin-top: 10px; }
.automation-output-error { color: var(--danger); }
</style>
