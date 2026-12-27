import type { FocalStatRecord } from '../types/exif'

export type FocalBucketId =
  | 'ultra-wide'
  | '24mm'
  | '28mm'
  | '35mm'
  | '40mm'
  | '50mm'
  | '85mm'
  | '135mm'
  | 'super-tele'
  | 'unconverted'
  | 'unknown'

export interface FocalBucketDef {
  id: FocalBucketId
  label: string
  rangeHint: string
  /// 是否属于具体光学焦段（用于区分正常焦段与“未换算 / 未知”）
  isOptical: boolean
}

export const FOCAL_BUCKETS: readonly FocalBucketDef[] = [
  { id: 'ultra-wide', label: '超广', rangeHint: '< 24mm', isOptical: true },
  { id: '24mm', label: '24mm 左右', rangeHint: '24–26mm', isOptical: true },
  { id: '28mm', label: '28mm 左右', rangeHint: '27–31mm', isOptical: true },
  { id: '35mm', label: '35mm 左右', rangeHint: '32–37mm', isOptical: true },
  { id: '40mm', label: '40mm 左右', rangeHint: '38–45mm', isOptical: true },
  { id: '50mm', label: '50mm 左右', rangeHint: '46–64mm', isOptical: true },
  { id: '85mm', label: '85mm 左右', rangeHint: '65–105mm', isOptical: true },
  { id: '135mm', label: '135mm 左右', rangeHint: '106–165mm', isOptical: true },
  { id: 'super-tele', label: '超长焦', rangeHint: '> 165mm', isOptical: true },
  { id: 'unconverted', label: '未换算（仅物理焦距）', rangeHint: '画幅未知', isOptical: false },
  { id: 'unknown', label: '未知焦段', rangeHint: '无焦距信息', isOptical: false },
] as const

export const FOCAL_BUCKET_MAP: Record<FocalBucketId, FocalBucketDef> = Object.fromEntries(
  FOCAL_BUCKETS.map(b => [b.id, b]),
) as Record<FocalBucketId, FocalBucketDef>

export type SensorFormatCategory = '135' | '120' | 'other'

export interface SensorFormatPreset {
  id: string
  /// 写入 EXIF `UserComment`（`Format: <code>`）的规范 ASCII 标识
  code: string
  category: SensorFormatCategory
  label: string
  shortLabel: string
  /// 实际成像画幅尺寸说明（用于照片信息面板与 tooltip 展示）
  dimensionsLabel: string
  cropFactor: number
  /// 预期原始长边/短边比例（用于弹窗长宽比智能提示）
  expectedAspect?: number
}

