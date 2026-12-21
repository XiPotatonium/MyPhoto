<script setup lang="ts">
import { ref, watch, computed, nextTick, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { FileEdit, FolderOpen, Image, RefreshCw, Sparkles, Trash2 } from 'lucide-vue-next'
import type { ImageGroup, SortField, SortOrder, ExifBatchEvent } from '../../types/image'
import type { ExifWriteRequest, ExifWriteResult } from '../../types/exif'
import type { HdrConvertResult, HdrPlan } from '../../types/hdr'
import type {
  BrowserEntry,
  DirectoryContents,
  FolderItem,
} from '../../types/folder'
import { folderKey } from '../../types/folder'
import { buildPhotoUrl, buildThumbnailUrl } from '../../utils/mediaUrl'
import ImageThumbnail from './ImageThumbnail.vue'
import FolderThumbnail from './FolderThumbnail.vue'
import ContextMenu from '../common/ContextMenu.vue'
import ExifDialog from '../common/ExifDialog.vue'
import HdrConvertDialog from '../common/HdrConvertDialog.vue'
import { useContextMenu, type MenuItemDef } from '../../composables/useContextMenu'
import { RecycleScroller } from 'vue-virtual-scroller'
import { formatExtLabel, getOrderedGroupPaths, useAppState } from '../../stores/appState'

const appState = useAppState()

/// 复用自然序 Collator（支持 IMG_2 排在 IMG_10 之前，且比循环内 localeCompare 快一个数量级）
const nameCollator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })

/// 获取图片的排序时间（优先使用 EXIF 时间，其次文件创建时间）
function getSortTime(image: ImageGroup): string | null {
  if (image.exifInfo?.datetime) {
    return image.exifInfo.datetime
  }
  return image.fileCreatedTime
}

/// 获取图片评分
function getRating(image: ImageGroup): number {
  return image.exifInfo?.rating ?? 0
}

/// 前端排序函数
///
/// exifReady 为 false（EXIF 加载中）时使用与 EXIF 无关的降级键，保证顺序稳定：
/// - name：baseName（不变）
/// - date：仅 fileCreatedTime
/// - rating：baseName 占位
/// EXIF 到齐后（exifReady=true）使用完整键，由 computed 自动一次性重排。
function sortImages(
  images: ImageGroup[],
  sortField: SortField,
  sortOrder: SortOrder,
  exifReady: boolean,
): ImageGroup[] {
  const sorted = [...images]

  switch (sortField) {
    case 'name':
      sorted.sort((a, b) => nameCollator.compare(a.baseName, b.baseName))
      break
    case 'date':
      sorted.sort((a, b) => {
        // 加载中降级：仅用文件创建时间；到齐后：EXIF datetime 回退 fileCreatedTime
        const timeA = exifReady ? getSortTime(a) : a.fileCreatedTime
        const timeB = exifReady ? getSortTime(b) : b.fileCreatedTime
        if (!timeA && !timeB) return 0
        if (!timeA) return 1
        if (!timeB) return -1
        return timeA < timeB ? -1 : timeA > timeB ? 1 : 0
      })
      break
    case 'rating':
      if (exifReady) {
        sorted.sort((a, b) => getRating(a) - getRating(b))
      } else {
        // 加载中降级：按 baseName 占位，避免评分渐进填充触发列表跳动
        sorted.sort((a, b) => nameCollator.compare(a.baseName, b.baseName))
      }
      break
  }

  if (sortOrder === 'desc') {
    sorted.reverse()
  }

  return sorted
}

const props = withDefaults(defineProps<{
  selectedFolder: string | null
  sortField: SortField
  sortOrder: SortOrder
  mode?: 'grid' | 'strip'
  activeFilePath?: string | null
}>(), {
  mode: 'grid',
  activeFilePath: null,
})

const emit = defineEmits<{
  'image-selected': [image: ImageGroup]
  'file-selected': [image: ImageGroup, filePath: string]
  'image-dblclick': [image: ImageGroup]
  // 双击文件夹 / 点击面包屑：由 App 切换当前目录
  'folder-open': [path: string]
  // 空状态里的「打开目录」按钮
  'open-folder-requested': []
  'delete-requested': []
}>()

const rawImages = ref<ImageGroup[]>([])
// 0.3.0：当前目录的直属子文件夹，与图片一起渲染在网格里
const folders = ref<FolderItem[]>([])
// baseName → ImageGroup 索引：EXIF/缩略图事件回填时用 O(1) 查找替代线性 find，
// 避免 N 个事件累计成 O(N²) 的字符串比较。
let imageIndex = new Map<string, ImageGroup>()
function rebuildImageIndex() {
  imageIndex = new Map(rawImages.value.map(img => [img.baseName, img]))
}
const loading = ref(false)
const selectedIndex = ref(-1)
const selectedIndices = ref<Set<number>>(new Set())
const lastAnchorIndex = ref(-1)

// 拖拽框选状态
interface DragRect {
  startX: number
  startY: number
  currentX: number
  currentY: number
}
const isDragging = ref(false)
const dragRect = ref<DragRect | null>(null)
const dragSelectionRect = computed(() => {
  if (!dragRect.value) return null
  const { startX, startY, currentX, currentY } = dragRect.value
  return {
    left: Math.min(startX, currentX),
    top: Math.min(startY, currentY),
    width: Math.abs(currentX - startX),
    height: Math.abs(currentY - startY),
  }
})
// 仅当原图在本地被就地覆写（如 HDR 转换）时更新该图的缓存版本号，触发 <img> 刷新
const thumbRevisions = ref<Record<string, number>>({})

function getImageThumbUrl(img: ImageGroup): string | null {
  const path = img.jpgPath || img.rawPath
  return buildThumbnailUrl(path, thumbRevisions.value[img.baseName] ?? img.modifiedTime)
}

function getFolderThumbUrl(folder: FolderItem): string | null {
  return buildThumbnailUrl(folder.coverPath)
}

const { menuState, showMenu, hideMenu } = useContextMenu()
const containerWidth = ref(0)
const exifDialogVisible = ref(false)
const exifDialogRef = ref<InstanceType<typeof ExifDialog> | null>(null)
// 0.3.4：HDR 转换确认弹窗与计划数据
const hdrDialogVisible = ref(false)
const hdrPlan = ref<HdrPlan | null>(null)
const hdrPlanLoading = ref(false)
let hdrPlanToken = 0

// 排序后的图片列表（exifReady 由 !exifLoading 提供：EXIF 到齐后自动一次性重排）
const images = computed(() => {
  return sortImages(rawImages.value, props.sortField, props.sortOrder, !appState.state.exifLoading)
})

// 文件夹没有 EXIF / 评分，一律按名称排序；升降序只影响文件夹内部顺序，
// 文件夹整体恒在图片之前（资源管理器习惯，也符合 0.3.0 需求）。
const sortedFolders = computed(() => {
  const list = [...folders.value].sort((a, b) => nameCollator.compare(a.name, b.name))
  if (props.sortOrder === 'desc') list.reverse()
  return list
})

// 网格 / strip 共用的统一条目序列。所有选中、导航、框选索引均基于它。
const entries = computed<BrowserEntry[]>(() => [
  ...sortedFolders.value.map(folder => ({
    kind: 'folder' as const,
    key: folderKey(folder.path),
    folder,
  })),
  ...images.value.map(image => ({
    kind: 'image' as const,
    key: image.baseName,
    image,
  })),
])

