<script setup lang="ts">
defineProps<{ busy: boolean }>()
const emit = defineEmits<{ export: [] }>()
</script>

<template>
  <button type="button" class="session-menu-item" :disabled="busy" @click="emit('export')">
    <svg class="menu-icon" viewBox="0 0 16 16" aria-hidden="true">
      <path
        d="M8 2.5v7m-2.8-2.8L8 9.5l2.8-2.8M3 10v2.5c0 .6.4 1 1 1h8c.6 0 1-.4 1-1V10"
        fill="none"
        stroke="currentColor"
        stroke-width="1.3"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
    <span>{{ busy ? '正在导出…' : '导出为 Markdown' }}</span>
  </button>
</template>
