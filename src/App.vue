<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { getOrderedGroupPaths, useAppState } from './stores/appState'
import { useTheme } from './composables/useTheme'
import { useEditorStore, flushPendingEditSave } from './editor/store'
import { DEFAULT_EDIT_SOURCE_MAX_DIM } from './utils/mediaUrl'
import type { FocalBucketId } from './utils/focalLength'
import type { ExifInfo } from './types/exif'
import type { GroupByMode, ImageGroup, SortField, SortOrder } from './types/image'
import AppHeader from './components/layout/AppHeader.vue'
import RightToolRail from './components/layout/RightToolRail.vue'
import StatusBar from './components/layout/StatusBar.vue'
import InspectorPanel from './components/info/InspectorPanel.vue'
import DevelopPanel from './components/editor/DevelopPanel.vue'
import ImageBrowser from './components/browser/ImageBrowser.vue'
import PhotoStage from './components/viewer/PhotoStage.vue'
import ConfirmDialog from './components/common/ConfirmDialog.vue'
import TaskProgressPopups from './components/common/TaskProgressPopups.vue'

const appState = useAppState()
const editor = useEditorStore()
const { resolvedTheme, toggleTheme } = useTheme()

const imageBrowserRef = ref<InstanceType<typeof ImageBrowser> | null>(null)
const photoStageRef = ref<InstanceType<typeof PhotoStage> | null>(null)

const isEditMode = computed(
  () => appState.state.viewMode === 'view' && appState.state.activeRightPanel === 'edit',
)

const browserMode = computed(() => (appState.state.viewMode === 'view' ? 'strip' : 'grid'))

const activeDisplayName = computed(() => {
  if (appState.state.viewMode === 'view' && appState.state.currentFilePath) {
    return appState.state.currentFilePath.split(/[/\\]/).pop() ?? appState.state.currentImage?.baseName ?? null
  }
  return appState.state.currentImage?.baseName ?? null
})

const canNavPrev = computed(() => {
  if (appState.state.viewMode !== 'view') return false
  // 依赖 currentImage 确保切图后重新求值
  void appState.state.currentImage?.baseName
  return imageBrowserRef.value?.canNavigate(-1) ?? false
})

const canNavNext = computed(() => {
  if (appState.state.viewMode !== 'view') return false
  void appState.state.currentImage?.baseName
  return imageBrowserRef.value?.canNavigate(1) ?? false
})

function groupPaths(img: ImageGroup): string[] {
  return img.allPaths?.length
    ? img.allPaths
    : [img.jpgPath, img.rawPath].filter((p): p is string => !!p)
}

async function writeSingleRating(image: ImageGroup, rating: number): Promise<boolean> {
  const filePaths = groupPaths(image)
  if (filePaths.length === 0) return false
  try {
    const updatedExif = await invoke<ExifInfo | null>('write_rating', { filePaths, rating })
    if (updatedExif) {
      image.exifInfo = updatedExif
    }
    return true
  } catch (e) {
    console.error('Failed to write rating:', e)
    return false
  }
}

async function applyRatingToTargets(rating: number) {
  const selected = imageBrowserRef.value?.selectedImages() ?? []
  const targets = selected.length > 0
    ? selected
    : (appState.state.currentImage ? [appState.state.currentImage] : [])
  if (targets.length === 0) return

  const snapshots = targets.map(img => ({ img, oldRating: img.exifInfo?.rating ?? 0 }))
  for (const { img } of snapshots) {
    imageBrowserRef.value?.setImageRatingLocal(img, rating)
  }

  let failCount = 0
  for (const { img, oldRating } of snapshots) {
    const ok = await writeSingleRating(img, rating)
    if (!ok) {
      failCount += 1
      imageBrowserRef.value?.setImageRatingLocal(img, oldRating)
    }
  }

  if (failCount > 0) {
    appState.pushNotice(
      'error',
      '评分写入失败',
      failCount === 1
        ? '无法保存该照片的评分（文件可能被占用或格式不支持写入 EXIF）'
        : `有 ${failCount} 张照片未能保存评分`,
    )
  }
}

