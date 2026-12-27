import { reactive } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type {
  FocalStatRecord,
  FolderFocalScanProgress,
  FolderFocalScanResult,
} from '../types/exif'
import type { ImageGroup } from '../types/image'
import { extractDateKey } from '../utils/focalLength'

const MAX_CACHED_FOLDERS = 64

export interface DirectFolderSnapshot {
  dirPath: string
  totalPhotos: number
  folderCount: number
  minDate: string | null
  maxDate: string | null
  records: FocalStatRecord[]
  updatedAt: number
}

export interface RecursiveFolderSnapshot extends FolderFocalScanResult {
  updatedAt: number
}

interface ActiveScanEntry {
  scanId: string
  dirPath: string
  phase: 'discovering' | 'scanning'
  processed: number
  total: number
  foldersScanned: number
}

interface FolderStatsCacheState {
  /// 纯内存缓存（不落盘）：目录路径 -> 直属目录快照
  directCache: Record<string, DirectFolderSnapshot>
  /// 纯内存缓存（不落盘）：目录路径 -> 递归全目录树快照
  recursiveCache: Record<string, RecursiveFolderSnapshot>
  /// 正在后台进行的递归统计任务（切目录不丢失进度，支持取消）
  activeScans: Record<string, ActiveScanEntry>
  /// 最近一次统计错误（按目录路径）
  scanErrors: Record<string, string>
}

const directLru: string[] = []
const recursiveLru: string[] = []
let scanCounter = 0

/// 统一路径规范化，避免 Windows 盘符大小写或尾斜杠导致缓存未命中。
export function normalizeFolderCacheKey(path: string): string {
  const unified = path.replace(/\\/g, '/')
  const trimmed = unified.length > 3 ? unified.replace(/\/+$/, '') : unified
  return trimmed.toLowerCase()
}

function touchLru(lru: string[], cache: Record<string, unknown>, key: string) {
  const idx = lru.indexOf(key)
  if (idx >= 0) lru.splice(idx, 1)
  lru.push(key)
  while (lru.length > MAX_CACHED_FOLDERS) {
    const oldest = lru.shift()
    if (oldest) delete cache[oldest]
  }
}

const state = reactive<FolderStatsCacheState>({
  directCache: {},
  recursiveCache: {},
  activeScans: {},
  scanErrors: {},
})

/// 将当前目录直属 `ImageGroup[]` 压缩为与后端同构的 `FocalStatRecord[]`，
/// 保证直属统计与递归统计共用同一套前端解析与聚合引擎。
export function buildDirectSnapshot(
  dirPath: string,
  images: readonly ImageGroup[],
  folderCount: number,
): DirectFolderSnapshot {
  const agg = new Map<string, FocalStatRecord>()
  let minDate: string | null = null
  let maxDate: string | null = null

  for (const img of images) {
    const info = img.exifInfo
    const dateKey = extractDateKey(info?.datetime, img.fileCreatedTime)
    if (dateKey) {
      if (!minDate || dateKey < minDate) minDate = dateKey
      if (!maxDate || dateKey > maxDate) maxDate = dateKey
    }

    const fl35 = info?.focalLength35mm != null && info.focalLength35mm > 0 ? info.focalLength35mm : null
    const fl =
      info?.focalLength != null && Number.isFinite(info.focalLength) && info.focalLength > 0
        ? Math.round(info.focalLength * 10) / 10
        : null
    const filmFormat = info?.filmFormat?.trim() || null
    const filmStock = info?.filmStock?.trim() || null
    const make = info?.cameraMake?.trim() || null
    const model = info?.cameraModel?.trim() || null
    const crop =
      info?.focalPlaneCropFactor != null &&
      Number.isFinite(info.focalPlaneCropFactor) &&
      info.focalPlaneCropFactor > 0
        ? Math.round(info.focalPlaneCropFactor * 100) / 100
        : null

    const key = `${fl35 ?? ''}|${fl ?? ''}|${filmFormat ?? ''}|${filmStock ?? ''}|${make ?? ''}|${model ?? ''}|${crop ?? ''}`
    const existing = agg.get(key)
    if (existing) {
      existing.count += 1
    } else {
      agg.set(key, {
        focalLength35mm: fl35,
        focalLength: fl,
        filmFormat,
        filmStock,
        cameraMake: make,
        cameraModel: model,
        focalPlaneCropFactor: crop,
        count: 1,
      })
    }
  }

  return {
    dirPath,
    totalPhotos: images.length,
    folderCount,
    minDate,
    maxDate,
    records: Array.from(agg.values()),
    updatedAt: Date.now(),
  }
}

