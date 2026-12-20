// 非破坏胶片编辑参数模型（与 Rust `src-tauri/src/models/edit.rs` 严格同构）。

export type FilmMode = 'positive' | 'negative_linear'

export interface CurvePoint {
  x: number
  y: number
}

export interface CropRect {
  x: number
  y: number
  w: number
  h: number
}

export interface FilmParams {
  mode: FilmMode
  baseRgb: [number, number, number]
}

export interface HdrParams {
  enabled: boolean
  strength: number
  headroom: number
}

export interface WhiteBalanceParams {
  temperature: number
  tint: number
  gainRgb: [number, number, number]
}

export interface ToneParams {
  exposure: number
  contrast: number
  highlights: number
  shadows: number
  whites: number
  blacks: number
}

export interface ColorParams {
  vibrance: number
  saturation: number
}

export interface CurveParams {
  preserveHue: boolean
  rgb: CurvePoint[]
  red: CurvePoint[]
  green: CurvePoint[]
  blue: CurvePoint[]
}

export interface GeometryParams {
  rotate90: 0 | 1 | 2 | 3
  straighten: number
  flipH: boolean
  flipV: boolean
  crop: CropRect | null
}

export interface EditParams {
  schema: 1
  film: FilmParams
  hdr: HdrParams
  wb: WhiteBalanceParams
  tone: ToneParams
  color: ColorParams
  curve: CurveParams
  geometry: GeometryParams
}

export type CurveChannel = 'rgb' | 'red' | 'green' | 'blue'

export type ExportFormat = 'ultra_hdr_jpg' | 'jpg' | 'tiff16'

export interface ExportRequest {
  sourcePath: string
  outputPath: string | null
  format: ExportFormat
  quality: number | null
  params: EditParams
}

export interface ExportResult {
  sourcePath: string
  outputPath: string | null
  width: number
  height: number
  success: boolean
  error: string | null
}

export type MpesPixelFormat =
  | 'rgba16f_linear_p3'
  | 'rgba8_srgb'
  | 'rgba8_display_p3'
  | 'rgba16u_srgb'
  | 'rgba16u_display_p3'

export interface EditSourceMeta {
  width: number
  height: number
  origWidth: number
  origHeight: number
  isNativeHdr: boolean
  is16Bit: boolean
  isFlextight3f: boolean
  hasEmbeddedIcc: boolean
  nativeHdrStops: number
  pixelFormat: MpesPixelFormat
  isFullResolution: boolean
}

/// SDR（256 bins）+ HDR（128 bins，+0..+4 EV）双分区实时直方图数据
export interface DualZoneHistogram {
  red: Uint32Array
  green: Uint32Array
  blue: Uint32Array
  luma: Uint32Array
  totalPixels: number
  hasHdrPixels: boolean
  maxObservedStops: number
}

export interface AspectRatioPreset {
  id: string
  label: string
  ratio: number | null // null 表示自由比例
}

/// 胶片画幅裁剪预设（方便裁掉扫描黑边与齿孔）
export const FILM_ASPECT_PRESETS: AspectRatioPreset[] = [
  { id: 'original', label: '原比例', ratio: -1 },
  { id: 'free', label: '自由', ratio: null },
  { id: '135', label: '3:2 (135)', ratio: 3 / 2 },
  { id: '645', label: '4:3 (645)', ratio: 4 / 3 },
  { id: '6x6', label: '1:1 (6×6)', ratio: 1 },
  { id: '6x7', label: '7:6 (6×7)', ratio: 7 / 6 },
  { id: '4x5', label: '5:4 (4×5)', ratio: 5 / 4 },
  { id: 'xpan', label: '65:24 (XPan)', ratio: 65 / 24 },
  { id: '16x9', label: '16:9', ratio: 16 / 9 },
]

export interface CurvePreset {
  id: string
  label: string
  points: CurvePoint[]
}

