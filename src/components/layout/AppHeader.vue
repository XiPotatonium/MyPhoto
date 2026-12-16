<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  Aperture,
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  Check,
  FolderOpen,
  LayoutGrid,
  Minus,
  Moon,
  Square,
  Sun,
  X,
} from 'lucide-vue-next'
import type { SortField, SortOrder } from '../../types/image'
import type { ViewMode } from '../../stores/appState'
import PathBreadcrumb from '../browser/PathBreadcrumb.vue'

const props = defineProps<{
  rootPath: string | null
  currentPath: string | null
  sortField: SortField
  sortOrder: SortOrder
  theme: 'light' | 'dark'
  viewMode: ViewMode
}>()

const emit = defineEmits<{
  navigate: [path: string]
  'open-folder': []
  'sort-field': [field: SortField]
  'sort-order': [order: SortOrder]
  'toggle-theme': []
  'exit-viewer': []
}>()

function win() {
  try {
    return getCurrentWindow()
  } catch {
    return null
  }
}

async function minimize() {
  try { await win()?.minimize() } catch (e) { console.error('minimize failed:', e) }
}
async function toggleMaximize() {
  try { await win()?.toggleMaximize() } catch (e) { console.error('toggleMaximize failed:', e) }
}
async function closeWindow() {
  try { await win()?.close() } catch (e) { console.error('close failed:', e) }
}

const fields: { value: SortField; label: string }[] = [
  { value: 'name', label: '文件名' },
  { value: 'date', label: '拍摄时间' },
  { value: 'rating', label: '星级评分' },
]
const orders: { value: SortOrder; label: string }[] = [
  { value: 'asc', label: '升序' },
  { value: 'desc', label: '降序' },
]

const sortOpen = ref(false)
const sortBtn = ref<HTMLElement | null>(null)
const sortMenuRef = ref<HTMLElement | null>(null)
const menuStyle = ref<Record<string, string>>({})

const activeFieldLabel = computed(
  () => fields.find(f => f.value === props.sortField)?.label ?? '文件名',
)

const sortTitle = computed(() => {
  const order = props.sortOrder === 'asc' ? '升序' : '降序'
  return `排序：${activeFieldLabel.value} · ${order}（点击更改）`
})

function toggleSortMenu() {
  if (sortOpen.value) {
    sortOpen.value = false
    return
  }
  const rect = sortBtn.value?.getBoundingClientRect()
  if (!rect) return
  menuStyle.value = {
    right: `${Math.max(8, window.innerWidth - rect.right)}px`,
    top: `${rect.bottom + 6}px`,
  }
  sortOpen.value = true
}

function onDocMouseDown(e: MouseEvent) {
  if (!sortOpen.value) return
  const target = e.target as Node
  if (sortMenuRef.value?.contains(target) || sortBtn.value?.contains(target)) return
  sortOpen.value = false
}

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && sortOpen.value) {
    sortOpen.value = false
    e.preventDefault()
    e.stopPropagation()
  }
}

function chooseField(value: SortField) {
  emit('sort-field', value)
  sortOpen.value = false
}

function chooseOrder(value: SortOrder) {
  emit('sort-order', value)
  sortOpen.value = false
}

watch(sortOpen, open => {
  if (open) document.addEventListener('mousedown', onDocMouseDown)
  else document.removeEventListener('mousedown', onDocMouseDown)
})

function closeOnResize() {
  sortOpen.value = false
}

onMounted(() => {
  window.addEventListener('keydown', onGlobalKeydown, true)
  window.addEventListener('resize', closeOnResize)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onGlobalKeydown, true)
  window.removeEventListener('resize', closeOnResize)
  document.removeEventListener('mousedown', onDocMouseDown)
})
</script>

