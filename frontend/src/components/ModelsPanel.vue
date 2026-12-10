<script setup lang="ts">
import { ref } from 'vue'
import type { ProviderInfo, ProviderPayload } from '../api/types'
import { errorMessage } from '../api/client'
import { providerName } from '../lib/providers'
import { useUiStore } from '../stores/ui'
import { useWorkspaceStore } from '../stores/workspace'
import ConfirmDialog from './ConfirmDialog.vue'
import ProviderEditor from './ProviderEditor.vue'
import ProviderIcon from './ProviderIcon.vue'

const store = useWorkspaceStore()
const ui = useUiStore()

const creating = ref(false)
const listBody = ref<HTMLElement | null>(null)
const editing = ref<ProviderInfo | null>(null)
const saving = ref(false)
const activating = ref('')

const confirming = ref(false)
const pending = ref<ProviderInfo | null>(null)
const removing = ref(false)
const removeError = ref('')

function providerTitle(provider: ProviderInfo): string {
  return provider.name || providerName(provider.provider)
}

function openCreate(): void {
  editing.value = null
  creating.value = true
  if (listBody.value) listBody.value.scrollTop = 0
}

function openEdit(provider: ProviderInfo): void {
  editing.value = provider
  creating.value = false
}

async function selectProvider(provider: ProviderInfo): Promise<void> {
  const first = provider.models[0]
  if (!first || provider.id === store.activeProviderId) return
  activating.value = provider.id
  try {
    await store.activateModel(provider.id, first.id)
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    activating.value = ''
  }
}

function closeForm(): void {
  creating.value = false
  editing.value = null
}

async function save(payload: ProviderPayload): Promise<void> {
  saving.value = true
  try {
    await store.saveProvider(payload)
    closeForm()
    ui.showToast('供应商已保存')
  } catch (error) {
    ui.showToast(errorMessage(error), true)
  } finally {
    saving.value = false
  }
}

function remove(provider: ProviderInfo): void {
  pending.value = provider
  removeError.value = ''
  confirming.value = true
}

function cancelRemove(): void {
  if (removing.value) return
  confirming.value = false
  pending.value = null
  removeError.value = ''
}

/** 与删除对话一致：确认卡片里完成删除，结果也回显在卡片/列表上，不再弹顶部提示。 */
async function confirmRemove(): Promise<void> {
  const provider = pending.value
  if (!provider) return
  removing.value = true
  removeError.value = ''
  try {
    await store.deleteProvider(provider.id)
    confirming.value = false
    pending.value = null
  } catch (error) {
    removeError.value = errorMessage(error)
  } finally {
    removing.value = false
  }
}
</script>

<template>
  <section id="tab-models" class="settings-page" aria-label="供应商">
    <header class="settings-page-header">
      <div class="settings-page-heading">
        <h3>模型供应商</h3>
        <button type="button" class="btn-primary settings-page-action" :disabled="creating || saving" @click="openCreate">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3.2v9.6M3.2 8h9.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
          添加供应商
        </button>
      </div>
    </header>
    <div ref="listBody" class="settings-page-body provider-list">
      <div v-if="creating" class="model-form provider-form">
        <h4>新建供应商</h4>
        <ProviderEditor
          key="new"
          :initial="null"
          :busy="saving"
          submit-label="保存供应商"
          @submit="save"
          @cancel="closeForm"
        />
      </div>
      <div v-if="!creating && !store.providers.length" class="settings-page-empty">
        <h4>还没有供应商</h4>
        <p class="muted">添加供应商并配置模型后，即可发起对话。</p>
      </div>
      <article v-for="provider in store.providers" :key="provider.id">
        <div
          class="provider-card"
          :class="{ active: provider.id === store.activeProviderId }"
        >
          <header class="provider-heading">
            <ProviderIcon :provider="provider.provider" :size="34" />
            <div class="provider-main">
              <h4>{{ providerTitle(provider) }}</h4>
              <p v-if="providerTitle(provider) !== providerName(provider.provider)">{{ providerName(provider.provider) }}</p>
              <p v-if="provider.base_url" class="provider-url">{{ provider.base_url }}</p>
            </div>
            <span v-if="provider.id === store.activeProviderId" class="provider-current">当前供应商</span>
          </header>
          <footer class="provider-footer">
            <div class="provider-details">
              <span>{{ provider.models.length }} 个模型</span>
              <span>{{ provider.api_key_set ? (provider.api_key_hint || '已配置密钥') : '未配置密钥' }}</span>
              <span v-if="provider.id === store.activeProviderId && store.activeModel">
                当前模型 {{ store.activeModel.name || store.activeModel.model }}
              </span>
            </div>
            <div class="settings-page-actions">
              <button
                type="button"
                class="btn-mini"
                :disabled="!provider.models.length || provider.id === store.activeProviderId || activating === provider.id"
                @click="selectProvider(provider)"
              >{{ activating === provider.id ? '切换中…' : '选择' }}</button>
              <button type="button" class="btn-mini" @click="openEdit(provider)">编辑</button>
              <button type="button" class="btn-mini danger" @click="remove(provider)">删除</button>
            </div>
          </footer>
        </div>
        <div v-if="editing?.id === provider.id" class="model-form provider-form">
          <h4>编辑供应商</h4>
          <ProviderEditor
            :key="editing.id"
            :initial="editing"
            :busy="saving"
            submit-label="保存供应商"
            @submit="save"
            @cancel="closeForm"
          />
        </div>
      </article>
    </div>

    <ConfirmDialog
      :open="confirming"
      title="删除供应商"
      :message="pending
        ? `删除供应商「${providerTitle(pending)}」及其 ${pending.models.length} 个模型？此操作不可恢复。`
        : ''"
      :busy="removing"
      :error="removeError"
      @cancel="cancelRemove"
      @confirm="confirmRemove"
    />
  </section>
</template>

<style scoped>
.provider-list {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.provider-list > * { flex: none; }
.provider-card {
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--card);
}
.provider-card.active { border-color: var(--emerald); }
.provider-heading {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 12px 14px;
}
.provider-main {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}
.provider-main h4,
.provider-form h4 {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
}
.provider-main p { margin: 2px 0 0; font-size: 11px; color: var(--muted); }
.provider-url { font-family: var(--mono); }
.provider-current {
  flex: none;
  padding: 0 8px;
  border-radius: 999px;
  background: var(--mint);
  color: var(--ink);
  font-size: 11px;
}
.provider-footer {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  padding: 8px 14px;
  border-top: 1px solid var(--border-soft);
}
.provider-details {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 10px;
  color: var(--muted);
  font-size: 11px;
  overflow-wrap: anywhere;
}
.provider-footer .settings-page-actions { margin-inline-start: auto; }
.provider-form { margin: 0; }
article .provider-form { margin-top: 8px; }
.provider-form h4 { margin-bottom: 10px; }
</style>
