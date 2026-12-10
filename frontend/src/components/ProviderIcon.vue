<script setup lang="ts">
import { computed } from 'vue'
import { providerOf } from '../lib/providers'
import customIcon from '../assets/provider-icons/custom.svg'

const marks = import.meta.glob<string>('../assets/provider-icons/*.svg', {
  eager: true,
  import: 'default',
  query: '?url',
})

const props = withDefaults(
  defineProps<{ provider: string; size?: number }>(),
  { size: 40 },
)

const template = computed(() => providerOf(props.provider))
const mark = computed(() => marks[`../assets/provider-icons/${template.value.id}.svg`] ?? customIcon)
const iconStyle = computed(() => ({
  '--provider-icon-size': `${props.size}px`,
  '--provider-brand-color': template.value.color,
  '--provider-mark': `url("${mark.value}")`,
}))
</script>

<template>
  <span
    class="provider-icon"
    :style="iconStyle"
    role="img"
    :aria-label="template.name"
    :title="template.name"
  >
    <span class="provider-mark" aria-hidden="true"></span>
  </span>
</template>

<style scoped>
.provider-icon {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: var(--provider-icon-size);
  height: var(--provider-icon-size);
  border-radius: 6px;
  color: var(--provider-brand-color);
  background: color-mix(in srgb, var(--card), currentColor 10%);
}
:global(html[data-theme='dark'] .provider-icon) {
  color: color-mix(in srgb, var(--provider-brand-color), var(--ink) 55%);
}
.provider-mark {
  width: 62%;
  height: 62%;
  background: currentColor;
  mask: var(--provider-mark) center / contain no-repeat;
}
</style>
