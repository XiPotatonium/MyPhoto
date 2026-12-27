<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { Calendar, ChevronLeft, ChevronRight, Clock, X } from 'lucide-vue-next'
import { Input } from '../ui/input'
import {
  daysInMonth,
  formatDisplayDateTime,
  parseFlexibleDateTime,
} from '../../utils/dateTime'

const props = withDefaults(defineProps<{
  modelValue: string
  id?: string
  placeholder?: string
  disabled?: boolean
  ariaInvalid?: boolean
  ariaDescribedby?: string
}>(), {
  id: undefined,
  placeholder: '2026-06-01 12:00:00',
  disabled: false,
  ariaInvalid: false,
  ariaDescribedby: undefined,
})

const emit = defineEmits<{
  'update:modelValue': [value: string]
  blur: []
}>()

const rootRef = ref<HTMLElement | null>(null)
const open = ref(false)

const now = new Date()
const viewYear = ref(now.getFullYear())
const viewMonth = ref(now.getMonth() + 1) // 1..12

const timeHour = ref(12)
const timeMinute = ref(0)
const timeSecond = ref(0)

const WEEKDAYS = ['一', '二', '三', '四', '五', '六', '日']

const yearOptions = computed(() => {
  const maxYear = Math.max(new Date().getFullYear() + 2, viewYear.value + 1)
  const minYear = Math.min(1950, viewYear.value - 5)
  const years: number[] = []
  for (let y = maxYear; y >= minYear; y--) years.push(y)
  return years
})

const parsedCurrent = computed(() => parseFlexibleDateTime(props.modelValue))

function syncViewFromValue() {
  const p = parsedCurrent.value
  if (p) {
    viewYear.value = p.year
    viewMonth.value = p.month
    timeHour.value = p.hour
    timeMinute.value = p.minute
    timeSecond.value = p.second
  } else {
    const today = new Date()
    viewYear.value = today.getFullYear()
    viewMonth.value = today.getMonth() + 1
    timeHour.value = 12
    timeMinute.value = 0
    timeSecond.value = 0
  }
}

watch(open, isOpen => {
  if (isOpen) {
    syncViewFromValue()
    document.addEventListener('mousedown', onDocMouseDown)
    window.addEventListener('keydown', onPopoverKeydown, true)
  } else {
    document.removeEventListener('mousedown', onDocMouseDown)
    window.removeEventListener('keydown', onPopoverKeydown, true)
  }
})

onBeforeUnmount(() => {
  document.removeEventListener('mousedown', onDocMouseDown)
  window.removeEventListener('keydown', onPopoverKeydown, true)
})

function onDocMouseDown(e: MouseEvent) {
  if (!open.value) return
  const target = e.target as Node
  if (rootRef.value?.contains(target)) return
  open.value = false
  emit('blur')
}

function onPopoverKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && open.value) {
    e.preventDefault()
    e.stopPropagation()
    open.value = false
  }
}

interface CalendarCell {
  year: number
  month: number
  day: number
  inCurrentMonth: boolean
  isToday: boolean
  isSelected: boolean
}

const calendarCells = computed<CalendarCell[]>(() => {
  const y = viewYear.value
  const m = viewMonth.value
  const today = new Date()
  const ty = today.getFullYear()
  const tm = today.getMonth() + 1
  const td = today.getDate()

  const sel = parsedCurrent.value
  // 周一作为每周第一列（getDay(): 0=周日 -> 6, 1=周一 -> 0 ...）
  const firstWeekday = (new Date(y, m - 1, 1).getDay() + 6) % 7
  const totalDays = daysInMonth(y, m)

  const prevMonth = m === 1 ? 12 : m - 1
  const prevYear = m === 1 ? y - 1 : y
  const prevTotalDays = daysInMonth(prevYear, prevMonth)

  const nextMonth = m === 12 ? 1 : m + 1
  const nextYear = m === 12 ? y + 1 : y

  const cells: CalendarCell[] = []

  for (let i = firstWeekday - 1; i >= 0; i--) {
    const day = prevTotalDays - i
    cells.push({
      year: prevYear,
      month: prevMonth,
      day,
      inCurrentMonth: false,
      isToday: prevYear === ty && prevMonth === tm && day === td,
      isSelected: !!sel && sel.year === prevYear && sel.month === prevMonth && sel.day === day,
    })
  }

  for (let day = 1; day <= totalDays; day++) {
    cells.push({
      year: y,
      month: m,
      day,
      inCurrentMonth: true,
      isToday: y === ty && m === tm && day === td,
      isSelected: !!sel && sel.year === y && sel.month === m && sel.day === day,
    })
  }

  const remaining = 42 - cells.length
  for (let day = 1; day <= remaining; day++) {
    cells.push({
      year: nextYear,
      month: nextMonth,
      day,
      inCurrentMonth: false,
      isToday: nextYear === ty && nextMonth === tm && day === td,
      isSelected: !!sel && sel.year === nextYear && sel.month === nextMonth && sel.day === day,
    })
  }

  return cells
})