/* ------------------------------------------------------------------
   0.3.2 弹性网格：图标边长随窗口宽度连续变化，任意宽度下满行都紧贴两侧

   记 W = 网格可视宽度，P = 行左右 padding(8)，G = 列间距(8)，
   C = 卡片外框额外宽度(padding 4×2 + border 2×2 = 12)，S = 正方形边长，
   n = 列数。满行恰好铺满时：

       n·(S + C) + (n−1)·G + 2P = W
   ⇒   S(n) = (W − 2P − (n−1)·G) / n − C

   列数取 n = ceil((W − 2P + G) / (S_MAX + C + G))：
   这是「使 S(n) ≤ S_MAX」的最小列数。用 ceil 而不是旧的 floor，
   保证剩余宽度由放大图标吃掉（S 不会超过上限），而不是留成右侧空白。
   若 S(n) < S_MIN，说明图标被挤得太小，就减少一列再算（直到 1 列）。
   最后把 S 夹在 [S_MIN, S_MAX]：单列或极窄窗口时宁可居中留白，
   也不把图标拉过 260px 或压到 160px 以下。左右 padding 恒为 P，天然对称。
   ------------------------------------------------------------------ */
const GRID_GAP = 14
const GRID_PADDING = 16
const GRID_CHROME = 8
const GRID_SIZE_MAX = 256
const GRID_SIZE_MIN = 160

const gridMetrics = computed(() => {
  const W = containerWidth.value
  if (W <= 0) {
    return {
      columns: 4,
      thumbSize: GRID_SIZE_MAX,
      stageHeight: Math.round(GRID_SIZE_MAX * 0.75),
    }
  }

  const usable = W - GRID_PADDING * 2
  let columns = Math.max(
    1,
    Math.ceil((usable + GRID_GAP) / (GRID_SIZE_MAX + GRID_CHROME + GRID_GAP)),
  )
  let thumbSize = 0
  for (;;) {
    thumbSize = (usable - (columns - 1) * GRID_GAP) / columns - GRID_CHROME
    if (thumbSize >= GRID_SIZE_MIN || columns === 1) break
    columns -= 1
  }
  thumbSize = Math.min(GRID_SIZE_MAX, Math.max(GRID_SIZE_MIN, thumbSize))
  const stageHeight = Math.round(thumbSize * 0.75)
  return { columns, thumbSize, stageHeight }
})

// 每行显示的条目数（行分组、键盘导航、框选定位都基于它）
const itemsPerRow = computed(() => gridMetrics.value.columns)

// grid 行用等宽列均分：即使测量有亚像素误差或出现垂直滚动条，
// 列宽也会自动吸收误差，不会在右侧空出一整列。
const rowStyle = computed(() => ({
  gridTemplateColumns: `repeat(${gridMetrics.value.columns}, minmax(0, 1fr))`,
}))

// 把弹性尺寸与 4:3 无灰盒舞台高度下发到子组件
const gridStyle = computed(() => (
  props.mode === 'grid'
    ? {
        '--thumbnail-size-large': `${gridMetrics.value.thumbSize}px`,
        '--thumbnail-stage-height': `${gridMetrics.value.stageHeight}px`,
      }
    : {}
))

// 展平成模板可直接消费的单元格：联合类型在 Vue 模板里收窄不稳定，
// 这里预先把 folder / image 拆成可空字段，避免类型断言。
interface GridCell {
  key: string
  kind: 'folder' | 'image'
  folder: FolderItem | null
  image: ImageGroup | null
  globalIndex: number
}

function toCell(entry: BrowserEntry, globalIndex: number): GridCell {
  return {
    key: entry.key,
    kind: entry.kind,
    folder: entry.kind === 'folder' ? entry.folder : null,
    image: entry.kind === 'image' ? entry.image : null,
    globalIndex,
  }
}

// 将混合条目分组成行（grid 模式）
const imageRows = computed(() => {
  const rows: Array<{ index: number; cells: GridCell[] }> = []
  for (let i = 0; i < entries.value.length; i += itemsPerRow.value) {
    rows.push({
      index: i,
      cells: entries.value
        .slice(i, i + itemsPerRow.value)
        .map((entry, offset) => toCell(entry, i + offset)),
    })
  }
  return rows
})

interface StripCell {
  key: string
  kind: 'folder' | 'image' | 'image-variant'
  folder: FolderItem | null
  image: ImageGroup | null
  globalIndex: number
  filePath: string | null
  variantLabel: string | null
  variantTitle: string | null
  groupPos: 'start' | 'middle' | 'end' | null
  stackedHint: boolean
}

// Strip 模式：选中包含多文件的图片组时，在胶片条中将其各文件（JPG / RAW / TIF 等）向右原地展开，
// 直接在胶片条内点击切换大图所展示的文件，无需到右侧信息栏切换。
const stripItems = computed<StripCell[]>(() => {
  const list: StripCell[] = []
  entries.value.forEach((entry, i) => {
    if (entry.kind === 'folder') {
      list.push({
        key: entry.key,
        kind: 'folder',
        folder: entry.folder,
        image: null,
        globalIndex: i,
        filePath: null,
        variantLabel: null,
        variantTitle: null,
        groupPos: null,
        stackedHint: false,
      })
      return
    }

    const orderedPaths = getOrderedGroupPaths(entry.image)
    const shouldExpand = props.mode === 'strip' && i === selectedIndex.value && orderedPaths.length > 1

    if (shouldExpand) {
      orderedPaths.forEach((path, idx) => {
        const groupPos: 'start' | 'middle' | 'end' =
          idx === 0 ? 'start' : idx === orderedPaths.length - 1 ? 'end' : 'middle'
        list.push({
          // 首张沿用 entry.key，避免从折叠切到展开时被 Vue 销毁重建闪一下
          key: idx === 0 ? entry.key : `${entry.key}::${path}`,
          kind: 'image-variant',
          folder: null,
          image: entry.image,
          globalIndex: i,
          filePath: path,
          variantLabel: formatExtLabel(path),
          variantTitle: fileNameOfPath(path),
          groupPos,
          stackedHint: false,
        })
      })
    } else {
      list.push({
        key: entry.key,
        kind: 'image',
        folder: null,
        image: entry.image,
        globalIndex: i,
        filePath: entry.image.jpgPath || orderedPaths[0] || entry.image.rawPath || null,
        variantLabel: null,
        variantTitle: null,
        groupPos: null,
        stackedHint: orderedPaths.length > 1,
      })
    }
  })
  return list
})

function getStripThumbUrl(item: StripCell): string | null {
  if (!item.image || !item.filePath) return null
  return buildThumbnailUrl(item.filePath, thumbRevisions.value[item.image.baseName] ?? item.image.modifiedTime)
}

function isStripItemSelected(item: StripCell): boolean {
  if (item.kind === 'image-variant') {
    if (!item.filePath) return false
    if (props.activeFilePath) return item.filePath === props.activeFilePath
    return item.groupPos === 'start'
  }
  return selectedIndices.value.has(item.globalIndex)
}

function getStripRangeForEntry(entryIndex: number): { start: number; end: number } | null {
  let start = -1
  let end = -1
  for (let i = 0; i < stripItems.value.length; i++) {
    if (stripItems.value[i].globalIndex === entryIndex) {
      if (start === -1) start = i
      end = i
    }
  }
  return start >= 0 ? { start, end } : null
}

