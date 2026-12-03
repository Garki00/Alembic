<script setup lang="ts">
defineProps<{ html: string }>()
</script>

<template>
  <span class="raw-html" v-html="html"></span>
</template>
