// 胶片非破坏编辑全局状态、零拷贝快加载、显存预热调度与目录 Sidecar 同步（防抖保存 + 切图强制刷盘 + 50 步撤销）。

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
  type FilmParams,
} from './types'
import { EditHistoryStack } from './history'
import { parseMpesPacket } from './sourcePacket'
import type { DecodedSourceInput } from './webgpuRenderer'
import { solveWhiteBalanceFromLinearRgb } from './math'
import { buildEditSourceUrl } from '../utils/mediaUrl'

export type EditorToolMode = 'none' | 'wb-picker' | 'film-base-picker' | 'crop'

/// `PhotoStage` 挂载 WebGPU 渲染器后向 store 注册的显存桥接接口（解耦渲染细节与状态机）
export interface StageGpuBridge {
  getMaxTextureDim: () => number
  hasCached: (filePath: string) => boolean
  activateCached: (filePath: string) => EditSourceMeta | null
  uploadAndActivate: (filePath: string, input: DecodedSourceInput) => void
  preheat: (filePath: string, input: DecodedSourceInput, filmParams?: FilmParams) => void
  sampleLinearRgb5x5: (u: number, v: number) => Promise<[number, number, number] | null>
  clearActiveScreen: () => void
  clearAll: () => void
}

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
  /// 每次切换到新照片成功加载时递增（驱动画布重置 Fit 视图；超大图原地升级不递增）
  sourceEpoch: number
  /// 每次参数变化或新帧就绪递增，驱动 WebGPU 渲染器重绘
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
  sourceEpoch: 0,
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

const histogram = shallowRef<DualZoneHistogram | null>(null)
const history = new EditHistoryStack()

// 轻量编辑参数内存缓存（仅极小 JSON 对象，上限 64 条），配合显存纹理池实现 0 IPC 瞬切
const PARAMS_CACHE_MAX = 64
const paramsCache = new Map<string, EditParams | null>()

let gpuBridge: StageGpuBridge | null = null
let loadSeq = 0
let preheatSeq = 0
let activeAbort: AbortController | null = null
let preheatAbort: AbortController | null = null
let upgradingFullKey: string | null = null
let saveTimer: number | null = null
let pendingSavePath: string | null = null
let onEditedStateChanged: ((filePath: string, isEdited: boolean) => void) | null = null

function cachePutParams(filePath: string, val: EditParams | null) {
  paramsCache.delete(filePath)
  paramsCache.set(filePath, val ? cloneEditParams(val) : null)
  if (paramsCache.size > PARAMS_CACHE_MAX) {
    const oldest = paramsCache.keys().next().value
    if (oldest !== undefined) paramsCache.delete(oldest)
  }
}

async function fetchSavedParams(filePath: string): Promise<EditParams | null> {
  if (paramsCache.has(filePath)) {
    const cached = paramsCache.get(filePath) ?? null
    return cached ? cloneEditParams(cached) : null
  }
  const saved = await invoke<EditParams | null>('get_edit_params', { filePath }).catch(() => null)
  cachePutParams(filePath, saved)
  return saved
}

function isAbortError(err: unknown): boolean {
  return err instanceof DOMException && err.name === 'AbortError'
}

