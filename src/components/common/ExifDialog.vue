<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { openUrl } from '@tauri-apps/plugin-opener'
import {
  Aperture,
  Calendar,
  Camera,
  Clock,
  Compass,
  ExternalLink,
  FileEdit,
  Gauge,
  Loader2,
  Navigation,
  Ruler,
} from 'lucide-vue-next'
import type { ExifWriteRequest } from '../../types/exif'
import type { ImageGroup } from '../../types/image'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../ui/dialog'
import { Input } from '../ui/input'
import { Button } from '../ui/button'
import { Field, FieldError, FieldLabel } from '../ui/field'

const props = withDefaults(defineProps<{
  visible: boolean
  selectedImages?: ImageGroup[]
}>(), {
  selectedImages: () => [],
})

const emit = defineEmits<{
  confirm: [fields: ExifWriteRequest]
  cancel: []
}>()

const loading = ref(false)
const submitAttempted = ref(false)
const submitNotice = ref('')

type FieldKey =
  | 'datetime'
  | 'cameraMake'
  | 'cameraModel'
  | 'lensModel'
  | 'focalLength'
  | 'shutterSpeed'
  | 'aperture'
  | 'iso'
  | 'latitude'
  | 'longitude'

const ALL_KEYS: FieldKey[] = [
  'datetime',
  'cameraMake',
  'cameraModel',
  'lensModel',
  'focalLength',
  'shutterSpeed',
  'aperture',
  'iso',
  'latitude',
  'longitude',
]

function emptyForm(): Record<FieldKey, string> {
  return {
    datetime: '',
    cameraMake: '',
    cameraModel: '',
    lensModel: '',
    focalLength: '',
    shutterSpeed: '',
    aperture: '',
    iso: '',
    latitude: '',
    longitude: '',
  }
}

const form = reactive<Record<FieldKey, string>>(emptyForm())
const initial = reactive<Record<FieldKey, string>>(emptyForm())
const mixed = reactive<Record<FieldKey, boolean>>({
  datetime: false,
  cameraMake: false,
  cameraModel: false,
  lensModel: false,
  focalLength: false,
  shutterSpeed: false,
  aperture: false,
  iso: false,
  latitude: false,
  longitude: false,
})
const touched = reactive<Record<FieldKey, boolean>>({
  datetime: false,
  cameraMake: false,
  cameraModel: false,
  lensModel: false,
  focalLength: false,
  shutterSpeed: false,
  aperture: false,
  iso: false,
  latitude: false,
  longitude: false,
})

function extractRawField(img: ImageGroup, key: FieldKey): string {
  const e = img.exifInfo
  if (!e) return ''
  switch (key) {
    case 'datetime': return e.datetime ?? ''
    case 'cameraMake': return e.cameraMake ?? ''
    case 'cameraModel': return e.cameraModel ?? ''
    case 'lensModel': return e.lensModel ?? ''
    case 'focalLength': return e.focalLength != null ? String(e.focalLength) : ''
    case 'shutterSpeed': return e.shutterSpeed ?? ''
    case 'aperture': return e.aperture != null ? String(e.aperture) : ''
    case 'iso': return e.iso != null ? String(e.iso) : ''
    case 'latitude': return e.gpsLatitude != null ? String(Number(e.gpsLatitude.toFixed(6))) : ''
    case 'longitude': return e.gpsLongitude != null ? String(Number(e.gpsLongitude.toFixed(6))) : ''
  }
}

function hydrateFromSelection() {
  submitAttempted.value = false
  submitNotice.value = ''
  const imgs = props.selectedImages
  for (const key of ALL_KEYS) {
    touched[key] = false
    if (imgs.length === 0) {
      form[key] = ''
      initial[key] = ''
      mixed[key] = false
      continue
    }
    const values = imgs.map(img => extractRawField(img, key))
    const first = values[0]
    const allSame = values.every(v => v === first)
    if (allSame) {
      form[key] = first
      initial[key] = first
      mixed[key] = false
    } else {
      form[key] = ''
      initial[key] = ''
      mixed[key] = true
    }
  }
}

watch(
  () => props.visible,
  (isOpen) => {
    if (isOpen) hydrateFromSelection()
  },
  { immediate: true },
)

