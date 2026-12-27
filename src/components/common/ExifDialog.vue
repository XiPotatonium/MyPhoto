<script setup lang="ts">
import { computed, onBeforeUnmount, reactive, ref, watch } from 'vue'
import { openUrl } from '@tauri-apps/plugin-opener'
import {
  AlertTriangle,
  Aperture,
  Bookmark,
  Calendar,
  Camera,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  Compass,
  ExternalLink,
  FileEdit,
  Film,
  Focus,
  Frame,
  Gauge,
  Loader2,
  Navigation,
  Plus,
  Ruler,
  Search,
  Sparkles,
  X,
} from 'lucide-vue-next'
import type { ExifWriteRequest } from '../../types/exif'
import type { ImageGroup } from '../../types/image'
import { useGearStore, type GearPreset } from '../../stores/gearStore'
import {
  DEFAULT_QUICK_FILM_NAMES,
  FILM_PROCESS_LABELS,
  type FilmFilterTab,
  type FilmProcess,
  type FilmStockEntry,
  findFilmStockByName,
  searchFilmStocks,
} from '../../utils/filmStocks'
import {
  SENSOR_FORMAT_PRESETS,
  type SensorFormatPreset,
  detectAspectRatioGuidance,
  findFilmFormatPreset,
  formatCameraDisplayName,
  matchBuiltInCropFactor,
  normalizeCameraKey,
} from '../../utils/focalLength'
import {
  addSecondsToDateTime,
  formatDisplayDateTime,
  formatExifDateTime,
  isValidFlexibleDateTime,
  parseFlexibleDateTime,
} from '../../utils/dateTime'
import DateTimePicker from './DateTimePicker.vue'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../ui/dialog'
import { Input } from '../ui/input'
import { Button } from '../ui/button'
import { Field, FieldError, FieldLabel } from '../ui/field'

const props = withDefaults(defineProps<{
  visible: boolean
  selectedImages?: ImageGroup[]
}>(), {
  selectedImages: () => [],
})

export interface ExifDialogSubmitOptions {
  datetimeStepSeconds?: number
}

const emit = defineEmits<{
  confirm: [fields: ExifWriteRequest, options?: ExifDialogSubmitOptions]
  cancel: []
}>()

const gearStore = useGearStore()

const loading = ref(false)
const submitAttempted = ref(false)
const submitNotice = ref('')

// 画幅与等效焦距换算状态：
// - selectedCropFactor：当前激活的画幅系数（用于物理焦距 ↔ 35mm 等效焦距实时计算）
// - batchCropFactor：多选照片物理焦距不一致时，按各图物理焦距 × 系数批量计算写入
const selectedCropFactor = ref<number | null>(null)
const batchCropFactor = ref<number | null>(null)
const showOtherFormats = ref(false)

// 多选批量写拍摄时间：按顺序逐张递增（防整卷胶片所有照片挤在同一秒导致按时间排序乱序）
const datetimeIncrementEnabled = ref(false)
const datetimeIncrementSeconds = ref(60)

const DATETIME_STEP_OPTIONS = [
  { seconds: 60, label: '+1 分钟' },
  { seconds: 10, label: '+10 秒' },
  { seconds: 1, label: '+1 秒' },
] as const

// 器材预设保存行状态
const savingPreset = ref(false)
const presetNameInput = ref('')

// 胶卷搜索下拉状态
const filmDropdownOpen = ref(false)
const filmFilterTab = ref<FilmFilterTab>('all')
const filmHighlightIdx = ref(0)
const newFilmProcess = ref<FilmProcess>('C-41')
const filmComboRef = ref<HTMLElement | null>(null)

const FORMATS_135 = SENSOR_FORMAT_PRESETS.filter(p => p.category === '135')
const FORMATS_120 = SENSOR_FORMAT_PRESETS.filter(p => p.category === '120')
const FORMATS_OTHER = SENSOR_FORMAT_PRESETS.filter(p => p.category === 'other')

const FILM_FILTER_TABS: ReadonlyArray<{ id: FilmFilterTab; label: string }> = [
  { id: 'all', label: '全部' },
  { id: 'C-41', label: '彩负' },
  { id: 'B&W', label: '黑白' },
  { id: 'E-6', label: '反转' },
  { id: 'ECN-2', label: '电影' },
  { id: 'custom', label: '自定义' },
]

type FieldKey =
  | 'datetime'
  | 'cameraMake'
  | 'cameraModel'
  | 'lensModel'
  | 'filmStock'
  | 'filmFormat'
  | 'focalLength'
  | 'focalLength35mm'
  | 'shutterSpeed'
  | 'aperture'
  | 'iso'
  | 'latitude'
  | 'longitude'

const ALL_KEYS: FieldKey[] = [
  'datetime',
  'cameraMake',
  'cameraModel',
  'lensModel',
  'filmStock',
  'filmFormat',
  'focalLength',
  'focalLength35mm',
  'shutterSpeed',
  'aperture',
  'iso',
  'latitude',
  'longitude',
]

function emptyForm(): Record<FieldKey, string> {
  return {
    datetime: '',
    cameraMake: '',
    cameraModel: '',
    lensModel: '',
    filmStock: '',
    filmFormat: '',
    focalLength: '',
    focalLength35mm: '',
    shutterSpeed: '',
    aperture: '',
    iso: '',
    latitude: '',
    longitude: '',
  }
}

const form = reactive<Record<FieldKey, string>>(emptyForm())
const initial = reactive<Record<FieldKey, string>>(emptyForm())
const mixed = reactive<Record<FieldKey, boolean>>({
  datetime: false,
  cameraMake: false,
  cameraModel: false,
  lensModel: false,
  filmStock: false,
  filmFormat: false,
  focalLength: false,
  focalLength35mm: false,
  shutterSpeed: false,
  aperture: false,
  iso: false,
  latitude: false,
  longitude: false,
})
const touched = reactive<Record<FieldKey, boolean>>({
  datetime: false,
  cameraMake: false,
  cameraModel: false,
  lensModel: false,
  filmStock: false,
  filmFormat: false,
  focalLength: false,
  focalLength35mm: false,
  shutterSpeed: false,
  aperture: false,
  iso: false,
  latitude: false,
  longitude: false,
})

function extractRawField(img: ImageGroup, key: FieldKey): string {
  const e = img.exifInfo
  if (!e) return ''
  switch (key) {
    case 'datetime': {
      if (!e.datetime) return ''
      const parsed = parseFlexibleDateTime(e.datetime)
      return parsed ? formatDisplayDateTime(parsed) : e.datetime
    }
    case 'cameraMake': return e.cameraMake ?? ''
    case 'cameraModel': return e.cameraModel ?? ''
    case 'lensModel': return e.lensModel ?? ''
    case 'filmStock': return e.filmStock ?? ''
    case 'filmFormat': {
      const matched = findFilmFormatPreset(e.filmFormat)
      return matched ? matched.code : (e.filmFormat ?? '')
    }
    case 'focalLength': return e.focalLength != null ? String(e.focalLength) : ''
    case 'focalLength35mm': return e.focalLength35mm != null ? String(e.focalLength35mm) : ''
    case 'shutterSpeed': return e.shutterSpeed ?? ''
    case 'aperture': return e.aperture != null ? String(e.aperture) : ''
    case 'iso': return e.iso != null ? String(e.iso) : ''
    case 'latitude': return e.gpsLatitude != null ? String(Number(e.gpsLatitude.toFixed(6))) : ''
    case 'longitude': return e.gpsLongitude != null ? String(Number(e.gpsLongitude.toFixed(6))) : ''
  }
}