function stepMonth(delta: -1 | 1) {
  let m = viewMonth.value + delta
  let y = viewYear.value
  if (m < 1) {
    m = 12
    y -= 1
  } else if (m > 12) {
    m = 1
    y += 1
  }
  viewYear.value = y
  viewMonth.value = m
}

function selectDay(cell: CalendarCell) {
  viewYear.value = cell.year
  viewMonth.value = cell.month
  const formatted = formatDisplayDateTime({
    year: cell.year,
    month: cell.month,
    day: cell.day,
    hour: timeHour.value,
    minute: timeMinute.value,
    second: timeSecond.value,
  })
  emit('update:modelValue', formatted)
}

function clampInt(val: string, min: number, max: number, fallback: number): number {
  const n = parseInt(val, 10)
  if (Number.isNaN(n)) return fallback
  return Math.min(max, Math.max(min, n))
}

function applyTimeChange() {
  const base = parsedCurrent.value ?? {
    year: viewYear.value,
    month: viewMonth.value,
    day: Math.min(new Date().getDate(), daysInMonth(viewYear.value, viewMonth.value)),
    hour: timeHour.value,
    minute: timeMinute.value,
    second: timeSecond.value,
  }
  emit(
    'update:modelValue',
    formatDisplayDateTime({
      year: base.year,
      month: base.month,
      day: base.day,
      hour: timeHour.value,
      minute: timeMinute.value,
      second: timeSecond.value,
    }),
  )
}

function onTimePartInput(part: 'hour' | 'minute' | 'second', e: Event) {
  const raw = (e.target as HTMLInputElement).value
  if (part === 'hour') timeHour.value = clampInt(raw, 0, 23, 0)
  else if (part === 'minute') timeMinute.value = clampInt(raw, 0, 59, 0)
  else timeSecond.value = clampInt(raw, 0, 59, 0)
  applyTimeChange()
}

function pickTodayNoon() {
  const d = new Date()
  viewYear.value = d.getFullYear()
  viewMonth.value = d.getMonth() + 1
  timeHour.value = 12
  timeMinute.value = 0
  timeSecond.value = 0
  emit(
    'update:modelValue',
    formatDisplayDateTime({
      year: viewYear.value,
      month: viewMonth.value,
      day: d.getDate(),
      hour: 12,
      minute: 0,
      second: 0,
    }),
  )
}

function pickNow() {
  const d = new Date()
  viewYear.value = d.getFullYear()
  viewMonth.value = d.getMonth() + 1
  timeHour.value = d.getHours()
  timeMinute.value = d.getMinutes()
  timeSecond.value = d.getSeconds()
  emit(
    'update:modelValue',
    formatDisplayDateTime({
      year: viewYear.value,
      month: viewMonth.value,
      day: d.getDate(),
      hour: timeHour.value,
      minute: timeMinute.value,
      second: timeSecond.value,
    }),
  )
}

function clearValue() {
  emit('update:modelValue', '')
}

function onTextInput(val: string | number) {
  const str = String(val)
  emit('update:modelValue', str)
  const p = parseFlexibleDateTime(str)
  if (p) {
    viewYear.value = p.year
    viewMonth.value = p.month
    timeHour.value = p.hour
    timeMinute.value = p.minute
    timeSecond.value = p.second
  }
}