const totalFileCount = computed(() =>
  props.selectedImages.reduce((sum, img) => {
    const count = img.allPaths?.length || ([img.jpgPath, img.rawPath].filter(Boolean).length)
    return sum + count
  }, 0),
)

const dialogSubtitle = computed(() => {
  const n = props.selectedImages.length
  if (n <= 1) return '修改选中照片的 EXIF 元数据；未改动的字段将保持原值不变'
  return `将批量写入选中的 ${n} 张照片（共 ${totalFileCount.value} 个文件）；留空或未改动的字段保持原值`
})

// ── Validation（失焦后或提交时再提示，避免输入中途实时爆红）────────────────

const isValidLatitude = computed(() => {
  const s = form.latitude.trim()
  if (s === '') return true
  const v = Number(s)
  return !Number.isNaN(v) && v >= -90 && v <= 90
})

const isValidLongitude = computed(() => {
  const s = form.longitude.trim()
  if (s === '') return true
  const v = Number(s)
  return !Number.isNaN(v) && v >= -180 && v <= 180
})

const isValidShutterSpeed = computed(() => {
  const s = form.shutterSpeed.trim()
  if (s === '') return true
  if (s.includes('/')) {
    const parts = s.split('/')
    if (parts.length !== 2) return false
    const num = Number(parts[0].trim())
    const denom = Number(parts[1].trim())
    return Number.isInteger(num) && Number.isInteger(denom) && num > 0 && denom > 0
  }
  const v = Number(s)
  return !Number.isNaN(v) && v > 0
})

const isValidFocalLength = computed(() => {
  const s = form.focalLength.trim()
  if (s === '') return true
  const v = Number(s)
  return !Number.isNaN(v) && v > 0
})

const isValidAperture = computed(() => {
  const s = form.aperture.trim()
  if (s === '') return true
  const v = Number(s)
  return !Number.isNaN(v) && v > 0
})

const isValidIso = computed(() => {
  const s = form.iso.trim()
  if (s === '') return true
  const v = Number(s)
  return Number.isInteger(v) && v > 0 && v <= 65535
})

const isValidDatetime = computed(() => {
  const s = form.datetime.trim()
  if (s === '') return true
  return /^\d{4}[:\-]\d{2}[:\-]\d{2} \d{2}:\d{2}:\d{2}$/.test(s)
})

function isChanged(key: FieldKey): boolean {
  const cur = form[key].trim()
  if (cur === '') return false
  return mixed[key] || cur !== initial[key].trim()
}

const changedCount = computed(() => ALL_KEYS.filter(isChanged).length)

const allValid = computed(() => (
  isValidLatitude.value &&
  isValidLongitude.value &&
  isValidShutterSpeed.value &&
  isValidFocalLength.value &&
  isValidAperture.value &&
  isValidIso.value &&
  isValidDatetime.value
))

function showError(key: FieldKey, valid: boolean): boolean {
  return !valid && (touched[key] || submitAttempted.value)
}

function placeholderFor(key: FieldKey, fallback: string): string {
  return mixed[key] ? '〈多个不同值，留空保持原值〉' : fallback
}

const latSuffix = computed(() => {
  const v = Number(form.latitude.trim())
  if (form.latitude.trim() !== '' && !Number.isNaN(v) && v < 0) return '°S'
  return '°N'
})

const lngSuffix = computed(() => {
  const v = Number(form.longitude.trim())
  if (form.longitude.trim() !== '' && !Number.isNaN(v) && v < 0) return '°W'
  return '°E'
})

watch(changedCount, (count) => {
  if (count > 0 && submitNotice.value) submitNotice.value = ''
})

// ── Actions ──────────────────────────────────────────────────────────────────

