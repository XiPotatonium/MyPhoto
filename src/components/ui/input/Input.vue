<script setup lang="ts">
import type { HTMLAttributes } from "vue"
import { useVModel } from "@vueuse/core"
import { cn } from "@/lib/utils"

const props = defineProps<{
  defaultValue?: string | number
  modelValue?: string | number
  class?: HTMLAttributes["class"]
}>()

const emits = defineEmits<{
  (e: "update:modelValue", payload: string | number): void
}>()

const modelValue = useVModel(props, "modelValue", emits, {
  passive: true,
  defaultValue: props.defaultValue,
})
</script>

<template>
  <input
    v-model="modelValue"
    data-slot="input"
    :class="cn(
      'file:text-foreground placeholder:text-[var(--fg-dim)] selection:bg-[var(--selection-soft)] selection:text-foreground h-9 w-full min-w-0 rounded-md border border-[var(--input)] bg-[var(--input-bg)] px-3 py-1 text-[13.5px] text-foreground transition-[background-color,border-color,box-shadow] duration-150 outline-none file:inline-flex file:h-7 file:border-0 file:bg-transparent file:text-sm file:font-medium disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50',
      'focus-visible:bg-[var(--input-bg-focus)] focus-visible:border-[var(--selection-border-amber)] focus-visible:ring-[2px] focus-visible:ring-[var(--selection-soft)]',
      'aria-invalid:border-destructive aria-invalid:ring-[2px] aria-invalid:ring-[var(--destructive-soft)]',
      props.class,
    )"
  >
</template>