/// 常见胶片与数码画幅裁切系数（统一按 35mm 全画幅对角线 43.27mm 换算）
export const SENSOR_FORMAT_PRESETS: readonly SensorFormatPreset[] = [
  // ── 135 胶片画幅 ──────────────────────────────────────────────────────────
  {
    id: 'ff135',
    code: '135',
    category: '135',
    label: '135 全格 (1×)',
    shortLabel: '135 (1×)',
    dimensionsLabel: '36×24mm',
    cropFactor: 1.0,
    expectedAspect: 1.5,
  },
  {
    id: 'half135',
    code: '135-Half',
    category: '135',
    label: '135 半格 (1.44×)',
    shortLabel: '半格 (1.44×)',
    dimensionsLabel: '18×24mm',
    cropFactor: 1.44,
    expectedAspect: 1.33,
  },
  {
    id: 'xpan',
    code: '24x65',
    category: '135',
    label: '24×65 XPan (0.62×)',
    shortLabel: 'XPan (0.62×)',
    dimensionsLabel: '65×24mm',
    cropFactor: 0.62,
    expectedAspect: 2.71,
  },

  // ── 120 中画幅（含常见可换后背：6×4.5 / 6×6 / 135W 宽幅后背 / 6×7 / 6×8 / 6×9）──
  {
    id: 'mf645',
    code: '6x4.5',
    category: '120',
    label: '6×4.5 (0.62×)',
    shortLabel: '6×4.5 (0.62×)',
    dimensionsLabel: '56×41.5mm',
    cropFactor: 0.62,
    expectedAspect: 1.35,
  },
  {
    id: 'mf66',
    code: '6x6',
    category: '120',
    label: '6×6 (0.55×)',
    shortLabel: '6×6 (0.55×)',
    dimensionsLabel: '56×56mm',
    cropFactor: 0.55,
    expectedAspect: 1.0,
  },
  {
    id: 'mf135w',
    code: '135W',
    category: '120',
    label: '135W 宽幅后背 (0.71×)',
    shortLabel: '135W (0.71×)',
    dimensionsLabel: '56×24mm',
    cropFactor: 0.71,
    expectedAspect: 2.33,
  },
  {
    id: 'mf67',
    code: '6x7',
    category: '120',
    label: '6×7 (0.50×)',
    shortLabel: '6×7 (0.50×)',
    dimensionsLabel: '56×70mm',
    cropFactor: 0.5,
    expectedAspect: 1.25,
  },
  {
    id: 'mf68',
    code: '6x8',
    category: '120',
    label: '6×8 (0.46×)',
    shortLabel: '6×8 (0.46×)',
    dimensionsLabel: '56×76mm',
    cropFactor: 0.46,
    expectedAspect: 1.36,
  },
  {
    id: 'mf69',
    code: '6x9',
    category: '120',
    label: '6×9 (0.43×)',
    shortLabel: '6×9 (0.43×)',
    dimensionsLabel: '56×84mm',
    cropFactor: 0.43,
    expectedAspect: 1.5,
  },

  // ── 其他（大画幅 / 数码传感器 / 宽幅后背）──────────────────────────────────
  {
    id: 'mf612',
    code: '6x12',
    category: 'other',
    label: '6×12 宽幅 (0.34×)',
    shortLabel: '6×12 (0.34×)',
    dimensionsLabel: '56×112mm',
    cropFactor: 0.34,
    expectedAspect: 2.0,
  },
  {
    id: 'lf45',
    code: '4x5',
    category: 'other',
    label: '4×5 大画幅 (0.28×)',
    shortLabel: '4×5 (0.28×)',
    dimensionsLabel: '120×96mm',
    cropFactor: 0.28,
    expectedAspect: 1.25,
  },
  {
    id: 'mf4433',
    code: '44x33',
    category: 'other',
    label: '44×33 中画幅 (0.79×)',
    shortLabel: '44×33 (0.79×)',
    dimensionsLabel: '44×33mm',
    cropFactor: 0.79,
    expectedAspect: 1.33,
  },
  {
    id: 'apsc',
    code: 'APS-C',
    category: 'other',
    label: 'APS-C (1.5×)',
    shortLabel: 'APS-C (1.5×)',
    dimensionsLabel: '23.5×15.6mm',
    cropFactor: 1.5,
    expectedAspect: 1.5,
  },
  {
    id: 'canon-apsc',
    code: 'Canon-APS-C',
    category: 'other',
    label: '佳能 APS-C (1.6×)',
    shortLabel: '佳能 (1.6×)',
    dimensionsLabel: '22.3×14.9mm',
    cropFactor: 1.6,
    expectedAspect: 1.5,
  },
  {
    id: 'm43',
    code: 'M4/3',
    category: 'other',
    label: 'M4/3 (2.0×)',
    shortLabel: 'M4/3 (2×)',
    dimensionsLabel: '17.3×13mm',
    cropFactor: 2.0,
    expectedAspect: 1.33,
  },
  {
    id: 'one-inch',
    code: '1-inch',
    category: 'other',
    label: '1 英寸 (2.7×)',
    shortLabel: '1" (2.7×)',
    dimensionsLabel: '13.2×8.8mm',
    cropFactor: 2.7,
    expectedAspect: 1.5,
  },
] as const

/// 将 EXIF 中存储的画幅文本（兼容 `6x6`、`6×6`、`645`、`6x4.5`、`135W`、`135` 等写法）解析为标准画幅定义。
export function findFilmFormatPreset(raw?: string | null): SensorFormatPreset | null {
  if (!raw) return null
  const compact = raw
    .trim()
    .toLowerCase()
    .replace(/×/g, 'x')
    .replace(/[\s_]+/g, '')
  if (!compact) return null

  const aliasToCode: Record<string, string> = {
    '135': '135',
    '35mm': '135',
    'fullframe': '135',
    'ff': '135',
    '135-half': '135-Half',
    '135half': '135-Half',
    'half': '135-Half',
    '半格': '135-Half',
    '24x65': '24x65',
    'xpan': '24x65',
    'tx1': '24x65',
    '6x4.5': '6x4.5',
    '6x45': '6x4.5',
    '645': '6x4.5',
    '6x6': '6x6',
    '66': '6x6',
    '135w': '135W',
    '24x56': '135W',
    '56x24': '135W',
    '6x7': '6x7',
    '67': '6x7',
    '6x8': '6x8',
    '68': '6x8',
    '6x9': '6x9',
    '69': '6x9',
    '6x12': '6x12',
    '4x5': '4x5',
    '44x33': '44x33',
    'gfx': '44x33',
    'aps-c': 'APS-C',
    'apsc': 'APS-C',
    'canon-aps-c': 'Canon-APS-C',
    'm4/3': 'M4/3',
    'm43': 'M4/3',
    'mft': 'M4/3',
    '1-inch': '1-inch',
    '1inch': '1-inch',
  }

  const targetCode = aliasToCode[compact]
  if (targetCode) {
    return SENSOR_FORMAT_PRESETS.find(p => p.code === targetCode) ?? null
  }
  return (
    SENSOR_FORMAT_PRESETS.find(
      p => p.code.toLowerCase() === compact || p.id.toLowerCase() === compact,
    ) ?? null
  )
}