function onStripItemClick(item: StripCell, e: MouseEvent) {
  if (item.kind === 'image-variant' && item.image && item.filePath) {
    selectedIndex.value = item.globalIndex
    lastAnchorIndex.value = item.globalIndex
    selectedIndices.value = new Set([item.globalIndex])
    emit('file-selected', item.image, item.filePath)
    return
  }
  onImageClick(item.globalIndex, e)
  nextTick(() => ensureIndexVisible(item.globalIndex))
}

// 计算行高度：stageHeight + 4(top) + 8(label gap) + 18(label) + 4(bottom) + GRID_GAP(row margin)
const rowHeight = computed(() => {
  return gridMetrics.value.stageHeight + 34 + GRID_GAP
})

// Strip 模式下单个缩略图的精确水平步距（与 ImageThumbnail / FolderThumbnail 的 98px 对齐）
const stripItemWidth = 98

// 同步目录统计到状态栏
watch(
  [() => folders.value.length, () => images.value.length, () => selectedIndices.value.size],
  ([folderCount, imageCount, selectedCount]) => {
    appState.setDirectoryStats({ folderCount, imageCount, selectedCount })
  },
  { immediate: true },
)

// 弹窗开关同步到全局模态计数，防止全局快捷键穿透
watch(exifDialogVisible, (open, prev) => {
  if (open !== prev) appState.setModalOpen(open)
})
watch(hdrDialogVisible, (open, prev) => {
  if (open !== prev) appState.setModalOpen(open)
})

// 加载会话计数器：每次 loadDirectory 自增并生成唯一 session，用于丢弃旧响应/旧事件，
// 防止快速切换文件夹时旧数据污染。
let loadSessionCounter = 0
const currentSession = ref('')

async function loadDirectory() {
  if (!props.selectedFolder) {
    currentSession.value = ''
    rawImages.value = []
    folders.value = []
    imageIndex.clear()
    appState.setExifLoading(false)
    return
  }
  const session = `s${++loadSessionCounter}`
  currentSession.value = session
  loading.value = true
  try {
    // 带上 sessionId：后端注册会话，让上一轮遗留的缩略图 / EXIF 批量任务立即失效
    const result = await invoke<DirectoryContents>('list_directory_contents', {
      dirPath: props.selectedFolder,
      sessionId: session,
    })
    // 旧响应保护：期间用户已切换文件夹则丢弃结果
    if (currentSession.value !== session) return
    folders.value = result.folders
    rawImages.value = result.images
    rebuildImageIndex()
    selectedIndex.value = -1
    selectedIndices.value.clear()
    thumbRevisions.value = {}
    // 缩略图直接由 <img :src="thumb://..."> 按视口异步调度，无需前端全量派发；
    // 后台仅按当前屏幕顺序异步拉取 EXIF + HDR 元数据。
    appState.setExifLoading(result.images.length > 0)
    const ordered = entries.value.slice()
    loadExifBatch(session, ordered)
  } catch (e) {
    if (currentSession.value === session) {
      console.error('Failed to list directory:', e)
      rawImages.value = []
      folders.value = []
      imageIndex.clear()
      appState.setExifLoading(false)
    }
  } finally {
    if (currentSession.value === session) {
      loading.value = false
    }
  }
}

// 异步分批补齐 EXIF 与 HDR 标记（后端单次文件头读取并按 32 条聚合推送 exif-batch-ready）
async function loadExifBatch(session: string, ordered: BrowserEntry[]) {
  const items: { baseName: string; filePath: string }[] = []
  for (const entry of ordered) {
    if (entry.kind !== 'image') continue
    const filePath = entry.image.jpgPath || entry.image.rawPath
    if (filePath) items.push({ baseName: entry.image.baseName, filePath })
  }

  if (items.length === 0) {
    if (currentSession.value === session) {
      appState.setExifLoading(false)
    }
    return
  }

  const unlisten = await listen<ExifBatchEvent>('exif-batch-ready', (event) => {
    const payload = event.payload
    if (payload.sessionId !== session || currentSession.value !== session) return
    for (const item of payload.items) {
      const img = imageIndex.get(item.baseName)
      if (!img) continue
      if (item.isHdr) img.isHdr = true
      // 仅填充仍为 null 的项，不覆盖加载期间用户写入的评分
      if (item.exifInfo && !img.exifInfo) {
        img.exifInfo = item.exifInfo
      }
    }
  })

  try {
    await invoke('read_exif_batch', {
      items,
      sessionId: session,
    })
  } catch (e) {
    console.error('Failed to read exif batch:', e)
  } finally {
    unlisten()
    if (currentSession.value === session) {
      appState.setExifLoading(false)
    }
  }
}

function onImageClick(index: number, e: MouseEvent) {
  // 0.3.0：文件夹单击不做任何交互（不选中、不改当前图）
  const entry = entries.value[index]
  if (!entry || entry.kind !== 'image') return
  const isCtrl = e.ctrlKey || e.metaKey

  if (e.shiftKey && selectedIndex.value >= 0) {
    // Shift 连续选择：从锚点到当前，保留已有选择（若同时按 Ctrl）
    const anchor = lastAnchorIndex.value >= 0 ? lastAnchorIndex.value : selectedIndex.value
    const start = Math.min(anchor, index)
    const end = Math.max(anchor, index)
    if (!isCtrl) {
      selectedIndices.value.clear()
    }
    for (let i = start; i <= end; i++) {
      selectedIndices.value.add(i)
    }
  } else if (isCtrl) {
    // Ctrl/Cmd 点选：切换单个选中状态
    if (selectedIndices.value.has(index)) {
      selectedIndices.value.delete(index)
    } else {
      selectedIndices.value.add(index)
    }
    lastAnchorIndex.value = index
    selectedIndex.value = index
  } else {
    // 普通点击：单选
    selectedIndex.value = index
    lastAnchorIndex.value = index
    selectedIndices.value.clear()
    selectedIndices.value.add(index)
  }
  emit('image-selected', entry.image)
}

function onImageDblClick(index: number) {
  const entry = entries.value[index]
  if (!entry) return
  // 双击文件夹：进入该目录（大图模式下由 App 一并切回浏览视图）
  if (entry.kind === 'folder') {
    emit('folder-open', entry.folder.path)
    return
  }
  selectedIndex.value = index
  selectedIndices.value.clear()
  selectedIndices.value.add(index)
  emit('image-dblclick', entry.image)
}

const HDR_CONVERTIBLE_RE = /\.(tif|tiff|bmp)$/i

function onContextMenu(e: MouseEvent) {
  // 右键直接点在未选中的缩略图上时，先选中该图（若点在已有多选范围内则保留多选）
  const thumbEl = (e.target as HTMLElement | null)?.closest('.image-thumbnail') as HTMLElement | null
  if (thumbEl?.dataset.index != null) {
    const idx = Number(thumbEl.dataset.index)
    if (!Number.isNaN(idx) && !selectedIndices.value.has(idx)) {
      const entry = entries.value[idx]
      if (entry?.kind === 'image') {
        selectedIndex.value = idx
        lastAnchorIndex.value = idx
        selectedIndices.value = new Set([idx])
        emit('image-selected', entry.image)
      }
    }
  }

  const hasSelection = selectedIndices.value.size > 0
  const menuItems: MenuItemDef[] = [
    { label: '刷新目录', icon: RefreshCw, action: () => { void loadDirectory() } },
  ]

  if (hasSelection) {
    menuItems.push(
      { label: '修改 EXIF 信息', icon: FileEdit, action: openExifDialog },
      { label: '转换为 HDR', icon: Sparkles, action: openHdrDialog },
    )
  }

  if (hasSelection || appState.state.currentImage) {
    menuItems.push({
      label: '删除',
      icon: Trash2,
      shortcut: 'Del',
      danger: true,
      dividerBefore: true,
      action: requestDelete,
    })
  }

  showMenu(e, menuItems)
}

