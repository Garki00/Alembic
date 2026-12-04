<script setup lang="ts">
import { ref } from 'vue'
import type { CompactionTurn } from '../types/chat'
import ChevronIcon from './ChevronIcon.vue'
import MarkdownContent from './MarkdownContent.vue'

const props = defineProps<{ turn: CompactionTurn }>()
const expanded = ref(false)
</script>

<template>
  <div class="compaction" :class="`status-${turn.status}`">
    <div v-if="turn.status === 'running'" class="compaction-running" role="status" aria-live="polite">
      <span class="compaction-spinner" aria-hidden="true"></span>
      <span>正在压缩上下文…</span>
    </div>

    <template v-else-if="turn.status === 'done'">
      <button
        type="button"
        class="compaction-head"
        :aria-expanded="expanded"
        @click="expanded = !expanded"
      >
        <span class="compaction-label">
          <template v-if="turn.mode === 'legacy' || turn.count <= 0">上下文已压缩</template>
          <template v-else-if="turn.mode === 'prune'">已截断 {{ turn.count }} 条工具输出</template>
          <template v-else>已压缩 {{ turn.count }} 条历史记录</template>
        </span>
        <span v-if="turn.pruned && turn.mode !== 'prune'" class="compaction-meta">{{ turn.pruned }} 条工具输出已截断</span>
        <ChevronIcon class="compaction-chevron" :direction="expanded ? 'up' : 'down'" />
      </button>
      <div v-if="expanded" class="compaction-body">
        <MarkdownContent v-if="turn.summary" :source="turn.summary" />
        <p v-else-if="turn.mode === 'legacy'" class="compaction-note">旧版后端未返回压缩摘要；重启后端后可查看摘要。</p>
        <p v-else-if="turn.pruned" class="compaction-note">较早的工具输出已截断，未生成摘要。</p>
        <p v-else class="compaction-note">这次压缩没有可展示的摘要。</p>
      </div>
    </template>

    <div v-else class="compaction-failed" role="status">
      <span>压缩未完成</span>
      <span v-if="turn.error" class="compaction-error">{{ turn.error }}</span>
    </div>
  </div>
</template>

<style scoped>
.compaction {
  width: min(780px, calc(100% - 56px));
  margin: 0 auto 18px;
  padding: 0 11px;
  font-size: 11.5px;
  color: var(--muted);
}

.compaction-running,
.compaction-failed,
.compaction-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 30px;
}

.compaction-running,
.compaction-failed {
  border: 1px solid var(--border-soft);
  border-radius: 5px;
  background: var(--paper-deep);
  padding: 0 10px;
}

.compaction-failed {
  color: var(--danger);
}

.compaction-error {
  color: var(--soft);
  font-family: var(--mono);
  font-size: 10.5px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.compaction-spinner {
  width: 11px;
  height: 11px;
  flex: none;
  border: 1.5px solid var(--border);
  border-top-color: var(--emerald);
  border-radius: 50%;
  animation: compaction-spin 900ms linear infinite;
}

@keyframes compaction-spin {
  to { transform: rotate(360deg); }
}

@media (prefers-reduced-motion: reduce) {
  .compaction-spinner { animation-duration: 2400ms; }
}

.compaction-head {
  width: 100%;
  border: 1px solid var(--border-soft);
  border-radius: 5px;
  background: var(--paper-deep);
  padding: 0 10px;
  color: var(--muted);
  text-align: left;
  cursor: pointer;
}

.compaction-head:hover {
  border-color: var(--accent-border-soft);
  color: var(--ink);
}

.compaction-label {
  flex: none;
}

.compaction-meta {
  color: var(--soft);
  font-size: 10.5px;
}

.compaction-chevron {
  margin-left: auto;
  color: var(--soft);
}

.compaction-body {
  margin-top: 6px;
  padding: 10px 12px;
  border: 1px solid var(--border-soft);
  border-radius: 5px;
  background: var(--card);
  color: var(--ink);
  max-height: 320px;
  overflow: auto;
}

.compaction-body :deep(.prose) {
  font-size: 12.5px;
}

.compaction-note {
  margin: 0;
  color: var(--soft);
  font-size: 11.5px;
}
</style>