/// 将画幅标识格式化为简洁的展示文本（如 `6x6` → `6×6`，`6x4.5` → `6×4.5`，`135W` → `135W`）。
export function formatFilmFormatBadge(raw?: string | null): string | null {
  if (!raw?.trim()) return null
  const preset = findFilmFormatPreset(raw)
  if (!preset) return raw.trim()
  switch (preset.code) {
    case '135': return '135'
    case '135-Half': return '135 半格'
    case '24x65': return 'XPan'
    case '6x4.5': return '6×4.5'
    case '6x6': return '6×6'
    case '135W': return '135W'
    case '6x7': return '6×7'
    case '6x8': return '6×8'
    case '6x9': return '6×9'
    case '6x12': return '6×12'
    case '4x5': return '4×5'
    case '44x33': return '44×33'
    default: return preset.code
  }
}

export interface AspectRatioGuidance {
  ratioLabel: string
  recommendedIds: string[]
  avgRatio: number
}

/// 根据选中照片的像素宽高比推断常见胶片画幅提示（用于辅助选后背画幅，不强行覆盖）。
export function detectAspectRatioGuidance(
  dims: ReadonlyArray<{ width: number | null; height: number | null }>,
): AspectRatioGuidance | null {
  const ratios: number[] = []
  for (const d of dims) {
    if (d.width && d.height && d.width > 0 && d.height > 0) {
      ratios.push(Math.max(d.width, d.height) / Math.min(d.width, d.height))
    }
  }
  if (ratios.length === 0) return null
  const minR = Math.min(...ratios)
  const maxR = Math.max(...ratios)
  // 若选中照片混杂完全不同的长宽比，不做单一推荐
  if (maxR - minR > 0.25) return null

  const avg = ratios.reduce((s, r) => s + r, 0) / ratios.length
  if (avg >= 0.94 && avg <= 1.07) {
    return { ratioLabel: '1:1', recommendedIds: ['mf66'], avgRatio: avg }
  }
  if (avg >= 2.15 && avg <= 2.52) {
    return { ratioLabel: '2.33:1 宽幅', recommendedIds: ['mf135w'], avgRatio: avg }
  }
  if (avg >= 2.53 && avg <= 2.95) {
    return { ratioLabel: '2.7:1 宽幅', recommendedIds: ['xpan'], avgRatio: avg }
  }
  if (avg >= 1.29 && avg <= 1.40) {
    return { ratioLabel: '4:3', recommendedIds: ['mf645', 'mf4433', 'half135'], avgRatio: avg }
  }
  if (avg >= 1.19 && avg <= 1.28) {
    return { ratioLabel: '5:4', recommendedIds: ['mf67', 'lf45'], avgRatio: avg }
  }
  if (avg >= 1.43 && avg <= 1.58) {
    return { ratioLabel: '3:2', recommendedIds: ['ff135', 'mf69'], avgRatio: avg }
  }
  return null
}

export interface CameraCropMapping {
  label: string
  cropFactor: number
  formatLabel: string
}

export type FocalSource =
  | 'exif35'
  | 'film-format'
  | 'user-map'
  | 'camera-rule'
  | 'focal-plane'
  | 'none'

export interface FocalResolveInput {
  focalLength35mm?: number | null
  focalLength?: number | null
  filmFormat?: string | null
  cameraMake?: string | null
  cameraModel?: string | null
  focalPlaneCropFactor?: number | null
}

export interface ResolvedFocal {
  equivMm: number | null
  source: FocalSource
  cropFactor: number | null
  bucketId: FocalBucketId
  cameraKey: string | null
  cameraLabel: string | null
}