function getParentDirectory(rawPath: string | null): string | null {
  if (!rawPath) return null
  const trimmed = rawPath.replace(/[\\/]+$/, '')
  if (!trimmed || /^[A-Za-z]:$/.test(trimmed)) return null
  const sepIdx = Math.max(trimmed.lastIndexOf('\\'), trimmed.lastIndexOf('/'))
  if (sepIdx < 0) return null
  if (sepIdx === 0) return '/'
  const parent = trimmed.slice(0, sepIdx)
  return /^[A-Za-z]:$/.test(parent) ? `${parent}\\` : parent
}

function onKeyDown(e: KeyboardEvent) {
  // 任意模态框打开时暂停全局画布快捷键，防止穿透
  if (appState.hasOpenModal()) return

  const target = e.target as HTMLElement | null
  if (
    target &&
    (target.tagName === 'INPUT' ||
      target.tagName === 'TEXTAREA' ||
      target.tagName === 'SELECT' ||
      target.isContentEditable)
  ) {
    return
  }

  const hasModifier = e.ctrlKey || e.metaKey || e.altKey

  if (e.key === 'ArrowLeft' && !hasModifier) {
    e.preventDefault()
    imageBrowserRef.value?.navigateImage(-1)
    return
  }
  if (e.key === 'ArrowRight' && !hasModifier) {
    e.preventDefault()
    imageBrowserRef.value?.navigateImage(1)
    return
  }

  if (appState.state.viewMode === 'browse' && !hasModifier) {
    if (e.key === 'ArrowUp') {
      e.preventDefault()
      imageBrowserRef.value?.navigateGridVertical(-1)
      return
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      imageBrowserRef.value?.navigateGridVertical(1)
      return
    }
    if (e.key === 'Enter' && target?.tagName !== 'BUTTON') {
      e.preventDefault()
      imageBrowserRef.value?.openSelectedImage()
      return
    }
    if (e.key === 'Backspace' && target?.tagName !== 'BUTTON') {
      const parent = getParentDirectory(appState.state.selectedFolder)
      if (parent) {
        e.preventDefault()
        handleFolderOpen(parent)
      }
      return
    }
  }

  if (appState.state.viewMode === 'view') {
    // 按住 `\` 键随时查看原图对比（编辑态及已调色照片在信息页/全屏态均可用）
    if (e.key === '\\' && !hasModifier && (isEditMode.value || editor.state.isEdited)) {
      e.preventDefault()
      editor.setShowBefore(true)
      return
    }

    if (isEditMode.value) {
      // 编辑态专属快捷键（支持 Ctrl/Cmd 跨平台）
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') {
        e.preventDefault()
        if (e.shiftKey) editor.redo()
        else editor.undo()
        return
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') {
        e.preventDefault()
        editor.redo()
        return
      }
      if (e.key.toLowerCase() === 'w' && !hasModifier) {
        e.preventDefault()
        editor.setToolMode('wb-picker')
        return
      }
      if (e.key.toLowerCase() === 'j' && !hasModifier) {
        e.preventDefault()
        editor.toggleClipping()
        return
      }
      if (e.key.toLowerCase() === 'c' && !hasModifier) {
        e.preventDefault()
        editor.setToolMode('crop')
        return
      }
      if (e.key === 'Enter' && editor.state.toolMode === 'crop' && !hasModifier) {
        e.preventDefault()
        editor.clearToolMode()
        return
      }
    }

    if ((e.key === '+' || e.key === '=') && !e.altKey) {
      e.preventDefault()
      photoStageRef.value?.zoomIn()
      return
    }
    if (e.key === '-' && !e.altKey) {
      e.preventDefault()
      photoStageRef.value?.zoomOut()
      return
    }
    if (e.key === '0' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault()
      photoStageRef.value?.resetTransform()
      return
    }
    if (e.key.toLowerCase() === 'r' && !hasModifier) {
      const cur = appState.state.currentImage
      if (cur) {
        const ordered = getOrderedGroupPaths(cur)
        if (ordered.length > 1) {
          e.preventDefault()
          const curIdx = appState.state.currentFilePath
            ? ordered.indexOf(appState.state.currentFilePath)
            : 0
          const nextPath = ordered[(curIdx + 1) % ordered.length]
          appState.setCurrentFilePath(nextPath)
        }
      }
      return
    }
  }

  if (
    e.key === 'Delete' &&
    !hasModifier &&
    (appState.state.currentImage || (imageBrowserRef.value?.selectedIndices.size ?? 0) > 0)
  ) {
    e.preventDefault()
    handleDelete()
    return
  }

  if (e.key >= '0' && e.key <= '5' && !hasModifier) {
    const hasTargets =
      (imageBrowserRef.value?.selectedIndices.size ?? 0) > 0 || !!appState.state.currentImage
    if (hasTargets) {
      e.preventDefault()
      applyRatingToTargets(parseInt(e.key, 10))
    }
    return
  }

  if (e.key === 'Escape') {
    if (isEditMode.value && editor.state.toolMode !== 'none') {
      e.preventDefault()
      editor.clearToolMode()
      return
    }
    if (appState.state.activeRightPanel !== null) {
      e.preventDefault()
      appState.setActiveRightPanel(null)
      return
    }
    if (appState.state.viewMode === 'view') {
      e.preventDefault()
      appState.setViewMode('browse')
    }
    return
  }

  // i：快捷切换右侧照片信息面板
  if (e.key.toLowerCase() === 'i' && !hasModifier) {
    e.preventDefault()
    handleToggleRightPanel('info')
    return
  }

  // e：快捷切换右侧胶片调色面板（选中照片时自动切入大图编辑态）
  if (e.key.toLowerCase() === 'e' && !hasModifier) {
    e.preventDefault()
    handleToggleRightPanel('edit')
  }
}

