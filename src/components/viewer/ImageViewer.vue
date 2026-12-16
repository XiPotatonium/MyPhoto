<script setup lang="ts">
import { ref, watch, computed, nextTick, onMounted, onUnmounted } from 'vue'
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
const scaleReadoutRef = ref<HTMLSpanElement>()

const imageUrl = ref<string | null>(null)
const loading = ref(false)
const loadFailed = ref(false)
let loadingTimer: number | null = null
let clearInactiveTimer: number | null = null
let lastLoadedBaseName: string | null = null
let wasActive = false

const naturalWidth = ref(0)
const naturalHeight = ref(0)
const viewportWidth = ref(0)
const viewportHeight = ref(0)

// UI 按钮状态用的响应式缩放快照（仅在手势开始/结束或落位时同步，避免 rAF 每帧触发整组件重渲染）
const uiScale = ref(1)
const MAX_PIXEL_SCALE = 4
const ZOOM_STEP = 0.18

// 纯 DOM 合成层实时变换状态（零 Vue 响应式开销）
let liveScale = 1
let liveTx = 0
let liveTy = 0
let targetScale = 1
let targetTx = 0
let targetTy = 0
let zoomRafId: number | null = null

const isDragging = ref(false)
let dragStartX = 0
let dragStartY = 0
let dragStartTx = 0
let dragStartTy = 0

function prefersReducedMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
}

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
const scalePercent = computed(() => Math.round(uiScale.value * 100) + '%')
const canZoomIn = computed(() => uiScale.value < MAX_PIXEL_SCALE - 0.001)
const canZoomOut = computed(() => uiScale.value > minPixelScale.value + 0.001)
const isAtOneToOne = computed(() => Math.abs(uiScale.value - 1) < 0.01)

const isPanEnabled = computed(() => {
  if (naturalWidth.value === 0 || viewportWidth.value === 0) return false
  const imgW = naturalWidth.value * uiScale.value
  const imgH = naturalHeight.value * uiScale.value
  return imgW > viewportWidth.value + 1 || imgH > viewportHeight.value + 1
})

const isZoomed = computed(() => Math.abs(uiScale.value - fitScale.value) > 0.001)

function applyDomTransform() {
  if (imgRef.value) {
    imgRef.value.style.transform = `translate3d(${liveTx}px, ${liveTy}px, 0) scale(${liveScale})`
  }
  if (scaleReadoutRef.value) {
    scaleReadoutRef.value.textContent = `${Math.round(liveScale * 100)}%`
  }
}

function updateViewportSize() {
  if (viewportRef.value) {
    viewportWidth.value = viewportRef.value.clientWidth
    viewportHeight.value = viewportRef.value.clientHeight
  }
}

function stopZoomAnimation() {
  if (zoomRafId !== null) {
    window.cancelAnimationFrame(zoomRafId)
    zoomRafId = null
  }
  targetScale = liveScale
  targetTx = liveTx
  targetTy = liveTy
  uiScale.value = liveScale
}

function snapTransform(scale: number, tx: number, ty: number) {
  if (zoomRafId !== null) {
    window.cancelAnimationFrame(zoomRafId)
    zoomRafId = null
  }
  liveScale = scale
  liveTx = tx
  liveTy = ty
  targetScale = scale
  targetTx = tx
  targetTy = ty
  uiScale.value = scale
  applyDomTransform()
}

function stepZoomAnimation() {
  const ds = targetScale - liveScale
  const dx = targetTx - liveTx
  const dy = targetTy - liveTy

  if (Math.abs(ds) < 0.0005 && Math.abs(dx) < 0.25 && Math.abs(dy) < 0.25) {
    liveScale = targetScale
    liveTx = targetTx
    liveTy = targetTy
    zoomRafId = null
    applyDomTransform()
    uiScale.value = liveScale
    return
  }

  const k = 0.28
  liveScale += ds * k
  liveTx += dx * k
  liveTy += dy * k
  applyDomTransform()
  zoomRafId = window.requestAnimationFrame(stepZoomAnimation)
}

function animateTransformTo(nextScale: number, nextTx: number, nextTy: number) {
  if (prefersReducedMotion()) {
    snapTransform(nextScale, nextTx, nextTy)
    return
  }
  targetScale = nextScale
  targetTx = nextTx
  targetTy = nextTy
  // 立即同步一次目标缩放状态给按钮禁用/1:1高亮/抓手光标，后续 rAF 全程零 Vue 重渲染
  uiScale.value = nextScale
  if (zoomRafId === null) {
    zoomRafId = window.requestAnimationFrame(stepZoomAnimation)
  }
}

