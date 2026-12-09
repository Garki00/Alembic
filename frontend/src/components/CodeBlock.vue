<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue'
import { copyText } from '../lib/clipboard'

const props = defineProps<{
  language: string
  code: string
}>()

type CopyState = 'idle' | 'copied' | 'failed'
const state = ref<CopyState>('idle')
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
      <span class="md-code-block-language">{{ language || 'text' }}</span>
      <button
        type="button"
        class="md-code-block-copy"
        :class="{ copied: state === 'copied', failed: state === 'failed' }"
        :title="state === 'copied' ? '已复制' : state === 'failed' ? '复制失败' : '复制代码'"
        :aria-label="state === 'copied' ? '已复制' : state === 'failed' ? '复制失败' : '复制代码'"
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
        <span v-if="state !== 'idle'" class="md-code-block-copy-label" role="status">
          {{ state === 'copied' ? '已复制' : '复制失败' }}
        </span>
      </button>
    </div>
    <pre><code>{{ code }}</code></pre>
  </div>
</template>

<style scoped>
/* 使用 md- 前缀避开设置页覆盖到的全局 .code-block：它带有 max-height:220px
   和 overflow:auto，会把 Markdown 代码块裁成固定高度并出现内部纵向滚动。 */
.md-code-block {
  margin: 0 0 14px;
  background: var(--card);
}

.md-code-block-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: 26px;
  padding: 0 14px;
  background: transparent;
}

.md-code-block-language {
  color: var(--muted);
  font: 10px/1.4 var(--mono);
  letter-spacing: 0.02em;
}

.md-code-block-copy {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 5px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--soft);
  font-size: 10px;
  line-height: 1;
  cursor: pointer;
  transition: background 140ms ease, color 140ms ease;
}

.md-code-block-copy:hover {
  background: var(--hover-bg);
  color: var(--ink);
}

.md-code-block-copy.copied {
  color: var(--emerald);
}

.md-code-block-copy.failed {
  color: var(--danger);
}

.md-code-block-copy svg {
  width: 14px;
  height: 14px;
  display: block;
  flex: none;
}

.md-code-block-copy-label {
  white-space: nowrap;
}

/* 与代码区共用同一块底色，并去掉 prose pre 自带的边框与上下高度限制。 */
.prose .md-code-block pre,
.md-code-block pre {
  margin: 0;
  border: 0;
  border-radius: 0;
  background: transparent;
  max-height: none;
}
</style>
