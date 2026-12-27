<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  Aperture,
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  CalendarDays,
  Check,
  Focus,
  FolderOpen,
  Layers,
  LayoutGrid,
  Minus,
  Moon,
  Square,
  Sun,
  X,
} from 'lucide-vue-next'
import type { GroupByMode, SortField, SortOrder } from '../../types/image'
import type { ViewMode } from '../../stores/appState'
import PathBreadcrumb from '../browser/PathBreadcrumb.vue'

const props = defineProps<{
  rootPath: string | null
  currentPath: string | null
  sortField: SortField
  sortOrder: SortOrder
  groupBy: GroupByMode
  theme: 'light' | 'dark'
  viewMode: ViewMode
}>()

const emit = defineEmits<{
  navigate: [path: string]
  'open-folder': []
  'sort-field': [field: SortField]
  'sort-order': [order: SortOrder]
  'group-by': [mode: GroupByMode]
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
const groupOptions: { value: GroupByMode; label: string; shortLabel: string; hint: string }[] = [
  { value: 'none', label: '不分组', shortLabel: '不分组', hint: '连续网格平铺' },
  { value: 'date', label: '按拍摄日期', shortLabel: '按日期', hint: '每天一组' },
  { value: 'focal', label: '按焦段分组', shortLabel: '按焦段', hint: '35mm 等效焦距' },
]

const sortOpen = ref(false)
const sortBtn = ref<HTMLElement | null>(null)
const sortMenuRef = ref<HTMLElement | null>(null)
const menuStyle = ref<Record<string, string>>({})

const groupOpen = ref(false)
const groupBtn = ref<HTMLElement | null>(null)
const groupMenuRef = ref<HTMLElement | null>(null)
const groupMenuStyle = ref<Record<string, string>>({})

const activeFieldLabel = computed(
  () => fields.find(f => f.value === props.sortField)?.label ?? '文件名',
)

const activeGroupOption = computed(
  () => groupOptions.find(g => g.value === props.groupBy) ?? groupOptions[0],
)

const groupTitle = computed(() => `分组：${activeGroupOption.value.label}（点击更改）`)

const sortTitle = computed(() => {
  const order = props.sortOrder === 'asc' ? '升序' : '降序'
  return `排序：${activeFieldLabel.value} · ${order}（点击更改）`
})

function toggleSortMenu() {
  groupOpen.value = false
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

function toggleGroupMenu() {
  sortOpen.value = false
  if (groupOpen.value) {
    groupOpen.value = false
    return
  }
  const rect = groupBtn.value?.getBoundingClientRect()
  if (!rect) return
  groupMenuStyle.value = {
    right: `${Math.max(8, window.innerWidth - rect.right)}px`,
    top: `${rect.bottom + 6}px`,
  }
  groupOpen.value = true
}

function onDocMouseDown(e: MouseEvent) {
  const target = e.target as Node
  if (sortOpen.value && !sortMenuRef.value?.contains(target) && !sortBtn.value?.contains(target)) {
    sortOpen.value = false
  }
  if (groupOpen.value && !groupMenuRef.value?.contains(target) && !groupBtn.value?.contains(target)) {
    groupOpen.value = false
  }
}

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && (sortOpen.value || groupOpen.value)) {
    sortOpen.value = false
    groupOpen.value = false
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

function chooseGroupBy(value: GroupByMode) {
  emit('group-by', value)
  groupOpen.value = false
}

watch([sortOpen, groupOpen], ([sOpen, gOpen]) => {
  if (sOpen || gOpen) document.addEventListener('mousedown', onDocMouseDown)
  else document.removeEventListener('mousedown', onDocMouseDown)
})

function closeOnResize() {
  sortOpen.value = false
  groupOpen.value = false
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
        <Aperture class="brand-icon h-4 w-4" aria-hidden="true" data-tauri-drag-region />
        <span class="brand-name" data-tauri-drag-region>MyPhoto</span>
      </div>

      <span class="header-divider" aria-hidden="true" />

      <button
        type="button"
        class="header-btn header-btn--icon"
        title="打开目录…"
        aria-label="打开目录"
        @click="emit('open-folder')"
      >
        <FolderOpen class="h-3.5 w-3.5" aria-hidden="true" />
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
        <template v-if="viewMode === 'view'">
          <button
            type="button"
            class="header-btn header-btn--text"
            title="返回网格视图 (Esc)"
            aria-label="返回网格视图"
            @click="emit('exit-viewer')"
          >
            <LayoutGrid class="h-3.5 w-3.5" aria-hidden="true" />
            <span>返回网格</span>
          </button>
          <span class="header-divider header-divider--subtle" aria-hidden="true" />
        </template>

        <button
          ref="groupBtn"
          type="button"
          class="header-btn header-btn--text"
          :class="(groupOpen || groupBy !== 'none') && 'header-btn--active'"
          :title="groupTitle"
          :aria-label="groupTitle"
          :aria-expanded="groupOpen"
          aria-haspopup="menu"
          @click="toggleGroupMenu"
        >
          <CalendarDays v-if="groupBy === 'date'" class="h-3.5 w-3.5 text-[var(--selection-accent)]" aria-hidden="true" />
          <Focus v-else-if="groupBy === 'focal'" class="h-3.5 w-3.5 text-[var(--selection-accent)]" aria-hidden="true" />
          <Layers v-else class="h-3.5 w-3.5" aria-hidden="true" />
          <span class="sort-pill-label">{{ activeGroupOption.shortLabel }}</span>
        </button>

        <button
          ref="sortBtn"
          type="button"
          class="header-btn header-btn--text"
          :class="sortOpen && 'header-btn--active'"
          :title="sortTitle"
          :aria-label="sortTitle"
          :aria-expanded="sortOpen"
          aria-haspopup="menu"
          @click="toggleSortMenu"
        >
          <ArrowUpDown class="h-3.5 w-3.5" aria-hidden="true" />
          <span class="sort-pill-label">{{ activeFieldLabel }}</span>
          <ArrowUp v-if="sortOrder === 'asc'" class="h-3 w-3 opacity-70" aria-hidden="true" />
          <ArrowDown v-else class="h-3 w-3 opacity-70" aria-hidden="true" />
        </button>

        <button
          type="button"
          class="header-btn header-btn--icon"
          :title="theme === 'dark' ? '切换到浅色模式' : '切换到深色模式'"
          :aria-label="theme === 'dark' ? '切换到浅色模式' : '切换到深色模式'"
          @click="emit('toggle-theme')"
        >
          <Sun v-if="theme === 'dark'" class="h-3.5 w-3.5" aria-hidden="true" />
          <Moon v-else class="h-3.5 w-3.5" aria-hidden="true" />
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
          <Minus class="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="win-btn"
          title="最大化 / 还原"
          aria-label="最大化 / 还原"
          @click="toggleMaximize"
        >
          <Square class="h-3 w-3" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="win-btn win-btn--close"
          title="关闭"
          aria-label="关闭"
          @click="closeWindow"
        >
          <X class="h-3.5 w-3.5" aria-hidden="true" />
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

      <Transition name="sort-menu">
        <div
          v-if="groupOpen"
          ref="groupMenuRef"
          role="menu"
          class="sort-menu sort-menu--wide"
          :style="groupMenuStyle"
        >
          <div class="sort-menu-caption">分组方式</div>
          <button
            v-for="opt in groupOptions"
            :key="opt.value"
            type="button"
            role="menuitemradio"
            :aria-checked="props.groupBy === opt.value"
            class="sort-menu-item"
            :class="props.groupBy === opt.value && 'sort-menu-item--active'"
            @click="chooseGroupBy(opt.value)"
          >
            <div class="group-opt-copy">
              <span>{{ opt.label }}</span>
              <span class="group-opt-hint">{{ opt.hint }}</span>
            </div>
            <Check v-if="props.groupBy === opt.value" class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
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
  padding-left: 14px;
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
  gap: 6px;
}

.header-brand {
  display: flex;
  align-items: center;
  gap: 7px;
  padding-right: 4px;
  flex-shrink: 0;
}

.brand-icon {
  color: var(--selection-accent);
  flex-shrink: 0;
}

.brand-name {
  font-size: 14px;
  font-weight: 600;
  letter-spacing: -0.015em;
  color: var(--foreground);
}

.header-divider {
  width: 1px;
  height: 14px;
  background: var(--border-strong);
  flex-shrink: 0;
}

.header-divider--subtle {
  background: var(--border);
  margin: 0 2px;
}

.header-divider--win {
  background: var(--border);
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
  gap: 3px;
  padding: 0 6px;
}

/* 顶栏所有按钮完全统一：静默无框扁平语言，hover 出现统一轻底色 */
.header-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 28px;
  flex-shrink: 0;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--muted-foreground);
  font-size: 13px;
  font-weight: var(--font-weight-medium);
  white-space: nowrap;
  cursor: pointer;
  -webkit-app-region: no-drag;
  app-region: no-drag;
  transition: background-color var(--transition-fast), color var(--transition-fast), transform var(--transition-fast);
}