function hydrateFromSelection() {
  submitAttempted.value = false
  submitNotice.value = ''
  selectedCropFactor.value = null
  batchCropFactor.value = null
  datetimeIncrementEnabled.value = false
  datetimeIncrementSeconds.value = 60
  savingPreset.value = false
  presetNameInput.value = ''
  filmDropdownOpen.value = false
  filmFilterTab.value = 'all'
  filmHighlightIdx.value = 0

  const imgs = props.selectedImages
  for (const key of ALL_KEYS) {
    touched[key] = false
    if (imgs.length === 0) {
      form[key] = ''
      initial[key] = ''
      mixed[key] = false
      continue
    }
    const values = imgs.map(img => extractRawField(img, key))
    const first = values[0]
    const allSame = values.every(v => v === first)
    if (allSame) {
      form[key] = first
      initial[key] = first
      mixed[key] = false
    } else {
      form[key] = ''
      initial[key] = ''
      mixed[key] = true
    }
  }

  // 若选中照片已记录画幅，激活对应画幅系数（若属于“其他”分类则自动展开）
  const existingFormat = findFilmFormatPreset(form.filmFormat)
  if (existingFormat) {
    selectedCropFactor.value = existingFormat.cropFactor
    showOtherFormats.value = existingFormat.category === 'other'
  } else {
    showOtherFormats.value = false
    const camKey = normalizeCameraKey(form.cameraMake, form.cameraModel)
    const inferred =
      (camKey ? gearStore.state.cameraCropMap[camKey]?.cropFactor : null) ??
      matchBuiltInCropFactor(form.cameraMake, form.cameraModel)
    if (inferred != null) {
      selectedCropFactor.value = inferred
    }
  }
}

watch(
  () => props.visible,
  (isOpen) => {
    if (isOpen) hydrateFromSelection()
    else filmDropdownOpen.value = false
  },
  { immediate: true },
)

// ── 胶卷搜索 Combobox 与常用胶卷 ──────────────────────────────────────────────

const customFilmEntries = computed(() => gearStore.customFilmStockEntries())

const filteredFilmStocks = computed<FilmStockEntry[]>(() =>
  searchFilmStocks(form.filmStock, filmFilterTab.value, customFilmEntries.value),
)

watch([() => form.filmStock, filmFilterTab], () => {
  filmHighlightIdx.value = 0
})

const quickFilmChips = computed<FilmStockEntry[]>(() => {
  const custom = customFilmEntries.value
  const names =
    gearStore.state.recentFilmStocks.length > 0
      ? gearStore.state.recentFilmStocks
      : [...DEFAULT_QUICK_FILM_NAMES]

  const result: FilmStockEntry[] = []
  const seen = new Set<string>()
  for (const name of names) {
    const key = name.toLowerCase()
    if (seen.has(key)) continue
    seen.add(key)
    const found = findFilmStockByName(name, custom)
    if (found) {
      result.push(found)
    } else {
      result.push({ name, brand: '历史', iso: 400, process: 'C-41' })
    }
    if (result.length >= 5) break
  }
  return result
})

const canQuickSaveCustomFilm = computed(() => {
  const query = form.filmStock.trim()
  if (!query) return false
  return !findFilmStockByName(query, customFilmEntries.value)
})

const quickSaveFilmIso = computed(() => {
  const parsed = parseInt(form.iso.trim(), 10)
  if (!Number.isNaN(parsed) && parsed > 0 && parsed <= 65535) return parsed
  // 尝试从胶卷名字中的常见数字推测标称 ISO（如 "800T" / "400" / "100"）
  const match = form.filmStock.match(/\b(20|25|50|64|80|100|125|160|200|250|320|400|500|800|1600|3200)\b/)
  return match ? parseInt(match[1], 10) : 400
})

function selectFilmStock(item: FilmStockEntry) {
  form.filmStock = item.name
  form.iso = String(item.iso)
  filmDropdownOpen.value = false
  gearStore.recordRecentFilmStock(item.name)
}

function saveTypedFilmAsCustom() {
  const name = form.filmStock.trim()
  if (!name) return
  const iso = quickSaveFilmIso.value
  gearStore.addCustomFilmStock({
    name,
    iso,
    process: newFilmProcess.value,
  })
  form.iso = String(iso)
  filmDropdownOpen.value = false
}

function clearFilmStockInput() {
  form.filmStock = ''
  filmDropdownOpen.value = true
}

function onFilmInputKeydown(e: KeyboardEvent) {
  if (!filmDropdownOpen.value) {
    if (e.key === 'ArrowDown') {
      filmDropdownOpen.value = true
      e.preventDefault()
    }
    return
  }

  const list = filteredFilmStocks.value
  if (e.key === 'ArrowDown') {
    e.preventDefault()
    if (list.length > 0) {
      filmHighlightIdx.value = (filmHighlightIdx.value + 1) % list.length
    }
  } else if (e.key === 'ArrowUp') {
    e.preventDefault()
    if (list.length > 0) {
      filmHighlightIdx.value = (filmHighlightIdx.value - 1 + list.length) % list.length
    }
  } else if (e.key === 'Enter') {
    if (list.length > 0 && filmHighlightIdx.value >= 0 && filmHighlightIdx.value < list.length) {
      e.preventDefault()
      selectFilmStock(list[filmHighlightIdx.value])
    } else if (canQuickSaveCustomFilm.value) {
      e.preventDefault()
      saveTypedFilmAsCustom()
    }
  } else if (e.key === 'Escape') {
    e.preventDefault()
    e.stopPropagation()
    filmDropdownOpen.value = false
  }
}

function onDocMouseDown(e: MouseEvent) {
  if (!filmDropdownOpen.value) return
  const target = e.target as Node
  if (filmComboRef.value?.contains(target)) return
  filmDropdownOpen.value = false
}

watch(filmDropdownOpen, open => {
  if (open) document.addEventListener('mousedown', onDocMouseDown)
  else document.removeEventListener('mousedown', onDocMouseDown)
})

onBeforeUnmount(() => {
  document.removeEventListener('mousedown', onDocMouseDown)
})

// ── 画幅选择与长宽比防呆提示 ──────────────────────────────────────────────────

const activeFormatPreset = computed<SensorFormatPreset | null>(() =>
  findFilmFormatPreset(form.filmFormat),
)

const aspectGuidance = computed(() =>
  detectAspectRatioGuidance(
    props.selectedImages.map(img => ({
      width: img.exifInfo?.imageWidth ?? null,
      height: img.exifInfo?.imageHeight ?? null,
    })),
  ),
)

/// 当所选画幅的预期长宽比与当前照片实际比例差异较大时，给出温和提醒（绝不阻断保存）
const formatMismatchWarning = computed<string | null>(() => {
  const fmt = activeFormatPreset.value
  const guide = aspectGuidance.value
  if (!fmt || !guide || !fmt.expectedAspect) return null
  if (guide.recommendedIds.includes(fmt.id)) return null
  const diff = Math.abs(guide.avgRatio - fmt.expectedAspect)
  if (diff < 0.28) return null
  return `所选照片比例约 ${guide.ratioLabel}，确认画幅为 ${fmt.code} 吗？`
})

const canUseBatchCrop = computed(
  () => props.selectedImages.length > 1 && mixed.focalLength && form.focalLength.trim() === '',
)

function selectFormatPreset(preset: SensorFormatPreset) {
  // 再次点击已选画幅可取消选择
  if (activeFormatPreset.value?.id === preset.id) {
    form.filmFormat = ''
    selectedCropFactor.value = null
    batchCropFactor.value = null
    return
  }

  form.filmFormat = preset.code
  selectedCropFactor.value = preset.cropFactor

  if (canUseBatchCrop.value) {
    batchCropFactor.value = preset.cropFactor
    form.focalLength35mm = ''
    return
  }

  batchCropFactor.value = null
  const fl = parseFloat(form.focalLength.trim())
  if (!Number.isNaN(fl) && fl > 0) {
    form.focalLength35mm = String(Math.max(1, Math.round(fl * preset.cropFactor)))
  }
}

