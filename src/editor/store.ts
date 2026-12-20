// 胶片非破坏编辑全局状态与目录 Sidecar 同步（防抖保存 + 切图强制刷盘 + 50 步撤销）。

import { reactive, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  cloneEditParams,
  createDefaultEditParams,
  isIdentityParams,
  normalizeEditParams,
  type DualZoneHistogram,
  type EditParams,
  type EditSourceMeta,
} from './types'
import { EditHistoryStack } from './history'
import { parseMpesPacket, sampleLinearRgb5x5, type ParsedEditSourcePacket } from './sourcePacket'
import { solveWhiteBalanceFromLinearRgb } from './math'
import { buildEditSourceUrl } from '../utils/mediaUrl'

export type EditorToolMode = 'none' | 'wb-picker' | 'film-base-picker' | 'crop'

interface EditorStoreState {
  filePath: string | null
  loadingSource: boolean
  upgradingFullRes: boolean
  loadError: string | null
  webgpuError: string | null
  hdrCanvasActive: boolean
  displayIsHdr: boolean
  sourceMeta: EditSourceMeta | null
  params: EditParams
  /// 每次参数变化递增，驱动 WebGPU 渲染器重绘
  renderVersion: number
  canUndo: boolean
  canRedo: boolean
  isEdited: boolean
  saving: boolean
  toolMode: EditorToolMode
  showBefore: boolean
  showClipping: boolean
  clipboardParams: EditParams | null
  /// 裁剪画幅预设 id（供 UI 高亮显示）
  cropAspectId: string
}

const state = reactive<EditorStoreState>({
  filePath: null,
  loadingSource: false,
  upgradingFullRes: false,
  loadError: null,
  webgpuError: null,
  hdrCanvasActive: false,
  displayIsHdr: false,
  sourceMeta: null,
  params: createDefaultEditParams(false),
  renderVersion: 0,
  canUndo: false,
  canRedo: false,
  isEdited: false,
  saving: false,
  toolMode: 'none',
  showBefore: false,
  showClipping: false,
  clipboardParams: null,
  cropAspectId: 'original',
})

// 大二进制包与直方图使用 shallowRef，避免 Vue Deep Proxy 递归代理几十 MB 数组
const sourcePacket = shallowRef<ParsedEditSourcePacket | null>(null)
const histogram = shallowRef<DualZoneHistogram | null>(null)

const history = new EditHistoryStack()
let loadSeq = 0
let upgradingFullKey: string | null = null
let saveTimer: number | null = null
let pendingSavePath: string | null = null
let onEditedStateChanged: ((filePath: string, isEdited: boolean) => void) | null = null

function syncHistoryFlags() {
  state.canUndo = history.canUndo
  state.canRedo = history.canRedo
}

function updateEditedFlag() {
  state.isEdited = !isIdentityParams(state.params, state.sourceMeta?.isNativeHdr ?? false)
}

async function performSave(filePath: string, paramsSnapshot: EditParams, sourceIsHdr: boolean) {
  state.saving = true
  try {
    const edited = await invoke<boolean>('save_edit_params', {
      filePath,
      params: paramsSnapshot,
      sourceIsHdr,
    })
    if (state.filePath === filePath) {
      state.isEdited = edited
    }
    onEditedStateChanged?.(filePath, edited)
  } catch (err) {
    console.error('[editorStore] save_edit_params failed:', err)
  } finally {
    state.saving = false
  }
}

function scheduleSave() {
  if (!state.filePath) return
  pendingSavePath = state.filePath
  if (saveTimer !== null) {
    window.clearTimeout(saveTimer)
  }
  const targetPath = state.filePath
  const isHdr = state.sourceMeta?.isNativeHdr ?? false
  saveTimer = window.setTimeout(() => {
    saveTimer = null
    if (pendingSavePath === targetPath) {
      pendingSavePath = null
      void performSave(targetPath, cloneEditParams(state.params), isHdr)
    }
  }, 450)
}

export async function flushPendingEditSave(): Promise<void> {
  if (saveTimer !== null) {
    window.clearTimeout(saveTimer)
    saveTimer = null
  }
  if (pendingSavePath && state.filePath === pendingSavePath) {
    const targetPath = pendingSavePath
    pendingSavePath = null
    await performSave(
      targetPath,
      cloneEditParams(state.params),
      state.sourceMeta?.isNativeHdr ?? false,
    )
  }
}

