<script setup lang="ts">
import { AlertTriangle } from 'lucide-vue-next'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../ui/dialog'
import { Button } from '../ui/button'

defineProps<{
  visible: boolean
  title: string
  message: string
  options: { label: string; value: string }[]
}>()

const emit = defineEmits<{
  confirm: [value: string]
  cancel: []
}>()

function handleOpenChange(open: boolean) {
  if (!open) {
    emit('cancel')
  }
}
</script>

<template>
  <Dialog :open="visible" @update:open="handleOpenChange">
    <DialogContent
      :show-close-button="false"
      class="sm:max-w-[432px] p-0 gap-0 overflow-hidden confirm-dialog"
    >
      <DialogHeader class="px-5 pt-5 pb-4 flex flex-col gap-2">
        <div class="flex items-center gap-2.5">
          <div class="flex items-center justify-center w-7 h-7 rounded-md bg-[var(--destructive-soft)] text-destructive shrink-0">
            <AlertTriangle class="h-4 w-4" aria-hidden="true" />
          </div>
          <DialogTitle class="text-[15px] font-semibold tracking-tight">{{ title }}</DialogTitle>
        </div>
        <DialogDescription class="text-[13px] leading-relaxed text-muted-foreground">
          {{ message }}
        </DialogDescription>
      </DialogHeader>

      <DialogFooter class="px-5 py-3.5 border-t border-border bg-[var(--surface-subtle)] flex items-center justify-end gap-2">
        <Button variant="outline" @click="emit('cancel')">
          取消
        </Button>
        <Button
          v-for="opt in options"
          :key="opt.value"
          :variant="opt.value === 'all' ? 'destructive' : 'outline'"
          @click="emit('confirm', opt.value)"
        >
          {{ opt.label }}
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