function onKeyUp(e: KeyboardEvent) {
  if (e.key === '\\' && editor.state.showBefore) {
    editor.setShowBefore(false)
  }
}

function handleToggleRightPanel(panel: 'info' | 'edit') {
  const opening = appState.state.activeRightPanel !== panel
  appState.toggleRightPanel(panel)
  if (opening && panel === 'edit' && appState.state.currentImage && appState.state.viewMode !== 'view') {
    appState.setViewMode('view')
  }
}

function handleImageSelected(image: ImageGroup) {
  appState.setCurrentImage(image)
}

function handleSelectionCleared() {
  appState.setCurrentImage(null)
}

async function handleJumpFocal(bucketId: FocalBucketId) {
  if (appState.state.viewMode !== 'browse') {
    appState.setViewMode('browse')
  }
  if (appState.state.groupBy !== 'focal') {
    appState.setGroupBy('focal')
  }
  await nextTick()
  await imageBrowserRef.value?.scrollToFocalBucket(bucketId)
}

function handleFileSelected(image: ImageGroup, filePath: string) {
  if (appState.state.currentImage?.baseName !== image.baseName) {
    appState.setCurrentImage(image, filePath)
  } else {
    appState.setCurrentFilePath(filePath)
  }
}

function handleImageDblClick(image: ImageGroup) {
  appState.setCurrentImage(image)
  appState.setViewMode('view')
}

function handleExitViewer() {
  appState.setViewMode('browse')
}

function handleFolderOpen(path: string) {
  appState.setSelectedFolder(path)
  appState.setCurrentImage(null)
  appState.setViewMode('browse')
}

async function openRootDirectory() {
  try {
    const { open } = await import('@tauri-apps/plugin-dialog')
    const selected = await open({ directory: true, multiple: false })
    if (!selected) return
    const path = selected as string
    const sameFolder = appState.state.selectedFolder === path
    appState.setRootPath(path)
    appState.setSelectedFolder(path)
    appState.setCurrentImage(null)
    appState.setViewMode('browse')
    if (sameFolder) imageBrowserRef.value?.reload()
  } catch (e) {
    console.error('Failed to open folder dialog:', e)
    appState.pushNotice('error', '打开目录失败', String(e))
  }
}

