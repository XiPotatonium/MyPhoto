<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { AlertTriangle } from 'lucide-vue-next'
import type { DualZoneHistogram } from '../../editor/types'

const props = defineProps<{
  histogram: DualZoneHistogram | null
  hdrEnabled: boolean
  headroomStops: number
  showClipping: boolean
}>()

const emit = defineEmits<{
  'toggle-clipping': []
}>()

const canvasRef = ref<HTMLCanvasElement | null>(null)

const showHdrZone = computed(() => props.hdrEnabled || (props.histogram?.hasHdrPixels ?? false))

const peakLabel = computed(() => {
  const h = props.histogram
  if (!h || !h.hasHdrPixels) return 'SDR'
  return `峰值 +${h.maxObservedStops.toFixed(2)} EV`
})

function drawHistogram() {
  const canvas = canvasRef.value
  if (!canvas) return
  const ctx = canvas.getContext('2d')
  if (!ctx) return

  const dpr = Math.min(window.devicePixelRatio || 1, 2)
  const cssW = canvas.clientWidth || 284
  const cssH = canvas.clientHeight || 82
  const pxW = Math.round(cssW * dpr)
  const pxH = Math.round(cssH * dpr)
  if (canvas.width !== pxW || canvas.height !== pxH) {
    canvas.width = pxW
    canvas.height = pxH
  }

  ctx.save()
  ctx.scale(dpr, dpr)
  ctx.clearRect(0, 0, cssW, cssH)

  const hist = props.histogram
  const hdrActive = showHdrZone.value
  // SDR 占 70% 宽度，HDR (+0..+4 EV) 占右侧 30%
  const sdrWidth = hdrActive ? cssW * 0.70 : cssW
  const hdrWidth = cssW - sdrWidth
  const topPad = 8
  const bottomPad = 14
  const plotH = Math.max(10, cssH - topPad - bottomPad)
  const baseY = topPad + plotH

  // HDR 扩展背景底色与 +1/+2/+3/+4 刻度线
  if (hdrActive) {
    ctx.fillStyle = 'rgba(224, 154, 62, 0.065)'
    ctx.fillRect(sdrWidth, 0, hdrWidth, baseY)

    ctx.strokeStyle = 'rgba(224, 154, 62, 0.30)'
    ctx.lineWidth = 1
    ctx.beginPath()
    ctx.moveTo(sdrWidth + 0.5, 0)
    ctx.lineTo(sdrWidth + 0.5, baseY)
    ctx.stroke()

    for (let ev = 1; ev <= 4; ev++) {
      const x = sdrWidth + (ev / 4) * hdrWidth
      ctx.strokeStyle = 'rgba(255, 244, 228, 0.08)'
      ctx.beginPath()
      ctx.moveTo(x, topPad)
      ctx.lineTo(x, baseY)
      ctx.stroke()
    }

    // 目标 headroom 标线
    const hrX = sdrWidth + (Math.min(Math.max(props.headroomStops, 0.5), 4) / 4) * hdrWidth
    ctx.save()
    ctx.setLineDash([2.5, 2.5])
    ctx.strokeStyle = 'rgba(224, 154, 62, 0.78)'
    ctx.lineWidth = 1
    ctx.beginPath()
    ctx.moveTo(hrX, 2)
    ctx.lineTo(hrX, baseY)
    ctx.stroke()
    ctx.restore()
  }

  // SDR 区域 25% / 50% / 75% 细参考线
  ctx.strokeStyle = 'rgba(136, 129, 118, 0.14)'
  ctx.lineWidth = 1
  for (const frac of [0.25, 0.5, 0.75]) {
    const x = Math.round(sdrWidth * frac) + 0.5
    ctx.beginPath()
    ctx.moveTo(x, topPad)
    ctx.lineTo(x, baseY)
    ctx.stroke()
  }

  if (hist && hist.totalPixels > 0) {
    const binCount = hdrActive ? 384 : 256
    // 用第 2~254 区间求稳健归一化峰值（防止纯黑/纯白单柱把整张直方图压成一条底线）
    let maxVal = 1
    for (let i = 2; i < binCount - 2; i++) {
      const v = Math.max(hist.red[i], hist.green[i], hist.blue[i], hist.luma[i])
      if (v > maxVal) maxVal = v
    }
    // 对极端峰做轻微压缩，让暗部与 HDR 尾部细节清晰可见
    const normMax = Math.max(maxVal * 1.08, 1)

    const binToX = (bin: number): number => {
      if (bin < 256) {
        return (bin / 255) * sdrWidth
      }
      return sdrWidth + ((bin - 255) / 128) * hdrWidth
    }

    const drawChannel = (
      arr: Uint32Array,
      fill: string,
      stroke: string,
      composite: GlobalCompositeOperation,
    ) => {
      ctx.save()
      ctx.globalCompositeOperation = composite
      ctx.beginPath()
      ctx.moveTo(0, baseY)
      for (let i = 0; i < binCount; i++) {
        const x = binToX(i)
        const ratio = Math.min(arr[i] / normMax, 1)
        const h = Math.pow(ratio, 0.78) * plotH
        ctx.lineTo(x, baseY - h)
      }
      ctx.lineTo(binToX(binCount - 1), baseY)
      ctx.closePath()
      ctx.fillStyle = fill
      ctx.fill()
      ctx.strokeStyle = stroke
      ctx.lineWidth = 0.85
      ctx.stroke()
      ctx.restore()
    }

    drawChannel(hist.red, 'rgba(232, 74, 67, 0.34)', 'rgba(244, 96, 88, 0.72)', 'lighter')
    drawChannel(hist.green, 'rgba(72, 198, 108, 0.30)', 'rgba(92, 214, 126, 0.68)', 'lighter')
    drawChannel(hist.blue, 'rgba(66, 138, 245, 0.34)', 'rgba(96, 162, 255, 0.72)', 'lighter')
    drawChannel(hist.luma, 'rgba(235, 229, 219, 0.14)', 'rgba(242, 238, 230, 0.62)', 'source-over')
  }

  // 底部区域标注
  ctx.fillStyle = 'rgba(155, 148, 138, 0.82)'
  ctx.font = '9.5px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace'
  ctx.textBaseline = 'bottom'
  ctx.fillText('SDR', 4, cssH - 1)
  if (hdrActive) {
    ctx.fillStyle = 'rgba(224, 154, 62, 0.92)'
    ctx.fillText('HDR +1  +2  +3  +4', sdrWidth + 4, cssH - 1)
  }

  ctx.restore()
}

