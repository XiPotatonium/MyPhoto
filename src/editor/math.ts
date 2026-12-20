// 与 Rust `src-tauri/src/services/edit_math.rs` 逐公式严格一致的调色数学工具。

import type { CurveParams, CurvePoint, EditParams, GeometryParams } from './types'

export const CURVE_LUT_SIZE = 1024
/// `DevelopUniforms` 总大小：12 × vec4<f32> = 48 floats = 192 bytes
export const DEVELOP_UNIFORM_FLOATS = 48

function clamp(v: number, min: number, max: number): number {
  return v < min ? min : v > max ? max : v
}

/// IEEE 754 float32 → float16 (u16 bits)，供打包 `1024×1 rgba16float` 曲线 LUT 纹理使用。
const f32View = new Float32Array(1)
const u32View = new Uint32Array(f32View.buffer)

export function float32ToFloat16Bits(val: number): number {
  f32View[0] = val
  const x = u32View[0]
  const sign = (x >>> 16) & 0x8000
  let exp = ((x >>> 23) & 0xff) - 127 + 15
  let mant = x & 0x7fffff

  if (exp <= 0) {
    if (exp < -10) return sign
    mant = (mant | 0x800000) >>> (1 - exp)
    if ((mant & 0x1000) !== 0) mant += 0x2000
    return sign | (mant >>> 13)
  }
  if (exp >= 31) {
    return sign | 0x7bff // 限制在最大有限 f16 (65504)，避免 NaN/Inf
  }
  if ((mant & 0x1000) !== 0) {
    mant += 0x2000
    if ((mant & 0x800000) !== 0) {
      mant = 0
      exp += 1
      if (exp >= 31) return sign | 0x7bff
    }
  }
  return sign | (exp << 10) | (mant >>> 13)
}

/// IEEE 754 float16 (u16 bits) → float32（用于白平衡吸管直接读取源图线性 RGBA16F 像素）。
export function float16BitsToFloat32(bits: number): number {
  const sign = (bits & 0x8000) !== 0 ? -1 : 1
  const exp = (bits >>> 10) & 0x1f
  const frac = bits & 0x3ff
  if (exp === 0) {
    return frac === 0 ? 0 : sign * Math.pow(2, -14) * (frac / 1024)
  }
  if (exp === 31) {
    return frac === 0 ? sign * 65504 : 0
  }
  return sign * Math.pow(2, exp - 15) * (1 + frac / 1024)
}

/// Kang (2002) 黑体轨迹 + CIE 1960 uv 法向 Duv → XYZ → Linear Display P3
function cctDuvToLinearP3(cct: number, duv: number): [number, number, number] {
  const t = clamp(cct, 2000, 25000)
  const calcXy = (temp: number): [number, number] => {
    const x =
      temp <= 4000
        ? -0.2661239e9 / (temp * temp * temp) -
          0.2343589e6 / (temp * temp) +
          0.8776956e3 / temp +
          0.17991
        : -3.0258469e9 / (temp * temp * temp) +
          2.1070379e6 / (temp * temp) +
          0.2226347e3 / temp +
          0.24039
    let y: number
    if (temp <= 2222) {
      y = -1.1063814 * x * x * x - 1.3481102 * x * x + 2.18555832 * x - 0.20219683
    } else if (temp <= 4000) {
      y = -0.9549476 * x * x * x - 1.37418593 * x * x + 2.09137015 * x - 0.16748867
    } else {
      y = 3.081758 * x * x * x - 5.8733867 * x * x + 3.75112997 * x - 0.37001483
    }
    return [x, y]
  }

  const [x, y] = calcXy(t)
  const denom = Math.max(-2 * x + 12 * y + 3, 1e-6)
  const u = (4 * x) / denom
  const v = (6 * y) / denom

  const t2 = Math.min(t + t * 0.002, 25000)
  const [x2, y2] = calcXy(t2)
  const denom2 = Math.max(-2 * x2 + 12 * y2 + 3, 1e-6)
  const duT = (4 * x2) / denom2 - u
  const dvT = (6 * y2) / denom2 - v
  const len = Math.max(Math.hypot(duT, dvT), 1e-9)
  let nu = -dvT / len
  let nv = duT / len
  if (nv < 0) {
    nu = -nu
    nv = -nv
  }

  const uOff = u + nu * duv
  const vOff = v + nv * duv
  const dXy = Math.max(2 * uOff - 8 * vOff + 4, 1e-6)
  const xf = (3 * uOff) / dXy
  const yf = Math.max((2 * vOff) / dXy, 1e-5)

  const X = xf / yf
  const Y = 1.0
  const Z = (1 - xf - yf) / yf

  const r = 2.4934969 * X - 0.9313836 * Y - 0.4027108 * Z
  const g = -0.829489 * X + 1.7626641 * Y + 0.0236247 * Z
  const b = 0.0358458 * X - 0.0761724 * Y + 0.9568845 * Z
  return [Math.max(r, 1e-4), Math.max(g, 1e-4), Math.max(b, 1e-4)]
}

