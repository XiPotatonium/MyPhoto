<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { RotateCcw } from 'lucide-vue-next'
import { sampleMonotoneCubicLut } from '../../editor/math'
import {
  defaultCurvePoints,
  FILM_CURVE_PRESETS,
  type CurveChannel,
  type CurveParams,
  type CurvePoint,
  type DualZoneHistogram,
} from '../../editor/types'

const props = defineProps<{
  curve: CurveParams
  histogram: DualZoneHistogram | null
}>()

const emit = defineEmits<{
  'gesture-start': []
  'update-channel': [channel: CurveChannel, points: CurvePoint[]]
  'toggle-preserve-hue': [value: boolean]
  'gesture-end': [label: string]
  'apply-preset': [channel: CurveChannel, points: CurvePoint[], label: string]
}>()

const activeChannel = ref<CurveChannel>('rgb')
const canvasRef = ref<HTMLCanvasElement | null>(null)
const draggingIdx = ref<number | null>(null)
const hoveredIdx = ref<number | null>(null)
const dragOutOfBounds = ref(false)
let lastPointerX = 0
let lastPointerY = 0

const channels: { id: CurveChannel; label: string; color: string }[] = [
  { id: 'rgb', label: 'RGB', color: '#ede7dd' },
  { id: 'red', label: 'R', color: '#ee5c54' },
  { id: 'green', label: 'G', color: '#56c977' },
  { id: 'blue', label: 'B', color: '#5396f8' },
]

const currentPoints = computed<CurvePoint[]>(() => props.curve[activeChannel.value])

function isChannelModified(ch: CurveChannel): boolean {
  const pts = props.curve[ch]
  if (pts.length !== 2) return true
  return (
    Math.abs(pts[0].x) > 1e-4 ||
    Math.abs(pts[0].y) > 1e-4 ||
    Math.abs(pts[1].x - 1) > 1e-4 ||
    Math.abs(pts[1].y - 1) > 1e-4
  )
}

const activeColor = computed(
  () => channels.find(c => c.id === activeChannel.value)?.color ?? '#ede7dd',
)

const activePointReadout = computed(() => {
  const idx = draggingIdx.value ?? hoveredIdx.value
  if (idx === null) return null
  const pt = currentPoints.value[idx]
  if (!pt) return null
  return `入 ${Math.round(pt.x * 255)} · 出 ${Math.round(pt.y * 255)}`
})