export function useEditorStore() {
  function setEditedStateListener(cb: ((filePath: string, isEdited: boolean) => void) | null) {
    onEditedStateChanged = cb
  }

  function setWebGpuStatus(hdrCanvasActive: boolean, displayIsHdr: boolean, error: string | null) {
    state.hdrCanvasActive = hdrCanvasActive
    state.displayIsHdr = displayIsHdr
    state.webgpuError = error
  }

  function setHistogram(hist: DualZoneHistogram | null) {
    histogram.value = hist
  }

  function setToolMode(mode: EditorToolMode) {
    state.toolMode = state.toolMode === mode ? 'none' : mode
  }

  function clearToolMode() {
    state.toolMode = 'none'
  }

  function setShowBefore(v: boolean) {
    if (state.showBefore !== v) {
      state.showBefore = v
      state.renderVersion += 1
    }
  }

  function toggleClipping() {
    state.showClipping = !state.showClipping
    state.renderVersion += 1
  }

  function setCropAspectId(id: string) {
    state.cropAspectId = id
  }

  async function openFile(filePath: string | null): Promise<void> {
    // 同一张照片已加载完成（例如在信息/调色/无面板之间切换）：零重载直接复用
    if (
      filePath &&
      state.filePath === filePath &&
      sourcePacket.value !== null &&
      !state.loadingSource &&
      !state.loadError
    ) {
      return
    }

    await flushPendingEditSave()

    const seq = ++loadSeq
    upgradingFullKey = null
    state.upgradingFullRes = false
    state.toolMode = 'none'
    state.showBefore = false
    state.loadError = null

    if (!filePath) {
      state.filePath = null
      state.sourceMeta = null
      sourcePacket.value = null
      histogram.value = null
      state.params = createDefaultEditParams(false)
      state.isEdited = false
      history.reset(state.params)
      syncHistoryFlags()
      return
    }

    state.filePath = filePath
    state.loadingSource = true
    histogram.value = null

    const url = buildEditSourceUrl(filePath)
    if (!url) {
      state.loadingSource = false
      state.loadError = '无效的文件路径'
      return
    }

    try {
      const [resp, saved] = await Promise.all([
        fetch(url),
        invoke<EditParams | null>('get_edit_params', { filePath }).catch(() => null),
      ])
      if (seq !== loadSeq) return
      if (!resp.ok) {
        const msg = await resp.text().catch(() => `HTTP ${resp.status}`)
        throw new Error(msg || `无法加载编辑源 (${resp.status})`)
      }

      const buf = await resp.arrayBuffer()
      if (seq !== loadSeq) return

      const parsed = parseMpesPacket(buf)
      sourcePacket.value = parsed
      state.sourceMeta = parsed.meta
      state.params = normalizeEditParams(saved, parsed.meta.isNativeHdr)
      history.reset(state.params, '打开照片')
      syncHistoryFlags()
      updateEditedFlag()
      state.loadingSource = false
      state.renderVersion += 1
    } catch (err) {
      if (seq !== loadSeq) return
      console.error('[editorStore] openFile failed:', err)
      sourcePacket.value = null
      state.sourceMeta = null
      state.loadingSource = false
      state.loadError = err instanceof Error ? err.message : String(err)
    }
  }

  /// 离开单图退回网格时释放源图内存（保持编辑参数已刷盘、不闪烁）
  async function releaseSource(): Promise<void> {
    await openFile(null)
  }

  /// 仅针对超大中画幅/大画幅扫描图：当用户放大超过当前 4K 工作图分辨率或切到 1:1 时，
  /// 后台静默拉取原生全分辨率（上限对齐 GPU 真实 `maxTextureDimension2D`）并原地替换，
  /// 不清空画面、不重置调色参数/撤销栈/缩放平移位置。
  async function ensureFullResolution(gpuMaxDim: number): Promise<void> {
    const filePath = state.filePath
    const meta = state.sourceMeta
    if (!filePath || !meta || meta.isFullResolution) return
    const targetMax = Math.max(Math.min(Math.round(gpuMaxDim), 16384), 4096)
    const curLong = Math.max(meta.width, meta.height)
    const origLong = Math.max(meta.origWidth, meta.origHeight)
    if (curLong >= Math.min(origLong, targetMax)) return

    const reqKey = `${filePath}@${targetMax}`
    if (upgradingFullKey === reqKey) return
    upgradingFullKey = reqKey

    const seq = loadSeq
    state.upgradingFullRes = true
    try {
      const url = buildEditSourceUrl(filePath, targetMax)
      if (!url) return
      const resp = await fetch(url)
      if (seq !== loadSeq || state.filePath !== filePath) return
      if (!resp.ok) return

      const buf = await resp.arrayBuffer()
      if (seq !== loadSeq || state.filePath !== filePath) return

      const parsed = parseMpesPacket(buf)
      sourcePacket.value = parsed
      state.sourceMeta = parsed.meta
      state.renderVersion += 1
    } catch (err) {
      console.warn('[editorStore] ensureFullResolution failed:', err)
    } finally {
      if (seq === loadSeq) {
        state.upgradingFullRes = false
        if (upgradingFullKey === reqKey) {
          upgradingFullKey = null
        }
      }
    }
  }

  /// 滑块或曲线拖动开始
  function beginGesture() {
    history.beginGesture(state.params)
  }

  /// 滑块或曲线拖动实时预览（不写盘、不压历史）
  function mutateLive(mutator: (p: EditParams) => void) {
    mutator(state.params)
    updateEditedFlag()
    state.renderVersion += 1
  }

  /// 滑块或曲线拖动结束提交历史并防抖写盘
  function commitGesture(label: string) {
    if (history.commitGesture(label, state.params)) {
      syncHistoryFlags()
      scheduleSave()
    }
  }

  /// 离散原子操作（点按钮、预设、旋转、吸管、双击单个复位等）
  function applyChange(label: string, mutator: (p: EditParams) => void, allowCoalesce = true) {
    mutator(state.params)
    updateEditedFlag()
    state.renderVersion += 1
    if (history.push(label, state.params, allowCoalesce)) {
      syncHistoryFlags()
      scheduleSave()
    }
  }

  /// 中性灰 / 负片片基吸管采样应用
  function applySampleAtSourceUv(u: number, v: number): boolean {
    const pkt = sourcePacket.value
    if (!pkt) return false
    const linearRgb = sampleLinearRgb5x5(pkt, u, v)

    if (state.toolMode === 'film-base-picker') {
      applyChange(
        '采样负片片基',
        (p) => {
          p.film.mode = 'negative_linear'
          p.film.baseRgb = [
            Math.max(linearRgb[0], 0.02),
            Math.max(linearRgb[1], 0.02),
            Math.max(linearRgb[2], 0.02),
          ]
        },
        false,
      )
      state.toolMode = 'none'
      return true
    }

    if (state.toolMode === 'wb-picker') {
      // 若当前处于负片反相模式，需先把采样到的线性透射值经过同样的反相后再算白平衡
      let sampleForWb: [number, number, number] = linearRgb
      if (state.params.film.mode === 'negative_linear') {
        const base = state.params.film.baseRgb
        const inv = (c: number, b: number) => {
          const t = Math.min(Math.max(c / Math.max(b, 0.02), 0), 1)
          const oetf = t <= 0.0031308 ? t * 12.92 : 1.055 * Math.pow(t, 1 / 2.4) - 0.055
          const invEnc = Math.min(Math.max(1 - oetf, 0), 1)
          return invEnc <= 0.04045 ? invEnc / 12.92 : Math.pow((invEnc + 0.055) / 1.055, 2.4)
        }
        sampleForWb = [
          inv(linearRgb[0], base[0]),
          inv(linearRgb[1], base[1]),
          inv(linearRgb[2], base[2]),
        ]
      }
      const solved = solveWhiteBalanceFromLinearRgb(sampleForWb)
      applyChange(
        '白平衡吸管校灰',
        (p) => {
          p.wb.temperature = solved.temperature
          p.wb.tint = solved.tint
          p.wb.gainRgb = solved.gainRgb
        },
        false,
      )
      state.toolMode = 'none'
      return true
    }

    return false
  }

  function undo(): boolean {
    const prev = history.undo()
    if (!prev) return false
    state.params = prev
    syncHistoryFlags()
    updateEditedFlag()
    state.renderVersion += 1
    scheduleSave()
    return true
  }

  function redo(): boolean {
    const next = history.redo()
    if (!next) return false
    state.params = next
    syncHistoryFlags()
    updateEditedFlag()
    state.renderVersion += 1
    scheduleSave()
    return true
  }

  function resetAll() {
    const def = createDefaultEditParams(state.sourceMeta?.isNativeHdr ?? false)
    applyChange(
      '重置全部调整',
      () => {
        state.params = def
      },
      false,
    )
    state.toolMode = 'none'
  }

  function copyParams() {
    state.clipboardParams = cloneEditParams(state.params)
  }

  function pasteParams(): boolean {
    if (!state.clipboardParams) return false
    const copied = cloneEditParams(state.clipboardParams)
    applyChange(
      '粘贴调整参数',
      () => {
        state.params = copied
      },
      false,
    )
    return true
  }

  return {
    state,
    sourcePacket,
    histogram,
    setEditedStateListener,
    setWebGpuStatus,
    setHistogram,
    setToolMode,
    clearToolMode,
    setShowBefore,
    toggleClipping,
    setCropAspectId,
    openFile,
    releaseSource,
    ensureFullResolution,
    beginGesture,
    mutateLive,
    commitGesture,
    applyChange,
    applySampleAtSourceUv,
    undo,
    redo,
    resetAll,
    copyParams,
    pasteParams,
    flushPendingEditSave,
  }
}
