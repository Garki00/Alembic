<script setup lang="ts">
import { computed } from 'vue'
import type { RoleInfo } from '../api/roles'
import type { AssistantTurn } from '../types/chat'
import RoleAvatar from './RoleAvatar.vue'

const props = defineProps<{ turn: AssistantTurn; role: RoleInfo | null }>()

interface Line {
  kind: 'action' | 'dialogue'
  text: string
}

const lines = computed<Line[]>(() => props.turn.content
  .replace(/\r\n?/g, '\n')
  .split('\n')
  .filter((line) => line.trim().length > 0)
  .map((line) => {
    const match = line.match(/^\s*##action##([\s\S]*?)##action##\s*$/)
    return match
      ? { kind: 'action' as const, text: match[1].trim() }
      : { kind: 'dialogue' as const, text: line }
  }))
</script>

<template>
  <div class="message role-message" :class="{ streaming: turn.streaming }">
    <div class="role-avatar-slot">
      <RoleAvatar :avatar="role?.avatar || ''" :size="30" />
    </div>
    <div class="content">
      <template v-for="(line, index) in lines" :key="index">
        <div v-if="line.kind === 'action'" class="role-action">
          <span class="role-action-pill">{{ line.text }}</span>
        </div>
        <p v-else class="role-line">{{ line.text }}</p>
      </template>
      <div v-if="turn.streaming" class="role-typing" aria-label="正在输入">
        <span></span><span></span><span></span>
      </div>
      <div v-if="turn.error" class="error-note">{{ turn.error }}</div>
    </div>
  </div>
</template>

<style scoped>
.role-message { max-width: 720px; margin-inline: auto; }
.role-avatar-slot { flex: none; margin-top: 2px; padding-top: 3px; }
.role-line {
  width: fit-content;
  max-width: 100%;
  margin: 0 0 6px;
  padding: 7px 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--card);
  font-size: 14px;
  line-height: 1.75;
  color: var(--ink);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
.role-line:last-child { margin-bottom: 0; }
.role-action { display: flex; justify-content: center; margin: 10px 0; }
.role-action-pill {
  max-width: min(420px, 100%);
  padding: 4px 12px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: var(--paper-deep);
  color: var(--muted);
  font-size: 11.5px;
  line-height: 1.6;
  text-align: center;
  overflow-wrap: anywhere;
}
.role-typing { display: flex; gap: 4px; padding: 6px 0; }
.role-typing span {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--soft);
  animation: role-blink 1s infinite ease-in-out;
}
.role-typing span:nth-child(2) { animation-delay: 0.15s; }
.role-typing span:nth-child(3) { animation-delay: 0.3s; }
@keyframes role-blink { 0%, 80%, 100% { opacity: 0.25; } 40% { opacity: 1; } }
</style>
