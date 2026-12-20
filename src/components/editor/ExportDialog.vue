<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Download, FolderOpen, Loader2, Sparkles, X } from 'lucide-vue-next'
import { useAppState } from '../../stores/appState'
import type { EditParams, ExportFormat, ExportResult } from '../../editor/types'

const props = defineProps<{
  visible: boolean
  sourcePath: string | null
  params: EditParams
}>()

const emit = defineEmits<{
  close: []
  exported: [result: ExportResult]
}>()

const appState = useAppState()

const format = ref<ExportFormat>('ultra_hdr_jpg')
const quality = ref(94)
const customOutputPath = ref<string | null>(null)
const exporting = ref(false)
const errorText = ref<string | null>(null)

watch(
  () => props.visible,
  (open) => {
    appState.setModalOpen(open)
    if (open) {
      // 默认格式跟随当前是否开启了 HDR 扩展
      format.value = props.params.hdr.enabled ? 'ultra_hdr_jpg' : 'jpg'
      customOutputPath.value = null
      errorText.value = null
    }
  },
)

const suggestedOutputPath = computed(() => {
  if (customOutputPath.value) return customOutputPath.value
  const src = props.sourcePath
  if (!src) return ''
  const dot = src.lastIndexOf('.')
  const base = dot > 0 ? src.slice(0, dot) : src
  const ext = format.value === 'tiff16' ? 'tif' : 'jpg'
  return `${base}_edited.${ext}`
})

watch(format, () => {
  // 切换格式时清空旧自定义路径避免扩展名错配
  customOutputPath.value = null
})

async function chooseOutputFile() {
  try {
    const { save } = await import('@tauri-apps/plugin-dialog')
    const ext = format.value === 'tiff16' ? 'tif' : 'jpg'
    const selected = await save({
      defaultPath: suggestedOutputPath.value,
      filters:
        format.value === 'tiff16'
          ? [{ name: '16-bit TIFF', extensions: ['tif', 'tiff'] }]
          : [{ name: 'JPEG Image', extensions: ['jpg', 'jpeg'] }],
    })
    if (selected) {
      customOutputPath.value = selected.endsWith(`.${ext}`) || selected.includes('.')
        ? selected
        : `${selected}.${ext}`
    }
  } catch (err) {
    errorText.value = String(err)
  }
}

async function runExport() {
  if (!props.sourcePath || exporting.value) return
  exporting.value = true
  errorText.value = null
  try {
    const result = await invoke<ExportResult>('export_edited_image', {
      request: {
        sourcePath: props.sourcePath,
        outputPath: customOutputPath.value || suggestedOutputPath.value,
        format: format.value,
        quality: format.value === 'tiff16' ? null : quality.value,
        params: props.params,
      },
    })
    if (!result.success) {
      throw new Error(result.error || '导出失败')
    }
    appState.pushNotice(
      'success',
      '全尺寸导出完成',
      `${result.width} × ${result.height} · ${result.outputPath ?? ''}`,
    )
    emit('exported', result)
    emit('close')
  } catch (err) {
    errorText.value = err instanceof Error ? err.message : String(err)
  } finally {
    exporting.value = false
  }
}
</script>

