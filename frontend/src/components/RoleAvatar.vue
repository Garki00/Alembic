<script setup lang="ts">
withDefaults(defineProps<{ avatar?: string; size?: number }>(), { avatar: '', size: 32 })
</script>

<template>
  <span class="role-avatar" :style="{ width: `${size}px`, height: `${size}px` }">
    <img v-if="avatar" :src="avatar" alt="" />
    <svg v-else viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="12" cy="8.4" r="3.6" fill="none" stroke="currentColor" stroke-width="1.5" />
      <path d="M4.8 20c.7-3.6 3.6-5.6 7.2-5.6s6.5 2 7.2 5.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    </svg>
  </span>
</template>

<style scoped>
.role-avatar {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  overflow: hidden;
  border-radius: 50%;
  border: 1px solid var(--border);
  background: var(--paper-deep);
  color: var(--soft);
}
.role-avatar img { width: 100%; height: 100%; object-fit: cover; display: block; }
.role-avatar svg { width: 62%; height: 62%; display: block; }
</style>
