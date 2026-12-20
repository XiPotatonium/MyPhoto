<script setup lang="ts">
import { computed } from 'vue'
import {
  Calendar,
  Camera,
  Clock,
  Focus,
  Image as ImageIcon,
  Info,
  MapPin,
  RotateCw,
  Star,
  X,
} from 'lucide-vue-next'
import type { ImageGroup } from '../../types/image'
import type { ExifInfo } from '../../types/exif'
import { formatExtLabel, getOrderedGroupPaths } from '../../stores/appState'
import { formatDateTime, formatGps, formatShutterSpeed } from '../../utils/formatters'

const props = defineProps<{
  image: ImageGroup | null
  activeFilePath?: string | null
}>()

const emit = defineEmits<{
  close: []
  'rate': [rating: number]
}>()

const exif = computed<ExifInfo | null>(() => props.image?.exifInfo ?? null)

const formatTags = computed<Array<{ path: string; label: string }>>(() => {
  const img = props.image
  if (!img) return []
  return getOrderedGroupPaths(img).map(path => ({
    path,
    label: formatExtLabel(path),
  }))
})

const hasExposureData = computed(() => {
  const e = exif.value
  if (!e) return false
  return e.focalLength != null || e.aperture != null || !!e.shutterSpeed || e.iso != null
})

function orientationLabel(value: number): string {
  switch (value) {
    case 1: return '正常'
    case 3: return '旋转 180°'
    case 6: return '顺时针 90°'
    case 8: return '逆时针 90°'
    default: return '未知'
  }
}

function handleStarClick(star: number) {
  if (!props.image) return
  const current = exif.value?.rating ?? 0
  emit('rate', current === star ? 0 : star)
}
</script>

