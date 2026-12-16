<script setup lang="ts">
import { ref, watch, computed, onMounted, onUnmounted } from 'vue'
import { ChevronLeft, ChevronRight, ImageOff, Loader2, Maximize2, ZoomIn, ZoomOut } from 'lucide-vue-next'
import type { ImageGroup } from '../../types/image'
import { buildPhotoUrl } from '../../utils/mediaUrl'

const props = withDefaults(defineProps<{
  image: ImageGroup | null
  /** 当前展示的具体文件路径（支持同组 JPG / RAW / TIF / DNG / PNG / BMP 任意切换） */
  filePath?: string | null
  /** 仅在 view 模式下激活加载，避免 browse 模式单击缩略图时白白解码几十 MB 原图 */
  active?: boolean
  /** 同组其余格式 + 相邻图片的完整 photo:// URL，用于静默预加载 */
  prefetchUrls?: string[]
  canPrev?: boolean
  canNext?: boolean
}>(), {
  filePath: null,
  active: true,
  prefetchUrls: () => [],
  canPrev: false,
  canNext: false,
})

const emit = defineEmits<{
  navigate: [direction: -1 | 1]
}>()

const viewportRef = ref<HTMLDivElement>()
const imgRef = ref<HTMLImageElement>()

const imageUrl = ref<string | null>(null)
const loading = ref(false)
const isSwapping = ref(false)
let loadingTimer: number | null = null
let swapRaf: number | null = null

const naturalWidth = ref(0)
const naturalHeight = ref(0)
const viewportWidth = ref(0)
const viewportHeight = ref(0)

// 相对于原始像素的缩放比例（1.0 = 1:1 原始像素）
const pixelScale = ref(1)
const MAX_PIXEL_SCALE = 4
const ZOOM_STEP = 0.18

const translateX = ref(0)
const translateY = ref(0)
const isDragging = ref(false)
const isWheelZooming = ref(false)
let wheelZoomTimer: number | null = null
const dragStartX = ref(0)
const dragStartY = ref(0)
const dragStartTranslateX = ref(0)
const dragStartTranslateY = ref(0)

const fitScale = computed(() => {
  if (
    naturalWidth.value === 0 || naturalHeight.value === 0 ||
    viewportWidth.value === 0 || viewportHeight.value === 0
  ) return 1
  const scaleX = viewportWidth.value / naturalWidth.value
  const scaleY = viewportHeight.value / naturalHeight.value
  return Math.min(scaleX, scaleY)
})

const minPixelScale = computed(() => fitScale.value)
const scalePercent = computed(() => Math.round(pixelScale.value * 100) + '%')
const canZoomIn = computed(() => pixelScale.value < MAX_PIXEL_SCALE - 0.001)
const canZoomOut = computed(() => pixelScale.value > minPixelScale.value + 0.001)
const isAtOneToOne = computed(() => Math.abs(pixelScale.value - 1) < 0.01)

const isPanEnabled = computed(() => {
  if (naturalWidth.value === 0 || viewportWidth.value === 0) return false
  const imgW = naturalWidth.value * pixelScale.value
  const imgH = naturalHeight.value * pixelScale.value
  return imgW > viewportWidth.value + 1 || imgH > viewportHeight.value + 1
})

const isZoomed = computed(() => Math.abs(pixelScale.value - fitScale.value) > 0.001)

function updateViewportSize() {
  if (viewportRef.value) {
    viewportWidth.value = viewportRef.value.clientWidth
    viewportHeight.value = viewportRef.value.clientHeight
  }
}

function onImageLoad() {
  if (imgRef.value && naturalWidth.value === 0) {
    naturalWidth.value = imgRef.value.naturalWidth
    naturalHeight.value = imgRef.value.naturalHeight
    updateViewportSize()
    pixelScale.value = fitScale.value
    translateX.value = 0
    translateY.value = 0
  }
}

function resetTransform() {
  pixelScale.value = fitScale.value
  translateX.value = 0
  translateY.value = 0
}

function applyZoom(newScale: number, anchorX = 0, anchorY = 0) {
  const clamped = Math.min(Math.max(newScale, minPixelScale.value), MAX_PIXEL_SCALE)
  const oldScale = pixelScale.value
  if (Math.abs(clamped - oldScale) < 1e-5) return

  if (clamped <= minPixelScale.value + 0.001) {
    pixelScale.value = minPixelScale.value
    translateX.value = 0
    translateY.value = 0
    return
  }

  const ratio = clamped / oldScale
  translateX.value = anchorX - (anchorX - translateX.value) * ratio
  translateY.value = anchorY - (anchorY - translateY.value) * ratio
  pixelScale.value = clamped
}

