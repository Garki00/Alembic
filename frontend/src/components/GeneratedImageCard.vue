<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { api, errorMessage } from '../api/client'
import type { GeneratedImage } from '../types/chat'
import ImageLightbox from './ImageLightbox.vue'

const props = defineProps<{ image: GeneratedImage }>()

const src = ref('')
const loaded = ref(false)
const error = ref('')
const previewOpen = ref(false)
const frameStyle = ref<Record<string, string>>({})

const pending = computed(() => props.image.status === 'pending')
const fileName = computed(() => props.image.path.split('/').pop() || 'image.png')

async function loadImage(): Promise<void> {
  if (!props.image.path || src.value) return
  try {
    const file = await api<{ content: string }>(
      `/api/workspace/file?path=${encodeURIComponent(props.image.path)}`,
    )
    src.value = file.content
  } catch (err) {
    error.value = errorMessage(err)
  }
}

function onLoad(event: Event): void {
  const image = event.target as HTMLImageElement
  loaded.value = true
  if (image.naturalWidth > 0 && image.naturalHeight > 0) {
    // Match the frame to the real aspect ratio so the rounded border hugs the
    // image instead of leaving a letterboxed background around it.
    frameStyle.value = {
      aspectRatio: `${image.naturalWidth} / ${image.naturalHeight}`,
    }
  }
}

function openPreview(): void {
  if (src.value) previewOpen.value = true
}

onMounted(loadImage)
watch(() => props.image.path, loadImage)
</script>

<template>
  <figure class="generated-image" :class="{ pending }">
    <div class="generated-image-frame" :style="frameStyle">
      <div
        class="generated-image-skeleton"
        :class="{ idle: !pending, hidden: loaded }"
        aria-hidden="true"
      ></div>
      <img
        v-if="src"
        class="generated-image-preview"
        :class="{ visible: loaded }"
        :src="src"
        :alt="image.prompt || fileName"
        @load="onLoad"
        @click="openPreview"
      />
      <span v-if="error" class="generated-image-state">{{ error }}</span>
    </div>
    <figcaption v-if="image.path">{{ image.path }}</figcaption>
    <ImageLightbox
      v-if="previewOpen"
      :src="src"
      :name="fileName"
      actions
      @close="previewOpen = false"
    />
  </figure>
</template>