export const FILM_CURVE_PRESETS: CurvePreset[] = [
  {
    id: 'linear',
    label: '线性',
    points: [
      { x: 0, y: 0 },
      { x: 1, y: 1 },
    ],
  },
  {
    id: 'soft-contrast',
    label: '柔和反差',
    points: [
      { x: 0, y: 0 },
      { x: 0.25, y: 0.21 },
      { x: 0.5, y: 0.5 },
      { x: 0.75, y: 0.79 },
      { x: 1, y: 1 },
    ],
  },
  {
    id: 'film-s',
    label: '胶片 S',
    points: [
      { x: 0, y: 0.015 },
      { x: 0.22, y: 0.16 },
      { x: 0.52, y: 0.53 },
      { x: 0.8, y: 0.85 },
      { x: 1, y: 0.99 },
    ],
  },
  {
    id: 'matte-fade',
    label: '哑光褪黑',
    points: [
      { x: 0, y: 0.065 },
      { x: 0.22, y: 0.2 },
      { x: 0.5, y: 0.5 },
      { x: 0.82, y: 0.84 },
      { x: 1, y: 0.97 },
    ],
  },
]

export function defaultCurvePoints(): CurvePoint[] {
  return [
    { x: 0, y: 0 },
    { x: 1, y: 1 },
  ]
}

export function createDefaultEditParams(sourceIsHdr = false): EditParams {
  return {
    schema: 1,
    film: {
      mode: 'positive',
      baseRgb: [1, 1, 1],
    },
    hdr: {
      enabled: sourceIsHdr,
      strength: 1.0,
      headroom: 2.0,
    },
    wb: {
      temperature: 0,
      tint: 0,
      gainRgb: [1, 1, 1],
    },
    tone: {
      exposure: 0,
      contrast: 0,
      highlights: 0,
      shadows: 0,
      whites: 0,
      blacks: 0,
    },
    color: {
      vibrance: 0,
      saturation: 0,
    },
    curve: {
      preserveHue: true,
      rgb: defaultCurvePoints(),
      red: defaultCurvePoints(),
      green: defaultCurvePoints(),
      blue: defaultCurvePoints(),
    },
    geometry: {
      rotate90: 0,
      straighten: 0,
      flipH: false,
      flipV: false,
      crop: null,
    },
  }
}

export function cloneEditParams(params: EditParams): EditParams {
  return {
    schema: 1,
    film: {
      mode: params.film.mode,
      baseRgb: [...params.film.baseRgb] as [number, number, number],
    },
    hdr: { ...params.hdr },
    wb: {
      temperature: params.wb.temperature,
      tint: params.wb.tint,
      gainRgb: [...params.wb.gainRgb] as [number, number, number],
    },
    tone: { ...params.tone },
    color: { ...params.color },
    curve: {
      preserveHue: params.curve.preserveHue,
      rgb: params.curve.rgb.map(p => ({ x: p.x, y: p.y })),
      red: params.curve.red.map(p => ({ x: p.x, y: p.y })),
      green: params.curve.green.map(p => ({ x: p.x, y: p.y })),
      blue: params.curve.blue.map(p => ({ x: p.x, y: p.y })),
    },
    geometry: {
      rotate90: params.geometry.rotate90,
      straighten: params.geometry.straighten,
      flipH: params.geometry.flipH,
      flipV: params.geometry.flipV,
      crop: params.geometry.crop ? { ...params.geometry.crop } : null,
    },
  }
}