/// 将等效焦距（mm）四舍五入后落入标准摄影焦段桶。
export function focalMmToBucketId(equivMm: number): FocalBucketId {
  const mm = Math.round(equivMm)
  if (mm < 24) return 'ultra-wide'
  if (mm <= 26) return '24mm'
  if (mm <= 31) return '28mm'
  if (mm <= 37) return '35mm'
  if (mm <= 45) return '40mm'
  if (mm <= 64) return '50mm'
  if (mm <= 105) return '85mm'
  if (mm <= 165) return '135mm'
  return 'super-tele'
}

/// 生成供展示的相机名称（若 model 已包含 make 前缀则去重，避免 "FUJIFILM FUJIFILM X-T5"）。
export function formatCameraDisplayName(
  make?: string | null,
  model?: string | null,
): string | null {
  const m1 = (make ?? '').trim()
  const m2 = (model ?? '').trim()
  if (!m1 && !m2) return null
  if (!m1) return m2
  if (!m2) return m1
  if (m2.toLowerCase().startsWith(m1.toLowerCase())) return m2
  return `${m1} ${m2}`
}

/// 归一化相机字符串作为查找键（忽略大小写、空白、连字符、斜杠与下划线）。
export function normalizeCameraKey(
  make?: string | null,
  model?: string | null,
): string | null {
  const display = formatCameraDisplayName(make, model)
  if (!display) return null
  const key = display
    .toLowerCase()
    .replace(/[\s\-_/\\·•,.()（）]+/g, '')
  return key || null
}

interface CropRule {
  test: (compact: string, spaced: string) => boolean
  cropFactor: number
}