.header-btn--icon {
  width: 28px;
  padding: 0;
}

.header-btn--text {
  gap: 5px;
  padding: 0 9px;
}

.header-btn:hover,
.header-btn--active {
  background: var(--surface-hover);
  color: var(--foreground);
}

.header-btn:active {
  background: var(--surface-active);
  transform: scale(0.96);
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
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.win-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.win-btn--close:hover {
  background: #d03a32;
  color: #ffffff;
}

/* Sort Popover — Frosted Flat Precision */
.sort-menu {
  position: fixed;
  z-index: var(--z-popover);
  width: 184px;
  padding: 4px;
  border: none;
  border-radius: var(--radius-lg);
  background: var(--popover);
  color: var(--popover-foreground);
  backdrop-filter: blur(16px);
  box-shadow: var(--shadow-dialog);
}

.sort-menu--wide {
  width: 212px;
}

.group-opt-copy {
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.group-opt-hint {
  font-size: 11px;
  font-weight: var(--font-weight-normal);
  color: var(--fg-dim);
}

.sort-menu-caption {
  padding: 4px 8px 3px;
  color: var(--fg-dim);
  font-size: 11.5px;
  font-weight: var(--font-weight-medium);
  letter-spacing: 0.03em;
}

.sort-menu-divider {
  height: 1px;
  margin: 4px 2px;
  background: var(--border);
}

.sort-menu-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 7px 9px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  font-size: 13px;
  font-weight: var(--font-weight-medium);
  text-align: left;
  cursor: pointer;
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.sort-menu-item > span {
  flex: 1;
}

.sort-menu-item:hover {
  background: var(--surface-hover);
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
  transition: opacity 140ms var(--ease-out-expo), transform 140ms var(--ease-out-expo);
}

.sort-menu-enter-from,
.sort-menu-leave-to {
  opacity: 0;
  transform: scale(0.97) translateY(-3px);
}
</style>
