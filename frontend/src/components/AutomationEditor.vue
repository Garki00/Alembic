<script setup lang="ts">
import { computed, nextTick, onMounted, reactive, ref } from 'vue'
import { saveAutomation, SCHEDULE_OPTIONS, type AutomationConfig, type AutomationTask } from '../api/automations'
import { errorMessage } from '../api/client'
import { THINKING_OPTIONS } from '../lib/thinking'
import { useAutomationsStore } from '../stores/automations'
import { useUiStore } from '../stores/ui'
import { useWorkspaceStore } from '../stores/workspace'
import SchedulePicker from './SchedulePicker.vue'

const props = defineProps<{ task?: AutomationTask }>()
const emit = defineEmits<{ close: [] }>()
const automations = useAutomationsStore()
const workspace = useWorkspaceStore()
const ui = useUiStore()
const dialog = ref<HTMLDialogElement | null>(null)
const busy = ref(false)
const error = ref('')
const localZone = Intl.DateTimeFormat().resolvedOptions().timeZone

const calendarZone = props.task?.timezone || localZone
const weekdays = ['一', '二', '三', '四', '五', '六', '日']

function dateTimeParts(date: Date, timezone: string) {
  const formatter = new Intl.DateTimeFormat('en-GB', {
    timeZone: timezone, year: 'numeric', month: '2-digit', day: '2-digit',
    hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
  })
  const parts = Object.fromEntries(formatter.formatToParts(date).map(({ type, value }) => [type, value]))
  return { date: `${parts.year}-${parts.month}-${parts.day}`, time: `${parts.hour}:${parts.minute}` }
}

const anchor = props.task ? new Date(props.task.start_at) : new Date(Date.now() + 5 * 60_000)
const localAnchor = dateTimeParts(anchor, localZone)
const calendarAnchor = dateTimeParts(anchor, calendarZone)
const onceDate = ref(localAnchor.date)
const onceTime = ref(localAnchor.time)
const recurringTime = ref(props.task?.time_of_day || calendarAnchor.time)
const monthDay = ref(props.task?.month_day ?? Number(calendarAnchor.date.slice(-2)))
const anchorWeekday = new Date(`${calendarAnchor.date}T00:00:00Z`).getUTCDay() || 7
const selectedDays = ref(props.task?.weekdays ? [...props.task.weekdays] : [anchorWeekday])

type ScheduleDetails = Pick<AutomationConfig, 'start_at' | 'timezone' | 'interval' | 'time_of_day' | 'month_day' | 'weekdays'>

const draft = reactive<Omit<AutomationConfig, Exclude<keyof ScheduleDetails, 'interval'>>>({
  name: props.task?.name || '',
  prompt: props.task?.prompt || '',
  new_conversation: props.task?.new_conversation ?? false,
  workspace_id: props.task?.workspace_id || '',
  provider_id: props.task?.provider_id || workspace.activeProviderId,
  model_id: props.task?.model_id || workspace.activeModelId,
  thinking: props.task?.thinking || workspace.activeModel?.thinking || 'none',
  schedule: props.task?.schedule || 'once',
  interval: props.task?.interval || 1,
})

const providers = computed(() => workspace.providers.map((provider) => ({
  ...provider, models: provider.models.filter((model) => model.kind === 'chat'),
})).filter((provider) => provider.models.length > 0))
const modelKey = (provider: string, model: string) => JSON.stringify([provider, model])
const choices = computed(() => providers.value.flatMap((provider) => provider.models.map((model) => ({
  provider: provider.id, model, key: modelKey(provider.id, model.id),
}))))
const selectedModel = computed(() => choices.value.find((item) => item.provider === draft.provider_id && item.model.id === draft.model_id))
const modelSelection = computed({
  get: () => selectedModel.value?.key || '',
  set: (key: string) => {
    const choice = choices.value.find((item) => item.key === key)
    draft.provider_id = choice?.provider || ''
    draft.model_id = choice?.model.id || ''
    draft.thinking = choice?.model.thinking || 'none'
  },
})
const supportedThinking = computed(() => THINKING_OPTIONS.filter(({ value }) => (
  value === 'none' || selectedModel.value?.model.thinking_levels.includes(value)
)))
const intervalSchedule = computed(() => draft.schedule === 'hours' || draft.schedule === 'minutes')
const missingWeekdays = computed(() => draft.schedule === 'weekly' && selectedDays.value.length === 0)

