<script setup lang="ts">
import { computed, ref } from 'vue'
import {
  AlertTriangle,
  ClipboardCopy,
  ClipboardPaste,
  Columns2,
  Crop,
  Download,
  Film,
  FlipHorizontal2,
  FlipVertical2,
  Pipette,
  Redo2,
  RotateCcw,
  RotateCw,
  SlidersHorizontal,
  Sparkles,
  Undo2,
  X,
} from 'lucide-vue-next'
import { useEditorStore } from '../../editor/store'
import {
  FILM_ASPECT_PRESETS,
  type CurveChannel,
  type CurvePoint,
  type ExportResult,
} from '../../editor/types'
import { computeGeometryLayout } from '../../editor/math'
import HistogramPanel from './HistogramPanel.vue'
import SliderRow from './SliderRow.vue'
import CurveEditor from './CurveEditor.vue'
import ExportDialog from './ExportDialog.vue'

const emit = defineEmits<{
  close: []
  exported: [result: ExportResult]
}>()

const editor = useEditorStore()
const exportVisible = ref(false)
const filmSectionOpen = ref(false)

const hasPhoto = computed(() => !!editor.state.filePath)
const params = computed(() => editor.state.params)

const wbTempGradient = 'linear-gradient(90deg, #3b7de8 0%, #99938b 50%, #e8a43b 100%)'
const wbTintGradient = 'linear-gradient(90deg, #42b86a 0%, #99938b 50%, #d452b3 100%)'

const fileDisplayName = computed(() => {
  const p = editor.state.filePath
  if (!p) return ''
  return p.split(/[/\\]/).pop() ?? p
})

function onHdrToggle(enabled: boolean) {
  editor.applyChange(
    enabled ? '开启 HDR 预览' : '关闭 HDR 预览',
    (p) => {
      p.hdr.enabled = enabled
    },
    false,
  )
}

function resetWhiteBalance() {
  editor.applyChange(
    '重置白平衡',
    (p) => {
      p.wb.temperature = 0
      p.wb.tint = 0
      p.wb.gainRgb = [1, 1, 1]
    },
    false,
  )
}

function selectCropAspect(presetId: string) {
  editor.setCropAspectId(presetId)
  if (editor.state.toolMode !== 'crop') {
    editor.setToolMode('crop')
  }
  const meta = editor.state.sourceMeta
  if (!meta) return
  if (presetId === 'free') return

  const geom = computeGeometryLayout(meta.origWidth, meta.origHeight, editor.state.params.geometry)
  const imgAspect = geom.rotatedWidth / Math.max(geom.rotatedHeight, 1)
  const preset = FILM_ASPECT_PRESETS.find(p => p.id === presetId)
  let targetRatio = imgAspect
  if (preset && preset.ratio !== null && preset.ratio > 0) {
    targetRatio =
      geom.rotatedHeight > geom.rotatedWidth && preset.ratio > 1
        ? 1 / preset.ratio
        : preset.ratio
  }

  // 在当前裁剪框中心按目标比例生成最大内接矩形
  const cur = editor.state.params.geometry.crop ?? { x: 0, y: 0, w: 1, h: 1 }
  const uvRatio = targetRatio / imgAspect
  let nw = cur.w
  let nh = nw / uvRatio
  if (nh > cur.h) {
    nh = cur.h
    nw = nh * uvRatio
  }
  nw = Math.min(nw, 1)
  nh = Math.min(nh, 1)
  const cx = cur.x + cur.w / 2
  const cy = cur.y + cur.h / 2
  const nx = Math.min(Math.max(cx - nw / 2, 0), 1 - nw)
  const ny = Math.min(Math.max(cy - nh / 2, 0), 1 - nh)

  editor.applyChange(
    `裁剪比例：${preset?.label ?? presetId}`,
    (p) => {
      p.geometry.crop = { x: nx, y: ny, w: nw, h: nh }
    },
    false,
  )
}

function rotateStep(delta: 1 | 3) {
  editor.applyChange(
    delta === 1 ? '顺时针旋转 90°' : '逆时针旋转 90°',
    (p) => {
      p.geometry.rotate90 = ((p.geometry.rotate90 + delta) % 4) as 0 | 1 | 2 | 3
    },
    false,
  )
}

function resetGeometry() {
  editor.applyChange(
    '重置裁剪与几何',
    (p) => {
      p.geometry.rotate90 = 0
      p.geometry.straighten = 0
      p.geometry.flipH = false
      p.geometry.flipV = false
      p.geometry.crop = null
    },
    false,
  )
  editor.clearToolMode()
}

