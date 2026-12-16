<script setup lang="ts">
import { onMounted, onUnmounted, watch } from 'vue'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { AlertTriangle, Check, Info, Loader2, X } from 'lucide-vue-next'
import { useAppState } from '../../stores/appState'
import type { TaskProgress, TaskProgressPayload } from '../../types/task'

// 右下角任务进度与轻量通知浮层（不遮挡网格首图与右侧工具轨）：
// - 成功完成的任务在 2.2s 后自动收起；
// - 存在失败的任务及 error 通知持久保留，供用户查看失败详情后手动关闭。
const appState = useAppState()
const taskTimers = new Map<string, number>()
const noticeTimers = new Map<string, number>()
let unlisten: UnlistenFn | null = null
let disposed = false

function progressPercent(task: TaskProgress): number {
  if (task.total <= 0) return task.done ? 100 : 0
  return Math.round((task.processed / task.total) * 100)
}

watch(
  () => appState.state.tasks,
  (tasks) => {
    for (const task of tasks) {
      // 仅对「全部成功」的任务设置自动收起；有失败则持久保留
      if (task.done && task.failed === 0 && !taskTimers.has(task.id)) {
        const timer = window.setTimeout(() => {
          taskTimers.delete(task.id)
          appState.removeTask(task.id)
        }, 2200)
        taskTimers.set(task.id, timer)
      }
    }
    for (const [id, timer] of taskTimers) {
      if (!tasks.some(task => task.id === id)) {
        window.clearTimeout(timer)
        taskTimers.delete(id)
      }
    }
  },
  { deep: true, immediate: true },
)

watch(
  () => appState.state.notices,
  (notices) => {
    for (const notice of notices) {
      if (notice.level !== 'error' && !noticeTimers.has(notice.id)) {
        const timer = window.setTimeout(() => {
          noticeTimers.delete(notice.id)
          appState.removeNotice(notice.id)
        }, 3500)
        noticeTimers.set(notice.id, timer)
      }
    }
    for (const [id, timer] of noticeTimers) {
      if (!notices.some(notice => notice.id === id)) {
        window.clearTimeout(timer)
        noticeTimers.delete(id)
      }
    }
  },
  { deep: true, immediate: true },
)

onMounted(async () => {
  try {
    const stop = await listen<TaskProgressPayload>('task-progress', (event) => {
      const payload = event.payload
      appState.updateTask(payload.taskId, {
        processed: payload.processed,
        total: payload.total,
        current: payload.current,
        failed: payload.failed,
      })
    })
    if (disposed) {
      stop()
    } else {
      unlisten = stop
    }
  } catch (e) {
    console.warn('task-progress listener unavailable:', e)
  }
})

onUnmounted(() => {
  disposed = true
  unlisten?.()
  unlisten = null
  for (const timer of taskTimers.values()) window.clearTimeout(timer)
  for (const timer of noticeTimers.values()) window.clearTimeout(timer)
  taskTimers.clear()
  noticeTimers.clear()
})
</script>