function onPhysicalFocalInput() {
  if (form.focalLength.trim() !== '') {
    batchCropFactor.value = null
  }
  const fl = parseFloat(form.focalLength.trim())
  if (selectedCropFactor.value != null && !Number.isNaN(fl) && fl > 0) {
    form.focalLength35mm = String(Math.max(1, Math.round(fl * selectedCropFactor.value)))
  }
}

function onEquivFocalInput() {
  if (form.focalLength35mm.trim() !== '') {
    batchCropFactor.value = null
  }
}

// ── 器材预设与历史补全 ────────────────────────────────────────────────────────

function dedupeSuggestions(primary: string[], secondary: string[]): string[] {
  const seen = new Set<string>()
  const result: string[] = []
  for (const raw of [...primary, ...secondary]) {
    const v = raw.trim()
    if (!v) continue
    const k = v.toLowerCase()
    if (seen.has(k)) continue
    seen.add(k)
    result.push(v)
  }
  return result
}

const makeSuggestions = computed(() =>
  dedupeSuggestions(
    gearStore.state.presets.map(p => p.cameraMake),
    gearStore.state.history.cameraMakes,
  ),
)

const modelSuggestions = computed(() =>
  dedupeSuggestions(
    gearStore.state.presets.map(p => p.cameraModel),
    gearStore.state.history.cameraModels,
  ),
)

const lensSuggestions = computed(() =>
  dedupeSuggestions(
    gearStore.state.presets.map(p => p.lensModel),
    gearStore.state.history.lensModels,
  ),
)

function applyGearPreset(preset: GearPreset) {
  if (preset.cameraMake) form.cameraMake = preset.cameraMake
  if (preset.cameraModel) form.cameraModel = preset.cameraModel
  if (preset.lensModel) form.lensModel = preset.lensModel

  // 若预设保存了默认画幅（且当前未手动选其他画幅），同步应用；后续仍可自由点击切换后背画幅
  const presetFmt = findFilmFormatPreset(preset.filmFormat)
  if (presetFmt && !form.filmFormat.trim()) {
    form.filmFormat = presetFmt.code
    selectedCropFactor.value = presetFmt.cropFactor
    if (presetFmt.category === 'other') showOtherFormats.value = true
  } else if (preset.cropFactor != null && selectedCropFactor.value == null) {
    selectedCropFactor.value = preset.cropFactor
  }

  const activeFactor = activeFormatPreset.value?.cropFactor ?? selectedCropFactor.value ?? preset.cropFactor

  if (preset.focalLength != null) {
    batchCropFactor.value = null
    form.focalLength = String(preset.focalLength)
    if (activeFactor != null) {
      form.focalLength35mm = String(Math.max(1, Math.round(preset.focalLength * activeFactor)))
    } else if (preset.focalLength35mm != null) {
      form.focalLength35mm = String(preset.focalLength35mm)
    }
  } else if (preset.focalLength35mm != null) {
    batchCropFactor.value = null
    form.focalLength35mm = String(preset.focalLength35mm)
  } else if (activeFactor != null) {
    if (canUseBatchCrop.value) {
      batchCropFactor.value = activeFactor
      form.focalLength35mm = ''
    } else {
      const fl = parseFloat(form.focalLength.trim())
      if (!Number.isNaN(fl) && fl > 0) {
        form.focalLength35mm = String(Math.max(1, Math.round(fl * activeFactor)))
      }
    }
  }
}

const canSaveAsPreset = computed(() => {
  return (
    form.cameraMake.trim() !== '' ||
    form.cameraModel.trim() !== '' ||
    form.lensModel.trim() !== '' ||
    form.focalLength.trim() !== ''
  )
})

function openSavePreset() {
  const cam = formatCameraDisplayName(form.cameraMake, form.cameraModel)
  const fl = form.focalLength.trim()
  const parts: string[] = []
  if (cam) parts.push(cam)
  if (fl) parts.push(`${fl}mm`)
  else if (form.lensModel.trim()) parts.push(form.lensModel.trim())
  if (activeFormatPreset.value) {
    parts.push(activeFormatPreset.value.code)
  }
  presetNameInput.value = parts.join(' · ') || '自定义器材'
  savingPreset.value = true
}

function confirmSavePreset() {
  const name = presetNameInput.value.trim()
  if (!name) return
  const flNum = parseFloat(form.focalLength.trim())
  const fl35Num = parseInt(form.focalLength35mm.trim(), 10)
  gearStore.addPreset({
    name,
    cameraMake: form.cameraMake.trim(),
    cameraModel: form.cameraModel.trim(),
    lensModel: form.lensModel.trim(),
    filmFormat: activeFormatPreset.value?.code ?? null,
    cropFactor: selectedCropFactor.value,
    focalLength: !Number.isNaN(flNum) && flNum > 0 ? flNum : null,
    focalLength35mm: !Number.isNaN(fl35Num) && fl35Num > 0 ? fl35Num : null,
  })
  savingPreset.value = false
  presetNameInput.value = ''
}

// ── 弹窗副标题与表单校验 ──────────────────────────────────────────────────────

const totalFileCount = computed(() =>
  props.selectedImages.reduce((sum, img) => {
    const count = img.allPaths?.length || ([img.jpgPath, img.rawPath].filter(Boolean).length)
    return sum + count
  }, 0),
)

const dialogSubtitle = computed(() => {
  const n = props.selectedImages.length
  if (n <= 1) return '修改选中照片的 EXIF 元数据；未改动的字段将保持原值不变'
  return `将批量写入选中的 ${n} 张照片（共 ${totalFileCount.value} 个文件）；留空或未改动的字段保持原值`
})

const isValidLatitude = computed(() => {
  const s = form.latitude.trim()
  if (s === '') return true
  const v = Number(s)
  return !Number.isNaN(v) && v >= -90 && v <= 90
})

const isValidLongitude = computed(() => {
  const s = form.longitude.trim()
  if (s === '') return true
  const v = Number(s)
  return !Number.isNaN(v) && v >= -180 && v <= 180
})

const isValidShutterSpeed = computed(() => {
  const s = form.shutterSpeed.trim()
  if (s === '') return true
  if (s.includes('/')) {
    const parts = s.split('/')
    if (parts.length !== 2) return false
    const num = Number(parts[0].trim())
    const denom = Number(parts[1].trim())
    return Number.isInteger(num) && Number.isInteger(denom) && num > 0 && denom > 0
  }
  const v = Number(s)
  return !Number.isNaN(v) && v > 0
})

const isValidFocalLength = computed(() => {
  const s = form.focalLength.trim()
  if (s === '') return true
  const v = Number(s)
  return !Number.isNaN(v) && v > 0
})

const isValidFocalLength35mm = computed(() => {
  const s = form.focalLength35mm.trim()
  if (s === '') return true
  const v = Number(s)
  return Number.isInteger(v) && v > 0 && v <= 65535
})

const isValidAperture = computed(() => {
  const s = form.aperture.trim()
  if (s === '') return true
  const v = Number(s)
  return !Number.isNaN(v) && v > 0
})

const isValidIso = computed(() => {
  const s = form.iso.trim()
  if (s === '') return true
  const v = Number(s)
  return Number.isInteger(v) && v > 0 && v <= 65535
})

const isValidDatetime = computed(() => isValidFlexibleDateTime(form.datetime))

const showDatetimeIncrementOption = computed(
  () => props.selectedImages.length > 1 && isChanged('datetime') && isValidDatetime.value,
)

const datetimeIncrementEndPreview = computed<string | null>(() => {
  if (!showDatetimeIncrementOption.value || !datetimeIncrementEnabled.value) return null
  const count = props.selectedImages.length
  const endDt = addSecondsToDateTime(form.datetime, (count - 1) * datetimeIncrementSeconds.value)
  if (!endDt) return null
  return formatDisplayDateTime(endDt).slice(11)
})

