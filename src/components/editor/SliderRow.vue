<script setup lang="ts">
import { computed } from 'vue'

const props = withDefaults(defineProps<{
  label: string
  modelValue: number
  min: number
  max: number
  step?: number
  defaultValue?: number
  decimals?: number
  unit?: string
  /// 可选双色轨道渐变（如色温冷蓝→暖黄、色调绿→品红）
  trackGradient?: string | null
  disabled?: boolean
}>(), {
  step: 1,
  defaultValue: 0,
  decimals: 0,
  unit: '',
  trackGradient: null,
  disabled: false,
})

const emit = defineEmits<{
  'update:modelValue': [value: number]
  'gesture-start': []
  'gesture-end': []
  reset: []
}>()

const isModified = computed(() => Math.abs(props.modelValue - props.defaultValue) > 1e-4)

const formattedValue = computed(() => {
  const v = props.modelValue
  const fixed = props.decimals > 0 ? v.toFixed(props.decimals) : String(Math.round(v))
  const sign = v > 0 && props.min < 0 ? '+' : ''
  return `${sign}${fixed}${props.unit}`
})

const fillStyle = computed(() => {
  const span = props.max - props.min
  if (span <= 0) return {}
  const pct = ((props.modelValue - props.min) / span) * 100
  const zeroPct = ((props.defaultValue - props.min) / span) * 100
  if (props.min < props.defaultValue && props.max > props.defaultValue) {
    const left = Math.min(pct, zeroPct)
    const width = Math.abs(pct - zeroPct)
    return { left: `${left}%`, width: `${width}%` }
  }
  return { left: '0%', width: `${Math.max(0, Math.min(100, pct))}%` }
})

const zeroMarkPct = computed<number | null>(() => {
  if (props.min < props.defaultValue && props.max > props.defaultValue) {
    return ((props.defaultValue - props.min) / (props.max - props.min)) * 100
  }
  return null
})

function onInput(e: Event) {
  const raw = parseFloat((e.target as HTMLInputElement).value)
  if (!Number.isNaN(raw)) {
    emit('update:modelValue', raw)
  }
}

function handleReset() {
  if (props.disabled) return
  emit('reset')
}
</script>

<template>
  <div class="slider-row" :class="disabled && 'slider-row--disabled'">
    <div class="slider-head">
      <button
        type="button"
        class="slider-label"
        :class="isModified && 'slider-label--modified'"
        title="双击恢复默认值"
        @dblclick="handleReset"
      >
        {{ label }}
      </button>
      <span
        class="slider-val tabular-nums"
        :class="isModified && 'slider-val--modified'"
        title="双击恢复默认值"
        @dblclick="handleReset"
      >
        {{ formattedValue }}
      </span>
    </div>

    <div class="slider-track-wrap">
      <div
        class="slider-track"
        :style="trackGradient ? { background: trackGradient } : undefined"
      >
        <div v-if="!trackGradient" class="slider-fill" :style="fillStyle" />
        <span
          v-if="zeroMarkPct !== null"
          class="slider-zero"
          :style="{ left: `${zeroMarkPct}%` }"
          aria-hidden="true"
        />
      </div>
      <input
        type="range"
        class="slider-input"
        :min="min"
        :max="max"
        :step="step"
        :value="modelValue"
        :disabled="disabled"
        :aria-label="label"
        @pointerdown="emit('gesture-start')"
        @input="onInput"
        @pointerup="emit('gesture-end')"
        @change="emit('gesture-end')"
        @dblclick="handleReset"
      />
    </div>
  </div>
</template>

<style scoped>
.slider-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.slider-row--disabled {
  opacity: 0.45;
  pointer-events: none;
}

.slider-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.slider-label {
  padding: 0;
  border: none;
  background: transparent;
  font-size: 11.5px;
  color: var(--muted-foreground);
  text-align: left;
  transition: color var(--transition-fast);
}

.slider-label:hover,
.slider-label--modified {
  color: var(--foreground);
}

.slider-val {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--fg-dim);
  cursor: default;
  user-select: none;
}

.slider-val--modified {
  color: var(--selection-accent);
  font-weight: var(--font-weight-medium);
}

.slider-track-wrap {
  position: relative;
  height: 16px;
  display: flex;
  align-items: center;
}

.slider-track {
  position: relative;
  width: 100%;
  height: 3px;
  border-radius: 999px;
  background: var(--surface-active);
  overflow: visible;
}

.slider-fill {
  position: absolute;
  top: 0;
  bottom: 0;
  border-radius: 999px;
  background: var(--selection-accent);
}

.slider-zero {
  position: absolute;
  top: -3px;
  width: 1px;
  height: 9px;
  background: var(--border-strong);
  transform: translateX(-0.5px);
  pointer-events: none;
}

.slider-input {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  margin: 0;
  appearance: none;
  -webkit-appearance: none;
  background: transparent;
  cursor: pointer;
}

.slider-input::-webkit-slider-thumb {
  -webkit-appearance: none;
  appearance: none;
  width: 11px;
  height: 11px;
  border-radius: 50%;
  background: var(--foreground);
  border: 1.5px solid var(--surface-panel);
  box-shadow: 0 1px 3px rgb(0 0 0 / 0.35);
  transition: transform 100ms ease, background-color 120ms ease;
}

.slider-input:hover::-webkit-slider-thumb {
  transform: scale(1.15);
  background: var(--selection-accent);
}

.slider-input:active::-webkit-slider-thumb {
  transform: scale(1.22);
  background: var(--selection-accent);
}
</style>
