<script setup lang="ts">
import type { RoleInfo } from '../api/roles'
import RoleAvatar from './RoleAvatar.vue'

defineProps<{ role: RoleInfo }>()
const emit = defineEmits<{ (event: 'view'): void; (event: 'remove'): void }>()
</script>

<template>
  <article class="role-card">
    <div class="role-card-main">
      <RoleAvatar :avatar="role.avatar" :size="46" />
      <span class="role-card-name">{{ role.name }}</span>
    </div>
    <div class="role-card-actions">
      <button type="button" class="btn-mini" @click.stop="emit('view')">查看</button>
      <button type="button" class="btn-mini danger" @click.stop="emit('remove')">删除</button>
    </div>
  </article>
</template>

<style scoped>
.role-card {
  display: flex;
  flex-direction: column;
  height: 112px;
  min-width: 0;
  padding: 12px 14px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--card);
}
.role-card-main {
  display: flex;
  align-items: center;
  gap: 12px;
  flex: 1;
  min-height: 0;
}
.role-card-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--ink);
}
.role-card-actions { display: flex; justify-content: flex-end; gap: 6px; }
.role-card-actions .btn-mini { min-width: 46px; }
</style>