function isChanged(key: FieldKey): boolean {
  const cur = form[key].trim()
  if (cur === '') return false
  return mixed[key] || cur !== initial[key].trim()
}

const changedCount = computed(() => {
  const direct = ALL_KEYS.filter(isChanged).length
  return direct + (batchCropFactor.value != null && !isChanged('focalLength35mm') ? 1 : 0)
})

const allValid = computed(() => (
  isValidLatitude.value &&
  isValidLongitude.value &&
  isValidShutterSpeed.value &&
  isValidFocalLength.value &&
  isValidFocalLength35mm.value &&
  isValidAperture.value &&
  isValidIso.value &&
  isValidDatetime.value
))

function showError(key: FieldKey, valid: boolean): boolean {
  return !valid && (touched[key] || submitAttempted.value)
}

function placeholderFor(key: FieldKey, fallback: string): string {
  if (key === 'focalLength35mm' && batchCropFactor.value != null) {
    return `按各图物理焦距 × ${batchCropFactor.value} 自动计算`
  }
  return mixed[key] ? '〈多个不同值，留空保持原值〉' : fallback
}

const latSuffix = computed(() => {
  const v = Number(form.latitude.trim())
  if (form.latitude.trim() !== '' && !Number.isNaN(v) && v < 0) return '°S'
  return '°N'
})

const lngSuffix = computed(() => {
  const v = Number(form.longitude.trim())
  if (form.longitude.trim() !== '' && !Number.isNaN(v) && v < 0) return '°W'
  return '°E'
})

watch(changedCount, (count) => {
  if (count > 0 && submitNotice.value) submitNotice.value = ''
})

// ── Actions ──────────────────────────────────────────────────────────────────

function handleConfirm() {
  if (loading.value) return
  submitAttempted.value = true

  if (!allValid.value) {
    submitNotice.value = '请先修正标红字段的格式后再保存'
    return
  }

  if (changedCount.value === 0) {
    submitNotice.value = '尚未修改任何字段'
    return
  }

  submitNotice.value = ''

  let dt: string | null = null
  if (isChanged('datetime')) {
    const parsed = parseFlexibleDateTime(form.datetime)
    dt = parsed
      ? formatExifDateTime(parsed)
      : form.datetime.trim().replace(/^(\d{4})-(\d{2})-(\d{2})/, '$1:$2:$3')
  }

  const fields: ExifWriteRequest = {
    datetime: dt,
    cameraMake: isChanged('cameraMake') ? form.cameraMake.trim() : null,
    cameraModel: isChanged('cameraModel') ? form.cameraModel.trim() : null,
    lensModel: isChanged('lensModel') ? form.lensModel.trim() : null,
    filmStock: isChanged('filmStock') ? form.filmStock.trim() : null,
    filmFormat: isChanged('filmFormat') ? form.filmFormat.trim() : null,
    focalLength: isChanged('focalLength') ? parseFloat(form.focalLength.trim()) : null,
    focalLength35mm: isChanged('focalLength35mm') ? parseInt(form.focalLength35mm.trim(), 10) : null,
    focalLengthCropFactor:
      !isChanged('focalLength35mm') && batchCropFactor.value != null ? batchCropFactor.value : null,
    shutterSpeed: isChanged('shutterSpeed') ? form.shutterSpeed.trim() : null,
    aperture: isChanged('aperture') ? parseFloat(form.aperture.trim()) : null,
    iso: isChanged('iso') ? parseInt(form.iso.trim(), 10) : null,
    gpsLatitude: isChanged('latitude') ? parseFloat(form.latitude.trim()) : null,
    gpsLongitude: isChanged('longitude') ? parseFloat(form.longitude.trim()) : null,
  }

  const stepSeconds =
    dt && datetimeIncrementEnabled.value && props.selectedImages.length > 1
      ? datetimeIncrementSeconds.value
      : 0

  emit('confirm', fields, stepSeconds > 0 ? { datetimeStepSeconds: stepSeconds } : undefined)
}

function handleCancel() {
  if (loading.value) return
  emit('cancel')
}

async function openGpsLookup() {
  try {
    await openUrl('https://www.bchrt.com/tools/latitude-longitude-query/')
  } catch (e) {
    console.error('Failed to open GPS lookup URL:', e)
  }
}

function reset() {
  Object.assign(form, emptyForm())
  Object.assign(initial, emptyForm())
  for (const key of ALL_KEYS) {
    mixed[key] = false
    touched[key] = false
  }
  selectedCropFactor.value = null
  batchCropFactor.value = null
  datetimeIncrementEnabled.value = false
  datetimeIncrementSeconds.value = 60
  showOtherFormats.value = false
  savingPreset.value = false
  presetNameInput.value = ''
  filmDropdownOpen.value = false
  submitAttempted.value = false
  submitNotice.value = ''
  loading.value = false
}

defineExpose({ loading, reset })
</script>

