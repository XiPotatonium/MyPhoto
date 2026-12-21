<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import {
  AlertTriangle,
  ChevronLeft,
  ChevronRight,
  Columns2,
  ImageOff,
  Loader2,
  Maximize2,
  Sparkles,
  ZoomIn,
  ZoomOut,
} from 'lucide-vue-next'
import type { ImageGroup } from '../../types/image'
import { useEditorStore } from '../../editor/store'
import { WebGpuEditRenderer } from '../../editor/webgpuRenderer'
import {
  computeGeometryLayout,
  mapDisplayUvToSourceUv,
  type GeometryLayout,
} from '../../editor/math'
import { FILM_ASPECT_PRESETS, type CropRect } from '../../editor/types'
import { buildPhotoUrl } from '../../utils/mediaUrl'

const props = withDefaults(
  defineProps<{
    image: ImageGroup | null
    filePath: string | null
    /** 是否处于单图查看态（viewMode === 'view'） */
    active: boolean
    /** 右侧胶片调色面板是否展开（仅控制编辑快捷按钮、裁剪/吸管交互与直方图刷新，不卸载画布） */
    editPanelOpen: boolean
    canPrev?: boolean
    canNext?: boolean
  }>(),
  {
    canPrev: false,
    canNext: false,
  },
)

const emit = defineEmits<{
  navigate: [direction: -1 | 1]
}>()

const editor = useEditorStore()

const viewportRef = ref<HTMLDivElement | null>(null)
const canvasRef = ref<HTMLCanvasElement | null>(null)
const fallbackImgRef = ref<HTMLImageElement | null>(null)

let renderer: WebGpuEditRenderer | null = null
let rendererReady = false
let resizeObserver: ResizeObserver | null = null
let renderRafId: number | null = null
let zoomRafId: number | null = null
let wasActive = false
let inactiveClearTimer: number | null = null

// 降级模式：仅当 WebGPU 初始化彻底失败时在同一个视口与同一套缩放控件下改用 <img> 展示
const useImgFallback = ref(false)
const fallbackUrl = ref<string | null>(null)
const fallbackNaturalW = ref(0)
const fallbackNaturalH = ref(0)
const fallbackFailed = ref(false)
const fallbackLoading = ref(false)

const viewportW = ref(0)
const viewportH = ref(0)
const scale = ref(1)
const tx = ref(0)
const ty = ref(0)

// 平滑阻尼缩放动画目标（滚轮 / 按钮 / 1:1 丝滑阻尼；触控板捏合与拖拽平移零延迟跟手）
let targetScale = 1
let targetTx = 0
let targetTy = 0

const MAX_SCALE = 4
const ZOOM_STEP = 0.18

const isPanning = ref(false)
let panStartX = 0
let panStartY = 0
let panBaseTx = 0
let panBaseTy = 0

// 延迟 150ms 再浮现底部轻量加载胶囊，常规本地图解码零闪烁
const showLoadingPill = ref(false)
let loadingPillTimer: number | null = null

function clearLoadingPillTimer() {
  if (loadingPillTimer !== null) {
    window.clearTimeout(loadingPillTimer)
    loadingPillTimer = null
  }
}

function clearInactiveTimer() {
  if (inactiveClearTimer !== null) {
    window.clearTimeout(inactiveClearTimer)
    inactiveClearTimer = null
  }
}

function prefersReducedMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
}

// 裁剪框交互状态（仅在编辑面板打开且激活裁剪工具时启用）
type CropHandle = 'move' | 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w'
const cropDragHandle = ref<CropHandle | null>(null)
let cropStartRect: CropRect = { x: 0, y: 0, w: 1, h: 1 }
let cropStartClientX = 0
let cropStartClientY = 0

const isCropMode = computed(() => props.editPanelOpen && editor.state.toolMode === 'crop')
const isPickerMode = computed(
  () =>
    props.editPanelOpen &&
    (editor.state.toolMode === 'wb-picker' || editor.state.toolMode === 'film-base-picker'),
)

const currentGeometry = computed<GeometryLayout | null>(() => {
  const meta = editor.state.sourceMeta
  if (!meta) return null
  return computeGeometryLayout(meta.origWidth, meta.origHeight, editor.state.params.geometry)
})

const hasDisplayContent = computed(() => {
  if (useImgFallback.value) return !!fallbackUrl.value && fallbackNaturalW.value > 0
  return !!editor.state.sourceMeta
})

const displaySize = computed(() => {
  if (useImgFallback.value) {
    return {
      w: Math.max(fallbackNaturalW.value, 1),
      h: Math.max(fallbackNaturalH.value, 1),
    }
  }
  const g = currentGeometry.value
  if (!g) return { w: 1, h: 1 }
  return isCropMode.value
    ? { w: g.rotatedWidth, h: g.rotatedHeight }
    : { w: g.outputWidth, h: g.outputHeight }
})

// 统一 Fit 留白：无论无面板、照片信息页还是胶片调色页均恒定为 12px，仅主动打开裁剪框时为手柄让出 36px
const fitScale = computed(() => {
  const vw = viewportW.value
  const vh = viewportH.value
  const { w, h } = displaySize.value
  if (vw <= 0 || vh <= 0 || w <= 0 || h <= 0) return 1
  const pad = isCropMode.value ? 36 : 12
  return Math.min(Math.max(vw - pad * 2, 1) / w, Math.max(vh - pad * 2, 1) / h)
})