function onImageLoad() {
  if (imgRef.value && naturalWidth.value === 0) {
    naturalWidth.value = imgRef.value.naturalWidth
    naturalHeight.value = imgRef.value.naturalHeight
    updateViewportSize()
    snapTransform(fitScale.value, 0, 0)
  } else {
    applyDomTransform()
  }
}

function resetTransform(immediate = false) {
  if (immediate) {
    snapTransform(fitScale.value, 0, 0)
  } else {
    animateTransformTo(fitScale.value, 0, 0)
  }
}

function applyZoom(newScale: number, anchorX = 0, anchorY = 0) {
  const clamped = Math.min(Math.max(newScale, minPixelScale.value), MAX_PIXEL_SCALE)
  const baseScale = zoomRafId !== null ? targetScale : liveScale
  const baseTx = zoomRafId !== null ? targetTx : liveTx
  const baseTy = zoomRafId !== null ? targetTy : liveTy

  if (Math.abs(clamped - baseScale) < 1e-5) return

  if (clamped <= minPixelScale.value + 0.001) {
    animateTransformTo(minPixelScale.value, 0, 0)
    return
  }

  const ratio = clamped / baseScale
  const nextTx = anchorX - (anchorX - baseTx) * ratio
  const nextTy = anchorY - (anchorY - baseTy) * ratio
  animateTransformTo(clamped, nextTx, nextTy)
}

function zoomIn() {
  const baseScale = zoomRafId !== null ? targetScale : liveScale
  if (baseScale >= MAX_PIXEL_SCALE - 0.001) return
  applyZoom(baseScale * (1 + ZOOM_STEP))
}

function zoomOut() {
  const baseScale = zoomRafId !== null ? targetScale : liveScale
  if (baseScale <= minPixelScale.value + 0.001) return
  applyZoom(baseScale / (1 + ZOOM_STEP))
}

function toggleOneToOne(anchorX = 0, anchorY = 0) {
  if (naturalWidth.value === 0) return
  const baseScale = zoomRafId !== null ? targetScale : liveScale
  if (Math.abs(baseScale - fitScale.value) > 0.001) {
    resetTransform(false)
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

  const baseScale = zoomRafId !== null ? targetScale : liveScale
  const factor = e.deltaY > 0 ? 1 / (1 + ZOOM_STEP) : 1 + ZOOM_STEP
  applyZoom(baseScale * factor, anchorX, anchorY)
}

function onMouseDown(e: MouseEvent) {
  if (e.button !== 0 || !isPanEnabled.value) return
  stopZoomAnimation()
  isDragging.value = true
  dragStartX = e.clientX
  dragStartY = e.clientY
  dragStartTx = liveTx
  dragStartTy = liveTy
}

function onMouseMove(e: MouseEvent) {
  if (!isDragging.value) return
  liveTx = dragStartTx + (e.clientX - dragStartX)
  liveTy = dragStartTy + (e.clientY - dragStartY)
  targetTx = liveTx
  targetTy = liveTy
  applyDomTransform()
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
      const wasFitted = Math.abs(liveScale - fitScale.value) <= 0.002 && zoomRafId === null
      updateViewportSize()
      if (wasFitted) resetTransform(true)
    })
    resizeObserver.observe(viewportRef.value)
  }
})