function zoomIn() {
  if (!canZoomIn.value) return
  applyZoom(pixelScale.value * (1 + ZOOM_STEP))
}

function zoomOut() {
  if (!canZoomOut.value) return
  applyZoom(pixelScale.value / (1 + ZOOM_STEP))
}

function toggleOneToOne(anchorX = 0, anchorY = 0) {
  if (naturalWidth.value === 0) return
  if (isZoomed.value) {
    resetTransform()
  } else {
    const target = fitScale.value < 0.99 ? 1 : 2
    applyZoom(target, anchorX, anchorY)
  }
}

function onViewportDblClick(e: MouseEvent) {
  if (!viewportRef.value || naturalWidth.value === 0) return
  const rect = viewportRef.value.getBoundingClientRect()
  const anchorX = e.clientX - rect.left - rect.width / 2
  const anchorY = e.clientY - rect.top - rect.height / 2
  toggleOneToOne(anchorX, anchorY)
}

function onWheel(e: WheelEvent) {
  e.preventDefault()
  if (!viewportRef.value || naturalWidth.value === 0) return

  const rect = viewportRef.value.getBoundingClientRect()
  const anchorX = e.clientX - rect.left - rect.width / 2
  const anchorY = e.clientY - rect.top - rect.height / 2

  isWheelZooming.value = true
  if (wheelZoomTimer !== null) window.clearTimeout(wheelZoomTimer)
  wheelZoomTimer = window.setTimeout(() => {
    isWheelZooming.value = false
    wheelZoomTimer = null
  }, 120)

  const factor = e.deltaY > 0 ? 1 / (1 + ZOOM_STEP) : 1 + ZOOM_STEP
  applyZoom(pixelScale.value * factor, anchorX, anchorY)
}

function onMouseDown(e: MouseEvent) {
  if (e.button !== 0 || !isPanEnabled.value) return
  isDragging.value = true
  dragStartX.value = e.clientX
  dragStartY.value = e.clientY
  dragStartTranslateX.value = translateX.value
  dragStartTranslateY.value = translateY.value
}

function onMouseMove(e: MouseEvent) {
  if (!isDragging.value) return
  translateX.value = dragStartTranslateX.value + (e.clientX - dragStartX.value)
  translateY.value = dragStartTranslateY.value + (e.clientY - dragStartY.value)
}

function onMouseUp() {
  isDragging.value = false
}

function onMouseLeave() {
  isDragging.value = false
}

let resizeObserver: ResizeObserver | null = null

onMounted(() => {
  if (viewportRef.value) {
    updateViewportSize()
    resizeObserver = new ResizeObserver(() => {
      const wasFitted = !isZoomed.value
      updateViewportSize()
      if (wasFitted) resetTransform()
    })
    resizeObserver.observe(viewportRef.value)
  }
})

onUnmounted(() => {
  resizeObserver?.disconnect()
  if (wheelZoomTimer !== null) window.clearTimeout(wheelZoomTimer)
  if (loadingTimer !== null) window.clearTimeout(loadingTimer)
  if (swapRaf !== null) window.cancelAnimationFrame(swapRaf)
  imageUrl.value = null
})

let loadSeq = 0
let prefetchedImages: HTMLImageElement[] = []

function triggerPrefetch() {
  for (const prev of prefetchedImages) {
    prev.src = ''
  }
  if (!props.active || !props.prefetchUrls.length) {
    prefetchedImages = []
    return
  }
  prefetchedImages = props.prefetchUrls.slice(0, 3).map((url) => {
    const img = new Image()
    img.decoding = 'async'
    img.src = url
    return img
  })
}

function resetImageState() {
  naturalWidth.value = 0
  naturalHeight.value = 0
  pixelScale.value = 1
  translateX.value = 0
  translateY.value = 0
}

function clearLoadingTimer() {
  if (loadingTimer !== null) {
    window.clearTimeout(loadingTimer)
    loadingTimer = null
  }
}