const scalePercent = computed(() => `${Math.round(scale.value * 100)}%`)
const isZoomed = computed(() => Math.abs(scale.value - fitScale.value) > 0.002)
const isAtOneToOne = computed(() => Math.abs(scale.value - 1) < 0.01)
const canZoomIn = computed(() => scale.value < MAX_SCALE - 0.001)
const canZoomOut = computed(() => scale.value > fitScale.value + 0.001)

/// 图像在视口中的精确 CSS 像素包围盒（供吸管坐标换算、拖拽判定与裁剪叠加框精准对齐）
const imageBoxPx = computed(() => {
  const { w, h } = displaySize.value
  const drawW = w * scale.value
  const drawH = h * scale.value
  const left = (viewportW.value - drawW) / 2 + tx.value
  const top = (viewportH.value - drawH) / 2 + ty.value
  return { left, top, width: drawW, height: drawH }
})

const canPan = computed(() => {
  if (!hasDisplayContent.value || isCropMode.value || isPickerMode.value) return false
  const box = imageBoxPx.value
  return box.width > viewportW.value + 1 || box.height > viewportH.value + 1
})

const activeCropRect = computed<CropRect>(() => {
  return editor.state.params.geometry.crop ?? { x: 0, y: 0, w: 1, h: 1 }
})

const cropOverlayStyle = computed(() => {
  const box = imageBoxPx.value
  const c = activeCropRect.value
  return {
    left: `${box.left + c.x * box.width}px`,
    top: `${box.top + c.y * box.height}px`,
    width: `${c.w * box.width}px`,
    height: `${c.h * box.height}px`,
  }
})

const hdrStatusText = computed(() => {
  if (!editor.state.params.hdr.enabled) return 'SDR'
  if (editor.state.hdrCanvasActive && editor.state.displayIsHdr) return 'HDR 真显'
  if (editor.state.hdrCanvasActive) return 'HDR 扩展'
  return 'HDR (SDR屏)'
})

const showHdrBadge = computed(() => {
  if (useImgFallback.value || !editor.state.sourceMeta) return false
  return props.editPanelOpen || editor.state.params.hdr.enabled || editor.state.sourceMeta.isNativeHdr
})

const loadingPillText = computed(() => {
  if (editor.state.upgradingFullRes && !editor.state.loadingSource) {
    return '正在加载原尺寸细节…'
  }
  return '加载中…'
})

// ── 统一视口尺寸与缩放/平移引擎 ──────────────────────────────────────────────

function updateViewportMetrics() {
  const el = viewportRef.value
  if (!el) return
  viewportW.value = el.clientWidth
  viewportH.value = el.clientHeight
}

function maybeUpgradeFullResolution() {
  if (useImgFallback.value || viewportW.value <= 0 || viewportH.value <= 0) return
  const meta = editor.state.sourceMeta
  if (!meta || !renderer || meta.isFullResolution) return
  const dpr = Math.max(window.devicePixelRatio || 1, 1)
  const displayedPhysMax = Math.max(meta.origWidth, meta.origHeight) * scale.value * dpr
  const loadedMax = Math.max(meta.width, meta.height)
  if (displayedPhysMax > loadedMax * 1.05) {
    void editor.ensureFullResolution(renderer.getMaxTextureDim())
  }
}

function applyFallbackImgTransform() {
  if (fallbackImgRef.value) {
    fallbackImgRef.value.style.transform = `translate3d(${tx.value}px, ${ty.value}px, 0) scale(${scale.value})`
  }
}

function renderNow(updateHist = false) {
  if (useImgFallback.value) {
    applyFallbackImgTransform()
    return
  }
  if (!renderer || !editor.state.sourceMeta || viewportW.value <= 0 || viewportH.value <= 0) return
  renderer.render(
    {
      params: editor.state.params,
      scale: scale.value,
      tx: tx.value,
      ty: ty.value,
      cssWidth: viewportW.value,
      cssHeight: viewportH.value,
      bypassEdits: editor.state.showBefore,
      showClipping: props.editPanelOpen && editor.state.showClipping,
      cropOverlayMode: isCropMode.value,
    },
    updateHist && props.editPanelOpen,
  )
}

let pendingHistUpdate = false
function scheduleRender(updateHist = false) {
  if (updateHist) pendingHistUpdate = true
  if (renderRafId !== null) return
  renderRafId = window.requestAnimationFrame(() => {
    renderRafId = null
    if (!useImgFallback.value && (viewportW.value <= 0 || viewportH.value <= 0)) {
      return
    }
    const wantHist = pendingHistUpdate
    pendingHistUpdate = false
    renderNow(wantHist)
  })
}

function stopZoomAnimation() {
  if (zoomRafId !== null) {
    window.cancelAnimationFrame(zoomRafId)
    zoomRafId = null
  }
  targetScale = scale.value
  targetTx = tx.value
  targetTy = ty.value
}

function snapTransform(nextScale: number, nextTx: number, nextTy: number) {
  stopZoomAnimation()
  scale.value = nextScale
  tx.value = nextTx
  ty.value = nextTy
  targetScale = nextScale
  targetTx = nextTx
  targetTy = nextTy
  maybeUpgradeFullResolution()
  scheduleRender(false)
}

