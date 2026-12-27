<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import {
  AlertCircle,
  BarChart3,
  Calendar,
  Camera,
  Clock,
  Film,
  Focus,
  FolderOpen,
  Frame,
  Image as ImageIcon,
  Info,
  Loader2,
  MapPin,
  RefreshCw,
  RotateCw,
  SlidersHorizontal,
  Star,
  X,
} from 'lucide-vue-next'
import type { ImageGroup } from '../../types/image'
import type { ExifInfo, FocalStatRecord } from '../../types/exif'
import { formatExtLabel, getOrderedGroupPaths } from '../../stores/appState'
import { useGearStore } from '../../stores/gearStore'
import { buildDirectSnapshot, useFolderStatsCache } from '../../stores/folderStatsCache'
import { formatDateTime, formatGps, formatShutterSpeed } from '../../utils/formatters'
import {
  SENSOR_FORMAT_PRESETS,
  type FocalBucketId,
  aggregateFocalDistribution,
  findFilmFormatPreset,
  formatFilmFormatBadge,
  formatFocalNumber,
  resolveFocalLength,
} from '../../utils/focalLength'

const props = withDefaults(defineProps<{
  image: ImageGroup | null
  activeFilePath?: string | null
  selectedFolder: string | null
  directImages?: ImageGroup[]
  folderCount?: number
  exifLoading?: boolean
}>(), {
  activeFilePath: null,
  directImages: () => [],
  folderCount: 0,
  exifLoading: false,
})

const emit = defineEmits<{
  close: []
  rate: [rating: number]
  'jump-focal': [bucketId: FocalBucketId]
}>()

const gearStore = useGearStore()
const folderStatsCache = useFolderStatsCache()

// ── 面板模式判定 ──────────────────────────────────────────────────────────────

const isFolderMode = computed(() => !props.image && !!props.selectedFolder)

const panelTitle = computed(() => (isFolderMode.value ? '文件夹信息' : '照片信息'))

const folderName = computed(() => {
  if (!props.selectedFolder) return ''
  const trimmed = props.selectedFolder.replace(/[\\/]+$/, '')
  const parts = trimmed.split(/[\\/]/)
  return parts[parts.length - 1] || trimmed
})

// ── 单张照片信息逻辑 ──────────────────────────────────────────────────────────

const exif = computed<ExifInfo | null>(() => props.image?.exifInfo ?? null)

const resolvedPhotoFocal = computed(() =>
  resolveFocalLength(exif.value, gearStore.state.cameraCropMap),
)

const photoFocalSubtext = computed<string | null>(() => {
  const e = exif.value
  const res = resolvedPhotoFocal.value
  if (!e || res.equivMm == null) return null
  const equivRounded = Math.round(res.equivMm)
  if (e.focalLength != null && Math.round(e.focalLength) === equivRounded) {
    return null
  }
  return `等效 ${equivRounded}mm`
})

const photoFocalTooltip = computed<string | undefined>(() => {
  const res = resolvedPhotoFocal.value
  if (res.equivMm == null) return undefined
  const equiv = Math.round(res.equivMm)
  switch (res.source) {
    case 'exif35':
      return `EXIF 原生 35mm 等效焦距：${equiv}mm`
    case 'film-format':
      return `按画幅 (${formatFilmFormatBadge(exif.value?.filmFormat) ?? exif.value?.filmFormat} · ${res.cropFactor}×) 换算：等效 ${equiv}mm`
    case 'user-map':
      return `按自定义机身画幅 (${res.cropFactor}×) 换算：等效 ${equiv}mm`
    case 'camera-rule':
      return `按机身画幅规则 (${res.cropFactor}×) 换算：等效 ${equiv}mm`
    case 'focal-plane':
      return `按 EXIF 焦平面分辨率 (${res.cropFactor}×) 推算：等效 ${equiv}mm`
    default:
      return undefined
  }
})

const photoFilmFormatBadge = computed<string | null>(() =>
  formatFilmFormatBadge(exif.value?.filmFormat),
)

const photoFilmFormatDetail = computed<string | null>(() => {
  const raw = exif.value?.filmFormat
  if (!raw?.trim()) return null
  const preset = findFilmFormatPreset(raw)
  if (!preset) return raw.trim()
  return `${formatFilmFormatBadge(raw)}（${preset.dimensionsLabel}）`
})

const formatTags = computed<Array<{ path: string; label: string }>>(() => {
  const img = props.image
  if (!img) return []
  return getOrderedGroupPaths(img).map(path => ({
    path,
    label: formatExtLabel(path),
  }))
})

const hasExposureData = computed(() => {
  const e = exif.value
  if (!e) return false
  return (
    e.focalLength != null ||
    e.focalLength35mm != null ||
    e.aperture != null ||
    !!e.shutterSpeed ||
    e.iso != null
  )
})

function orientationLabel(value: number): string {
  switch (value) {
    case 1: return '正常'
    case 3: return '旋转 180°'
    case 6: return '顺时针 90°'
    case 8: return '逆时针 90°'
    default: return '未知'
  }
}

function handleStarClick(star: number) {
  if (!props.image) return
  const current = exif.value?.rating ?? 0
  emit('rate', current === star ? 0 : star)
}