function onCurveUpdate(channel: CurveChannel, points: CurvePoint[]) {
  editor.mutateLive((p) => {
    p.curve[channel] = points
  })
}

function onCurvePreset(channel: CurveChannel, points: CurvePoint[], label: string) {
  editor.applyChange(
    label,
    (p) => {
      p.curve[channel] = points
    },
    false,
  )
}

function onTogglePreserveHue(val: boolean) {
  editor.applyChange(
    val ? '启用主曲线保色相' : '关闭主曲线保色相',
    (p) => {
      p.curve.preserveHue = val
    },
    false,
  )
}

function openExport() {
  void editor.flushPendingEditSave()
  exportVisible.value = true
}

defineExpose({
  openExport,
})
</script>

<template>
  <aside class="develop-panel" aria-label="胶片编辑">
    <!-- 顶部标题栏 + 撤销/重做 + 关闭 -->
    <div class="panel-header">
      <div class="header-left">
        <SlidersHorizontal class="h-3.5 w-3.5 text-[var(--selection-accent)]" aria-hidden="true" />
        <span class="panel-title">胶片调色</span>
        <span v-if="editor.state.saving" class="save-pill">保存中</span>
        <span v-else-if="editor.state.isEdited" class="save-pill save-pill--saved">已保存</span>
      </div>

      <div class="header-actions">
        <button
          type="button"
          class="icon-btn"
          :disabled="!editor.state.canUndo"
          title="撤销 (Ctrl/Cmd+Z)"
          aria-label="撤销"
          @click="editor.undo()"
        >
          <Undo2 class="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="icon-btn"
          :disabled="!editor.state.canRedo"
          title="重做 (Ctrl/Cmd+Shift+Z)"
          aria-label="重做"
          @click="editor.redo()"
        >
          <Redo2 class="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="关闭编辑面板 (Esc)"
          aria-label="关闭编辑面板"
          @click="emit('close')"
        >
          <X class="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
    </div>

    <div v-if="editor.state.webgpuError" class="panel-empty">
      <AlertTriangle class="h-8 w-8 opacity-50" aria-hidden="true" />
      <p class="panel-empty-title">无法启用 WebGPU 调色引擎</p>
      <p class="panel-empty-desc">{{ editor.state.webgpuError }}</p>
    </div>

    <div v-else-if="!hasPhoto" class="panel-empty">
      <SlidersHorizontal class="h-8 w-8 opacity-30" aria-hidden="true" />
      <p>请选择一张照片开始调色</p>
    </div>

    <template v-else>
      <div class="panel-scroll">
        <!-- 文件标题提示 -->
        <div class="file-strip">
          <span class="file-strip-name" :title="editor.state.filePath ?? ''">{{ fileDisplayName }}</span>
          <span v-if="editor.state.sourceMeta" class="file-strip-dim tabular-nums">
            {{ editor.state.sourceMeta.origWidth }}×{{ editor.state.sourceMeta.origHeight }}
          </span>
        </div>

        <!-- 优先级 #2：实时 SDR + HDR 双区直方图 -->
        <section class="panel-section">
          <HistogramPanel
            :histogram="editor.histogram.value"
            :hdr-enabled="params.hdr.enabled"
            :headroom-stops="params.hdr.headroom"
            :show-clipping="editor.state.showClipping"
            @toggle-clipping="editor.toggleClipping()"
          />
        </section>

        <!-- 优先级 #1：HDR 高光扩展实时预览 -->
        <section class="panel-section">
          <div class="section-head">
            <span class="section-title">
              <Sparkles class="h-3.5 w-3.5 text-[var(--selection-accent)]" aria-hidden="true" />
              HDR 预览与高光扩展
            </span>
            <label class="switch-label">
              <input
                type="checkbox"
                class="switch-input"
                :checked="params.hdr.enabled"
                @change="onHdrToggle(($event.target as HTMLInputElement).checked)"
              />
              <span class="switch-track" />
            </label>
          </div>

          <div v-if="params.hdr.enabled" class="slider-stack">
            <SliderRow
              label="高光扩展强度"
              :model-value="Math.round(params.hdr.strength * 100)"
              :min="0"
              :max="200"
              :step="1"
              :default-value="100"
              unit="%"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.hdr.strength = v / 100 })"
              @gesture-end="editor.commitGesture('调整 HDR 强度')"
              @reset="editor.applyChange('重置 HDR 强度', p => { p.hdr.strength = 1 }, false)"
            />
            <SliderRow
              label="峰值上限 (Headroom)"
              :model-value="params.hdr.headroom"
              :min="0.5"
              :max="4.0"
              :step="0.1"
              :default-value="2.0"
              :decimals="1"
              unit=" EV"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.hdr.headroom = v })"
              @gesture-end="editor.commitGesture('调整 HDR 上限')"
              @reset="editor.applyChange('重置 HDR 上限', p => { p.hdr.headroom = 2.0 }, false)"
            />
          </div>
          <p v-else class="section-hint">
            开启后按 Lightroom 标定曲线实时延展胶片高光，所见即所得导出 Ultra HDR。
          </p>
        </section>

        <!-- 优先级 #3：白平衡（色温 / 色调 + 中性灰吸管） -->
        <section class="panel-section">
          <div class="section-head">
            <span class="section-title">白平衡</span>
            <div class="section-tools">
              <button
                type="button"
                class="tool-chip"
                :class="editor.state.toolMode === 'wb-picker' && 'tool-chip--active'"
                title="中性灰吸管 (W)：点击画面灰白处自动去偏色"
                @click="editor.setToolMode('wb-picker')"
              >
                <Pipette class="h-3 w-3" aria-hidden="true" />
                <span>吸管</span>
              </button>
              <button
                type="button"
                class="mini-reset"
                title="重置白平衡"
                @click="resetWhiteBalance"
              >
                重置
              </button>
            </div>
          </div>

          <div class="slider-stack">
            <SliderRow
              label="色温"
              :model-value="params.wb.temperature"
              :min="-100"
              :max="100"
              :step="0.5"
              :decimals="1"
              :track-gradient="wbTempGradient"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.wb.temperature = v })"
              @gesture-end="editor.commitGesture('调整色温')"
              @reset="editor.applyChange('重置色温', p => { p.wb.temperature = 0 }, false)"
            />
            <SliderRow
              label="色调"
              :model-value="params.wb.tint"
              :min="-100"
              :max="100"
              :step="0.5"
              :decimals="1"
              :track-gradient="wbTintGradient"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.wb.tint = v })"
              @gesture-end="editor.commitGesture('调整色调')"
              @reset="editor.applyChange('重置色调', p => { p.wb.tint = 0 }, false)"
            />
          </div>
        </section>

        <!-- 基础影调（胶片曝光 / 反差 / 局部高光阴影 / 黑白场） -->
        <section class="panel-section">
          <div class="section-head">
            <span class="section-title">影调</span>
          </div>
          <div class="slider-stack">
            <SliderRow
              label="曝光"
              :model-value="params.tone.exposure"
              :min="-5"
              :max="5"
              :step="0.05"
              :decimals="2"
              unit=" EV"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.tone.exposure = v })"
              @gesture-end="editor.commitGesture('调整曝光')"
              @reset="editor.applyChange('重置曝光', p => { p.tone.exposure = 0 }, false)"
            />
            <SliderRow
              label="对比度"
              :model-value="params.tone.contrast"
              :min="-100"
              :max="100"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.tone.contrast = v })"
              @gesture-end="editor.commitGesture('调整对比度')"
              @reset="editor.applyChange('重置对比度', p => { p.tone.contrast = 0 }, false)"
            />
            <SliderRow
              label="高光"
              :model-value="params.tone.highlights"
              :min="-100"
              :max="100"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.tone.highlights = v })"
              @gesture-end="editor.commitGesture('调整高光')"
              @reset="editor.applyChange('重置高光', p => { p.tone.highlights = 0 }, false)"
            />
            <SliderRow
              label="阴影"
              :model-value="params.tone.shadows"
              :min="-100"
              :max="100"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.tone.shadows = v })"
              @gesture-end="editor.commitGesture('调整阴影')"
              @reset="editor.applyChange('重置阴影', p => { p.tone.shadows = 0 }, false)"
            />
            <SliderRow
              label="白色色阶"
              :model-value="params.tone.whites"
              :min="-100"
              :max="100"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.tone.whites = v })"
              @gesture-end="editor.commitGesture('调整白色色阶')"
              @reset="editor.applyChange('重置白色色阶', p => { p.tone.whites = 0 }, false)"
            />
            <SliderRow
              label="黑色色阶"
              :model-value="params.tone.blacks"
              :min="-100"
              :max="100"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.tone.blacks = v })"
              @gesture-end="editor.commitGesture('调整黑色色阶')"
              @reset="editor.applyChange('重置黑色色阶', p => { p.tone.blacks = 0 }, false)"
            />
          </div>
        </section>

        <!-- 优先级 #4：四通道胶片曲线 -->
        <section class="panel-section">
          <div class="section-head">
            <span class="section-title">色调曲线</span>
          </div>
          <CurveEditor
            :curve="params.curve"
            :histogram="editor.histogram.value"
            @gesture-start="editor.beginGesture()"
            @update-channel="onCurveUpdate"
            @gesture-end="label => editor.commitGesture(label)"
            @apply-preset="onCurvePreset"
            @toggle-preserve-hue="onTogglePreserveHue"
          />
        </section>

        <!-- 色彩（OKLab 自然饱和度 / 饱和度） -->
        <section class="panel-section">
          <div class="section-head">
            <span class="section-title">色彩（OKLab）</span>
          </div>
          <div class="slider-stack">
            <SliderRow
              label="自然饱和度"
              :model-value="params.color.vibrance"
              :min="-100"
              :max="100"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.color.vibrance = v })"
              @gesture-end="editor.commitGesture('调整自然饱和度')"
              @reset="editor.applyChange('重置自然饱和度', p => { p.color.vibrance = 0 }, false)"
            />
            <SliderRow
              label="饱和度"
              :model-value="params.color.saturation"
              :min="-100"
              :max="100"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.color.saturation = v })"
              @gesture-end="editor.commitGesture('调整饱和度')"
              @reset="editor.applyChange('重置饱和度', p => { p.color.saturation = 0 }, false)"
            />
          </div>
        </section>

        <!-- 优先级 #5：裁剪与水平拉直 -->
        <section class="panel-section">
          <div class="section-head">
            <span class="section-title">裁剪与拉直</span>
            <div class="section-tools">
              <button
                type="button"
                class="tool-chip"
                :class="editor.state.toolMode === 'crop' && 'tool-chip--active'"
                title="进入/确认裁剪框 (C)"
                @click="editor.setToolMode('crop')"
              >
                <Crop class="h-3 w-3" aria-hidden="true" />
                <span>{{ editor.state.toolMode === 'crop' ? '完成' : '裁剪框' }}</span>
              </button>
              <button type="button" class="mini-reset" @click="resetGeometry">重置</button>
            </div>
          </div>

          <div class="aspect-pills">
            <button
              v-for="preset in FILM_ASPECT_PRESETS"
              :key="preset.id"
              type="button"
              class="aspect-pill"
              :class="editor.state.cropAspectId === preset.id && 'aspect-pill--active'"
              @click="selectCropAspect(preset.id)"
            >
              {{ preset.label }}
            </button>
          </div>

          <div class="slider-stack mt-2">
            <SliderRow
              label="水平拉直"
              :model-value="params.geometry.straighten"
              :min="-45"
              :max="45"
              :step="0.1"
              :decimals="1"
              unit="°"
              @gesture-start="editor.beginGesture()"
              @update:model-value="v => editor.mutateLive(p => { p.geometry.straighten = v })"
              @gesture-end="editor.commitGesture('水平拉直')"
              @reset="editor.applyChange('重置角度', p => { p.geometry.straighten = 0 }, false)"
            />
          </div>

          <div class="geom-btn-row">
            <button type="button" class="geom-btn" title="逆时针 90°" @click="rotateStep(3)">
              <RotateCcw class="h-3.5 w-3.5" aria-hidden="true" />
              <span>-90°</span>
            </button>
            <button type="button" class="geom-btn" title="顺时针 90°" @click="rotateStep(1)">
              <RotateCw class="h-3.5 w-3.5" aria-hidden="true" />
              <span>+90°</span>
            </button>
            <button
              type="button"
              class="geom-btn"
              :class="params.geometry.flipH && 'geom-btn--active'"
              title="水平翻转"
              @click="editor.applyChange('水平翻转', p => { p.geometry.flipH = !p.geometry.flipH }, false)"
            >
              <FlipHorizontal2 class="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="geom-btn"
              :class="params.geometry.flipV && 'geom-btn--active'"
              title="垂直翻转"
              @click="editor.applyChange('垂直翻转', p => { p.geometry.flipV = !p.geometry.flipV }, false)"
            >
              <FlipVertical2 class="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </div>
        </section>

        <!-- 胶片负片输入（面向 3F / 未反相 16-bit 负片扫描件，默认折叠保持简洁） -->
        <section class="panel-section">
          <button
            type="button"
            class="collapse-head"
            @click="filmSectionOpen = !filmSectionOpen"
          >
            <span class="section-title">
              <Film class="h-3.5 w-3.5" aria-hidden="true" />
              3F / 负片底片反相
            </span>
            <span class="collapse-chevron">{{ filmSectionOpen ? '收起' : '展开' }}</span>
          </button>

          <div v-if="filmSectionOpen" class="film-mode-body">
            <div class="mode-toggle-row">
              <button
                type="button"
                class="mode-btn"
                :class="params.film.mode === 'positive' && 'mode-btn--active'"
                @click="editor.applyChange('切换正片模式', p => { p.film.mode = 'positive'; p.film.baseRgb = [1,1,1] }, false)"
              >
                标准正片
              </button>
              <button
                type="button"
                class="mode-btn"
                :class="params.film.mode === 'negative_linear' && 'mode-btn--active'"
                @click="editor.applyChange('开启负片反相', p => { p.film.mode = 'negative_linear' }, false)"
              >
                线性负片反相
              </button>
            </div>
            <button
              v-if="params.film.mode === 'negative_linear'"
              type="button"
              class="tool-chip w-full justify-center"
              :class="editor.state.toolMode === 'film-base-picker' && 'tool-chip--active'"
              @click="editor.setToolMode('film-base-picker')"
            >
              <Pipette class="h-3 w-3" aria-hidden="true" />
              <span>吸取片基橙色底边去色罩</span>
            </button>
          </div>
        </section>
      </div>

      <!-- 底部常驻动作条 -->
      <div class="panel-footer">
        <div class="footer-mini-row">
          <button
            type="button"
            class="footer-mini-btn"
            title="按住查看原图对比 (\)"
            @pointerdown="editor.setShowBefore(true)"
            @pointerup="editor.setShowBefore(false)"
            @pointerleave="editor.setShowBefore(false)"
          >
            <Columns2 class="h-3.5 w-3.5" aria-hidden="true" />
            <span>对比</span>
          </button>
          <button type="button" class="footer-mini-btn" title="复制参数" @click="editor.copyParams()">
            <ClipboardCopy class="h-3.5 w-3.5" aria-hidden="true" />
            <span>复制</span>
          </button>
          <button
            type="button"
            class="footer-mini-btn"
            :disabled="!editor.state.clipboardParams"
            title="粘贴参数"
            @click="editor.pasteParams()"
          >
            <ClipboardPaste class="h-3.5 w-3.5" aria-hidden="true" />
            <span>粘贴</span>
          </button>
          <button
            type="button"
            class="footer-mini-btn"
            :disabled="!editor.state.isEdited"
            title="重置当前照片全部编辑"
            @click="editor.resetAll()"
          >
            <RotateCcw class="h-3.5 w-3.5" aria-hidden="true" />
            <span>重置</span>
          </button>
        </div>

        <button type="button" class="export-primary-btn" @click="openExport">
          <Download class="h-3.5 w-3.5" aria-hidden="true" />
          <span>全尺寸导出…</span>
        </button>
      </div>
    </template>

    <ExportDialog
      :visible="exportVisible"
      :source-path="editor.state.filePath"
      :params="params"
      @close="exportVisible = false"
      @exported="res => emit('exported', res)"
    />
  </aside>
