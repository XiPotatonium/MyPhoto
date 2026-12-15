<script setup lang="ts">
import { ref, watch, computed, onMounted, onUnmounted } from 'vue'
import { ImageOff, Loader2, ZoomIn, ZoomOut } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'
import { ButtonGroup } from '@/components/ui/button-group'
import type { ImageGroup } from '../../types/image'
import { buildPhotoUrl } from '../../utils/mediaUrl'

const props = withDefaults(defineProps<{
  image: ImageGroup | null
  format: 'jpg' | 'raw'
  /** 仅在 view 模式下激活加载，避免 browse 模式单击缩略图时白白解码几十 MB 原图 */
  active?: boolean
  /** 相邻图片路径，用于切图后静默预加载前后两张 */
  prefetchPaths?: string[]
}>(), {
  active: true,
  prefetchPaths: () => [],
})

const viewportRef = ref<HTMLDivElement>()
const imgRef = ref<HTMLImageElement>()

const imageUrl = ref<string | null>(null)
const loading = ref(false)

// 图片固有尺寸（原始像素）
const naturalWidth = ref(0)
const naturalHeight = ref(0)
// 视口尺寸
const viewportWidth = ref(0)
const viewportHeight = ref(0)

// 相对于原始像素的缩放比例（1.0 = 1:1 原始像素）
const pixelScale = ref(1)
const MAX_PIXEL_SCALE = 2
const ZOOM_STEP = 0.15

const translateX = ref(0)
const translateY = ref(0)
const isDragging = ref(false)
const isWheelZooming = ref(false)
let wheelZoomTimer: number | null = null
const dragStartX = ref(0)
const dragStartY = ref(0)
const dragStartTranslateX = ref(0)
const dragStartTranslateY = ref(0)

// 适应窗口的缩放比例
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

// 是否可以拖拽：图片缩放后实际尺寸超过视口时才可拖拽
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

function onWheel(e: WheelEvent) {
  e.preventDefault()
  if (!viewportRef.value || naturalWidth.value === 0) return

  // 以鼠标光标为中心缩放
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
  if (!isPanEnabled.value) return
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
  imageUrl.value = null
})

let loadSeq = 0
// 保持相邻图预解码引用，防止被 GC 过早回收
let prefetchedImages: HTMLImageElement[] = []

function triggerPrefetch() {
  for (const prev of prefetchedImages) {
    prev.src = ''
  }
  if (!props.active || !props.prefetchPaths.length) {
    prefetchedImages = []
    return
  }
  prefetchedImages = props.prefetchPaths.slice(0, 2).map((path) => {
    const img = new Image()
    img.decoding = 'async'
    const url = buildPhotoUrl(path)
    if (url) img.src = url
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

async function loadImage() {
  const seq = ++loadSeq

  if (!props.active) {
    loading.value = false
    return
  }

  if (!props.image) {
    imageUrl.value = null
    resetImageState()
    return
  }

  const preferred = props.format === 'jpg' ? props.image.jpgPath : props.image.rawPath
  const filePath = preferred || props.image.jpgPath || props.image.rawPath
  if (!filePath) {
    imageUrl.value = null
    resetImageState()
    return
  }

  const url = buildPhotoUrl(filePath, props.image.modifiedTime)
  if (!url) {
    imageUrl.value = null
    resetImageState()
    return
  }

  loading.value = true
  try {
    // 预解码：直接通过 photo:// 二进制协议加载，零 ArrayBuffer/Blob 拷贝
    const probe = new Image()
    probe.src = url
    try {
      await probe.decode()
    } catch {
      // 预解码失败时交由 <img> load 事件兜底
    }
    if (seq !== loadSeq) return

    naturalWidth.value = probe.naturalWidth
    naturalHeight.value = probe.naturalHeight
    updateViewportSize()
    pixelScale.value = fitScale.value
    translateX.value = 0
    translateY.value = 0
    imageUrl.value = url
    triggerPrefetch()
  } catch (e) {
    if (seq !== loadSeq) return
    console.error('Failed to load image:', e)
    imageUrl.value = null
    resetImageState()
  } finally {
    if (seq === loadSeq) loading.value = false
  }
}

watch(
  () => [props.active, props.image?.baseName, props.image?.jpgPath, props.image?.rawPath, props.image?.modifiedTime, props.format],
  loadImage,
  { immediate: true },
)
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
    <!-- 缩放控件 -->
    <div v-if="image && !loading && imageUrl" class="viewer-zoom-controls">
      <ButtonGroup class="viewer-zoom-controls-group">
        <Button
          variant="ghost"
          size="icon-sm"
          :disabled="!canZoomOut"
          @click="zoomOut"
          title="缩小"
        >
          <ZoomOut class="h-4 w-4" />
        </Button>
        <Button
          variant="ghost"
          size="sm"
          class="viewer-scale-btn"
          :class="{ 'viewer-scale-active': isZoomed }"
          @click="resetTransform"
          title="恢复初始状态"
        >
          <span class="viewer-scale-text">{{ scalePercent }}</span>
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          :disabled="!canZoomIn"
          @click="zoomIn"
          title="放大"
        >
          <ZoomIn class="h-4 w-4" />
        </Button>
      </ButtonGroup>
    </div>

    <div ref="viewportRef" class="viewer-viewport">
      <template v-if="!image">
        <div class="viewer-empty-state">
          <ImageOff class="h-16 w-16 text-muted-foreground/30" />
          <p>选择图像以预览</p>
        </div>
      </template>
      <template v-else-if="loading">
        <div class="viewer-loading">
          <Loader2 class="h-10 w-10 animate-spin text-muted-foreground" />
          <span>加载图像...</span>
        </div>
      </template>
      <template v-else-if="imageUrl">
        <img
          ref="imgRef"
          :src="imageUrl"
          class="viewer-img"
          draggable="false"
          :style="{
            width: naturalWidth > 0 ? `${naturalWidth}px` : 'auto',
            height: naturalHeight > 0 ? `${naturalHeight}px` : 'auto',
            maxWidth: 'none',
            maxHeight: 'none',
            transform: `translate3d(${translateX}px, ${translateY}px, 0) scale(${pixelScale})`,
            transition: isDragging || isWheelZooming ? 'none' : 'transform 150ms ease-out',
            cursor: isPanEnabled ? (isDragging ? 'grabbing' : 'grab') : 'default',
          }"
          @load="onImageLoad"
        />
      </template>
      <template v-else>
        <div class="viewer-empty-state">
          <ImageOff class="h-16 w-16 text-muted-foreground/30" />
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
  top: var(--spacing-4);
  right: var(--spacing-4);
  z-index: var(--z-docked);
  opacity: 0.85;
  transition: opacity var(--transition-fast);
}

.viewer-zoom-controls:hover {
  opacity: 1;
}

.viewer-zoom-controls-group {
  background: var(--card);
  border: 1px solid var(--border);
  box-shadow: var(--shadow-md);
  border-radius: var(--radius);
  padding: var(--spacing-1);
  gap: var(--spacing-0-5);
}

.viewer-scale-btn {
  min-width: 3.5rem;
  font-variant-numeric: tabular-nums;
}

.viewer-scale-text {
  font-size: var(--font-size-xs);
  font-weight: var(--font-weight-medium);
  color: var(--muted-foreground);
}

.viewer-scale-active .viewer-scale-text {
  color: var(--primary);
}

.viewer-empty-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: var(--spacing-md);
  color: var(--muted-foreground);
  font-size: var(--font-size-sm);
}

.viewer-loading {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: var(--spacing-md);
  color: var(--muted-foreground);
  font-size: var(--font-size-sm);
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