function stepZoomAnimation() {
  const ds = targetScale - scale.value
  const dx = targetTx - tx.value
  const dy = targetTy - ty.value

  if (Math.abs(ds) < 0.0005 && Math.abs(dx) < 0.25 && Math.abs(dy) < 0.25) {
    scale.value = targetScale
    tx.value = targetTx
    ty.value = targetTy
    zoomRafId = null
    maybeUpgradeFullResolution()
    renderNow(false)
    return
  }

  const k = 0.28
  scale.value += ds * k
  tx.value += dx * k
  ty.value += dy * k
  renderNow(false)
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
  if (zoomRafId === null) {
    zoomRafId = window.requestAnimationFrame(stepZoomAnimation)
  }
}

function resetTransform(immediate = false) {
  if (immediate) {
    snapTransform(fitScale.value, 0, 0)
  } else {
    animateTransformTo(fitScale.value, 0, 0)
  }
}

function applyZoom(nextScale: number, anchorX = 0, anchorY = 0, immediate = false) {
  const clamped = Math.min(Math.max(nextScale, fitScale.value), MAX_SCALE)
  const baseScale = zoomRafId !== null ? targetScale : scale.value
  const baseTx = zoomRafId !== null ? targetTx : tx.value
  const baseTy = zoomRafId !== null ? targetTy : ty.value

  if (Math.abs(clamped - baseScale) < 1e-5) return

  if (clamped <= fitScale.value + 0.001) {
    if (immediate) snapTransform(fitScale.value, 0, 0)
    else animateTransformTo(fitScale.value, 0, 0)
    return
  }

  const ratio = clamped / baseScale
  const nextTx = anchorX - (anchorX - baseTx) * ratio
  const nextTy = anchorY - (anchorY - baseTy) * ratio
  if (immediate) {
    snapTransform(clamped, nextTx, nextTy)
  } else {
    animateTransformTo(clamped, nextTx, nextTy)
  }
}

function zoomIn() {
  const baseScale = zoomRafId !== null ? targetScale : scale.value
  if (baseScale >= MAX_SCALE - 0.001) return
  applyZoom(baseScale * (1 + ZOOM_STEP))
}

function zoomOut() {
  const baseScale = zoomRafId !== null ? targetScale : scale.value
  if (baseScale <= fitScale.value + 0.001) return
  applyZoom(baseScale / (1 + ZOOM_STEP))
}

function toggleOneToOne(anchorX = 0, anchorY = 0) {
  if (!hasDisplayContent.value) return
  const baseScale = zoomRafId !== null ? targetScale : scale.value
  if (Math.abs(baseScale - fitScale.value) > 0.002) {
    resetTransform(false)
  } else {
    const target = fitScale.value < 0.99 ? 1 : 2
    applyZoom(target, anchorX, anchorY)
  }
}

// ── 鼠标滚轮 / 触控板捏合 / 双击 / 拖拽平移 / 吸管采样 ───────────────────────

function onWheel(e: WheelEvent) {
  e.preventDefault()
  if (!viewportRef.value || !hasDisplayContent.value) return
  const rect = viewportRef.value.getBoundingClientRect()
  const anchorX = e.clientX - rect.left - rect.width / 2
  const anchorY = e.clientY - rect.top - rect.height / 2

  const baseScale = zoomRafId !== null ? targetScale : scale.value
  if (e.ctrlKey) {
    // macOS 触控板双指捏合：连续零延迟直出
    const factor = Math.exp(-e.deltaY * 0.012)
    applyZoom(baseScale * factor, anchorX, anchorY, true)
  } else {
    const factor = e.deltaY > 0 ? 1 / (1 + ZOOM_STEP) : 1 + ZOOM_STEP
    applyZoom(baseScale * factor, anchorX, anchorY, false)
  }
}

function onDblClick(e: MouseEvent) {
  if (isPickerMode.value || isCropMode.value || !viewportRef.value || !hasDisplayContent.value) return
  const rect = viewportRef.value.getBoundingClientRect()
  const anchorX = e.clientX - rect.left - rect.width / 2
  const anchorY = e.clientY - rect.top - rect.height / 2
  toggleOneToOne(anchorX, anchorY)
}

function onViewportPointerDown(e: PointerEvent) {
  if (e.button !== 0 || !viewportRef.value) return
  const rect = viewportRef.value.getBoundingClientRect()
  const localX = e.clientX - rect.left
  const localY = e.clientY - rect.top

  // 吸管采样：精准映射到源图像素坐标
  if (isPickerMode.value && currentGeometry.value) {
    const box = imageBoxPx.value
    const fragU = (localX - box.left) / Math.max(box.width, 1)
    const fragV = (localY - box.top) / Math.max(box.height, 1)
    if (fragU >= 0 && fragU <= 1 && fragV >= 0 && fragV <= 1) {
      const mapped = mapDisplayUvToSourceUv(fragU, fragV, currentGeometry.value, isCropMode.value)
      if (mapped.inBounds) {
        void editor.applySampleAtSourceUv(mapped.u, mapped.v)
      }
    }
    return
  }

  if (isCropMode.value || !canPan.value) return

  stopZoomAnimation()
  isPanning.value = true
  panStartX = e.clientX
  panStartY = e.clientY
  panBaseTx = tx.value
  panBaseTy = ty.value
  ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
}

