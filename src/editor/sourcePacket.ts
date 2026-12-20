// 解析 Rust `editsrc://` 返回的 `MPES` v2 无损二进制数据包（32 字节头 + 紧凑像素载荷）。

import type { EditSourceMeta, MpesPixelFormat } from './types'
import { float16BitsToFloat32 } from './math'

const FLAG_IS_NATIVE_HDR = 1 << 0
const FLAG_IS_16BIT = 1 << 1
const FLAG_IS_FLEXTIGHT_3F = 1 << 2
const FLAG_HAS_EMBEDDED_ICC = 1 << 3
const PIXEL_FMT_SHIFT = 8

export interface ParsedEditSourcePacket {
  meta: EditSourceMeta
  /// 紧致原始像素字节：8-bit 为 4 B/px (`RGBA8`)，16-bit/HDR 为 8 B/px (`RGBA16U` / `RGBA16F`)
  pixelBytes: Uint8Array<ArrayBuffer>
  /// 16-bit 视图（仅 `rgba16f_linear_p3` / `rgba16u_*` 存在，供白平衡/负片片基吸管直接采样）
  pixelU16: Uint16Array | null
  bytesPerPixel: 4 | 8
}

function decodePixelFormat(version: number, flags: number): MpesPixelFormat {
  if (version === 1) return 'rgba16f_linear_p3'
  const code = (flags >>> PIXEL_FMT_SHIFT) & 0x7
  switch (code) {
    case 0:
      return 'rgba16f_linear_p3'
    case 1:
      return 'rgba8_srgb'
    case 2:
      return 'rgba8_display_p3'
    case 3:
      return 'rgba16u_srgb'
    case 4:
      return 'rgba16u_display_p3'
    default:
      throw new Error(`未知的 editsrc 像素格式码: ${code}`)
  }
}

export function parseMpesPacket(buffer: ArrayBuffer): ParsedEditSourcePacket {
  if (buffer.byteLength < 32) {
    throw new Error('editsrc 数据包长度不足')
  }
  const view = new DataView(buffer)
  const m0 = view.getUint8(0)
  const m1 = view.getUint8(1)
  const m2 = view.getUint8(2)
  const m3 = view.getUint8(3)
  if (m0 !== 0x4d || m1 !== 0x50 || m2 !== 0x45 || m3 !== 0x53) {
    throw new Error('无效的 editsrc 协议头（期望 MPES）')
  }

  const version = view.getUint32(4, true)
  if (version !== 1 && version !== 2) {
    throw new Error(`不支持的 editsrc 协议版本: ${version}`)
  }

  const width = view.getUint32(8, true)
  const height = view.getUint32(12, true)
  const origWidth = view.getUint32(16, true)
  const origHeight = view.getUint32(20, true)
  const flags = view.getUint32(24, true)
  const nativeHdrStops = view.getFloat32(28, true)

  const pixelFormat = decodePixelFormat(version, flags)
  const bytesPerPixel: 4 | 8 =
    pixelFormat === 'rgba8_srgb' || pixelFormat === 'rgba8_display_p3' ? 4 : 8

  const expectedPixelBytes = width * height * bytesPerPixel
  if (buffer.byteLength < 32 + expectedPixelBytes) {
    throw new Error(
      `editsrc 像素体截断：期望 ${expectedPixelBytes} 字节，实际 ${buffer.byteLength - 32}`,
    )
  }

  const pixelBytes = new Uint8Array(buffer, 32, expectedPixelBytes)
  const pixelU16 = bytesPerPixel === 8 ? new Uint16Array(buffer, 32, width * height * 4) : null

  return {
    meta: {
      width,
      height,
      origWidth,
      origHeight,
      isNativeHdr: (flags & FLAG_IS_NATIVE_HDR) !== 0,
      is16Bit: (flags & FLAG_IS_16BIT) !== 0,
      isFlextight3f: (flags & FLAG_IS_FLEXTIGHT_3F) !== 0,
      hasEmbeddedIcc: (flags & FLAG_HAS_EMBEDDED_ICC) !== 0,
      nativeHdrStops,
      pixelFormat,
      isFullResolution: width >= origWidth && height >= origHeight,
    },
    pixelBytes,
    pixelU16,
    bytesPerPixel,
  }
}

function srgbEotf(v: number): number {
  const x = Math.max(v, 0)
  return x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4)
}

function encodedToLinearP3(rEnc: number, gEnc: number, bEnc: number, isSrgb: boolean): [number, number, number] {
  const r = srgbEotf(rEnc)
  const g = srgbEotf(gEnc)
  const b = srgbEotf(bEnc)
  if (!isSrgb) return [r, g, b]
  return [
    0.822462 * r + 0.177538 * g,
    0.0331942 * r + 0.9668058 * g,
    0.0170826 * r + 0.0723974 * g + 0.91052 * b,
  ]
}

/// 在源图 `(u, v)` 处做 5×5 平均采样并转为 Linear Display P3，供白平衡/负片片基吸管使用。
export function sampleLinearRgb5x5(
  packet: ParsedEditSourcePacket,
  u: number,
  v: number,
): [number, number, number] {
  const { width, height, pixelFormat } = packet.meta
  const cx = Math.min(Math.max(Math.round(u * (width - 1)), 0), width - 1)
  const cy = Math.min(Math.max(Math.round(v * (height - 1)), 0), height - 1)

  let sr = 0
  let sg = 0
  let sb = 0
  let count = 0

  for (let dy = -2; dy <= 2; dy++) {
    const y = cy + dy
    if (y < 0 || y >= height) continue
    for (let dx = -2; dx <= 2; dx++) {
      const x = cx + dx
      if (x < 0 || x >= width) continue
      const idx = (y * width + x) * 4

      if (pixelFormat === 'rgba16f_linear_p3' && packet.pixelU16) {
        sr += Math.max(float16BitsToFloat32(packet.pixelU16[idx]), 0)
        sg += Math.max(float16BitsToFloat32(packet.pixelU16[idx + 1]), 0)
        sb += Math.max(float16BitsToFloat32(packet.pixelU16[idx + 2]), 0)
      } else if (
        (pixelFormat === 'rgba16u_srgb' || pixelFormat === 'rgba16u_display_p3') &&
        packet.pixelU16
      ) {
        const [r, g, b] = encodedToLinearP3(
          packet.pixelU16[idx] / 65535,
          packet.pixelU16[idx + 1] / 65535,
          packet.pixelU16[idx + 2] / 65535,
          pixelFormat === 'rgba16u_srgb',
        )
        sr += r
        sg += g
        sb += b
      } else {
        const [r, g, b] = encodedToLinearP3(
          packet.pixelBytes[idx] / 255,
          packet.pixelBytes[idx + 1] / 255,
          packet.pixelBytes[idx + 2] / 255,
          pixelFormat === 'rgba8_srgb',
        )
        sr += r
        sg += g
        sb += b
      }
      count += 1
    }
  }

  if (count === 0) return [0.5, 0.5, 0.5]
  return [sr / count, sg / count, sb / count]
}
