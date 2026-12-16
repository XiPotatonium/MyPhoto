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
    :class="cn(
      'folder-thumbnail',
      size === 'large' ? 'folder-thumbnail--large' : 'folder-thumbnail--strip'
    )"
    :title="title"
    @mousedown.stop="() => {}"
    @click.stop="() => {}"
    @dblclick.stop="(e) => emit('dblclick', e)"
  >
    <div class="folder-stage">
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
        <div class="folder-scrim" aria-hidden="true" />
        <div class="folder-badge tabular-nums">
          <FolderClosed class="folder-badge-icon" aria-hidden="true" />
          <span>{{ folder.photoCount }}</span>
        </div>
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
  cursor: pointer;
  border: none;
  background: transparent;
}

/* ============================================
   GRID MODE — 与无裁剪图片行基线严格对齐
   ============================================ */
.folder-thumbnail--large {
  width: 100%;
  padding: 4px;
}

.folder-thumbnail--large .folder-stage {
  width: 100%;
  height: var(--thumbnail-stage-height);
  display: flex;
  align-items: center;
  justify-content: center;
}

.folder-thumbnail--large .folder-card {
  position: relative;
  width: min(100%, var(--thumbnail-size-large));
  height: 100%;
  border-radius: 6px;
  overflow: hidden;
  background: var(--surface-tile);
  border: 1.5px solid var(--border);
  box-shadow: var(--photo-shadow);
  transition: transform 180ms var(--ease-out-expo), border-color 140ms ease;
}

.folder-thumbnail--large:hover .folder-card {
  transform: translateY(-2px) scale(1.012);
  border-color: var(--border-strong);
}

.folder-thumbnail--large:active .folder-card {
  transform: scale(0.985);
}

.folder-thumbnail--large .folder-label {
  margin-top: 8px;
  height: 18px;
  line-height: 18px;
  width: 100%;
  font-size: 12.5px;
  color: var(--muted-foreground);
  text-align: center;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: var(--font-weight-medium);
  transition: color var(--transition-fast);
}

.folder-thumbnail--large:hover .folder-label {
  color: var(--foreground);
}

/* ============================================
   STRIP MODE — 与 98px 胶片条缩略图对齐
   ============================================ */
.folder-thumbnail--strip {
  width: 98px;
  padding: 5px 5px 4px;
  flex-shrink: 0;
  transition: transform 120ms var(--ease-out-expo);
}

.folder-thumbnail--strip:active {
  transform: scale(0.96);
}

.folder-thumbnail--strip .folder-stage {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
}

.folder-thumbnail--strip .folder-card {
  position: relative;
  width: var(--thumbnail-strip-width);
  height: var(--thumbnail-strip-height);
  border-radius: 5px;
  overflow: hidden;
  background: var(--surface-tile);
  border: 1.5px solid var(--border);
  opacity: 0.82;
}

.folder-thumbnail--strip:hover .folder-card {
  opacity: 1;
  border-color: var(--border-strong);
}

.folder-thumbnail--strip .folder-label {
  margin-top: 5px;
  height: 16px;
  line-height: 16px;
  width: var(--thumbnail-strip-width);
  font-size: 11px;
  color: var(--muted-foreground);
  text-align: center;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: var(--font-weight-medium);
}

.folder-thumbnail--strip:hover .folder-label {
  color: var(--foreground);
}

/* ============================================
   SHARED CARD ELEMENTS
   ============================================ */
.folder-photo {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
  transition: filter var(--transition-fast);
}

.folder-thumbnail:hover .folder-photo {
  filter: brightness(1.05);
}

.folder-scrim {
  position: absolute;
  inset: 0;
  background: linear-gradient(to top, rgb(14 13 12 / 0.56) 0%, transparent 48%);
  pointer-events: none;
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
  width: 34%;
  height: 34%;
  max-width: 48px;
  max-height: 48px;
  opacity: 0.36;
}

.folder-badge {
  position: absolute;
  bottom: 6px;
  left: 6px;
  z-index: 1;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 21px;
  padding: 0 7px;
  border: 1px solid var(--color-pill-dark-border);
  border-radius: 5px;
  background: rgb(14 13 12 / 0.78);
  color: rgb(244 239 230 / 0.94);
  font-family: var(--font-mono);
  font-size: 11.5px;
  font-weight: var(--font-weight-semibold);
  line-height: 1;
  pointer-events: none;
  transition: border-color var(--transition-fast), color var(--transition-fast);
}

.folder-badge-icon {
  width: 12px;
  height: 12px;
  flex-shrink: 0;
  transition: color var(--transition-fast);
}

.folder-thumbnail:hover .folder-badge-icon {
  color: var(--selection-accent);
}

.folder-thumbnail--strip .folder-badge {
  bottom: 4px;
  left: 4px;
  height: 18px;
  padding: 0 5px;
  font-size: 10.5px;
}

.folder-thumbnail--strip .folder-badge-icon {
  width: 10.5px;
  height: 10.5px;
}
</style>