<template>
  <Dialog :open="visible" @update:open="(open) => !open && handleCancel()">
    <DialogContent
      :show-close-button="false"
      class="sm:max-w-[700px] p-0 gap-0 overflow-hidden exif-dialog"
    >
      <!-- Header -->
      <DialogHeader class="px-5 pt-4 pb-3.5 border-b border-border">
        <div class="flex items-center gap-2.5">
          <div class="flex items-center justify-center w-7 h-7 rounded-md bg-[var(--selection-soft)] text-[var(--selection-accent)] shrink-0">
            <FileEdit class="h-4 w-4" aria-hidden="true" />
          </div>
          <div class="flex flex-col gap-0.5 min-w-0">
            <DialogTitle class="text-[15px] font-semibold tracking-tight">修改 EXIF 信息</DialogTitle>
            <DialogDescription class="text-[13px] text-muted-foreground">{{ dialogSubtitle }}</DialogDescription>
          </div>
        </div>
      </DialogHeader>

      <!-- 我的器材预设栏：一键套用标准化相机/镜头/物理焦距 -->
      <div class="preset-bar">
        <div class="preset-bar-row">
          <span class="preset-bar-label">
            <Bookmark class="h-3 w-3 text-[var(--selection-accent)]" aria-hidden="true" />
            器材预设
          </span>

          <div class="preset-chips">
            <div
              v-for="preset in gearStore.state.presets"
              :key="preset.id"
              class="preset-chip"
            >
              <button
                type="button"
                class="preset-chip-main"
                :title="`套用：${[preset.cameraMake, preset.cameraModel, preset.lensModel].filter(Boolean).join(' · ')}`"
                @click="applyGearPreset(preset)"
              >
                {{ preset.name }}
              </button>
              <button
                type="button"
                class="preset-chip-del"
                title="删除预设"
                aria-label="删除预设"
                @click.stop="gearStore.removePreset(preset.id)"
              >
                <X class="h-2.5 w-2.5" aria-hidden="true" />
              </button>
            </div>

            <button
              v-if="!savingPreset"
              type="button"
              class="preset-add-btn"
              :disabled="!canSaveAsPreset"
              :title="canSaveAsPreset ? '将当前填写的相机/镜头/焦距存为预设' : '请先填写相机、镜头或焦距'"
              @click="openSavePreset"
            >
              <Plus class="h-3 w-3" aria-hidden="true" />
              <span>存为预设</span>
            </button>
          </div>
        </div>

        <div v-if="savingPreset" class="preset-save-inline">
          <Input
            v-model="presetNameInput"
            type="text"
            placeholder="输入预设名称，例如：哈苏 500C/M · 80mm"
            class="h-7 text-xs flex-1"
            @keydown.enter.prevent="confirmSavePreset"
            @keydown.esc.stop.prevent="savingPreset = false"
          />
          <button type="button" class="preset-inline-confirm" @click="confirmSavePreset">
            <Check class="h-3 w-3" aria-hidden="true" />
            保存
          </button>
          <button type="button" class="preset-inline-cancel" @click="savingPreset = false">
            取消
          </button>
        </div>
      </div>

      <!-- Form body -->
      <form class="contents" @submit.prevent="handleConfirm">
        <div class="px-5 py-4 grid grid-cols-2 gap-x-4 gap-y-3.5 max-h-[68vh] overflow-y-auto">
          <!-- 拍摄时间（支持日历时间选择 + 键盘宽松输入 + 多选逐张递增） -->
          <Field :data-invalid="showError('datetime', isValidDatetime) || undefined">
            <FieldLabel for="exif-datetime" class="flex items-center gap-1.5">
              <Calendar class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              拍摄时间
            </FieldLabel>
            <DateTimePicker
              id="exif-datetime"
              v-model="form.datetime"
              :placeholder="placeholderFor('datetime', '点击日历或输入，如 2026-06-01')"
              :disabled="loading"
              :aria-invalid="showError('datetime', isValidDatetime)"
              :aria-describedby="showError('datetime', isValidDatetime) ? 'exif-datetime-err' : undefined"
              @blur="touched.datetime = true"
            />
            <div v-if="showDatetimeIncrementOption" class="dt-inc-row">
              <label class="dt-inc-label">
                <input
                  v-model="datetimeIncrementEnabled"
                  type="checkbox"
                  class="dt-inc-checkbox"
                />
                <span>按顺序逐张递增</span>
              </label>
              <select
                v-if="datetimeIncrementEnabled"
                v-model.number="datetimeIncrementSeconds"
                class="dt-inc-select tabular-nums"
                aria-label="递增间隔"
              >
                <option v-for="opt in DATETIME_STEP_OPTIONS" :key="opt.seconds" :value="opt.seconds">
                  {{ opt.label }}
                </option>
              </select>
              <span v-if="datetimeIncrementEndPreview" class="dt-inc-preview tabular-nums">
                → {{ datetimeIncrementEndPreview }}
              </span>
            </div>
            <FieldError v-if="showError('datetime', isValidDatetime)" id="exif-datetime-err">
              请输入有效日期，例如 2026-06-01 或 2026-06-01 12:00:00
            </FieldError>
          </Field>

          <!-- 相机品牌 -->
          <Field>
            <FieldLabel for="exif-make" class="flex items-center gap-1.5">
              <Camera class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              相机品牌
            </FieldLabel>
            <Input
              id="exif-make"
              v-model="form.cameraMake"
              type="text"
              list="exif-make-history"
              :placeholder="placeholderFor('cameraMake', '例如: Hasselblad / Bronica')"
              :disabled="loading"
            />
          </Field>

          <!-- 相机型号 -->
          <Field>
            <FieldLabel for="exif-model" class="flex items-center gap-1.5">
              <Camera class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              相机型号
            </FieldLabel>
            <Input
              id="exif-model"
              v-model="form.cameraModel"
              type="text"
              list="exif-model-history"
              :placeholder="placeholderFor('cameraModel', '例如: 500C/M / SQ-Ai / Leica M6')"
              :disabled="loading"
            />
          </Field>

          <!-- 镜头型号 -->
          <Field>
            <FieldLabel for="exif-lens" class="flex items-center gap-1.5">
              <Ruler class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              镜头型号
            </FieldLabel>
            <Input
              id="exif-lens"
              v-model="form.lensModel"
              type="text"
              list="exif-lens-history"
              :placeholder="placeholderFor('lensModel', '例如: Carl Zeiss Planar 80mm F2.8')"
              :disabled="loading"
            />
          </Field>

          <!-- ── 胶片与画幅专属分区 ───────────────────────────────────────────── -->
          <div class="col-span-2 section-divider">
            <span class="section-divider-title">
              <Film class="h-3.5 w-3.5 text-[var(--selection-accent)]" aria-hidden="true" />
              胶片与画幅
            </span>
            <span class="section-divider-hint">选胶卷自动填 ISO · 选画幅自动算等效焦距</span>
          </div>

          <!-- 胶卷型号（支持 105+ 款内置胶卷极速搜索 + 自定义胶卷） -->
          <Field>
            <FieldLabel for="exif-film" class="flex items-center gap-1.5">
              <Film class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              胶卷型号
            </FieldLabel>
            <div ref="filmComboRef" class="film-combobox">
              <div class="relative">
                <Search class="film-search-icon h-3.5 w-3.5" aria-hidden="true" />
                <Input
                  id="exif-film"
                  v-model="form.filmStock"
                  type="text"
                  autocomplete="off"
                  :placeholder="placeholderFor('filmStock', '搜索胶卷：Portra / 金200 / HP5 / 800T…')"
                  :disabled="loading"
                  class="pl-8 pr-12"
                  @focus="filmDropdownOpen = true"
                  @input="filmDropdownOpen = true"
                  @keydown="onFilmInputKeydown"
                />
                <div class="film-input-actions">
                  <button
                    v-if="form.filmStock"
                    type="button"
                    class="film-clear-btn"
                    title="清空"
                    aria-label="清空胶卷"
                    @click="clearFilmStockInput"
                  >
                    <X class="h-3 w-3" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    class="film-toggle-btn"
                    aria-label="展开胶卷列表"
                    @click="filmDropdownOpen = !filmDropdownOpen"
                  >
                    <ChevronDown
                      class="h-3.5 w-3.5 transition-transform"
                      :class="filmDropdownOpen && 'rotate-180'"
                      aria-hidden="true"
                    />
                  </button>
                </div>
              </div>

              <!-- 胶卷检索下拉面板 -->
              <div v-if="filmDropdownOpen" class="film-dropdown" role="listbox">
                <div class="film-filter-tabs">
                  <button
                    v-for="tab in FILM_FILTER_TABS"
                    :key="tab.id"
                    type="button"
                    class="film-filter-tab"
                    :class="filmFilterTab === tab.id && 'film-filter-tab--active'"
                    @mousedown.prevent="filmFilterTab = tab.id"
                  >
                    {{ tab.label }}
                  </button>
                </div>

                <div class="film-list">
                  <div
                    v-for="(item, idx) in filteredFilmStocks"
                    :key="`${item.isCustom ? 'c-' : 'b-'}${item.name}`"
                    class="film-option"
                    :class="[
                      idx === filmHighlightIdx && 'film-option--active',
                      form.filmStock.toLowerCase() === item.name.toLowerCase() && 'film-option--selected',
                    ]"
                    role="option"
                    :aria-selected="form.filmStock.toLowerCase() === item.name.toLowerCase()"
                    @mouseenter="filmHighlightIdx = idx"
                    @mousedown.prevent="selectFilmStock(item)"
                  >
                    <span class="film-option-name">{{ item.name }}</span>
                    <div class="film-option-meta">
                      <span
                        class="film-proc-badge"
                        :class="`film-proc-badge--${item.process.replace(/[^a-z0-9]/gi, '').toLowerCase()}`"
                      >
                        {{ item.process }}
                      </span>
                      <span class="film-iso-badge tabular-nums">ISO {{ item.iso }}</span>
                      <button
                        v-if="item.isCustom && item.customId"
                        type="button"
                        class="film-custom-del"
                        title="删除自定义胶卷"
                        aria-label="删除自定义胶卷"
                        @mousedown.prevent.stop="gearStore.removeCustomFilmStock(item.customId!)"
                      >
                        <X class="h-3 w-3" aria-hidden="true" />
                      </button>
                    </div>
                  </div>

                  <div v-if="filteredFilmStocks.length === 0" class="film-empty">
                    未找到匹配的内置胶卷，可直接保存为自定义胶卷
                  </div>
                </div>

                <div v-if="canQuickSaveCustomFilm" class="film-save-custom">
                  <div class="film-save-proc-group">
                    <button
                      v-for="proc in (['C-41', 'B&W', 'E-6', 'ECN-2'] as FilmProcess[])"
                      :key="proc"
                      type="button"
                      class="film-mini-proc"
                      :class="newFilmProcess === proc && 'film-mini-proc--active'"
                      @mousedown.prevent="newFilmProcess = proc"
                    >
                      {{ FILM_PROCESS_LABELS[proc].short }}
                    </button>
                  </div>
                  <button
                    type="button"
                    class="film-save-custom-btn"
                    @mousedown.prevent="saveTypedFilmAsCustom"
                  >
                    <Plus class="h-3 w-3" aria-hidden="true" />
                    <span>保存「{{ form.filmStock.trim() }}」(ISO {{ quickSaveFilmIso }})</span>
                  </button>
                </div>
              </div>
            </div>
          </Field>

          <!-- ISO 感光度（选胶卷后自动填入标称 ISO，支持迫冲/减冲自由改写） -->
          <Field :data-invalid="showError('iso', isValidIso) || undefined">
            <FieldLabel for="exif-iso" class="flex items-center justify-between gap-1.5">
              <span class="flex items-center gap-1.5">
                <span class="text-muted-foreground font-semibold text-xs">ISO</span>
                感光度
              </span>
              <span class="text-[11px] font-normal text-muted-foreground">迫冲可直接改值</span>
            </FieldLabel>
            <Input
              id="exif-iso"
              v-model="form.iso"
              type="text"
              :placeholder="placeholderFor('iso', '选胶卷自动填入，例如: 400')"
              :disabled="loading"
              :aria-invalid="showError('iso', isValidIso)"
              :aria-describedby="showError('iso', isValidIso) ? 'exif-iso-err' : undefined"
              class="font-mono"
              @blur="touched.iso = true"
            />
            <FieldError v-if="showError('iso', isValidIso)" id="exif-iso-err">
              请输入 1–65535 之间的整数
            </FieldError>
          </Field>

          <!-- 常用胶卷快捷芯片行 -->
          <div class="col-span-2 quick-film-row">
            <span class="quick-row-label">常用胶卷：</span>
            <div class="quick-chips">
              <button
                v-for="film in quickFilmChips"
                :key="film.name"
                type="button"
                class="quick-film-chip"
                :class="form.filmStock.toLowerCase() === film.name.toLowerCase() && 'quick-film-chip--active'"
                :title="`${film.name} · ISO ${film.iso} (${film.process})`"
                @click="selectFilmStock(film)"
              >
                <span>{{ film.name }}</span>
                <span class="quick-film-iso tabular-nums">{{ film.iso }}</span>
              </button>
            </div>
          </div>

          <!-- 画幅选择器（135 + 120 含 6×6 / 6×4.5 / 135W 后背 + 其他可展开） -->
          <div class="col-span-2 format-picker-box">
            <div class="format-picker-head">
              <span class="format-picker-title">
                <Frame class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
                画幅
                <span class="format-picker-sub">
                  {{ canUseBatchCrop ? '（多选混杂焦距：选画幅将按各图物理焦距批量换算等效焦距）' : '（写入画幅并自动计算等效焦距）' }}
                </span>
              </span>
              <span v-if="aspectGuidance" class="aspect-hint-pill">
                <Sparkles class="h-3 w-3 text-[var(--selection-accent)]" aria-hidden="true" />
                检测到 {{ aspectGuidance.ratioLabel }}
              </span>
            </div>

            <div class="format-group-row">
              <span class="format-group-tag">135</span>
              <div class="format-chips">
                <button
                  v-for="preset in FORMATS_135"
                  :key="preset.id"
                  type="button"
                  class="format-chip tabular-nums"
                  :class="[
                    activeFormatPreset?.id === preset.id && 'format-chip--active',
                    aspectGuidance?.recommendedIds.includes(preset.id) && 'format-chip--suggested',
                  ]"
                  :title="`${preset.label} · ${preset.dimensionsLabel}`"
                  @click="selectFormatPreset(preset)"
                >
                  <span>{{ preset.shortLabel }}</span>
                  <span
                    v-if="aspectGuidance?.recommendedIds.includes(preset.id)"
                    class="format-suggest-dot"
                    aria-hidden="true"
                  />
                </button>
              </div>
            </div>

            <div class="format-group-row">
              <span class="format-group-tag">120</span>
              <div class="format-chips">
                <button
                  v-for="preset in FORMATS_120"
                  :key="preset.id"
                  type="button"
                  class="format-chip tabular-nums"
                  :class="[
                    activeFormatPreset?.id === preset.id && 'format-chip--active',
                    aspectGuidance?.recommendedIds.includes(preset.id) && 'format-chip--suggested',
                  ]"
                  :title="`${preset.label} · ${preset.dimensionsLabel}`"
                  @click="selectFormatPreset(preset)"
                >
                  <span>{{ preset.shortLabel }}</span>
                  <span
                    v-if="aspectGuidance?.recommendedIds.includes(preset.id)"
                    class="format-suggest-dot"
                    aria-hidden="true"
                  />
                </button>
              </div>
            </div>

            <div class="format-other-wrap">
              <button
                type="button"
                class="format-other-toggle"
                @click="showOtherFormats = !showOtherFormats"
              >
                <ChevronDown v-if="showOtherFormats" class="h-3 w-3" aria-hidden="true" />
                <ChevronRight v-else class="h-3 w-3" aria-hidden="true" />
                <span>其他画幅（大画幅 / 数码传感器）</span>
              </button>

              <div v-if="showOtherFormats" class="format-chips format-chips--other">
                <button
                  v-for="preset in FORMATS_OTHER"
                  :key="preset.id"
                  type="button"
                  class="format-chip tabular-nums"
                  :class="[
                    activeFormatPreset?.id === preset.id && 'format-chip--active',
                    aspectGuidance?.recommendedIds.includes(preset.id) && 'format-chip--suggested',
                  ]"
                  :title="`${preset.label} · ${preset.dimensionsLabel}`"
                  @click="selectFormatPreset(preset)"
                >
                  <span>{{ preset.shortLabel }}</span>
                  <span
                    v-if="aspectGuidance?.recommendedIds.includes(preset.id)"
                    class="format-suggest-dot"
                    aria-hidden="true"
                  />
                </button>
              </div>
            </div>

            <p v-if="formatMismatchWarning" class="format-mismatch-warn">
              <AlertTriangle class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>{{ formatMismatchWarning }}</span>
            </p>
          </div>

          <!-- 物理焦距 -->
          <Field :data-invalid="showError('focalLength', isValidFocalLength) || undefined">
            <FieldLabel for="exif-focal" class="flex items-center gap-1.5">
              <Gauge class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              焦距 (mm)
            </FieldLabel>
            <Input
              id="exif-focal"
              v-model="form.focalLength"
              type="text"
              :placeholder="placeholderFor('focalLength', '物理焦距，例如: 80')"
              :disabled="loading"
              :aria-invalid="showError('focalLength', isValidFocalLength)"
              :aria-describedby="showError('focalLength', isValidFocalLength) ? 'exif-focal-err' : undefined"
              class="font-mono"
              @input="onPhysicalFocalInput"
              @blur="touched.focalLength = true"
            />
            <FieldError v-if="showError('focalLength', isValidFocalLength)" id="exif-focal-err">
              请输入大于 0 的数字
            </FieldError>
          </Field>

          <!-- 35mm 等效焦距 -->
          <Field :data-invalid="showError('focalLength35mm', isValidFocalLength35mm) || undefined">
            <FieldLabel for="exif-focal35" class="flex items-center justify-between gap-1.5">
              <span class="flex items-center gap-1.5">
                <Focus class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
                等效焦距 (35mm)
              </span>
              <span v-if="batchCropFactor != null" class="crop-batch-badge tabular-nums">
                批量 ×{{ batchCropFactor }}
              </span>
            </FieldLabel>
            <Input
              id="exif-focal35"
              v-model="form.focalLength35mm"
              type="text"
              :placeholder="placeholderFor('focalLength35mm', '选画幅自动计算，例如: 44')"
              :disabled="loading"
              :aria-invalid="showError('focalLength35mm', isValidFocalLength35mm)"
              :aria-describedby="showError('focalLength35mm', isValidFocalLength35mm) ? 'exif-focal35-err' : undefined"
              class="font-mono"
              :class="batchCropFactor != null && 'border-[var(--selection-border-amber)]'"
              @input="onEquivFocalInput"
              @blur="touched.focalLength35mm = true"
            />
            <FieldError v-if="showError('focalLength35mm', isValidFocalLength35mm)" id="exif-focal35-err">
              请输入 1–65535 之间的整数
            </FieldError>
          </Field>

          <!-- 光圈值 -->
          <Field :data-invalid="showError('aperture', isValidAperture) || undefined">
            <FieldLabel for="exif-aperture" class="flex items-center gap-1.5">
              <Aperture class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              光圈 (f/)
            </FieldLabel>
            <Input
              id="exif-aperture"
              v-model="form.aperture"
              type="text"
              :placeholder="placeholderFor('aperture', '例如: 2.8')"
              :disabled="loading"
              :aria-invalid="showError('aperture', isValidAperture)"
              :aria-describedby="showError('aperture', isValidAperture) ? 'exif-aperture-err' : undefined"
              class="font-mono"
              @blur="touched.aperture = true"
            />
            <FieldError v-if="showError('aperture', isValidAperture)" id="exif-aperture-err">
              请输入大于 0 的数字
            </FieldError>
          </Field>

          <!-- 快门速度 -->
          <Field :data-invalid="showError('shutterSpeed', isValidShutterSpeed) || undefined">
            <FieldLabel for="exif-shutter" class="flex items-center gap-1.5">
              <Clock class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              快门速度
            </FieldLabel>
            <Input
              id="exif-shutter"
              v-model="form.shutterSpeed"
              type="text"
              :placeholder="placeholderFor('shutterSpeed', '例如: 1/500 或 2')"
              :disabled="loading"
              :aria-invalid="showError('shutterSpeed', isValidShutterSpeed)"
              :aria-describedby="showError('shutterSpeed', isValidShutterSpeed) ? 'exif-shutter-err' : undefined"
              class="font-mono"
              @blur="touched.shutterSpeed = true"
            />
            <FieldError v-if="showError('shutterSpeed', isValidShutterSpeed)" id="exif-shutter-err">
              格式应为正分数或正数，例如 1/500 或 2
            </FieldError>
          </Field>

          <!-- GPS 分隔线 -->
          <div class="col-span-2 border-t border-border pt-3 flex items-center justify-between">
            <p class="text-xs text-muted-foreground font-medium">GPS 坐标（负值表示南纬 / 西经）</p>
            <button
              type="button"
              class="gps-link"
              @click="openGpsLookup"
            >
              <span>查找 GPS 坐标</span>
              <ExternalLink class="h-3 w-3" aria-hidden="true" />
            </button>
          </div>

          <!-- 纬度 -->
          <Field :data-invalid="showError('latitude', isValidLatitude) || undefined">
            <FieldLabel for="exif-lat" class="flex items-center gap-1.5">
              <Compass class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              纬度 Latitude
            </FieldLabel>
            <div class="relative">
              <Input
                id="exif-lat"
                v-model="form.latitude"
                type="text"
                :placeholder="placeholderFor('latitude', '例如: 39.9042')"
                :disabled="loading"
                class="pr-9 font-mono"
                :aria-invalid="showError('latitude', isValidLatitude)"
                :aria-describedby="showError('latitude', isValidLatitude) ? 'exif-lat-err' : undefined"
                @blur="touched.latitude = true"
              />
              <span class="absolute right-3 top-1/2 -translate-y-1/2 text-xs text-muted-foreground font-medium pointer-events-none">
                {{ latSuffix }}
              </span>
            </div>
            <FieldError v-if="showError('latitude', isValidLatitude)" id="exif-lat-err">
              纬度必须在 -90 到 90 之间
            </FieldError>
          </Field>

          <!-- 经度 -->
          <Field :data-invalid="showError('longitude', isValidLongitude) || undefined">
            <FieldLabel for="exif-lng" class="flex items-center gap-1.5">
              <Navigation class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              经度 Longitude
            </FieldLabel>
            <div class="relative">
              <Input
                id="exif-lng"
                v-model="form.longitude"
                type="text"
                :placeholder="placeholderFor('longitude', '例如: 116.4074')"
                :disabled="loading"
                class="pr-9 font-mono"
                :aria-invalid="showError('longitude', isValidLongitude)"
                :aria-describedby="showError('longitude', isValidLongitude) ? 'exif-lng-err' : undefined"
                @blur="touched.longitude = true"
              />
              <span class="absolute right-3 top-1/2 -translate-y-1/2 text-xs text-muted-foreground font-medium pointer-events-none">
                {{ lngSuffix }}
              </span>
            </div>
            <FieldError v-if="showError('longitude', isValidLongitude)" id="exif-lng-err">
              经度必须在 -180 到 180 之间
            </FieldError>
          </Field>
        </div>

        <datalist id="exif-make-history">
          <option v-for="item in makeSuggestions" :key="item" :value="item" />
        </datalist>
        <datalist id="exif-model-history">
          <option v-for="item in modelSuggestions" :key="item" :value="item" />
        </datalist>
        <datalist id="exif-lens-history">
          <option v-for="item in lensSuggestions" :key="item" :value="item" />
        </datalist>

        <!-- Footer -->
        <DialogFooter class="px-5 py-3.5 border-t border-border bg-[var(--surface-subtle)] flex items-center justify-between sm:justify-between">
          <p v-if="submitNotice" role="alert" class="text-[13px] text-destructive">
            {{ submitNotice }}
          </p>
          <p v-else class="text-[12.5px] text-muted-foreground tabular-nums">
            {{ changedCount > 0 ? `已修改 ${changedCount} 项字段` : '仅写入已修改的字段' }}
          </p>
          <div class="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              :disabled="loading"
              @click="handleCancel"
            >
              取消
            </Button>
            <Button
              type="submit"
              :disabled="loading"
            >
              <Loader2 v-if="loading" class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              <FileEdit v-else class="h-3.5 w-3.5" aria-hidden="true" />
              {{ loading ? '保存中…' : '确认修改' }}
            </Button>
          </div>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>