function handleDelete() {
  const selected = imageBrowserRef.value?.selectedImages() ?? []
  const targets: ImageGroup[] = selected.length > 0
    ? selected
    : (appState.state.currentImage ? [appState.state.currentImage] : [])
  if (targets.length === 0) return

  const JPG_RE = /\.(jpg|jpeg|png)$/i
  const RAW_RE = /\.(raf|tif|tiff|bmp|dng|fff|3f)$/i

  const hasAnyJpg = targets.some(img => groupPaths(img).some(p => JPG_RE.test(p)))
  const hasAnyRaw = targets.some(img => groupPaths(img).some(p => RAW_RE.test(p)))
  const hasBoth = hasAnyJpg && hasAnyRaw

  const options: { label: string; value: string }[] = []
  if (hasBoth) {
    options.push({ label: '仅删除 JPG', value: 'jpg' })
    options.push({ label: '仅删除 RAW', value: 'raw' })
    options.push({ label: '全部删除', value: 'all' })
  } else {
    options.push({ label: '确认删除', value: 'all' })
  }

  const totalFiles = targets.reduce((sum, img) => sum + groupPaths(img).length, 0)
  const message = targets.length === 1
    ? `确定要删除 "${targets[0].baseName}" 吗？文件将被移动到回收站。`
    : `确定要删除选中的 ${targets.length} 张照片（共 ${totalFiles} 个文件）吗？文件将被移动到回收站。`

  appState.showConfirmDialog(
    '删除确认',
    message,
    options,
    async (value: string) => {
      const paths: string[] = []
      for (const img of targets) {
        for (const p of groupPaths(img)) {
          if (value === 'all') {
            paths.push(p)
          } else if (value === 'jpg' && JPG_RE.test(p)) {
            paths.push(p)
          } else if (value === 'raw' && RAW_RE.test(p)) {
            paths.push(p)
          }
        }
      }
      if (paths.length > 0) {
        try {
          await invoke('move_to_trash', { paths })
          editor.invalidatePaths(paths)
          imageBrowserRef.value?.removeImages(paths)
        } catch (err) {
          console.error('Failed to delete:', err)
          appState.pushNotice('error', '移至回收站失败', String(err))
        }
      }
    },
  )
}

function onBeforeUnload() {
  void flushPendingEditSave()
}

let prewarmTimer: number | null = null
let gpuPreheatTimer: number | null = null

function clearPrewarmTimers() {
  if (prewarmTimer !== null) {
    window.clearTimeout(prewarmTimer)
    prewarmTimer = null
  }
  if (gpuPreheatTimer !== null) {
    window.clearTimeout(gpuPreheatTimer)
    gpuPreheatTimer = null
  }
}

/// 网格态选中停留 200ms 时让 Rust 后台单槽预热重格式（TIF/3F/Ultra HDR）
function scheduleRustPrewarm(filePath: string | null) {
  clearPrewarmTimers()
  if (!filePath) return
  prewarmTimer = window.setTimeout(() => {
    prewarmTimer = null
    void invoke('prewarm_edit_source', {
      filePath,
      maxDim: DEFAULT_EDIT_SOURCE_MAX_DIM,
    }).catch(() => {})
  }, 200)
}

/// 单图态当前帧就绪 40ms 后，直接把「下一张 + 上一张 + 同组格式」预热上传进 WebGPU 显存滑动缓存池
function scheduleGpuPreheat(activeFilePath: string | null) {
  clearPrewarmTimers()
  if (!activeFilePath) return
  gpuPreheatTimer = window.setTimeout(() => {
    gpuPreheatTimer = null
    const targets = imageBrowserRef.value?.getAdjacentPhotoPaths(activeFilePath) ?? []
    if (targets.length > 0) {
      void editor.preheatAdjacent(targets)
    }
  }, 40)
}