function onViewportPointerMove(e: PointerEvent) {
  if (!isPanning.value) return
  tx.value = panBaseTx + (e.clientX - panStartX)
  ty.value = panBaseTy + (e.clientY - panStartY)
  targetTx = tx.value
  targetTy = ty.value
  scheduleRender(false)
}

function onViewportPointerUp(e: PointerEvent) {
  if (!isPanning.value) return
  isPanning.value = false
  ;(e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId)
}

// ── 裁剪框 8 控制点拖拽 ─────────────────────────────────────────────────────

function getLockedTargetRatio(): number | null {
  const id = editor.state.cropAspectId
  if (id === 'free') return null
  const g = currentGeometry.value
  if (id === 'original') {
    return g ? g.rotatedWidth / Math.max(g.rotatedHeight, 1) : null
  }
  const preset = FILM_ASPECT_PRESETS.find((p) => p.id === id)
  if (!preset || preset.ratio === null || preset.ratio <= 0) return null
  if (g && g.rotatedHeight > g.rotatedWidth && preset.ratio > 1) {
    return 1 / preset.ratio
  }
  return preset.ratio
}

function startCropDrag(handle: CropHandle, e: PointerEvent) {
  e.stopPropagation()
  if (e.button !== 0) return
  cropDragHandle.value = handle
  cropStartRect = { ...activeCropRect.value }
  cropStartClientX = e.clientX
  cropStartClientY = e.clientY
  editor.beginGesture()
  ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
}

function moveCropDrag(e: PointerEvent) {
  const handle = cropDragHandle.value
  if (!handle) return
  const box = imageBoxPx.value
  if (box.width <= 1 || box.height <= 1) return

  const dx = (e.clientX - cropStartClientX) / box.width
  const dy = (e.clientY - cropStartClientY) / box.height
  const minSize = 0.05
  let { x, y, w, h } = cropStartRect

  if (handle === 'move') {
    x = Math.min(Math.max(x + dx, 0), 1 - w)
    y = Math.min(Math.max(y + dy, 0), 1 - h)
  } else {
    let left = x
    let top = y
    let right = x + w
    let bottom = y + h

    if (handle.includes('w')) left = Math.min(Math.max(left + dx, 0), right - minSize)
    if (handle.includes('e')) right = Math.max(Math.min(right + dx, 1), left + minSize)
    if (handle.includes('n')) top = Math.min(Math.max(top + dy, 0), bottom - minSize)
    if (handle.includes('s')) bottom = Math.max(Math.min(bottom + dy, 1), top + minSize)

    w = right - left
    h = bottom - top

    const targetRatio = getLockedTargetRatio()
    const g = currentGeometry.value
    if (targetRatio && g) {
      const imgAspect = g.rotatedWidth / Math.max(g.rotatedHeight, 1)
      const uvRatio = targetRatio / imgAspect
      if (handle === 'n' || handle === 's') {
        w = Math.min(h * uvRatio, 1)
        const cx = (left + right) / 2
        left = Math.min(Math.max(cx - w / 2, 0), 1 - w)
        h = w / uvRatio
        if (handle === 'n') top = bottom - h
        else bottom = top + h
      } else {
        h = w / uvRatio
        if (top + h > 1) {
          h = 1 - top
          w = h * uvRatio
        }
        if (handle.includes('n')) top = Math.max(0, bottom - h)
        if (handle.includes('w')) left = Math.max(0, right - w)
      }
    }

    x = Math.max(0, Math.min(left, 1 - minSize))
    y = Math.max(0, Math.min(top, 1 - minSize))
    w = Math.max(minSize, Math.min(w, 1 - x))
    h = Math.max(minSize, Math.min(h, 1 - y))
  }

  editor.mutateLive((p) => {
    p.geometry.crop = { x, y, w, h }
  })
}

function endCropDrag(e: PointerEvent) {
  if (!cropDragHandle.value) return
  ;(e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId)
  cropDragHandle.value = null
  editor.commitGesture('调整裁剪区域')
}

// ── WebGPU 不可用时的 <img> 兜底加载 ─────────────────────────────────────────

let fallbackSeq = 0
async function loadFallbackImage(path: string | null) {
  const seq = ++fallbackSeq
  fallbackFailed.value = false
  if (!path) {
    fallbackUrl.value = null
    fallbackNaturalW.value = 0
    fallbackNaturalH.value = 0
    fallbackLoading.value = false
    return
  }
  const url = buildPhotoUrl(path, props.image?.modifiedTime)
  if (!url) {
    fallbackFailed.value = true
    fallbackLoading.value = false
    return
  }
  if (fallbackUrl.value === url && fallbackNaturalW.value > 0) {
    updateViewportMetrics()
    snapTransform(fitScale.value, 0, 0)
    return
  }
  fallbackLoading.value = true
  try {
    const probe = new Image()
    probe.src = url
    try {
      await probe.decode()
    } catch {
      // 交给 <img> load 兜底
    }
    if (seq !== fallbackSeq) return
    fallbackNaturalW.value = probe.naturalWidth
    fallbackNaturalH.value = probe.naturalHeight
    fallbackUrl.value = url
    fallbackLoading.value = false
    updateViewportMetrics()
    snapTransform(fitScale.value, 0, 0)
  } catch {
    if (seq !== fallbackSeq) return
    fallbackLoading.value = false
    fallbackFailed.value = true
  }
}