/// 中英文双语常见相机画幅识别规则（更具体的规则靠前，避免跨画幅误命中）。
const BUILTIN_CAMERA_CROP_RULES: readonly CropRule[] = [
  // ── 显式画幅标记（用户手填 "6x6"、"6×7"、"645"、"135" 等）──────────────────
  { test: c => /(6x6|6×6|12066)/.test(c), cropFactor: 0.55 },
  { test: c => /(6x7|6×7)/.test(c), cropFactor: 0.50 },
  { test: c => /(6x9|6×9)/.test(c), cropFactor: 0.43 },
  { test: c => /(6x45|6×45|645)/.test(c), cropFactor: 0.62 },
  { test: c => /(apsc|aps-c)/.test(c), cropFactor: 1.5 },

  // ── 哈苏 Hasselblad（先区分 44×33 数码中画幅，再匹配 6×6 V 系统）─────────────
  { test: c => /(hasselblad|哈苏).*(x1d|x2d|907x|cfv)/.test(c) || /^(x1d|x2d|907x)/.test(c), cropFactor: 0.79 },
  { test: c => /(hasselblad|哈苏).*(h1|h2|h3|h4|h5|h6)/.test(c), cropFactor: 0.64 },
  { test: c => /(hasselblad|哈苏).*(500|501|503|553|555|200|201|202|203|205|2000|2003|swc|elm|elx|cm)/.test(c), cropFactor: 0.55 },
  { test: c => /^(500cm|500c|501cm|503cx|503cw|503cxi|203fe|205fcc|903swc|905swc|swc)$/.test(c), cropFactor: 0.55 },

  // ── 禄来 Rollei（先区分 135 的 Rollei 35，再匹配 6×6 双反/单反）───────────────
  { test: c => /(rollei|禄来|禄莱).*35/.test(c), cropFactor: 1.0 },
  { test: c => /(rolleiflex|rolleicord|sl66|slx|6008|6006|6003|6001|hy6|禄来|禄莱)/.test(c), cropFactor: 0.55 },

  // ── 其他 6×6 中画幅胶片机身 ───────────────────────────────────────────────
  { test: c => /(bronica|勃朗尼卡|碧浪之家).*(sq|s2|ec)/.test(c), cropFactor: 0.55 },
  { test: c => /(bronica|勃朗尼卡).*(etr)/.test(c), cropFactor: 0.62 },
  { test: c => /(bronica|勃朗尼卡).*(gs1)/.test(c), cropFactor: 0.50 },
  { test: c => /(mamiya|玛米亚|马米亚).*(c220|c330|c33|c22|mamiya6|玛米亚6|马米亚6)/.test(c) || /^mamiya6/.test(c), cropFactor: 0.55 },
  { test: c => /(mamiya|玛米亚|马米亚).*(rb67|rz67|mamiya7|玛米亚7|马米亚7)/.test(c) || /^(rb67|rz67|mamiya7)/.test(c), cropFactor: 0.50 },
  { test: c => /(mamiya|玛米亚|马米亚).*(645)/.test(c) || /^m645/.test(c), cropFactor: 0.62 },
  { test: c => /(yashica|雅西卡).*(mat|124|635|双反|tlr)/.test(c), cropFactor: 0.55 },
  { test: c => /(seagull|海鸥).*(4a|4b|4c|4|双反)/.test(c), cropFactor: 0.55 },
  { test: c => /(pentaconsix|宾得康|kiev60|kiev88|基辅60|基辅88|holga|lubitel|科瓦six|kowasix)/.test(c), cropFactor: 0.55 },

  // ── 宾得 Pentax ──────────────────────────────────────────────────────────
  { test: c => /(pentax|宾得).*(67|6x7|6×7)/.test(c) || /^p67/.test(c), cropFactor: 0.50 },
  { test: c => /(pentax|宾得).*(645)/.test(c), cropFactor: 0.62 },
  { test: c => /(pentax|宾得).*(17|半格)/.test(c), cropFactor: 1.44 },
  { test: c => /(pentax|宾得).*(k1000|mx|lx|me|kx|km|spotmatic|sp|k1|k1ii|mz|esp)/.test(c), cropFactor: 1.0 },

  // ── 富士 Fujifilm（44×33 GFX / 120 胶片 / 135 胶片 / APS-C X）──────────────
  { test: c => /(fuji|富士).*gfx/.test(c) || /^gfx/.test(c), cropFactor: 0.79 },
  { test: c => /(fuji|富士).*(gw690|gsw690|gl690)/.test(c), cropFactor: 0.43 },
  { test: c => /(fuji|富士).*(gw670|gsw670|gf670|gx680)/.test(c), cropFactor: 0.50 },
  { test: c => /(fuji|富士).*(ga645|gs645)/.test(c), cropFactor: 0.62 },
  { test: c => /(fuji|富士).*(klasse|natura|tiara|cardia|tx1|tx2|xpan)/.test(c), cropFactor: 1.0 },
  { test: c => /(fuji|富士).*(xt|xpro|xe|xh|xs|xm|xa|x100|x70|xf10|x30|x20|x10)/.test(c) || /^(xt[1-5]|xpro[1-3]|xe[1-4]|xh[12]|xs10|xs20|x100)/.test(c), cropFactor: 1.5 },

  // ── 徕卡 Leica ───────────────────────────────────────────────────────────
  { test: c => /(leica|徕卡|莱卡).*(s2|s3|s006|s007)/.test(c), cropFactor: 0.80 },
  { test: c => /(leica|徕卡|莱卡).*(tl|cl2017|x1|x2|xvario|t701)/.test(c), cropFactor: 1.5 },
  { test: c => /(leica|徕卡|莱卡).*(m[1-9]|m10|m11|mp|ma|md|me|monochrom|q|q2|q3|sl|r[3-9]|minilux|cm|iiif|iiig|cl)/.test(c), cropFactor: 1.0 },

  // ── 索尼 Sony ────────────────────────────────────────────────────────────
  { test: c => /(sony|索尼).*(ilce6|a6[0-7]00|α6[0-7]00|zve10|nex|fx30)/.test(c) || /^(ilce6|a6[0-7]00|zve10)/.test(c), cropFactor: 1.5 },
  { test: c => /(sony|索尼).*(rx100|zv1|rx10)/.test(c) || /^rx100/.test(c), cropFactor: 2.7 },
  { test: c => /(sony|索尼).*(ilce[179]|a7|α7|a9|α9|a1|α1|rx1|zve1|fx3|fx6)/.test(c) || /^(ilce[179]|a7|a9|a1)/.test(c), cropFactor: 1.0 },

  // ── 尼康 Nikon ───────────────────────────────────────────────────────────
  { test: c => /(nikon|尼康).*(z30|z50|zfc|d3[0-5]00|d5[0-6]00|d7[0-5]00|d500|d90|d80|d70|d40|coolpixa)/.test(c), cropFactor: 1.5 },
  { test: c => /(nikon|尼康).*(z[5-9]|zf|d700|d750|d780|d800|d810|d850|d600|d610|d3|d4|d5|d6|df|fm|fe|fa|fg|f[1-6]|f80|f90|f100|s2|s3|sp|35ti|28ti)/.test(c) || /^(fm2|fm3a|fe2|f3|zf|z6|z7|z8|z9)/.test(c), cropFactor: 1.0 },

  // ── 佳能 Canon ───────────────────────────────────────────────────────────
  { test: c => /(canon|佳能).*(r7|r10|r50|r100|eosm|m50|m6|7d|60d|70d|77d|80d|90d|100d|200d|700d|750d|800d|850d|rebel|kiss)/.test(c), cropFactor: 1.6 },
  { test: c => /(canon|佳能).*(eosr|r1|r3|r5|r6|r8|rp|5d|6d|1dx|1ds|ae1|a1|f1|t90|eos1|eos3|eos5|ql17|canonet|p|7)/.test(c), cropFactor: 1.0 },

  // ── 康泰时 / 奥林巴斯 / 美能达 / 理光 / 柯尼卡 / 松下 / 适马 ────────────────
  { test: c => /(contax|康泰时|康太时).*(645)/.test(c), cropFactor: 0.62 },
  { test: c => /(contax|康泰时|康太时).*(g1|g2|t2|t3|tvs|rts|aria|s2|rx|ax|139|159|167|n1|nx)/.test(c), cropFactor: 1.0 },
  { test: c => /(omsystem|omdigital|olympus|奥林巴斯|奥之心).*(em1|em5|em10|om1mark|om5|ep[1-7]|epl|penf)/.test(c), cropFactor: 2.0 },
  { test: c => /(olympus|奥林巴斯).*(om1|om2|om3|om4|xa|mju|μ|35sp|35rc|trip35)/.test(c), cropFactor: 1.0 },
  { test: c => /(olympus|奥林巴斯).*(pen)/.test(c), cropFactor: 1.44 },
  { test: c => /(minolta|美能达).*(x700|x570|x370|srt|xd|xg|cle|tc1|a7|a9|hi-matic|himatic|dynax|maxxum)/.test(c), cropFactor: 1.0 },
  { test: c => /(ricoh|理光).*(gr1|gr21|gr1s|gr1v)/.test(c), cropFactor: 1.0 },
  { test: c => /(ricoh|理光).*(gr2|grii|gr3|griii|gr4|griv|gr$)/.test(c) || /^gr(ii|iii|3|2)/.test(c), cropFactor: 1.5 },
  { test: c => /(konica|柯尼卡).*(hexar|bigmini|c35|autoreflex|巧思)/.test(c), cropFactor: 1.0 },
  { test: c => /(panasonic|lumix|松下).*(dcs|s1|s5|s9)/.test(c), cropFactor: 1.0 },
  { test: c => /(panasonic|lumix|松下).*(gh|g9|gx|gm|gf|g85|g95|g100)/.test(c), cropFactor: 2.0 },
  { test: c => /(sigma|适马).*(fp|bf)/.test(c), cropFactor: 1.0 },
  { test: c => /(yashica|雅西卡).*(t4|t5|electro35|fx3)/.test(c), cropFactor: 1.0 },
  { test: c => /(bessa|福伦达|voigtlander)/.test(c), cropFactor: 1.0 },
  { test: (_, s) => /\b135\b/.test(s), cropFactor: 1.0 },
]