// 切出胶片调色面板（例如切到照片信息或收起侧栏）时仅清理瞬态工具与刷盘，绝不卸载/重载画布
watch(isEditMode, (editing, prev) => {
  if (prev && !editing) {
    editor.clearToolMode()
    editor.setShowBefore(false)
    void flushPendingEditSave()
  }
})

// 网格态选中停留 200ms 预热重格式到 Rust 内存；单图态加载完毕 40ms 后直接预热相邻照片到 GPU 显存
watch(
  () => [
    appState.state.viewMode,
    appState.state.currentFilePath,
    editor.state.loadingSource,
    editor.state.sourceEpoch,
  ] as const,
  ([viewMode, filePath, loading]) => {
    if (viewMode === 'browse') {
      editor.cancelPreheat()
      scheduleRustPrewarm(filePath)
    } else if (!loading && filePath && editor.state.filePath === filePath && editor.state.sourceMeta) {
      scheduleGpuPreheat(filePath)
    } else {
      clearPrewarmTimers()
    }
  },
)

onMounted(() => {
  editor.setEditedStateListener((filePath, isEdited) => {
    imageBrowserRef.value?.setFileEditedLocal(filePath, isEdited)
  })
  window.addEventListener('keydown', onKeyDown)
  window.addEventListener('keyup', onKeyUp)
  window.addEventListener('beforeunload', onBeforeUnload)
})

onUnmounted(() => {
  clearPrewarmTimers()
  editor.cancelPreheat()
  editor.setEditedStateListener(null)
  window.removeEventListener('keydown', onKeyDown)
  window.removeEventListener('keyup', onKeyUp)
  window.removeEventListener('beforeunload', onBeforeUnload)
  void flushPendingEditSave()
})
</script>