function drawCurve() {
  const canvas = canvasRef.value
  if (!canvas) return
  const ctx = canvas.getContext('2d')
  if (!ctx) return

  const dpr = Math.min(window.devicePixelRatio || 1, 2)
  const size = canvas.clientWidth || 248
  const px = Math.round(size * dpr)
  if (canvas.width !== px || canvas.height !== px) {
    canvas.width = px
    canvas.height = px
  }

  const pad = 10
  const plot = size - pad * 2
  const toX = (x: number) => pad + x * plot
  const toY = (y: number) => pad + (1 - y) * plot

  ctx.save()
  ctx.scale(dpr, dpr)
  ctx.clearRect(0, 0, size, size)

  // 背景 4×4 暗房网格
  ctx.strokeStyle = 'rgba(255, 244, 228, 0.08)'
  ctx.lineWidth = 1
  for (let i = 0; i <= 4; i++) {
    const pos = Math.round(pad + (plot * i) / 4) + 0.5
    ctx.beginPath()
    ctx.moveTo(pos, pad)
    ctx.lineTo(pos, pad + plot)
    ctx.stroke()

    ctx.beginPath()
    ctx.moveTo(pad, pos)
    ctx.lineTo(pad + plot, pos)
    ctx.stroke()
  }

  // 叠加当前通道的 SDR 实时直方图背景
  const hist = props.histogram
  if (hist && hist.totalPixels > 0) {
    const arr =
      activeChannel.value === 'red'
        ? hist.red
        : activeChannel.value === 'green'
          ? hist.green
          : activeChannel.value === 'blue'
            ? hist.blue
            : hist.luma
    let maxVal = 1
    for (let i = 2; i < 254; i++) {
      if (arr[i] > maxVal) maxVal = arr[i]
    }
    ctx.beginPath()
    ctx.moveTo(pad, pad + plot)
    for (let i = 0; i < 256; i++) {
      const x = toX(i / 255)
      const h = Math.pow(Math.min(arr[i] / (maxVal * 1.1), 1), 0.8) * (plot * 0.72)
      ctx.lineTo(x, pad + plot - h)
    }
    ctx.lineTo(pad + plot, pad + plot)
    ctx.closePath()
    ctx.fillStyle =
      activeChannel.value === 'red'
        ? 'rgba(238, 92, 84, 0.16)'
        : activeChannel.value === 'green'
          ? 'rgba(86, 201, 119, 0.16)'
          : activeChannel.value === 'blue'
            ? 'rgba(83, 150, 248, 0.16)'
            : 'rgba(235, 229, 219, 0.13)'
    ctx.fill()
  }

  // 对角恒等参考虚线
  ctx.save()
  ctx.setLineDash([3, 3])
  ctx.strokeStyle = 'rgba(255, 244, 228, 0.20)'
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.moveTo(toX(0), toY(0))
  ctx.lineTo(toX(1), toY(1))
  ctx.stroke()
  ctx.restore()

  // 非当前激活通道的曲线淡色参考轮廓
  for (const ch of channels) {
    if (ch.id === activeChannel.value || !isChannelModified(ch.id)) continue
    const { lut } = sampleMonotoneCubicLut(props.curve[ch.id])
    ctx.save()
    ctx.globalAlpha = 0.35
    ctx.strokeStyle = ch.color
    ctx.lineWidth = 1.2
    ctx.beginPath()
    for (let i = 0; i < lut.length; i += 4) {
      const x = toX(i / (lut.length - 1))
      const y = toY(lut[i])
      if (i === 0) ctx.moveTo(x, y)
      else ctx.lineTo(x, y)
    }
    ctx.lineTo(toX(1), toY(lut[lut.length - 1]))
    ctx.stroke()
    ctx.restore()
  }

  // 当前激活通道单调三次曲线
  const pts = currentPoints.value
  const { lut } = sampleMonotoneCubicLut(pts)
  ctx.strokeStyle = activeColor.value
  ctx.lineWidth = 1.9
  ctx.beginPath()
  for (let i = 0; i < lut.length; i += 2) {
    const x = toX(i / (lut.length - 1))
    const y = toY(lut[i])
    if (i === 0) ctx.moveTo(x, y)
    else ctx.lineTo(x, y)
  }
  ctx.lineTo(toX(1), toY(lut[lut.length - 1]))
  ctx.stroke()

  // 控制点
  pts.forEach((pt, idx) => {
    const isDrag = draggingIdx.value === idx
    const isHover = hoveredIdx.value === idx
    if (isDrag && dragOutOfBounds.value) return
    const cx = toX(pt.x)
    const cy = toY(pt.y)
    ctx.beginPath()
    ctx.arc(cx, cy, isDrag ? 5.2 : isHover ? 4.6 : 3.8, 0, Math.PI * 2)
    ctx.fillStyle = isDrag ? '#e09a3e' : '#181715'
    ctx.fill()
    ctx.lineWidth = 1.8
    ctx.strokeStyle = isDrag ? '#ffffff' : activeColor.value
    ctx.stroke()
  })

  ctx.restore()
}

function pointerToCurveCoord(e: PointerEvent | MouseEvent): { x: number; y: number; outside: boolean } {
  const canvas = canvasRef.value
  if (!canvas) return { x: 0, y: 0, outside: false }
  const rect = canvas.getBoundingClientRect()
  const pad = 10
  const plot = rect.width - pad * 2
  const rawX = (e.clientX - rect.left - pad) / plot
  const rawY = 1 - (e.clientY - rect.top - pad) / plot
  const outside = rawX < -0.15 || rawX > 1.15 || rawY < -0.15 || rawY > 1.15
  return {
    x: Math.min(Math.max(rawX, 0), 1),
    y: Math.min(Math.max(rawY, 0), 1),
    outside,
  }
}

function findPointIndexAt(x: number, y: number): number | null {
  const pts = currentPoints.value
  const hitRadius = 0.055
  let best: number | null = null
  let bestDist = hitRadius
  for (let i = 0; i < pts.length; i++) {
    const d = Math.hypot(pts[i].x - x, pts[i].y - y)
    if (d < bestDist) {
      bestDist = d
      best = i
    }
  }
  return best
}

