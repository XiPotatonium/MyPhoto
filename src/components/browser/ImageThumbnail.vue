<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ImageOff, SlidersHorizontal, Star } from 'lucide-vue-next'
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
  /// 展开分组中的位置，用于连接成连续平整托盘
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

const isEdited = computed(() => (props.image.editedPaths?.length ?? 0) > 0)

const formatBadge = computed<string | null>(() => {
  if (!showTopBadges.value) return null
  const paths = props.image.allPaths?.length
    ? props.image.allPaths
    : [props.image.jpgPath, props.image.rawPath].filter((p): p is string => !!p)
  const exts = new Set<string>()
  for (const p of paths) {
    const ext = p.split('.').pop()?.toUpperCase()
    if (!ext) continue
    exts.add(ext === 'JPEG' ? 'JPG' : ext === 'TIFF' ? 'TIF' : ext === 'FFF' ? '3F' : ext)
  }
  const list = Array.from(exts)
  if (list.length === 0) return null
  if (list.length === 1 && list[0] === 'JPG') return null
  return list.slice(0, 2).join('+')
})

const isInExpandedGroup = computed(() => props.groupPos != null)
const hasValidImage = computed(() => !!props.thumbnailUrl && !imgError.value)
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
      size === 'large' ? 'image-thumbnail--large' : 'image-thumbnail--strip',
      isInExpandedGroup && 'image-thumbnail--grouped',
      groupPos && `image-thumbnail--group-${groupPos}`,
      stackedHint && 'image-thumbnail--stacked'
    )"
    @click="(e) => emit('click', e)"
    @dblclick="(e) => emit('dblclick', e)"
  >
    <div class="thumb-frame">
      <div
        :key="size === 'large' ? 'frame' : (thumbnailUrl ?? image.baseName)"
        class="thumb-container"
        :class="!hasValidImage && 'thumb-container--placeholder'"
      >
        <img
          v-if="hasValidImage"
          :src="thumbnailUrl!"
          :alt="labelTitle"
          class="thumb-img"
          :loading="size === 'large' ? 'lazy' : 'eager'"
          :decoding="size === 'large' ? 'async' : 'sync'"
          draggable="false"
          @error="imgError = true"
        />
        <div v-else class="thumb-placeholder">
          <ImageOff class="h-6 w-6 opacity-35" aria-hidden="true" />
        </div>

        <!-- 右上角语义徽标：紧贴照片本身右上角，仅网格大卡片显示 -->
        <div v-if="showTopBadges && (isEdited || image.isHdr || formatBadge)" class="badge-stack">
          <span v-if="isEdited" class="edited-badge" title="已保存非破坏调色参数">
            <SlidersHorizontal class="h-2.5 w-2.5" aria-hidden="true" />
          </span>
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
  border: none;
  background: transparent;
}

/* ============================================
   GRID MODE — 完整无裁剪无灰盒（Frameless Contain）
   照片按原始横竖比例呈现，选中框、阴影、徽标紧贴照片本身边缘
   ============================================ */
.image-thumbnail--large {
  width: 100%;
  padding: 4px;
}

.image-thumbnail--large .thumb-frame {
  position: relative;
  width: 100%;
  height: var(--thumbnail-stage-height);
  container-type: inline-size;
  display: flex;
  align-items: center;
  justify-content: center;
}

.image-thumbnail--large .thumb-container {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 6px;
  overflow: hidden;
  background: transparent;
  border: 1.5px solid var(--border);
  box-shadow: var(--photo-shadow);
  transition: transform 180ms var(--ease-out-expo), border-color 140ms ease;
}

.image-thumbnail--large .thumb-container--placeholder {
  width: min(100cqi, calc(var(--thumbnail-stage-height) * 1.333));
  height: var(--thumbnail-stage-height);
  background: var(--surface-tile);
}

.image-thumbnail--large .thumb-img {
  display: block;
  max-width: calc(100cqi - 3px);
  max-height: calc(var(--thumbnail-stage-height) - 3px);
  width: auto;
  height: auto;
}

.image-thumbnail--large:hover .thumb-container {
  transform: translateY(-2px) scale(1.012);
  border-color: var(--border-strong);
}

.image-thumbnail--large:active .thumb-container {
  transform: scale(0.985);
}

.image-thumbnail--large.selected .thumb-container {
  border-color: var(--photo-select-border);
  box-shadow: var(--photo-select-halo);
}

.image-thumbnail--large .thumb-label {
  margin-top: 8px;
  height: 18px;
  line-height: 18px;
  width: 100%;
  font-family: var(--font-mono);
  font-size: 12.5px;
  color: var(--muted-foreground);
  text-align: center;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: var(--font-weight-normal);
  transition: color var(--transition-fast);
}

.image-thumbnail--large:hover .thumb-label {
  color: var(--foreground);
}

.image-thumbnail--large.selected .thumb-label {
  color: var(--foreground);
  font-weight: var(--font-weight-semibold);
}

/* ============================================
   STRIP MODE — 紧凑暗房胶片条（固定 98px 步距）
   ============================================ */