<template>
  <div class="app-container">
    <!-- 44px 一体化顶栏（标题 + 打开目录 + 面包屑 + 排序/主题 + 窗口控制） -->
    <AppHeader
      :root-path="appState.state.rootPath"
      :current-path="appState.state.selectedFolder"
      :sort-field="appState.state.sortField"
      :sort-order="appState.state.sortOrder"
      :group-by="appState.state.groupBy"
      :theme="resolvedTheme"
      :view-mode="appState.state.viewMode"
      @navigate="handleFolderOpen"
      @open-folder="openRootDirectory"
      @sort-field="(v: SortField) => appState.setSortField(v)"
      @sort-order="(v: SortOrder) => appState.setSortOrder(v)"
      @group-by="(v: GroupByMode) => appState.setGroupBy(v)"
      @toggle-theme="toggleTheme"
      @exit-viewer="handleExitViewer"
    />

    <!-- 主工作区：中列（画布+浏览器） | 右侧可扩展面板槽位 | 最右 40px 功能轨 -->
    <div class="main-layout">
      <main class="center-panel-container">
        <div :class="['viewer-area', appState.state.viewMode === 'view' && 'viewer-area--active']">
          <PhotoStage
            ref="photoStageRef"
            :image="appState.state.currentImage"
            :file-path="appState.state.currentFilePath"
            :active="appState.state.viewMode === 'view'"
            :edit-panel-open="isEditMode"
            :can-prev="canNavPrev"
            :can-next="canNavNext"
            @navigate="(dir: -1 | 1) => imageBrowserRef?.navigateImage(dir)"
          />
        </div>

        <div :class="['browser-area', appState.state.viewMode === 'view' && 'browser-area--strip']">
          <ImageBrowser
            ref="imageBrowserRef"
            :mode="browserMode"
            :selected-folder="appState.state.selectedFolder"
            :sort-field="appState.state.sortField"
            :sort-order="appState.state.sortOrder"
            :group-by="appState.state.groupBy"
            :active-file-path="appState.state.currentFilePath"
            @image-selected="handleImageSelected"
            @file-selected="handleFileSelected"
            @selection-cleared="handleSelectionCleared"
            @image-dblclick="handleImageDblClick"
            @folder-open="handleFolderOpen"
            @open-folder-requested="openRootDirectory"
            @delete-requested="handleDelete"
          />
        </div>
      </main>

      <!-- 右侧面板槽位：照片信息与胶片调色共享完全一致的宽度，切换零位移 -->
      <div
        class="right-panel-slot"
        :class="appState.state.activeRightPanel && 'right-panel-slot--open'"
      >
        <InspectorPanel
          v-if="appState.state.activeRightPanel === 'info'"
          :image="appState.state.currentImage"
          :active-file-path="appState.state.currentFilePath"
          :selected-folder="appState.state.selectedFolder"
          :direct-images="imageBrowserRef?.rawImages ?? []"
          :folder-count="appState.state.stats.folderCount"
          :exif-loading="appState.state.exifLoading"
          @close="appState.setActiveRightPanel(null)"
          @rate="applyRatingToTargets"
          @jump-focal="handleJumpFocal"
        />
        <DevelopPanel
          v-else-if="appState.state.activeRightPanel === 'edit'"
          @close="appState.setActiveRightPanel(null)"
          @exported="() => imageBrowserRef?.reload()"
        />
      </div>

      <!-- 最右侧 40px 竖向功能轨 -->
      <RightToolRail
        :active-panel="appState.state.activeRightPanel"
        :has-selected-image="!!appState.state.currentImage"
        :has-selected-folder="!!appState.state.selectedFolder"
        @toggle="handleToggleRightPanel"
      />
    </div>

    <!-- 26px 底部极简状态栏 -->
    <StatusBar
      :has-folder="!!appState.state.selectedFolder"
      :folder-count="appState.state.stats.folderCount"
      :image-count="appState.state.stats.imageCount"
      :selected-count="appState.state.stats.selectedCount"
      :active-image-name="activeDisplayName"
      :exif-loading="appState.state.exifLoading"
    />

    <ConfirmDialog
      :visible="appState.state.confirmDialog.visible"
      :title="appState.state.confirmDialog.title"
      :message="appState.state.confirmDialog.message"
      :options="appState.state.confirmDialog.options"
      @confirm="async (v: string) => { try { await appState.state.confirmDialog.onConfirm(v) } finally { appState.hideConfirmDialog() } }"
      @cancel="async () => { try { await appState.state.confirmDialog.onCancel?.() } finally { appState.hideConfirmDialog() } }"
    />

    <!-- 右下角任务进度与错误通知浮层 -->
    <TaskProgressPopups />
  </div>
</template>

<style scoped>
.app-container {
  display: flex;
  flex-direction: column;
  width: 100vw;
  height: 100vh;
  overflow: hidden;
  position: relative;
  background: var(--background);
}

.main-layout {
  display: flex;
  flex: 1 1 0;
  min-height: 0;
  overflow: hidden;
}

.center-panel-container {
  flex: 1 1 0;
  min-width: 240px;
  min-height: 0;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

/* 右侧面板槽位：独立于主列，丝滑展开 */
.right-panel-slot {
  flex: 0 0 auto;
  width: 0;
  height: 100%;
  overflow: hidden;
  transition: width 210ms cubic-bezier(0.2, 0, 0, 1);
}

.right-panel-slot--open {
  width: var(--right-panel-width);
}

/* 大图查看区域 */
.viewer-area {
  flex: 0 0 0px;
  min-height: 0;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  background: var(--background);
  opacity: 0;
  transition: flex-grow 240ms cubic-bezier(0.2, 0, 0, 1), opacity 180ms ease;
}

.viewer-area--active {
  flex: 1 1 0px;
  opacity: 1;
}

/* 浏览器 / 紧凑胶片条区域 */
.browser-area {
  flex: 1 1 0px;
  min-height: 0;
  overflow: hidden;
  background: var(--background);
  transition: flex-grow 240ms cubic-bezier(0.2, 0, 0, 1),
              flex-basis 240ms cubic-bezier(0.2, 0, 0, 1);
}

.browser-area--strip {
  flex: 0 0 var(--strip-height);
  background: var(--surface-chrome);
  border-top: 1px solid var(--border);
}
</style>