function onFallbackImgLoad() {
  if (fallbackImgRef.value && fallbackNaturalW.value === 0) {
    fallbackNaturalW.value = fallbackImgRef.value.naturalWidth
    fallbackNaturalH.value = fallbackImgRef.value.naturalHeight
    updateViewportMetrics()
    snapTransform(fitScale.value, 0, 0)
  } else {
    applyFallbackImgTransform()
  }
}

// ── 生命周期与渲染同步 ──────────────────────────────────────────────────────

onMounted(async () => {
  updateViewportMetrics()
  if (viewportRef.value) {
    resizeObserver = new ResizeObserver(() => {
      const wasFit = Math.abs(scale.value - fitScale.value) <= 0.002 && zoomRafId === null
      updateViewportMetrics()
      if (wasFit && hasDisplayContent.value) {
        snapTransform(fitScale.value, 0, 0)
      } else {
        maybeUpgradeFullResolution()
        scheduleRender(false)
      }
    })
    resizeObserver.observe(viewportRef.value)
  }

  if (canvasRef.value) {
    renderer = new WebGpuEditRenderer(canvasRef.value)
    renderer.setHistogramCallback((hist) => editor.setHistogram(hist))
    try {
      const caps = await renderer.init()
      editor.setWebGpuStatus(caps.hdrCanvasActive, caps.displayIsHdr, null)
      const r = renderer
      editor.registerGpuBridge({
        getMaxTextureDim: () => r.getMaxTextureDim(),
        hasCached: (p) => r.hasCachedSource(p),
        activateCached: (p) => r.activateCachedSource(p),
        uploadAndActivate: (p, input) => r.uploadAndActivateSource(p, input),
        preheat: (p, input, film) => r.preheatSource(p, input, film),
        sampleLinearRgb5x5: (u, v) => r.sampleLinearRgb5x5(u, v),
        clearActiveScreen: () => r.clearActiveScreen(),
        clearAll: () => r.clearSource(),
      })
      rendererReady = true
      if (props.active && props.filePath) {
        void editor.openFile(props.filePath)
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err)
      editor.setWebGpuStatus(false, false, msg)
      editor.registerGpuBridge(null)
      useImgFallback.value = true
      rendererReady = true
      renderer.destroy()
      renderer = null
      if (props.active && props.filePath) {
        void loadFallbackImage(props.filePath)
      }
    }
  }
})

onUnmounted(() => {
  clearLoadingPillTimer()
  clearInactiveTimer()
  stopZoomAnimation()
  resizeObserver?.disconnect()
  if (renderRafId !== null) window.cancelAnimationFrame(renderRafId)
  editor.cancelPreheat()
  editor.registerGpuBridge(null)
  rendererReady = false
  renderer?.destroy()
  renderer = null
})

// 监听单图活跃态与目标文件路径变化（与右侧面板信息/编辑切换完全解耦，切 tab 零重载）
watch(
  () => [props.active, props.filePath] as const,
  ([active, filePath]) => {
    const enteringViewer = active && !wasActive
    wasActive = active
    clearInactiveTimer()

    if (!active) {
      editor.cancelPreheat()
      // 退出单图回网格：等 240ms 折叠过渡结束后释放显存池，保留 GPUDevice 常驻
      inactiveClearTimer = window.setTimeout(() => {
        inactiveClearTimer = null
        if (!props.active) {
          void editor.releaseSource()
          if (useImgFallback.value) {
            void loadFallbackImage(null)
          }
        }
      }, 240)
      return
    }

    if (useImgFallback.value) {
      void loadFallbackImage(filePath)
      return
    }

    if (!rendererReady) return

    // 从网格进入另一张新图时先清掉旧帧（不动缓存池），避免打开瞬间闪过上次那张图
    if (enteringViewer && editor.state.filePath && editor.state.filePath !== filePath) {
      renderer?.clearActiveScreen()
    }

    if (filePath) {
      if (
        enteringViewer &&
        editor.state.filePath === filePath &&
        editor.state.sourceMeta &&
        renderer?.hasCachedSource(filePath)
      ) {
        renderer.activateCachedSource(filePath)
        updateViewportMetrics()
        snapTransform(fitScale.value, 0, 0)
        scheduleRender(props.editPanelOpen)
      } else {
        void editor.openFile(filePath)
      }
    } else {
      void editor.releaseSource()
    }
  },
  { immediate: true },
)

// 切换到新照片（无论显存瞬切命中还是冷加载完成）时重置 Fit 视图并首帧渲染
watch(
  () => editor.state.sourceEpoch,
  () => {
    if (!props.active || useImgFallback.value || !editor.state.sourceMeta) return
    updateViewportMetrics()
    snapTransform(fitScale.value, 0, 0)
    scheduleRender(props.editPanelOpen)
  },
)

// 编辑参数变化或超大图原地升级全分辨率时实时重绘（不重置缩放和平移焦点）
watch(
  () => editor.state.renderVersion,
  () => {
    if (!props.active || useImgFallback.value) return
    scheduleRender(props.editPanelOpen)
  },
)