/// 兼容补全可能缺字段的旧/外部 JSON 参数
export function normalizeEditParams(
  raw: Partial<EditParams> | null | undefined,
  sourceIsHdr = false,
): EditParams {
  const def = createDefaultEditParams(sourceIsHdr)
  if (!raw) return def
  return {
    schema: 1,
    film: {
      mode: raw.film?.mode === 'negative_linear' ? 'negative_linear' : 'positive',
      baseRgb:
        Array.isArray(raw.film?.baseRgb) && raw.film.baseRgb.length === 3
          ? [raw.film.baseRgb[0], raw.film.baseRgb[1], raw.film.baseRgb[2]]
          : def.film.baseRgb,
    },
    hdr: {
      enabled: typeof raw.hdr?.enabled === 'boolean' ? raw.hdr.enabled : def.hdr.enabled,
      strength: typeof raw.hdr?.strength === 'number' ? raw.hdr.strength : def.hdr.strength,
      headroom: typeof raw.hdr?.headroom === 'number' ? raw.hdr.headroom : def.hdr.headroom,
    },
    wb: {
      temperature: typeof raw.wb?.temperature === 'number' ? raw.wb.temperature : 0,
      tint: typeof raw.wb?.tint === 'number' ? raw.wb.tint : 0,
      gainRgb:
        Array.isArray(raw.wb?.gainRgb) && raw.wb.gainRgb.length === 3
          ? [raw.wb.gainRgb[0], raw.wb.gainRgb[1], raw.wb.gainRgb[2]]
          : [1, 1, 1],
    },
    tone: {
      exposure: raw.tone?.exposure ?? 0,
      contrast: raw.tone?.contrast ?? 0,
      highlights: raw.tone?.highlights ?? 0,
      shadows: raw.tone?.shadows ?? 0,
      whites: raw.tone?.whites ?? 0,
      blacks: raw.tone?.blacks ?? 0,
    },
    color: {
      vibrance: raw.color?.vibrance ?? 0,
      saturation: raw.color?.saturation ?? 0,
    },
    curve: {
      preserveHue: raw.curve?.preserveHue ?? true,
      rgb: raw.curve?.rgb?.length ? raw.curve.rgb.map(p => ({ x: p.x, y: p.y })) : defaultCurvePoints(),
      red: raw.curve?.red?.length ? raw.curve.red.map(p => ({ x: p.x, y: p.y })) : defaultCurvePoints(),
      green: raw.curve?.green?.length ? raw.curve.green.map(p => ({ x: p.x, y: p.y })) : defaultCurvePoints(),
      blue: raw.curve?.blue?.length ? raw.curve.blue.map(p => ({ x: p.x, y: p.y })) : defaultCurvePoints(),
    },
    geometry: {
      rotate90: ((raw.geometry?.rotate90 ?? 0) % 4) as 0 | 1 | 2 | 3,
      straighten: raw.geometry?.straighten ?? 0,
      flipH: Boolean(raw.geometry?.flipH),
      flipV: Boolean(raw.geometry?.flipV),
      crop: raw.geometry?.crop ? { ...raw.geometry.crop } : null,
    },
  }
}

export function isIdentityParams(params: EditParams, sourceIsHdr = false): boolean {
  const eps = 1e-4
  const near = (a: number, b: number) => Math.abs(a - b) <= eps
  const near3 = (a: [number, number, number], b: [number, number, number]) =>
    near(a[0], b[0]) && near(a[1], b[1]) && near(a[2], b[2])
  const isIdCurve = (pts: CurvePoint[]) =>
    pts.length === 2 &&
    near(pts[0].x, 0) &&
    near(pts[0].y, 0) &&
    near(pts[1].x, 1) &&
    near(pts[1].y, 1)

  const hdrDefault = sourceIsHdr
    ? params.hdr.enabled && near(params.hdr.strength, 1) && near(params.hdr.headroom, 2)
    : !params.hdr.enabled

  const c = params.geometry.crop
  const cropDefault = !c || (near(c.x, 0) && near(c.y, 0) && near(c.w, 1) && near(c.h, 1))

  return (
    params.film.mode === 'positive' &&
    near3(params.film.baseRgb, [1, 1, 1]) &&
    hdrDefault &&
    near(params.wb.temperature, 0) &&
    near(params.wb.tint, 0) &&
    near3(params.wb.gainRgb, [1, 1, 1]) &&
    near(params.tone.exposure, 0) &&
    near(params.tone.contrast, 0) &&
    near(params.tone.highlights, 0) &&
    near(params.tone.shadows, 0) &&
    near(params.tone.whites, 0) &&
    near(params.tone.blacks, 0) &&
    near(params.color.vibrance, 0) &&
    near(params.color.saturation, 0) &&
    isIdCurve(params.curve.rgb) &&
    isIdCurve(params.curve.red) &&
    isIdCurve(params.curve.green) &&
    isIdCurve(params.curve.blue) &&
    params.geometry.rotate90 % 4 === 0 &&
    near(params.geometry.straighten, 0) &&
    !params.geometry.flipH &&
    !params.geometry.flipV &&
    cropDefault
  )
}

/// 胶片编辑优先支持的格式（JPG / TIF / BMP / 3F / PNG）
export function isFilmEditableFile(path: string | null | undefined): boolean {
  if (!path) return false
  const ext = path.split('.').pop()?.toLowerCase() ?? ''
  return ['jpg', 'jpeg', 'tif', 'tiff', 'bmp', 'fff', '3f', 'png'].includes(ext)
}