/// 相对色温/色调 + 残余吸管增益 → Linear Display P3 线性增益（按 G 归一）
export function computeWbGainP3(
  temperature: number,
  tint: number,
  gainRgb: [number, number, number],
): [number, number, number] {
  const temp = clamp(temperature, -100, 100)
  const t = clamp(tint, -100, 100)

  let tr = 1
  let tg = 1
  let tb = 1
  if (Math.abs(temp) >= 1e-4 || Math.abs(t) >= 1e-4) {
    const refMired = 1_000_000 / 6504
    const targetMired = clamp(refMired - temp * 0.52, 45, 420)
    const cct = 1_000_000 / targetMired
    const duv = -t * 0.00024

    const refP3 = cctDuvToLinearP3(6504, 0)
    const srcP3 = cctDuvToLinearP3(cct, duv)

    const rr = refP3[0] / Math.max(srcP3[0], 1e-5)
    const rg = refP3[1] / Math.max(srcP3[1], 1e-5)
    const rb = refP3[2] / Math.max(srcP3[2], 1e-5)
    const invG = 1 / Math.max(rg, 1e-5)
    tr = rr * invG
    tg = 1
    tb = rb * invG
  }

  const gr = tr * clamp(gainRgb[0], 0.2, 5.0)
  const gg = tg * clamp(gainRgb[1], 0.2, 5.0)
  const gb = tb * clamp(gainRgb[2], 0.2, 5.0)
  const invG = 1 / Math.max(gg, 1e-5)
  return [gr * invG, 1.0, gb * invG]
}

/// 中性灰吸管反解：给定采样到的 5×5 平均 Linear Display P3 RGB，
/// 坐标下降搜索最接近的 `(temperature, tint)`，并将非黑体色偏残余存入 `gainRgb`，
/// 使校正后该采样点严格变为中性灰 `(R == G == B)`。
export function solveWhiteBalanceFromLinearRgb(rgb: [number, number, number]): {
  temperature: number
  tint: number
  gainRgb: [number, number, number]
} {
  const r = Math.max(rgb[0], 1e-4)
  const g = Math.max(rgb[1], 1e-4)
  const b = Math.max(rgb[2], 1e-4)
  // 期望目标增益（按 G 归一）：乘以采样点后得到 R' == G' == B'
  const wantR = clamp(g / r, 0.25, 4.0)
  const wantB = clamp(g / b, 0.25, 4.0)
  const wantLogR = Math.log(wantR)
  const wantLogB = Math.log(wantB)

  let bestTemp = 0
  let bestTint = 0
  let bestErr = Infinity

  const evalErr = (temp: number, tint: number) => {
    const [gr, , gb] = computeWbGainP3(temp, tint, [1, 1, 1])
    const dr = Math.log(gr) - wantLogR
    const db = Math.log(gb) - wantLogB
    return dr * dr + db * db
  }

  // 粗搜 + 细搜（毫秒内完成）
  for (let temp = -100; temp <= 100; temp += 10) {
    for (let tint = -100; tint <= 100; tint += 10) {
      const err = evalErr(temp, tint)
      if (err < bestErr) {
        bestErr = err
        bestTemp = temp
        bestTint = tint
      }
    }
  }

  for (const step of [3, 1, 0.25]) {
    let improved = true
    while (improved) {
      improved = false
      for (const dt of [-step, 0, step]) {
        for (const dn of [-step, 0, step]) {
          if (dt === 0 && dn === 0) continue
          const nt = clamp(bestTemp + dt, -100, 100)
          const nn = clamp(bestTint + dn, -100, 100)
          const err = evalErr(nt, nn)
          if (err < bestErr - 1e-9) {
            bestErr = err
            bestTemp = nt
            bestTint = nn
            improved = true
          }
        }
      }
    }
  }

  const [baseR, , baseB] = computeWbGainP3(bestTemp, bestTint, [1, 1, 1])
  const resR = clamp(wantR / Math.max(baseR, 1e-4), 0.5, 2.0)
  const resB = clamp(wantB / Math.max(baseB, 1e-4), 0.5, 2.0)

  return {
    temperature: Math.round(bestTemp * 10) / 10,
    tint: Math.round(bestTint * 10) / 10,
    gainRgb: [
      Math.abs(resR - 1) < 0.005 ? 1 : resR,
      1,
      Math.abs(resB - 1) < 0.005 ? 1 : resB,
    ],
  }
}

