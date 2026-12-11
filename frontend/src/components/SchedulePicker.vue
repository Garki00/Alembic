<script setup lang="ts">
import { computed, nextTick, ref, useId } from 'vue'

const props = defineProps<{ kind: 'date' | 'time'; label: string }>()
const value = defineModel<string>({ required: true })
const id = useId()
const supportsPopover = typeof HTMLElement.prototype.showPopover === 'function'
const panel = ref<HTMLElement | null>(null)
const trigger = ref<HTMLButtonElement | null>(null)
const open = ref(false)
const now = new Date()
const month = ref(new Date(now.getFullYear(), now.getMonth(), 1))
const focusedDay = ref('')
const hour = ref<number | ''>(0)
const minute = ref<number | ''>(0)
const week = ['一', '二', '三', '四', '五', '六', '日']
const twoDigits = (number: number) => String(number).padStart(2, '0')

function dateKey(date: Date): string {
  return `${date.getFullYear()}-${twoDigits(date.getMonth() + 1)}-${twoDigits(date.getDate())}`
}

const monthLabel = computed(() => `${month.value.getFullYear()} 年 ${month.value.getMonth() + 1} 月`)
const days = computed(() => {
  const first = month.value
  const offset = (first.getDay() + 6) % 7
  return Array.from({ length: 42 }, (_, index) => {
    const date = new Date(first.getFullYear(), first.getMonth(), index - offset + 1)
    return { date, key: dateKey(date), inMonth: date.getMonth() === first.getMonth() }
  })
})
const validTime = computed(() => typeof hour.value === 'number' && Number.isInteger(hour.value)
  && hour.value >= 0 && hour.value < 24 && typeof minute.value === 'number'
  && Number.isInteger(minute.value) && minute.value >= 0 && minute.value < 60)

function setMonth(date: Date): void {
  month.value = new Date(date.getFullYear(), date.getMonth(), 1)
  focusedDay.value = dateKey(date)
}

function prepare(event: ToggleEvent): void {
  if (event.newState !== 'open') return
  if (props.kind === 'date') {
    setMonth(new Date(`${value.value}T00:00:00`))
  } else {
    const [h, m] = value.value.split(':').map(Number)
    hour.value = h
    minute.value = m
  }
}

function onToggle(event: ToggleEvent): void {
  open.value = event.newState === 'open'
  if (open.value) {
    void nextTick(() => panel.value?.querySelector<HTMLElement>('[data-initial-focus], [tabindex="0"]')?.focus())
  }
}

function stepMonth(amount: number): void {
  setMonth(new Date(month.value.getFullYear(), month.value.getMonth() + amount, 1))
}

function moveDay(event: KeyboardEvent, from: Date): void {
  const shifts: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }
  const offset = shifts[event.key]
  if (!offset) return
  event.preventDefault()
  setMonth(new Date(from.getFullYear(), from.getMonth(), from.getDate() + offset))
  void nextTick(() => panel.value?.querySelector<HTMLElement>('[tabindex="0"]')?.focus())
}

function choose(next: string): void {
  value.value = next
  panel.value?.hidePopover()
  trigger.value?.focus()
}

function applyTime(): void {
  if (validTime.value) choose(`${twoDigits(Number(hour.value))}:${twoDigits(Number(minute.value))}`)
}
</script>