export function matchBuiltInCropFactor(
  make?: string | null,
  model?: string | null,
): number | null {
  const display = formatCameraDisplayName(make, model)
  if (!display) return null
  const compact = normalizeCameraKey(make, model)
  if (!compact) return null
  const spaced = display.toLowerCase()

  for (const rule of BUILTIN_CAMERA_CROP_RULES) {
    if (rule.test(compact, spaced)) {
      return rule.cropFactor
    }
  }
  return null
}

/// 按三级优先级解析单张照片的 35mm 等效焦距与归属焦段桶：
/// P1: EXIF 原生 FocalLengthIn35mmFilm
/// P2a: 用户自定义机身画幅映射
/// P2b: 内置中英文机型画幅规则表
/// P2c: EXIF 焦平面分辨率反推的标准画幅系数
/// P3: 有物理焦距但画幅未知 → unconverted（绝不盲猜 1×）
/// P4: 无焦距信息 → unknown
export function resolveFocalLength(
  input: FocalResolveInput | null | undefined,
  userCropMap: Record<string, CameraCropMapping> = {},
): ResolvedFocal {
  const cameraLabel = formatCameraDisplayName(input?.cameraMake, input?.cameraModel)
  const cameraKey = normalizeCameraKey(input?.cameraMake, input?.cameraModel)

  if (!input) {
    return {
      equivMm: null,
      source: 'none',
      cropFactor: null,
      bucketId: 'unknown',
      cameraKey,
      cameraLabel,
    }
  }

  // P1: EXIF 原生 35mm 等效焦距
  if (input.focalLength35mm != null && input.focalLength35mm > 0) {
    return {
      equivMm: input.focalLength35mm,
      source: 'exif35',
      cropFactor: null,
      bucketId: focalMmToBucketId(input.focalLength35mm),
      cameraKey,
      cameraLabel,
    }
  }

  const phys = input.focalLength
  if (phys == null || !Number.isFinite(phys) || phys <= 0) {
    return {
      equivMm: null,
      source: 'none',
      cropFactor: null,
      bucketId: 'unknown',
      cameraKey,
      cameraLabel,
    }
  }

  // P1.5: 照片自身记录的明确画幅（Format: 6x6 / 6x4.5 / 135W / 135 等），优先于“按机身型号猜画幅”，完美支持可换后背
  const explicitFormat = findFilmFormatPreset(input.filmFormat)
  if (explicitFormat) {
    const equivMm = phys * explicitFormat.cropFactor
    return {
      equivMm,
      source: 'film-format',
      cropFactor: explicitFormat.cropFactor,
      bucketId: focalMmToBucketId(equivMm),
      cameraKey,
      cameraLabel,
    }
  }

  // P2a: 用户自定义机身画幅映射（最高优先级，可覆盖内置规则）
  if (cameraKey && userCropMap[cameraKey]) {
    const factor = userCropMap[cameraKey].cropFactor
    if (Number.isFinite(factor) && factor > 0) {
      const equivMm = phys * factor
      return {
        equivMm,
        source: 'user-map',
        cropFactor: factor,
        bucketId: focalMmToBucketId(equivMm),
        cameraKey,
        cameraLabel,
      }
    }
  }

  // P2b: 内置中英文机型画幅表
  const builtIn = matchBuiltInCropFactor(input.cameraMake, input.cameraModel)
  if (builtIn != null) {
    const equivMm = phys * builtIn
    return {
      equivMm,
      source: 'camera-rule',
      cropFactor: builtIn,
      bucketId: focalMmToBucketId(equivMm),
      cameraKey,
      cameraLabel,
    }
  }

  // P2c: 焦平面分辨率反推
  if (
    input.focalPlaneCropFactor != null &&
    Number.isFinite(input.focalPlaneCropFactor) &&
    input.focalPlaneCropFactor > 0
  ) {
    const equivMm = phys * input.focalPlaneCropFactor
    return {
      equivMm,
      source: 'focal-plane',
      cropFactor: input.focalPlaneCropFactor,
      bucketId: focalMmToBucketId(equivMm),
      cameraKey,
      cameraLabel,
    }
  }

  // P3: 有物理焦距但画幅系数未知
  return {
    equivMm: null,
    source: 'none',
    cropFactor: null,
    bucketId: 'unconverted',
    cameraKey,
    cameraLabel,
  }
}

