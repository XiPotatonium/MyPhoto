<script setup lang="ts">
import { computed } from 'vue'
import { Loader2 } from 'lucide-vue-next'

const props = defineProps<{
  hasFolder: boolean
  folderCount: number
  imageCount: number
  selectedCount: number
  activeImageName: string | null
  exifLoading: boolean
}>()

const summaryText = computed(() => {
  if (!props.hasFolder) return '未打开目录'
  const parts: string[] = []
  if (props.folderCount > 0) parts.push(`${props.folderCount} 个文件夹`)
  parts.push(`${props.imageCount} 张照片`)
  return parts.join(' · ')
})

const selectionText = computed(() => {
  if (props.selectedCount <= 0) return ''
  if (props.selectedCount === 1 && props.activeImageName) {
    return `已选 1 项（${props.activeImageName}）`
  }
  return `已选 ${props.selectedCount} 项`
})
</script>

<template>
  <footer class="status-bar" role="status" aria-live="polite">
    <div class="status-left tabular-nums">
      <span>{{ summaryText }}</span>
      <span v-if="selectionText" class="status-sep" aria-hidden="true">·</span>
      <span v-if="selectionText" class="status-selection">{{ selectionText }}</span>
    </div>

    <div class="status-right tabular-nums">
      <span v-if="exifLoading && imageCount > 0" class="status-exif-loading">
        <Loader2 class="h-3 w-3 animate-spin" aria-hidden="true" />
        <span>EXIF 索引中…</span>
      </span>
      <span class="status-hint">0–5 评分 · I 信息 · 右键菜单</span>
    </div>
  </footer>
</template>

<style scoped>
.status-bar {
  flex: 0 0 var(--statusbar-height);
  height: var(--statusbar-height);
  padding: 0 14px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  background: var(--surface-chrome);
  border-top: 1px solid var(--border);
  color: var(--muted-foreground);
  font-size: 12px;
  user-select: none;
}

.status-left,
.status-right {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  white-space: nowrap;
}

.status-left {
  overflow: hidden;
  text-overflow: ellipsis;
}

.status-sep {
  opacity: 0.5;
}

.status-selection {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--foreground);
  font-weight: var(--font-weight-medium);
  overflow: hidden;
  text-overflow: ellipsis;
}

.status-exif-loading {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--selection-accent);
}

.status-hint {
  color: var(--fg-dim);
}

@media (max-width: 640px) {
  .status-hint {
    display: none;
  }
}
</style>
