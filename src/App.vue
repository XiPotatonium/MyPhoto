<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { getOrderedGroupPaths, useAppState } from './stores/appState'
import { useTheme } from './composables/useTheme'
import type { ExifInfo } from './types/exif'
import type { ImageGroup, SortField, SortOrder } from './types/image'
import AppHeader from './components/layout/AppHeader.vue'
import RightToolRail from './components/layout/RightToolRail.vue'
import StatusBar from './components/layout/StatusBar.vue'
import InspectorPanel from './components/info/InspectorPanel.vue'
import ImageBrowser from './components/browser/ImageBrowser.vue'
import ImageViewer from './components/viewer/ImageViewer.vue'
import ConfirmDialog from './components/common/ConfirmDialog.vue'
import TaskProgressPopups from './components/common/TaskProgressPopups.vue'

const appState = useAppState()
const { resolvedTheme, toggleTheme } = useTheme()

const imageBrowserRef = ref<InstanceType<typeof ImageBrowser> | null>(null)
const imageViewerRef = ref<InstanceType<typeof ImageViewer> | null>(null)

const browserMode = computed(() => (appState.state.viewMode === 'view' ? 'strip' : 'grid'))

const prefetchUrls = computed(() => {
  if (appState.state.viewMode !== 'view' || !appState.state.currentImage) return []
  return imageBrowserRef.value?.getAdjacentPhotoUrls(appState.state.currentFilePath) ?? []
})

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
    if ((e.key === '+' || e.key === '=') && !e.altKey) {
      e.preventDefault()
      imageViewerRef.value?.zoomIn()
      return
    }
    if (e.key === '-' && !e.altKey) {
      e.preventDefault()
      imageViewerRef.value?.zoomOut()
      return
    }
    if (e.key === '0' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault()
      imageViewerRef.value?.resetTransform()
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
    appState.toggleRightPanel('info')
  }
}

function handleImageSelected(image: ImageGroup) {
  appState.setCurrentImage(image)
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
  const RAW_RE = /\.(raf|tif|tiff|bmp|dng)$/i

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
          imageBrowserRef.value?.removeImages(paths)
        } catch (err) {
          console.error('Failed to delete:', err)
          appState.pushNotice('error', '移至回收站失败', String(err))
        }
      }
    },
  )
}

onMounted(() => {
  window.addEventListener('keydown', onKeyDown)
})

onUnmounted(() => {
  window.removeEventListener('keydown', onKeyDown)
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
      :theme="resolvedTheme"
      :view-mode="appState.state.viewMode"
      @navigate="handleFolderOpen"
      @open-folder="openRootDirectory"
      @sort-field="(v: SortField) => appState.setSortField(v)"
      @sort-order="(v: SortOrder) => appState.setSortOrder(v)"
      @toggle-theme="toggleTheme"
      @exit-viewer="handleExitViewer"
    />

    <!-- 主工作区：中列（画布+浏览器） | 右侧可扩展面板槽位 | 最右 40px 功能轨 -->
    <div class="main-layout">
      <main class="center-panel-container">
        <div :class="['viewer-area', appState.state.viewMode === 'view' && 'viewer-area--active']">
          <ImageViewer
            ref="imageViewerRef"
            :image="appState.state.currentImage"
            :file-path="appState.state.currentFilePath"
            :active="appState.state.viewMode === 'view'"
            :prefetch-urls="prefetchUrls"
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
            :active-file-path="appState.state.currentFilePath"
            @image-selected="handleImageSelected"
            @file-selected="handleFileSelected"
            @image-dblclick="handleImageDblClick"
            @folder-open="handleFolderOpen"
            @open-folder-requested="openRootDirectory"
            @delete-requested="handleDelete"
          />
        </div>
      </main>

      <!-- 右侧面板槽位：按需展开，后续新增编辑/调色面板可直接复用于此槽位 -->
      <div
        class="right-panel-slot"
        :class="appState.state.activeRightPanel && 'right-panel-slot--open'"
      >
        <InspectorPanel
          v-if="appState.state.activeRightPanel === 'info'"
          :image="appState.state.currentImage"
          :active-file-path="appState.state.currentFilePath"
          @close="appState.setActiveRightPanel(null)"
          @rate="applyRatingToTargets"
        />
      </div>

      <!-- 最右侧 40px 竖向功能轨 -->
      <RightToolRail
        :active-panel="appState.state.activeRightPanel"
        @toggle="appState.toggleRightPanel"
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

/* 右侧面板槽位：独立于主列，完全消除负 margin 与遮挡胶片条问题 */
.right-panel-slot {
  flex: 0 0 auto;
  width: 0;
  height: 100%;
  overflow: hidden;
  transition: width 220ms cubic-bezier(0.2, 0, 0, 1);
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
  transition: flex-grow 260ms cubic-bezier(0.2, 0, 0, 1), opacity 200ms ease;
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
  transition: flex-grow 260ms cubic-bezier(0.2, 0, 0, 1),
              flex-basis 260ms cubic-bezier(0.2, 0, 0, 1);
}

.browser-area--strip {
  flex: 0 0 var(--strip-height);
  background: var(--surface-chrome);
  border-top: 1px solid var(--border);
}
</style>