.image-thumbnail--strip {
  width: 98px;
  padding: 5px 5px 4px;
  flex-shrink: 0;
  transition: transform 120ms var(--ease-out-expo);
}

.image-thumbnail--strip:active {
  transform: scale(0.96);
}

.image-thumbnail--strip .thumb-frame {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
}

.image-thumbnail--strip .thumb-container {
  position: relative;
  width: var(--thumbnail-strip-width);
  height: var(--thumbnail-strip-height);
  border-radius: 5px;
  overflow: hidden;
  background: var(--surface-tile);
  border: 1.5px solid var(--border);
  opacity: 0.78;
  flex-shrink: 0;
}

.image-thumbnail--strip .thumb-img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.image-thumbnail--strip:hover .thumb-container {
  opacity: 0.96;
  border-color: var(--border-strong);
}

.image-thumbnail--strip.selected .thumb-container {
  opacity: 1;
  border-color: var(--photo-select-border);
  box-shadow: var(--photo-select-halo);
}

/* 大图胶片条内展开的多文件平整托盘：保持精确 98px 步距并与同组连成一体 */
.image-thumbnail--grouped {
  border-top: 1px solid var(--border-strong);
  border-bottom: 1px solid var(--border-strong);
  border-radius: 0;
  background: var(--surface-subtle);
  padding: 4px 5px 3px;
}

.image-thumbnail--group-start {
  border-left: 1px solid var(--border-strong);
  border-top-left-radius: 7px;
  border-bottom-left-radius: 7px;
  padding-left: 4px;
}

.image-thumbnail--group-end {
  border-right: 1px solid var(--border-strong);
  border-top-right-radius: 7px;
  border-bottom-right-radius: 7px;
  padding-right: 4px;
}

.image-thumbnail--grouped .thumb-container {
  opacity: 0.86;
  border-color: transparent;
}

.image-thumbnail--grouped:hover .thumb-container {
  opacity: 1;
  border-color: var(--border-strong);
}

.image-thumbnail--grouped.selected .thumb-container {
  opacity: 1;
  border-color: var(--photo-select-border);
  box-shadow: var(--photo-select-halo);
}

/* 胶片条折叠态多文件叠层微边线：位于缩略图外侧，不遮挡照片本身 */
.stack-edge {
  position: absolute;
  right: 1px;
  top: 7px;
  bottom: 7px;
  width: 2px;
  border-radius: 0 2px 2px 0;
  background: var(--muted-foreground);
  opacity: 0.45;
  pointer-events: none;
}

.image-thumbnail--strip .thumb-label {
  margin-top: 5px;
  height: 16px;
  line-height: 16px;
  width: var(--thumbnail-strip-width);
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--muted-foreground);
  text-align: center;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: var(--font-weight-normal);
}

.image-thumbnail--strip:hover .thumb-label {
  color: var(--foreground);
}

.image-thumbnail--strip.selected .thumb-label {
  color: var(--foreground);
  font-weight: var(--font-weight-semibold);
}

.image-thumbnail--strip .thumb-label--variant {
  letter-spacing: 0.06em;
  font-size: 11px;
  font-weight: var(--font-weight-semibold);
  color: var(--muted-foreground);
}

.image-thumbnail--grouped.selected .thumb-label--variant {
  color: var(--selection-accent);
}

/* ============================================
   SHARED BADGES & PLACEHOLDER
   ============================================ */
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

.edited-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  border-radius: 3px;
  background: rgb(14 13 12 / 0.82);
  border: 1px solid var(--selection-border-amber);
  color: var(--selection-accent);
}

.hdr-badge {
  display: inline-flex;
  align-items: center;
  height: 18px;
  padding: 0 6px;
  border-radius: 3px;
  background: rgb(14 13 12 / 0.82);
  border: 1px solid var(--color-hdr-on-photo-border);
  color: var(--color-hdr-on-photo-fg);
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-weight: var(--font-weight-bold);
  letter-spacing: 0.04em;
  line-height: 1;
}

.format-badge {
  display: inline-flex;
  align-items: center;
  height: 18px;
  padding: 0 6px;
  border-radius: 3px;
  background: rgb(14 13 12 / 0.78);
  border: 1px solid var(--color-pill-dark-border);
  color: rgb(244 239 230 / 0.94);
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-weight: var(--font-weight-semibold);
  letter-spacing: 0.03em;
  line-height: 1;
}

.rating-badge {
  position: absolute;
  bottom: 4px;
  left: 4px;
  display: flex;
  align-items: center;
  gap: 1.5px;
  padding: 2px 4px;
  background: rgb(14 13 12 / 0.78);
  border-radius: 4px;
  pointer-events: none;
}

.rating-star {
  width: 8.5px;
  height: 8.5px;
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
  width: 10.5px;
  height: 10.5px;
}

.image-thumbnail--large .rating-badge {
  bottom: 6px;
  left: 6px;
  padding: 2px 5px;
  gap: 2px;
}
</style>