<template>
  <aside class="inspector-panel" aria-label="照片信息">
    <!-- 顶部标题栏 + 右上角关闭按钮（与胶片调色面板保持完全一致的头部节奏） -->
    <div class="inspector-header">
      <div class="inspector-header-left">
        <Info class="h-3.5 w-3.5 text-[var(--selection-accent)]" aria-hidden="true" />
        <span class="inspector-title">照片信息</span>
      </div>
      <button
        type="button"
        class="inspector-close"
        title="关闭信息栏 (Esc)"
        aria-label="关闭信息栏"
        @click="emit('close')"
      >
        <X class="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </div>

    <div v-if="!image" class="inspector-empty">
      <ImageIcon class="h-9 w-9 opacity-30" aria-hidden="true" />
      <p>选择照片以查看信息</p>
    </div>

    <div v-else class="inspector-body">
      <!-- 文件头：名称 + 格式/HDR 徽标 + 像素尺寸 -->
      <section class="inspector-section">
        <div class="file-name" :title="image.baseName">{{ image.baseName }}</div>

        <div class="file-meta-row">
          <div class="tag-group">
            <span
              v-for="tag in formatTags"
              :key="tag.path"
              class="fmt-tag"
              :class="activeFilePath === tag.path && formatTags.length > 1 && 'fmt-tag--active'"
            >
              {{ tag.label }}
            </span>
            <span v-if="image.isHdr" class="hdr-tag">HDR</span>
          </div>
          <span
            v-if="exif?.imageWidth != null && exif?.imageHeight != null"
            class="dim-text tabular-nums"
          >
            {{ exif.imageWidth }} × {{ exif.imageHeight }}
          </span>
        </div>

        <!-- 评分行（与键盘 0-5 同步，亦支持点击打星） -->
        <div class="rating-row">
          <span class="rating-label">评分（键盘 0–5）</span>
          <div class="star-group" role="group" aria-label="星级评分">
            <button
              v-for="i in 5"
              :key="i"
              type="button"
              class="star-btn"
              :title="`${i} 星（再次点击清除）`"
              :aria-label="`设为 ${i} 星`"
              @click="handleStarClick(i)"
            >
              <Star
                class="star-icon"
                :class="i <= (exif?.rating ?? 0) ? 'star-icon--filled' : 'star-icon--empty'"
                aria-hidden="true"
              />
            </button>
          </div>
        </div>
      </section>

      <!-- 曝光四宫格：暗房光学铭牌 -->
      <section v-if="hasExposureData && exif" class="inspector-section">
        <div class="exposure-tray">
          <div class="exposure-grid">
            <div class="exposure-cell">
              <span class="exposure-key">FOCAL · 焦距</span>
              <span class="exposure-val tabular-nums">
                <template v-if="exif.focalLength != null">
                  {{ exif.focalLength }}<span class="exposure-unit">mm</span>
                </template>
                <template v-else>—</template>
              </span>
            </div>
            <div class="exposure-cell">
              <span class="exposure-key">APERTURE · 光圈</span>
              <span class="exposure-val tabular-nums">
                <template v-if="exif.aperture != null">
                  <span class="exposure-unit exposure-unit--prefix">ƒ/</span>{{ exif.aperture }}
                </template>
                <template v-else>—</template>
              </span>
            </div>
            <div class="exposure-cell">
              <span class="exposure-key">SHUTTER · 快门</span>
              <span class="exposure-val tabular-nums">
                {{ exif.shutterSpeed ? formatShutterSpeed(exif.shutterSpeed) : '—' }}
              </span>
            </div>
            <div class="exposure-cell">
              <span class="exposure-key">ISO · 感光度</span>
              <span class="exposure-val tabular-nums">
                {{ exif.iso != null ? exif.iso : '—' }}
              </span>
            </div>
          </div>
          <div class="optical-ruler" aria-hidden="true" />
        </div>
      </section>

      <!-- 详细元数据列表 -->
      <section v-if="exif" class="inspector-section inspector-section--list">
        <div v-if="exif.datetime" class="meta-row">
          <span class="meta-label">
            <Clock class="meta-icon" aria-hidden="true" />
            拍摄时间
          </span>
          <span class="meta-value meta-value--mono tabular-nums">{{ formatDateTime(exif.datetime) }}</span>
        </div>
        <div v-if="exif.fileCreatedTime" class="meta-row">
          <span class="meta-label">
            <Calendar class="meta-icon" aria-hidden="true" />
            创建时间
          </span>
          <span class="meta-value meta-value--mono tabular-nums">{{ formatDateTime(exif.fileCreatedTime) }}</span>
        </div>
        <div v-if="exif.cameraMake || exif.cameraModel" class="meta-row">
          <span class="meta-label">
            <Camera class="meta-icon" aria-hidden="true" />
            相机
          </span>
          <span class="meta-value">
            {{ [exif.cameraMake, exif.cameraModel].filter(Boolean).join(' ') }}
          </span>
        </div>
        <div v-if="exif.lensModel" class="meta-row">
          <span class="meta-label">
            <Focus class="meta-icon" aria-hidden="true" />
            镜头
          </span>
          <span class="meta-value" :title="exif.lensModel">{{ exif.lensModel }}</span>
        </div>
        <div v-if="exif.gpsLatitude != null && exif.gpsLongitude != null" class="meta-row">
          <span class="meta-label">
            <MapPin class="meta-icon" aria-hidden="true" />
            拍摄地点
          </span>
          <span class="meta-value meta-value--mono tabular-nums">
            {{ formatGps(exif.gpsLatitude, exif.gpsLongitude) }}
          </span>
        </div>
        <div v-if="exif.orientation != null" class="meta-row">
          <span class="meta-label">
            <RotateCw class="meta-icon" aria-hidden="true" />
            方向
          </span>
          <span class="meta-value">{{ exif.orientation }}（{{ orientationLabel(exif.orientation) }}）</span>
        </div>
      </section>

      <div v-else class="inspector-no-exif">
        无 EXIF 信息
      </div>
    </div>
  </aside>
</template>

<style scoped>
.inspector-panel {
  width: var(--right-panel-width);
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--surface-panel);
  border-left: 1px solid var(--border);
  overflow: hidden;
}

.inspector-header {
  flex: 0 0 40px;
  height: 40px;
  padding: 0 10px 0 12px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  background: var(--surface-chrome);
  border-bottom: 1px solid var(--border);
  user-select: none;
}

