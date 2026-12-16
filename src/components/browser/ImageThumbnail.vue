<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ImageOff, Star } from 'lucide-vue-next'
import type { ImageGroup } from '../../types/image'
import { cn } from '../../lib/utils'

const props = defineProps<{
  image: ImageGroup
  thumbnailUrl: string | null
  selected: boolean
  size?: 'normal' | 'large'
  /// 大图胶片条展开多文件组时的单项格式标签（如 JPG / RAF / TIF）
  variantLabel?: string | null
  /// 展开单项的完整文件名提示（如 DSCF4021.raf）
  variantTitle?: string | null
  /// 展开分组中的位置，用于连接成连续胶囊轨道
  groupPos?: 'start' | 'middle' | 'end' | null
  /// 胶片条未展开的多文件组提示（右侧极细叠层边线，无文字拥挤感）
  stackedHint?: boolean
}>()

// 允许透传 data-index 等属性到根元素
defineOptions({ inheritAttrs: true })

const emit = defineEmits<{
  click: [e: MouseEvent]
  dblclick: [e: MouseEvent]
}>()

const imgError = ref(false)
watch(() => props.thumbnailUrl, () => {
  imgError.value = false
})

/// 仅在网格大卡片（large）上显示右上角 HDR / 格式徽标；大图底部胶片条保持画面纯净
const showTopBadges = computed(() => props.size === 'large')

const formatBadge = computed<string | null>(() => {
  if (!showTopBadges.value) return null
  const paths = props.image.allPaths?.length
    ? props.image.allPaths
    : [props.image.jpgPath, props.image.rawPath].filter((p): p is string => !!p)
  const exts = new Set<string>()
  for (const p of paths) {
    const ext = p.split('.').pop()?.toUpperCase()
    if (!ext) continue
    exts.add(ext === 'JPEG' ? 'JPG' : ext === 'TIFF' ? 'TIF' : ext)
  }
  const list = Array.from(exts)
  if (list.length === 0) return null
  if (list.length === 1 && list[0] === 'JPG') return null
  return list.slice(0, 2).join('+')
})

const isInExpandedGroup = computed(() => props.groupPos != null)
const showRatingBadge = computed(() => {
  if (!props.image.exifInfo?.rating || props.image.exifInfo.rating <= 0) return false
  // 展开组内只在首张展示星标，避免同组右侧展开的文件重复堆叠星星
  return !props.groupPos || props.groupPos === 'start'
})

const displayLabel = computed(() => props.variantLabel || props.image.baseName)
const labelTitle = computed(() => props.variantTitle || props.image.baseName)
</script>

<template>
  <div
    role="gridcell"
    :aria-selected="selected"
    :class="cn(
      'image-thumbnail',
      selected && 'selected',
      size === 'large' && 'image-thumbnail--large',
      isInExpandedGroup && 'image-thumbnail--grouped',
      groupPos && `image-thumbnail--group-${groupPos}`,
      stackedHint && 'image-thumbnail--stacked'
    )"
    @click="(e) => emit('click', e)"
    @dblclick="(e) => emit('dblclick', e)"
  >
    <div class="thumb-frame">
      <div class="thumb-container">
        <img
          v-if="thumbnailUrl && !imgError"
          :key="size === 'large' ? 'thumb' : thumbnailUrl"
          :src="thumbnailUrl"
          :alt="labelTitle"
          class="thumb-img"
          :loading="size === 'large' ? 'lazy' : 'eager'"
          :decoding="size === 'large' ? 'async' : 'sync'"
          draggable="false"
          @error="imgError = true"
        />
        <div v-else class="thumb-placeholder">
          <ImageOff class="h-7 w-7 opacity-40" aria-hidden="true" />
        </div>

        <!-- 右上角语义徽标：仅网格大卡片显示，胶片条不显示避免拥挤 -->
        <div v-if="showTopBadges && (image.isHdr || formatBadge)" class="badge-stack">
          <span v-if="image.isHdr" class="hdr-badge">HDR</span>
          <span v-if="formatBadge" class="format-badge">{{ formatBadge }}</span>
        </div>

        <!-- 左下角高对比暗底评分胶囊 -->
        <div
          v-if="showRatingBadge"
          class="rating-badge"
          :aria-label="`评分 ${image.exifInfo?.rating} 星`"
        >
          <Star
            v-for="i in 5"
            :key="i"
            :class="cn(
              'rating-star',
              i <= (image.exifInfo?.rating || 0) ? 'rating-star--filled' : 'rating-star--empty'
            )"
            aria-hidden="true"
          />
        </div>
      </div>
      <!-- 胶片条未展开的多文件组极细叠层边线提示 -->
      <span v-if="stackedHint && size !== 'large'" class="stack-edge" aria-hidden="true" />
    </div>

    <div
      class="thumb-label"
      :class="variantLabel && 'thumb-label--variant'"
      :title="labelTitle"
    >
      {{ displayLabel }}
    </div>
  </div>
</template>