// ── 文件夹信息 & 焦段分布统计逻辑 ──────────────────────────────────────────────

type StatsScope = 'direct' | 'recursive'

const statsScope = ref<StatsScope>('direct')
const jumpNotice = ref<string | null>(null)
const showCustomMappings = ref(false)
let jumpNoticeTimer: number | null = null

const cachedDirect = computed(() => folderStatsCache.getDirect(props.selectedFolder))
const cachedRecursive = computed(() => folderStatsCache.getRecursive(props.selectedFolder))
const activeScan = computed(() => folderStatsCache.getActiveScan(props.selectedFolder))
const scanError = computed(() => folderStatsCache.getScanError(props.selectedFolder))

// 切换目录时：若已有递归缓存则默认展示递归结果，否则回落到当前目录直属统计
watch(
  () => props.selectedFolder,
  folder => {
    jumpNotice.value = null
    if (!folder) {
      statsScope.value = 'direct'
      return
    }
    statsScope.value = folderStatsCache.getRecursive(folder) ? 'recursive' : 'direct'
  },
  { immediate: true },
)

const hasSubfolders = computed(() => (props.folderCount ?? 0) > 0)

// 直属目录实时记录（EXIF 尚在索引中时优先复用内存缓存，避免切目录回来时短暂空白）
const liveDirectSnapshot = computed(() => {
  if (!props.selectedFolder) return null
  if (!props.exifLoading) {
    return buildDirectSnapshot(props.selectedFolder, props.directImages, props.folderCount)
  }
  return cachedDirect.value
})

const effectiveScope = computed<StatsScope>(() => {
  if (statsScope.value === 'recursive' && cachedRecursive.value) return 'recursive'
  return 'direct'
})

const activeRecords = computed<FocalStatRecord[]>(() => {
  if (effectiveScope.value === 'recursive' && cachedRecursive.value) {
    return cachedRecursive.value.records
  }
  return liveDirectSnapshot.value?.records ?? []
})

const distribution = computed(() =>
  aggregateFocalDistribution(activeRecords.value, gearStore.state.cameraCropMap),
)

// 当前目录直属各焦段照片数，用于判断点击柱状图时能否直接定位到当前目录网格
const directBucketCounts = computed(() => {
  const counts = new Map<FocalBucketId, number>()
  const records = liveDirectSnapshot.value?.records ?? []
  const userMap = gearStore.state.cameraCropMap
  for (const rec of records) {
    const res = resolveFocalLength(rec, userMap)
    counts.set(res.bucketId, (counts.get(res.bucketId) ?? 0) + rec.count)
  }
  return counts
})

const dateSpanText = computed<string | null>(() => {
  const src = effectiveScope.value === 'recursive' ? cachedRecursive.value : liveDirectSnapshot.value
  if (!src?.minDate) return null
  if (!src.maxDate || src.minDate === src.maxDate) return src.minDate
  return `${src.minDate} ~ ${src.maxDate}`
})

const topCameraSummary = computed<string | null>(() => {
  const cams = distribution.value.topCameras
  if (cams.length === 0) return null
  return cams.slice(0, 2).map(c => c.label).join('、')
})

const topFilmSummary = computed<string | null>(() => {
  const films = distribution.value.topFilmStocks
  if (films.length === 0) return null
  return films.slice(0, 2).map(f => f.label).join('、')
})

const customMappingEntries = computed(() =>
  Object.entries(gearStore.state.cameraCropMap).map(([key, val]) => ({
    key,
    ...val,
  })),
)

const scanProgressPercent = computed(() => {
  const scan = activeScan.value
  if (!scan || scan.phase === 'discovering' || scan.total <= 0) return 0
  return Math.min(100, Math.round((scan.processed / scan.total) * 100))
})

async function triggerRecursiveScan() {
  if (!props.selectedFolder) return
  const targetFolder = props.selectedFolder
  const result = await folderStatsCache.startRecursiveScan(targetFolder)
  if (result && props.selectedFolder === targetFolder) {
    statsScope.value = 'recursive'
  }
}

function cancelRecursiveScan() {
  if (!props.selectedFolder) return
  void folderStatsCache.cancelRecursiveScan(props.selectedFolder)
}

function handleBucketClick(bucketId: FocalBucketId, label: string) {
  const directCount = directBucketCounts.value.get(bucketId) ?? 0
  if (directCount <= 0) {
    jumpNotice.value =
      effectiveScope.value === 'recursive'
        ? `当前目录直属照片中无「${label}」（位于子文件夹内）`
        : `当前目录中无「${label}」照片`
    if (jumpNoticeTimer !== null) window.clearTimeout(jumpNoticeTimer)
    jumpNoticeTimer = window.setTimeout(() => {
      jumpNotice.value = null
      jumpNoticeTimer = null
    }, 2800)
    return
  }
  jumpNotice.value = null
  emit('jump-focal', bucketId)
}

function handleClaimCameraFormat(cameraKey: string, label: string, event: Event) {
  const select = event.target as HTMLSelectElement
  const presetId = select.value
  if (!presetId) return
  const preset = SENSOR_FORMAT_PRESETS.find(p => p.id === presetId)
  if (!preset) return
  gearStore.setCameraCropMapping(cameraKey, {
    label,
    cropFactor: preset.cropFactor,
    formatLabel: preset.shortLabel,
  })
  select.value = ''
}