/// Fritsch–Carlson 单调三次 Hermite 插值（与 Rust `sample_monotone_cubic_lut` 完全同算法）
export function sampleMonotoneCubicLut(points: CurvePoint[]): {
  lut: Float32Array
  endSlope: number
} {
  const sorted = points
    .map(p => ({ x: clamp(p.x, 0, 1), y: clamp(p.y, 0, 1) }))
    .sort((a, b) => a.x - b.x)

  const clean: CurvePoint[] = []
  for (const p of sorted) {
    const last = clean[clean.length - 1]
    if (last && Math.abs(p.x - last.x) < 1e-4) {
      last.y = p.y
    } else {
      clean.push({ ...p })
    }
  }

  if (clean.length === 0) {
    clean.push({ x: 0, y: 0 }, { x: 1, y: 1 })
  } else if (clean.length === 1) {
    const lut = new Float32Array(CURVE_LUT_SIZE)
    lut.fill(clean[0].y)
    return { lut, endSlope: 0 }
  }

  const n = clean.length
  const h = new Float32Array(n - 1)
  const delta = new Float32Array(n - 1)
  for (let i = 0; i < n - 1; i++) {
    h[i] = Math.max(clean[i + 1].x - clean[i].x, 1e-5)
    delta[i] = (clean[i + 1].y - clean[i].y) / h[i]
  }

  const m = new Float32Array(n)
  m[0] = delta[0]
  m[n - 1] = delta[n - 2]
  for (let i = 1; i < n - 1; i++) {
    m[i] = delta[i - 1] * delta[i] <= 0 ? 0 : 0.5 * (delta[i - 1] + delta[i])
  }

  for (let i = 0; i < n - 1; i++) {
    if (Math.abs(delta[i]) < 1e-6) {
      m[i] = 0
      m[i + 1] = 0
    } else {
      const a = m[i] / delta[i]
      const b = m[i + 1] / delta[i]
      const s = a * a + b * b
      if (s > 9) {
        const tau = 3 / Math.sqrt(s)
        m[i] = tau * a * delta[i]
        m[i + 1] = tau * b * delta[i]
      }
    }
  }

  const lut = new Float32Array(CURVE_LUT_SIZE)
  let seg = 0
  for (let i = 0; i < CURVE_LUT_SIZE; i++) {
    const x = i / (CURVE_LUT_SIZE - 1)
    if (x <= clean[0].x) {
      lut[i] = clean[0].y
      continue
    }
    if (x >= clean[n - 1].x) {
      lut[i] = clean[n - 1].y
      continue
    }
    while (seg + 1 < n - 1 && x > clean[seg + 1].x) {
      seg += 1
    }
    const t = clamp((x - clean[seg].x) / h[seg], 0, 1)
    const t2 = t * t
    const t3 = t2 * t
    const h00 = 2 * t3 - 3 * t2 + 1
    const h10 = t3 - 2 * t2 + t
    const h01 = -2 * t3 + 3 * t2
    const h11 = t3 - t2
    lut[i] = clamp(
      h00 * clean[seg].y +
        h10 * h[seg] * m[seg] +
        h01 * clean[seg + 1].y +
        h11 * h[seg] * m[seg + 1],
      0,
      1,
    )
  }

  const endSlope = clean[n - 1].x >= 0.999 ? Math.max(m[n - 1], 0.12) : 1.0
  return { lut, endSlope }
}