function requestDelete() {
  emit('delete-requested')
}

function selectedImages(): ImageGroup[] {
  const list: ImageGroup[] = []
  for (const index of selectedIndices.value) {
    const entry = entries.value[index]
    if (entry?.kind === 'image') list.push(entry.image)
  }
  return list
}

/// HDR 转换的源文件：优先取组内 TIF/BMP；没有时传组内其他文件，
/// 让后端把它统计为「不支持」，保证弹窗里的总数与选中照片数一致。
function hdrSourcePath(image: ImageGroup): string | null {
  if (image.rawPath && HDR_CONVERTIBLE_RE.test(image.rawPath)) return image.rawPath
  return image.rawPath ?? image.jpgPath ?? null
}

function baseNameOfPath(path: string): string {
  const name = path.split(/[/\\]/).pop() ?? path
  const dot = name.lastIndexOf('.')
  return dot > 0 ? name.slice(0, dot) : name
}

function fileNameOfPath(path: string): string {
  return path.split(/[/\\]/).pop() ?? path
}

function openExifDialog() {
  if (selectedIndices.value.size === 0) return
  exifDialogVisible.value = true
}

function closeExifDialog() {
  exifDialogVisible.value = false
  if (exifDialogRef.value) {
    exifDialogRef.value.reset()
  }
}

/// 0.3.4：EXIF 弹窗确认后立即关闭，由后台批量任务写入并显示进度条。
async function handleExifConfirm(fields: ExifWriteRequest) {
  const selected = selectedImages()
  const filePaths: string[] = []
  const pathToImage = new Map<string, ImageGroup>()
  selected.forEach(img => {
    const paths = img.allPaths?.length
      ? img.allPaths
      : [img.jpgPath, img.rawPath].filter((p): p is string => !!p)
    for (const p of paths) {
      filePaths.push(p)
      pathToImage.set(p, img)
    }
  })

  closeExifDialog()
  if (filePaths.length === 0) {
    console.error('No valid file paths found')
    return
  }

  const taskId = appState.startTask('exif', '修改 EXIF 信息', filePaths.length)

  try {
    const results = await invoke<ExifWriteResult[]>('write_exif_fields_batch', {
      taskId,
      filePaths,
      fields,
    })
    const failed = results.filter(result => !result.success)
    const errorDetails = failed
      .slice(0, 6)
      .map(result => `${fileNameOfPath(result.filePath)}: ${result.error ?? '未知错误'}`)
    appState.finishTask(taskId, failed.length, errorDetails)

    // 直接使用后端随结果回传的 exifInfo 更新缓存，省去 N 次串行 read_exif IPC
    for (const result of results) {
      if (!result.success || !result.exifInfo) continue
      const img = pathToImage.get(result.filePath)
      if (!img) continue
      const primaryPath = img.jpgPath || img.rawPath
      if (result.filePath === primaryPath || !img.exifInfo) {
        img.exifInfo = result.exifInfo
      }
    }
  } catch (e) {
    console.error('Failed to write EXIF info:', e)
    appState.finishTask(taskId, filePaths.length, [String(e)])
  }
}

// ── 转换为 HDR（0.3.4）──────────────────────────────────────────────────────

async function openHdrDialog() {
  const paths = selectedImages()
    .map(hdrSourcePath)
    .filter((path): path is string => !!path)
  if (paths.length === 0) return

  hdrDialogVisible.value = true
  hdrPlan.value = null
  hdrPlanLoading.value = true
  const token = ++hdrPlanToken

  try {
    const plan = await invoke<HdrPlan>('plan_hdr_conversion', { filePaths: paths })
    if (token === hdrPlanToken && hdrDialogVisible.value) {
      hdrPlan.value = plan
    }
  } catch (e) {
    console.error('Failed to plan HDR conversion:', e)
    if (token === hdrPlanToken) {
      closeHdrDialog()
      appState.pushNotice('error', '检查所选照片失败', String(e))
    }
  } finally {
    if (token === hdrPlanToken) {
      hdrPlanLoading.value = false
    }
  }
}

function closeHdrDialog() {
  hdrPlanToken += 1
  hdrDialogVisible.value = false
  hdrPlan.value = null
  hdrPlanLoading.value = false
}

/// 确认转换：弹窗立即关闭，后台任务通过 task-progress 事件驱动右下角进度浮层。
async function handleHdrConfirm() {
  const paths = selectedImages()
    .map(hdrSourcePath)
    .filter((path): path is string => !!path && HDR_CONVERTIBLE_RE.test(path))

  // 记录任务开始时所在目录：转换期间用户切目录后不再回填旧目录的图片组。
  const folderAtStart = props.selectedFolder
  closeHdrDialog()
  if (paths.length === 0) return

  const taskId = appState.startTask('hdr', '转换为 HDR', paths.length)

  try {
    const results = await invoke<HdrConvertResult[]>('convert_hdr_batch', {
      taskId,
      filePaths: paths,
    })

    if (props.selectedFolder === folderAtStart) {
      applyHdrResults(results)
    }

    const failed = results.filter(result => !result.success)
    const errorDetails = failed
      .slice(0, 6)
      .map(result => `${fileNameOfPath(result.inputPath)}: ${result.error ?? '未知错误'}`)
    appState.finishTask(taskId, failed.length, errorDetails)
  } catch (e) {
    console.error('Failed to convert to HDR:', e)
    appState.finishTask(taskId, paths.length, [String(e)])
  }
}

/// 转换完成后就地更新图片组：新 JPG 成为组内 jpgPath 并标记 HDR，并刷新该图缩略图版本。
function applyHdrResults(results: HdrConvertResult[]) {
  const now = Date.now()
  for (const result of results) {
    if (!result.success || !result.outputPath) continue
    const image = imageIndex.get(baseNameOfPath(result.inputPath))
    if (!image) continue
    image.jpgPath = result.outputPath
    image.isHdr = true
    if (!image.allPaths) image.allPaths = []
    if (!image.allPaths.includes(result.outputPath)) {
      image.allPaths.push(result.outputPath)
    }
    image.fileCount = image.allPaths.length
    image.modifiedTime = String(now)
    thumbRevisions.value[image.baseName] = now
  }
}

function navigateImage(direction: number) {
  if (entries.value.length === 0) return
  // 首次按方向键且未选中任何图片时，默认落到第一张照片
  let newIndex = selectedIndex.value < 0
    ? (direction > 0 ? 0 : entries.value.length - 1)
    : selectedIndex.value + direction
  while (
    newIndex >= 0 &&
    newIndex < entries.value.length &&
    entries.value[newIndex].kind !== 'image'
  ) {
    newIndex += direction
  }
  if (newIndex < 0 || newIndex >= entries.value.length) return
  const entry = entries.value[newIndex]
  selectedIndex.value = newIndex
  lastAnchorIndex.value = newIndex
  selectedIndices.value = new Set([newIndex])
  if (entry.kind === 'image') emit('image-selected', entry.image)
  nextTick(() => ensureIndexVisible(newIndex))
}