export function useFolderStatsCache() {
  function getDirect(dirPath: string | null): DirectFolderSnapshot | null {
    if (!dirPath) return null
    return state.directCache[normalizeFolderCacheKey(dirPath)] ?? null
  }

  function setDirect(snapshot: DirectFolderSnapshot) {
    const key = normalizeFolderCacheKey(snapshot.dirPath)
    state.directCache[key] = snapshot
    touchLru(directLru, state.directCache, key)
  }

  function getRecursive(dirPath: string | null): RecursiveFolderSnapshot | null {
    if (!dirPath) return null
    return state.recursiveCache[normalizeFolderCacheKey(dirPath)] ?? null
  }

  function getActiveScan(dirPath: string | null): ActiveScanEntry | null {
    if (!dirPath) return null
    return state.activeScans[normalizeFolderCacheKey(dirPath)] ?? null
  }

  function getScanError(dirPath: string | null): string | null {
    if (!dirPath) return null
    return state.scanErrors[normalizeFolderCacheKey(dirPath)] ?? null
  }

  async function startRecursiveScan(dirPath: string): Promise<RecursiveFolderSnapshot | null> {
    const key = normalizeFolderCacheKey(dirPath)
    // 若该目录已有正在进行的扫描任务，避免重复启动
    if (state.activeScans[key]) return null

    const scanId = `fscan-${Date.now()}-${++scanCounter}`
    delete state.scanErrors[key]
    state.activeScans[key] = {
      scanId,
      dirPath,
      phase: 'discovering',
      processed: 0,
      total: 0,
      foldersScanned: 0,
    }

    let unlisten: UnlistenFn | null = null
    try {
      unlisten = await listen<FolderFocalScanProgress>('folder-focal-scan-progress', event => {
        const p = event.payload
        if (p.scanId !== scanId) return
        const active = state.activeScans[key]
        if (!active || active.scanId !== scanId) return
        active.phase = p.phase
        active.processed = p.processed
        active.total = p.total
        active.foldersScanned = p.foldersScanned
      })

      const result = await invoke<FolderFocalScanResult>('scan_folder_focal_stats', {
        dirPath,
        scanId,
      })

      if (result.cancelled) {
        return null
      }

      const snapshot: RecursiveFolderSnapshot = {
        ...result,
        updatedAt: Date.now(),
      }
      state.recursiveCache[key] = snapshot
      touchLru(recursiveLru, state.recursiveCache, key)
      return snapshot
    } catch (e) {
      console.error('Failed to scan folder focal stats:', e)
      state.scanErrors[key] = String(e)
      return null
    } finally {
      unlisten?.()
      if (state.activeScans[key]?.scanId === scanId) {
        delete state.activeScans[key]
      }
    }
  }

  async function cancelRecursiveScan(dirPath: string) {
    const key = normalizeFolderCacheKey(dirPath)
    const active = state.activeScans[key]
    if (!active) return
    try {
      await invoke('cancel_folder_focal_scan', { scanId: active.scanId })
    } catch (e) {
      console.error('Failed to cancel focal scan:', e)
    }
  }

  /// 目录发生变更（删除、修改 EXIF、HDR 转换、手动刷新）时，清除当前目录及所有覆盖它的祖先递归缓存。
  function invalidatePathAndAncestors(dirPath: string | null) {
    if (!dirPath) return
    const target = normalizeFolderCacheKey(dirPath)

    if (target in state.directCache) {
      delete state.directCache[target]
      const idx = directLru.indexOf(target)
      if (idx >= 0) directLru.splice(idx, 1)
    }

    for (const cachedKey of Object.keys(state.recursiveCache)) {
      const prefix = cachedKey.endsWith('/') ? cachedKey : `${cachedKey}/`
      if (target === cachedKey || target.startsWith(prefix)) {
        delete state.recursiveCache[cachedKey]
        const idx = recursiveLru.indexOf(cachedKey)
        if (idx >= 0) recursiveLru.splice(idx, 1)
      }
    }
  }

  return {
    state,
    getDirect,
    setDirect,
    getRecursive,
    getActiveScan,
    getScanError,
    startRecursiveScan,
    cancelRecursiveScan,
    invalidatePathAndAncestors,
  }
}
