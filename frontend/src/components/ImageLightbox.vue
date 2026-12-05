<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { errorMessage } from '../api/client'
import { formatImageEditMessage } from '../lib/imageEdit'
import { useUiStore } from '../stores/ui'

const props = defineProps<{
  src: string
  name?: string
  actions?: boolean
}>()
const emit = defineEmits<{ close: []; 'edit-send': [text: string] }>()

interface Marker {
  id: number
  x: number
  y: number
  text: string
}

const ui = useUiStore()
const scale = ref(1)
const offset = reactive({ x: 0, y: 0 })
const dragging = ref(false)
let lastX = 0
let lastY = 0
let pressX = 0
let pressY = 0
let moved = false

const editing = ref(false)
const level = ref<'base' | 'marker'>('base')
const baseText = ref('')
const markers = ref<Marker[]>([])
const activeId = ref<number | null>(null)
const editInput = ref<HTMLInputElement | null>(null)
let markerSeq = 0

const fileName = computed(() => props.name || 'image.png')

const transform = computed(
  () => `translate(${offset.x}px, ${offset.y}px) scale(${scale.value})`,
)

const activeMarker = computed(
  () => markers.value.find((marker) => marker.id === activeId.value) ?? null,
)

const locatedMarkers = computed(() =>
  markers.value.filter((marker) => marker.text.trim().length > 0),
)

const editValue = computed(() =>
  level.value === 'base' ? baseText.value : activeMarker.value?.text ?? '',
)

const tipText = computed(() =>
  locatedMarkers.value.length
    ? `${locatedMarkers.value.length}处标记`
    : '点击图像，添加精确的编辑。',
)

const canSend = computed(
  () => baseText.value.trim().length > 0 || locatedMarkers.value.length > 0,
)

const canConfirm = computed(
  () => (activeMarker.value?.text.trim().length ?? 0) > 0,
)

function close(): void {
  emit('close')
}

function onBackdropClick(): void {
  if (!editing.value) close()
}

function onWheel(event: WheelEvent): void {
  const next = scale.value * (1 - event.deltaY * 0.001)
  scale.value = Math.min(6, Math.max(0.2, next))
}

function onPointerDown(event: PointerEvent): void {
  if (event.button !== 0) return
  dragging.value = true
  lastX = event.clientX
  lastY = event.clientY
  pressX = event.clientX
  pressY = event.clientY
  moved = false
  ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
}

function onPointerMove(event: PointerEvent): void {
  if (!dragging.value) return
  if (Math.abs(event.clientX - pressX) + Math.abs(event.clientY - pressY) > 3) {
    moved = true
  }
  offset.x += event.clientX - lastX
  offset.y += event.clientY - lastY
  lastX = event.clientX
  lastY = event.clientY
}

function onPointerUp(event: PointerEvent): void {
  dragging.value = false
  ;(event.currentTarget as HTMLElement).releasePointerCapture?.(event.pointerId)
}

function focusEditInput(): void {
  void nextTick(() => editInput.value?.focus())
}

function startEditing(): void {
  editing.value = true
  level.value = 'base'
  activeId.value = null
  focusEditInput()
}

function onImageClick(event: MouseEvent): void {
  if (!editing.value) return
  if (moved) {
    moved = false
    return
  }
  const image = event.currentTarget as HTMLImageElement
  const rect = image.getBoundingClientRect()
  if (rect.width <= 0 || rect.height <= 0) return
  const x = ((event.clientX - rect.left) / rect.width) * 100
  const y = ((event.clientY - rect.top) / rect.height) * 100
  addMarker(x, y)
}

function addMarker(x: number, y: number): void {
  const active = activeMarker.value
  if (active && !active.text.trim()) removeMarker(active.id)
  const marker: Marker = {
    id: ++markerSeq,
    x: Math.min(100, Math.max(0, x)),
    y: Math.min(100, Math.max(0, y)),
    text: '',
  }
  markers.value.push(marker)
  activeId.value = marker.id
  level.value = 'marker'
  focusEditInput()
}

function selectMarker(marker: Marker): void {
  if (!editing.value) return
  if (!marker.text.trim() && activeId.value !== marker.id) return
  activeId.value = marker.id
  level.value = 'marker'
  focusEditInput()
}

function removeMarker(id: number): void {
  markers.value = markers.value.filter((marker) => marker.id !== id)
  if (activeId.value === id) activeId.value = null
}

function removeActiveMarker(): void {
  if (activeId.value !== null) removeMarker(activeId.value)
  level.value = 'base'
  activeId.value = null
  focusEditInput()
}

function confirmMarker(): void {
  if (!canConfirm.value) return
  level.value = 'base'
  activeId.value = null
  focusEditInput()
}

function onEditInput(event: Event): void {
  const value = (event.target as HTMLInputElement).value
  if (level.value === 'base') baseText.value = value
  else if (activeMarker.value) activeMarker.value.text = value
}

function onEnter(): void {
  if (level.value === 'base') sendEdit()
  else confirmMarker()
}

function sendEdit(): void {
  if (!canSend.value) return
  const text = formatImageEditMessage(baseText.value, markers.value)
  if (!text) return
  emit('edit-send', text)
}

function markerStyle(marker: Marker): Record<string, string> {
  return {
    left: `${marker.x}%`,
    top: `${marker.y}%`,
    transform: `translate(-50%, -50%) scale(${1 / scale.value})`,
  }
}