// 切换到胶片调色面板时，仅按需补算直方图或恢复裁切警示叠加（画布本身零重载、零位移）
watch(
  () => props.editPanelOpen,
  (open) => {
    if (!props.active || useImgFallback.value) return
    if (open) {
      if (editor.state.sourceMeta && (!editor.histogram.value || editor.state.showClipping)) {
        scheduleRender(!editor.histogram.value)
      }
    } else if (editor.state.showClipping) {
      // 退出编辑面板时隐藏裁切警示红蓝叠加
      scheduleRender(false)
    }
  },
)

// 进入/退出裁剪工具态时仅重新贴合裁剪视图留白
watch(isCropMode, () => {
  if (!hasDisplayContent.value) return
  snapTransform(fitScale.value, 0, 0)
  scheduleRender(false)
})

// 延迟 150ms 显示底部轻量加载胶囊
watch(
  () => [
    useImgFallback.value ? fallbackLoading.value : editor.state.loadingSource,
    editor.state.upgradingFullRes,
  ] as const,
  ([loading, upgrading]) => {
    clearLoadingPillTimer()
    if (!loading && !upgrading) {
      showLoadingPill.value = false
      return
    }
    loadingPillTimer = window.setTimeout(() => {
      loadingPillTimer = null
      const stillLoading = useImgFallback.value
        ? fallbackLoading.value
        : editor.state.loadingSource
      if (stillLoading || editor.state.upgradingFullRes) {
        showLoadingPill.value = true
      }
    }, 150)
  },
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
  <div class="photo-stage" @contextmenu.prevent>
    <!-- 主视口：WebGPU 统一画布（常驻不卸载），降级时无缝切换至同视口 <img> -->
    <div
      ref="viewportRef"
      class="stage-viewport"
      :class="{
        'stage-viewport--picker': isPickerMode,
        'stage-viewport--grab': canPan && !isPanning,
        'stage-viewport--grabbing': isPanning,
      }"
      @wheel.prevent="onWheel"
      @dblclick="onDblClick"
      @pointerdown="onViewportPointerDown"
      @pointermove="onViewportPointerMove"
      @pointerup="onViewportPointerUp"
      @pointercancel="onViewportPointerUp"
    >
      <canvas v-if="!useImgFallback" ref="canvasRef" class="stage-gpu-canvas" />

      <img
        v-else-if="fallbackUrl"
        ref="fallbackImgRef"
        :src="fallbackUrl"
        :alt="image?.baseName ?? ''"
        class="stage-fallback-img"
        draggable="false"
        :style="{
          width: fallbackNaturalW > 0 ? `${fallbackNaturalW}px` : 'auto',
          height: fallbackNaturalH > 0 ? `${fallbackNaturalH}px` : 'auto',
        }"
        @load="onFallbackImgLoad"
        @error="() => { fallbackUrl = null; fallbackFailed = true }"
      />

      <!-- 裁剪交互框（仅编辑态开启裁剪工具时显示三分线与 8 个控制点） -->
      <div
        v-if="isCropMode && editor.state.sourceMeta && !editor.state.loadingSource"
        class="crop-box"
        :style="cropOverlayStyle"
        @pointerdown="startCropDrag('move', $event)"
        @pointermove="moveCropDrag"
        @pointerup="endCropDrag"
        @pointercancel="endCropDrag"
      >
        <div class="crop-grid" aria-hidden="true">
          <span class="crop-line-v" style="left: 33.333%" />
          <span class="crop-line-v" style="left: 66.666%" />
          <span class="crop-line-h" style="top: 33.333%" />
          <span class="crop-line-h" style="top: 66.666%" />
        </div>
        <span
          v-for="h in (['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'] as CropHandle[])"
          :key="h"
          class="crop-handle"
          :class="`crop-handle--${h}`"
          @pointerdown="startCropDrag(h, $event)"
          @pointermove="moveCropDrag"
          @pointerup="endCropDrag"
          @pointercancel="endCropDrag"
        />
      </div>

      <!-- 空态 / 加载失败提示 -->
      <div v-if="!image" class="stage-empty-state">
        <ImageOff class="h-12 w-12 opacity-30" aria-hidden="true" />
        <p>选择图像以预览</p>
      </div>
      <div
        v-else-if="(!useImgFallback && !editor.state.loadingSource && editor.state.loadError) || (useImgFallback && fallbackFailed)"
        class="stage-empty-state"
      >
        <AlertTriangle class="h-8 w-8 opacity-60" aria-hidden="true" />
        <p class="error-title">无法加载该图像</p>
        <p v-if="editor.state.loadError" class="error-desc">{{ editor.state.loadError }}</p>
      </div>
    </div>

    <!-- 左上角按需浮层：画质徽标 + 编辑快捷操作（不占用垂直布局高度，切 tab 零位移） -->
    <div
      v-if="hasDisplayContent && !useImgFallback && (showHdrBadge || editor.state.sourceMeta?.is16Bit || editor.state.sourceMeta?.isFlextight3f || editPanelOpen)"
      class="stage-hud-left"
      @pointerdown.stop
    >
      <span
        v-if="editor.state.sourceMeta?.is16Bit"
        class="hud-pill hud-pill--mono"
        title="保留 16-bit 全精度胶片扫描线性工作流"
      >
        16-BIT
      </span>
      <span v-if="editor.state.sourceMeta?.isFlextight3f" class="hud-pill hud-pill--mono">3F</span>
      <span
        v-if="showHdrBadge"
        class="hud-pill hud-pill--mono"
        :class="editor.state.params.hdr.enabled && 'hud-pill--hdr'"
        :title="editor.state.hdrCanvasActive ? 'WebGPU rgba16float Display-P3 Extended 输出' : '当前屏幕以 SDR 软打样预览，导出仍保留完整 HDR'"
      >
        <Sparkles class="h-3 w-3" aria-hidden="true" />
        {{ hdrStatusText }}
      </span>

      <div v-if="editPanelOpen" class="hud-capsule">
        <button
          type="button"
          class="hud-btn hud-btn--text"
          :class="editor.state.showBefore && 'hud-btn--active'"
          title="按住 \ 键或点击切换原图对比"
          aria-label="原图对比"
          @pointerdown="editor.setShowBefore(true)"
          @pointerup="editor.setShowBefore(false)"
          @pointerleave="editor.setShowBefore(false)"
        >
          <Columns2 class="h-3.5 w-3.5" aria-hidden="true" />
          <span>对比</span>
        </button>
        <span class="hud-divider" aria-hidden="true" />
        <button
          type="button"
          class="hud-btn"
          :class="editor.state.showClipping && 'hud-btn--danger'"
          title="高光/暗部裁切警示 (J)"
          aria-label="高光暗部裁切警示"
          @click="editor.toggleClipping()"
        >
          <AlertTriangle class="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
    </div>

    <!-- 顶部居中上下文状态提示（原图对比 / 吸管采样引导） -->
    <div v-if="editor.state.showBefore" class="stage-hud-center">
      <span class="center-pill">原图对比</span>
    </div>
    <div v-else-if="isPickerMode" class="stage-hud-center">
      <span class="center-pill center-pill--accent">
        {{ editor.state.toolMode === 'wb-picker' ? '点击画面中性灰采样白平衡 (Esc 退出)' : '点击负片空白片基采样去色罩 (Esc 退出)' }}
      </span>
    </div>

    <!-- 右上角唯一常驻缩放胶囊：无面板 / 照片信息 / 胶片调色三态位置、样式与状态 100% 统一 -->
    <div v-if="image && hasDisplayContent" class="stage-zoom-controls" @pointerdown.stop>
      <button
        type="button"
        class="hud-btn"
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
        :class="isZoomed && 'hud-btn--active'"
        title="适应窗口 (Ctrl/Cmd+0)"
        aria-label="适应窗口"
        @click="resetTransform(false)"
      >
        {{ scalePercent }}
      </button>
      <button
        type="button"
        class="hud-btn"
        :disabled="!canZoomIn"
        title="放大 (+)"
        aria-label="放大"
        @click="zoomIn"
      >
        <ZoomIn class="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      <span class="hud-divider" aria-hidden="true" />
      <button
        type="button"
        class="hud-btn zoom-ratio-btn"
        :class="isAtOneToOne && 'hud-btn--active'"
        title="切换 1:1 原始像素 / 适应窗口 (双击图片)"
        aria-label="切换 1:1 与适应窗口"
        @click="toggleOneToOne()"
      >
        <Maximize2 v-if="isZoomed" class="h-3.5 w-3.5" aria-hidden="true" />
        <span v-else>1:1</span>
      </button>
    </div>

    <!-- 统一左右无框悬空柔光翻页箭头（裁剪拖拽态自动隐藏） -->
    <button
      v-if="image && !isCropMode && canPrev"
      type="button"
      class="nav-arrow nav-arrow--left"
      title="上一张 (←)"
      aria-label="上一张"
      @pointerdown.stop
      @click.stop="emit('navigate', -1)"
    >
      <ChevronLeft class="h-6 w-6" aria-hidden="true" />
    </button>
    <button
      v-if="image && !isCropMode && canNext"
      type="button"
      class="nav-arrow nav-arrow--right"
      title="下一张 (→)"
      aria-label="下一张"
      @pointerdown.stop
      @click.stop="emit('navigate', 1)"
    >
      <ChevronRight class="h-6 w-6" aria-hidden="true" />
    </button>

    <!-- 统一底部轻量加载胶囊（仅超过 150ms 时浮现，不遮挡画布） -->
    <div v-if="showLoadingPill" class="stage-loading-pill" role="status" aria-live="polite">
      <Loader2 class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
      <span>{{ loadingPillText }}</span>
    </div>
  </div>