<template>
  <header class="app-header" data-tauri-drag-region>
    <div class="header-left" data-tauri-drag-region>
      <div class="header-brand" data-tauri-drag-region>
        <span class="brand-logo" data-tauri-drag-region>
          <Aperture class="h-3.5 w-3.5" aria-hidden="true" />
        </span>
        <span class="brand-name" data-tauri-drag-region>MyPhoto</span>
      </div>

      <span class="header-divider" aria-hidden="true" />

      <button
        type="button"
        class="header-icon-btn header-icon-btn--folder"
        title="打开目录…"
        aria-label="打开目录"
        @click="emit('open-folder')"
      >
        <FolderOpen class="h-4 w-4" aria-hidden="true" />
      </button>

      <div class="header-path" data-tauri-drag-region>
        <PathBreadcrumb
          :root-path="rootPath"
          :current-path="currentPath"
          @navigate="(p: string) => emit('navigate', p)"
        />
      </div>
    </div>

    <div class="header-right">
      <div class="header-actions">
        <button
          v-if="viewMode === 'view'"
          type="button"
          class="header-pill header-pill--accent"
          title="返回网格视图 (Esc)"
          aria-label="返回网格视图"
          @click="emit('exit-viewer')"
        >
          <LayoutGrid class="h-3.5 w-3.5" aria-hidden="true" />
          <span>返回网格</span>
        </button>

        <button
          ref="sortBtn"
          type="button"
          class="header-pill"
          :class="sortOpen && 'header-pill--active'"
          :title="sortTitle"
          :aria-label="sortTitle"
          :aria-expanded="sortOpen"
          aria-haspopup="menu"
          @click="toggleSortMenu"
        >
          <ArrowUpDown class="h-3.5 w-3.5" aria-hidden="true" />
          <span class="sort-pill-label">{{ activeFieldLabel }}</span>
          <ArrowUp v-if="sortOrder === 'asc'" class="h-3 w-3 opacity-75" aria-hidden="true" />
          <ArrowDown v-else class="h-3 w-3 opacity-75" aria-hidden="true" />
        </button>

        <button
          type="button"
          class="header-icon-btn"
          :title="theme === 'dark' ? '切换到浅色模式' : '切换到深色模式'"
          :aria-label="theme === 'dark' ? '切换到浅色模式' : '切换到深色模式'"
          @click="emit('toggle-theme')"
        >
          <Sun v-if="theme === 'dark'" class="h-4 w-4" aria-hidden="true" />
          <Moon v-else class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>

      <span class="header-divider header-divider--win" aria-hidden="true" />

      <div class="window-controls">
        <button
          type="button"
          class="win-btn"
          title="最小化"
          aria-label="最小化"
          @click="minimize"
        >
          <Minus class="h-4 w-4" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="win-btn"
          title="最大化 / 还原"
          aria-label="最大化 / 还原"
          @click="toggleMaximize"
        >
          <Square class="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="win-btn win-btn--close"
          title="关闭"
          aria-label="关闭"
          @click="closeWindow"
        >
          <X class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
    </div>

    <Teleport to="body">
      <Transition name="sort-menu">
        <div
          v-if="sortOpen"
          ref="sortMenuRef"
          role="menu"
          class="sort-menu"
          :style="menuStyle"
        >
          <div class="sort-menu-caption">排序依据</div>
          <button
            v-for="opt in fields"
            :key="opt.value"
            type="button"
            role="menuitemradio"
            :aria-checked="props.sortField === opt.value"
            class="sort-menu-item"
            :class="props.sortField === opt.value && 'sort-menu-item--active'"
            @click="chooseField(opt.value)"
          >
            <span>{{ opt.label }}</span>
            <Check v-if="props.sortField === opt.value" class="h-3.5 w-3.5" aria-hidden="true" />
          </button>

          <div class="sort-menu-divider" />

          <div class="sort-menu-caption">顺序</div>
          <button
            v-for="opt in orders"
            :key="opt.value"
            type="button"
            role="menuitemradio"
            :aria-checked="props.sortOrder === opt.value"
            class="sort-menu-item"
            :class="props.sortOrder === opt.value && 'sort-menu-item--active'"
            @click="chooseOrder(opt.value)"
          >
            <ArrowUp v-if="opt.value === 'asc'" class="h-3.5 w-3.5 sort-menu-hint" aria-hidden="true" />
            <ArrowDown v-else class="h-3.5 w-3.5 sort-menu-hint" aria-hidden="true" />
            <span>{{ opt.label }}</span>
            <Check v-if="props.sortOrder === opt.value" class="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </Transition>
    </Teleport>
  </header>
</template>