function onPointerDown(e: PointerEvent) {
  if (e.button !== 0 || !canvasRef.value) return
  canvasRef.value.setPointerCapture(e.pointerId)
  const { x, y } = pointerToCurveCoord(e)
  lastPointerX = e.clientX
  lastPointerY = e.clientY

  const hit = findPointIndexAt(x, y)
  emit('gesture-start')

  if (hit !== null) {
    draggingIdx.value = hit
    dragOutOfBounds.value = false
    drawCurve()
    return
  }

  // 在空白处新增控制点（上限 14 个）
  const pts = currentPoints.value.map(p => ({ ...p }))
  if (pts.length >= 14) return
  pts.push({ x, y })
  pts.sort((a, b) => a.x - b.x)
  const newIdx = pts.findIndex(p => p.x === x && p.y === y)
  draggingIdx.value = newIdx >= 0 ? newIdx : null
  dragOutOfBounds.value = false
  emit('update-channel', activeChannel.value, pts)
}

function onPointerMove(e: PointerEvent) {
  const { x, y, outside } = pointerToCurveCoord(e)
  if (draggingIdx.value === null) {
    const hit = findPointIndexAt(x, y)
    if (hit !== hoveredIdx.value) {
      hoveredIdx.value = hit
      drawCurve()
    }
    return
  }

  const idx = draggingIdx.value
  const pts = currentPoints.value.map(p => ({ ...p }))
  const isEndpoint = idx === 0 || idx === pts.length - 1

  // 中间点拖离画布表示准备删除
  if (!isEndpoint && outside) {
    dragOutOfBounds.value = true
    drawCurve()
    return
  }
  dragOutOfBounds.value = false

  // 按住 Shift 启用 0.25× 精细微调
  let nx = x
  let ny = y
  if (e.shiftKey && canvasRef.value) {
    const rect = canvasRef.value.getBoundingClientRect()
    const plot = Math.max(rect.width - 20, 1)
    const dx = ((e.clientX - lastPointerX) / plot) * 0.25
    const dy = (-(e.clientY - lastPointerY) / plot) * 0.25
    nx = Math.min(Math.max(pts[idx].x + dx, 0), 1)
    ny = Math.min(Math.max(pts[idx].y + dy, 0), 1)
  }
  lastPointerX = e.clientX
  lastPointerY = e.clientY

  // 端点可水平收缩或垂直抬高/压低（方便胶片褪黑与压高光），相邻点保持严格 x 顺序
  const minX = idx === 0 ? 0 : pts[idx - 1].x + 0.015
  const maxX = idx === pts.length - 1 ? 1 : pts[idx + 1].x - 0.015
  pts[idx] = {
    x: Math.min(Math.max(nx, minX), maxX),
    y: Math.min(Math.max(ny, 0), 1),
  }
  emit('update-channel', activeChannel.value, pts)
}

function onPointerUp(e: PointerEvent) {
  if (draggingIdx.value === null) return
  canvasRef.value?.releasePointerCapture?.(e.pointerId)

  const idx = draggingIdx.value
  const pts = currentPoints.value.map(p => ({ ...p }))
  const isEndpoint = idx === 0 || idx === pts.length - 1

  if (!isEndpoint && dragOutOfBounds.value) {
    pts.splice(idx, 1)
    emit('update-channel', activeChannel.value, pts)
  }

  draggingIdx.value = null
  dragOutOfBounds.value = false
  emit('gesture-end', `调整 ${activeChannel.value.toUpperCase()} 曲线`)
  drawCurve()
}

function onDoubleClick(e: MouseEvent) {
  const { x, y } = pointerToCurveCoord(e)
  const hit = findPointIndexAt(x, y)
  const pts = currentPoints.value.map(p => ({ ...p }))
  if (hit !== null && hit > 0 && hit < pts.length - 1) {
    pts.splice(hit, 1)
    emit('apply-preset', activeChannel.value, pts, '删除曲线节点')
  }
}

function resetCurrentChannel() {
  emit(
    'apply-preset',
    activeChannel.value,
    defaultCurvePoints(),
    `重置 ${activeChannel.value.toUpperCase()} 曲线`,
  )
}

function applyPreset(presetId: string) {
  const found = FILM_CURVE_PRESETS.find(p => p.id === presetId)
  if (!found) return
  emit(
    'apply-preset',
    activeChannel.value,
    found.points.map(p => ({ ...p })),
    `曲线预设：${found.label}`,
  )
}