function handleConfirm() {
  if (loading.value) return
  submitAttempted.value = true

  if (!allValid.value) {
    submitNotice.value = '请先修正标红字段的格式后再保存'
    return
  }

  if (changedCount.value === 0) {
    submitNotice.value = '尚未修改任何字段'
    return
  }

  submitNotice.value = ''

  let dt: string | null = null
  if (isChanged('datetime')) {
    dt = form.datetime.trim().replace(/^(\d{4})-(\d{2})-(\d{2})/, '$1:$2:$3')
  }

  const fields: ExifWriteRequest = {
    datetime: dt,
    cameraMake: isChanged('cameraMake') ? form.cameraMake.trim() : null,
    cameraModel: isChanged('cameraModel') ? form.cameraModel.trim() : null,
    lensModel: isChanged('lensModel') ? form.lensModel.trim() : null,
    focalLength: isChanged('focalLength') ? parseFloat(form.focalLength.trim()) : null,
    shutterSpeed: isChanged('shutterSpeed') ? form.shutterSpeed.trim() : null,
    aperture: isChanged('aperture') ? parseFloat(form.aperture.trim()) : null,
    iso: isChanged('iso') ? parseInt(form.iso.trim(), 10) : null,
    gpsLatitude: isChanged('latitude') ? parseFloat(form.latitude.trim()) : null,
    gpsLongitude: isChanged('longitude') ? parseFloat(form.longitude.trim()) : null,
  }

  emit('confirm', fields)
}

function handleCancel() {
  if (loading.value) return
  emit('cancel')
}

async function openGpsLookup() {
  try {
    await openUrl('https://www.bchrt.com/tools/latitude-longitude-query/')
  } catch (e) {
    console.error('Failed to open GPS lookup URL:', e)
  }
}

function reset() {
  Object.assign(form, emptyForm())
  Object.assign(initial, emptyForm())
  for (const key of ALL_KEYS) {
    mixed[key] = false
    touched[key] = false
  }
  submitAttempted.value = false
  submitNotice.value = ''
  loading.value = false
}

defineExpose({ loading, reset })
</script>