<style scoped>
.preset-bar {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 20px;
  background: var(--surface-subtle);
  border-bottom: 1px solid var(--border);
}

.preset-bar-row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.preset-bar-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--muted-foreground);
  white-space: nowrap;
}

.preset-chips {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  flex: 1;
}

.preset-chip {
  display: inline-flex;
  align-items: center;
  border-radius: 5px;
  border: 1px solid var(--border-strong);
  background: var(--surface-panel);
  overflow: hidden;
  transition: border-color var(--transition-fast);
}

.preset-chip:hover {
  border-color: var(--selection-border-amber);
}

.preset-chip-main {
  height: 24px;
  padding: 0 8px;
  border: none;
  background: transparent;
  color: var(--foreground);
  font-size: 11.5px;
  font-weight: var(--font-weight-medium);
}

.preset-chip-main:hover {
  background: var(--surface-hover);
}

.preset-chip-del {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 24px;
  padding: 0;
  border: none;
  border-left: 1px solid var(--border);
  background: transparent;
  color: var(--muted-foreground);
}

.preset-chip-del:hover {
  background: var(--destructive-soft);
  color: var(--destructive);
}

.preset-add-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  border: 1px dashed var(--border-strong);
  border-radius: 5px;
  background: transparent;
  color: var(--muted-foreground);
  font-size: 11.5px;
  transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
}