async function loadImage() {
  const seq = ++loadSeq
  clearLoadingTimer()

  if (!props.active) {
    loading.value = false
    return
  }

  if (!props.image) {
    imageUrl.value = null
    loading.value = false
    resetImageState()
    return
  }

  const targetPath = props.filePath || props.image.jpgPath || props.image.rawPath
  if (!targetPath) {
    imageUrl.value = null
    loading.value = false
    resetImageState()
    return
  }

  const url = buildPhotoUrl(targetPath, props.image.modifiedTime)
  if (!url) {
    imageUrl.value = null
    loading.value = false
    resetImageState()
    return
  }

  // 已有画面时保留旧图不动，仅在解码超过 150ms 时再浮显轻量加载提示，避免每切一张就闪屏/闪转圈
  const hasExistingImage = imageUrl.value !== null
  if (hasExistingImage) {
    loading.value = false
    loadingTimer = window.setTimeout(() => {
      if (seq === loadSeq) loading.value = true
    }, 150)
  } else {
    loading.value = true
  }

  try {
    const probe = new Image()
    probe.src = url
    try {
      await probe.decode()
    } catch {
      // 预解码失败时交由 <img> load 事件兜底
    }
    if (seq !== loadSeq) return
    clearLoadingTimer()

    // 切图瞬间关闭 transform 过渡一帧，避免不同分辨率图片的 fitScale 变化产生缩放跳动
    isSwapping.value = true
    naturalWidth.value = probe.naturalWidth
    naturalHeight.value = probe.naturalHeight
    updateViewportSize()
    pixelScale.value = fitScale.value
    translateX.value = 0
    translateY.value = 0
    imageUrl.value = url
    loading.value = false

    if (swapRaf !== null) window.cancelAnimationFrame(swapRaf)
    swapRaf = window.requestAnimationFrame(() => {
      isSwapping.value = false
      swapRaf = null
    })

    triggerPrefetch()
  } catch (e) {
    if (seq !== loadSeq) return
    clearLoadingTimer()
    console.error('Failed to load image:', e)
    imageUrl.value = null
    loading.value = false
    resetImageState()
  }
}

watch(
  () => [props.active, props.filePath, props.image?.baseName, props.image?.modifiedTime],
  loadImage,
  { immediate: true },
)

defineExpose({
  zoomIn,
  zoomOut,
  resetTransform,
  toggleOneToOne,
})
</script>

<template>
  <div
    class="image-viewer"
    @contextmenu.prevent
    @wheel.prevent="onWheel"
    @mousedown="onMouseDown"
    @mousemove="onMouseMove"
    @mouseup="onMouseUp"
    @mouseleave="onMouseLeave"
  >
    <!-- 顶部轻量磨砂缩放胶囊 -->
    <div v-if="image && imageUrl" class="viewer-zoom-controls" @mousedown.stop>
      <button
        type="button"
        class="zoom-btn"
        :disabled="!canZoomOut"
        title="缩小 (-)"
        aria-label="缩小"
        @click="zoomOut"
      >
        <ZoomOut class="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="zoom-scale-btn tabular-nums"
        :class="isZoomed && 'zoom-scale-btn--active'"
        title="适应窗口 (0)"
        aria-label="适应窗口"
        @click="resetTransform"
      >
        {{ scalePercent }}
      </button>
      <button
        type="button"
        class="zoom-btn"
        :disabled="!canZoomIn"
        title="放大 (+)"
        aria-label="放大"
        @click="zoomIn"
      >
        <ZoomIn class="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      <span class="zoom-divider" aria-hidden="true" />
      <button
        type="button"
        class="zoom-ratio-btn"
        :class="isAtOneToOne && 'zoom-ratio-btn--active'"
        title="切换 1:1 原始像素 / 适应窗口 (双击图片)"
        aria-label="切换 1:1 与适应窗口"
        @click="toggleOneToOne()"
      >
        <Maximize2 v-if="isZoomed" class="h-3.5 w-3.5" aria-hidden="true" />
        <span v-else>1:1</span>
      </button>
    </div>

    <!-- 左右柔和翻页按钮 -->
    <button
      v-if="image && canPrev"
      type="button"
      class="nav-arrow nav-arrow--left"
      title="上一张 (←)"
      aria-label="上一张"
      @mousedown.stop
      @click.stop="emit('navigate', -1)"
    >
      <ChevronLeft class="h-5 w-5" aria-hidden="true" />
    </button>
    <button
      v-if="image && canNext"
      type="button"
      class="nav-arrow nav-arrow--right"
      title="下一张 (→)"
      aria-label="下一张"
      @mousedown.stop
      @click.stop="emit('navigate', 1)"
    >
      <ChevronRight class="h-5 w-5" aria-hidden="true" />
    </button>

    <div ref="viewportRef" class="viewer-viewport" @dblclick="onViewportDblClick">
      <template v-if="!image">
        <div class="viewer-empty-state">
          <ImageOff class="h-14 w-14 opacity-30" aria-hidden="true" />
          <p>选择图像以预览</p>
        </div>
      </template>
      <template v-else-if="imageUrl">
        <img
          ref="imgRef"
          :src="imageUrl"
          :alt="image.baseName"
          class="viewer-img"
          draggable="false"
          :style="{
            width: naturalWidth > 0 ? `${naturalWidth}px` : 'auto',
            height: naturalHeight > 0 ? `${naturalHeight}px` : 'auto',
            maxWidth: 'none',
            maxHeight: 'none',
            transform: `translate3d(${translateX}px, ${translateY}px, 0) scale(${pixelScale})`,
            transition: isDragging || isWheelZooming || isSwapping ? 'none' : 'transform 150ms ease-out',
            cursor: isPanEnabled ? (isDragging ? 'grabbing' : 'grab') : 'default',
          }"
          @load="onImageLoad"
        />
        <!-- 仅当新图解码超过 150ms（例如冷解码大图 TIF）时才浮现轻量指示器，不卸载当前画面 -->
        <div v-if="loading" class="viewer-loading-pill" role="status" aria-live="polite">
          <Loader2 class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          <span>加载中…</span>
        </div>
      </template>
      <template v-else-if="loading">
        <div class="viewer-loading">
          <Loader2 class="h-9 w-9 animate-spin" aria-hidden="true" />
          <span>加载图像…</span>
        </div>
      </template>
      <template v-else>
        <div class="viewer-empty-state">
          <ImageOff class="h-14 w-14 opacity-30" aria-hidden="true" />
          <p>无法加载图像</p>
        </div>
      </template>
    </div>
  </div>
