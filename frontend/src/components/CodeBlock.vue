<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import { copyText } from '../lib/clipboard'

const props = defineProps<{
  language: string
  code: string
}>()

type CopyState = 'idle' | 'copied' | 'failed'
const state = ref<CopyState>('idle')
const copyLabel = computed(() =>
  state.value === 'copied' ? '已复制' : state.value === 'failed' ? '复制失败' : '复制代码',
)
let resetTimer: ReturnType<typeof setTimeout> | null = null

function clearReset(): void {
  if (resetTimer !== null) {
    clearTimeout(resetTimer)
    resetTimer = null
  }
}

async function copy(): Promise<void> {
  const ok = await copyText(props.code)
  state.value = ok ? 'copied' : 'failed'
  clearReset()
  resetTimer = setTimeout(() => {
    state.value = 'idle'
    resetTimer = null
  }, 1600)
}

onBeforeUnmount(clearReset)
</script>

<template>
  <div class="md-code-block">
    <div class="md-code-block-head">
      <div class="md-code-block-heading">
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="m5.2 4.7-3.3 3.3 3.3 3.3m5.6-6.6 3.3 3.3-3.3 3.3M9.5 3l-3 10" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
        <span class="md-code-block-language" :title="language || undefined">{{ language || '纯文本' }}</span>
      </div>
      <button
        type="button"
        class="icon-action md-code-block-copy"
        :class="{ copied: state === 'copied', failed: state === 'failed' }"
        :title="copyLabel"
        :aria-label="copyLabel"
        @click="copy"
      >
        <svg v-if="state === 'copied'" viewBox="0 0 16 16" aria-hidden="true">
          <path
            d="m3.6 8.4 2.8 2.8 6-6.2"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
        <svg v-else-if="state === 'failed'" viewBox="0 0 16 16" aria-hidden="true">
          <circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.2" />
          <path d="M8 5.3v3.1m0 2.2h.01" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
        </svg>
        <svg v-else viewBox="0 0 16 16" aria-hidden="true">
          <rect
            x="5.4"
            y="2.6"
            width="7.4"
            height="9"
            rx="1.2"
            fill="none"
            stroke="currentColor"
            stroke-width="1.2"
          />
          <path
            d="M10.4 13.4H4.4c-.7 0-1.2-.5-1.2-1.2V5.6"
            fill="none"
            stroke="currentColor"
            stroke-width="1.2"
            stroke-linecap="round"
          />
        </svg>
      </button>
    </div>
    <pre class="md-code-block-body"><code><slot>{{ code }}</slot></code></pre>
  </div>
</template>

<style scoped>
@font-face {
  font-family: 'JetBrains Mono Markdown';
  src: url('../assets/fonts/jetbrains-mono-latin-500-normal.woff2') format('woff2');
  font-style: normal;
  font-weight: 500;
  font-display: swap;
}

.md-code-block {
  min-width: 0;
  max-width: 100%;
  margin: 0 0 12px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--card);
}
.md-code-block:last-child { margin-bottom: 0; }

.md-code-block-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 4px 8px 4px 12px;
  border-bottom: 1px solid var(--border);
  border-radius: 5px 5px 0 0;
  background: var(--paper-deep);
}

.md-code-block-heading {
  display: flex;
  align-items: center;
  min-width: 0;
  gap: 8px;
  color: var(--muted);
}
.md-code-block-language {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font: 11px/1.55 var(--mono);
}

.md-code-block-copy { flex: none; }
.md-code-block-copy.copied {
  color: var(--emerald-deep);
}
.md-code-block-copy.failed {
  color: var(--danger);
}
.md-code-block-heading svg {
  width: 14px;
  height: 14px;
  flex: none;
}

/* 覆盖正文 pre 的默认背景。长行仅在正文内横向滚动，标题和复制按钮保持可见。 */
.prose .md-code-block .md-code-block-body {
  margin: 0;
  padding: 10px 14px;
  border: 0;
  border-radius: 0 0 5px 5px;
  background: transparent;
  overflow-x: auto;
  scrollbar-color: var(--scroll-thumb) transparent;
  font-size: 11px;
  font-style: normal;
  line-height: 1.4;
}
.prose .md-code-block-body code {
  font-family: 'JetBrains Mono Markdown', 'NSimSun', var(--mono);
  font-size: inherit;
  font-weight: 500;
  font-variant-ligatures: none;
  letter-spacing: 0.02em;
}
.md-code-block-body :deep(.hljs-comment),
.md-code-block-body :deep(.hljs-quote) {
  color: var(--muted);
}
.md-code-block-body :deep(.hljs-keyword),
.md-code-block-body :deep(.hljs-selector-tag),
.md-code-block-body :deep(.hljs-tag),
.md-code-block-body :deep(.hljs-literal),
.md-code-block-body :deep(.hljs-deletion) {
  color: var(--danger);
}
.md-code-block-body :deep(.hljs-string),
.md-code-block-body :deep(.hljs-regexp),
.md-code-block-body :deep(.hljs-addition) {
  color: var(--emerald-deep);
}
.md-code-block-body :deep(.hljs-title),
.md-code-block-body :deep(.hljs-built_in),
.md-code-block-body :deep(.hljs-type),
.md-code-block-body :deep(.hljs-number),
.md-code-block-body :deep(.hljs-attr),
.md-code-block-body :deep(.hljs-attribute),
.md-code-block-body :deep(.hljs-meta) {
  color: var(--accent-text);
}
</style>