</template>

<style scoped>
.photo-stage {
  position: relative;
  flex: 1 1 0;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  background: var(--background);
  user-select: none;
}

.stage-viewport {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
}

.stage-viewport--picker {
  cursor: crosshair;
}

.stage-viewport--grab {
  cursor: grab;
}

.stage-viewport--grabbing {
  cursor: grabbing;
}

.stage-gpu-canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  display: block;
  /* 允许浏览器/WebKit 释放完整 HDR / EDR 亮度上限 */
  dynamic-range-limit: no-limit;
}

.stage-fallback-img {
  display: block;
  max-width: none;
  max-height: none;
  border-radius: 3px;
  box-shadow: var(--shadow-lg);
  flex-shrink: 0;
  transform-origin: center center;
  will-change: transform;
  pointer-events: none;
}

/* ── 统一浮层 HUD 胶囊（无 backdrop-filter，缩放 40MP 原图零重模糊开销）── */

.stage-hud-left {
  position: absolute;
  top: 12px;
  left: 12px;
  z-index: var(--z-docked);
  display: inline-flex;
  align-items: center;
  gap: 6px;
  max-width: calc(100% - 260px);
  flex-wrap: wrap;
}

.hud-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 8px;
  border-radius: 6px;
  background: rgb(20 19 17 / 0.84);
  border: 1px solid rgb(255 244 228 / 0.12);
  color: #e2dcd2;
  font-size: 11px;
  white-space: nowrap;
  pointer-events: none;
}