onUnmounted(() => {
  resizeObserver?.disconnect()
  stopZoomAnimation()
  clearLoadingTimer()
  clearInactivePurgeTimer()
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
  snapTransform(1, 0, 0)
  lastLoadedBaseName = null
}

function clearLoadingTimer() {
  if (loadingTimer !== null) {
    window.clearTimeout(loadingTimer)
    loadingTimer = null
  }
}

function clearInactivePurgeTimer() {
  if (clearInactiveTimer !== null) {
    window.clearTimeout(clearInactiveTimer)
    clearInactiveTimer = null
  }
}

async function loadImage() {
  const seq = ++loadSeq
  const enteringViewer = props.active && !wasActive
  wasActive = props.active
  clearLoadingTimer()
  clearInactivePurgeTimer()

  if (!props.active) {
    loading.value = false
    loadFailed.value = false
    // 退出大图切回网格：
    // 若当前选中的照片已经变了，立即清空旧图避免下次进入闪现；
    // 否则等 240ms 折叠淡出完成后清空旧图并释放大图 GPU 纹理。
    if (imageUrl.value !== null) {
      if (props.image?.baseName !== lastLoadedBaseName) {
        imageUrl.value = null
        resetImageState()
      } else {
        clearInactiveTimer = window.setTimeout(() => {
          clearInactiveTimer = null
          if (!props.active) {
            imageUrl.value = null
            resetImageState()
          }
        }, 240)
      }
    }
    return
  }

  if (!props.image) {
    imageUrl.value = null
    loading.value = false
    loadFailed.value = false
    resetImageState()
    return
  }

  const targetPath = props.filePath || props.image.jpgPath || props.image.rawPath
  if (!targetPath) {
    imageUrl.value = null
    loading.value = false
    loadFailed.value = true
    resetImageState()
    return
  }

  const url = buildPhotoUrl(targetPath, props.image.modifiedTime)
  if (!url) {
    imageUrl.value = null
    loading.value = false
    loadFailed.value = true
    resetImageState()
    return
  }

  loadFailed.value = false

  // 从网格重新打开同一张还在缓存窗口内的图：无需重解码，直接对齐视口
  if (imageUrl.value === url && naturalWidth.value > 0) {
    loading.value = false
    updateViewportSize()
    snapTransform(fitScale.value, 0, 0)
    triggerPrefetch()
    return
  }

  // 从网格进入大图且目标图不同于旧图：立即清掉残留旧图，彻底杜绝打开瞬间闪过另一张图
  if (enteringViewer && imageUrl.value !== null && imageUrl.value !== url) {
    imageUrl.value = null
    resetImageState()
  }

  // 延迟 150ms 再浮现加载指示器：本地常规图解码仅 10–40ms，不会闪一下转圈
  loading.value = false
  loadingTimer = window.setTimeout(() => {
    if (seq === loadSeq) loading.value = true
  }, 150)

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

    const wasEmpty = imageUrl.value === null
    const switchedPhoto = lastLoadedBaseName !== null && lastLoadedBaseName !== props.image.baseName
    naturalWidth.value = probe.naturalWidth
    naturalHeight.value = probe.naturalHeight
    updateViewportSize()
    imageUrl.value = url
    loading.value = false
    lastLoadedBaseName = props.image.baseName

    await nextTick()
    if (seq !== loadSeq) return
    snapTransform(fitScale.value, 0, 0)

    // 首次打开或切到不同照片时给一次轻柔 GPU 淡入；同图切换 JPG/RAW 保持零闪烁原地对齐对比
    if ((wasEmpty || switchedPhoto) && imgRef.value && !prefersReducedMotion()) {
      imgRef.value.animate(
        [{ opacity: wasEmpty ? 0 : 0.72 }, { opacity: 1 }],
        { duration: wasEmpty ? 140 : 120, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
      )
    }

    triggerPrefetch()
  } catch (e) {
    if (seq !== loadSeq) return
    clearLoadingTimer()
    console.error('Failed to load image:', e)
    imageUrl.value = null
    loading.value = false
    loadFailed.value = true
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
  resetTransform: () => resetTransform(false),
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
    <!-- 顶部纯平半透明缩放胶囊（无 backdrop-filter，缩放 40MP 原图零重模糊开销） -->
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
        title="适应窗口 (Ctrl+0)"
        aria-label="适应窗口"
        @click="resetTransform(false)"
      >
        <span ref="scaleReadoutRef">{{ scalePercent }}</span>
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

    <!-- 左右无框悬空柔光翻页箭头 -->
    <button
      v-if="image && canPrev"
      type="button"
      class="nav-arrow nav-arrow--left"
      title="上一张 (←)"
      aria-label="上一张"
      @mousedown.stop
      @click.stop="emit('navigate', -1)"
    >
      <ChevronLeft class="h-6 w-6" aria-hidden="true" />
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
      <ChevronRight class="h-6 w-6" aria-hidden="true" />
    </button>

    <div ref="viewportRef" class="viewer-viewport" @dblclick="onViewportDblClick">
      <template v-if="!image">
        <div class="viewer-empty-state">
          <ImageOff class="h-12 w-12 opacity-30" aria-hidden="true" />
          <p>选择图像以预览</p>
        </div>
      </template>
      <template v-else-if="imageUrl">
        <img
          ref="imgRef"
          :src="imageUrl"
          :alt="image.baseName"
          class="viewer-img"
          :class="{
            'viewer-img--grab': isPanEnabled && !isDragging,
            'viewer-img--grabbing': isPanEnabled && isDragging,
          }"
          draggable="false"
          :style="{
            width: naturalWidth > 0 ? `${naturalWidth}px` : 'auto',
            height: naturalHeight > 0 ? `${naturalHeight}px` : 'auto',
          }"
          @load="onImageLoad"
          @error="() => { imageUrl = null; loadFailed = true }"
        />
        <!-- 仅当新图解码超过 150ms（例如冷解码大图 TIF）时才浮现轻量指示器，不卸载当前画面 -->
        <div v-if="loading" class="viewer-loading-pill" role="status" aria-live="polite">
          <Loader2 class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          <span>加载中…</span>
        </div>
      </template>
      <template v-else-if="loading">
        <div class="viewer-loading">
          <Loader2 class="h-8 w-8 animate-spin" aria-hidden="true" />
          <span>加载图像…</span>
        </div>
      </template>
      <template v-else-if="loadFailed">
        <div class="viewer-empty-state">
          <ImageOff class="h-12 w-12 opacity-30" aria-hidden="true" />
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
  border-radius: 7px;
  background: rgb(20 19 17 / 0.86);
  border: 1px solid rgb(255 244 228 / 0.12);
  color: #f2eee6;
  opacity: 0.82;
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
  border-radius: 5px;
  background: transparent;
  color: #e2dcd2;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: var(--font-weight-semibold);
  cursor: pointer;
  transition: background-color var(--transition-fast), color var(--transition-fast), transform var(--transition-fast);
}

