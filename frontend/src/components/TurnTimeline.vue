<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'

const props = defineProps<{
  points: { id: string; summary: string; reply?: string }[]
}>()
const emit = defineEmits<{ jump: [id: string] }>()

const track = ref<HTMLElement | null>(null)
const pointer = ref<number | null>(null)
const focused = ref(-1)
const maxHeight = 192
// 放大后的直径最多 8px，最紧凑的 10px 行距仍保留 2px 空隙。
const rowHeight = computed(() => Math.max(10, Math.min(16, Math.floor(maxHeight / Math.max(1, props.points.length)))))
const scrollTop = ref(0)
const scrollBottom = ref(0)
const active = computed(() => {
  if (pointer.value === null) return focused.value
  return Math.max(0, Math.min(props.points.length - 1, Math.floor(pointer.value / rowHeight.value)))
})
const preview = computed(() => props.points[active.value])
const previewTop = computed(() => (active.value + 0.5) * rowHeight.value - scrollTop.value)

let pointerClientY: number | null = null
let resizeObserver: ResizeObserver | undefined

function updateTrack(): void {
  const element = track.value
  if (!element) return
  scrollTop.value = element.scrollTop
  scrollBottom.value = Math.max(0, element.scrollHeight - element.clientHeight - element.scrollTop)
  if (pointerClientY !== null) {
    pointer.value = pointerClientY - element.getBoundingClientRect().top + element.scrollTop
  }
}

function onPointerMove(event: PointerEvent): void {
  if (event.pointerType === 'touch') return
  pointerClientY = event.clientY
  updateTrack()
}

function clearPointer(): void {
  pointerClientY = null
  pointer.value = null
}

function showFocusedPoint(event: FocusEvent, index: number): void {
  if (!(event.currentTarget as HTMLButtonElement).matches(':focus-visible')) return
  clearPointer()
  focused.value = index
  updateTrack()
}

function scale(index: number): number {
  if (index === active.value) return 2
  if (pointer.value === null) return 1
  const distance = Math.abs(pointer.value - (index + 0.5) * rowHeight.value)
  return 1 + Math.max(0, 1 - distance / (rowHeight.value * 3)) * 0.75
}

watch(() => props.points.length, updateTrack, { flush: 'post' })
onMounted(() => {
  updateTrack()
  if (track.value && typeof ResizeObserver !== 'undefined') {
    resizeObserver = new ResizeObserver(updateTrack)
    resizeObserver.observe(track.value)
  }
})
onBeforeUnmount(() => resizeObserver?.disconnect())
</script>

<template>
  <nav class="turn-timeline" aria-label="对话时间轴">
    <div class="timeline-rail" :style="{ '--timeline-max-height': `${maxHeight}px`, '--point-step': `${rowHeight}px` }">
      <div
        ref="track"
        class="timeline-track"
        :style="{
          '--fade-top': `${Math.min(12, scrollTop)}px`,
          '--fade-bottom': `${Math.min(12, scrollBottom)}px`,
        }"
        @pointermove="onPointerMove"
        @pointerleave="clearPointer"
        @scroll.passive="updateTrack"
      >
        <button
          v-for="(point, index) in points"
          :key="point.id"
          type="button"
          class="timeline-point"
          :class="{ active: index === active }"
          :style="{ '--point-scale': scale(index) }"
          :aria-label="`跳到第 ${index + 1} 轮：${point.summary}`"
          @focus="showFocusedPoint($event, index)"
          @blur="focused = -1"
          @click="emit('jump', point.id)"
        ><span aria-hidden="true" /></button>
      </div>
      <div v-if="preview" class="timeline-preview" :style="{ top: `clamp(0px, ${previewTop}px, 100%)` }" aria-hidden="true">
        <strong>第 {{ active + 1 }} 轮</strong>
        <p>{{ preview.summary }}</p>
        <p v-if="preview.reply" class="timeline-reply">{{ preview.reply }}</p>
      </div>
    </div>
  </nav>
</template>

<style scoped>
.turn-timeline {
  position: absolute;
  z-index: 2;
  inset: 16px auto calc(var(--composer-dock-height, 190px) + 12px) 0;
  display: flex;
  align-items: center;
  pointer-events: none;
}
.timeline-rail {
  position: relative;
  display: flex;
  max-height: min(100%, var(--timeline-max-height));
}
.timeline-track {
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-width: none;
  pointer-events: auto;
  mask-image: linear-gradient(
    to bottom,
    transparent,
    currentColor var(--fade-top),
    currentColor calc(100% - var(--fade-bottom)),
    transparent
  );
}
.timeline-track::-webkit-scrollbar { display: none; }
.timeline-point {
  display: grid;
  place-items: center;
  width: 24px;
  height: var(--point-step);
  padding: 0;
  border: 0;
  border-radius: 4px;
  background: transparent;
}
.timeline-point:focus-visible { outline-offset: -2px; }
.timeline-point span {
  width: 4px;
  height: 4px;
  border-radius: 999px;
  background: var(--soft);
  transform: scale(var(--point-scale));
  transition: transform 120ms ease, background 120ms ease;
}
.timeline-point.active span { background: var(--emerald); }
.timeline-preview {
  position: absolute;
  left: 26px;
  width: 240px;
  max-width: calc(100vw - 40px);
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--card);
  box-shadow: var(--shadow);
  color: var(--ink);
  font-size: 11px;
  line-height: 1.55;
  overflow-wrap: anywhere;
  transform: translateY(-50%);
}
.timeline-preview strong { font-weight: 600; }
.timeline-preview p {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
  margin: 4px 0 0;
}
.timeline-reply { color: var(--muted); }
@media (prefers-reduced-motion: reduce) {
  .timeline-point span { transition: none; }
}
</style>