.preset-add-btn:hover:not(:disabled) {
  background: var(--surface-hover);
  border-color: var(--selection-border-amber);
  color: var(--selection-accent);
}

.preset-add-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.preset-save-inline {
  display: flex;
  align-items: center;
  gap: 6px;
}

.preset-inline-confirm,
.preset-inline-cancel {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 28px;
  padding: 0 10px;
  border-radius: 5px;
  font-size: 12px;
  font-weight: var(--font-weight-medium);
}

.preset-inline-confirm {
  border: 1px solid var(--selection-border-amber);
  background: var(--selection-soft);
  color: var(--selection-accent);
}

.preset-inline-cancel {
  border: 1px solid var(--border);
  background: transparent;
  color: var(--muted-foreground);
}

/* Section Divider */
.section-divider {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-top: 8px;
  border-top: 1px solid var(--border);
}

.section-divider-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
}

.section-divider-hint {
  font-size: 11px;
  color: var(--fg-dim);
}

/* Searchable Film Combobox */
.film-combobox {
  position: relative;
}

.film-search-icon {
  position: absolute;
  left: 10px;
  top: 50%;
  transform: translateY(-50%);
  color: var(--muted-foreground);
  pointer-events: none;
}

.film-input-actions {
  position: absolute;
  right: 4px;
  top: 50%;
  transform: translateY(-50%);
  display: inline-flex;
  align-items: center;
  gap: 1px;
}