<template>
  <div class="field schedule-picker">
    <span :id="`${id}-label`">{{ label }}</span>
    <input v-if="!supportsPopover" v-model="value" :type="kind" :aria-labelledby="`${id}-label`" required />
    <button
      v-else ref="trigger" type="button" class="schedule-trigger"
      :popovertarget="id" :aria-labelledby="`${id}-label ${id}-value`"
      aria-haspopup="dialog" :aria-expanded="open" :aria-controls="id"
    >
      <span :id="`${id}-value`">{{ value }}</span>
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" aria-hidden="true">
        <template v-if="kind === 'date'">
          <rect x="2.5" y="3.5" width="11" height="10" rx="2" />
          <path d="M5 2.3v2.4m6-2.4v2.4M2.5 7h11" />
        </template>
        <template v-else>
          <circle cx="8" cy="8" r="5.5" />
          <path d="M8 5v3l2 1.2" stroke-linejoin="round" />
        </template>
      </svg>
    </button>

    <div
      v-if="supportsPopover" :id="id" ref="panel" popover="auto" class="schedule-popover"
      :class="{ 'time-popover': kind === 'time' }"
      role="dialog" :aria-labelledby="`${id}-label`"
      @beforetoggle="prepare" @toggle="onToggle"
    >
      <template v-if="kind === 'date'">
        <div class="calendar-header">
          <button type="button" class="icon-btn" aria-label="上个月" @click="stepMonth(-1)">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m9.5 4-4 4 4 4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" /></svg>
          </button>
          <strong aria-live="polite">{{ monthLabel }}</strong>
          <button type="button" class="icon-btn" aria-label="下个月" @click="stepMonth(1)">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m6.5 4 4 4-4 4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" /></svg>
          </button>
        </div>
        <div class="calendar-days">
          <span v-for="label in week" :key="label" class="calendar-weekday">{{ label }}</span>
          <button
            v-for="day in days" :key="day.key" type="button"
            :class="{ 'outside-month': !day.inMonth }" :aria-pressed="day.key === value"
            :aria-label="day.key" :aria-current="day.key === dateKey(now) ? 'date' : undefined"
            :tabindex="day.key === focusedDay ? 0 : -1"
            @keydown="moveDay($event, day.date)" @click="choose(day.key)"
          >{{ day.date.getDate() }}</button>
        </div>
      </template>
      <div v-else class="time-fields" @keydown.enter.prevent.stop="applyTime">
        <label class="field"><span>小时</span><input v-model.number="hour" data-initial-focus type="number" :disabled="!open" min="0" max="23" inputmode="numeric" /></label>
        <label class="field"><span>分钟</span><input v-model.number="minute" type="number" :disabled="!open" min="0" max="59" inputmode="numeric" /></label>
        <button type="button" class="btn-mini time-apply" :disabled="!validTime" @click="applyTime">确定</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.schedule-trigger {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
  padding: 7px 10px;
  color: var(--ink);
  background: var(--card);
  border: 1px solid var(--border);
  border-radius: 8px;
  font-size: 12.5px;
  text-align: left;
}
.schedule-trigger[aria-expanded='true'] { border-color: var(--emerald); }
.schedule-trigger svg, .calendar-header svg { width: 16px; height: 16px; color: var(--muted); }
.schedule-popover {
  position: fixed;
  position-area: block-end span-inline-end;
  position-try-fallbacks: flip-block, flip-inline, flip-block flip-inline;
  inset: auto;
  margin: 4px 0;
  width: min(276px, calc(100vw - 24px));
  max-height: calc(100dvh - 24px);
  overflow: auto;
  padding: 8px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--card);
  color: var(--ink);
  box-shadow: var(--shadow);
}
.calendar-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 4px;
  font-size: 12px;
}
.calendar-days {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 2px;
  text-align: center;
  font-size: 12px;
}
.calendar-weekday { color: var(--muted); padding: 3px 0; }
.calendar-days button {
  min-height: 28px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--ink);
}
.calendar-days button.outside-month { color: var(--muted); }
.calendar-days button:hover { background: var(--paper-deep); }
.calendar-days button[aria-current='date'] { border-color: var(--border); color: var(--emerald); }
.calendar-days button[aria-pressed='true'] { background: var(--mint); color: var(--ink); }
.time-popover { width: min(208px, calc(100vw - 24px)); }
.time-fields { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
.time-fields input { border-radius: 6px; }
.time-apply { grid-column: 1 / -1; justify-self: end; }
</style>