onUnmounted(() => {
  if (jumpNoticeTimer !== null) {
    window.clearTimeout(jumpNoticeTimer)
    jumpNoticeTimer = null
  }
})
</script>

<template>
  <aside class="inspector-panel" :aria-label="panelTitle">
    <!-- 顶部标题栏 + 右上角关闭按钮（与胶片调色面板保持完全一致的头部节奏） -->
    <div class="inspector-header">
      <div class="inspector-header-left">
        <FolderOpen
          v-if="isFolderMode"
          class="h-3.5 w-3.5 text-[var(--selection-accent)]"
          aria-hidden="true"
        />
        <Info
          v-else
          class="h-3.5 w-3.5 text-[var(--selection-accent)]"
          aria-hidden="true"
        />
        <span class="inspector-title">{{ panelTitle }}</span>
      </div>
      <button
        type="button"
        class="inspector-close"
        title="关闭信息栏 (Esc)"
        aria-label="关闭信息栏"
        @click="emit('close')"
      >
        <X class="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </div>

    <!-- 空状态：未打开目录且未选中照片 -->
    <div v-if="!image && !selectedFolder" class="inspector-empty">
      <ImageIcon class="h-9 w-9 opacity-30" aria-hidden="true" />
      <p>打开目录或选择照片以查看信息</p>
    </div>

    <!-- 模式 A：未选中照片 → 文件夹信息与焦段分布统计 -->
    <div v-else-if="isFolderMode" class="inspector-body">
      <!-- 文件夹概览 -->
      <section class="inspector-section">
        <div class="file-name" :title="selectedFolder ?? ''">{{ folderName }}</div>

        <div class="folder-summary-grid">
          <div class="folder-stat-tile">
            <span class="exposure-key">PHOTOS · 直属</span>
            <span class="folder-stat-val tabular-nums">
              {{ directImages.length }}<span class="exposure-unit">张</span>
            </span>
          </div>
          <div class="folder-stat-tile">
            <span class="exposure-key">FOLDERS · 子目录</span>
            <span class="folder-stat-val tabular-nums">
              {{ folderCount }}<span class="exposure-unit">个</span>
            </span>
          </div>
        </div>

        <div v-if="dateSpanText || topCameraSummary || topFilmSummary" class="folder-meta-list">
          <div v-if="dateSpanText" class="meta-row">
            <span class="meta-label">
              <Calendar class="meta-icon" aria-hidden="true" />
              拍摄跨度
            </span>
            <span class="meta-value meta-value--mono tabular-nums">{{ dateSpanText }}</span>
          </div>
          <div v-if="topCameraSummary" class="meta-row">
            <span class="meta-label">
              <Camera class="meta-icon" aria-hidden="true" />
              常用机身
            </span>
            <span class="meta-value" :title="topCameraSummary">{{ topCameraSummary }}</span>
          </div>
          <div v-if="topFilmSummary" class="meta-row">
            <span class="meta-label">
              <Film class="meta-icon" aria-hidden="true" />
              常用胶片
            </span>
            <span class="meta-value" :title="topFilmSummary">{{ topFilmSummary }}</span>
          </div>
        </div>
      </section>

      <!-- 焦段分布统计卡片 -->
      <section class="inspector-section inspector-section--list">
        <div class="stats-card">
          <div class="stats-card-head">
            <div class="stats-card-title-group">
              <BarChart3 class="h-3.5 w-3.5 text-[var(--selection-accent)]" aria-hidden="true" />
              <span class="stats-card-title">焦段分布</span>
            </div>
            <button
              v-if="hasSubfolders && cachedRecursive && !activeScan"
              type="button"
              class="stats-icon-btn"
              title="重新递归统计（含子文件夹）"
              aria-label="重新统计"
              @click="triggerRecursiveScan"
            >
              <RefreshCw class="h-3 w-3" aria-hidden="true" />
            </button>
          </div>

          <p class="stats-methodology">
            35mm 等效焦距 · 6×6 按 0.55× 对角线换算
          </p>

          <!-- 含子文件夹时的作用域切换 / 后台扫描入口 -->
          <div v-if="hasSubfolders" class="stats-scope-area">
            <div v-if="activeScan" class="scan-progress-box">
              <div class="scan-progress-top">
                <span class="scan-progress-label">
                  <Loader2 class="h-3 w-3 animate-spin text-[var(--selection-accent)]" aria-hidden="true" />
                  <template v-if="activeScan.phase === 'discovering'">
                    正在发现子目录… {{ activeScan.total }} 张
                  </template>
                  <template v-else>
                    统计中 {{ activeScan.processed }} / {{ activeScan.total }} 张
                  </template>
                </span>
                <button
                  type="button"
                  class="scan-cancel-btn"
                  @click="cancelRecursiveScan"
                >
                  取消
                </button>
              </div>
              <div class="scan-progress-track">
                <div
                  class="scan-progress-fill"
                  :class="activeScan.phase === 'discovering' && 'scan-progress-fill--indeterminate'"
                  :style="activeScan.phase === 'scanning' ? { width: `${scanProgressPercent}%` } : undefined"
                />
              </div>
              <span class="scan-progress-sub tabular-nums">
                已扫描 {{ activeScan.foldersScanned }} 个子文件夹 · 后台运行不阻塞浏览
              </span>
            </div>

            <div v-else-if="cachedRecursive" class="scope-switch-wrap">
              <div class="scope-switch" role="tablist" aria-label="统计范围">
                <button
                  type="button"
                  role="tab"
                  class="scope-tab"
                  :class="effectiveScope === 'direct' && 'scope-tab--active'"
                  :aria-selected="effectiveScope === 'direct'"
                  @click="statsScope = 'direct'"
                >
                  当前目录 ({{ directImages.length }})
                </button>
                <button
                  type="button"
                  role="tab"
                  class="scope-tab"
                  :class="effectiveScope === 'recursive' && 'scope-tab--active'"
                  :aria-selected="effectiveScope === 'recursive'"
                  @click="statsScope = 'recursive'"
                >
                  含子目录 ({{ cachedRecursive.totalPhotos }})
                </button>
              </div>
              <span v-if="effectiveScope === 'recursive'" class="scope-caption tabular-nums">
                共涵盖 {{ cachedRecursive.folderCount }} 个子文件夹 · 内存已缓存
              </span>
            </div>

            <button
              v-else
              type="button"
              class="recursive-trigger-btn"
              @click="triggerRecursiveScan"
            >
              <BarChart3 class="h-3.5 w-3.5" aria-hidden="true" />
              <span>统计全部焦段分布（含 {{ folderCount }} 个子文件夹）</span>
            </button>

            <div v-if="scanError" class="scan-error">
              <AlertCircle class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>统计失败：{{ scanError }}</span>
            </div>
          </div>

          <!-- 分布条形图主体 -->
          <div
            v-if="effectiveScope === 'direct' && exifLoading && !liveDirectSnapshot && directImages.length > 0"
            class="stats-loading"
          >
            <Loader2 class="h-4 w-4 animate-spin text-[var(--selection-accent)]" aria-hidden="true" />
            <span>正在读取当前目录 EXIF…</span>
          </div>

          <div v-else-if="distribution.totalPhotos === 0" class="stats-empty">
            <template v-if="hasSubfolders && !cachedRecursive">
              当前目录无直属照片，可点击上方按钮递归统计子文件夹。
            </template>
            <template v-else>
              此目录暂无可统计的照片。
            </template>
          </div>

          <div v-else class="focal-bars">
            <div v-if="effectiveScope === 'direct' && exifLoading" class="stats-refresh-pill">
              <Loader2 class="h-3 w-3 animate-spin" aria-hidden="true" />
              <span>EXIF 更新中，先显示缓存结果</span>
            </div>

            <button
              v-for="bucket in distribution.buckets"
              :key="bucket.id"
              type="button"
              class="focal-bar-row"
              :class="[
                !bucket.isOptical && 'focal-bar-row--muted',
                (directBucketCounts.get(bucket.id) ?? 0) > 0 && 'focal-bar-row--jumpable',
              ]"
              :title="
                (directBucketCounts.get(bucket.id) ?? 0) > 0
                  ? `点击定位到当前目录的「${bucket.label}」分组`
                  : `${bucket.label}：${bucket.count} 张（当前直属目录无此焦段）`
              "
              @click="handleBucketClick(bucket.id, bucket.label)"
            >
              <div class="focal-bar-head">
                <span class="focal-bar-name">
                  {{ bucket.label }}
                  <span class="focal-bar-range tabular-nums">{{ bucket.rangeHint }}</span>
                </span>
                <span class="focal-bar-metric tabular-nums">
                  {{ bucket.count }}
                  <span class="focal-bar-pct">{{ Math.round(bucket.ratio * 100) }}%</span>
                </span>
              </div>
              <div class="focal-bar-track">
                <div
                  class="focal-bar-fill"
                  :class="!bucket.isOptical && 'focal-bar-fill--muted'"
                  :style="{ width: `${Math.max(4, bucket.barPercent)}%` }"
                />
              </div>
            </button>

            <p v-if="jumpNotice" class="jump-notice">{{ jumpNotice }}</p>

            <div class="stats-footnote tabular-nums">
              <span>共 {{ distribution.totalPhotos }} 张</span>
              <span v-if="distribution.inferredCount > 0">
                · 原生等效 {{ distribution.exif35Count }} / 机型换算 {{ distribution.inferredCount }}
              </span>
            </div>
          </div>

          <!-- 未识别画幅的机身一键认领区 -->
          <div v-if="distribution.unknownCameras.length > 0" class="unknown-cam-box">
            <div class="unknown-cam-head">
              <span class="unknown-cam-title">未识别画幅的机身</span>
              <span class="unknown-cam-sub">指定后立即生效（不改原图）</span>
            </div>
            <div
              v-for="cam in distribution.unknownCameras"
              :key="cam.cameraKey"
              class="unknown-cam-row"
            >
              <div class="unknown-cam-name" :title="cam.label">
                <span class="unknown-cam-label">{{ cam.label }}</span>
                <span class="unknown-cam-count tabular-nums">{{ cam.count }} 张</span>
              </div>
              <select
                class="unknown-cam-select"
                :aria-label="`为 ${cam.label} 指定画幅`"
                @change="e => handleClaimCameraFormat(cam.cameraKey, cam.label, e)"
              >
                <option value="">选择画幅…</option>
                <option
                  v-for="preset in SENSOR_FORMAT_PRESETS"
                  :key="preset.id"
                  :value="preset.id"
                >
                  {{ preset.label }}
                </option>
              </select>
            </div>
          </div>

          <p
            v-if="distribution.unconvertedNoCameraCount > 0"
            class="unconverted-hint"
          >
            有 {{ distribution.unconvertedNoCameraCount }} 张照片仅含物理焦距且无相机型号，可切换到「按焦段分组」选中后批量补写等效焦距。
          </p>

          <!-- 已保存的自定义机身画幅映射（可随时查看与删除） -->
          <div v-if="customMappingEntries.length > 0" class="custom-map-footer">
            <button
              type="button"
              class="custom-map-toggle"
              @click="showCustomMappings = !showCustomMappings"
            >
              <SlidersHorizontal class="h-3 w-3" aria-hidden="true" />
              <span>已自定义机身画幅 ({{ customMappingEntries.length }})</span>
            </button>
            <div v-if="showCustomMappings" class="custom-map-list">
              <div v-for="item in customMappingEntries" :key="item.key" class="custom-map-item">
                <span class="custom-map-label" :title="item.label">{{ item.label }}</span>
                <span class="custom-map-fmt tabular-nums">{{ item.formatLabel }}</span>
                <button
                  type="button"
                  class="custom-map-remove"
                  title="移除此映射"
                  aria-label="移除自定义画幅映射"
                  @click="gearStore.removeCameraCropMapping(item.key)"
                >
                  <X class="h-3 w-3" aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>
        </div>
      </section>
    </div>

    <!-- 模式 B：已选中照片 → 照片信息 -->
    <div v-else-if="image" class="inspector-body">
      <!-- 文件头：名称 + 格式/HDR 徽标 + 像素尺寸 -->
      <section class="inspector-section">
        <div class="file-name" :title="image.baseName">{{ image.baseName }}</div>

        <div class="file-meta-row">
          <div class="tag-group">
            <span
              v-for="tag in formatTags"
              :key="tag.path"
              class="fmt-tag"
              :class="activeFilePath === tag.path && formatTags.length > 1 && 'fmt-tag--active'"
            >
              {{ tag.label }}
            </span>
            <span v-if="image.isHdr" class="hdr-tag">HDR</span>
            <span v-if="photoFilmFormatBadge" class="film-fmt-tag">{{ photoFilmFormatBadge }}</span>
          </div>
          <span
            v-if="exif?.imageWidth != null && exif?.imageHeight != null"
            class="dim-text tabular-nums"
          >
            {{ exif.imageWidth }} × {{ exif.imageHeight }}
          </span>
        </div>

        <!-- 评分行（与键盘 0-5 同步，亦支持点击打星） -->
        <div class="rating-row">
          <span class="rating-label">评分（键盘 0–5）</span>
          <div class="star-group" role="group" aria-label="星级评分">
            <button
              v-for="i in 5"
              :key="i"
              type="button"
              class="star-btn"
              :title="`${i} 星（再次点击清除）`"
              :aria-label="`设为 ${i} 星`"
              @click="handleStarClick(i)"
            >
              <Star
                class="star-icon"
                :class="i <= (exif?.rating ?? 0) ? 'star-icon--filled' : 'star-icon--empty'"
                aria-hidden="true"
              />
            </button>
          </div>
        </div>
      </section>

      <!-- 曝光四宫格：暗房光学铭牌 -->
      <section v-if="hasExposureData && exif" class="inspector-section">
        <div class="exposure-tray">
          <div class="exposure-grid">
            <div class="exposure-cell" :title="photoFocalTooltip">
              <span class="exposure-key">FOCAL · 焦距</span>
              <span class="exposure-val tabular-nums">
                <template v-if="exif.focalLength != null">
                  {{ formatFocalNumber(exif.focalLength) }}<span class="exposure-unit">mm</span>
                </template>
                <template v-else-if="exif.focalLength35mm != null">
                  {{ exif.focalLength35mm }}<span class="exposure-unit">mm</span>
                </template>
                <template v-else>—</template>
              </span>
              <span v-if="photoFocalSubtext" class="exposure-sub tabular-nums">
                {{ photoFocalSubtext }}
              </span>
            </div>
            <div class="exposure-cell">
              <span class="exposure-key">APERTURE · 光圈</span>
              <span class="exposure-val tabular-nums">
                <template v-if="exif.aperture != null">
                  <span class="exposure-unit exposure-unit--prefix">ƒ/</span>{{ exif.aperture }}
                </template>
                <template v-else>—</template>
              </span>
            </div>
            <div class="exposure-cell">
              <span class="exposure-key">SHUTTER · 快门</span>
              <span class="exposure-val tabular-nums">
                {{ exif.shutterSpeed ? formatShutterSpeed(exif.shutterSpeed) : '—' }}
              </span>
            </div>
            <div class="exposure-cell">
              <span class="exposure-key">ISO · 感光度</span>
              <span class="exposure-val tabular-nums">
                {{ exif.iso != null ? exif.iso : '—' }}
              </span>
            </div>
          </div>
          <div class="optical-ruler" aria-hidden="true" />
        </div>
      </section>

      <!-- 详细元数据列表 -->
      <section v-if="exif" class="inspector-section inspector-section--list">
        <div v-if="exif.datetime" class="meta-row">
          <span class="meta-label">
            <Clock class="meta-icon" aria-hidden="true" />
            拍摄时间
          </span>
          <span class="meta-value meta-value--mono tabular-nums">{{ formatDateTime(exif.datetime) }}</span>
        </div>
        <div v-if="exif.fileCreatedTime" class="meta-row">
          <span class="meta-label">
            <Calendar class="meta-icon" aria-hidden="true" />
            创建时间
          </span>
          <span class="meta-value meta-value--mono tabular-nums">{{ formatDateTime(exif.fileCreatedTime) }}</span>
        </div>
        <div v-if="exif.cameraMake || exif.cameraModel" class="meta-row">
          <span class="meta-label">
            <Camera class="meta-icon" aria-hidden="true" />
            相机
          </span>
          <span class="meta-value">
            {{ [exif.cameraMake, exif.cameraModel].filter(Boolean).join(' ') }}
          </span>
        </div>
        <div v-if="exif.lensModel" class="meta-row">
          <span class="meta-label">
            <Focus class="meta-icon" aria-hidden="true" />
            镜头
          </span>
          <span class="meta-value" :title="exif.lensModel">{{ exif.lensModel }}</span>
        </div>
        <div v-if="exif.filmStock" class="meta-row">
          <span class="meta-label">
            <Film class="meta-icon" aria-hidden="true" />
            胶片
          </span>
          <span class="meta-value" :title="exif.filmStock">{{ exif.filmStock }}</span>
        </div>
        <div v-if="photoFilmFormatDetail" class="meta-row">
          <span class="meta-label">
            <Frame class="meta-icon" aria-hidden="true" />
            画幅
          </span>
          <span class="meta-value meta-value--mono">{{ photoFilmFormatDetail }}</span>
        </div>
        <div v-if="exif.gpsLatitude != null && exif.gpsLongitude != null" class="meta-row">
          <span class="meta-label">
            <MapPin class="meta-icon" aria-hidden="true" />
            拍摄地点
          </span>
          <span class="meta-value meta-value--mono tabular-nums">
            {{ formatGps(exif.gpsLatitude, exif.gpsLongitude) }}
          </span>
        </div>
        <div v-if="exif.orientation != null" class="meta-row">
          <span class="meta-label">
            <RotateCw class="meta-icon" aria-hidden="true" />
            方向
          </span>
          <span class="meta-value">{{ exif.orientation }}（{{ orientationLabel(exif.orientation) }}）</span>
        </div>
      </section>

      <div v-else class="inspector-no-exif">
        无 EXIF 信息
      </div>
    </div>
  </aside>