export interface FocalBucketStat {
  id: FocalBucketId
  label: string
  rangeHint: string
  isOptical: boolean
  count: number
  ratio: number
  barPercent: number
}

export interface UnknownCameraStat {
  cameraKey: string
  label: string
  count: number
}

export interface FocalDistributionSummary {
  totalPhotos: number
  buckets: FocalBucketStat[]
  unknownCameras: UnknownCameraStat[]
  /// 有物理焦距但连相机型号都为空、无法通过绑定机身来换算的照片数
  unconvertedNoCameraCount: number
  exif35Count: number
  inferredCount: number
  unconvertedCount: number
  unknownCount: number
  topCameras: Array<{ label: string; count: number }>
  topFilmStocks: Array<{ label: string; count: number }>
}

/// 将压缩聚合记录（无论是直属目录构造的还是后端递归扫描返回的）实时聚合为焦段分布统计结果。
export function aggregateFocalDistribution(
  records: readonly FocalStatRecord[],
  userCropMap: Record<string, CameraCropMapping> = {},
): FocalDistributionSummary {
  const bucketCounts = new Map<FocalBucketId, number>()
  const unknownCamMap = new Map<string, { label: string; count: number }>()
  const allCameraCounts = new Map<string, { label: string; count: number }>()
  const filmStockCounts = new Map<string, { label: string; count: number }>()

  let totalPhotos = 0
  let exif35Count = 0
  let inferredCount = 0
  let unconvertedCount = 0
  let unconvertedNoCameraCount = 0
  let unknownCount = 0

  for (const rec of records) {
    const count = rec.count || 0
    if (count <= 0) continue
    totalPhotos += count

    const resolved = resolveFocalLength(rec, userCropMap)
    bucketCounts.set(resolved.bucketId, (bucketCounts.get(resolved.bucketId) ?? 0) + count)

    if (resolved.cameraKey && resolved.cameraLabel) {
      const existing = allCameraCounts.get(resolved.cameraKey)
      if (existing) existing.count += count
      else allCameraCounts.set(resolved.cameraKey, { label: resolved.cameraLabel, count })
    }

    const filmTrimmed = rec.filmStock?.trim()
    if (filmTrimmed) {
      const filmKey = filmTrimmed.toLowerCase()
      const existing = filmStockCounts.get(filmKey)
      if (existing) existing.count += count
      else filmStockCounts.set(filmKey, { label: filmTrimmed, count })
    }

    if (resolved.source === 'exif35') {
      exif35Count += count
    } else if (
      resolved.source === 'film-format' ||
      resolved.source === 'user-map' ||
      resolved.source === 'camera-rule' ||
      resolved.source === 'focal-plane'
    ) {
      inferredCount += count
    } else if (resolved.bucketId === 'unconverted') {
      unconvertedCount += count
      if (resolved.cameraKey && resolved.cameraLabel) {
        const existing = unknownCamMap.get(resolved.cameraKey)
        if (existing) existing.count += count
        else unknownCamMap.set(resolved.cameraKey, { label: resolved.cameraLabel, count })
      } else {
        unconvertedNoCameraCount += count
      }
    } else {
      unknownCount += count
    }
  }

  let maxCount = 0
  for (const c of bucketCounts.values()) {
    if (c > maxCount) maxCount = c
  }

  const buckets: FocalBucketStat[] = []
  for (const def of FOCAL_BUCKETS) {
    const count = bucketCounts.get(def.id) ?? 0
    if (count <= 0) continue
    buckets.push({
      id: def.id,
      label: def.label,
      rangeHint: def.rangeHint,
      isOptical: def.isOptical,
      count,
      ratio: totalPhotos > 0 ? count / totalPhotos : 0,
      barPercent: maxCount > 0 ? (count / maxCount) * 100 : 0,
    })
  }

  const unknownCameras: UnknownCameraStat[] = Array.from(unknownCamMap.entries())
    .map(([cameraKey, v]) => ({ cameraKey, label: v.label, count: v.count }))
    .sort((a, b) => b.count - a.count)

  const topCameras = Array.from(allCameraCounts.values())
    .sort((a, b) => b.count - a.count)
    .slice(0, 3)

  const topFilmStocks = Array.from(filmStockCounts.values())
    .sort((a, b) => b.count - a.count)
    .slice(0, 3)

  return {
    totalPhotos,
    buckets,
    unknownCameras,
    unconvertedNoCameraCount,
    exif35Count,
    inferredCount,
    unconvertedCount,
    unknownCount,
    topCameras,
    topFilmStocks,
  }
}

