<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { errorMessage } from '../api/client'
import { useUiStore } from '../stores/ui'

const props = defineProps<{
  src: string
  name?: string
  actions?: boolean
}>()
const emit = defineEmits<{ close: [] }>()

const ui = useUiStore()
const scale = ref(1)
const offset = reactive({ x: 0, y: 0 })
const dragging = ref(false)
let lastX = 0
let lastY = 0

const fileName = computed(() => props.name || 'image.png')

const transform = computed(
  () => `translate(${offset.x}px, ${offset.y}px) scale(${scale.value})`,
)

function close(): void {
  emit('close')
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
  ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
}

function onPointerMove(event: PointerEvent): void {
  if (!dragging.value) return
  offset.x += event.clientX - lastX
  offset.y += event.clientY - lastY
  lastX = event.clientX
  lastY = event.clientY
}

function onPointerUp(event: PointerEvent): void {
  dragging.value = false
  ;(event.currentTarget as HTMLElement).releasePointerCapture?.(event.pointerId)
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') close()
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
    <div class="image-lightbox" @click.self="close">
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
      <img
        class="image-lightbox-image"
        :src="src"
        :alt="fileName"
        :class="{ dragging }"
        :style="{ transform }"
        @wheel.prevent="onWheel"
        @pointerdown="onPointerDown"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @pointercancel="onPointerUp"
      />
      <div v-if="actions" class="image-lightbox-actions">
        <div class="image-lightbox-action">
          <button type="button" class="image-lightbox-action-button" aria-label="编辑">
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
    </div>
  </Teleport>
</template>