<template>
  <Teleport to="body">
    <div v-if="visible" class="export-backdrop" @click.self="!exporting && emit('close')">
      <div class="export-dialog" role="dialog" aria-modal="true" aria-label="导出编辑结果">
        <div class="dialog-header">
          <div class="dialog-title-wrap">
            <Download class="h-4 w-4 text-[var(--selection-accent)]" aria-hidden="true" />
            <span class="dialog-title">全尺寸导出（GPU 同源管线）</span>
          </div>
          <button
            type="button"
            class="close-btn"
            :disabled="exporting"
            aria-label="关闭"
            @click="emit('close')"
          >
            <X class="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        <div class="dialog-body">
          <div class="field-group">
            <label class="field-label">输出格式</label>
            <div class="format-grid">
              <button
                type="button"
                class="format-card"
                :class="format === 'ultra_hdr_jpg' && 'format-card--active'"
                @click="format = 'ultra_hdr_jpg'"
              >
                <span class="format-name">
                  <Sparkles class="h-3.5 w-3.5" aria-hidden="true" />
                  Ultra HDR JPG
                </span>
                <span class="format-desc">ISO 21496-1 Gain Map · Display P3</span>
              </button>

              <button
                type="button"
                class="format-card"
                :class="format === 'jpg' && 'format-card--active'"
                @click="format = 'jpg'"
              >
                <span class="format-name">标准 JPG</span>
                <span class="format-desc">8-bit TPDF 抖动防色带 · Display P3</span>
              </button>

              <button
                type="button"
                class="format-card"
                :class="format === 'tiff16' && 'format-card--active'"
                @click="format = 'tiff16'"
              >
                <span class="format-name">16-bit TIFF</span>
                <span class="format-desc">无损归档 / 印刷母版 · Display P3</span>
              </button>
            </div>
          </div>

          <div v-if="format !== 'tiff16'" class="field-group">
            <div class="quality-head">
              <label class="field-label" for="export-quality">JPEG 质量</label>
              <span class="quality-val tabular-nums">{{ quality }}</span>
            </div>
            <input
              id="export-quality"
              v-model.number="quality"
              type="range"
              min="80"
              max="100"
              step="1"
              class="quality-range"
            />
          </div>

          <div class="field-group">
            <label class="field-label">保存路径（永不覆盖原母版）</label>
            <div class="path-row">
              <span class="path-box" :title="suggestedOutputPath">{{ suggestedOutputPath }}</span>
              <button type="button" class="browse-btn" :disabled="exporting" @click="chooseOutputFile">
                <FolderOpen class="h-3.5 w-3.5" aria-hidden="true" />
                <span>更改…</span>
              </button>
            </div>
          </div>

          <p v-if="errorText" class="error-box">{{ errorText }}</p>
        </div>

        <div class="dialog-footer">
          <button type="button" class="btn-secondary" :disabled="exporting" @click="emit('close')">
            取消
          </button>
          <button type="button" class="btn-primary" :disabled="exporting" @click="runExport">
            <Loader2 v-if="exporting" class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
            <span>{{ exporting ? 'GPU 渲染导出中…' : '开始导出' }}</span>
          </button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.export-backdrop {
  position: fixed;
  inset: 0;
  z-index: var(--z-modal);
  display: flex;
  align-items: center;
  justify-content: center;
  background: rgb(0 0 0 / 0.56);
  backdrop-filter: blur(4px);
}

.export-dialog {
  width: 440px;
  max-width: calc(100vw - 32px);
  border-radius: 12px;
  background: var(--dialog);
  color: var(--foreground);
  border: 1px solid var(--border-strong);
  box-shadow: var(--shadow-dialog);
  overflow: hidden;
}

.dialog-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 13px 16px;
  border-bottom: 1px solid var(--border);
}

.dialog-title-wrap {
  display: flex;
  align-items: center;
  gap: 8px;
}

.dialog-title {
  font-size: 13.5px;
  font-weight: var(--font-weight-semibold);
}

.close-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--muted-foreground);
}

.close-btn:hover:not(:disabled) {
  background: var(--surface-hover);
  color: var(--foreground);
}

.dialog-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 16px;
}

.field-group {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.field-label {
  font-size: 12px;
  font-weight: var(--font-weight-medium);
  color: var(--muted-foreground);
}

.format-grid {
  display: grid;
  grid-template-columns: 1fr;
  gap: 6px;
}

.format-card {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  padding: 9px 11px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface-subtle);
  text-align: left;
  transition: border-color var(--transition-fast), background-color var(--transition-fast);
}

.format-card:hover {
  background: var(--surface-hover);
}

.format-card--active {
  background: var(--selection-soft);
  border-color: var(--selection-accent);
}

.format-name {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
}

.format-desc {
  font-size: 11px;
  color: var(--muted-foreground);
}

.quality-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.quality-val {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--selection-accent);
}

.quality-range {
  width: 100%;
  accent-color: var(--selection-accent);
}

.path-row {
  display: flex;
  align-items: center;
  gap: 6px;
}

.path-box {
  flex: 1;
  min-width: 0;
  padding: 6px 9px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--input-bg);
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--muted-foreground);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.browse-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  background: var(--surface-subtle);
  font-size: 12px;
  white-space: nowrap;
}

.browse-btn:hover:not(:disabled) {
  background: var(--surface-hover);
}

.error-box {
  padding: 8px 10px;
  border-radius: 6px;
  background: var(--destructive-soft);
  color: var(--destructive);
  font-size: 12px;
  line-height: 1.45;
}

.dialog-footer {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  padding: 12px 16px;
  border-top: 1px solid var(--border);
  background: var(--surface-chrome);
}

.btn-secondary {
  height: 32px;
  padding: 0 14px;
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  background: transparent;
  font-size: 12.5px;
}

.btn-secondary:hover:not(:disabled) {
  background: var(--surface-hover);
}

.btn-primary {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 16px;
  border: none;
  border-radius: 6px;
  background: var(--selection-accent);
  color: #ffffff;
  font-size: 12.5px;
  font-weight: var(--font-weight-medium);
}

.btn-primary:hover:not(:disabled) {
  filter: brightness(1.06);
}

.btn-primary:disabled,
.btn-secondary:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
</style>