</template>

<style scoped>
.inspector-panel {
  width: var(--right-panel-width);
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--surface-panel);
  border-left: 1px solid var(--border);
  overflow: hidden;
}

.inspector-header {
  flex: 0 0 40px;
  height: 40px;
  padding: 0 10px 0 12px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  background: var(--surface-chrome);
  border-bottom: 1px solid var(--border);
  user-select: none;
}

.inspector-header-left {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.inspector-title {
  font-size: 12.5px;
  font-weight: var(--font-weight-semibold);
  letter-spacing: 0.03em;
  color: var(--foreground);
}

.inspector-close {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--muted-foreground);
  cursor: pointer;
  transition: background-color var(--transition-fast), color var(--transition-fast), transform var(--transition-fast);
}

.inspector-close:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.inspector-close:active {
  transform: scale(0.94);
}

.inspector-empty {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 24px;
  color: var(--muted-foreground);
  font-size: 13px;
  text-align: center;
  user-select: none;
}

.inspector-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
}

.inspector-section {
  padding: 14px 16px;
  border-bottom: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.inspector-section--list {
  border-bottom: none;
  gap: 9px;
}

.file-name {
  font-family: var(--font-mono);
  font-size: 14.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  letter-spacing: var(--letter-spacing-tight);
}

.file-meta-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.tag-group {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 5px;
}

.fmt-tag {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 4px;
  border: 1px solid transparent;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: var(--font-weight-semibold);
  letter-spacing: 0.04em;
}

.fmt-tag--active {
  background: var(--selection-soft);
  border-color: var(--selection-border-amber);
  color: var(--selection-accent);
}

.hdr-tag {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 4px;
  background: var(--selection-soft);
  border: 1px solid var(--selection-border-amber);
  color: var(--color-hdr-fg);
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: var(--font-weight-bold);
  letter-spacing: 0.04em;
}

.film-fmt-tag {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 4px;
  background: var(--surface-subtle);
  border: 1px solid var(--border-strong);
  color: var(--foreground);
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: var(--font-weight-semibold);
  letter-spacing: 0.03em;
}

.dim-text {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--muted-foreground);
  white-space: nowrap;
}