function navigateGridVertical(deltaRow: -1 | 1) {
  if (props.mode !== 'grid' || entries.value.length === 0) return
  const cols = itemsPerRow.value
  if (cols <= 0) return
  if (selectedIndex.value < 0) {
    navigateImage(1)
    return
  }
  let target = selectedIndex.value + deltaRow * cols
  if (target < 0 || target >= entries.value.length) return
  // 如果落到文件夹行，按同方向寻找最近的图片
  if (entries.value[target].kind !== 'image') {
    const step = deltaRow > 0 ? 1 : -1
    while (target >= 0 && target < entries.value.length && entries.value[target].kind !== 'image') {
      target += step
    }
    if (target < 0 || target >= entries.value.length) return
  }
  const entry = entries.value[target]
  if (entry.kind !== 'image') return
  selectedIndex.value = target
  lastAnchorIndex.value = target
  selectedIndices.value = new Set([target])
  emit('image-selected', entry.image)
  ensureIndexVisible(target)
}

function canNavigate(direction: -1 | 1): boolean {
  if (selectedIndex.value < 0) return false
  let probe = selectedIndex.value + direction
  while (probe >= 0 && probe < entries.value.length) {
    if (entries.value[probe].kind === 'image') return true
    probe += direction
  }
  return false
}

function openSelectedImage() {
  if (selectedIndex.value < 0 || selectedIndex.value >= entries.value.length) return
  const entry = entries.value[selectedIndex.value]
  if (entry?.kind === 'image') {
    emit('image-dblclick', entry.image)
  }
}

// 大图胶片条副格式缩略图预热：静默预加载当前与前后 ±2 组的多文件 RAW/TIF 缩略图，
// 避免切到多文件照片展开右侧小图时冷解码等待
const warmedThumbUrls = new Set<string>()
let prefetchedThumbImages: HTMLImageElement[] = []

function prewarmAdjacentVariantThumbs() {
  if (props.mode !== 'strip' || selectedIndex.value < 0) return

  const urlsToWarm: string[] = []
  const collectVariants = (entryIndex: number) => {
    const entry = entries.value[entryIndex]
    if (!entry || entry.kind !== 'image') return
    const ordered = getOrderedGroupPaths(entry.image)
    if (ordered.length <= 1) return
    const rev = thumbRevisions.value[entry.image.baseName] ?? entry.image.modifiedTime
    for (let k = 1; k < ordered.length; k++) {
      const url = buildThumbnailUrl(ordered[k], rev)
      if (url && !warmedThumbUrls.has(url)) {
        urlsToWarm.push(url)
      }
    }
  }

  // 当前组优先，随后按距离顺序预热前后各 2 组图片
  collectVariants(selectedIndex.value)
  for (const dir of [1, -1]) {
    let found = 0
    let probe = selectedIndex.value + dir
    while (probe >= 0 && probe < entries.value.length && found < 2) {
      if (entries.value[probe].kind === 'image') {
        collectVariants(probe)
        found += 1
      }
      probe += dir
    }
  }

  if (urlsToWarm.length === 0) return

  for (const url of urlsToWarm) {
    warmedThumbUrls.add(url)
    const img = new window.Image()
    img.decoding = 'async'
    img.src = url
    prefetchedThumbImages.push(img)
  }
  // 限制常驻引用上限，避免大图库长时间浏览累积无用 Image 实例
  if (prefetchedThumbImages.length > 24) {
    prefetchedThumbImages = prefetchedThumbImages.slice(-24)
  }
}

watch(
  [() => props.mode, selectedIndex],
  () => {
    if (props.mode === 'strip') {
      prewarmAdjacentVariantThumbs()
    }
  },
  { immediate: true },
)

watch(() => props.selectedFolder, () => {
  warmedThumbUrls.clear()
  prefetchedThumbImages = []
})

// 确保指定条目索引的缩略图（含胶片条中向右展开的同组全部文件）在可视区域内
function ensureIndexVisible(index: number, instant = false) {
  if (props.mode === 'strip') {
    const el = stripScrollerRef.value?.$el as HTMLElement | undefined
    if (!el) return
    const range = getStripRangeForEntry(index)
    const startIdx = range?.start ?? index
    const endIdx = range?.end ?? index
    const itemLeft = startIdx * stripItemWidth
    const itemRight = (endIdx + 1) * stripItemWidth
    let targetLeft: number | null = null
    if (itemLeft < el.scrollLeft) {
      targetLeft = itemLeft
    } else if (itemRight > el.scrollLeft + el.clientWidth) {
      targetLeft = Math.max(0, itemRight - el.clientWidth)
    }
    if (targetLeft !== null) {
      const dist = Math.abs(targetLeft - el.scrollLeft)
      if (instant || dist > el.clientWidth * 1.5) {
        el.scrollLeft = targetLeft
      } else {
        el.scrollTo({ left: targetLeft, behavior: 'smooth' })
      }
    }
  } else {
    const el = gridScrollerRef.value?.$el as HTMLElement | undefined
    if (!el) return
    const rowIndex = Math.floor(index / itemsPerRow.value)
    const itemTop = rowIndex * rowHeight.value
    const itemBottom = itemTop + rowHeight.value
    if (itemTop < el.scrollTop) {
      el.scrollTop = itemTop
    } else if (itemBottom > el.scrollTop + el.clientHeight) {
      el.scrollTop = itemBottom - el.clientHeight
    }
  }
}

watch(() => props.selectedFolder, loadDirectory)

// 模式切换后恢复滚动位置到选中的图片
const gridScrollerRef = ref<{ scrollToItem: (index: number) => void; $el: HTMLElement } | null>(null)
const stripScrollerRef = ref<{ scrollToItem: (index: number) => void; $el: HTMLElement } | null>(null)

watch(() => props.mode, (newMode) => {
  if (selectedIndex.value >= 0) {
    nextTick(() => {
      if (newMode === 'grid' && gridScrollerRef.value) {
        const rowIndex = Math.floor(selectedIndex.value / itemsPerRow.value)
        gridScrollerRef.value.scrollToItem(rowIndex)
      } else if (newMode === 'strip' && stripScrollerRef.value) {
        const range = getStripRangeForEntry(selectedIndex.value)
        stripScrollerRef.value.scrollToItem(range?.start ?? selectedIndex.value)
        nextTick(() => ensureIndexVisible(selectedIndex.value, true))
      }
    })
  }
})

// 监听容器宽度变化。
// 网格行宽实际等于滚动器的 clientWidth（已扣掉垂直滚动条），
// 用外层 offsetWidth 会把滚动条那 ~15px 算进可用宽度，导致最后一张卡片溢出。
const browserEl = ref<HTMLElement | null>(null)
let resizeObserver: ResizeObserver | null = null
let resizeRafId: number | null = null

function measureGridWidth() {
  if (props.mode !== 'grid') return
  const scrollerEl = gridScrollerRef.value?.$el as HTMLElement | undefined
  const width = scrollerEl?.clientWidth ?? browserEl.value?.clientWidth ?? 0
  if (width > 0 && width !== containerWidth.value) {
    containerWidth.value = width
  }
}