<style scoped>
.image-thumbnail {
  display: flex;
  flex-direction: column;
  align-items: center;
  cursor: pointer;
  padding: var(--spacing-xs);
  border-radius: var(--radius-md);
  transition: background var(--transition-fast), border-color var(--transition-fast);
  border: 2px solid transparent;
}

.image-thumbnail:hover {
  background: var(--accent);
}

.image-thumbnail.selected {
  background: var(--selection-soft);
  border-color: var(--selection-accent);
}

/* 大图胶片条内展开的多文件分组胶囊：把同一张图的 JPG / RAW / TIF 视觉连成一体 */
.image-thumbnail--grouped {
  border: none;
  border-top: 1px solid var(--border-strong);
  border-bottom: 1px solid var(--border-strong);
  border-radius: 0;
  padding: 5px 5px 4px;
  background: var(--surface-elevated);
}

.image-thumbnail--group-start {
  border-left: 1px solid var(--border-strong);
  border-top-left-radius: var(--radius-md);
  border-bottom-left-radius: var(--radius-md);
  padding-left: 6px;
}

.image-thumbnail--group-end {
  border-right: 1px solid var(--border-strong);
  border-top-right-radius: var(--radius-md);
  border-bottom-right-radius: var(--radius-md);
  padding-right: 6px;
}

.image-thumbnail--grouped:hover {
  background: var(--accent);
}

.image-thumbnail--grouped.selected {
  background: var(--selection-soft);
  border-color: var(--border-strong);
}

.image-thumbnail--grouped .thumb-container {
  border: 2px solid transparent;
  transition: border-color var(--transition-fast);
}

.image-thumbnail--grouped.selected .thumb-container {
  border-color: var(--selection-accent);
}

.thumb-frame {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
}

.thumb-container {
  position: relative;
  width: var(--thumbnail-size);
  height: var(--thumbnail-size);
  border-radius: var(--radius-sm);
  overflow: hidden;
  background: var(--surface-tile);
  flex-shrink: 0;
}

/* 胶片条折叠态多文件叠层微边线：位于缩略图外侧，不遮挡照片本身 */
.stack-edge {
  position: absolute;
  right: 1px;
  top: 7px;
  bottom: 7px;
  width: 2.5px;
  border-radius: 0 2px 2px 0;
  background: var(--muted-foreground);
  opacity: 0.45;
  pointer-events: none;
}

.thumb-img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}

.thumb-placeholder {
  width: 100%;
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--surface-tile);
  color: var(--muted-foreground);
}

.badge-stack {
  position: absolute;
  top: 6px;
  right: 6px;
  display: flex;
  align-items: center;
  gap: 4px;
  pointer-events: none;
}

.hdr-badge {
  display: inline-flex;
  align-items: center;
  height: 18px;
  padding: 0 6px;
  border-radius: 4px;
  background: var(--color-hdr-bg);
  color: var(--color-hdr-text);
  font-size: 10px;
  font-weight: var(--font-weight-bold);
  letter-spacing: 0.04em;
  line-height: 1;
}

.format-badge {
  display: inline-flex;
  align-items: center;
  height: 18px;
  padding: 0 6px;
  border-radius: 4px;
  background: var(--color-pill-dark);
  border: 1px solid var(--color-pill-dark-border);
  color: #f4f4f5;
  font-size: 10px;
  font-weight: var(--font-weight-semibold);
  letter-spacing: 0.03em;
  line-height: 1;
}

.thumb-label {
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

.thumb-label--variant {
  letter-spacing: 0.05em;
  font-size: 10.5px;
  font-weight: var(--font-weight-semibold);
}

.image-thumbnail--grouped.selected .thumb-label--variant {
  color: var(--selection-accent);
}

.image-thumbnail--large .thumb-label {
  font-size: var(--font-size-xs);
  width: min(100%, var(--thumbnail-size-large));
}

.image-thumbnail.selected .thumb-label {
  color: var(--foreground);
  font-weight: var(--font-weight-semibold);
}

.image-thumbnail--large .thumb-container {
  width: min(100%, var(--thumbnail-size-large));
  height: auto;
  aspect-ratio: 1 / 1;
}

/* 固定深色高对比胶囊，避免深色模式白雾低对比问题 */
.rating-badge {
  position: absolute;
  bottom: 4px;
  left: 4px;
  display: flex;
  align-items: center;
  gap: 1px;
  padding: 2px 4px;
  background: var(--color-pill-dark);
  border-radius: 4px;
  pointer-events: none;
}

.rating-star {
  width: 9px;
  height: 9px;
  flex-shrink: 0;
}

.rating-star--filled {
  fill: var(--color-star);
  color: var(--color-star);
}

.rating-star--empty {
  fill: none;
  color: var(--color-star-empty);
}

.image-thumbnail--large .rating-star {
  width: 12px;
  height: 12px;
}

.image-thumbnail--large .rating-badge {
  bottom: 6px;
  left: 6px;
  padding: 2px 5px;
  gap: 1.5px;
}
</style>
