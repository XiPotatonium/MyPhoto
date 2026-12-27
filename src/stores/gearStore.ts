import { reactive } from 'vue'
import type { CameraCropMapping } from '../utils/focalLength'
import type { FilmProcess, FilmStockEntry } from '../utils/filmStocks'

const STORAGE_PRESETS_KEY = 'myphoto:gear-presets:v1'
const STORAGE_CROP_MAP_KEY = 'myphoto:camera-crop-map:v1'
const STORAGE_HISTORY_KEY = 'myphoto:exif-field-history:v1'
const STORAGE_CUSTOM_FILMS_KEY = 'myphoto:custom-film-stocks:v1'
const STORAGE_RECENT_FILMS_KEY = 'myphoto:recent-film-stocks:v1'
const MAX_HISTORY_ITEMS = 30
const MAX_RECENT_FILMS = 6

export interface GearPreset {
  id: string
  name: string
  cameraMake: string
  cameraModel: string
  lensModel: string
  filmFormat?: string | null
  cropFactor: number | null
  focalLength: number | null
  focalLength35mm: number | null
}

export interface CustomFilmStock {
  id: string
  name: string
  iso: number
  process: FilmProcess
}

export interface ExifFieldHistory {
  cameraMakes: string[]
  cameraModels: string[]
  lensModels: string[]
}

interface GearStoreState {
  presets: GearPreset[]
  cameraCropMap: Record<string, CameraCropMapping>
  history: ExifFieldHistory
  customFilmStocks: CustomFilmStock[]
  recentFilmStocks: string[]
}

function safeReadJson<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key)
    if (!raw) return fallback
    return JSON.parse(raw) as T
  } catch {
    return fallback
  }
}

function safeWriteJson(key: string, value: unknown) {
  try {
    window.localStorage.setItem(key, JSON.stringify(value))
  } catch {
    // 忽略隐私模式或配额异常
  }
}

const state = reactive<GearStoreState>({
  presets: safeReadJson<GearPreset[]>(STORAGE_PRESETS_KEY, []),
  cameraCropMap: safeReadJson<Record<string, CameraCropMapping>>(STORAGE_CROP_MAP_KEY, {}),
  history: safeReadJson<ExifFieldHistory>(STORAGE_HISTORY_KEY, {
    cameraMakes: [],
    cameraModels: [],
    lensModels: [],
  }),
  customFilmStocks: safeReadJson<CustomFilmStock[]>(STORAGE_CUSTOM_FILMS_KEY, []),
  recentFilmStocks: safeReadJson<string[]>(STORAGE_RECENT_FILMS_KEY, []),
})

function pushHistoryItem(list: string[], value: string | null | undefined) {
  const v = (value ?? '').trim()
  if (!v) return
  const existingIdx = list.findIndex(item => item.toLowerCase() === v.toLowerCase())
  if (existingIdx >= 0) {
    list.splice(existingIdx, 1)
  }
  list.unshift(v)
  if (list.length > MAX_HISTORY_ITEMS) {
    list.length = MAX_HISTORY_ITEMS
  }
}

export function useGearStore() {
  function addPreset(preset: Omit<GearPreset, 'id'>): GearPreset {
    const item: GearPreset = {
      ...preset,
      id: `gear-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    }
    state.presets.unshift(item)
    safeWriteJson(STORAGE_PRESETS_KEY, state.presets)
    recordHistory({
      cameraMake: item.cameraMake,
      cameraModel: item.cameraModel,
      lensModel: item.lensModel,
    })
    return item
  }

  function removePreset(id: string) {
    const idx = state.presets.findIndex(p => p.id === id)
    if (idx < 0) return
    state.presets.splice(idx, 1)
    safeWriteJson(STORAGE_PRESETS_KEY, state.presets)
  }

  function setCameraCropMapping(cameraKey: string, mapping: CameraCropMapping) {
    if (!cameraKey || !Number.isFinite(mapping.cropFactor) || mapping.cropFactor <= 0) return
    state.cameraCropMap[cameraKey] = mapping
    safeWriteJson(STORAGE_CROP_MAP_KEY, state.cameraCropMap)
  }

  function removeCameraCropMapping(cameraKey: string) {
    if (!(cameraKey in state.cameraCropMap)) return
    delete state.cameraCropMap[cameraKey]
    safeWriteJson(STORAGE_CROP_MAP_KEY, state.cameraCropMap)
  }

  function recordHistory(patch: {
    cameraMake?: string | null
    cameraModel?: string | null
    lensModel?: string | null
    filmStock?: string | null
  }) {
    pushHistoryItem(state.history.cameraMakes, patch.cameraMake)
    pushHistoryItem(state.history.cameraModels, patch.cameraModel)
    pushHistoryItem(state.history.lensModels, patch.lensModel)
    safeWriteJson(STORAGE_HISTORY_KEY, state.history)

    if (patch.filmStock?.trim()) {
      recordRecentFilmStock(patch.filmStock)
    }
  }

  function recordRecentFilmStock(name: string) {
    const trimmed = name.trim()
    if (!trimmed) return
    const idx = state.recentFilmStocks.findIndex(v => v.toLowerCase() === trimmed.toLowerCase())
    if (idx >= 0) state.recentFilmStocks.splice(idx, 1)
    state.recentFilmStocks.unshift(trimmed)
    if (state.recentFilmStocks.length > MAX_RECENT_FILMS) {
      state.recentFilmStocks.length = MAX_RECENT_FILMS
    }
    safeWriteJson(STORAGE_RECENT_FILMS_KEY, state.recentFilmStocks)
  }

  function addCustomFilmStock(input: { name: string; iso: number; process: FilmProcess }): CustomFilmStock {
    const trimmed = input.name.trim()
    const existing = state.customFilmStocks.find(
      item => item.name.toLowerCase() === trimmed.toLowerCase(),
    )
    if (existing) {
      existing.iso = input.iso
      existing.process = input.process
      safeWriteJson(STORAGE_CUSTOM_FILMS_KEY, state.customFilmStocks)
      recordRecentFilmStock(existing.name)
      return existing
    }
    const created: CustomFilmStock = {
      id: `film-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      name: trimmed,
      iso: input.iso,
      process: input.process,
    }
    state.customFilmStocks.unshift(created)
    safeWriteJson(STORAGE_CUSTOM_FILMS_KEY, state.customFilmStocks)
    recordRecentFilmStock(created.name)
    return created
  }

  function removeCustomFilmStock(id: string) {
    const idx = state.customFilmStocks.findIndex(item => item.id === id)
    if (idx < 0) return
    state.customFilmStocks.splice(idx, 1)
    safeWriteJson(STORAGE_CUSTOM_FILMS_KEY, state.customFilmStocks)
  }

  function customFilmStockEntries(): FilmStockEntry[] {
    return state.customFilmStocks.map(item => ({
      name: item.name,
      brand: '自定义',
      iso: item.iso,
      process: item.process,
      aliases: ['自定义', 'custom'],
      isCustom: true,
      customId: item.id,
    }))
  }

  return {
    state,
    addPreset,
    removePreset,
    setCameraCropMapping,
    removeCameraCropMapping,
    recordHistory,
    recordRecentFilmStock,
    addCustomFilmStock,
    removeCustomFilmStock,
    customFilmStockEntries,
  }
}
