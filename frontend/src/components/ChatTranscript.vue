<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { errorMessage } from '../api/client'
import AssistantMessage from './AssistantMessage.vue'
import CompactionNotice from './CompactionNotice.vue'
import RoleMessage from './RoleMessage.vue'
import TurnTimeline from './TurnTimeline.vue'
import UserMessage from './UserMessage.vue'
import WelcomePanel from './WelcomePanel.vue'
import { useChatStore } from '../stores/chat'
import { useRolesStore } from '../stores/roles'
import { useUiStore } from '../stores/ui'
import { useWorkspaceStore } from '../stores/workspace'

const chat = useChatStore()
const roles = useRolesStore()
const ui = useUiStore()
const workspace = useWorkspaceStore()
const scroller = ref<HTMLElement | null>(null)
const branching = ref(false)

function excerpt(text: string): string {
  const compact = text.replace(/\s+/g, ' ').trim()
  return compact.length > 100 ? `${compact.slice(0, 100)}…` : compact
}

const timeline = computed(() => {
  const points: { id: string; summary: string; reply?: string }[] = []
  let question: (typeof points)[number] | undefined
  for (const turn of chat.messages) {
    if (turn.kind === 'user') {
      question = {
        id: turn.id,
        summary: excerpt(turn.content) || excerpt(turn.attachments?.map(item => item.name).join('、') || '') || '用户消息',
      }
      points.push(question)
    } else if (turn.kind === 'assistant') {
      const reply = excerpt(turn.content) || (turn.error ? '回复未完成' : '')
      if (question) question.reply = reply
      else points.push({ id: turn.id, summary: reply || '代理续跑' })
      question = undefined
    }
  }
  return points
})

function jumpToTurn(id: string): void {
  const element = scroller.value
  const target = element?.querySelector(`[data-turn-id="${CSS.escape(id)}"]`)
  if (!element || !target) return
  element.scrollTo({
    top: element.scrollTop + target.getBoundingClientRect().top - element.getBoundingClientRect().top - 16,
    behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth',
  })
}

function resumeReply(recoveryId?: string): void {
  if (!chat.sessionId || !recoveryId || !workspace.activeModel || chat.busy) return
  void chat.send('', workspace.activeWorkspaceId, {
    internal: true,
    recoveryId,
    note: '根据已保存的进度恢复回复',
  })
}

async function branchFrom(throughMessage?: number): Promise<void> {
  const sessionId = chat.sessionId
  if (!sessionId || throughMessage === undefined || branching.value) return
  branching.value = true
  try {
    const created = await workspace.branchSession(sessionId, throughMessage)
    if (chat.sessionId !== sessionId || ui.roleMode) return
    if (created.workspace_id) {
      workspace.activeWorkspaceId = created.workspace_id
      ui.expanded[created.workspace_id] = true
    }
    await chat.openSession(created.id)
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    branching.value = false
  }
}

function scrollToBottom(force = false): void {
  const element = scroller.value
  if (!element) return
  const distance = element.scrollHeight - element.scrollTop - element.clientHeight
  if (force || distance < 160) element.scrollTop = element.scrollHeight
}

watch(
  () => chat.messages.length,
  // 打开会话 / 发送消息 / 插入系统提示时都直接落到最新一条；
  // 流式增量走下面的 streamTick，用户往上翻时不会被强行拉回。
  () => { void nextTick(() => scrollToBottom(true)) },
)
watch(
  () => chat.streamTick,
  () => { void nextTick(() => scrollToBottom()) },
)
watch(
  () => chat.sessionId,
  () => { void nextTick(() => scrollToBottom(true)) },
)

onMounted(() => { void nextTick(() => scrollToBottom(true)) })
</script>

<template>
  <div class="transcript-pane">
    <section ref="scroller" class="transcript" :class="{ 'role-transcript': ui.roleMode }" aria-live="polite">
      <WelcomePanel v-if="!chat.messages.length && !ui.roleMode" />
      <template v-for="turn in chat.messages" :key="turn.id">
        <UserMessage
          v-if="turn.kind === 'user'"
          :data-turn-id="turn.id"
          :content="turn.content"
          :attachments="turn.attachments"
          :created-at="turn.createdAt"
        />
        <RoleMessage
          v-else-if="turn.kind === 'assistant' && ui.roleMode"
          :data-turn-id="turn.id"
          :turn="turn"
          :role="roles.roleById(ui.activeRoleId) || null"
        />
        <AssistantMessage
          v-else-if="turn.kind === 'assistant'"
          :data-turn-id="turn.id"
          :turn="turn"
          :can-branch="Boolean(chat.sessionId)"
          :branching="branching"
          :can-recover="Boolean(chat.sessionId && turn === chat.recoverableTurn)"
          :recovery-disabled="chat.busy || !workspace.activeModel"
          @branch="branchFrom(turn.branchThrough)"
          @recover="resumeReply(turn.recoveryId)"
        />
        <CompactionNotice v-else-if="turn.kind === 'compaction'" :turn="turn" />
        <div v-else class="system-note">{{ turn.text }}</div>
      </template>
    </section>
    <TurnTimeline v-if="timeline.length" :key="chat.sessionId || ''" :points="timeline" @jump="jumpToTurn" />
  </div>
</template>

<style scoped>
.transcript-pane {
  position: relative;
  grid-row: 2;
  grid-column: 1;
  min-height: 0;
  min-width: 0;
}
.transcript { height: 100%; }
</style>