function onTextBlur() {
  const trimmed = props.modelValue.trim()
  if (trimmed) {
    const p = parseFlexibleDateTime(trimmed)
    if (p) {
      const normalized = formatDisplayDateTime(p)
      if (normalized !== props.modelValue) {
        emit('update:modelValue', normalized)
      }
    }
  }
  emit('blur')
}

function togglePopover() {
  if (props.disabled) return
  open.value = !open.value
}
</script>

<template>
  <div ref="rootRef" class="dt-picker">
    <div class="relative">
      <Input
        :id="id"
        :model-value="modelValue"
        type="text"
        autocomplete="off"
        :placeholder="placeholder"
        :disabled="disabled"
        :aria-invalid="ariaInvalid"
        :aria-describedby="ariaDescribedby"
        class="font-mono pr-13"
        @update:model-value="onTextInput"
        @blur="onTextBlur"
      />
      <div class="dt-actions">
        <button
          v-if="modelValue && !disabled"
          type="button"
          class="dt-action-btn"
          title="清空时间"
          aria-label="清空时间"
          @click="clearValue"
        >
          <X class="h-3 w-3" aria-hidden="true" />
        </button>
        <button
          type="button"
          class="dt-action-btn"
          :class="open && 'dt-action-btn--active'"
          :disabled="disabled"
          title="选择日期与时间"
          aria-label="打开日期时间选择器"
          :aria-expanded="open"
          @click="togglePopover"
        >
          <Calendar class="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
    </div>

    <!-- 暗房风格日期时间悬浮层 -->
    <div v-if="open" class="dt-popover" role="dialog" aria-label="选择拍摄日期与时间">
      <!-- 顶部年月快选栏 -->
      <div class="dt-cal-header">
        <button
          type="button"
          class="dt-nav-btn"
          title="上个月"
          aria-label="上个月"
          @click="stepMonth(-1)"
        >
          <ChevronLeft class="h-3.5 w-3.5" aria-hidden="true" />
        </button>

        <div class="dt-ym-selects">
          <select
            v-model.number="viewYear"
            class="dt-select tabular-nums"
            aria-label="年份"
          >
            <option v-for="y in yearOptions" :key="y" :value="y">{{ y }}年</option>
          </select>
          <select
            v-model.number="viewMonth"
            class="dt-select tabular-nums"
            aria-label="月份"
          >
            <option v-for="m in 12" :key="m" :value="m">{{ m }}月</option>
          </select>
        </div>

        <button
          type="button"
          class="dt-nav-btn"
          title="下个月"
          aria-label="下个月"
          @click="stepMonth(1)"
        >
          <ChevronRight class="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      <!-- 星期标头 -->
      <div class="dt-weekdays">
        <span v-for="w in WEEKDAYS" :key="w" class="dt-weekday">{{ w }}</span>
      </div>

      <!-- 6×7 月历格 -->
      <div class="dt-days">
        <button
          v-for="cell in calendarCells"
          :key="`${cell.year}-${cell.month}-${cell.day}`"
          type="button"
          class="dt-day tabular-nums"
          :class="[
            !cell.inCurrentMonth && 'dt-day--muted',
            cell.isToday && 'dt-day--today',
            cell.isSelected && 'dt-day--selected',
          ]"
          @click="selectDay(cell)"
        >
          {{ cell.day }}
        </button>
      </div>

      <!-- 时分秒微调行 -->
      <div class="dt-time-bar">
        <span class="dt-time-label">
          <Clock class="h-3 w-3 text-muted-foreground" aria-hidden="true" />
          时间
        </span>
        <div class="dt-time-inputs">
          <input
            type="number"
            min="0"
            max="23"
            :value="String(timeHour).padStart(2, '0')"
            class="dt-time-num tabular-nums"
            aria-label="小时"
            @change="e => onTimePartInput('hour', e)"
          />
          <span class="dt-time-colon">:</span>
          <input
            type="number"
            min="0"
            max="59"
            :value="String(timeMinute).padStart(2, '0')"
            class="dt-time-num tabular-nums"
            aria-label="分钟"
            @change="e => onTimePartInput('minute', e)"
          />
          <span class="dt-time-colon">:</span>
          <input
            type="number"
            min="0"
            max="59"
            :value="String(timeSecond).padStart(2, '0')"
            class="dt-time-num tabular-nums"
            aria-label="秒"
            @change="e => onTimePartInput('second', e)"
          />
        </div>
      </div>

      <!-- 底部快捷操作 -->
      <div class="dt-footer">
        <div class="dt-footer-left">
          <button type="button" class="dt-quick-btn" @click="pickTodayNoon">今天 12:00</button>
          <button type="button" class="dt-quick-btn" @click="pickNow">此刻</button>
        </div>
        <button type="button" class="dt-done-btn" @click="open = false">确定</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.dt-picker {
  position: relative;
}