.inspector-header-left {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.inspector-title {
  font-size: 12.5px;
  font-weight: var(--font-weight-semibold);
  letter-spacing: 0.03em;
  color: var(--foreground);
}

.inspector-close {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--muted-foreground);
  cursor: pointer;
  transition: background-color var(--transition-fast), color var(--transition-fast), transform var(--transition-fast);
}

.inspector-close:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.inspector-close:active {
  transform: scale(0.94);
}

.inspector-empty {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 24px;
  color: var(--muted-foreground);
  font-size: 13px;
  user-select: none;
}

.inspector-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
}

.inspector-section {
  padding: 14px 16px;
  border-bottom: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.inspector-section--list {
  border-bottom: none;
  gap: 9px;
}

.file-name {
  font-family: var(--font-mono);
  font-size: 14.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  letter-spacing: var(--letter-spacing-tight);
}

.file-meta-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.tag-group {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 5px;
}

.fmt-tag {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 4px;
  border: 1px solid transparent;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: var(--font-weight-semibold);
  letter-spacing: 0.04em;
}

.fmt-tag--active {
  background: var(--selection-soft);
  border-color: var(--selection-border-amber);
  color: var(--selection-accent);
}

.hdr-tag {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 4px;
  background: var(--selection-soft);
  border: 1px solid var(--selection-border-amber);
  color: var(--color-hdr-fg);
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: var(--font-weight-bold);
  letter-spacing: 0.04em;
}

.dim-text {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--muted-foreground);
  white-space: nowrap;
}

.rating-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: 2px;
}

.rating-label {
  font-size: 12.5px;
  color: var(--muted-foreground);
  user-select: none;
}

.star-group {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.star-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: none;
  border-radius: 4px;
  background: transparent;
  cursor: pointer;
  transition: transform var(--transition-fast);
}

.star-btn:hover {
  transform: scale(1.14);
}

.star-icon {
  width: 13.5px;
  height: 13.5px;
}

.star-icon--filled {
  fill: var(--color-star);
  color: var(--color-star);
}

.star-icon--empty {
  fill: none;
  color: var(--fg-dim);
  opacity: 0.55;
}

/* Unified Flat Matte Exposure Tray + Optical Lens Tick Ruler */
.exposure-tray {
  padding: 12px;
  border-radius: 7px;
  background: var(--surface-subtle);
  border: 1px solid var(--border);
}

.exposure-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px 10px;
}

.exposure-cell {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.exposure-key {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--muted-foreground);
  letter-spacing: 0.05em;
  user-select: none;
}

.exposure-val {
  font-family: var(--font-mono);
  font-size: 16px;
  font-weight: var(--font-weight-semibold);
  line-height: 1.25;
  color: var(--foreground);
}

.exposure-unit {
  font-size: 12px;
  font-weight: var(--font-weight-normal);
  color: var(--muted-foreground);
  margin-left: 2px;
}

.exposure-unit--prefix {
  margin-left: 0;
  margin-right: 1px;
}

.optical-ruler {
  margin-top: 12px;
  height: 5px;
  background-image: repeating-linear-gradient(
    to right,
    var(--border-strong) 0px,
    var(--border-strong) 1px,
    transparent 1px,
    transparent 8px
  );
  mask-image: linear-gradient(to right, transparent, black 12%, black 88%, transparent);
  -webkit-mask-image: linear-gradient(to right, transparent, black 12%, black 88%, transparent);
}

/* Metadata key-value list */
.meta-row {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 2.5px 0;
  font-size: 13px;
  line-height: 1.45;
}

.meta-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  color: var(--muted-foreground);
  user-select: none;
}

.meta-icon {
  width: 14px;
  height: 14px;
  opacity: 0.8;
  flex-shrink: 0;
}

.meta-value {
  color: var(--foreground);
  font-weight: var(--font-weight-medium);
  text-align: right;
  overflow-wrap: anywhere;
}

.meta-value--mono {
  font-family: var(--font-mono);
  font-size: 12.5px;
  font-weight: var(--font-weight-normal);
}

.inspector-no-exif {
  padding: 20px 16px;
  text-align: center;
  font-size: 13px;
  color: var(--muted-foreground);
}
</style>
