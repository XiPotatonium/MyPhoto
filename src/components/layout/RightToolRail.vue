<script setup lang="ts">
import type { Component } from 'vue'
import { Info, SlidersHorizontal } from 'lucide-vue-next'
import type { RightPanelId } from '../../stores/appState'

interface ToolDef {
  id: RightPanelId
  label: string
  shortcut: string
  icon: Component
}

defineProps<{
  activePanel: RightPanelId | null
}>()

const emit = defineEmits<{
  toggle: [panel: RightPanelId]
}>()

/// 右侧功能轨条目列表：照片信息（I）与胶片调色（E）。
const tools: ToolDef[] = [
  { id: 'info', label: '照片信息', shortcut: 'I', icon: Info },
  { id: 'edit', label: '胶片调色', shortcut: 'E', icon: SlidersHorizontal },
]
</script>

<template>
  <nav class="right-tool-rail" aria-label="右侧工具栏">
    <div v-for="tool in tools" :key="tool.id" class="rail-slot">
      <button
        type="button"
        class="rail-btn"
        :class="activePanel === tool.id && 'rail-btn--active'"
        :title="`${tool.label} (${tool.shortcut})`"
        :aria-label="`${tool.label} (${tool.shortcut})`"
        :aria-pressed="activePanel === tool.id"
        @click="emit('toggle', tool.id)"
      >
        <component :is="tool.icon" class="h-4 w-4" aria-hidden="true" />
        <span v-if="activePanel === tool.id" class="rail-dot" aria-hidden="true" />
      </button>
    </div>
  </nav>
</template>

<style scoped>
.right-tool-rail {
  flex: 0 0 var(--right-rail-width);
  width: var(--right-rail-width);
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 10px 0;
  gap: 6px;
  background: var(--surface-chrome);
  border-left: 1px solid var(--border);
  user-select: none;
  z-index: 2;
}

.rail-slot {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
}

.rail-btn {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 32px;
  padding: 0;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--muted-foreground);
  cursor: pointer;
  transition: background-color var(--transition-fast), color var(--transition-fast), transform var(--transition-fast);
}

.rail-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.rail-btn:active {
  transform: scale(0.94);
}

.rail-btn--active {
  background: var(--surface-active);
  color: var(--foreground);
}

.rail-btn--active:hover {
  background: var(--surface-active);
  color: var(--foreground);
}

.rail-dot {
  position: absolute;
  bottom: 3px;
  width: 3.5px;
  height: 3.5px;
  border-radius: 50%;
  background: var(--selection-accent);
}
</style>