<template>
  <Dialog :open="visible" @update:open="(open) => !open && handleCancel()">
    <DialogContent
      :show-close-button="false"
      class="sm:max-w-[680px] p-0 overflow-hidden exif-dialog"
    >
      <!-- Header -->
      <DialogHeader class="px-6 pt-5 pb-4 border-b border-border">
        <div class="flex items-center gap-3">
          <div class="flex items-center justify-center w-10 h-10 rounded-md bg-secondary text-foreground border border-border shrink-0">
            <FileEdit class="h-5 w-5" aria-hidden="true" />
          </div>
          <div class="flex flex-col gap-0.5 min-w-0">
            <DialogTitle>修改 EXIF 信息</DialogTitle>
            <DialogDescription>{{ dialogSubtitle }}</DialogDescription>
          </div>
        </div>
      </DialogHeader>

      <!-- Form body -->
      <form class="contents" @submit.prevent="handleConfirm">
        <div class="px-6 py-5 grid grid-cols-2 gap-x-4 gap-y-4">
          <!-- 拍摄时间 -->
          <Field :data-invalid="showError('datetime', isValidDatetime) || undefined">
            <FieldLabel for="exif-datetime" class="flex items-center gap-1.5">
              <Calendar class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              拍摄时间
            </FieldLabel>
            <Input
              id="exif-datetime"
              v-model="form.datetime"
              type="text"
              :placeholder="placeholderFor('datetime', '2024:06:01 12:00:00')"
              :disabled="loading"
              :aria-invalid="showError('datetime', isValidDatetime)"
              :aria-describedby="showError('datetime', isValidDatetime) ? 'exif-datetime-err' : undefined"
              :class="showError('datetime', isValidDatetime) ? 'border-destructive focus-visible:ring-destructive' : ''"
              @blur="touched.datetime = true"
            />
            <FieldError v-if="showError('datetime', isValidDatetime)" id="exif-datetime-err">
              格式应为 YYYY:MM:DD HH:MM:SS（或使用 - 分隔日期）
            </FieldError>
          </Field>

          <!-- 相机品牌 -->
          <Field>
            <FieldLabel for="exif-make" class="flex items-center gap-1.5">
              <Camera class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              相机品牌
            </FieldLabel>
            <Input
              id="exif-make"
              v-model="form.cameraMake"
              type="text"
              :placeholder="placeholderFor('cameraMake', '例如: FUJIFILM')"
              :disabled="loading"
            />
          </Field>

          <!-- 相机型号 -->
          <Field>
            <FieldLabel for="exif-model" class="flex items-center gap-1.5">
              <Camera class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              相机型号
            </FieldLabel>
            <Input
              id="exif-model"
              v-model="form.cameraModel"
              type="text"
              :placeholder="placeholderFor('cameraModel', '例如: X-T5')"
              :disabled="loading"
            />
          </Field>

          <!-- 镜头型号 -->
          <Field>
            <FieldLabel for="exif-lens" class="flex items-center gap-1.5">
              <Ruler class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              镜头型号
            </FieldLabel>
            <Input
              id="exif-lens"
              v-model="form.lensModel"
              type="text"
              :placeholder="placeholderFor('lensModel', '例如: XF 16-55mm F2.8 R LM WR')"
              :disabled="loading"
            />
          </Field>

          <!-- 焦距 -->
          <Field :data-invalid="showError('focalLength', isValidFocalLength) || undefined">
            <FieldLabel for="exif-focal" class="flex items-center gap-1.5">
              <Gauge class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              焦距 (mm)
            </FieldLabel>
            <Input
              id="exif-focal"
              v-model="form.focalLength"
              type="text"
              :placeholder="placeholderFor('focalLength', '例如: 35')"
              :disabled="loading"
              :aria-invalid="showError('focalLength', isValidFocalLength)"
              :aria-describedby="showError('focalLength', isValidFocalLength) ? 'exif-focal-err' : undefined"
              :class="showError('focalLength', isValidFocalLength) ? 'border-destructive focus-visible:ring-destructive' : ''"
              @blur="touched.focalLength = true"
            />
            <FieldError v-if="showError('focalLength', isValidFocalLength)" id="exif-focal-err">
              请输入大于 0 的数字
            </FieldError>
          </Field>

          <!-- 光圈值 -->
          <Field :data-invalid="showError('aperture', isValidAperture) || undefined">
            <FieldLabel for="exif-aperture" class="flex items-center gap-1.5">
              <Aperture class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              光圈 (f/)
            </FieldLabel>
            <Input
              id="exif-aperture"
              v-model="form.aperture"
              type="text"
              :placeholder="placeholderFor('aperture', '例如: 2.8')"
              :disabled="loading"
              :aria-invalid="showError('aperture', isValidAperture)"
              :aria-describedby="showError('aperture', isValidAperture) ? 'exif-aperture-err' : undefined"
              :class="showError('aperture', isValidAperture) ? 'border-destructive focus-visible:ring-destructive' : ''"
              @blur="touched.aperture = true"
            />
            <FieldError v-if="showError('aperture', isValidAperture)" id="exif-aperture-err">
              请输入大于 0 的数字
            </FieldError>
          </Field>

          <!-- 快门速度 -->
          <Field :data-invalid="showError('shutterSpeed', isValidShutterSpeed) || undefined">
            <FieldLabel for="exif-shutter" class="flex items-center gap-1.5">
              <Clock class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              快门速度
            </FieldLabel>
            <Input
              id="exif-shutter"
              v-model="form.shutterSpeed"
              type="text"
              :placeholder="placeholderFor('shutterSpeed', '例如: 1/500 或 2')"
              :disabled="loading"
              :aria-invalid="showError('shutterSpeed', isValidShutterSpeed)"
              :aria-describedby="showError('shutterSpeed', isValidShutterSpeed) ? 'exif-shutter-err' : undefined"
              :class="showError('shutterSpeed', isValidShutterSpeed) ? 'border-destructive focus-visible:ring-destructive' : ''"
              @blur="touched.shutterSpeed = true"
            />
            <FieldError v-if="showError('shutterSpeed', isValidShutterSpeed)" id="exif-shutter-err">
              格式应为正分数或正数，例如 1/500 或 2
            </FieldError>
          </Field>

          <!-- ISO -->
          <Field :data-invalid="showError('iso', isValidIso) || undefined">
            <FieldLabel for="exif-iso" class="flex items-center gap-1.5">
              <span class="text-muted-foreground font-semibold text-xs">ISO</span>
              感光度
            </FieldLabel>
            <Input
              id="exif-iso"
              v-model="form.iso"
              type="text"
              :placeholder="placeholderFor('iso', '例如: 400')"
              :disabled="loading"
              :aria-invalid="showError('iso', isValidIso)"
              :aria-describedby="showError('iso', isValidIso) ? 'exif-iso-err' : undefined"
              :class="showError('iso', isValidIso) ? 'border-destructive focus-visible:ring-destructive' : ''"
              @blur="touched.iso = true"
            />
            <FieldError v-if="showError('iso', isValidIso)" id="exif-iso-err">
              请输入 1–65535 之间的整数
            </FieldError>
          </Field>

          <!-- GPS 分隔线 -->
          <div class="col-span-2 border-t border-border pt-3 flex items-center justify-between">
            <p class="text-xs text-muted-foreground font-medium">GPS 坐标（负值表示南纬 / 西经）</p>
            <button
              type="button"
              class="gps-link"
              @click="openGpsLookup"
            >
              <span>查找 GPS 坐标</span>
              <ExternalLink class="h-3 w-3" aria-hidden="true" />
            </button>
          </div>

          <!-- 纬度 -->
          <Field :data-invalid="showError('latitude', isValidLatitude) || undefined">
            <FieldLabel for="exif-lat" class="flex items-center gap-1.5">
              <Compass class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              纬度 Latitude
            </FieldLabel>
            <div class="relative">
              <Input
                id="exif-lat"
                v-model="form.latitude"
                type="text"
                :placeholder="placeholderFor('latitude', '例如: 39.9042')"
                :disabled="loading"
                class="pr-9"
                :aria-invalid="showError('latitude', isValidLatitude)"
                :aria-describedby="showError('latitude', isValidLatitude) ? 'exif-lat-err' : undefined"
                :class="showError('latitude', isValidLatitude) ? 'border-destructive focus-visible:ring-destructive' : ''"
                @blur="touched.latitude = true"
              />
              <span class="absolute right-3 top-1/2 -translate-y-1/2 text-xs text-muted-foreground font-medium pointer-events-none">
                {{ latSuffix }}
              </span>
            </div>
            <FieldError v-if="showError('latitude', isValidLatitude)" id="exif-lat-err">
              纬度必须在 -90 到 90 之间
            </FieldError>
          </Field>

          <!-- 经度 -->
          <Field :data-invalid="showError('longitude', isValidLongitude) || undefined">
            <FieldLabel for="exif-lng" class="flex items-center gap-1.5">
              <Navigation class="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
              经度 Longitude
            </FieldLabel>
            <div class="relative">
              <Input
                id="exif-lng"
                v-model="form.longitude"
                type="text"
                :placeholder="placeholderFor('longitude', '例如: 116.4074')"
                :disabled="loading"
                class="pr-9"
                :aria-invalid="showError('longitude', isValidLongitude)"
                :aria-describedby="showError('longitude', isValidLongitude) ? 'exif-lng-err' : undefined"
                :class="showError('longitude', isValidLongitude) ? 'border-destructive focus-visible:ring-destructive' : ''"
                @blur="touched.longitude = true"
              />
              <span class="absolute right-3 top-1/2 -translate-y-1/2 text-xs text-muted-foreground font-medium pointer-events-none">
                {{ lngSuffix }}
              </span>
            </div>
            <FieldError v-if="showError('longitude', isValidLongitude)" id="exif-lng-err">
              经度必须在 -180 到 180 之间
            </FieldError>
          </Field>
        </div>

        <!-- Footer -->
        <DialogFooter class="px-6 py-4 border-t border-border bg-muted/40 flex items-center justify-between sm:justify-between">
          <p v-if="submitNotice" role="alert" class="text-xs text-destructive">
            {{ submitNotice }}
          </p>
          <p v-else class="text-xs text-muted-foreground tabular-nums">
            {{ changedCount > 0 ? `已修改 ${changedCount} 项字段` : '仅写入已修改的字段' }}
          </p>
          <div class="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              :disabled="loading"
              @click="handleCancel"
            >
              取消
            </Button>
            <Button
              type="submit"
              :disabled="loading"
            >
              <Loader2 v-if="loading" class="mr-2 h-4 w-4 animate-spin" aria-hidden="true" />
              <FileEdit v-else class="mr-2 h-4 w-4" aria-hidden="true" />
              {{ loading ? '保存中…' : '确认修改' }}
            </Button>
          </div>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>

<style scoped>
.gps-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--selection-accent);
  font-size: var(--font-size-xs);
  cursor: pointer;
}

.gps-link:hover {
  text-decoration: underline;
}
</style>