/// 将 4 条曲线打包成 `1024×1 RGBA16F`（Uint16Array 长度 4096）+ 4 通道末端斜率
export function buildCurveLutRgba16f(curve: CurveParams): {
  data: Uint16Array
  slopes: [number, number, number, number]
} {
  const rgb = sampleMonotoneCubicLut(curve.rgb)
  const r = sampleMonotoneCubicLut(curve.red)
  const g = sampleMonotoneCubicLut(curve.green)
  const b = sampleMonotoneCubicLut(curve.blue)

  const data = new Uint16Array(CURVE_LUT_SIZE * 4)
  for (let i = 0; i < CURVE_LUT_SIZE; i++) {
    data[i * 4] = float32ToFloat16Bits(rgb.lut[i])
    data[i * 4 + 1] = float32ToFloat16Bits(r.lut[i])
    data[i * 4 + 2] = float32ToFloat16Bits(g.lut[i])
    data[i * 4 + 3] = float32ToFloat16Bits(b.lut[i])
  }
  return {
    data,
    slopes: [rgb.endSlope, r.endSlope, g.endSlope, b.endSlope],
  }
}

export interface GeometryLayout {
  rotatedWidth: number
  rotatedHeight: number
  outputWidth: number
  outputHeight: number
  cropUv: [number, number, number, number]
  geomRot: [number, number, number, number]
  srcAspect: number
  rotScaleY: number
}

export function computeGeometryLayout(
  srcW: number,
  srcH: number,
  geom: GeometryParams,
): GeometryLayout {
  const rotSteps = ((geom.rotate90 % 4) + 4) % 4
  const swap = rotSteps % 2 === 1
  const rotW = swap ? srcH : srcW
  const rotH = swap ? srcW : srcH

  const crop = geom.crop
    ? ([
        clamp(geom.crop.x, 0, 0.99),
        clamp(geom.crop.y, 0, 0.99),
        clamp(geom.crop.w, 0.01, 1 - clamp(geom.crop.x, 0, 0.99)),
        clamp(geom.crop.h, 0.01, 1 - clamp(geom.crop.y, 0, 0.99)),
      ] as [number, number, number, number])
    : ([0, 0, 1, 1] as [number, number, number, number])

  const outW = Math.max(1, Math.round(rotW * crop[2]))
  const outH = Math.max(1, Math.round(rotH * crop[3]))

  const totalDeg = rotSteps * 90 + clamp(geom.straighten, -45, 45)
  const rad = (totalDeg * Math.PI) / 180
  return {
    rotatedWidth: rotW,
    rotatedHeight: rotH,
    outputWidth: outW,
    outputHeight: outH,
    cropUv: crop,
    geomRot: [Math.cos(rad), Math.sin(rad), geom.flipH ? -1 : 1, geom.flipV ? -1 : 1],
    srcAspect: srcW / Math.max(srcH, 1),
    rotScaleY: rotH / Math.max(srcH, 1),
  }
}

export interface UniformPackOptions {
  params: EditParams
  curveSlopes: [number, number, number, number]
  geom: GeometryLayout
  sourceIsHdr: boolean
  hdrCanvasActive: boolean
  bypassEdits: boolean
  showClipping: boolean
  cropOverlayMode: boolean
  viewportXform: [number, number, number, number]
}