.rating-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: 2px;
}

.rating-label {
  font-size: 12.5px;
  color: var(--muted-foreground);
  user-select: none;
}

.star-group {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.star-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: none;
  border-radius: 4px;
  background: transparent;
  cursor: pointer;
  transition: transform var(--transition-fast);
}

.star-btn:hover {
  transform: scale(1.14);
}

.star-icon {
  width: 13.5px;
  height: 13.5px;
}

.star-icon--filled {
  fill: var(--color-star);
  color: var(--color-star);
}

.star-icon--empty {
  fill: none;
  color: var(--fg-dim);
  opacity: 0.55;
}

/* Unified Flat Matte Exposure Tray + Optical Lens Tick Ruler */
.exposure-tray {
  padding: 12px;
  border-radius: 7px;
  background: var(--surface-subtle);
  border: 1px solid var(--border);
}

.exposure-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px 10px;
}

.exposure-cell {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.exposure-key {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--muted-foreground);
  letter-spacing: 0.05em;
  user-select: none;
}

.exposure-val {
  font-family: var(--font-mono);
  font-size: 16px;
  font-weight: var(--font-weight-semibold);
  line-height: 1.25;
  color: var(--foreground);
}

.exposure-sub {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--selection-accent);
  line-height: 1.2;
}

.exposure-unit {
  font-size: 12px;
  font-weight: var(--font-weight-normal);
  color: var(--muted-foreground);
  margin-left: 2px;
}

