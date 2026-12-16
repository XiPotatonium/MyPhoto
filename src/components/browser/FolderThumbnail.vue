<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { FolderClosed } from 'lucide-vue-next'
import type { FolderItem } from '../../types/folder'
import { cn } from '../../lib/utils'

const props = defineProps<{
  folder: FolderItem
  thumbnailUrl: string | null
  size?: 'normal' | 'large'
}>()

// 文件夹不参与选中与框选，不要透传 data-index
defineOptions({ inheritAttrs: false })

const emit = defineEmits<{
  dblclick: [e: MouseEvent]
}>()

const imgError = ref(false)
watch(() => props.thumbnailUrl, () => {
  imgError.value = false
})

const title = computed(() => `${props.folder.name} · ${props.folder.photoCount} 张照片`)
</script>

<template>
  <div
    :class="cn('folder-thumbnail', size === 'large' && 'folder-thumbnail--large')"
    :title="title"
    @mousedown.stop="() => {}"
    @click.stop="() => {}"
    @dblclick.stop="(e) => emit('dblclick', e)"
  >
    <div class="folder-card">
      <img
        v-if="thumbnailUrl && !imgError"
        :src="thumbnailUrl"
        :alt="folder.name"
        class="folder-photo"
        loading="lazy"
        decoding="async"
        draggable="false"
        @error="imgError = true"
      />
      <div v-else class="folder-empty">
        <FolderClosed class="folder-empty-icon" aria-hidden="true" />
      </div>
      <div class="folder-badge tabular-nums">
        <FolderClosed class="folder-badge-icon" aria-hidden="true" />
        <span>{{ folder.photoCount }}</span>
      </div>
    </div>
    <div class="folder-label" :title="folder.name">{{ folder.name }}</div>
  </div>
</template>

<style scoped>
.folder-thumbnail {
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: var(--spacing-xs);
  border: 2px solid transparent;
  border-radius: var(--radius-md);
  cursor: pointer;
  transition: background var(--transition-fast);
}

.folder-thumbnail:hover {
  background: var(--accent);
}

.folder-thumbnail:hover .folder-photo {
  filter: brightness(1.06);
}

.folder-card {
  position: relative;
  width: var(--thumbnail-size);
  height: var(--thumbnail-size);
  border-radius: var(--radius-sm);
  overflow: hidden;
  background: var(--surface-tile);
  border: 1px solid var(--border);
  box-shadow: var(--shadow-xs);
}

.folder-photo {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
  transition: filter var(--transition-fast);
}

.folder-empty {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--surface-tile);
  color: var(--muted-foreground);
}

.folder-empty-icon {
  width: 40%;
  height: 40%;
  max-width: 64px;
  max-height: 64px;
  stroke-width: 1.25;
  opacity: 0.38;
}

.folder-badge {
  position: absolute;
  top: 4px;
  left: 4px;
  z-index: 1;
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 20px;
  padding: 0 7px;
  border: 1px solid var(--color-pill-dark-border);
  border-radius: 999px;
  background: var(--color-pill-dark);
  color: #f4f4f5;
  font-size: 10.5px;
  font-weight: var(--font-weight-semibold);
  line-height: 1;
  pointer-events: none;
  transition: background var(--transition-fast), border-color var(--transition-fast);
}

.folder-badge-icon {
  width: 12px;
  height: 12px;
  flex-shrink: 0;
}

.folder-thumbnail:hover .folder-badge {
  background: var(--selection-accent);
  border-color: var(--selection-accent);
  color: #ffffff;
}

.folder-label {
  margin-top: var(--spacing-xs);
  font-size: 11px;
  color: var(--muted-foreground);
  text-align: center;
  width: var(--thumbnail-size);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: var(--font-weight-medium);
}

.folder-thumbnail--large .folder-card {
  width: min(100%, var(--thumbnail-size-large));
  height: auto;
  aspect-ratio: 1 / 1;
}

.folder-thumbnail--large .folder-label {
  font-size: var(--font-size-xs);
  width: min(100%, var(--thumbnail-size-large));
}

.folder-thumbnail--large .folder-badge {
  top: 7px;
  left: 7px;
  height: 22px;
  padding: 0 8px;
  font-size: 11px;
}

.folder-thumbnail--large .folder-badge-icon {
  width: 13px;
  height: 13px;
}
</style>