function scheduleMeasureGridWidth() {
  if (props.mode !== 'grid' || resizeRafId !== null) return
  resizeRafId = window.requestAnimationFrame(() => {
    resizeRafId = null
    measureGridWidth()
  })
}

// 目录内容 / 模式切换会决定滚动条是否出现，DOM 稳定后重新量一次
watch([() => props.mode, () => entries.value.length], () => {
  nextTick(measureGridWidth)
})

// RecycleScroller 只 watch items / sizes，不会监听 item-size 变化。
// 列数不变但窗口变宽时行高会变，必须手动刷新虚拟滚动的行位置，
// 否则 transform 仍按旧行高计算，行与行之间会出现空隙或重叠。
watch(rowHeight, () => {
  nextTick(() => {
    const scroller = gridScrollerRef.value as unknown as {
      updateVisibleItems?: (checkItem: boolean) => void
    } | null
    scroller?.updateVisibleItems?.(true)
  })
})

// 拖拽框选：记录按下时已有选区（Ctrl 加选时以快照为基准，避免缩小框选时残留）
let baseDragSelection = new Set<number>()

function onMouseDown(e: MouseEvent) {
  if (props.mode !== 'grid') return
  if (e.button !== 0) return
  const target = e.target as HTMLElement
  if (target.closest('.image-thumbnail') || target.closest('.folder-thumbnail')) return

  const container = browserEl.value
  if (!container) return
  const rect = container.getBoundingClientRect()
  const x = e.clientX - rect.left
  const y = e.clientY - rect.top + (gridScrollerRef.value?.$el?.scrollTop ?? 0)

  isDragging.value = false
  baseDragSelection = e.ctrlKey || e.metaKey ? new Set(selectedIndices.value) : new Set()
  dragRect.value = { startX: x, startY: y, currentX: x, currentY: y }

  window.addEventListener('mousemove', onMouseMove)
  window.addEventListener('mouseup', onMouseUp)
}

// 拖拽框选：鼠标移动
function onMouseMove(e: MouseEvent) {
  if (!dragRect.value) return
  const container = browserEl.value
  if (!container) return
  const rect = container.getBoundingClientRect()
  const x = e.clientX - rect.left
  const y = e.clientY - rect.top + (gridScrollerRef.value?.$el?.scrollTop ?? 0)
  dragRect.value.currentX = x
  dragRect.value.currentY = y

  const dx = Math.abs(dragRect.value.currentX - dragRect.value.startX)
  const dy = Math.abs(dragRect.value.currentY - dragRect.value.startY)
  if (dx > 4 || dy > 4) {
    isDragging.value = true
  }

  if (isDragging.value) {
    updateDragSelection(e)
  }
}

// 拖拽框选：纯数学坐标计算命中单元格（零 DOM 查询、零回流、支持跨虚拟滚动范围框选）
function updateDragSelection(e: MouseEvent) {
  if (!dragRect.value) return

  const cols = itemsPerRow.value
  const total = entries.value.length
  if (cols <= 0 || total === 0) return

  const width = containerWidth.value || browserEl.value?.clientWidth || 0
  if (width <= 0) return

  const selLeft = Math.min(dragRect.value.startX, dragRect.value.currentX)
  const selTop = Math.min(dragRect.value.startY, dragRect.value.currentY)
  const selRight = Math.max(dragRect.value.startX, dragRect.value.currentX)
  const selBottom = Math.max(dragRect.value.startY, dragRect.value.currentY)

  const usableWidth = width - GRID_PADDING * 2
  const colWidth = (usableWidth - (cols - 1) * GRID_GAP) / cols
  const colStride = colWidth + GRID_GAP
  const rHeight = rowHeight.value
  const cardHeight = rHeight - GRID_GAP
  const topOffset = GRID_PADDING
  const totalRows = Math.ceil(total / cols)

  const minRow = Math.max(0, Math.floor((selTop - topOffset) / rHeight))
  const maxRow = Math.min(totalRows - 1, Math.floor((selBottom - topOffset) / rHeight))
  const minCol = Math.max(0, Math.floor((selLeft - GRID_PADDING) / colStride))
  const maxCol = Math.min(cols - 1, Math.floor((selRight - GRID_PADDING) / colStride))

  const nextSelected = e.ctrlKey || e.metaKey ? new Set(baseDragSelection) : new Set<number>()

  for (let row = minRow; row <= maxRow; row++) {
    const cellTop = topOffset + row * rHeight
    const cellBottom = cellTop + cardHeight
    if (cellBottom <= selTop || cellTop >= selBottom) continue

    for (let col = minCol; col <= maxCol; col++) {
      const idx = row * cols + col
      if (idx >= total) break
      const entry = entries.value[idx]
      if (!entry || entry.kind !== 'image') continue

      const cellLeft = GRID_PADDING + col * colStride
      const cellRight = cellLeft + colWidth
      if (cellRight > selLeft && cellLeft < selRight) {
        nextSelected.add(idx)
      }
    }
  }

  selectedIndices.value = nextSelected
}

// 拖拽框选：鼠标释放
function onMouseUp(e: MouseEvent) {
  window.removeEventListener('mousemove', onMouseMove)
  window.removeEventListener('mouseup', onMouseUp)

  if (isDragging.value) {
    updateDragSelection(e)
    if (selectedIndices.value.size > 0) {
      const firstIndex = Math.min(...selectedIndices.value)
      selectedIndex.value = firstIndex
      const entry = entries.value[firstIndex]
      if (entry?.kind === 'image') emit('image-selected', entry.image)
    }
  }

  isDragging.value = false
  dragRect.value = null
}

// Ctrl+A / Cmd+A 全选（弹窗打开或聚焦输入框时不拦截）
function onKeyDown(e: KeyboardEvent) {
  if (appState.hasOpenModal()) return
  const target = e.target as HTMLElement | null
  if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.tagName === 'SELECT' || target.isContentEditable)) {
    return
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
    // 全选只选图片，文件夹不参与 EXIF / 删除等操作
    const imageIndices = entries.value.flatMap((entry, i) =>
      entry.kind === 'image' ? [i] : [],
    )
    if (imageIndices.length === 0) return
    e.preventDefault()
    selectedIndices.value = new Set(imageIndices)
    selectedIndex.value = imageIndices[0]
    lastAnchorIndex.value = imageIndices[0]
    const first = entries.value[imageIndices[0]]
    if (first.kind === 'image') emit('image-selected', first.image)
  }
}

onMounted(() => {
  if (browserEl.value) {
    measureGridWidth()
    resizeObserver = new ResizeObserver(() => scheduleMeasureGridWidth())
    resizeObserver.observe(browserEl.value)
  }
  window.addEventListener('keydown', onKeyDown)
})

onUnmounted(() => {
  warmedThumbUrls.clear()
  prefetchedThumbImages = []
  if (exifDialogVisible.value) appState.setModalOpen(false)
  if (hdrDialogVisible.value) appState.setModalOpen(false)
  if (resizeRafId !== null) window.cancelAnimationFrame(resizeRafId)
  if (resizeObserver) {
    resizeObserver.disconnect()
  }
  window.removeEventListener('mousemove', onMouseMove)
  window.removeEventListener('mouseup', onMouseUp)
  window.removeEventListener('keydown', onKeyDown)
})

