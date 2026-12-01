<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { RoleAttribute, RoleInfo } from '../api/roles'
import { useUiStore } from '../stores/ui'
import SettingsSheet from './SettingsSheet.vue'
import DiscardChangesDialog from './DiscardChangesDialog.vue'
import RoleAvatar from './RoleAvatar.vue'
import ChevronIcon from './ChevronIcon.vue'

type Mode = 'view' | 'create' | 'edit'

const props = defineProps<{ mode: Mode; role: RoleInfo | null; busy: boolean }>()
const emit = defineEmits<{
  (event: 'save', payload: { name: string; description: string; attributes: RoleAttribute[]; avatar: string }): void
  (event: 'close'): void
  (event: 'edit'): void
}>()

const ui = useUiStore()
const name = ref('')
const description = ref('')
const avatar = ref('')
const attributes = ref<RoleAttribute[]>([])
const baseline = ref('')
const discardOpen = ref(false)
const fileInput = ref<HTMLInputElement | null>(null)
const helperRow = ref(-1)
const helperTheme = ref(0)
const helperStyle = ref<Record<string, string>>({})

const THEMES: Array<{ title: string; keys: string[] }> = [
  {
    title: '基础信息',
    keys: ['性别', '年龄', '种族/物种', '出生地', '出生日期', '身高', '体重', '外貌特征', '说话方式'],
  },
  {
    title: '身份与社会关系',
    keys: ['职业', '家庭背景', '家庭成员', '人际关系', '社会地位与声望'],
  },
  {
    title: '性格与心理',
    keys: ['性格类型', '核心性格特征', '价值观与信念', '优点与缺点', '习惯', '弱点', '秘密', '道德底线/禁忌'],
  },
  {
    title: '背景',
    keys: ['关键事件', '教育背景', '履历', '处境'],
  },
  {
    title: '外观',
    keys: ['服装风格', '随身携带物', '主题色', '象征物'],
  },
  {
    title: '其他',
    keys: ['喜好', '厌恶', '语言习惯', '宗教信仰', '恋爱观/性取向'],
  },
]

function snapshot(): string {
  return JSON.stringify([name.value, description.value, avatar.value, attributes.value])
}

function load(role: RoleInfo | null): void {
  name.value = role?.name || ''
  description.value = role?.description || ''
  avatar.value = role?.avatar || ''
  attributes.value = (role?.attributes || []).map((item) => ({ key: item.key, value: item.value }))
  baseline.value = snapshot()
}

watch(
  () => [props.mode, props.role] as const,
  () => load(props.role),
  { immediate: true },
)

const dirty = computed(() => props.mode !== 'view' && snapshot() !== baseline.value)

function requestClose(): void {
  if (props.busy) return
  if (dirty.value) discardOpen.value = true
  else emit('close')
}

function addAttribute(): void {
  attributes.value.push({ key: '', value: '' })
}

function removeAttribute(index: number): void {
  attributes.value.splice(index, 1)
  helperRow.value = -1
}

function chooseKey(index: number, key: string): void {
  attributes.value[index].key = key
  helperRow.value = -1
}

function closeHelper(): void {
  helperRow.value = -1
}

/** Anchor a fixed-size panel to the key helper button; it never expands the form. */
function toggleHelper(index: number, event: MouseEvent): void {
  if (helperRow.value === index) {
    closeHelper()
    return
  }
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  const width = 340
  const height = 260
  const margin = 8
  const left = Math.min(Math.max(margin, rect.right - width), window.innerWidth - width - margin)
  let top = rect.bottom + 6
  if (top + height > window.innerHeight - margin) top = Math.max(margin, rect.top - height - 6)
  helperStyle.value = { left: `${left}px`, top: `${top}px` }
  helperRow.value = index
  helperTheme.value = 0
}

function onDocumentPointerDown(event: PointerEvent): void {
  if (event.button !== 0) return
  if (helperRow.value < 0) return
  const target = event.target as HTMLElement | null
  if (target?.closest('.role-helper, .role-key-helper')) return
  closeHelper()
}

function onViewportChange(): void {
  if (helperRow.value >= 0) closeHelper()
}

onMounted(() => {
  document.addEventListener('pointerdown', onDocumentPointerDown, true)
  window.addEventListener('resize', onViewportChange)
})
onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', onDocumentPointerDown, true)
  window.removeEventListener('resize', onViewportChange)
})

function pickAvatar(): void {
  fileInput.value?.click()
}