.dt-actions {
  position: absolute;
  right: 4px;
  top: 50%;
  transform: translateY(-50%);
  display: inline-flex;
  align-items: center;
  gap: 1px;
}

.dt-action-btn {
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

.dt-action-btn:hover:not(:disabled) {
  background: var(--surface-hover);
  color: var(--foreground);
}

.dt-action-btn--active {
  background: var(--selection-soft);
  color: var(--selection-accent);
}

.dt-popover {
  position: absolute;
  left: 0;
  top: calc(100% + 5px);
  z-index: 50;
  width: 280px;
  padding: 10px;
  border-radius: 9px;
  border: 1px solid var(--border-strong);
  background: var(--popover);
  color: var(--popover-foreground);
  backdrop-filter: blur(16px);
  box-shadow: var(--shadow-dialog);
  display: flex;
  flex-direction: column;
  gap: 8px;
  user-select: none;
}

.dt-cal-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.dt-nav-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--muted-foreground);
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.dt-nav-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.dt-ym-selects {
  display: flex;
  align-items: center;
  gap: 5px;
}

.dt-select {
  height: 26px;
  padding: 0 6px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--surface-panel);
  color: var(--foreground);
  font-size: 12px;
  font-weight: var(--font-weight-medium);
  cursor: pointer;
}

.dt-weekdays {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  text-align: center;
}

.dt-weekday {
  font-size: 11px;
  color: var(--fg-dim);
  padding: 2px 0;
}

.dt-days {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  gap: 2px;
}

.dt-day {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 28px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--foreground);
  font-family: var(--font-mono);
  font-size: 12px;
  transition: background-color 90ms ease, color 90ms ease, border-color 90ms ease;
}

.dt-day:hover {
  background: var(--surface-hover);
}

.dt-day--muted {
  color: var(--fg-dim);
  opacity: 0.5;
}

.dt-day--today {
  border-color: var(--selection-border-amber);
  color: var(--selection-accent);
  font-weight: var(--font-weight-semibold);
}

.dt-day--selected {
  background: var(--selection-accent);
  border-color: var(--selection-accent);
  color: #151412;
  font-weight: var(--font-weight-bold);
  opacity: 1;
}

.dt-day--selected:hover {
  background: var(--selection-accent);
}

.dt-time-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-top: 8px;
  border-top: 1px solid var(--border);
}

.dt-time-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11.5px;
  color: var(--muted-foreground);
}

.dt-time-inputs {
  display: inline-flex;
  align-items: center;
  gap: 3px;
}

.dt-time-num {
  width: 40px;
  height: 26px;
  padding: 0 4px;
  border: 1px solid var(--input);
  border-radius: 5px;
  background: var(--input-bg);
  color: var(--foreground);
  font-family: var(--font-mono);
  font-size: 12px;
  text-align: center;
}

.dt-time-num::-webkit-inner-spin-button,
.dt-time-num::-webkit-outer-spin-button {
  opacity: 0.6;
}

.dt-time-colon {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--fg-dim);
}

.dt-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
}

.dt-footer-left {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.dt-quick-btn {
  height: 24px;
  padding: 0 7px;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--surface-subtle);
  color: var(--muted-foreground);
  font-size: 11px;
  transition: background-color var(--transition-fast), color var(--transition-fast);
}

.dt-quick-btn:hover {
  background: var(--surface-hover);
  color: var(--foreground);
}

.dt-done-btn {
  height: 24px;
  padding: 0 10px;
  border: 1px solid var(--selection-border-amber);
  border-radius: 5px;
  background: var(--selection-soft);
  color: var(--selection-accent);
  font-size: 11.5px;
  font-weight: var(--font-weight-semibold);
}
</style>
