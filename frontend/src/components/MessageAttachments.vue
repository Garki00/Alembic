<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { api } from '../api/client'
import type { UserAttachment } from '../types/chat'
import ImageLightbox from './ImageLightbox.vue'

const props = defineProps<{ attachments: UserAttachment[] }>()

const sources = ref<Record<string, string>>({})
const failed = ref<Record<string, boolean>>({})
const previewOpen = ref(false)
const previewSrc = ref('')
const previewName = ref('')

const imageAttachments = computed(() =>
  props.attachments.filter((file) => file.kind === 'image'),
)
const fileAttachments = computed(() =>
  props.attachments.filter((file) => file.kind !== 'image'),
)

async function load(file: UserAttachment): Promise<void> {
  if (sources.value[file.path] || failed.value[file.path]) return
  try {
    const data = await api<{ content: string }>(
      `/api/workspace/file?path=${encodeURIComponent(file.path)}`,
    )
    sources.value[file.path] = data.content
  } catch {
    failed.value[file.path] = true
  }
}

function openPreview(file: UserAttachment): void {
  const src = sources.value[file.path]
  if (!src) return
  previewSrc.value = src
  previewName.value = file.name
  previewOpen.value = true
}

onMounted(() => {
  for (const file of imageAttachments.value) void load(file)
})
</script>

<template>
  <div v-if="attachments.length" class="message-attachments">
    <div v-if="imageAttachments.length" class="message-attachment-row">
      <button
        v-for="file in imageAttachments"
        :key="file.path"
        type="button"
        class="message-attachment message-attachment-image"
        :title="file.name"
        @click="openPreview(file)"
      >
        <img
          v-if="sources[file.path] && !failed[file.path]"
          class="message-attachment-thumb"
          :src="sources[file.path]"
          :alt="file.name"
        />
        <svg v-else class="message-attachment-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path
            d="M4 1.75h4.5L12 5.25v9H4z"
            fill="none"
            stroke="currentColor"
            stroke-width="1.2"
            stroke-linejoin="round"
          />
          <path d="M8.5 1.75v3.5H12" fill="none" stroke="currentColor" stroke-width="1.2" />
        </svg>
        <span class="message-attachment-name">{{ file.name }}</span>
      </button>
    </div>
    <div v-if="fileAttachments.length" class="message-attachment-row">
      <span
        v-for="file in fileAttachments"
        :key="file.path"
        class="message-attachment message-attachment-file"
        :title="file.name"
      >
        <svg class="message-attachment-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path
            d="M4 1.75h4.5L12 5.25v9H4z"
            fill="none"
            stroke="currentColor"
            stroke-width="1.2"
            stroke-linejoin="round"
          />
          <path d="M8.5 1.75v3.5H12" fill="none" stroke="currentColor" stroke-width="1.2" />
        </svg>
        <span class="message-attachment-name">{{ file.name }}</span>
      </span>
    </div>
    <ImageLightbox
      v-if="previewOpen"
      :src="previewSrc"
      :name="previewName"
      @close="previewOpen = false"
    />
  </div>
</template>