/// 打包 192 字节 `DevelopUniforms`（与 `shared/shaders/develop.wgsl` 严格对齐）
export function packDevelopUniforms(opts: UniformPackOptions, target?: Float32Array): Float32Array {
  const out = target ?? new Float32Array(DEVELOP_UNIFORM_FLOATS)
  const p = opts.params
  const wb = computeWbGainP3(p.wb.temperature, p.wb.tint, p.wb.gainRgb)
  const expMul = Math.pow(2, clamp(p.tone.exposure, -5, 5))

  // [0] film_base_mode
  out[0] = clamp(p.film.baseRgb[0], 0.02, 2.0)
  out[1] = clamp(p.film.baseRgb[1], 0.02, 2.0)
  out[2] = clamp(p.film.baseRgb[2], 0.02, 2.0)
  out[3] = p.film.mode === 'negative_linear' ? 1.0 : 0.0

  // [1] wb_and_exposure
  out[4] = wb[0]
  out[5] = wb[1]
  out[6] = wb[2]
  out[7] = expMul

  // [2] tone_a
  out[8] = clamp(p.tone.contrast / 100, -1, 1)
  out[9] = clamp(p.tone.highlights / 100, -1, 1)
  out[10] = clamp(p.tone.shadows / 100, -1, 1)
  out[11] = clamp(p.tone.whites / 100, -1, 1)

  // [3] tone_b
  out[12] = clamp(p.tone.blacks / 100, -1, 1)
  out[13] = clamp(p.color.vibrance / 100, -1, 1)
  out[14] = clamp(p.color.saturation / 100, -1, 1)
  out[15] = 0.46

  // [4] hdr_ctrl
  out[16] = p.hdr.enabled ? 1.0 : 0.0
  out[17] = clamp(p.hdr.strength, 0, 2.0)
  out[18] = clamp(p.hdr.headroom, 0.5, 4.0)
  out[19] = opts.sourceIsHdr ? 1.0 : 0.0

  // [5] flags
  out[20] = p.curve.preserveHue ? 1.0 : 0.0
  out[21] = opts.bypassEdits ? 1.0 : 0.0
  out[22] = opts.showClipping ? 1.0 : 0.0
  out[23] = opts.hdrCanvasActive ? 1.0 : 0.0

  // [6] curve_slopes
  out[24] = opts.curveSlopes[0]
  out[25] = opts.curveSlopes[1]
  out[26] = opts.curveSlopes[2]
  out[27] = opts.curveSlopes[3]

  // [7] uv_rect（裁剪编辑模式展示完整未裁图；常规模式直接应用裁切矩形）
  if (opts.cropOverlayMode) {
    out[28] = 0
    out[29] = 0
    out[30] = 1
    out[31] = 1
  } else {
    out[28] = opts.geom.cropUv[0]
    out[29] = opts.geom.cropUv[1]
    out[30] = opts.geom.cropUv[2]
    out[31] = opts.geom.cropUv[3]
  }

  // [8] geom_rot
  out[32] = opts.geom.geomRot[0]
  out[33] = opts.geom.geomRot[1]
  out[34] = opts.geom.geomRot[2]
  out[35] = opts.geom.geomRot[3]

  // [9] view_info
  out[36] = opts.geom.srcAspect
  out[37] = opts.geom.rotScaleY
  out[38] = opts.cropOverlayMode ? 1.0 : 0.0
  out[39] = 0.0

  // [10] crop_bounds
  out[40] = opts.geom.cropUv[0]
  out[41] = opts.geom.cropUv[1]
  out[42] = opts.geom.cropUv[0] + opts.geom.cropUv[2]
  out[43] = opts.geom.cropUv[1] + opts.geom.cropUv[3]

  // [11] viewport_xform
  out[44] = opts.viewportXform[0]
  out[45] = opts.viewportXform[1]
  out[46] = opts.viewportXform[2]
  out[47] = opts.viewportXform[3]

  return out
}

/// 将预览画布上的归一化点击点 `(normX, normY)` 逆变换回源图像素坐标 `(srcU, srcV)`
/// （与 `develop.wgsl` 中的 `compute_sample_coord` 严格一致，供白平衡/片基吸管精确定位）。
export function mapDisplayUvToSourceUv(
  fragU: number,
  fragV: number,
  geom: GeometryLayout,
  cropOverlayMode: boolean,
): { u: number; v: number; inBounds: boolean } {
  const mappedX = cropOverlayMode ? fragU : geom.cropUv[0] + fragU * geom.cropUv[2]
  const mappedY = cropOverlayMode ? fragV : geom.cropUv[1] + fragV * geom.cropUv[3]

  let px = mappedX - 0.5
  let py = mappedY - 0.5
  px *= geom.geomRot[2]
  py *= geom.geomRot[3]

  const srcAspect = Math.max(geom.srcAspect, 1e-4)
  const rotScaleY = Math.max(geom.rotScaleY, 1e-4)
  const rotScaleX = srcAspect / rotScaleY
  const physX = px * rotScaleX
  const physY = py * rotScaleY
  const cosA = geom.geomRot[0]
  const sinA = geom.geomRot[1]
  const rotX = physX * cosA + physY * sinA
  const rotY = -physX * sinA + physY * cosA

  const srcU = rotX / srcAspect + 0.5
  const srcV = rotY + 0.5
  const inBounds = srcU >= 0 && srcU <= 1 && srcV >= 0 && srcV <= 1
  return { u: clamp(srcU, 0, 1), v: clamp(srcV, 0, 1), inBounds }
}