<template>
  <div
    class="toast-stack"
    :class="appState.state.activeRightPanel && 'toast-stack--shifted'"
    aria-live="polite"
  >
    <!-- 轻量通知（替代原生 alert） -->
    <TransitionGroup name="toast">
      <div
        v-for="notice in appState.state.notices"
        :key="notice.id"
        :role="notice.level === 'error' ? 'alert' : 'status'"
        class="toast-card"
        :class="`toast-card--${notice.level}`"
      >
        <div class="toast-head">
          <span class="toast-icon">
            <AlertTriangle v-if="notice.level === 'error'" class="h-3.5 w-3.5" aria-hidden="true" />
            <Check v-else-if="notice.level === 'success'" class="h-3.5 w-3.5" aria-hidden="true" />
            <Info v-else class="h-3.5 w-3.5" aria-hidden="true" />
          </span>
          <span class="toast-title">{{ notice.title }}</span>
          <button
            type="button"
            class="toast-close"
            title="关闭"
            aria-label="关闭通知"
            @click="appState.removeNotice(notice.id)"
          >
            <X class="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
        <p v-if="notice.detail" class="toast-detail">{{ notice.detail }}</p>
      </div>
    </TransitionGroup>

    <!-- 后台批量任务进度 -->
    <TransitionGroup name="toast">
      <div
        v-for="task in appState.state.tasks"
        :key="task.id"
        :role="task.done && task.failed > 0 ? 'alert' : 'status'"
        class="toast-card"
        :class="{
          'toast-card--done': task.done && task.failed === 0,
          'toast-card--error': task.done && task.failed > 0,
        }"
      >
        <div class="toast-head">
          <span class="toast-icon">
            <Check v-if="task.done && task.failed === 0" class="h-3.5 w-3.5" aria-hidden="true" />
            <AlertTriangle v-else-if="task.done" class="h-3.5 w-3.5" aria-hidden="true" />
            <Loader2 v-else class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          </span>
          <span class="toast-title">{{ task.title }}</span>
          <span class="toast-count tabular-nums">{{ task.processed }}/{{ task.total }}</span>
          <button
            v-if="task.done"
            type="button"
            class="toast-close"
            title="关闭"
            aria-label="关闭任务提示"
            @click="appState.removeTask(task.id)"
          >
            <X class="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>

        <div class="toast-file" :title="task.current ?? ''">
          <template v-if="task.done">
            {{ task.failed > 0 ? `完成，但有 ${task.failed} 项失败` : '全部完成' }}
          </template>
          <template v-else>
            {{ task.current ? `正在处理 ${task.current}` : '准备中…' }}
          </template>
        </div>

        <ul v-if="task.done && task.errorDetails?.length" class="toast-errors">
          <li v-for="(line, idx) in task.errorDetails" :key="idx">{{ line }}</li>
        </ul>

        <div class="toast-bar">
          <div
            class="toast-bar-fill"
            :class="{ 'toast-bar-fill--failed': task.done && task.failed > 0 }"
            :style="{ width: progressPercent(task) + '%' }"
          />
        </div>
      </div>
    </TransitionGroup>
  </div>
</template>

<style scoped>
.toast-stack {
  position: absolute;
  bottom: calc(var(--statusbar-height) + 12px);
  right: calc(var(--right-rail-width) + 12px);
  z-index: var(--z-toast);
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 336px;
  max-width: calc(100vw - 80px);
  pointer-events: none;
  transition: right 220ms cubic-bezier(0.2, 0, 0, 1);
}

.toast-stack--shifted {
  right: calc(var(--right-rail-width) + var(--right-panel-width) + 12px);
}

.toast-card {
  pointer-events: auto;
  padding: 10px 12px;
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-lg);
  background: var(--popover);
  color: var(--popover-foreground);
  box-shadow: var(--shadow-lg);
}

.toast-card--error {
  border-color: var(--destructive);
}

.toast-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.toast-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  flex-shrink: 0;
  border-radius: 50%;
  background: var(--selection-accent);
  color: #ffffff;
}

.toast-card--error .toast-icon {
  background: var(--destructive);
  color: var(--destructive-foreground);
}

.toast-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: var(--font-size-xs);
  font-weight: var(--font-weight-semibold);
}

.toast-count {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--muted-foreground);
}

.toast-close {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--muted-foreground);
  cursor: pointer;
  transition: background var(--transition-fast), color var(--transition-fast);
}

.toast-close:hover {
  background: var(--accent);
  color: var(--foreground);
}

.toast-file,
.toast-detail {
  margin-top: 4px;
  font-size: 11px;
  line-height: 1.45;
  color: var(--muted-foreground);
  overflow-wrap: anywhere;
}

.toast-card--error .toast-file {
  color: var(--destructive);
}

.toast-errors {
  margin-top: 6px;
  padding: 6px 8px;
  border-radius: var(--radius-sm);
  background: var(--destructive-soft);
  color: var(--destructive);
  font-size: 11px;
  line-height: 1.45;
  list-style: none;
  max-height: 120px;
  overflow-y: auto;
  overflow-wrap: anywhere;
}

.toast-bar {
  margin-top: 8px;
  height: 3px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--muted);
}

.toast-bar-fill {
  height: 100%;
  border-radius: 999px;
  background: var(--selection-accent);
  transition: width 220ms cubic-bezier(0.2, 0, 0, 1);
}

.toast-bar-fill--failed {
  background: var(--destructive);
}

.toast-enter-active,
.toast-leave-active {
  transition: opacity 160ms ease, transform 160ms ease;
}

.toast-enter-from,
.toast-leave-to {
  opacity: 0;
  transform: translateY(6px);
}
</style>
