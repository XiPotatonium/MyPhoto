<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from 'vue'
import type { MenuItemDef } from '../../composables/useContextMenu'

const props = defineProps<{
  visible: boolean
  x: number
  y: number
  items: MenuItemDef[]
}>()

const emit = defineEmits<{
  close: []
}>()

const menuRef = ref<HTMLElement | null>(null)
const focusedIndex = ref(-1)
const adjustedPosition = ref({ x: props.x, y: props.y })

function onClickOutside(e: MouseEvent) {
  if (menuRef.value && !menuRef.value.contains(e.target as Node)) {
    emit('close')
  }
}

function onKeyDown(e: KeyboardEvent) {
  if (!props.visible) return
  if (e.key === 'Escape') {
    e.preventDefault()
    e.stopPropagation()
    emit('close')
    return
  }
  if (props.items.length === 0) return
  if (e.key === 'ArrowDown') {
    e.preventDefault()
    e.stopPropagation()
    focusedIndex.value = (focusedIndex.value + 1) % props.items.length
    focusCurrentItem()
  } else if (e.key === 'ArrowUp') {
    e.preventDefault()
    e.stopPropagation()
    focusedIndex.value = (focusedIndex.value - 1 + props.items.length) % props.items.length
    focusCurrentItem()
  }
}

function focusCurrentItem() {
  const buttons = menuRef.value?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')
  buttons?.[focusedIndex.value]?.focus()
}

function onItemClick(item: MenuItemDef) {
  item.action()
  emit('close')
}

watch(
  () => [props.x, props.y, props.visible, props.items.length],
  () => {
    if (!props.visible) return

    const menuWidth = 204
    const menuHeight = Math.min(props.items.length * 34 + 16, 320)

    let newX = props.x
    let newY = props.y

    if (newX + menuWidth > window.innerWidth) {
      newX = window.innerWidth - menuWidth - 8
    }
    if (newY + menuHeight > window.innerHeight) {
      newY = window.innerHeight - menuHeight - 8
    }

    adjustedPosition.value = { x: Math.max(8, newX), y: Math.max(8, newY) }
  },
  { immediate: true },
)

watch(
  () => props.visible,
  (isVisible) => {
    if (isVisible) {
      focusedIndex.value = -1
      document.addEventListener('mousedown', onClickOutside)
      window.addEventListener('keydown', onKeyDown, true)
      nextTick(() => menuRef.value?.focus())
    } else {
      document.removeEventListener('mousedown', onClickOutside)
      window.removeEventListener('keydown', onKeyDown, true)
    }
  },
)

onBeforeUnmount(() => {
  document.removeEventListener('mousedown', onClickOutside)
  window.removeEventListener('keydown', onKeyDown, true)
})
</script>

<template>
  <Teleport to="body">
    <Transition name="menu">
      <div
        v-if="visible"
        ref="menuRef"
        role="menu"
        tabindex="-1"
        class="context-menu"
        :style="{ left: adjustedPosition.x + 'px', top: adjustedPosition.y + 'px' }"
      >
        <template v-for="(item, i) in items" :key="`${item.label}-${i}`">
          <div v-if="item.dividerBefore && i > 0" class="context-menu-divider" role="separator" />
          <button
            type="button"
            role="menuitem"
            class="context-menu-item"
            :class="item.danger && 'context-menu-item--danger'"
            @mouseenter="focusedIndex = i"
            @click="onItemClick(item)"
          >
            <component
              :is="item.icon"
              v-if="item.icon"
              class="context-menu-icon"
              aria-hidden="true"
            />
            <span class="context-menu-label">{{ item.label }}</span>
            <span v-if="item.shortcut" class="context-menu-shortcut">{{ item.shortcut }}</span>
          </button>
        </template>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.context-menu {
  position: fixed;
  min-width: 196px;
  padding: 4px;
  background: var(--popover);
  color: var(--popover-foreground);
  border: none;
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-dialog);
  backdrop-filter: blur(16px);
  z-index: var(--z-popover);
  outline: none;
}

.context-menu-divider {
  height: 1px;
  margin: 4px 2px;
  background: var(--border);
}

.context-menu-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 7px 10px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--popover-foreground);
  font-size: 13px;
  font-weight: var(--font-weight-medium);
  text-align: left;
  cursor: pointer;
  transition: background-color var(--transition-fast), color var(--transition-fast), transform var(--transition-fast);
}

.context-menu-item:hover,
.context-menu-item:focus-visible {
  background: var(--surface-hover);
  color: var(--foreground);
}

.context-menu-item:active {
  background: var(--surface-active);
  transform: scale(0.985);
}

.context-menu-item--danger {
  color: var(--destructive);
}

.context-menu-item--danger:hover,
.context-menu-item--danger:focus-visible {
  background: var(--destructive-soft);
  color: var(--destructive);
}

.context-menu-icon {
  width: 14px;
  height: 14px;
  flex-shrink: 0;
  opacity: 0.8;
}

.context-menu-label {
  flex: 1;
}

.context-menu-shortcut {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--fg-dim);
}

.context-menu-item--danger .context-menu-shortcut {
  color: inherit;
  opacity: 0.7;
}

.menu-enter-active,
.menu-leave-active {
  transition: opacity 140ms var(--ease-out-expo), transform 140ms var(--ease-out-expo);
}

.menu-enter-from,
.menu-leave-to {
  opacity: 0;
  transform: scale(0.97) translateY(-3px);
}
</style>