.hud-pill--mono {
  font-family: var(--font-mono);
  font-weight: var(--font-weight-medium);
}

.hud-pill--hdr {
  color: #f0be74;
  border-color: rgb(224 154 62 / 0.45);
}

.hud-capsule,
.stage-zoom-controls {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border-radius: 7px;
  background: rgb(20 19 17 / 0.86);
  border: 1px solid rgb(255 244 228 / 0.12);
  color: #f2eee6;
  opacity: 0.86;
  transition: opacity var(--transition-fast);
}

.hud-capsule:hover,
.hud-capsule:focus-within,
.stage-zoom-controls:hover,
.stage-zoom-controls:focus-within {
  opacity: 1;
}

.stage-zoom-controls {
  position: absolute;
  top: 12px;
  right: 12px;
  z-index: var(--z-docked);
}

.hud-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 26px;
  min-width: 26px;
  padding: 0 6px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: #e2dcd2;
  font-size: 12px;
  font-weight: var(--font-weight-medium);
  cursor: pointer;
  transition:
    background-color var(--transition-fast),
    color var(--transition-fast),
    transform var(--transition-fast);
}

.hud-btn--text {
  padding: 0 8px;
  font-size: 11.5px;
}

.zoom-ratio-btn {
  font-family: var(--font-mono);
  font-weight: var(--font-weight-semibold);
}

.hud-btn:hover:not(:disabled) {
  background: rgb(255 246 232 / 0.12);
  color: #ffffff;
}

.hud-btn:active:not(:disabled) {
  transform: scale(0.94);
}

.hud-btn:disabled {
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

.hud-btn--active {
  color: #e09a3e;
}

.hud-btn--danger {
  background: rgb(220 53 69 / 0.25);
  color: #ff6b6b;
}

.hud-divider {
  width: 1px;
  height: 12px;
  margin: 0 2px;
  background: rgb(255 244 228 / 0.16);
}

.stage-hud-center {
  position: absolute;
  top: 12px;
  left: 50%;
  transform: translateX(-50%);
  z-index: var(--z-docked);
  pointer-events: none;
}

.center-pill {
  display: inline-flex;
  align-items: center;
  height: 26px;
  padding: 0 11px;
  border-radius: 999px;
  background: rgb(15 14 13 / 0.86);
  border: 1px solid rgb(255 244 228 / 0.16);
  color: #f2eee6;
  font-size: 11.5px;
  font-weight: var(--font-weight-medium);
  white-space: nowrap;
}

.center-pill--accent {
  background: var(--selection-accent);
  border-color: transparent;
  color: #ffffff;
}

/* ── 统一左右无框悬空柔光翻页箭头 ── */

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

.photo-stage:hover .nav-arrow,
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

.stage-loading-pill {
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

.stage-empty-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: var(--spacing-md);
  padding: 24px;
  color: var(--muted-foreground);
  font-size: 13.5px;
  text-align: center;
}

.error-title {
  font-size: 14px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
}

.error-desc {
  max-width: 420px;
  font-size: 12px;
  color: var(--muted-foreground);
  line-height: 1.5;
}

/* ── 裁剪三分线与 8 控制点 ── */

.crop-box {
  position: absolute;
  border: 1.5px solid #ffffff;
  box-shadow: 0 0 0 1px rgb(0 0 0 / 0.6);
  cursor: move;
  touch-action: none;
}

.crop-grid {
  position: absolute;
  inset: 0;
  pointer-events: none;
}

.crop-line-v {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 1px;
  background: rgb(255 255 255 / 0.38);
}

.crop-line-h {
  position: absolute;
  left: 0;
  right: 0;
  height: 1px;
  background: rgb(255 255 255 / 0.38);
}

.crop-handle {
  position: absolute;
  width: 11px;
  height: 11px;
  background: #ffffff;
  border: 1.5px solid #161513;
  border-radius: 2px;
  transform: translate(-50%, -50%);
}

.crop-handle--nw { left: 0; top: 0; cursor: nwse-resize; }
.crop-handle--n  { left: 50%; top: 0; cursor: ns-resize; }
.crop-handle--ne { left: 100%; top: 0; cursor: nesw-resize; }
.crop-handle--e  { left: 100%; top: 50%; cursor: ew-resize; }
.crop-handle--se { left: 100%; top: 100%; cursor: nwse-resize; }
.crop-handle--s  { left: 50%; top: 100%; cursor: ns-resize; }
.crop-handle--sw { left: 0; top: 100%; cursor: nesw-resize; }
.crop-handle--w  { left: 0; top: 50%; cursor: ew-resize; }
</style>