watch(
  () => [props.histogram, props.hdrEnabled, props.headroomStops],
  drawHistogram,
  { immediate: true },
)

onMounted(drawHistogram)
</script>

<template>
  <div class="histogram-card">
    <div class="histogram-topbar">
      <span class="histogram-caption">直方图</span>
      <div class="histogram-right">
        <span class="histogram-peak tabular-nums" :class="histogram?.hasHdrPixels && 'histogram-peak--hdr'">
          {{ peakLabel }}
        </span>
        <button
          type="button"
          class="clip-btn"
          :class="showClipping && 'clip-btn--active'"
          title="高光/暗部裁切警示 (J)"
          aria-label="切换溢出警示"
          :aria-pressed="showClipping"
          @click="emit('toggle-clipping')"
        >
          <AlertTriangle class="h-3 w-3" aria-hidden="true" />
        </button>
      </div>
    </div>
    <canvas ref="canvasRef" class="histogram-canvas" />
  </div>
</template>

<style scoped>
.histogram-card {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 8px 8px 6px;
  border-radius: 7px;
  background: var(--surface-tile);
  border: 1px solid var(--border);
}

.histogram-topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.histogram-caption {
  font-size: 10.5px;
  font-weight: var(--font-weight-semibold);
  letter-spacing: 0.04em;
  color: var(--muted-foreground);
}

.histogram-right {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.histogram-peak {
  font-family: var(--font-mono);
  font-size: 10px;
  color: var(--fg-dim);
}

.histogram-peak--hdr {
  color: var(--selection-accent);
}

.clip-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 4px;
  background: transparent;
  color: var(--muted-foreground);
  transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
}

.clip-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.clip-btn--active {
  background: var(--destructive-soft);
  border-color: var(--destructive);
  color: var(--destructive);
}

.histogram-canvas {
  width: 100%;
  height: 82px;
  display: block;
  border-radius: 4px;
  background: rgb(12 11 10 / 0.52);
}
</style>