function setImageRatingLocal(image: ImageGroup, rating: number) {
  const target = imageIndex.get(image.baseName) ?? image
  if (target.exifInfo) {
    target.exifInfo.rating = rating
  } else {
    target.exifInfo = {
      datetime: null,
      gpsLatitude: null,
      gpsLongitude: null,
      cameraMake: null,
      cameraModel: null,
      lensModel: null,
      focalLength: null,
      shutterSpeed: null,
      aperture: null,
      iso: null,
      rating,
      imageWidth: null,
      imageHeight: null,
      orientation: null,
      fileCreatedTime: null,
    }
  }
}

// 更新当前选中图片的评分（兼容单张调用）
function updateImageRating(rating: number) {
  if (selectedIndex.value < 0 || selectedIndex.value >= entries.value.length) return
  const entry = entries.value[selectedIndex.value]
  if (!entry || entry.kind !== 'image') return
  setImageRatingLocal(entry.image, rating)
}

const JPG_EXT_RE = /\.(jpg|jpeg|png)$/i
const JPEG_ONLY_RE = /\.(jpg|jpeg)$/i
const RAW_EXT_RE = /\.(raf|tif|tiff|bmp|dng|fff|3f)$/i

/// 编辑参数保存/重置后即时同步图片组的 `editedPaths`，零刷新更新网格“已编辑”徽标
function setFileEditedLocal(filePath: string, isEdited: boolean) {
  const lower = filePath.toLowerCase()
  for (const img of rawImages.value) {
    const matches = (img.allPaths ?? []).some(p => p.toLowerCase() === lower)
    if (!matches) continue
    const cur = img.editedPaths ? [...img.editedPaths] : []
    const idx = cur.findIndex(p => p.toLowerCase() === lower)
    if (isEdited && idx === -1) {
      cur.push(filePath)
      img.editedPaths = cur
    } else if (!isEdited && idx >= 0) {
      cur.splice(idx, 1)
      img.editedPaths = cur
    }
    break
  }
}

// 前端直接移除已删除的文件路径并同步更新 allPaths / jpgPath / rawPath / fileCount
function removeImages(paths: string[]) {
  const pathSet = new Set(paths)
  const currentBaseName = appState.state.currentImage?.baseName ?? null
  let currentRemoved = false

  const newRawImages = rawImages.value.filter(img => {
    const existing = img.allPaths?.length
      ? img.allPaths
      : [img.jpgPath, img.rawPath].filter((p): p is string => !!p)
    const remaining = existing.filter(p => !pathSet.has(p))
    if (remaining.length === existing.length) return true

    if (remaining.length === 0) {
      if (img.baseName === currentBaseName) currentRemoved = true
      delete thumbRevisions.value[img.baseName]
      return false
    }

    img.allPaths = remaining
    img.fileCount = remaining.length
    const jpgCandidates = remaining.filter(p => JPG_EXT_RE.test(p))
    img.jpgPath = jpgCandidates.find(p => JPEG_ONLY_RE.test(p)) ?? jpgCandidates[0] ?? null
    img.rawPath = remaining.find(p => RAW_EXT_RE.test(p)) ?? null
    if (!img.jpgPath) img.isHdr = false
    thumbRevisions.value[img.baseName] = Date.now()
    return true
  })

  rawImages.value = newRawImages
  rebuildImageIndex()

  selectedIndices.value.clear()
  selectedIndex.value = -1

  if (currentRemoved) {
    appState.setCurrentImage(null)
  } else if (
    appState.state.currentImage &&
    appState.state.currentFilePath &&
    pathSet.has(appState.state.currentFilePath)
  ) {
    const remainingPaths = getOrderedGroupPaths(appState.state.currentImage)
    appState.setCurrentFilePath(remainingPaths[0] ?? null)
  }
}

/// 获取当前组内其余格式文件 + 前后相邻图片的完整 photo:// URL（与 ImageViewer 加载 URL 严格一致，命中浏览器内存缓存）
function getAdjacentPhotoUrls(activeFilePath: string | null): string[] {
  const idx = selectedIndex.value
  if (idx < 0) return []
  const result: string[] = []

  const cur = entries.value[idx]
  if (cur?.kind === 'image') {
    for (const p of getOrderedGroupPaths(cur.image)) {
      if (p === activeFilePath) continue
      const url = buildPhotoUrl(p, cur.image.modifiedTime)
      if (url) result.push(url)
    }
  }

  for (const step of [1, -1]) {
    let probe = idx + step
    while (probe >= 0 && probe < entries.value.length) {
      const entry = entries.value[probe]
      if (entry.kind === 'image') {
        const ordered = getOrderedGroupPaths(entry.image)
        const p = entry.image.jpgPath || ordered[0] || entry.image.rawPath
        const url = buildPhotoUrl(p, entry.image.modifiedTime)
        if (url) result.push(url)
        break
      }
      probe += step
    }
  }
  return result
}

/// 返回单图态按优先级排序的相邻预热文件路径：下一张 (+1) → 上一张 (-1) → 同组其他格式（供 GPU 显存滑动池预热）。
function getAdjacentPhotoPaths(activeFilePath: string | null): string[] {
  const idx = selectedIndex.value
  if (idx < 0) return []
  const result: string[] = []
  const pushUnique = (p: string | null | undefined) => {
    if (!p || p === activeFilePath || result.includes(p)) return
    result.push(p)
  }

  for (const step of [1, -1]) {
    let probe = idx + step
    while (probe >= 0 && probe < entries.value.length) {
      const entry = entries.value[probe]
      if (entry.kind === 'image') {
        const ordered = getOrderedGroupPaths(entry.image)
        pushUnique(entry.image.jpgPath || ordered[0] || entry.image.rawPath || null)
        break
      }
      probe += step
    }
  }

  const cur = entries.value[idx]
  if (cur?.kind === 'image') {
    for (const p of getOrderedGroupPaths(cur.image)) {
      pushUnique(p)
    }
  }

  return result.slice(0, 3)
}

/// 返回当前选中项相邻下一张图片的主文件路径（供兼容调用）。
function getNextPhotoPath(): string | null {
  const idx = selectedIndex.value
  if (idx < 0) return null
  for (let probe = idx + 1; probe < entries.value.length; probe++) {
    const entry = entries.value[probe]
    if (entry.kind === 'image') {
      const ordered = getOrderedGroupPaths(entry.image)
      return entry.image.jpgPath || ordered[0] || entry.image.rawPath || null
    }
  }
  return null
}

// Strip 模式：将纵向滚轮转换为横向滚动
function onStripWheel(e: WheelEvent) {
  const el = stripScrollerRef.value?.$el as HTMLElement | undefined
  if (!el) return
  el.scrollLeft += e.deltaY || e.deltaX
}

defineExpose({
  navigateImage,
  navigateGridVertical,
  canNavigate,
  openSelectedImage,
  requestDelete,
  selectedIndices,
  selectedImages,
  getAdjacentPhotoUrls,
  getAdjacentPhotoPaths,
  getNextPhotoPath,
  images,
  updateImageRating,
  setImageRatingLocal,
  setFileEditedLocal,
  removeImages,
  reload: loadDirectory,
})
</script>