.zoom-btn:hover:not(:disabled),
.zoom-ratio-btn:hover {
  background: rgb(255 246 232 / 0.12);
  color: #ffffff;
}

.zoom-btn:active:not(:disabled),
.zoom-ratio-btn:active {
  transform: scale(0.94);
}

.zoom-btn:disabled {
  opacity: 0.32;
  cursor: not-allowed;
}

.zoom-scale-btn {
  min-width: 48px;
  height: 26px;
  padding: 0 6px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: #f2eee6;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: var(--font-weight-medium);
  cursor: pointer;
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.zoom-scale-btn:hover {
  background: rgb(255 246 232 / 0.12);
  color: #ffffff;
}

.zoom-scale-btn--active,
.zoom-ratio-btn--active {
  color: #e09a3e;
}

.zoom-divider {
  width: 1px;
  height: 12px;
  margin: 0 2px;
  background: rgb(255 244 228 / 0.16);
}

/* Borderless Floating Edge Chevrons */
.nav-arrow {
  position: absolute;
  top: 50%;
  transform: translateY(-50%);
  z-index: var(--z-docked);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 42px;
  height: 68px;
  padding: 0;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: var(--foreground);
  filter: drop-shadow(0 1px 5px rgb(255 252 246 / 0.92));
  cursor: pointer;
  opacity: 0;
  transition: opacity 180ms ease, transform 180ms var(--ease-out-expo);
}

:global(.dark) .nav-arrow {
  color: #f0ece4;
  filter: drop-shadow(0 2px 7px rgb(0 0 0 / 0.72));
}

.image-viewer:hover .nav-arrow,
.nav-arrow:focus-visible {
  opacity: 0.72;
}

.nav-arrow:hover {
  opacity: 1 !important;
  transform: translateY(-50%) scale(1.08);
}

.nav-arrow:active {
  transform: translateY(-50%) scale(0.96);
}

.nav-arrow--left {
  left: 10px;
}

.nav-arrow--right {
  right: 10px;
}

.viewer-empty-state,
.viewer-loading {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: var(--spacing-md);
  color: var(--muted-foreground);
  font-size: 13.5px;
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
  padding: 6px 12px;
  border-radius: 999px;
  background: rgb(20 19 17 / 0.88);
  border: 1px solid rgb(255 244 228 / 0.12);
  color: #f2eee6;
  font-size: 12px;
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
  max-width: none;
  max-height: none;
  border-radius: 3px;
  box-shadow: var(--shadow-lg);
  flex-shrink: 0;
  transform-origin: center center;
  will-change: transform;
  cursor: default;
}

.viewer-img--grab {
  cursor: grab;
}

.viewer-img--grabbing {
  cursor: grabbing;
}
</style>