function scheduleValues() {
  return {
    schedule: draft.schedule,
    once: draft.schedule === 'once' ? `${onceDate.value}T${onceTime.value}` : '',
    interval: intervalSchedule.value ? draft.interval : 1,
    time_of_day: draft.schedule !== 'once' && !intervalSchedule.value ? recurringTime.value : null,
    month_day: draft.schedule === 'monthly' ? monthDay.value : null,
    weekdays: draft.schedule === 'weekly' ? [...selectedDays.value].sort((a, b) => a - b) : null,
  }
}

const initialSchedule = JSON.stringify(scheduleValues())

function schedulePayload(): ScheduleDetails {
  const values = scheduleValues()
  if (props.task && JSON.stringify(values) === initialSchedule) {
    const { start_at, timezone, interval, time_of_day, month_day, weekdays } = props.task
    return { start_at, timezone, interval, time_of_day, month_day, weekdays }
  }
  const intervalMs = intervalSchedule.value ? values.interval * (draft.schedule === 'hours' ? 3_600_000 : 60_000) : 0
  const start = values.once ? new Date(values.once) : new Date(Date.now() + intervalMs)
  return {
    start_at: start.toISOString(),
    timezone: values.once ? localZone : calendarZone,
    interval: values.interval,
    time_of_day: values.time_of_day,
    month_day: values.month_day,
    weekdays: values.weekdays,
  }
}

if (!props.task && !selectedModel.value && choices.value[0]) modelSelection.value = choices.value[0].key

onMounted(() => dialog.value?.showModal())

function close(): void {
  if (!busy.value) emit('close')
}