.exposure-unit--prefix {
  margin-left: 0;
  margin-right: 1px;
}

.optical-ruler {
  margin-top: 12px;
  height: 5px;
  background-image: repeating-linear-gradient(
    to right,
    var(--border-strong) 0px,
    var(--border-strong) 1px,
    transparent 1px,
    transparent 8px
  );
  mask-image: linear-gradient(to right, transparent, black 12%, black 88%, transparent);
  -webkit-mask-image: linear-gradient(to right, transparent, black 12%, black 88%, transparent);
}

/* Folder Info Summary + Focal Distribution Card */
.folder-summary-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}

.folder-stat-tile {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 9px 11px;
  border-radius: 7px;
  background: var(--surface-subtle);
  border: 1px solid var(--border);
}

.folder-stat-val {
  font-family: var(--font-mono);
  font-size: 15.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
}

.folder-meta-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.stats-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
  border-radius: 8px;
  background: var(--surface-subtle);
  border: 1px solid var(--border);
}

.stats-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.stats-card-title-group {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.stats-card-title {
  font-size: 12.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
  letter-spacing: 0.02em;
}

.stats-icon-btn {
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

.stats-icon-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.stats-methodology {
  font-size: 11px;
  color: var(--fg-dim);
  line-height: 1.35;
  margin-top: -4px;
}

.stats-scope-area {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.recursive-trigger-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  width: 100%;
  min-height: 32px;
  padding: 6px 10px;
  border: 1px solid var(--selection-border-amber);
  border-radius: 6px;
  background: var(--selection-soft);
  color: var(--selection-accent);
  font-size: 12px;
  font-weight: var(--font-weight-medium);
  transition: background-color var(--transition-fast), transform var(--transition-fast);
}

.recursive-trigger-btn:hover {
  background: color-mix(in srgb, var(--selection-accent) 18%, transparent);
}

.recursive-trigger-btn:active {
  transform: scale(0.985);
}

.scope-switch-wrap {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.scope-switch {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 3px;
  padding: 3px;
  border-radius: 6px;
  background: var(--surface-panel);
  border: 1px solid var(--border);
}

.scope-tab {
  height: 25px;
  padding: 0 6px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--muted-foreground);
  font-size: 11.5px;
  font-weight: var(--font-weight-medium);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.scope-tab:hover {
  color: var(--foreground);
}

.scope-tab--active {
  background: var(--selection-soft);
  color: var(--selection-accent);
  font-weight: var(--font-weight-semibold);
}

.scope-caption {
  font-size: 11px;
  color: var(--fg-dim);
}

.scan-progress-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  border-radius: 6px;
  background: var(--surface-panel);
  border: 1px solid var(--border);
}

.scan-progress-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.scan-progress-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11.5px;
  color: var(--foreground);
  font-variant-numeric: tabular-nums;
}

.scan-cancel-btn {
  border: none;
  background: transparent;
  color: var(--muted-foreground);
  font-size: 11.5px;
  padding: 2px 6px;
  border-radius: 4px;
}

.scan-cancel-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.scan-progress-track {
  width: 100%;
  height: 4px;
  border-radius: 999px;
  background: var(--border-strong);
  overflow: hidden;
  position: relative;
}

.scan-progress-fill {
  height: 100%;
  border-radius: 999px;
  background: var(--selection-accent);
  transition: width 120ms linear;
}

.scan-progress-fill--indeterminate {
  width: 38%;
  animation: scan-indeterminate 1.1s ease-in-out infinite;
}

@keyframes scan-indeterminate {
  0% { transform: translateX(-100%); }
  100% { transform: translateX(300%); }
}

.scan-progress-sub {
  font-size: 11px;
  color: var(--fg-dim);
}

.scan-error {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 7px 9px;
  border-radius: 6px;
  background: var(--destructive-soft);
  color: var(--destructive);
  font-size: 11.5px;
  line-height: 1.4;
}

.stats-loading {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
  padding: 18px 8px;
  font-size: 12px;
  color: var(--muted-foreground);
}

.stats-empty {
  padding: 12px 4px;
  font-size: 12px;
  color: var(--muted-foreground);
  line-height: 1.5;
  text-align: center;
}

.stats-refresh-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11px;
  color: var(--fg-dim);
  margin-bottom: 2px;
}

