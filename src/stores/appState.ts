import { reactive } from 'vue'
import type { GroupByMode, ImageGroup, SortField, SortOrder } from '../types/image'
import type { AppNotice, NoticeLevel, TaskKind, TaskProgress } from '../types/task'

const GROUP_BY_STORAGE_KEY = 'myphoto:group-by:v1'

function loadInitialGroupBy(): GroupByMode {
  try {
    const raw = window.localStorage.getItem(GROUP_BY_STORAGE_KEY)
    if (raw === 'none' || raw === 'date' || raw === 'focal') return raw
  } catch {
    // 忽略存储读取异常
  }
  return 'none'
}

interface ConfirmDialogState {
  visible: boolean
  title: string
  message: string
  options: { label: string; value: string }[]
  onConfirm: (value: string) => void | Promise<void>
  onCancel?: () => void | Promise<void>
}

export type ViewMode = 'browse' | 'view'

/// 右侧功能轨对应的面板 ID：照片信息（I）与胶片调色（E）。
export type RightPanelId = 'info' | 'edit'

interface DirectoryStats {
  folderCount: number
  imageCount: number
  selectedCount: number
}

interface AppState {
  rootPath: string | null
  selectedFolder: string | null
  currentImage: ImageGroup | null
  /// 当前大图模式实际展示的文件路径（支持同组 JPG / PNG / TIF / DNG / RAF / BMP 任意多文件切换）
  currentFilePath: string | null
  sortField: SortField
  sortOrder: SortOrder
  groupBy: GroupByMode
  viewMode: ViewMode
  exifLoading: boolean
  /// 当前展开的右侧面板；null 表示收起
  activeRightPanel: RightPanelId | null
  /// 当前活跃模态框计数（用于全局快捷键防穿透）
  openModalCount: number
  stats: DirectoryStats
  confirmDialog: ConfirmDialogState
  tasks: TaskProgress[]
  notices: AppNotice[]
}

const EXT_PRIORITY: Record<string, number> = {
  jpg: 0,
  jpeg: 1,
  png: 2,
  tif: 3,
  tiff: 4,
  fff: 5,
  '3f': 5,
  dng: 6,
  raf: 7,
  bmp: 8,
}

/// 按主展示优先级返回图片组内的全部文件路径（JPG/PNG 在前，RAW/TIF/BMP 在后）
export function getOrderedGroupPaths(image: ImageGroup): string[] {
  const raw = image.allPaths?.length
    ? image.allPaths
    : [image.jpgPath, image.rawPath].filter((p): p is string => !!p)
  const deduped = Array.from(new Set(raw))
  return deduped.sort((a, b) => {
    const extA = a.split('.').pop()?.toLowerCase() ?? ''
    const extB = b.split('.').pop()?.toLowerCase() ?? ''
    const pa = EXT_PRIORITY[extA] ?? 99
    const pb = EXT_PRIORITY[extB] ?? 99
    if (pa !== pb) return pa - pb
    return a.localeCompare(b)
  })
}

export function formatExtLabel(path: string): string {
  const ext = path.split('.').pop()?.toUpperCase() ?? ''
  if (ext === 'JPEG') return 'JPG'
  if (ext === 'TIFF') return 'TIF'
  if (ext === 'FFF') return '3F'
  return ext || 'FILE'
}

const state = reactive<AppState>({
  rootPath: null,
  selectedFolder: null,
  currentImage: null,
  currentFilePath: null,
  sortField: 'name',
  sortOrder: 'asc',
  groupBy: loadInitialGroupBy(),
  viewMode: 'browse',
  exifLoading: false,
  activeRightPanel: null,
  openModalCount: 0,
  stats: {
    folderCount: 0,
    imageCount: 0,
    selectedCount: 0,
  },
  confirmDialog: {
    visible: false,
    title: '',
    message: '',
    options: [],
    onConfirm: () => {},
    onCancel: undefined,
  },
  tasks: [],
  notices: [],
})

let taskCounter = 0
let noticeCounter = 0