async function save(): Promise<void> {
  if (busy.value) return
  if (!draft.name.trim() || !draft.prompt.trim() || !selectedModel.value) {
    error.value = '请填写名称、任务内容并选择模型'
    return
  }
  if (missingWeekdays.value) return
  busy.value = true
  error.value = ''
  try {
    const task = await saveAutomation({ ...draft, ...schedulePayload() }, props.task?.id || '')
    await automations.select(task.id)
    void automations.refresh()
    ui.sidebarOpen = false
    emit('close')
  } catch (reason) {
    error.value = errorMessage(reason)
    await nextTick()
    dialog.value?.querySelector('.automation-error')?.scrollIntoView({ block: 'nearest' })
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <Teleport to="body">
    <dialog ref="dialog" class="automation-editor" aria-labelledby="automation-editor-title" @cancel.prevent="close" @keydown.esc.stop>
      <form class="modal-card" @submit.prevent="save">
        <header class="modal-head">
          <h2 id="automation-editor-title">{{ task ? '编辑自动化任务' : '新建自动化任务' }}</h2>
          <button type="button" class="icon-btn" title="关闭" aria-label="关闭" :disabled="busy" @click="close">
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="m4 4 8 8m0-8-8 8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
            </svg>
          </button>
        </header>
        <div class="automation-fields">
          <label class="field">
            <span>任务名称</span>
            <input v-model="draft.name" maxlength="160" required autofocus />
          </label>
          <label class="field">
            <span>任务内容</span>
            <textarea v-model="draft.prompt" maxlength="100000" required />
          </label>
          <div class="form-grid">
            <label class="field">
              <span>工作区</span>
              <select class="automation-choice" v-model="draft.workspace_id">
                <option value="">默认工作区</option>
                <option v-if="draft.workspace_id && !workspace.workspaces.some((item) => item.id === draft.workspace_id)" :value="draft.workspace_id" disabled>已移除的工作区</option>
                <option v-for="item in workspace.workspaces" :key="item.id" :value="item.id">{{ item.name }}</option>
              </select>
            </label>
            <label class="automation-switch">
              <span>每次创建新对话</span>
              <span class="switch"><input v-model="draft.new_conversation" type="checkbox" /><span class="track" /></span>
            </label>
            <label class="field">
              <span>重复时间</span>
              <select class="automation-choice" v-model="draft.schedule">
                <option v-for="(label, value) in SCHEDULE_OPTIONS" :key="value" :value="value">{{ label }}</option>
              </select>
            </label>
            <div class="schedule-fields span-2">
              <template v-if="draft.schedule === 'once'">
                <SchedulePicker v-model="onceDate" kind="date" label="执行日期" />
                <SchedulePicker v-model="onceTime" kind="time" :label="`执行时间（${localZone}）`" />
              </template>
              <label v-else-if="intervalSchedule" class="field">
                <span>{{ draft.schedule === 'hours' ? '重复间隔（小时）' : '重复间隔（分钟）' }}</span>
                <input v-model.number="draft.interval" type="number" min="1" max="10080" required />
              </label>
              <template v-else>
                <label v-if="draft.schedule === 'monthly'" class="field">
                  <span>每月日期</span>
                  <select class="automation-choice" v-model.number="monthDay">
                    <option v-for="day in 31" :key="day" :value="day">{{ day }} 日</option>
                  </select>
                </label>
                <fieldset v-if="draft.schedule === 'weekly'" class="schedule-weekdays">
                  <legend>执行星期</legend>
                  <label v-for="(day, index) in weekdays" :key="day">
                    <input v-model="selectedDays" type="checkbox" :value="index + 1" />
                    <span>周{{ day }}</span>
                  </label>
                  <p v-if="missingWeekdays" class="automation-error weekday-error" role="alert">请至少选择一天执行任务</p>
                </fieldset>
                <SchedulePicker v-model="recurringTime" kind="time" :label="`执行时间（${calendarZone}）`" />
              </template>
            </div>
            <label class="field">
              <span>模型</span>
              <select class="automation-choice" v-model="modelSelection" required>
                <option value="" disabled>{{ choices.length ? '请选择模型' : '请先在设置中添加模型' }}</option>
                <optgroup v-for="provider in providers" :key="provider.id" :label="provider.name">
                  <option v-for="model in provider.models" :key="model.id" :value="modelKey(provider.id, model.id)">{{ model.name || model.model }}</option>
                </optgroup>
              </select>
            </label>
            <label class="field">
              <span>推理强度</span>
              <select class="automation-choice" v-model="draft.thinking" :disabled="!selectedModel">
                <option v-for="option in supportedThinking" :key="option.value" :value="option.value">{{ option.label }}</option>
              </select>
            </label>
          </div>
          <p v-if="error" class="automation-error" role="alert">{{ error }}</p>
        </div>
        <footer class="automation-editor-actions">
          <button type="button" class="btn-mini" :disabled="busy" @click="close">取消</button>
          <button type="submit" class="btn-primary" :disabled="busy || missingWeekdays">{{ busy ? '保存中…' : '保存任务' }}</button>
        </footer>
      </form>
    </dialog>
  </Teleport>
</template>

<style scoped>
.automation-editor {
  width: min(620px, calc(100vw - 24px));
  height: min(660px, calc(100dvh - 24px));
  max-height: none;
  overflow: hidden;
  padding: 0;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--ink);
  box-shadow: var(--shadow);
}
.automation-editor .modal-card {
  display: grid;
  grid-template-rows: auto minmax(0, 1fr) auto;
  width: 100%;
  height: 100%;
  max-height: none;
  border-radius: inherit;
}
.automation-fields :is(input:not([type="checkbox"]), textarea) { border-radius: 8px; }
.automation-editor .icon-btn svg { width: 16px; height: 16px; }
.automation-fields {
  display: grid;
  align-content: start;
  gap: 12px;
  overflow-y: auto;
  scrollbar-gutter: stable;
  padding: 16px 24px;
}
.automation-editor textarea {
  height: 108px;
  resize: none;
  overflow-y: auto;
  scrollbar-gutter: stable;
}
.schedule-fields {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px 14px;
}
.schedule-weekdays {
  grid-column: 1 / -1;
  display: flex;
  flex-wrap: wrap;
  gap: 4px 12px;
  min-width: 0;
  padding: 0;
  margin: 0;
  border: 0;
}
.schedule-weekdays legend { margin-bottom: 4px; color: var(--muted); font-size: 11px; }
.schedule-weekdays label { display: inline-flex; align-items: center; gap: 4px; font-size: 12px; }
.schedule-weekdays input { margin: 0; accent-color: var(--emerald); }
.weekday-error { flex-basis: 100%; }
@media (max-width: 540px) {
  .schedule-fields { grid-template-columns: minmax(0, 1fr); }
}
.automation-switch {
  display: flex;
  align-items: end;
  justify-content: space-between;
  gap: 8px;
  padding-bottom: 6px;
  color: var(--muted);
  font-size: 12px;
}
.automation-error { margin: 0; font-size: 12px; color: var(--danger); }
.automation-editor-actions {
  display: flex;
  justify-content: end;
  gap: 8px;
  padding: 12px 24px;
  border-top: 1px solid var(--border);
}
</style>