.focal-bars {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.focal-bar-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
  width: 100%;
  padding: 5px 7px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  text-align: left;
  transition: background-color var(--transition-fast), border-color var(--transition-fast);
}

.focal-bar-row:hover {
  background: var(--surface-hover);
}

.focal-bar-row--jumpable:hover {
  border-color: var(--border);
}

.focal-bar-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}

.focal-bar-name {
  display: inline-flex;
  align-items: baseline;
  gap: 5px;
  min-width: 0;
  font-size: 12px;
  font-weight: var(--font-weight-medium);
  color: var(--foreground);
}

.focal-bar-row--muted .focal-bar-name {
  color: var(--muted-foreground);
}

.focal-bar-range {
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-weight: var(--font-weight-normal);
  color: var(--fg-dim);
}

.focal-bar-metric {
  display: inline-flex;
  align-items: baseline;
  gap: 5px;
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: var(--font-weight-semibold);
  color: var(--foreground);
}

.focal-bar-pct {
  font-size: 10.5px;
  font-weight: var(--font-weight-normal);
  color: var(--fg-dim);
  min-width: 28px;
  text-align: right;
}

.focal-bar-track {
  width: 100%;
  height: 5px;
  border-radius: 999px;
  background: var(--border);
  overflow: hidden;
}