</template>

<style scoped>
.develop-panel {
  width: var(--right-panel-width);
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--surface-panel);
  border-left: 1px solid var(--border);
  overflow: hidden;
  user-select: none;
}

.panel-empty-title {
  font-size: 13px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
}

.panel-empty-desc {
  max-width: 240px;
  font-size: 11.5px;
  line-height: 1.5;
  text-align: center;
  color: var(--muted-foreground);
}

.panel-header {
  flex: 0 0 40px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 10px 0 12px;
  border-bottom: 1px solid var(--border);
  background: var(--surface-chrome);
}

.header-left {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.panel-title {
  font-size: 12.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
}

.save-pill {
  padding: 1px 6px;
  border-radius: 999px;
  font-size: 10px;
  background: var(--surface-tile);
  color: var(--muted-foreground);
}

.save-pill--saved {
  background: var(--selection-soft);
  color: var(--selection-accent);
}

.header-actions {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--muted-foreground);
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.icon-btn:hover:not(:disabled) {
  background: var(--surface-hover);
  color: var(--foreground);
}

.icon-btn:disabled {
  opacity: 0.32;
  cursor: not-allowed;
}

.panel-empty {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  color: var(--muted-foreground);
  font-size: 12.5px;
}

.panel-scroll {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  padding: 8px 10px 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.file-strip {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 2px 2px 0;
}

.file-strip-name {
  font-size: 11.5px;
  font-weight: var(--font-weight-medium);
  color: var(--foreground);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.file-strip-dim {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--fg-dim);
  flex-shrink: 0;
}

.panel-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-bottom: 10px;
  border-bottom: 1px solid var(--border);
}

.panel-section:last-child {
  border-bottom: none;
  padding-bottom: 0;
}

.section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.section-title {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
}

.section-hint {
  font-size: 11px;
  line-height: 1.45;
  color: var(--fg-dim);
}

.section-tools {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.slider-stack {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.tool-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 7px;
  border: 1px solid var(--border-strong);
  border-radius: 5px;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-size: 11px;
  transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
}

.tool-chip:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.tool-chip--active {
  background: var(--selection-accent);
  border-color: var(--selection-accent);
  color: #ffffff;
}

.mini-reset {
  padding: 2px 5px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--fg-dim);
  font-size: 10.5px;
}

.mini-reset:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

/* 开关样式 */
.switch-label {
  position: relative;
  display: inline-flex;
  align-items: center;
  cursor: pointer;
}

.switch-input {
  position: absolute;
  opacity: 0;
  width: 0;
  height: 0;
}

.switch-track {
  width: 30px;
  height: 16px;
  border-radius: 999px;
  background: var(--surface-active);
  border: 1px solid var(--border-strong);
  position: relative;
  transition: background-color 140ms ease, border-color 140ms ease;
}

.switch-track::after {
  content: '';
  position: absolute;
  top: 1px;
  left: 1px;
  width: 12px;
  height: 12px;
  border-radius: 50%;
  background: var(--foreground);
  transition: transform 140ms var(--ease-out-expo);
}

.switch-input:checked + .switch-track {
  background: var(--selection-accent);
  border-color: var(--selection-accent);
}

.switch-input:checked + .switch-track::after {
  transform: translateX(14px);
  background: #ffffff;
}

/* 裁剪画幅与几何按钮 */
.aspect-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.aspect-pill {
  height: 22px;
  padding: 0 7px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-size: 10.5px;
}

.aspect-pill:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.aspect-pill--active {
  background: var(--selection-soft);
  border-color: var(--selection-accent);
  color: var(--selection-accent);
  font-weight: var(--font-weight-medium);
}

.geom-btn-row {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 5px;
  margin-top: 2px;
}

.geom-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 3px;
  height: 26px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-family: var(--font-mono);
  font-size: 10.5px;
}