export function useAppState() {
  function setRootPath(path: string | null) {
    state.rootPath = path
  }

  function setSelectedFolder(path: string | null) {
    state.selectedFolder = path
  }

  function setCurrentImage(image: ImageGroup | null, preferredPath?: string | null) {
    state.currentImage = image
    if (!image) {
      state.currentFilePath = null
      return
    }
    const ordered = getOrderedGroupPaths(image)
    if (preferredPath && ordered.includes(preferredPath)) {
      state.currentFilePath = preferredPath
    } else {
      state.currentFilePath = image.jpgPath || ordered[0] || image.rawPath || null
    }
  }

  function setCurrentFilePath(path: string | null) {
    state.currentFilePath = path
  }

  function setSortField(field: SortField) {
    state.sortField = field
  }

  function setSortOrder(order: SortOrder) {
    state.sortOrder = order
  }

  function setGroupBy(mode: GroupByMode) {
    state.groupBy = mode
    try {
      window.localStorage.setItem(GROUP_BY_STORAGE_KEY, mode)
    } catch {
      // 忽略存储写入异常
    }
  }

  function setViewMode(mode: ViewMode) {
    state.viewMode = mode
  }

  function setExifLoading(loading: boolean) {
    state.exifLoading = loading
  }

  function setActiveRightPanel(panel: RightPanelId | null) {
    state.activeRightPanel = panel
  }

  function toggleRightPanel(panel: RightPanelId) {
    state.activeRightPanel = state.activeRightPanel === panel ? null : panel
  }

  function setDirectoryStats(patch: Partial<DirectoryStats>) {
    Object.assign(state.stats, patch)
  }

  function setModalOpen(isOpen: boolean) {
    state.openModalCount = Math.max(0, state.openModalCount + (isOpen ? 1 : -1))
  }

  function hasOpenModal(): boolean {
    return state.confirmDialog.visible || state.openModalCount > 0
  }

  function showConfirmDialog(
    title: string,
    message: string,
    options: { label: string; value: string }[],
    onConfirm: (value: string) => void | Promise<void>,
    onCancel?: () => void | Promise<void>,
  ) {
    state.confirmDialog = { visible: true, title, message, options, onConfirm, onCancel }
  }

  function hideConfirmDialog() {
    state.confirmDialog.visible = false
  }

  // ── 后台任务进度 ───────────────────────────────────────────────────────────

  function startTask(kind: TaskKind, title: string, total: number): string {
    const id = `${kind}-${Date.now()}-${++taskCounter}`
    state.tasks.push({
      id,
      kind,
      title,
      processed: 0,
      total: Math.max(total, 0),
      current: null,
      failed: 0,
      errorDetails: undefined,
      done: false,
    })
    return id
  }

  function updateTask(
    id: string,
    patch: Partial<Pick<TaskProgress, 'processed' | 'total' | 'current' | 'failed'>>,
  ) {
    const task = state.tasks.find(item => item.id === id)
    if (!task) return
    Object.assign(task, patch)
    if (task.processed > task.total) task.processed = task.total
  }

  function finishTask(id: string, failed?: number, errorDetails?: string[]) {
    const task = state.tasks.find(item => item.id === id)
    if (!task) return
    if (typeof failed === 'number') task.failed = failed
    if (errorDetails && errorDetails.length > 0) task.errorDetails = errorDetails
    task.processed = task.total
    task.current = null
    task.done = true
  }

  function removeTask(id: string) {
    state.tasks = state.tasks.filter(item => item.id !== id)
  }

  // ── 通知（替代原生 alert）─────────────────────────────────────────────────

  function pushNotice(level: NoticeLevel, title: string, detail?: string): string {
    const id = `notice-${Date.now()}-${++noticeCounter}`
    state.notices.push({ id, level, title, detail })
    return id
  }

  function removeNotice(id: string) {
    state.notices = state.notices.filter(item => item.id !== id)
  }

  return {
    state,
    setRootPath,
    setSelectedFolder,
    setCurrentImage,
    setCurrentFilePath,
    setSortField,
    setSortOrder,
    setGroupBy,
    setViewMode,
    setExifLoading,
    setActiveRightPanel,
    toggleRightPanel,
    setDirectoryStats,
    setModalOpen,
    hasOpenModal,
    showConfirmDialog,
    hideConfirmDialog,
    startTask,
    updateTask,
    finishTask,
    removeTask,
    pushNotice,
    removeNotice,
  }
}

export type AppStateReturn = ReturnType<typeof useAppState>