watch(
  () => [props.curve, props.histogram, activeChannel.value],
  drawCurve,
  { deep: true, immediate: true },
)

onMounted(drawCurve)
</script>

<template>
  <div class="curve-editor">
    <div class="curve-toolbar">
      <div class="channel-tabs" role="tablist" aria-label="曲线通道">
        <button
          v-for="ch in channels"
          :key="ch.id"
          type="button"
          role="tab"
          class="ch-btn"
          :class="activeChannel === ch.id && 'ch-btn--active'"
          :aria-selected="activeChannel === ch.id"
          @click="activeChannel = ch.id"
        >
          <span class="ch-dot" :style="{ backgroundColor: ch.color }" />
          <span>{{ ch.label }}</span>
          <span v-if="isChannelModified(ch.id)" class="ch-dirty" aria-hidden="true" />
        </button>
      </div>

      <button
        type="button"
        class="curve-reset-btn"
        :disabled="!isChannelModified(activeChannel)"
        title="重置当前通道曲线"
        aria-label="重置当前通道曲线"
        @click="resetCurrentChannel"
      >
        <RotateCcw class="h-3 w-3" aria-hidden="true" />
      </button>
    </div>

    <div class="curve-stage">
      <canvas
        ref="canvasRef"
        class="curve-canvas"
        :class="draggingIdx !== null && 'curve-canvas--dragging'"
        @pointerdown="onPointerDown"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @pointercancel="onPointerUp"
        @dblclick="onDoubleClick"
      />
      <div v-if="activePointReadout" class="curve-readout tabular-nums">
        {{ activePointReadout }}
      </div>
    </div>

    <div class="curve-footer">
      <div class="preset-pills">
        <button
          v-for="preset in FILM_CURVE_PRESETS"
          :key="preset.id"
          type="button"
          class="preset-pill"
          @click="applyPreset(preset.id)"
        >
          {{ preset.label }}
        </button>
      </div>

      <label v-if="activeChannel === 'rgb'" class="hue-toggle">
        <input
          type="checkbox"
          :checked="curve.preserveHue"
          @change="emit('toggle-preserve-hue', ($event.target as HTMLInputElement).checked)"
        />
        <span>主曲线保色相</span>
      </label>
    </div>
  </div>
</template>

<style scoped>
.curve-editor {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.curve-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.channel-tabs {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 2px;
  border-radius: 6px;
  background: var(--surface-tile);
  border: 1px solid var(--border);
}

.ch-btn {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 7px;
  border: none;
  border-radius: 4px;
  background: transparent;
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--muted-foreground);
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.ch-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.ch-btn--active {
  background: var(--surface-active);
  color: var(--foreground);
  font-weight: var(--font-weight-semibold);
}

.ch-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
}

.ch-dirty {
  width: 3.5px;
  height: 3.5px;
  border-radius: 50%;
  background: var(--selection-accent);
}

.curve-reset-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: transparent;
  color: var(--muted-foreground);
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.curve-reset-btn:hover:not(:disabled) {
  background: var(--surface-hover);
  color: var(--foreground);
}

.curve-reset-btn:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}

.curve-stage {
  position: relative;
  width: 100%;
  aspect-ratio: 1 / 1;
  border-radius: 6px;
  overflow: hidden;
  border: 1px solid var(--border);
  background: rgb(12 11 10 / 0.56);
}

.curve-canvas {
  width: 100%;
  height: 100%;
  display: block;
  cursor: crosshair;
  touch-action: none;
}

.curve-canvas--dragging {
  cursor: grabbing;
}

.curve-readout {
  position: absolute;
  left: 8px;
  bottom: 6px;
  padding: 2px 6px;
  border-radius: 4px;
  background: rgb(15 14 13 / 0.82);
  border: 1px solid rgb(255 244 228 / 0.12);
  color: #f2eee6;
  font-family: var(--font-mono);
  font-size: 10px;
  pointer-events: none;
}

.curve-footer {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.preset-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.preset-pill {
  height: 22px;
  padding: 0 7px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-size: 10.5px;
  transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
}

.preset-pill:hover {
  background: var(--surface-hover);
  color: var(--foreground);
  border-color: var(--border-strong);
}

.hue-toggle {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11px;
  color: var(--muted-foreground);
  cursor: pointer;
  user-select: none;
}

.hue-toggle input {
  accent-color: var(--selection-accent);
}
</style>