</template>

<style scoped>
.image-viewer {
  position: relative;
  flex: 1;
  overflow: hidden;
  background: var(--background);
  user-select: none;
}

.viewer-zoom-controls {
  position: absolute;
  top: 12px;
  right: 12px;
  z-index: var(--z-docked);
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border-radius: var(--radius-lg);
  background: rgb(20 20 20 / 0.78);
  border: 1px solid rgb(255 255 255 / 0.12);
  color: #f4f4f5;
  backdrop-filter: blur(8px);
  box-shadow: var(--shadow-md);
  opacity: 0.78;
  transition: opacity var(--transition-fast);
}

.viewer-zoom-controls:hover,
.viewer-zoom-controls:focus-within {
  opacity: 1;
}

.zoom-btn,
.zoom-ratio-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 26px;
  min-width: 26px;
  padding: 0 6px;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: #e4e4e7;
  font-size: 11px;
  font-weight: var(--font-weight-semibold);
  cursor: pointer;
  transition: background var(--transition-fast), color var(--transition-fast);
}

.zoom-btn:hover:not(:disabled),
.zoom-ratio-btn:hover {
  background: rgb(255 255 255 / 0.12);
  color: #ffffff;
}

.zoom-btn:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}

.zoom-scale-btn {
  min-width: 46px;
  height: 26px;
  padding: 0 6px;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: #d4d4d8;
  font-size: 11px;
  font-weight: var(--font-weight-medium);
  cursor: pointer;
  transition: background var(--transition-fast), color var(--transition-fast);
}

.zoom-scale-btn:hover {
  background: rgb(255 255 255 / 0.12);
  color: #ffffff;
}

.zoom-scale-btn--active,
.zoom-ratio-btn--active {
  color: #60a5fa;
}

.zoom-divider {
  width: 1px;
  height: 14px;
  margin: 0 2px;
  background: rgb(255 255 255 / 0.16);
}

.nav-arrow {
  position: absolute;
  top: 50%;
  transform: translateY(-50%);
  z-index: var(--z-docked);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 34px;
  height: 34px;
  padding: 0;
  border: 1px solid rgb(255 255 255 / 0.12);
  border-radius: 999px;
  background: rgb(0 0 0 / 0.45);
  color: #f4f4f5;
  backdrop-filter: blur(6px);
  cursor: pointer;
  opacity: 0;
  transition: opacity var(--transition-fast), background var(--transition-fast);
}

.image-viewer:hover .nav-arrow,
.nav-arrow:focus-visible {
  opacity: 0.82;
}

.nav-arrow:hover {
  opacity: 1 !important;
  background: rgb(0 0 0 / 0.72);
}

.nav-arrow--left {
  left: 14px;
}

.nav-arrow--right {
  right: 14px;
}

.viewer-empty-state,
.viewer-loading {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: var(--spacing-md);
  color: var(--muted-foreground);
  font-size: var(--font-size-sm);
}

.viewer-loading-pill {
  position: absolute;
  bottom: 14px;
  left: 50%;
  transform: translateX(-50%);
  z-index: var(--z-docked);
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  border-radius: 999px;
  background: rgb(20 20 20 / 0.78);
  border: 1px solid rgb(255 255 255 / 0.12);
  color: #f4f4f5;
  font-size: 11px;
  backdrop-filter: blur(8px);
  pointer-events: none;
}

.viewer-viewport {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
}

.viewer-img {
  display: block;
  box-shadow: var(--shadow-lg);
  flex-shrink: 0;
  transform-origin: center center;
  will-change: transform;
}
</style>