<style scoped>
.app-header {
  flex: 0 0 var(--header-height);
  height: var(--header-height);
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding-left: 12px;
  background: var(--surface-chrome);
  border-bottom: 1px solid var(--border);
  user-select: none;
  -webkit-app-region: drag;
  app-region: drag;
}

.header-left {
  flex: 1 1 auto;
  min-width: 0;
  height: 100%;
  display: flex;
  align-items: center;
  gap: 8px;
}

.header-brand {
  display: flex;
  align-items: center;
  gap: 7px;
  flex-shrink: 0;
}

.brand-logo {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border-radius: 6px;
  background: var(--surface-elevated);
  border: 1px solid var(--border-strong);
  color: var(--foreground);
}

.brand-name {
  font-size: 13.5px;
  font-weight: 600;
  letter-spacing: -0.01em;
  color: var(--foreground);
}

.header-divider {
  width: 1px;
  height: 16px;
  background: var(--border-strong);
  flex-shrink: 0;
}

.header-divider--win {
  margin-left: 4px;
  margin-right: 2px;
}

.header-path {
  flex: 1 1 auto;
  min-width: 0;
  height: 100%;
  display: flex;
  align-items: center;
}

.header-right {
  flex: 0 0 auto;
  height: 100%;
  display: flex;
  align-items: center;
  -webkit-app-region: no-drag;
  app-region: no-drag;
}

.header-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 6px;
}

.header-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  flex-shrink: 0;
  padding: 0;
  border: none;
  border-radius: var(--radius-md);
  background: transparent;
  color: var(--muted-foreground);
  cursor: pointer;
  -webkit-app-region: no-drag;
  app-region: no-drag;
  transition: background var(--transition-fast), color var(--transition-fast);
}

.header-icon-btn:hover {
  background: var(--accent);
  color: var(--foreground);
}

.header-icon-btn--folder {
  color: var(--foreground);
}

.header-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--border);
  border-radius: var(--radius-md);
  background: transparent;
  color: var(--muted-foreground);
  font-size: var(--font-size-xs);
  font-weight: var(--font-weight-medium);
  white-space: nowrap;
  cursor: pointer;
  -webkit-app-region: no-drag;
  app-region: no-drag;
  transition: background var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
}

.header-pill:hover,
.header-pill--active {
  background: var(--accent);
  border-color: var(--border-strong);
  color: var(--foreground);
}

.header-pill--accent {
  background: var(--surface-elevated);
  border-color: var(--border-strong);
  color: var(--foreground);
}

.header-pill--accent:hover {
  background: var(--accent);
}

.window-controls {
  display: flex;
  align-items: stretch;
  height: 100%;
  flex-shrink: 0;
}

.win-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 100%;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--muted-foreground);
  cursor: pointer;
  transition: background var(--transition-fast), color var(--transition-fast);
}

.win-btn:hover {
  background: var(--accent);
  color: var(--foreground);
}

.win-btn--close:hover {
  background: #e81123;
  color: #ffffff;
}

/* Sort Popover */
.sort-menu {
  position: fixed;
  z-index: var(--z-popover);
  width: 184px;
  padding: var(--spacing-xs);
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-lg);
  background: var(--popover);
  color: var(--popover-foreground);
  box-shadow: var(--shadow-lg);
}

.sort-menu-caption {
  padding: 3px var(--spacing-sm) 4px;
  color: var(--muted-foreground);
  font-size: 11px;
  font-weight: var(--font-weight-medium);
}

.sort-menu-divider {
  height: 1px;
  margin: 4px 0 6px;
  background: var(--border);
}

.sort-menu-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 6px var(--spacing-sm);
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: inherit;
  font-size: var(--font-size-sm);
  text-align: left;
  cursor: pointer;
  transition: background var(--transition-fast);
}

.sort-menu-item > span {
  flex: 1;
}

.sort-menu-item:hover {
  background: var(--accent);
}

.sort-menu-item--active {
  color: var(--selection-accent);
  font-weight: var(--font-weight-semibold);
}

.sort-menu-hint {
  opacity: 0.7;
}

.sort-menu-enter-active,
.sort-menu-leave-active {
  transition: opacity 120ms ease, transform 120ms ease;
}

.sort-menu-enter-from,
.sort-menu-leave-to {
  opacity: 0;
  transform: translateY(-4px);
}
</style>
