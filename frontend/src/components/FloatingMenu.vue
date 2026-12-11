<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from 'vue'

const props = withDefaults(
  defineProps<{
    open: boolean
    anchor: HTMLElement | null
    /** Client coordinates for a context menu. */
    point?: { x: number; y: number } | null
    width?: number
    height?: number
    /** `right` opens beside the anchor; `top` opens above it. */
    placement?: 'right' | 'top'
    /** `top` placement only: align the menu's left edge (`left`) or right edge (`right`) to the anchor. */
    align?: 'left' | 'right'
  }>(),
  { width: 176, height: 196, placement: 'right', align: 'right' },
)

const emit = defineEmits<{ (event: 'close'): void }>()

const style = ref<Record<string, string>>({})
const root = ref<HTMLElement | null>(null)
let listening = false

function place(): void {
  const anchor = props.anchor
  const point = props.point
  if (!anchor && !point) return
  const gap = 8
  // 先定宽再量高：宽度变了文字折行会变，用未定宽的临时布局量出来的高度会把菜单顶偏。
  if (root.value) root.value.style.width = `${props.width}px`
  // 内容高度优先取实际渲染值：菜单项随供应商/模型数量变化，用固定估高会让菜单与锚点之间空出一截。
  const height = root.value?.offsetHeight || props.height
  const maxTop = window.innerHeight - height - 8
  if (point) {
    style.value = {
      left: `${Math.max(8, Math.min(point.x, window.innerWidth - props.width - 8))}px`,
      top: `${Math.max(8, Math.min(point.y, maxTop))}px`,
      width: `${props.width}px`,
    }
    return
  }
  if (!anchor) return
  const rect = anchor.getBoundingClientRect()
  if (props.placement === 'top') {
    const maxLeft = window.innerWidth - props.width - 8
    const preferred = props.align === 'left' ? rect.left : rect.right - props.width
    const left = Math.max(8, Math.min(preferred, maxLeft))
    // Prefer above the anchor; fall back to below when there is not enough room.
    let top = rect.top - height - gap
    if (top < 8) top = Math.max(8, Math.min(rect.bottom + gap, maxTop))
    style.value = {
      left: `${left}px`,
      top: `${top}px`,
      width: `${props.width}px`,
    }
    return
  }
  const maxLeft = window.innerWidth - props.width - 8
  let left = rect.right + gap
  if (left > maxLeft) left = Math.max(8, rect.left - props.width - gap)
  let top = rect.top
  if (top > maxTop) top = Math.max(8, maxTop)
  style.value = {
    left: `${left}px`,
    top: `${top}px`,
    width: `${props.width}px`,
  }
}

function onDocumentClick(event: MouseEvent): void {
  const target = event.target as Node | null
  if (target && root.value?.contains(target)) return
  if (target && props.anchor?.contains(target)) return
  emit('close')
}

function onViewport(): void {
  if (props.open) place()
}

async function attach(): Promise<void> {
  await nextTick()
  if (!props.open || !root.value || listening) return
  place()
  document.addEventListener('click', onDocumentClick, true)
  document.addEventListener('contextmenu', onDocumentClick, true)
  document.addEventListener('scroll', onViewport, true)
  window.addEventListener('resize', onViewport)
  listening = true
}

function detach(): void {
  if (!listening) return
  document.removeEventListener('click', onDocumentClick, true)
  document.removeEventListener('contextmenu', onDocumentClick, true)
  document.removeEventListener('scroll', onViewport, true)
  window.removeEventListener('resize', onViewport)
  listening = false
}

watch(
  () => props.open,
  (open) => {
    if (open) void attach()
    else detach()
  },
  { immediate: true },
)
watch(() => props.point, onViewport, { flush: 'post' })

onBeforeUnmount(detach)

// 菜单内容变化后由使用方重新定位（例如切换供应商后高度不同）。
defineExpose({ place })
</script>

<template>
  <Teleport to="body">
    <div v-if="open" ref="root" class="floating-menu" :style="style" @click.stop>
      <slot />
    </div>
  </Teleport>
</template>