.film-clear-btn,
.film-toggle-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--muted-foreground);
}

.film-clear-btn:hover,
.film-toggle-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.film-dropdown {
  position: absolute;
  left: 0;
  right: 0;
  top: calc(100% + 5px);
  z-index: 40;
  display: flex;
  flex-direction: column;
  border-radius: 8px;
  border: 1px solid var(--border-strong);
  background: var(--popover);
  backdrop-filter: blur(16px);
  box-shadow: var(--shadow-dialog);
  overflow: hidden;
}

.film-filter-tabs {
  display: flex;
  align-items: center;
  gap: 3px;
  padding: 6px 6px 5px;
  border-bottom: 1px solid var(--border);
  background: var(--surface-subtle);
}

.film-filter-tab {
  height: 22px;
  padding: 0 7px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--muted-foreground);
  font-size: 11px;
  font-weight: var(--font-weight-medium);
}

.film-filter-tab:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.film-filter-tab--active {
  background: var(--selection-soft);
  color: var(--selection-accent);
  font-weight: var(--font-weight-semibold);
}

.film-list {
  max-height: 210px;
  overflow-y: auto;
  padding: 4px;
}

.film-option {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 8px;
  border-radius: 5px;
  cursor: pointer;
  transition: background-color 80ms ease;
}

.film-option--active {
  background: var(--surface-hover);
}

.film-option--selected .film-option-name {
  color: var(--selection-accent);
  font-weight: var(--font-weight-semibold);
}

.film-option-name {
  font-size: 12.5px;
  color: var(--foreground);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.film-option-meta {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex-shrink: 0;
}

.film-proc-badge {
  padding: 1px 5px;
  border-radius: 3px;
  font-family: var(--font-mono);
  font-size: 10px;
  font-weight: var(--font-weight-semibold);
  background: var(--surface-subtle);
  color: var(--muted-foreground);
}

.film-proc-badge--c41 {
  color: var(--selection-accent);
  background: var(--selection-soft);
}

.film-proc-badge--e6 {
  color: #3f8f6b;
  background: rgb(63 143 107 / 0.12);
}

.film-proc-badge--ecn2 {
  color: #4f79b8;
  background: rgb(79 121 184 / 0.13);
}

.film-iso-badge {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--fg-dim);
  min-width: 48px;
  text-align: right;
}

.film-custom-del {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--muted-foreground);
}

.film-custom-del:hover {
  background: var(--destructive-soft);
  color: var(--destructive);
}

.film-empty {
  padding: 14px 8px;
  text-align: center;
  font-size: 12px;
  color: var(--muted-foreground);
}

.film-save-custom {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 7px 8px;
  border-top: 1px solid var(--border);
  background: var(--surface-subtle);
}

.film-save-proc-group {
  display: flex;
  align-items: center;
  gap: 4px;
}

.film-mini-proc {
  height: 20px;
  padding: 0 6px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface-panel);
  color: var(--muted-foreground);
  font-family: var(--font-mono);
  font-size: 10px;
}

.film-mini-proc--active {
  border-color: var(--selection-border-amber);
  background: var(--selection-soft);
  color: var(--selection-accent);
  font-weight: var(--font-weight-semibold);
}

.film-save-custom-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  width: 100%;
  padding: 5px 8px;
  border: 1px dashed var(--selection-border-amber);
  border-radius: 5px;
  background: var(--selection-soft);
  color: var(--selection-accent);
  font-size: 11.5px;
  font-weight: var(--font-weight-medium);
  text-align: left;
}

/* Quick Film Chips Row */
.quick-film-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: -4px;
}

.quick-row-label {
  font-size: 11.5px;
  color: var(--fg-dim);
  white-space: nowrap;
}

.quick-chips {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 5px;
  flex: 1;
}

.quick-film-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 22px;
  padding: 0 7px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-size: 11px;
  transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
}

.quick-film-chip:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.quick-film-chip--active {
  background: var(--selection-soft);
  border-color: var(--selection-border-amber);
  color: var(--selection-accent);
  font-weight: var(--font-weight-semibold);
}

.quick-film-iso {
  font-family: var(--font-mono);
  font-size: 10px;
  opacity: 0.75;
}

/* Format Picker Box (135 + 120 + Collapsible Other) */
.format-picker-box {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 10px 12px;
  border-radius: 7px;
  background: var(--surface-subtle);
  border: 1px solid var(--border);
}

.format-picker-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.format-picker-title {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  font-weight: var(--font-weight-medium);
  color: var(--foreground);
}

.format-picker-sub {
  font-size: 11px;
  font-weight: var(--font-weight-normal);
  color: var(--fg-dim);
}

.aspect-hint-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--surface-panel);
  border: 1px solid var(--border);
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--muted-foreground);
}

.format-group-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.format-group-tag {
  flex: 0 0 30px;
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: var(--font-weight-semibold);
  color: var(--fg-dim);
}

.format-chips {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 5px;
  flex: 1;
}

.format-chips--other {
  margin-top: 6px;
}

.format-chip {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--surface-panel);
  color: var(--muted-foreground);
  font-family: var(--font-mono);
  font-size: 11px;
  transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
}

.format-chip:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.format-chip--suggested {
  border-color: var(--border-strong);
  color: var(--foreground);
}

.format-chip--active {
  background: var(--selection-soft);
  border-color: var(--selection-border-amber);
  color: var(--selection-accent);
  font-weight: var(--font-weight-semibold);
}

.format-suggest-dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--selection-accent);
  flex-shrink: 0;
}

.format-other-wrap {
  padding-top: 2px;
}

.format-other-toggle {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--fg-dim);
  font-size: 11px;
}

.format-other-toggle:hover {
  color: var(--foreground);
}

.format-mismatch-warn {
  display: flex;
  align-items: center;
  gap: 5px;
  margin-top: 2px;
  font-size: 11px;
  color: var(--selection-accent);
}

.crop-batch-badge {
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--selection-soft);
  color: var(--selection-accent);
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-weight: var(--font-weight-semibold);
}

.gps-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--selection-accent);
  font-size: var(--font-size-xs);
  cursor: pointer;
}

.gps-link:hover {
  text-decoration: underline;
}

.dt-inc-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 2px;
}

.dt-inc-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11.5px;
  color: var(--muted-foreground);
  cursor: pointer;
  user-select: none;
}

.dt-inc-checkbox {
  width: 13px;
  height: 13px;
  accent-color: var(--selection-accent);
  cursor: pointer;
}

.dt-inc-select {
  height: 21px;
  padding: 0 5px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--surface-panel);
  color: var(--foreground);
  font-size: 11px;
  cursor: pointer;
}

.dt-inc-preview {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--selection-accent);
}
</style>