/// 从 EXIF 时间字符串或文件创建时间提取 `YYYY-MM-DD` 日期键。
export function extractDateKey(
  datetime?: string | null,
  fallback?: string | null,
): string | null {
  for (const candidate of [datetime, fallback]) {
    if (!candidate) continue
    const match = candidate.trim().match(/^(\d{4})[:\-/](\d{2})[:\-/](\d{2})/)
    if (match) {
      const year = Number(match[1])
      const month = Number(match[2])
      const day = Number(match[3])
      if (year >= 1900 && month >= 1 && month <= 12 && day >= 1 && day <= 31) {
        return `${match[1]}-${match[2]}-${match[3]}`
      }
    }
  }
  return null
}

const WEEKDAYS_ZH = ['周日', '周一', '周二', '周三', '周四', '周五', '周六']

/// 将 `YYYY-MM-DD` 格式化为易读分组标题（例如 `2026年12月26日 · 周六`）。
export function formatDateGroupLabel(dateKey: string): string {
  const parts = dateKey.split('-').map(Number)
  if (parts.length !== 3 || parts.some(Number.isNaN)) return dateKey
  const [y, m, d] = parts
  const dt = new Date(y, m - 1, d)
  const weekday = WEEKDAYS_ZH[dt.getDay()] ?? ''
  const mm = String(m).padStart(2, '0')
  const dd = String(d).padStart(2, '0')
  return weekday ? `${y}-${mm}-${dd} · ${weekday}` : `${y}-${mm}-${dd}`
}

/// 规范化物理焦距数值展示（保留最多 1 位小数，整数不带 .0）。
export function formatFocalNumber(mm: number): string {
  const rounded = Math.round(mm * 10) / 10
  return Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1)
}