.geom-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.geom-btn--active {
  background: var(--selection-soft);
  border-color: var(--selection-accent);
  color: var(--selection-accent);
}

.collapse-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  padding: 0;
  border: none;
  background: transparent;
}

.collapse-chevron {
  font-size: 10.5px;
  color: var(--fg-dim);
}

.film-mode-body {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.mode-toggle-row {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 5px;
}

.mode-btn {
  height: 26px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-size: 11px;
}

.mode-btn--active {
  background: var(--selection-soft);
  border-color: var(--selection-accent);
  color: var(--selection-accent);
  font-weight: var(--font-weight-medium);
}

.panel-footer {
  flex: 0 0 auto;
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 9px 10px 10px;
  border-top: 1px solid var(--border);
  background: var(--surface-chrome);
}

.footer-mini-row {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 4px;
}

.footer-mini-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 3px;
  height: 26px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-size: 11px;
}

.footer-mini-btn:hover:not(:disabled) {
  background: var(--surface-hover);
  color: var(--foreground);
}

.footer-mini-btn:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}

.export-primary-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 32px;
  border: none;
  border-radius: 6px;
  background: var(--selection-accent);
  color: #ffffff;
  font-size: 12.5px;
  font-weight: var(--font-weight-semibold);
  transition: filter var(--transition-fast), transform var(--transition-fast);
}

.export-primary-btn:hover {
  filter: brightness(1.07);
}

.export-primary-btn:active {
  transform: scale(0.98);
}
</style>