<template>
  <div
    ref="browserEl"
    class="image-browser"
    :style="gridStyle"
    @contextmenu.prevent="onContextMenu"
    @mousedown="onMouseDown"
  >
    <!-- 空状态：未打开目录 -->
    <div v-if="!selectedFolder" class="browser-empty-state">
      <div class="empty-icon">
        <FolderOpen class="h-12 w-12 opacity-40" aria-hidden="true" />
      </div>
      <p class="empty-title">未打开目录</p>
      <p class="empty-desc">点击左上角的文件夹按钮，选择一个图库文件夹开始浏览</p>
      <button type="button" class="open-folder-btn" @click="emit('open-folder-requested')">
        <FolderOpen class="h-4 w-4" aria-hidden="true" />
        打开目录
      </button>
    </div>
    <div v-else-if="loading" class="browser-loading">
      <RefreshCw class="h-8 w-8 animate-spin" aria-hidden="true" />
      <span>加载目录中…</span>
    </div>
    <div v-else-if="entries.length === 0" class="browser-empty-state">
      <div class="empty-icon">
        <Image class="h-12 w-12 opacity-40" aria-hidden="true" />
      </div>
      <p class="empty-title">空目录</p>
      <p class="empty-desc">此目录中没有子文件夹或支持的图像文件</p>
    </div>

    <!-- Grid 模式：大图标网格，垂直滚动 -->
    <RecycleScroller
      v-else-if="mode === 'grid'"
      ref="gridScrollerRef"
      class="scroller"
      :items="imageRows"
      :item-size="rowHeight"
      key-field="index"
      direction="vertical"
      v-slot="{ item }"
    >
      <div class="thumbnail-row" :style="rowStyle" role="row">
        <template v-for="cell in item.cells" :key="cell.key">
          <FolderThumbnail
            v-if="cell.kind === 'folder' && cell.folder"
            :folder="cell.folder"
            :thumbnail-url="getFolderThumbUrl(cell.folder)"
            size="large"
            @dblclick="() => onImageDblClick(cell.globalIndex)"
          />
          <ImageThumbnail
            v-else-if="cell.image"
            :image="cell.image"
            :thumbnail-url="getImageThumbUrl(cell.image)"
            :selected="selectedIndices.has(cell.globalIndex)"
            :data-index="cell.globalIndex"
            size="large"
            @click="(e: MouseEvent) => onImageClick(cell.globalIndex, e)"
            @dblclick="() => onImageDblClick(cell.globalIndex)"
          />
        </template>
      </div>
    </RecycleScroller>

    <!-- Strip 模式：横向紧凑胶片条（选中多文件组时原地向右展开同组各文件） -->
    <RecycleScroller
      v-else
      ref="stripScrollerRef"
      class="strip-scroller"
      :items="stripItems"
      :item-size="stripItemWidth"
      :buffer="400"
      key-field="key"
      direction="horizontal"
      v-slot="{ item }"
      @wheel.prevent="onStripWheel"
    >
      <FolderThumbnail
        v-if="item.kind === 'folder' && item.folder"
        :folder="item.folder"
        :thumbnail-url="getFolderThumbUrl(item.folder)"
        size="normal"
        @dblclick="() => onImageDblClick(item.globalIndex)"
      />
      <ImageThumbnail
        v-else-if="item.image"
        :image="item.image"
        :thumbnail-url="getStripThumbUrl(item)"
        :selected="isStripItemSelected(item)"
        :data-index="item.globalIndex"
        :variant-label="item.variantLabel"
        :variant-title="item.variantTitle"
        :group-pos="item.groupPos"
        :stacked-hint="item.stackedHint"
        size="normal"
        @click="(e: MouseEvent) => onStripItemClick(item, e)"
        @dblclick="() => onImageDblClick(item.globalIndex)"
      />
    </RecycleScroller>

    <!-- 拖拽选择框 -->
    <div
      v-if="isDragging && dragSelectionRect"
      class="drag-selection-box"
      :style="{
        left: dragSelectionRect.left + 'px',
        top: (dragSelectionRect.top - (gridScrollerRef?.$el?.scrollTop ?? 0)) + 'px',
        width: dragSelectionRect.width + 'px',
        height: dragSelectionRect.height + 'px',
      }"
    />

    <ContextMenu
      :visible="menuState.visible"
      :x="menuState.x"
      :y="menuState.y"
      :items="menuState.items"
      @close="hideMenu"
    />
    <ExifDialog
      ref="exifDialogRef"
      :visible="exifDialogVisible"
      :selected-images="selectedImages()"
      @confirm="handleExifConfirm"
      @cancel="closeExifDialog"
    />
    <HdrConvertDialog
      :visible="hdrDialogVisible"
      :plan="hdrPlan"
      :loading="hdrPlanLoading"
      @confirm="handleHdrConfirm"
      @cancel="closeHdrDialog"
    />
  </div>
</template>

<style scoped>
.image-browser {
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  position: relative;
}

/* 空状态 */
.browser-empty-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  height: 100%;
  padding: var(--spacing-xl);
  text-align: center;
}

.empty-icon {
  margin-bottom: var(--spacing-md);
  color: var(--muted-foreground);
}

.empty-title {
  font-size: var(--font-size-lg);
  font-weight: 600;
  color: var(--foreground);
  margin-bottom: var(--spacing-xs);
}

.empty-desc {
  font-size: var(--font-size-sm);
  color: var(--muted-foreground);
}

.browser-loading {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: var(--spacing-md);
  height: 100%;
  color: var(--muted-foreground);
  font-size: var(--font-size-sm);
}

/* 空状态里的「打开目录」按钮 */
.open-folder-btn {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  margin-top: var(--spacing-md);
  height: 36px;
  padding: 0 18px;
  border: 1px solid var(--border-strong);
  border-radius: 7px;
  background: var(--surface-subtle);
  color: var(--foreground);
  font-size: 13px;
  font-weight: var(--font-weight-medium);
  cursor: pointer;
  transition: background-color var(--transition-fast), border-color var(--transition-fast), transform var(--transition-fast);
}

.open-folder-btn:hover {
  background: var(--surface-hover);
}

.open-folder-btn:active {
  background: var(--surface-active);
  transform: scale(0.97);
}

/* Grid 模式滚动器：用 flex 分配剩余高度而不是写死 100% */
.scroller {
  flex: 1 1 0;
  min-height: 0;
}

.scroller :deep(.vue-recycle-scroller__item-wrapper) {
  padding: 16px 0;
}

/* 等宽列：列数由 gridMetrics 计算，满行左右对称留白 16px */
.thumbnail-row {
  display: grid;
  gap: 14px;
  padding: 0 16px;
  margin-bottom: 14px;
  width: 100%;
}

/* Strip 模式：横向紧凑暗房胶片条，滚动条常态隐形、悬停柔显 */
.strip-scroller {
  flex: 1 1 0;
  min-height: 0;
  background: var(--surface-chrome);
}

.strip-scroller::-webkit-scrollbar {
  height: 5px;
}

.strip-scroller::-webkit-scrollbar-thumb {
  background: transparent;
}

.strip-scroller:hover::-webkit-scrollbar-thumb {
  background: var(--scrollbar-thumb);
}

.strip-scroller:hover::-webkit-scrollbar-thumb:hover {
  background: var(--scrollbar-thumb-hover);
}

.strip-scroller :deep(.vue-recycle-scroller__item-wrapper) {
  padding: 0;
}

.strip-scroller :deep(.vue-recycle-scroller__item-view) {
  display: flex;
  align-items: center;
}

/* 拖拽选择框 */
.drag-selection-box {
  position: absolute;
  pointer-events: none;
  border: 1.5px solid var(--selection-accent);
  background: var(--selection-soft);
  border-radius: 5px;
  z-index: 100;
}
</style>