function onAvatarChange(event: Event): void {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  if (!['image/jpeg', 'image/png'].includes(file.type)) {
    ui.showToast('头像只支持 JPG / JPEG / PNG', true)
    return
  }
  if (file.size > 1_400_000) {
    ui.showToast('头像不能超过 1.4 MB', true)
    return
  }
  const reader = new FileReader()
  reader.onload = () => {
    avatar.value = String(reader.result || '')
  }
  reader.onerror = () => ui.showToast('读取头像失败', true)
  reader.readAsDataURL(file)
}

function submit(): void {
  if (props.busy) return
  const label = name.value.trim()
  if (!label) {
    ui.showToast('角色名不能为空', true)
    return
  }
  if (!description.value.trim()) {
    ui.showToast('角色说明不能为空', true)
    return
  }
  emit('save', {
    name: label,
    description: description.value,
    attributes: attributes.value
      .map((item) => ({ key: item.key.trim(), value: item.value.trim() }))
      .filter((item) => item.key),
    avatar: avatar.value,
  })
}
</script>

<template>
  <SettingsSheet
    :title="mode === 'view' ? '查看角色' : mode === 'create' ? '添加角色' : '编辑角色'"
    @close="requestClose"
  >
    <div class="role-form">
      <button
        type="button"
        class="role-avatar-button"
        :class="{ editable: mode !== 'view' }"
        :disabled="mode === 'view' || busy"
        aria-label="更换头像"
        @click="pickAvatar"
      >
        <RoleAvatar :avatar="avatar" :size="72" />
        <span v-if="mode !== 'view'" class="role-avatar-edit" aria-hidden="true">
          <svg viewBox="0 0 16 16"><path d="m3.2 12.8 7.4-7.4 1.8 1.8-7.4 7.4H3.2zM11.2 3.4l1.4 1.4" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </span>
      </button>
      <input ref="fileInput" class="role-file-input" type="file" accept="image/png,image/jpeg" @change="onAvatarChange" />

      <label class="field role-name-row">
        <span>姓名</span>
        <input v-if="mode !== 'view'" v-model="name" :disabled="busy" placeholder="角色名" />
        <span v-else class="role-static">{{ name }}</span>
      </label>

      <template v-if="mode !== 'view'">
        <button type="button" class="row-add" :disabled="busy" @click="addAttribute">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3.2v9.6M3.2 8h9.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
          添加信息
        </button>
        <div v-for="(item, index) in attributes" :key="index" class="role-attribute">
          <div class="role-attribute-inputs">
            <div class="role-key-box">
              <input v-model="item.key" :disabled="busy" placeholder="信息名" />
              <button type="button" class="role-key-helper" :disabled="busy" aria-label="选择辅助信息" @click.stop="toggleHelper(index, $event)">
                <ChevronIcon direction="down" />
              </button>
            </div>
            <input v-model="item.value" :disabled="busy" placeholder="内容" />
            <button type="button" class="row-icon row-remove" :disabled="busy" aria-label="删除信息" @click="removeAttribute(index)">
              <svg viewBox="0 0 16 16"><path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
            </button>
          </div>
        </div>
      </template>

      <div v-else-if="attributes.length" class="role-attributes-view">
        <div v-for="(item, index) in attributes" :key="index" class="role-attr-line">
          <span class="role-attr-key">{{ item.key }}</span>
          <span class="role-attr-value">{{ item.value }}</span>
        </div>
      </div>

      <label class="field role-description-row">
        <span>角色说明</span>
        <textarea v-if="mode !== 'view'" v-model="description" :disabled="busy" rows="5" placeholder="角色的背景、性格与说话方式"></textarea>
        <pre v-else class="role-static role-description-view">{{ description }}</pre>
      </label>
    </div>

    <template #footer>
      <button v-if="mode === 'view'" type="button" class="btn-mini" :disabled="busy" @click="emit('edit')">编辑</button>
      <button v-else type="button" class="btn-mini" :disabled="busy" @click="submit">{{ busy ? '保存中…' : '保存' }}</button>
    </template>
  </SettingsSheet>
  <DiscardChangesDialog :open="discardOpen" @cancel="discardOpen = false" @discard="emit('close')" />
  <Teleport to="body">
    <div v-if="helperRow >= 0" class="role-helper" :style="helperStyle" @click.stop>
      <div class="role-helper-themes">
        <button
          v-for="(theme, themeIndex) in THEMES"
          :key="theme.title"
          type="button"
          :class="{ active: helperTheme === themeIndex }"
          @mouseenter="helperTheme = themeIndex"
          @click="helperTheme = themeIndex"
        >
          {{ theme.title }}
        </button>
      </div>
      <div class="role-helper-keys">
        <button v-for="key in THEMES[helperTheme].keys" :key="key" type="button" @click="chooseKey(helperRow, key)">
          {{ key }}
        </button>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.role-form {
  display: flex;
  flex-direction: column;
  gap: 10px;
  height: min(560px, 62vh);
  min-height: 320px;
  overflow-y: auto;
  padding-right: 2px;
}
.role-avatar-button {
  position: relative;
  align-self: center;
  width: 72px;
  height: 72px;
  padding: 0;
  border: 0;
  background: transparent;
  border-radius: 50%;
}
.role-avatar-button.editable { cursor: pointer; }
.role-avatar-button:disabled { cursor: default; }
.role-avatar-edit {
  position: absolute;
  right: 2px;
  bottom: 2px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  border-radius: 50%;
  border: 1px solid var(--border);
  background: var(--card);
  color: var(--muted);
}
.role-avatar-edit svg { width: 13px; height: 13px; }
.role-file-input { display: none; }
.field { display: flex; flex-direction: column; gap: 4px; font-size: 11px; color: var(--muted); }
.field input, .field textarea, .role-static {
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--card);
  color: var(--ink);
  font: inherit;
  font-size: 12.5px;
  padding: 7px 10px;
}
.field textarea { resize: vertical; line-height: 1.7; min-height: 96px; }
.field input:focus, .field textarea:focus { outline: none; border-color: var(--accent-focus); box-shadow: 0 0 0 3px rgba(220, 239, 227, 0.7); }
.role-static { overflow-wrap: anywhere; }
.role-description-view { margin: 0; white-space: pre-wrap; font-family: inherit; }
.row-add {
  width: fit-content;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 8px;
  border: 1px dashed var(--border);
  border-radius: 4px;
  background: transparent;
  color: var(--muted);
  font-size: 10.5px;
}
.row-add svg { width: 12px; height: 12px; }
.row-add:hover:not(:disabled) { border-color: var(--accent-border); color: var(--emerald); background: var(--surface-tint); }
.role-attribute { display: flex; flex-direction: column; gap: 6px; }
.role-attribute-inputs { display: grid; grid-template-columns: minmax(120px, 1fr) minmax(0, 1.4fr) 26px; gap: 6px; align-items: center; }
.role-attribute-inputs input { padding: 6px 8px; border: 1px solid var(--border); border-radius: 4px; background: var(--card); color: var(--ink); font: inherit; font-size: 12px; }
.role-key-box { position: relative; display: flex; }
.role-key-box input { flex: 1; min-width: 0; padding-right: 26px; }
.role-key-helper {
  position: absolute;
  right: 0;
  top: 0;
  bottom: 0;
  width: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: 0;
  border-left: 1px solid var(--border);
  background: transparent;
  color: var(--soft);
}
.role-key-helper:hover { color: var(--emerald); }
.row-icon { width: 26px; height: 26px; display: inline-grid; place-items: center; border: 1px solid var(--border); border-radius: 4px; background: var(--card); color: var(--muted); }
.row-icon svg { width: 12px; height: 12px; }
.row-icon.row-remove:hover { border-color: var(--danger-border); color: var(--danger); background: var(--danger-bg); }
.role-helper {
  position: fixed;
  z-index: 90;
  width: 340px;
  height: 260px;
  display: grid;
  grid-template-columns: 150px minmax(0, 1fr);
  gap: 8px;
  padding: 8px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--paper);
  box-shadow: var(--shadow);
  overflow: hidden;
}
.role-helper-themes, .role-helper-keys {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-height: 0;
  overflow: auto;
}
.role-helper-themes button, .role-helper-keys button {
  text-align: left;
  padding: 4px 7px;
  border: 0;
  border-radius: 3px;
  background: transparent;
  color: var(--muted);
  font-size: 11px;
}
.role-helper-themes button.active, .role-helper-themes button:hover { background: var(--card); color: var(--ink); }
.role-helper-keys button:hover { background: var(--card); color: var(--emerald); }
.role-attributes-view { display: flex; flex-direction: column; gap: 4px; }
.role-attr-line { display: grid; grid-template-columns: 120px minmax(0, 1fr); gap: 10px; font-size: 12px; }
.role-attr-key { color: var(--muted); }
.role-attr-value { color: var(--ink); overflow-wrap: anywhere; }
</style>