async function save(): Promise<void> {
  try {
    const picker = (
      window as unknown as {
        showSaveFilePicker?: (options: unknown) => Promise<{
          createWritable: () => Promise<{ write: (data: Blob) => Promise<void>; close: () => Promise<void> }>
        }>
      }
    ).showSaveFilePicker
    if (picker) {
      const handle = await picker({
        suggestedName: fileName.value,
        types: [
          {
            description: 'Image',
            accept: {
              'image/png': ['.png'],
              'image/jpeg': ['.jpg', '.jpeg'],
              'image/webp': ['.webp'],
            },
          },
        ],
      })
      const blob = await (await fetch(props.src)).blob()
      const writable = await handle.createWritable()
      await writable.write(blob)
      await writable.close()
      ui.showToast('图片已保存')
      return
    }
    const link = document.createElement('a')
    link.href = props.src
    link.download = fileName.value
    link.click()
  } catch (error) {
    if ((error as { name?: string }).name === 'AbortError') return
    ui.showToast(errorMessage(error), true)
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || editing.value) return
  close()
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown)
  document.body.style.overflow = 'hidden'
})
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
  document.body.style.overflow = ''
})
</script>

<template>
  <Teleport to="body">
    <div class="image-lightbox" @click.self="onBackdropClick">
      <button type="button" class="image-lightbox-close" aria-label="关闭预览" @click="close">
        <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
          <path
            d="M3.5 3.5l9 9M12.5 3.5l-9 9"
            fill="none"
            stroke="currentColor"
            stroke-width="1.5"
            stroke-linecap="round"
          />
        </svg>
      </button>
      <div class="image-lightbox-canvas" :class="{ dragging }" :style="{ transform }">
        <img
          class="image-lightbox-image"
          :src="src"
          :alt="fileName"
          draggable="false"
          @wheel.prevent="onWheel"
          @pointerdown="onPointerDown"
          @pointermove="onPointerMove"
          @pointerup="onPointerUp"
          @pointercancel="onPointerUp"
          @click="onImageClick"
        />
        <div v-if="editing" class="image-lightbox-markers">
          <button
            v-for="(marker, index) in markers"
            :key="marker.id"
            type="button"
            class="image-lightbox-marker"
            :class="{ active: marker.id === activeId }"
            :style="markerStyle(marker)"
            :aria-label="`第 ${index + 1} 个标记`"
            @click.stop="selectMarker(marker)"
          >
            {{ index + 1 }}
          </button>
        </div>
      </div>
      <div v-if="actions || editing" class="image-dock">
        <Transition name="image-swap" mode="out-in" @enter="focusEditInput">
          <div v-if="actions && !editing" key="actions" class="image-lightbox-actions">
            <div class="image-lightbox-action">
              <button
                type="button"
                class="image-lightbox-action-button"
                aria-label="编辑"
                @click.stop="startEditing"
              >
                <svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true">
                  <path
                    d="M3 13l.9-3.6 7.8-7.8 2.7 2.7-7.8 7.8z"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.3"
                    stroke-linejoin="round"
                  />
                  <path d="M9.9 3.4l2.7 2.7" fill="none" stroke="currentColor" stroke-width="1.3" />
                </svg>
              </button>
              <span class="image-lightbox-action-label">编辑</span>
            </div>
            <div class="image-lightbox-action">
              <button
                type="button"
                class="image-lightbox-action-button"
                aria-label="保存"
                @click.stop="save"
              >
                <svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true">
                  <path
                    d="M8 2.5v7.2M5 7l3 3 3-3M3.5 12.5v1.2h9v-1.2"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.3"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                </svg>
              </button>
              <span class="image-lightbox-action-label">保存</span>
            </div>
          </div>
          <div v-else-if="editing" key="edit" class="image-edit">
            <div v-if="level === 'base'" class="image-edit-tip">{{ tipText }}</div>
            <div class="image-edit-row">
              <button
                v-if="level === 'marker'"
                type="button"
                class="image-edit-icon"
                aria-label="移除标记"
                title="移除该标记"
                @click.stop="removeActiveMarker"
              >
                <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
                  <path
                    d="M2.8 4.4h10.4M6.2 4.4V3.2h3.6v1.2M4.3 4.4l.6 8.4h6.2l.6-8.4M6.6 6.8v4M9.4 6.8v4"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.2"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                </svg>
              </button>
              <input
                ref="editInput"
                class="image-edit-input"
                type="text"
                autocomplete="off"
                :placeholder="level === 'base' ? '描述修改内容' : '描述编辑内容'"
                :value="editValue"
                @input="onEditInput"
                @keydown.enter.prevent="onEnter"
              />
              <button
                v-if="level === 'base'"
                type="button"
                class="image-edit-submit"
                :disabled="!canSend"
                aria-label="发送"
                @click.stop="sendEdit"
              >
                <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                  <path
                    d="M8 12.4V3.9M4.2 7.6 8 3.8l3.8 3.8"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.7"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                </svg>
              </button>
              <button
                v-else
                type="button"
                class="image-edit-submit"
                :disabled="!canConfirm"
                aria-label="完成标记编辑"
                @click.stop="confirmMarker"
              >
                <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                  <path
                    d="M3.5 8.4l3 3 6-6.4"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.8"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                </svg>
              </button>
            </div>
          </div>
        </Transition>
      </div>
    </div>
  </Teleport>
</template>