.focal-bar-fill {
  height: 100%;
  border-radius: 999px;
  background: var(--selection-accent);
  transition: width 220ms var(--ease-out-expo);
}

.focal-bar-fill--muted {
  background: var(--fg-dim);
  opacity: 0.55;
}

.jump-notice {
  margin-top: 2px;
  padding: 5px 8px;
  border-radius: 5px;
  background: var(--surface-panel);
  border: 1px solid var(--border);
  font-size: 11px;
  color: var(--muted-foreground);
  line-height: 1.4;
}

.stats-footnote {
  margin-top: 4px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
  font-size: 11px;
  color: var(--fg-dim);
}

/* Unrecognized Camera Format Claim */
.unknown-cam-box {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 9px 10px;
  border-radius: 7px;
  background: var(--surface-panel);
  border: 1px solid var(--selection-border-amber);
}

.unknown-cam-head {
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.unknown-cam-title {
  font-size: 11.5px;
  font-weight: var(--font-weight-semibold);
  color: var(--selection-accent);
}

.unknown-cam-sub {
  font-size: 10.5px;
  color: var(--fg-dim);
}

.unknown-cam-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.unknown-cam-name {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  font-size: 11.5px;
}

.unknown-cam-label {
  color: var(--foreground);
  font-weight: var(--font-weight-medium);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.unknown-cam-count {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--fg-dim);
  flex-shrink: 0;
}

.unknown-cam-select {
  width: 100%;
  height: 27px;
  padding: 0 7px;
  border: 1px solid var(--input);
  border-radius: 5px;
  background: var(--input-bg);
  color: var(--foreground);
  font-size: 11.5px;
  cursor: pointer;
}

.unconverted-hint {
  font-size: 11px;
  color: var(--fg-dim);
  line-height: 1.45;
}

.custom-map-footer {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
}

.custom-map-toggle {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--muted-foreground);
  font-size: 11px;
  text-align: left;
}

.custom-map-toggle:hover {
  color: var(--foreground);
}

.custom-map-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.custom-map-item {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 6px;
  border-radius: 5px;
  background: var(--surface-panel);
  font-size: 11px;
}

.custom-map-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--foreground);
}

.custom-map-fmt {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--selection-accent);
  flex-shrink: 0;
}

.custom-map-remove {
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

.custom-map-remove:hover {
  background: var(--surface-hover);
  color: var(--destructive);
}

/* Metadata key-value list */
.meta-row {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 2.5px 0;
  font-size: 13px;
  line-height: 1.45;
}

.meta-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  color: var(--muted-foreground);
  user-select: none;
}

.meta-icon {
  width: 14px;
  height: 14px;
  opacity: 0.8;
  flex-shrink: 0;
}

.meta-value {
  color: var(--foreground);
  font-weight: var(--font-weight-medium);
  text-align: right;
  overflow-wrap: anywhere;
}

.meta-value--mono {
  font-family: var(--font-mono);
  font-size: 12.5px;
  font-weight: var(--font-weight-normal);
}

.inspector-no-exif {
  padding: 20px 16px;
  text-align: center;
  font-size: 13px;
  color: var(--muted-foreground);
}
</style>