/// 从 `editsrc://` 拉取并解码图像源：
/// - 普通无自定义 ICC 的 8-bit sRGB（JPG/PNG/BMP）：后端直接返回 5MB 压缩流，前端 `createImageBitmap` 多线程原生解码；
/// - Ultra HDR / 带自定义 ICC / 16-bit / TIF / 3F：后端返回 `MPES v2` 无损包；
/// - 若浏览器对个别奇异文件解码失败或超显存边长，自动回退 `?fast=0` 无损 `MPES v2`。
async function fetchDecodedSource(
  filePath: string,
  options: { maxDim: number; allowFast: boolean; signal: AbortSignal; maxTexDim: number },
): Promise<DecodedSourceInput> {
  const url = buildEditSourceUrl(filePath, options.maxDim, options.allowFast)
  if (!url) throw new Error('无效的文件路径')

  const resp = await fetch(url, { signal: options.signal })
  if (!resp.ok) {
    const msg = await resp.text().catch(() => `HTTP ${resp.status}`)
    throw new Error(msg || `无法加载编辑源 (${resp.status})`)
  }

  const contentType = resp.headers.get('content-type') ?? ''
  if (contentType.startsWith('image/')) {
    try {
      const blob = await resp.blob()
      if (options.signal.aborted) {
        throw new DOMException('Aborted', 'AbortError')
      }
      const bitmap = await createImageBitmap(blob, {
        imageOrientation: 'from-image',
        colorSpaceConversion: 'none',
      })
      if (options.signal.aborted) {
        bitmap.close()
        throw new DOMException('Aborted', 'AbortError')
      }
      if (bitmap.width > options.maxTexDim || bitmap.height > options.maxTexDim) {
        bitmap.close()
        return fetchDecodedSource(filePath, {
          ...options,
          maxDim: options.maxTexDim,
          allowFast: false,
        })
      }
      const meta: EditSourceMeta = {
        width: bitmap.width,
        height: bitmap.height,
        origWidth: bitmap.width,
        origHeight: bitmap.height,
        isNativeHdr: false,
        is16Bit: false,
        isFlextight3f: false,
        hasEmbeddedIcc: false,
        nativeHdrStops: 0,
        pixelFormat: 'rgba8_srgb',
        isFullResolution: true,
      }
      return { kind: 'bitmap', bitmap, meta }
    } catch (err) {
      if (isAbortError(err)) throw err
      // 个别非标准 BMP/JPG 浏览器无法解码时无缝回退 Rust 无损路径
      if (options.allowFast) {
        return fetchDecodedSource(filePath, { ...options, allowFast: false })
      }
      throw err
    }
  }

  const buf = await resp.arrayBuffer()
  if (options.signal.aborted) {
    throw new DOMException('Aborted', 'AbortError')
  }
  const packet = parseMpesPacket(buf)
  return { kind: 'mpes', packet }
}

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
    cachePutParams(filePath, edited ? paramsSnapshot : null)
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
  // 立即同步内存参数缓存，切回该照片时无需等落盘即可命中最新参数
  cachePutParams(targetPath, isIdentityParams(state.params, isHdr) ? null : state.params)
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
  function registerGpuBridge(bridge: StageGpuBridge | null) {
    gpuBridge = bridge
  }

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

  function cancelPreheat() {
    preheatSeq += 1
    if (preheatAbort) {
      preheatAbort.abort()
      preheatAbort = null
    }
  }

  function invalidatePaths(paths: string[]) {
    for (const p of paths) {
      paramsCache.delete(p)
    }
  }

  async function openFile(filePath: string | null): Promise<void> {
    // 同一张照片已处于就绪态（如切换信息/调色面板）：零开销直接复用
    if (
      filePath &&
      state.filePath === filePath &&
      state.sourceMeta !== null &&
      !state.loadingSource &&
      !state.loadError &&
      gpuBridge?.hasCached(filePath)
    ) {
      return
    }

    // 抢占取消正在进行的旧切图和后台预热，杜绝连按翻图堵车
    cancelPreheat()
    if (activeAbort) {
      activeAbort.abort()
      activeAbort = null
    }

    if (saveTimer !== null || pendingSavePath !== null) {
      await flushPendingEditSave()
    }

    const seq = ++loadSeq
    upgradingFullKey = null
    state.upgradingFullRes = false
    state.toolMode = 'none'
    state.showBefore = false
    state.loadError = null

    if (!filePath) {
      state.filePath = null
      state.sourceMeta = null
      histogram.value = null
      state.params = createDefaultEditParams(false)
      state.isEdited = false
      state.loadingSource = false
      history.reset(state.params)
      syncHistoryFlags()
      return
    }

    const bridge = gpuBridge
    if (!bridge) {
      state.filePath = filePath
      state.loadingSource = false
      return
    }

    // ── 显存池命中快路径（上一张 / 已预热下一张）：0 解码、0 IPC、单帧瞬切！──
    const cachedMeta = bridge.activateCached(filePath)
    if (cachedMeta) {
      const applyCached = (saved: EditParams | null) => {
        state.filePath = filePath
        state.sourceMeta = cachedMeta
        state.params = normalizeEditParams(saved, cachedMeta.isNativeHdr)
        histogram.value = null
        history.reset(state.params, '打开照片')
        syncHistoryFlags()
        updateEditedFlag()
        state.loadingSource = false
        state.sourceEpoch += 1
        state.renderVersion += 1
      }

      if (paramsCache.has(filePath)) {
        const cachedParams = paramsCache.get(filePath) ?? null
        applyCached(cachedParams ? cloneEditParams(cachedParams) : null)
        return
      }

      state.filePath = filePath
      state.loadingSource = true
      const saved = await fetchSavedParams(filePath)
      if (seq !== loadSeq) return
      applyCached(saved)
      return
    }

    // ── 冷加载路径（压缩流快传或无损 MPES v2 + AbortController）──
    state.filePath = filePath
    state.loadingSource = true
    histogram.value = null

    const controller = new AbortController()
    activeAbort = controller

    try {
      const [decoded, saved] = await Promise.all([
        fetchDecodedSource(filePath, {
          maxDim: 0,
          allowFast: true,
          signal: controller.signal,
          maxTexDim: bridge.getMaxTextureDim(),
        }),
        fetchSavedParams(filePath),
      ])

      if (seq !== loadSeq || controller.signal.aborted) {
        if (decoded.kind === 'bitmap') decoded.bitmap.close()
        return
      }

      const meta = decoded.kind === 'bitmap' ? decoded.meta : decoded.packet.meta
      bridge.uploadAndActivate(filePath, decoded)
      state.sourceMeta = meta
      state.params = normalizeEditParams(saved, meta.isNativeHdr)
      history.reset(state.params, '打开照片')
      syncHistoryFlags()
      updateEditedFlag()
      state.loadingSource = false
      state.sourceEpoch += 1
      state.renderVersion += 1
    } catch (err) {
      if (seq !== loadSeq || isAbortError(err)) return
      console.error('[editorStore] openFile failed:', err)
      state.sourceMeta = null
      state.loadingSource = false
      state.loadError = err instanceof Error ? err.message : String(err)
    } finally {
      if (activeAbort === controller) {
        activeAbort = null
      }
    }
  }

  /// 后台顺次预热相邻照片（优先下一张、次之上一张、再同组格式）直接进入 GPU 显存纹理池
  async function preheatAdjacent(paths: string[]): Promise<void> {
    cancelPreheat()
    const bridge = gpuBridge
    if (!bridge || paths.length === 0) return

    const mySeq = ++preheatSeq
    const controller = new AbortController()
    preheatAbort = controller

    try {
      for (const path of paths) {
        if (mySeq !== preheatSeq || controller.signal.aborted) return
        if (!path || path === state.filePath || bridge.hasCached(path)) continue

        const [decoded, saved] = await Promise.all([
          fetchDecodedSource(path, {
            maxDim: 0,
            allowFast: true,
            signal: controller.signal,
            maxTexDim: bridge.getMaxTextureDim(),
          }),
          fetchSavedParams(path),
        ])

        if (mySeq !== preheatSeq || controller.signal.aborted) {
          if (decoded.kind === 'bitmap') decoded.bitmap.close()
          return
        }

        const meta = decoded.kind === 'bitmap' ? decoded.meta : decoded.packet.meta
        const normalized = normalizeEditParams(saved, meta.isNativeHdr)
        bridge.preheat(path, decoded, normalized.film)
      }
    } catch (err) {
      if (!isAbortError(err)) {
        // 静默忽略后台预热失败，不影响前台主流程
      }
    } finally {
      if (preheatAbort === controller) {
        preheatAbort = null
      }
    }
  }

  /// 离开单图退回网格时释放显存与状态（保留 GPUDevice 常驻）
  async function releaseSource(): Promise<void> {
    cancelPreheat()
    await openFile(null)
    gpuBridge?.clearAll()
  }

  /// 仅针对超大中画幅/大画幅扫描图：放大超过当前 4K 工作图分辨率或切 1:1 时，
  /// 后台静默拉取原生全分辨率并原地替换显存槽位，不重置调色参数/撤销栈/缩放平移位置。
  async function ensureFullResolution(gpuMaxDim: number): Promise<void> {
    const filePath = state.filePath
    const meta = state.sourceMeta
    const bridge = gpuBridge
    if (!filePath || !meta || !bridge || meta.isFullResolution) return
    const targetMax = Math.max(Math.min(Math.round(gpuMaxDim), 16384), 4096)
    const curLong = Math.max(meta.width, meta.height)
    const origLong = Math.max(meta.origWidth, meta.origHeight)
    if (curLong >= Math.min(origLong, targetMax)) return

    const reqKey = `${filePath}@${targetMax}`
    if (upgradingFullKey === reqKey) return
    upgradingFullKey = reqKey

    const seq = loadSeq
    const controller = new AbortController()
    state.upgradingFullRes = true
    try {
      const decoded = await fetchDecodedSource(filePath, {
        maxDim: targetMax,
        allowFast: false,
        signal: controller.signal,
        maxTexDim: targetMax,
      })
      if (seq !== loadSeq || state.filePath !== filePath) {
        if (decoded.kind === 'bitmap') decoded.bitmap.close()
        return
      }

      const fullMeta = decoded.kind === 'bitmap' ? decoded.meta : decoded.packet.meta
      bridge.uploadAndActivate(filePath, decoded)
      state.sourceMeta = fullMeta
      // 注意：不递增 sourceEpoch，仅递增 renderVersion 保持当前缩放与平移焦点
      state.renderVersion += 1
    } catch (err) {
      if (!isAbortError(err)) {
        console.warn('[editorStore] ensureFullResolution failed:', err)
      }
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

  /// 中性灰 / 负片片基吸管采样（GPU 5×5 按需回读，兼容全部加载路径且零 JS 像素常驻）
  async function applySampleAtSourceUv(u: number, v: number): Promise<boolean> {
    if (!gpuBridge) return false
    const linearRgb = await gpuBridge.sampleLinearRgb5x5(u, v)
    if (!linearRgb) return false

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
    histogram,
    registerGpuBridge,
    setEditedStateListener,
    setWebGpuStatus,
    setHistogram,
    setToolMode,
    clearToolMode,
    setShowBefore,
    toggleClipping,
    setCropAspectId,
    cancelPreheat,
    invalidatePaths,
    openFile,
    preheatAdjacent,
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
