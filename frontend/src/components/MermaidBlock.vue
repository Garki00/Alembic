<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { renderMermaidSvg } from '../lib/mermaid'

const props = defineProps<{ code: string }>()

const svg = ref('')
const failed = ref(false)
let generation = 0
let observer: MutationObserver | undefined

async function render(): Promise<void> {
  const current = generation += 1
  failed.value = false
  try {
    const result = await renderMermaidSvg(props.code)
    if (current !== generation) return
    svg.value = result
  } catch {
    if (current !== generation) return
    svg.value = ''
    failed.value = true
  }
}

watch(() => props.code, render, { immediate: true })

onMounted(() => {
  observer = new MutationObserver(() => void render())
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
})

onBeforeUnmount(() => {
  generation += 1
  observer?.disconnect()
})
</script>

<template>
  <div class="mermaid">
    <div v-if="svg" class="mermaid-svg" v-html="svg"></div>
    <pre v-else class="mermaid-source">{{ code }}</pre>
  </div>
</template>
